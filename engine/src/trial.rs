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
use crate::plan::{FftLength, Mlucas, Plan, Span, Unavailable, Work};
use crate::safety::Safety;
use crate::supervisor::evidence::Evidence;
use crate::supervisor::{
    self, Bounds, ErrorKind, EventKind, FirstError, RunEvent, Settings, Unit, UnitResult,
};
use crate::test::Kind;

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
    /// Its plan: All Cores on its one CPU at its one length, for its dwell; the slice is twice the
    /// dwell, so no rotation comes.
    ///
    /// # Errors
    ///
    /// The build is not among the engines of `inventory`.
    pub fn plan(&self, inventory: &Inventory) -> Result<Plan, Unavailable> {
        let engine = Engine::Mlucas(self.build);
        if !inventory.has(engine) {
            return Err(Unavailable::EngineMissing(engine));
        }
        Ok(Plan {
            kind: Kind::AllCores,
            span: Span::Time(self.dwell),
            work: Work::Mlucas {
                mlucas: Mlucas {
                    build: self.build,
                    program: inventory.path(engine),
                    lengths: vec![FftLength {
                        kilo: self.kilo,
                        iterations: ITERATIONS,
                    }],
                    slice: self.dwell.saturating_mul(2),
                },
                cpus: vec![self.cpu],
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
        Ok(Ran {
            outcome: outcome(&events, Unit::Cpu(self.cpu)),
            evidence: received.try_iter().collect(),
            events,
            bound: bounds.mlucas_watchdog(self.kilo),
        })
    }
}

/// The supervisor's outcome for `unit`: its first error, else how it ended.
#[must_use]
pub fn outcome(events: &[RunEvent], unit: Unit) -> Outcome {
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
        (
            Some(ErrorKind::DiagnosticFailure | ErrorKind::Memory | ErrorKind::ReportedByKernel)
            | None,
            _,
        ) => Outcome::Other,
    }
}
