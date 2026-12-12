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

//! The graph card (ui.md 1991 to 2064): its bar, the panels' titles, lines and notes, the scale
//! labels, the limit line, the phases, the marks, the time axis, the readout and the caption.

use std::time::Duration;

use engine::safety::{Limit, LimitSource};

use super::{clock_time, temperature};
use crate::{
    i18n::gettext_f,
    words::format::{self, TemperatureUnit},
};

/// The card's heading.
pub(crate) fn heading() -> String {
    gettextrs::gettext("Over Time")
}

/// The card's accessible label.
pub(crate) fn card() -> String {
    gettextrs::gettext("Over time")
}

/// The button that makes the view follow the run again.
pub(crate) fn back_to_now() -> String {
    gettextrs::gettext("Back to Now")
}

/// The accessible label of the range switch.
pub(crate) fn range_switch() -> String {
    gettextrs::gettext("Time shown")
}

/// The accessible label of the drawing.
pub(crate) fn drawing() -> String {
    gettextrs::gettext("Temperature, clock and power over the run")
}

/// The label of the overview strip.
pub(crate) fn strip() -> String {
    gettextrs::gettext("Run")
}

/// The time a graph shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Range {
    /// The whole run, the default.
    #[default]
    WholeRun,
    /// The last hour.
    LastHour,
    /// The last five minutes.
    FiveMinutes,
}

/// From this length of a run on, "Last Hour" is offered.
const LAST_HOUR_AFTER: Duration = Duration::from_mins(65);

/// From this length of a run on, "5 Minutes" is offered.
const FIVE_MINUTES_AFTER: Duration = Duration::from_mins(7);

/// The ranges a run of `length` offers, in order (ui.md 2001 to 2002).
pub(crate) fn ranges(length: Duration) -> Vec<Range> {
    let mut ranges = vec![Range::WholeRun];
    if length > LAST_HOUR_AFTER {
        ranges.push(Range::LastHour);
    }
    if length > FIVE_MINUTES_AFTER {
        ranges.push(Range::FiveMinutes);
    }
    ranges
}

/// A range's choice.
pub(crate) fn range(range: Range) -> String {
    match range {
        Range::WholeRun => gettextrs::gettext("Whole Run"),
        Range::LastHour => gettextrs::gettext("Last Hour"),
        Range::FiveMinutes => gettextrs::gettext("5 Minutes"),
    }
}

/// The temperature panel's title: "Temperature · Tctl", or "Temperature" without a sensor.
pub(crate) fn temperature_title(sensor: Option<&str>) -> String {
    match sensor {
        Some(sensor) => gettext_f("Temperature · {sensor}", &[("sensor", sensor)]),
        None => gettextrs::gettext("Temperature"),
    }
}

/// The note of the temperature panel without a sensor.
pub(crate) fn no_temperature() -> String {
    gettextrs::gettext("This machine has no temperature sensor")
}

/// The clock panel's title: by the kinds of cores, or "Clock" without clock information.
pub(crate) fn clock_title(kinds: Option<ClockLines>) -> String {
    match kinds {
        Some(ClockLines::MeanAndHighest) => {
            gettextrs::gettext("Clock · mean, and highest (dashed)")
        }
        Some(ClockLines::PerformanceAndEfficiency) => {
            gettextrs::gettext("Clock · performance and efficiency cores")
        }
        None => gettextrs::gettext("Clock"),
    }
}

/// The lines of the clock panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClockLines {
    /// One kind of core: the mean and, dashed, the highest.
    MeanAndHighest,
    /// Two kinds: the mean of each.
    PerformanceAndEfficiency,
}

/// The names of the clock panel's two lines.
pub(crate) fn clock_lines(lines: ClockLines) -> [String; 2] {
    match lines {
        ClockLines::MeanAndHighest => [
            gettextrs::gettext("Mean clock"),
            gettextrs::gettext("Highest clock"),
        ],
        ClockLines::PerformanceAndEfficiency => [
            gettextrs::gettext("Performance cores, mean"),
            gettextrs::gettext("Efficiency cores, mean"),
        ],
    }
}

/// The note of the clock panel without clock information.
pub(crate) fn no_clock() -> String {
    gettextrs::gettext("This machine exposes no clock information")
}

/// The power panel's title: "Power · Processors", "Power · derived", or "Power".
pub(crate) fn power_title(power: Power<'_>) -> String {
    match power {
        Power::Sensor(sensor) => gettext_f("Power · {sensor}", &[("sensor", sensor)]),
        Power::Derived => gettextrs::gettext("Power · derived"),
        Power::NotMeasured { .. } => gettextrs::gettext("Power"),
    }
}

/// What the power panel draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Power<'sensor> {
    /// A real power sensor, by name: its line is named after it.
    Sensor(&'sensor str),
    /// Derived power.
    Derived,
    /// Nothing; `derivable` where derived power could be set up.
    NotMeasured {
        /// The board has a usable current and voltage sensor.
        derivable: bool,
    },
}

/// The name of the derived power line.
pub(crate) fn derived_line() -> String {
    gettextrs::gettext("Derived power")
}

/// The note of the power panel without power.
pub(crate) fn no_power(derivable: bool) -> String {
    if derivable {
        gettextrs::gettext("Not measured: no power sensor, and no derived power set up")
    } else {
        gettextrs::gettext("Not measured on this machine")
    }
}

/// A pinned sensor's panel title: "Water In · Motherboard".
pub(crate) fn pinned_title(sensor: &str, device: &str) -> String {
    gettext_f(
        "{sensor} · {device}",
        &[("sensor", sensor), ("device", device)],
    )
}

/// The note of a pinned sensor without a value.
pub(crate) fn no_sensor_value() -> String {
    gettextrs::gettext("This sensor has no value right now")
}

/// The note of a panel with no value in the time shown.
pub(crate) fn no_value_in_time() -> String {
    gettextrs::gettext("No value in this time")
}

/// A clock scale label: "0 GHz", "4 GHz", "3.5 GHz".
pub(crate) fn ghz_scale(khz: u64) -> String {
    let places = usize::from(!khz.is_multiple_of(1_000_000));
    #[expect(
        clippy::cast_precision_loss,
        reason = "a scale label is shown to a tenth of a GHz, far coarser than the loss"
    )]
    let ghz = khz as f64 / 1_000_000.0;
    gettext_f("{value} GHz", &[("value", &format::decimal(ghz, places))])
}

/// A clock in the readout: "3.7 GHz".
pub(crate) fn ghz_value(khz: u64) -> String {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a readout clock is shown to a tenth of a GHz, far coarser than the loss"
    )]
    let ghz = khz as f64 / 1_000_000.0;
    gettext_f("{value} GHz", &[("value", &format::decimal(ghz, 1))])
}

/// A voltage scale label: "1.25 V".
pub(crate) fn volts_scale(millivolts: i64) -> String {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a scale label is shown to a hundredth of a volt, far coarser than the loss"
    )]
    let volts = millivolts as f64 / 1000.0;
    gettext_f("{value} V", &[("value", &format::decimal(volts, 2))])
}

/// A current scale label: "140 A".
pub(crate) fn amperes_scale(amperes: u64) -> String {
    gettext_f("{value} A", &[("value", &format::integer(amperes))])
}

/// A fan's scale label: "2,200 RPM".
pub(crate) fn rpm_scale(rpm: u64) -> String {
    super::cards::rpm(rpm)
}

/// A power scale label: "0 W".
pub(crate) fn watts_scale(watts: u64) -> String {
    gettext_f("{value} W", &[("value", &format::integer(watts))])
}

/// The label of the limit line: "Limit 100.0 °C" or "Stop at 95.0 °C".
pub(crate) fn limit_line(limit: Limit, unit: TemperatureUnit) -> String {
    let value = temperature(limit.millidegrees, unit);
    match limit.source {
        LimitSource::Reported => gettext_f("Limit {temperature}", &[("temperature", &value)]),
        LimitSource::User => gettext_f("Stop at {temperature}", &[("temperature", &value)]),
    }
}

/// A Core by Core turn's band: "C7".
pub(crate) fn turn_band(core: u32) -> String {
    gettext_f(
        // Translators: the band of a core's turn in the graph, "C" for core.
        "C{n}",
        &[("n", &core.to_string())],
    )
}

/// A memory round's band, from 1: "R2".
pub(crate) fn round_band(round: u64) -> String {
    gettext_f(
        // Translators: the band of a memory round in the graph, "R" for round.
        "R{n}",
        &[("n", &round.to_string())],
    )
}

/// An error mark's tooltip: "CPU 19 (core 3): wrong result, at 0:41:12".
pub(crate) fn error_mark(short: &str, at: Duration) -> String {
    gettext_f(
        "{error}, at {time}",
        &[("error", short), ("time", &clock_time(at))],
    )
}

/// A throttling mark's tooltip: "The processor throttled for 14 s".
pub(crate) fn throttled(time: Duration) -> String {
    gettext_f(
        "The processor throttled for {duration}",
        &[("duration", &format::duration(time))],
    )
}

/// Below this length of a run, the time axis reads "M:SS"; from it, "H:MM" (ui.md 2050).
const HOURS_FROM: Duration = Duration::from_hours(2);

/// A label of the time axis: "41:12" in a run shorter than two hours, else "2:05".
pub(crate) fn axis(at: Duration, length: Duration) -> String {
    let secs = at.as_secs();
    if length < HOURS_FROM {
        format!("{}:{:02}", secs / 60, secs % 60)
    } else {
        format!("{}:{:02}", secs / 3600, secs / 60 % 60)
    }
}

/// The readout's title: "At 0:41:12".
pub(crate) fn readout(at: Duration) -> String {
    gettext_f("At {time}", &[("time", &clock_time(at))])
}

/// The readout's placeholder for a line without a value.
pub(crate) fn no_value() -> String {
    gettextrs::gettext("No value")
}

/// The kinds of mark a graph has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Marks {
    /// An error mark.
    pub(crate) errors: bool,
    /// A throttling mark.
    pub(crate) throttling: bool,
}

/// The caption under the graph (ui.md 2060 to 2063).
pub(crate) fn caption(derived: Option<&str>, strip: bool, marks: Marks) -> String {
    let mut caption = String::new();
    if let Some(inputs) = derived {
        caption.push_str(&gettext_f(
            "Derived power: {inputs}. ",
            &[("inputs", inputs)],
        ));
    }
    if strip {
        caption.push_str(&gettextrs::gettext(
            "The strip above shows the whole run: click it to move the view. ",
        ));
    }
    let kinds = match (marks.errors, marks.throttling) {
        (true, true) => Some(gettextrs::gettext("errors and throttling")),
        (true, false) => Some(gettextrs::gettext("errors")),
        (false, true) => Some(gettextrs::gettext("throttling")),
        (false, false) => None,
    };
    if let Some(kinds) = kinds {
        caption.push_str(&gettext_f(
            "Marks at the top: {kinds}. ",
            &[("kinds", &kinds)],
        ));
    }
    caption.push_str(&gettextrs::gettext(
        "Point at the graph for the values at a moment.",
    ));
    caption
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: u64 = 60;

    #[test]
    fn the_bar() {
        // ui.md 1993 to 2010.
        assert_eq!(heading(), "Over Time");
        assert_eq!(card(), "Over time");
        assert_eq!(back_to_now(), "Back to Now");
        assert_eq!(range_switch(), "Time shown");
        assert_eq!(drawing(), "Temperature, clock and power over the run");
        assert_eq!(strip(), "Run");
        assert_eq!(ranges(Duration::from_secs(7 * MIN)), [Range::WholeRun]);
        assert_eq!(
            ranges(Duration::from_secs(7 * MIN + 1)),
            [Range::WholeRun, Range::FiveMinutes]
        );
        assert_eq!(
            ranges(Duration::from_secs(65 * MIN + 1)),
            [Range::WholeRun, Range::LastHour, Range::FiveMinutes]
        );
        let words: Vec<String> = [Range::WholeRun, Range::LastHour, Range::FiveMinutes]
            .into_iter()
            .map(range)
            .collect();
        assert_eq!(words, ["Whole Run", "Last Hour", "5 Minutes"]);
    }

    #[test]
    fn panels() {
        // ui.md 2012 to 2034.
        assert_eq!(temperature_title(Some("Tctl")), "Temperature · Tctl");
        assert_eq!(temperature_title(None), "Temperature");
        assert_eq!(no_temperature(), "This machine has no temperature sensor");
        assert_eq!(
            clock_title(Some(ClockLines::MeanAndHighest)),
            "Clock · mean, and highest (dashed)"
        );
        assert_eq!(
            clock_title(Some(ClockLines::PerformanceAndEfficiency)),
            "Clock · performance and efficiency cores"
        );
        assert_eq!(clock_title(None), "Clock");
        assert_eq!(
            clock_lines(ClockLines::MeanAndHighest),
            ["Mean clock", "Highest clock"]
        );
        assert_eq!(
            clock_lines(ClockLines::PerformanceAndEfficiency),
            ["Performance cores, mean", "Efficiency cores, mean"]
        );
        assert_eq!(no_clock(), "This machine exposes no clock information");
        assert_eq!(
            power_title(Power::Sensor("Processors")),
            "Power · Processors"
        );
        assert_eq!(power_title(Power::Derived), "Power · derived");
        assert_eq!(power_title(Power::NotMeasured { derivable: true }), "Power");
        assert_eq!(derived_line(), "Derived power");
        assert_eq!(
            no_power(true),
            "Not measured: no power sensor, and no derived power set up"
        );
        assert_eq!(no_power(false), "Not measured on this machine");
        assert_eq!(
            pinned_title("Water In", "Motherboard"),
            "Water In · Motherboard"
        );
        assert_eq!(no_sensor_value(), "This sensor has no value right now");
        assert_eq!(no_value_in_time(), "No value in this time");
        assert_eq!(ghz_scale(0), "0 GHz");
        assert_eq!(ghz_scale(3_500_000), "3.5 GHz");
        assert_eq!(ghz_value(3_712_000), "3.7 GHz");
        assert_eq!(volts_scale(1250), "1.25 V");
        assert_eq!(amperes_scale(140), "140 A");
        assert_eq!(watts_scale(0), "0 W");
    }

    #[test]
    fn limit_phases_marks_axis_readout_caption() {
        // ui.md 2036 to 2063.
        let user = Limit {
            millidegrees: 95_000,
            source: LimitSource::User,
        };
        assert_eq!(
            limit_line(user, TemperatureUnit::Celsius),
            "Stop at 95.0 °C"
        );
        let reported = Limit {
            millidegrees: 100_000,
            source: LimitSource::Reported,
        };
        assert_eq!(
            limit_line(reported, TemperatureUnit::Fahrenheit),
            "Limit 212.0 °F"
        );
        assert_eq!(turn_band(7), "C7");
        assert_eq!(round_band(2), "R2");
        assert_eq!(
            error_mark(
                "CPU 19 (core 3): wrong result",
                Duration::from_secs(41 * MIN + 12)
            ),
            "CPU 19 (core 3): wrong result, at 0:41:12"
        );
        assert_eq!(
            throttled(Duration::from_secs(14)),
            "The processor throttled for 14 s"
        );
        let hour = Duration::from_secs(60 * MIN);
        assert_eq!(axis(Duration::from_secs(41 * MIN + 12), hour), "41:12");
        assert_eq!(axis(Duration::from_secs(125 * MIN + 30), 3 * hour), "2:05");
        assert_eq!(readout(Duration::from_secs(41 * MIN + 12)), "At 0:41:12");
        assert_eq!(no_value(), "No value");
        let none = Marks {
            errors: false,
            throttling: false,
        };
        assert_eq!(
            caption(None, false, none),
            "Point at the graph for the values at a moment."
        );
        assert_eq!(
            caption(
                Some("curr1 × in0"),
                true,
                Marks {
                    errors: true,
                    throttling: true
                }
            ),
            "Derived power: curr1 × in0. The strip above shows the whole run: click it to move the view. Marks at the top: errors and throttling. Point at the graph for the values at a moment."
        );
        assert_eq!(
            caption(
                None,
                false,
                Marks {
                    errors: false,
                    throttling: true
                }
            ),
            "Marks at the top: throttling. Point at the graph for the values at a moment."
        );
    }
}
