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
//! Pure functions over `&[u8]`. [`identity`] decodes what identifies a module (its type, the base
//! CRCs, its manufacturer and serial), which the memory reader matches with the slots of the udev
//! database. [`decode`] reads what the module declares: its organisation and size, the JEDEC base
//! timings, the XMP 2.0 (DDR4) and XMP 3.0 (DDR5) profiles and the AMD EXPO ones (DDR5), each block
//! checked by its CRC where the format has one. Every offset is checked; a short or corrupt image
//! is an error or an absent field, never a panic.

use std::ops::Range;

use serde::{Deserialize, Serialize};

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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
    /// The manufacturer's specific data, free form, where some write a lot or serial code as text,
    /// and the reserved bytes after it, up to the XMP or EXPO block: DDR4 bytes 353 to 383, DDR5
    /// 555 to 639. No CRC covers them, and the decoder reads nothing from them.
    pub(crate) manufacturer_data: Range<usize>,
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
            manufacturer_data: 353..384,
        }),
        (Some(DDR5), 1024) => Some(Layout {
            memory_type: MemoryType::Ddr5,
            crc_blocks: &DDR5_CRC_BLOCKS,
            manufacturer: 512..514,
            date: 515..517,
            serial: 517..521,
            part_number: 521..551,
            manufacturer_data: 555..640,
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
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

    /// The name of a maker of memory chips, from JEP106; `None` for another manufacturer.
    #[must_use]
    pub const fn chip_maker(self) -> Option<&'static str> {
        Some(match (self.bank, self.code) {
            (1, 0x2C) => "Micron Technology",
            (1, 0xAD) => "SK hynix",
            (1, 0xCE) => "Samsung",
            (1, 0xDA) => "Winbond Electronics",
            (1, 0xFE) => "Elpida",
            (4, 0x0B) => "Nanya Technology",
            _ => return None,
        })
    }
}

/// What identifies the module of an image whose type, length and CRCs are valid.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, thiserror::Error)]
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

/// Whether a block's CRC matches what it covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Crc {
    /// The stored CRC is the CRC of the covered bytes.
    Valid,
    /// It is not: the block is corrupt or was edited without its CRC.
    Invalid,
}

impl Crc {
    fn of(image: &[u8], covered: Range<usize>, at: usize) -> Self {
        match (image.get(covered), le16(image, at)) {
            (Some(covered), Some(stored)) if crc16(covered) == stored => Self::Valid,
            _ => Self::Invalid,
        }
    }
}

/// A block checked by its own CRC: its contents only when the CRC matches.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Checked<T> {
    /// The CRC matches.
    Valid(T),
    /// The CRC does not match, so nothing in the block is used.
    BadCrc,
}

/// The kind of module (DDR4 byte 3, DDR5 byte 3, bits 3 to 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModuleType {
    /// Registered DIMM.
    Rdimm,
    /// Unbuffered DIMM.
    Udimm,
    /// Small-outline DIMM.
    SoDimm,
    /// Load-reduced DIMM.
    Lrdimm,
    /// Another code, as found.
    Other(u8),
}

impl ModuleType {
    const fn from_code(code: u8) -> Self {
        match code & 0x0F {
            1 => Self::Rdimm,
            2 => Self::Udimm,
            3 => Self::SoDimm,
            4 => Self::Lrdimm,
            other => Self::Other(other),
        }
    }
}

/// How the module is built from its SDRAM devices.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Organisation {
    /// Package ranks of the module (DDR5: per channel).
    pub ranks: u8,
    /// Data bits of one SDRAM device: 4, 8, 16 or 32.
    pub device_width: u8,
    /// Data bits of the module, without the ECC bits (DDR5: every subchannel together).
    pub bus_width: u8,
    /// Whether the module carries ECC bits.
    pub ecc: bool,
    /// The capacity in bytes; `None` for a code this decoder does not know, or an asymmetric
    /// DDR5 module.
    pub size_bytes: Option<u64>,
}

/// The times of a profile, in picoseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Timings {
    /// Clock period, tCK.
    pub tck_ps: u32,
    /// CAS latency time, tAA.
    pub taa_ps: u32,
    /// Activate to read or write, tRCD.
    pub trcd_ps: u32,
    /// Precharge, tRP.
    pub trp_ps: u32,
    /// Activate to precharge, tRAS.
    pub tras_ps: u32,
    /// Activate to activate or refresh, tRC.
    pub trc_ps: u32,
    /// Write recovery, tWR; `None` where the profile does not carry it (XMP 2.0).
    pub twr_ps: Option<u32>,
    /// Refresh recovery, tRFC1 (DDR5 stores it in nanoseconds).
    pub trfc1_ps: u32,
}

/// The primary timings in clock cycles at the profile's own clock, rounded as JEDEC specifies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Cycles {
    /// CAS latency.
    pub cl: u32,
    /// tRCD.
    pub trcd: u32,
    /// tRP.
    pub trp: u32,
    /// tRAS.
    pub tras: u32,
}

/// The supply voltages of a profile, in millivolts; `None` where the profile does not say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Voltages {
    /// VDD, the DRAM core supply (DDR4: the only one).
    pub vdd_mv: Option<u32>,
    /// VDDQ, the DDR5 I/O supply.
    pub vddq_mv: Option<u32>,
    /// VPP, the DDR5 wordline supply.
    pub vpp_mv: Option<u32>,
}

/// One way to run the module: the JEDEC base settings, or an XMP or EXPO profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Profile {
    /// The data rate in MT/s, as its speed grade is named (DDR4-2666 for a tCK of 750 ps).
    pub data_rate_mts: u32,
    /// The primary timings in cycles.
    pub cycles: Cycles,
    /// The times.
    pub timings: Timings,
    /// The voltages.
    pub voltages: Voltages,
}

impl Profile {
    /// The profile of `timings`; `None` when the clock period is 0 or 1 ps, which no profile has.
    fn new(memory_type: MemoryType, timings: Timings, voltages: Voltages) -> Option<Self> {
        let tck = timings.tck_ps;
        let cycles = |time| nck(memory_type, time, tck);
        Some(Self {
            data_rate_mts: data_rate_mts(tck)?,
            cycles: Cycles {
                cl: cycles(timings.taa_ps)?,
                trcd: cycles(timings.trcd_ps)?,
                trp: cycles(timings.trp_ps)?,
                tras: cycles(timings.tras_ps)?,
            },
            timings,
            voltages,
        })
    }
}

/// An XMP or EXPO profile: its number from 1, the name the vendor gave it (XMP 3.0) and its
/// settings when its block's CRC matches (XMP 2.0 has no CRC).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedProfile {
    /// The profile number, from 1.
    pub number: u8,
    /// The name the vendor stored for it, if any (XMP 3.0).
    pub profile_name: Option<String>,
    /// Its settings.
    pub profile: Checked<Profile>,
}

/// The XMP versions this decoder knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum XmpVersion {
    /// XMP 2.0, on DDR4.
    V2,
    /// XMP 3.0, on DDR5.
    V3,
}

/// Intel Extreme Memory Profiles: the enabled profiles that have a clock.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Xmp {
    /// The version.
    pub version: XmpVersion,
    /// The profiles.
    pub profiles: Vec<NamedProfile>,
}

/// AMD Extended Profiles for Overclocking: the enabled profiles that have a clock.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Expo {
    /// The profiles.
    pub profiles: Vec<NamedProfile>,
}

/// What an image declares about its module. The serial is left out: [`identity`] reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spd {
    /// The memory type.
    pub memory_type: MemoryType,
    /// The base CRCs, the ones [`identity`] requires: `Invalid` when any of them fails, and then
    /// every other field is read from a corrupt image.
    pub base_crc: Crc,
    /// The kind of module.
    pub module_type: ModuleType,
    /// How the module is built; `None` for codes this decoder does not know.
    pub organisation: Option<Organisation>,
    /// The module manufacturer; `None` when its parity is wrong.
    pub manufacturer: Option<Manufacturer>,
    /// The manufacturer of the SDRAM devices.
    pub dram_manufacturer: Option<Manufacturer>,
    /// The module part number, printable ASCII without its padding.
    pub part_number: Option<String>,
    /// The JEDEC base settings: the fastest speed grade the module declares.
    pub jedec: Option<Profile>,
    /// The XMP block, if the image has one.
    pub xmp: Option<Checked<Xmp>>,
    /// The EXPO block, if the image has one (DDR5 only).
    pub expo: Option<Checked<Expo>>,
    /// When the module was made. Not serialised: the published snapshots of the captures are
    /// kept byte for byte as captured.
    #[serde(skip)]
    pub made: Option<Made>,
}

/// When a module was made, as its image declares it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Made {
    /// The year: 2021.
    pub year: u16,
    /// The week of the year, 1 to 53.
    pub week: u8,
}

/// The standard speed grades, fastest first, with the clock period JEDEC gives each, in ps.
const DDR4_GRADES: [(u32, u32); 7] = [
    (3200, 625),
    (2933, 682),
    (2666, 750),
    (2400, 833),
    (2133, 938),
    (1866, 1071),
    (1600, 1250),
];
const DDR5_GRADES: [(u32, u32); 15] = [
    (8800, 227),
    (8400, 238),
    (8000, 250),
    (7600, 263),
    (7200, 277),
    (6800, 294),
    (6400, 312),
    (6000, 333),
    (5600, 357),
    (5200, 384),
    (4800, 416),
    (4400, 454),
    (4000, 500),
    (3600, 555),
    (3200, 625),
];

impl Spd {
    /// The JEDEC settings at the module's own standard grade and the next slower ones, at most
    /// `count`, fastest first: its timings counted in the clocks of each grade. A module declares
    /// one set of timings, which hold at every slower grade.
    #[must_use]
    pub fn standard_profiles(&self, count: usize) -> Vec<Profile> {
        let Some(jedec) = &self.jedec else {
            return Vec::new();
        };
        let grades: &[(u32, u32)] = match self.memory_type {
            MemoryType::Ddr4 => &DDR4_GRADES,
            MemoryType::Ddr5 => &DDR5_GRADES,
        };
        grades
            .iter()
            .filter(|(rate, _)| *rate <= jedec.data_rate_mts)
            .filter_map(|(rate, tck_ps)| {
                if *rate == jedec.data_rate_mts {
                    return Some(*jedec);
                }
                let timings = Timings {
                    tck_ps: *tck_ps,
                    ..jedec.timings
                };
                Profile::new(self.memory_type, timings, jedec.voltages)
            })
            .take(count)
            .collect()
    }
}

/// The manufacturing date of an image, two binary-coded decimal bytes: the year after 2000 and the
/// week. `None` for a byte that is no such number, or a week out of range.
fn made(bytes: &[u8]) -> Option<Made> {
    let bcd = |byte: u8| {
        let (high, low) = (byte >> 4, byte & 0x0f);
        (high < 10 && low < 10).then_some(high * 10 + low)
    };
    let year = bcd(*bytes.first()?)?;
    let week = bcd(*bytes.get(1)?)?;
    (1..=53).contains(&week).then(|| Made {
        year: 2000 + u16::from(year),
        week,
    })
}

/// An image whose type or length this decoder does not know.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, thiserror::Error)]
#[error("not a DDR4 or DDR5 image of its full length")]
pub struct UnknownLayout;

/// Decodes what `image` declares about its module.
///
/// # Errors
///
/// [`UnknownLayout`] when the image is not a DDR4 or DDR5 image of its full length.
pub fn decode(image: &[u8]) -> Result<Spd, UnknownLayout> {
    let layout = layout(image).ok_or(UnknownLayout)?;
    let base_crc = if crcs_match(image, &layout) {
        Crc::Valid
    } else {
        Crc::Invalid
    };
    let manufacturer = |at: usize| {
        let bytes = image.get(at..at + 2)?;
        Manufacturer::from_spd(bytes[0], bytes[1])
    };
    let module_type = ModuleType::from_code(image.get(3).copied().unwrap_or_default());
    let part_number = image.get(layout.part_number.clone()).and_then(part_number);
    let made = image.get(layout.date.clone()).and_then(made);
    Ok(match layout.memory_type {
        MemoryType::Ddr4 => Spd {
            memory_type: MemoryType::Ddr4,
            base_crc,
            module_type,
            organisation: ddr4_organisation(image),
            manufacturer: manufacturer(layout.manufacturer.start),
            dram_manufacturer: manufacturer(DDR4_DRAM_MANUFACTURER),
            part_number,
            jedec: ddr4_jedec(image),
            xmp: ddr4_xmp(image),
            expo: None,
            made,
        },
        MemoryType::Ddr5 => Spd {
            memory_type: MemoryType::Ddr5,
            base_crc,
            module_type,
            organisation: ddr5_organisation(image),
            manufacturer: manufacturer(layout.manufacturer.start),
            dram_manufacturer: manufacturer(DDR5_DRAM_MANUFACTURER),
            part_number,
            jedec: ddr5_jedec(image),
            xmp: ddr5_xmp(image),
            expo: ddr5_expo(image),
            made,
        },
    })
}

/// Where the SDRAM manufacturer is: DDR4 bytes 350 and 351, DDR5 bytes 552 and 553.
const DDR4_DRAM_MANUFACTURER: usize = 350;
const DDR5_DRAM_MANUFACTURER: usize = 552;

/// The byte at `at`.
fn byte(image: &[u8], at: usize) -> Option<u8> {
    image.get(at).copied()
}

/// The two bytes at `at`, least significant first.
fn le16(image: &[u8], at: usize) -> Option<u16> {
    let bytes = image.get(at..at + 2)?;
    Some(u16::from_le_bytes([bytes[0], bytes[1]]))
}

/// A part number: printable ASCII once the padding (spaces and NULs) is cut; `None` when
/// nothing is left or a byte is not printable.
fn part_number(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?;
    let text = text.trim_end_matches([' ', '\0']).trim_start();
    (!text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_graphic() || byte == b' '))
    .then(|| text.to_owned())
}

/// The data rate of a clock period, as its speed grade is named. A grade's period is rounded or
/// truncated to the picosecond, so the rates the period can stand for lie strictly between
/// 2,000,000 / (tCK + 1) and 2,000,000 / (tCK - 1); the one taken is a multiple of 100 there, else
/// a multiple of 100/3 rounded down (DDR4-2666, DDR4-2933), else the rate itself rounded.
fn data_rate_mts(tck_ps: u32) -> Option<u32> {
    /// 2,000,000 MT/s times picoseconds, in thirds of MT/s, so that both kinds of grade are
    /// integers.
    const THIRDS: u64 = 6_000_000;
    if tck_ps < 2 {
        return None;
    }
    let tck = u64::from(tck_ps);
    let fits = |thirds: u64| thirds * (tck + 1) > THIRDS && thirds * (tck - 1) < THIRDS;
    let nearest = |step: u64| {
        let low = THIRDS / tck / step * step;
        [low, low + step]
            .into_iter()
            .filter(|thirds| fits(*thirds))
            .min_by_key(|thirds| (thirds * tck).abs_diff(THIRDS))
    };
    let rate = nearest(300)
        .or_else(|| nearest(100))
        .map_or_else(|| (2_000_000 + tck / 2) / tck, |thirds| thirds / 3);
    u32::try_from(rate).ok()
}

/// A time in clock cycles, by the rounding JEDEC specifies for the memory type: DDR4 takes
/// up to 2.6 % off before rounding up (correction factor 0.974), DDR5 0.3 % (factor 0.997).
fn nck(memory_type: MemoryType, time_ps: u32, tck_ps: u32) -> Option<u32> {
    let time = u64::from(time_ps);
    let tck = u64::from(tck_ps);
    if tck == 0 {
        return None;
    }
    let cycles = match memory_type {
        MemoryType::Ddr4 => (time * 1000 / tck + 974) / 1000,
        MemoryType::Ddr5 => (time * 997 / tck + 1000) / 1000,
    };
    u32::try_from(cycles).ok()
}

/// DDR4: a time in medium timebase units (125 ps) corrected by a fine one (1 ps, signed).
fn ddr4_time(medium: u16, fine: Option<u8>) -> Option<u32> {
    let fine = fine.map_or(0, |fine| i64::from(fine.cast_signed()));
    u32::try_from(i64::from(medium) * 125 + fine).ok()
}

/// DDR4 timebases (byte 17): this decoder knows only 125 ps and 1 ps, code 0.
const DDR4_TIMEBASES: usize = 17;

fn ddr4_jedec(image: &[u8]) -> Option<Profile> {
    if byte(image, DDR4_TIMEBASES)? != 0 {
        return None;
    }
    let at = |offset| byte(image, offset).map(u16::from);
    let upper = byte(image, 27)?;
    let timings = Timings {
        tck_ps: ddr4_time(at(18)?, byte(image, 125))?,
        taa_ps: ddr4_time(at(24)?, byte(image, 123))?,
        trcd_ps: ddr4_time(at(25)?, byte(image, 122))?,
        trp_ps: ddr4_time(at(26)?, byte(image, 121))?,
        tras_ps: ddr4_time((u16::from(upper & 0x0F) << 8) | at(28)?, None)?,
        trc_ps: ddr4_time((u16::from(upper >> 4) << 8) | at(29)?, byte(image, 120))?,
        twr_ps: ddr4_time((u16::from(byte(image, 41)? & 0x0F) << 8) | at(42)?, None),
        trfc1_ps: ddr4_time(le16(image, 30)?, None)?,
    };
    // Byte 11 bit 0: the module runs at the DDR4 nominal 1.2 V.
    let voltages = Voltages {
        vdd_mv: (byte(image, 11)? & 1 == 1).then_some(1200),
        ..Voltages::default()
    };
    Profile::new(MemoryType::Ddr4, timings, voltages)
}

/// DDR4 XMP 2.0: the header at byte 384, then two profiles of 47 bytes from byte 393. The times
/// use the JEDEC timebases; the block carries no CRC.
const DDR4_XMP: usize = 384;
const DDR4_XMP_PROFILES: usize = 393;
const DDR4_XMP_PROFILE_SIZE: usize = 47;
const XMP_MAGIC: [u8; 2] = [0x0C, 0x4A];

fn ddr4_xmp(image: &[u8]) -> Option<Checked<Xmp>> {
    if image.get(DDR4_XMP..DDR4_XMP + 2)? != XMP_MAGIC || byte(image, DDR4_XMP + 3)? >> 4 != 2 {
        return None;
    }
    let enabled = byte(image, DDR4_XMP + 2)?;
    let profiles = (0..2_u8)
        .filter(|index| (enabled >> index) & 1 == 1)
        .filter_map(|index| {
            let base = DDR4_XMP_PROFILES + DDR4_XMP_PROFILE_SIZE * usize::from(index);
            Some(NamedProfile {
                number: index + 1,
                profile_name: None,
                profile: Checked::Valid(ddr4_xmp_profile(image, base)?),
            })
        })
        .collect();
    Some(Checked::Valid(Xmp {
        version: XmpVersion::V2,
        profiles,
    }))
}

/// One XMP 2.0 profile: the voltage at its first byte, the medium-timebase times from its fourth,
/// the fine corrections from its 33rd byte on, in the reverse order of the JEDEC ones.
fn ddr4_xmp_profile(image: &[u8], base: usize) -> Option<Profile> {
    let at = |offset: usize| byte(image, base + offset).map(u16::from);
    let fine = |offset: usize| byte(image, base + offset);
    let upper = byte(image, base + 11)?;
    let timings = Timings {
        tck_ps: ddr4_time(at(3)?, fine(38))?,
        taa_ps: ddr4_time(at(8)?, fine(37))?,
        trcd_ps: ddr4_time(at(9)?, fine(36))?,
        trp_ps: ddr4_time(at(10)?, fine(35))?,
        tras_ps: ddr4_time((u16::from(upper & 0x0F) << 8) | at(12)?, None)?,
        trc_ps: ddr4_time((u16::from(upper >> 4) << 8) | at(13)?, fine(34))?,
        twr_ps: None,
        trfc1_ps: ddr4_time(le16(image, base + 14)?, None)?,
    };
    // Bit 7 whole volts, bits 6 to 0 hundredths.
    let voltage = byte(image, base)?;
    let voltages = Voltages {
        vdd_mv: (voltage != 0)
            .then(|| u32::from(voltage >> 7) * 1000 + u32::from(voltage & 0x7F) * 10),
        ..Voltages::default()
    };
    Profile::new(MemoryType::Ddr4, timings, voltages)
}

/// A DDR5 time: picoseconds, least significant byte first.
fn ddr5_time(image: &[u8], at: usize) -> Option<u32> {
    le16(image, at).map(u32::from)
}

/// A DDR5 refresh time: nanoseconds, least significant byte first.
fn ddr5_refresh(image: &[u8], at: usize) -> Option<u32> {
    le16(image, at).map(|ns| u32::from(ns) * 1000)
}

/// An XMP 3.0 or EXPO voltage: bits 7 to 5 whole volts, bits 4 to 0 steps of 50 mV; 0 says
/// nothing.
fn ddr5_voltage(image: &[u8], at: usize) -> Option<u32> {
    let code = byte(image, at)?;
    (code != 0).then(|| u32::from(code >> 5) * 1000 + u32::from(code & 0x1F) * 50)
}

/// DDR5 times at `base`: tCK, then from `primary` on tAA, tRCD, tRP, tRAS, tRC and tWR in
/// picoseconds and tRFC1 in nanoseconds, two bytes each.
fn ddr5_timings(image: &[u8], tck: usize, primary: usize) -> Option<Timings> {
    Some(Timings {
        tck_ps: ddr5_time(image, tck)?,
        taa_ps: ddr5_time(image, primary)?,
        trcd_ps: ddr5_time(image, primary + 2)?,
        trp_ps: ddr5_time(image, primary + 4)?,
        tras_ps: ddr5_time(image, primary + 6)?,
        trc_ps: ddr5_time(image, primary + 8)?,
        twr_ps: Some(ddr5_time(image, primary + 10)?),
        trfc1_ps: ddr5_refresh(image, primary + 12)?,
    })
}

fn ddr5_jedec(image: &[u8]) -> Option<Profile> {
    // Bytes 16 to 18, bits 7 to 4: 0 is the nominal VDD 1.1 V, VDDQ 1.1 V and VPP 1.8 V.
    let nominal = |at: usize, millivolts: u32| (byte(image, at)? >> 4 == 0).then_some(millivolts);
    let voltages = Voltages {
        vdd_mv: nominal(16, 1100),
        vddq_mv: nominal(17, 1100),
        vpp_mv: nominal(18, 1800),
    };
    Profile::new(MemoryType::Ddr5, ddr5_timings(image, 20, 30)?, voltages)
}

/// DDR5 XMP 3.0: a 64-byte header at byte 640 (magic, version 3.0, the enable bits of the three
/// vendor profiles, their 16-byte names from byte 654, a CRC in its last two bytes), then the
/// profiles, 64 bytes each from byte 704, each with its CRC in its last two bytes. The two user
/// profiles that follow are not decoded.
const DDR5_XMP: usize = 640;
const DDR5_XMP_BLOCK: usize = 64;
const DDR5_XMP_NAMES: usize = 654;
const XMP_NAME: usize = 16;

/// The bytes of `image` that hold binary fields this decoder knows, or the part number: the base
/// configuration, the manufacturing fields, and the XMP and EXPO structures where their magic is
/// present. The capture validator does not scan them for identifier shapes; the rest of the image
/// (the manufacturer-specific bytes, the XMP 3.0 profile names, the end-user bytes no structure
/// claims) it does.
pub(crate) fn binary_fields(image: &[u8]) -> Vec<Range<usize>> {
    let Some(layout) = layout(image) else {
        return Vec::new();
    };
    match layout.memory_type {
        MemoryType::Ddr4 => {
            // The base configuration, the module-specific bytes and the manufacturing fields up to
            // the SDRAM stepping; then XMP 2.0: its header and two profiles.
            let mut fields = Vec::new();
            fields.push(0..DDR4_MANUFACTURER_SPECIFIC);
            if image.get(DDR4_XMP..DDR4_XMP + 2) == Some(XMP_MAGIC.as_slice()) {
                fields.push(DDR4_XMP..DDR4_XMP_PROFILES + 2 * DDR4_XMP_PROFILE_SIZE);
            }
            fields
        }
        MemoryType::Ddr5 => {
            let mut fields = Vec::new();
            fields.push(0..DDR5_MANUFACTURER_SPECIFIC);
            if image.get(DDR5_XMP..DDR5_XMP + 2) == Some(XMP_MAGIC.as_slice()) {
                // The header but its names, then the three vendor profiles.
                fields.push(DDR5_XMP..DDR5_XMP_NAMES);
                fields.push(DDR5_XMP_NAMES + 3 * XMP_NAME..DDR5_XMP + 4 * DDR5_XMP_BLOCK);
            }
            if has_expo(image) {
                fields.push(DDR5_EXPO..DDR5_EXPO + DDR5_EXPO_BLOCK);
            }
            fields
        }
    }
}

/// Where the manufacturer-specific bytes start: DDR4 byte 353, DDR5 byte 555.
const DDR4_MANUFACTURER_SPECIFIC: usize = 353;
const DDR5_MANUFACTURER_SPECIFIC: usize = 555;

/// Whether the image has the EXPO magic, whose block takes the place of XMP profile 3.
fn has_expo(image: &[u8]) -> bool {
    image.get(DDR5_EXPO..DDR5_EXPO + 4) == Some(b"EXPO".as_slice())
}

fn ddr5_xmp(image: &[u8]) -> Option<Checked<Xmp>> {
    if image.get(DDR5_XMP..DDR5_XMP + 2)? != XMP_MAGIC || byte(image, DDR5_XMP + 2)? != 0x30 {
        return None;
    }
    if Crc::of(
        image,
        DDR5_XMP..DDR5_XMP + DDR5_XMP_BLOCK - 2,
        DDR5_XMP + DDR5_XMP_BLOCK - 2,
    ) == Crc::Invalid
    {
        return Some(Checked::BadCrc);
    }
    let enabled = byte(image, DDR5_XMP + 3)?;
    // An EXPO block takes the place of profile 3.
    let vendor_profiles = if has_expo(image) { 2 } else { 3 };
    let profiles = (0..vendor_profiles)
        .filter(|index| (enabled >> index) & 1 == 1)
        .filter_map(|index| {
            let index_usize = usize::from(index);
            let base = DDR5_XMP + DDR5_XMP_BLOCK * (index_usize + 1);
            let name_at = DDR5_XMP_NAMES + XMP_NAME * index_usize;
            let profile_name = image.get(name_at..name_at + XMP_NAME).and_then(part_number);
            let crc = Crc::of(
                image,
                base..base + DDR5_XMP_BLOCK - 2,
                base + DDR5_XMP_BLOCK - 2,
            );
            let profile = match crc {
                Crc::Invalid => Checked::BadCrc,
                Crc::Valid => {
                    let voltages = Voltages {
                        vpp_mv: ddr5_voltage(image, base),
                        vdd_mv: ddr5_voltage(image, base + 1),
                        vddq_mv: ddr5_voltage(image, base + 2),
                    };
                    Checked::Valid(Profile::new(
                        MemoryType::Ddr5,
                        ddr5_timings(image, base + 5, base + 13)?,
                        voltages,
                    )?)
                }
            };
            Some(NamedProfile {
                number: index + 1,
                profile_name,
                profile,
            })
        })
        .collect();
    Some(Checked::Valid(Xmp {
        version: XmpVersion::V3,
        profiles,
    }))
}

/// DDR5 EXPO: a 128-byte block at byte 832 with its CRC in its last two bytes: the magic `EXPO`,
/// the revision, the enable bits of its two profiles (bits 0 and 4 of byte 837), then the
/// profiles, 40 bytes each from byte 842.
const DDR5_EXPO: usize = 832;
const DDR5_EXPO_BLOCK: usize = 128;
const DDR5_EXPO_PROFILES: usize = 842;
const DDR5_EXPO_PROFILE_SIZE: usize = 40;

fn ddr5_expo(image: &[u8]) -> Option<Checked<Expo>> {
    if !has_expo(image) {
        return None;
    }
    if Crc::of(
        image,
        DDR5_EXPO..DDR5_EXPO + DDR5_EXPO_BLOCK - 2,
        DDR5_EXPO + DDR5_EXPO_BLOCK - 2,
    ) == Crc::Invalid
    {
        return Some(Checked::BadCrc);
    }
    let enabled = byte(image, DDR5_EXPO + 5)?;
    let profiles = (0..2_u8)
        .filter(|index| (enabled >> (4 * index)) & 1 == 1)
        .filter_map(|index| {
            let base = DDR5_EXPO_PROFILES + DDR5_EXPO_PROFILE_SIZE * usize::from(index);
            let voltages = Voltages {
                vdd_mv: ddr5_voltage(image, base),
                vddq_mv: ddr5_voltage(image, base + 1),
                vpp_mv: ddr5_voltage(image, base + 2),
            };
            Some(NamedProfile {
                number: index + 1,
                profile_name: None,
                profile: Checked::Valid(Profile::new(
                    MemoryType::Ddr5,
                    ddr5_timings(image, base + 4, base + 6)?,
                    voltages,
                )?),
            })
        })
        .collect();
    Some(Checked::Valid(Expo { profiles }))
}

/// DDR4 organisation: bytes 4 (density per die), 6 (package), 12 (ranks and device width) and 13
/// (bus width and ECC).
fn ddr4_organisation(image: &[u8]) -> Option<Organisation> {
    let density = byte(image, 4)?;
    let package = byte(image, 6)?;
    let organisation = byte(image, 12)?;
    let bus = byte(image, 13)?;
    let device_width = width(organisation & 0x07)?;
    let bus_width = bus_width(bus & 0x07)?;
    let ranks = ((organisation >> 3) & 0x07) + 1;
    // 3DS packages (signal loading 2) stack dies as logical ranks.
    let logical = if package & 0x03 == 2 {
        u64::from(ranks) * u64::from(((package >> 4) & 0x07) + 1)
    } else {
        u64::from(ranks)
    };
    let die_mbit: Option<u64> = match density & 0x0F {
        code @ 0..=7 => Some(256 << code),
        8 => Some(12 * 1024),
        9 => Some(24 * 1024),
        _ => None,
    };
    Some(Organisation {
        ranks,
        device_width,
        bus_width,
        ecc: (bus >> 3) & 0x03 == 1,
        size_bytes: die_mbit
            .map(|die| die * 1024 * 1024 / 8 * u64::from(bus_width / device_width) * logical)
            // A device wider than the bus is no module.
            .filter(|size| *size != 0),
    })
}

/// DDR5 organisation: bytes 4 (density and dies per package of the first SDRAM), 6 (its width),
/// 234 (ranks per channel, asymmetry) and 235 (subchannels, their width and ECC).
fn ddr5_organisation(image: &[u8]) -> Option<Organisation> {
    let density = byte(image, 4)?;
    let device_width = width(byte(image, 6)? >> 5)?;
    let organisation = byte(image, 234)?;
    let channels = byte(image, 235)?;
    let ranks = ((organisation >> 3) & 0x07) + 1;
    let subchannels = ((channels >> 5) & 0x03) + 1;
    let subchannel_width = bus_width(channels & 0x07)?;
    let die_gbit: Option<u64> = match density & 0x1F {
        1 => Some(4),
        2 => Some(8),
        3 => Some(12),
        4 => Some(16),
        5 => Some(24),
        6 => Some(32),
        7 => Some(48),
        8 => Some(64),
        _ => None,
    };
    let dies: Option<u64> = match density >> 5 {
        0 => Some(1),
        1 | 2 => Some(2),
        3 => Some(4),
        4 => Some(8),
        5 => Some(16),
        _ => None,
    };
    let asymmetric = (organisation >> 6) & 1 == 1;
    let size_bytes = match (die_gbit, dies, asymmetric) {
        (Some(die), Some(dies), false) => Some(
            u64::from(subchannels)
                * u64::from(subchannel_width / device_width)
                * die
                * dies
                * u64::from(ranks)
                * (1 << 30)
                / 8,
        )
        // A device wider than the subchannel is no module.
        .filter(|size| *size != 0),
        _ => None,
    };
    Some(Organisation {
        ranks,
        device_width,
        bus_width: subchannels.checked_mul(subchannel_width)?,
        ecc: (channels >> 3) & 0x03 != 0,
        size_bytes,
    })
}

/// A device width code: 4, 8, 16 or 32 bits.
fn width(code: u8) -> Option<u8> {
    (code <= 3).then(|| 4 << code)
}

/// A bus width code: 8, 16, 32 or 64 bits.
fn bus_width(code: u8) -> Option<u8> {
    (code <= 3).then(|| 8 << code)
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

    #[test]
    fn data_rates_are_named_as_their_grades() {
        for (tck, rate) in [
            (1250, 1600),
            (1071, 1866),
            (938, 2133),
            (833, 2400),
            (750, 2666),
            (682, 2933),
            (625, 3200),
            (555, 3600),
            (500, 4000),
            (416, 4800),
            (357, 5600),
            (333, 6000),
            (312, 6400),
            (294, 6800),
            (277, 7200),
            (263, 7600),
            (250, 8000),
        ] {
            assert_eq!(data_rate_mts(tck), Some(rate), "tCK {tck} ps");
        }
        assert_eq!(data_rate_mts(0), None);
        assert_eq!(data_rate_mts(1), None);
        assert_eq!(data_rate_mts(2), Some(1_000_000));
    }

    #[test]
    fn cycles_round_up_past_the_guard_band() {
        assert_eq!(nck(MemoryType::Ddr4, 14_250, 750), Some(19));
        assert_eq!(nck(MemoryType::Ddr4, 13_750, 750), Some(19));
        assert_eq!(nck(MemoryType::Ddr4, 14_260, 750), Some(19), "within 2.6 %");
        assert_eq!(nck(MemoryType::Ddr5, 16_640, 416), Some(40));
        assert_eq!(nck(MemoryType::Ddr5, 16_700, 416), Some(41), "beyond 0.3 %");
        assert_eq!(nck(MemoryType::Ddr5, 1, 0), None);
    }

    #[test]
    fn the_date_a_module_was_made_is_two_bcd_bytes() {
        assert_eq!(
            made(&[0x21, 0x32]),
            Some(Made {
                year: 2021,
                week: 32
            })
        );
        assert_eq!(made(&[0x5A, 0x10]), None, "not a BCD year");
        assert_eq!(made(&[0x21, 0x1F]), None, "not a BCD week");
        assert_eq!(made(&[0x21, 0x00]), None, "week 0");
        assert_eq!(made(&[0x21, 0x54]), None, "week 54");
        assert_eq!(made(&[0x21]), None, "one byte");
    }

    #[test]
    fn chip_makers_are_named_from_jep106() {
        let maker = |bank, code| Manufacturer { bank, code }.chip_maker();
        assert_eq!(maker(1, 0x2C), Some("Micron Technology"));
        assert_eq!(maker(1, 0xAD), Some("SK hynix"));
        assert_eq!(maker(1, 0xCE), Some("Samsung"));
        assert_eq!(maker(4, 0x0B), Some("Nanya Technology"));
        assert_eq!(maker(6, 0x9B), None, "a module maker, not a chip maker");
    }

    /// A module of `memory_type` whose JEDEC profile is `timings`.
    fn module(memory_type: MemoryType, timings: Timings) -> Spd {
        Spd {
            memory_type,
            base_crc: Crc::Valid,
            module_type: ModuleType::Udimm,
            organisation: None,
            manufacturer: None,
            dram_manufacturer: None,
            part_number: None,
            jedec: Profile::new(memory_type, timings, Voltages::default()),
            xmp: None,
            expo: None,
            made: None,
        }
    }

    /// The data rate and the primary cycles of each profile.
    fn grades(profiles: &[Profile]) -> Vec<(u32, [u32; 4])> {
        profiles
            .iter()
            .map(|profile| {
                let cycles = &profile.cycles;
                (
                    profile.data_rate_mts,
                    [cycles.cl, cycles.trcd, cycles.trp, cycles.tras],
                )
            })
            .collect()
    }

    #[test]
    fn standard_profiles_count_the_module_s_times_at_slower_grades() {
        let times = |tck_ps, taa_ps, tras_ps| Timings {
            tck_ps,
            taa_ps,
            trcd_ps: taa_ps,
            trp_ps: taa_ps,
            tras_ps,
            trc_ps: taa_ps + tras_ps,
            twr_ps: None,
            trfc1_ps: 350_000,
        };
        let ddr4 = module(MemoryType::Ddr4, times(750, 13_750, 32_000));
        assert_eq!(
            grades(&ddr4.standard_profiles(3)),
            [
                (2666, [19, 19, 19, 43]),
                (2400, [17, 17, 17, 39]),
                (2133, [15, 15, 15, 35]),
            ]
        );
        assert_eq!(ddr4.standard_profiles(1).len(), 1);
        let ddr5 = module(MemoryType::Ddr5, times(416, 16_640, 32_000));
        assert_eq!(
            grades(&ddr5.standard_profiles(3)),
            [
                (4800, [40, 40, 40, 77]),
                (4400, [37, 37, 37, 71]),
                (4000, [34, 34, 34, 64]),
            ]
        );
        let slowest = module(MemoryType::Ddr4, times(1250, 13_750, 35_000));
        assert_eq!(
            grades(&slowest.standard_profiles(3)).len(),
            1,
            "no slower grade"
        );
        let without = Spd {
            jedec: None,
            ..ddr4
        };
        assert_eq!(without.standard_profiles(3), [] as [crate::spd::Profile; 0]);
    }

    /// An image of `length` bytes of the memory type `kind`, the rest arbitrary.
    fn typed(kind: u8, length: usize) -> impl Strategy<Value = Vec<u8>> {
        proptest::collection::vec(any::<u8>(), length).prop_map(move |mut bytes| {
            bytes[TYPE_BYTE] = kind;
            bytes
        })
    }

    proptest! {
        #[test]
        fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..1100)) {
            let _ = identity(&bytes);
            let _ = decode(&bytes);
        }

        #[test]
        fn arbitrary_images_of_a_known_type_never_panic(
            bytes in prop_oneof![typed(DDR4, 512), typed(DDR5, 1024)],
        ) {
            prop_assert!(decode(&bytes).is_ok());
            let _ = identity(&bytes);
        }

        #[test]
        fn data_rates_never_panic(tck in any::<u32>()) {
            let _ = data_rate_mts(tck);
            let _ = nck(MemoryType::Ddr4, tck, tck);
            let _ = nck(MemoryType::Ddr5, u32::MAX, tck);
        }
    }
}
