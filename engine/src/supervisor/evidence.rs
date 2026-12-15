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

//! The raw evidence of the engine processes of a run, for the trial mode of the harness
//! (architecture.md, "The harness"): what each process reported, as it was read, what the
//! supervisor asked of it, and how its guard said it ended. Nothing here is judged, so that a
//! classifier written apart from the supervisor can judge the same process from it alone.

use std::time::Duration;

use super::event::Unit;
use super::judge::Asked;
use crate::process::{Cause, Ending, Exit};

/// One piece of evidence, with the time on the run's clock it was seen.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Evidence {
    /// The process runs, and the watchdog bound in force on it.
    Started {
        /// Where.
        unit: Unit,
        /// When it was ready.
        at: Duration,
        /// Its pid.
        pid: u32,
        /// The longest silence the supervisor allows it.
        bound: Duration,
        /// Under a load pattern, its schedule: the silence it is allowed leaves out the idle
        /// windows.
        #[serde(skip_serializing_if = "Option::is_none")]
        pattern: Option<Schedule>,
    },
    /// Under a load pattern, its guard read it stopped after a switch to an idle window. Only
    /// evidence: the line may come late or not at all.
    Idle {
        /// Where.
        unit: Unit,
        /// When the supervisor read the line.
        at: Duration,
        /// When the guard confirmed it, since the schedule's epoch.
        since_epoch: Duration,
    },
    /// Under a load pattern, its guard read it running again after a switch to a load window.
    Load {
        /// Where.
        unit: Unit,
        /// When the supervisor read the line.
        at: Duration,
        /// When the guard confirmed it, since the schedule's epoch.
        since_epoch: Duration,
    },
    /// Bytes of its report (for Mlucas the `-report` FIFO, for the others standard output), as
    /// one read gave them: whole lines or not.
    Report {
        /// Where.
        unit: Unit,
        /// When they were read.
        at: Duration,
        /// The bytes, as text (an invalid sequence replaced).
        text: String,
    },
    /// The supervisor asked it to end.
    Asked {
        /// Where.
        unit: Unit,
        /// When.
        at: Duration,
        /// Why.
        why: Request,
    },
    /// Its guard's terminal outcome.
    Ended {
        /// Where.
        unit: Unit,
        /// When the supervisor learnt it.
        at: Duration,
        /// How.
        end: Termination,
    },
}

/// A load pattern's windows and its epoch on the run's clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Schedule {
    /// The load window.
    pub load: Duration,
    /// The idle window.
    pub idle: Duration,
    /// The epoch, on the run's clock.
    pub epoch: Duration,
}

/// Why the supervisor ended a process.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Request {
    /// The rotation to the next length.
    Rotation,
    /// The scheduled end: in a trial, its dwell.
    Scheduled,
    /// A stop of the whole run.
    Stop,
    /// The watchdog: no valid line within its bound.
    Watchdog,
    /// Lines, but nothing verified within the watchdog bound.
    Unverified,
}

impl From<Asked> for Request {
    fn from(asked: Asked) -> Self {
        match asked {
            Asked::Rotation => Self::Rotation,
            Asked::Scheduled => Self::Scheduled,
            Asked::Stop => Self::Stop,
            Asked::Watchdog => Self::Watchdog,
            Asked::Unverified => Self::Unverified,
        }
    }
}

/// How a guard said its engine ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Termination {
    /// It exited with a code.
    Exited {
        /// The code.
        code: i32,
        /// Who ended it.
        by: EndedBy,
        /// Under a load pattern, a switch its guard could not confirm.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        switch_failed: bool,
    },
    /// A signal ended it.
    Signalled {
        /// The signal.
        signal: i32,
        /// Who ended it.
        by: EndedBy,
        /// Under a load pattern, a switch its guard could not confirm.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        switch_failed: bool,
    },
    /// The guard started no engine.
    NotStarted,
    /// The guard died before it told.
    GuardFailed,
}

/// Who ended an engine, as its guard tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EndedBy {
    /// The engine itself: nothing was asked of the guard before it exited.
    Engine,
    /// The guard's `term`.
    Term,
    /// The guard's `kill`.
    Kill,
    /// The guard's owner went away.
    Owner,
}

impl From<Ending> for Termination {
    fn from(ending: Ending) -> Self {
        match ending {
            Ending::Outcome(outcome) => {
                let by = match outcome.cause {
                    Cause::Engine => EndedBy::Engine,
                    Cause::Term => EndedBy::Term,
                    Cause::Kill => EndedBy::Kill,
                    Cause::Owner => EndedBy::Owner,
                };
                let switch_failed = outcome.switch_failed;
                match outcome.exit {
                    Exit::Code(code) => Self::Exited {
                        code,
                        by,
                        switch_failed,
                    },
                    Exit::Signal(signal) => Self::Signalled {
                        signal,
                        by,
                        switch_failed,
                    },
                }
            }
            Ending::NotStarted(_) => Self::NotStarted,
            Ending::GuardFailed => Self::GuardFailed,
        }
    }
}
