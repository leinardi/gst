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

//! The supervisor with fake engines (`engine/src/bin/fake-engine.rs`): every script under every
//! driver ends as the termination table says, stops end within their bounds, the kernel's
//! counters become errors, and the locks keep one run per lock domain.

#![expect(
    clippy::wildcard_enum_match_arm,
    reason = "the tests pick one kind of event out of a run's stream; a new kind is no case of theirs"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use engine::cooling::Settled;
use engine::lock::{AcquireError, ActiveRun, Refused};
use engine::plan::{FftLength, Memory, Mlucas, Plan, Span, Turn, Work};
use engine::safety::{Limit, LimitSource, Safety, TemperaturePreference, limit_in_force};
use engine::sequence::OnFailure;
use engine::state::{
    AbortReason, CpuState, Layout, LogKind, Phase, RunState, Setup, StepSetup, Then, Verdict,
};
use engine::supervisor::{
    self, Bounds, Command, ErrorDetail, ErrorKind, EventKind, FirstError, Handle, RunEvent,
    SafetyStop, Settings, StopReason, Unit, UnitResult,
};
use engine::test::{CoreOrder, CoreRef, Kind, LoadPattern, Pattern, Patterns, SettleSensor};
use machine::counters::{Counters, Interrupts, Throttle};
use machine::features::MlucasBuild;
use machine::power::{Power, PowerSupply};
use machine::sampler::Sample;
use machine::sensors::{Channel, ChannelKind, SensorDevice, SensorId, Sensors};
use machine::time::{Clock, FakeClock, SystemClock};
use machine::{Reading, Reason};

const FAKE: &str = env!("CARGO_BIN_EXE_fake-engine");
const GUARD: &str = env!("CARGO_BIN_EXE_cautes-engine-guard");

/// How long the test waits for any one event.
const PATIENCE: Duration = Duration::from_secs(60);

/// Short bounds, so a hang shows in seconds.
const BOUNDS: Bounds = Bounds {
    startup: Duration::from_secs(10),
    grace: Duration::from_secs(2),
    worker_stop: Duration::from_secs(1),
    worker_silence: Duration::from_secs(2),
    diagnostic_allowance: Duration::from_secs(3),
    diagnostic_test: Duration::from_secs(4),
    mlucas: [Duration::from_secs(2); 3],
};

/// A runtime directory for the locks, a run directory, and fake engines.
struct Bench {
    directory: tempfile::TempDir,
}

impl Bench {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
        for name in ["runtime", "run", "bin"] {
            fs::create_dir(directory.path().join(name))
                .unwrap_or_else(|error| panic!("{name}: {error}"));
        }
        Self { directory }
    }

    fn runtime(&self) -> PathBuf {
        self.directory.path().join("runtime")
    }

    /// A program that is the fake engine for `driver` running `script`.
    fn fake(&self, driver: &str, script: &str) -> PathBuf {
        let path = self
            .directory
            .path()
            .join("bin")
            .join(format!("{driver}-{script}"));
        fs::write(
            &path,
            format!(
                "#!/bin/sh\nexec '{FAKE}' --fake-driver {driver} --fake-script {script} \"$@\"\n"
            ),
        )
        .unwrap_or_else(|error| panic!("fake: {error}"));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
            .unwrap_or_else(|error| panic!("fake: {error}"));
        path
    }

    fn settings(&self, plan: Plan, first_error: FirstError) -> Settings {
        Settings {
            generation: 7,
            plan,
            guard: PathBuf::from(GUARD),
            directory: self.directory.path().join("run"),
            first_error,
            seed: 1,
            bounds: BOUNDS,
            safety: Safety::default(),
            evidence: None,
        }
    }

    /// Runs `plan` to its end, `during` acting on the run meanwhile; every event.
    fn run(
        &self,
        plan: Plan,
        first_error: FirstError,
        clock: Arc<dyn Clock>,
        during: impl FnOnce(&Handle),
    ) -> Vec<RunEvent> {
        self.run_with(self.settings(plan, first_error), clock, during)
    }

    /// Runs with `settings` to the end, `during` acting on the run meanwhile; every event.
    fn run_with(
        &self,
        settings: Settings,
        clock: Arc<dyn Clock>,
        during: impl FnOnce(&Handle),
    ) -> Vec<RunEvent> {
        let lock =
            ActiveRun::acquire(&self.runtime()).unwrap_or_else(|error| panic!("lock: {error}"));
        let handle = supervisor::start(settings, lock, clock, None)
            .unwrap_or_else(|error| panic!("start: {error}"));
        during(&handle);
        collect(handle)
    }

    /// A guard that misbehaves as the test-only `flags` say: a script that adds them.
    fn guard_with(&self, name: &str, flags: &str) -> PathBuf {
        let path = self.directory.path().join("bin").join(name);
        fs::write(&path, format!("#!/bin/sh\nexec '{GUARD}' {flags} \"$@\"\n"))
            .unwrap_or_else(|error| panic!("guard: {error}"));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
            .unwrap_or_else(|error| panic!("guard: {error}"));
        path
    }
}

fn collect(handle: Handle) -> Vec<RunEvent> {
    let mut events = Vec::new();
    loop {
        let event = handle
            .events()
            .recv_timeout(PATIENCE)
            .unwrap_or_else(|error| {
                panic!("no event within {PATIENCE:?}: {error}; so far {events:#?}")
            });
        let last = event.kind == EventKind::Finished;
        assert_eq!(event.generation, 7);
        events.push(event);
        if last {
            break;
        }
    }
    handle.join();
    events
}

fn mlucas(program: PathBuf) -> Mlucas {
    Mlucas {
        build: MlucasBuild::Sse2,
        program,
        lengths: vec![
            FftLength {
                kilo: 64,
                iterations: 1000,
            },
            FftLength {
                kilo: 32,
                iterations: 1000,
            },
        ],
        slice: Duration::from_secs(600),
    }
}

fn all_cores(program: PathBuf, cpus: Vec<u32>, span: Span) -> Plan {
    Plan {
        kind: Kind::AllCores,
        span,
        work: Work::Mlucas {
            mlucas: mlucas(program),
            cpus,
        },
    }
}

fn memory(program: PathBuf) -> Memory {
    Memory {
        program,
        size_bytes: 64 << 20,
        capped: false,
        threads: 1,
        patterns: Patterns::default(),
    }
}

fn result(events: &[RunEvent], unit: Unit) -> Option<UnitResult> {
    events.iter().find_map(|event| match event.kind {
        EventKind::Ended {
            unit: ended,
            result,
        } if ended == unit => Some(result),
        _ => None,
    })
}

fn errors(events: &[RunEvent]) -> Vec<(ErrorKind, ErrorDetail)> {
    events
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::Error(error) => Some((error.kind, error.detail.clone())),
            _ => None,
        })
        .collect()
}

fn count(events: &[RunEvent], wanted: impl Fn(&EventKind) -> bool) -> usize {
    events.iter().filter(|event| wanted(&event.kind)).count()
}

fn clock() -> Arc<dyn Clock> {
    Arc::new(SystemClock::new())
}

/// Runs each case on a thread of its own and checks its unit's result and first error.
fn matrix(cases: &[Row]) {
    thread::scope(|scope| {
        for (name, case, unit, expected, error) in cases {
            scope.spawn(move || {
                let bench = Bench::new();
                let events = case(&bench);
                assert_eq!(
                    result(&events, *unit),
                    Some(*expected),
                    "{name}: {events:#?}"
                );
                assert_eq!(errors(&events).into_iter().next(), *error, "{name}");
            });
        }
    });
}

type Case = Box<dyn Fn(&Bench) -> Vec<RunEvent> + Send + Sync>;

/// A case of a matrix: its name, how it runs, its unit, its result and its first error.
type Row = (
    &'static str,
    Case,
    Unit,
    UnitResult,
    Option<(ErrorKind, ErrorDetail)>,
);

fn mlucas_case(script: &'static str) -> Case {
    Box::new(move |bench: &Bench| {
        let plan = all_cores(
            bench.fake("mlucas", script),
            vec![0],
            Span::Time(Duration::from_secs(3)),
        );
        bench.run(plan, FirstError::GoOn, clock(), |_| {})
    })
}

#[test]
fn every_mlucas_script_ends_as_the_table_says() {
    let cpu = Unit::Cpu(0);
    matrix(&[
        ("run", mlucas_case("run"), cpu, UnitResult::Passed, None),
        // Killed after the grace at the scheduled end: never an error.
        (
            "ignore-stop",
            mlucas_case("ignore-stop"),
            cpu,
            UnitResult::Passed,
            None,
        ),
        // -loop 0 never ends by itself: "worker crashed".
        (
            "pass",
            mlucas_case("pass"),
            cpu,
            UnitResult::Failed,
            Some((ErrorKind::Crash, ErrorDetail::Exit(0))),
        ),
        (
            "fail",
            mlucas_case("fail"),
            cpu,
            UnitResult::Failed,
            Some((
                ErrorKind::WrongResult,
                ErrorDetail::Code("ERR_CARRY".to_owned()),
            )),
        ),
        (
            "fail-at-exit",
            mlucas_case("fail-at-exit"),
            cpu,
            UnitResult::Failed,
            Some((
                ErrorKind::WrongResult,
                ErrorDetail::Code("ERR_CARRY".to_owned()),
            )),
        ),
        // passed, then exit 1 without a failed line: a wrong result.
        (
            "exit",
            mlucas_case("exit"),
            cpu,
            UnitResult::Failed,
            Some((ErrorKind::WrongResult, ErrorDetail::None)),
        ),
        (
            "exit-2",
            mlucas_case("exit-2"),
            cpu,
            UnitResult::Failed,
            Some((ErrorKind::Crash, ErrorDetail::Exit(2))),
        ),
        (
            "crash",
            mlucas_case("crash"),
            cpu,
            UnitResult::Failed,
            Some((ErrorKind::Crash, ErrorDetail::Signal(11))),
        ),
        (
            "hang",
            mlucas_case("hang"),
            cpu,
            UnitResult::Failed,
            Some((ErrorKind::Hang, ErrorDetail::None)),
        ),
        // Malformed lines never feed the watchdog.
        (
            "chatter",
            mlucas_case("chatter"),
            cpu,
            UnitResult::Failed,
            Some((ErrorKind::Hang, ErrorDetail::None)),
        ),
        (
            "garbage",
            mlucas_case("garbage"),
            cpu,
            UnitResult::Failed,
            Some((ErrorKind::Crash, ErrorDetail::Exit(0))),
        ),
        (
            "fifo-never",
            mlucas_case("fifo-never"),
            cpu,
            UnitResult::Failed,
            Some((ErrorKind::Crash, ErrorDetail::Exit(0))),
        ),
        (
            "fork",
            mlucas_case("fork"),
            cpu,
            UnitResult::Failed,
            Some((ErrorKind::Crash, ErrorDetail::Exit(0))),
        ),
    ]);
}

fn diagnostic_case(script: &'static str) -> Case {
    Box::new(move |bench: &Bench| {
        let plan = Plan {
            kind: Kind::ProcessorDiagnostic,
            span: Span::Time(Duration::from_secs(1)),
            work: Work::Diagnostic {
                program: bench.fake("opendcdiag", script),
                cpus: vec![0, 1],
            },
        };
        bench.run(plan, FirstError::GoOn, clock(), |_| {})
    })
}

#[test]
fn every_diagnostic_script_ends_as_the_table_says() {
    let unit = Unit::Diagnostic;
    let failure = Some((
        ErrorKind::DiagnosticFailure,
        ErrorDetail::Diagnostic {
            test: String::new(),
            cpus: Vec::new(),
        },
    ));
    let cases: Vec<Row> = vec![
        (
            "pass",
            diagnostic_case("pass"),
            unit,
            UnitResult::Passed,
            None,
        ),
        // Every test skipped and exit 0 proves nothing.
        (
            "all-skipped",
            diagnostic_case("all-skipped"),
            unit,
            UnitResult::NothingVerified,
            None,
        ),
        (
            "run",
            diagnostic_case("run"),
            unit,
            UnitResult::Failed,
            Some((ErrorKind::Hang, ErrorDetail::None)),
        ),
        (
            "hang",
            diagnostic_case("hang"),
            unit,
            UnitResult::Failed,
            Some((ErrorKind::Hang, ErrorDetail::None)),
        ),
        (
            "chatter",
            diagnostic_case("chatter"),
            unit,
            UnitResult::Failed,
            Some((ErrorKind::Hang, ErrorDetail::None)),
        ),
        (
            "crash",
            diagnostic_case("crash"),
            unit,
            UnitResult::Failed,
            Some((ErrorKind::Crash, ErrorDetail::Signal(11))),
        ),
        (
            "exit",
            diagnostic_case("exit"),
            unit,
            UnitResult::Failed,
            Some((ErrorKind::Crash, ErrorDetail::Exit(1))),
        ),
        (
            "exit-2",
            diagnostic_case("exit-2"),
            unit,
            UnitResult::Failed,
            Some((ErrorKind::Crash, ErrorDetail::Exit(2))),
        ),
        (
            "garbage",
            diagnostic_case("garbage"),
            unit,
            UnitResult::Failed,
            Some((ErrorKind::Crash, ErrorDetail::Exit(0))),
        ),
    ];
    matrix(&cases);
    // The failures carry their test and CPUs, which the matrix does not compare.
    for script in ["fail", "fail-at-exit"] {
        let bench = Bench::new();
        let events = diagnostic_case(script)(&bench);
        assert_eq!(result(&events, unit), Some(UnitResult::Failed), "{script}");
        let errors = errors(&events);
        assert!(
            errors
                .iter()
                .all(|(kind, detail)| *kind == ErrorKind::DiagnosticFailure
                    && matches!(detail, ErrorDetail::Diagnostic { test, .. } if !test.is_empty())),
            "{script}: {errors:?} {failure:?}"
        );
        assert!(!errors.is_empty(), "{script}");
    }
}

#[test]
fn the_worker_reports_taking_its_memory() {
    let bench = Bench::new();
    let events = memory_case("pass")(&bench);
    let taking: Vec<&EventKind> = events
        .iter()
        .map(|event| &event.kind)
        .filter(|kind| {
            matches!(
                kind,
                EventKind::MemoryPreparing { .. } | EventKind::MemoryTaken { .. }
            )
        })
        .collect();
    assert_eq!(
        taking,
        [
            &EventKind::MemoryPreparing {
                bytes: 0,
                target_bytes: 67_108_864
            },
            &EventKind::MemoryTaken {
                bytes: 67_108_864,
                locked_bytes: 0
            }
        ]
    );
}

fn memory_case(script: &'static str) -> Case {
    Box::new(move |bench: &Bench| {
        let plan = Plan {
            kind: Kind::Memory,
            span: Span::Rounds(1),
            work: Work::Memory(memory(bench.fake("ramtest", script))),
        };
        bench.run(plan, FirstError::GoOn, clock(), |_| {})
    })
}

/// The memory rounds a run logged.
fn memory_rounds(events: &[RunEvent]) -> Vec<(u64, u64)> {
    events
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::MemoryRound { first, last } => Some((first, last)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_one_round_run_logs_its_round_from_done_with_every_thread_at_round_0() {
    let bench = Bench::new();
    let events = memory_case("pass")(&bench);
    assert_eq!(memory_rounds(&events), [(1, 1)]);
    let progress = events
        .iter()
        .find_map(|event| match &event.kind {
            EventKind::MemoryProgress { round, test, .. } => Some((*round, *test)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no progress in {events:#?}"));
    assert_eq!(progress, (Some(0), Some(Pattern::OwnAddress)));
    // The round comes after the progress that preceded the end, and before the unit's end.
    let round_at = events
        .iter()
        .position(|event| matches!(event.kind, EventKind::MemoryRound { .. }));
    let ended_at = events
        .iter()
        .position(|event| matches!(event.kind, EventKind::Ended { .. }));
    assert!(round_at < ended_at, "{events:#?}");
}

#[test]
fn rounds_the_bytes_cannot_hold_log_nothing_and_a_stop_still_ends_the_run() {
    let bench = Bench::new();
    let plan = Plan {
        kind: Kind::Memory,
        span: Span::UntilStopped,
        work: Work::Memory(memory(bench.fake("ramtest", "rounds-jump"))),
    };
    let mut took = Duration::ZERO;
    let events = bench.run(
        plan,
        FirstError::GoOn,
        clock(),
        stop_after(Duration::from_secs(1), &mut took),
    );
    assert_eq!(memory_rounds(&events), [(1, 1)]);
    assert_eq!(
        result(&events, Unit::Memory),
        Some(UnitResult::NoErrorsBeforeStop)
    );
    let bound = BOUNDS.grace + Duration::from_secs(3);
    assert!(
        stopped_at(&events) <= bound,
        "took {:?}",
        stopped_at(&events)
    );
}

#[test]
fn every_worker_script_ends_as_the_table_says() {
    let unit = Unit::Memory;
    matrix(&[
        ("pass", memory_case("pass"), unit, UnitResult::Passed, None),
        (
            "done-then-kill",
            memory_case("done-then-kill"),
            unit,
            UnitResult::Aborted,
            None,
        ),
        (
            "exit-2",
            memory_case("exit-2"),
            unit,
            UnitResult::Aborted,
            None,
        ),
        (
            "crash",
            memory_case("crash"),
            unit,
            UnitResult::Failed,
            Some((ErrorKind::Crash, ErrorDetail::Signal(11))),
        ),
        (
            "exit",
            memory_case("exit"),
            unit,
            UnitResult::Failed,
            Some((ErrorKind::Crash, ErrorDetail::Exit(1))),
        ),
        (
            "hang",
            memory_case("hang"),
            unit,
            UnitResult::Failed,
            Some((ErrorKind::Hang, ErrorDetail::None)),
        ),
        (
            "chatter",
            memory_case("chatter"),
            unit,
            UnitResult::Failed,
            Some((ErrorKind::Hang, ErrorDetail::None)),
        ),
        (
            "garbage",
            memory_case("garbage"),
            unit,
            UnitResult::Failed,
            Some((ErrorKind::Crash, ErrorDetail::Exit(0))),
        ),
    ]);
    for script in ["fail", "fail-at-exit", "swap"] {
        let bench = Bench::new();
        let events = memory_case(script)(&bench);
        assert_eq!(result(&events, unit), Some(UnitResult::Failed), "{script}");
        assert!(
            matches!(
                errors(&events).first(),
                Some((ErrorKind::Memory, ErrorDetail::Memory(_)))
            ),
            "{script}"
        );
        let short = count(&events, |kind| {
            *kind == EventKind::Stopping(StopReason::Safety(SafetyStop::ShortOfMemory))
        });
        assert_eq!(short, usize::from(script == "swap"), "{script}");
    }
}

/// Stops a run after `after`, and how long the stop took.
fn stop_after(after: Duration, took: &mut Duration) -> impl FnOnce(&Handle) + '_ {
    move |handle| {
        thread::sleep(after);
        let clock = SystemClock::new();
        assert!(handle.send(Command::Stop(StopReason::User)));
        // Measured by the caller from the Finished event.
        *took = clock.now();
    }
}

fn stopped_at(events: &[RunEvent]) -> Duration {
    let stopping = events
        .iter()
        .find(|event| matches!(event.kind, EventKind::Stopping(_)))
        .map(|event| event.at);
    let finished = events.last().map(|event| event.at);
    match (stopping, finished) {
        (Some(stopping), Some(finished)) => finished.saturating_sub(stopping),
        _ => panic!("no stop in {events:#?}"),
    }
}

#[test]
fn a_stop_ends_every_driver_within_its_bound() {
    // The longest stop: the grace, then the guard's sweep and the drain.
    let bound = BOUNDS.grace + Duration::from_secs(3);
    let cases: Vec<(&str, &str, Unit, UnitResult)> = vec![
        (
            "mlucas",
            "run",
            Unit::Cpu(0),
            UnitResult::NoErrorsBeforeStop,
        ),
        (
            "mlucas",
            "flood",
            Unit::Cpu(0),
            UnitResult::NoErrorsBeforeStop,
        ),
        (
            "mlucas",
            "ignore-stop",
            Unit::Cpu(0),
            UnitResult::NoErrorsBeforeStop,
        ),
        (
            "mlucas",
            "fail-then-ignore-stop",
            Unit::Cpu(0),
            UnitResult::Failed,
        ),
        (
            "ramtest",
            "run",
            Unit::Memory,
            UnitResult::NoErrorsBeforeStop,
        ),
        (
            "ramtest",
            "flood",
            Unit::Memory,
            UnitResult::NoErrorsBeforeStop,
        ),
        (
            "ramtest",
            "ignore-stop",
            Unit::Memory,
            UnitResult::NoErrorsBeforeStop,
        ),
        (
            "ramtest",
            "fail-then-ignore-stop",
            Unit::Memory,
            UnitResult::Failed,
        ),
    ];
    thread::scope(|scope| {
        for (driver, script, unit, expected) in &cases {
            scope.spawn(move || {
                let bench = Bench::new();
                let program = bench.fake(driver, script);
                let plan = if *driver == "mlucas" {
                    all_cores(program, vec![0], Span::UntilStopped)
                } else {
                    Plan {
                        kind: Kind::Memory,
                        span: Span::UntilStopped,
                        work: Work::Memory(memory(program)),
                    }
                };
                let mut took = Duration::ZERO;
                let events = bench.run(
                    plan,
                    FirstError::GoOn,
                    clock(),
                    stop_after(Duration::from_secs(1), &mut took),
                );
                assert_eq!(
                    result(&events, *unit),
                    Some(*expected),
                    "{driver} {script}: {events:#?}"
                );
                assert!(
                    stopped_at(&events) <= bound,
                    "{driver} {script} took {:?}",
                    stopped_at(&events)
                );
                if *script == "flood" {
                    // Valid output past every cap is still read and parsed.
                    let verified = count(&events, |kind| {
                        matches!(
                            kind,
                            EventKind::Verified { .. } | EventKind::MemoryProgress { .. }
                        )
                    });
                    assert!(verified > 1000, "{driver}: {verified}");
                }
            });
        }
    });
}

#[test]
fn memory_short_of_memory_stops_the_cpu_load() {
    let bench = Bench::new();
    let plan = Plan {
        kind: Kind::ProcessorAndMemory,
        span: Span::Time(Duration::from_secs(30)),
        work: Work::ProcessorAndMemory {
            mlucas: mlucas(bench.fake("mlucas", "run")),
            cpus: vec![0, 1],
            memory: memory(bench.fake("ramtest", "swap")),
        },
    };
    let events = bench.run(plan, FirstError::GoOn, clock(), |_| {});
    assert_eq!(result(&events, Unit::Memory), Some(UnitResult::Failed));
    assert_eq!(
        count(&events, |kind| *kind
            == EventKind::Stopping(StopReason::Safety(
                SafetyStop::ShortOfMemory
            ))),
        1
    );
    for cpu in [0, 1] {
        assert_eq!(
            result(&events, Unit::Cpu(cpu)),
            Some(UnitResult::NoErrorsBeforeStop),
            "{events:#?}"
        );
    }
    // The CPU load ended well before its 30 s.
    assert!(
        events
            .last()
            .is_some_and(|event| event.at < Duration::from_secs(15))
    );
}

#[test]
fn the_first_error_stops_the_run_when_asked() {
    let bench = Bench::new();
    let plan = Plan {
        kind: Kind::ProcessorAndMemory,
        span: Span::Time(Duration::from_secs(30)),
        work: Work::ProcessorAndMemory {
            mlucas: mlucas(bench.fake("mlucas", "run")),
            cpus: vec![0],
            memory: memory(bench.fake("ramtest", "fail-then-ignore-stop")),
        },
    };
    let events = bench.run(plan, FirstError::Stop, clock(), |_| {});
    assert_eq!(
        count(&events, |kind| *kind
            == EventKind::Stopping(StopReason::FirstError)),
        1
    );
    assert_eq!(result(&events, Unit::Memory), Some(UnitResult::Failed));
    assert_eq!(
        result(&events, Unit::Cpu(0)),
        Some(UnitResult::NoErrorsBeforeStop)
    );
}

#[test]
fn an_error_restarts_the_cpu_and_the_rotation_moves_on() {
    let bench = Bench::new();
    let mut plan = all_cores(
        bench.fake("mlucas", "crash"),
        vec![0],
        Span::Time(Duration::from_secs(3)),
    );
    if let Work::Mlucas { mlucas, .. } = &mut plan.work {
        // No rotation: a slice accepted between two crashes would reset the count of failures.
        mlucas.slice = Duration::from_secs(60);
    }
    let events = bench.run(plan, FirstError::GoOn, clock(), |_| {});
    let lengths: Vec<Option<u32>> = events
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::EngineStarted { fft_kilo, .. } => Some(fft_kilo),
            _ => None,
        })
        .collect();
    assert!(lengths.len() >= 2, "{lengths:?}");
    assert_eq!(&lengths[..2], [Some(64), Some(32)]);
    // Three failures in a row leave the CPU failed: not started again for the rest of the run.
    assert_eq!(lengths.len(), 3, "{lengths:?}");
    assert_eq!(result(&events, Unit::Cpu(0)), Some(UnitResult::Failed));

    let bench = Bench::new();
    let mut plan = all_cores(
        bench.fake("mlucas", "run"),
        vec![0],
        Span::Time(Duration::from_secs(3)),
    );
    if let Work::Mlucas { mlucas, .. } = &mut plan.work {
        mlucas.slice = Duration::from_millis(500);
    }
    let events = bench.run(plan, FirstError::GoOn, clock(), |_| {});
    assert!(
        count(&events, |kind| matches!(
            kind,
            EventKind::EngineStarted { .. }
        )) >= 3
    );
    assert_eq!(result(&events, Unit::Cpu(0)), Some(UnitResult::Passed));
    assert_eq!(
        errors(&events),
        [] as [(
            engine::supervisor::ErrorKind,
            engine::supervisor::ErrorDetail
        ); 0]
    );
}

#[test]
fn a_crash_at_every_start_is_not_restarted_for_ever() {
    let bench = Bench::new();
    let plan = all_cores(
        bench.fake("mlucas", "garbage"),
        vec![0, 1],
        Span::Time(Duration::from_secs(4)),
    );
    let events = bench.run(plan, FirstError::GoOn, clock(), |_| {});
    for cpu in [0, 1] {
        let started = count(
            &events,
            |kind| matches!(kind, EventKind::EngineStarted { unit, .. } if *unit == Unit::Cpu(cpu)),
        );
        assert_eq!(started, 3, "cpu {cpu}");
        assert_eq!(result(&events, Unit::Cpu(cpu)), Some(UnitResult::Failed));
    }
    assert_eq!(errors(&events).len(), 6);
}

#[test]
fn a_mlucas_that_verifies_nothing_is_ended_within_the_watchdog() {
    let bench = Bench::new();
    let plan = all_cores(
        bench.fake("mlucas", "skip-only"),
        vec![0],
        Span::Time(Duration::from_secs(1)),
    );
    let events = bench.run(plan, FirstError::GoOn, clock(), |_| {});
    let finished = events.last().map(|event| event.at);
    // The watchdog of the bench is 2 s, from the start; the kill is at once.
    assert!(
        finished.is_some_and(|at| at < Duration::from_secs(5)),
        "{finished:?}"
    );
    assert_eq!(
        result(&events, Unit::Cpu(0)),
        Some(UnitResult::NothingVerified)
    );
    assert_eq!(
        errors(&events),
        [] as [(
            engine::supervisor::ErrorKind,
            engine::supervisor::ErrorDetail
        ); 0]
    );
}

#[test]
fn core_by_core_runs_its_turns_in_order() {
    let bench = Bench::new();
    let turns = vec![
        Turn {
            core: CoreRef {
                package: 0,
                core: 0,
            },
            cpus: vec![0, 16],
        },
        Turn {
            core: CoreRef {
                package: 0,
                core: 1,
            },
            cpus: vec![1, 17],
        },
    ];
    let plan = Plan {
        kind: Kind::CoreByCore,
        span: Span::Rounds(2),
        work: Work::CoreByCore {
            mlucas: mlucas(bench.fake("mlucas", "run")),
            turns,
            order: CoreOrder::InSequence,
            ranks: None,
            time_on_each_core: Duration::from_millis(700),
            load: LoadPattern::Steady,
        },
    };
    let layout = Layout::of(&plan, BTreeSet::from([2, 18]));
    let events = bench.run(plan, FirstError::GoOn, clock(), |_| {});
    let turns: Vec<(u64, u32, bool)> = events
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::TurnEnded {
                round,
                core,
                completed,
                ..
            } => Some((*round, core.core, *completed)),
            _ => None,
        })
        .collect();
    assert_eq!(
        turns,
        [(0, 0, true), (0, 1, true), (1, 0, true), (1, 1, true)]
    );
    // What the window shows of it: every tested core passed both rounds.
    let mut state = RunState::new(Setup {
        steps: vec![StepSetup {
            kind: Kind::CoreByCore,
            layout: Some(layout),
        }],
        on_failure: OnFailure::Stop,
        cpus: vec![0, 1, 2, 3, 16, 17, 18, 19],
        cores: BTreeMap::new(),
    });
    for event in &events {
        state.apply(event);
    }
    assert_eq!(
        state.cpus(),
        [
            (0, CpuState::Passed),
            (1, CpuState::Passed),
            (2, CpuState::Skipped),
            (3, CpuState::NotPartOfTest),
            (16, CpuState::Passed),
            (17, CpuState::Passed),
            (18, CpuState::Skipped),
            (19, CpuState::NotPartOfTest),
        ]
    );
    assert_eq!(
        state.outcome().map(|outcome| &outcome.verdict),
        Some(&Verdict::Passed)
    );
    let started: Vec<Unit> = events
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::EngineStarted { unit, .. } => Some(unit),
            _ => None,
        })
        .collect();
    // The core of each engine (CPU 16 is CPU 0's sibling): the two engines of a turn start in
    // either order.
    let mut cores: Vec<u32> = started
        .iter()
        .filter_map(|unit| match unit {
            Unit::Cpu(cpu) => Some(cpu % 16),
            _ => None,
        })
        .collect();
    cores.dedup();
    assert_eq!(cores, [0, 1, 0, 1], "{started:?}");
    for cpu in [0, 1, 16, 17] {
        assert_eq!(
            result(&events, Unit::Cpu(cpu)),
            Some(UnitResult::Passed),
            "{cpu}"
        );
    }
}

#[test]
fn a_hang_is_decided_on_the_run_clock() {
    let bench = Bench::new();
    let fake = Arc::new(FakeClock::new());
    let plan = Plan {
        kind: Kind::ProcessorDiagnostic,
        span: Span::Time(Duration::from_secs(1)),
        work: Work::Diagnostic {
            program: bench.fake("opendcdiag", "chatter"),
            cpus: vec![0],
        },
    };
    let clock: Arc<dyn Clock> = fake.clone();
    let events = bench.run(plan, FirstError::GoOn, clock, |_| {
        // Real seconds pass and nothing is decided: the deadline is on the run's clock.
        thread::sleep(Duration::from_secs(2));
        fake.advance(Duration::from_secs(60));
    });
    assert_eq!(
        errors(&events).first(),
        Some(&(ErrorKind::Hang, ErrorDetail::None))
    );
    let hang = events
        .iter()
        .find(|event| matches!(event.kind, EventKind::Error(_)))
        .map(|event| event.at);
    assert_eq!(hang, Some(Duration::from_secs(60)));
}

#[test]
fn kernel_counters_that_rise_are_errors() {
    let bench = Bench::new();
    let (samples, received) = std::sync::mpsc::channel();
    let lock = ActiveRun::acquire(&bench.runtime()).unwrap();
    let plan = all_cores(
        bench.fake("mlucas", "run"),
        vec![0],
        Span::Time(Duration::from_secs(2)),
    );
    let mut settings = bench.settings(plan, FirstError::GoOn);
    settings.safety.temperatures = vec![processor_id()];
    let handle = supervisor::start(settings, lock, clock(), Some(received)).unwrap();
    for (tick, machine_check) in [(0, 3), (1, 3), (2, 5)] {
        let mut sample = sample(tick, machine_check);
        sample.sensors = heat(tick, 70_000 + i64::try_from(tick).unwrap() * 1_000).sensors;
        samples.send(sample).unwrap();
    }
    let events = collect(handle);
    let kernel: Vec<ErrorDetail> = errors(&events)
        .into_iter()
        .filter_map(|(kind, detail)| (kind == ErrorKind::ReportedByKernel).then_some(detail))
        .collect();
    assert_eq!(
        kernel,
        [ErrorDetail::Kernel {
            counter: "machine check".to_owned(),
            by: 2
        }]
    );
    assert_eq!(
        count(&events, |kind| matches!(kind, EventKind::Sample(_))),
        3
    );
    assert_eq!(result(&events, Unit::Machine), Some(UnitResult::Failed));
    assert_eq!(result(&events, Unit::Cpu(0)), Some(UnitResult::Passed));
    // The error carries the temperature of the sample that showed it.
    let stamped: Vec<Option<i64>> = events
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::Error(error) => Some(error.temperature),
            _ => None,
        })
        .collect();
    assert_eq!(stamped, [Some(72_000)]);
}

#[test]
fn a_kernel_error_stops_the_run_at_the_first_error() {
    let bench = Bench::new();
    let (samples, received) = std::sync::mpsc::channel();
    let lock = ActiveRun::acquire(&bench.runtime()).unwrap();
    let plan = all_cores(bench.fake("mlucas", "run"), vec![0], Span::UntilStopped);
    let handle = supervisor::start(
        bench.settings(plan, FirstError::Stop),
        lock,
        clock(),
        Some(received),
    )
    .unwrap();
    for (tick, machine_check) in [(0, 3), (1, 4)] {
        samples.send(sample(tick, machine_check)).unwrap();
    }
    let events = collect(handle);
    assert!(
        events
            .iter()
            .any(|event| matches!(event.kind, EventKind::Stopping(StopReason::FirstError)))
    );
    assert_eq!(result(&events, Unit::Machine), Some(UnitResult::Failed));
}

/// A sample with CPU 0's throttle time at `ms`.
fn throttled(tick: u64, ms: u64) -> Sample {
    let mut sample = sample(tick, 0);
    if let Reading::Value(counters) = &mut sample.counters {
        counters.throttle = Reading::Value(BTreeMap::from([(
            0,
            Reading::Value(Throttle {
                core_count: 1,
                core_time_ms: Reading::Value(ms),
                package_count: none(),
                package_time_ms: none(),
            }),
        )]));
    }
    sample
}

#[test]
fn throttling_is_reported_when_an_episode_ends_and_at_the_end() {
    let bench = Bench::new();
    let (samples, received) = std::sync::mpsc::channel();
    let lock = ActiveRun::acquire(&bench.runtime()).unwrap();
    let plan = all_cores(
        bench.fake("mlucas", "run"),
        vec![0],
        Span::Time(Duration::from_secs(2)),
    );
    let handle = supervisor::start(
        bench.settings(plan, FirstError::GoOn),
        lock,
        clock(),
        Some(received),
    )
    .unwrap();
    // An episode of 5 s that ends at the third sample, then one of 4 s still running at the end.
    for (tick, ms) in [(0, 0), (1, 5_000), (2, 5_000), (3, 9_000)] {
        samples.send(throttled(tick, ms)).unwrap();
    }
    let events = collect(handle);
    let throttled: Vec<(usize, Duration)> = events
        .iter()
        .enumerate()
        .filter_map(|(position, event)| match event.kind {
            EventKind::Throttled { duration } => Some((position, duration)),
            _ => None,
        })
        .collect();
    let durations: Vec<Duration> = throttled.iter().map(|(_, duration)| *duration).collect();
    assert_eq!(durations, [Duration::from_secs(5), Duration::from_secs(4)]);
    let samples_at: Vec<usize> = events
        .iter()
        .enumerate()
        .filter_map(|(position, event)| {
            matches!(event.kind, EventKind::Sample(_)).then_some(position)
        })
        .collect();
    // The first right after the sample that ended it, the second at the end of the run.
    assert_eq!(throttled[0].0, samples_at[2] + 1);
    assert!(throttled[1].0 > samples_at[3]);
    assert!(
        events[throttled[1].0..]
            .iter()
            .any(|event| matches!(event.kind, EventKind::Ended { .. }))
    );
}

/// Cooling's span on the fake Mlucas: at most `maximum`, settled on `sensor`.
fn cooling(bench: &Bench, maximum: Duration, sensor: SettleSensor) -> Plan {
    all_cores(
        bench.fake("mlucas", "run"),
        vec![0],
        Span::Settle { maximum, sensor },
    )
}

fn settled(events: &[RunEvent]) -> Vec<(usize, Settled)> {
    events
        .iter()
        .enumerate()
        .filter_map(|(position, event)| match &event.kind {
            EventKind::Settled(settled) => Some((position, settled.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn a_cooling_test_ends_by_itself_once_its_temperature_settles() {
    let bench = Bench::new();
    let (samples, received) = std::sync::mpsc::channel();
    let lock = ActiveRun::acquire(&bench.runtime()).unwrap();
    let maximum = Duration::from_secs(3600);
    let handle = supervisor::start(
        bench.settings(
            cooling(&bench, maximum, SettleSensor::Sensor(processor_id())),
            FirstError::GoOn,
        ),
        lock,
        clock(),
        Some(received),
    )
    .unwrap();
    // 60 °C rising towards 80 °C with a time constant of five minutes, one sample a second: the
    // rise falls to 0.1 °C a minute at about 1107 s, the time the rule names.
    let mut millidegrees = 60_000;
    for tick in 0..3000 {
        samples.send(heat(tick, millidegrees)).unwrap();
        millidegrees += (80_000 - millidegrees) / 300;
    }
    let events = collect(handle);
    let settled = settled(&events);
    assert_eq!(settled.len(), 1, "{settled:?}");
    let (position, settled) = &settled[0];
    assert_eq!(settled.sensor, processor_id());
    assert!(
        (Duration::from_mins(18)..=Duration::from_mins(19)).contains(&settled.after),
        "{settled:?}"
    );
    // The scheduled end: it passed long before its maximum.
    assert_eq!(result(&events, Unit::Cpu(0)), Some(UnitResult::Passed));
    assert!(events.last().unwrap().at < maximum);
    assert!(
        events[..*position]
            .iter()
            .all(|event| !matches!(event.kind, EventKind::Ended { .. }))
    );
}

#[test]
fn a_cooling_test_that_does_not_settle_passes_at_its_maximum() {
    let bench = Bench::new();
    let (samples, received) = std::sync::mpsc::channel();
    let lock = ActiveRun::acquire(&bench.runtime()).unwrap();
    let handle = supervisor::start(
        bench.settings(
            cooling(&bench, Duration::from_secs(2), SettleSensor::Automatic),
            FirstError::GoOn,
        ),
        lock,
        clock(),
        Some(received),
    )
    .unwrap();
    // Still rising a degree a minute after twenty minutes.
    for tick in 0..1200_u64 {
        samples
            .send(heat(
                tick,
                60_000 + i64::try_from(tick).unwrap() * 1_000 / 60,
            ))
            .unwrap();
    }
    let events = collect(handle);
    assert_eq!(
        settled(&events),
        [] as [(usize, engine::cooling::Settled); 0]
    );
    assert_eq!(result(&events, Unit::Cpu(0)), Some(UnitResult::Passed));
}

fn none<T>() -> Reading<T> {
    Reading::NoValue(Reason::NotSampled)
}

fn sample(tick: u64, machine_check: u64) -> Sample {
    Sample {
        tick,
        at: Duration::from_secs(tick),
        clocks: none(),
        load: none(),
        sensors: none(),
        counters: Reading::Value(Counters {
            throttle: none(),
            interrupts: Interrupts {
                machine_check: Reading::Value(machine_check),
                thermal: none(),
                deferred_error: none(),
            },
            edac: none(),
            machine_check_banks: none(),
        }),
        pressure: none(),
        power: none(),
    }
}

#[test]
fn many_engines_run_and_stop_within_the_bound() {
    let bench = Bench::new();
    let plan = all_cores(
        bench.fake("mlucas", "run"),
        (0..256).collect(),
        Span::UntilStopped,
    );
    let lock = ActiveRun::acquire(&bench.runtime()).unwrap();
    let handle =
        supervisor::start(bench.settings(plan, FirstError::GoOn), lock, clock(), None).unwrap();
    let mut events = Vec::new();
    // Every engine started and verified work.
    let mut verified = BTreeSet::new();
    while verified.len() < 256 {
        let event = handle.events().recv_timeout(PATIENCE).unwrap();
        if let EventKind::Verified { unit } = event.kind {
            verified.insert(unit);
        }
        events.push(event);
    }
    assert!(handle.send(Command::Stop(StopReason::User)));
    events.extend(collect(handle));
    assert!(
        stopped_at(&events) <= BOUNDS.grace + Duration::from_secs(5),
        "{:?}",
        stopped_at(&events)
    );
    for cpu in 0..256 {
        assert_eq!(
            result(&events, Unit::Cpu(cpu)),
            Some(UnitResult::NoErrorsBeforeStop),
            "{cpu}"
        );
    }
}

/// Not a test of its own: an owner the next tests kill or race, run as a child of the test.
/// `CAUTES_TEST_SUPERVISOR` names a directory with `runtime` and `bin`; `CAUTES_TEST_ROLE` is
/// `supervise` (a run of four engines, their pids written to `pids`) or `lock` (take the locks,
/// say so, hold them until `release` exists).
#[test]
#[ignore = "run by the tests that need another process"]
fn helper() {
    let Some(directory) = std::env::var_os("CAUTES_TEST_SUPERVISOR").map(PathBuf::from) else {
        return;
    };
    let role = std::env::var("CAUTES_TEST_ROLE").unwrap_or_default();
    // An empty CAUTES_TEST_RUNTIME: the runtime directory of this process (a sandbox's own).
    let runtime = match std::env::var_os("CAUTES_TEST_RUNTIME") {
        None => directory.join("runtime"),
        Some(empty) if empty.is_empty() => engine::lock::runtime_dir().unwrap(),
        Some(runtime) => PathBuf::from(runtime),
    };
    match ActiveRun::acquire(&runtime) {
        Err(AcquireError::Refused(refused)) => {
            println_to(&directory, &role, &format!("refused {refused:?}"));
        }
        Err(error) => panic!("{error}"),
        Ok(lock) if role == "lock" => {
            println_to(&directory, &role, "acquired");
            // Held until the test has its answers.
            let clock = SystemClock::new();
            while !directory.join("release").exists() && clock.now() < PATIENCE {
                thread::sleep(Duration::from_millis(10));
            }
            drop(lock);
        }
        Ok(lock) => {
            let bench = Bench {
                directory: tempfile::tempdir_in(&directory).unwrap(),
            };
            fs::create_dir(bench.directory.path().join("run")).unwrap();
            let program = directory.join("bin").join("mlucas-run");
            let plan = all_cores(program, vec![0, 1, 2, 3], Span::UntilStopped);
            let handle =
                supervisor::start(bench.settings(plan, FirstError::GoOn), lock, clock(), None)
                    .unwrap();
            let mut pids = Vec::new();
            while pids.len() < 4 {
                if let EventKind::EngineStarted { pid, .. } =
                    handle.events().recv_timeout(PATIENCE).unwrap().kind
                {
                    pids.push(pid.to_string());
                }
            }
            fs::write(directory.join("pids.tmp"), pids.join("\n")).unwrap();
            fs::rename(directory.join("pids.tmp"), directory.join("pids")).unwrap();
            loop {
                thread::sleep(Duration::from_secs(60));
            }
        }
    }
}

/// The helper's answer, one file per role and process.
fn println_to(directory: &Path, role: &str, text: &str) {
    // Inside a sandbox the pids of two launches can be the same: a name given by the test wins.
    let name =
        std::env::var("CAUTES_TEST_NAME").unwrap_or_else(|_unset| std::process::id().to_string());
    let path = directory.join(format!("{role}-{name}"));
    fs::write(path, text).unwrap_or_else(|error| panic!("answer: {error}"));
}

fn helper_process(directory: &Path, role: &str) -> std::process::Child {
    let test = std::env::current_exe().unwrap_or_else(|error| panic!("current exe: {error}"));
    Process::new(test)
        .args(["helper", "--exact", "--ignored", "--test-threads=1"])
        .env("CAUTES_TEST_SUPERVISOR", directory)
        .env("CAUTES_TEST_ROLE", role)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|error| panic!("helper: {error}"))
}

/// Waits until `count` lock helpers have answered.
fn wait_for_answers(directory: &Path, count: usize) {
    let clock = SystemClock::new();
    let answered = || {
        fs::read_dir(directory).map_or(0, |entries| {
            entries
                .filter_map(Result::ok)
                .filter(|entry| entry.file_name().to_string_lossy().starts_with("lock-"))
                .count()
        })
    };
    while answered() < count {
        assert!(
            clock.now() < PATIENCE,
            "{} of {count} lock helpers answered",
            answered()
        );
        thread::sleep(Duration::from_millis(20));
    }
}

fn alive(pid: i32) -> bool {
    fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|text| {
            text.rsplit_once(')')
                .map(|(_, rest)| rest.trim_start().to_owned())
        })
        .is_some_and(|rest| !rest.starts_with('Z'))
}

#[test]
fn a_supervisor_killed_with_sigkill_leaves_no_engine_and_no_overlap() {
    let bench = Bench::new();
    let directory = bench.directory.path();
    bench.fake("mlucas", "run");
    let mut owner = helper_process(directory, "supervise");
    let clock = SystemClock::new();
    while !directory.join("pids").exists() {
        assert!(clock.now() < PATIENCE, "the helper started no engine");
        thread::sleep(Duration::from_millis(10));
    }
    let pids: Vec<i32> = fs::read_to_string(directory.join("pids"))
        .unwrap()
        .lines()
        .map(|line| line.parse().unwrap())
        .collect();
    owner.kill().unwrap();
    owner.wait().unwrap();
    // A start right away: refused while the engines end, never alongside them.
    let mut refused = 0;
    let lock = loop {
        match ActiveRun::acquire(&bench.runtime()) {
            Ok(lock) => break lock,
            // A guard the owner was starting when it died holds a copy of the active-run lock
            // between its fork and its exec, which closes it: "already running" for that instant.
            Err(AcquireError::Refused(Refused::PreviousEnding | Refused::AlreadyRunning)) => {
                refused += 1;
            }
            Err(error) => panic!("{error}"),
        }
        assert!(clock.now() < PATIENCE, "the engines never ended");
        thread::sleep(Duration::from_millis(1));
    };
    let overlap: Vec<&i32> = pids.iter().filter(|pid| alive(**pid)).collect();
    assert!(
        overlap.is_empty(),
        "a start was allowed beside {overlap:?} (refused {refused} times)"
    );
    drop(lock);
}

#[test]
fn two_starts_racing_give_one_run_and_one_refusal() {
    let bench = Bench::new();
    let directory = bench.directory.path();
    let mut racers: Vec<_> = (0..2).map(|_| helper_process(directory, "lock")).collect();
    wait_for_answers(directory, 2);
    File::create(directory.join("release")).unwrap();
    for racer in &mut racers {
        assert!(racer.wait().unwrap().success());
    }
    let mut answers: Vec<String> = fs::read_dir(directory)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("lock-"))
        .map(|entry| fs::read_to_string(entry.path()).unwrap())
        .collect();
    answers.sort();
    assert_eq!(answers, ["acquired", "refused AlreadyRunning"]);
}

/// Two launches of the installed Devel Flatpak share its runtime directory, so they contend for
/// the same lock. Runs where the Devel Flatpak is installed and this is not inside a sandbox.
#[test]
fn two_launches_of_the_devel_flatpak_contend() {
    let installed = Process::new("flatpak")
        .args(["info", "com.leinardi.Cautes.Devel"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !installed || Path::new("/.flatpak-info").exists() {
        return;
    }
    let bench = Bench::new();
    let directory = bench.directory.path();
    let test = std::env::current_exe().unwrap();
    let launch = |name: &str| {
        Process::new("flatpak")
            .arg("run")
            .arg(format!("--env=CAUTES_TEST_NAME={name}"))
            .arg(format!("--command={}", test.display()))
            .arg(format!("--filesystem={}", test.parent().unwrap().display()))
            .arg(format!("--filesystem={}", directory.display()))
            .arg("--env=CAUTES_TEST_ROLE=lock")
            .arg(format!(
                "--env=CAUTES_TEST_SUPERVISOR={}",
                directory.display()
            ))
            // The sandbox's own runtime directory, the lock domain under test.
            .arg("--env=CAUTES_TEST_RUNTIME=")
            .args([
                "com.leinardi.Cautes.Devel",
                "helper",
                "--exact",
                "--ignored",
                "--test-threads=1",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let mut first = launch("first");
    wait_for_answers(directory, 1);
    let mut second = launch("second");
    wait_for_answers(directory, 2);
    File::create(directory.join("release")).unwrap();
    assert!(second.wait().unwrap().success());
    assert!(first.wait().unwrap().success());
    let mut answers: Vec<String> = fs::read_dir(directory)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("lock-"))
        .map(|entry| fs::read_to_string(entry.path()).unwrap())
        .collect();
    answers.sort();
    assert_eq!(answers, ["acquired", "refused AlreadyRunning"]);
    drop(File::open(directory).ok());
}

fn processor_id() -> SensorId {
    SensorId {
        driver: "coretemp".to_owned(),
        device: "platform/coretemp.0".to_owned(),
        channel: "temp1".to_owned(),
    }
}

/// A sample with the processor at `millidegrees`.
fn heat(tick: u64, millidegrees: i64) -> Sample {
    let id = processor_id();
    let mut sample = sample(tick, 0);
    sample.sensors = Reading::Value(Sensors {
        devices: Reading::Value(vec![SensorDevice {
            hwmon: "hwmon3".to_owned(),
            driver: Reading::Value(id.driver.clone()),
            device: Reading::Value(id.device.clone()),
            channels: Reading::Value(vec![Channel {
                id: Some(id),
                kind: ChannelKind::Temperature,
                index: 1,
                label: Reading::Value("Package id 0".to_owned()),
                value: Reading::Value(millidegrees),
                limits: Vec::new(),
            }]),
        }]),
    });
    sample
}

fn memory_state() -> RunState {
    RunState::new(Setup {
        steps: vec![StepSetup {
            kind: Kind::Memory,
            layout: Some(Layout::Memory {
                threads: 1,
                rounds: None,
                patterns: Vec::new(),
            }),
        }],
        on_failure: OnFailure::Stop,
        cpus: vec![0, 1],
        cores: BTreeMap::new(),
    })
}

#[test]
fn a_temperature_stop_ends_a_run_while_it_prepares() {
    let preference = |enabled, user_limit| TemperaturePreference {
        enabled,
        user_limit,
    };
    // The processor reports 100 °C; the samples read 79, 85 and 101 °C.
    let cases = [
        (preference(false, Some(80_000)), None),
        (
            preference(true, Some(80_000)),
            Some((85_000, 80_000, LimitSource::User)),
        ),
        (
            preference(true, None),
            Some((101_000, 100_000, LimitSource::Reported)),
        ),
    ];
    for (preference, expected) in cases {
        let bench = Bench::new();
        let (samples, received) = std::sync::mpsc::channel();
        let lock = ActiveRun::acquire(&bench.runtime()).unwrap();
        let plan = Plan {
            kind: Kind::Memory,
            span: Span::UntilStopped,
            work: Work::Memory(memory(bench.fake("ramtest", "prepare"))),
        };
        let mut settings = bench.settings(plan, FirstError::GoOn);
        settings.safety = Safety {
            limit: limit_in_force(preference, Some(100_000)),
            stop_on_battery: true,
            temperatures: vec![processor_id()],
        };
        let handle = supervisor::start(settings, lock, clock(), Some(received)).unwrap();
        // The samples come once the worker is taking its memory.
        let mut events = Vec::new();
        while !events
            .iter()
            .any(|event: &RunEvent| matches!(event.kind, EventKind::MemoryPreparing { .. }))
        {
            events.push(handle.events().recv_timeout(PATIENCE).unwrap());
        }
        for (tick, millidegrees) in [(0, 79_000), (1, 85_000), (2, 101_000)] {
            samples.send(heat(tick, millidegrees)).unwrap();
        }
        if expected.is_none() {
            thread::sleep(Duration::from_millis(500));
            assert!(handle.send(Command::Stop(StopReason::User)));
        }
        events.extend(collect(handle));
        let stops: Vec<StopReason> = events
            .iter()
            .filter_map(|event| match event.kind {
                EventKind::Stopping(reason) => Some(reason),
                _ => None,
            })
            .collect();
        let Some((reached, millidegrees, source)) = expected else {
            assert_eq!(stops, [StopReason::User], "{preference:?}");
            continue;
        };
        let stop = SafetyStop::Temperature {
            reached,
            limit: Limit {
                millidegrees,
                source,
            },
        };
        assert_eq!(stops, [StopReason::Safety(stop)], "{preference:?}");
        let mut state = memory_state();
        for event in &events {
            if matches!(event.kind, EventKind::Stopping(_)) {
                assert_eq!(state.phase(), Phase::Preparing, "{preference:?}");
            }
            state.apply(event);
        }
        assert_eq!(
            state.outcome().map(|outcome| outcome.verdict.clone()),
            Some(Verdict::Aborted(AbortReason::Safety(stop)))
        );
    }
}

#[test]
fn a_worker_that_backs_off_is_the_safety_stop_short_of_memory() {
    let short = StopReason::Safety(SafetyStop::ShortOfMemory);
    let run = |script| {
        let bench = Bench::new();
        let events = memory_case(script)(&bench);
        assert_eq!(
            count(&events, |kind| *kind == EventKind::Stopping(short)),
            1,
            "{script}"
        );
        let mut state = memory_state();
        for event in &events {
            state.apply(event);
        }
        state
    };
    let state = run("back-off");
    let outcome = state.outcome().unwrap();
    assert_eq!(
        outcome.verdict,
        Verdict::Aborted(AbortReason::Safety(SafetyStop::ShortOfMemory))
    );
    assert!(
        state
            .log()
            .0
            .any(|entry| entry.kind == LogKind::Stop(short))
    );
    // A safety stop after an error: the run stays failed.
    let state = run("swap");
    let outcome = state.outcome().unwrap();
    assert_eq!(outcome.verdict, Verdict::Failed);
    assert_eq!(
        outcome.then,
        Some(Then::Aborted(AbortReason::Safety(
            SafetyStop::ShortOfMemory
        )))
    );
}

/// A laptop's supplies, on mains or on battery.
fn laptop(mains: bool) -> Power {
    let supply = |name: &str, kind: &str| PowerSupply {
        name: name.to_owned(),
        kind: Reading::Value(kind.to_owned()),
        scope: none(),
        online: if kind == "Mains" {
            Reading::Value(mains)
        } else {
            none()
        },
        status: none(),
        current_ua: none(),
        voltage_uv: none(),
        power_uw: none(),
        capacity: none(),
        path: none(),
    };
    Power {
        supplies: Reading::Value(vec![supply("AC", "Mains"), supply("BAT0", "Battery")]),
        zones: none(),
    }
}

#[test]
fn a_switch_to_battery_stops_the_run_or_is_an_event() {
    for stop_on_battery in [true, false] {
        let bench = Bench::new();
        let (samples, received) = std::sync::mpsc::channel();
        let lock = ActiveRun::acquire(&bench.runtime()).unwrap();
        let plan = all_cores(bench.fake("mlucas", "run"), vec![0], Span::UntilStopped);
        let mut settings = bench.settings(plan, FirstError::GoOn);
        settings.safety = Safety {
            limit: None,
            stop_on_battery,
            temperatures: Vec::new(),
        };
        let handle = supervisor::start(settings, lock, clock(), Some(received)).unwrap();
        for (tick, mains) in [(0, true), (1, false), (2, false)] {
            let mut sample = sample(tick, 0);
            sample.power = Reading::Value(laptop(mains));
            samples.send(sample).unwrap();
        }
        if !stop_on_battery {
            thread::sleep(Duration::from_millis(500));
            assert!(handle.send(Command::Stop(StopReason::User)));
        }
        let events = collect(handle);
        let stops: Vec<StopReason> = events
            .iter()
            .filter_map(|event| match event.kind {
                EventKind::Stopping(reason) => Some(reason),
                _ => None,
            })
            .collect();
        let switched = count(&events, |kind| *kind == EventKind::SwitchedToBattery);
        let mut state = RunState::new(Setup {
            steps: vec![StepSetup {
                kind: Kind::AllCores,
                layout: Some(Layout::Selected {
                    cpus: BTreeSet::from([0]),
                }),
            }],
            on_failure: OnFailure::Stop,
            cpus: vec![0],
            cores: BTreeMap::new(),
        });
        for event in &events {
            state.apply(event);
        }
        let verdict = state.outcome().map(|outcome| outcome.verdict.clone());
        if stop_on_battery {
            assert_eq!(stops, [StopReason::Safety(SafetyStop::Battery)]);
            assert_eq!(switched, 0);
            assert_eq!(
                verdict,
                Some(Verdict::Aborted(AbortReason::Safety(SafetyStop::Battery)))
            );
        } else {
            // The run went on until the user stopped it.
            assert_eq!(stops, [StopReason::User]);
            assert_eq!(switched, 1);
            assert_eq!(verdict, Some(Verdict::Stopped));
        }
    }
}

// The load pattern (docs/architecture.md, "Load pattern").

/// One Core by Core turn on CPU 0 under `load`, `dwell` long, with `script`.
fn one_turn(bench: &Bench, script: &str, load: LoadPattern, dwell: Duration) -> Plan {
    Plan {
        kind: Kind::CoreByCore,
        span: Span::Rounds(1),
        work: Work::CoreByCore {
            mlucas: mlucas(bench.fake("mlucas", script)),
            turns: vec![Turn {
                core: CoreRef {
                    package: 0,
                    core: 0,
                },
                cpus: vec![0],
            }],
            order: CoreOrder::InSequence,
            ranks: None,
            time_on_each_core: dwell,
            load,
        },
    }
}

/// A watchdog of `watchdog` for every Mlucas size.
fn watched(watchdog: Duration) -> supervisor::Bounds {
    supervisor::Bounds {
        mlucas: [watchdog; 3],
        ..BOUNDS
    }
}

fn turn_load(events: &[RunEvent]) -> Vec<Option<engine::supervisor::LoadIdle>> {
    events
        .iter()
        .filter_map(|event| match &event.kind {
            EventKind::TurnEnded { load, .. } => Some(*load),
            _ => None,
        })
        .collect()
}

fn aborts(events: &[RunEvent]) -> Vec<engine::supervisor::Abort> {
    events
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::Aborted(abort) => Some(abort),
            _ => None,
        })
        .collect()
}

#[test]
fn a_healthy_pause_longer_than_the_watchdog_is_no_hang_and_counts_as_pauses() {
    let bench = Bench::new();
    // A 1 s idle window against a 900 ms watchdog: only the active clock keeps them apart. The
    // watchdog leaves 800 ms for a resume a loaded machine delivers late, which the active clock
    // counts as silence (a 300 ms watchdog under Rapid Load and Idle failed on a busy CI runner).
    let plan = one_turn(
        &bench,
        "run",
        LoadPattern::LoadAndIdle,
        Duration::from_millis(11_300),
    );
    let layout = Layout::of(&plan, BTreeSet::new());
    let settings = supervisor::Settings {
        bounds: watched(Duration::from_millis(900)),
        ..bench.settings(plan, FirstError::GoOn)
    };
    let events = bench.run_with(settings, clock(), |_| {});
    assert!(errors(&events).is_empty(), "{events:#?}");
    assert_eq!(result(&events, Unit::Cpu(0)), Some(UnitResult::Passed));
    let load = turn_load(&events);
    let Some(Some(load)) = load.first().copied() else {
        panic!("{load:?}");
    };
    assert_eq!(load.pattern, LoadPattern::LoadAndIdle);
    assert!(load.pauses >= 1, "{load:?}");
    // What the window shows, live and replayed alike, is what the turn reported.
    let mut state = RunState::new(Setup {
        steps: vec![StepSetup {
            kind: Kind::CoreByCore,
            layout: Some(layout),
        }],
        on_failure: OnFailure::Stop,
        cpus: vec![0],
        cores: BTreeMap::new(),
    });
    for event in &events {
        state.apply(event);
    }
    let core = CoreRef {
        package: 0,
        core: 0,
    };
    let (pattern, pauses) = state.pauses().unwrap();
    assert_eq!(pattern, LoadPattern::LoadAndIdle);
    assert_eq!(pauses.get(&core), Some(&load.pauses));
}

#[test]
fn switch_lines_withheld_change_no_verdict_and_no_pause() {
    let bench = Bench::new();
    // As in the healthy pause above: a 1 s idle window against a 900 ms watchdog.
    let plan = one_turn(
        &bench,
        "run",
        LoadPattern::LoadAndIdle,
        Duration::from_millis(11_300),
    );
    let settings = supervisor::Settings {
        guard: bench.guard_with("quiet-guard", "--test-withhold-switch-lines"),
        bounds: watched(Duration::from_millis(900)),
        ..bench.settings(plan, FirstError::GoOn)
    };
    let events = bench.run_with(settings, clock(), |_| {});
    assert!(errors(&events).is_empty(), "{events:#?}");
    assert_eq!(result(&events, Unit::Cpu(0)), Some(UnitResult::Passed));
    let load = turn_load(&events);
    assert!(
        matches!(load.as_slice(), [Some(load)] if load.pauses >= 1),
        "{load:?}"
    );
}

#[test]
fn a_resume_missed_before_the_scheduled_end_aborts_the_turn_and_never_passes() {
    let bench = Bench::new();
    let marker = bench.directory.path().join("skipped");
    // Load from 0 to 500 ms, idle to 1 s, load to 1.5 s: the CONT at 1 s is skipped, and the turn
    // ends at 1.25 s, in the middle of the load window, with that resume still unconfirmed. The
    // watchdog of 60 s cannot fire first.
    let plan = one_turn(
        &bench,
        "run",
        LoadPattern::RapidLoadAndIdle,
        Duration::from_millis(1_250),
    );
    let settings = supervisor::Settings {
        guard: bench.guard_with(
            "unresuming-guard",
            &format!("--test-skip-resume '{}'", marker.display()),
        ),
        bounds: watched(Duration::from_secs(60)),
        ..bench.settings(plan, FirstError::GoOn)
    };
    let events = bench.run_with(settings, clock(), |_| {});
    assert!(marker.exists(), "the resume was never skipped");
    assert_eq!(
        aborts(&events),
        [engine::supervisor::Abort::GuardFailed],
        "{events:#?}"
    );
    assert_eq!(result(&events, Unit::Cpu(0)), Some(UnitResult::Aborted));
    assert!(
        !events.iter().any(|event| matches!(
            event.kind,
            EventKind::Ended {
                result: UnitResult::Passed,
                ..
            }
        )),
        "{events:#?}"
    );
}

#[test]
fn a_stop_is_never_made_a_hang_but_a_scheduled_end_still_is() {
    // The engine verifies for 300 ms, then goes silent and ignores SIGTERM; the watchdog is
    // 600 ms, the grace 1 s.
    let bounds = supervisor::Bounds {
        grace: Duration::from_secs(1),
        ..watched(Duration::from_millis(600))
    };
    // A stop at 500 ms: the watchdog would fire at 900 ms, during the stop's grace.
    let bench = Bench::new();
    let plan = all_cores(
        bench.fake("mlucas", "verify-then-hang"),
        vec![0],
        Span::UntilStopped,
    );
    let settings = supervisor::Settings {
        bounds,
        ..bench.settings(plan, FirstError::GoOn)
    };
    let events = bench.run_with(settings, clock(), |handle| {
        thread::sleep(Duration::from_millis(500));
        assert!(handle.send(Command::Stop(StopReason::User)));
    });
    assert!(errors(&events).is_empty(), "{events:#?}");
    assert_eq!(
        result(&events, Unit::Cpu(0)),
        Some(UnitResult::NoErrorsBeforeStop)
    );
    // The same engine at the scheduled end of 500 ms: the watchdog still finds it hung.
    let bench = Bench::new();
    let plan = all_cores(
        bench.fake("mlucas", "verify-then-hang"),
        vec![0],
        Span::Time(Duration::from_millis(500)),
    );
    let settings = supervisor::Settings {
        bounds,
        ..bench.settings(plan, FirstError::GoOn)
    };
    let events = bench.run_with(settings, clock(), |_| {});
    assert_eq!(
        errors(&events).first(),
        Some(&(ErrorKind::Hang, ErrorDetail::None))
    );
}
