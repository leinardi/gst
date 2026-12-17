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

//! The demo's pins at the first start (ui.md, "Per-row menu, renaming, hiding, pinning"): A "Water
//! In" and "CPU VRM Temperature", B "Composite" of the NVMe drive, C "fan1" of the device
//! "Laptop", D and E none. Each machine's sensors have their own identities, so the pins of all
//! five are the settings' initial pins.

use machine::{
    Snapshot,
    derived::{self, Offer, Pair},
    sensors::{Channel, SensorId},
};

use super::Machine;
use crate::sensor_settings::{SensorSettings, Target};

/// What the demo's sensor cases set on a machine (`Case::DerivedPower`, `Case::HiddenFan`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SensorCases {
    /// The derived pair: the first current and the second "CPU Core Voltage", `in11`, as the
    /// demo's check chooses them in the dialog.
    pub(crate) derived: Pair,
    /// The sensor hidden: "CPU Fan".
    pub(crate) hidden: Target,
}

/// The sensor cases of `machine`, whose facts are `snapshot`: A's only, the one machine that
/// offers derived power.
pub(crate) fn cases_of(machine: Machine, snapshot: &Snapshot) -> Option<SensorCases> {
    if machine != Machine::Desktop {
        return None;
    }
    let Offer::Available { currents, voltages } =
        derived::offer(&snapshot.sensors, &snapshot.power)
    else {
        return None;
    };
    let derived = Pair {
        current: currents.first()?.clone(),
        voltage: voltages.iter().find(|id| id.channel == "in11")?.clone(),
    };
    let fan = channel_named(snapshot, "asus_wmi_sensors", "CPU Fan")?;
    let hidden = SensorSettings::default()
        .target(&snapshot.sensors, &fan, "")
        .ok()?;
    Some(SensorCases { derived, hidden })
}

/// The identity of the channel of `driver` named `name`, if one has it.
fn channel_named(snapshot: &Snapshot, driver: &str, name: &str) -> Option<SensorId> {
    snapshot
        .sensors
        .devices
        .value()
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .filter(|device| device.driver.value().map(String::as_str) == Some(driver))
        .flat_map(|device| device.channels.value().into_iter().flatten())
        .find(|channel: &&Channel| channel.driver_name() == name)
        .and_then(|channel| channel.id.clone())
}

/// The default pins of `machine`, whose facts are `snapshot`.
pub(crate) fn pins_of(machine: Machine, snapshot: &Snapshot) -> Vec<SensorId> {
    let wanted: &[(&str, &str)] = match machine {
        Machine::Desktop => &[
            ("asus_wmi_sensors", "Water In"),
            ("asus_wmi_sensors", "CPU VRM Temperature"),
        ],
        Machine::HybridLaptop => &[("nvme", "Composite")],
        Machine::OlderLaptop => &[("dell_smm", "fan1")],
        Machine::Workstation | Machine::Virtual => &[],
    };
    wanted
        .iter()
        .filter_map(|(driver, name)| channel_named(snapshot, driver, name))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_machine_has_its_pins() {
        let channels = |machine: Machine| -> Vec<String> {
            pins_of(machine, &machine.snapshot())
                .into_iter()
                .map(|id| format!("{} {}", id.driver, id.channel))
                .collect()
        };
        assert_eq!(
            channels(Machine::Desktop),
            ["asus_wmi_sensors temp7", "asus_wmi_sensors temp6"]
        );
        assert_eq!(channels(Machine::HybridLaptop), ["nvme temp1"]);
        assert_eq!(channels(Machine::OlderLaptop), ["dell_smm fan1"]);
        assert_eq!(channels(Machine::Workstation), [] as [String; 0]);
        assert_eq!(channels(Machine::Virtual), [] as [String; 0]);
    }

    #[test]
    fn only_a_has_the_sensor_cases() {
        let cases = cases_of(Machine::Desktop, &Machine::Desktop.snapshot()).expect("A's cases");
        assert_eq!(cases.derived.voltage.channel, "in11");
        assert_eq!(cases.hidden.original(), "CPU Fan");
        for machine in &Machine::ALL[1..] {
            assert_eq!(cases_of(*machine, &machine.snapshot()), None, "{machine:?}");
        }
    }
}
