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

//! Redaction of a recording: what identifies the machine or its parts is removed before a
//! recording leaves the machine.
//!
//! Allow-list first: of a udev data file only the properties the readers use are kept; and only the
//! files a reader opened are in a recording at all. Then the known private values are replaced:
//! DMI serials and UUID, the host name, the serials of memory modules (udev and SPD), drives and
//! power supplies, the `Serial` line of an aarch64 `cpuinfo`, the `HID_UNIQ` of a HID device's
//! `uevent`, and the SPD manufacturing date. Last, every MAC address of the recording, in its paths
//! as in its files, becomes `REDACTED-MAC-<n>`.
//!
//! Memory serials are classified first, with [`classify_text_serial`] and [`classify_spd_serial`],
//! the functions the matcher of memory modules uses: a sentinel identifies nothing and is kept as it
//! is; a matchable serial is replaced consistently (each distinct serial by its own placeholder, the
//! same in udev and in the SPD), so that the readers draw the same relations from a redacted
//! recording; any other serial becomes [`UNMATCHABLE`].

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::{self, Write as _},
};

use crate::{
    memory::{UDEV_ARRAY_KEYS, UDEV_DEVICE_FIELDS},
    spd, validate,
};

/// What an unmatchable memory serial is replaced with; the matcher treats it as no identity.
pub const UNMATCHABLE: &str = "UNMATCHABLE";
/// What a private text value is replaced with, followed by `-` and its number.
const PLACEHOLDER: &str = "REDACTED";
/// What the host name is replaced with.
const HOST_NAME: &str = "redacted-host";

/// What a memory serial number can tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SerialClass {
    /// A value that identifies nothing: all `0x00` or all `0xFF` bytes, empty, or a firmware
    /// filler.
    Sentinel,
    /// A valid four-byte serial, as the SPD stores it.
    Matchable([u8; 4]),
    /// Any other value: it cannot match an SPD image.
    Unmatchable,
}

/// The class of the four serial bytes of an SPD image.
#[must_use]
pub fn classify_spd_serial(bytes: [u8; 4]) -> SerialClass {
    if bytes == [0; 4] || bytes == [0xFF; 4] {
        SerialClass::Sentinel
    } else {
        SerialClass::Matchable(bytes)
    }
}

/// The class of a serial as text (udev, firmware): eight hexadecimal digits, with or without
/// `0x`, are the four bytes in the order of the SPD.
#[must_use]
pub fn classify_text_serial(text: &str) -> SerialClass {
    let text = text.trim();
    if is_filler(text) {
        return SerialClass::Sentinel;
    }
    match parse_hex_serial(text) {
        Some(bytes) => classify_spd_serial(bytes),
        None => SerialClass::Unmatchable,
    }
}

/// Whether `text` is a value firmware writes where it has no serial.
fn is_filler(text: &str) -> bool {
    const FILLERS: [&str; 6] = [
        "Not Specified",
        "Unknown",
        "SerNum",
        "None",
        "To Be Filled By O.E.M.",
        "Default string",
    ];
    text.is_empty()
        || FILLERS
            .iter()
            .any(|filler| text.eq_ignore_ascii_case(filler))
        || text.bytes().all(|byte| byte == b'0')
}

fn parse_hex_serial(text: &str) -> Option<[u8; 4]> {
    let digits = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text);
    if digits.len() != 8 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(digits, 16).ok().map(u32::to_be_bytes)
}

/// The field of a `MEMORY_DEVICE_<n>_<field>` key.
pub(crate) fn udev_device_field(key: &str) -> Option<&str> {
    let rest = key.strip_prefix("MEMORY_DEVICE_")?;
    let (number, field) = rest.split_once('_')?;
    (!number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())).then_some(field)
}

/// `N` of a `MEMORY_DEVICE_<n>_<field>` key.
pub(crate) fn udev_device_field_index(key: &str) -> Option<u32> {
    let rest = key.strip_prefix("MEMORY_DEVICE_")?;
    let (number, _) = rest.split_once('_')?;
    number.parse().ok()
}

/// Whether a udev property is one the memory reader uses.
fn udev_key_allowed(key: &str) -> bool {
    UDEV_ARRAY_KEYS.contains(&key)
        || udev_device_field(key).is_some_and(|field| UDEV_DEVICE_FIELDS.contains(&field))
}

/// The original values redaction replaced, for the check that none is left in a recording.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct PrivateValues {
    pub(crate) texts: BTreeSet<String>,
    pub(crate) serials: BTreeSet<[u8; 4]>,
}

impl PrivateValues {
    /// Adds a text value that must not appear, such as the host name read outside the recording.
    pub fn add_text(&mut self, value: impl Into<String>) {
        let value = value.into();
        if !value.trim().is_empty() {
            self.texts.insert(value.trim().to_owned());
        }
    }

    /// Adds a memory module's serial number as text (udev, firmware, a run's `private.json`): a
    /// matchable one by its four bytes, which the check finds as hex text in any case and in an SPD
    /// image; any other but a sentinel as a text value.
    pub fn add_serial(&mut self, value: &str) {
        match classify_text_serial(value) {
            SerialClass::Sentinel => {}
            SerialClass::Matchable(bytes) => {
                self.serials.insert(bytes);
            }
            SerialClass::Unmatchable => self.add_text(value),
        }
    }

    /// Removes the text value `value`: one that turned out to identify nothing, such as a host
    /// name left at its distribution's default.
    pub fn remove_text(&mut self, value: &str) {
        self.texts.remove(value.trim());
    }

    /// Adds every value of `other`.
    pub fn extend(&mut self, other: &Self) {
        self.texts.extend(other.texts.iter().cloned());
        self.serials.extend(other.serials.iter().copied());
    }

    /// How many text values were collected: serial numbers of drives, boards and power supplies,
    /// the UUID, the host name.
    #[must_use]
    pub fn text_count(&self) -> usize {
        self.texts.len()
    }

    /// How many memory serial numbers were collected.
    #[must_use]
    pub fn serial_count(&self) -> usize {
        self.serials.len()
    }

    /// Whether no value was collected.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.texts.is_empty() && self.serials.is_empty()
    }
}

impl fmt::Debug for PrivateValues {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PrivateValues")
            .field("texts", &self.texts.len())
            .field("serials", &self.serials.len())
            .finish()
    }
}

/// Redacts the files of one recording, keeping its placeholders consistent across files.
#[derive(Debug, Default)]
pub struct Redactor {
    serials: BTreeMap<[u8; 4], u32>,
    texts: BTreeMap<String, u32>,
    /// The MAC addresses replaced so far, lowercase, and their numbers.
    macs: BTreeMap<String, u32>,
    private: PrivateValues,
}

impl Redactor {
    /// A redactor with no placeholder handed out yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The redacted contents of the file `path` (resolved, in the machine's view).
    #[must_use]
    pub fn redact(&mut self, path: &str, contents: &[u8]) -> Vec<u8> {
        let name = path.rsplit('/').next().unwrap_or_default();
        if path.starts_with("/run/udev/data/") {
            self.udev(contents)
        } else if name == "eeprom"
            && let Some(layout) = spd::layout(contents)
        {
            self.spd(contents, &layout)
        } else if path.contains("/dmi/id/") {
            match name {
                "product_serial" | "board_serial" | "chassis_serial" => self.text_file(contents),
                "product_uuid" => self.replace_file(contents, &format!("{PLACEHOLDER}-UUID")),
                _ => contents.to_vec(),
            }
        } else if path == "/proc/sys/kernel/hostname" || path == "/etc/hostname" {
            self.replace_file(contents, HOST_NAME)
        } else if path.contains("/power_supply/") && name == "uevent" {
            self.lines(contents, |redactor, line| {
                Some(match line.strip_prefix("POWER_SUPPLY_SERIAL_NUMBER=") {
                    Some(value) => format!("POWER_SUPPLY_SERIAL_NUMBER={}", redactor.text(value)),
                    None => line.to_owned(),
                })
            })
        } else if name == "uevent" {
            // A HID device's unique identifier: a USB serial number or a Bluetooth address.
            self.lines(contents, |redactor, line| {
                Some(match line.strip_prefix("HID_UNIQ=") {
                    Some(value) if !value.trim().is_empty() => {
                        format!("HID_UNIQ={}", redactor.text(value))
                    }
                    _ => line.to_owned(),
                })
            })
        } else if matches!(name, "serial" | "wwid" | "serial_number") {
            self.text_file(contents)
        } else if path == "/proc/cpuinfo" {
            self.lines(contents, |redactor, line| {
                Some(match line.split_once(':') {
                    Some((key, value)) if key.trim_end() == "Serial" => {
                        format!("{key}: {}", redactor.text(value.trim()))
                    }
                    _ => line.to_owned(),
                })
            })
        } else {
            contents.to_vec()
        }
    }

    /// `text` with every MAC address in it replaced by `REDACTED-MAC-<n>`, the same for the same
    /// address: the name of a Bluetooth device's battery (`hid-<MAC>-battery`) is in paths,
    /// listings and links as well as in files. None when it holds no MAC address.
    pub(crate) fn replace_macs(&mut self, text: &str) -> Option<String> {
        let bytes = text.as_bytes();
        let mut replaced = String::new();
        let mut copied = 0;
        let mut start = 0;
        while start < bytes.len() {
            if validate::mac_at(bytes, start) && validate::bounded(bytes, start, validate::MAC_LEN)
            {
                let mac = &text[start..start + validate::MAC_LEN];
                replaced.push_str(&text[copied..start]);
                self.private.add_text(mac);
                let next = u32::try_from(self.macs.len()).map_or(u32::MAX, |len| len + 1);
                let number = *self.macs.entry(mac.to_ascii_lowercase()).or_insert(next);
                let _infallible = write!(replaced, "{PLACEHOLDER}-MAC-{number}");
                start += validate::MAC_LEN;
                copied = start;
            } else {
                start += 1;
            }
        }
        (copied > 0).then(|| {
            replaced.push_str(&text[copied..]);
            replaced
        })
    }

    /// The original values replaced so far.
    #[must_use]
    pub fn into_private(self) -> PrivateValues {
        self.private
    }

    /// The placeholder of a private text value: itself if it is a filler, else `REDACTED-<n>`, the
    /// same for the same value.
    fn text(&mut self, value: &str) -> String {
        let value = value.trim();
        if is_filler(value) {
            return value.to_owned();
        }
        self.private.add_text(value);
        let next = u32::try_from(self.texts.len()).map_or(u32::MAX, |len| len + 1);
        let number = *self.texts.entry(value.to_owned()).or_insert(next);
        format!("{PLACEHOLDER}-{number}")
    }

    /// The placeholder of a matchable serial: `1`, `2`, ... as four big-endian bytes, the same for
    /// the same serial. Never a sentinel, since the numbers start at 1.
    fn serial(&mut self, bytes: [u8; 4]) -> [u8; 4] {
        self.private.serials.insert(bytes);
        let next = u32::try_from(self.serials.len()).map_or(u32::MAX, |len| len + 1);
        self.serials.entry(bytes).or_insert(next).to_be_bytes()
    }

    /// A file that holds one text serial and a line end.
    fn text_file(&mut self, contents: &[u8]) -> Vec<u8> {
        let text = String::from_utf8_lossy(contents);
        let value = text.trim();
        let end = &text[text.trim_end().len()..];
        format!("{}{end}", self.text(value)).into_bytes()
    }

    /// A file whose whole value is private and replaced by `replacement`, kept if empty.
    fn replace_file(&mut self, contents: &[u8], replacement: &str) -> Vec<u8> {
        let text = String::from_utf8_lossy(contents);
        let value = text.trim();
        if value.is_empty() || value == replacement {
            return contents.to_vec();
        }
        self.private.add_text(value);
        let end = &text[text.trim_end().len()..];
        format!("{replacement}{end}").into_bytes()
    }

    /// Applies `line` to every line of a text file; a line it maps to `None` is dropped.
    fn lines(
        &mut self,
        contents: &[u8],
        mut line: impl FnMut(&mut Self, &str) -> Option<String>,
    ) -> Vec<u8> {
        let text = String::from_utf8_lossy(contents);
        let mut redacted = String::with_capacity(text.len());
        for raw in text.split_inclusive('\n') {
            let content = raw.strip_suffix('\n').unwrap_or(raw);
            if let Some(mapped) = line(self, content) {
                redacted.push_str(&mapped);
                if raw.ends_with('\n') {
                    redacted.push('\n');
                }
            }
        }
        redacted.into_bytes()
    }

    /// A udev data file: the allowed `E:` properties, with the serials replaced.
    fn udev(&mut self, contents: &[u8]) -> Vec<u8> {
        self.lines(contents, |redactor, line| {
            let (key, value) = line.strip_prefix("E:")?.split_once('=')?;
            if !udev_key_allowed(key) {
                return None;
            }
            if udev_device_field(key) != Some("SERIAL_NUMBER") {
                return Some(line.to_owned());
            }
            let value = match classify_text_serial(value) {
                SerialClass::Sentinel => value.to_owned(),
                SerialClass::Matchable(bytes) => {
                    let prefix = if value.trim().starts_with("0x") || value.trim().starts_with("0X")
                    {
                        "0x"
                    } else {
                        ""
                    };
                    let placeholder = u32::from_be_bytes(redactor.serial(bytes));
                    format!("{prefix}{placeholder:08X}")
                }
                SerialClass::Unmatchable => {
                    redactor.private.add_text(value);
                    UNMATCHABLE.to_owned()
                }
            };
            Some(format!("E:{key}={value}"))
        })
    }

    /// An SPD image: the serial replaced unless it is a sentinel, a date that is set zeroed, and the
    /// manufacturer's specific data zeroed unless it is blank.
    fn spd(&mut self, contents: &[u8], layout: &spd::Layout) -> Vec<u8> {
        let mut image = contents.to_vec();
        if let Some(serial) = image.get_mut(layout.serial.clone())
            && let Ok(bytes) = <[u8; 4]>::try_from(&*serial)
            && let SerialClass::Matchable(bytes) = classify_spd_serial(bytes)
        {
            let placeholder = self.serial(bytes);
            serial.copy_from_slice(&placeholder);
        }
        if let Some(date) = image.get_mut(layout.date.clone())
            && !date.iter().all(|byte| *byte == 0)
            && !date.iter().all(|byte| *byte == 0xFF)
        {
            date.fill(0);
        }
        if let Some(data) = image.get_mut(layout.manufacturer_data.clone())
            && !data.iter().all(|byte| *byte == 0)
            && !data.iter().all(|byte| *byte == 0xFF)
        {
            data.fill(0);
        }
        image
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ddr4(serial: [u8; 4]) -> Vec<u8> {
        let mut image = vec![0_u8; 512];
        image[2] = spd::DDR4;
        image[323] = 0x19;
        image[324] = 0x32;
        image[325..329].copy_from_slice(&serial);
        image[329..349].copy_from_slice(b"BLM16G40C18U4B.M8FB1");
        image
    }

    fn ddr5(serial: [u8; 4]) -> Vec<u8> {
        let mut image = vec![0_u8; 1024];
        image[2] = spd::DDR5;
        image[515] = 0x23;
        image[516] = 0x10;
        image[517..521].copy_from_slice(&serial);
        image
    }

    fn redact(redactor: &mut Redactor, path: &str, contents: &str) -> String {
        String::from_utf8(redactor.redact(path, contents.as_bytes())).unwrap()
    }

    #[test]
    fn classifies_serials() {
        assert_eq!(classify_spd_serial([0; 4]), SerialClass::Sentinel);
        assert_eq!(classify_spd_serial([0xFF; 4]), SerialClass::Sentinel);
        assert_eq!(
            classify_spd_serial([0, 0, 0, 1]),
            SerialClass::Matchable([0, 0, 0, 1])
        );
        assert_eq!(
            classify_text_serial("1A2B3C4D"),
            SerialClass::Matchable([0x1A, 0x2B, 0x3C, 0x4D])
        );
        assert_eq!(
            classify_text_serial("0x1a2b3c4d"),
            SerialClass::Matchable([0x1A, 0x2B, 0x3C, 0x4D])
        );
        for sentinel in [
            "",
            "Not Specified",
            "unknown",
            "SerNum",
            "None",
            "To Be Filled By O.E.M.",
            "Default string",
            "00000000",
            "0",
            "FFFFFFFF",
        ] {
            assert_eq!(
                classify_text_serial(sentinel),
                SerialClass::Sentinel,
                "{sentinel:?}"
            );
        }
        for other in ["AB-1234", "1A2B3C4", UNMATCHABLE] {
            assert_eq!(
                classify_text_serial(other),
                SerialClass::Unmatchable,
                "{other:?}"
            );
        }
    }

    #[test]
    fn zeroes_the_manufacturer_data_of_an_spd_image() {
        let mut redactor = Redactor::new();
        let path = "/sys/devices/pci0000:00/0000:00:1f.4/i2c-0/0-0050/eeprom";
        let mut image = ddr4([0x12, 0x34, 0x56, 0x78]);
        image[353..365].copy_from_slice(b"TD07N4928I04");
        image[384..386].copy_from_slice(&[0x0C, 0x4A]);
        let redacted = redactor.redact(path, &image);
        assert!(redacted[353..384].iter().all(|byte| *byte == 0));
        assert_eq!(redacted[329..349], image[329..349], "the part number stays");
        assert_eq!(redacted[384..386], [0x0C, 0x4A], "the XMP header stays");
        let mut image = ddr5([0x12, 0x34, 0x56, 0x78]);
        image[555..567].copy_from_slice(b"TD07N4928I04");
        image[640..642].copy_from_slice(&[0x0C, 0x4A]);
        let redacted = redactor.redact(path, &image);
        assert!(redacted[555..640].iter().all(|byte| *byte == 0));
        assert_eq!(redacted[640..642], [0x0C, 0x4A]);
        // Blank data, all zeros or all 0xFF, is left as it is.
        let mut image = ddr4([0, 0, 0, 0]);
        image[353..384].fill(0xFF);
        assert_eq!(redactor.redact(path, &image)[353..384], image[353..384]);
    }

    #[test]
    fn replaces_a_text_serial() {
        let mut redactor = Redactor::new();
        let path = "/sys/devices/virtual/dmi/id/board_serial";
        assert_eq!(
            redact(&mut redactor, path, "MB-1234567890\n"),
            "REDACTED-1\n"
        );
        assert_eq!(
            redact(&mut redactor, path, "Not Specified\n"),
            "Not Specified\n"
        );
        let drive = "/sys/devices/pci0000:00/0000:00:01.1/0000:01:00.0/nvme/nvme0/serial";
        assert_eq!(
            redact(&mut redactor, drive, "S4EWNX0R123456  \n"),
            "REDACTED-2  \n"
        );
        assert_eq!(
            redact(&mut redactor, path, "MB-1234567890\n"),
            "REDACTED-1\n"
        );
        let private = redactor.into_private();
        assert!(private.texts.contains("MB-1234567890"));
        assert!(private.texts.contains("S4EWNX0R123456"));
    }

    #[test]
    fn replaces_the_host_name_the_uuid_and_the_cpuinfo_serial() {
        let mut redactor = Redactor::new();
        assert_eq!(
            redact(&mut redactor, "/proc/sys/kernel/hostname", "nas-01\n"),
            "redacted-host\n"
        );
        let uuid = "/sys/devices/virtual/dmi/id/product_uuid";
        assert_eq!(
            redact(
                &mut redactor,
                uuid,
                "03000200-0400-0500-0006-000700080009\n"
            ),
            "REDACTED-UUID\n"
        );
        let cpuinfo = "processor\t: 0\nSerial\t\t: 100000001234abcd\nModel\t\t: Raspberry Pi\n";
        assert_eq!(
            redact(&mut redactor, "/proc/cpuinfo", cpuinfo),
            "processor\t: 0\nSerial\t\t: REDACTED-1\nModel\t\t: Raspberry Pi\n"
        );
        let zeros = "Serial\t\t: 0000000000000000\n";
        assert_eq!(
            redact(&mut redactor, "/proc/cpuinfo", zeros),
            "Serial\t\t: 0000000000000000\n"
        );
    }

    #[test]
    fn replaces_power_supply_serials() {
        let mut redactor = Redactor::new();
        let uevent =
            "POWER_SUPPLY_NAME=BAT0\nPOWER_SUPPLY_SERIAL_NUMBER= 1234\nPOWER_SUPPLY_STATUS=Full\n";
        assert_eq!(
            redact(
                &mut redactor,
                "/sys/devices/LNXSYSTM:00/PNP0C0A:00/power_supply/BAT0/uevent",
                uevent
            ),
            "POWER_SUPPLY_NAME=BAT0\nPOWER_SUPPLY_SERIAL_NUMBER=REDACTED-1\nPOWER_SUPPLY_STATUS=Full\n"
        );
        let file = "/sys/devices/LNXSYSTM:00/PNP0C0A:00/power_supply/BAT0/serial_number";
        assert_eq!(redact(&mut redactor, file, " 1234\n"), "REDACTED-1\n");
    }

    #[test]
    fn keeps_only_the_allowed_udev_properties_and_replaces_serials() {
        let mut redactor = Redactor::new();
        let data = "I:1266631\nE:ID_VENDOR=ASUS\nE:MEMORY_DEVICE_0_PART_NUMBER=BLM16G40C18U4B.M8FB1\n\
                    E:MEMORY_DEVICE_0_ASSET_TAG=0123\nE:MEMORY_DEVICE_0_SERIAL_NUMBER=1A2B3C4D\n\
                    E:MEMORY_DEVICE_1_SERIAL_NUMBER=5E6F7081\nE:MEMORY_DEVICE_2_SERIAL_NUMBER=0x1A2B3C4D\n\
                    E:MEMORY_DEVICE_3_SERIAL_NUMBER=Not Specified\nE:MEMORY_DEVICE_4_SERIAL_NUMBER=AB-1234\n\
                    E:MEMORY_ARRAY_NUM_DEVICES=5\n";
        assert_eq!(
            redact(&mut redactor, "/run/udev/data/+dmi:id", data),
            "E:MEMORY_DEVICE_0_PART_NUMBER=BLM16G40C18U4B.M8FB1\nE:MEMORY_DEVICE_0_SERIAL_NUMBER=00000001\n\
             E:MEMORY_DEVICE_1_SERIAL_NUMBER=00000002\nE:MEMORY_DEVICE_2_SERIAL_NUMBER=0x00000001\n\
             E:MEMORY_DEVICE_3_SERIAL_NUMBER=Not Specified\nE:MEMORY_DEVICE_4_SERIAL_NUMBER=UNMATCHABLE\n\
             E:MEMORY_ARRAY_NUM_DEVICES=5\n"
        );
        let private = redactor.into_private();
        assert!(private.serials.contains(&[0x1A, 0x2B, 0x3C, 0x4D]));
        assert!(private.texts.contains("AB-1234"));
    }

    #[test]
    fn replaces_spd_serials_consistently_with_udev() {
        let mut redactor = Redactor::new();
        let udev = "E:MEMORY_DEVICE_0_SERIAL_NUMBER=5E6F7081\n";
        assert_eq!(
            redact(&mut redactor, "/run/udev/data/+dmi:id", udev),
            "E:MEMORY_DEVICE_0_SERIAL_NUMBER=00000001\n"
        );
        let path = "/sys/devices/pci0000:00/0000:00:14.0/i2c-0/0-0050/eeprom";
        let first = redactor.redact(path, &ddr4([0x1A, 0x2B, 0x3C, 0x4D]));
        let second = redactor.redact(path, &ddr4([0x5E, 0x6F, 0x70, 0x81]));
        let third = redactor.redact(path, &ddr5([0x01, 0x02, 0x03, 0x04]));
        assert_eq!(first[325..329], [0, 0, 0, 2]);
        assert_eq!(
            second[325..329],
            [0, 0, 0, 1],
            "the udev serial's placeholder"
        );
        assert_eq!(third[517..521], [0, 0, 0, 3]);
        assert_eq!(first[323..325], [0, 0], "the date is zeroed");
        assert_eq!(third[515..517], [0, 0], "the date is zeroed");
        assert_eq!(first[329..349], *b"BLM16G40C18U4B.M8FB1");
        assert_eq!(first[..323], ddr4([0; 4])[..323], "nothing else changes");
    }

    #[test]
    fn keeps_sentinel_spd_serials() {
        let mut redactor = Redactor::new();
        let path = "/sys/bus/i2c/devices/0-0050/eeprom";
        for serial in [[0; 4], [0xFF; 4]] {
            let mut image = ddr4(serial);
            image[323..325].fill(serial[0]);
            assert_eq!(redactor.redact(path, &image), image);
        }
        assert!(redactor.into_private().is_empty());
    }

    #[test]
    fn leaves_other_files_alone() {
        let mut redactor = Redactor::new();
        assert_eq!(
            redact(&mut redactor, "/sys/class/hwmon/hwmon0/name", "k10temp\n"),
            "k10temp\n"
        );
        let short = vec![spd::DDR4; 100];
        assert_eq!(
            redactor.redact("/sys/bus/i2c/devices/0-0050/eeprom", &short),
            short
        );
    }
}
