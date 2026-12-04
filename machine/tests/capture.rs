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

//! The `capture` example over synthetic roots: what it publishes replays to its snapshot and holds
//! none of the machine's private values, and what it cannot clean it does not publish.

// The whole crate is test code: its helpers may unwrap, as the tests do.
#![cfg(test)]

#[path = "../examples/capture/publish.rs"]
mod publish;
#[path = "../examples/capture/write.rs"]
mod write;

use std::{fmt::Write as _, fs, path::Path};

use machine::{
    Bound, Reading, Root,
    recording::Recording,
    redact::{self, SerialClass},
    test_util::Tree,
    validate::{FindingKind, Shape},
};
use publish::CaptureError;
use serde::Serialize;

const GUID: &str = "466747A0-70EC-11DE-8A39-0800200C9A66";
const UUID: &str = "03000200-0400-0500-0006-000700080009";
const HOST: &str = "testbox-7";
const BOARD_SERIAL: &str = "MB1234567890XYZ";
const CPU_SERIAL: &str = "100000001234abcd";
const DDR4_SERIAL: [u8; 4] = [0x1A, 0x2B, 0x3C, 0x4D];
const DDR5_SERIAL: [u8; 4] = [0x5E, 0x6F, 0x70, 0x81];
const I2C: &str = "/sys/devices/pci0000:00/0000:00:14.0/i2c-0";

fn ddr4(serial: [u8; 4]) -> Vec<u8> {
    let mut image = vec![0_u8; 512];
    image[2] = 0x0C;
    image[323..325].copy_from_slice(&[0x19, 0x32]);
    image[325..329].copy_from_slice(&serial);
    image[329..349].copy_from_slice(b"BLM16G40C18U4B.M8FB1");
    image
}

fn ddr5(serial: [u8; 4]) -> Vec<u8> {
    let mut image = vec![0_u8; 1024];
    image[2] = 0x12;
    image[515..517].copy_from_slice(&[0x23, 0x10]);
    image[517..521].copy_from_slice(&serial);
    image
}

fn udev(serials: &[&str]) -> String {
    let mut data = String::new();
    for (slot, serial) in serials.iter().enumerate() {
        writeln!(data, "E:MEMORY_DEVICE_{slot}_LOCATOR=DIMM_{slot}").unwrap();
        writeln!(data, "E:MEMORY_DEVICE_{slot}_SERIAL_NUMBER={serial}").unwrap();
        writeln!(
            data,
            "E:MEMORY_DEVICE_{slot}_PART_NUMBER=BLM16G40C18U4B.M8FB1"
        )
        .unwrap();
        writeln!(data, "E:MEMORY_DEVICE_{slot}_ASSET_TAG=AT{slot}").unwrap();
    }
    data + "I:1266631\nE:ID_VENDOR=ASUS\n"
}

/// A machine with every kind of private value the redactor knows, and a WMI sensor.
fn machine(udev_serials: &[&str], images: &[Vec<u8>]) -> Tree {
    let tree = Tree::new();
    let wmi_device = format!("/sys/devices/platform/PNP0C14:00/wmi_bus/wmi_bus-PNP0C14:00/{GUID}");
    tree.file("/proc/sys/kernel/hostname", format!("{HOST}\n"))
        .file("/proc/sys/kernel/osrelease", "7.0.0-test\n")
        .file(
            "/sys/devices/virtual/dmi/id/board_serial",
            format!("{BOARD_SERIAL}\n"),
        )
        .file(
            "/sys/devices/virtual/dmi/id/product_uuid",
            format!("{UUID}\n"),
        )
        .file("/sys/devices/virtual/dmi/id/board_name", "X570 TEST\n")
        .link("/sys/class/dmi/id", "../../devices/virtual/dmi/id")
        .file("/run/udev/data/+dmi:id", udev(udev_serials))
        .file(
            &format!("{wmi_device}/hwmon/hwmon2/name"),
            "asus_wmi_sensors\n",
        )
        .link(
            &format!("{wmi_device}/hwmon/hwmon2/device"),
            &format!("../../../{GUID}"),
        )
        .link(
            "/sys/class/hwmon/hwmon2",
            &format!(
                "../../{}/hwmon/hwmon2",
                wmi_device.trim_start_matches("/sys/")
            ),
        )
        .link(
            &format!("/sys/bus/wmi/devices/{GUID}"),
            &format!("../../../{}", wmi_device.trim_start_matches("/sys/")),
        )
        .file(
            "/proc/cpuinfo",
            format!("processor\t: 0\nFeatures\t: fp asimd\nSerial\t\t: {CPU_SERIAL}\n"),
        );
    tree.dir("/sys/bus/i2c/drivers/ee1004");
    for (index, image) in images.iter().enumerate() {
        let device = format!("0-005{index}");
        tree.file(&format!("{I2C}/{device}/eeprom"), image).link(
            &format!("/sys/bus/i2c/drivers/ee1004/{device}"),
            &format!("../../../../devices/pci0000:00/0000:00:14.0/i2c-0/{device}"),
        );
    }
    tree
}

/// What the test reader makes of a machine: no private value, but the relations drawn from them.
#[derive(Debug, PartialEq, Serialize)]
struct View {
    board_name: String,
    host_name: String,
    slots: Vec<String>,
    images: Vec<String>,
    /// For each image, the slot whose serial is its serial, if exactly one.
    assigned: Vec<Option<usize>>,
    wmi: Vec<String>,
    hwmon_device: String,
    cpuinfo_lines: usize,
}

fn class(serial: SerialClass) -> String {
    match serial {
        SerialClass::Sentinel => "sentinel".to_owned(),
        SerialClass::Matchable(_) => "matchable".to_owned(),
        SerialClass::Unmatchable => "unmatchable".to_owned(),
    }
}

fn read(root: &Root) -> View {
    let text = |path: &str| root.read_text(path, Bound::ATTRIBUTE).unwrap_or_default();
    let udev = root
        .read_text("/run/udev/data/+dmi:id", Bound::UDEV_DATA)
        .unwrap_or_default();
    let slot_serials: Vec<SerialClass> = udev
        .lines()
        .filter_map(|line| {
            line.split_once("_SERIAL_NUMBER=")
                .map(|(_, serial)| redact::classify_text_serial(serial))
        })
        .collect();
    let devices = root
        .read_dir("/sys/bus/i2c/drivers/ee1004")
        .unwrap_or_default();
    let image_serials: Vec<SerialClass> = devices
        .iter()
        .filter_map(|device| {
            root.read_bytes(
                &format!("/sys/bus/i2c/drivers/ee1004/{device}/eeprom"),
                Bound::SPD,
            )
            .ok()
        })
        .map(|image| {
            let range = if image[2] == 0x0C { 325..329 } else { 517..521 };
            let Some(serial) = image.get(range) else {
                return SerialClass::Unmatchable;
            };
            redact::classify_spd_serial(serial.try_into().unwrap())
        })
        .collect();
    let assigned = image_serials
        .iter()
        .map(|image| {
            let SerialClass::Matchable(bytes) = image else {
                return None;
            };
            let slots: Vec<usize> = slot_serials
                .iter()
                .enumerate()
                .filter(|(_, slot)| **slot == SerialClass::Matchable(*bytes))
                .map(|(index, _)| index)
                .collect();
            (slots.len() == 1).then(|| slots[0])
        })
        .collect();
    View {
        board_name: text("/sys/class/dmi/id/board_name").trim().to_owned(),
        host_name: text("/proc/sys/kernel/hostname").trim().to_owned(),
        slots: slot_serials.into_iter().map(class).collect(),
        images: image_serials.into_iter().map(class).collect(),
        assigned,
        wmi: root
            .read_dir("/sys/bus/wmi/devices")
            .unwrap_or_default()
            .into_iter()
            .map(|name| format!("/sys/bus/wmi/devices/{name}"))
            .collect(),
        hwmon_device: root
            .real_path("/sys/class/hwmon/hwmon2/device")
            .unwrap_or_default(),
        cpuinfo_lines: root
            .read_text("/proc/cpuinfo", Bound::CPUINFO_PER_CPU)
            .unwrap_or_default()
            .lines()
            .count(),
    }
}

/// Every file below `dir`, with its contents.
fn files(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            found.push((path.display().to_string(), fs::read(&path).unwrap()));
        }
    }
    found
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window.eq_ignore_ascii_case(needle))
}

fn output(tree: &Tree) -> (tempfile::TempDir, std::path::PathBuf) {
    let parent = tempfile::tempdir().unwrap();
    let out = parent.path().join("machine");
    let _ = tree;
    (parent, out)
}

#[test]
fn a_capture_replays_to_its_snapshot_and_holds_no_private_value() {
    let tree = machine(
        &["1A2B3C4D", "5E6F7081"],
        &[ddr4(DDR4_SERIAL), ddr5(DDR5_SERIAL)],
    );
    let (parent, out) = output(&tree);
    publish::capture(tree.path(), &out, read).unwrap();

    let snapshot: View = {
        let text = fs::read_to_string(out.join(publish::SNAPSHOT)).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        let replayed =
            serde_json::to_value(read(&Recording::load(&out).unwrap().into_root())).unwrap();
        assert_eq!(replayed, value);
        let live = read(&Root::live(tree.path()));
        assert_eq!(
            value["assigned"],
            serde_json::to_value(&live.assigned).unwrap(),
            "relations survive redaction"
        );
        assert_eq!(live.assigned, [Some(0), Some(1)]);
        live
    };
    assert_eq!(snapshot.board_name, "X570 TEST");
    assert_eq!(snapshot.wmi, [format!("/sys/bus/wmi/devices/{GUID}")]);

    let originals: [&[u8]; 7] = [
        HOST.as_bytes(),
        BOARD_SERIAL.as_bytes(),
        UUID.as_bytes(),
        CPU_SERIAL.as_bytes(),
        b"1A2B3C4D",
        b"5E6F7081",
        b"AT0",
    ];
    let published = files(&out);
    assert!(published.len() > 5, "{published:?}");
    for (path, contents) in &published {
        for original in originals {
            assert!(
                !contains(contents, original),
                "{path} holds {}",
                String::from_utf8_lossy(original)
            );
        }
        assert!(
            !contains(contents, &DDR4_SERIAL) && !contains(contents, &DDR5_SERIAL),
            "{path}"
        );
    }
    let manifest = fs::read_to_string(out.join("recording.json")).unwrap();
    assert!(
        manifest.contains(GUID),
        "the WMI GUID stays in device paths and link targets"
    );
    assert_eq!(
        fs::read_dir(parent.path()).unwrap().count(),
        1,
        "no staging is left"
    );
}

fn assert_nothing_published(parent: &Path) {
    assert_eq!(
        fs::read_dir(parent).unwrap().count(),
        0,
        "neither the output nor its staging"
    );
}

#[test]
fn a_uuid_the_redactor_does_not_know_is_not_published() {
    let tree = machine(&[], &[]);
    tree.file(
        "/sys/devices/virtual/dmi/id/board_name",
        format!("{UUID}\n"),
    );
    let (parent, out) = output(&tree);
    let Err(CaptureError::Findings(findings)) = publish::capture(tree.path(), &out, read) else {
        panic!("published");
    };
    assert!(
        findings.iter().any(
            |finding| finding.place == "/sys/devices/virtual/dmi/id/board_name"
                && finding.kind
                    == FindingKind::Shape {
                        shape: Shape::Uuid,
                        text: UUID.to_owned()
                    }
        ),
        "{findings:?}"
    );
    assert_nothing_published(parent.path());
}

#[test]
fn a_private_value_the_redactor_missed_is_not_published() {
    let tree = machine(&[], &[]);
    tree.file(
        "/sys/devices/virtual/dmi/id/board_name",
        format!("{HOST}\n"),
    );
    let (parent, out) = output(&tree);
    let Err(CaptureError::Findings(findings)) = publish::capture(tree.path(), &out, read) else {
        panic!("published");
    };
    assert!(
        findings
            .iter()
            .any(|finding| finding.kind == FindingKind::PrivateValue),
        "{findings:?}"
    );
    assert!(
        !findings
            .iter()
            .any(|finding| format!("{finding}").contains(HOST)),
        "a finding never shows the value"
    );
    assert_nothing_published(parent.path());
}

#[test]
fn an_existing_output_is_left_alone() {
    let tree = machine(&[], &[]);
    let (parent, out) = output(&tree);
    fs::create_dir(&out).unwrap();
    fs::write(out.join("keep"), "mine").unwrap();
    assert!(matches!(
        publish::capture(tree.path(), &out, read),
        Err(CaptureError::Exists(_))
    ));
    assert_eq!(fs::read_to_string(out.join("keep")).unwrap(), "mine");
    assert_eq!(fs::read_dir(parent.path()).unwrap().count(), 1);
}

#[test]
fn sentinel_serials_pass_unchanged_and_an_unmatchable_one_is_replaced() {
    let mut zeros = ddr4([0; 4]);
    zeros[323..325].fill(0);
    let mut ones = ddr4([0xFF; 4]);
    ones[323..325].fill(0xFF);
    let images = [zeros, ones];
    let tree = machine(&["Not Specified", "00000000", "AB-1234"], &images);
    let (_parent, out) = output(&tree);
    publish::capture(tree.path(), &out, read).unwrap();

    for (index, image) in images.iter().enumerate() {
        let path = out.join(format!("tree{I2C}/0-005{index}/eeprom"));
        assert_eq!(
            &fs::read(path).unwrap(),
            image,
            "image {index} byte for byte"
        );
    }
    let udev = fs::read_to_string(out.join("tree/run/udev/data/+dmi:id")).unwrap();
    assert!(
        udev.contains("E:MEMORY_DEVICE_0_SERIAL_NUMBER=Not Specified\n"),
        "{udev}"
    );
    assert!(
        udev.contains("E:MEMORY_DEVICE_1_SERIAL_NUMBER=00000000\n"),
        "{udev}"
    );
    assert!(
        udev.contains("E:MEMORY_DEVICE_2_SERIAL_NUMBER=UNMATCHABLE\n"),
        "{udev}"
    );
    for (path, contents) in files(&out) {
        assert!(!contains(&contents, b"AB-1234"), "{path}");
    }
    let replayed = read(&Recording::load(&out).unwrap().into_root());
    assert_eq!(replayed.slots, ["sentinel", "sentinel", "unmatchable"]);
    assert_eq!(replayed.images, ["sentinel", "sentinel"]);
    assert_eq!(replayed.assigned, [None, None]);
}
#[test]
fn the_manufacturer_bytes_of_an_spd_image_are_published_zeroed() {
    let mut image = ddr4([0; 4]);
    image[353..367].copy_from_slice(b"S4EWNX0R123456");
    image[367..376].copy_from_slice(b"421701686");
    image[381] = 0xDD;
    let tree = machine(&[], &[image]);
    let (_parent, out) = output(&tree);
    publish::capture(tree.path(), &out, read).unwrap();
    let eeproms: Vec<_> = files(&out)
        .into_iter()
        .filter(|(path, _)| path.ends_with("/eeprom"))
        .collect();
    assert_eq!(eeproms.len(), 1);
    for (path, contents) in eeproms {
        assert!(contents[353..384].iter().all(|byte| *byte == 0), "{path}");
    }
    for (path, contents) in files(&out) {
        assert!(!contains(&contents, b"S4EWNX0R123456"), "{path}");
        assert!(!contains(&contents, b"421701686"), "{path}");
    }
}

#[test]
fn an_identifier_in_the_free_bytes_of_an_spd_image_is_not_published() {
    let team_group =
        fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/spd/teamgroup-ud5-6000.bin"))
            .unwrap();
    let mut profile_name = team_group.clone();
    profile_name[654..668].copy_from_slice(b"S4EWNX0R123456"); // XMP 3.0 profile 1 name
    let mut user_bytes = team_group;
    user_bytes[990..1004].copy_from_slice(b"S4EWNX0R123456"); // past the EXPO block
    let mut ddr4_user_bytes = ddr4([0; 4]);
    ddr4_user_bytes[490..504].copy_from_slice(b"S4EWNX0R123456"); // past the XMP 2.0 profiles
    for (place, image) in [
        ("an XMP 3.0 profile name", profile_name),
        ("DDR5 end-user bytes", user_bytes),
        ("DDR4 end-user bytes", ddr4_user_bytes),
    ] {
        let tree = machine(&[], &[image]);
        let (parent, out) = output(&tree);
        let Err(CaptureError::Findings(findings)) = publish::capture(tree.path(), &out, read)
        else {
            panic!("{place}: published");
        };
        assert!(
            findings.iter().any(|finding| matches!(
                &finding.kind,
                FindingKind::Shape { shape: Shape::AlphanumericRun, text }
                    if text.contains("S4EWNX0R123456")
            )),
            "{place}: {findings:?}"
        );
        assert_nothing_published(parent.path());
    }
}

#[test]
fn an_eeprom_of_no_known_layout_is_not_published() {
    let mut ddr3 = vec![0_u8; 256];
    ddr3[2] = 0x0B;
    ddr3[122..126].copy_from_slice(&DDR4_SERIAL);
    let tree = machine(&[], &[ddr3]);
    let (parent, out) = output(&tree);
    let Err(CaptureError::Findings(findings)) = publish::capture(tree.path(), &out, read) else {
        panic!("published");
    };
    assert!(
        findings
            .iter()
            .any(|finding| finding.kind == FindingKind::UnknownEeprom
                && finding.place.ends_with("/0-0050/eeprom")),
        "{findings:?}"
    );
    assert_nothing_published(parent.path());
}

/// A machine with one slot of serial `slot_serial` and one DDR4 image of serial `image_serial`.
fn one_module(slot_serial: &str, image_serial: [u8; 4]) -> Tree {
    let tree = Tree::new();
    tree.file(
        "/run/udev/data/+dmi:id",
        format!(
            "E:MEMORY_ARRAY_NUM_DEVICES=1\nE:MEMORY_DEVICE_0_PRESENT=1\nE:MEMORY_DEVICE_0_SIZE=8589934592\n\
             E:MEMORY_DEVICE_0_MODULE_MANUFACTURER_ID=Bank 6, Hex 0x9B\nE:MEMORY_DEVICE_0_SERIAL_NUMBER={slot_serial}\n"
        ),
    )
    .file(&format!("{I2C}/0-0050/eeprom"), machine::test_util::ddr4_image([0x85, 0x9B], image_serial, "M471A1K43DB1-CWE"))
    .link("/sys/bus/i2c/drivers/ee1004/0-0050", "../../../../devices/pci0000:00/0000:00:14.0/i2c-0/0-0050");
    tree
}

#[test]
fn a_decoded_image_with_xmp_names_captures_and_replays_to_its_snapshot() {
    let mut image =
        fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/spd/teamgroup-ud5-6000.bin"))
            .unwrap();
    image[517..521].copy_from_slice(&DDR5_SERIAL);
    let tree = Tree::new();
    tree.file(&format!("{I2C}/1-0051/eeprom"), &image).link(
        "/sys/bus/i2c/drivers/spd5118/1-0051",
        "../../../../devices/pci0000:00/0000:00:14.0/i2c-0/1-0051",
    );
    let (_parent, out) = output(&tree);
    publish::capture(tree.path(), &out, machine::Snapshot::read).unwrap();
    let snapshot = machine::Snapshot::read(&Recording::load(&out).unwrap().into_root());
    assert_eq!(
        publish::to_json(&snapshot).unwrap(),
        fs::read_to_string(out.join(publish::SNAPSHOT)).unwrap()
    );
    let Reading::Value(images) = &snapshot.memory.images else {
        panic!("no images");
    };
    let Reading::Value(decoded) = &images[0].decoded else {
        panic!("not decoded: {:?}", images[0].decoded);
    };
    let Some(machine::spd::Checked::Valid(xmp)) = &decoded.xmp else {
        panic!("no XMP: {:?}", decoded.xmp);
    };
    assert_eq!(
        xmp.profiles[0].profile_name.as_deref(),
        Some("TG-6000-38-38-78")
    );
    for (path, contents) in files(&out) {
        assert!(!contains(&contents, &DDR5_SERIAL), "{path}");
    }
}

#[test]
fn the_system_captures_with_its_drive_models_and_without_its_serials() {
    const NVME: &str = "/sys/devices/pci0000:00/0000:00:01.1/0000:01:00.0/nvme/nvme0";
    let tree = Tree::new();
    tree.file("/sys/class/dmi/id/board_name", "ROG CROSSHAIR VII HERO\n")
        .file(
            "/sys/class/dmi/id/product_serial",
            format!("{BOARD_SERIAL}\n"),
        )
        .file("/sys/class/dmi/id/product_uuid", format!("{UUID}\n"))
        .file(&format!("{NVME}/model"), "CT2000MX500SSD1\n")
        .file(&format!("{NVME}/serial"), "S7DSNJ0X123456A\n")
        .file(&format!("{NVME}/nvme0n1/size"), "7814037168\n")
        .file(&format!("{NVME}/nvme0n1/nvme0n1p1/partition"), "1\n")
        .link(&format!("{NVME}/nvme0n1/device"), "../../nvme0")
        .link(
            "/sys/class/block/nvme0n1",
            &format!("../../..{NVME}/nvme0n1"),
        )
        .link(
            "/sys/class/block/nvme0n1p1",
            &format!("../../..{NVME}/nvme0n1/nvme0n1p1"),
        );
    let (_parent, out) = output(&tree);
    publish::capture(tree.path(), &out, machine::Snapshot::read).unwrap();
    let snapshot = machine::Snapshot::read(&Recording::load(&out).unwrap().into_root());
    assert_eq!(
        publish::to_json(&snapshot).unwrap(),
        fs::read_to_string(out.join(publish::SNAPSHOT)).unwrap()
    );
    let Reading::Value(drives) = &snapshot.system.drives else {
        panic!("no drives");
    };
    assert_eq!(
        drives[0].model,
        Reading::Value("CT2000MX500SSD1".to_owned())
    );
    for (path, contents) in files(&out) {
        for private in [BOARD_SERIAL.as_bytes(), UUID.as_bytes(), b"S7DSNJ0X123456A"] {
            assert!(!contains(&contents, private), "{path}");
        }
    }
}

#[test]
fn images_that_identify_nothing_stay_unassigned_through_capture_and_replay() {
    for (slot, image) in [
        ("00000000", [0; 4]),
        ("Not Specified", [0x1A, 0x2B, 0x3C, 0x4D]),
        ("AB-1234", [0x1A, 0x2B, 0x3C, 0x4D]),
    ] {
        let tree = one_module(slot, image);
        let (_parent, out) = output(&tree);
        publish::capture(tree.path(), &out, machine::Snapshot::read)
            .unwrap_or_else(|err| panic!("{slot}: {err}"));
        let snapshot = machine::Snapshot::read(&Recording::load(&out).unwrap().into_root());
        let Reading::Value(images) = &snapshot.memory.images else {
            panic!("{slot}: no images");
        };
        assert_eq!(
            images[0].slot,
            Reading::NoValue(machine::Reason::SlotUnknown),
            "{slot}"
        );
        assert!(
            matches!(images[0].identity, Reading::Value(_)),
            "{slot}: the image itself is valid"
        );
        for (path, contents) in files(&out) {
            assert!(!contains(&contents, b"AB-1234"), "{path}");
        }
    }
}
