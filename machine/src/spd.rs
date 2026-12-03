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

//! Serial Presence Detect: what a memory module's EEPROM declares about the module.

use std::ops::Range;

/// The memory type of a DDR4 SDRAM image (byte 2).
pub(crate) const DDR4: u8 = 0x0C;
/// The memory type of a DDR5 SDRAM image (byte 2).
pub(crate) const DDR5: u8 = 0x12;
/// The byte that holds the memory type.
const TYPE_BYTE: usize = 2;

/// Where the manufacturing fields of an image are, by memory type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    /// The manufacturing date, year and week (two bytes).
    pub(crate) date: Range<usize>,
    /// The module serial number (four bytes).
    pub(crate) serial: Range<usize>,
    /// The module part number, ASCII padded with spaces.
    pub(crate) part_number: Range<usize>,
}

/// The manufacturing layout of `image`, if it is a DDR4 or DDR5 image of the full length; offsets
/// from JESD21-C 4.1.2.L-6 (DDR4, 512 bytes) and JESD400-5 (DDR5, 1024 bytes).
pub(crate) fn layout(image: &[u8]) -> Option<Layout> {
    match (image.get(TYPE_BYTE).copied(), image.len()) {
        (Some(DDR4), 512) => Some(Layout {
            date: 323..325,
            serial: 325..329,
            part_number: 329..349,
        }),
        (Some(DDR5), 1024) => Some(Layout {
            date: 515..517,
            serial: 517..521,
            part_number: 521..551,
        }),
        _ => None,
    }
}
