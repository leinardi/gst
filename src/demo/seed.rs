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

//! The seeded data of the demo (ui.md, "Seeded runs in the prototype" and state 13): records
//! written through `engine::record::Recorder` from scripted events, so they follow the format, and
//! the user's sequence "Curve Tuning". Every function here blocks on file I/O.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::Duration,
};

use engine::{
    inventory::{CpuMask, Engine, Inventory},
    record::{self, Origin, Recorder, SAVE_BOUND, Status},
    safety::TemperaturePreference,
    sequence::{OnFailure, Repeat, Sequence, file as sequence_file},
    session::{Planned, Request, SensorChoice, Stop},
    supervisor::event::{ErrorDetail, ErrorKind, RunError, Unit},
    supervisor::{EventKind, FirstError, RunEvent},
    test::{
        ComputationSize, CoreByCoreOptions, CoreOrder, CoreRef, CoreTime, Kind, Length, Minutes,
        Options, Processor, Rounds, Test,
    },
};
use machine::{Reading, Reason, Snapshot, sampler::Sample};

use super::{
    Machine,
    player::{Control, DemoClock, Player},
    script::Scenario,
};
use crate::{
    config,
    run::{Play, Returned},
};

/// A minute.
const MINUTE: u64 = 60;
/// An hour.
const HOUR: u64 = 60 * MINUTE;
/// A day, in milliseconds.
const DAY_MS: u64 = 24 * HOUR * 1000;

/// How a seeded run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum End {
    /// Every step ran to its end.
    Passed,
    /// An error on this logical CPU, half way through the run.
    Failed(u32),
    /// The machine froze at the end of the run's steps: the run played until then, without a
    /// result.
    Interrupted,
    /// The machine froze in the turn or the engine the run started last (state 13, ui.md 740 to
    /// 744): the record holds that line and a last sample, without a result.
    FrozenInTurn,
    /// The same after an error on this logical CPU half way through the first step: the run is
    /// Failed, then interrupted (rule 47; tests).
    #[cfg(test)]
    FrozenAfterError(u32),
}

impl End {
    /// Whether the machine froze in the run's last turn or engine, with no result written.
    const fn froze_in_turn(self) -> bool {
        match self {
            Self::FrozenInTurn => true,
            #[cfg(test)]
            Self::FrozenAfterError(_) => true,
            Self::Passed | Self::Failed(_) | Self::Interrupted => false,
        }
    }

    /// The logical CPU of the run's error, if it had one.
    const fn error_cpu(self) -> Option<u32> {
        match self {
            Self::Failed(cpu) => Some(cpu),
            #[cfg(test)]
            Self::FrozenAfterError(cpu) => Some(cpu),
            Self::Passed | Self::Interrupted | Self::FrozenInTurn => None,
        }
    }
}

/// A run of the seeded history.
#[derive(Clone, Debug)]
pub(crate) struct Seeded {
    /// The test's title or the sequence's name.
    pub(crate) title: String,
    /// Its steps, all the sequence's even when the run ended before some of them.
    pub(crate) tests: Vec<Test>,
    /// What a failed step does to the sequence.
    pub(crate) on_failure: OnFailure,
    /// Where it came from.
    pub(crate) origin: Origin,
    /// Its start, in milliseconds since the Unix epoch.
    pub(crate) started_unix_ms: u64,
    /// How long each step ran; an interrupted run's last one ends at its last line.
    pub(crate) steps: Vec<Duration>,
    /// How it ended.
    pub(crate) end: End,
}

impl Seeded {
    fn test(kind: Kind, test: Test, started_unix_ms: u64, seconds: u64, end: End) -> Self {
        Self {
            title: kind.to_string(),
            tests: vec![test],
            on_failure: OnFailure::GoOn,
            origin: Origin::Test(kind),
            started_unix_ms,
            steps: vec![Duration::from_secs(seconds)],
            end,
        }
    }

    fn sequence(sequence: &Sequence, started_unix_ms: u64, steps: &[u64], end: End) -> Self {
        Self {
            title: sequence.name().to_owned(),
            tests: sequence.runs().cloned().collect(),
            on_failure: sequence.on_failure(),
            origin: sequence
                .built_in()
                .map_or(Origin::Sequence, Origin::BuiltIn),
            started_unix_ms,
            steps: steps.iter().copied().map(Duration::from_secs).collect(),
            end,
        }
    }
}

/// `kind` with its default options and `length`.
fn with_length(kind: Kind, length: Length) -> Test {
    Test::new(length, Test::default_for(kind).options().clone())
        .unwrap_or_else(|_| Test::default_for(kind))
}

/// The start of a day `days` before `now_ms`'s, at `hour`:`minute` in Berlin's winter time.
fn day_at(now_ms: u64, days: u64, hour: u64, minute: u64) -> u64 {
    // Berlin is UTC+1 in winter, the season of the demo's fixed time.
    let offset = HOUR * 1000;
    let midnight = (now_ms + offset) / DAY_MS * DAY_MS - offset;
    midnight - days * DAY_MS + (hour * HOUR + minute * MINUTE) * 1000
}

/// The seeded history of `machine` (ui.md, "Seeded runs in the prototype"), newest first, the
/// demo's time being `now_ms`.
pub(crate) fn history(machine: Machine, now_ms: u64) -> Vec<Seeded> {
    let quick_check = Sequence::quick_check();
    let memory_two = with_length(Kind::Memory, Length::Rounds(Rounds::TWO));
    let (memory, quick) = match machine {
        Machine::Desktop => {
            let core_by_core = with_length(Kind::CoreByCore, Length::Rounds(Rounds::TWO));
            return vec![
                Seeded::test(
                    Kind::CoreByCore,
                    core_by_core,
                    day_at(now_ms, 1, 19, 49),
                    HOUR + 36 * MINUTE,
                    End::Failed(5),
                ),
                Seeded::test(
                    Kind::Memory,
                    Test::default_for(Kind::Memory),
                    day_at(now_ms, 2, 18, 30),
                    7 * MINUTE + 48,
                    End::Passed,
                ),
                Seeded::test(
                    Kind::Cooling,
                    Test::default_for(Kind::Cooling),
                    day_at(now_ms, 3, 20, 0),
                    26 * MINUTE,
                    End::Passed,
                ),
                Seeded::sequence(
                    &Sequence::overnight(),
                    day_at(now_ms, 5, 23, 0),
                    // All Cores runs a little over its hour, so the machine freezes 2 min 40 s
                    // into Core 7's turn of round 2 (ui.md, "Result page").
                    &[HOUR + 19, HOUR + 12 * MINUTE - 19],
                    End::Interrupted,
                ),
                Seeded::sequence(
                    &quick_check,
                    day_at(now_ms, 7, 19, 0),
                    &[10 * MINUTE, 2 * MINUTE + 11],
                    End::Passed,
                ),
            ];
        }
        Machine::HybridLaptop => (4 * MINUTE + 1, 12 * MINUTE + 16),
        Machine::OlderLaptop => (4 * MINUTE + 25, 12 * MINUTE + 19),
        Machine::Workstation => (10 * MINUTE + 44, 16 * MINUTE + 31),
        Machine::Virtual => (42, 10 * MINUTE + 22),
    };
    vec![
        Seeded::test(
            Kind::Memory,
            memory_two,
            day_at(now_ms, 1, 18, 30),
            memory,
            End::Passed,
        ),
        Seeded::sequence(
            &quick_check,
            day_at(now_ms, 7, 19, 0),
            &[10 * MINUTE, quick - 10 * MINUTE],
            End::Passed,
        ),
    ]
}

/// The interrupted run of state 13, started three hours before `now_ms` (ui.md 740 to 744): Core
/// by Core on A, B and C, All Cores on D and E.
pub(crate) fn interrupted(machine: Machine, now_ms: u64) -> Seeded {
    let started = now_ms - 3 * HOUR * 1000;
    let (kind, seconds) = match machine {
        Machine::Desktop => (Kind::CoreByCore, 17 * MINUTE + 40),
        Machine::HybridLaptop => (Kind::CoreByCore, 15 * MINUTE + 40),
        Machine::OlderLaptop => (Kind::CoreByCore, 3 * MINUTE + 40),
        Machine::Workstation | Machine::Virtual => (Kind::AllCores, 30 * MINUTE + 30),
    };
    Seeded::test(
        kind,
        Test::default_for(kind),
        started,
        seconds,
        End::FrozenInTurn,
    )
}

/// The user's sequence "Curve Tuning" (ui.md 1124): Core by Core for 1 round with 2 minutes on
/// each core, preferred cores first; All Cores for 15 minutes, small; Processor Diagnostic for 15
/// minutes; twice, stopping at a failed step.
pub(crate) fn curve_tuning() -> Option<Sequence> {
    let core_by_core = Test::new(
        Length::Rounds(Rounds::ONE),
        Options::CoreByCore {
            size: ComputationSize::default(),
            instruction_set: engine::test::InstructionSet::default(),
            cores: CoreByCoreOptions {
                time_on_each_core: CoreTime::from_secs(2 * MINUTE).ok()?,
                order: CoreOrder::PreferredFirst,
                ..CoreByCoreOptions::default()
            },
        },
    )
    .ok()?;
    let all_cores = Test::new(
        Length::Minutes(Minutes::QUARTER_HOUR),
        Options::AllCores(Processor {
            size: ComputationSize::Small,
            ..Processor::default()
        }),
    )
    .ok()?;
    let diagnostic = Test::default_for(Kind::ProcessorDiagnostic);
    Sequence::new(
        "Curve Tuning",
        vec![core_by_core, all_cores, diagnostic],
        Repeat::new(2).ok()?,
        OnFailure::Stop,
    )
    .ok()
}

/// The file of "Curve Tuning" in the directory of the sequences.
pub(crate) const CURVE_TUNING_FILE: &str = "curve-tuning.toml";

/// Writes "Curve Tuning" into `sequences` unless a file of it is there.
///
/// # Errors
///
/// When the directory or the file cannot be written.
pub(crate) fn write_sequences(sequences: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(sequences)?;
    let file = sequences.join(CURVE_TUNING_FILE);
    if !file.exists() {
        let sequence = curve_tuning()
            .ok_or_else(|| io::Error::other("the sequence Curve Tuning is not valid"))?;
        sequence_file::save(&file, &sequence)?;
    }
    Ok(file)
}

/// Replaces every record in `runs` with `seeded`, planned on `snapshot`, the recording of
/// `machine`, with the user's pins and derived pair `sensors`, each keeping `private`. A run of the
/// history is played as the demo's scripted runs are, its samples and its journal those a real run
/// of its kind writes; the run of state 13 keeps only its last lines.
///
/// # Errors
///
/// When a record cannot be written.
pub(crate) fn write_runs(
    runs: &Path,
    machine: Machine,
    snapshot: &Snapshot,
    seeded: &[Seeded],
    sensors: &SensorChoice,
    private: &engine::record::RunPrivate,
) -> io::Result<()> {
    match fs::remove_dir_all(runs) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    fs::create_dir_all(runs)?;
    let inventory = Inventory::with(Path::new(config::LIBEXECDIR), Engine::ALL);
    let mask = CpuMask::new(snapshot.topology.cpus.iter().map(|cpu| cpu.id).collect());
    for run in seeded {
        if run.end.froze_in_turn() {
            write_frozen(runs, snapshot, &inventory, &mask, run, sensors, private)?;
        } else {
            play_run(runs, machine, snapshot, run, sensors, private)?;
        }
    }
    Ok(())
}

/// The request `run` was started with, its pins and derived pair `sensors`.
fn request_of(run: &Seeded, sensors: &SensorChoice) -> Request {
    Request {
        title: run.title.clone(),
        tests: run.tests.clone(),
        on_failure: run.on_failure,
        first_error: FirstError::GoOn,
        temperature: TemperaturePreference::default(),
        stop_on_battery: true,
        span: None,
        started_unix_ms: run.started_unix_ms,
        versions: crate::words::kinds::version_map(config::VERSION),
        origin: run.origin,
        sensors: sensors.clone(),
    }
}

/// Plays `run` on `machine`, whose recording is `snapshot`, at once into `runs`: the scripted
/// run of its steps, their lengths and its error, frozen at its end when it was interrupted; its
/// record keeping `private`.
fn play_run(
    runs: &Path,
    machine: Machine,
    snapshot: &Snapshot,
    run: &Seeded,
    sensors: &SensorChoice,
    private: &engine::record::RunPrivate,
) -> io::Result<()> {
    let request = request_of(run, sensors);
    let errors = match (run.end.error_cpu(), run.steps.first()) {
        (Some(cpu), Some(step)) => vec![(*step / 2, wrong_result(cpu))],
        _ => Vec::new(),
    };
    let cut = run.end == End::Interrupted;
    let scenario = Scenario::of_seeded(&request, snapshot, machine, &run.steps, errors, cut);
    // The clock stands at the run's end: everything up to it plays at once.
    let clock = DemoClock::new(scenario.moment, 1, true);
    let mut player = Player::new(
        scenario,
        machine,
        snapshot,
        runs.to_path_buf(),
        Arc::new(Control::new(clock)),
    )
    .seeded(private);
    if cut {
        player = player.freezing();
    }
    let directory = match Box::new(player).play(&Stop::new(), &mut |_| {}) {
        Returned::Session(Ok(ended)) => {
            ended.writer.wait();
            ended
                .saved
                .map_err(|error| io::Error::other(error.to_string()))?;
            ended.directory
        }
        Returned::Session(Err(error)) => return Err(io::Error::other(error.to_string())),
        Returned::Frozen { directory, writer } => {
            writer.wait();
            directory
        }
    };
    wait_unlocked(&directory);
    Ok(())
}

/// Writes `run`, frozen in its last turn (state 13), into `runs`: its steps' starts and ends, the
/// line it wrote last and a last sample, keeping `private`.
fn write_frozen(
    runs: &Path,
    snapshot: &Snapshot,
    inventory: &Inventory,
    mask: &CpuMask,
    run: &Seeded,
    sensors: &SensorChoice,
    private: &engine::record::RunPrivate,
) -> io::Result<()> {
    let request = request_of(run, sensors);
    let planned = Planned::new(&request, snapshot, inventory, mask);
    let mut recorder = Recorder::create(runs, &planned.info, private)?;
    let event = |at: Duration, kind| RunEvent {
        generation: 1,
        at,
        kind,
    };
    let mut at = Duration::ZERO;
    let last = run.steps.len().saturating_sub(1);
    for (index, (step, test)) in run.steps.iter().zip(&run.tests).enumerate() {
        recorder.record(&event(at, EventKind::Started));
        if let Some(cpu) = run.end.error_cpu()
            && index == 0
        {
            recorder.record(&event(at + *step / 2, EventKind::Error(wrong_result(cpu))));
        }
        at += *step;
        if run.end.froze_in_turn() && index == last {
            // The run's last lines: a turn or an engine started, then a sample whose checkpoint
            // keeps the last values; the machine froze after it.
            recorder.record(&event(
                at.saturating_sub(INTO_TURN),
                last_line(test.kind(), snapshot),
            ));
            recorder.record(&event(
                at,
                EventKind::Sample(Box::new(last_sample(snapshot))),
            ));
        } else {
            recorder.record(&event(at, EventKind::Finished));
        }
    }
    let directory = recorder.directory().to_path_buf();
    if run.end.froze_in_turn() {
        drop(recorder);
    } else {
        recorder
            .finish(SAVE_BOUND)
            .saved
            .map_err(|error| io::Error::other(error.to_string()))?;
    }
    // The writer's thread holds the live lock and its lease until it ends, just after the
    // recorder's end; until then a scan would take the record for a running one, or one still
    // being saved.
    wait_unlocked(&directory);
    Ok(())
}

/// A wrong result of Mlucas on `cpu`.
fn wrong_result(cpu: u32) -> RunError {
    RunError {
        kind: ErrorKind::WrongResult,
        unit: Unit::Cpu(cpu),
        detail: ErrorDetail::Code("ERR_ROUNDOFF".to_owned()),
        output: None,
        temperature: None,
        clock_khz: None,
    }
}

/// How long before its end an interrupted run started its last turn: "2 min 40 s into its turn"
/// (ui.md 950).
const INTO_TURN: Duration = Duration::from_secs(2 * MINUTE + 40);

/// The line an interrupted run of `kind` wrote before its last sample: a turn beginning, or an
/// engine starting.
fn last_line(kind: Kind, snapshot: &Snapshot) -> EventKind {
    match kind {
        Kind::CoreByCore => {
            let (core, cpus) = interrupted_core(snapshot);
            EventKind::TurnStarted {
                round: 0,
                core,
                cpus,
            }
        }
        Kind::AllCores
        | Kind::ProcessorDiagnostic
        | Kind::Memory
        | Kind::Cooling
        | Kind::ProcessorAndMemory => EventKind::EngineStarted {
            unit: Unit::Cpu(0),
            pid: 1,
            fft_kilo: Some(64),
        },
    }
}

/// The core of the interrupted turn: the sixth of the first package, Core 5 on A (ui.md 950), or
/// the last of a machine with fewer; with its logical CPUs.
fn interrupted_core(snapshot: &Snapshot) -> (CoreRef, Vec<u32>) {
    let mut cores: BTreeMap<(u32, u32), Vec<u32>> = BTreeMap::new();
    for cpu in &snapshot.topology.cpus {
        if let (Some(&package), Some(&core)) = (cpu.package.value(), cpu.core.value()) {
            cores.entry((package, core)).or_default().push(cpu.id);
        }
    }
    cores
        .into_iter()
        .filter(|((package, _), _)| *package == 0)
        .take(6)
        .last()
        .map_or_else(
            || {
                (
                    CoreRef {
                        package: 0,
                        core: 0,
                    },
                    vec![0],
                )
            },
            |((package, core), cpus)| (CoreRef { package, core }, cpus),
        )
}

/// The last sample of an interrupted run: what the machine's recording reads.
fn last_sample(snapshot: &Snapshot) -> Sample {
    Sample {
        tick: 0,
        at: Duration::ZERO,
        clocks: Reading::Value(snapshot.clocks.clone()),
        load: Reading::Value(snapshot.load.clone()),
        sensors: Reading::Value(snapshot.sensors.clone()),
        counters: Reading::Value(snapshot.counters.clone()),
        pressure: Reading::NoValue(Reason::NotRecorded),
        power: Reading::Value(snapshot.power.clone()),
    }
}

/// Waits until the record in `directory` is no longer live: its writer lets go of the lock as it
/// ends, just after the recorder's end.
fn wait_unlocked(directory: &Path) {
    for _ in 0..500 {
        if !matches!(
            record::load(directory).map(|loaded| loaded.status),
            Ok(Status::Live)
        ) && !record::is_writing(directory)
        {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    tracing::warn!("Demo: the record {} stayed live", directory.display());
}

#[cfg(test)]
mod tests;
