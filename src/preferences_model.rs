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

//! What the Preferences dialog shows that depends on the machine (ui.md, "Preferences dialog"),
//! with no GTK in it: the variant of the temperature stop, its spin row in the chosen unit, and the
//! "Derived Power" row.

use engine::{plan, safety};
use machine::{
    derived::{self, Offer},
    power::Power,
    sensors::Sensors,
};

use crate::{
    sensor_names::{self, Named},
    sensor_settings::SensorSettings,
    settings::{LIMIT_MAX, LIMIT_MIN, TemperatureStop},
    words::{
        format::TemperatureUnit,
        preferences as words,
        setup::{self as setup_words, StopForm},
    },
};

/// The limit the spin row shows until one is set, in degrees Celsius.
pub(crate) const DEFAULT_LIMIT: f64 = 95.0;

/// The form of the temperature stop on the machine of `sensors` (ui.md, "Group \"Safety
/// Stops\""): one rule for Preferences and the setup page.
pub(crate) fn stop_form(sensors: &Sensors) -> StopForm {
    let processor = plan::processor_temperatures(sensors);
    if processor.is_empty() {
        return StopForm::NoSensor;
    }
    safety::reported_limit(sensors, &processor).map_or(StopForm::Sensor, StopForm::Reported)
}

/// The spin row "Stop At", in whole degrees of the unit.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SpinView {
    /// "Stop At, °C".
    pub(crate) title: String,
    /// The range.
    pub(crate) lower: f64,
    /// The range.
    pub(crate) upper: f64,
    /// The limit set, or 95 °C.
    pub(crate) value: f64,
}

/// The temperature stop's rows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StopView {
    /// The switch's title.
    pub(crate) title: String,
    /// Its subtitle.
    pub(crate) subtitle: String,
    /// Whether it is on.
    pub(crate) active: bool,
    /// Whether it can be changed.
    pub(crate) sensitive: bool,
    /// The spin row, where the user sets the limit.
    pub(crate) spin: Option<SpinView>,
}

/// Degrees Celsius as whole degrees of `unit`.
fn whole(celsius: f64, unit: TemperatureUnit) -> f64 {
    unit.convert(celsius).round()
}

/// The temperature stop of a machine of `form`, with the stop and the limit as the user left them.
pub(crate) fn stop_view(
    form: StopForm,
    stop: TemperatureStop,
    limit: Option<f64>,
    unit: TemperatureUnit,
) -> StopView {
    let reported = match form {
        StopForm::Reported(limit) => Some(limit),
        StopForm::Sensor | StopForm::NoSensor => None,
    };
    StopView {
        title: setup_words::stop_title(form),
        subtitle: setup_words::stop_subtitle(form, unit),
        active: form != StopForm::NoSensor && stop.enabled(reported),
        sensitive: form != StopForm::NoSensor,
        // Shown whether the stop is on or off: a value set turns it on.
        spin: (form == StopForm::Sensor).then(|| SpinView {
            title: setup_words::stop_at(unit),
            lower: whole(LIMIT_MIN, unit),
            upper: whole(LIMIT_MAX, unit),
            value: whole(limit.unwrap_or(DEFAULT_LIMIT), unit),
        }),
    }
}

/// A value of the spin row, in whole degrees of `unit`, as the limit to store in degrees Celsius,
/// within the range.
pub(crate) fn limit_of(value: f64, unit: TemperatureUnit) -> f64 {
    unit.to_celsius(value).clamp(LIMIT_MIN, LIMIT_MAX)
}

/// The button of the "Derived Power" row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DerivedButton {
    /// "Set Up…".
    SetUp,
    /// "Change…".
    Change,
}

/// The "Derived Power" row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DerivedView {
    /// Its subtitle.
    pub(crate) subtitle: String,
    /// Its button, only where the derived power can be set up.
    pub(crate) button: Option<DerivedButton>,
}

/// The "Derived Power" row of the machine of `sensors` and `power`, with the user's `settings`.
pub(crate) fn derived_view(
    sensors: &Sensors,
    power: &Power,
    settings: &SensorSettings,
) -> DerivedView {
    match derived::offer(sensors, power) {
        Offer::Available { .. } => match settings.derived() {
            Some(pair) => DerivedView {
                subtitle: words::derived_on(&sensor_names::pair_text(
                    &Named::of(sensors, &pair.current).named(settings),
                    &Named::of(sensors, &pair.voltage).named(settings),
                )),
                button: Some(DerivedButton::Change),
            },
            None => DerivedView {
                subtitle: words::derived_off(),
                button: Some(DerivedButton::SetUp),
            },
        },
        Offer::Measured(id) => DerivedView {
            subtitle: words::derived_measured(&Named::of(sensors, &id).named(settings).name),
            button: None,
        },
        Offer::BatteryOnly => DerivedView {
            subtitle: words::derived_battery_only(),
            button: None,
        },
        Offer::NoInputs => DerivedView {
            subtitle: words::derived_no_inputs(),
            button: None,
        },
    }
}

#[cfg(test)]
mod tests;
