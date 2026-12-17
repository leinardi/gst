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

//! Derived power: the product of a current and a voltage sensor of the board that the user chose,
//! where the machine has no power sensor of its own. Cautes never chooses the pair itself, and never
//! multiplies anything but the user's pair.
//!
//! Only identities that name exactly one channel count ([`Sensors::resolve`]): an ambiguous
//! current or voltage is no candidate, an ambiguous power channel is not measured, and a saved
//! input that has become ambiguous gives no value. None is ever picked by `hwmonN` order.

use serde::{Deserialize, Serialize};

use crate::{
    Reading, Reason,
    power::{Power, PowerSupply},
    sensors::{ChannelKind, Resolution, SensorDevice, SensorId, Sensors},
};

/// The drivers of graphics cards: their power is the card's, never the processor's.
pub const GRAPHICS_DRIVERS: [&str; 5] = ["amdgpu", "nouveau", "i915", "xe", "radeon"];

/// The identity of the derived power, reserved for Cautes: its name, hidden state and pin are kept
/// like any sensor's, so they survive "Turn Off", and its column in a run's samples is named by it.
#[must_use]
pub fn sensor_id() -> SensorId {
    SensorId {
        driver: "cautes".to_owned(),
        device: "derived".to_owned(),
        channel: "power1".to_owned(),
    }
}

/// The current and the voltage sensor whose product is the derived power.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Pair {
    /// A current channel, in milliamperes.
    pub current: SensorId,
    /// A voltage channel, in millivolts.
    pub voltage: SensorId,
}

/// What derived power is on a machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Offer {
    /// The machine measures the processor's power: this channel. The setup is not offered (ui.md
    /// rule 35).
    Measured(SensorId),
    /// No candidate, on a machine with a battery: its currents and voltages are the battery's (or
    /// a charger's), whose product is the whole laptop's power while it discharges, never the
    /// processor's.
    BatteryOnly,
    /// The machine has no current or voltage sensor.
    NoInputs,
    /// The setup is offered with these candidates, in the order of their devices: every current
    /// and voltage channel but a power supply's (a battery, a charger) and a graphics card's.
    Available {
        /// The current channels.
        currents: Vec<SensorId>,
        /// The voltage channels.
        voltages: Vec<SensorId>,
    },
}

/// Whether a power channel of `driver` can be the processor's: not a graphics card's.
#[must_use]
pub fn is_eligible_driver(driver: &str) -> bool {
    !GRAPHICS_DRIVERS.contains(&driver)
}

/// The power channel that measures the processor: the first, in the order of the devices, whose
/// driver is not a graphics card's and whose identity names it alone. One rule for the run's
/// package card, the setup's offer, the start's power source and the records of older runs.
#[must_use]
pub fn eligible_power(sensors: &Sensors) -> Option<&SensorId> {
    devices(sensors)
        .filter(|device| {
            device
                .driver
                .value()
                .is_some_and(|driver| is_eligible_driver(driver))
        })
        .flat_map(|device| device.channels.value().into_iter().flatten())
        .filter(|channel| channel.kind == ChannelKind::Power)
        .filter_map(|channel| channel.id.as_ref())
        .find(|id| matches!(sensors.resolve(id), Resolution::Unique(_)))
}

/// What derived power is on the machine of `sensors` and `power`.
#[must_use]
pub fn offer(sensors: &Sensors, power: &Power) -> Offer {
    if let Some(id) = eligible_power(sensors) {
        return Offer::Measured(id.clone());
    }
    let supplies = power
        .supplies
        .value()
        .map(Vec::as_slice)
        .unwrap_or_default();
    // A supply's current and voltage (a battery's, a charger's) give the supply's power, never
    // the processor's.
    let supply_paths: Vec<&str> = supplies
        .iter()
        .filter_map(|supply| supply.path.value().map(String::as_str))
        .collect();
    let has_battery = supplies.iter().any(PowerSupply::is_system_battery);
    let mut currents = Vec::new();
    let mut voltages = Vec::new();
    // A graphics card's inputs are the card's: never a candidate for the processor's power.
    let board = devices(sensors).filter(|device| {
        device
            .driver
            .value()
            .is_some_and(|driver| is_eligible_driver(driver))
    });
    for device in board {
        let supply = device
            .device
            .value()
            .is_some_and(|path| belongs_to_any(path, &supply_paths));
        for channel in device.channels.value().into_iter().flatten() {
            let wanted = match channel.kind {
                ChannelKind::Current => &mut currents,
                ChannelKind::Voltage => &mut voltages,
                ChannelKind::Temperature | ChannelKind::Fan | ChannelKind::Power => continue,
            };
            if supply {
                continue;
            }
            if let Some(id) = &channel.id
                && matches!(sensors.resolve(id), Resolution::Unique(_))
            {
                wanted.push(id.clone());
            }
        }
    }
    if !currents.is_empty() && !voltages.is_empty() {
        Offer::Available { currents, voltages }
    } else if has_battery {
        Offer::BatteryOnly
    } else {
        Offer::NoInputs
    }
}

/// The derived power of `pair` on `sensors`, in microwatts: the product of the two readings. No
/// value when either input has none, is missing, or names several channels
/// ([`Reason::Ambiguous`]).
#[must_use]
pub fn value(sensors: &Sensors, pair: &Pair) -> Reading<i64> {
    let read = |id: &SensorId| match sensors.resolve(id) {
        Resolution::Unique(channel) => channel.value,
        Resolution::Ambiguous => Reading::NoValue(Reason::Ambiguous),
        Resolution::Missing => Reading::NoValue(Reason::NoSuchFile),
    };
    match (read(&pair.current), read(&pair.voltage)) {
        // mA × mV = µW.
        (Reading::Value(milliamperes), Reading::Value(millivolts)) => milliamperes
            .checked_mul(millivolts)
            .map_or(Reading::NoValue(Reason::Malformed), Reading::Value),
        (Reading::NoValue(reason), _) | (_, Reading::NoValue(reason)) => Reading::NoValue(reason),
    }
}

/// Whether the device at `path` is one of `supplies` or sits below one.
fn belongs_to_any(path: &str, supplies: &[&str]) -> bool {
    supplies.iter().any(|supply| {
        path == *supply
            || path
                .strip_prefix(supply)
                .is_some_and(|rest| rest.starts_with('/'))
    })
}

fn devices(sensors: &Sensors) -> impl Iterator<Item = &SensorDevice> {
    sensors.devices.value().into_iter().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_belongs_to_a_supply_at_or_below_its_path() {
        let supplies = ["/sys/devices/LNXSYSTM:00/PNP0C0A:00/power_supply/BAT0"];
        assert!(belongs_to_any(supplies[0], &supplies));
        assert!(belongs_to_any(
            "/sys/devices/LNXSYSTM:00/PNP0C0A:00/power_supply/BAT0/hwmon2",
            &supplies
        ));
        assert!(!belongs_to_any(
            "/sys/devices/LNXSYSTM:00/PNP0C0A:00/power_supply/BAT01",
            &supplies
        ));
        assert!(!belongs_to_any(
            "/sys/devices/platform/nct6775.656",
            &supplies
        ));
    }
}
