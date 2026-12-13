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

//! The memory card (ui.md 1885 to 1911), the package card (1913 to 1976) and the pinned sensors
//! card with the note of a machine without sensors (1978 to 1989).

use std::time::Duration;

use engine::{
    safety::{Limit, LimitSource},
    test::Pattern,
};
use machine::sensors::ChannelKind;

use super::{ghz, temperature, temperature_short};
use crate::{
    i18n::{gettext_f, ngettext_f},
    words::{
        format::{self, TemperatureUnit},
        setup,
    },
};

/// Bytes per GiB.
const GIB: u64 = 1024 * 1024 * 1024;

/// From this many GiB moved, the amount is told in TiB (ui.md 1903 to 1904).
const TIB_FROM_GIB: u64 = 1024;

/// The memory card's heading.
pub(crate) fn memory_heading() -> String {
    gettextrs::gettext("Memory Test")
}

/// Over the bar while the memory is taken: "Taken 15.0 GiB of 30.0 GiB".
pub(crate) fn taken(taken: u64, size: u64) -> String {
    gettext_f(
        "Taken {x} of {y}",
        &[("x", &format::size(taken)), ("y", &format::size(size))],
    )
}

/// The accessible label of that bar.
pub(crate) fn taken_bar() -> String {
    gettextrs::gettext("Memory taken so far")
}

/// The six values of the memory card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MemoryValue {
    /// "Under test".
    UnderTest,
    /// "Locked in place".
    Locked,
    /// "Pattern test".
    PatternTest,
    /// "Throughput".
    Throughput,
    /// "Errors".
    Errors,
    /// "System memory".
    System,
}

/// A value's dimmed label.
pub(crate) fn memory_label(value: MemoryValue) -> String {
    match value {
        MemoryValue::UnderTest => gettextrs::gettext("Under test"),
        MemoryValue::Locked => gettextrs::gettext("Locked in place"),
        MemoryValue::PatternTest => gettextrs::gettext("Pattern test"),
        MemoryValue::Throughput => gettextrs::gettext("Throughput"),
        MemoryValue::Errors => gettextrs::gettext("Errors"),
        MemoryValue::System => gettextrs::gettext("System memory"),
    }
}

/// The line under "Under test": "of 41.2 GiB free when it started".
pub(crate) fn free_when_started(free: u64) -> String {
    gettext_f(
        "of {free} free when it started",
        &[("free", &format::size(free))],
    )
}

/// The line under "Locked in place".
pub(crate) fn locked_line() -> String {
    gettextrs::gettext(
        "Normal: the system lets a program lock little memory. The rest is tested all the same.",
    )
}

/// The placeholder of "Pattern test" and "Throughput" while the memory is taken.
pub(crate) fn not_started() -> String {
    gettextrs::gettext("Not started: taking the memory")
}

/// "Pattern test" in Processor and Memory.
pub(crate) fn all_eight() -> String {
    gettextrs::gettext("All eight, in turn")
}

/// "Pattern test" in Memory: "5 of 8: Block sequential"; `position` counts from 1.
pub(crate) fn pattern_test(position: usize, patterns: usize, pattern: Pattern) -> String {
    gettext_f(
        "{k} of {n}: {name}",
        &[
            ("k", &position.to_string()),
            ("n", &patterns.to_string()),
            ("name", &setup::pattern(pattern)),
        ],
    )
}

/// The line under it: "Round 2 of 4", "Round 3"; `round` counts from 1.
pub(crate) fn round(round: u64, rounds: Option<u64>) -> String {
    match rounds {
        Some(rounds) => gettext_f(
            "Round {r} of {rounds}",
            &[("r", &round.to_string()), ("rounds", &rounds.to_string())],
        ),
        None => gettext_f("Round {r}", &[("r", &round.to_string())]),
    }
}

/// "Throughput": "25.0 GiB/s".
pub(crate) fn throughput(bytes_per_second: u64) -> String {
    gettext_f(
        // Translators: a memory throughput in gibibytes per second.
        "{value} GiB/s",
        &[("value", &format::decimal(gib(bytes_per_second), 1))],
    )
}

/// The line under it: "412 GiB moved", "4.47 TiB moved so far" ("so far" while live).
pub(crate) fn moved(bytes: u64, live: bool) -> String {
    let amount = if bytes / GIB >= TIB_FROM_GIB {
        gettext_f(
            "{value} TiB",
            &[("value", &format::decimal(gib(bytes) / 1024.0, 2))],
        )
    } else {
        gettext_f("{value} GiB", &[("value", &format::decimal(gib(bytes), 0))])
    };
    if live {
        gettext_f("{amount} moved so far", &[("amount", &amount)])
    } else {
        gettext_f("{amount} moved", &[("amount", &amount)])
    }
}

/// Bytes in GiB.
fn gib(bytes: u64) -> f64 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "an amount is shown to a hundredth of a TiB, far coarser than the precision lost"
    )]
    let gib = bytes as f64 / 1_073_741_824.0;
    gib
}

/// "Errors": "None" or the number.
pub(crate) fn errors(count: u64) -> String {
    if count == 0 {
        gettextrs::gettext("None")
    } else {
        format::integer(count)
    }
}

/// The line under "Errors" when there are any.
pub(crate) fn see_below() -> String {
    gettextrs::gettext("See the list below")
}

/// "System memory": "27.4 GiB available".
pub(crate) fn available(kib: u64) -> String {
    gettext_f(
        "{x} available",
        &[("x", &format::size(kib.saturating_mul(1024)))],
    )
}

/// The line under it: "Swap 0.02 of 16.0 GiB in use · pressure None", "No swap · pressure Some:
/// 2.6 %". The pressure is the share of time stalled, in percent.
pub(crate) fn swap(used_kib: u64, total_kib: u64, pressure: f64) -> String {
    let pressure = if pressure > 0.0 {
        gettext_f("Some: {p} %", &[("p", &format::decimal(pressure, 1))])
    } else {
        gettextrs::gettext("None")
    };
    if total_kib == 0 {
        return gettext_f("No swap · pressure {pressure}", &[("pressure", &pressure)]);
    }
    gettext_f(
        // Translators: {used} has two decimals, {size} is like "16.0 GiB".
        "Swap {used} of {size} in use · pressure {pressure}",
        &[
            (
                "used",
                &format::decimal(gib(used_kib.saturating_mul(1024)), 2),
            ),
            ("size", &format::size(total_kib.saturating_mul(1024))),
            ("pressure", &pressure),
        ],
    )
}

/// The package card's heading.
pub(crate) fn package_heading(done: bool) -> String {
    if done {
        gettextrs::gettext("Package During the Run")
    } else {
        gettextrs::gettext("Package")
    }
}

/// The label "Temperature".
pub(crate) fn temperature_label() -> String {
    gettextrs::gettext("Temperature")
}

/// The caption under the live temperature: "Tctl, now".
pub(crate) fn temperature_now(sensor: &str) -> String {
    gettext_f("{sensor}, now", &[("sensor", sensor)])
}

/// The caption under the highest temperature of a finished run: "Tctl, highest during the run ·
/// average 89.6 °C".
pub(crate) fn temperature_highest(sensor: &str, average: i64, unit: TemperatureUnit) -> String {
    gettext_f(
        "{sensor}, highest during the run · average {value}",
        &[("sensor", sensor), ("value", &temperature(average, unit))],
    )
}

/// The placeholder of a temperature that cannot be read.
pub(crate) fn not_measured() -> String {
    gettextrs::gettext("Not measured")
}

/// The sentence of a machine without a temperature sensor.
pub(crate) fn no_temperature_sensor() -> String {
    gettextrs::gettext("This machine has no temperature sensor.")
}

/// The low end of the temperature bar's scale: 20 °C, "20°" or "68°".
pub(crate) fn scale_low(unit: TemperatureUnit) -> String {
    temperature_short(SCALE_LOW, unit)
}

/// Where the temperature bar starts, in millidegrees Celsius.
pub(crate) const SCALE_LOW: i64 = 20_000;

/// The high end of the bar's scale: "Limit 100°" or "Stop at 95°".
pub(crate) fn scale_high(limit: Limit, unit: TemperatureUnit) -> String {
    let value = temperature_short(limit.millidegrees, unit);
    match limit.source {
        LimitSource::Reported => gettext_f("Limit {value}", &[("value", &value)]),
        LimitSource::User => gettext_f("Stop at {value}", &[("value", &value)]),
    }
}

/// The sentence under the bar (ui.md 1932 to 1940; a reported limit under a stop set in
/// Preferences settled in M4b). `reported` is the processor's limit, `stop`
/// the stop temperature in force for the run (rule 4: from its record).
pub(crate) fn limit_sentence(
    reported: Option<i64>,
    stop: Option<Limit>,
    unit: TemperatureUnit,
) -> String {
    match (reported, stop) {
        (Some(reported), stop) => {
            let limit = gettext_f(
                "Limit {temperature}, reported by the processor.",
                &[("temperature", &temperature(reported, unit))],
            );
            let then = match stop {
                Some(Limit {
                    source: LimitSource::Reported,
                    ..
                }) => gettextrs::gettext("The test stops there."),
                Some(Limit {
                    millidegrees,
                    source: LimitSource::User,
                }) => gettext_f(
                    "The test stops at {temperature}, set in Preferences.",
                    &[("temperature", &temperature(millidegrees, unit))],
                ),
                None => gettextrs::gettext("The safety stop is off."),
            };
            gettext_f("{limit} {then}", &[("limit", &limit), ("then", &then)])
        }
        (None, Some(stop)) => gettext_f(
            "This processor reports no limit. The test stops at {temperature}, set in Preferences.",
            &[("temperature", &temperature(stop.millidegrees, unit))],
        ),
        (None, None) => gettextrs::gettext(
            "This processor reports no limit, and none is set: only its own protection applies.",
        ),
    }
}

/// The label "Clock".
pub(crate) fn clock_label() -> String {
    gettextrs::gettext("Clock")
}

/// The placeholder of a machine without clock information.
pub(crate) fn not_known() -> String {
    gettextrs::gettext("Not known")
}

/// Its sentence.
pub(crate) fn no_clock_information() -> String {
    gettextrs::gettext("This machine exposes no clock information.")
}

/// The clock's value: "3.70", or "2.80 / 2.00" for performance and efficiency cores.
pub(crate) fn clock_value(mean_khz: u64, efficiency_khz: Option<u64>) -> String {
    match efficiency_khz {
        None => ghz(mean_khz),
        Some(efficiency) => gettext_f(
            "{p} / {e}",
            &[("p", &ghz(mean_khz)), ("e", &ghz(efficiency))],
        ),
    }
}

/// The line under the clock (ui.md 1943 to 1946).
pub(crate) fn clock_line(two_kinds: bool, highest_khz: u64, done: bool) -> String {
    let highest = ghz(highest_khz);
    if done {
        gettext_f(
            "GHz, mean over the run · highest moment {x}",
            &[("x", &highest)],
        )
    } else if two_kinds {
        gettext_f(
            "GHz, mean of performance / efficiency cores · highest {x}",
            &[("x", &highest)],
        )
    } else {
        gettext_f("GHz mean · highest {x}", &[("x", &highest)])
    }
}

/// How far under its peak a clock may be and still be at it, in kHz (ui.md 1951).
pub(crate) const PEAK_MARGIN_KHZ: u64 = 40_000;

/// The label of the clock against its peak.
pub(crate) fn peak_label() -> String {
    gettextrs::gettext("Clock against its peak")
}

/// "At its peak" or "Below its peak".
pub(crate) fn peak_value(clock_khz: u64, peak_khz: u64) -> String {
    if clock_khz + PEAK_MARGIN_KHZ < peak_khz {
        gettextrs::gettext("Below its peak")
    } else {
        gettextrs::gettext("At its peak")
    }
}

/// The line under it: "3.70 GHz now; the highest all-core clock in this run was 4.05 GHz.", done
/// "Mean 3.70 GHz; …".
pub(crate) fn peak_line(clock_khz: u64, peak_khz: u64, done: bool) -> String {
    let args = [("x", ghz(clock_khz)), ("y", ghz(peak_khz))];
    let args: Vec<(&str, &str)> = args
        .iter()
        .map(|(key, value)| (*key, value.as_str()))
        .collect();
    if done {
        gettext_f(
            "Mean {x} GHz; the highest all-core clock in this run was {y} GHz.",
            &args,
        )
    } else {
        gettext_f(
            "{x} GHz now; the highest all-core clock in this run was {y} GHz.",
            &args,
        )
    }
}

/// The label "Power" and its tag.
pub(crate) fn power_label() -> String {
    gettextrs::gettext("Power")
}

/// The tag of derived power.
pub(crate) fn derived_tag() -> String {
    gettextrs::gettext("Derived")
}

/// A power in whole watts, as the package card shows it: "162 W".
pub(crate) fn watts(microwatts: i64) -> String {
    gettext_f(
        "{value} W",
        &[("value", &format::decimal(micro(microwatts), 0))],
    )
}

/// A millionth in units.
fn micro(value: i64) -> f64 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a sensor value is shown to three decimals at most, far coarser than the loss"
    )]
    let value = value as f64 / 1_000_000.0;
    value
}

/// A thousandth in units.
fn milli(value: i64) -> f64 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a sensor value is shown to three decimals at most, far coarser than the loss"
    )]
    let value = value as f64 / 1000.0;
    value
}

/// The line under a real power sensor: "Processors · Power meter[, average]".
pub(crate) fn power_sensor(sensor: &str, device: &str, done: bool) -> String {
    let line = gettext_f(
        "{sensor} · {device}",
        &[("sensor", sensor), ("device", device)],
    );
    average(line, done)
}

/// `line` with ", average" on a finished run.
fn average(line: String, done: bool) -> String {
    if done {
        gettext_f("{line}, average", &[("line", &line)])
    } else {
        line
    }
}

/// What the machine says of its power where it is not measured (ui.md 1967 to 1969).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PowerNote {
    /// No power sensor.
    NoSensor,
    /// A laptop that reports one power limit, in microwatts.
    Limit(i64),
    /// A laptop that reports two, the short one first.
    Limits(i64, i64),
    /// No sensors at all.
    NoSensors,
}

/// The line under "Not measured", with the hint of derived power where the board can give it.
pub(crate) fn power_not_measured(note: PowerNote, derivable: bool) -> String {
    let sentence = match note {
        PowerNote::NoSensor => gettextrs::gettext("This machine has no power sensor."),
        PowerNote::Limit(limit) => gettext_f(
            "This laptop reports its power limit ({limit}), not what it draws.",
            &[("limit", &watts(limit))],
        ),
        PowerNote::Limits(first, then) => gettext_f(
            "This laptop reports its power limits ({first}, then {then}), not what it draws.",
            &[("first", &watts(first)), ("then", &watts(then))],
        ),
        PowerNote::NoSensors => gettextrs::gettext("No sensors on this machine."),
    };
    if derivable {
        gettext_f(
            "{sentence} A current and a voltage sensor of the board can give a derived value.",
            &[("sentence", &sentence)],
        )
    } else {
        sentence
    }
}

/// The button that sets derived power up.
pub(crate) fn set_up_derived() -> String {
    gettextrs::gettext("Set Up Derived Power…")
}

/// The button that changes it.
pub(crate) fn change_derived() -> String {
    gettextrs::gettext("Change…")
}

/// The inputs of derived power: "[{name}: ]{current} × {voltage}".
pub(crate) fn derived_inputs(name: Option<&str>, current: &str, voltage: &str) -> String {
    let inputs = gettext_f(
        "{current} × {voltage}",
        &[("current", current), ("voltage", voltage)],
    );
    match name {
        Some(name) => gettext_f("{name}: {inputs}", &[("name", name), ("inputs", &inputs)]),
        None => inputs,
    }
}

/// The line under derived power: its inputs[, average].
pub(crate) fn derived_line(inputs: &str, done: bool) -> String {
    average(inputs.to_owned(), done)
}

/// The label "Throttling".
pub(crate) fn throttling_label() -> String {
    gettextrs::gettext("Throttling")
}

/// The throttling's value and line: "None", "Counted by the processor: 0 events"; "14 s", "3
/// events, counted by the processor".
pub(crate) fn throttling(events: u64, time: Duration) -> (String, String) {
    if events == 0 {
        return (
            gettextrs::gettext("None"),
            gettextrs::gettext("Counted by the processor: 0 events"),
        );
    }
    (
        format::duration(time),
        ngettext_f(
            "{n} event, counted by the processor",
            "{n} events, counted by the processor",
            events,
            &[("n", &format::integer(events))],
        ),
    )
}

/// The pinned sensors card's heading.
pub(crate) fn pinned_heading() -> String {
    gettextrs::gettext("Pinned Sensors")
}

/// Its caption: "Last 5 minutes" live, "Whole run · highest value" done.
pub(crate) fn pinned_caption(done: bool) -> String {
    if done {
        gettextrs::gettext("Whole run · highest value")
    } else {
        gettextrs::gettext("Last 5 minutes")
    }
}

/// The card with nothing pinned.
pub(crate) fn nothing_pinned() -> String {
    gettextrs::gettext("Pin sensors in the Sensors view to keep them in view here.")
}

/// The placeholder of a sensor without a value.
pub(crate) fn no_value_now() -> String {
    gettextrs::gettext("No value right now")
}

/// The placeholder of a value a finished run's record does not hold: a sensor without a sample,
/// a memory test that told nothing (ui.md, "Result page").
pub(crate) fn not_recorded() -> String {
    gettextrs::gettext("Not recorded for this run")
}

/// The placeholder of a sensor without a value: "No value right now" while live, "Not recorded
/// for this run" when `done`.
pub(crate) fn no_value(done: bool) -> String {
    if done { not_recorded() } else { no_value_now() }
}

/// The note that replaces the card on a machine without sensors.
pub(crate) fn no_sensors() -> String {
    gettextrs::gettext(
        "This machine has no sensors: no temperature, clock or power to show. The test still checks every result.",
    )
}

/// A fan speed: "1,247 RPM".
pub(crate) fn rpm(rpm: u64) -> String {
    gettext_f("{value} RPM", &[("value", &format::integer(rpm))])
}

/// A voltage: "1.231 V".
pub(crate) fn volts(millivolts: i64) -> String {
    gettext_f(
        "{value} V",
        &[("value", &format::decimal(milli(millivolts), 3))],
    )
}

/// A current: "132.0 A".
pub(crate) fn amperes(milliamperes: i64) -> String {
    gettext_f(
        "{value} A",
        &[("value", &format::decimal(milli(milliamperes), 1))],
    )
}

/// A power with one decimal, as a pinned sensor shows it: "162.0 W".
pub(crate) fn watts_tenths(microwatts: i64) -> String {
    gettext_f(
        "{value} W",
        &[("value", &format::decimal(micro(microwatts), 1))],
    )
}

/// A sensor's value as the views write it: "52.0 °C", "1,248 RPM", "1.387 V", "8.9 A",
/// "12.3 W".
pub(crate) fn sensor_value(kind: ChannelKind, value: i64, unit: TemperatureUnit) -> String {
    match kind {
        ChannelKind::Temperature => temperature(value, unit),
        ChannelKind::Fan => rpm(u64::try_from(value).unwrap_or(0)),
        ChannelKind::Voltage => volts(value),
        ChannelKind::Current => amperes(value),
        ChannelKind::Power => watts_tenths(value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    #[test]
    fn the_memory_card() {
        // ui.md 1887 to 1911.
        assert_eq!(memory_heading(), "Memory Test");
        assert_eq!(taken(15 * GIB, 30 * GIB), "Taken 15.0 GiB of 30.0 GiB");
        assert_eq!(taken_bar(), "Memory taken so far");
        let labels: Vec<String> = [
            MemoryValue::UnderTest,
            MemoryValue::Locked,
            MemoryValue::PatternTest,
            MemoryValue::Throughput,
            MemoryValue::Errors,
            MemoryValue::System,
        ]
        .into_iter()
        .map(memory_label)
        .collect();
        assert_eq!(
            labels,
            [
                "Under test",
                "Locked in place",
                "Pattern test",
                "Throughput",
                "Errors",
                "System memory"
            ]
        );
        assert_eq!(
            free_when_started(41 * GIB),
            "of 41.0 GiB free when it started"
        );
        assert_eq!(
            locked_line(),
            "Normal: the system lets a program lock little memory. The rest is tested all the same."
        );
        assert_eq!(not_started(), "Not started: taking the memory");
        assert_eq!(all_eight(), "All eight, in turn");
        assert_eq!(
            pattern_test(5, 8, Pattern::BlockSequential),
            "5 of 8: Block sequential"
        );
        assert_eq!(round(2, Some(4)), "Round 2 of 4");
        assert_eq!(round(3, None), "Round 3");
        assert_eq!(throughput(25 * GIB), "25.0 GiB/s");
        assert_eq!(moved(0, true), "0 GiB moved so far");
        assert_eq!(moved(412 * GIB, false), "412 GiB moved");
        assert_eq!(moved(4577 * GIB, true), "4.47 TiB moved so far");
        assert_eq!(errors(0), "None");
        assert_eq!(errors(3), "3");
        assert_eq!(see_below(), "See the list below");
        assert_eq!(available(27 * 1024 * 1024), "27.0 GiB available");
        let sixteen = 16 * 1024 * 1024;
        assert_eq!(
            swap(20_972, sixteen, 0.0),
            "Swap 0.02 of 16.0 GiB in use · pressure None"
        );
        assert_eq!(
            swap(325_059, sixteen, 2.6),
            "Swap 0.31 of 16.0 GiB in use · pressure Some: 2.6 %"
        );
        assert_eq!(swap(0, 0, 0.0), "No swap · pressure None");
    }

    #[test]
    fn the_package_card_temperature() {
        // ui.md 1915 to 1940, in both units.
        assert_eq!(package_heading(false), "Package");
        assert_eq!(package_heading(true), "Package During the Run");
        assert_eq!(temperature_label(), "Temperature");
        assert_eq!(temperature_now("Tctl"), "Tctl, now");
        assert_eq!(
            temperature_highest("Tctl", 89_600, TemperatureUnit::Celsius),
            "Tctl, highest during the run · average 89.6 °C"
        );
        assert_eq!(not_measured(), "Not measured");
        assert_eq!(
            no_temperature_sensor(),
            "This machine has no temperature sensor."
        );
        assert_eq!(scale_low(TemperatureUnit::Celsius), "20°");
        assert_eq!(scale_low(TemperatureUnit::Fahrenheit), "68°");
        let reported = Limit {
            millidegrees: 100_000,
            source: LimitSource::Reported,
        };
        let user = Limit {
            millidegrees: 95_000,
            source: LimitSource::User,
        };
        assert_eq!(scale_high(reported, TemperatureUnit::Celsius), "Limit 100°");
        assert_eq!(scale_high(user, TemperatureUnit::Celsius), "Stop at 95°");
        assert_eq!(
            scale_high(user, TemperatureUnit::Fahrenheit),
            "Stop at 203°"
        );
        assert_eq!(
            limit_sentence(Some(100_000), Some(reported), TemperatureUnit::Celsius),
            "Limit 100.0 °C, reported by the processor. The test stops there."
        );
        assert_eq!(
            limit_sentence(Some(100_000), Some(user), TemperatureUnit::Celsius),
            "Limit 100.0 °C, reported by the processor. The test stops at 95.0 °C, set in Preferences."
        );
        assert_eq!(
            limit_sentence(Some(100_000), None, TemperatureUnit::Fahrenheit),
            "Limit 212.0 °F, reported by the processor. The safety stop is off."
        );
        assert_eq!(
            limit_sentence(None, Some(user), TemperatureUnit::Celsius),
            "This processor reports no limit. The test stops at 95.0 °C, set in Preferences."
        );
        assert_eq!(
            limit_sentence(None, None, TemperatureUnit::Celsius),
            "This processor reports no limit, and none is set: only its own protection applies."
        );
    }

    #[test]
    fn the_package_card_clock_power_and_throttling() {
        // ui.md 1942 to 1976.
        assert_eq!(clock_label(), "Clock");
        assert_eq!(not_known(), "Not known");
        assert_eq!(
            no_clock_information(),
            "This machine exposes no clock information."
        );
        assert_eq!(clock_value(3_700_000, None), "3.70");
        assert_eq!(clock_value(2_800_000, Some(2_000_000)), "2.80 / 2.00");
        assert_eq!(
            clock_line(false, 4_050_000, false),
            "GHz mean · highest 4.05"
        );
        assert_eq!(
            clock_line(true, 4_600_000, false),
            "GHz, mean of performance / efficiency cores · highest 4.60"
        );
        assert_eq!(
            clock_line(false, 4_050_000, true),
            "GHz, mean over the run · highest moment 4.05"
        );
        assert_eq!(peak_label(), "Clock against its peak");
        assert_eq!(peak_value(3_700_000, 4_050_000), "Below its peak");
        assert_eq!(peak_value(4_010_000, 4_050_000), "At its peak");
        assert_eq!(peak_value(4_009_999, 4_050_000), "Below its peak");
        assert_eq!(
            peak_line(3_700_000, 4_050_000, false),
            "3.70 GHz now; the highest all-core clock in this run was 4.05 GHz."
        );
        assert_eq!(
            peak_line(3_700_000, 4_050_000, true),
            "Mean 3.70 GHz; the highest all-core clock in this run was 4.05 GHz."
        );
        assert_eq!(
            (power_label(), derived_tag()),
            ("Power".to_owned(), "Derived".to_owned())
        );
        assert_eq!(watts(162_400_000), "162 W");
        assert_eq!(
            power_sensor("Processors", "Power meter", false),
            "Processors · Power meter"
        );
        assert_eq!(
            power_sensor("Processors", "Power meter", true),
            "Processors · Power meter, average"
        );
        assert_eq!(
            power_not_measured(PowerNote::NoSensor, true),
            "This machine has no power sensor. A current and a voltage sensor of the board can give a derived value."
        );
        assert_eq!(
            power_not_measured(PowerNote::Limit(45_000_000), false),
            "This laptop reports its power limit (45 W), not what it draws."
        );
        assert_eq!(
            power_not_measured(PowerNote::Limits(25_000_000, 15_000_000), false),
            "This laptop reports its power limits (25 W, then 15 W), not what it draws."
        );
        assert_eq!(
            power_not_measured(PowerNote::NoSensors, false),
            "No sensors on this machine."
        );
        assert_eq!(set_up_derived(), "Set Up Derived Power…");
        assert_eq!(change_derived(), "Change…");
        let inputs = derived_inputs(
            None,
            "CPU VRM Output Current (curr1)",
            "CPU Core Voltage (in0)",
        );
        assert_eq!(
            inputs,
            "CPU VRM Output Current (curr1) × CPU Core Voltage (in0)"
        );
        assert_eq!(
            derived_inputs(Some("VRM"), "curr1", "in0"),
            "VRM: curr1 × in0"
        );
        assert_eq!(derived_line("curr1 × in0", true), "curr1 × in0, average");
        assert_eq!(throttling_label(), "Throttling");
        assert_eq!(
            throttling(0, Duration::ZERO),
            (
                "None".to_owned(),
                "Counted by the processor: 0 events".to_owned()
            )
        );
        assert_eq!(
            throttling(1, Duration::from_secs(14)),
            (
                "14 s".to_owned(),
                "1 event, counted by the processor".to_owned()
            )
        );
        assert_eq!(
            throttling(3, Duration::from_secs(14)).1,
            "3 events, counted by the processor"
        );
    }

    #[test]
    fn the_pinned_sensors() {
        // ui.md 1980 to 1989.
        assert_eq!(pinned_heading(), "Pinned Sensors");
        assert_eq!(pinned_caption(false), "Last 5 minutes");
        assert_eq!(pinned_caption(true), "Whole run · highest value");
        assert_eq!(
            nothing_pinned(),
            "Pin sensors in the Sensors view to keep them in view here."
        );
        assert_eq!(no_value_now(), "No value right now");
        assert_eq!(not_recorded(), "Not recorded for this run");
        assert_eq!(no_value(false), "No value right now");
        assert_eq!(no_value(true), "Not recorded for this run");
        assert_eq!(
            no_sensors(),
            "This machine has no sensors: no temperature, clock or power to show. The test still checks every result."
        );
        assert_eq!(rpm(1247), "1,247 RPM");
        assert_eq!(volts(1231), "1.231 V");
        assert_eq!(amperes(132_000), "132.0 A");
        assert_eq!(watts_tenths(162_000_000), "162.0 W");
    }
}
