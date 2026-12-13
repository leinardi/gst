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

//! Everything the crate reads at one moment, as one serialisable value.

use serde::{Deserialize, Serialize};

use crate::{
    clock::Clocks, counters::Counters, features::Features, load::Load, memory::Memory,
    power::Power, root::Root, sensors::Sensors, system::System, topology::Topology,
};

/// What the machine looks like at one moment. Private values are not part of its serialisation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Snapshot {
    /// The structure of the processor.
    pub topology: Topology,
    /// What the processor is and can do.
    pub features: Features,
    /// The clock of each online CPU.
    pub clocks: Clocks,
    /// The raw time counters of each online CPU.
    pub load: Load,
    /// What the kernel counted.
    pub counters: Counters,
    /// The power source and the power limits.
    pub power: Power,
    /// The hwmon sensors.
    pub sensors: Sensors,
    /// Memory, its modules and their SPD.
    pub memory: Memory,
    /// The firmware's names, the distribution, the kernel, the graphics cards and the drives.
    pub system: System,
}

impl Snapshot {
    /// Reads a snapshot through `root`.
    #[must_use]
    pub fn read(root: &Root) -> Self {
        let topology = Topology::read(root);
        Self {
            features: Features::read(root),
            clocks: Clocks::read(root, &topology.online),
            load: Load::read(root, &topology.online),
            counters: Counters::read(root, &topology.online),
            power: Power::read(root),
            sensors: Sensors::read(root),
            memory: Memory::read(root),
            system: System::read(root),
            topology,
        }
    }
}
