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

//! The formats of ui.md's general rules 1 to 3: numbers, durations, estimates, dates,
//! temperatures, sizes, lists and ordinals, and the mark of a missing value.

use std::time::Duration;

use jiff::{Timestamp, ZonedDateTime, civil::Weekday};

use crate::i18n::{gettext_f, ngettext_f};

/// What stands for a value the machine or the record does not have.
pub(crate) const MISSING: &str = "—";

/// `value`, or [`MISSING`] when there is none.
pub(crate) fn or_missing(value: Option<String>) -> String {
    value.unwrap_or_else(|| MISSING.to_owned())
}

/// The symbol of degrees Celsius.
const CELSIUS: &str = "°C";
/// The symbol of degrees Fahrenheit.
const FAHRENHEIT: &str = "°F";

/// The unit temperatures are shown in (rule 2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TemperatureUnit {
    /// Degrees Celsius, the default.
    #[default]
    Celsius,
    /// Degrees Fahrenheit.
    Fahrenheit,
}

impl TemperatureUnit {
    /// A temperature in this unit, in degrees Celsius.
    pub(crate) fn to_celsius(self, value: f64) -> f64 {
        match self {
            Self::Celsius => value,
            Self::Fahrenheit => (value - 32.0) * 5.0 / 9.0,
        }
    }

    /// A temperature in degrees Celsius, in this unit.
    pub(crate) fn convert(self, celsius: f64) -> f64 {
        match self {
            Self::Celsius => celsius,
            Self::Fahrenheit => celsius * 9.0 / 5.0 + 32.0,
        }
    }

    /// The unit's symbol.
    pub(crate) fn symbol(self) -> String {
        match self {
            Self::Celsius => CELSIUS.to_owned(),
            Self::Fahrenheit => FAHRENHEIT.to_owned(),
        }
    }
}

/// The decimal separator of the language.
fn decimal_separator() -> String {
    // Translators: the decimal separator, as in "73.5 °C"; "," in many languages.
    gettextrs::pgettext("decimal separator", ".")
}

/// The separator between groups of three digits of the language (rule 2).
fn grouping_separator() -> String {
    // Translators: the separator between groups of three digits, as in "1,200 RPM"; "." or a
    // narrow space in many languages.
    gettextrs::pgettext("digit grouping", ",")
}

/// `value` with the digits grouped by three (rule 2).
pub(crate) fn integer(value: u64) -> String {
    let digits = value.to_string();
    let separator = grouping_separator();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 * separator.len());
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push_str(&separator);
        }
        out.push(digit);
    }
    out
}

/// `value` rounded to `places` decimals, with the language's separators.
pub(crate) fn decimal(value: f64, places: usize) -> String {
    let written = format!("{value:.places$}");
    let (sign, unsigned) = written
        .strip_prefix('-')
        .map_or(("", written.as_str()), |rest| ("-", rest));
    let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    let whole = whole
        .parse::<u64>()
        .map_or_else(|_| whole.to_owned(), integer);
    if fraction.is_empty() {
        format!("{sign}{whole}")
    } else {
        format!("{sign}{whole}{}{fraction}", decimal_separator())
    }
}

/// A temperature with one decimal and the unit: "73.5 °C" (rule 2).
pub(crate) fn temperature(celsius: f64, unit: TemperatureUnit) -> String {
    gettext_f(
        // Translators: a temperature; {value} is the number, {unit} "°C" or "°F".
        "{value} {unit}",
        &[
            ("value", &decimal(unit.convert(celsius), 1)),
            ("unit", &unit.symbol()),
        ],
    )
}

/// A temperature in whole degrees, as the spin rows show it: "100 °C".
pub(crate) fn temperature_whole(celsius: f64, unit: TemperatureUnit) -> String {
    gettext_f(
        "{value} {unit}",
        &[
            ("value", &decimal(unit.convert(celsius), 0)),
            ("unit", &unit.symbol()),
        ],
    )
}

/// Bytes per GiB.
const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

/// A size in GiB, with one decimal below 100 GiB and none from there: "34.2 GiB", "241 GiB".
pub(crate) fn size(bytes: u64) -> String {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a size is shown to a tenth of a GiB, far coarser than the precision lost"
    )]
    let gib = bytes as f64 / GIB;
    // Decided on the rounded value, so 99.96 GiB reads "100 GiB", not "100.0 GiB".
    let places = usize::from((gib * 10.0).round() / 10.0 < 100.0);
    gettext_f(
        // Translators: a size; {value} is the number of gibibytes.
        "{value} GiB",
        &[("value", &decimal(gib, places))],
    )
}

/// The whole seconds of `duration`, rounded to the nearest.
fn rounded_secs(duration: Duration) -> u64 {
    duration.as_secs() + u64::from(duration.subsec_nanos() >= 500_000_000)
}

/// A duration in the one format of rule 3: "45 s", "12 min", "12 min 05 s", "1 h", "1 h 05 min".
/// From one hour it is rounded to the nearest minute.
pub(crate) fn duration(duration: Duration) -> String {
    let secs = rounded_secs(duration);
    if secs < 60 {
        return gettext_f(
            // Translators: a duration below a minute.
            "{seconds} s",
            &[("seconds", &secs.to_string())],
        );
    }
    if secs < 3600 {
        let (minutes, seconds) = (secs / 60, secs % 60);
        return if seconds == 0 {
            gettext_f(
                // Translators: a duration in whole minutes.
                "{minutes} min",
                &[("minutes", &minutes.to_string())],
            )
        } else {
            gettext_f(
                // Translators: a duration in minutes and seconds; {seconds} has two digits.
                "{minutes} min {seconds} s",
                &[
                    ("minutes", &minutes.to_string()),
                    ("seconds", &format!("{seconds:02}")),
                ],
            )
        };
    }
    let minutes = (secs + 30) / 60;
    let (hours, minutes) = (minutes / 60, minutes % 60);
    if minutes == 0 {
        gettext_f(
            // Translators: a duration in whole hours.
            "{hours} h",
            &[("hours", &integer(hours))],
        )
    } else {
        gettext_f(
            // Translators: a duration in hours and minutes; {minutes} has two digits.
            "{hours} h {minutes} min",
            &[
                ("hours", &integer(hours)),
                ("minutes", &format!("{minutes:02}")),
            ],
        )
    }
}

/// An estimate: the duration rounded to whole minutes, at least one (rule 3): "12 min".
pub(crate) fn estimate(expected: Duration) -> String {
    let minutes = ((rounded_secs(expected) + 30) / 60).max(1);
    duration(Duration::from_secs(minutes * 60))
}

/// "about {estimate}", as a subtitle continues: "about 12 min".
pub(crate) fn about(expected: Duration) -> String {
    gettext_f(
        // Translators: an estimate inside a sentence, as in "Built in · All Cores · about 12 min".
        "about {estimate}",
        &[("estimate", &estimate(expected))],
    )
}

/// How a relative date starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DateCase {
    /// "Today 14:05", as a value on its own.
    Alone,
    /// "today 14:05", inside a sentence (ui.md 1007 to 1008).
    InSentence,
}

/// A date on the screen, relative to `now` and in its zone: "Today 14:05", "Yesterday 09:12",
/// otherwise "Mon 1 Dec 14:05" (ui.md 964 to 965). Shared text and exports carry the year instead
/// (rule 3).
pub(crate) fn date(at: Timestamp, now: &ZonedDateTime, case: DateCase) -> String {
    let at = at.to_zoned_datetime(now.time_zone().clone());
    let time = format!("{:02}:{:02}", at.hour(), at.minute());
    let today = now.date();
    if at.date() == today {
        return match case {
            // Translators: a date; {time} is "14:05".
            DateCase::Alone => gettext_f("Today {time}", &[("time", &time)]),
            // Translators: a date inside a sentence, as in "Last run: passed, today 14:05".
            DateCase::InSentence => gettext_f("today {time}", &[("time", &time)]),
        };
    }
    if today
        .yesterday()
        .is_ok_and(|yesterday| at.date() == yesterday)
    {
        return match case {
            // Translators: a date; {time} is "09:12".
            DateCase::Alone => gettext_f("Yesterday {time}", &[("time", &time)]),
            // Translators: a date inside a sentence, as in "Last run: failed, yesterday 09:12".
            DateCase::InSentence => gettext_f("yesterday {time}", &[("time", &time)]),
        };
    }
    gettext_f(
        // Translators: a date, as in "Mon 1 Dec 14:05"; {weekday} and {month} are abbreviated.
        "{weekday} {day} {month} {time}",
        &[
            ("weekday", &weekday(at.weekday())),
            ("day", &at.day().to_string()),
            ("month", &month(at.month())),
            ("time", &time),
        ],
    )
}

/// A date in shared text and exports, absolute and with the year (rule 3), in `zone`: "Mon 30 Nov
/// 2026, 19:49".
pub(crate) fn absolute_date(at: Timestamp, zone: &jiff::tz::TimeZone) -> String {
    let at = at.to_zoned_datetime(zone.clone());
    gettext_f(
        // Translators: a date with its year, as in "Mon 30 Nov 2026, 19:49"; {weekday} and {month}
        // are abbreviated.
        "{weekday} {day} {month} {year}, {time}",
        &[
            ("weekday", &weekday(at.weekday())),
            ("day", &at.day().to_string()),
            ("month", &month(at.month())),
            ("year", &at.year().to_string()),
            ("time", &format!("{:02}:{:02}", at.hour(), at.minute())),
        ],
    )
}

/// The abbreviated name of a day of the week.
fn weekday(day: Weekday) -> String {
    match day {
        Weekday::Monday => gettextrs::pgettext("weekday", "Mon"),
        Weekday::Tuesday => gettextrs::pgettext("weekday", "Tue"),
        Weekday::Wednesday => gettextrs::pgettext("weekday", "Wed"),
        Weekday::Thursday => gettextrs::pgettext("weekday", "Thu"),
        Weekday::Friday => gettextrs::pgettext("weekday", "Fri"),
        Weekday::Saturday => gettextrs::pgettext("weekday", "Sat"),
        Weekday::Sunday => gettextrs::pgettext("weekday", "Sun"),
    }
}

/// The abbreviated name of a month, from 1 to 12 as jiff counts them; any other number is December.
fn month(number: i8) -> String {
    match number {
        1 => gettextrs::pgettext("month", "Jan"),
        2 => gettextrs::pgettext("month", "Feb"),
        3 => gettextrs::pgettext("month", "Mar"),
        4 => gettextrs::pgettext("month", "Apr"),
        5 => gettextrs::pgettext("month", "May"),
        6 => gettextrs::pgettext("month", "Jun"),
        7 => gettextrs::pgettext("month", "Jul"),
        8 => gettextrs::pgettext("month", "Aug"),
        9 => gettextrs::pgettext("month", "Sep"),
        10 => gettextrs::pgettext("month", "Oct"),
        11 => gettextrs::pgettext("month", "Nov"),
        _ => gettextrs::pgettext("month", "Dec"),
    }
}

/// Items joined as a sentence lists them: "1", "1 and 3", "1, 3 and 5".
pub(crate) fn list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [only] => only.clone(),
        [init @ .., last] => {
            let mut joined = init[0].clone();
            for item in &init[1..] {
                joined = gettext_f(
                    // Translators: a list continues, as in "1, 3"; the last item uses "and".
                    "{list}, {item}",
                    &[("list", &joined), ("item", item)],
                );
            }
            gettext_f(
                // Translators: the last item of a list, as in "1, 3 and 5".
                "{list} and {last}",
                &[("list", &joined), ("last", last)],
            )
        }
    }
}

/// The numbers as a list of words.
pub(crate) fn numbers(numbers: &[u32]) -> String {
    let items: Vec<String> = numbers.iter().map(ToString::to_string).collect();
    list(&items)
}

/// Cores by number: "Core 3", "Cores 3 and 5", "Cores 1, 3 and 5".
pub(crate) fn cores(core_numbers: &[u32]) -> String {
    ngettext_f(
        "Core {list}",
        "Cores {list}",
        core_numbers.len() as u64,
        &[("list", &numbers(core_numbers))],
    )
}

/// Logical CPUs by number: "CPU 7", "CPUs 7 and 23".
pub(crate) fn cpus(cpu_numbers: &[u32]) -> String {
    ngettext_f(
        "CPU {list}",
        "CPUs {list}",
        cpu_numbers.len() as u64,
        &[("list", &numbers(cpu_numbers))],
    )
}

/// An ordinal number: "1st", "2nd", "3rd", "4th", "11th", "21st".
pub(crate) fn ordinal(position: u32) -> String {
    let number = position.to_string();
    let args = [("n", number.as_str())];
    match (position % 10, position % 100) {
        (_, 11..=13) => gettext_f("{n}th", &args),
        // Translators: an ordinal number ending in 1 but not in 11: "1st", "21st".
        (1, _) => gettext_f("{n}st", &args),
        // Translators: an ordinal number ending in 2 but not in 12: "2nd", "22nd".
        (2, _) => gettext_f("{n}nd", &args),
        // Translators: an ordinal number ending in 3 but not in 13: "3rd", "23rd".
        (3, _) => gettext_f("{n}rd", &args),
        // Translators: any other ordinal number: "4th", "11th", "12th".
        _ => gettext_f("{n}th", &args),
    }
}

/// Where a pattern test runs in the order of the memory test: "Runs 1st" (ui.md 1319).
pub(crate) fn runs_at(position: u32) -> String {
    gettext_f(
        // Translators: {position} is an ordinal number, as in "Runs 1st".
        "Runs {position}",
        &[("position", &ordinal(position))],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    fn berlin(civil: &str) -> ZonedDateTime {
        format!("{civil}[Europe/Berlin]")
            .parse()
            .unwrap_or_else(|error| panic!("{civil}: {error}"))
    }

    fn instant(text: &str) -> Timestamp {
        text.parse()
            .unwrap_or_else(|error| panic!("{text}: {error}"))
    }

    #[test]
    fn durations_follow_rule_3() {
        // ui.md 77 to 78 (rule 3) and 1225 to 1228.
        assert_eq!(duration(secs(45)), "45 s");
        assert_eq!(duration(secs(12 * 60)), "12 min");
        assert_eq!(duration(secs(12 * 60 + 5)), "12 min 05 s");
        assert_eq!(duration(secs(3600)), "1 h");
        assert_eq!(duration(secs(3600 + 5 * 60)), "1 h 05 min");
        assert_eq!(duration(secs(7 * 60 + 48)), "7 min 48 s");
        assert_eq!(duration(secs(67)), "1 min 07 s");
        assert_eq!(duration(secs(2 * 3600 + 4 * 60)), "2 h 04 min");
        assert_eq!(duration(secs(3 * 3600 + 12 * 60)), "3 h 12 min");
    }

    #[test]
    fn durations_are_rounded() {
        assert_eq!(duration(Duration::from_millis(59_600)), "1 min");
        assert_eq!(duration(Duration::from_millis(1_400)), "1 s");
        // From one hour, to the nearest minute.
        assert_eq!(duration(secs(3600 + 29)), "1 h");
        assert_eq!(duration(secs(3600 + 30)), "1 h 01 min");
        assert_eq!(duration(Duration::from_millis(3_599_600)), "1 h");
        assert_eq!(duration(secs(100 * 3600)), "100 h");
    }

    #[test]
    fn estimates_are_whole_minutes() {
        // ui.md 78 to 79 (rule 3): "about 12 min", not "about 12 min 11 s".
        assert_eq!(estimate(secs(12 * 60 + 11)), "12 min");
        assert_eq!(about(secs(12 * 60 + 11)), "about 12 min");
        assert_eq!(estimate(secs(12 * 60 + 31)), "13 min");
        assert_eq!(estimate(secs(20)), "1 min");
        assert_eq!(estimate(secs(2 * 3600 + 4 * 60 + 20)), "2 h 04 min");
    }

    #[test]
    fn dates_are_relative_to_now_in_its_zone() {
        // ui.md 964 to 965 and the plan's "Today 14:05", "Yesterday 09:12", "Mon 1 Dec 14:05".
        let now = berlin("2025-12-03T10:00");
        let at = |civil: &str| berlin(civil).timestamp();
        assert_eq!(
            date(at("2025-12-03T14:05"), &now, DateCase::Alone),
            "Today 14:05"
        );
        assert_eq!(
            date(at("2025-12-02T09:12"), &now, DateCase::Alone),
            "Yesterday 09:12"
        );
        assert_eq!(
            date(at("2025-12-01T14:05"), &now, DateCase::Alone),
            "Mon 1 Dec 14:05"
        );
        assert_eq!(
            date(
                at("2026-11-25T13:51"),
                &berlin("2026-12-05T10:00"),
                DateCase::Alone
            ),
            "Wed 25 Nov 13:51"
        );
    }

    #[test]
    fn dates_inside_a_sentence_are_lower_case() {
        // ui.md 1007 to 1008.
        let now = berlin("2025-12-03T10:00");
        let at = |civil: &str| berlin(civil).timestamp();
        assert_eq!(
            date(at("2025-12-03T08:00"), &now, DateCase::InSentence),
            "today 08:00"
        );
        assert_eq!(
            date(at("2025-12-02T19:51"), &now, DateCase::InSentence),
            "yesterday 19:51"
        );
        assert_eq!(
            date(at("2025-11-30T19:51"), &now, DateCase::InSentence),
            "Sun 30 Nov 19:51"
        );
    }

    #[test]
    fn shared_dates_are_absolute_with_the_year() {
        // ui.md, "Shared formats", and rule 3: the same in any day, in the zone given.
        let zone = jiff::tz::TimeZone::get("Europe/Berlin").expect("the zone");
        assert_eq!(
            absolute_date(instant("2026-11-30T18:49Z"), &zone),
            "Mon 30 Nov 2026, 19:49"
        );
        assert_eq!(
            absolute_date(instant("2026-01-04T23:05Z"), &zone),
            "Mon 5 Jan 2026, 00:05"
        );
    }

    #[test]
    fn dates_change_at_local_midnight() {
        let now = berlin("2025-12-03T00:10");
        // 23:30 UTC on the 2nd is 00:30 in Berlin on the 3rd.
        assert_eq!(
            date(instant("2025-12-02T23:30Z"), &now, DateCase::Alone),
            "Today 00:30"
        );
        assert_eq!(
            date(instant("2025-12-02T22:59Z"), &now, DateCase::Alone),
            "Yesterday 23:59"
        );
    }

    #[test]
    fn dates_cross_a_daylight_saving_change() {
        // Berlin left summer time at 03:00 on Sunday 26 October 2025, back to 02:00.
        let now = berlin("2025-10-26T12:00");
        // 00:30 and 01:30 UTC are both 02:30 in Berlin: before and after the change.
        assert_eq!(
            date(instant("2025-10-26T00:30Z"), &now, DateCase::Alone),
            "Today 02:30"
        );
        assert_eq!(
            date(instant("2025-10-26T01:30Z"), &now, DateCase::Alone),
            "Today 02:30"
        );
        // 22:30 UTC on the 25th is 00:30 summer time on the 26th.
        assert_eq!(
            date(instant("2025-10-25T22:30Z"), &now, DateCase::Alone),
            "Today 00:30"
        );
        assert_eq!(
            date(instant("2025-10-25T21:30Z"), &now, DateCase::Alone),
            "Yesterday 23:30"
        );
        // A day later, the day before the change is two days back.
        let after = berlin("2025-10-27T09:00");
        assert_eq!(
            date(instant("2025-10-25T21:30Z"), &after, DateCase::Alone),
            "Sat 25 Oct 23:30"
        );
    }

    #[test]
    fn temperatures_have_one_decimal_and_the_unit() {
        // Rule 2 and ui.md 950 to 951.
        assert_eq!(temperature(73.5, TemperatureUnit::Celsius), "73.5 °C");
        assert_eq!(temperature(37.4, TemperatureUnit::Fahrenheit), "99.3 °F");
        assert_eq!(temperature_whole(100.0, TemperatureUnit::Celsius), "100 °C");
        assert_eq!(
            temperature_whole(100.0, TemperatureUnit::Fahrenheit),
            "212 °F"
        );
        assert_eq!(temperature(-5.25, TemperatureUnit::Celsius), "-5.2 °C");
    }

    #[test]
    fn sizes_have_one_decimal_below_100_gib() {
        // ui.md 1308 and 1162.
        let gib = 1024 * 1024 * 1024;
        assert_eq!(size(64 * gib), "64.0 GiB");
        assert_eq!(size(31 * gib / 10), "3.1 GiB");
        assert_eq!(size(241 * gib), "241 GiB");
        assert_eq!(size(gib * 9996 / 100), "100 GiB");
        assert_eq!(size(1024 * gib), "1,024 GiB");
    }

    #[test]
    fn numbers_are_grouped_by_three() {
        // Rule 2: "1,200 RPM".
        assert_eq!(integer(0), "0");
        assert_eq!(integer(999), "999");
        assert_eq!(integer(1200), "1,200");
        assert_eq!(integer(1_234_567), "1,234,567");
        assert_eq!(decimal(3374.0, 0), "3,374");
        assert_eq!(decimal(-1234.56, 1), "-1,234.6");
    }

    #[test]
    fn a_missing_value_is_a_dash() {
        assert_eq!(or_missing(None), "—");
        assert_eq!(or_missing(Some("4.68 GHz".to_owned())), "4.68 GHz");
        assert_eq!(MISSING, "—");
    }

    #[test]
    fn lists_of_cores_and_cpus() {
        assert_eq!(cores(&[3]), "Core 3");
        assert_eq!(cores(&[3, 5]), "Cores 3 and 5");
        assert_eq!(cores(&[1, 3, 5]), "Cores 1, 3 and 5");
        // ui.md 940 to 941.
        assert_eq!(cpus(&[7]), "CPU 7");
        assert_eq!(cpus(&[7, 23]), "CPUs 7 and 23");
        assert_eq!(list(&[]), "");
    }

    #[test]
    fn ordinals() {
        // ui.md 1319.
        assert_eq!(runs_at(1), "Runs 1st");
        assert_eq!(runs_at(2), "Runs 2nd");
        assert_eq!(runs_at(3), "Runs 3rd");
        assert_eq!(runs_at(4), "Runs 4th");
        for (position, written) in [
            (11, "11th"),
            (12, "12th"),
            (13, "13th"),
            (21, "21st"),
            (22, "22nd"),
            (101, "101st"),
            (111, "111th"),
        ] {
            assert_eq!(ordinal(position), written);
        }
    }
}
