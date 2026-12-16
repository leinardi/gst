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

//! The preferences the Test view reads and writes, typed over `GSettings` (architecture.md,
//! "Persistence"). Preferences (M6) binds the same keys.

use engine::{record::Keep, supervisor::FirstError};
use gtk::{gio, glib, prelude::*};

use crate::{
    background::ClosePreference,
    words::{format::TemperatureUnit, sensors::PinnedRange},
};

/// `temperature-unit`.
pub(crate) const TEMPERATURE_UNIT: &str = "temperature-unit";
/// `temperature-stop`.
pub(crate) const TEMPERATURE_STOP: &str = "temperature-stop";
/// `temperature-limit`.
pub(crate) const TEMPERATURE_LIMIT: &str = "temperature-limit";
/// `stop-on-battery`.
pub(crate) const STOP_ON_BATTERY: &str = "stop-on-battery";
/// `when-error-found`.
pub(crate) const WHEN_ERROR_FOUND: &str = "when-error-found";
/// `close-during-test`.
pub(crate) const CLOSE_DURING_TEST: &str = "close-during-test";
/// `notify-end`: "End of a Run".
pub(crate) const NOTIFY_END: &str = "notify-end";
/// `notify-first-error`: "First Error".
pub(crate) const NOTIFY_FIRST_ERROR: &str = "notify-first-error";
/// `notify-safety-stop`: "Safety Stop".
pub(crate) const NOTIFY_SAFETY_STOP: &str = "notify-safety-stop";
/// The keys Preferences sets, which apply at once wherever they are shown (rule 16).
pub(crate) const PREFERENCES: [&str; 6] = [
    TEMPERATURE_UNIT,
    TEMPERATURE_STOP,
    TEMPERATURE_LIMIT,
    STOP_ON_BATTERY,
    WHEN_ERROR_FOUND,
    CLOSE_DURING_TEST,
];
/// `shown-run`.
pub(crate) const SHOWN_RUN: &str = "shown-run";
/// `dismissed-interrupted-run`.
pub(crate) const DISMISSED_INTERRUPTED_RUN: &str = "dismissed-interrupted-run";
/// `keep-runs`.
pub(crate) const KEEP_RUNS: &str = "keep-runs";
/// `include-serial-numbers`.
pub(crate) const INCLUDE_SERIAL_NUMBERS: &str = "include-serial-numbers";
/// `include-host-name`.
pub(crate) const INCLUDE_HOST_NAME: &str = "include-host-name";
/// `pinned-sensors-range`.
pub(crate) const PINNED_SENSORS_RANGE: &str = "pinned-sensors-range";

/// The values of `pinned-sensors-range`, in the order of the switch.
const PINNED_RANGE_VALUES: [(PinnedRange, &str); 3] = [
    (PinnedRange::FiveMinutes, "5-minutes"),
    (PinnedRange::ThirtyMinutes, "30-minutes"),
    (PinnedRange::OneHour, "1-hour"),
];

/// The values of `close-during-test`, in the order of its row.
const CLOSE_VALUES: [(ClosePreference, &str); 3] = [
    (ClosePreference::KeepTesting, "background"),
    (ClosePreference::Ask, "ask"),
    (ClosePreference::Stop, "stop"),
];

/// The values of `keep-runs`, in the order of "Keep Runs".
const KEEP_VALUES: [(Keep, &str); 4] = [
    (Keep::Forever, "forever"),
    (Keep::Year, "year"),
    (Keep::ThreeMonths, "3-months"),
    (Keep::Month, "month"),
];

/// The lowest temperature limit the user can set, in degrees Celsius (ui.md 1348).
pub(crate) const LIMIT_MIN: f64 = 50.0;
/// The highest temperature limit the user can set, in degrees Celsius.
pub(crate) const LIMIT_MAX: f64 = 110.0;

/// The temperature stop as the user left it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TemperatureStop {
    /// Never set: on where the processor reports a limit, off where it does not (ui.md 1337 to
    /// 1346), decided against the machine when a run starts.
    Machine,
    /// On.
    On,
    /// Off.
    Off,
}

impl TemperatureStop {
    /// Whether the stop is on, given the limit this processor reports, in millidegrees Celsius.
    pub(crate) const fn enabled(self, reported_limit: Option<i64>) -> bool {
        match self {
            Self::Machine => reported_limit.is_some(),
            Self::On => true,
            Self::Off => false,
        }
    }
}

/// The unit temperatures are shown in.
pub(crate) fn temperature_unit(settings: &gio::Settings) -> TemperatureUnit {
    match settings.string(TEMPERATURE_UNIT).as_str() {
        "fahrenheit" => TemperatureUnit::Fahrenheit,
        _ => TemperatureUnit::Celsius,
    }
}

/// Sets the unit temperatures are shown in.
///
/// # Errors
///
/// When the key is not writable (locked down by the administrator).
pub(crate) fn set_temperature_unit(
    settings: &gio::Settings,
    unit: TemperatureUnit,
) -> Result<(), glib::BoolError> {
    let value = match unit {
        TemperatureUnit::Celsius => "celsius",
        TemperatureUnit::Fahrenheit => "fahrenheit",
    };
    settings.set_string(TEMPERATURE_UNIT, value)
}

/// How far back the pinned sensors graph goes.
pub(crate) fn pinned_range(settings: &gio::Settings) -> PinnedRange {
    pinned_range_named(&settings.string(PINNED_SENSORS_RANGE)).unwrap_or_default()
}

/// The value of `range` in `pinned-sensors-range`, also the name of its toggle.
pub(crate) fn pinned_range_name(range: PinnedRange) -> &'static str {
    PINNED_RANGE_VALUES
        .iter()
        .find(|(each, _)| *each == range)
        .map_or("5-minutes", |(_, name)| name)
}

/// The range named `name` in `pinned-sensors-range`.
pub(crate) fn pinned_range_named(name: &str) -> Option<PinnedRange> {
    PINNED_RANGE_VALUES
        .iter()
        .find(|(_, each)| *each == name)
        .map(|(range, _)| *range)
}

/// Remembers how far back the pinned sensors graph goes.
///
/// # Errors
///
/// When the key is not writable (locked down by the administrator).
pub(crate) fn set_pinned_range(
    settings: &gio::Settings,
    range: PinnedRange,
) -> Result<(), glib::BoolError> {
    settings.set_string(PINNED_SENSORS_RANGE, pinned_range_name(range))
}

/// The temperature stop.
pub(crate) fn temperature_stop(settings: &gio::Settings) -> TemperatureStop {
    match settings.string(TEMPERATURE_STOP).as_str() {
        "on" => TemperatureStop::On,
        "off" => TemperatureStop::Off,
        _ => TemperatureStop::Machine,
    }
}

/// Turns the temperature stop on or off; from then on the machine's default no longer applies.
///
/// # Errors
///
/// When the key is not writable.
pub(crate) fn set_temperature_stop(
    settings: &gio::Settings,
    stop: TemperatureStop,
) -> Result<(), glib::BoolError> {
    let value = match stop {
        TemperatureStop::Machine => "machine",
        TemperatureStop::On => "on",
        TemperatureStop::Off => "off",
    };
    settings.set_string(TEMPERATURE_STOP, value)
}

/// The user's temperature limit in degrees Celsius, if they set one; a stored value outside the
/// range counts as none.
pub(crate) fn temperature_limit(settings: &gio::Settings) -> Option<f64> {
    settings
        .value(TEMPERATURE_LIMIT)
        .get::<Option<f64>>()
        .flatten()
        .filter(|limit| (LIMIT_MIN..=LIMIT_MAX).contains(limit))
}

/// Sets the user's temperature limit, in degrees Celsius, rounded to a tenth and kept in range.
///
/// # Errors
///
/// When the key is not writable.
pub(crate) fn set_temperature_limit(
    settings: &gio::Settings,
    celsius: f64,
) -> Result<(), glib::BoolError> {
    let limit = ((celsius * 10.0).round() / 10.0).clamp(LIMIT_MIN, LIMIT_MAX);
    settings.set_value(TEMPERATURE_LIMIT, &Some(limit).to_variant())
}

/// Whether a run on a laptop stops when it switches to battery.
pub(crate) fn stop_on_battery(settings: &gio::Settings) -> bool {
    settings.boolean(STOP_ON_BATTERY)
}

/// What a run does at its first error.
pub(crate) fn first_error(settings: &gio::Settings) -> FirstError {
    match settings.string(WHEN_ERROR_FOUND).as_str() {
        "stop" => FirstError::Stop,
        _ => FirstError::GoOn,
    }
}

/// Sets what a run does at its first error.
///
/// # Errors
///
/// When the key is not writable.
pub(crate) fn set_first_error(
    settings: &gio::Settings,
    first_error: FirstError,
) -> Result<(), glib::BoolError> {
    let value = match first_error {
        FirstError::GoOn => "continue",
        FirstError::Stop => "stop",
    };
    settings.set_string(WHEN_ERROR_FOUND, value)
}

/// The safety preferences of the schema's defaults: what a start without the schema, as `cautes run`
/// outside an installation, resolves (ui.md 1337 to 1353).
pub(crate) const DEFAULT_PREFERENCES: crate::start::Preferences = crate::start::Preferences {
    stop: TemperatureStop::Machine,
    limit_celsius: None,
    stop_on_battery: true,
    first_error: FirstError::GoOn,
};

/// The safety preferences of a start, the temperature stop as stored.
pub(crate) fn preferences(settings: &gio::Settings) -> crate::start::Preferences {
    crate::start::Preferences {
        stop: temperature_stop(settings),
        limit_celsius: temperature_limit(settings),
        stop_on_battery: stop_on_battery(settings),
        first_error: first_error(settings),
    }
}

/// How long a run is kept ("Keep Runs", rule 48).
pub(crate) fn keep_runs(settings: &gio::Settings) -> Keep {
    let value = settings.string(KEEP_RUNS);
    KEEP_VALUES
        .iter()
        .find(|(_, name)| *name == value.as_str())
        .map_or(Keep::Forever, |(keep, _)| *keep)
}

/// Sets how long a run is kept.
///
/// # Errors
///
/// When the key is not writable.
pub(crate) fn set_keep_runs(settings: &gio::Settings, keep: Keep) -> Result<(), glib::BoolError> {
    let value = KEEP_VALUES
        .iter()
        .find(|(kept, _)| *kept == keep)
        .map_or("forever", |(_, name)| name);
    settings.set_string(KEEP_RUNS, value)
}

/// "Keep Runs" in the order its choices are listed.
pub(crate) const fn keep_choices() -> [Keep; 4] {
    [Keep::Forever, Keep::Year, Keep::ThreeMonths, Keep::Month]
}

/// The directory name of the interrupted run whose card the user dismissed; empty for none.
pub(crate) fn dismissed_interrupted_run(settings: &gio::Settings) -> glib::GString {
    settings.string(DISMISSED_INTERRUPTED_RUN)
}

/// Remembers that the card of the interrupted run in `name` was dismissed (rule 46).
///
/// # Errors
///
/// When the key is not writable.
pub(crate) fn dismiss_interrupted_run(
    settings: &gio::Settings,
    name: &str,
) -> Result<(), glib::BoolError> {
    settings.set_string(DISMISSED_INTERRUPTED_RUN, name)
}

/// What closing the window during a test does.
pub(crate) fn close_preference(settings: &gio::Settings) -> ClosePreference {
    let value = settings.string(CLOSE_DURING_TEST);
    CLOSE_VALUES
        .iter()
        .find(|(_, name)| *name == value.as_str())
        .map_or(ClosePreference::default(), |(preference, _)| *preference)
}

/// Sets what closing the window during a test does.
///
/// # Errors
///
/// When the key is not writable.
pub(crate) fn set_close_preference(
    settings: &gio::Settings,
    preference: ClosePreference,
) -> Result<(), glib::BoolError> {
    let value = CLOSE_VALUES
        .iter()
        .find(|(each, _)| *each == preference)
        .map_or("background", |(_, name)| name);
    settings.set_string(CLOSE_DURING_TEST, value)
}

/// "Closing the Window During a Test" in the order its choices are listed.
pub(crate) const fn close_choices() -> [ClosePreference; 3] {
    [
        ClosePreference::KeepTesting,
        ClosePreference::Ask,
        ClosePreference::Stop,
    ]
}

/// The directory name of the run the next start shows (rule 56); empty for none. Unchecked: the
/// caller checks it with `engine::record::is_run_name` before it resolves it.
pub(crate) fn shown_run(settings: &gio::Settings) -> glib::GString {
    settings.string(SHOWN_RUN)
}

/// Remembers the run in `name` for the next start; an empty name forgets it.
///
/// # Errors
///
/// When the key is not writable.
pub(crate) fn set_shown_run(settings: &gio::Settings, name: &str) -> Result<(), glib::BoolError> {
    settings.set_string(SHOWN_RUN, name)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::{fs, process::Command};

    use tempfile::TempDir;

    use super::*;

    /// The schema id the tests compile the real schema under.
    const SCHEMA_ID: &str = "com.leinardi.Cautes.Test";

    /// The application's real schema, compiled with `--strict` into a temporary directory, with
    /// settings on a memory backend of their own: no test sees another's values or the user's.
    pub(crate) fn test_settings() -> (TempDir, gio::Settings) {
        let dir = TempDir::new().expect("a temporary directory can be created");
        let source = include_str!("../data/com.leinardi.Cautes.gschema.xml.in")
            .replace("@app-id@", SCHEMA_ID)
            .replace("@app-path@", "/com/leinardi/Cautes/Test/")
            .replace("@gettext-package@", "cautes");
        fs::write(dir.path().join(format!("{SCHEMA_ID}.gschema.xml")), source)
            .expect("the schema can be written");
        // meson setup requires it too, so it is there wherever the application builds.
        let status = Command::new("glib-compile-schemas")
            .arg("--strict")
            .arg(dir.path())
            .status()
            .expect("glib-compile-schemas runs");
        assert!(status.success(), "glib-compile-schemas failed: {status}");
        let source = gio::SettingsSchemaSource::from_directory(dir.path(), None, false)
            .expect("the compiled schema loads");
        let schema = source
            .lookup(SCHEMA_ID, false)
            .expect("the compiled schema has the application's schema");
        let backend = gio::memory_settings_backend_new();
        let settings = gio::Settings::new_full(&schema, Some(&backend), None);
        (dir, settings)
    }

    #[test]
    fn the_defaults_of_the_test_view() {
        // ui.md 646 to 673 and 1337 to 1353.
        let (_dir, settings) = test_settings();
        assert_eq!(temperature_unit(&settings), TemperatureUnit::Celsius);
        assert_eq!(temperature_stop(&settings), TemperatureStop::Machine);
        assert_eq!(temperature_limit(&settings), None);
        assert!(stop_on_battery(&settings));
        assert_eq!(first_error(&settings), FirstError::GoOn);
        assert_eq!(preferences(&settings), DEFAULT_PREFERENCES);
        assert_eq!(dismissed_interrupted_run(&settings), "");
        assert_eq!(keep_runs(&settings), Keep::Forever);
        assert_eq!(pinned_range(&settings), PinnedRange::FiveMinutes);
        assert_eq!(close_preference(&settings), ClosePreference::KeepTesting);
        assert_eq!(shown_run(&settings), "");
        assert!(!settings.boolean(INCLUDE_SERIAL_NUMBERS));
        assert!(!settings.boolean(INCLUDE_HOST_NAME));
        for key in [NOTIFY_END, NOTIFY_FIRST_ERROR, NOTIFY_SAFETY_STOP] {
            assert!(settings.boolean(key), "{key} is on by default");
        }
        assert_eq!(settings.int("window-width"), 1220);
        assert_eq!(settings.int("window-height"), 720);
        assert!(!settings.boolean("is-maximized"));
    }

    #[test]
    fn the_machine_default_follows_the_processor() {
        assert!(TemperatureStop::Machine.enabled(Some(100_000)));
        assert!(!TemperatureStop::Machine.enabled(None));
        assert!(TemperatureStop::On.enabled(None));
        assert!(!TemperatureStop::Off.enabled(Some(100_000)));
    }

    #[test]
    fn values_round_trip() {
        let (_dir, settings) = test_settings();
        set_temperature_unit(&settings, TemperatureUnit::Fahrenheit).expect("writable");
        assert_eq!(temperature_unit(&settings), TemperatureUnit::Fahrenheit);
        set_temperature_stop(&settings, TemperatureStop::Off).expect("writable");
        assert_eq!(temperature_stop(&settings), TemperatureStop::Off);
        set_temperature_limit(&settings, 92.46).expect("writable");
        assert_eq!(temperature_limit(&settings), Some(92.5));
        set_temperature_limit(&settings, 140.0).expect("writable");
        assert_eq!(temperature_limit(&settings), Some(LIMIT_MAX));
        set_first_error(&settings, FirstError::Stop).expect("writable");
        assert_eq!(first_error(&settings), FirstError::Stop);
        for keep in keep_choices() {
            set_keep_runs(&settings, keep).expect("writable");
            assert_eq!(keep_runs(&settings), keep);
        }
        for range in PinnedRange::ALL {
            set_pinned_range(&settings, range).expect("writable");
            assert_eq!(pinned_range(&settings), range);
            assert_eq!(pinned_range_named(pinned_range_name(range)), Some(range));
        }
        for preference in close_choices() {
            set_close_preference(&settings, preference).expect("writable");
            assert_eq!(close_preference(&settings), preference);
        }
        set_shown_run(&settings, "1764000000000").expect("writable");
        assert_eq!(shown_run(&settings), "1764000000000");
        dismiss_interrupted_run(&settings, "1764000000000").expect("writable");
        assert_eq!(dismissed_interrupted_run(&settings), "1764000000000");
    }

    #[test]
    fn a_limit_out_of_range_counts_as_none() {
        let (_dir, settings) = test_settings();
        settings
            .set_value(TEMPERATURE_LIMIT, &Some(20.0_f64).to_variant())
            .expect("writable");
        assert_eq!(temperature_limit(&settings), None);
    }
}
