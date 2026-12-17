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

//! A run in the support report: [`RunExtract`], an allowlist written field by field, never the
//! record re-serialised. Typed values still carry free text (an error keeps up to 4 KiB of the
//! engine's output, a sensor's device is a path), so only numbers, enums, times and the sensor
//! identities replaced by [`Remap`] go in; a title the user wrote becomes "Sequence `<n>`"; the
//! snapshot goes through [`Snapshot`]'s `Deserialize` and `Serialize`, so that no private field
//! and no unknown field survives, and must pass [`validate::check_snapshot`].

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    path::Path,
    time::Duration,
};

use engine::{
    cooling::{Classification, Settle},
    inventory::Inventory,
    record::{self, Dropped, LoadError, OwnSensors, PowerSource, Row, RunInfo, Why},
    safety::Limit,
    sequence::{BuiltIn, OnFailure},
    state::{Counts, ErrorEntry, Layout, Outcome, StepState, Then, Verdict},
    supervisor::{ErrorDetail, ErrorKind, EventKind, FirstError, Unit},
    test::{
        ComputationSize, CoreOrder, CoreRef, CoreThreads, CpuChoice, InstructionSet, Kind, Length,
        LoadPattern, MemorySize, Options, Pattern, SettleSensor, Test, Threads,
    },
};
use machine::{Snapshot, redact::PrivateValues, sensors::SensorId, validate};
use serde::Serialize;

use super::remap::Remap;
use crate::run;

/// The format of an extract.
const FORMAT: u32 = 1;

/// The placeholders of the titles the user wrote: "Sequence 1", "Sequence 2"… by first
/// appearance across the archive.
#[derive(Debug, Default)]
pub(crate) struct Placeholders {
    given: u32,
}

impl Placeholders {
    /// The next placeholder.
    fn next(&mut self) -> String {
        self.given += 1;
        format!("Sequence {}", self.given)
    }

    /// How many titles were replaced.
    pub(crate) const fn given(&self) -> u32 {
        self.given
    }
}

/// A run's title: a test's or a built-in sequence's by its kind, any other (a sequence of the
/// user's, or a record that does not say where it came from) a placeholder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Title {
    /// A test started on its own.
    Test(Kind),
    /// A built-in sequence.
    BuiltIn(BuiltIn),
    /// What the user wrote, replaced.
    Placeholder(String),
}

/// What a step tests.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum LayoutExtract {
    /// These CPUs, all at once.
    Selected { cpus: Vec<u32> },
    /// One turn after another.
    CoreByCore {
        turns: Vec<Vec<u32>>,
        skipped: Vec<u32>,
        rounds: Option<u64>,
    },
    /// The memory test.
    Memory {
        threads: u32,
        rounds: Option<u64>,
        patterns: Vec<Pattern>,
    },
}

/// A step of the setup.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct StepExtract {
    kind: Kind,
    /// None when the step's test was not available.
    layout: Option<LayoutExtract>,
}

/// The CPUs a test was given.
fn cpus_of(choice: &CpuChoice) -> Option<Vec<u32>> {
    match choice {
        CpuChoice::All => None,
        CpuChoice::Only(cpus) => Some(cpus.iter().collect()),
    }
}

/// A test's options.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum OptionsExtract {
    AllCores {
        size: ComputationSize,
        instruction_set: InstructionSet,
        cpus: Option<Vec<u32>>,
    },
    CoreByCore {
        size: ComputationSize,
        instruction_set: InstructionSet,
        time_on_each_core_s: u64,
        order: CoreOrder,
        threads: CoreThreads,
        skip: Vec<CoreRef>,
        #[serde(skip_serializing_if = "LoadPattern::is_steady")]
        load: LoadPattern,
    },
    ProcessorDiagnostic {
        cpus: Option<Vec<u32>>,
    },
    Memory {
        size_half_gib: Option<u32>,
        threads: Option<u32>,
        patterns: Vec<Pattern>,
    },
    Cooling {
        maximum_minutes: u8,
        settle: Option<SensorId>,
    },
    ProcessorAndMemory {
        size: ComputationSize,
        instruction_set: InstructionSet,
        cpus: Option<Vec<u32>>,
        memory_half_gib: Option<u32>,
    },
}

impl OptionsExtract {
    fn of(options: &Options, remap: &mut Remap) -> Self {
        match options {
            Options::AllCores(processor) => Self::AllCores {
                size: processor.size,
                instruction_set: processor.instruction_set,
                cpus: cpus_of(&processor.cpus),
            },
            Options::CoreByCore {
                size,
                instruction_set,
                cores,
            } => Self::CoreByCore {
                size: *size,
                instruction_set: *instruction_set,
                time_on_each_core_s: cores.time_on_each_core.secs(),
                order: cores.order,
                threads: cores.threads,
                skip: cores.skip.iter().copied().collect(),
                load: cores.load,
            },
            Options::ProcessorDiagnostic { cpus } => Self::ProcessorDiagnostic {
                cpus: cpus_of(cpus),
            },
            Options::Memory(memory) => Self::Memory {
                size_half_gib: memory.size.map(MemorySize::half_gib),
                threads: memory.threads.map(Threads::get),
                patterns: memory.patterns.as_slice().to_vec(),
            },
            Options::Cooling { maximum, settle } => Self::Cooling {
                maximum_minutes: maximum.get(),
                settle: match settle {
                    SettleSensor::Automatic => None,
                    SettleSensor::Sensor(id) => Some(remap.id(id)),
                },
            },
            Options::ProcessorAndMemory { processor, size } => Self::ProcessorAndMemory {
                size: processor.size,
                instruction_set: processor.instruction_set,
                cpus: cpus_of(&processor.cpus),
                memory_half_gib: size.map(MemorySize::half_gib),
            },
        }
    }

    /// The instruction set the test asked for, where it has one.
    const fn instruction_set(&self) -> Option<InstructionSet> {
        match self {
            Self::AllCores {
                instruction_set, ..
            }
            | Self::CoreByCore {
                instruction_set, ..
            }
            | Self::ProcessorAndMemory {
                instruction_set, ..
            } => Some(*instruction_set),
            Self::ProcessorDiagnostic { .. } | Self::Memory { .. } | Self::Cooling { .. } => None,
        }
    }
}

/// A test as the user defined it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct TestExtract {
    kind: Kind,
    length: Length,
    options: OptionsExtract,
}

impl TestExtract {
    fn of(test: &Test, remap: &mut Remap) -> Self {
        Self {
            kind: test.kind(),
            length: test.length(),
            options: OptionsExtract::of(test.options(), remap),
        }
    }
}

/// The safety stops in force.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct SafetyExtract {
    limit: Option<Limit>,
    stop_on_battery: bool,
    temperatures: Vec<SensorId>,
}

/// Where the run's power came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum PowerExtract {
    Measured(SensorId),
    Derived {
        current: SensorId,
        voltage: SensorId,
    },
    NotMeasured(Why),
}

/// The cooling result.
#[derive(Clone, Debug, PartialEq, Serialize)]
struct CoolingExtract {
    classification: Classification,
    settled_after_ms: Option<u64>,
    settled_sensor: Option<SensorId>,
    not_settled_within_ms: Option<u64>,
}

/// How the run ended.
#[derive(Clone, Debug, PartialEq, Serialize)]
struct ResultExtract {
    verdict: Verdict,
    then: Option<Then>,
    duration_ms: u64,
    steps_ran: usize,
    steps_skipped: usize,
    steps: Vec<StepState>,
    counts: Counts,
    dropped: Option<Dropped>,
    cooling: Option<CoolingExtract>,
}

/// An error, never with the engine's output or its words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct ErrorExtract {
    at_ms: u64,
    into_step_ms: u64,
    step: usize,
    kind: ErrorKind,
    unit: Unit,
    cpus: Vec<u32>,
    core: Option<CoreRef>,
    /// The FFT length in K the CPU's Mlucas ran.
    size_kilo: Option<u32>,
    instruction_set: Option<InstructionSet>,
    /// The memory test's round.
    round: Option<u64>,
    /// The signal that ended the engine.
    signal: Option<i32>,
    /// The status it exited with.
    exit: Option<i32>,
    temperature_millidegrees: Option<i64>,
    clock_khz: Option<u64>,
}

/// An event, as its kind and its time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct EventExtract {
    at_ms: u64,
    kind: &'static str,
}

/// A run in the support report.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct RunExtract {
    format: u32,
    title: Title,
    started_unix_ms: u64,
    versions: BTreeMap<String, String>,
    setup: Vec<StepExtract>,
    on_failure: OnFailure,
    logical_cpus: usize,
    definition: Vec<TestExtract>,
    safety: SafetyExtract,
    first_error: FirstError,
    pinned: Vec<SensorId>,
    power: PowerExtract,
    /// The snapshot, sensors replaced; none when it does not read as one, or holds what must not
    /// be published.
    snapshot: Option<serde_json::Value>,
    result: Option<ResultExtract>,
    errors: Vec<ErrorExtract>,
    errors_not_kept: u64,
    events: Vec<EventExtract>,
}

/// A run extracted: its `run.json` and `samples.csv` for the archive, and what it tells the rest
/// of the report.
#[derive(Debug)]
pub(crate) struct Extracted {
    /// The extract.
    pub(crate) run: RunExtract,
    /// The samples, as numbers under the replaced identities.
    pub(crate) samples: String,
    /// The private values its `private.json` holds, for the scan.
    pub(crate) private: PrivateValues,
    /// Whether it has a `private.json`, which is left out.
    pub(crate) had_private: bool,
    /// The errors whose engine output was left out.
    pub(crate) outputs_left_out: usize,
    /// Whether its snapshot was left out.
    pub(crate) snapshot_left_out: bool,
}

/// The versions a record names, the known ones only, each a version's characters only.
fn versions(info: &RunInfo) -> BTreeMap<String, String> {
    const KNOWN: [&str; 4] = ["cautes", "mlucas", "mlucas_snapshot", "opendcdiag_snapshot"];
    info.versions
        .iter()
        .filter(|(name, version)| {
            KNOWN.contains(&name.as_str())
                && (1..=32).contains(&version.len())
                && version.bytes().all(|byte| {
                    byte.is_ascii_digit()
                        || byte.is_ascii_lowercase()
                        || matches!(byte, b'.' | b'-' | b'+')
                })
        })
        .map(|(name, version)| (name.clone(), version.clone()))
        .collect()
}

/// The name of an event's kind.
const fn event_name(kind: &EventKind) -> &'static str {
    match kind {
        EventKind::Started => "started",
        EventKind::Sample(_) => "sample",
        EventKind::EngineStarted { .. } => "engine_started",
        EventKind::Verified { .. } => "verified",
        EventKind::TurnStarted { .. } => "turn_started",
        EventKind::TurnEnded { .. } => "turn_ended",
        EventKind::MemoryPreparing { .. } => "memory_preparing",
        EventKind::MemoryTaken { .. } => "memory_taken",
        EventKind::MemoryProgress { .. } => "memory_progress",
        EventKind::MemoryRound { .. } => "memory_round",
        EventKind::Error(_) => "error",
        EventKind::Ended { .. } => "ended",
        EventKind::Stopping(_) => "stopping",
        EventKind::Aborted(_) => "aborted",
        EventKind::Throttled { .. } => "throttled",
        EventKind::Settled(_) => "settled",
        EventKind::SwitchedToBattery => "switched_to_battery",
        EventKind::Finished => "finished",
        EventKind::Interrupted => "interrupted",
        EventKind::SelfTests(_) => "self_tests",
    }
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

fn layout(layout: &Layout) -> LayoutExtract {
    match layout {
        Layout::Selected { cpus } => LayoutExtract::Selected {
            cpus: cpus.iter().copied().collect(),
        },
        Layout::CoreByCore {
            turns,
            skipped,
            rounds,
        } => LayoutExtract::CoreByCore {
            turns: turns.iter().map(|turn| turn.cpus.clone()).collect(),
            skipped: skipped.iter().copied().collect(),
            rounds: *rounds,
        },
        Layout::Memory {
            threads,
            rounds,
            patterns,
        } => LayoutExtract::Memory {
            threads: *threads,
            rounds: *rounds,
            patterns: patterns.clone(),
        },
    }
}

fn error(entry: &ErrorEntry, info: &RunInfo, definition: &[TestExtract]) -> ErrorExtract {
    let core = entry
        .cpus
        .first()
        .and_then(|cpu| info.setup.cores.get(cpu))
        .copied();
    let instruction_set = (!definition.is_empty())
        .then(|| &definition[entry.step % definition.len()])
        .filter(|test| {
            info.setup
                .steps
                .get(entry.step)
                .is_some_and(|step| step.kind == test.kind)
        })
        .and_then(|test| test.options.instruction_set());
    let (round, signal, exit) = match &entry.error.detail {
        ErrorDetail::Memory(memory) => (Some(memory.round), None, None),
        ErrorDetail::Signal(signal) => (None, Some(*signal), None),
        ErrorDetail::Exit(status) => (None, None, Some(*status)),
        ErrorDetail::None
        | ErrorDetail::Code(_)
        | ErrorDetail::Diagnostic { .. }
        | ErrorDetail::Kernel { .. } => (None, None, None),
    };
    ErrorExtract {
        at_ms: millis(entry.at),
        into_step_ms: millis(entry.into_step),
        step: entry.step,
        kind: entry.error.kind,
        unit: entry.error.unit,
        cpus: entry.cpus.clone(),
        core,
        size_kilo: entry.fft_kilo,
        instruction_set,
        round,
        signal,
        exit,
        temperature_millidegrees: entry.temperature,
        clock_khz: entry.clock_khz,
    }
}

fn result(
    outcome: &Outcome,
    steps: Vec<StepState>,
    file: Option<&record::ResultFile>,
    remap: &mut Remap,
) -> ResultExtract {
    ResultExtract {
        verdict: outcome.verdict.clone(),
        then: outcome.then.clone(),
        duration_ms: millis(outcome.duration),
        steps_ran: outcome.steps_ran,
        steps_skipped: outcome.steps_skipped,
        steps,
        counts: file.map_or_else(Default::default, |file| file.counts),
        dropped: file.and_then(|file| file.dropped),
        cooling: file.and_then(|file| file.cooling.as_ref()).map(|cooling| {
            let (settled_after_ms, settled_sensor, not_settled_within_ms) = match &cooling.settle {
                Settle::Settled(settled) => (
                    Some(millis(settled.after)),
                    Some(remap.id(&settled.sensor)),
                    None,
                ),
                Settle::NotWithin(maximum) => (None, None, Some(millis(*maximum))),
            };
            CoolingExtract {
                classification: cooling.classification,
                settled_after_ms,
                settled_sensor,
                not_settled_within_ms,
            }
        }),
    }
}

/// The samples as CSV: the time, the clocks, the derived power and the throttling, then a column
/// per sensor identity (replaced), by first appearance.
fn samples(rows: &[record::SampleRow], remap: &mut Remap) -> String {
    let mut columns: Vec<SensorId> = Vec::new();
    let mut seen: BTreeSet<SensorId> = BTreeSet::new();
    let mut table: Vec<(&record::SampleRow, BTreeMap<SensorId, i64>)> = Vec::new();
    for sample in rows {
        let Row { channels, own, .. } = &sample.row;
        let mut values = BTreeMap::new();
        let read = channels
            .iter()
            .map(|(_, id, value)| (id, Some(*value)))
            .chain(
                own.iter()
                    .map(|(id, value)| (id, value.map(|(_, value)| value))),
            );
        for (id, value) in read {
            let id = remap.id(id);
            if seen.insert(id.clone()) {
                columns.push(id.clone());
            }
            if let Some(value) = value {
                values.insert(id, value);
            }
        }
        table.push((sample, values));
    }
    let mut csv = String::from(
        "seconds,ms,clock_mean_khz,clock_highest_khz,clock_performance_khz,clock_efficiency_khz,derived,throttled_events,throttled_ms",
    );
    for id in &columns {
        let _infallible = write!(csv, ",{}/{}/{}", id.driver, id.device, id.channel);
    }
    csv.push('\n');
    let cell = |value: Option<String>| value.unwrap_or_default();
    for (sample, values) in table {
        let row = &sample.row;
        let _infallible = write!(
            csv,
            "{},{},{},{},{},{},{},{},{}",
            sample.seconds,
            cell(sample.ms.map(|ms| ms.to_string())),
            cell(row.clock.mean.map(|khz| khz.to_string())),
            cell(row.clock.highest.map(|khz| khz.to_string())),
            cell(row.clock.performance.map(|khz| khz.to_string())),
            cell(row.clock.efficiency.map(|khz| khz.to_string())),
            cell(row.derived.map(|value| value.to_string())),
            cell(row.throttled.map(|throttled| throttled.events.to_string())),
            cell(
                row.throttled
                    .map(|throttled| millis(throttled.time).to_string())
            ),
        );
        for id in &columns {
            let _infallible = write!(csv, ",{}", cell(values.get(id).map(i64::to_string)));
        }
        csv.push('\n');
    }
    csv
}

/// The private values a run's `private.json` holds: its host name, its modules' serial numbers
/// and the machine's ID.
fn private_of(kept: Option<&record::RunPrivate>) -> PrivateValues {
    let mut private = PrivateValues::default();
    if let Some(kept) = kept {
        if let Some(host) = &kept.host_name {
            private.add_text(host.clone());
        }
        if let Some(machine) = &kept.machine {
            private.add_text(machine.clone());
        }
        for module in &kept.modules {
            if let Some(serial) = &module.serial {
                private.add_serial(serial);
            }
        }
    }
    private
}

/// The run's snapshot through [`Snapshot`]'s `Deserialize` and `Serialize`, its sensors
/// replaced; none when it does not read as one, or holds what must not be published.
fn snapshot_of(
    info: &RunInfo,
    remap: &mut Remap,
    private: &PrivateValues,
) -> Option<serde_json::Value> {
    let mut snapshot = serde_json::from_value::<Snapshot>(info.snapshot.clone()).ok()?;
    remap.snapshot(&mut snapshot);
    let json = serde_json::to_string(&snapshot).ok()?;
    if !validate::check_snapshot(&json, private).is_empty() {
        return None;
    }
    serde_json::to_value(&snapshot).ok()
}

/// Extracts the record in `directory`, planned again with `inventory`, replacing its sensor
/// identities with `remap` and its user's title with the next of `placeholders`. The snapshot
/// is checked against `private` (and the record's own private values). It blocks on file I/O.
///
/// # Errors
///
/// The record cannot be read.
pub(crate) fn extract(
    directory: &Path,
    inventory: &Inventory,
    remap: &mut Remap,
    placeholders: &mut Placeholders,
    private: &PrivateValues,
) -> Result<Extracted, LoadError> {
    let past = run::replay(directory, inventory)?;
    let events = record::events(directory)?;
    let info = &past.info;
    let sensors = info.sensors();
    let rows = record::samples(directory, &OwnSensors::of(&sensors))?.rows;
    let run_private = private_of(past.private.as_ref());
    let title = match info.origin {
        Some(record::Origin::Test(kind)) => Title::Test(kind),
        Some(record::Origin::BuiltIn(built_in)) => Title::BuiltIn(built_in),
        Some(record::Origin::Sequence) | None => Title::Placeholder(placeholders.next()),
    };
    let definition: Vec<TestExtract> =
        info.definition
            .as_ref()
            .map_or_else(Default::default, |definition| {
                definition
                    .tests
                    .iter()
                    .map(|test| TestExtract::of(test, remap))
                    .collect()
            });
    let safety = SafetyExtract {
        limit: info.safety.limit,
        stop_on_battery: info.safety.stop_on_battery,
        temperatures: info
            .safety
            .temperatures
            .iter()
            .map(|id| remap.id(id))
            .collect(),
    };
    let pinned = sensors.pinned.iter().map(|id| remap.id(id)).collect();
    let power = match sensors.power.clone() {
        PowerSource::Measured(id) => PowerExtract::Measured(remap.id(&id)),
        PowerSource::Derived(pair) => PowerExtract::Derived {
            current: remap.id(&pair.current),
            voltage: remap.id(&pair.voltage),
        },
        PowerSource::NotMeasured(why) => PowerExtract::NotMeasured(why),
    };
    let mut checked = private.clone();
    checked.extend(&run_private);
    let snapshot = snapshot_of(info, remap, &checked);
    let snapshot_left_out = snapshot.is_none();
    let (entries, errors_not_kept) = past.state.errors();
    let errors = entries
        .iter()
        .map(|entry| error(entry, info, &definition))
        .collect();
    let outputs_left_out = entries
        .iter()
        .filter(|entry| entry.error.output.is_some())
        .count();
    let outcome = past.result.as_ref().map(|file| file.outcome.clone());
    let run = RunExtract {
        format: FORMAT,
        title,
        started_unix_ms: info.started_unix_ms,
        versions: versions(info),
        setup: info
            .setup
            .steps
            .iter()
            .map(|step| StepExtract {
                kind: step.kind,
                layout: step.layout.as_ref().map(layout),
            })
            .collect(),
        on_failure: info.setup.on_failure,
        logical_cpus: info.setup.cpus.len(),
        definition,
        safety,
        first_error: info.first_error,
        pinned,
        power,
        snapshot,
        result: outcome
            .as_ref()
            .map(|outcome| result(outcome, past.state.steps(), past.result.as_ref(), remap)),
        errors,
        errors_not_kept,
        events: events
            .events
            .iter()
            .filter(|event| !matches!(event.kind, EventKind::Sample(_)))
            .map(|event| EventExtract {
                at_ms: millis(event.at),
                kind: event_name(&event.kind),
            })
            .collect(),
    };
    Ok(Extracted {
        run,
        samples: samples(&rows, remap),
        private: run_private,
        had_private: past.private.is_some(),
        outputs_left_out,
        snapshot_left_out,
    })
}
