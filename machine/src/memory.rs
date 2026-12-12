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

//! Memory: totals and swap, pressure, the modules in their slots (udev) and their SPD images.
//!
//! An SPD image is assigned to a slot only on positive identification: its valid serial and
//! manufacturer equal those of exactly one slot in the udev database. Otherwise it stays unassigned
//! ("SPD found, slot unknown"), never paired by order: a laptop can expose one image for two
//! modules.

use serde::{Deserialize, Serialize};

use crate::{
    private::Private,
    reading::{Reading, Reason},
    redact::{SerialClass, classify_text_serial},
    root::{Bound, Root},
    spd::{self, Identity, Manufacturer},
};

const MEMINFO: &str = "/proc/meminfo";
const PRESSURE: &str = "/proc/pressure/memory";
/// The udev database entry of the DMI device, which holds the memory devices of the firmware.
pub(crate) const UDEV_DMI: &str = "/run/udev/data/+dmi:id";
/// The drivers that expose SPD EEPROMs: `ee1004` for DDR4, `spd5118` for DDR5.
const SPD_DRIVERS: [&str; 2] = ["ee1004", "spd5118"];
const I2C_DRIVERS: &str = "/sys/bus/i2c/drivers";
/// `/proc/meminfo`: some fifty lines.
const MEMINFO_BOUND: Bound = Bound::bytes(16 * 1024);

/// The memory array keys of the udev entry the reader uses.
pub(crate) const UDEV_ARRAY_KEYS: [&str; 2] =
    ["MEMORY_ARRAY_NUM_DEVICES", "MEMORY_ARRAY_MAX_CAPACITY"];
/// The fields of `MEMORY_DEVICE_<n>_<field>` the reader uses; redaction keeps no other line.
pub(crate) const UDEV_DEVICE_FIELDS: [&str; 16] = [
    "PRESENT",
    "SIZE",
    "FORM_FACTOR",
    "LOCATOR",
    "BANK_LOCATOR",
    "TYPE",
    "TYPE_DETAIL",
    "SPEED_MTS",
    "CONFIGURED_SPEED_MTS",
    "MANUFACTURER",
    "MODULE_MANUFACTURER_ID",
    "PART_NUMBER",
    "SERIAL_NUMBER",
    "RANK",
    "DATA_WIDTH",
    "TOTAL_WIDTH",
];

/// The memory of the machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Memory {
    /// Totals and swap (`/proc/meminfo`).
    pub info: Reading<MemInfo>,
    /// The pressure of the whole system (`/proc/pressure/memory`).
    pub pressure: Reading<Pressure>,
    /// The slots of the firmware's memory array, empty ones included.
    pub slots: Reading<Vec<Slot>>,
    /// The SPD images found, each with the slot it belongs to, if one is identified.
    pub images: Reading<Vec<SpdImage>>,
}

/// Totals and swap, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemInfo {
    /// `MemTotal`.
    pub total_bytes: u64,
    /// `MemAvailable`.
    pub available_bytes: Option<u64>,
    /// `SwapTotal`.
    pub swap_total_bytes: Option<u64>,
    /// `SwapFree`.
    pub swap_free_bytes: Option<u64>,
}

/// The pressure stall information of memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pressure {
    /// Some task stalled.
    pub some: PressureLine,
    /// Every task stalled.
    pub full: Option<PressureLine>,
}

/// One line of pressure stall information.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PressureLine {
    /// The share of the last 10 s, in hundredths of a percent.
    pub avg10_hundredths: u32,
    /// The share of the last 60 s, in hundredths of a percent.
    pub avg60_hundredths: u32,
    /// The share of the last 300 s, in hundredths of a percent.
    pub avg300_hundredths: u32,
    /// The total stall time, in µs.
    pub total_us: u64,
}

/// A slot of the firmware's memory array.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slot {
    /// `N` in `MEMORY_DEVICE_N_*`.
    pub index: u32,
    /// `LOCATOR`: `DIMM_A1`.
    pub locator: Option<String>,
    /// `BANK_LOCATOR`: `BANK 0`.
    pub bank_locator: Option<String>,
    /// The module in it; `None` for an empty slot.
    pub module: Option<Module>,
    /// The device of the SPD image assigned to it; [`Reason::NotExposed`] when there is none.
    pub spd: Reading<String>,
}

/// What the firmware says about a module.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Module {
    /// `SIZE`, in bytes.
    pub size_bytes: Option<u64>,
    /// `FORM_FACTOR`: `DIMM`, `SODIMM`.
    pub form_factor: Option<String>,
    /// `TYPE`: `DDR4`, `DDR5`.
    pub memory_type: Option<String>,
    /// `TYPE_DETAIL`.
    pub type_detail: Option<String>,
    /// `SPEED_MTS`: the rated speed.
    pub speed_mts: Option<u32>,
    /// `CONFIGURED_SPEED_MTS`: the speed it runs at.
    pub configured_speed_mts: Option<u32>,
    /// `MANUFACTURER`, as the firmware names it.
    pub manufacturer_name: Option<String>,
    /// `MODULE_MANUFACTURER_ID`, normalised; `None` when absent or not a valid JEP106 code.
    pub manufacturer: Option<Manufacturer>,
    /// `PART_NUMBER`.
    pub part_number: Option<String>,
    /// `SERIAL_NUMBER`; private.
    #[serde(skip)]
    pub serial: Private<Option<String>>,
    /// `RANK`.
    pub rank: Option<u32>,
    /// `DATA_WIDTH`, in bits.
    pub data_width: Option<u32>,
    /// `TOTAL_WIDTH`, in bits (with ECC).
    pub total_width: Option<u32>,
}

impl Module {
    /// The class of the serial: a sentinel or an unmatchable serial identifies no image.
    #[must_use]
    pub fn serial_class(&self) -> SerialClass {
        self.serial
            .expose()
            .as_deref()
            .map_or(SerialClass::Sentinel, classify_text_serial)
    }
}

/// An SPD image found below a driver.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpdImage {
    /// The driver: `ee1004`, `spd5118`.
    pub driver: String,
    /// The I2C device below `/sys/devices`.
    pub device: String,
    /// The identity of its module; no value when the image could not be read or did not validate.
    pub identity: Reading<Identity>,
    /// What the image declares about its module; no value when the image could not be read, its
    /// layout is unknown or a base CRC fails.
    pub decoded: Reading<spd::Spd>,
    /// The index of the slot it belongs to; [`Reason::SlotUnknown`] when no slot is identified.
    pub slot: Reading<u32>,
    /// The bytes, for the decoder; private, since they hold the serial.
    #[serde(skip)]
    pub bytes: Private<Vec<u8>>,
}

impl Memory {
    /// Reads the memory through `root`.
    #[must_use]
    pub fn read(root: &Root) -> Self {
        let mut slots: Reading<Vec<Slot>> = match root.read_text(UDEV_DMI, Bound::UDEV_DATA) {
            Ok(text) => Reading::Value(parse_slots(&text)),
            Err(failure) => Reading::NoValue(failure.into()),
        };
        let mut images = read_images(root);
        if let (Reading::Value(slots), Reading::Value(images)) = (&mut slots, &mut images) {
            assign(slots, images);
        }
        Self {
            info: read_meminfo(root),
            pressure: read_pressure(root),
            slots,
            images,
        }
    }
}

/// Assigns each image to the one slot whose valid serial and manufacturer equal its own, when no
/// other image matches that slot too.
fn assign(slots: &mut [Slot], images: &mut [SpdImage]) {
    let matches: Vec<Option<usize>> = images
        .iter()
        .map(|image| unique_slot(slots, image))
        .collect();
    for (image, found) in images.iter_mut().zip(&matches) {
        let Some(position) = *found else {
            continue;
        };
        if matches
            .iter()
            .filter(|other| **other == Some(position))
            .count()
            != 1
        {
            continue;
        }
        if let Some(slot) = slots.get_mut(position) {
            slot.spd = Reading::Value(image.device.clone());
            image.slot = Reading::Value(slot.index);
        }
    }
}

/// The position of the one slot whose valid serial and manufacturer equal the image's own.
fn unique_slot(slots: &[Slot], image: &SpdImage) -> Option<usize> {
    let Reading::Value(identity) = &image.identity else {
        return None;
    };
    let (Some(manufacturer), SerialClass::Matchable(serial)) =
        (identity.manufacturer, identity.serial_class())
    else {
        return None;
    };
    let mut candidates = slots.iter().enumerate().filter(|(_, slot)| {
        slot.module.as_ref().is_some_and(|module| {
            module.manufacturer == Some(manufacturer)
                && module.serial_class() == SerialClass::Matchable(serial)
        })
    });
    match (candidates.next(), candidates.next()) {
        (Some((position, _)), None) => Some(position),
        _ => None,
    }
}

/// The slots of the udev entry: one per `MEMORY_DEVICE_N` and up to `MEMORY_ARRAY_NUM_DEVICES`.
fn parse_slots(text: &str) -> Vec<Slot> {
    let mut properties: Vec<(&str, &str)> = Vec::new();
    for line in text.lines() {
        if let Some((key, value)) = line
            .strip_prefix("E:")
            .and_then(|line| line.split_once('='))
        {
            properties.push((key, value));
        }
    }
    let field = |index: u32, name: &str| -> Option<&str> {
        let key = format!("MEMORY_DEVICE_{index}_{name}");
        properties
            .iter()
            .find(|(property, _)| *property == key)
            .map(|(_, value)| *value)
    };
    let declared: Option<u32> = properties
        .iter()
        .find(|(key, _)| *key == "MEMORY_ARRAY_NUM_DEVICES")
        .and_then(|(_, value)| value.parse().ok());
    let highest = properties
        .iter()
        .filter_map(|(key, _)| crate::redact::udev_device_field_index(key))
        .filter(|index| *index < MAX_SLOTS)
        .max();
    let count = match (declared, highest) {
        (Some(declared), Some(highest)) => declared.max(highest.saturating_add(1)),
        (Some(declared), None) => declared,
        (None, Some(highest)) => highest.saturating_add(1),
        (None, None) => 0,
    };
    // A count beyond what any board has is not a list of slots.
    let count = count.min(MAX_SLOTS);
    (0..count)
        .map(|index| {
            let text = |name: &str| field(index, name).map(str::to_owned);
            let present = field(index, "PRESENT") != Some("0") && field(index, "SIZE").is_some();
            Slot {
                index,
                locator: text("LOCATOR"),
                bank_locator: text("BANK_LOCATOR"),
                module: present.then(|| Module {
                    size_bytes: parse(field(index, "SIZE")),
                    form_factor: text("FORM_FACTOR"),
                    memory_type: text("TYPE"),
                    type_detail: text("TYPE_DETAIL"),
                    speed_mts: parse(field(index, "SPEED_MTS")),
                    configured_speed_mts: parse(field(index, "CONFIGURED_SPEED_MTS")),
                    manufacturer_name: text("MANUFACTURER"),
                    manufacturer: field(index, "MODULE_MANUFACTURER_ID")
                        .and_then(Manufacturer::from_udev),
                    part_number: text("PART_NUMBER"),
                    serial: Private::new(text("SERIAL_NUMBER")),
                    rank: parse(field(index, "RANK")),
                    data_width: parse(field(index, "DATA_WIDTH")),
                    total_width: parse(field(index, "TOTAL_WIDTH")),
                }),
                spd: Reading::NoValue(Reason::NotExposed),
            }
        })
        .collect()
}

/// A udev value parsed as a number.
fn parse<T: std::str::FromStr>(value: Option<&str>) -> Option<T> {
    value?.trim().parse().ok()
}

/// The most slots a memory array is taken to have: boards with 32 exist, 256 is beyond any.
const MAX_SLOTS: u32 = 256;

/// The images under every SPD driver. A driver directory that cannot be listed hides only its own
/// images; the reason is the result only when no directory could be listed.
fn read_images(root: &Root) -> Reading<Vec<SpdImage>> {
    let mut images = Vec::new();
    let mut listed = false;
    let mut failed = None;
    for driver in SPD_DRIVERS {
        let dir = format!("{I2C_DRIVERS}/{driver}");
        let devices = match root.read_dir(&dir) {
            Ok(devices) => devices,
            Err(crate::Failure::Absent) => continue,
            Err(failure) => {
                tracing::debug!(%dir, ?failure, "SPD driver directory unreadable");
                failed.get_or_insert(failure);
                continue;
            }
        };
        listed = true;
        for name in devices.into_iter().filter(|name| is_i2c_device(name)) {
            let link = format!("{dir}/{name}");
            let device = root.real_path(&link).unwrap_or_else(|_| link.clone());
            let bytes = root.read_bytes(&format!("{link}/eeprom"), Bound::SPD);
            let identity = match &bytes {
                Ok(bytes) => {
                    spd::identity(bytes).map_or(Reading::NoValue(Reason::Malformed), Reading::Value)
                }
                Err(failure) => Reading::NoValue((*failure).into()),
            };
            let decoded = match &bytes {
                Ok(bytes) => match spd::decode(bytes) {
                    Ok(decoded) if decoded.base_crc == spd::Crc::Valid => Reading::Value(decoded),
                    _ => Reading::NoValue(Reason::Malformed),
                },
                Err(failure) => Reading::NoValue((*failure).into()),
            };
            images.push(SpdImage {
                driver: driver.to_owned(),
                device,
                identity,
                decoded,
                slot: Reading::NoValue(Reason::SlotUnknown),
                bytes: Private::new(bytes.unwrap_or_default()),
            });
        }
    }
    match failed {
        Some(failure) if !listed => Reading::NoValue(failure.into()),
        _ => Reading::Value(images),
    }
}

/// An I2C device name: `<bus>-<address in four hex digits>`.
fn is_i2c_device(name: &str) -> bool {
    name.split_once('-').is_some_and(|(bus, address)| {
        !bus.is_empty()
            && bus.bytes().all(|byte| byte.is_ascii_digit())
            && address.len() == 4
            && address.bytes().all(|byte| byte.is_ascii_hexdigit())
    })
}

impl MemInfo {
    /// `/proc/meminfo` alone, without the slots and modules of [`Memory::read`]: cheap enough to
    /// read again every second, as the warning "Little memory is free" does.
    #[must_use]
    pub fn read(root: &Root) -> Reading<Self> {
        read_meminfo(root)
    }
}

fn read_meminfo(root: &Root) -> Reading<MemInfo> {
    let text = match root.read_text(MEMINFO, MEMINFO_BOUND) {
        Ok(text) => text,
        Err(failure) => return Reading::NoValue(failure.into()),
    };
    let field = |name: &str| -> Option<u64> {
        text.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            if key != name {
                return None;
            }
            let kibibytes: u64 = value.trim().strip_suffix(" kB")?.trim().parse().ok()?;
            kibibytes.checked_mul(1024)
        })
    };
    let Some(total_bytes) = field("MemTotal") else {
        return Reading::NoValue(Reason::Malformed);
    };
    Reading::Value(MemInfo {
        total_bytes,
        available_bytes: field("MemAvailable"),
        swap_total_bytes: field("SwapTotal"),
        swap_free_bytes: field("SwapFree"),
    })
}

pub(crate) fn read_pressure(root: &Root) -> Reading<Pressure> {
    let text = match root.read_text(PRESSURE, Bound::ATTRIBUTE) {
        Ok(text) => text,
        Err(failure) => return Reading::NoValue(failure.into()),
    };
    let line = |kind: &str| {
        text.lines()
            .find_map(|line| parse_pressure_line(line.strip_prefix(kind)?))
    };
    match line("some ") {
        Some(some) => Reading::Value(Pressure {
            some,
            full: line("full "),
        }),
        None => Reading::NoValue(Reason::Malformed),
    }
}

/// `avg10=0.12 avg60=0.00 avg300=0.00 total=12345`.
fn parse_pressure_line(text: &str) -> Option<PressureLine> {
    let value = |name: &str| {
        text.split_whitespace()
            .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
    };
    Some(PressureLine {
        avg10_hundredths: hundredths(value("avg10")?)?,
        avg60_hundredths: hundredths(value("avg60")?)?,
        avg300_hundredths: hundredths(value("avg300")?)?,
        total_us: value("total")?.parse().ok()?,
    })
}

/// A percentage with two decimals, as hundredths: `12.34` is 1234.
fn hundredths(text: &str) -> Option<u32> {
    let (whole, fraction) = text.split_once('.')?;
    if fraction.len() != 2 {
        return None;
    }
    let whole: u32 = whole.parse().ok()?;
    let fraction: u32 = fraction.parse().ok()?;
    whole.checked_mul(100)?.checked_add(fraction)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pressure() {
        let line = parse_pressure_line("avg10=1.25 avg60=0.00 avg300=12.50 total=42").unwrap();
        assert_eq!(
            (line.avg10_hundredths, line.avg300_hundredths, line.total_us),
            (125, 1250, 42)
        );
        assert_eq!(
            parse_pressure_line("avg10=1 avg60=0.00 avg300=0.00 total=1"),
            None
        );
        assert_eq!(hundredths("100.00"), Some(10_000));
    }

    #[test]
    fn knows_i2c_device_names() {
        assert!(is_i2c_device("0-0050"));
        assert!(is_i2c_device("12-005a"));
        assert!(!is_i2c_device("bind"));
        assert!(!is_i2c_device("module"));
        assert!(!is_i2c_device("0-50"));
    }
}
