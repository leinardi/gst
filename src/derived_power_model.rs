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

//! The Derived Power dialog's model (ui.md, "The dialog"), with no GTK in it: its items, the pair
//! it preselects and "Derived power now".

use machine::{
    Reading, derived,
    derived::Pair,
    sensors::{ChannelKind, Resolution, SensorId, Sensors},
};

use crate::{
    sensor_names::Named,
    sensor_settings::SensorSettings,
    words::{
        format::TemperatureUnit,
        run::cards::sensor_value,
        sensors::{derived_choice, derived_now, no_value_now},
    },
};

/// The item of the candidate `id`: its name as an input, from the sensors `names` and the
/// user's `settings`, and its value in `values`, or "—".
pub(crate) fn item(
    names: &Sensors,
    values: Option<&Sensors>,
    settings: &SensorSettings,
    id: &SensorId,
) -> String {
    let sensor = Named::of(names, id).named(settings);
    let shown = values
        .and_then(|sensors| value_of(sensors, id))
        .map_or_else(no_value_now, |(kind, reading)| {
            sensor_value(kind, reading, TemperatureUnit::Celsius)
        });
    derived_choice(&sensor.input_text(), &shown)
}

/// The candidate the dialog preselects: `saved` while it is a candidate, else the first.
pub(crate) fn preselected(saved: Option<&SensorId>, candidates: &[SensorId]) -> usize {
    saved
        .and_then(|saved| candidates.iter().position(|id| id == saved))
        .unwrap_or(0)
}

/// "Derived power now" for `pair` in `values`: "12.3 W  =  8.9 A × 1.387 V", or "No value right
/// now" while either input has no value (rule 41).
pub(crate) fn now(values: Option<&Sensors>, pair: &Pair) -> String {
    let Some(values) = values else {
        return no_value_now();
    };
    let (Reading::Value(power), Some((_, current)), Some((_, voltage))) = (
        derived::value(values, pair),
        value_of(values, &pair.current),
        value_of(values, &pair.voltage),
    ) else {
        return no_value_now();
    };
    let unit = TemperatureUnit::Celsius;
    derived_now(
        &sensor_value(ChannelKind::Power, power, unit),
        &sensor_value(ChannelKind::Current, current, unit),
        &sensor_value(ChannelKind::Voltage, voltage, unit),
    )
}

/// The value of the channel `id` names alone in `sensors`, with its kind.
fn value_of(sensors: &Sensors, id: &SensorId) -> Option<(ChannelKind, i64)> {
    match sensors.resolve(id) {
        Resolution::Unique(channel) => channel.value.value().map(|value| (channel.kind, *value)),
        Resolution::Ambiguous | Resolution::Missing => None,
    }
}

#[cfg(test)]
mod tests;
