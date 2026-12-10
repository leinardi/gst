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

//! The words of the Hardware view (ui.md, "Hardware view") and the text "Copy as Text" copies.

use crate::{
    i18n::{gettext_f, ngettext_f},
    words::format,
};

/// The heading of a group, in the view's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Heading {
    /// "Processor".
    Processor,
    /// "Instruction Sets".
    InstructionSets,
    /// "Memory".
    Memory,
    /// "Modules".
    Modules,
    /// "Machine".
    Machine,
}

/// The title of a group.
pub(crate) fn heading(heading: Heading) -> String {
    match heading {
        Heading::Processor => gettextrs::gettext("Processor"),
        Heading::InstructionSets => gettextrs::gettext("Instruction Sets"),
        Heading::Memory => gettextrs::gettext("Memory"),
        Heading::Modules => gettextrs::gettext("Modules"),
        Heading::Machine => gettextrs::gettext("Machine"),
    }
}

/// The description of "Instruction Sets".
pub(crate) fn instruction_sets_description() -> String {
    gettextrs::gettext("The few that matter to the tests. All of them are in the copied text.")
}

/// The description of "Modules".
pub(crate) fn modules_description() -> String {
    gettextrs::gettext(
        "What each module declares (SPD) is what it offers, not what the machine uses: of the settings in use only the speed is known.",
    )
}

/// A row's label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Label {
    /// "Name".
    Name,
    /// "Vendor and model".
    VendorAndModel,
    /// "Packages, cores and threads".
    PackagesCoresThreads,
    /// "Kinds of cores".
    KindsOfCores,
    /// "Clock range", where no kind can be told.
    ClockRange,
    /// "Preference ranking of the cores".
    Ranking,
    /// "Microcode".
    Microcode,
    /// "Frequency driver and power mode".
    DriverAndMode,
    /// "Configured power limits".
    PowerLimits,
    /// "Test variant on this processor".
    TestVariant,
    /// "Total".
    Total,
    /// "Available".
    Available,
    /// "Swap".
    Swap,
    /// "Reports memory errors to the system".
    ReportsErrors,
    /// "Form factor".
    FormFactor,
    /// "Configured speed".
    ConfiguredSpeed,
    /// "Manufacturer".
    Manufacturer,
    /// "Part number".
    PartNumber,
    /// "Rank".
    Rank,
    /// "Temperature".
    Temperature,
    /// "Serial number".
    SerialNumber,
    /// "Memory chips".
    MemoryChips,
    /// "Made".
    Made,
    /// "Performance profiles (XMP, EXPO)".
    PerformanceProfiles,
    /// "Vendor".
    Vendor,
    /// "Product".
    Product,
    /// "Board".
    Board,
    /// "Firmware".
    Firmware,
    /// "System".
    System,
    /// "Graphics".
    Graphics,
    /// "Drives".
    Drives,
    /// "Versions".
    Versions,
}

/// The text of a row's label.
pub(crate) fn label(label: Label) -> String {
    match label {
        Label::Name => gettextrs::gettext("Name"),
        Label::VendorAndModel => gettextrs::gettext("Vendor and model"),
        Label::PackagesCoresThreads => gettextrs::gettext("Packages, cores and threads"),
        Label::KindsOfCores => gettextrs::gettext("Kinds of cores"),
        Label::ClockRange => gettextrs::gettext("Clock range"),
        Label::Ranking => gettextrs::gettext("Preference ranking of the cores"),
        Label::Microcode => gettextrs::gettext("Microcode"),
        Label::DriverAndMode => gettextrs::gettext("Frequency driver and power mode"),
        Label::PowerLimits => gettextrs::gettext("Configured power limits"),
        Label::TestVariant => gettextrs::gettext("Test variant on this processor"),
        Label::Total => gettextrs::gettext("Total"),
        Label::Available => gettextrs::gettext("Available"),
        Label::Swap => gettextrs::gettext("Swap"),
        Label::ReportsErrors => gettextrs::gettext("Reports memory errors to the system"),
        Label::FormFactor => gettextrs::gettext("Form factor"),
        Label::ConfiguredSpeed => gettextrs::gettext("Configured speed"),
        Label::Manufacturer => gettextrs::gettext("Manufacturer"),
        Label::PartNumber => gettextrs::gettext("Part number"),
        Label::Rank => gettextrs::gettext("Rank"),
        Label::Temperature => gettextrs::gettext("Temperature"),
        Label::SerialNumber => gettextrs::gettext("Serial number"),
        Label::MemoryChips => gettextrs::gettext("Memory chips"),
        Label::Made => gettextrs::gettext("Made"),
        Label::PerformanceProfiles => gettextrs::gettext("Performance profiles (XMP, EXPO)"),
        Label::Vendor => gettextrs::gettext("Vendor"),
        Label::Product => gettextrs::gettext("Product"),
        Label::Board => gettextrs::gettext("Board"),
        Label::Firmware => gettextrs::gettext("Firmware"),
        Label::System => gettextrs::gettext("System"),
        Label::Graphics => gettextrs::gettext("Graphics"),
        Label::Drives => gettextrs::gettext("Drives"),
        Label::Versions => gettextrs::gettext("Versions"),
    }
}

/// Why a value cannot be read, in the placeholder style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Missing {
    /// "Not exposed in this virtual machine".
    VirtualNotExposed,
    /// "Not available in this virtual machine".
    VirtualNotAvailable,
    /// "Not exposed by the system".
    NotExposed,
    /// "Not readable on AMD processors".
    AmdLimits,
    /// "The system does not rank these cores".
    NotRanked,
    /// "Not described by the firmware".
    NotDescribed,
    /// "This module has no sensor".
    NoModuleSensor,
    /// "None on this module".
    NoProfiles,
}

/// The phrase of a value that cannot be read.
pub(crate) fn missing(missing: Missing) -> String {
    match missing {
        Missing::VirtualNotExposed => gettextrs::gettext("Not exposed in this virtual machine"),
        Missing::VirtualNotAvailable => gettextrs::gettext("Not available in this virtual machine"),
        Missing::NotExposed => gettextrs::gettext("Not exposed by the system"),
        Missing::AmdLimits => gettextrs::gettext("Not readable on AMD processors"),
        Missing::NotRanked => gettextrs::gettext("The system does not rank these cores"),
        Missing::NotDescribed => gettextrs::gettext("Not described by the firmware"),
        Missing::NoModuleSensor => gettextrs::gettext("This module has no sensor"),
        Missing::NoProfiles => gettextrs::gettext("None on this module"),
    }
}

/// `AuthenticAMD · Family 25, model 33, stepping 0`.
pub(crate) fn vendor_and_model(
    vendor: &str,
    family: u32,
    model: u32,
    stepping: Option<u32>,
) -> String {
    let model = family_model(family, model, stepping);
    gettext_f(
        // Translators: the processor's vendor, then its family, model and stepping.
        "{vendor} · {model}",
        &[("vendor", vendor), ("model", &model)],
    )
}

/// "Family 25, model 33, stepping 0", or without the stepping where the kernel gives none.
fn family_model(family: u32, model: u32, stepping: Option<u32>) -> String {
    let (family, model) = (family.to_string(), model.to_string());
    match stepping {
        Some(stepping) => gettext_f(
            "Family {family}, model {model}, stepping {stepping}",
            &[
                ("family", &family),
                ("model", &model),
                ("stepping", &stepping.to_string()),
            ],
        ),
        None => gettext_f(
            "Family {family}, model {model}",
            &[("family", &family), ("model", &model)],
        ),
    }
}

/// "1 package, 16 cores, 32 threads".
pub(crate) fn packages_cores_threads(packages: u64, cores: u64, threads: u64) -> String {
    let packages = ngettext_f(
        "{count} package",
        "{count} packages",
        packages,
        &[("count", &packages.to_string())],
    );
    let cores = ngettext_f(
        "{count} core",
        "{count} cores",
        cores,
        &[("count", &cores.to_string())],
    );
    let threads = ngettext_f(
        "{count} thread",
        "{count} threads",
        threads,
        &[("count", &threads.to_string())],
    );
    gettext_f(
        // Translators: "1 package, 16 cores, 32 threads".
        "{packages}, {cores}, {threads}",
        &[
            ("packages", &packages),
            ("cores", &cores),
            ("threads", &threads),
        ],
    )
}

/// "One kind of core".
pub(crate) fn one_kind() -> String {
    gettextrs::gettext("One kind of core")
}

/// "6 performance cores (2 threads each), 8 efficiency cores": `threads` is the threads of each
/// core of a kind where they have more than one.
pub(crate) fn two_kinds(performance: (u64, u64), efficiency: (u64, u64)) -> String {
    let kind = |(cores, threads): (u64, u64), one: &str, many: &str, threaded: &str| {
        if threads > 1 {
            gettext_f(
                threaded,
                &[
                    ("count", &cores.to_string()),
                    ("threads", &threads.to_string()),
                ],
            )
        } else {
            ngettext_f(one, many, cores, &[("count", &cores.to_string())])
        }
    };
    gettext_f(
        // Translators: the kinds of cores, as in "6 performance cores (2 threads each), 8
        // efficiency cores".
        "{performance}, {efficiency}",
        &[
            (
                "performance",
                &kind(
                    performance,
                    "{count} performance core",
                    "{count} performance cores",
                    "{count} performance cores ({threads} threads each)",
                ),
            ),
            (
                "efficiency",
                &kind(
                    efficiency,
                    "{count} efficiency core",
                    "{count} efficiency cores",
                    "{count} efficiency cores ({threads} threads each)",
                ),
            ),
        ],
    )
}

/// The kind of core a clock range is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClockKind {
    /// "all cores".
    All,
    /// "performance cores".
    Performance,
    /// "efficiency cores".
    Efficiency,
}

/// "Clock range, all cores".
pub(crate) fn clock_range_label(kind: ClockKind) -> String {
    match kind {
        ClockKind::All => gettextrs::gettext("Clock range, all cores"),
        ClockKind::Performance => gettextrs::gettext("Clock range, performance cores"),
        ClockKind::Efficiency => gettextrs::gettext("Clock range, efficiency cores"),
    }
}

/// "0.58 to 5.09 GHz", from kHz.
pub(crate) fn clock_range(low_khz: u64, high_khz: u64) -> String {
    gettext_f(
        // Translators: a range of clocks in GHz, as in "0.58 to 5.09 GHz".
        "{low} to {high} GHz",
        &[("low", &ghz(low_khz)), ("high", &ghz(high_khz))],
    )
}

/// A clock in GHz with two decimals, from kHz.
fn ghz(khz: u64) -> String {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a clock in kHz is far below the 2^52 an f64 holds exactly"
    )]
    format::decimal(khz as f64 / 1_000_000.0, 2)
}

/// How the system ranks the cores, for its row: "From 236 (cores 0 and 3) down to 166"; with two
/// kinds, "Performance cores first (70 to 66), efficiency cores 41".
pub(crate) fn ranking(spans: &Ranking) -> String {
    match spans {
        Ranking::Uniform { high, top, low } => gettext_f(
            // Translators: how the system ranks the cores, as in "From 236 (cores 0 and 3) down
            // to 166".
            "From {high} ({cores}) down to {low}",
            &[
                ("high", &high.to_string()),
                (
                    "cores",
                    &ngettext_f(
                        // Translators: cores inside a sentence, as in "(cores 0 and 3)".
                        "core {list}",
                        "cores {list}",
                        top.len() as u64,
                        &[("list", &format::numbers(top))],
                    ),
                ),
                ("low", &low.to_string()),
            ],
        ),
        Ranking::Kinds {
            performance,
            efficiency,
        } => gettext_f(
            // Translators: how a processor with two kinds of cores ranks them, as in "Performance
            // cores first (70 to 66), efficiency cores 41".
            "Performance cores first ({performance}), efficiency cores {efficiency}",
            &[
                ("performance", &span(*performance)),
                ("efficiency", &span(*efficiency)),
            ],
        ),
    }
}

/// How the system ranks the cores.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Ranking {
    /// One kind of core: the highest rank and its cores, and the lowest.
    Uniform {
        /// The highest rank.
        high: u32,
        /// The cores of the highest rank.
        top: Vec<u32>,
        /// The lowest rank.
        low: u32,
    },
    /// Two kinds: the highest and the lowest rank of each.
    Kinds {
        /// The performance cores'.
        performance: (u32, u32),
        /// The efficiency cores'.
        efficiency: (u32, u32),
    },
}

/// "70 to 66", or "41" where both ends are the same.
fn span((high, low): (u32, u32)) -> String {
    if high == low {
        high.to_string()
    } else {
        gettext_f(
            // Translators: a range of ranks, as in "70 to 66".
            "{high} to {low}",
            &[("high", &high.to_string()), ("low", &low.to_string())],
        )
    }
}

/// "amd-pstate-epp", followed by " · Power Saver" while the system saves power (rule 40).
pub(crate) fn driver_and_mode(driver: &str, power_saver: bool) -> String {
    if power_saver {
        gettext_f(
            // Translators: the frequency driver, then the power mode.
            "{driver} · Power Saver",
            &[("driver", driver)],
        )
    } else {
        driver.to_owned()
    }
}

/// The configured power limits of an Intel package: "Long term 45 W", or "15 W long term, 25 W
/// for the first 28 s" where a short-term limit applies for the long term's time window.
pub(crate) fn power_limits(long_term_w: u64, short_term: Option<(u64, u64)>) -> String {
    match short_term {
        None => gettext_f(
            "Long term {watts} W",
            &[("watts", &long_term_w.to_string())],
        ),
        Some((watts, seconds)) => gettext_f(
            // Translators: two power limits, as in "15 W long term, 25 W for the first 28 s".
            "{long} W long term, {short} W for the first {seconds} s",
            &[
                ("long", &long_term_w.to_string()),
                ("short", &watts.to_string()),
                ("seconds", &seconds.to_string()),
            ],
        ),
    }
}

/// The test variant: "AVX2 workers", or "SSE2 workers. The diagnostic test needs AVX2." without
/// AVX2.
pub(crate) fn test_variant(build: &str, diagnostic: bool) -> String {
    if diagnostic {
        gettext_f(
            // Translators: the instruction set the test programs use, as in "AVX2 workers".
            "{build} workers",
            &[("build", build)],
        )
    } else {
        gettext_f(
            // Translators: the instruction set the test programs use, on a processor the
            // diagnostic test cannot run on.
            "{build} workers. The diagnostic test needs AVX2.",
            &[("build", build)],
        )
    }
}

/// "Available" or "Not on this processor", the subtitle of an instruction set.
pub(crate) fn instruction_set(available: bool) -> String {
    if available {
        gettextrs::gettext("Available")
    } else {
        gettextrs::gettext("Not on this processor")
    }
}

/// "All 104 features".
pub(crate) fn all_features(count: u64) -> String {
    ngettext_f(
        "All {count} feature",
        "All {count} features",
        count,
        &[("count", &count.to_string())],
    )
}

/// "Vulnerability Mitigations".
pub(crate) fn mitigations() -> String {
    gettextrs::gettext("Vulnerability Mitigations")
}

/// "Mitigated: 10 · Not affected: 9 · Vulnerable: 0".
pub(crate) fn mitigations_subtitle(mitigated: u64, unaffected: u64, vulnerable: u64) -> String {
    gettext_f(
        "Mitigated: {mitigated} · Not affected: {unaffected} · Vulnerable: {vulnerable}",
        &[
            ("mitigated", &mitigated.to_string()),
            ("unaffected", &unaffected.to_string()),
            ("vulnerable", &vulnerable.to_string()),
        ],
    )
}

/// The name of a vulnerability the kernel lists, from its file name: "Spectre v1"; the file name
/// itself for one this build does not know.
pub(crate) fn vulnerability(name: &str) -> String {
    match name {
        "spectre_v1" => "Spectre v1".to_owned(),
        "spectre_v2" => "Spectre v2".to_owned(),
        "spec_store_bypass" => gettextrs::gettext("Speculative store bypass"),
        "meltdown" => "Meltdown".to_owned(),
        "mds" => "MDS".to_owned(),
        "l1tf" => "L1TF".to_owned(),
        "tsx_async_abort" => gettextrs::gettext("TSX asynchronous abort"),
        "itlb_multihit" => gettextrs::gettext("iTLB multihit"),
        "srbds" => "SRBDS".to_owned(),
        "mmio_stale_data" => gettextrs::gettext("MMIO stale data"),
        "retbleed" => "Retbleed".to_owned(),
        "spec_rstack_overflow" => gettextrs::gettext("Speculative return stack overflow"),
        "gather_data_sampling" => gettextrs::gettext("Gather data sampling"),
        "reg_file_data_sampling" => gettextrs::gettext("Register file data sampling"),
        "indirect_target_selection" => gettextrs::gettext("Indirect target selection"),
        "tsa" => gettextrs::gettext("Transient scheduler attacks"),
        "vmscape" => "VMScape".to_owned(),
        "ghostwrite" => "GhostWrite".to_owned(),
        "old_microcode" => gettextrs::gettext("Old microcode"),
        // The names of attacks are proper names, the same in every language.
        _ => name.to_owned(),
    }
}

/// `Yes, through amd64_edac. Count: 0`.
pub(crate) fn reports_errors(driver: &str, count: u64) -> String {
    gettext_f(
        "Yes, through {driver}. Count: {count}",
        &[("driver", driver), ("count", &count.to_string())],
    )
}

/// "No: this machine does not report memory errors to the system".
pub(crate) fn reports_no_errors() -> String {
    gettextrs::gettext("No: this machine does not report memory errors to the system")
}

/// "None", a swap of no size.
pub(crate) fn no_swap() -> String {
    gettextrs::gettext("None")
}

/// The card "Structure": its heading, caption and accessible label.
pub(crate) fn structure() -> (String, String, String) {
    (
        gettextrs::gettext("Structure"),
        gettextrs::gettext("Packages, groups of cores sharing a cache, cores and their threads"),
        gettextrs::gettext("Structure of the processor"),
    )
}

/// The note under the map: with the ranks where the system ranks the cores.
pub(crate) fn structure_note(ranked: bool) -> String {
    if ranked {
        gettextrs::gettext(
            "★ preference rank, as the system reports it. Cells are logical CPUs; boxes are cores, grouped by shared cache.",
        )
    } else {
        gettextrs::gettext("Cells are logical CPUs; boxes are cores, grouped by shared cache.")
    }
}

/// The card "Slots": its heading and accessible label.
pub(crate) fn slots() -> (String, String) {
    (
        gettextrs::gettext("Slots"),
        gettextrs::gettext("Memory slots"),
    )
}

/// "4 of 4 slots filled, from the firmware’s description of the machine".
pub(crate) fn slots_caption(filled: u64, total: u64) -> String {
    ngettext_f(
        "{filled} of {total} slot filled, from the firmware’s description of the machine",
        "{filled} of {total} slots filled, from the firmware’s description of the machine",
        total,
        &[
            ("filled", &filled.to_string()),
            ("total", &total.to_string()),
        ],
    )
}

/// The note that replaces the slots and the modules.
pub(crate) fn no_slots(virtual_machine: bool) -> String {
    if virtual_machine {
        gettextrs::gettext("The firmware of this virtual machine describes no memory modules.")
    } else {
        gettextrs::gettext("The firmware of this machine describes no memory modules.")
    }
}

/// "16 GiB", a module's size, in whole GiB.
pub(crate) fn module_size(bytes: u64) -> String {
    gettext_f(
        // Translators: a module's size; {value} is the number of gibibytes.
        "{value} GiB",
        &[("value", &(bytes >> 30).to_string())],
    )
}

/// "Empty", a slot without a module.
pub(crate) fn empty_slot() -> String {
    gettextrs::gettext("Empty")
}

/// The tooltip of a slot: `DIMM_A1: 16 GiB DDR4` or `DIMM_A1: empty`.
pub(crate) fn slot_tooltip(name: &str, module: Option<(&str, &str)>) -> String {
    match module {
        Some((size, kind)) => gettext_f(
            "{slot}: {size} {type}",
            &[("slot", name), ("size", size), ("type", kind)],
        ),
        None => gettext_f("{slot}: empty", &[("slot", name)]),
    }
}

/// "Show Serial Numbers".
pub(crate) fn show_serials() -> String {
    gettextrs::gettext("Show Serial Numbers")
}

/// "Hidden", a serial number while the switch is off.
pub(crate) fn hidden_serial() -> String {
    gettextrs::gettext("Hidden")
}

/// The title of a module's row: `DIMM_A1 · 16 GiB DDR4`.
pub(crate) fn module_title(slot: &str, size: &str, kind: &str) -> String {
    gettext_f(
        "{slot} · {size} {type}",
        &[("slot", slot), ("size", size), ("type", kind)],
    )
    .trim_end()
    .to_owned()
}

/// "3600 MT/s".
pub(crate) fn speed(mts: u32) -> String {
    gettext_f("{speed} MT/s", &[("speed", &mts.to_string())])
}

/// "3600 MT/s, the only setting in use that is known".
pub(crate) fn configured_speed(mts: u32) -> String {
    gettext_f(
        "{speed}, the only setting in use that is known",
        &[("speed", &speed(mts))],
    )
}

/// "Dual rank", "Dual rank, registered".
pub(crate) fn rank(ranks: u32, registered: bool) -> String {
    let ranks = match ranks {
        1 => gettextrs::gettext("Single rank"),
        2 => gettextrs::gettext("Dual rank"),
        4 => gettextrs::gettext("Quad rank"),
        other => ngettext_f(
            "{count} rank",
            "{count} ranks",
            u64::from(other),
            &[("count", &other.to_string())],
        ),
    };
    if registered {
        gettext_f("{rank}, registered", &[("rank", &ranks)])
    } else {
        ranks
    }
}

/// "40.8 °C (sensor temp1, no limit)".
pub(crate) fn module_temperature(temperature: &str, sensor: &str) -> String {
    gettext_f(
        "{temperature} (sensor {sensor}, no limit)",
        &[("temperature", temperature), ("sensor", sensor)],
    )
}

/// "Week 32, 2021".
pub(crate) fn made(week: u8, year: u16) -> String {
    gettext_f(
        "Week {week}, {year}",
        &[("week", &week.to_string()), ("year", &year.to_string())],
    )
}

/// "Standard timings, DDR4-2666".
pub(crate) fn standard_timings(grade: &str) -> String {
    gettext_f("Standard timings, {grade}", &[("grade", grade)])
}

/// "DDR4-2666".
pub(crate) fn grade(kind: &str, mts: u32) -> String {
    format!("{kind}-{mts}")
}

/// "19-19-19-43 at 1.20 V".
pub(crate) fn timings(cycles: [u32; 4], millivolts: Option<u32>) -> String {
    let timings = cycles.map(|cycles| cycles.to_string()).join("-");
    match millivolts {
        Some(millivolts) => gettext_f(
            "{timings} at {voltage} V",
            &[
                ("timings", &timings),
                (
                    "voltage",
                    &format::decimal(f64::from(millivolts) / 1000.0, 2),
                ),
            ],
        ),
        None => timings,
    }
}

/// "XMP profile 1", "EXPO profile 2", or the name the vendor gave the profile.
pub(crate) fn profile_name(expo: bool, number: u8, name: Option<&str>) -> String {
    if let Some(name) = name.filter(|name| !name.trim().is_empty()) {
        return name.trim().to_owned();
    }
    let number = number.to_string();
    if expo {
        gettext_f("EXPO profile {number}", &[("number", &number)])
    } else {
        gettext_f("XMP profile {number}", &[("number", &number)])
    }
}

/// "DDR4-3600, 16-18-18-38 at 1.35 V".
pub(crate) fn profile(grade: &str, timings: &str) -> String {
    gettext_f(
        "{grade}, {timings}",
        &[("grade", grade), ("timings", timings)],
    )
}

/// "Declared by the module (SPD)" and its subtitle where the kernel exposes none.
pub(crate) fn spd_not_exposed(modules: u64) -> (String, String) {
    (
        gettextrs::gettext("Declared by the module (SPD)"),
        ngettext_f(
            "Not exposed by the kernel for this module",
            "Not exposed by the kernel for these modules",
            modules,
            &[],
        ),
    )
}

/// "System manufacturer (a placeholder from the firmware)".
pub(crate) fn firmware_placeholder(text: &str) -> String {
    gettext_f(
        "{text} (a placeholder from the firmware)",
        &[("text", text)],
    )
}

/// "American Megatrends Inc. · 4603 · 2021-09-14".
pub(crate) fn firmware(parts: &[&str]) -> String {
    parts.join(" · ")
}

/// "Arch Linux, kernel 6.17.8-arch1-1".
pub(crate) fn system(distribution: &str, kernel: &str) -> String {
    gettext_f(
        "{distribution}, kernel {kernel}",
        &[("distribution", distribution), ("kernel", kernel)],
    )
}

/// A graphics card by its maker and driver: "AMD graphics (amdgpu)", "Graphics (vc4)" when the
/// maker is unknown. The application has no list of the cards' names.
pub(crate) fn graphics(maker: Option<&str>, driver: &str) -> String {
    match maker {
        Some(maker) => gettext_f(
            "{maker} graphics ({driver})",
            &[("maker", maker), ("driver", driver)],
        ),
        None => gettext_f("Graphics ({driver})", &[("driver", driver)]),
    }
}

/// "GST 1.0.0 · Mlucas … · OpenDCDiag … · GST memory engine 1.0.0".
pub(crate) fn versions(gst: &str, engines: &[String]) -> String {
    let mut parts = vec![gettext_f("GST {version}", &[("version", gst)])];
    parts.extend(engines.iter().cloned());
    parts.join(" · ")
}

/// "Copy as Text".
pub(crate) fn copy_as_text() -> String {
    gettextrs::gettext("Copy as Text")
}

/// "Hardware information copied".
pub(crate) fn copied() -> String {
    gettextrs::gettext("Hardware information copied")
}

/// What "Copy as Text" copies, line by line.
pub(crate) struct Text {
    /// The processor's lines.
    pub(crate) processor: Vec<String>,
    /// The memory's lines.
    pub(crate) memory: Vec<String>,
    /// The machine's lines.
    pub(crate) machine: Vec<String>,
}

impl Text {
    /// The text: three sections, a blank line between them, each line indented by two spaces
    /// under its section's title, and no trailing line break.
    pub(crate) fn render(&self) -> String {
        [
            (Heading::Processor, &self.processor),
            (Heading::Memory, &self.memory),
            (Heading::Machine, &self.machine),
        ]
        .iter()
        .map(|(title, lines)| {
            std::iter::once(heading(*title))
                .chain(lines.iter().map(|line| format!("  {line}")))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .collect::<Vec<_>>()
        .join("\n\n")
    }
}

/// `AuthenticAMD, Family 25, model 33, stepping 0`, the text's second line.
pub(crate) fn text_vendor_and_model(
    vendor: &str,
    family: u32,
    model: u32,
    stepping: Option<u32>,
) -> String {
    gettext_f(
        "{vendor}, {model}",
        &[
            ("vendor", vendor),
            ("model", &family_model(family, model, stepping)),
        ],
    )
}

/// "Features: SSE2 yes, AVX2 yes, FMA yes, AVX-512 no".
pub(crate) fn text_features(sets: &[(&str, bool)]) -> String {
    let sets: Vec<String> = sets
        .iter()
        .map(|(name, available)| {
            if *available {
                gettext_f("{set} yes", &[("set", name)])
            } else {
                gettext_f("{set} no", &[("set", name)])
            }
        })
        .collect();
    gettext_f("Features: {sets}", &[("sets", &sets.join(", "))])
}

/// "All 104 instruction-set features: fpu vme de …".
pub(crate) fn text_all_features(flags: &[String]) -> String {
    ngettext_f(
        "All {count} instruction-set feature: {flags}",
        "All {count} instruction-set features: {flags}",
        flags.len() as u64,
        &[
            ("count", &flags.len().to_string()),
            ("flags", &flags.join(" ")),
        ],
    )
}

/// "64.0 GiB total, 34.2 GiB available, swap 16.0 GiB".
pub(crate) fn text_memory(total: &str, available: &str, swap: Option<&str>) -> String {
    let swap = swap.map_or_else(
        || gettextrs::gettext("swap none"),
        |swap| gettext_f("swap {size}", &[("size", swap)]),
    );
    gettext_f(
        "{total} total, {available} available, {swap}",
        &[("total", total), ("available", available), ("swap", &swap)],
    )
}

/// `DIMM_A1: 16 GiB DDR4 DIMM, 3600 MT/s, Crucial Technology BL16G36C16U4B.M16FE1`, with
/// ", serial {serial}" where it is shown.
pub(crate) fn text_module(slot: &str, parts: &[String], serial: Option<&str>) -> String {
    let mut line = format!("{slot}: {}", parts.join(", "));
    if let Some(serial) = serial {
        line.push_str(&gettext_f(", serial {serial}", &[("serial", serial)]));
    }
    line
}

/// `DIMM_A1: empty`.
pub(crate) fn text_empty_slot(slot: &str) -> String {
    gettext_f("{slot}: empty", &[("slot", slot)])
}

/// `Board: ASUSTeK COMPUTER INC. ROG CROSSHAIR VII HERO`, or `Board: not described`.
pub(crate) fn text_board(board: Option<&str>) -> String {
    board.map_or_else(
        || gettextrs::gettext("Board: not described"),
        |board| gettext_f("Board: {board}", &[("board", board)]),
    )
}

/// "Firmware: American Megatrends Inc. · 4603 · 2021-09-14".
pub(crate) fn text_firmware(firmware: &str) -> String {
    gettext_f("Firmware: {firmware}", &[("firmware", firmware)])
}
