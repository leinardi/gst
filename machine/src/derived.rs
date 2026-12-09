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
//! where the machine has no power sensor of its own. GST never chooses the pair itself.

use serde::{Deserialize, Serialize};

use crate::sensors::SensorId;

/// The current and the voltage sensor whose product is the derived power.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Pair {
    /// A current channel, in milliamperes.
    pub current: SensorId,
    /// A voltage channel, in millivolts.
    pub voltage: SensorId,
}
