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

//! The bridge with a script runner: what reaches the main loop, in what order, and when.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

use engine::{
    lock::{AcquireError, Refused},
    record::WriterDone,
    sequence::OnFailure,
    session::{Ended, LastStepCooling, Planned, StartError, StopRequest},
    state::{Layout, Setup, StepSetup},
    supervisor::{ErrorDetail, ErrorKind, EventKind, RunError, RunEvent, StopReason, Unit},
    test::Kind,
};
use machine::{
    Reading, Reason,
    sampler::Sample,
    sensors::{Channel, ChannelKind, SensorDevice, SensorId, Sensors},
};

use super::{
    reduce::{Line, Series},
    runner::{Script, ScriptEnd},
    *,
};

/// Iterates `context` until `done` holds, failing after `within`.
#[expect(
    clippy::disallowed_methods,
    reason = "a test's own deadline, not the code's time"
)]
fn until(context: &glib::MainContext, within: Duration, what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + within;
    while !done() {
        assert!(Instant::now() < deadline, "{what} not within {within:?}");
        if !context.iteration(false) {
            thread::sleep(Duration::from_millis(5));
        }
    }
}

fn with_context(test: impl FnOnce(&glib::MainContext)) {
    let context = glib::MainContext::new();
    context
        .with_thread_default(|| test(&context))
        .expect("the context is free");
}

fn setup() -> Setup {
    Setup {
        steps: vec![StepSetup {
            kind: Kind::AllCores,
            layout: Some(Layout::Selected {
                cpus: BTreeSet::from([0, 1]),
            }),
        }],
        on_failure: OnFailure::GoOn,
        cpus: vec![0, 1],
        cores: BTreeMap::new(),
    }
}

fn sensor() -> SensorId {
    SensorId {
        driver: "k10temp".to_owned(),
        device: "pci0000:00/0000:00:18.3".to_owned(),
        channel: "temp1".to_owned(),
    }
}

fn event(at: Duration, kind: EventKind) -> RunEvent {
    RunEvent {
        generation: 1,
        at,
        kind,
    }
}

fn secs(secs: u64) -> Duration {
    Duration::from_secs(secs)
}

/// A sample at `at` whose package temperature is `millidegrees`.
fn sample(tick: u64, at: Duration, millidegrees: i64) -> RunEvent {
    let channel = Channel {
        id: Some(sensor()),
        kind: ChannelKind::Temperature,
        index: 1,
        label: Reading::Value("Tctl".to_owned()),
        value: Reading::Value(millidegrees),
        limits: Vec::new(),
    };
    let device = SensorDevice {
        hwmon: "hwmon0".to_owned(),
        driver: Reading::Value("k10temp".to_owned()),
        device: Reading::Value("pci0000:00/0000:00:18.3".to_owned()),
        channels: Reading::Value(vec![channel]),
    };
    event(
        at,
        EventKind::Sample(Box::new(Sample {
            tick,
            at,
            clocks: Reading::NoValue(Reason::NotSampled),
            load: Reading::NoValue(Reason::NotSampled),
            sensors: Reading::Value(Sensors {
                devices: Reading::Value(vec![device]),
            }),
            counters: Reading::NoValue(Reason::NotSampled),
            pressure: Reading::NoValue(Reason::NotSampled),
            power: Reading::NoValue(Reason::NotSampled),
        })),
    )
}

fn error(at: Duration, cpu: u32) -> RunEvent {
    event(
        at,
        EventKind::Error(RunError {
            kind: ErrorKind::WrongResult,
            unit: Unit::Cpu(cpu),
            detail: ErrorDetail::None,
            output: None,
            temperature: None,
            clock_khz: None,
        }),
    )
}

/// What a script returns: a record that was saved.
fn saved() -> ScriptEnd {
    Box::new(|_| {
        Ok(Ended {
            directory: PathBuf::from("/runs/scripted"),
            outcome: None,
            saved: Err(engine::record::SaveError::NotOver),
            writer: WriterDone::default(),
        })
    })
}

fn script(events: Vec<RunEvent>, speed: u32, end: ScriptEnd) -> Runner {
    Runner::Script(Script {
        setup: setup(),
        events,
        speed,
        end,
        cooling: None,
    })
}

/// A run that goes on until stopped: started, and nothing after.
fn until_stopped() -> Runner {
    script(
        vec![
            event(Duration::ZERO, EventKind::Started),
            event(secs(3600), EventKind::Finished),
        ],
        1,
        saved(),
    )
}

#[test]
fn a_message_of_an_earlier_run_is_dropped() {
    with_context(|context| {
        let run = StressRun::new();
        assert!(run.start_runner("All Cores", until_stopped()));
        until(context, secs(5), "the run going live", || {
            run.lifecycle() == Lifecycle::Live
        });
        let earlier = reduce::Message {
            run: run.number() - 1,
            body: reduce::Body::Event(Box::new(error(secs(1), 0))),
        };
        assert!(!run.receive(earlier));
        assert_eq!(run.errors(), 0);
        run.stop(StopRequest::User);
        until(context, secs(5), "the end", || {
            run.lifecycle() == Lifecycle::Ended
        });
    });
}

#[test]
fn a_flood_with_the_main_loop_stalled_keeps_its_peak_its_errors_and_its_last_sample() {
    with_context(|context| {
        let run = StressRun::new();
        let mut events = vec![event(Duration::ZERO, EventKind::Started)];
        for tick in 1..=3000 {
            let value = match tick {
                1500 => 99_000,
                3000 => 61_000,
                _ => 50_000,
            };
            events.push(sample(tick, secs(tick), value));
            if tick % 1000 == 0 {
                events.push(error(secs(tick), 0));
            }
        }
        events.push(event(secs(3000), EventKind::Finished));
        let count = events.len();
        let changes = std::rc::Rc::new(std::cell::Cell::new(0_u32));
        let counted = std::rc::Rc::clone(&changes);
        run.connect_changed(move |_| counted.set(counted.get() + 1));
        assert!(run.start_runner("All Cores", script(events, 6000, saved())));
        // The main loop does not run while the script plays: everything waits in the channel.
        thread::sleep(Duration::from_millis(1500));
        until(context, secs(10), "the end", || {
            run.lifecycle() == Lifecycle::Ended
        });
        let snapshot = run.snapshot();
        let line = Line::Sensor(ChannelKind::Temperature, sensor());
        assert_eq!(snapshot.statistics[&line].max, 99_000);
        assert_eq!(snapshot.lines[&line].highest(), Some(99_000));
        assert_eq!(snapshot.latest[&line], 61_000);
        assert_eq!(snapshot.samples, 3000);
        assert_eq!(snapshot.elapsed, secs(3000));
        assert_eq!(run.elapsed(), 3000);
        assert_eq!(run.errors(), 3);
        assert_eq!(run.error_list().n_items(), 3);
        assert!(count > 3000);
        // Samples do not reach the main loop one by one.
        assert!(changes.get() < 100, "{} changes", changes.get());
        assert_eq!(snapshot.statistics[&line].average(), 50_020);
    });
}

#[test]
fn the_elapsed_time_advances_between_events() {
    with_context(|context| {
        let run = StressRun::new();
        let events = vec![
            event(Duration::ZERO, EventKind::Started),
            event(secs(600), EventKind::Finished),
        ];
        assert!(run.start_runner("All Cores", script(events, 20, saved())));
        until(context, secs(5), "20 s into the run", || {
            run.elapsed() >= 20
        });
        assert_eq!(run.lifecycle(), Lifecycle::Live);
        run.stop(StopRequest::WindowClosed);
        until(context, secs(5), "the end", || {
            run.lifecycle() == Lifecycle::Ended
        });
        let stopped = run.with_state(|state| {
            state.is_some_and(|state| {
                state.log().0.any(|entry| {
                    entry.kind == engine::state::LogKind::Stop(StopReason::WindowClosed)
                })
            })
        });
        assert!(stopped);
    });
}

#[test]
fn a_refusal_leaves_no_run() {
    with_context(|context| {
        let run = StressRun::new();
        let refused: ScriptEnd = Box::new(|_| {
            Err(StartError::Lock(AcquireError::Refused(
                Refused::AlreadyRunning,
            )))
        });
        assert!(run.start_runner("All Cores", script(Vec::new(), 1, refused)));
        until(context, secs(5), "the refusal", || run.end().is_some());
        assert_eq!(run.lifecycle(), Lifecycle::Idle);
        assert_eq!(
            run.end(),
            Some(End::Refused("A test is already running".to_owned()))
        );
        assert!(run.with_state(|state| state.is_none()));
    });
}

#[test]
fn a_second_start_while_one_is_live_is_refused_without_touching_it() {
    with_context(|context| {
        let run = StressRun::new();
        assert!(run.start_runner("All Cores", until_stopped()));
        let number = run.number();
        assert!(!run.start_runner("Memory", until_stopped()));
        assert_eq!((run.number(), run.title().as_str()), (number, "All Cores"));
        run.stop(StopRequest::User);
        until(context, secs(5), "the end", || {
            run.lifecycle() == Lifecycle::Ended
        });
        assert!(!run.busy());
    });
}

#[test]
fn the_run_stays_busy_while_ending_and_ends_after_every_event() {
    with_context(|context| {
        let run = StressRun::new();
        let events = vec![
            event(Duration::ZERO, EventKind::Started),
            error(secs(1), 1),
            event(secs(2), EventKind::Finished),
        ];
        let slow: ScriptEnd = Box::new(|stop| {
            thread::sleep(Duration::from_millis(400));
            saved()(stop)
        });
        assert!(run.start_runner("All Cores", script(events, 10, slow)));
        until(context, secs(5), "the last event", || {
            run.lifecycle() == Lifecycle::Ending
        });
        assert!(run.busy());
        assert_eq!(run.errors(), 1);
        until(context, secs(5), "the end", || {
            run.lifecycle() == Lifecycle::Ended
        });
        assert!(!run.busy());
        assert!(matches!(run.end(), Some(End::Finished { .. })));
    });
}

/// A Cooling run of one step on CPUs 0 and 1, its package sensor [`sensor`]: what a session
/// would plan, with an engine that does not exist.
fn cooling_planned() -> Planned {
    use engine::{
        plan::{FftLength, Mlucas, Plan, Span, Work},
        record::{FORMAT, RunInfo},
        safety::Safety,
        supervisor::FirstError,
        test::SettleSensor,
    };
    let mut setup = setup();
    setup.steps[0].kind = Kind::Cooling;
    Planned {
        info: RunInfo {
            origin: None,
            format: FORMAT,
            title: "Cooling".to_owned(),
            setup,
            safety: Safety {
                temperatures: vec![sensor()],
                ..Safety::default()
            },
            first_error: FirstError::GoOn,
            started_unix_ms: 0,
            versions: BTreeMap::new(),
            snapshot: serde_json::Value::Null,
        },
        plans: vec![Ok(Plan {
            kind: Kind::Cooling,
            span: Span::Settle {
                maximum: secs(1200),
                sensor: SettleSensor::Automatic,
            },
            work: Work::Mlucas {
                mlucas: Mlucas {
                    build: machine::features::MlucasBuild::Sse2,
                    program: PathBuf::from("/nonexistent/mlucas"),
                    lengths: vec![FftLength {
                        kilo: 64,
                        iterations: 100,
                    }],
                    slice: secs(60),
                },
                cpus: vec![0, 1],
            },
        })],
    }
}

#[test]
fn the_cooling_result_is_the_one_of_the_events_fed_directly() {
    with_context(|context| {
        let planned = cooling_planned();
        let mut events = vec![event(Duration::ZERO, EventKind::Started)];
        for tick in 1..=600 {
            let rising = 40_000 + i64::try_from(tick.min(300)).expect("small") * 150;
            events.push(sample(tick, secs(tick), rising));
        }
        events.push(event(secs(600), EventKind::Finished));
        let mut direct = LastStepCooling::of(&planned, Some(100_000)).expect("a Cooling step");
        for each in &events {
            direct.observe(each);
        }
        let expected = direct.result();
        assert!(expected.is_some(), "the events give a result");
        let run = StressRun::new();
        let runner = Runner::Script(Script {
            setup: planned.info.setup.clone(),
            events,
            speed: 6000,
            end: saved(),
            cooling: LastStepCooling::of(&planned, Some(100_000)),
        });
        assert!(run.start_runner("Cooling", runner));
        thread::sleep(Duration::from_millis(300));
        until(context, secs(10), "the end", || {
            run.lifecycle() == Lifecycle::Ended
        });
        assert_eq!(run.snapshot().cooling, expected);
    });
}

#[test]
fn a_final_sample_just_after_a_snapshot_is_in_the_end() {
    with_context(|context| {
        let run = StressRun::new();
        let last = Duration::from_millis(1100);
        let events = vec![
            event(Duration::ZERO, EventKind::Started),
            sample(1, Duration::from_millis(10), 50_000),
            sample(2, last, 77_000),
            event(last, EventKind::Finished),
        ];
        assert!(run.start_runner("All Cores", script(events, 1, saved())));
        until(context, secs(10), "the end", || {
            run.lifecycle() == Lifecycle::Ended
        });
        let snapshot = run.snapshot();
        let line = Line::Sensor(ChannelKind::Temperature, sensor());
        assert_eq!(snapshot.latest[&line], 77_000);
        assert_eq!(snapshot.statistics[&line].max, 77_000);
        assert_eq!(snapshot.lines[&line].highest(), Some(77_000));
        assert_eq!(snapshot.elapsed, last);
        assert_eq!(run.elapsed(), 1);
    });
}

#[test]
fn a_stop_makes_the_run_ending_until_the_session_returns() {
    with_context(|context| {
        let run = StressRun::new();
        let slow: ScriptEnd = Box::new(|stop| {
            thread::sleep(Duration::from_millis(400));
            saved()(stop)
        });
        let events = vec![
            event(Duration::ZERO, EventKind::Started),
            event(secs(3600), EventKind::Finished),
        ];
        assert!(run.start_runner("All Cores", script(events, 1, slow)));
        until(context, secs(5), "the run going live", || {
            run.lifecycle() == Lifecycle::Live
        });
        run.stop(StopRequest::User);
        until(context, secs(5), "the stop", || {
            run.lifecycle() == Lifecycle::Ending
        });
        assert!(run.busy());
        until(context, secs(5), "the end", || {
            run.lifecycle() == Lifecycle::Ended
        });
    });
}

#[test]
fn messages_that_end_before_the_end_end_the_run_as_lost() {
    with_context(|context| {
        let run = StressRun::new();
        run.begin("All Cores");
        let (sender, receiver) = async_channel::unbounded();
        run.listen(run.number(), receiver);
        drop(sender);
        until(context, secs(5), "the end", || {
            run.lifecycle() == Lifecycle::Ended
        });
        assert_eq!(run.end(), Some(End::Lost));
    });
}

#[test]
fn a_later_step_that_cannot_start_names_the_step() {
    with_context(|context| {
        let run = StressRun::new();
        let mut two = setup();
        two.steps.push(StepSetup {
            kind: Kind::CoreByCore,
            layout: two.steps[0].layout.clone(),
        });
        let events = vec![
            event(Duration::ZERO, EventKind::Started),
            event(secs(1), EventKind::Finished),
        ];
        let failed: ScriptEnd =
            Box::new(|_| Err(StartError::Start(std::io::Error::other("no room"))));
        let runner = Runner::Script(Script {
            setup: two,
            events,
            speed: 10,
            end: failed,
            cooling: None,
        });
        assert!(run.start_runner("Steps", runner));
        until(context, secs(5), "the end", || {
            run.lifecycle() == Lifecycle::Ended
        });
        assert_eq!(
            run.end(),
            Some(End::Failed(
                "Step 2 of 2, Core by Core, could not be started: no room".to_owned()
            ))
        );
    });
}

#[test]
fn an_unwritable_lock_directory_is_an_alert_not_the_busy_toast() {
    use std::os::unix::fs::PermissionsExt;

    with_context(|context| {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let runtime = directory.path().join("runtime");
        std::fs::create_dir(&runtime).expect("the runtime directory");
        std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o500))
            .expect("read-only");
        let runner = Runner::Session {
            planned: Box::new(cooling_planned()),
            environment: engine::session::Environment {
                guard: PathBuf::from("/nonexistent/gst-engine-guard"),
                runtime: runtime.clone(),
                runs: directory.path().join("runs"),
                bounds: engine::supervisor::Bounds::DEFAULT,
                clock: std::sync::Arc::new(machine::time::SystemClock::new()),
                sources: Box::new(Vec::new),
            },
            temperature_limit: None,
            outline: Box::default(),
        };
        let run = StressRun::new();
        assert!(run.start_runner("Cooling", runner));
        until(context, secs(10), "the end", || run.end().is_some());
        std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700))
            .expect("writable again");
        assert!(matches!(run.end(), Some(End::Failed(_))), "{:?}", run.end());
        assert_eq!(run.lifecycle(), Lifecycle::Ended);
    });
}

#[test]
fn a_series_widens_without_losing_a_peak() {
    let mut series = Series::default();
    for second in 0..5000 {
        series.push(secs(second), if second == 4321 { 7 } else { 1 });
    }
    assert!(series.buckets().len() <= reduce::BUCKETS);
    assert!(series.width() > secs(1));
    assert_eq!(series.highest(), Some(7));
    assert_eq!(series.buckets().first().map(|bucket| bucket.min), Some(1));
}

/// A sample at `at` with each CPU's clock in kHz and each CPU's throttle count and time in ms.
fn counted(at: Duration, khz: u64, throttle: &[(u32, u64, u64)]) -> RunEvent {
    use machine::{
        clock::{ClockSource, Clocks, CpuClock, Frequency},
        counters::{Counters, Interrupts, Throttle},
    };
    const fn none<T>() -> Reading<T> {
        Reading::NoValue(Reason::NotSampled)
    }
    let cpus = [0, 1]
        .into_iter()
        .map(|id| CpuClock {
            id,
            current: Reading::Value(Frequency {
                khz,
                source: ClockSource::Momentary,
            }),
            driver: none(),
            governor: none(),
            min_khz: none(),
            max_khz: none(),
            base_khz: none(),
        })
        .collect();
    let throttle = throttle
        .iter()
        .map(|(cpu, count, ms)| {
            (
                *cpu,
                Reading::Value(Throttle {
                    core_count: *count,
                    core_time_ms: Reading::Value(*ms),
                    package_count: none(),
                    package_time_ms: none(),
                }),
            )
        })
        .collect();
    event(
        at,
        EventKind::Sample(Box::new(Sample {
            tick: at.as_secs(),
            at,
            clocks: Reading::Value(Clocks {
                cpus: Reading::Value(cpus),
            }),
            load: none(),
            sensors: none(),
            counters: Reading::Value(Counters {
                throttle: Reading::Value(throttle),
                interrupts: Interrupts {
                    machine_check: none(),
                    thermal: none(),
                    deferred_error: none(),
                },
                edac: none(),
                machine_check_banks: none(),
            }),
            pressure: none(),
            power: none(),
        })),
    )
}

#[test]
fn the_reducer_counts_throttling_once_a_core_and_each_steps_mean_clock() {
    // CPUs 0 and 1 are the two threads of one core: its count is taken once.
    let mut setup = setup();
    let core = engine::test::CoreRef {
        package: 0,
        core: 0,
    };
    setup.cores = BTreeMap::from([(0, core), (1, core)]);
    let mut reducer = reduce::Reducer::new(setup, None);
    for event in [
        counted(secs(0), 4_000_000, &[(0, 10, 1000), (1, 10, 1000)]),
        event(secs(1), EventKind::Started),
        counted(secs(2), 3_000_000, &[(0, 12, 4000), (1, 12, 4000)]),
        counted(secs(3), 3_600_000, &[(0, 13, 15_000), (1, 13, 15_000)]),
    ] {
        reducer.take(&event);
    }
    let snapshot = reducer.snapshot(secs(3));
    assert_eq!(
        snapshot.throttled,
        Some(reduce::Throttled {
            events: 3,
            time: secs(14),
        })
    );
    // The step's mean clock leaves out the sample before its start; the run's keeps it.
    let step = snapshot.step_clock.unwrap();
    assert_eq!(
        (step.min, step.max, step.average()),
        (3_000_000, 3_600_000, 3_300_000)
    );
    assert_eq!(snapshot.statistics[&Line::MeanClock].max, 4_000_000);
    // The next step starts its own.
    reducer.take(&event(secs(4), EventKind::Started));
    assert_eq!(reducer.snapshot(secs(4)).step_clock, None);
}
