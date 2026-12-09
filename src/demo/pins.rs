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
    sensors::{Channel, SensorId},
};

use super::Machine;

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
    let devices = snapshot
        .sensors
        .devices
        .value()
        .map_or(&[][..], Vec::as_slice);
    wanted
        .iter()
        .filter_map(|(driver, name)| {
            devices
                .iter()
                .filter(|device| device.driver.value().map(String::as_str) == Some(*driver))
                .flat_map(|device| device.channels.value().into_iter().flatten())
                .find(|channel: &&Channel| channel.driver_name() == *name)
                .and_then(|channel| channel.id.clone())
        })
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
        assert!(channels(Machine::Workstation).is_empty());
        assert!(channels(Machine::Virtual).is_empty());
    }
}
