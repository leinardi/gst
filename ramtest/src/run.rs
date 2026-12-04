// Copyright 2026 Roberto Leinardi.
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

//! A run: the mapping, filled chunk by chunk; one thread per part of it running the tests round
//! after round; a monitor that reports once a second and decides when the run ends; and a reader
//! of the commands on standard input.

use std::io::{self, BufRead, BufReader, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use crate::cli::{HugePages, Locking, Options, Size};
use crate::clock::Clock;
use crate::output::Output;
use crate::patterns::{self, BLOCK, CHUNK_WORDS, TESTS};
use crate::protocol::{self, Address, Event, NoticeKind, Phase, Range, Reason, ThreadProgress};
use crate::record::{Ctx, Shared};
use crate::region::Region;
use crate::system::SystemSource;

const KIB: u64 = 1 << 10;
const GIB: u64 = 1 << 30;

/// How often the monitor looks at the threads and the stop conditions.
const TICK: Duration = Duration::from_millis(50);
/// Ticks between two `progress` lines: one second.
const TICKS_PER_PROGRESS: u32 = 20;
/// The interval of the `preparing` lines.
const PREPARING_EVERY: Duration = Duration::from_secs(1);
/// `progress` lines between two readings of the huge pages: walking the page tables of a large
/// mapping is not free.
const HUGE_PAGES_EVERY: u64 = 5;
/// Words per page of 4 KiB, for touching the mapping where it cannot be populated.
const PAGE_WORDS: usize = 4096 / size_of::<u64>();
/// The longest command line read; a longer one is an unknown command.
const COMMAND_MAX: u64 = 256;

/// The exit status of the worker, in this order of precedence: 2 when nothing was tested, else 1
/// when any error was found, else 3 when the run backed off, else 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// No error was found, and the run ended complete or stopped.
    Passed = 0,
    /// Errors were found, however the run ended.
    Errors = 1,
    /// Nothing was tested.
    CouldNotStart = 2,
    /// The worker backed off: swap, pressure, a fill that timed out, lost readings.
    BackedOff = 3,
}

impl From<Status> for u8 {
    fn from(status: Status) -> Self {
        status as u8
    }
}

/// Why a run could not start.
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    /// A reading the worker depends on is missing.
    #[error("cannot read {0}")]
    MissingReading(&'static str),
    /// The size does not fit the address space.
    #[error("{0} bytes do not fit in the address space")]
    TooLarge(u64),
    /// Too little memory for the threads.
    #[error("{bytes} bytes are too few for {threads} threads")]
    TooSmall {
        /// The size asked for.
        bytes: usize,
        /// The threads asked for.
        threads: usize,
    },
    /// The mapping was refused.
    #[error("cannot map {bytes} bytes: {source}")]
    Map {
        /// The size asked for.
        bytes: usize,
        /// Why.
        source: io::Error,
    },
    /// The kernel refused to make the mapping resident.
    #[error("cannot fill the mapping: {0}")]
    Fill(io::Error),
}

/// What a run reads and writes besides its options: the machine, the time, the output and the
/// commands.
pub struct Environment {
    system: Box<dyn SystemSource>,
    clock: Box<dyn Clock>,
    output: Output,
    commands: Box<dyn Read + Send>,
    #[cfg(any(test, feature = "test-util"))]
    hook: Option<Box<crate::record::RunHook>>,
}

impl std::fmt::Debug for Environment {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Environment")
            .field("output", &self.output)
            .finish_non_exhaustive()
    }
}

impl Environment {
    /// A run that reads `system` and `clock`, writes to `output` and takes its commands from
    /// `commands`, one per line; the end of `commands` is a stop.
    #[must_use]
    pub fn new(
        system: Box<dyn SystemSource>,
        clock: Box<dyn Clock>,
        output: Output,
        commands: Box<dyn Read + Send>,
    ) -> Self {
        Self {
            system,
            clock,
            output,
            commands,
            #[cfg(any(test, feature = "test-util"))]
            hook: None,
        }
    }

    /// Calls `hook` at every checkpoint of every thread, for tests that flip bits in a run.
    #[cfg(any(test, feature = "test-util"))]
    #[must_use]
    pub fn with_hook(mut self, hook: Box<crate::record::RunHook>) -> Self {
        self.hook = Some(hook);
        self
    }
}

/// How much to test when the user did not say: what is available, less a reserve for the rest of
/// the system (a tenth of the memory, at least 1 GiB), so that the test does not push the
/// machine into swap.
#[must_use]
pub fn auto_bytes(available_kib: u64, total_kib: u64) -> u64 {
    let reserve_kib = (total_kib / 10).max(GIB / KIB);
    available_kib.saturating_sub(reserve_kib) * KIB
}

/// Runs the tests as `options` say.
///
/// # Errors
///
/// [`StartError`] when nothing could be tested: no `started` and no `done` line has been
/// written then, only `preparing` lines at most.
pub fn run(options: &Options, environment: Environment) -> Result<Status, StartError> {
    let Environment {
        system,
        clock,
        output,
        commands,
        #[cfg(any(test, feature = "test-util"))]
        hook,
    } = environment;
    let threads = options.threads.get();
    let bytes = match options.size {
        Size::Bytes(bytes) => bytes,
        Size::Auto => {
            let total_kib = system
                .meminfo_kib("MemTotal")
                .ok_or(StartError::MissingReading("MemTotal"))?;
            let available_kib = system
                .meminfo_kib("MemAvailable")
                .ok_or(StartError::MissingReading("MemAvailable"))?;
            auto_bytes(available_kib, total_kib)
        }
    };
    let bytes = usize::try_from(bytes).map_err(|_| StartError::TooLarge(bytes))?;
    let words_per_thread = bytes / size_of::<u64>() / threads / BLOCK * BLOCK;
    if words_per_thread < 2 * BLOCK {
        return Err(StartError::TooSmall { bytes, threads });
    }
    let bytes = words_per_thread * threads * size_of::<u64>();

    // The out-of-memory killer's first choice before any memory is taken, so that it is the worker
    // and not a desktop process that goes when memory runs out while the mapping fills.
    let oom_score_adj = system.prefer_as_oom_victim();
    let mut region = Region::new(bytes).map_err(|source| StartError::Map { bytes, source })?;
    let huge_pages_advised =
        options.huge_pages == HugePages::Ask && region.advise_huge_pages().is_ok();

    let shared = Shared::new(threads, options.error_details, clock, output);
    #[cfg(any(test, feature = "test-util"))]
    let shared = match hook {
        Some(hook) => shared.with_hook(hook),
        None => shared,
    };
    let shared = Arc::new(shared);
    {
        let shared = Arc::clone(&shared);
        // Not joined: it may be blocked on a read when the run ends, and the process exits then.
        thread::spawn(move || read_commands(commands, &shared));
    }

    if fill(&mut region, &shared)? == Filled::Stopped {
        return Ok(finish(&shared, Reason::Stopped, 0));
    }
    let locked_bytes = match options.locking {
        Locking::Try if region.lock().is_ok() => region.bytes() as u64,
        Locking::Try | Locking::Skip => 0,
    };

    let start = region.start();
    let part_bytes = words_per_thread * size_of::<u64>();
    shared.output().emit(&Event::Started {
        seconds: shared.clock().now().as_secs_f64(),
        bytes: region.bytes() as u64,
        threads,
        tests: options.tests.iter().map(|test| test.name).collect(),
        seed: options.seed,
        mapping: Range {
            start: Address(start),
            end: Address(start + region.bytes()),
        },
        thread_ranges: (0..threads)
            .map(|thread| Range {
                start: Address(start + thread * part_bytes),
                end: Address(start + (thread + 1) * part_bytes),
            })
            .collect(),
        locked_bytes,
        huge_pages_advised,
        oom_score_adj,
    });

    let rounds: Vec<AtomicU64> = (0..threads).map(|_| AtomicU64::new(0)).collect();
    let finished = AtomicUsize::new(0);
    let reason = thread::scope(|scope| {
        let parts = region.as_mut_slice().chunks_exact_mut(words_per_thread);
        for (thread, part) in parts.enumerate() {
            let (shared, finished, rounds) = (&*shared, &finished, &rounds[thread]);
            scope.spawn(move || {
                worker(part, thread, options, shared, rounds);
                finished.fetch_add(1, Ordering::Release);
            });
        }
        let reason = monitor(options, &*system, &shared, &finished);
        shared.request_stop();
        reason
    });
    drop(region);

    let rounds = rounds
        .iter()
        .map(|done| done.load(Ordering::Acquire))
        .min()
        .unwrap_or(0);
    Ok(finish(&shared, reason, rounds))
}

/// Writes `done` and returns the exit status.
fn finish(shared: &Shared, reason: Reason, rounds: u64) -> Status {
    let errors = shared.errors();
    shared.output().finish(|notices| Event::Done {
        seconds: shared.clock().now().as_secs_f64(),
        reason,
        errors,
        detailed_errors: shared.detailed_errors(),
        bit_histogram: protocol::histogram_pairs(&shared.bit_histogram()),
        rounds,
        bytes: shared.bytes_done(),
        notices,
    });
    status(reason, errors)
}

/// The exit status of a run that ended for `reason` with `errors` found: errors first, whatever
/// the reason.
#[must_use]
pub fn status(reason: Reason, errors: u64) -> Status {
    match reason {
        _ if errors > 0 => Status::Errors,
        Reason::Swap | Reason::Pressure | Reason::FillTimeout | Reason::TelemetryLost => {
            Status::BackedOff
        }
        Reason::Complete | Reason::Stopped | Reason::ErrorsLimit => Status::Passed,
    }
}

/// Reads commands, one per line, until a `stop` or the end of the input, which both stop the
/// run. Anything else is a counted `notice`.
fn read_commands(commands: Box<dyn Read + Send>, shared: &Shared) {
    let mut reader = BufReader::new(commands);
    loop {
        let mut line = Vec::new();
        match reader
            .by_ref()
            .take(COMMAND_MAX)
            .read_until(b'\n', &mut line)
        {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let text = String::from_utf8_lossy(&line);
        match text.trim() {
            "stop" => break,
            "" => {}
            other => shared.output().emit(&Event::notice(
                NoticeKind::UnknownCommand,
                other,
                shared.clock().now(),
            )),
        }
    }
    shared.request_stop();
}

/// How a fill ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Filled {
    /// The whole mapping is resident.
    Done,
    /// The run was asked to stop.
    Stopped,
}

/// Makes the mapping resident chunk by chunk, checking for a stop between chunks and writing a
/// `preparing` line once a second.
fn fill(region: &mut Region, shared: &Shared) -> Result<Filled, StartError> {
    let clock = shared.clock();
    let words = region.bytes() / size_of::<u64>();
    let mut populate = true;
    let mut next_report = clock.now();
    for start in (0..words).step_by(CHUNK_WORDS) {
        if shared.stopping() || shared.output().is_broken() {
            return Ok(Filled::Stopped);
        }
        let now = clock.now();
        if now >= next_report {
            shared.output().emit(&Event::Preparing {
                seconds: now.as_secs_f64(),
                phase: Phase::Fill,
                bytes: (start * size_of::<u64>()) as u64,
                target_bytes: region.bytes() as u64,
                locked_bytes: 0,
                paused: None,
            });
            next_report = now + PREPARING_EVERY;
        }
        let length = CHUNK_WORDS.min(words - start);
        if populate {
            match region.populate(start, length) {
                Ok(()) => continue,
                // A kernel before 5.14: touch the pages instead, from now on.
                Err(error)
                    if error.raw_os_error() == Some(rustix::io::Errno::INVAL.raw_os_error()) =>
                {
                    populate = false;
                }
                Err(error) => return Err(StartError::Fill(error)),
            }
        }
        for word in region.as_mut_slice()[start..start + length]
            .iter_mut()
            .step_by(PAGE_WORDS)
        {
            patterns::store(word, 0);
        }
    }
    Ok(Filled::Done)
}

/// Runs the tests over one thread's part, round after round, until the rounds are done or the run
/// stops; counts the completed rounds in `rounds`.
fn worker(part: &mut [u64], thread: usize, options: &Options, shared: &Shared, rounds: &AtomicU64) {
    let Some(state) = shared.threads().get(thread) else {
        return;
    };
    for round in 0.. {
        if options.rounds.is_some_and(|limit| round >= limit) {
            return;
        }
        for (index, test) in (0u64..).zip(&options.tests) {
            if let Some(position) = TESTS.iter().position(|known| known.name == test.name) {
                state.begin(position, round);
            }
            let position = (thread as u64) << 40 | round << 8 | index;
            let seed = patterns::mix(options.seed, position);
            let mut ctx = Ctx::new(shared, thread, test.name, round, seed, options.hold);
            if (test.run)(part, &mut ctx).is_err() {
                return;
            }
        }
        rounds.store(round + 1, Ordering::Release);
    }
}

/// Reports progress once a second until the threads end or something says stop; returns why
/// the run ends.
fn monitor(
    options: &Options,
    system: &dyn SystemSource,
    shared: &Shared,
    finished: &AtomicUsize,
) -> Reason {
    let clock = shared.clock();
    let tests_started = clock.now();
    let mut last = (tests_started, shared.bytes_done());
    let mut huge_pages_kib = None;
    for second in 0u64.. {
        for _ in 0..TICKS_PER_PROGRESS {
            // A stop first: threads that left because of it have finished too.
            if shared.stopping() || shared.output().is_broken() {
                return Reason::Stopped;
            }
            if finished.load(Ordering::Acquire) == options.threads.get() {
                return Reason::Complete;
            }
            clock.sleep(TICK);
        }
        let now = (clock.now(), shared.bytes_done());
        let rate = rate(now.1 - last.1, now.0.saturating_sub(last.0));
        last = now;
        if second % HUGE_PAGES_EVERY == 0 {
            huge_pages_kib = system.own_huge_pages_kib();
        }
        let swap_kib = system.own_swap_kib();
        let pressure = system.pressure_avg10();
        shared.output().emit(&Event::Progress {
            seconds: now.0.as_secs_f64(),
            bytes: now.1,
            rate,
            errors: shared.errors(),
            swap_kib,
            pressure,
            available_kib: system.meminfo_kib("MemAvailable"),
            huge_pages_kib,
            threads: shared
                .threads()
                .iter()
                .map(|state| ThreadProgress {
                    test: state
                        .test()
                        .and_then(|index| TESTS.get(index))
                        .map(|test| test.name),
                    round: state.round(),
                    sweeps: state.sweeps(),
                })
                .collect(),
        });
        if shared.errors() >= options.max_errors {
            return Reason::ErrorsLimit;
        }
        if swap_kib.is_some_and(|swap| swap > options.max_swap_kib) {
            return Reason::Swap;
        }
        if pressure.is_some_and(|pressure| pressure > options.max_pressure) {
            return Reason::Pressure;
        }
        if options
            .time_limit
            .is_some_and(|limit| now.0.saturating_sub(tests_started) >= limit)
        {
            return Reason::Complete;
        }
    }
    unreachable!("the second counter does not run out")
}

/// Bytes per second.
fn rate(bytes: u64, over: Duration) -> u64 {
    let nanos = over.as_nanos();
    if nanos == 0 {
        return 0;
    }
    u64::try_from(u128::from(bytes) * 1_000_000_000 / nanos).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_size_leaves_a_reserve() {
        let gib_kib = GIB / KIB;
        // 64 GiB machine, 40 GiB available: the reserve is a tenth of the total.
        assert_eq!(
            auto_bytes(40 * gib_kib, 64 * gib_kib),
            (40 * gib_kib - 64 * gib_kib / 10) * KIB
        );
        // 4 GiB machine: the reserve is 1 GiB.
        assert_eq!(auto_bytes(3 * gib_kib, 4 * gib_kib), 2 * GIB);
        // Less available than the reserve: nothing to test.
        assert_eq!(auto_bytes(gib_kib / 2, 4 * gib_kib), 0);
    }

    #[test]
    fn errors_decide_the_status_whatever_the_reason() {
        for reason in [
            Reason::Complete,
            Reason::Stopped,
            Reason::ErrorsLimit,
            Reason::Swap,
            Reason::Pressure,
            Reason::FillTimeout,
            Reason::TelemetryLost,
        ] {
            assert_eq!(status(reason, 1), Status::Errors, "{reason:?}");
        }
        assert_eq!(status(Reason::Swap, 0), Status::BackedOff);
        assert_eq!(status(Reason::Pressure, 0), Status::BackedOff);
        assert_eq!(status(Reason::FillTimeout, 0), Status::BackedOff);
        assert_eq!(status(Reason::TelemetryLost, 0), Status::BackedOff);
        assert_eq!(status(Reason::Stopped, 0), Status::Passed);
        assert_eq!(status(Reason::Complete, 0), Status::Passed);
    }

    #[test]
    fn the_rate_is_per_second() {
        assert_eq!(rate(GIB, Duration::from_millis(500)), 2 * GIB);
        assert_eq!(rate(GIB, Duration::ZERO), 0);
    }
}
