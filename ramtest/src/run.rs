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

//! A run: the readings the worker needs, a baseline of the machine, the mapping filled step by
//! step at the pace memory pressure allows; one thread per part of it running the tests round
//! after round; a monitor that samples the machine five times a second, reports once a second and
//! backs off; and a reader of the commands on standard input.

use std::io::{self, BufRead, BufReader, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use crate::cli::{HugePages, Locking, Options, Size};
use crate::clock::Clock;
use crate::output::Output;
use crate::patterns::{self, BLOCK, CHUNK_WORDS, TESTS};
use crate::protocol::{
    self, Address, Event, NoticeKind, Pause, Phase, PressureState, Range, Reason, ThreadProgress,
};
use crate::record::{Ctx, Shared};
use crate::region::Region;
use crate::safety::{self, Baseline, Freshness, Limits, PressureWindow, SwapIn};
use crate::system::{Sample, SystemSource};

/// How often the monitor looks at the threads and the stop conditions, and the longest slice of
/// any wait.
const TICK: Duration = Duration::from_millis(50);
/// How often the machine is read during the baseline, a fill pause and the test.
const SAMPLE_EVERY: Duration = Duration::from_millis(200);
/// Ticks between two samples of the test.
const TICKS_PER_SAMPLE: u32 = 4;
/// Samples between two `progress` lines: one second.
const SAMPLES_PER_PROGRESS: u32 = 5;
/// The interval of the `preparing` lines.
const PREPARING_EVERY: Duration = Duration::from_secs(1);
/// The window of the baseline, before the mapping is touched.
const BASELINE_WINDOW: Duration = Duration::from_secs(2);
/// The memory the fill takes between two readings: 32 MiB, eight chunks.
const FILL_STEP_WORDS: usize = 8 * CHUNK_WORDS;
/// How long the fill may wait without taking a step before it ends with `fill-timeout`: pausing
/// can wait for page cache to be reclaimed, not for another program to give memory back.
const FILL_PAUSE_LIMIT: Duration = Duration::from_secs(30);
/// Percentage points of stall rate above the baseline beyond which the fill pauses.
const FILL_PRESSURE_POINTS: f64 = 10.0;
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
    /// The size is above what is available less the headroom.
    #[error("{bytes} bytes are more than the {max} available beyond the headroom")]
    OverMaximum {
        /// The size asked for.
        bytes: u64,
        /// The largest size accepted now.
        max: u64,
    },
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
    #[cfg(any(test, feature = "test-util"))]
    report_hook: Option<Box<crate::record::ReportHook>>,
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
            #[cfg(any(test, feature = "test-util"))]
            report_hook: None,
        }
    }

    /// Calls `hook` at every checkpoint of every thread, for tests that flip bits in a run.
    #[cfg(any(test, feature = "test-util"))]
    #[must_use]
    pub fn with_hook(mut self, hook: Box<crate::record::RunHook>) -> Self {
        self.hook = Some(hook);
        self
    }

    /// Calls `hook` in every `progress` report between reading the threads' completed rounds
    /// and the bytes moved, for tests that let a round end there.
    #[cfg(any(test, feature = "test-util"))]
    #[must_use]
    pub fn with_report_hook(mut self, hook: Box<crate::record::ReportHook>) -> Self {
        self.report_hook = Some(hook);
        self
    }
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
        #[cfg(any(test, feature = "test-util"))]
        report_hook,
    } = environment;
    let threads = options.threads.get();

    let Layout {
        total_kib,
        with_pressure,
        bytes,
        words_per_thread,
    } = layout(options, &system.sample())?;

    // The out-of-memory killer's first choice before any memory is taken, so that it is the worker
    // and not a desktop process that goes when memory runs out while the mapping fills.
    let oom_score_adj = system.prefer_as_oom_victim();
    let mut region = Region::new(bytes).map_err(|source| StartError::Map { bytes, source })?;
    // Before the first touch, so the fill can be given huge pages.
    let huge_pages_advised =
        options.huge_pages == HugePages::Ask && region.advise_huge_pages().is_ok();

    let shared = Shared::new(threads, options.error_details, clock, output);
    #[cfg(any(test, feature = "test-util"))]
    let shared = shared.with_hooks(hook, report_hook);
    let shared = Arc::new(shared);
    {
        let shared = Arc::clone(&shared);
        // Not joined: it may be blocked on a read when the run ends, and the process exits then.
        thread::spawn(move || read_commands(commands, &shared));
    }

    let limits = Limits {
        swap_kib: options.max_swap_kib,
        test_pressure_points: options.max_pressure,
        fill_pressure_points: FILL_PRESSURE_POINTS,
    };
    let mut watch = Watch {
        system: &*system,
        shared: &shared,
        limits,
        headroom_kib: safety::headroom_kib(total_kib),
        freshness: Freshness::new(shared.clock().now(), with_pressure),
        with_pressure,
        lock: Lock::new(options.locking, &*system),
    };
    if !with_pressure {
        shared.output().emit(&Event::notice(
            NoticeKind::PressureUnavailable,
            "/proc/pressure/memory cannot be read: the swap rules alone",
            shared.clock().now(),
        ));
    }
    let baseline = match watch.baseline(region.bytes()) {
        Ok(baseline) => baseline,
        Err(halt) => return halt.finish(&shared, &*system),
    };
    if let Err(halt) = watch.fill(&mut region, &baseline) {
        return halt.finish(&shared, &*system);
    }
    let locked_bytes = watch.lock.locked;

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
        lock_limit_bytes: watch.lock.limit,
        huge_pages_advised,
        oom_score_adj,
        pressure: if with_pressure {
            PressureState::Available
        } else {
            PressureState::Unavailable
        },
        baseline_stall_percent: baseline.stall_percent,
        baseline_swap_kib: baseline.system_swap_kib,
        baseline_swap_in_kib_per_sec: baseline.swap_in_kib_per_sec,
    });

    let (reason, rounds) = watch.run_tests(&mut region, words_per_thread, options, &baseline);
    // Read while the mapping is there; it goes before `done`: a back-off gives the memory back
    // first.
    let huge_pages_kib = system.own_huge_pages_kib();
    drop(region);
    Ok(finish(&shared, reason, rounds, huge_pages_kib))
}

/// The size of a run and what it learnt from the first reading.
#[derive(Clone, Copy, Debug)]
struct Layout {
    total_kib: u64,
    with_pressure: bool,
    /// Bytes of the mapping: whole blocks per thread.
    bytes: usize,
    words_per_thread: usize,
}

/// Checks the readings required to start in `first` and works out the size: the default, or the
/// one asked for when it is within the maximum.
fn layout(options: &Options, first: &Sample) -> Result<Layout, StartError> {
    let threads = options.threads.get();
    let total_kib = first
        .mem_total_kib
        .ok_or(StartError::MissingReading("MemTotal"))?;
    let available_kib = first
        .mem_available_kib
        .ok_or(StartError::MissingReading("MemAvailable"))?;
    first
        .swap_in_kib
        .ok_or(StartError::MissingReading("pswpin of /proc/vmstat"))?;
    first
        .own_swap_kib
        .ok_or(StartError::MissingReading("VmSwap"))?;
    let bytes = match options.size {
        Size::Auto => safety::default_bytes(available_kib, total_kib),
        Size::Bytes(bytes) => {
            let max = safety::max_bytes(available_kib, total_kib);
            if bytes > max {
                return Err(StartError::OverMaximum { bytes, max });
            }
            bytes
        }
    };
    let bytes = usize::try_from(bytes).map_err(|_| StartError::TooLarge(bytes))?;
    let words_per_thread = bytes / size_of::<u64>() / threads / BLOCK * BLOCK;
    if words_per_thread < 2 * BLOCK {
        return Err(StartError::TooSmall { bytes, threads });
    }
    Ok(Layout {
        total_kib,
        // Optional: without it the worker runs on the swap rules alone.
        with_pressure: first.stall_total_us.is_some(),
        bytes: words_per_thread * threads * size_of::<u64>(),
        words_per_thread,
    })
}

/// Why a phase before the tests ended the run.
#[derive(Debug)]
enum Halt {
    /// A stop or a back-off: the run ends with `done`.
    End(Reason),
    /// Nothing could be tested.
    Fail(StartError),
}

impl Halt {
    fn finish(self, shared: &Shared, system: &dyn SystemSource) -> Result<Status, StartError> {
        match self {
            Self::End(reason) => Ok(finish(shared, reason, 0, system.own_huge_pages_kib())),
            Self::Fail(error) => Err(error),
        }
    }
}

/// The readings of a run and the rules applied to them.
struct Watch<'run> {
    system: &'run dyn SystemSource,
    shared: &'run Shared,
    limits: Limits,
    headroom_kib: u64,
    freshness: Freshness,
    with_pressure: bool,
    lock: Lock,
}

/// What the fill locks: the steps it made resident, while `RLIMIT_MEMLOCK` allows. A refusal is
/// reported, never a failure.
#[derive(Clone, Copy, Debug)]
struct Lock {
    /// Bytes that may still be locked; `None` when unlimited, `Some(0)` when not locking.
    budget: Option<u64>,
    /// The soft limit in bytes, for `started`; `None` when unlimited.
    limit: Option<u64>,
    /// Bytes locked so far.
    locked: u64,
}

impl Lock {
    /// The budget: the soft limit less what the worker had locked already, or nothing with
    /// [`Locking::Skip`].
    fn new(locking: Locking, system: &dyn SystemSource) -> Self {
        let limit = system.lock_limit_bytes();
        let already = system.own_locked_kib().unwrap_or(0).saturating_mul(1024);
        let budget = match locking {
            Locking::Try => limit.map(|limit| limit.saturating_sub(already)),
            Locking::Skip => Some(0),
        };
        Self {
            budget,
            limit,
            locked: 0,
        }
    }

    /// Locks as much of the `words` from `start` as the budget allows, in whole pages; a refusal
    /// ends the locking.
    fn lock(&mut self, region: &Region, start: usize, words: usize) {
        let page_words = rustix::param::page_size() / size_of::<u64>();
        let budget_words = self.budget.map_or(words, |budget| {
            usize::try_from(budget / 8).unwrap_or(usize::MAX) / page_words * page_words
        });
        let words = words.min(budget_words);
        if words == 0 {
            return;
        }
        let bytes = (words * size_of::<u64>()) as u64;
        if region.lock(start, words).is_ok() {
            self.locked += bytes;
            self.budget = self.budget.map(|budget| budget.saturating_sub(bytes));
        } else {
            self.budget = Some(0);
        }
    }
}

impl Watch<'_> {
    /// Reads the machine, ending the run with `telemetry-lost` when a safety reading has had no
    /// valid value for more than a second.
    fn sample(&mut self) -> Result<(Duration, Sample), Halt> {
        let sample = self.system.sample();
        let now = self.shared.clock().now();
        self.freshness.observe(now, &sample);
        if self.freshness.stale(now).is_some() {
            return Err(Halt::End(Reason::TelemetryLost));
        }
        Ok((now, sample))
    }

    /// Whether `sample`, read at `now`, breaks a swap rule, its read-back added to the phase's
    /// window `swap_in`.
    fn swap_exceeded(
        &self,
        now: Duration,
        sample: &Sample,
        swap_in: &mut SwapIn,
        baseline: &Baseline,
    ) -> bool {
        if let Some(kib) = sample.swap_in_kib {
            swap_in.push(now, kib);
        }
        self.limits.swap_exceeded(sample, swap_in, baseline)
    }

    /// Sleeps `duration` in slices of at most [`TICK`], leaving early on a stop.
    fn sleep(&self, duration: Duration) -> Result<(), Halt> {
        let clock = self.shared.clock();
        let end = clock.now() + duration;
        loop {
            if self.shared.stopping() || self.shared.output().is_broken() {
                return Err(Halt::End(Reason::Stopped));
            }
            let now = clock.now();
            if now >= end {
                return Ok(());
            }
            clock.sleep(TICK.min(end.saturating_sub(now)));
        }
    }

    fn preparing(&self, phase: Phase, bytes: u64, target_bytes: u64, paused: Option<Pause>) {
        self.shared.output().emit(&Event::Preparing {
            seconds: self.shared.clock().now().as_secs_f64(),
            phase,
            bytes,
            target_bytes,
            locked_bytes: self.lock.locked,
            paused,
        });
    }

    /// Reads the machine over [`BASELINE_WINDOW`], before the mapping is touched: the stall
    /// rate and the system swap in use.
    fn baseline(&mut self, target_bytes: usize) -> Result<Baseline, Halt> {
        let target_bytes = target_bytes as u64;
        let (start, first) = self.sample()?;
        let mut stall_first = first.stall_total_us.map(|total| (start, total));
        let mut stall_last = stall_first;
        let mut swap = first.system_swap_kib();
        let mut swap_in_first = first.swap_in_kib.map(|kib| (start, kib));
        let mut swap_in_last = swap_in_first;
        self.preparing(Phase::Baseline, 0, target_bytes, None);
        let mut next_report = start + PREPARING_EVERY;
        loop {
            self.sleep(SAMPLE_EVERY)?;
            let (now, sample) = self.sample()?;
            if let Some(total) = sample.stall_total_us {
                stall_first.get_or_insert((now, total));
                stall_last = Some((now, total));
            }
            if let Some(used) = sample.system_swap_kib() {
                swap = Some(used);
            }
            if let Some(kib) = sample.swap_in_kib {
                swap_in_first.get_or_insert((now, kib));
                swap_in_last = Some((now, kib));
            }
            if now.saturating_sub(start) >= BASELINE_WINDOW {
                break;
            }
            if now >= next_report {
                self.preparing(Phase::Baseline, 0, target_bytes, None);
                next_report = now + PREPARING_EVERY;
            }
        }
        let stall_percent = if self.with_pressure {
            stall_first
                .zip(stall_last)
                .and_then(|(from, to)| safety::stall_percent(from, to))
        } else {
            None
        };
        Ok(Baseline {
            stall_percent,
            swap_in_kib_per_sec: swap_in_first.zip(swap_in_last).map_or(0, |(from, to)| {
                per_second(to.1.saturating_sub(from.1), to.0.saturating_sub(from.0))
            }),
            system_swap_kib: swap,
        })
    }

    /// Makes the mapping resident step by step. After each step it reads the machine: a swap rule
    /// broken ends the run with `swap`; the stall rate over the step above the baseline by more
    /// than the fill limit, a next step that would leave less available memory than the headroom,
    /// or an unreadable `MemAvailable` pause it until the reading allows the next step, for at
    /// most [`FILL_PAUSE_LIMIT`].
    fn fill(&mut self, region: &mut Region, baseline: &Baseline) -> Result<(), Halt> {
        let words = region.bytes() / size_of::<u64>();
        let target_bytes = region.bytes() as u64;
        let mut populate = true;
        let mut filled = 0;
        let (start, first) = self.sample()?;
        let mut swap_in = SwapIn::default();
        if let Some(kib) = first.swap_in_kib {
            swap_in.push(start, kib);
        }
        let mut last_stall = first.stall_total_us.map(|total| (start, total));
        let mut next_report = start;
        let mut reported_pause = None;
        while filled < words {
            let step = FILL_STEP_WORDS.min(words - filled);
            for start in (filled..filled + step).step_by(CHUNK_WORDS) {
                if self.shared.stopping() || self.shared.output().is_broken() {
                    return Err(Halt::End(Reason::Stopped));
                }
                let length = CHUNK_WORDS.min(filled + step - start);
                touch(region, start, length, &mut populate).map_err(Halt::Fail)?;
            }
            // The step just made resident, while the budget lasts: locking never faults in
            // untouched memory and never runs ahead of the pacing.
            self.lock.lock(region, filled, step);
            filled += step;
            let filled_bytes = (filled * size_of::<u64>()) as u64;
            let next_kib = (FILL_STEP_WORDS.min(words - filled) * size_of::<u64>() / 1024) as u64;
            let mut paused_since = None;
            loop {
                let (now, sample) = self.sample()?;
                if self.swap_exceeded(now, &sample, &mut swap_in, baseline) {
                    return Err(Halt::End(Reason::Swap));
                }
                let stall = match (last_stall, sample.stall_total_us) {
                    (Some(from), Some(total)) => safety::stall_percent(from, (now, total)),
                    _ => None,
                };
                if let Some(total) = sample.stall_total_us {
                    last_stall = Some((now, total));
                }
                let pause = if filled == words {
                    None
                } else if sample.mem_available_kib.is_none() {
                    Some(Pause::Telemetry)
                } else if stall.is_some_and(|stall| {
                    Limits::above(stall, baseline, self.limits.fill_pressure_points)
                }) {
                    Some(Pause::Pressure)
                } else if sample
                    .mem_available_kib
                    .is_some_and(|available| available.saturating_sub(next_kib) < self.headroom_kib)
                {
                    Some(Pause::Available)
                } else {
                    None
                };
                // Once a second, and at once when the fill pauses, changes why, or resumes.
                if now >= next_report || pause != reported_pause {
                    self.preparing(Phase::Fill, filled_bytes, target_bytes, pause);
                    next_report = now + PREPARING_EVERY;
                    reported_pause = pause;
                }
                if pause.is_none() {
                    break;
                }
                let since = *paused_since.get_or_insert(now);
                if now.saturating_sub(since) > FILL_PAUSE_LIMIT {
                    return Err(Halt::End(Reason::FillTimeout));
                }
                self.sleep(SAMPLE_EVERY)?;
            }
        }
        Ok(())
    }

    /// Runs the tests, one thread per part of `words_per_thread` words, with [`Self::test`]
    /// watching; why the run ended and the rounds every thread completed.
    fn run_tests(
        &mut self,
        region: &mut Region,
        words_per_thread: usize,
        options: &Options,
        baseline: &Baseline,
    ) -> (Reason, u64) {
        let shared = self.shared;
        let finished = AtomicUsize::new(0);
        let reason = thread::scope(|scope| {
            let parts = region.as_mut_slice().chunks_exact_mut(words_per_thread);
            for (thread, part) in parts.enumerate() {
                let finished = &finished;
                scope.spawn(move || {
                    worker(part, thread, options, shared);
                    finished.fetch_add(1, Ordering::Release);
                });
            }
            let reason = self.test(options, baseline, &finished);
            shared.request_stop();
            reason
        });
        let rounds = shared
            .threads()
            .iter()
            .map(crate::record::ThreadState::completed_rounds)
            .min()
            .unwrap_or(0);
        (reason, rounds)
    }

    /// Samples the machine five times a second while the tests run and reports once a second,
    /// until the threads end or something says stop; returns why the run ends. The pressure
    /// window starts here: no sample of the fill counts.
    fn test(&mut self, options: &Options, baseline: &Baseline, finished: &AtomicUsize) -> Reason {
        let clock = self.shared.clock();
        let tests_started = clock.now();
        let mut last = (tests_started, self.shared.bytes_done());
        let mut window = PressureWindow::default();
        // Counted afresh, as the window: the fill's swap-in is the fill's.
        let mut swap_in = SwapIn::default();
        let mut swap_in_from = None;
        let mut huge_pages_kib = None;
        for second in 0u64.. {
            let mut latest = Sample::default();
            for _ in 0..SAMPLES_PER_PROGRESS {
                for _ in 0..TICKS_PER_SAMPLE {
                    // A stop first: threads that left because of it have finished too.
                    if self.shared.stopping() || self.shared.output().is_broken() {
                        return Reason::Stopped;
                    }
                    if finished.load(Ordering::Acquire) == options.threads.get() {
                        return Reason::Complete;
                    }
                    clock.sleep(TICK);
                }
                let (now, sample) = match self.sample() {
                    Ok(sampled) => sampled,
                    Err(Halt::End(reason)) => return reason,
                    Err(Halt::Fail(_)) => return Reason::TelemetryLost,
                };
                if self.swap_exceeded(now, &sample, &mut swap_in, baseline) {
                    return Reason::Swap;
                }
                if swap_in_from.is_none() {
                    swap_in_from = sample.swap_in_kib;
                }
                if let Some(total) = sample.stall_total_us {
                    window.push(now, total);
                }
                if self.with_pressure
                    && window.rate().is_some_and(|rate| {
                        Limits::above(rate, baseline, self.limits.test_pressure_points)
                    })
                {
                    return Reason::Pressure;
                }
                latest = sample;
            }
            // Each thread's completed rounds first, the bytes after: a round that ends between
            // the two reads only makes the bytes larger than the rounds need, never smaller.
            let threads: Vec<ThreadProgress> = self
                .shared
                .threads()
                .iter()
                .map(|state| ThreadProgress {
                    rounds: state.completed_rounds(),
                    test: state
                        .test()
                        .and_then(|index| TESTS.get(index))
                        .map(|test| test.name),
                    round: state.round(),
                    sweeps: state.sweeps(),
                })
                .collect();
            self.shared.between_report_reads();
            let now = (clock.now(), self.shared.bytes_done());
            let rate = rate(now.1 - last.1, now.0.saturating_sub(last.0));
            last = now;
            if second % HUGE_PAGES_EVERY == 0 {
                huge_pages_kib = self.system.own_huge_pages_kib();
            }
            self.shared.output().emit(&Event::Progress {
                seconds: now.0.as_secs_f64(),
                bytes: now.1,
                rate,
                errors: self.shared.errors(),
                swap_kib: latest.own_swap_kib,
                swap_in_kib: latest
                    .swap_in_kib
                    .zip(swap_in_from)
                    .map(|(now, from)| now.saturating_sub(from)),
                system_swap_kib: latest.system_swap_kib(),
                system_swap_total_kib: latest.swap_total_kib,
                pressure: if self.with_pressure {
                    window.rate()
                } else {
                    None
                },
                available_kib: latest.mem_available_kib,
                huge_pages_kib,
                threads,
            });
            if self.shared.errors() >= options.max_errors {
                return Reason::ErrorsLimit;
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
}

/// Makes `length` words from `start` resident: one `MADV_POPULATE_WRITE` call, or, on a kernel
/// without it (from then on), a write to each page.
fn touch(
    region: &mut Region,
    start: usize,
    length: usize,
    populate: &mut bool,
) -> Result<(), StartError> {
    if *populate {
        match region.populate(start, length) {
            Ok(()) => return Ok(()),
            Err(error) if error.raw_os_error() == Some(rustix::io::Errno::INVAL.raw_os_error()) => {
                *populate = false;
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
    Ok(())
}

/// Writes `done` and returns the exit status.
fn finish(shared: &Shared, reason: Reason, rounds: u64, huge_pages_kib: Option<u64>) -> Status {
    let errors = shared.errors();
    shared.output().finish(|notices| Event::Done {
        huge_pages_kib,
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

/// Runs the tests over one thread's part, round after round, until the rounds are done or the run
/// stops; counts the completed rounds in the thread's state.
fn worker(part: &mut [u64], thread: usize, options: &Options, shared: &Shared) {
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
        state.complete_rounds(round + 1);
    }
}

/// `amount` per second over `over`, rounded up.
fn per_second(amount: u64, over: Duration) -> u64 {
    let millis = over.as_millis();
    if millis == 0 {
        return 0;
    }
    u64::try_from((u128::from(amount) * 1000).div_ceil(millis)).unwrap_or(u64::MAX)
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

    const GIB: u64 = 1 << 30;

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
