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

use serde::Serialize;

use crate::{features::Features, root::Root, topology::Topology};

/// What the machine looks like at one moment. Private values are not part of its serialisation.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[non_exhaustive]
pub struct Snapshot {
    /// The structure of the processor.
    pub topology: Topology,
    /// What the processor is and can do.
    pub features: Features,
}

impl Snapshot {
    /// Reads a snapshot through `root`.
    #[must_use]
    pub fn read(root: &Root) -> Self {
        Self {
            topology: Topology::read(root),
            features: Features::read(root),
        }
    }
}
