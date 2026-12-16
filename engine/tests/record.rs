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

//! The run record: replay equals the live state, eight simulated hours on 32 CPUs stay a few MB,
//! a locked record loads as live, a cut journal and an unreadable result load as interrupted (or
//! failed "then interrupted"), a stuck writer neither holds up a safety stop nor the end, a writer
//! released late publishes the verdict already reported, a slow writer that recovers loses no
//! error and no end, and two channels of one identity keep their own columns.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

use engine::lock::ActiveRun;
use engine::plan::{FftLength, Mlucas, Plan, Span, Turn, Work};
use engine::record::{
    self, FORMAT, FileSink, JOURNAL, RESULT, Recorder, RunInfo, SAMPLES, SaveError, Sink, Status,
};
use engine::safety::{Limit, LimitSource, Safety};
use engine::sequence::OnFailure;
use engine::state::{Layout, LogEntry, RunState, Setup, StepSetup, Then, Verdict};
use engine::supervisor::{
    self, Bounds, ErrorDetail, ErrorKind, EventKind, FirstError, RunError, RunEvent, Settings, Unit,
};
use engine::test::{CoreRef, Kind};
use machine::clock::{ClockSource, Clocks, CpuClock, Frequency};
use machine::features::MlucasBuild;
use machine::sampler::Sample;
use machine::sensors::{Channel, ChannelKind, SensorDevice, SensorId, Sensors};
use machine::time::{Clock, SystemClock};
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

const BOUNDS: Bounds = Bounds {
    startup: Duration::from_secs(10),
    grace: Duration::from_secs(2),
    worker_stop: Duration::from_secs(1),
    worker_silence: Duration::from_secs(2),
    diagnostic_allowance: Duration::from_secs(3),
    diagnostic_test: Duration::from_secs(4),
    mlucas: [Duration::from_secs(2); 3],
};

fn none<T>() -> Reading<T> {
    Reading::NoValue(Reason::NotSampled)
}

fn processor() -> SensorId {
    SensorId {
        driver: "coretemp".to_owned(),
        device: "platform/coretemp.0".to_owned(),
        channel: "temp1".to_owned(),
    }
}

/// A sample: the package at `millidegrees`, `extra` more temperature channels, `cpus` clocks.
fn sample(millidegrees: i64, extra: u32, cpus: u32) -> Sample {
    let id = processor();
    let mut channels = vec![Channel {
        id: Some(id.clone()),
        kind: ChannelKind::Temperature,
        index: 1,
        label: Reading::Value("Package id 0".to_owned()),
        value: Reading::Value(millidegrees),
        limits: Vec::new(),
    }];
    for index in 0..extra {
        channels.push(Channel {
            id: Some(SensorId {
                channel: format!("temp{}", index + 2),
                ..id.clone()
            }),
            kind: ChannelKind::Temperature,
            index: index + 2,
            label: Reading::Value(format!("Core {index}")),
            value: Reading::Value(millidegrees - 1_000),
            limits: Vec::new(),
        });
    }
    Sample {
        tick: 0,
        at: Duration::ZERO,
        clocks: Reading::Value(Clocks {
            cpus: Reading::Value(
                (0..cpus)
                    .map(|cpu| CpuClock {
                        id: cpu,
                        current: Reading::Value(Frequency {
                            khz: 4_000_000 + u64::from(cpu),
                            source: ClockSource::KernelAverage,
                        }),
                        driver: none(),
                        governor: none(),
                        min_khz: none(),
                        max_khz: none(),
                        base_khz: none(),
                    })
                    .collect(),
            ),
        }),
        load: none(),
        sensors: Reading::Value(Sensors {
            devices: Reading::Value(vec![SensorDevice {
                hwmon: "hwmon3".to_owned(),
                driver: Reading::Value(id.driver.clone()),
                device: Reading::Value(id.device),
                channels: Reading::Value(channels),
            }]),
        }),
        counters: none(),
        pressure: none(),
        power: none(),
    }
}

fn selected(kind: Kind, cpus: &[u32]) -> StepSetup {
    StepSetup {
        kind,
        layout: Some(Layout::Selected {
            cpus: cpus.iter().copied().collect(),
        }),
    }
}

fn info(steps: Vec<StepSetup>, cpus: u32, limit: Option<Limit>) -> RunInfo {
    RunInfo {
        definition: None,
        origin: None,
        format: FORMAT,
        title: "All Cores".to_owned(),
        setup: Setup {
            steps,
            on_failure: OnFailure::GoOn,
            cpus: (0..cpus).collect(),
            cores: BTreeMap::new(),
        },
        safety: Safety {
            limit,
            stop_on_battery: false,
            temperatures: vec![processor()],
        },
        first_error: FirstError::GoOn,
        started_unix_ms: 1_764_000_000_000,
        versions: BTreeMap::from([("cautes".to_owned(), "1.0.0".to_owned())]),
        snapshot: serde_json::json!({"kept": "as written"}),
        sensors: None,
    }
}

struct Bench {
    directory: tempfile::TempDir,
}

impl Bench {
    fn new() -> Self {
        let directory = tempfile::tempdir().must();
        for name in ["runtime", "run", "bin", "runs"] {
            fs::create_dir(directory.path().join(name)).must();
        }
        Self { directory }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.directory.path().join(name)
    }

    fn fake(&self, script: &str) -> PathBuf {
        let path = self.path("bin").join(format!("mlucas-{script}"));
        fs::write(
            &path,
            format!(
                "#!/bin/sh\nexec '{FAKE}' --fake-driver mlucas --fake-script {script} \"$@\"\n"
            ),
        )
        .must();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).must();
        path
    }

    /// All Cores on `scripts` (one CPU each) for `span`, with `samples` sent at the start,
    /// recorded into `recorder`; the events.
    fn run(
        &self,
        scripts: &[&str],
        span: Span,
        safety: Safety,
        samples: Vec<Sample>,
        recorder: &mut Recorder,
    ) -> Vec<RunEvent> {
        let cpus: Vec<u32> = (0..u32::try_from(scripts.len()).must()).collect();
        // One program per CPU: a wrapper picks the script by the CPU Mlucas is given.
        let mut wrapper = String::from(
            "#!/bin/sh\ncpu=\nprev=\nfor arg in \"$@\"; do [ \"$prev\" = -cpu ] && cpu=$arg; prev=$arg; done\ncase $cpu in\n",
        );
        for (cpu, script) in scripts.iter().enumerate() {
            let program = self.fake(script);
            let _infallible = writeln!(wrapper, "{cpu}) exec '{}' \"$@\";;", program.display());
        }
        wrapper.push_str("esac\nexit 64\n");
        let program = self.path("bin").join("mlucas");
        fs::write(&program, wrapper).must();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).must();
        let plan = Plan {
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
                cpus,
            },
        };
        let settings = Settings {
            generation: 1,
            plan,
            guard: PathBuf::from(GUARD),
            directory: self.path("run"),
            first_error: FirstError::GoOn,
            seed: 1,
            bounds: BOUNDS,
            safety,
            evidence: None,
        };
        let lock = ActiveRun::acquire(&self.path("runtime")).must();
        let (sender, received) = std::sync::mpsc::channel();
        let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
        let handle = supervisor::start(settings, lock, clock, Some(received)).must();
        let mut events = Vec::new();
        let mut samples = samples.into_iter();
        loop {
            let event = handle.events().recv_timeout(Duration::from_secs(60)).must();
            if matches!(event.kind, EventKind::Started) {
                for sample in samples.by_ref() {
                    sender.send(sample).must();
                }
            }
            recorder.record(&event);
            let last = event.kind == EventKind::Finished;
            events.push(event);
            if last {
                break;
            }
        }
        handle.join();
        events
    }
}

fn log(state: &RunState) -> Vec<LogEntry> {
    state.log().0.cloned().collect()
}

/// What a state shows, to compare a live one and a replayed one.
fn shown(state: &RunState) -> String {
    format!(
        "{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}",
        state.outcome(),
        state.steps(),
        state.cpus(),
        state.errors(),
        state.counts(),
        log(state)
    )
}

#[test]
fn replay_equals_the_live_state() {
    let bench = Bench::new();
    let info = info(vec![selected(Kind::AllCores, &[0, 1])], 2, None);
    let mut recorder = Recorder::create(
        &bench.path("runs"),
        &info,
        &engine::record::RunPrivate::default(),
    )
    .must();
    let samples = (0..3)
        .map(|tick| sample(70_000 + tick * 500, 2, 2))
        .collect();
    let events = bench.run(
        &["crash", "run"],
        Span::Time(Duration::from_secs(2)),
        info.safety.clone(),
        samples,
        &mut recorder,
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event.kind, EventKind::Error(_)))
    );
    let live = recorder.state().clone();
    let directory = recorder.directory().to_path_buf();
    assert!(matches!(
        record::load(&directory).must().status,
        Status::Live
    ));
    let outcome = recorder.finish(record::SAVE_BOUND).saved.must();
    assert_eq!(Some(&outcome), live.outcome());
    let loaded = record::load(&directory).must();
    let Status::Ended(result) = &loaded.status else {
        panic!("{:?}", loaded.status);
    };
    assert_eq!(result.outcome, outcome);
    assert_eq!(result.outcome.verdict, Verdict::Failed);
    assert_eq!(shown(&loaded.state), shown(&live));
    assert_eq!(loaded.info, info);
    assert_eq!(loaded.ignored_lines, 0);
    // The samples: a header, then one line a sample.
    let samples = fs::read_to_string(directory.join(SAMPLES)).must();
    let mut lines = samples.lines();
    assert_eq!(
        lines.next(),
        Some(
            format!("{},coretemp/platform/coretemp.0/temp1,coretemp/platform/coretemp.0/temp2,coretemp/platform/coretemp.0/temp3", record::SAMPLES_HEADER).as_str()
        )
    );
    assert_eq!(lines.count(), 3);
}

#[test]
fn eight_hours_on_32_cpus_stay_a_few_megabytes() {
    let bench = Bench::new();
    let info = info(
        vec![selected(Kind::AllCores, &(0..32).collect::<Vec<_>>())],
        32,
        None,
    );
    let mut recorder = Recorder::create(
        &bench.path("runs"),
        &info,
        &engine::record::RunPrivate::default(),
    )
    .must();
    let event = |second: u64, kind| RunEvent {
        generation: 1,
        at: Duration::from_secs(second),
        kind,
    };
    recorder.record(&event(0, EventKind::Started));
    let hot = sample(80_000, 12, 32);
    for second in 1..=8 * 3600 {
        recorder.record(&event(second, EventKind::Sample(Box::new(hot.clone()))));
        for cpu in 0..32 {
            recorder.record(&event(
                second,
                EventKind::Verified {
                    unit: Unit::Cpu(cpu),
                },
            ));
            if second % 60 == 0 {
                recorder.record(&event(
                    second,
                    EventKind::EngineStarted {
                        unit: Unit::Cpu(cpu),
                        pid: 1000 + cpu,
                        fft_kilo: Some(64),
                    },
                ));
            }
        }
        if second % 600 == 0 {
            recorder.settle();
        }
    }
    let end = 8 * 3600 + 1;
    for cpu in 0..32 {
        recorder.record(&event(
            end,
            EventKind::Ended {
                unit: Unit::Cpu(cpu),
                result: supervisor::UnitResult::Passed,
            },
        ));
    }
    recorder.record(&event(end, EventKind::Finished));
    assert_eq!(recorder.dropped(), (0, 0));
    let directory = recorder.directory().to_path_buf();
    assert_eq!(
        recorder
            .finish(record::SAVE_BOUND)
            .saved
            .map(|outcome| outcome.verdict),
        Ok(Verdict::Passed)
    );
    let size = |name: &str| fs::metadata(directory.join(name)).must().len();
    let (journal, samples) = (size(JOURNAL), size(SAMPLES));
    assert!(journal < 3 << 20, "journal {journal} bytes");
    assert!(samples < 5 << 20, "samples {samples} bytes");
    assert_eq!(
        fs::read_to_string(directory.join(SAMPLES))
            .must()
            .lines()
            .count(),
        8 * 3600 + 1
    );
}

fn error(cpu: u32) -> EventKind {
    EventKind::Error(RunError {
        kind: ErrorKind::WrongResult,
        unit: Unit::Cpu(cpu),
        detail: ErrorDetail::Code("ERR_CARRY".to_owned()),
        output: None,
        temperature: Some(81_000),
        clock_khz: Some(4_100_000),
    })
}

/// A finished record of a two-step sequence whose second step, Core by Core, has an error in its
/// second turn; the journal's bytes and where the error line ends.
fn cut_record(bench: &Bench) -> (PathBuf, Vec<u8>, usize) {
    let turns = vec![
        Turn {
            core: CoreRef {
                package: 0,
                core: 0,
            },
            cpus: vec![0],
        },
        Turn {
            core: CoreRef {
                package: 0,
                core: 1,
            },
            cpus: vec![1],
        },
    ];
    let steps = vec![
        selected(Kind::AllCores, &[0, 1]),
        StepSetup {
            kind: Kind::CoreByCore,
            layout: Some(Layout::CoreByCore {
                turns,
                skipped: BTreeSet::new(),
                rounds: Some(1),
            }),
        },
    ];
    let info = info(steps, 2, None);
    let mut recorder = Recorder::create(
        &bench.path("runs"),
        &info,
        &engine::record::RunPrivate::default(),
    )
    .must();
    let turn = |core: u32, started: bool| {
        let core_ref = CoreRef { package: 0, core };
        if started {
            EventKind::TurnStarted {
                round: 0,
                core: core_ref,
                cpus: vec![core],
            }
        } else {
            EventKind::TurnEnded {
                round: 0,
                core: core_ref,
                cpus: vec![core],
                completed: true,
                load: None,
            }
        }
    };
    let kinds = [
        EventKind::Started,
        EventKind::Finished,
        EventKind::Started,
        turn(0, true),
        turn(0, false),
        turn(1, true),
        error(1),
        turn(1, false),
        EventKind::Finished,
    ];
    for (second, kind) in kinds.into_iter().enumerate() {
        recorder.record(&RunEvent {
            generation: 1,
            at: Duration::from_secs(100 + u64::try_from(second).must() * 10),
            kind,
        });
    }
    let directory = recorder.directory().to_path_buf();
    recorder.finish(record::SAVE_BOUND).saved.must();
    let journal = fs::read(directory.join(JOURNAL)).must();
    let text = String::from_utf8(journal.clone()).must();
    let error_line = text.find("\"error\":").must();
    let error_end = error_line + text[error_line..].find('\n').must() + 1;
    // Nothing follows the end of the run.
    assert!(
        text.trim_end().ends_with("\"kind\":\"finished\"}"),
        "{text}"
    );
    (directory, journal, error_end)
}

fn copy_record(from: &Path, to: &Path) {
    fs::create_dir(to).must();
    for entry in fs::read_dir(from).must() {
        let entry = entry.must();
        fs::copy(entry.path(), to.join(entry.file_name())).must();
    }
}

#[test]
fn a_cut_journal_loads_as_interrupted_or_failed_then_interrupted() {
    let bench = Bench::new();
    let (directory, journal, error_end) = cut_record(&bench);
    // Every byte of the last records, from well before the error to just before the end.
    let first = error_end.saturating_sub(400);
    for cut in first..journal.len() {
        let copy = bench.path(&format!("cut-{cut}"));
        copy_record(&directory, &copy);
        fs::write(copy.join(JOURNAL), &journal[..cut]).must();
        // An unparsable result.json counts as none.
        fs::write(copy.join(RESULT), b"{\"format\": 1, \"outc").must();
        let loaded = record::load(&copy).must();
        assert_eq!(loaded.status, Status::WithoutResult, "{cut}");
        let outcome = loaded.state.outcome().unwrap_or_else(|| panic!("{cut}"));
        let at = loaded.last_at.must();
        let interruption = match (&outcome.verdict, &outcome.then) {
            (Verdict::Interrupted(interruption), None) => {
                assert!(cut < error_end, "{cut}: interrupted after the error");
                interruption.clone()
            }
            (Verdict::Failed, Some(Then::Interrupted(interruption))) => {
                assert!(cut >= error_end, "{cut}: failed before the error");
                interruption.clone()
            }
            other => panic!("{cut}: {other:?}"),
        };
        // The time and the step of the last line.
        assert_eq!(
            interruption.after,
            at.saturating_sub(Duration::from_secs(100)),
            "{cut}"
        );
        assert_eq!(interruption.place.step, Some(1), "{cut}");
        fs::remove_dir_all(&copy).must();
    }
}

#[test]
fn a_locked_record_loads_as_live_and_an_ended_one_with_its_verdict() {
    let bench = Bench::new();
    let info = info(vec![selected(Kind::AllCores, &[0])], 1, None);
    let mut recorder = Recorder::create(
        &bench.path("runs"),
        &info,
        &engine::record::RunPrivate::default(),
    )
    .must();
    recorder.record(&RunEvent {
        generation: 1,
        at: Duration::ZERO,
        kind: EventKind::Started,
    });
    let directory = recorder.directory().to_path_buf();
    assert_eq!(record::load(&directory).must().status, Status::Live);
    // The run is not over: nothing to save, and the lock goes.
    assert_eq!(
        recorder.finish(record::SAVE_BOUND).saved,
        Err(SaveError::NotOver)
    );
    // A process another test starts at that moment holds a copy of the lock between its fork and
    // its exec, which closes it: on a loaded machine that takes a moment.
    let mut loaded = record::load(&directory).must();
    for _ in 0..100 {
        if loaded.status != Status::Live {
            break;
        }
        thread::sleep(Duration::from_millis(10));
        loaded = record::load(&directory).must();
    }
    assert_eq!(loaded.status, Status::WithoutResult);
    assert!(matches!(
        loaded.state.outcome().map(|outcome| &outcome.verdict),
        Some(Verdict::Interrupted(_))
    ));
}

#[test]
fn an_abandoned_record_loads_as_interrupted_with_no_result() {
    let bench = Bench::new();
    let info = info(vec![selected(Kind::AllCores, &[0, 1])], 2, None);
    let mut recorder = Recorder::create(
        &bench.path("runs"),
        &info,
        &engine::record::RunPrivate::default(),
    )
    .must();
    let event = |at: u64, kind| RunEvent {
        generation: 1,
        at: Duration::from_secs(at),
        kind,
    };
    recorder.record(&event(0, EventKind::Started));
    recorder.record(&event(1, EventKind::Sample(Box::new(sample(60_000, 0, 2)))));
    recorder.record(&event(40, error(1)));
    recorder.record(&event(
        70,
        EventKind::Sample(Box::new(sample(70_000, 0, 2))),
    ));
    let directory = recorder.directory().to_path_buf();
    let writer = recorder.abandon();
    writer.wait();
    assert!(!directory.join(RESULT).exists());
    // A process another test starts holds a copy of the lock until its exec, as above.
    let mut loaded = record::load(&directory).must();
    for _ in 0..100 {
        if loaded.status != Status::Live {
            break;
        }
        thread::sleep(Duration::from_millis(10));
        loaded = record::load(&directory).must();
    }
    assert_eq!(loaded.status, Status::WithoutResult);
    let outcome = loaded.state.outcome().must();
    assert_eq!(outcome.verdict, Verdict::Failed);
    assert!(matches!(outcome.then, Some(Then::Interrupted(_))));
    assert_eq!(loaded.state.counts().processor, 1);
}

/// A writer that never returns from anything.
struct Stuck;

impl Sink for Stuck {
    fn journal(&mut self, _line: &[u8], _sync: bool) -> io::Result<()> {
        loop {
            thread::park();
        }
    }

    fn samples(&mut self, _line: &[u8], _flush: bool) -> io::Result<()> {
        loop {
            thread::park();
        }
    }

    fn result(&mut self, _bytes: &[u8]) -> io::Result<()> {
        loop {
            thread::park();
        }
    }
}

#[test]
fn a_stuck_writer_holds_up_neither_a_safety_stop_nor_the_end() {
    let bench = Bench::new();
    let limit = Some(Limit {
        millidegrees: 90_000,
        source: LimitSource::User,
    });
    let info = info(vec![selected(Kind::AllCores, &[0, 1])], 2, limit);
    let mut recorder = Recorder::create_with(
        &bench.path("runs"),
        &info,
        &engine::record::RunPrivate::default(),
        |_| Ok(Box::new(Stuck) as Box<dyn Sink>),
    )
    .must();
    let clock = SystemClock::new();
    let events = bench.run(
        &["run", "run"],
        Span::UntilStopped,
        info.safety.clone(),
        vec![sample(91_000, 0, 2)],
        &mut recorder,
    );
    let stopping = events
        .iter()
        .find(|event| matches!(event.kind, EventKind::Stopping(_)))
        .map(|event| event.at)
        .must();
    let finished = events.last().must().at;
    assert!(
        finished.saturating_sub(stopping) < BOUNDS.grace + Duration::from_secs(1),
        "the engines took {:?}",
        finished.saturating_sub(stopping)
    );
    let directory = recorder.directory().to_path_buf();
    let before = clock.now();
    let bound = Duration::from_millis(500);
    assert_eq!(
        recorder.finish(bound).saved,
        Err(SaveError::NotWithin(bound))
    );
    let took = clock.now().saturating_sub(before);
    assert!(
        took < bound + Duration::from_millis(500),
        "finish took {took:?}"
    );
    // The record's lock is gone, and a next run starts.
    let loaded = record::load(&directory).must();
    assert_eq!(loaded.status, Status::WithoutResult);
    drop(ActiveRun::acquire(&bench.path("runtime")).must());
}

type Gate = Arc<(Mutex<bool>, Condvar)>;

fn wait(gate: &Gate) {
    let (open, opened) = &**gate;
    let mut open = open.lock().must();
    while !*open {
        open = opened.wait(open).must();
    }
}

fn open(gate: &Gate) {
    let (open, opened) = &**gate;
    *open.lock().must() = true;
    opened.notify_all();
}

/// What a gated writer holds until the gate opens.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Held {
    /// Every journal line: a writer slow until it recovers.
    Journal,
    /// `result.json`: a writer that publishes late.
    Result,
}

/// The files of a record, with what `held` says held until the gate opens.
struct Gated {
    files: FileSink,
    gate: Gate,
    held: Held,
}

impl Sink for Gated {
    fn journal(&mut self, line: &[u8], sync: bool) -> io::Result<()> {
        if self.held == Held::Journal {
            wait(&self.gate);
        }
        self.files.journal(line, sync)
    }

    fn samples(&mut self, line: &[u8], flush: bool) -> io::Result<()> {
        self.files.samples(line, flush)
    }

    fn result(&mut self, bytes: &[u8]) -> io::Result<()> {
        if self.held == Held::Result {
            wait(&self.gate);
        }
        self.files.result(bytes)
    }
}

fn gated(bench: &Bench, info: &RunInfo, held: Held) -> (Recorder, Gate) {
    let gate: Gate = Arc::new((Mutex::new(false), Condvar::new()));
    let sink_gate = Arc::clone(&gate);
    let recorder = Recorder::create_with(
        &bench.path("runs"),
        info,
        &engine::record::RunPrivate::default(),
        move |directory| {
            Ok(Box::new(Gated {
                files: FileSink::open(directory)?,
                gate: sink_gate,
                held,
            }) as Box<dyn Sink>)
        },
    )
    .must();
    (recorder, gate)
}

#[test]
fn a_writer_released_late_publishes_the_verdict_already_reported() {
    let bench = Bench::new();
    let info = info(vec![selected(Kind::AllCores, &[0])], 1, None);
    let (mut recorder, gate) = gated(&bench, &info, Held::Result);
    for (second, kind) in [
        EventKind::Started,
        error(0),
        EventKind::Ended {
            unit: Unit::Cpu(0),
            result: supervisor::UnitResult::Failed,
        },
        EventKind::Finished,
    ]
    .into_iter()
    .enumerate()
    {
        recorder.record(&RunEvent {
            generation: 1,
            at: Duration::from_secs(u64::try_from(second).must()),
            kind,
        });
    }
    let reported = recorder.state().outcome().cloned().must();
    let directory = recorder.directory().to_path_buf();
    let bound = Duration::from_millis(300);
    let finished = recorder.finish(bound);
    assert_eq!(finished.saved, Err(SaveError::NotWithin(bound)));
    // The writer still holds the result: it has not exited.
    thread::sleep(Duration::from_millis(100));
    assert!(!finished.writer.is_done());
    let files = |names: &[&str]| -> Vec<(u64, std::time::SystemTime)> {
        names
            .iter()
            .map(|name| {
                let metadata = fs::metadata(directory.join(name)).must();
                (metadata.len(), metadata.modified().must())
            })
            .collect()
    };
    let others = [JOURNAL, SAMPLES, "run.json"];
    let before = files(&others);
    assert!(!directory.join(RESULT).exists());
    open(&gate);
    let clock = SystemClock::new();
    while !directory.join(RESULT).exists() {
        assert!(clock.now() < Duration::from_secs(10), "never published");
        thread::sleep(Duration::from_millis(10));
    }
    let loaded = record::load(&directory).must();
    let Status::Ended(result) = loaded.status else {
        panic!("{:?}", loaded.status);
    };
    assert_eq!(result.outcome, reported);
    assert_eq!(result.outcome.verdict, Verdict::Failed);
    assert_eq!(files(&others), before);
    finished.writer.wait();
}

#[test]
fn the_writer_is_done_at_once_after_a_normal_save() {
    let bench = Bench::new();
    let info = info(vec![selected(Kind::AllCores, &[0])], 1, None);
    let mut recorder = Recorder::create(
        &bench.path("runs"),
        &info,
        &engine::record::RunPrivate::default(),
    )
    .must();
    for (second, kind) in [
        EventKind::Started,
        EventKind::Ended {
            unit: Unit::Cpu(0),
            result: supervisor::UnitResult::Passed,
        },
        EventKind::Finished,
    ]
    .into_iter()
    .enumerate()
    {
        recorder.record(&RunEvent {
            generation: 1,
            at: Duration::from_secs(u64::try_from(second).must()),
            kind,
        });
    }
    let finished = recorder.finish(record::SAVE_BOUND);
    assert!(finished.saved.is_ok(), "{:?}", finished.saved);
    let clock = SystemClock::new();
    finished.writer.wait();
    assert!(
        clock.now() < Duration::from_millis(500),
        "the writer lingered"
    );
}

#[test]
fn a_slow_writer_that_recovers_keeps_the_errors_and_the_end() {
    let bench = Bench::new();
    let info = info(vec![selected(Kind::AllCores, &[0])], 1, None);
    let (mut recorder, gate) = gated(&bench, &info, Held::Journal);
    let event = |second: u64, kind| RunEvent {
        generation: 1,
        at: Duration::from_secs(second),
        kind,
    };
    recorder.record(&event(0, EventKind::Started));
    // More routine lines than the channel and the kept lines hold together.
    for _ in 0..8_000 {
        recorder.record(&event(
            1,
            EventKind::Throttled {
                duration: Duration::from_secs(1),
            },
        ));
    }
    recorder.record(&event(2, error(0)));
    recorder.record(&event(
        3,
        EventKind::Ended {
            unit: Unit::Cpu(0),
            result: supervisor::UnitResult::Failed,
        },
    ));
    recorder.record(&event(3, EventKind::Finished));
    let (_, dropped) = recorder.dropped();
    assert!(dropped > 0, "the writer was never behind");
    let directory = recorder.directory().to_path_buf();
    open(&gate);
    assert_eq!(
        recorder
            .finish(Duration::from_secs(30))
            .saved
            .map(|outcome| outcome.verdict),
        Ok(Verdict::Failed)
    );
    let journal = fs::read_to_string(directory.join(JOURNAL)).must();
    assert!(journal.contains("\"error\":"), "the error was dropped");
    assert!(
        journal.trim_end().ends_with("\"kind\":\"finished\"}"),
        "the end was dropped"
    );
    // Without its result the journal still proves the failure.
    fs::remove_file(directory.join(RESULT)).must();
    let loaded = record::load(&directory).must();
    assert_eq!(
        loaded.state.outcome().map(|outcome| &outcome.verdict),
        Some(&Verdict::Failed)
    );
}

#[test]
fn two_channels_of_one_identity_keep_their_own_columns() {
    let bench = Bench::new();
    let info = info(vec![selected(Kind::AllCores, &[0])], 1, None);
    let mut recorder = Recorder::create(
        &bench.path("runs"),
        &info,
        &engine::record::RunPrivate::default(),
    )
    .must();
    // A driver that registers two hwmon devices under one device: the same identities.
    let mut twin = sample(70_000, 0, 1);
    let Reading::Value(sensors) = &mut twin.sensors else {
        panic!("no sensors");
    };
    let Reading::Value(devices) = &mut sensors.devices else {
        panic!("no devices");
    };
    let mut second = devices[0].clone();
    second.hwmon = "hwmon4".to_owned();
    let Reading::Value(channels) = &mut second.channels else {
        panic!("no channels");
    };
    channels[0].value = Reading::Value(55_000);
    devices.push(second);
    let kinds = [
        EventKind::Started,
        EventKind::Sample(Box::new(twin)),
        EventKind::Ended {
            unit: Unit::Cpu(0),
            result: supervisor::UnitResult::Passed,
        },
        EventKind::Finished,
    ];
    for (second, kind) in kinds.into_iter().enumerate() {
        recorder.record(&RunEvent {
            generation: 1,
            at: Duration::from_secs(u64::try_from(second).must()),
            kind,
        });
    }
    let directory = recorder.directory().to_path_buf();
    recorder.finish(record::SAVE_BOUND).saved.must();
    let samples = fs::read_to_string(directory.join(SAMPLES)).must();
    assert_eq!(
        samples.lines().collect::<Vec<_>>(),
        [
            format!(
                "{},coretemp/platform/coretemp.0/temp1,coretemp/platform/coretemp.0/temp1#2",
                record::SAMPLES_HEADER
            )
            .as_str(),
            "1,4000000,1000,2,4000000,,,,,70000,55000",
        ]
    );
}

/// `origin` is kept in `run.json`, and a record written before it loads with none (format 1
/// unchanged).
#[test]
fn the_origin_is_kept_and_an_older_record_has_none() {
    let mut quick_check = info(vec![], 2, None);
    quick_check.origin = Some(engine::record::Origin::BuiltIn(
        engine::sequence::BuiltIn::QuickCheck,
    ));
    let json = serde_json::to_value(&quick_check).expect("serialisable");
    assert_eq!(
        json["origin"],
        serde_json::json!({ "built_in": "quick_check" })
    );
    let back: RunInfo = serde_json::from_value(json).expect("loads");
    assert_eq!(back.origin, quick_check.origin);

    let mut test = info(vec![], 2, None);
    test.origin = Some(engine::record::Origin::Test(engine::test::Kind::AllCores));
    let json = serde_json::to_value(&test).expect("serialisable");
    assert_eq!(json["origin"], serde_json::json!({ "test": "all_cores" }));

    let older = serde_json::to_value(info(vec![], 2, None)).expect("serialisable");
    assert!(
        older.get("origin").is_none(),
        "no origin is written as none"
    );
    let back: RunInfo = serde_json::from_value(older).expect("an older record loads");
    assert_eq!(back.origin, None);
}

#[test]
fn the_export_is_the_record_with_only_the_private_values_allowed() {
    let bench = Bench::new();
    let info = info(vec![selected(Kind::AllCores, &[0, 1])], 2, None);
    let private = engine::record::RunPrivate {
        format: FORMAT,
        host_name: Some("export-host".to_owned()),
        modules: vec![engine::record::ModuleSerial {
            slot: Some("DIMM_A1".to_owned()),
            serial: Some("SERIAL-0001".to_owned()),
        }],
        machine: Some("6a1f2e3d4c5b46a7b8c9d0e1f2a3b4c5".to_owned()),
    };
    let mut recorder = Recorder::create(&bench.path("runs"), &info, &private).must();
    let event = |second: u64, kind| RunEvent {
        generation: 1,
        at: Duration::from_secs(second),
        kind,
    };
    recorder.record(&event(0, EventKind::Started));
    for second in 1..=3 {
        recorder.record(&event(
            second,
            EventKind::Sample(Box::new(sample(70_000, 1, 2))),
        ));
    }
    recorder.record(&event(4, EventKind::Finished));
    let directory = recorder.directory().to_path_buf();
    recorder.finish(record::SAVE_BOUND).saved.must();
    let read = |name: &str| -> serde_json::Value {
        serde_json::from_slice(&fs::read(directory.join(name)).must()).must()
    };
    let journal: Vec<serde_json::Value> = fs::read_to_string(directory.join(JOURNAL))
        .must()
        .lines()
        .map(|line| serde_json::from_str(line).must())
        .collect();
    let samples = fs::read_to_string(directory.join(SAMPLES)).must();
    for (privacy, host, serial) in [
        (record::Privacy::default(), false, false),
        (
            record::Privacy {
                serial_numbers: true,
                host_name: true,
            },
            true,
            true,
        ),
        (
            record::Privacy {
                serial_numbers: true,
                host_name: false,
            },
            false,
            true,
        ),
        (
            record::Privacy {
                serial_numbers: false,
                host_name: true,
            },
            true,
            false,
        ),
    ] {
        let bytes = record::export(&directory, privacy).must();
        let text = String::from_utf8(bytes.clone()).must();
        assert_eq!(text.contains("export-host"), host, "{privacy:?}");
        assert_eq!(text.contains("SERIAL-0001"), serial, "{privacy:?}");
        // The machine ID never leaves the machine, whatever the switches.
        assert!(!text.contains("6a1f2e3d4c5b46a7"), "{privacy:?}");
        let exported: serde_json::Value = serde_json::from_slice(&bytes).must();
        assert_eq!(exported["format"], 1);
        assert_eq!(exported["run"], read(record::RUN));
        assert_eq!(exported["result"], read(RESULT));
        assert_eq!(
            exported["journal"],
            serde_json::Value::Array(journal.clone())
        );
        assert_eq!(exported["samples"], samples.as_str());
        assert_eq!(
            exported["private"]
                .as_object()
                .must()
                .keys()
                .cloned()
                .collect::<Vec<_>>(),
            [serial.then_some("modules"), host.then_some("host_name")]
                .into_iter()
                .flatten()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .map(str::to_owned)
                .collect::<Vec<_>>(),
        );
    }
    // A record without its result exports a null one.
    fs::remove_file(directory.join(RESULT)).must();
    let exported: serde_json::Value =
        serde_json::from_slice(&record::export(&directory, record::Privacy::default()).must())
            .must();
    assert_eq!(exported["result"], serde_json::Value::Null);
}
