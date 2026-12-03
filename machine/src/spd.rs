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
//!
//! Pure functions over `&[u8]`. This module decodes what identifies a module (its type, the base
//! CRCs, its manufacturer and serial), which the memory reader matches with the slots of the udev
//! database. Every offset is checked; a short or corrupt image is an error, never a panic.

use std::ops::Range;

use serde::Serialize;

use crate::{
    private::Private,
    redact::{SerialClass, classify_spd_serial},
};

/// The memory type of a DDR4 SDRAM image (byte 2).
pub(crate) const DDR4: u8 = 0x0C;
/// The memory type of a DDR5 SDRAM image (byte 2).
pub(crate) const DDR5: u8 = 0x12;
/// The byte that holds the memory type.
const TYPE_BYTE: usize = 2;

/// The memory types this decoder knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryType {
    /// DDR4 SDRAM: a 512-byte image (JESD21-C 4.1.2.L-6).
    Ddr4,
    /// DDR5 SDRAM: a 1024-byte image (JESD400-5).
    Ddr5,
}

/// Where the fields of an image are, by memory type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    /// The memory type.
    pub(crate) memory_type: MemoryType,
    /// The blocks covered by a CRC: the covered bytes and where the CRC is, least significant byte
    /// first.
    pub(crate) crc_blocks: &'static [(Range<usize>, usize)],
    /// The module manufacturer, JEP106: continuation count and code, each with its parity bit.
    pub(crate) manufacturer: Range<usize>,
    /// The manufacturing date, year and week (two bytes).
    pub(crate) date: Range<usize>,
    /// The module serial number (four bytes).
    pub(crate) serial: Range<usize>,
    /// The module part number, ASCII padded with spaces.
    pub(crate) part_number: Range<usize>,
}

/// DDR4: the base block (bytes 0 to 125, CRC at 126) and the second one (128 to 253, CRC at 254).
const DDR4_CRC_BLOCKS: [(Range<usize>, usize); 2] = [(0..126, 126), (128..254, 254)];
/// DDR5: the base configuration (bytes 0 to 509, CRC at 510).
const DDR5_CRC_BLOCKS: [(Range<usize>, usize); 1] = [(0..510, 510)];

/// The layout of `image`, if it is a DDR4 or DDR5 image of the full length.
pub(crate) fn layout(image: &[u8]) -> Option<Layout> {
    match (image.get(TYPE_BYTE).copied(), image.len()) {
        (Some(DDR4), 512) => Some(Layout {
            memory_type: MemoryType::Ddr4,
            crc_blocks: &DDR4_CRC_BLOCKS,
            manufacturer: 320..322,
            date: 323..325,
            serial: 325..329,
            part_number: 329..349,
        }),
        (Some(DDR5), 1024) => Some(Layout {
            memory_type: MemoryType::Ddr5,
            crc_blocks: &DDR5_CRC_BLOCKS,
            manufacturer: 512..514,
            date: 515..517,
            serial: 517..521,
            part_number: 521..551,
        }),
        _ => None,
    }
}

/// The CRC of the SPD: CRC-16 with the polynomial 0x1021, starting from 0 (CRC-16/XMODEM).
#[must_use]
pub fn crc16(bytes: &[u8]) -> u16 {
    let mut crc: u16 = 0;
    for byte in bytes {
        crc ^= u16::from(*byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 == 0 {
                crc << 1
            } else {
                (crc << 1) ^ 0x1021
            };
        }
    }
    crc
}

/// Whether every CRC of the layout matches.
fn crcs_match(image: &[u8], layout: &Layout) -> bool {
    layout.crc_blocks.iter().all(|(covered, at)| {
        let (Some(covered), Some(stored)) = (image.get(covered.clone()), image.get(*at..*at + 2))
        else {
            return false;
        };
        crc16(covered) == u16::from_le_bytes([stored[0], stored[1]])
    })
}

/// A JEP106 manufacturer: its bank (1 for the first, so the number of continuation codes plus one)
/// and its code with the odd-parity bit, as udev shows it (`Bank 6, Hex 0x9B`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct Manufacturer {
    /// The bank, from 1.
    pub bank: u8,
    /// The code, with its parity bit.
    pub code: u8,
}

/// Whether `byte` has an odd number of set bits, as every JEP106 byte must.
const fn odd_parity(byte: u8) -> bool {
    byte.count_ones() % 2 == 1
}

impl Manufacturer {
    /// The manufacturer of the two SPD bytes: continuation count and code, each with odd parity;
    /// `None` when either parity is wrong.
    #[must_use]
    pub const fn from_spd(continuation: u8, code: u8) -> Option<Self> {
        if !odd_parity(continuation) || !odd_parity(code) {
            return None;
        }
        Some(Self {
            bank: (continuation & 0x7F) + 1,
            code,
        })
    }

    /// The manufacturer udev shows as `Bank <n>, Hex 0x<code>`; `None` for another form, a bank of
    /// 0 or a code with the wrong parity (code 0 among them).
    #[must_use]
    pub fn from_udev(text: &str) -> Option<Self> {
        let (bank, code) = text.trim().split_once(',')?;
        let bank: u8 = bank.trim().strip_prefix("Bank ")?.parse().ok()?;
        let code = code
            .trim()
            .strip_prefix("Hex 0x")
            .or_else(|| code.trim().strip_prefix("Hex 0X"))?;
        let code = u8::from_str_radix(code, 16).ok()?;
        (bank >= 1 && odd_parity(code)).then_some(Self { bank, code })
    }
}

/// What identifies the module of an image whose type, length and CRCs are valid.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Identity {
    /// The memory type.
    pub memory_type: MemoryType,
    /// The module manufacturer; `None` when its parity is wrong.
    pub manufacturer: Option<Manufacturer>,
    /// The module serial, four bytes; private.
    #[serde(skip)]
    pub serial: Private<[u8; 4]>,
}

impl Identity {
    /// The class of the serial: a sentinel (all `0x00` or all `0xFF`) identifies nothing.
    #[must_use]
    pub fn serial_class(&self) -> SerialClass {
        classify_spd_serial(*self.serial.expose())
    }
}

/// Why an image has no identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, thiserror::Error)]
#[serde(rename_all = "snake_case")]
pub enum IdentityError {
    /// Not a DDR4 or DDR5 image of its full length.
    #[error("not a DDR4 or DDR5 image of its full length")]
    UnknownLayout,
    /// A base CRC does not match.
    #[error("a base CRC does not match")]
    Crc,
}

/// The identity of the module of `image`. The CRCs do not cover the manufacturing bytes, so a valid
/// CRC shows that the image is an SPD of its type, not that its serial is genuine.
///
/// # Errors
///
/// An [`IdentityError`] when the type, the length or a base CRC does not validate.
pub fn identity(image: &[u8]) -> Result<Identity, IdentityError> {
    let layout = layout(image).ok_or(IdentityError::UnknownLayout)?;
    if !crcs_match(image, &layout) {
        return Err(IdentityError::Crc);
    }
    let manufacturer = image
        .get(layout.manufacturer.clone())
        .and_then(|bytes| Manufacturer::from_spd(bytes[0], bytes[1]));
    let serial: [u8; 4] = image
        .get(layout.serial.clone())
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or(IdentityError::UnknownLayout)?;
    Ok(Identity {
        memory_type: layout.memory_type,
        manufacturer,
        serial: Private::new(serial),
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn crc16_is_xmodem() {
        assert_eq!(crc16(b"123456789"), 0x31C3);
        assert_eq!(crc16(&[]), 0);
    }

    #[test]
    fn the_desktop_pair_is_one_manufacturer() {
        let spd = Manufacturer::from_spd(0x85, 0x9B);
        assert_eq!(
            spd,
            Some(Manufacturer {
                bank: 6,
                code: 0x9B
            })
        );
        assert_eq!(Manufacturer::from_udev("Bank 6, Hex 0x9B"), spd);
    }

    #[test]
    fn a_wrong_parity_is_no_manufacturer() {
        assert_eq!(Manufacturer::from_spd(0x05, 0x9B), None);
        assert_eq!(Manufacturer::from_spd(0x85, 0x9A), None);
        assert_eq!(Manufacturer::from_spd(0x00, 0x00), None);
        assert_eq!(Manufacturer::from_udev("Bank 0, Hex 0x9B"), None);
        assert_eq!(Manufacturer::from_udev("Bank 1, Hex 0x00"), None);
        assert_eq!(Manufacturer::from_udev("Unknown"), None);
    }

    proptest! {
        #[test]
        fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..1100)) {
            let _ = identity(&bytes);
        }
    }
}
