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

//! The cooling result card (ui.md 2215 to 2278): its heading, the three limits, the paragraph for
//! the machine, the notes and the rows. Temperatures are stored as numbers and shown in the
//! current unit; the paragraph's are in whole degrees (ui.md 2242 to 2243).

use std::time::Duration;

use engine::cooling::Limit;

use super::{ghz, temperature, temperature_whole};
use crate::{
    i18n::gettext_f,
    words::format::{self, TemperatureUnit},
};

/// The card's heading and its caption.
pub(crate) fn heading() -> [String; 2] {
    [
        gettextrs::gettext("What Holds This Processor Back"),
        gettextrs::gettext(
            "Under full load a processor reaches one of three limits within seconds, so the result names the limit, not a maximum temperature.",
        ),
    ]
}

/// The three limits, in the order of their cards.
pub(crate) const LIMITS: [Limit; 3] = [Limit::Temperature, Limit::Power, Limit::Clock];

/// A limit card's title and text.
pub(crate) fn limit(limit: Limit) -> [String; 2] {
    match limit {
        Limit::Temperature => [
            gettextrs::gettext("Limited by Temperature"),
            gettextrs::gettext(
                "At its temperature limit, lowering its clock to stay there. Better cooling would make it faster.",
            ),
        ],
        Limit::Power => [
            gettextrs::gettext("Limited by Power"),
            gettextrs::gettext(
                "The clock drops to stay within a power limit; the temperature stays below its limit. Typical for laptops.",
            ),
        ],
        Limit::Clock => [
            gettextrs::gettext("Limited by Clock"),
            gettextrs::gettext(
                "At its highest all-core clock, and cool. The cooling holds nothing back.",
            ),
        ],
    }
}

/// The tag of the limit that applies: "This machine", or "This machine · inferred".
pub(crate) fn tag(inferred: bool) -> String {
    if inferred {
        gettextrs::gettext("This machine · inferred")
    } else {
        gettextrs::gettext("This machine")
    }
}

/// What the paragraph for the machine tells (ui.md 2236 to 2243).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Paragraph {
    /// Limited by temperature: where it sits, in millidegrees.
    Temperature {
        /// The sustained temperature.
        at: i64,
    },
    /// Limited by one power limit.
    Power {
        /// The configured limit, in microwatts.
        limit: i64,
        /// The settled temperature.
        settled: i64,
        /// The processor's temperature limit.
        maximum: i64,
    },
    /// Limited by two power limits, the short one first.
    TwoPowerLimits {
        /// The first limit, in microwatts, and the temperature under it.
        first: (i64, i64),
        /// The second, and the steady temperature under it.
        then: (i64, i64),
        /// The processor's temperature limit.
        maximum: i64,
    },
    /// Limited by a power limit the machine does not report, or below a temperature limit it does
    /// not report (settled in M4b: the prototype's machines all told both).
    PowerUnreported {
        /// The settled temperature.
        settled: i64,
    },
    /// Limited by clock: the temperature it stays at, for one processor or more.
    Clock {
        /// The sustained temperature.
        at: i64,
        /// More than one package.
        several: bool,
    },
}

/// The paragraph.
pub(crate) fn paragraph(paragraph: Paragraph, unit: TemperatureUnit) -> String {
    let whole = |millidegrees| temperature_whole(millidegrees, unit);
    match paragraph {
        Paragraph::Temperature { at } => gettext_f(
            "The processor sits at {temperature} and lowers its clock to stay there. Better cooling would make it faster.",
            &[("temperature", &temperature(at, unit))],
        ),
        Paragraph::Power {
            limit,
            settled,
            maximum,
        } => gettext_f(
            "The clock dropped at once to stay within the configured {limit} limit. The temperature settled at {settled}, well below its limit of {maximum}. Typical for laptops.",
            &[
                ("limit", &super::cards::watts(limit)),
                ("settled", &temperature(settled, unit)),
                ("maximum", &whole(maximum)),
            ],
        ),
        Paragraph::TwoPowerLimits {
            first,
            then,
            maximum,
        } => gettext_f(
            "Two power limits: {first} for the first half minute, with the processor at {hot}, then {then} at a steady {steady}. The temperature never reached its limit of {maximum}.",
            &[
                ("first", &super::cards::watts(first.0)),
                ("hot", &whole(first.1)),
                ("then", &super::cards::watts(then.0)),
                ("steady", &whole(then.1)),
                ("maximum", &whole(maximum)),
            ],
        ),
        Paragraph::PowerUnreported { settled } => gettext_f(
            "The clock stays below its highest to keep within a power limit, with the temperature settled at {settled}, below its limit.",
            &[("settled", &temperature(settled, unit))],
        ),
        Paragraph::Clock { at, several: true } => gettext_f(
            "Both processors run at their highest all-core clock and stay cool, at {temperature}. The cooling is not what limits them.",
            &[("temperature", &whole(at))],
        ),
        Paragraph::Clock { at, several: false } => gettext_f(
            "The processor runs at its highest all-core clock and stays cool, at {temperature}. The cooling is not what limits it.",
            &[("temperature", &whole(at))],
        ),
    }
}

/// The note when the test reached its maximum time first: "Did not settle within 20 min. …".
pub(crate) fn not_settled_note(maximum: Duration) -> String {
    gettext_f(
        "Did not settle within {maximum} min. The limit above is the one the processor reached in that time; the values below are those at the end.",
        &[("maximum", &minutes(maximum))],
    )
}

/// Whole minutes of a maximum time.
fn minutes(maximum: Duration) -> String {
    (maximum.as_secs() / 60).to_string()
}

/// The note of an inferred limit: "Inferred from behaviour: … The temperature stopped rising at
/// 90.2 °C while the clock fell from 4.05 to 3.70 GHz."
pub(crate) fn inferred_note(at: i64, from_khz: u64, to_khz: u64, unit: TemperatureUnit) -> String {
    gettext_f(
        "Inferred from behaviour: this processor does not report its temperature limit. The temperature stopped rising at {temperature} while the clock fell from {from} to {to} GHz.",
        &[
            ("temperature", &temperature(at, unit)),
            ("from", &ghz(from_khz)),
            ("to", &ghz(to_khz)),
        ],
    )
}

/// The rows' titles: "Sustained clock", "Highest all-core clock seen", "Power", "Settling".
pub(crate) fn rows() -> [String; 4] {
    [
        gettextrs::gettext("Sustained clock"),
        gettextrs::gettext("Highest all-core clock seen"),
        gettextrs::gettext("Power"),
        gettextrs::gettext("Settling"),
    ]
}

/// A clock with its unit: "3.70 GHz".
pub(crate) fn clock(khz: u64) -> String {
    gettext_f("{value} GHz", &[("value", &ghz(khz))])
}

/// "Sustained clock" of one kind of core: "3.70 GHz".
pub(crate) fn sustained(khz: u64) -> String {
    clock(khz)
}

/// "Sustained clock" of two kinds: "2.80 GHz performance, 2.00 GHz efficiency".
pub(crate) fn sustained_kinds(performance_khz: u64, efficiency_khz: u64) -> String {
    gettext_f(
        "{p} performance, {e} efficiency",
        &[
            ("p", &clock(performance_khz)),
            ("e", &clock(efficiency_khz)),
        ],
    )
}

/// "Sustained clock" that moved within a range: "2.40 to 2.70 GHz".
pub(crate) fn sustained_range(low_khz: u64, high_khz: u64) -> String {
    gettext_f(
        "{low} to {high} GHz",
        &[("low", &ghz(low_khz)), ("high", &ghz(high_khz))],
    )
}

/// "Highest all-core clock seen" and when (settled in M4b: the run gives the moment, where the
/// prototype wrote each machine's own phrase): "4.05 GHz, 12 s into the run".
pub(crate) fn highest(khz: u64, at: Duration) -> String {
    gettext_f(
        "{clock}, {duration} into the run",
        &[("clock", &clock(khz)), ("duration", &format::duration(at))],
    )
}

/// What "Power" says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Power<'inputs> {
    /// No power sensor and no derived power: a placeholder.
    NotMeasured,
    /// Derived power, in microwatts, and its inputs.
    Derived(i64, &'inputs str),
    /// A real power sensor, in microwatts, by name.
    Sensor(i64, &'inputs str),
    /// A laptop that reports one power limit, in microwatts.
    Limit(i64),
    /// A laptop that reports two.
    Limits(i64, i64),
}

/// "Power" (the average of the last two minutes where measured).
pub(crate) fn power(power: Power<'_>) -> String {
    use super::cards::watts;
    match power {
        Power::NotMeasured => {
            gettextrs::gettext("Not measured: no power sensor, and no derived power set up")
        }
        Power::Derived(value, inputs) => gettext_f(
            "{power}, derived: {inputs}",
            &[("power", &watts(value)), ("inputs", inputs)],
        ),
        Power::Sensor(value, sensor) => gettext_f(
            "{power}, {sensor}",
            &[("power", &watts(value)), ("sensor", sensor)],
        ),
        Power::Limit(limit) => gettext_f(
            "Not measured. The limit is {limit}",
            &[("limit", &watts(limit))],
        ),
        Power::Limits(first, then) => gettext_f(
            "Not measured. Limits {first}, then {then}",
            &[("first", &watts(first)), ("then", &watts(then))],
        ),
    }
}

/// How "Settling" tells it (ui.md 2263 to 2266).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Settling<'sensor> {
    /// The slowest sensor, by its user's name, settled after this long.
    Slowest(&'sensor str, Duration),
    /// The package temperature settled; `unthrottled` when the counters stayed at 0.
    Package(Duration, bool),
    /// It settled after this long.
    After(Duration),
    /// It reached its maximum time first.
    NotWithin(Duration),
}

/// "Settling".
pub(crate) fn settling(settling: Settling<'_>) -> String {
    match settling {
        Settling::Slowest(sensor, after) => gettext_f(
            "The slowest sensor, {sensor}, settled after {duration}.",
            &[("sensor", sensor), ("duration", &format::duration(after))],
        ),
        Settling::Package(after, unthrottled) => {
            let settled = gettext_f(
                "The package temperature settled after {duration}.",
                &[("duration", &format::duration(after))],
            );
            if unthrottled {
                gettext_f(
                    "{settled} The throttle counters stayed at 0.",
                    &[("settled", &settled)],
                )
            } else {
                settled
            }
        }
        Settling::After(after) => gettext_f(
            "Settled after {duration}.",
            &[("duration", &format::duration(after))],
        ),
        Settling::NotWithin(maximum) => gettext_f(
            "Did not settle within {maximum} min",
            &[("maximum", &minutes(maximum))],
        ),
    }
}

/// A row of another sensor: "Water In (Motherboard) settled at", or "… at the end" when it did not
/// settle.
pub(crate) fn sensor_row(sensor: &str, device: &str, settled: bool) -> String {
    let args = [("sensor", sensor), ("device", device)];
    if settled {
        gettext_f("{sensor} ({device}) settled at", &args)
    } else {
        gettext_f("{sensor} ({device}) at the end", &args)
    }
}

/// Several sensors of one name on as many devices of one kind, in the place of a sensor's name:
/// "temp1 × 4", as in "Memory modules (temp1 × 4) settled at".
pub(crate) fn group(sensor: &str, count: usize) -> String {
    gettext_f(
        "{sensor} × {count}",
        &[("sensor", sensor), ("count", &count.to_string())],
    )
}

/// A row's value for several sensors: "45.2 °C to 47.6 °C".
pub(crate) fn range(low: &str, high: &str) -> String {
    gettext_f("{low} to {high}", &[("low", low), ("high", high)])
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: u64 = 60;

    #[test]
    fn heading_limits_and_tags() {
        // ui.md 2223 to 2235.
        assert_eq!(
            heading(),
            [
                "What Holds This Processor Back",
                "Under full load a processor reaches one of three limits within seconds, so the result names the limit, not a maximum temperature."
            ]
        );
        let cards: Vec<[String; 2]> = LIMITS.into_iter().map(limit).collect();
        assert_eq!(
            cards,
            [
                [
                    "Limited by Temperature",
                    "At its temperature limit, lowering its clock to stay there. Better cooling would make it faster."
                ],
                [
                    "Limited by Power",
                    "The clock drops to stay within a power limit; the temperature stays below its limit. Typical for laptops."
                ],
                [
                    "Limited by Clock",
                    "At its highest all-core clock, and cool. The cooling holds nothing back."
                ],
            ]
        );
        assert_eq!(tag(false), "This machine");
        assert_eq!(tag(true), "This machine · inferred");
    }

    #[test]
    fn paragraphs() {
        // ui.md 2236 to 2243, in both units.
        let celsius = TemperatureUnit::Celsius;
        assert_eq!(
            paragraph(Paragraph::Temperature { at: 90_200 }, celsius),
            "The processor sits at 90.2 °C and lowers its clock to stay there. Better cooling would make it faster."
        );
        assert_eq!(
            paragraph(
                Paragraph::Power {
                    limit: 45_000_000,
                    settled: 72_000,
                    maximum: 100_000
                },
                celsius
            ),
            "The clock dropped at once to stay within the configured 45 W limit. The temperature settled at 72.0 °C, well below its limit of 100 °C. Typical for laptops."
        );
        assert_eq!(
            paragraph(
                Paragraph::TwoPowerLimits {
                    first: (25_000_000, 92_000),
                    then: (15_000_000, 77_000),
                    maximum: 100_000
                },
                celsius
            ),
            "Two power limits: 25 W for the first half minute, with the processor at 92 °C, then 15 W at a steady 77 °C. The temperature never reached its limit of 100 °C."
        );
        assert_eq!(
            paragraph(
                Paragraph::Clock {
                    at: 71_000,
                    several: true
                },
                celsius
            ),
            "Both processors run at their highest all-core clock and stay cool, at 71 °C. The cooling is not what limits them."
        );
        assert_eq!(
            paragraph(
                Paragraph::Clock {
                    at: 71_000,
                    several: false
                },
                TemperatureUnit::Fahrenheit
            ),
            "The processor runs at its highest all-core clock and stays cool, at 160 °F. The cooling is not what limits it."
        );
    }

    #[test]
    fn notes_and_rows() {
        // ui.md 2244 to 2278.
        let twenty = Duration::from_secs(20 * MIN);
        assert_eq!(
            not_settled_note(twenty),
            "Did not settle within 20 min. The limit above is the one the processor reached in that time; the values below are those at the end."
        );
        assert_eq!(
            inferred_note(90_200, 4_050_000, 3_700_000, TemperatureUnit::Celsius),
            "Inferred from behaviour: this processor does not report its temperature limit. The temperature stopped rising at 90.2 °C while the clock fell from 4.05 to 3.70 GHz."
        );
        assert_eq!(
            rows(),
            [
                "Sustained clock",
                "Highest all-core clock seen",
                "Power",
                "Settling"
            ]
        );
        assert_eq!(sustained(3_700_000), "3.70 GHz");
        assert_eq!(
            sustained_kinds(2_800_000, 2_000_000),
            "2.80 GHz performance, 2.00 GHz efficiency"
        );
        assert_eq!(sustained_range(2_400_000, 2_700_000), "2.40 to 2.70 GHz");
        assert_eq!(
            highest(4_050_000, Duration::from_secs(12)),
            "4.05 GHz, 12 s into the run"
        );
        assert_eq!(
            power(Power::NotMeasured),
            "Not measured: no power sensor, and no derived power set up"
        );
        assert_eq!(
            power(Power::Derived(
                162_000_000,
                "CPU VRM Output Current (curr1) × CPU Core Voltage (in0)"
            )),
            "162 W, derived: CPU VRM Output Current (curr1) × CPU Core Voltage (in0)"
        );
        assert_eq!(
            power(Power::Sensor(140_000_000, "Processors")),
            "140 W, Processors"
        );
        assert_eq!(
            power(Power::Limit(45_000_000)),
            "Not measured. The limit is 45 W"
        );
        assert_eq!(
            power(Power::Limits(25_000_000, 15_000_000)),
            "Not measured. Limits 25 W, then 15 W"
        );
        assert_eq!(
            settling(Settling::Slowest("Water In", Duration::from_secs(26 * MIN))),
            "The slowest sensor, Water In, settled after 26 min."
        );
        assert_eq!(
            settling(Settling::Package(Duration::from_secs(7 * MIN), true)),
            "The package temperature settled after 7 min. The throttle counters stayed at 0."
        );
        assert_eq!(
            settling(Settling::After(Duration::from_secs(10 * MIN))),
            "Settled after 10 min."
        );
        assert_eq!(
            settling(Settling::NotWithin(twenty)),
            "Did not settle within 20 min"
        );
        assert_eq!(
            sensor_row("Water In", "Motherboard", true),
            "Water In (Motherboard) settled at"
        );
        assert_eq!(
            sensor_row("Water In", "Motherboard", false),
            "Water In (Motherboard) at the end"
        );
        assert_eq!(range("45.2 °C", "47.6 °C"), "45.2 °C to 47.6 °C");
        assert_eq!(group("temp1", 4), "temp1 × 4");
        assert_eq!(
            paragraph(
                Paragraph::PowerUnreported { settled: 81_500 },
                TemperatureUnit::Celsius
            ),
            "The clock stays below its highest to keep within a power limit, with the temperature settled at 81.5 °C, below its limit."
        );
    }
}
