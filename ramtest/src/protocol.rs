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

//! The events the worker writes, one JSON object per line, each with `"event"` and
//! `"version"`.

use std::time::Duration;

use serde::{Serialize, Serializer};

use crate::record::ErrorRecord;

/// The version of the protocol, in every line.
pub const VERSION: u32 = 1;

/// One line of output: the event and the protocol version.
#[derive(Debug, Serialize)]
pub struct Line<'event> {
    #[serde(flatten)]
    event: &'event Event,
    version: u32,
}

impl<'event> Line<'event> {
    /// The line that carries `event`.
    #[must_use]
    pub fn new(event: &'event Event) -> Self {
        Self {
            event,
            version: VERSION,
        }
    }
}

/// An address, written as a hexadecimal string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Address(pub usize);

impl Serialize for Address {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&format_args!("{:#x}", self.0))
    }
}

/// A 64-bit word, written as a hexadecimal string of 16 digits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Word(pub u64);

impl Serialize for Word {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&format_args!("{:#018x}", self.0))
    }
}

/// What a second read of a wrong word gave.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reread {
    /// The same wrong value: the word holds it.
    Same,
    /// The expected value: the first read went wrong, not the word.
    Correct,
    /// Neither.
    Other,
}

/// How a run ended. Independent of the errors: `done` carries both.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    /// Every round asked for ran, or the time limit was reached.
    Complete,
    /// Asked to stop, by the `stop` command or the end of standard input, or nobody reads the
    /// output any more.
    Stopped,
    /// The limit of errors was reached.
    ErrorsLimit,
    /// The system or the worker went into swap.
    Swap,
    /// The memory pressure rose too far above the baseline.
    Pressure,
    /// The fill could not take the memory in time.
    FillTimeout,
    /// A safety reading had no valid value for too long.
    TelemetryLost,
}

/// What the worker is doing before the tests begin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    /// Reading the system before the mapping is touched.
    Baseline,
    /// Taking the memory, step by step.
    Fill,
}

/// Why the fill waits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Pause {
    /// The stall rate is above the baseline by more than the fill limit.
    Pressure,
    /// The next step would leave less available memory than the headroom.
    Available,
    /// `MemAvailable` cannot be read.
    Telemetry,
}

/// A warning that is not an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum NoticeKind {
    /// A line on standard input that is no command.
    UnknownCommand,
    /// `/proc/pressure/memory` cannot be read: the worker runs on the swap rules alone.
    PressureUnavailable,
}

/// Whether the worker reads memory pressure.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PressureState {
    /// `/proc/pressure/memory` is read: the fill is paced by it and the test backs off on it.
    Available,
    /// It could not be read at the start: the fill is paced by `MemAvailable` alone and the
    /// back-off uses the swap rules alone.
    Unavailable,
}

/// The mapping or a part of it, from `start` up to but not including `end`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Range {
    /// The first byte.
    pub start: Address,
    /// One past the last byte.
    pub end: Address,
}

/// Where one worker thread is, in a `progress` line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ThreadProgress {
    /// The running test, `null` before the first.
    pub test: Option<&'static str>,
    /// Its round, counted from 0.
    pub round: u64,
    /// Verification sweeps over all of the thread's words completed so far.
    pub sweeps: u64,
    /// Rounds the thread has completed. Read before `bytes`, so `bytes` always covers them.
    pub rounds: u64,
}

/// One event of the run.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "event", rename_all = "kebab-case")]
pub enum Event {
    /// Once a second while the baseline is taken and the memory is filled.
    Preparing {
        /// Seconds since the worker started.
        seconds: f64,
        /// The baseline or the fill.
        phase: Phase,
        /// Bytes of the mapping made resident so far.
        bytes: u64,
        /// Bytes of the mapping.
        target_bytes: u64,
        /// Bytes locked so far.
        locked_bytes: u64,
        /// Why the fill waits, `null` when it does not.
        paused: Option<Pause>,
    },
    /// The memory is taken and locked as far as allowed: the tests begin.
    Started {
        /// Seconds since the worker started.
        seconds: f64,
        /// Bytes under test.
        bytes: u64,
        /// Worker threads.
        threads: usize,
        /// The tests of a round, in order.
        tests: Vec<&'static str>,
        /// The seed of the random data.
        seed: u64,
        /// The mapping under test.
        mapping: Range,
        /// The part of the mapping each thread tests, by thread.
        thread_ranges: Vec<Range>,
        /// Bytes locked in memory.
        locked_bytes: u64,
        /// The soft `RLIMIT_MEMLOCK` in bytes; `null` when unlimited.
        lock_limit_bytes: Option<u64>,
        /// Whether transparent huge pages were asked for and the kernel took the advice.
        huge_pages_advised: bool,
        /// The worker's `oom_score_adj`, `null` when it could not be set.
        oom_score_adj: Option<i32>,
        /// Whether memory pressure is read.
        pressure: PressureState,
        /// The stall rate before the test, in percent; `null` without pressure readings.
        baseline_stall_percent: Option<f64>,
        /// System swap in use before the test, in KiB; `null` when unreadable.
        baseline_swap_kib: Option<u64>,
        /// The rate at which memory was read back from swap before the test, in KiB per second.
        baseline_swap_in_kib_per_sec: u64,
    },
    /// Once a second while the tests run.
    Progress {
        /// Seconds since the worker started.
        seconds: f64,
        /// Bytes written and read so far.
        bytes: u64,
        /// Bytes per second over the last second.
        rate: u64,
        /// Wrong words so far.
        errors: u64,
        /// The worker's own memory in swap (`VmSwap`), in KiB; `null` when unreadable.
        swap_kib: Option<u64>,
        /// System swap in use (`SwapTotal - SwapFree`), in KiB; `null` when unreadable.
        system_swap_kib: Option<u64>,
        /// System swap (`SwapTotal`), in KiB; `null` when unreadable.
        system_swap_total_kib: Option<u64>,
        /// Memory read back from swap since the test began, in KiB; `null` when unreadable.
        swap_in_kib: Option<u64>,
        /// The stall rate of the system over the last second of the test, in percent; `null`
        /// without pressure readings and during the first second.
        pressure: Option<f64>,
        /// `MemAvailable`, in KiB; `null` when unreadable.
        available_kib: Option<u64>,
        /// The worker's memory in transparent huge pages, in KiB; `null` when unreadable.
        huge_pages_kib: Option<u64>,
        /// Each thread's test, round, sweeps and completed rounds, by thread.
        threads: Vec<ThreadProgress>,
    },
    /// One wrong word, for the first errors up to the detail limit.
    Error {
        /// Seconds since the worker started.
        seconds: f64,
        /// The test that found it.
        test: &'static str,
        /// The thread that found it.
        thread: usize,
        /// The round of that thread.
        round: u64,
        /// The virtual address of the wrong word.
        address: Address,
        /// For a copy test, the address the word was copied from.
        source: Option<Address>,
        /// The value due.
        expected: Word,
        /// The value read.
        actual: Word,
        /// The bits that differ.
        difference: Word,
        /// What a second read gave.
        reread: Word,
        /// The second read compared with the first.
        reread_kind: Reread,
    },
    /// A warning that is not an error.
    Notice {
        /// Seconds since the worker started.
        seconds: f64,
        /// What it is about.
        kind: NoticeKind,
        /// The detail, such as the unknown command, at most [`NOTICE_DETAIL_MAX`] characters.
        detail: String,
    },
    /// The last line.
    Done {
        /// Seconds since the worker started.
        seconds: f64,
        /// The worker's memory in transparent huge pages before the mapping was dropped, in KiB;
        /// `null` when unreadable.
        huge_pages_kib: Option<u64>,
        /// How the run ended.
        reason: Reason,
        /// Wrong words found, all of them.
        errors: u64,
        /// How many of them had an `error` line.
        detailed_errors: u64,
        /// For each bit position that was ever wrong, `[bit, count]`.
        bit_histogram: Vec<[u64; 2]>,
        /// Rounds completed by every thread.
        rounds: u64,
        /// Bytes written and read.
        bytes: u64,
        /// `notice` lines written.
        notices: u64,
    },
}

/// The longest `detail` of a notice, in characters.
pub const NOTICE_DETAIL_MAX: usize = 80;

impl Event {
    /// The `error` event of `record`, found at `at`.
    #[must_use]
    pub fn error(record: &ErrorRecord, at: Duration) -> Self {
        Self::Error {
            seconds: at.as_secs_f64(),
            test: record.test,
            thread: record.thread,
            round: record.round,
            address: Address(record.address),
            source: record.source.map(Address),
            expected: Word(record.expected),
            actual: Word(record.actual),
            difference: Word(record.difference()),
            reread: Word(record.reread),
            reread_kind: record.reread_kind(),
        }
    }

    /// A `notice` of `kind` at `at`, its detail cut to [`NOTICE_DETAIL_MAX`] characters.
    #[must_use]
    pub fn notice(kind: NoticeKind, detail: &str, at: Duration) -> Self {
        Self::Notice {
            seconds: at.as_secs_f64(),
            kind,
            detail: detail.chars().take(NOTICE_DETAIL_MAX).collect(),
        }
    }
}

/// The non-zero entries of a bit histogram, as `[bit, count]` pairs.
#[must_use]
pub fn histogram_pairs(histogram: &[u64; 64]) -> Vec<[u64; 2]> {
    (0u64..)
        .zip(histogram)
        .filter(|&(_, &count)| count > 0)
        .map(|(bit, &count)| [bit, count])
        .collect()
}
