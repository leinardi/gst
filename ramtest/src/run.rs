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

//! A run: the mapping, one thread per part of it running the tests round after round, and a
//! monitor that reports once a second and decides when the run ends.

use std::io;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use crate::cli::{HugePages, Locking, Options, Size};
use crate::clock::Clock;
use crate::output::Output;
use crate::patterns::{self, BLOCK};
use crate::protocol::{self, Address, Event, Range, Reason};
use crate::record::{Ctx, Shared};
use crate::region::Region;
use crate::system::SystemSource;

const KIB: u64 = 1 << 10;
const GIB: u64 = 1 << 30;

/// How often the monitor looks at the threads and the stop conditions.
const TICK: Duration = Duration::from_millis(50);
/// Ticks between two `progress` lines: one second.
const TICKS_PER_PROGRESS: u32 = 20;
/// `progress` lines between two readings of the huge pages: walking the page tables of a large
/// mapping is not free.
const HUGE_PAGES_EVERY: u64 = 5;

/// The exit status of the worker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// No error was found.
    Passed = 0,
    /// Errors were found.
    Errors = 1,
    /// Nothing was tested.
    CouldNotStart = 2,
    /// The worker backed off for swap or memory pressure.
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
    /// A reading the size depends on is missing.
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
}

/// How much to test when the user did not say: what is available, less a reserve for the rest of
/// the system (a tenth of the memory, at least 1 GiB), so that the test does not push the
/// machine into swap.
#[must_use]
pub fn auto_bytes(available_kib: u64, total_kib: u64) -> u64 {
    let reserve_kib = (total_kib / 10).max(GIB / KIB);
    available_kib.saturating_sub(reserve_kib) * KIB
}

/// Runs the tests as `options` say, writing the events to `output`.
///
/// # Errors
///
/// [`StartError`] when nothing could be tested: no event has been written then.
pub fn run(
    options: &Options,
    system: &dyn SystemSource,
    clock: Box<dyn Clock>,
    output: Output,
) -> Result<Status, StartError> {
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
    let huge_pages = options.huge_pages == HugePages::Ask && region.advise_huge_pages().is_ok();
    let locked_bytes = match options.locking {
        Locking::Try if region.lock().is_ok() => region.bytes() as u64,
        Locking::Try | Locking::Skip => 0,
    };

    let shared = Shared::new(options.error_details, clock, output);
    shared.output().emit(&Event::Started {
        bytes: region.bytes() as u64,
        threads,
        tests: options.tests.iter().map(|test| test.name).collect(),
        seed: options.seed,
        mapping: Range {
            start: Address(region.start()),
            end: Address(region.start() + region.bytes()),
        },
        locked_bytes,
        huge_pages,
        oom_score_adj,
    });

    let rounds: Vec<AtomicU64> = (0..threads).map(|_| AtomicU64::new(0)).collect();
    let finished = AtomicUsize::new(0);
    let reason = thread::scope(|scope| {
        let parts = region.as_mut_slice().chunks_exact_mut(words_per_thread);
        for (thread, part) in parts.enumerate() {
            let (shared, finished, rounds) = (&shared, &finished, &rounds[thread]);
            scope.spawn(move || {
                worker(part, thread, options, shared, rounds);
                finished.fetch_add(1, Ordering::Release);
            });
        }
        let reason = monitor(options, system, &shared, &finished);
        shared.request_stop();
        reason
    });
    drop(region);

    let errors = shared.errors();
    shared.output().emit(&Event::Done {
        reason,
        seconds: shared.clock().now().as_secs_f64(),
        errors,
        bit_histogram: protocol::histogram_pairs(&shared.bit_histogram()),
        rounds: rounds
            .iter()
            .map(|done| done.load(Ordering::Acquire))
            .min()
            .unwrap_or(0),
        bytes: shared.bytes_done(),
    });
    Ok(status(reason, errors))
}

/// The exit status of a run that ended for `reason` with `errors` found: errors first, whatever
/// the reason.
#[must_use]
pub fn status(reason: Reason, errors: u64) -> Status {
    match reason {
        _ if errors > 0 => Status::Errors,
        Reason::Swap | Reason::Pressure => Status::BackedOff,
        Reason::Complete | Reason::Stopped | Reason::ErrorsLimit => Status::Passed,
    }
}

/// Runs the tests over one thread's part, round after round, until the rounds are done or the run
/// stops; counts the completed rounds in `rounds`.
fn worker(part: &mut [u64], thread: usize, options: &Options, shared: &Shared, rounds: &AtomicU64) {
    for round in 0.. {
        if options.rounds.is_some_and(|limit| round >= limit) {
            return;
        }
        for (index, test) in (0u64..).zip(&options.tests) {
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
    let mut last = (clock.now(), shared.bytes_done());
    let mut huge_pages_kib = 0;
    for second in 0u64.. {
        for _ in 0..TICKS_PER_PROGRESS {
            if finished.load(Ordering::Acquire) == options.threads.get() {
                return Reason::Complete;
            }
            if shared.output().is_broken() {
                return Reason::Stopped;
            }
            clock.sleep(TICK);
        }
        let now = (clock.now(), shared.bytes_done());
        let rate = rate(now.1 - last.1, now.0.saturating_sub(last.0));
        last = now;
        if second % HUGE_PAGES_EVERY == 0 {
            huge_pages_kib = system.own_huge_pages_kib().unwrap_or(0);
        }
        let swap_kib = system.own_swap_kib().unwrap_or(0);
        let pressure = system.pressure_avg10().unwrap_or(0.0);
        shared.output().emit(&Event::Progress {
            seconds: now.0.as_secs_f64(),
            bytes: now.1,
            rate,
            errors: shared.errors(),
            swap_kib,
            pressure,
            available_kib: system.meminfo_kib("MemAvailable").unwrap_or(0),
            huge_pages_kib,
        });
        if shared.errors() >= options.max_errors {
            return Reason::ErrorsLimit;
        }
        if swap_kib > options.max_swap_kib {
            return Reason::Swap;
        }
        if pressure > options.max_pressure {
            return Reason::Pressure;
        }
        if options.time_limit.is_some_and(|limit| now.0 >= limit) {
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
        ] {
            assert_eq!(status(reason, 1), Status::Errors, "{reason:?}");
        }
        assert_eq!(status(Reason::Swap, 0), Status::BackedOff);
        assert_eq!(status(Reason::Pressure, 0), Status::BackedOff);
        assert_eq!(status(Reason::Complete, 0), Status::Passed);
    }

    #[test]
    fn the_rate_is_per_second() {
        assert_eq!(rate(GIB, Duration::from_millis(500)), 2 * GIB);
        assert_eq!(rate(GIB, Duration::ZERO), 0);
    }
}
