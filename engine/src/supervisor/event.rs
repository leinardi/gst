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

//! What a run reports: [`RunEvent`]s, each tagged with the run's generation and the time on the
//! run's clock. [`crate::state::RunState`] turns them into what the interface shows. The supervisor
//! emits every kind but [`EventKind::Interrupted`], which the record's loader adds to a record
//! without an end.

use std::time::Duration;

use machine::sampler::Sample;

use crate::cooling::Settled;
use crate::driver::ramtest::MemoryError;
use crate::test::{CoreRef, LoadPattern, Pattern};

/// What a turn under a load pattern did: the pattern, and how many idle windows of the schedule
/// every thread of the core was confirmed paused in (docs/architecture.md, "Load pattern"). It
/// counts windows, never a time: inside a window the timing is best effort.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LoadIdle {
    /// The pattern.
    pub pattern: LoadPattern,
    /// The idle windows in which every thread of the core was confirmed paused.
    pub pauses: u64,
}

/// One thing that happened in a run.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RunEvent {
    /// The run it belongs to: events of an earlier run are told apart by it.
    pub generation: u64,
    /// When, on the run's clock.
    pub at: Duration,
    /// What.
    pub kind: EventKind,
}

/// What a [`RunEvent`] says.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    /// The run began: the locks are held and the first engines are being started.
    Started,
    /// A sample of the machine: never in the journal (the record writes it to `samples.csv`).
    #[serde(skip)]
    Sample(Box<Sample>),
    /// An engine process started on a unit.
    EngineStarted {
        /// Where.
        unit: Unit,
        /// Its pid.
        pid: u32,
        /// For Mlucas, the FFT length in K.
        fft_kilo: Option<u32>,
    },
    /// Verified work on a unit: a passed radix set, a passed diagnostic test, a memory second.
    Verified {
        /// Where.
        unit: Unit,
    },
    /// A Core by Core turn began.
    TurnStarted {
        /// The round, from 0.
        round: u64,
        /// The core.
        core: CoreRef,
        /// Its logical CPUs under test.
        cpus: Vec<u32>,
    },
    /// A Core by Core turn is over: every engine of it has ended.
    TurnEnded {
        /// The round, from 0.
        round: u64,
        /// The core.
        core: CoreRef,
        /// Its logical CPUs under test.
        cpus: Vec<u32>,
        /// Whether it ran its whole time (or to the run's scheduled end), not cut by a stop or
        /// an abort.
        completed: bool,
        /// Under a load pattern, the pattern and the pauses of the core: none under "Steady" (and
        /// in a record from before the pattern).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        load: Option<LoadIdle>,
    },
    /// The memory worker is taking its memory.
    MemoryPreparing {
        /// Bytes taken so far.
        bytes: u64,
        /// Bytes it is taking.
        target_bytes: u64,
    },
    /// The memory worker took its memory and starts its tests.
    MemoryTaken {
        /// Bytes taken.
        bytes: u64,
        /// Bytes of them locked in place.
        locked_bytes: u64,
    },
    /// The memory worker's progress. The fields after `errors` came later: a record written
    /// before them loads with none.
    MemoryProgress {
        /// Bytes moved so far.
        bytes: u64,
        /// Bytes per second.
        rate: u64,
        /// Wrong words so far.
        errors: u64,
        /// The pattern test of the slowest thread; none before the first.
        #[serde(default)]
        test: Option<Pattern>,
        /// The round the slowest thread is in, from 0: never a finished round (a thread can end
        /// its only round still reporting round 0), which [`EventKind::MemoryRound`] says.
        #[serde(default)]
        round: Option<u64>,
        /// System swap in use, in KiB.
        #[serde(default)]
        swap_used_kib: Option<u64>,
        /// System swap, in KiB.
        #[serde(default)]
        swap_total_kib: Option<u64>,
        /// The stall rate of the system over the last second, in percent.
        #[serde(default)]
        pressure: Option<f64>,
        /// Memory available (`MemAvailable`), in KiB.
        #[serde(default)]
        available_kib: Option<u64>,
    },
    /// The memory worker's rounds from `first` to `last` (from 1) are finished: every thread
    /// completed them. One event per report, whatever the number of rounds it covers.
    MemoryRound {
        /// The first, from 1.
        first: u64,
        /// The last.
        last: u64,
    },
    /// An error.
    Error(RunError),
    /// A unit is done, with its result.
    Ended {
        /// Which.
        unit: Unit,
        /// How.
        result: UnitResult,
    },
    /// The run is ending: every engine is being asked to stop.
    Stopping(StopReason),
    /// The run cannot go on; its engines are being stopped.
    Aborted(Abort),
    /// The processor throttled, by the kernel's count, for this long: an episode of samples whose
    /// throttle time rose, reported when it ends.
    Throttled {
        /// How long.
        duration: Duration,
    },
    /// The temperatures of a Cooling test settled: its scheduled end.
    Settled(Settled),
    /// A laptop switched to battery while "Stop When Switched to Battery" is off: the run goes on.
    SwitchedToBattery,
    /// Every engine has ended and been reaped: the last event of a run.
    Finished,
    /// The record ends here without an end: the machine froze or restarted. Never emitted by a
    /// live run; the record's loader adds it at the time of the record's last line.
    Interrupted,
    /// The self-tests each CPU completed in the step that ends: never emitted by the supervisor.
    /// The recorder writes it before the step's `Finished`, from the `Verified` reports it does
    /// not journal, so that a record replays the counts the live state had.
    SelfTests(Vec<CpuSelfTests>),
}

/// The self-tests one CPU completed in a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CpuSelfTests {
    /// The CPU.
    pub cpu: u32,
    /// How many.
    pub count: u64,
    /// The time into the run of the last one.
    pub last: Duration,
}

/// What an engine works on.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    /// A logical CPU under Mlucas.
    Cpu(u32),
    /// OpenDCDiag, on its CPUs.
    Diagnostic,
    /// The memory worker.
    Memory,
    /// The machine as a whole: the errors the kernel counted (EDAC, machine checks, deferred
    /// errors), which no engine owns.
    Machine,
}

/// How a unit ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnitResult {
    /// It did all its scheduled work, verified, with no error.
    Passed,
    /// It had an error.
    Failed,
    /// It was stopped before its scheduled end, with no error: never a pass.
    NoErrorsBeforeStop,
    /// It ended by itself with no error but proved nothing (every diagnostic test skipped).
    NothingVerified,
    /// It could not run to its end: an engine that did not start, a supervisor process that
    /// failed, a worker that backed off.
    Aborted,
}

/// An error of a unit.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RunError {
    /// Its kind.
    pub kind: ErrorKind,
    /// Where.
    pub unit: Unit,
    /// What the engine or the kernel said about it.
    pub detail: ErrorDetail,
    /// For a crash or a hang, the last text the engine printed, at most 4 KiB.
    pub output: Option<String>,
    /// The package temperature of the last sample before it, in millidegrees Celsius: the
    /// supervisor stamps it, so that a record replays it without the samples.
    pub temperature: Option<i64>,
    /// The clock of its CPU in that sample, in kHz, for an error on one CPU; stamped the same way.
    pub clock_khz: Option<u64>,
}

/// The kinds of error (ui.md: "wrong result", "worker crashed", "worker hung", "diagnostic test
/// failed", memory errors, kernel reports).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// A computation came out wrong.
    WrongResult,
    /// The engine died, or exited when it should not have: "worker crashed".
    Crash,
    /// The engine stopped answering: "worker hung".
    Hang,
    /// A diagnostic test failed.
    DiagnosticFailure,
    /// A wrong word in memory.
    Memory,
    /// The kernel counted an error.
    ReportedByKernel,
}

/// The details of an error.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorDetail {
    /// Nothing more.
    None,
    /// Mlucas's error code, such as `ERR_CARRY`.
    Code(String),
    /// The signal that ended the engine.
    Signal(i32),
    /// The status it exited with, outside its documented ones.
    Exit(i32),
    /// The failed diagnostic test and the CPUs it failed on.
    Diagnostic {
        /// The test.
        test: String,
        /// The logical CPUs.
        cpus: Vec<u32>,
    },
    /// A wrong word.
    Memory(Box<MemoryError>),
    /// A kernel counter that rose, and by how much.
    Kernel {
        /// The counter: `edac mc0 corrected`, `machine check`, `deferred error`.
        counter: String,
        /// The rise.
        by: u64,
    },
}

/// Why a run stops before its scheduled end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    /// The user stopped it: "Stop requested by you".
    User,
    /// The user closed the window and chose to stop the run.
    WindowClosed,
    /// The user quit Cautes during the run.
    Quit,
    /// A safety stop.
    Safety(SafetyStop),
    /// The first error, with "stop at the first error".
    FirstError,
}

/// The safety stops.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafetyStop {
    /// The processor reached the limit in force.
    Temperature {
        /// The temperature it reached, in millidegrees Celsius.
        reached: i64,
        /// The limit in force.
        limit: crate::safety::Limit,
    },
    /// A laptop switched to battery.
    Battery,
    /// Memory ran short.
    ShortOfMemory,
}

/// Why a run cannot go on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Abort {
    /// An engine could not be started: "The engine could not be started".
    NotStarted,
    /// A guard died before the end of its engine: "The engine's supervisor process failed".
    GuardFailed,
    /// The memory worker backed off: "Short of Memory".
    ShortOfMemory,
    /// The memory worker wrote a valid end and then did not exit as it says.
    WorkerEnd,
}
