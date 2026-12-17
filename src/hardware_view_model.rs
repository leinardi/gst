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

//! The Hardware view's model (ui.md, "Hardware view"), with no GTK in it: the rows of its groups,
//! the structure of the processor, the slots and the modules, and the text "Copy as Text" copies.
//! Only while the view's switch shows them does it read the serial numbers (`Private::expose`).

use std::collections::BTreeMap;

use engine::{
    inventory::{Engine, Inventory},
    plan::core_ranks,
    state::CpuState,
    test::CoreRef,
};
use machine::{
    Reading, Snapshot,
    features::{CpuInfo, Diagnostic, X86Cpu},
    memory::{Module, Slot, SpdImage},
    sensors::{ChannelKind, Sensors},
    spd::{self, MemoryType, Profile},
    system::{Dmi, GraphicsCard},
};

use crate::{
    cpu_map::CoreKind,
    run_view_model::map::{CellView, CoreView, MapFrame, MapView},
    sensor_names::Named,
    sensor_settings::SensorSettings,
    words::{
        cpu_map as cpu_map_words,
        format::{self, TemperatureUnit},
        hardware::{self as words, ClockKind, Heading, Label, Missing, Ranking},
        kinds,
        run::map as map_words,
        sensors as sensor_words,
    },
};

/// Whether the view shows the modules' serial numbers: off at every start, never saved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Serials {
    /// "Hidden".
    #[default]
    Hidden,
    /// The serial numbers.
    Shown,
}

/// What the view is drawn from.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Input<'input> {
    /// The machine.
    pub(crate) snapshot: &'input Snapshot,
    /// Its processor's map.
    pub(crate) map: &'input MapFrame,
    /// The sensors as last sampled, for the modules' temperatures; the snapshot's without.
    pub(crate) sensors: Option<&'input Sensors>,
    /// The user's names and hidden sensors.
    pub(crate) settings: &'input SensorSettings,
    /// The temperature unit.
    pub(crate) unit: TemperatureUnit,
    /// The system saves power (rule 40).
    pub(crate) power_saver: bool,
    /// Whether the serial numbers are shown.
    pub(crate) serials: Serials,
    /// Cautes's version.
    pub(crate) version: &'input str,
    /// The engines installed.
    pub(crate) installed: Installed,
}

/// Which of the three test engines are installed, for the row "Versions" (ui.md, "Group
/// \"Machine\" and the versions row").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Installed {
    /// A build of Mlucas.
    pub(crate) mlucas: bool,
    /// OpenDCDiag; counted as installed where it is not built (aarch64), so that it is never
    /// marked missing there.
    pub(crate) opendcdiag: bool,
    /// The memory engine.
    pub(crate) memory: bool,
}

impl Installed {
    /// Every engine installed.
    #[cfg(test)]
    pub(crate) const ALL: Self = Self {
        mlucas: true,
        opendcdiag: true,
        memory: true,
    };

    /// The engines of `inventory`.
    pub(crate) fn of(inventory: &Inventory) -> Self {
        Self {
            mlucas: Engine::ALL
                .into_iter()
                .any(|engine| matches!(engine, Engine::Mlucas(_)) && inventory.has(engine)),
            opendcdiag: inventory.has(Engine::OpenDcDiag) || !cfg!(target_arch = "x86_64"),
            memory: inventory.has(Engine::Ramtest),
        }
    }
}

/// A value, or the phrase that says why there is none, in the placeholder style.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Value {
    /// The text.
    pub(crate) text: String,
    /// Drawn in the placeholder style.
    pub(crate) placeholder: bool,
}

impl Value {
    fn of(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            placeholder: false,
        }
    }

    fn missing(missing: Missing) -> Self {
        Self {
            text: words::missing(missing),
            placeholder: true,
        }
    }
}

/// A property row: a label above its value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    /// The label.
    pub(crate) label: String,
    /// The value.
    pub(crate) value: Value,
}

impl Row {
    fn new(label: Label, value: Value) -> Self {
        Self {
            label: words::label(label),
            value,
        }
    }
}

/// One of the four instruction sets that matter to the tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InstructionSet {
    /// "AVX2".
    pub(crate) name: &'static str,
    /// Whether the processor has it.
    pub(crate) available: bool,
}

/// The group "Instruction Sets".
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InstructionSets {
    /// SSE2, AVX2, FMA and AVX-512.
    pub(crate) sets: Vec<InstructionSet>,
    /// "All 104 features".
    pub(crate) all_title: String,
    /// Every flag in the kernel's order, separated by spaces.
    pub(crate) all: String,
    /// "Mitigated: 10 · Not affected: 9 · Vulnerable: 0"; none where the kernel lists none.
    pub(crate) mitigations: Option<(String, Vec<Row>)>,
}

/// A slot's tile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Tile {
    /// "16 GiB", or none for an empty slot.
    pub(crate) size: Option<String>,
    /// "DDR4", blank for an empty slot.
    pub(crate) kind: String,
    /// The short name: `C0 ChA`.
    pub(crate) name: String,
    /// `DIMM_A1: 16 GiB DDR4`.
    pub(crate) tooltip: String,
}

/// What a module declares where the kernel exposes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Declared {
    /// Its rows.
    Rows(Vec<Row>),
    /// "Declared by the module (SPD)" with its subtitle.
    NotExposed(String, String),
}

/// A module's expander row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModuleView {
    /// `DIMM_A1 · 16 GiB DDR4`.
    pub(crate) title: String,
    /// "3600 MT/s · Crucial Technology BL16G36C16U4B.M16FE1".
    pub(crate) subtitle: String,
    /// The rows the firmware gives.
    pub(crate) rows: Vec<Row>,
    /// What the module declares.
    pub(crate) declared: Declared,
}

/// The card "Slots" and the group "Modules", or the note that replaces them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Slots {
    /// The slots the firmware describes.
    Described {
        /// "4 of 4 slots filled, …".
        caption: String,
        /// A tile per slot, in the firmware's order.
        tiles: Vec<Tile>,
        /// A module per filled slot.
        modules: Vec<ModuleView>,
    },
    /// "The firmware of this virtual machine describes no memory modules."
    None(String),
}

/// The whole view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HardwareView {
    /// The group "Processor".
    pub(crate) processor: Vec<Row>,
    /// The card "Structure".
    pub(crate) structure: MapView,
    /// The group "Instruction Sets".
    pub(crate) instruction_sets: InstructionSets,
    /// The group "Memory".
    pub(crate) memory: Vec<Row>,
    /// The slots and the modules.
    pub(crate) slots: Slots,
    /// The group "Machine".
    pub(crate) machine: Vec<Row>,
}

/// The four instruction sets, by name and flag.
const SETS: [(&str, &str); 4] = [
    ("SSE2", "sse2"),
    ("AVX2", "avx2"),
    ("FMA", "fma"),
    ("AVX-512", "avx512f"),
];

/// The view of `input`.
pub(crate) fn hardware_view(input: &Input<'_>) -> HardwareView {
    let snapshot = input.snapshot;
    let cpu = x86(snapshot);
    HardwareView {
        processor: processor(input, cpu),
        structure: structure(input),
        instruction_sets: instruction_sets(snapshot, cpu),
        memory: memory(snapshot),
        slots: slots(input),
        machine: machine(input),
    }
}

/// The x86-64 processor, where it is one.
fn x86(snapshot: &Snapshot) -> Option<&X86Cpu> {
    match snapshot.features.cpu.value() {
        Some(CpuInfo::X86_64(cpu)) => Some(cpu),
        Some(CpuInfo::Aarch64(_)) | None => None,
    }
}

/// Whether the machine is a virtual one: its processor says so.
pub(crate) fn is_virtual(snapshot: &Snapshot) -> bool {
    x86(snapshot).is_some_and(|cpu| cpu.flags.contains("hypervisor"))
}

/// A value the kernel does not expose: in a virtual machine it says so.
fn not_exposed(snapshot: &Snapshot) -> Value {
    Value::missing(if is_virtual(snapshot) {
        Missing::VirtualNotExposed
    } else {
        Missing::NotExposed
    })
}

/// The group "Processor".
fn processor(input: &Input<'_>, cpu: Option<&X86Cpu>) -> Vec<Row> {
    let snapshot = input.snapshot;
    let layout = &input.map.layout;
    let mut rows = Vec::new();
    if let Some(cpu) = cpu {
        rows.push(Row::new(Label::Name, Value::of(cpu.name.clone())));
        rows.push(Row::new(
            Label::VendorAndModel,
            Value::of(words::vendor_and_model(
                &cpu.vendor,
                cpu.family,
                cpu.model,
                cpu.stepping,
            )),
        ));
    }
    rows.push(Row::new(
        Label::PackagesCoresThreads,
        Value::of(words::packages_cores_threads(
            layout.packages.len() as u64,
            layout.cores().count() as u64,
            layout.cells().count() as u64,
        )),
    ));
    rows.push(Row::new(
        Label::KindsOfCores,
        Value::of(kinds_of_cores(input.map)),
    ));
    rows.extend(clock_ranges(input));
    rows.push(Row::new(
        Label::Ranking,
        ranking(snapshot, input.map).map_or_else(
            || Value::missing(Missing::NotRanked),
            |ranking| Value::of(words::ranking(&ranking)),
        ),
    ));
    rows.push(Row::new(
        Label::Microcode,
        cpu.and_then(|cpu| cpu.microcode.clone())
            .map_or_else(|| not_exposed(snapshot), Value::of),
    ));
    let driver = snapshot
        .clocks
        .cpus
        .value()
        .and_then(|cpus| cpus.iter().find_map(|cpu| cpu.driver.value().cloned()));
    rows.push(Row::new(
        Label::DriverAndMode,
        driver.map_or_else(
            || not_exposed(snapshot),
            |driver| Value::of(words::driver_and_mode(&driver, input.power_saver)),
        ),
    ));
    rows.push(Row::new(Label::PowerLimits, power_limits(snapshot, cpu)));
    if let Some(variant) = test_variant(snapshot) {
        rows.push(Row::new(Label::TestVariant, Value::of(variant)));
    }
    rows
}

/// "One kind of core", or the cores of each kind.
fn kinds_of_cores(map: &MapFrame) -> String {
    let count = |kind: CoreKind| {
        let cores: Vec<_> = map
            .layout
            .cores()
            .filter(|core| core.kind == Some(kind))
            .collect();
        let threads = cores.iter().map(|core| core.cells.len()).max().unwrap_or(1);
        (cores.len() as u64, threads as u64)
    };
    let (performance, efficiency) = (count(CoreKind::Performance), count(CoreKind::Efficiency));
    if performance.0 == 0 || efficiency.0 == 0 {
        words::one_kind()
    } else {
        words::two_kinds(performance, efficiency)
    }
}

/// A row "Clock range, {kind}" per kind of core, or one "Clock range" that says why there is none.
fn clock_ranges(input: &Input<'_>) -> Vec<Row> {
    let clocks: BTreeMap<u32, (u64, u64)> =
        input
            .snapshot
            .clocks
            .cpus
            .value()
            .map_or_else(Default::default, |cpus| {
                cpus.iter()
                    .filter_map(|cpu| {
                        Some((cpu.id, (*cpu.min_khz.value()?, *cpu.max_khz.value()?)))
                    })
                    .collect()
            });
    let range = |kind: Option<CoreKind>| {
        let ranges: Vec<(u64, u64)> = input
            .map
            .layout
            .cores()
            .filter(|core| kind.is_none() || core.kind == kind)
            .flat_map(|core| core.cells.iter())
            .filter_map(|cell| clocks.get(&cell.cpu).copied())
            .collect();
        let low = ranges.iter().map(|(low, _)| *low).min()?;
        let high = ranges.iter().map(|(_, high)| *high).max()?;
        Some(words::clock_range(low, high))
    };
    let two_kinds = !input.map.efficiency().is_empty();
    let kinds: &[(Option<CoreKind>, ClockKind)] = if two_kinds {
        &[
            (Some(CoreKind::Performance), ClockKind::Performance),
            (Some(CoreKind::Efficiency), ClockKind::Efficiency),
        ]
    } else {
        &[(None, ClockKind::All)]
    };
    let rows: Vec<Row> = kinds
        .iter()
        .filter_map(|(kind, label)| {
            Some(Row {
                label: words::clock_range_label(*label),
                value: Value::of(range(*kind)?),
            })
        })
        .collect();
    if rows.is_empty() {
        vec![Row::new(Label::ClockRange, not_exposed(input.snapshot))]
    } else {
        rows
    }
}

/// How the system ranks the cores; none where it does not.
fn ranking(snapshot: &Snapshot, map: &MapFrame) -> Option<Ranking> {
    let ranks = core_ranks(&snapshot.topology).filter(|ranks| !ranks.is_empty())?;
    let kind_of = |core: &CoreRef| map.layout.cores().find(|row| row.core == *core)?.kind;
    let span = |kind: CoreKind| -> Option<(u32, u32)> {
        let of: Vec<u32> = ranks
            .iter()
            .filter(|(core, _)| kind_of(core) == Some(kind))
            .map(|(_, rank)| *rank)
            .collect();
        Some((*of.iter().max()?, *of.iter().min()?))
    };
    if let (Some(performance), Some(efficiency)) =
        (span(CoreKind::Performance), span(CoreKind::Efficiency))
    {
        return Some(Ranking::Kinds {
            performance,
            efficiency,
        });
    }
    let high = *ranks.values().max()?;
    let low = *ranks.values().min()?;
    Some(Ranking::Uniform {
        high,
        top: ranks
            .iter()
            .filter(|(_, rank)| **rank == high)
            .map(|(core, _)| core.core)
            .collect(),
        low,
    })
}

/// The configured power limits of the processor's package: RAPL's long and short term.
fn power_limits(snapshot: &Snapshot, cpu: Option<&X86Cpu>) -> Value {
    let package = snapshot.power.zones.value().and_then(|zones| {
        zones.iter().find(|zone| {
            zone.name
                .value()
                .is_some_and(|name| name.starts_with("package"))
        })
    });
    let constraint = |name: &str| {
        package
            .and_then(|zone| zone.constraints.value())
            .and_then(|constraints| {
                constraints
                    .iter()
                    .find(|constraint| constraint.name.value().is_some_and(|it| it == name))
            })
    };
    let watts = |microwatts: u64| microwatts.div_ceil(1_000_000);
    let long = constraint("long_term");
    let Some(long_term) = long.and_then(|long| long.limit_uw.value().copied()) else {
        return if is_virtual(snapshot) {
            Value::missing(Missing::VirtualNotAvailable)
        } else if cpu.is_some_and(|cpu| cpu.vendor == "AuthenticAMD") {
            Value::missing(Missing::AmdLimits)
        } else {
            Value::missing(Missing::NotExposed)
        };
    };
    let short = constraint("short_term")
        .and_then(|short| short.limit_uw.value().copied())
        .filter(|short| *short != long_term)
        .zip(long.and_then(|long| long.window_us.value().copied()))
        .map(|(short, window)| (watts(short), window.div_ceil(1_000_000)));
    Value::of(words::power_limits(watts(long_term), short))
}

/// "AVX2 workers", the workers the tests run here; none for a processor they cannot run on.
fn test_variant(snapshot: &Snapshot) -> Option<String> {
    let build = snapshot.features.mlucas?;
    let diagnostic = matches!(snapshot.features.diagnostic, Diagnostic::Available);
    Some(words::test_variant(kinds::build(build), diagnostic))
}

/// The card "Structure": the map with its ranks, without values and without states.
fn structure(input: &Input<'_>) -> MapView {
    let layout = &input.map.layout;
    let two_kinds = !input.map.efficiency().is_empty();
    let ranks = core_ranks(&input.snapshot.topology).filter(|ranks| !ranks.is_empty());
    let marks = ranks
        .as_ref()
        .map_or_else(Default::default, |ranks| layout.rank_marks(ranks));
    let cells = layout
        .cells()
        .map(|(core, cell)| {
            (
                cell.cpu,
                CellView {
                    state: CpuState::Idle,
                    value: String::new(),
                    tooltip: sensor_words::cell_tooltip(
                        cell.cpu,
                        core.core.core,
                        cell.thread,
                        None,
                    ),
                },
            )
        })
        .collect();
    let cores = layout
        .cores()
        .map(|core| {
            let rank = ranks
                .as_ref()
                .and_then(|ranks| ranks.get(&core.core).copied());
            let mark = marks.get(&core.core).copied();
            (
                core.core,
                CoreView {
                    temperature: None,
                    rank: rank.map(|rank| rank.to_string()),
                    mark,
                    tooltip: map_words::core_tooltip(
                        core.core.core,
                        core.kind.filter(|_| two_kinds),
                        None,
                        rank.map(|rank| (rank, mark)),
                    ),
                },
            )
        })
        .collect();
    let (heading, caption, _) = words::structure();
    MapView {
        heading,
        caption,
        switch: None,
        cells,
        cores,
        legend: Vec::new(),
        note: Some(words::structure_note(!marks.is_empty())),
    }
}

/// The group "Instruction Sets".
fn instruction_sets(snapshot: &Snapshot, cpu: Option<&X86Cpu>) -> InstructionSets {
    let has = |flag: &str| cpu.is_some_and(|cpu| cpu.flags.contains(flag));
    let flags = cpu.map_or_else(Default::default, |cpu| cpu.flags_in_order.clone());
    InstructionSets {
        sets: SETS
            .iter()
            .map(|(name, flag)| InstructionSet {
                name,
                available: has(flag),
            })
            .collect(),
        all_title: words::all_features(flags.len() as u64),
        all: flags.join(" "),
        mitigations: mitigations(snapshot),
    }
}

/// The subtitle and the rows of "Vulnerability Mitigations"; none where the kernel lists none.
fn mitigations(snapshot: &Snapshot) -> Option<(String, Vec<Row>)> {
    let listed = snapshot
        .features
        .vulnerabilities
        .value()
        .filter(|listed| !listed.is_empty())?;
    let (mut mitigated, mut unaffected, mut vulnerable) = (0, 0, 0);
    let rows = listed
        .iter()
        .map(|(name, text)| {
            let text = text.value().cloned().unwrap_or_default();
            if text.starts_with("Mitigation") {
                mitigated += 1;
            } else if text.starts_with("Not affected") {
                unaffected += 1;
            } else if text.starts_with("Vulnerable") {
                vulnerable += 1;
            }
            Row {
                label: words::vulnerability(name),
                value: Value::of(text),
            }
        })
        .collect();
    Some((
        words::mitigations_subtitle(mitigated, unaffected, vulnerable),
        rows,
    ))
}

/// The group "Memory".
fn memory(snapshot: &Snapshot) -> Vec<Row> {
    let info = snapshot.memory.info.value();
    let size = |bytes: Option<u64>| {
        bytes.map_or_else(
            || not_exposed(snapshot),
            |bytes| Value::of(format::size(bytes)),
        )
    };
    let swap = info.and_then(|info| info.swap_total_bytes);
    vec![
        Row::new(Label::Total, size(info.map(|info| info.total_bytes))),
        Row::new(
            Label::Available,
            size(info.and_then(|info| info.available_bytes)),
        ),
        Row::new(
            Label::Swap,
            match swap {
                Some(0) => Value::of(words::no_swap()),
                other => size(other),
            },
        ),
        Row::new(Label::ReportsErrors, reports_errors(snapshot)),
    ]
}

/// `Yes, through amd64_edac. Count: 0`, or why not.
fn reports_errors(snapshot: &Snapshot) -> Value {
    let controllers = snapshot
        .counters
        .edac
        .value()
        .filter(|controllers| !controllers.is_empty());
    match controllers {
        Some(controllers) => {
            let driver = controllers
                .iter()
                .find_map(|controller| controller.driver.value().cloned())
                .unwrap_or_default();
            let count = controllers
                .iter()
                .map(|controller| {
                    controller.corrected.value().copied().unwrap_or(0)
                        + controller.uncorrected.value().copied().unwrap_or(0)
                })
                .sum();
            Value::of(words::reports_errors(&driver, count))
        }
        None if is_virtual(snapshot) => Value::missing(Missing::VirtualNotAvailable),
        None => Value::of(words::reports_no_errors()),
    }
}

/// The slots the firmware describes, with their modules.
fn described_slots(snapshot: &Snapshot) -> &[Slot] {
    snapshot.memory.slots.value().map_or(&[], Vec::as_slice)
}

/// The slot's full name.
fn slot_name(slot: &Slot) -> String {
    slot.locator
        .clone()
        .unwrap_or_else(|| format!("Slot {}", slot.index))
}

/// The short name of a slot for its tile: `Controller0-ChannelA-DIMM0` is `C0 ChA`,
/// `ChannelA-DIMM0` is `ChannelA`; `DIMM_A1` and `P1-DIMMA1` stay.
pub(crate) fn short_slot_name(name: &str) -> String {
    let name = name.strip_suffix("-DIMM0").unwrap_or(name);
    if let Some(rest) = name.strip_prefix("Controller")
        && let Some((controller, channel)) = rest.split_once("-Channel")
    {
        return format!("C{controller} Ch{channel}");
    }
    name.to_owned()
}

/// "DDR4", the module's type.
fn module_type(module: &Module) -> String {
    module.memory_type.clone().unwrap_or_default()
}

/// The size of a module: "16 GiB".
fn module_size(module: &Module) -> String {
    module
        .size_bytes
        .map_or_else(Default::default, words::module_size)
}

/// The form factor: "SO-DIMM" for the firmware's "SODIMM", "RDIMM" for a registered DIMM.
fn form_factor(module: &Module) -> Option<String> {
    let form = module.form_factor.as_deref()?;
    Some(match form {
        "SODIMM" => "SO-DIMM".to_owned(),
        "DIMM" if registered(module) => "RDIMM".to_owned(),
        other => other.to_owned(),
    })
}

/// Whether the firmware calls the module registered.
fn registered(module: &Module) -> bool {
    module
        .type_detail
        .as_deref()
        .is_some_and(|detail| detail.contains("Registered"))
}

/// "Crucial Technology BL16G36C16U4B.M16FE1".
fn maker_and_part(module: &Module) -> String {
    [
        module.manufacturer_name.as_deref(),
        module.part_number.as_deref(),
    ]
    .into_iter()
    .flatten()
    .map(str::trim)
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" ")
}

/// The card "Slots" and the group "Modules", or the note that replaces them.
fn slots(input: &Input<'_>) -> Slots {
    let snapshot = input.snapshot;
    let described = described_slots(snapshot);
    if described.is_empty() {
        return Slots::None(words::no_slots(is_virtual(snapshot)));
    }
    let tiles = described
        .iter()
        .map(|slot| {
            let name = slot_name(slot);
            match &slot.module {
                Some(module) => {
                    let (size, kind) = (module_size(module), module_type(module));
                    Tile {
                        tooltip: words::slot_tooltip(&name, Some((&size, &kind))),
                        size: Some(size),
                        kind,
                        name: short_slot_name(&name),
                    }
                }
                None => Tile {
                    tooltip: words::slot_tooltip(&name, None),
                    size: None,
                    kind: String::new(),
                    name: short_slot_name(&name),
                },
            }
        })
        .collect();
    let filled: Vec<(&Slot, &Module)> = described
        .iter()
        .filter_map(|slot| Some((slot, slot.module.as_ref()?)))
        .collect();
    let without_spd = filled
        .iter()
        .filter(|(slot, _)| image(snapshot, slot).is_none())
        .count() as u64;
    let modules = filled
        .iter()
        .map(|(slot, module)| module_view(input, slot, module, without_spd))
        .collect();
    Slots::Described {
        caption: words::slots_caption(filled.len() as u64, described.len() as u64),
        tiles,
        modules,
    }
}

/// The decoded SPD image of `slot`, where the kernel exposes one.
fn image<'snapshot>(
    snapshot: &'snapshot Snapshot,
    slot: &Slot,
) -> Option<(&'snapshot SpdImage, &'snapshot spd::Spd)> {
    let images = snapshot.memory.images.value()?;
    let image = images
        .iter()
        .find(|image| image.slot.value() == Some(&slot.index))?;
    Some((image, image.decoded.value()?))
}

/// A module's expander row.
fn module_view(input: &Input<'_>, slot: &Slot, module: &Module, without_spd: u64) -> ModuleView {
    let snapshot = input.snapshot;
    let name = slot_name(slot);
    let kind = module_type(module);
    let maker = maker_and_part(module);
    let speed = module.configured_speed_mts.map(words::speed);
    let subtitle = [
        speed.clone(),
        Some(maker.clone()).filter(|maker| !maker.is_empty()),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    let mut rows = Vec::new();
    if let Some(form) = form_factor(module) {
        rows.push(Row::new(Label::FormFactor, Value::of(form)));
    }
    if let Some(mts) = module.configured_speed_mts {
        rows.push(Row::new(
            Label::ConfiguredSpeed,
            Value::of(words::configured_speed(mts)),
        ));
    }
    if let Some(maker) = module.manufacturer_name.as_deref().map(str::trim) {
        rows.push(Row::new(Label::Manufacturer, Value::of(maker)));
    }
    if let Some(part) = module.part_number.as_deref().map(str::trim) {
        rows.push(Row::new(Label::PartNumber, Value::of(part)));
    }
    if let Some(ranks) = module.rank {
        rows.push(Row::new(
            Label::Rank,
            Value::of(words::rank(ranks, registered(module))),
        ));
    }
    if let Some(temperature) = temperature(input, slot) {
        rows.push(Row::new(Label::Temperature, temperature));
    }
    rows.push(Row::new(
        Label::SerialNumber,
        match input.serials {
            Serials::Hidden => Value::of(words::hidden_serial()),
            Serials::Shown => module
                .serial
                .expose()
                .clone()
                .map_or_else(|| Value::missing(Missing::NotDescribed), Value::of),
        },
    ));
    let declared = if let Some((_, decoded)) = image(snapshot, slot) {
        Declared::Rows(declared(decoded))
    } else {
        let (title, subtitle) = words::spd_not_exposed(without_spd);
        Declared::NotExposed(title, subtitle)
    };
    ModuleView {
        title: words::module_title(&name, &module_size(module), &kind),
        subtitle,
        rows,
        declared,
    }
}

/// The temperature of the module in `slot`: from its sensor, named as the user named it; none
/// while that sensor is hidden.
fn temperature(input: &Input<'_>, slot: &Slot) -> Option<Value> {
    let sensors = input.sensors.unwrap_or(&input.snapshot.sensors);
    let Some(spd_device) = slot.spd.value() else {
        return Some(Value::missing(Missing::NoModuleSensor));
    };
    let devices = sensors.devices.value()?;
    let channel = devices
        .iter()
        .filter(|device| {
            device
                .device
                .value()
                .is_some_and(|device| is_module_sensor(device, spd_device))
        })
        .filter_map(|device| device.channels.value())
        .flatten()
        .find(|channel| channel.kind == ChannelKind::Temperature);
    let Some(channel) = channel else {
        return Some(Value::missing(Missing::NoModuleSensor));
    };
    let id = channel.id.as_ref()?;
    if input.settings.is_hidden(id) {
        return None;
    }
    let name = Named::of(sensors, id).named(input.settings).name;
    let value = channel.value.value().map_or_else(
        || format::MISSING.to_owned(),
        |value| {
            crate::words::run::cards::sensor_value(ChannelKind::Temperature, *value, input.unit)
        },
    );
    Some(Value::of(words::module_temperature(&value, &name)))
}

/// Whether the hwmon device `device` is the thermal sensor of the module whose SPD image is
/// `spd_device`: the same I2C device (`spd5118`), or on the same bus at the sensor's address
/// (`jc42`, at 0x18 to 0x1f where the image is at 0x50 to 0x57).
fn is_module_sensor(device: &str, spd_device: &str) -> bool {
    if device == spd_device {
        return true;
    }
    let split = |path: &str| -> Option<(String, u16)> {
        let (parent, name) = path.rsplit_once('/')?;
        let (bus, address) = name.split_once('-')?;
        Some((
            format!("{parent}/{bus}"),
            u16::from_str_radix(address, 16).ok()?,
        ))
    };
    match (split(device), split(spd_device)) {
        (Some((bus, sensor)), Some((spd_bus, image))) => {
            bus == spd_bus && (0x50..=0x57).contains(&image) && sensor == image - 0x50 + 0x18
        }
        _ => false,
    }
}

/// How many standard profiles a module's rows show.
const STANDARD_PROFILES: usize = 3;

/// What a module declares: its chips' maker, when it was made, its standard and performance
/// profiles.
fn declared(spd: &spd::Spd) -> Vec<Row> {
    let mut rows = Vec::new();
    if let Some(chips) = spd
        .dram_manufacturer
        .and_then(spd::Manufacturer::chip_maker)
    {
        rows.push(Row::new(Label::MemoryChips, Value::of(chips)));
    }
    if let Some(made) = spd.made {
        rows.push(Row::new(
            Label::Made,
            Value::of(words::made(made.week, made.year)),
        ));
    }
    let kind = match spd.memory_type {
        MemoryType::Ddr4 => "DDR4",
        MemoryType::Ddr5 => "DDR5",
    };
    for profile in spd.standard_profiles(STANDARD_PROFILES) {
        let grade = words::grade(kind, profile.data_rate_mts);
        rows.push(Row {
            label: words::standard_timings(&grade),
            value: Value::of(timings(&profile)),
        });
    }
    let named: Vec<(bool, &spd::NamedProfile)> = [
        spd.xmp
            .as_ref()
            .and_then(valid)
            .map(|xmp| (false, &xmp.profiles)),
        spd.expo
            .as_ref()
            .and_then(valid)
            .map(|expo| (true, &expo.profiles)),
    ]
    .into_iter()
    .flatten()
    .flat_map(|(expo, profiles)| profiles.iter().map(move |profile| (expo, profile)))
    .collect();
    if named.is_empty() {
        rows.push(Row::new(
            Label::PerformanceProfiles,
            Value::missing(Missing::NoProfiles),
        ));
    }
    for (expo, named) in named {
        let spd::Checked::Valid(profile) = &named.profile else {
            continue;
        };
        rows.push(Row {
            label: words::profile_name(expo, named.number, named.profile_name.as_deref()),
            value: Value::of(words::profile(
                &words::grade(kind, profile.data_rate_mts),
                &timings(profile),
            )),
        });
    }
    rows
}

/// The value of a block whose CRC matched.
fn valid<T>(checked: &spd::Checked<T>) -> Option<&T> {
    match checked {
        spd::Checked::Valid(value) => Some(value),
        spd::Checked::BadCrc => None,
    }
}

/// "19-19-19-43 at 1.20 V".
fn timings(profile: &Profile) -> String {
    let cycles = &profile.cycles;
    words::timings(
        [cycles.cl, cycles.trcd, cycles.trp, cycles.tras],
        profile.voltages.vdd_mv,
    )
}

/// The firmware's text, where it is a real one: `None` when it is unknown, with whether it is a
/// placeholder from the firmware ("System manufacturer").
fn firmware_text(reading: &Reading<String>) -> Option<(String, bool)> {
    const PLACEHOLDERS: [&str; 6] = [
        "System manufacturer",
        "System Product Name",
        "To be filled by O.E.M.",
        "Default string",
        "O.E.M.",
        "Not Specified",
    ];
    let text = reading.value()?.trim();
    if text.is_empty() {
        return None;
    }
    Some((text.to_owned(), PLACEHOLDERS.contains(&text)))
}

/// A firmware text as a value: followed by "(a placeholder from the firmware)" where it is one.
fn firmware_value(reading: &Reading<String>) -> Value {
    firmware_text(reading).map_or_else(
        || Value::missing(Missing::NotDescribed),
        |(text, placeholder)| {
            Value::of(if placeholder {
                words::firmware_placeholder(&text)
            } else {
                text
            })
        },
    )
}

/// `ASUSTeK COMPUTER INC. ROG CROSSHAIR VII HERO`; none when the firmware does not say.
fn board(dmi: &Dmi) -> Option<String> {
    let parts: Vec<String> = [&dmi.board_vendor, &dmi.board_name]
        .into_iter()
        .filter_map(firmware_text)
        .filter(|(_, placeholder)| !placeholder)
        .map(|(text, _)| text)
        .collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// "American Megatrends Inc. · 4603 · 2021-09-14"; none when the firmware says nothing.
fn firmware(dmi: &Dmi) -> Option<String> {
    let date = dmi.bios_date.value().map(|date| iso_date(date));
    let parts: Vec<String> = [
        dmi.bios_vendor.value().cloned(),
        dmi.bios_version.value().cloned(),
        date,
    ]
    .into_iter()
    .flatten()
    .map(|part| part.trim().to_owned())
    .filter(|part| !part.is_empty())
    .collect();
    (!parts.is_empty())
        .then(|| words::firmware(&parts.iter().map(String::as_str).collect::<Vec<_>>()))
}

/// The firmware's date "09/14/2021" as "2021-09-14"; another form as it is.
fn iso_date(date: &str) -> String {
    let parts: Vec<&str> = date.trim().split('/').collect();
    match parts.as_slice() {
        [month, day, year] if year.len() == 4 => format!("{year}-{month}-{day}"),
        _ => date.trim().to_owned(),
    }
}

/// "Arch Linux, kernel 6.17.8-arch1-1"; none without either.
fn system(snapshot: &Snapshot) -> Option<String> {
    let os = snapshot.system.os.value()?;
    let distribution = os.pretty_name.clone().or_else(|| os.name.clone())?;
    let kernel = kernel_release(snapshot.system.kernel.value()?)?;
    Some(words::system(&distribution, kernel))
}

/// The kernel's release, "6.17.8-arch1-1", from `/proc/version`'s "Linux version 6.17.8-arch1-1
/// (…) …".
fn kernel_release(version: &str) -> Option<&str> {
    version
        .trim()
        .strip_prefix("Linux version ")
        .unwrap_or(version)
        .split_whitespace()
        .next()
}

/// A graphics card by the maker of its PCI vendor id and its driver; none without a driver.
fn graphics_card(card: &GraphicsCard) -> Option<String> {
    let driver = card.driver.value()?;
    let maker = card.vendor_id.value().and_then(|vendor| match vendor {
        0x1002 | 0x1022 => Some("AMD"),
        0x8086 => Some("Intel"),
        0x10de => Some("NVIDIA"),
        _ => None,
    });
    Some(words::graphics(maker, driver))
}

/// The group "Machine".
fn machine(input: &Input<'_>) -> Vec<Row> {
    let snapshot = input.snapshot;
    let dmi = &snapshot.system.dmi;
    let mut rows = vec![
        Row::new(Label::Vendor, firmware_value(&dmi.sys_vendor)),
        Row::new(Label::Product, firmware_value(&dmi.product_name)),
        Row::new(
            Label::Board,
            board(dmi).map_or_else(|| Value::missing(Missing::NotDescribed), Value::of),
        ),
        Row::new(
            Label::Firmware,
            firmware(dmi).map_or_else(|| Value::missing(Missing::NotDescribed), Value::of),
        ),
        Row::new(
            Label::System,
            system(snapshot).map_or_else(|| not_exposed(snapshot), Value::of),
        ),
    ];
    let graphics: Vec<String> = snapshot
        .system
        .graphics
        .value()
        .map_or_else(Default::default, |cards| {
            cards.iter().filter_map(graphics_card).collect()
        });
    if !graphics.is_empty() {
        rows.push(Row::new(Label::Graphics, Value::of(graphics.join(", "))));
    }
    let drives: Vec<String> =
        snapshot
            .system
            .drives
            .value()
            .map_or_else(Default::default, |drives| {
                drives
                    .iter()
                    .filter_map(|drive| drive.model.value().cloned())
                    .collect()
            });
    if !drives.is_empty() {
        rows.push(Row::new(Label::Drives, Value::of(drives.join(", "))));
    }
    let versions = kinds::built_versions(input.version);
    let memory = kinds::memory_engine();
    rows.push(Row::new(
        Label::Versions,
        Value::of(words::versions(
            input.version,
            &[
                (
                    input.installed.mlucas,
                    kinds::mlucas_name(&versions),
                    "Mlucas",
                ),
                (
                    input.installed.opendcdiag,
                    kinds::opendcdiag_name(&versions),
                    "OpenDCDiag",
                ),
                (
                    input.installed.memory,
                    kinds::memory_name(&versions),
                    memory.as_str(),
                ),
            ]
            .map(|(installed, name, engine)| {
                if installed {
                    name
                } else {
                    words::not_installed(engine)
                }
            }),
        )),
    ));
    rows
}

/// The text "Copy as Text" copies (ui.md, "Copy as Text"): every group of `view` in its order,
/// each row as its label and its value, so the serial numbers only while the view shows them, and
/// never the host name. `map` is the machine's, for the groups of cores.
pub(crate) fn text(view: &HardwareView, map: &MapFrame) -> String {
    let rows = |rows: &[Row], indent: &str| -> Vec<String> {
        rows.iter()
            .map(|row| format!("{indent}{}", words::text_row(&row.label, &row.value.text)))
            .collect()
    };
    let mut sections = vec![
        (
            words::heading(Heading::Processor),
            rows(&view.processor, ""),
        ),
        (words::structure().0, structure_text(map)),
    ];
    let sets = &view.instruction_sets;
    let mut lines: Vec<String> = sets
        .sets
        .iter()
        .map(|set| words::text_row(set.name, &words::instruction_set(set.available)))
        .collect();
    lines.push(words::text_row(&sets.all_title, &sets.all));
    if let Some((subtitle, mitigations)) = &sets.mitigations {
        lines.push(words::text_row(&words::mitigations(), subtitle));
        lines.extend(rows(mitigations, "  "));
    }
    sections.push((words::heading(Heading::InstructionSets), lines));
    sections.push((words::heading(Heading::Memory), rows(&view.memory, "")));
    match &view.slots {
        Slots::Described {
            caption,
            tiles,
            modules,
        } => {
            let mut lines = vec![caption.clone()];
            lines.extend(tiles.iter().map(|tile| tile.tooltip.clone()));
            sections.push((words::slots().0, lines));
            let mut lines = Vec::new();
            for module in modules {
                lines.push(words::text_row(&module.title, &module.subtitle));
                lines.extend(rows(&module.rows, "  "));
                match &module.declared {
                    Declared::Rows(declared) => lines.extend(rows(declared, "  ")),
                    Declared::NotExposed(title, subtitle) => {
                        lines.push(format!("  {}", words::text_row(title, subtitle)));
                    }
                }
            }
            if !lines.is_empty() {
                sections.push((words::heading(Heading::Modules), lines));
            }
        }
        Slots::None(note) => sections.push((words::slots().0, vec![note.clone()])),
    }
    sections.push((words::heading(Heading::Machine), rows(&view.machine, "")));
    words::Text { sections }.render()
}

/// The card "Structure" in the copied text: a line per group of cores, under its package's title
/// where the machine has more than one.
fn structure_text(map: &MapFrame) -> Vec<String> {
    let packages = &map.layout.packages;
    let several = packages.len() > 1;
    let mut lines = Vec::new();
    for package in packages {
        if several {
            lines.push(cpu_map_words::package_title(package));
        }
        let indent = if several { "  " } else { "" };
        for group in &package.groups {
            lines.push(format!(
                "{indent}{}",
                words::text_group(
                    &cpu_map_words::group_title(group),
                    &cpu_map_words::group_caption(group),
                    group.cores.len() as u64,
                )
            ));
        }
    }
    lines
}

#[cfg(test)]
mod tests;
