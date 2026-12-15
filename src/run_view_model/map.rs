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

//! The CPU map card as plain data (ui.md 1767 to 1883): its heading and caption, the value switch,
//! each cell's state, value and tooltip, each core box's temperature and rank, the legend and the
//! Memory test's note, from the run's state and the reduced samples, without a display.

use std::collections::BTreeMap;

use engine::{
    state::{CpuState, Layout, Phase, RunState},
    test::{CoreRef, Kind},
};
use machine::sensors::{ChannelKind, SensorId};

use crate::{
    cpu_map::{self, CoreKind, RankMark},
    run::{Line, Snapshot},
    words::{
        format::TemperatureUnit,
        run::{
            map::{self as words, CellTip, Value},
            temperature, temperature_short,
        },
    },
};

/// What the map of a run is drawn on, made once a run off the main thread: the machine's
/// structure, each core's temperature sensor, and whether it tells clocks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MapFrame {
    /// The packages, groups, cores and cells.
    pub(crate) layout: cpu_map::Layout,
    /// The sensor of each core's temperature, on a processor with one per core (B, C).
    pub(crate) core_temperatures: BTreeMap<CoreRef, SensorId>,
    /// Whether the machine exposes its CPUs' clocks: "Clock" is offered only then.
    pub(crate) has_clock: bool,
    /// The logical CPUs of the efficiency cores, on a processor with two kinds; else none. The
    /// same set the record keeps the clock of each kind by ([`engine::record::RunInfo::efficiency`]).
    efficiency: std::collections::BTreeSet<u32>,
}

impl MapFrame {
    /// The logical CPUs of the efficiency cores, on a processor with two kinds; else none.
    pub(crate) fn efficiency(&self) -> std::collections::BTreeSet<u32> {
        self.efficiency.clone()
    }

    /// The frame of the machine `snapshot` describes.
    pub(crate) fn new(snapshot: &machine::Snapshot) -> Self {
        let has_clock = snapshot
            .clocks
            .cpus
            .value()
            .is_some_and(|cpus| cpus.iter().any(|clock| clock.current.value().is_some()));
        Self {
            layout: cpu_map::Layout::new(snapshot),
            core_temperatures: core_temperatures(&snapshot.sensors),
            has_clock,
            efficiency: snapshot
                .topology
                .kinds
                .value()
                .map(machine::topology::CoreKinds::efficiency_cpus)
                .unwrap_or_default(),
        }
    }

    /// The values the switch offers: "Clock" only with clock information.
    pub(crate) fn choices(&self) -> Vec<Value> {
        let mut choices = Vec::with_capacity(4);
        if self.has_clock {
            choices.push(Value::Clock);
        }
        choices.extend([Value::Temperature, Value::SelfTests, Value::Load]);
        choices
    }

    /// The value shown when `chosen` is chosen: "Self-Tests" stands where "Clock" was chosen on
    /// a machine without clock information, and the first choice where "Temperature" was chosen,
    /// on another machine, and this processor has no temperature per core.
    pub(crate) fn shown(&self, chosen: Value) -> Value {
        match chosen {
            Value::Temperature if !self.has_core_temperatures() => self.shown(Value::Clock),
            Value::Clock if !self.has_clock => Value::SelfTests,
            Value::Clock | Value::Temperature | Value::SelfTests | Value::Load => chosen,
        }
    }

    /// Whether the processor has a temperature per core: "Temperature" can be chosen.
    pub(crate) fn has_core_temperatures(&self) -> bool {
        !self.core_temperatures.is_empty()
    }

    /// A made-up machine of `packages` packages of `cores` cores each, in complexes of 8 cores,
    /// two threads per core (CPUs n and n + all the cores): the map's size beyond the demo's
    /// machines, for the measurements.
    #[cfg(test)]
    pub(crate) fn synthetic(packages: u32, cores: u32) -> Self {
        use crate::cpu_map::{Cell, CoreBox, Group, GroupName, Package, Thread};
        const COMPLEX: u32 = 8;
        let total = packages * cores;
        let packages = (0..packages)
            .map(|package| Package {
                id: package,
                groups: (0..cores / COMPLEX)
                    .map(|complex| Group {
                        name: GroupName::CoreComplex(package * cores / COMPLEX + complex + 1),
                        caches: None,
                        cores: (0..COMPLEX)
                            .map(|index| {
                                let core = complex * COMPLEX + index;
                                let first = package * cores + core;
                                CoreBox {
                                    core: CoreRef { package, core },
                                    kind: None,
                                    cells: vec![
                                        Cell {
                                            cpu: first,
                                            thread: Some(Thread::First),
                                        },
                                        Cell {
                                            cpu: first + total,
                                            thread: Some(Thread::Second),
                                        },
                                    ],
                                }
                            })
                            .collect(),
                    })
                    .collect(),
            })
            .collect();
        Self {
            layout: cpu_map::Layout {
                packages,
                small: total as usize >= cpu_map::SMALL_FROM_CORES,
            },
            core_temperatures: BTreeMap::new(),
            has_clock: true,
            efficiency: std::collections::BTreeSet::new(),
        }
    }
}

/// The temperature sensor of each core: `coretemp`'s channels labelled "Core {n}", in the
/// package its device names (`coretemp.{p}`).
fn core_temperatures(sensors: &machine::sensors::Sensors) -> BTreeMap<CoreRef, SensorId> {
    let mut cores = BTreeMap::new();
    let Some(devices) = sensors.devices.value() else {
        return cores;
    };
    for device in devices {
        if device.driver.value().map(String::as_str) != Some("coretemp") {
            continue;
        }
        let package = device
            .device
            .value()
            .and_then(|path| path.rsplit_once("coretemp.").map(|(_, id)| id))
            .and_then(|id| id.parse().ok())
            .unwrap_or(0);
        for channel in device.channels.value().into_iter().flatten() {
            let core = channel
                .label
                .value()
                .and_then(|label| label.strip_prefix("Core "))
                .and_then(|number| number.parse().ok());
            if let (ChannelKind::Temperature, Some(core), Some(id)) =
                (channel.kind, core, &channel.id)
            {
                cores.insert(CoreRef { package, core }, id.clone());
            }
        }
    }
    cores
}

/// One cell of the map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CellView {
    /// The CPU's state.
    pub(crate) state: CpuState,
    /// The value after its number: "4.31", "56", "100 %", or nothing.
    pub(crate) value: String,
    /// Its tooltip, also its accessible label.
    pub(crate) tooltip: String,
}

/// What a core box's header adds to its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CoreView {
    /// The temperature in short form, "45°", when "Temperature" is shown.
    pub(crate) temperature: Option<String>,
    /// The rank, "236", in Core by Core with "Preferred cores first", and on the Hardware view's
    /// structure where the system ranks the cores.
    pub(crate) rank: Option<String>,
    /// The rank's mark: the best or the second best core of its cache group.
    pub(crate) mark: Option<RankMark>,
    /// Its tooltip.
    pub(crate) tooltip: String,
}

/// The CPU map card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MapView {
    /// "Logical CPUs", or "Processor" in the Memory test.
    pub(crate) heading: String,
    /// "32 logical CPUs on 16 cores · clock in GHz".
    pub(crate) caption: String,
    /// The value shown, for the switch; none in the Memory test, which hides it.
    pub(crate) switch: Option<Value>,
    /// The cells, by CPU.
    pub(crate) cells: BTreeMap<u32, CellView>,
    /// The core boxes' headers, by core.
    pub(crate) cores: BTreeMap<CoreRef, CoreView>,
    /// The legend's states, in its order; empty: no legend.
    pub(crate) legend: Vec<CpuState>,
    /// The note under the map: the Memory test's, or what the marks of the ranks mean.
    pub(crate) note: Option<String>,
}

/// What the map shows of the run.
pub(crate) struct MapInput<'input> {
    /// The run's state.
    pub(crate) state: &'input RunState,
    /// The latest reduced samples.
    pub(crate) snapshot: &'input Snapshot,
    /// The ranks of the current step's cores, if it shows them.
    pub(crate) ranks: Option<&'input BTreeMap<CoreRef, u32>>,
    /// The value chosen in the switch.
    pub(crate) chosen: Value,
    /// The unit of temperatures.
    pub(crate) unit: TemperatureUnit,
}

/// The CPU map card of the run, drawn on `frame`.
pub(crate) fn map_view(frame: &MapFrame, input: &MapInput<'_>) -> MapView {
    let state = input.state;
    let step = state.step().and_then(|step| state.setup().steps.get(step));
    let memory = step.is_some_and(|step| step.kind == Kind::Memory);
    let threads = match step.and_then(|step| step.layout.as_ref()) {
        Some(Layout::Memory { threads, .. }) => Some(*threads),
        Some(Layout::Selected { .. } | Layout::CoreByCore { .. }) | None => None,
    };
    let done = state.phase() == Phase::Done;
    let value = frame.shown(input.chosen);
    let layout = &frame.layout;
    let cores_count = layout.cores().count() as u64;
    let cpus_count = layout.cells().count() as u64;
    let caption = words::caption(
        cpus_count,
        cores_count,
        layout.packages.len() as u64,
        (!memory).then_some(value),
        done,
    );
    // Each core's temperature, when "Temperature" is shown.
    let readings: BTreeMap<CoreRef, i64> = if value == Value::Temperature {
        frame
            .core_temperatures
            .iter()
            .filter_map(|(core, sensor)| {
                let line = Line::Sensor(ChannelKind::Temperature, sensor.clone());
                input
                    .snapshot
                    .latest
                    .get(&line)
                    .map(|reading| (*core, *reading))
            })
            .collect()
    } else {
        BTreeMap::new()
    };
    let mut cells = BTreeMap::new();
    let mut present = Vec::new();
    for (core_box, cell) in layout.cells() {
        let cpu_state = state.cpu_state(cell.cpu);
        if !present.contains(&cpu_state) {
            present.push(cpu_state);
        }
        // The small form has no core headers: the temperature goes to the cell's tooltip.
        let reading = readings
            .get(&core_box.core)
            .copied()
            .filter(|_| layout.small);
        cells.insert(
            cell.cpu,
            cell_view(
                input,
                frame,
                Shown {
                    value,
                    memory,
                    reading,
                },
                (core_box.core, cell),
            ),
        );
    }
    let cores = core_views(layout, input, &readings);
    // The note explains the marks, so only a map that draws one has it.
    let marked = cores.values().any(|core| core.mark.is_some());
    MapView {
        heading: words::heading(memory),
        caption,
        switch: (!memory).then_some(value),
        cells,
        cores,
        legend: words::LEGEND
            .into_iter()
            .filter(|state| present.contains(state))
            .collect(),
        note: notes(
            threads
                .filter(|_| memory)
                .map(words::memory_note)
                .or_else(|| marked.then(words::rank_note)),
            input.state.pauses().is_some(),
        ),
    }
}

/// The note under the map, with what the pauses are after it when the run has a load pattern.
fn notes(note: Option<String>, paused: bool) -> Option<String> {
    if !paused {
        return note;
    }
    Some(match note {
        Some(note) => format!("{note}\n{}", words::pauses_note()),
        None => words::pauses_note(),
    })
}

/// The core boxes' headers: each core's temperature, when shown, and its rank with its mark, and
/// under a load pattern the core's pauses in its tooltip.
fn core_views(
    layout: &cpu_map::Layout,
    input: &MapInput<'_>,
    readings: &BTreeMap<CoreRef, i64>,
) -> BTreeMap<CoreRef, CoreView> {
    let marks = input
        .ranks
        .map(|ranks| layout.rank_marks(ranks))
        .unwrap_or_default();
    let pauses = input.state.pauses();
    layout
        .cores()
        .map(|core_box| {
            let reading = readings.get(&core_box.core);
            let rank = input
                .ranks
                .and_then(|ranks| ranks.get(&core_box.core).copied());
            let mark = marks.get(&core_box.core).copied();
            let long = reading.map(|millidegrees| temperature(*millidegrees, input.unit));
            let tooltip = words::core_tooltip(
                core_box.core.core,
                core_box.kind.filter(|_| has_kinds(layout)),
                long.as_deref(),
                rank.map(|rank| (rank, mark)),
            );
            let tooltip = match pauses
                .and_then(|(pattern, cores)| Some((pattern, *cores.get(&core_box.core)?)))
            {
                Some((pattern, count)) => words::with_pauses(&tooltip, pattern, count),
                None => tooltip,
            };
            let view = CoreView {
                temperature: reading
                    .map(|millidegrees| temperature_short(*millidegrees, input.unit)),
                rank: rank.map(|rank| rank.to_string()),
                mark,
                tooltip,
            };
            (core_box.core, view)
        })
        .collect()
}

/// Whether the processor has two kinds of cores.
fn has_kinds(layout: &cpu_map::Layout) -> bool {
    layout
        .cores()
        .any(|core| core.kind == Some(CoreKind::Efficiency))
}

/// What the cells show.
#[derive(Clone, Copy)]
struct Shown {
    /// The value shown.
    value: Value,
    /// Whether the step is a Memory test.
    memory: bool,
    /// The core's temperature, for the tooltip of a cell of the small form.
    reading: Option<i64>,
}

/// One cell: its state, its value and its tooltip.
fn cell_view(
    input: &MapInput<'_>,
    frame: &MapFrame,
    Shown {
        value,
        memory,
        reading,
    }: Shown,
    (core, cell): (CoreRef, &cpu_map::Cell),
) -> CellView {
    let state = input.state;
    let cpu = cell.cpu;
    let cpu_state = state.cpu_state(cpu);
    let latest = input.snapshot.cpus.get(&cpu).copied().unwrap_or_default();
    let self_tests = state.self_tests(cpu).filter(|_| !memory);
    let live = state.phase() != Phase::Done;
    let load = load_percent(state, cpu_state, latest.load);
    let shown = match value {
        Value::Clock => latest.clock_khz.map(words::clock_value),
        Value::Temperature => None,
        Value::SelfTests => self_tests.map(|tests| words::self_tests_value(tests.count)),
        Value::Load => load.map(words::load),
    };
    let tip = CellTip {
        cpu,
        core: core.core,
        thread: cell.thread,
        state: cpu_state,
        clock_khz: latest.clock_khz.filter(|_| frame.has_clock),
        temperature: reading.map(|millidegrees| (millidegrees, input.unit)),
        load: load.filter(|_| value == Value::Load),
        self_tests: self_tests.map(|tests| tests.count),
        last: self_tests
            .filter(|_| live && cpu_state == CpuState::Running)
            .map(|tests| state.elapsed().saturating_sub(tests.last)),
    };
    CellView {
        state: cpu_state,
        value: shown.unwrap_or_default(),
        tooltip: words::cell_tooltip(&tip),
    }
}

/// A CPU's load in percent: 100 for a CPU the test loads (running while live, or tested to the
/// end of a finished run), else its utilisation.
fn load_percent(state: &RunState, cpu_state: CpuState, utilisation: Option<f64>) -> Option<u32> {
    let loaded = match (state.phase(), cpu_state) {
        (Phase::Running | Phase::Stopping, CpuState::Running)
        | (Phase::Done, CpuState::Passed | CpuState::Failed | CpuState::NoErrorsBeforeStop) => true,
        (Phase::Preparing | Phase::Running | Phase::Stopping | Phase::Done, _) => false,
    };
    if loaded {
        return Some(100);
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a utilisation from 0 to 1, rounded to a whole percent"
    )]
    utilisation.map(|utilisation| (utilisation.clamp(0.0, 1.0) * 100.0).round() as u32)
}

#[cfg(test)]
mod tests;
