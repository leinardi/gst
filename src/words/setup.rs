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

//! The words of a test's setup page (ui.md 1132 to 1350) that depend on the test or the machine:
//! the choices of its combo rows, the estimate, the subtitles that name what the processor has,
//! how the system ranks the cores, the memory's sizes, the pattern tests and the temperature
//! stop. The fixed titles and subtitles stay in the page's template.

use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

use engine::test::{ComputationSize, CoreOrder, CoreRef, InstructionSet, LoadPattern, Pattern};

use crate::{
    i18n::{gettext_f, ngettext_f},
    words::{
        format::{TemperatureUnit, cores, estimate, list, numbers, size, temperature},
        kinds,
    },
};

/// A choice of the row "Run".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RunChoice {
    /// "For 15 minutes".
    QuarterHour,
    /// "For 1 hour".
    Hour,
    /// "For 8 hours".
    EightHours,
    /// "For a custom time".
    Custom,
    /// "For a number of rounds".
    Rounds,
    /// "Until stopped".
    UntilStopped,
}

/// The words of a choice of the row "Run".
pub(crate) fn run_choice(choice: RunChoice) -> String {
    match choice {
        RunChoice::QuarterHour => gettextrs::gettext("For 15 minutes"),
        RunChoice::Hour => gettextrs::gettext("For 1 hour"),
        RunChoice::EightHours => gettextrs::gettext("For 8 hours"),
        RunChoice::Custom => gettextrs::gettext("For a custom time"),
        RunChoice::Rounds => gettextrs::gettext("For a number of rounds"),
        RunChoice::UntilStopped => gettextrs::gettext("Until stopped"),
    }
}

/// The subtitle of the row "Run": the estimate, or what a run until stopped does; a step that is
/// not the last adds that only the last step can run until stopped.
pub(crate) fn run_subtitle(
    choice: RunChoice,
    expected: Option<Duration>,
    not_last: bool,
) -> String {
    let text = match (choice, expected) {
        (RunChoice::UntilStopped, _) => {
            gettextrs::gettext("Stop it when you want; the result says how long it ran.")
        }
        (_, Some(expected)) => gettext_f(
            // Translators: {duration} is an estimate, as in "Takes about 48 min.".
            "Takes about {duration}.",
            &[("duration", &estimate(expected))],
        ),
        (_, None) => String::new(),
    };
    if !not_last {
        return text;
    }
    let only_last = gettextrs::gettext("Only the last step can run until stopped.");
    if text.is_empty() {
        only_last
    } else {
        gettext_f(
            // Translators: two sentences of a subtitle, one after the other.
            "{first} {second}",
            &[("first", &text), ("second", &only_last)],
        )
    }
}

/// The words of a choice of "Computation Size".
pub(crate) fn computation_size(size: ComputationSize) -> String {
    match size {
        ComputationSize::All => gettextrs::gettext("All sizes, in turn"),
        ComputationSize::Small => gettextrs::gettext("Small: in the cache, most heat"),
        ComputationSize::Medium => gettextrs::gettext("Medium"),
        ComputationSize::Large => gettextrs::gettext("Large: also exercises memory"),
    }
}

/// The words of a choice of "Instruction Set": "Automatic (AVX2)", or the set's name.
pub(crate) fn instruction_set_choice(set: InstructionSet, automatic: InstructionSet) -> String {
    match set {
        InstructionSet::Automatic => gettext_f(
            // Translators: the automatic choice of the instruction set, and the set it picks.
            "Automatic ({set})",
            &[("set", &kinds::instruction_set(automatic))],
        ),
        InstructionSet::Sse2 | InstructionSet::Avx2 | InstructionSet::Avx512 => {
            kinds::instruction_set(set)
        }
    }
}

/// The subtitle of "Instruction Set": what this processor lacks of AVX2 and AVX-512.
pub(crate) fn instruction_set_subtitle(missing: &[InstructionSet]) -> String {
    if missing.is_empty() {
        return gettextrs::gettext("Limited to what this processor has");
    }
    let names: Vec<String> = missing
        .iter()
        .map(|set| kinds::instruction_set(*set))
        .collect();
    gettext_f(
        // Translators: {sets} are instruction sets, as in "AVX2 and AVX-512: not on this processor".
        "{sets}: not on this processor",
        &[("sets", &list(&names))],
    )
}

/// The words of a choice of "Order".
pub(crate) fn order(order: CoreOrder) -> String {
    match order {
        CoreOrder::InSequence => gettextrs::gettext("In sequence"),
        CoreOrder::Alternating => gettextrs::gettext("Alternating, distant cores"),
        CoreOrder::Random => gettextrs::gettext("Random"),
        CoreOrder::PreferredFirst => gettextrs::gettext("Preferred cores first"),
    }
}

/// The words of a choice of "Load Pattern".
pub(crate) fn load_pattern(pattern: LoadPattern) -> String {
    match pattern {
        LoadPattern::Steady => gettextrs::gettext("Steady"),
        LoadPattern::LoadAndIdle => gettextrs::gettext("Load and Idle"),
        LoadPattern::RapidLoadAndIdle => gettextrs::gettext("Rapid Load and Idle"),
    }
}

/// The subtitle of "Load Pattern": what the selected pattern does.
pub(crate) fn load_pattern_subtitle(pattern: LoadPattern) -> String {
    match pattern {
        LoadPattern::Steady => gettextrs::gettext("The load runs without a break"),
        LoadPattern::LoadAndIdle => gettextrs::gettext(
            "Pauses the load for 1 s after every 10 s, so the core keeps leaving and reaching its boost",
        ),
        LoadPattern::RapidLoadAndIdle => gettextrs::gettext(
            "Alternates 0.5 s of load and 0.5 s idle, so the clock and the voltage change twice a second",
        ),
    }
}

/// How the system ranks the cores, where it does, for the subtitle of "Order": on A "from 236
/// (cores 0 and 3) down to 166", on B "performance cores first (70 to 66), efficiency cores 41".
/// `performance` tells the performance cores of a processor with two kinds.
pub(crate) fn order_subtitle(
    ranks: Option<&BTreeMap<CoreRef, u32>>,
    performance: impl Fn(CoreRef) -> Option<bool>,
) -> String {
    let Some(ranks) = ranks.filter(|ranks| !ranks.is_empty()) else {
        return gettextrs::gettext("The system does not rank these cores.");
    };
    let span = |values: &[u32]| {
        let high = values.iter().max().copied().unwrap_or_default();
        let low = values.iter().min().copied().unwrap_or_default();
        if high == low {
            high.to_string()
        } else {
            gettext_f(
                // Translators: a range of ranks, as in "70 to 66".
                "{high} to {low}",
                &[("high", &high.to_string()), ("low", &low.to_string())],
            )
        }
    };
    let kinds: Vec<(CoreRef, u32, Option<bool>)> = ranks
        .iter()
        .map(|(core, rank)| (*core, *rank, performance(*core)))
        .collect();
    let description = if kinds.iter().any(|(_, _, kind)| kind.is_some()) {
        let of = |wanted: bool| -> Vec<u32> {
            kinds
                .iter()
                .filter(|(_, _, kind)| *kind == Some(wanted))
                .map(|(_, rank, _)| *rank)
                .collect()
        };
        gettext_f(
            // Translators: how a processor with two kinds of cores ranks them, as in "performance
            // cores first (70 to 66), efficiency cores 41".
            "performance cores first ({performance}), efficiency cores {efficiency}",
            &[
                ("performance", &span(&of(true))),
                ("efficiency", &span(&of(false))),
            ],
        )
    } else {
        let high = ranks.values().max().copied().unwrap_or_default();
        let low = ranks.values().min().copied().unwrap_or_default();
        let top: Vec<u32> = ranks
            .iter()
            .filter(|(_, rank)| **rank == high)
            .map(|(core, _)| core.core)
            .collect();
        gettext_f(
            // Translators: how the system ranks the cores, as in "from 236 (cores 0 and 3) down to
            // 166".
            "from {high} ({cores}) down to {low}",
            &[
                ("high", &high.to_string()),
                (
                    "cores",
                    &ngettext_f(
                        // Translators: cores inside a sentence, as in "(cores 0 and 3)".
                        "core {list}",
                        "cores {list}",
                        top.len() as u64,
                        &[("list", &numbers(&top))],
                    ),
                ),
                ("low", &low.to_string()),
            ],
        )
    };
    gettext_f(
        // Translators: the subtitle of "Order"; {ranking} says how the system ranks the cores.
        "The system ranks the cores: {ranking}",
        &[("ranking", &description)],
    )
}

/// The subtitle of "Cores to Skip": "None", "Core 3", "Cores 3 and 5"; on a machine with more
/// than one package, whose cores are numbered in each, by package: "Package 0: cores 3 and 5 ·
/// Package 1: core 3".
pub(crate) fn skip_subtitle(skip: &BTreeSet<CoreRef>, packages: usize) -> String {
    if skip.is_empty() {
        return gettextrs::gettext("None");
    }
    if packages <= 1 {
        let numbers: Vec<u32> = skip.iter().map(|core| core.core).collect();
        return cores(&numbers);
    }
    let mut by_package: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for core in skip {
        by_package.entry(core.package).or_default().push(core.core);
    }
    let parts: Vec<String> = by_package
        .iter()
        .map(|(package, numbers)| {
            let cores = ngettext_f(
                "core {list}",
                "cores {list}",
                numbers.len() as u64,
                &[("list", &super::format::numbers(numbers))],
            );
            gettext_f(
                // Translators: the skipped cores of one package, as in "Package 1: cores 3 and 5".
                "Package {package}: {cores}",
                &[("package", &package.to_string()), ("cores", &cores)],
            )
        })
        .collect();
    // Translators: the separator between the packages of "Cores to Skip".
    parts.join(&gettextrs::gettext(" · "))
}

/// The subtitle of "Memory to Test, GiB": "Default: most of what is free. 34.2 GiB free of 64.0
/// GiB."
pub(crate) fn memory_subtitle(free: u64, total: u64) -> String {
    gettext_f(
        // Translators: {free} and {total} are sizes, as in "34.2 GiB free of 64.0 GiB".
        "Default: most of what is free. {free} free of {total}.",
        &[("free", &size(free)), ("total", &size(total))],
    )
}

/// The name of a pattern test.
pub(crate) fn pattern(pattern: Pattern) -> String {
    match pattern {
        Pattern::OwnAddress => gettextrs::gettext("Own address"),
        Pattern::MirrorCopy => gettextrs::gettext("Mirror copy"),
        Pattern::Random => gettextrs::gettext("Random data"),
        Pattern::Jump => gettextrs::gettext("Jumps"),
        Pattern::BlockSequential => gettextrs::gettext("Block sequential"),
        Pattern::MovingInversions => gettextrs::gettext("Moving inversions"),
        Pattern::WalkingBits => gettextrs::gettext("Walking bits"),
        Pattern::Hold => gettextrs::gettext("Hold"),
    }
}

/// The subtitle of a pattern test's row: "Runs 3rd"; "Hold" says what it does.
pub(crate) fn pattern_subtitle(pattern: Pattern, position: u32) -> String {
    let runs = super::format::runs_at(position);
    if pattern == Pattern::Hold {
        gettext_f(
            // Translators: the subtitle of the pattern test "Hold", as in "Runs 8th. Writes a
            // pattern, waits several seconds and reads it back".
            "{runs}. Writes a pattern, waits several seconds and reads it back",
            &[("runs", &runs)],
        )
    } else {
        runs
    }
}

/// The tooltip of a pattern test's check button: "Run “Hold”".
pub(crate) fn run_pattern(pattern: Pattern) -> String {
    gettext_f("Run “{name}”", &[("name", &self::pattern(pattern))])
}

/// The subtitle of "Pattern Tests": "All eight, in the standard order", or "5 of 8, in your
/// order".
pub(crate) fn patterns_subtitle(on: usize, standard: bool) -> String {
    if standard {
        gettextrs::gettext("All eight, in the standard order")
    } else {
        ngettext_f(
            "{n} of 8, in your order",
            "{n} of 8, in your order",
            on as u64,
            &[("n", &on.to_string())],
        )
    }
}

/// The three forms of the temperature stop (ui.md 1336 to 1346).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StopForm {
    /// The processor reports a limit, in millidegrees Celsius.
    Reported(i64),
    /// It reports none, but the machine has a processor temperature sensor.
    Sensor,
    /// The machine has no temperature sensor.
    NoSensor,
}

/// The title of the temperature stop's switch.
pub(crate) fn stop_title(form: StopForm) -> String {
    match form {
        StopForm::Reported(_) => gettextrs::gettext("Stop at the Processor’s Limit"),
        StopForm::Sensor | StopForm::NoSensor => gettextrs::gettext("Stop Above a Temperature"),
    }
}

/// The subtitle of the temperature stop's switch, as in Preferences (rule 21).
pub(crate) fn stop_subtitle(form: StopForm, unit: TemperatureUnit) -> String {
    match form {
        StopForm::Reported(millidegrees) => {
            #[expect(
                clippy::cast_precision_loss,
                reason = "a limit in millidegrees is far below the precision of an f64"
            )]
            let celsius = millidegrees as f64 / 1000.0;
            gettext_f(
                // Translators: {temperature} is the processor's limit, as in "100.0 °C".
                "This processor reports a limit of {temperature}.",
                &[("temperature", &temperature(celsius, unit))],
            )
        }
        StopForm::Sensor => gettextrs::gettext(
            "This processor reports no limit. Without a value, only its own protection applies.",
        ),
        StopForm::NoSensor => gettextrs::gettext("This machine has no temperature sensor."),
    }
}

/// The title of the stop temperature's spin row: "Stop At, °C" or "Stop At, °F".
pub(crate) fn stop_at(unit: TemperatureUnit) -> String {
    match unit {
        TemperatureUnit::Celsius => gettextrs::gettext("Stop At, °C"),
        TemperatureUnit::Fahrenheit => gettextrs::gettext("Stop At, °F"),
    }
}

/// The drivers of memory modules' sensors: one device a module, shown as one group.
pub(crate) const MEMORY_DRIVERS: [&str; 3] = ["spd5118", "jc42", "ee1004"];

/// The title of the device a sensor belongs to, by its driver: "Processor", "Motherboard",
/// "Memory modules" (ui.md, "Sensors of each machine"); a driver Cautes does not know is named as it
/// is.
pub(crate) fn device_title(driver: &str) -> String {
    match driver {
        driver if engine::plan::PROCESSOR_TEMPERATURE_DRIVERS.contains(&driver) => {
            gettextrs::gettext("Processor")
        }
        driver
            if driver.starts_with("nct")
                || driver.starts_with("it87")
                || driver.starts_with("asus") =>
        {
            gettextrs::gettext("Motherboard")
        }
        driver if MEMORY_DRIVERS.contains(&driver) => gettextrs::gettext("Memory modules"),
        "nvme" => gettextrs::gettext("NVMe drive"),
        "amdgpu" | "nouveau" | "i915" | "xe" | "radeon" => gettextrs::gettext("Graphics card"),
        "acpitz" => gettextrs::gettext("ACPI thermal zone"),
        "acpi_power_meter" | "power_meter" => gettextrs::gettext("Power meter"),
        "thinkpad" | "dell_smm" => gettextrs::gettext("Laptop"),
        driver if driver.starts_with("iwlwifi") || driver.starts_with("mt7921") => {
            gettextrs::gettext("Wi-Fi")
        }
        driver if driver.starts_with("BAT") => gettextrs::gettext("Battery"),
        driver if driver.starts_with("r8169") => gettextrs::gettext("Network chip"),
        other => other.to_owned(),
    }
}

/// A choice of "Settled When": "Tctl · Processor".
pub(crate) fn sensor_choice(name: &str, device: &str) -> String {
    gettext_f(
        // Translators: a temperature sensor and its device, as in "Tctl · Processor".
        "{sensor} · {device}",
        &[("sensor", name), ("device", device)],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_load_pattern_subtitles_tell_the_patterns_windows() {
        // The subtitles name the windows of engine::schedule; they change together.
        let load_and_idle = LoadPattern::LoadAndIdle.schedule().expect("a schedule");
        assert_eq!(
            (load_and_idle.load(), load_and_idle.idle()),
            (Duration::from_secs(10), Duration::from_secs(1))
        );
        assert!(load_pattern_subtitle(LoadPattern::LoadAndIdle).contains("1 s after every 10 s"));
        let rapid = LoadPattern::RapidLoadAndIdle
            .schedule()
            .expect("a schedule");
        assert_eq!(
            (rapid.load(), rapid.idle()),
            (Duration::from_millis(500), Duration::from_millis(500))
        );
        assert!(
            load_pattern_subtitle(LoadPattern::RapidLoadAndIdle)
                .contains("0.5 s of load and 0.5 s idle")
        );
        assert_eq!(load_pattern(LoadPattern::Steady), "Steady");
    }

    #[test]
    fn the_run_row_says_its_estimate() {
        let hour = Some(Duration::from_secs(3600));
        assert_eq!(
            run_subtitle(RunChoice::Hour, hour, false),
            "Takes about 1 h."
        );
        assert_eq!(
            run_subtitle(RunChoice::Rounds, Some(Duration::from_mins(32)), true),
            "Takes about 32 min. Only the last step can run until stopped."
        );
        assert_eq!(
            run_subtitle(RunChoice::UntilStopped, None, false),
            "Stop it when you want; the result says how long it ran."
        );
    }

    #[test]
    fn the_instruction_set_row_names_what_is_missing() {
        assert_eq!(
            instruction_set_choice(InstructionSet::Automatic, InstructionSet::Avx2),
            "Automatic (AVX2)"
        );
        assert_eq!(
            instruction_set_subtitle(&[InstructionSet::Avx512]),
            "AVX-512: not on this processor"
        );
        assert_eq!(
            instruction_set_subtitle(&[InstructionSet::Avx2, InstructionSet::Avx512]),
            "AVX2 and AVX-512: not on this processor"
        );
        assert_eq!(
            instruction_set_subtitle(&[]),
            "Limited to what this processor has"
        );
    }

    #[test]
    fn the_pattern_rows_say_where_they_run() {
        assert_eq!(pattern_subtitle(Pattern::Random, 3), "Runs 3rd");
        assert_eq!(
            pattern_subtitle(Pattern::Hold, 8),
            "Runs 8th. Writes a pattern, waits several seconds and reads it back"
        );
        assert_eq!(run_pattern(Pattern::Hold), "Run “Hold”");
        assert_eq!(
            patterns_subtitle(8, true),
            "All eight, in the standard order"
        );
        assert_eq!(patterns_subtitle(5, false), "5 of 8, in your order");
    }

    #[test]
    fn the_temperature_stop_has_three_forms() {
        let unit = TemperatureUnit::Celsius;
        assert_eq!(
            stop_title(StopForm::Reported(100_000)),
            "Stop at the Processor’s Limit"
        );
        assert_eq!(
            stop_subtitle(StopForm::Reported(100_000), unit),
            "This processor reports a limit of 100.0 °C."
        );
        assert_eq!(stop_title(StopForm::Sensor), "Stop Above a Temperature");
        assert_eq!(
            stop_subtitle(StopForm::NoSensor, unit),
            "This machine has no temperature sensor."
        );
        assert_eq!(stop_at(TemperatureUnit::Fahrenheit), "Stop At, °F");
    }

    #[test]
    fn skipped_cores_are_listed_by_number_and_by_package_on_d() {
        let core = |package, core| CoreRef { package, core };
        assert_eq!(skip_subtitle(&BTreeSet::new(), 1), "None");
        assert_eq!(skip_subtitle(&BTreeSet::from([core(0, 3)]), 1), "Core 3");
        assert_eq!(
            skip_subtitle(&BTreeSet::from([core(0, 1), core(0, 3), core(0, 5)]), 1),
            "Cores 1, 3 and 5"
        );
        assert_eq!(
            skip_subtitle(&BTreeSet::from([core(0, 3), core(0, 5), core(1, 3)]), 2),
            "Package 0: cores 3 and 5 · Package 1: core 3"
        );
    }
}
