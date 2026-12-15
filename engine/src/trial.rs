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

//! The trial mode of the harness (architecture.md, "The harness"): what one trial of the
//! fault-injection campaign of [spike 5](../../docs/internal/research/spikes/07-engine-modules.md)
//! ran, one Mlucas on one CPU at one length for a dwell, through the real supervisor, driver and
//! watchdog, with no rotation (the slice outlasts the dwell) and no restart after a failure (the
//! run stops at its first error). The supervisor's outcome comes with the raw evidence of the
//! process, which a classifier written apart from the supervisor judges again.

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use machine::features::MlucasBuild;
use machine::time::Clock;

use crate::inventory::{Engine, Inventory};
use crate::lock::{self, AcquireError, ActiveRun};
use crate::plan::{FftLength, Mlucas, Plan, Span, Turn, Unavailable, Work};
use crate::safety::Safety;
use crate::supervisor::evidence::{EndedBy, Evidence, Termination};
use crate::supervisor::{
    self, Abort, Bounds, ErrorKind, EventKind, FirstError, RunEvent, Settings, Unit, UnitResult,
};
use crate::test::{CoreOrder, CoreRef, Kind, LoadPattern};

/// The iterations of each radix set, as in the spike.
pub const ITERATIONS: u32 = 1000;

/// One trial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trial {
    /// The Mlucas build.
    pub build: MlucasBuild,
    /// The logical CPU.
    pub cpu: u32,
    /// The FFT length, in K.
    pub kilo: u32,
    /// How long it runs when nothing ends it before.
    pub dwell: Duration,
    /// The load pattern: under one, the trial is one Core by Core turn on its CPU for its dwell.
    pub pattern: LoadPattern,
}

/// What the supervisor made of a trial.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// It ran its dwell with verified work and no error.
    Pass,
    /// A wrong result.
    Fail,
    /// It crashed.
    Crash,
    /// It hung: the watchdog ended it.
    Hang,
    /// Its guard failed: under a load pattern, a switch it could not confirm.
    GuardFailed,
    /// Anything else: it verified nothing, could not start, or another error.
    Other,
}

/// A trial that ran: the supervisor's outcome, the raw evidence, every event, and the watchdog
/// bound in force.
#[derive(Clone, Debug)]
pub struct Ran {
    /// The supervisor's outcome.
    pub outcome: Outcome,
    /// The raw evidence, in order.
    pub evidence: Vec<Evidence>,
    /// The run's events.
    pub events: Vec<RunEvent>,
    /// The watchdog bound of its length.
    pub bound: Duration,
}

/// Why a trial could not run.
#[derive(Debug)]
pub enum TrialError {
    /// The build is not installed.
    Unavailable(Unavailable),
    /// Another run holds the machine.
    Lock(AcquireError),
    /// The run's directory or the supervisor could not be started.
    Start(std::io::Error),
}

impl std::fmt::Display for TrialError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable(reason) => write!(formatter, "{reason}"),
            Self::Lock(error) => write!(formatter, "{error}"),
            Self::Start(error) => write!(formatter, "the trial could not start: {error}"),
        }
    }
}

impl std::error::Error for TrialError {}

impl Trial {
    /// Its plan: All Cores on its one CPU at its one length, for its dwell, or under a load pattern
    /// one Core by Core turn on that CPU for the dwell; the slice is twice the dwell, so no
    /// rotation comes.
    ///
    /// # Errors
    ///
    /// The build is not among the engines of `inventory`.
    pub fn plan(&self, inventory: &Inventory) -> Result<Plan, Unavailable> {
        let engine = Engine::Mlucas(self.build);
        if !inventory.has(engine) {
            return Err(Unavailable::EngineMissing(engine));
        }
        let mlucas = Mlucas {
            build: self.build,
            program: inventory.path(engine),
            lengths: vec![FftLength {
                kilo: self.kilo,
                iterations: ITERATIONS,
            }],
            slice: self.dwell.saturating_mul(2),
        };
        if self.pattern.is_steady() {
            return Ok(Plan {
                kind: Kind::AllCores,
                span: Span::Time(self.dwell),
                work: Work::Mlucas {
                    mlucas,
                    cpus: vec![self.cpu],
                },
            });
        }
        Ok(Plan {
            kind: Kind::CoreByCore,
            span: Span::Rounds(1),
            work: Work::CoreByCore {
                mlucas,
                turns: vec![Turn {
                    // The trial knows no topology: its CPU stands for the core.
                    core: CoreRef {
                        package: 0,
                        core: self.cpu,
                    },
                    cpus: vec![self.cpu],
                }],
                order: CoreOrder::InSequence,
                ranks: None,
                time_on_each_core: self.dwell,
                load: self.pattern,
            },
        })
    }

    /// Runs it with the engines of `inventory` under `guard`, holding the trial locks of its CPU
    /// in `runtime` ([`ActiveRun::acquire_trial`]), and waits for its end.
    ///
    /// # Errors
    ///
    /// [`TrialError`]: the build is missing, another run holds the lock, or the run could not
    /// start.
    pub fn run(
        &self,
        inventory: &Inventory,
        guard: &Path,
        runtime: &Path,
        bounds: Bounds,
        clock: Arc<dyn Clock>,
    ) -> Result<Ran, TrialError> {
        let plan = self.plan(inventory).map_err(TrialError::Unavailable)?;
        // Several trials side by side, as the spike ran them, one per CPU; never beside a run.
        let lock = ActiveRun::acquire_trial(runtime, self.cpu).map_err(TrialError::Lock)?;
        let directory = runtime.join(lock::DIRECTORY).join(format!(
            "trial-{}-cpu{}",
            std::process::id(),
            self.cpu
        ));
        fs::create_dir_all(&directory).map_err(TrialError::Start)?;
        let (sender, received) = mpsc::channel();
        let settings = Settings {
            generation: 1,
            plan,
            guard: guard.to_path_buf(),
            directory: directory.clone(),
            first_error: FirstError::Stop,
            seed: 1,
            bounds,
            safety: Safety::default(),
            evidence: Some(sender),
        };
        let started = supervisor::start(settings, lock, clock, None);
        let handle = match started {
            Ok(handle) => handle,
            Err(error) => {
                let _left = fs::remove_dir_all(&directory);
                return Err(TrialError::Start(error));
            }
        };
        let mut events = Vec::new();
        while let Ok(event) = handle.events().recv() {
            let last = event.kind == EventKind::Finished;
            events.push(event);
            if last {
                break;
            }
        }
        handle.join();
        if let Err(error) = fs::remove_dir_all(&directory) {
            tracing::warn!(%error, "the trial's directory stays");
        }
        let evidence: Vec<Evidence> = received.try_iter().collect();
        Ok(Ran {
            outcome: outcome(&events, &evidence, Unit::Cpu(self.cpu)),
            evidence,
            events,
            bound: bounds.mlucas_watchdog(self.kilo),
        })
    }
}

/// The supervisor's outcome for `unit`: its first error, else how it ended. An abort is the
/// guard's failure only when the unit's own end says its guard failed a switch, which no other
/// cause of [`Abort::GuardFailed`] (a guard that died, an owner that went) does.
#[must_use]
pub fn outcome(events: &[RunEvent], evidence: &[Evidence], unit: Unit) -> Outcome {
    let switch_failed = evidence.iter().any(|evidence| {
        matches!(
            evidence,
            Evidence::Ended {
                unit: ended,
                end: Termination::Exited {
                    by,
                    switch_failed: true,
                    ..
                } | Termination::Signalled {
                    by,
                    switch_failed: true,
                    ..
                },
                ..
            } if *ended == unit && *by != EndedBy::Engine
        )
    });
    let guard_failed = switch_failed
        && events
            .iter()
            .any(|event| event.kind == EventKind::Aborted(Abort::GuardFailed));
    let error = events.iter().find_map(|event| {
        if let EventKind::Error(error) = &event.kind
            && error.unit == unit
        {
            Some(error.kind)
        } else {
            None
        }
    });
    let ended = events.iter().find_map(|event| {
        if let EventKind::Ended {
            unit: ended,
            result,
        } = event.kind
            && ended == unit
        {
            Some(result)
        } else {
            None
        }
    });
    match (error, ended) {
        (Some(ErrorKind::WrongResult), _) => Outcome::Fail,
        (Some(ErrorKind::Crash), _) => Outcome::Crash,
        (Some(ErrorKind::Hang), _) => Outcome::Hang,
        (None, Some(UnitResult::Passed)) => Outcome::Pass,
        (None, Some(UnitResult::Aborted)) if guard_failed => Outcome::GuardFailed,
        (
            Some(ErrorKind::DiagnosticFailure | ErrorKind::Memory | ErrorKind::ReportedByKernel)
            | None,
            _,
        ) => Outcome::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(kind: EventKind) -> RunEvent {
        RunEvent {
            generation: 1,
            at: Duration::ZERO,
            kind,
        }
    }

    fn ended(end: Termination) -> Evidence {
        Evidence::Ended {
            unit: Unit::Cpu(0),
            at: Duration::ZERO,
            end,
        }
    }

    #[test]
    fn only_a_failed_switch_is_the_guard_s_failure() {
        let events = [
            event(EventKind::Aborted(Abort::GuardFailed)),
            event(EventKind::Ended {
                unit: Unit::Cpu(0),
                result: UnitResult::Aborted,
            }),
        ];
        let unit = Unit::Cpu(0);
        // A guard that died, and one whose owner went: no switch failed, so another end.
        assert_eq!(
            outcome(&events, &[ended(Termination::GuardFailed)], unit),
            Outcome::Other
        );
        let owner = Termination::Signalled {
            signal: 9,
            by: EndedBy::Owner,
            switch_failed: false,
        };
        assert_eq!(outcome(&events, &[ended(owner)], unit), Outcome::Other);
        // The unit's own end says its guard failed a switch.
        let switch = Termination::Signalled {
            signal: 9,
            by: EndedBy::Kill,
            switch_failed: true,
        };
        assert_eq!(
            outcome(&events, &[ended(switch)], unit),
            Outcome::GuardFailed
        );
        // Another unit's failed switch is not this one's.
        let other = Evidence::Ended {
            unit: Unit::Cpu(1),
            at: Duration::ZERO,
            end: switch,
        };
        assert_eq!(outcome(&events, &[other], unit), Outcome::Other);
    }
}
