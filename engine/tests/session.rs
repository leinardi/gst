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

//! A run through `engine::session` with fake engines: a sequence's steps go into one record
//! that replays to the verdict the run reported, a step not available here is skipped, a stop
//! ends the run and its sequence, and a run with nothing to run is refused before any record.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use engine::lock::ActiveRun;
use engine::plan::{FftLength, Mlucas, Plan, Span, Unavailable, Work};
use engine::record::{self, FORMAT, RunInfo, Status};
use engine::safety::Safety;
use engine::sequence::OnFailure;
use engine::session::{self, Environment, Planned, StartError};
use engine::state::{Layout, Setup, StepSetup, StepState, Verdict};
use engine::supervisor::{Bounds, EventKind, FirstError, RunEvent};
use engine::test::Kind;
use machine::features::MlucasBuild;
use machine::sampler::Source;
use machine::sensors::Sensors;
use machine::time::SystemClock;
use machine::{Reading, Reason};

/// Unwrapping in the helpers as in the tests: a failure is the test's failure.
trait Must<T> {
    fn must(self) -> T;
}

impl<T, E: std::fmt::Debug> Must<T> for Result<T, E> {
    fn must(self) -> T {
        self.unwrap_or_else(|error| panic!("{error:?}"))
    }
}

impl<T> Must<T> for Option<T> {
    fn must(self) -> T {
        self.unwrap_or_else(|| panic!("nothing there"))
    }
}

const FAKE: &str = env!("CARGO_BIN_EXE_fake-engine");
const GUARD: &str = env!("CARGO_BIN_EXE_gst-engine-guard");

const BOUNDS: Bounds = Bounds {
    startup: Duration::from_secs(10),
    grace: Duration::from_secs(2),
    worker_stop: Duration::from_secs(1),
    worker_silence: Duration::from_secs(2),
    diagnostic_allowance: Duration::from_secs(3),
    diagnostic_test: Duration::from_secs(4),
    mlucas: [Duration::from_secs(2); 3],
};

struct Bench {
    directory: tempfile::TempDir,
}

impl Bench {
    fn new() -> Self {
        let directory = tempfile::tempdir().must();
        for name in ["runtime", "bin", "runs"] {
            fs::create_dir(directory.path().join(name)).must();
        }
        Self { directory }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.directory.path().join(name)
    }

    /// All Cores on CPU 0 with the fake Mlucas running `script`, for `span`.
    fn plan(&self, script: &str, span: Span) -> Plan {
        let program = self.path("bin").join(format!("mlucas-{script}"));
        fs::write(
            &program,
            format!(
                "#!/bin/sh\nexec '{FAKE}' --fake-driver mlucas --fake-script {script} \"$@\"\n"
            ),
        )
        .must();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).must();
        Plan {
            kind: Kind::AllCores,
            span,
            work: Work::Mlucas {
                mlucas: Mlucas {
                    build: MlucasBuild::Sse2,
                    program,
                    lengths: vec![FftLength {
                        kilo: 64,
                        iterations: 100,
                    }],
                    slice: Duration::from_secs(60),
                },
                cpus: vec![0],
            },
        }
    }

    fn environment(&self) -> Environment {
        Environment {
            guard: PathBuf::from(GUARD),
            runtime: self.path("runtime"),
            runs: self.path("runs"),
            bounds: BOUNDS,
            clock: Arc::new(SystemClock::new()),
            sources: Box::new(|| {
                vec![Source::sensors(|| Sensors {
                    devices: Reading::NoValue(Reason::NotSampled),
                })]
            }),
        }
    }
}

/// A run of `plans` (an `Err` is a step not available here) that goes on after a failed step.
fn planned(plans: Vec<Result<Plan, Unavailable>>) -> Planned {
    let steps = plans
        .iter()
        .map(|plan| StepSetup {
            kind: Kind::AllCores,
            layout: plan
                .as_ref()
                .ok()
                .map(|plan| Layout::of(plan, std::collections::BTreeSet::new())),
        })
        .collect();
    Planned {
        info: RunInfo {
            origin: None,
            format: FORMAT,
            title: "Steps".to_owned(),
            setup: Setup {
                steps,
                on_failure: OnFailure::GoOn,
                cpus: vec![0],
                cores: BTreeMap::new(),
            },
            safety: Safety::default(),
            first_error: FirstError::GoOn,
            started_unix_ms: 1_764_000_000_000,
            versions: BTreeMap::new(),
            snapshot: serde_json::Value::Null,
        },
        plans,
    }
}

#[test]
fn a_sequence_runs_its_steps_into_one_record_that_replays_to_its_verdict() {
    let bench = Bench::new();
    let two_seconds = Span::Time(Duration::from_secs(2));
    let planned = planned(vec![
        Ok(bench.plan("run", two_seconds.clone())),
        Err(Unavailable::NoMlucasBuild),
        Ok(bench.plan("crash", two_seconds)),
    ]);
    let mut events: Vec<RunEvent> = Vec::new();
    let ended = session::run(
        &planned,
        &bench.environment(),
        &AtomicBool::new(false),
        |event| events.push(event.clone()),
    )
    .must();
    let started: Vec<u64> = events
        .iter()
        .filter(|event| event.kind == EventKind::Started)
        .map(|event| event.generation)
        .collect();
    assert_eq!(started, [1, 2]);
    let outcome = ended.outcome.clone().must();
    assert_eq!(outcome.verdict, Verdict::Failed);
    assert_eq!((outcome.steps_ran, outcome.steps_skipped), (2, 1));
    assert_eq!(ended.saved.as_ref(), Ok(&outcome));
    let loaded = record::load(&ended.directory).must();
    let Status::Ended(result) = &loaded.status else {
        panic!("{:?}", loaded.status);
    };
    assert_eq!(result.outcome, outcome);
    assert_eq!(loaded.state.outcome(), Some(&outcome));
    assert_eq!(
        loaded.state.steps(),
        [
            StepState::Ended(Verdict::Passed),
            StepState::Skipped,
            StepState::Ended(Verdict::Failed),
        ]
    );
    // The steps' directories are gone; the locks stay for the next run.
    let left: Vec<_> = fs::read_dir(bench.path("runtime").join("gst"))
        .must()
        .map(|entry| entry.must().file_name())
        .filter(|name| name.to_string_lossy().starts_with("run-"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn a_stop_ends_the_run_and_its_sequence() {
    let bench = Bench::new();
    let planned = planned(vec![
        Ok(bench.plan("run", Span::UntilStopped)),
        Ok(bench.plan("run", Span::UntilStopped)),
    ]);
    let stop = AtomicBool::new(false);
    let mut generations = Vec::new();
    let ended = session::run(&planned, &bench.environment(), &stop, |event| {
        if matches!(event.kind, EventKind::Verified { .. }) {
            stop.store(true, Ordering::Release);
        }
        generations.push(event.generation);
    })
    .must();
    assert_eq!(
        ended.outcome.map(|outcome| outcome.verdict),
        Some(Verdict::Stopped)
    );
    assert!(generations.iter().all(|generation| *generation == 1));
}

#[test]
fn nothing_to_run_is_refused_before_any_record() {
    let bench = Bench::new();
    let planned = planned(vec![Err(Unavailable::DiagnosticNotX86)]);
    let result = session::run(
        &planned,
        &bench.environment(),
        &AtomicBool::new(false),
        |_| {},
    );
    assert!(matches!(
        result,
        Err(StartError::Refused(Unavailable::DiagnosticNotX86))
    ));
    assert_eq!(fs::read_dir(bench.path("runs")).must().count(), 0);
}

#[test]
fn a_refused_lock_leaves_no_record() {
    let bench = Bench::new();
    let planned = planned(vec![Ok(
        bench.plan("run", Span::Time(Duration::from_secs(2)))
    )]);
    let other = ActiveRun::acquire(&bench.path("runtime")).must();
    let result = session::run(
        &planned,
        &bench.environment(),
        &AtomicBool::new(false),
        |_| {},
    );
    assert!(matches!(result, Err(StartError::Lock(_))), "{result:?}");
    assert_eq!(fs::read_dir(bench.path("runs")).must().count(), 0);
    drop(other);
}

#[test]
fn a_sequence_holds_the_lock_between_its_steps_and_a_stop_there_ends_it_stopped() {
    let bench = Bench::new();
    let two_seconds = Span::Time(Duration::from_secs(2));
    let planned = planned(vec![
        Ok(bench.plan("run", two_seconds.clone())),
        Ok(bench.plan("run", two_seconds.clone())),
        Ok(bench.plan("run", two_seconds)),
    ]);
    let runtime = bench.path("runtime");
    let stop = AtomicBool::new(false);
    let mut refused = Vec::new();
    let ended = session::run(&planned, &bench.environment(), &stop, |event| {
        if event.kind == EventKind::Finished && event.generation == 1 {
            // The first step is over: no other run may start, and the stop comes before the
            // second step starts.
            refused.push(ActiveRun::acquire(&runtime).is_err());
            stop.store(true, Ordering::Release);
        }
    })
    .must();
    assert_eq!(refused, [true]);
    let outcome = ended.outcome.clone().must();
    assert_eq!(outcome.verdict, Verdict::Stopped);
    assert_eq!(ended.saved.as_ref(), Ok(&outcome));
    let loaded = record::load(&ended.directory).must();
    assert_eq!(loaded.state.outcome(), Some(&outcome));
    assert_eq!(
        loaded.state.steps(),
        [
            StepState::Ended(Verdict::Passed),
            StepState::Ended(Verdict::Stopped),
            StepState::Waiting,
        ]
    );
    // The run is over: the lock is free.
    drop(ActiveRun::acquire(&runtime).must());
}
