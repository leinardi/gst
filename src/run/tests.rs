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
        private: engine::record::RunPrivate::default(),
        reported_limit: None,
        info: RunInfo {
            definition: None,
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
            sensors: None,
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
    with_context(|context| {
        let directory = tempfile::tempdir().expect("a temporary directory");
        // A file where the runtime directory should be: the lock directory cannot be made under
        // it even by root, as the Flatpak builder runs the tests, where a read-only mode would not
        // stop a write.
        let runtime = directory.path().join("runtime");
        std::fs::write(&runtime, b"").expect("the runtime file");
        let runner = Runner::Session {
            planned: Box::new(cooling_planned()),
            environment: engine::session::Environment {
                guard: PathBuf::from("/nonexistent/cautes-engine-guard"),
                runtime: runtime.clone(),
                runs: directory.path().join("runs"),
                bounds: engine::supervisor::Bounds::DEFAULT,
                clock: std::sync::Arc::new(machine::time::SystemClock::new()),
                sources: Box::new(Vec::new),
                machine: None,
            },
            temperature_limit: None,
            outline: Box::default(),
        };
        let run = StressRun::new();
        assert!(run.start_runner("Cooling", runner));
        until(context, secs(10), "the end", || run.end().is_some());
        assert!(matches!(run.end(), Some(End::Failed(_))), "{:?}", run.end());
        assert_eq!(run.lifecycle(), Lifecycle::Ended);
    });
}

#[test]
fn a_series_keeps_the_whole_run_bounded_and_the_recent_seconds_whole() {
    // A line the graph does not draw: the whole run's tier alone, widened without losing a peak.
    let mut other = Series::default();
    for second in 0..5000 {
        other.push(secs(second), if second == 4321 { 7 } else { 1 });
    }
    assert!(other.len() <= reduce::BUCKETS);
    assert!(other.width() > secs(1));
    assert_eq!(other.highest(), Some(7));
    assert_eq!(other.whole().first().map(|bucket| bucket.min), Some(1));
    // A line of the graph: every second of the recent tier, two samples of one second in one
    // bucket, across the edge of a chunk.
    let mut drawn = Series::with_recent();
    for second in 0..5000 {
        drawn.push(secs(second), if second == 4321 { 7 } else { 1 });
    }
    drawn.push(Duration::from_millis(4_999_500), 9);
    assert_eq!(drawn.highest(), Some(9));
    let window: Vec<_> = drawn.between(secs(4320), secs(4322)).collect();
    assert_eq!(window.len(), 3);
    assert_eq!((window[1].0.max, window[1].1), (7, secs(1)));
    assert_eq!(drawn.between(secs(598), secs(601)).count(), 4);
    assert_eq!(drawn.at(secs(4321)).map(|(bucket, _)| bucket.max), Some(7));
    assert_eq!(
        drawn
            .at(Duration::from_millis(4_321_500))
            .map(|(bucket, _)| bucket.start),
        Some(secs(4321))
    );
    let (last, _) = drawn.at(secs(9999)).unwrap();
    assert_eq!((last.min, last.max), (1, 9));
    assert!(Series::default().at(secs(1)).is_none());
    // Three days: both tiers stay within their bounds, the oldest seconds in the whole run's tier.
    let mut days = Series::with_recent();
    for second in 0..3 * 24 * 3600 {
        days.push(secs(second), i64::try_from(second % 977).unwrap());
    }
    let recent = usize::try_from(reduce::RECENT.as_secs()).unwrap();
    assert!(
        days.len() <= reduce::BUCKETS + recent + 600,
        "{} buckets",
        days.len()
    );
    let (old, width) = days.at(secs(3600)).unwrap();
    assert!(
        width > secs(60),
        "an hour in, the whole run's tier: {width:?}"
    );
    let peak = (old.start.as_secs()..old.start.as_secs() + width.as_secs())
        .map(|second| i64::try_from(second % 977).unwrap())
        .max();
    assert_eq!(Some(old.max), peak, "its peak kept");
    let (now, width) = days.at(secs(3 * 24 * 3600 - 10)).unwrap();
    assert_eq!((now.start, width), (secs(3 * 24 * 3600 - 10), secs(1)));
    let spans: Vec<_> = days.between(secs(0), secs(3 * 24 * 3600)).collect();
    assert!(
        spans
            .windows(2)
            .all(|pair| pair[0].0.start < pair[1].0.start)
    );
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

#[test]
fn a_report_of_endless_rounds_adds_a_bounded_number_of_bands() {
    // A timed memory test has no ceiling: a record could claim any range of rounds.
    let mut memory = setup();
    memory.steps[0].layout = Some(engine::state::Layout::Memory {
        threads: 2,
        rounds: None,
        patterns: Vec::new(),
    });
    let mut reducer = reduce::Reducer::new(memory, None);
    for event in [
        event(secs(0), EventKind::Started),
        event(
            secs(1),
            EventKind::MemoryTaken {
                bytes: 1 << 30,
                locked_bytes: 1 << 30,
            },
        ),
        event(
            secs(9),
            EventKind::MemoryRound {
                first: 1,
                last: u64::MAX - 1,
            },
        ),
    ] {
        reducer.take(&event);
    }
    let bands = reducer.snapshot(secs(9)).bands;
    assert!(bands.len() <= reduce::BUCKETS + 1, "{} bands", bands.len());
    assert_eq!(
        bands.last().map(|band| band.label),
        Some(reduce::BandLabel::Round(u64::MAX))
    );
    // The highest round there is: no round opens after it.
    reducer.take(&event(
        secs(10),
        EventKind::MemoryRound {
            first: u64::MAX,
            last: u64::MAX,
        },
    ));
    let bands = reducer.snapshot(secs(10)).bands;
    assert!(
        bands.len() <= 2 * reduce::BUCKETS + 1,
        "{} bands",
        bands.len()
    );
    let last = bands.last().expect("a band");
    assert_eq!(
        (last.label, last.end),
        (reduce::BandLabel::Round(u64::MAX), Some(secs(10)))
    );
}

#[test]
fn the_reducer_keeps_the_clock_of_each_kind() {
    // CPU 1 is an efficiency core: the highest clock and each kind's mean.
    let mut reducer =
        reduce::Reducer::new(setup(), None).with_efficiency(std::collections::BTreeSet::from([1]));
    reducer.take(&counted(secs(0), 4_000_000, &[]));
    let snapshot = reducer.snapshot(secs(0));
    for line in [
        Line::HighestClock,
        Line::PerformanceClock,
        Line::EfficiencyClock,
    ] {
        assert_eq!(snapshot.latest.get(&line), Some(&4_000_000), "{line:?}");
    }
}

/// The core `core` of the first package.
const fn core(core: u32) -> engine::test::CoreRef {
    engine::test::CoreRef { package: 0, core }
}

#[test]
fn the_reducer_keeps_a_band_for_each_turn_and_round_and_the_throttling() {
    let turn_ended = |number| EventKind::TurnEnded {
        round: 0,
        core: core(number),
        cpus: vec![number],
        completed: true,
        load: None,
    };
    // Core by Core: a band for each turn, the last open while it runs; throttling from its start.
    let mut reducer = reduce::Reducer::new(setup(), None);
    for event in [
        event(secs(0), EventKind::Started),
        event(
            secs(1),
            EventKind::TurnStarted {
                round: 0,
                core: core(0),
                cpus: vec![0],
            },
        ),
        event(secs(5), turn_ended(0)),
        event(
            secs(5),
            EventKind::TurnStarted {
                round: 0,
                core: core(1),
                cpus: vec![1],
            },
        ),
        event(secs(20), EventKind::Throttled { duration: secs(14) }),
    ] {
        reducer.take(&event);
    }
    let snapshot = reducer.snapshot(secs(20));
    assert_eq!(
        *snapshot.bands,
        [
            reduce::Band {
                start: secs(1),
                end: Some(secs(5)),
                label: reduce::BandLabel::Turn(core(0)),
            },
            reduce::Band {
                start: secs(5),
                end: None,
                label: reduce::BandLabel::Turn(core(1)),
            },
        ]
    );
    assert_eq!(*snapshot.throttles, [(secs(6), secs(14))]);
    // The memory test: a band for each round, rounds of one report sharing its time, until the
    // last of four.
    let mut memory = setup();
    memory.steps[0].layout = Some(engine::state::Layout::Memory {
        threads: 2,
        rounds: Some(4),
        patterns: Vec::new(),
    });
    let mut reducer = reduce::Reducer::new(memory, None);
    for event in [
        event(secs(0), EventKind::Started),
        event(
            secs(10),
            EventKind::MemoryTaken {
                bytes: 1,
                locked_bytes: 0,
            },
        ),
        event(secs(30), EventKind::MemoryRound { first: 1, last: 1 }),
        event(secs(70), EventKind::MemoryRound { first: 2, last: 3 }),
    ] {
        reducer.take(&event);
    }
    let rounds: Vec<_> = reducer
        .snapshot(secs(70))
        .bands
        .iter()
        .map(|band| {
            (
                band.start.as_secs(),
                band.end.map(|end| end.as_secs()),
                band.label,
            )
        })
        .collect();
    assert_eq!(
        rounds,
        [
            (10, Some(30), reduce::BandLabel::Round(1)),
            (30, Some(50), reduce::BandLabel::Round(2)),
            (50, Some(70), reduce::BandLabel::Round(3)),
            (70, None, reduce::BandLabel::Round(4)),
        ]
    );
    reducer.take(&event(
        secs(90),
        EventKind::MemoryRound { first: 4, last: 4 },
    ));
    assert_eq!(
        reducer.snapshot(secs(90)).bands.last().map(|band| band.end),
        Some(Some(secs(90))),
        "no fifth round"
    );
}

#[test]
fn the_bands_of_a_sequence_are_its_steps() {
    let mut sequence = setup();
    sequence.steps.push(sequence.steps[0].clone());
    let mut reducer = reduce::Reducer::new(sequence, None);
    for event in [
        event(secs(0), EventKind::Started),
        event(
            secs(1),
            EventKind::TurnStarted {
                round: 0,
                core: core(0),
                cpus: vec![0],
            },
        ),
        event(secs(60), EventKind::Finished),
        event(secs(61), EventKind::Started),
    ] {
        reducer.take(&event);
    }
    let steps: Vec<_> = reducer
        .snapshot(secs(61))
        .bands
        .iter()
        .map(|band| band.label)
        .collect();
    assert_eq!(
        steps,
        [reduce::BandLabel::Step(0), reduce::BandLabel::Step(1)]
    );
}

/// A channel of the board, for the derived power and the pins.
fn board_channel(kind: ChannelKind, index: u32, value: Option<i64>) -> Channel {
    let prefix = match kind {
        ChannelKind::Current => "curr",
        ChannelKind::Voltage => "in",
        ChannelKind::Fan => "fan",
        ChannelKind::Temperature => "temp",
        ChannelKind::Power => "power",
    };
    Channel {
        id: Some(board(&format!("{prefix}{index}"))),
        kind,
        index,
        label: Reading::NoValue(Reason::NoSuchFile),
        value: value.map_or(Reading::NoValue(Reason::NoSuchFile), Reading::Value),
        limits: Vec::new(),
    }
}

/// A sensor of the board.
fn board(channel: &str) -> SensorId {
    SensorId {
        driver: "nct6798".to_owned(),
        device: "platform/nct6775.656".to_owned(),
        channel: channel.to_owned(),
    }
}

/// A sample at `at` of the board's channels `channels`.
fn board_sample(at: Duration, channels: Vec<Channel>) -> RunEvent {
    let device = SensorDevice {
        hwmon: "hwmon3".to_owned(),
        driver: Reading::Value("nct6798".to_owned()),
        device: Reading::Value("platform/nct6775.656".to_owned()),
        channels: Reading::Value(channels),
    };
    event(
        at,
        EventKind::Sample(Box::new(Sample {
            tick: at.as_secs(),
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

#[test]
fn a_missing_reading_clears_the_latest_value_and_leaves_the_statistics() {
    // Task 5: the derived power and a pinned sensor, valid, then missing (an input gone, the pin
    // ambiguous), then valid again.
    let pair = machine::derived::Pair {
        current: board("curr1"),
        voltage: board("in0"),
    };
    let sensors = engine::record::RunSensors {
        pinned: vec![board("fan1"), machine::derived::sensor_id()],
        power: engine::record::PowerSource::Derived(pair),
    };
    let mut reducer = reduce::Reducer::new(setup(), None).with_sensors(&sensors);
    let fan = Line::Sensor(ChannelKind::Fan, board("fan1"));
    let valid = |at, current, voltage, rpm| {
        board_sample(
            secs(at),
            vec![
                board_channel(ChannelKind::Current, 1, Some(current)),
                board_channel(ChannelKind::Voltage, 0, Some(voltage)),
                board_channel(ChannelKind::Fan, 1, Some(rpm)),
            ],
        )
    };
    reducer.take(&valid(1, 10_000, 1_200, 1_000));
    let snapshot = reducer.snapshot(secs(1));
    assert_eq!(snapshot.latest.get(&Line::Derived), Some(&12_000_000));
    assert_eq!(snapshot.latest.get(&fan), Some(&1_000));
    // The voltage input gone and the fan named by two channels: neither has a value now.
    reducer.take(&board_sample(
        secs(2),
        vec![
            board_channel(ChannelKind::Current, 1, Some(10_000)),
            board_channel(ChannelKind::Fan, 1, Some(9_000)),
            board_channel(ChannelKind::Fan, 1, Some(9_000)),
        ],
    ));
    let snapshot = reducer.snapshot(secs(2));
    assert_eq!(snapshot.latest.get(&Line::Derived), None);
    assert_eq!(snapshot.latest.get(&fan), None);
    // Valid again: the values return.
    reducer.take(&valid(3, 20_000, 1_000, 3_000));
    let snapshot = reducer.snapshot(secs(3));
    assert_eq!(snapshot.latest.get(&Line::Derived), Some(&20_000_000));
    assert_eq!(snapshot.latest.get(&fan), Some(&3_000));
    // The statistics hold the valid samples only.
    let derived = snapshot.statistics[&Line::Derived];
    assert_eq!(
        (derived.min, derived.average(), derived.max),
        (12_000_000, 16_000_000, 20_000_000)
    );
    let pinned = snapshot.statistics[&fan];
    assert_eq!(
        (pinned.min, pinned.average(), pinned.max),
        (1_000, 2_000, 3_000)
    );
    // A pinned fan keeps every second for the graph.
    assert_eq!(snapshot.lines[&fan].between(secs(0), secs(3)).count(), 2);
}

/// A sample without sensors at all clears them too.
#[test]
fn a_sample_without_sensors_clears_the_run_s_own() {
    let sensors = engine::record::RunSensors {
        pinned: vec![board("fan1")],
        power: engine::record::PowerSource::Measured(board("power1")),
    };
    let mut reducer = reduce::Reducer::new(setup(), None).with_sensors(&sensors);
    reducer.take(&board_sample(
        secs(1),
        vec![
            board_channel(ChannelKind::Fan, 1, Some(1_000)),
            board_channel(ChannelKind::Power, 1, Some(50_000_000)),
        ],
    ));
    let power = Line::Sensor(ChannelKind::Power, board("power1"));
    assert_eq!(
        reducer.snapshot(secs(1)).latest.get(&power),
        Some(&50_000_000)
    );
    let mut empty = board_sample(secs(2), Vec::new());
    if let EventKind::Sample(sample) = &mut empty.kind {
        sample.sensors = Reading::NoValue(Reason::NotSampled);
    }
    reducer.take(&empty);
    let snapshot = reducer.snapshot(secs(2));
    assert_eq!(snapshot.latest.get(&power), None);
    assert_eq!(
        snapshot
            .latest
            .get(&Line::Sensor(ChannelKind::Fan, board("fan1"))),
        None
    );
    assert_eq!(snapshot.statistics[&power].max, 50_000_000);
}

/// The `run.json` of a run of `setup`, as a session without a snapshot would write it.
fn info_of(setup: Setup) -> engine::record::RunInfo {
    engine::record::RunInfo {
        definition: None,
        origin: None,
        format: engine::record::FORMAT,
        title: "All Cores".to_owned(),
        setup,
        safety: engine::safety::Safety::default(),
        first_error: engine::supervisor::FirstError::GoOn,
        started_unix_ms: 0,
        versions: BTreeMap::new(),
        snapshot: serde_json::Value::Null,
        sensors: None,
    }
}

/// The engines a past run is planned again with: none there.
fn no_engines() -> engine::inventory::Inventory {
    engine::inventory::Inventory::with(std::path::Path::new("/nonexistent"), [])
}

/// Records `events` of a run of `setup` below `runs`; its directory.
fn recorded(runs: &std::path::Path, setup: Setup, events: &[RunEvent]) -> PathBuf {
    let mut recorder = engine::record::Recorder::create(
        runs,
        &info_of(setup),
        &engine::record::RunPrivate::default(),
    )
    .unwrap();
    for event in events {
        recorder.record(event);
    }
    let directory = recorder.directory().to_path_buf();
    recorder.finish(engine::record::SAVE_BOUND).saved.unwrap();
    directory
}

/// `event` of the step started `generation`-th.
fn of_generation(generation: u64, mut event: RunEvent) -> RunEvent {
    event.generation = generation;
    event
}

#[test]
fn samples_on_either_side_of_a_step_boundary_stay_in_their_steps() {
    let mut two = setup();
    two.steps.push(two.steps[0].clone());
    let millis = Duration::from_millis;
    let events = [
        of_generation(1, event(secs(0), EventKind::Started)),
        // Into the same whole second as the next step's start, just before the end of this one.
        of_generation(1, counted(millis(1200), 4_000_000, &[])),
        of_generation(1, event(millis(1500), EventKind::Finished)),
        of_generation(2, event(millis(1500), EventKind::Started)),
        of_generation(2, counted(millis(1700), 3_000_000, &[])),
        of_generation(2, event(secs(2), EventKind::Finished)),
    ];
    let runs = tempfile::tempdir().unwrap();
    let directory = recorded(runs.path(), two.clone(), &events);
    let past = super::replay(&directory, &no_engines()).unwrap();
    let step = past.snapshot.step_clock.expect("the second step's clock");
    assert_eq!((step.min, step.max), (3_000_000, 3_000_000));
    assert_eq!(past.snapshot.samples, 2);
    assert_eq!(past.notes, super::Notes::default());
    // The live run's, the same.
    let mut live = reduce::Reducer::new(two, None);
    for event in &events {
        live.take(event);
    }
    assert_eq!(live.snapshot(secs(2)), past.snapshot);
}

/// A sink whose writes wait until it is opened, so the recorder falls behind.
struct Gated {
    files: engine::record::FileSink,
    gate: std::sync::Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
}

impl Gated {
    fn wait(&self) {
        let (open, opened) = &*self.gate;
        let mut open = open.lock().unwrap();
        while !*open {
            open = opened.wait(open).unwrap();
        }
    }
}

impl engine::record::Sink for Gated {
    fn journal(&mut self, line: &[u8], sync: bool) -> std::io::Result<()> {
        self.wait();
        self.files.journal(line, sync)
    }

    fn samples(&mut self, line: &[u8], flush: bool) -> std::io::Result<()> {
        self.wait();
        self.files.samples(line, flush)
    }

    fn result(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.wait();
        self.files.result(bytes)
    }
}

#[test]
fn a_record_whose_writer_fell_behind_replays_what_it_kept_with_a_note() {
    let gate = std::sync::Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
    let runs = tempfile::tempdir().unwrap();
    let sink_gate = std::sync::Arc::clone(&gate);
    let mut recorder = engine::record::Recorder::create_with(
        runs.path(),
        &info_of(setup()),
        &engine::record::RunPrivate::default(),
        move |directory| {
            Ok(Box::new(Gated {
                files: engine::record::FileSink::open(directory)?,
                gate: sink_gate,
            }))
        },
    )
    .unwrap();
    recorder.record(&event(secs(0), EventKind::Started));
    for tick in 1..=6000 {
        recorder.record(&counted(secs(tick), 4_000_000 + tick, &[]));
        recorder.record(&event(
            secs(tick),
            EventKind::Throttled {
                duration: Duration::from_millis(5),
            },
        ));
    }
    let (samples_dropped, lines_dropped) = recorder.dropped();
    assert!(samples_dropped > 0 && lines_dropped > 0);
    {
        let (open, opened) = &*gate;
        *open.lock().unwrap() = true;
        opened.notify_all();
    }
    recorder.record(&event(secs(6001), EventKind::Finished));
    let directory = recorder.directory().to_path_buf();
    recorder.finish(engine::record::SAVE_BOUND).saved.unwrap();
    let past = super::replay(&directory, &no_engines()).unwrap();
    assert!(past.notes.partial);
    let kept = engine::record::samples(&directory, &engine::record::OwnSensors::default())
        .unwrap()
        .rows;
    assert_eq!(past.snapshot.samples, u64::try_from(kept.len()).unwrap());
    assert!(kept.len() < 6000);
    // The statistics are those of the samples kept.
    let highest = kept
        .iter()
        .filter_map(|row| row.row.clock.mean)
        .max()
        .unwrap();
    assert_eq!(
        past.snapshot.statistics[&Line::MeanClock].max,
        i64::try_from(highest).unwrap()
    );
}

#[test]
fn a_damaged_journal_after_a_saved_result_shows_its_verdict_and_what_it_holds() {
    let mut events = vec![event(secs(0), EventKind::Started)];
    for tick in 1..=20 {
        events.push(counted(secs(tick), 4_000_000, &[]));
        if tick % 5 == 0 {
            events.push(error(secs(tick), 0));
        }
    }
    events.push(event(secs(21), EventKind::Finished));
    let runs = tempfile::tempdir().unwrap();
    let directory = recorded(runs.path(), setup(), &events);
    let whole = super::replay(&directory, &no_engines()).unwrap();
    assert_eq!(whole.notes, super::Notes::default());
    let journal = directory.join(engine::record::JOURNAL);
    let lines: Vec<String> = std::fs::read_to_string(&journal)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    let mut damaged = lines[..3].join("\n");
    damaged.push_str("\n{not json\n");
    damaged.push_str(&lines[3..].join("\n"));
    damaged.push('\n');
    std::fs::write(&journal, damaged).unwrap();
    let past = super::replay(&directory, &no_engines()).unwrap();
    let result = past.result.as_ref().expect("the saved result");
    assert_eq!(past.state.outcome(), Some(&result.outcome));
    assert_eq!(result.outcome.verdict, engine::state::Verdict::Failed);
    assert_eq!(past.state.counts(), result.counts);
    assert!(past.notes.log_cut);
    assert!(past.state.log().0.count() < whole.state.log().0.count());
}

/// A copy of the record fixture `name` of the engine's tests.
fn fixture(name: &str) -> tempfile::TempDir {
    let from = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("engine/tests/testdata/records")
        .join(name);
    let copy = tempfile::tempdir().unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), copy.path().join(entry.file_name())).unwrap();
    }
    copy
}

#[test]
fn an_older_record_replays_without_what_it_did_not_keep() {
    // M3: a result, no numbers, no clock of each kind, no throttle counts.
    let m3 = fixture("m3-harness");
    let past = super::replay(m3.path(), &no_engines()).unwrap();
    let result = past.result.as_ref().expect("its result");
    assert_eq!(past.state.outcome(), Some(&result.outcome));
    assert!(past.notes.legacy);
    assert!(past.snapshot.cpus.is_empty());
    assert_eq!(past.snapshot.throttled, None);
    assert!(!past.snapshot.lines.contains_key(&Line::HighestClock));
    assert!(past.snapshot.samples > 0);
    // M4b: no result either; interrupted where its journal ends.
    for name in [
        "m4b-desktop",
        "m4b-laptop",
        "m4b-workstation",
        "m4b-virtual-machine",
        "m4b-graphics-power",
    ] {
        let record = fixture(name);
        let past = super::replay(record.path(), &no_engines()).unwrap();
        let loaded = engine::record::load(record.path()).unwrap();
        assert!(past.result.is_none(), "{name}");
        assert!(past.notes.legacy, "{name}");
        assert_eq!(past.state.outcome(), loaded.state.outcome(), "{name}");
        assert!(past.snapshot.cpus.is_empty(), "{name}");
    }
}

/// The page of `past` as the run view shows it.
fn page_of(past: &super::Past) -> crate::run_view_model::Finished {
    let now = jiff::Timestamp::from_millisecond(i64::try_from(past.info.started_unix_ms).unwrap())
        .unwrap()
        .to_zoned_datetime(jiff::tz::TimeZone::UTC);
    crate::run_view_model::finished(&crate::run_view_model::FinishedInput {
        title: &past.info.title,
        state: &past.state,
        outline: &past.outline,
        snapshot: &past.snapshot,
        chosen: crate::words::run::map::Value::Clock,
        unit: crate::words::format::TemperatureUnit::default(),
        names: &crate::sensor_settings::SensorSettings::default(),
        now: &now,
    })
}

#[test]
fn an_older_record_shows_its_parameters_sensors_and_hardware() {
    // M3 kept no definition: each step by its test, with the record's choices (rule 4).
    let m3 = fixture("m3-harness");
    let past = super::replay(m3.path(), &no_engines()).unwrap();
    assert!(
        past.outline.request.is_none(),
        "no definition: no Run Again"
    );
    let sections = page_of(&past).sections.expect("its sections");
    let titles: Vec<&str> = sections
        .parameters
        .iter()
        .map(|(title, _)| title.as_str())
        .collect();
    assert_eq!(
        titles,
        ["All Cores", "When an error is found", "Temperature stop"]
    );
    assert!(sections.parameters[0].1.starts_with("Run by Mlucas "));
    let statistics = sections.statistics.expect("Sensors During the Run");
    assert_eq!(statistics[0].name, "Tctl");
    assert_eq!(
        statistics.last().map(|row| row.name.as_str()),
        Some("Mean clock")
    );
    assert_eq!(sections.hardware.len(), 5);
}

#[test]
fn a_record_whose_machine_does_not_read_back_shows_its_parameters() {
    let m3 = fixture("m3-harness");
    let path = m3.path().join("run.json");
    let mut info: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    info["snapshot"] = serde_json::json!({ "not": "a machine" });
    std::fs::write(&path, info.to_string()).unwrap();
    let past = super::replay(m3.path(), &no_engines()).unwrap();
    let page = page_of(&past);
    let sections = page.sections.expect("its sections");
    assert_eq!(sections.parameters.len(), 3);
    assert_eq!(sections.parameters[0].0, "All Cores");
    assert_eq!(sections.hardware, [] as [(String, String); 0]);
    assert_eq!(sections.statistics, None);
}

#[test]
fn the_first_error_is_told_once_with_its_entry_after_the_list_follows() {
    with_context(|context| {
        let run = StressRun::new();
        let told = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let seen = std::rc::Rc::clone(&told);
        run.connect_first_error(move |run, entry| {
            seen.borrow_mut().push((
                entry.cpus.clone(),
                entry.error.kind,
                run.error_list().n_items(),
            ));
        });
        let events = vec![
            event(Duration::ZERO, EventKind::Started),
            error(secs(10), 1),
            error(secs(20), 0),
            event(secs(30), EventKind::Finished),
        ];
        assert!(run.start_runner("All Cores", script(events, 1000, saved())));
        until(context, secs(10), "the end", || {
            run.lifecycle() == Lifecycle::Ended
        });
        assert_eq!(run.errors(), 2);
        assert_eq!(
            *told.borrow(),
            [(vec![1], ErrorKind::WrongResult, 1)],
            "once, for the first error, with the list holding it"
        );
    });
}
