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
//! What only a finished run shows (ui.md 2170 to 2278): "Sensors During the Run", "Parameters",
//! "Hardware and Versions" and the cooling result card, from the run's statistics and the frame its
//! outline keeps. Parameters and hardware are those of the run (rule 4): the request, its plans,
//! the stop in force and the machine as it was when the run started.

use std::time::Duration;

use engine::{
    cooling::{CoolingResult, GRAPHICS_DRIVERS, Limit, Settle},
    plan::{Plan, Unavailable, Work},
    record::RunInfo,
    session::{Planned, Request},
    supervisor::FirstError,
    test::{CoreThreads, CpuChoice, InstructionSet, Options, Test},
};
use machine::{
    features::{CpuInfo, MlucasBuild},
    sensors::{ChannelKind, SensorId},
};

use super::cards::CardsFrame;
use crate::{
    config,
    run::{Line, Series, Snapshot, StepOutline},
    sensor_settings::SensorSettings,
    words::{
        format::TemperatureUnit,
        kinds,
        run::{
            cards::{self as card_words, PowerNote},
            cooling::{self as words, Paragraph, Power, Settling},
            result::{self as result_words, Parameter},
            temperature,
        },
        setup::device_title,
        share::{self as share_words, SharedMachine},
    },
};

/// How many temperature sensors besides the package's "Sensors During the Run" lists.
const OTHER_TEMPERATURES: usize = 4;

/// How long the power of the cooling result is averaged over, to the end.
const POWER_AVERAGE: Duration = Duration::from_mins(2);

/// A sensor as the result names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Sensor {
    /// Its series.
    pub(crate) line: Line,
    /// Its identity.
    pub(crate) id: SensorId,
    /// Its name: the label, else the channel.
    pub(crate) name: String,
    /// Its device's title, numbered where the machine has several of that title: "Processor 1".
    pub(crate) device: String,
    /// Its device's title alone: "Memory modules".
    pub(crate) kind: String,
}

/// What a finished run's sections are made from, kept with the run's outline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ResultFrame {
    /// The machine's temperature, fan and power sensors, in its order.
    pub(crate) sensors: Vec<Sensor>,
    /// Each step's parameter row: its title and its value.
    pub(crate) steps: Vec<(String, String)>,
    /// Whether the run stopped at the first error.
    pub(crate) stop_at_first: bool,
    /// The rows of "Hardware and Versions": "Processor", "Memory", "Board and firmware", "System",
    /// "Versions", with their values.
    pub(crate) hardware: Vec<(String, String)>,
    /// How many processor packages the machine has.
    pub(crate) packages: usize,
    /// The stop temperature the run had in force.
    pub(crate) stop: Option<engine::safety::Limit>,
    /// Each step's line of the shared text: "Core by Core: 2 rounds, 3 min per core, …".
    pub(crate) shared_steps: Vec<String>,
    /// The machine of the shared text, without its serial numbers; none when the machine's
    /// description does not read back.
    pub(crate) machine: Option<SharedMachine>,
}

impl ResultFrame {
    /// The frame with the user's names for its sensors (rule 5), at the time it is drawn.
    pub(crate) fn named(&self, settings: &SensorSettings) -> Self {
        let mut named = self.clone();
        for sensor in &mut named.sensors {
            if let Some(user) = settings.name(&sensor.id) {
                user.clone_into(&mut sensor.name);
            }
        }
        named
    }

    /// The frame of `request`, planned as `planned` on the machine `snapshot` describes, whose
    /// steps the outline tells as `steps`.
    pub(crate) fn new(
        request: &Request,
        planned: &Planned,
        snapshot: &machine::Snapshot,
        steps: &[StepOutline],
    ) -> Self {
        let packages = packages_of(snapshot);
        let all = u64::try_from(snapshot.topology.cpus.len()).unwrap_or(u64::MAX);
        // The engines the run ran, as its record names them (rule 4).
        let versions = kinds::recorded_versions(&planned.info.versions, config::VERSION);
        let sequence = request.tests.len() > 1;
        let mut shared_steps = Vec::new();
        let steps = request
            .tests
            .iter()
            .zip(&planned.plans)
            .zip(steps)
            .enumerate()
            .map(|(index, ((test, plan), step))| {
                let parameters = parameters(test, plan, step.build, all);
                // Skipped as the run's setup has it (rule 4), not as the engines here plan it now.
                let ran = planned
                    .info
                    .setup
                    .steps
                    .get(index)
                    .map_or(plan.is_ok(), |step| step.layout.is_some());
                shared_steps.push(shared_step(
                    sequence.then_some(index + 1),
                    &step.title,
                    &result_words::parameters_text(&step.summary, &parameters),
                    ran,
                ));
                (
                    result_words::step_title(sequence.then_some(index + 1), &step.title),
                    result_words::step_value(
                        &step.summary,
                        &parameters,
                        step.kind,
                        ran.then_some(&versions),
                    ),
                )
            })
            .collect();
        Self {
            sensors: sensors(snapshot),
            steps,
            stop_at_first: request.first_error == FirstError::Stop,
            hardware: hardware(snapshot, packages, &versions),
            packages,
            stop: planned.info.safety.limit,
            shared_steps,
            machine: Some(shared_machine(snapshot, packages, &versions)),
        }
    }

    /// The frame of a past run that did not keep what ran: each step by its test alone, with the
    /// record's stop, first-error choice and engine versions (rule 4); its sensors and hardware
    /// rows from the machine as `snapshot` describes it, none when it does not read back.
    pub(crate) fn of_record(
        info: &RunInfo,
        snapshot: Option<&machine::Snapshot>,
        steps: &[StepOutline],
    ) -> Self {
        let packages = snapshot.map_or(1, packages_of);
        let versions = kinds::recorded_versions(&info.versions, config::VERSION);
        let sequence = info.setup.steps.len() > 1;
        let shared_steps = info
            .setup
            .steps
            .iter()
            .zip(steps)
            .enumerate()
            .map(|(index, (setup, step))| {
                shared_step(
                    sequence.then_some(index + 1),
                    &step.title,
                    &step.summary,
                    setup.layout.is_some(),
                )
            })
            .collect();
        let steps = info
            .setup
            .steps
            .iter()
            .zip(steps)
            .enumerate()
            .map(|(index, (setup, step))| {
                (
                    result_words::step_title(sequence.then_some(index + 1), &step.title),
                    result_words::step_value(
                        &step.summary,
                        &[],
                        step.kind,
                        setup.layout.is_some().then_some(&versions),
                    ),
                )
            })
            .collect();
        Self {
            sensors: snapshot.map_or_else(Default::default, sensors),
            steps,
            stop_at_first: info.first_error == FirstError::Stop,
            hardware: snapshot.map_or_else(Default::default, |snapshot| {
                hardware(snapshot, packages, &versions)
            }),
            packages,
            stop: info.safety.limit,
            shared_steps,
            machine: snapshot.map(|snapshot| shared_machine(snapshot, packages, &versions)),
        }
    }

    /// The sensor of `id`.
    fn sensor(&self, id: &SensorId) -> Option<&Sensor> {
        self.sensors.iter().find(|sensor| sensor.id == *id)
    }
}

/// How many processor packages the machine of `snapshot` has; one when it does not tell.
fn packages_of(snapshot: &machine::Snapshot) -> usize {
    snapshot
        .topology
        .cpus
        .iter()
        .filter_map(|cpu| cpu.package.value().copied())
        .collect::<std::collections::BTreeSet<u32>>()
        .len()
        .max(1)
}

/// The temperature, fan and power sensors of the machine, in its order; a device whose title
/// several devices share is numbered from 0, as the sensors page numbers them (ui.md 2807).
fn sensors(snapshot: &machine::Snapshot) -> Vec<Sensor> {
    // Each device with the channels kept, by its title; a device without one is left out of the
    // numbering.
    let devices: Vec<(String, Vec<&machine::sensors::Channel>)> = snapshot
        .sensors
        .devices
        .value()
        .into_iter()
        .flatten()
        .map(|device| {
            let driver = device.driver.value().cloned().unwrap_or_default();
            let channels = device
                .channels
                .value()
                .into_iter()
                .flatten()
                .filter(|channel| {
                    channel.id.is_some()
                        && matches!(
                            channel.kind,
                            ChannelKind::Temperature | ChannelKind::Fan | ChannelKind::Power
                        )
                })
                .collect();
            (device_title(&driver), channels)
        })
        .filter(|(_, channels): &(String, Vec<_>)| !channels.is_empty())
        .collect();
    let mut seen: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    let mut sensors = Vec::new();
    for (title, channels) in &devices {
        let shared = devices.iter().filter(|(other, _)| other == title).count() > 1;
        let number = seen.entry(title.as_str()).or_default();
        let device = if shared {
            result_words::numbered_device(title, *number)
        } else {
            title.clone()
        };
        *number += 1;
        for channel in channels {
            let Some(id) = channel.id.as_ref() else {
                continue;
            };
            sensors.push(Sensor {
                line: Line::Sensor(channel.kind, id.clone()),
                id: id.clone(),
                name: channel
                    .label
                    .value()
                    .cloned()
                    .unwrap_or_else(|| id.channel.clone()),
                device: device.clone(),
                kind: title.clone(),
            });
        }
    }
    sensors
}

/// A step's parameters, as they apply (ui.md 2186 to 2195); `widest` is the build the step's
/// instruction set resolves to, and `all` the machine's logical CPUs.
fn parameters(
    test: &Test,
    plan: &Result<Plan, Unavailable>,
    build: Option<MlucasBuild>,
    all: u64,
) -> Vec<Parameter> {
    let set = |chosen: InstructionSet| match chosen {
        InstructionSet::Automatic => build.map(|build| Parameter::InstructionSet {
            name: kinds::build(build).to_owned(),
            automatic: true,
        }),
        InstructionSet::Sse2 | InstructionSet::Avx2 | InstructionSet::Avx512 => {
            Some(Parameter::InstructionSet {
                name: kinds::instruction_set(chosen),
                automatic: false,
            })
        }
    };
    let cpus = |choice: &CpuChoice| match choice {
        CpuChoice::All => None,
        CpuChoice::Only(list) => Some(Parameter::Cpus {
            selected: list.len(),
            all,
        }),
    };
    match test.options() {
        Options::AllCores(processor) | Options::ProcessorAndMemory { processor, .. } => [
            Some(Parameter::Sizes(processor.size)),
            set(processor.instruction_set),
            cpus(&processor.cpus),
        ]
        .into_iter()
        .flatten()
        .collect(),
        Options::CoreByCore {
            size,
            instruction_set,
            cores,
        } => {
            let mut skipped: Vec<u32> = cores.skip.iter().map(|core| core.core).collect();
            skipped.sort_unstable();
            skipped.dedup();
            [
                Some(Parameter::Sizes(*size)),
                set(*instruction_set),
                Some(Parameter::Order(cores.order)),
                Some(Parameter::BothThreads(cores.threads == CoreThreads::Both)),
                (!skipped.is_empty()).then_some(Parameter::Skipping(skipped)),
            ]
            .into_iter()
            .flatten()
            .collect()
        }
        Options::ProcessorDiagnostic { cpus: choice } => {
            [set(InstructionSet::Automatic), cpus(choice)]
                .into_iter()
                .flatten()
                .collect()
        }
        Options::Memory(memory) => {
            let planned = plan.as_ref().ok().and_then(|plan| match &plan.work {
                Work::Memory(memory) => Some(memory.threads),
                Work::Mlucas { .. }
                | Work::CoreByCore { .. }
                | Work::Diagnostic { .. }
                | Work::ProcessorAndMemory { .. } => None,
            });
            [
                planned
                    .or_else(|| memory.threads.map(engine::test::Threads::get))
                    .map(Parameter::Threads),
                Some(Parameter::Patterns(memory.patterns.as_slice().len())),
            ]
            .into_iter()
            .flatten()
            .collect()
        }
        Options::Cooling { .. } => Vec::new(),
    }
}

/// The rows of "Hardware and Versions", from the machine as it was when the run started.
fn hardware(
    snapshot: &machine::Snapshot,
    packages: usize,
    versions: &kinds::EngineVersions,
) -> Vec<(String, String)> {
    let [
        processor_title,
        memory_title,
        board_title,
        system_title,
        versions_title,
    ] = result_words::hardware_rows();
    let processor = match snapshot.features.cpu.value() {
        Some(CpuInfo::X86_64(cpu)) if !cpu.name.trim().is_empty() => {
            result_words::processor(cpu.name.trim(), packages)
        }
        Some(CpuInfo::Aarch64(cpu)) => result_words::processor(
            &result_words::arm_processor(cpu.implementer, cpu.part),
            packages,
        ),
        Some(CpuInfo::X86_64(_)) | None => result_words::unknown(),
    };
    let mut engines = vec![
        result_words::cautes(config::VERSION),
        kinds::mlucas_name(versions),
    ];
    // OpenDCDiag is built for x86-64 alone: named when the run's machine was one, and by the
    // build's architecture when its processor is not known.
    let x86_64 = match snapshot.features.cpu.value() {
        Some(CpuInfo::X86_64(_)) => true,
        Some(CpuInfo::Aarch64(_)) => false,
        None => cfg!(target_arch = "x86_64"),
    };
    if x86_64 {
        engines.push(kinds::opendcdiag_name(versions));
    }
    engines.push(kinds::memory_name(versions));
    vec![
        (processor_title, processor),
        (memory_title, memory(&snapshot.memory)),
        (board_title, board(&snapshot.system.dmi)),
        (system_title, system(&snapshot.system)),
        (versions_title, result_words::dotted(&engines)),
    ]
}

/// A step's line of the shared text, marked when the step was skipped (it never ran).
fn shared_step(number: Option<usize>, title: &str, parameters: &str, ran: bool) -> String {
    let line = share_words::step_line(number, title, parameters);
    if ran {
        line
    } else {
        share_words::skipped_step(&line)
    }
}

/// The machine as the shared text tells it, from the machine as it was when the run started; its
/// serial numbers are the record's private values, added when the text is made.
fn shared_machine(
    snapshot: &machine::Snapshot,
    packages: usize,
    versions: &kinds::EngineVersions,
) -> SharedMachine {
    let name = match snapshot.features.cpu.value() {
        Some(CpuInfo::X86_64(cpu)) if !cpu.name.trim().is_empty() => cpu.name.trim().to_owned(),
        Some(CpuInfo::Aarch64(cpu)) => result_words::arm_processor(cpu.implementer, cpu.part),
        Some(CpuInfo::X86_64(_)) | None => result_words::unknown(),
    };
    let cpus = &snapshot.topology.cpus;
    let cores = cpus
        .iter()
        .map(|cpu| {
            (
                cpu.package.value().copied(),
                cpu.core.value().copied().unwrap_or(cpu.id),
            )
        })
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    let (board, firmware) = board_parts(&snapshot.system.dmi);
    let hardware = hardware(snapshot, packages, versions);
    let value = |index: usize| {
        hardware
            .get(index)
            .map_or_else(Default::default, |(_, value)| value.clone())
    };
    SharedMachine {
        processor: share_words::processor_line(&name, packages, cores, cpus.len()),
        memory: value(1),
        serials: Vec::new(),
        board: share_words::board_line(board.as_deref(), &firmware),
        system: value(3),
        versions: value(4),
    }
}

/// A kind of memory module: its size in bytes, its type and speed ("DDR4-3600") and its maker and
/// part, each where the firmware gives it.
type ModuleKind = (u64, Option<String>, Option<String>);

/// "Memory": the modules, alike ones counted together, else the total.
fn memory(memory: &machine::memory::Memory) -> String {
    let mut groups: Vec<(ModuleKind, usize)> = Vec::new();
    for module in memory
        .slots
        .value()
        .into_iter()
        .flatten()
        .filter_map(|slot| slot.module.as_ref())
    {
        let Some(size) = module.size_bytes else {
            continue;
        };
        let speed = module.configured_speed_mts.or(module.speed_mts);
        let memory_type = module
            .memory_type
            .as_deref()
            .map(str::trim)
            .filter(|kind| !kind.is_empty());
        let kind = match (memory_type, speed) {
            (Some(kind), Some(speed)) => Some(format!("{kind}-{speed}")),
            (Some(kind), None) => Some(kind.to_owned()),
            (None, Some(speed)) => Some(speed.to_string()),
            (None, None) => None,
        };
        let part = [&module.manufacturer_name, &module.part_number]
            .into_iter()
            .flatten()
            .map(|part| part.trim())
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let part = (!part.is_empty()).then_some(part);
        let key = (size, kind, part);
        match groups.iter_mut().find(|(group, _)| *group == key) {
            Some((_, count)) => *count += 1,
            None => groups.push((key, 1)),
        }
    }
    if groups.is_empty() {
        return memory
            .info
            .value()
            .map_or_else(result_words::unknown, |info| {
                result_words::no_modules(info.total_bytes)
            });
    }
    let modules: Vec<String> = groups
        .iter()
        .map(|((size, kind, part), count)| {
            result_words::modules(*count, *size, kind.as_deref(), part.as_deref())
        })
        .collect();
    result_words::dotted(&modules)
}

/// "Board and firmware": the board's name, or the product's where the firmware names no board,
/// then the firmware's vendor, version and date.
fn board(dmi: &machine::system::Dmi) -> String {
    let (board, firmware) = board_parts(dmi);
    let parts: Vec<String> = board.into_iter().chain(firmware).collect();
    if parts.is_empty() {
        result_words::unknown()
    } else {
        result_words::dotted(&parts)
    }
}

/// The board's name, or the product's where the firmware names no board; and what the firmware
/// gives of its vendor, version and date.
fn board_parts(dmi: &machine::system::Dmi) -> (Option<String>, Vec<String>) {
    let joined = |vendor: &machine::Reading<String>, name: &machine::Reading<String>| {
        let parts: Vec<&str> = [vendor.value(), name.value()]
            .into_iter()
            .flatten()
            .map(|part| part.trim())
            .filter(|part| !part.is_empty())
            .collect();
        (!parts.is_empty()).then(|| parts.join(" "))
    };
    let board = dmi
        .board_name
        .value()
        .and_then(|_| joined(&dmi.board_vendor, &dmi.board_name))
        .or_else(|| joined(&dmi.sys_vendor, &dmi.product_name));
    let firmware = [
        dmi.bios_vendor.value().cloned(),
        dmi.bios_version.value().cloned(),
        dmi.bios_date.value().map(|date| iso_date(date)),
    ]
    .into_iter()
    .flatten()
    .filter(|part| !part.trim().is_empty())
    .collect();
    (board, firmware)
}

/// The firmware's date, "10/03/2025" as it writes it, as "2025-10-03"; another form as it is.
fn iso_date(date: &str) -> String {
    let parts: Vec<&str> = date.trim().split('/').collect();
    match parts.as_slice() {
        [month, day, year]
            if month.len() == 2
                && day.len() == 2
                && year.len() == 4
                && parts
                    .iter()
                    .all(|part| part.chars().all(|digit| digit.is_ascii_digit())) =>
        {
            format!("{year}-{month}-{day}")
        }
        _ => date.trim().to_owned(),
    }
}

/// "System": the distribution and the kernel's release.
fn system(system: &machine::system::System) -> String {
    let os = system
        .os
        .value()
        .and_then(|os| os.pretty_name.clone().or_else(|| os.name.clone()));
    // "Linux version 6.17.8-arch1-1 (…)": the release is the third word.
    let kernel = system
        .kernel
        .value()
        .and_then(|version| version.split_whitespace().nth(2).map(str::to_owned));
    match (os, kernel) {
        (Some(os), Some(kernel)) => result_words::system(&os, &kernel),
        (None, Some(kernel)) => result_words::system(&result_words::unknown(), &kernel),
        (Some(os), None) => os,
        (None, None) => result_words::unknown(),
    }
}

/// One row of "Sensors During the Run".
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StatisticRow {
    /// The sensor's name: "Tctl".
    pub(crate) name: String,
    /// Its device's title under it: "Processor".
    pub(crate) device: String,
    /// The lowest value: "52.0 °C".
    pub(crate) minimum: String,
    /// The average.
    pub(crate) average: String,
    /// The highest.
    pub(crate) maximum: String,
}

/// A value of `line` in words: a temperature in `unit`, a fan's speed, a power, a clock.
fn value_of(line: &Line, value: i64, unit: TemperatureUnit) -> String {
    match line {
        Line::Sensor(ChannelKind::Temperature, _) => temperature(value, unit),
        Line::Sensor(ChannelKind::Fan, _) => card_words::rpm(u64::try_from(value).unwrap_or(0)),
        Line::Sensor(ChannelKind::Power, _) | Line::Derived => card_words::watts(value),
        Line::Sensor(ChannelKind::Voltage, _) => card_words::volts(value),
        Line::Sensor(ChannelKind::Current, _) => card_words::amperes(value),
        Line::MeanClock | Line::HighestClock | Line::PerformanceClock | Line::EfficiencyClock => {
            words::clock(u64::try_from(value).unwrap_or(0))
        }
    }
}

/// "Sensors During the Run" (ui.md 2172 to 2181): the package sensor, a real power sensor, the
/// first four other temperature sensors, then the mean clock, each with its statistics, without
/// repeats and without a sensor that has none; none on a machine without sensors.
pub(crate) fn statistics(
    frame: &ResultFrame,
    cards: &CardsFrame,
    snapshot: &Snapshot,
    unit: TemperatureUnit,
) -> Option<Vec<StatisticRow>> {
    if !cards.has_sensors {
        return None;
    }
    let row = |line: &Line, name: &str, device: &str| {
        let statistic = snapshot.statistics.get(line)?;
        Some(StatisticRow {
            name: name.to_owned(),
            device: device.to_owned(),
            minimum: value_of(line, statistic.min, unit),
            average: value_of(line, statistic.average(), unit),
            maximum: value_of(line, statistic.max, unit),
        })
    };
    let package = cards.package.first().map(|(id, _)| id);
    let power = cards.power.as_ref().map(|(id, _, _)| id);
    // The package sensor, a real power sensor, the pinned sensors (the derived power has its own
    // row, last), then the first four other temperatures: each once.
    let mut shown: Vec<&Line> = Vec::new();
    let mut rows: Vec<StatisticRow> = Vec::new();
    let firsts = package
        .and_then(|id| frame.sensor(id))
        .into_iter()
        .chain(power.and_then(|id| frame.sensor(id)))
        .map(|sensor| (&sensor.line, sensor.name.as_str(), sensor.device.as_str()));
    let pinned = cards
        .pinned
        .iter()
        .filter(|pinned| pinned.line != Line::Derived)
        .map(|pinned| (&pinned.line, pinned.name.as_str(), pinned.device.as_str()));
    for (line, name, device) in firsts.chain(pinned) {
        if !shown.contains(&line)
            && let Some(row) = row(line, name, device)
        {
            shown.push(line);
            rows.push(row);
        }
    }
    let others: Vec<StatisticRow> = frame
        .sensors
        .iter()
        .filter(|sensor| {
            matches!(sensor.line, Line::Sensor(ChannelKind::Temperature, _))
                && !shown.contains(&&sensor.line)
                && snapshot.statistics.contains_key(&sensor.line)
        })
        .take(OTHER_TEMPERATURES)
        .filter_map(|sensor| row(&sensor.line, &sensor.name, &sensor.device))
        .collect();
    rows.extend(others);
    let [name, device] = result_words::mean_clock();
    rows.extend(row(&Line::MeanClock, &name, &device));
    if let Some(derived) = &cards.derived {
        rows.extend(row(&Line::Derived, &derived.name(), &derived.inputs()));
    }
    Some(rows)
}

/// "Parameters" (ui.md 2183 to 2204): a row per step, then "When an error is found" and
/// "Temperature stop", the stop the run had in force.
pub(crate) fn parameters_rows(frame: &ResultFrame, unit: TemperatureUnit) -> Vec<(String, String)> {
    let mut rows = frame.steps.clone();
    let [title, value] = result_words::on_error(frame.stop_at_first);
    rows.push((title, value));
    let stop = frame
        .stop
        .map(|limit| temperature(limit.millidegrees, unit));
    let [title, value] = result_words::temperature_stop(stop.as_deref());
    rows.push((title, value));
    rows
}

/// The sections of a finished run below its errors and events.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Sections {
    /// "Sensors During the Run"; none on a machine without sensors.
    pub(crate) statistics: Option<Vec<StatisticRow>>,
    /// "Parameters".
    pub(crate) parameters: Vec<(String, String)>,
    /// "Hardware and Versions".
    pub(crate) hardware: Vec<(String, String)>,
}

/// The sections of a finished run; without the machine's cards (a past run whose machine does
/// not read back) no sensor is known, so "Sensors During the Run" is left out.
pub(crate) fn sections(
    frame: &ResultFrame,
    cards: Option<&CardsFrame>,
    snapshot: &Snapshot,
    unit: TemperatureUnit,
) -> Sections {
    Sections {
        statistics: cards.and_then(|cards| statistics(frame, cards, snapshot, unit)),
        parameters: parameters_rows(frame, unit),
        hardware: frame.hardware.clone(),
    }
}

/// A row of the cooling result card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CoolingRow {
    /// Its title.
    pub(crate) title: String,
    /// Its value.
    pub(crate) value: String,
    /// Whether the value is a placeholder: "Power" not measured.
    pub(crate) placeholder: bool,
}

/// The cooling result card (ui.md 2215 to 2278).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CoolingCard {
    /// The limit that held.
    pub(crate) limit: Limit,
    /// Its tag: "This machine", "This machine · inferred".
    pub(crate) tag: String,
    /// The paragraph for this machine; none without the package temperature.
    pub(crate) paragraph: Option<String>,
    /// The note when it did not settle in time.
    pub(crate) not_settled: Option<String>,
    /// The note of an inferred limit.
    pub(crate) inferred: Option<String>,
    /// The rows.
    pub(crate) rows: Vec<CoolingRow>,
    /// The cooling result's line of the shared text.
    pub(crate) shared: String,
}

/// What the cooling result card is made from.
pub(crate) struct CoolingInput<'run> {
    /// The run's result frame.
    pub(crate) frame: &'run ResultFrame,
    /// Its cards' frame.
    pub(crate) cards: &'run CardsFrame,
    /// Its reduced data.
    pub(crate) snapshot: &'run Snapshot,
    /// The temperature unit.
    pub(crate) unit: TemperatureUnit,
}

/// The midpoints of the buckets of `series` from `from` to its end.
fn midpoints(series: &Series, from: Duration) -> Vec<i64> {
    series
        .between(from, Duration::MAX)
        .map(|(bucket, _)| i64::midpoint(bucket.min, bucket.max))
        .collect()
}

/// The average of `values`.
fn mean(values: &[i64]) -> Option<i64> {
    let count = i64::try_from(values.len())
        .ok()
        .filter(|count| *count > 0)?;
    Some(values.iter().sum::<i64>() / count)
}

/// Where the series of `line` starts and ends.
fn span(snapshot: &Snapshot, line: &Line) -> Option<(Duration, Duration)> {
    let series = snapshot.lines.get(line)?;
    let start = series.whole().first()?.start;
    let end = series.at(Duration::MAX)?.0.start;
    Some((start, end))
}

/// The average of the last half of `line`.
fn last_half(snapshot: &Snapshot, line: &Line) -> Option<i64> {
    let (start, end) = span(snapshot, line)?;
    let series = snapshot.lines.get(line)?;
    mean(&midpoints(series, start + (end.saturating_sub(start)) / 2))
}

/// The cooling result card of a run whose last step, a Cooling test, completed; none otherwise.
pub(crate) fn cooling_card(input: &CoolingInput<'_>) -> Option<CoolingCard> {
    let CoolingResult {
        classification,
        settle,
    } = input.snapshot.cooling.as_ref()?;
    let unit = input.unit;
    let cards = input.cards;
    let paragraph = classification.temperature.map(|at| {
        let paragraph = match (classification.limit, cards.power_note, cards.reported) {
            (Limit::Temperature, _, _) => Paragraph::Temperature { at },
            (Limit::Clock, _, _) => Paragraph::Clock {
                at,
                several: input.frame.packages > 1,
            },
            (Limit::Power, PowerNote::Limit(limit), Some(maximum)) => Paragraph::Power {
                limit,
                settled: at,
                maximum,
            },
            (Limit::Power, PowerNote::Limits(first, then), Some(maximum)) => {
                Paragraph::TwoPowerLimits {
                    first: (first, first_half_minute(input).unwrap_or(at)),
                    then: (then, at),
                    maximum,
                }
            }
            (
                Limit::Power,
                PowerNote::Limit(_)
                | PowerNote::Limits(..)
                | PowerNote::NoSensor
                | PowerNote::NoSensors,
                _,
            ) => Paragraph::PowerUnreported { settled: at },
        };
        words::paragraph(paragraph, unit)
    });
    let not_settled = match settle {
        Settle::NotWithin(maximum) => Some(words::not_settled_note(*maximum)),
        Settle::Settled(_) => None,
    };
    let inferred = if classification.inferred {
        match (
            classification.temperature,
            classification.highest,
            classification.clock_khz,
        ) {
            (Some(at), Some((from, _)), Some(to)) => Some(words::inferred_note(at, from, to, unit)),
            _ => None,
        }
    } else {
        None
    };
    let [sustained, highest, power, settling] = words::rows();
    let row = |title: String, value: String| CoolingRow {
        title,
        value,
        placeholder: false,
    };
    let mut rows = Vec::new();
    let sustained_value = sustained_clock(input, classification.clock_khz);
    let highest_value = classification
        .highest
        .map(|(khz, at)| words::highest(khz, at));
    let shared = share_words::cooling_line(
        classification.limit,
        classification.inferred,
        sustained_value.as_deref(),
        highest_value.as_deref(),
        match settle {
            Settle::NotWithin(maximum) => Some(*maximum),
            Settle::Settled(_) => None,
        },
    );
    if let Some(value) = sustained_value {
        rows.push(row(sustained, value));
    }
    if let Some(value) = highest_value {
        rows.push(row(highest, value));
    }
    let (value, placeholder) = power_value(input);
    rows.push(CoolingRow {
        title: power,
        value,
        placeholder,
    });
    rows.push(row(settling, settling_value(input, settle)));
    rows.extend(other_sensors(input, matches!(settle, Settle::Settled(_))));
    Some(CoolingCard {
        limit: classification.limit,
        tag: words::tag(classification.inferred),
        paragraph,
        not_settled,
        inferred,
        rows,
        shared,
    })
}

/// The package temperature's highest in the first half minute: under the first of two power
/// limits.
fn first_half_minute(input: &CoolingInput<'_>) -> Option<i64> {
    let (id, _) = input.cards.package.first()?;
    let line = Line::Sensor(ChannelKind::Temperature, id.clone());
    let (start, _) = span(input.snapshot, &line)?;
    input
        .snapshot
        .lines
        .get(&line)?
        .between(start, start + Duration::from_secs(30))
        .map(|(bucket, _)| bucket.max)
        .max()
}

/// "Sustained clock": each kind's on a processor with two, the range under two power limits,
/// else the sustained clock of the classification.
fn sustained_clock(input: &CoolingInput<'_>, clock_khz: Option<u64>) -> Option<String> {
    let khz = |value: i64| u64::try_from(value).unwrap_or(0);
    let snapshot = input.snapshot;
    if let (Some(performance), Some(efficiency)) = (
        last_half(snapshot, &Line::PerformanceClock),
        last_half(snapshot, &Line::EfficiencyClock),
    ) {
        return Some(words::sustained_kinds(khz(performance), khz(efficiency)));
    }
    let two_limits = matches!(input.cards.power_note, PowerNote::Limits(..))
        && snapshot
            .cooling
            .as_ref()
            .is_some_and(|cooling| cooling.classification.limit == Limit::Power);
    if two_limits
        && let Some((start, end)) = span(snapshot, &Line::MeanClock)
        && let Some(series) = snapshot.lines.get(&Line::MeanClock)
    {
        let values = midpoints(series, start + end.saturating_sub(start) / 2);
        if let (Some(low), Some(high)) = (values.iter().min(), values.iter().max()) {
            let (low, high) = (khz(*low), khz(*high));
            if words::clock(low) != words::clock(high) {
                return Some(words::sustained_range(low, high));
            }
        }
    }
    clock_khz.map(words::sustained)
}

/// "Power", and whether it is a placeholder: a real sensor's average of the last two minutes, the
/// limits a laptop reports, or not measured.
fn power_value(input: &CoolingInput<'_>) -> (String, bool) {
    if let Some(derived) = &input.cards.derived {
        let average = span(input.snapshot, &Line::Derived).and_then(|(start, end)| {
            let from = end.saturating_sub(POWER_AVERAGE).max(start);
            mean(&midpoints(input.snapshot.lines.get(&Line::Derived)?, from))
        });
        if let Some(average) = average {
            return (
                words::power(Power::Derived(average, &derived.inputs())),
                false,
            );
        }
    }
    if let Some((id, name, _)) = &input.cards.power {
        let line = Line::Sensor(ChannelKind::Power, id.clone());
        let average = span(input.snapshot, &line).and_then(|(start, end)| {
            let from = end.saturating_sub(POWER_AVERAGE).max(start);
            mean(&midpoints(input.snapshot.lines.get(&line)?, from))
        });
        if let Some(average) = average {
            return (words::power(Power::Sensor(average, name)), false);
        }
    }
    match input.cards.power_note {
        // Not measured, even with the limits known: drawn as such (rule 41).
        PowerNote::Limit(limit) => (words::power(Power::Limit(limit)), true),
        PowerNote::Limits(first, then) => (words::power(Power::Limits(first, then)), true),
        PowerNote::NoSensor | PowerNote::NoSensors => (words::power(Power::NotMeasured), true),
    }
}

/// "Settling": the slowest sensor where it was not the processor's, the package with the throttle
/// counters where the processor counts them, else when; or not within the maximum time.
fn settling_value(input: &CoolingInput<'_>, settle: &Settle) -> String {
    let settling = match settle {
        Settle::NotWithin(maximum) => Settling::NotWithin(*maximum),
        Settle::Settled(settled) => {
            let processor = input
                .cards
                .package
                .iter()
                .any(|(id, _)| *id == settled.sensor);
            match input.frame.sensor(&settled.sensor) {
                Some(sensor) if !processor => {
                    return words::settling(Settling::Slowest(&sensor.name, settled.after));
                }
                Some(_) | None if input.cards.counts_throttling => Settling::Package(
                    settled.after,
                    input
                        .snapshot
                        .throttled
                        .is_none_or(|throttled| throttled.events == 0),
                ),
                Some(_) | None => Settling::After(settled.after),
            }
        }
    };
    words::settling(settling)
}

/// The rows of the other sensors (ui.md 2267 to 2278; settled in M4b): every temperature and fan
/// with a value at the end but the package sensor's device, the graphics cards' (as the settling
/// leaves them out) and fans that stood still the whole run; sensors of one name on several
/// devices of one title share a row, "Memory modules (temp1 × 4)", with the range of their
/// values.
fn other_sensors(input: &CoolingInput<'_>, settled: bool) -> Vec<CoolingRow> {
    let snapshot = input.snapshot;
    let package = input.cards.package.first().map(|(id, _)| &id.device);
    let mut groups: Vec<(&Sensor, Vec<i64>)> = Vec::new();
    for sensor in &input.frame.sensors {
        let wanted = match sensor.line {
            Line::Sensor(ChannelKind::Temperature, _) => true,
            Line::Sensor(ChannelKind::Fan, _) => snapshot
                .statistics
                .get(&sensor.line)
                .is_some_and(|statistic| statistic.max > 0),
            Line::Sensor(..)
            | Line::Derived
            | Line::MeanClock
            | Line::HighestClock
            | Line::PerformanceClock
            | Line::EfficiencyClock => false,
        };
        let Some(latest) = snapshot.latest.get(&sensor.line) else {
            continue;
        };
        if !wanted
            || Some(&sensor.id.device) == package
            || GRAPHICS_DRIVERS.contains(&sensor.id.driver.as_str())
        {
            continue;
        }
        match groups.iter_mut().find(|(first, _)| {
            first.kind == sensor.kind && first.name == sensor.name && first.line != sensor.line
        }) {
            Some((_, values)) => values.push(*latest),
            None => groups.push((sensor, vec![*latest])),
        }
    }
    groups
        .into_iter()
        .map(|(sensor, values)| {
            let shown = |value: i64| value_of(&sensor.line, value, input.unit);
            let (title, value) = if let [only] = values.as_slice() {
                (
                    words::sensor_row(&sensor.name, &sensor.device, settled),
                    shown(*only),
                )
            } else {
                let low = values.iter().copied().min().unwrap_or_default();
                let high = values.iter().copied().max().unwrap_or_default();
                let value = if low == high {
                    shown(low)
                } else {
                    words::range(&shown(low), &shown(high))
                };
                (
                    words::sensor_row(
                        &sensor.kind,
                        &words::group(&sensor.name, values.len()),
                        settled,
                    ),
                    value,
                )
            };
            CoolingRow {
                title,
                value,
                placeholder: false,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
