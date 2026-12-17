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

//! The check of a recording before it is published: no private value is left in it.
//!
//! Two checks, on every file, every path of the manifest (files, listings, links and their targets)
//! and the snapshot: no original private value that redaction replaced (as text, as the hex text of
//! a memory serial, or as its bytes in an SPD image); and no string of an identifier shape the
//! redactor does not know (a UUID, a MAC address, a long hexadecimal or mixed alphanumeric run, an
//! `eeprom` that is not an SPD image of a known layout, whose serial bytes nothing could find),
//! except a known public identifier in its specific place:
//!
//! | Place | Shape |
//! | --- | --- |
//! | A device name below `/sys/bus/wmi/devices/`, or below a `wmi_bus-*` directory | A WMI GUID, which the firmware vendor fixed for every board of a model |
//! | A device name below the Hyper-V VMBus (`MSFT1000:00`) | The instance GUID of the first synthetic SCSI controller or of the synthetic video device, the same on every virtual machine |
//! | Any path component | A PCI device name (`0000:00:14.0`) or an ACPI one (`PNP0C14:00`) |
//! | Any text | A network interface name that tells where the device sits (`enp0s31f6`, `wlo1`), never the MAC form (`enx...`) |
//! | Any path component | A kernel block device name: an NVMe namespace (`nvme0n1p1`) or an MMC device (`mmcblk0p2`) |
//! | The `model` attribute of an NVMe controller or a SCSI device below `/sys/devices/`, the `model` of a drive in the snapshot | A drive model |
//! | The udev `MEMORY_DEVICE_<n>_PART_NUMBER` value, the SPD part-number bytes, a `part_number` field of the snapshot | A module part number |
//! | The `microcode` lines of `/proc/cpuinfo`, the `microcode` field of the snapshot | A microcode revision, the same on every processor of a model that runs it (`0xa0011d5`) |
//! | The binary fields of an SPD image of a known layout: its base configuration, its manufacturing fields (the part number among them), its XMP and EXPO structures but the XMP 3.0 profile names | Any: they are numbers, and the serial among them redaction replaced |
//! | A device's `modalias`, and the `MODALIAS` line of its `uevent` | The bus and the vendor's, device's and class's numbers, the same on every machine with the part |
//! | The `WMI_GUID` line of a device's `uevent` | A WMI GUID, as in a WMI device's name |
//! | The `model_name` of a power supply, and the `POWER_SUPPLY_MODEL_NAME` line of its `uevent` | A battery's model, a part number |
//! | The load addresses of `/proc/modules` (`0x...`) | Kernel addresses, zero for an unprivileged reader |

use std::{fmt, ops::Range};

use serde_json::Value;

use crate::{
    recording::Recording,
    redact::{PrivateValues, udev_device_field},
    root::normalise,
    spd,
};

/// The shapes of identifiers the check rejects outside their known places.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    /// `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx` in hexadecimal.
    Uuid,
    /// Six hexadecimal pairs separated by `:` or `-`.
    MacAddress,
    /// At least 16 hexadecimal digits, with a letter and a digit among them.
    HexRun,
    /// At least 8 letters and digits that alternate at least 4 times, as in serial and part numbers.
    AlphanumericRun,
}

/// The shortest hexadecimal run that is suspect.
const HEX_RUN: usize = 16;
/// The shortest alphanumeric run that is suspect, and how often it must switch between letters and
/// digits: `BLM16G40C18U4B` switches 8 times, the CPU flag `avx512vpopcntdq` twice, the model
/// `20XWCTO1WW` 3 times.
const ALPHANUMERIC_RUN: usize = 8;
const ALPHANUMERIC_SWITCHES: usize = 4;

/// Something in a recording that must not be published.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// Where: a path in the machine's view, `recording.json` or `snapshot.json`.
    pub place: String,
    /// What.
    pub kind: FindingKind,
}

/// What a [`Finding`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FindingKind {
    /// An original value that redaction replaced; not shown, since it is private.
    PrivateValue,
    /// An `eeprom` that is not an SPD image of a layout the redactor knows: its serial bytes could
    /// not be redacted, so it is not published.
    UnknownEeprom,
    /// A string of an identifier shape outside its known places, with the string.
    Shape {
        /// The shape.
        shape: Shape,
        /// The string that has it.
        text: String,
    },
}

impl fmt::Display for Finding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            FindingKind::PrivateValue => {
                write!(formatter, "{}: holds an original private value", self.place)
            }
            FindingKind::UnknownEeprom => write!(
                formatter,
                "{}: an EEPROM image of no known SPD layout, which could not be redacted",
                self.place
            ),
            FindingKind::Shape { shape, text } => {
                write!(formatter, "{}: {shape:?} {text:?}", self.place)
            }
        }
    }
}

/// Every finding in `recording` and its `snapshot` (the JSON text), given the original values
/// redaction replaced; empty when the recording can be published.
#[must_use]
pub fn check(recording: &Recording, snapshot: &str, private: &PrivateValues) -> Vec<Finding> {
    let mut findings = Vec::new();
    for (path, contents) in recording.files() {
        check_path(path, private, &mut findings);
        check_contents(path, contents, private, &mut findings);
    }
    let manifest = &recording.manifest;
    if let Some(kernel) = &manifest.kernel {
        check_text(MANIFEST_PLACE, kernel.as_bytes(), private, &mut findings);
    }
    let paths = manifest
        .failed_reads
        .keys()
        .chain(manifest.listings.keys())
        .chain(manifest.failed_listings.keys())
        .chain(manifest.links.keys())
        .chain(manifest.failed_links.keys())
        .chain(manifest.exists.keys());
    for path in paths {
        check_path(path, private, &mut findings);
    }
    for (dir, names) in &manifest.listings {
        for name in names {
            check_path(&format!("{dir}/{name}"), private, &mut findings);
        }
    }
    for (link, target) in &manifest.links {
        let parent = link.rsplit_once('/').map_or("/", |(parent, _)| parent);
        let resolved = if target.starts_with('/') {
            normalise(target)
        } else {
            normalise(&format!("{parent}/{target}"))
        };
        check_path(&resolved, private, &mut findings);
    }
    findings.extend(check_snapshot(snapshot, private));
    findings
}

/// Every finding in a snapshot (the JSON text) alone, given the original values redaction
/// replaced: what [`check`] finds in it, for a snapshot that has no recording (a run's).
#[must_use]
pub fn check_snapshot(snapshot: &str, private: &PrivateValues) -> Vec<Finding> {
    let mut findings = Vec::new();
    match serde_json::from_str::<Value>(snapshot) {
        Ok(value) => check_json(&mut Vec::new(), &value, private, &mut findings),
        Err(_) => check_text(SNAPSHOT_PLACE, snapshot.as_bytes(), private, &mut findings),
    }
    findings
}

/// Whether `haystack` holds one of the original `private` values: a text value as a whole word,
/// a memory serial as hex text in any case, and in a binary SPD image (`binary`) as its bytes.
#[must_use]
pub fn holds_private(haystack: &[u8], binary: bool, private: &PrivateValues) -> bool {
    let lowercase = haystack.to_ascii_lowercase();
    let text_found = private
        .texts
        .iter()
        .any(|text| contains_word(haystack, text.as_bytes()));
    let serial_found = private.serials.iter().any(|serial| {
        let hex = format!("{:08x}", u32::from_be_bytes(*serial));
        contains(&lowercase, hex.as_bytes()) || binary && contains(haystack, serial)
    });
    text_found || serial_found
}

const MANIFEST_PLACE: &str = "recording.json";
const SNAPSHOT_PLACE: &str = "snapshot.json";

fn check_json(
    fields: &mut Vec<String>,
    value: &Value,
    private: &PrivateValues,
    findings: &mut Vec<Finding>,
) {
    match value {
        Value::String(text) => {
            if public_identifier_field(fields) {
                check_private(SNAPSHOT_PLACE, text.as_bytes(), false, private, findings);
            } else if text.starts_with('/') {
                check_path_at(SNAPSHOT_PLACE, text, private, findings);
            } else {
                check_text(SNAPSHOT_PLACE, text.as_bytes(), private, findings);
            }
        }
        Value::Array(items) => {
            for item in items {
                check_json(fields, item, private, findings);
            }
        }
        Value::Object(object) => {
            for (name, field) in object {
                check_text(SNAPSHOT_PLACE, name.as_bytes(), private, findings);
                // The value of a reading is its field's: it adds no field of its own.
                if name == "value" {
                    check_json(fields, field, private, findings);
                } else {
                    fields.push(name.clone());
                    check_json(fields, field, private, findings);
                    fields.pop();
                }
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

/// Whether the snapshot field at `fields` (the names leading to it, readings left out) holds a
/// public identifier: a module part number (`part_number`), a drive model (`drives`, `model`), a
/// microcode revision (`microcode`).
fn public_identifier_field(fields: &[String]) -> bool {
    match fields {
        [.., last] if last == "part_number" || last == "microcode" => true,
        [.., drives, model] => drives == "drives" && model == "model",
        _ => false,
    }
}

/// Whether `path` is the `model` attribute of a drive: of an NVMe controller (`nvme0`) or of a
/// SCSI device (`1:0:0:0`), below `/sys/devices/`.
fn is_drive_model(path: &str) -> bool {
    let Some(directory) = path
        .strip_prefix("/sys/devices/")
        .and_then(|path| path.strip_suffix("/model"))
    else {
        return false;
    };
    let device = directory.rsplit('/').next().unwrap_or_default();
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    device.strip_prefix("nvme").is_some_and(digits)
        || (device.split(':').count() == 4 && device.split(':').all(digits))
}

fn check_path(path: &str, private: &PrivateValues, findings: &mut Vec<Finding>) {
    check_path_at(path, path, private, findings);
}

/// A path: every component that is not a known identifier in its place is scanned.
fn check_path_at(place: &str, path: &str, private: &PrivateValues, findings: &mut Vec<Finding>) {
    check_private(place, path.as_bytes(), false, private, findings);
    let components: Vec<&str> = path.split('/').collect();
    for (index, component) in components.iter().enumerate() {
        if known_identifier(&components, index) {
            continue;
        }
        push_shapes(place, component.as_bytes(), findings);
    }
}

/// Whether the component at `index` is a public identifier in its specific place (the table of the
/// module documentation).
fn known_identifier(components: &[&str], index: usize) -> bool {
    let Some(component) = components.get(index) else {
        return false;
    };
    let wmi_place = components.get(..index) == Some(&["", "sys", "bus", "wmi", "devices"][..])
        || index
            .checked_sub(1)
            .and_then(|previous| components.get(previous))
            .is_some_and(|previous| previous.starts_with("wmi_bus-"));
    let vmbus_place = index
        .checked_sub(1)
        .and_then(|previous| components.get(previous))
        .is_some_and(|previous| *previous == VMBUS);
    (wmi_place && is_wmi_guid(component))
        || (vmbus_place && HYPER_V_FIXED_INSTANCES.contains(component))
        || is_pci_name(component)
        || is_acpi_name(component)
        || is_block_device_name(component)
}

/// A network interface name of the systemd naming scheme that tells where the device sits:
/// `en`, `wl` or `ww`, then an onboard index (`o1`), a hotplug slot (`s1f0`) or a PCI
/// location (`p0s31f6`, `p2s0`), with an optional port name (`n1`) and device (`d1`). The form
/// built from the MAC address (`enx`...) is not one: it holds the MAC.
fn is_interface_name(name: &[u8]) -> bool {
    /// The rest after a run of at least one digit; `None` without one.
    fn number(text: &str) -> Option<&str> {
        let rest = text.trim_start_matches(|character: char| character.is_ascii_digit());
        (rest.len() < text.len()).then_some(rest)
    }
    /// The rest after `prefix` and a number, or `text` itself without `prefix`.
    fn optional(text: &str, prefix: char) -> Option<&str> {
        match text.strip_prefix(prefix) {
            Some(rest) => number(rest),
            None => Some(text),
        }
    }
    let Ok(name) = std::str::from_utf8(name) else {
        return false;
    };
    let Some(rest) = ["en", "wl", "ww"]
        .iter()
        .find_map(|prefix| name.strip_prefix(prefix))
    else {
        return false;
    };
    let located = if let Some(onboard) = rest.strip_prefix('o') {
        number(onboard)
    } else if let Some(slot) = rest.strip_prefix('s') {
        number(slot).and_then(|rest| optional(rest, 'f'))
    } else if let Some(bus) = rest.strip_prefix('p') {
        number(bus)
            .and_then(|rest| rest.strip_prefix('s'))
            .and_then(number)
            .and_then(|rest| optional(rest, 'f'))
    } else {
        None
    };
    located
        .and_then(|rest| optional(rest, 'n'))
        .and_then(|rest| optional(rest, 'd'))
        == Some("")
}

/// A kernel block device name with letters and numbers mixed: an NVMe namespace (`nvme0n1`,
/// `nvme0c1n1`) or an MMC device (`mmcblk0`, `mmcblk0boot0`, `mmcblk0rpmb`), either with a
/// partition (`p1`).
fn is_block_device_name(component: &str) -> bool {
    /// The rest after a run of at least one digit; `None` without one.
    fn number(text: &str) -> Option<&str> {
        let rest = text.trim_start_matches(|character: char| character.is_ascii_digit());
        (rest.len() < text.len()).then_some(rest)
    }
    /// Whether `text` is empty or a partition, `p` and a number.
    fn partition(text: &str) -> bool {
        text.is_empty() || text.strip_prefix('p').and_then(number) == Some("")
    }
    if let Some(rest) = component.strip_prefix("nvme").and_then(number) {
        let rest = rest.strip_prefix('c').and_then(number).unwrap_or(rest);
        return rest
            .strip_prefix('n')
            .and_then(number)
            .is_some_and(partition);
    }
    component
        .strip_prefix("mmcblk")
        .and_then(number)
        .is_some_and(|rest| {
            partition(rest)
                || rest == "rpmb"
                || rest.strip_prefix("boot").and_then(number) == Some("")
        })
}

/// The ACPI device of the Hyper-V `VMBus`, whose children are named by their instance GUID.
const VMBUS: &str = "MSFT1000:00";

/// The instance GUIDs Hyper-V gives the same device on every virtual machine: the first synthetic
/// SCSI controller and the synthetic video device. Others, a network adapter's, are made per
/// machine and stay findings.
const HYPER_V_FIXED_INSTANCES: [&str; 2] = [
    "f8b3781a-1e82-4818-a1c3-63d806ec15bb",
    "5620e0c7-8062-4dce-aeb7-520c7ef76171",
];

/// A GUID, with the `-<n>` the kernel appends to a second device of the same GUID.
fn is_wmi_guid(component: &str) -> bool {
    let bytes = component.as_bytes();
    uuid_at(bytes, 0)
        && (bytes.len() == UUID_LEN
            || bytes.get(UUID_LEN) == Some(&b'-')
                && bytes.len() > UUID_LEN + 1
                && bytes[UUID_LEN + 1..].iter().all(u8::is_ascii_digit))
}

/// `dddd:bb:dd.f` in hexadecimal.
fn is_pci_name(component: &str) -> bool {
    let bytes = component.as_bytes();
    bytes.len() == 12
        && bytes.iter().enumerate().all(|(index, byte)| match index {
            4 | 7 => *byte == b':',
            10 => *byte == b'.',
            _ => byte.is_ascii_hexdigit(),
        })
}

/// An ACPI device: a hardware ID of 3 to 8 capitals and digits, `:` and a two-digit instance.
fn is_acpi_name(component: &str) -> bool {
    component.split_once(':').is_some_and(|(id, instance)| {
        (3..=8).contains(&id.len())
            && id
                .bytes()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
            && instance.len() == 2
            && instance.bytes().all(|byte| byte.is_ascii_hexdigit())
    })
}

/// The contents of a file: part numbers are masked in their fields, then scanned.
fn check_contents(
    path: &str,
    contents: &[u8],
    private: &PrivateValues,
    findings: &mut Vec<Finding>,
) {
    let name = path.rsplit('/').next().unwrap_or_default();
    let spd_layout = (name == "eeprom").then(|| spd::layout(contents)).flatten();
    if name == "eeprom" && spd_layout.is_none() {
        findings.push(Finding {
            place: path.to_owned(),
            kind: FindingKind::UnknownEeprom,
        });
    }
    check_private(path, contents, name == "eeprom", private, findings);
    // The binary fields of an SPD image read as text form false identifiers: they and the part
    // number are not scanned; the free-form bytes are.
    let mut masked = contents.to_vec();
    if spd_layout.is_some() {
        for field in spd::binary_fields(contents) {
            if let Some(bytes) = masked.get_mut(field) {
                bytes.fill(b' ');
            }
        }
    }
    if path.starts_with("/run/udev/data/") {
        mask_udev_part_numbers(&mut masked);
    }
    if path == "/proc/cpuinfo" {
        mask_microcode(&mut masked);
    }
    if is_drive_model(path) || is_public_attribute(path) {
        masked.fill(b' ');
    }
    if name == "uevent" {
        mask_uevent(path, &mut masked);
    }
    if path == "/proc/modules" {
        mask_module_addresses(&mut masked);
    }
    push_shapes(path, &masked, findings);
}

/// Whether `path` is an attribute whose whole value is a public identifier: a device's
/// `modalias`, a power supply's `model_name`.
fn is_public_attribute(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or_default();
    name == "modalias" || (name == "model_name" && path.contains("/power_supply/"))
}

/// Masks the value of the `MODALIAS` and `WMI_GUID` lines of a `uevent`, and of the
/// `POWER_SUPPLY_MODEL_NAME` line of a power supply's.
fn mask_uevent(path: &str, contents: &mut [u8]) {
    let power_supply = path.contains("/power_supply/");
    mask_lines(contents, |line| {
        let equals = line.iter().position(|byte| *byte == b'=')?;
        let key = &line[..equals];
        (key == b"MODALIAS"
            || key == b"WMI_GUID"
            || (power_supply && key == b"POWER_SUPPLY_MODEL_NAME"))
            .then_some(equals + 1)
    });
}

/// Masks the words of `/proc/modules` that start with `0x`: the load addresses.
fn mask_module_addresses(contents: &mut [u8]) {
    let mut start = 0;
    while start < contents.len() {
        if contents[start..].starts_with(b"0x")
            && start
                .checked_sub(1)
                .and_then(|before| contents.get(before))
                .is_none_or(u8::is_ascii_whitespace)
        {
            let end = contents[start..]
                .iter()
                .position(u8::is_ascii_whitespace)
                .map_or(contents.len(), |offset| start + offset);
            contents[start..end].fill(b' ');
            start = end;
        } else {
            start += 1;
        }
    }
}

/// Masks every line `value_from` gives an offset for, from that offset to the line's end.
fn mask_lines(contents: &mut [u8], value_from: impl Fn(&[u8]) -> Option<usize>) {
    let mut start = 0;
    while start < contents.len() {
        let end = contents[start..]
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(contents.len(), |offset| start + offset);
        if let Some(offset) = value_from(&contents[start..end]) {
            contents[(start + offset).min(end)..end].fill(b' ');
        }
        start = end + 1;
    }
}

/// Masks the value of every `microcode` line of `/proc/cpuinfo`.
fn mask_microcode(contents: &mut [u8]) {
    let mut start = 0;
    while start < contents.len() {
        let end = contents[start..]
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(contents.len(), |offset| start + offset);
        let line = &contents[start..end];
        if let Some(colon) = line.iter().position(|byte| *byte == b':')
            && line[..colon].trim_ascii() == b"microcode"
        {
            contents[start + colon + 1..end].fill(b' ');
        }
        start = end + 1;
    }
}

fn mask_udev_part_numbers(contents: &mut [u8]) {
    let mut start = 0;
    while start < contents.len() {
        let end = contents[start..]
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(contents.len(), |offset| start + offset);
        let line = &contents[start..end];
        if let Some(equals) = line.iter().position(|byte| *byte == b'=')
            && let Ok(key) = std::str::from_utf8(&line[..equals])
            && key
                .strip_prefix("E:")
                .and_then(udev_device_field)
                .is_some_and(|field| field == "PART_NUMBER")
        {
            contents[start + equals + 1..end].fill(b' ');
        }
        start = end + 1;
    }
}

fn check_text(place: &str, text: &[u8], private: &PrivateValues, findings: &mut Vec<Finding>) {
    check_private(place, text, false, private, findings);
    push_shapes(place, text, findings);
}

/// Pushes a finding if `haystack` holds an original private value: a text value as a whole word,
/// a memory serial as hex text in any case, and in an SPD image (`binary`) as its bytes.
fn check_private(
    place: &str,
    haystack: &[u8],
    binary: bool,
    private: &PrivateValues,
    findings: &mut Vec<Finding>,
) {
    if holds_private(haystack, binary, private) {
        findings.push(Finding {
            place: place.to_owned(),
            kind: FindingKind::PrivateValue,
        });
    }
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle)
}

/// Whether `needle` is in `haystack` with no letter or digit right before or after it.
fn contains_word(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || needle.len() > haystack.len() {
        return false;
    }
    (0..=haystack.len() - needle.len()).any(|start| {
        let end = start + needle.len();
        haystack[start..end] == *needle
            && !start
                .checked_sub(1)
                .and_then(|before| haystack.get(before))
                .is_some_and(u8::is_ascii_alphanumeric)
            && !haystack.get(end).is_some_and(u8::is_ascii_alphanumeric)
    })
}

fn push_shapes(place: &str, bytes: &[u8], findings: &mut Vec<Finding>) {
    for (shape, range) in shapes(bytes) {
        findings.push(Finding {
            place: place.to_owned(),
            kind: FindingKind::Shape {
                shape,
                text: String::from_utf8_lossy(&bytes[range]).into_owned(),
            },
        });
    }
}

const UUID_LEN: usize = 36;
pub(crate) const MAC_LEN: usize = 17;

/// The identifier shapes in `bytes`, with where they are.
pub(crate) fn shapes(bytes: &[u8]) -> Vec<(Shape, Range<usize>)> {
    let mut found = Vec::new();
    let mut masked = bytes.to_vec();
    for start in 0..bytes.len() {
        let shape = if uuid_at(bytes, start) && bounded(bytes, start, UUID_LEN) {
            Some((Shape::Uuid, UUID_LEN))
        } else if mac_at(bytes, start) && bounded(bytes, start, MAC_LEN) {
            Some((Shape::MacAddress, MAC_LEN))
        } else {
            None
        };
        if let Some((shape, len)) = shape {
            found.push((shape, start..start + len));
            masked[start..start + len].fill(b' ');
        }
    }
    let mut start = 0;
    while start < masked.len() {
        if !masked[start].is_ascii_alphanumeric() {
            start += 1;
            continue;
        }
        let len = masked[start..]
            .iter()
            .position(|byte| !byte.is_ascii_alphanumeric())
            .unwrap_or(masked.len() - start);
        let run = &masked[start..start + len];
        if let Some(shape) = run_shape(run).filter(|_| !is_interface_name(run)) {
            found.push((shape, start..start + len));
        }
        start += len;
    }
    found
}

fn run_shape(run: &[u8]) -> Option<Shape> {
    // An interface name built from the MAC address (`enx` and 12 hex digits) holds the MAC.
    if run.len() == 15
        && [b"enx", b"wlx", b"wwx"].contains(&&[run[0], run[1], run[2]])
        && run[3..].iter().all(u8::is_ascii_hexdigit)
    {
        return Some(Shape::MacAddress);
    }
    let letters = run.iter().any(u8::is_ascii_alphabetic);
    let digits = run.iter().any(u8::is_ascii_digit);
    if run.len() >= HEX_RUN && letters && digits && run.iter().all(u8::is_ascii_hexdigit) {
        return Some(Shape::HexRun);
    }
    let switches = run
        .windows(2)
        .filter(|pair| pair[0].is_ascii_digit() != pair[1].is_ascii_digit())
        .count();
    (run.len() >= ALPHANUMERIC_RUN && switches >= ALPHANUMERIC_SWITCHES)
        .then_some(Shape::AlphanumericRun)
}

/// Whether a UUID starts at `start` (its boundaries not checked).
fn uuid_at(bytes: &[u8], start: usize) -> bool {
    bytes.get(start..start + UUID_LEN).is_some_and(|candidate| {
        candidate
            .iter()
            .enumerate()
            .all(|(index, byte)| match index {
                8 | 13 | 18 | 23 => *byte == b'-',
                _ => byte.is_ascii_hexdigit(),
            })
    })
}

/// Whether a MAC address starts at `start` (its boundaries not checked).
pub(crate) fn mac_at(bytes: &[u8], start: usize) -> bool {
    bytes.get(start..start + MAC_LEN).is_some_and(|candidate| {
        let separator = candidate[2];
        (separator == b':' || separator == b'-')
            && candidate.iter().enumerate().all(|(index, byte)| {
                if index % 3 == 2 {
                    *byte == separator
                } else {
                    byte.is_ascii_hexdigit()
                }
            })
    })
}

/// Whether the match at `start..start + len` stands alone: no letter or digit around it.
pub(crate) fn bounded(bytes: &[u8], start: usize, len: usize) -> bool {
    let before = start
        .checked_sub(1)
        .and_then(|index| bytes.get(index))
        .is_some_and(u8::is_ascii_alphanumeric);
    let after = bytes
        .get(start + len)
        .is_some_and(u8::is_ascii_alphanumeric);
    !before && !after
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(text: &str) -> Vec<Shape> {
        shapes(text.as_bytes())
            .into_iter()
            .map(|(shape, _)| shape)
            .collect()
    }

    #[test]
    fn finds_identifier_shapes() {
        assert_eq!(
            kinds("uuid 466747A0-70EC-11DE-8A39-0800200C9A66\n"),
            [Shape::Uuid]
        );
        assert_eq!(kinds("ether 00:1a:2b:3c:4d:5e"), [Shape::MacAddress]);
        assert_eq!(kinds("eui.0025385b71b0d3c2"), [Shape::HexRun]);
        assert_eq!(kinds("BLM16G40C18U4B.M8FB1"), [Shape::AlphanumericRun]);
        assert_eq!(kinds("S4EWNX0R123456"), [Shape::AlphanumericRun]);
    }

    #[test]
    fn drive_models_are_known_in_their_places_only() {
        assert!(is_drive_model(
            "/sys/devices/pci0000:00/0000:00:01.1/0000:01:00.0/nvme/nvme0/model"
        ));
        assert!(is_drive_model(
            "/sys/devices/pci0000:00/0000:00:01.3/ata2/host1/target1:0:0/1:0:0:0/model"
        ));
        assert!(!is_drive_model("/sys/devices/platform/foo/model"));
        assert!(!is_drive_model("/sys/class/block/sda/device/model"));
        let fields = |names: &[&str]| {
            names
                .iter()
                .map(|name| (*name).to_owned())
                .collect::<Vec<_>>()
        };
        assert!(public_identifier_field(&fields(&[
            "system", "drives", "model"
        ])));
        assert!(public_identifier_field(&fields(&[
            "memory",
            "slots",
            "module",
            "part_number"
        ])));
        assert!(public_identifier_field(&fields(&[
            "features",
            "cpu",
            "microcode"
        ])));
        assert!(!public_identifier_field(&fields(&[
            "features", "cpu", "model"
        ])));
        assert!(!public_identifier_field(&fields(&[
            "system",
            "dmi",
            "product_name"
        ])));
    }

    #[test]
    fn located_interface_names_are_known_and_the_mac_form_is_not() {
        for name in [
            "enp0s31f6",
            "enp2s0",
            "wlp0s20f3",
            "wlo1",
            "ens1f0",
            "enp3s0f1n1d2",
            "wwp0s20f0u3",
        ] {
            let known = is_interface_name(name.as_bytes());
            assert_eq!(known, name != "wwp0s20f0u3", "{name}");
        }
        for name in [
            "enx001122334455",
            "eth0",
            "enp",
            "enp0",
            "enp0s",
            "S4EWNX0R123456",
        ] {
            assert!(!is_interface_name(name.as_bytes()), "{name}");
        }
        assert!(
            kinds("enx0123456789ab").contains(&Shape::AlphanumericRun)
                || !kinds("enx0123456789ab").is_empty()
        );
        assert_eq!(kinds("enp0s31f6"), [] as [crate::validate::Shape; 0]);
    }

    #[test]
    fn the_fixed_hyper_v_instances_are_known_below_the_vmbus_alone() {
        let vmbus = "/sys/devices/LNXSYSTM:00/LNXSYBUS:00/ACPI0004:00/MSFT1000:00";
        for guid in HYPER_V_FIXED_INSTANCES {
            let path = format!("{vmbus}/{guid}/host0");
            let components: Vec<&str> = path.split('/').collect();
            assert!(known_identifier(&components, 7), "{path}");
            let elsewhere = format!("/sys/devices/platform/{guid}");
            let components: Vec<&str> = elsewhere.split('/').collect();
            assert!(!known_identifier(&components, 4), "{elsewhere}");
        }
        let adapter = format!("{vmbus}/000d3a6f-1c2b-4e5f-8a9b-0c1d2e3f4a5b");
        let components: Vec<&str> = adapter.split('/').collect();
        assert!(
            !known_identifier(&components, 7),
            "a network adapter's GUID"
        );
    }

    #[test]
    fn kernel_block_device_names_are_known() {
        for name in [
            "nvme0n1",
            "nvme0n1p4",
            "nvme12c3n1p10",
            "mmcblk0",
            "mmcblk0p2",
            "mmcblk1boot0",
            "mmcblk0rpmb",
        ] {
            assert!(is_block_device_name(name), "{name}");
        }
        for name in [
            "nvme",
            "nvme0",
            "nvme0n",
            "nvme0n1p",
            "nvme0n1x1",
            "mmcblk",
            "mmcblk0q1",
            "S4EWNX0R123456",
        ] {
            assert!(!is_block_device_name(name), "{name}");
        }
    }

    #[test]
    fn leaves_ordinary_text_alone() {
        let text = "flags\t: fpu avx512vpopcntdq avx512_vp2intersect sha_ni\nmicrocode\t: 0xa201205\n\
                    model name\t: AMD Ryzen 9 5950X 16-Core Processor\nintr 123456789012345678\n\
                    Linux version 7.0.0-44-generic (buildd@bos03-amd64-036)\n20XWCTO1WW\n";
        assert_eq!(kinds(text), []);
    }

    #[test]
    fn a_microcode_revision_is_known_in_cpuinfo_alone() {
        let text = b"processor\t: 0\nmicrocode\t: 0xa0011d5\nmodel name\t: AMD EPYC 7543\n";
        let mut masked = text.to_vec();
        mask_microcode(&mut masked);
        assert_eq!(shapes(&masked), []);
        assert_eq!(
            shapes(b"serial: 0xa0011d5\n")
                .into_iter()
                .map(|(shape, _)| shape)
                .collect::<Vec<_>>(),
            [Shape::AlphanumericRun]
        );
    }

    #[test]
    fn knows_identifiers_in_their_places() {
        let guid = "466747A0-70EC-11DE-8A39-0800200C9A66";
        let wmi = format!("/sys/bus/wmi/devices/{guid}");
        assert!(known_identifier(&wmi.split('/').collect::<Vec<_>>(), 5));
        let bus = format!("/sys/devices/platform/PNP0C14:00/wmi_bus/wmi_bus-PNP0C14:00/{guid}-1/x");
        let components: Vec<&str> = bus.split('/').collect();
        assert!(known_identifier(&components, 7));
        assert!(known_identifier(&components, 4), "an ACPI name");
        let elsewhere = format!("/sys/class/dmi/{guid}");
        assert!(!known_identifier(
            &elsewhere.split('/').collect::<Vec<_>>(),
            4
        ));
        assert!(is_pci_name("0000:00:14.0"));
        assert!(!is_pci_name("0000:00:14"));
    }

    #[test]
    fn finds_private_values_as_words_and_serials_in_any_encoding() {
        let mut private = PrivateValues::default();
        private.add_text("nas");
        private.serials.insert([0x1A, 0x2B, 0x3C, 0x4D]);
        let mut findings = Vec::new();
        check_private("a", b"pci nasty", false, &private, &mut findings);
        assert!(findings.is_empty(), "not a word of its own");
        check_private("b", b"host nas\n", false, &private, &mut findings);
        check_private("c", b"SERIAL=0x1a2b3c4d", false, &private, &mut findings);
        check_private(
            "d",
            &[0, 0x1A, 0x2B, 0x3C, 0x4D, 0],
            true,
            &private,
            &mut findings,
        );
        check_private(
            "e",
            &[0, 0x1A, 0x2B, 0x3C, 0x4D, 0],
            false,
            &private,
            &mut findings,
        );
        let places: Vec<&str> = findings
            .iter()
            .map(|finding| finding.place.as_str())
            .collect();
        assert_eq!(places, ["b", "c", "d"]);
    }
}
