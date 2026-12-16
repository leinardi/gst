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
use std::time::Duration;

use engine::cooling::Analysis;
use engine::lock::ActiveRun;
use engine::plan::{FftLength, Mlucas, Plan, Span, Unavailable, Work};
use engine::record::{self, FORMAT, RunInfo, Status};
use engine::safety::Safety;
use engine::sequence::OnFailure;
use engine::session::{self, Environment, LastStepCooling, Planned, StartError, Stop, StopRequest};
use engine::state::{Layout, RunState, Setup, StepSetup, StepState, Verdict};
use engine::supervisor::{Bounds, EventKind, FirstError, RunEvent, StopReason, Unit};
use engine::test::{Kind, SettleSensor};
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
const GUARD: &str = env!("CARGO_BIN_EXE_cautes-engine-guard");
/// The machine ID the environment of these runs gives: kept in each record's `private.json`.
const MACHINE: &str = "0123456789abcdef0123456789abcdef";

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
            machine: Some(MACHINE.to_owned()),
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
        private: engine::record::RunPrivate::default(),
        reported_limit: None,
        info: RunInfo {
            definition: None,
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
            sensors: None,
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
    let ended = session::run(&planned, &bench.environment(), &Stop::new(), |event| {
        events.push(event.clone());
    })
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
    // The supervisor's own order of events: the live state and the replayed record agree on the
    // cores a retest tests, found in the crashed step.
    let mut live = RunState::new(planned.info.setup.clone());
    for event in &events {
        live.apply(event);
    }
    assert!(!live.affected_cores().is_empty());
    assert_eq!(live.affected_cores(), loaded.state.affected_cores());
    assert_eq!(live.affected_step(), Some(2));
    assert_eq!(loaded.state.affected_step(), Some(2));
    // The machine's ID is kept for a retest, in private.json only.
    assert_eq!(
        record::private(&ended.directory).and_then(|kept| kept.machine),
        Some(MACHINE.to_owned())
    );
    assert!(
        !fs::read_to_string(ended.directory.join(record::RUN))
            .must()
            .contains(MACHINE)
    );
    // The steps' directories are gone; the locks stay for the next run.
    let left: Vec<_> = fs::read_dir(bench.path("runtime").join("cautes"))
        .must()
        .map(|entry| entry.must().file_name())
        .filter(|name| name.to_string_lossy().starts_with("run-"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

/// A run killed before its end leaves its steps' directories behind. In a Flatpak sandbox the next
/// run has the same process ID, so a leftover can be named as its own step's directory, with the
/// engine's directory already in it: the run removes every leftover and runs.
#[test]
fn the_directories_a_killed_run_left_are_removed_and_the_next_run_runs() {
    let bench = Bench::new();
    let cautes = bench.path("runtime").join("cautes");
    for leftover in [
        format!("run-{}-1/mlucas-0", std::process::id()),
        "run-99999-2/mlucas-3".to_owned(),
    ] {
        fs::create_dir_all(cautes.join(leftover)).must();
    }
    let planned = planned(vec![Ok(
        bench.plan("run", Span::Time(Duration::from_secs(2)))
    )]);
    let ended = session::run(&planned, &bench.environment(), &Stop::new(), |_| {}).must();
    assert_eq!(
        ended.outcome.map(|outcome| outcome.verdict),
        Some(Verdict::Passed)
    );
    let left: Vec<_> = fs::read_dir(&cautes)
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
    let stop = Stop::new();
    let mut generations = Vec::new();
    let ended = session::run(&planned, &bench.environment(), &stop, |event| {
        if matches!(event.kind, EventKind::Verified { .. }) {
            stop.request(StopRequest::User);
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
    let result = session::run(&planned, &bench.environment(), &Stop::new(), |_| {});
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
    let result = session::run(&planned, &bench.environment(), &Stop::new(), |_| {});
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
    let stop = Stop::new();
    let mut refused = Vec::new();
    let ended = session::run(&planned, &bench.environment(), &stop, |event| {
        if event.kind == EventKind::Finished && event.generation == 1 {
            // The first step is over: no other run may start, and the stop comes before the
            // second step starts.
            refused.push(ActiveRun::acquire(&runtime).is_err());
            stop.request(StopRequest::User);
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
#[test]
fn the_first_stop_request_wins() {
    let stop = Stop::new();
    assert_eq!(stop.requested(), None);
    assert!(stop.request(StopRequest::Quit));
    assert!(!stop.request(StopRequest::User));
    assert!(!stop.request(StopRequest::WindowClosed));
    assert_eq!(stop.requested(), Some(StopRequest::Quit));
}

/// The stop reasons a run of `planned` logged when `request` came at its first verified report,
/// or, with `between`, when its first step finished.
fn stopped_by(request: StopRequest, between: bool) -> (Vec<StopReason>, Verdict) {
    let bench = Bench::new();
    let planned = planned(vec![
        Ok(bench.plan("run", Span::Time(Duration::from_secs(2)))),
        Ok(bench.plan("run", Span::UntilStopped)),
    ]);
    let stop = Stop::new();
    let mut reasons = Vec::new();
    let ended = session::run(&planned, &bench.environment(), &stop, |event| {
        let now = if between {
            event.kind == EventKind::Finished && event.generation == 1
        } else {
            matches!(event.kind, EventKind::Verified { .. })
        };
        if now {
            stop.request(request);
            // A later request changes nothing.
            stop.request(StopRequest::User);
        }
        if let EventKind::Stopping(reason) = event.kind {
            reasons.push(reason);
        }
    })
    .must();
    let verdict = ended.outcome.must().verdict;
    let loaded = record::load(&ended.directory).must();
    assert_eq!(
        loaded.state.outcome().map(|outcome| &outcome.verdict),
        Some(&verdict)
    );
    (reasons, verdict)
}

#[test]
fn a_closed_window_and_a_quit_log_their_own_stops() {
    for between in [false, true] {
        for (request, reason) in [
            (StopRequest::WindowClosed, StopReason::WindowClosed),
            (StopRequest::Quit, StopReason::Quit),
            (StopRequest::User, StopReason::User),
        ] {
            let (reasons, verdict) = stopped_by(request, between);
            assert_eq!(reasons, [reason], "{request:?}, between steps: {between}");
            assert_eq!(verdict, Verdict::Stopped);
        }
    }
}

#[test]
fn cooling_as_the_last_step_of_a_sequence_gives_its_result() {
    let bench = Bench::new();
    let two_seconds = Duration::from_secs(2);
    let settle = Span::Settle {
        maximum: two_seconds,
        sensor: SettleSensor::Automatic,
    };
    let sequence = planned(vec![
        Ok(bench.plan("run", Span::Time(two_seconds))),
        Err(Unavailable::NoMlucasBuild),
        Ok(bench.plan("run", settle)),
    ]);
    let mut cooling = LastStepCooling::of(&sequence, None).must();
    let mut direct = Analysis::new(Vec::new(), None, two_seconds);
    let ended = session::run(&sequence, &bench.environment(), &Stop::new(), |event| {
        cooling.observe(event);
        if event.generation == 2 {
            direct.observe(event);
        }
    })
    .must();
    assert_eq!(ended.outcome.must().verdict, Verdict::Passed);
    let result = cooling.result().must();
    assert_eq!(Some(result), direct.result());
    // A sequence whose last step is not Cooling has no cooling result.
    let not_last = planned(vec![
        Ok(bench.plan(
            "run",
            Span::Settle {
                maximum: two_seconds,
                sensor: SettleSensor::Automatic,
            },
        )),
        Ok(bench.plan("run", Span::Time(two_seconds))),
    ]);
    assert!(LastStepCooling::of(&not_last, None).is_none());
}
#[test]
fn the_self_tests_of_each_cpu_replay_from_the_record() {
    let bench = Bench::new();
    let two_seconds = Span::Time(Duration::from_secs(2));
    let planned = planned(vec![
        Ok(bench.plan("run", two_seconds.clone())),
        Ok(bench.plan("run", two_seconds)),
    ]);
    let mut verified = BTreeMap::<u64, u64>::new();
    let ended = session::run(&planned, &bench.environment(), &Stop::new(), |event| {
        if event.kind == (EventKind::Verified { unit: Unit::Cpu(0) }) {
            *verified.entry(event.generation).or_default() += 1;
        }
    })
    .must();
    assert_eq!(ended.outcome.must().verdict, Verdict::Passed);
    let last = verified.get(&2).copied().must();
    assert!(
        last > 0 && verified.get(&1).copied().must() > 0,
        "{verified:?}"
    );
    let loaded = record::load(&ended.directory).must();
    // The step that ran last, counted on its own.
    assert_eq!(loaded.state.self_tests(0).must().count, last);
    assert_eq!(loaded.state.self_tests(1), None);
}
