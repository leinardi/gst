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

//! The private values of the demo's machines (ui.md, "Share dialog"): the recordings they are made
//! from were redacted of their host names and serial numbers, so the demo gives each machine the
//! host name of the brief and a serial number to each filled slot, and its records keep them in
//! `private.json` as a real run's do.

use engine::record::{FORMAT, ModuleSerial, RunPrivate};
use machine::Snapshot;

use super::Machine;

/// The serial numbers of A's four modules, as the brief's example shows them.
const DESKTOP_SERIALS: [&str; 4] = ["E1A4C3F2", "E1A4C40B", "E1A4C3E9", "E1A4C411"];

/// The host name of `machine` (ui.md, "Share dialog").
pub(crate) const fn host_name(machine: Machine) -> &'static str {
    match machine {
        Machine::Desktop => "threadripper",
        Machine::HybridLaptop => "xps",
        Machine::OlderLaptop => "t460",
        Machine::Workstation => "render01",
        Machine::Virtual => "fedora-vm",
    }
}

/// The app-specific ID of `machine` (`engine::retest::app_specific`), from a machine ID made of
/// its letter: the same on every start, another on each machine.
pub(crate) fn machine_id(machine: Machine) -> String {
    let letter = machine.letter().bytes().next().unwrap_or(b'?');
    engine::retest::app_specific(&[letter; 16])
}

/// The private values a run on `machine`, whose description is `snapshot`, keeps: its host name
/// and a serial number for each filled slot, A's from the brief, the others' made up from the
/// machine's letter and the slot's position.
pub(crate) fn private(machine: Machine, snapshot: &Snapshot) -> RunPrivate {
    let modules = snapshot
        .memory
        .slots
        .value()
        .into_iter()
        .flatten()
        .filter(|slot| slot.module.is_some())
        .enumerate()
        .map(|(index, slot)| ModuleSerial {
            slot: slot.locator.clone(),
            serial: Some(match (machine, DESKTOP_SERIALS.get(index)) {
                (Machine::Desktop, Some(serial)) => (*serial).to_owned(),
                _ => format!(
                    "{}{:07X}",
                    machine.letter().to_ascii_uppercase(),
                    0x5E_1A00 + index * 0x1F
                ),
            }),
        })
        .collect();
    RunPrivate {
        format: FORMAT,
        host_name: Some(host_name(machine).to_owned()),
        modules,
        machine: Some(machine_id(machine)),
    }
}
