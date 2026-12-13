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

//! The report's capture (`machine::capture`): it reads the fixed list of places beside the
//! snapshot's files, its recording replays to the snapshot and passes the checks, and a capture
//! made over a recording replayed keeps that recording's contents.

// The whole crate is test code: its helpers may unwrap, as the tests do.
#![cfg(test)]

use std::{collections::BTreeMap, path::Path};

use machine::{
    Bound, Root, Snapshot,
    capture::{self, CheckError},
    recording::{self, Recording},
    test_util::Tree,
    validate::{self, FindingKind},
};

const HOST: &str = "testbox-7";
const BATTERY_SERIAL: &str = "SN0042XQ77";
/// A USB serial number of a shape no check suspects.
const HID_SERIAL: &str = "7012345";
const MOUSE_MAC: &str = "e4:5f:01:2a:7b:9c";

/// A laptop with a hwmon device behind a PCI device, a battery, a thermal zone, a cooling device,
/// loaded modules and an SPD device.
fn machine() -> Tree {
    let tree = Tree::new();
    let pci = "/sys/devices/pci0000:00/0000:00:18.3";
    tree.file("/proc/sys/kernel/hostname", format!("{HOST}\n"))
        .file("/proc/sys/kernel/osrelease", "7.0.0-test\n")
        .file(&format!("{pci}/hwmon/hwmon1/name"), "k10temp\n")
        .file(&format!("{pci}/hwmon/hwmon1/temp1_input"), "45250\n")
        .file(&format!("{pci}/hwmon/hwmon1/temp1_label"), "Tctl\n")
        .file(&format!("{pci}/hwmon/hwmon1/uevent"), "")
        .link(&format!("{pci}/hwmon/hwmon1/device"), "../../../0000:00:18.3")
        .link("/sys/class/hwmon/hwmon1", "../../devices/pci0000:00/0000:00:18.3/hwmon/hwmon1")
        .file(&format!("{pci}/vendor"), "0x1022\n")
        .file(&format!("{pci}/device"), "0x1653\n")
        .file(
            &format!("{pci}/modalias"),
            "pci:v00001022d00001653sv00000000sd00000000bc06sc00i00\n",
        )
        .file(
            &format!("{pci}/uevent"),
            "DRIVER=k10temp\nPCI_ID=1022:1653\nPCI_SLOT_NAME=0000:00:18.3\nMODALIAS=pci:v00001022d00001653sv00000000sd00000000bc06sc00i00\n",
        )
        .link(&format!("{pci}/driver"), "../../../bus/pci/drivers/k10temp")
        .file(
            "/proc/modules",
            "k10temp 12288 0 - Live 0xffffffffc0a1b000\nee1004 12288 0 - Live 0x0000000000000000\n",
        );
    let battery = "/sys/devices/LNXSYSTM:00/LNXSYBUS:00/PNP0C0A:00/power_supply/BAT0";
    tree.file(&format!("{battery}/type"), "Battery\n")
        .file(&format!("{battery}/status"), "Discharging\n")
        .file(&format!("{battery}/model_name"), "5B10W13930\n")
        .file(&format!("{battery}/serial_number"), format!("{BATTERY_SERIAL}\n"))
        .file(
            &format!("{battery}/uevent"),
            format!(
                "POWER_SUPPLY_NAME=BAT0\nPOWER_SUPPLY_MODEL_NAME=5B10W13930\nPOWER_SUPPLY_SERIAL_NUMBER={BATTERY_SERIAL}\n"
            ),
        )
        .link(
            "/sys/class/power_supply/BAT0",
            "../../devices/LNXSYSTM:00/LNXSYBUS:00/PNP0C0A:00/power_supply/BAT0",
        );
    let zone = "/sys/devices/virtual/thermal/thermal_zone0";
    tree.file(&format!("{zone}/type"), "acpitz\n")
        .file(&format!("{zone}/temp"), "48000\n")
        .file(&format!("{zone}/policy"), "step_wise\n")
        .file(&format!("{zone}/trip_point_0_temp"), "105000\n")
        .file(&format!("{zone}/trip_point_0_type"), "critical\n")
        .link(
            "/sys/class/thermal/thermal_zone0",
            "../../devices/virtual/thermal/thermal_zone0",
        );
    let cooling = "/sys/devices/virtual/thermal/cooling_device0";
    tree.file(&format!("{cooling}/type"), "Processor\n")
        .file(&format!("{cooling}/max_state"), "3\n")
        .file(&format!("{cooling}/cur_state"), "0\n")
        .link(
            "/sys/class/thermal/cooling_device0",
            "../../devices/virtual/thermal/cooling_device0",
        );
    // A USB HID sensor device, which tells its serial number in its uevent, and a Bluetooth
    // mouse's battery, named after the mouse's address.
    let hid = "/sys/devices/pci0000:00/0000:00:14.0/usb1/1-4/1-4:1.0/0003:1B1C:1C1E.0004";
    tree.file(&format!("{hid}/hwmon/hwmon2/name"), "corsairpsu\n")
        .file(&format!("{hid}/hwmon/hwmon2/temp1_input"), "38000\n")
        .link(&format!("{hid}/hwmon/hwmon2/device"), "../../../0003:1B1C:1C1E.0004")
        .link(
            "/sys/class/hwmon/hwmon2",
            "../../devices/pci0000:00/0000:00:14.0/usb1/1-4/1-4:1.0/0003:1B1C:1C1E.0004/hwmon/hwmon2",
        )
        .file(
            &format!("{hid}/uevent"),
            format!("DRIVER=corsair-psu\nHID_ID=0003:00001B1C:00001C1E\nHID_NAME=Corsair RM850i\nHID_PHYS=usb-0000:00:14.0-4/input0\nHID_UNIQ={HID_SERIAL}\n"),
        );
    let mouse = format!(
        "/sys/devices/virtual/misc/uhid/0005:046D:B023.0005/power_supply/hid-{MOUSE_MAC}-battery"
    );
    tree.file(&format!("{mouse}/type"), "Battery\n")
        .file(&format!("{mouse}/scope"), "Device\n")
        .file(&format!("{mouse}/capacity"), "70\n")
        .file(
            &format!("{mouse}/uevent"),
            format!("POWER_SUPPLY_NAME=hid-{MOUSE_MAC}-battery\nPOWER_SUPPLY_TYPE=Battery\nPOWER_SUPPLY_SCOPE=Device\n"),
        )
        .link(
            &format!("/sys/class/power_supply/hid-{MOUSE_MAC}-battery"),
            &format!("../../devices/virtual/misc/uhid/0005:046D:B023.0005/power_supply/hid-{MOUSE_MAC}-battery"),
        );
    let spd = "/sys/devices/pci0000:00/0000:00:14.0/i2c-0/0-0050";
    tree.file(&format!("{spd}/name"), "ee1004\n")
        .file(&format!("{spd}/modalias"), "i2c:ee1004\n")
        .link(
            "/sys/bus/i2c/drivers/ee1004/0-0050",
            "../../../../devices/pci0000:00/0000:00:14.0/i2c-0/0-0050",
        );
    tree
}

/// The files of `recording` by path.
fn files(recording: &Recording) -> BTreeMap<String, Vec<u8>> {
    recording
        .files()
        .map(|(path, bytes)| (path.to_owned(), bytes.to_vec()))
        .collect()
}

#[test]
fn the_places_are_read_and_redacted() {
    let tree = machine();
    let capture = capture::record(&Root::live(tree.path()), Snapshot::read);
    let files = files(&capture.recording);
    for path in [
        "/sys/devices/pci0000:00/0000:00:18.3/hwmon/hwmon1/temp1_input",
        "/sys/devices/pci0000:00/0000:00:18.3/hwmon/hwmon1/temp1_label",
        "/sys/devices/pci0000:00/0000:00:18.3/modalias",
        "/sys/devices/pci0000:00/0000:00:18.3/uevent",
        "/proc/modules",
        "/sys/devices/LNXSYSTM:00/LNXSYBUS:00/PNP0C0A:00/power_supply/BAT0/model_name",
        "/sys/devices/virtual/thermal/thermal_zone0/trip_point_0_temp",
        "/sys/devices/virtual/thermal/cooling_device0/max_state",
        "/sys/devices/pci0000:00/0000:00:14.0/i2c-0/0-0050/modalias",
    ] {
        assert!(files.contains_key(path), "{path} is not in the recording");
    }
    assert!(
        !files.contains_key(
            "/sys/devices/LNXSYSTM:00/LNXSYBUS:00/PNP0C0A:00/power_supply/BAT0/serial_number"
        ),
        "the serial number is not read"
    );
    let uevent = String::from_utf8(
        files["/sys/devices/LNXSYSTM:00/LNXSYBUS:00/PNP0C0A:00/power_supply/BAT0/uevent"].clone(),
    )
    .unwrap();
    assert!(uevent.contains("POWER_SUPPLY_SERIAL_NUMBER=REDACTED-1\n"));
    assert!(!uevent.contains(BATTERY_SERIAL));
    // The HID device's serial number is replaced, and the mouse's address wherever it is: in
    // the paths, the listing of the power supplies, the links and the files.
    let hid = String::from_utf8(
        files["/sys/devices/pci0000:00/0000:00:14.0/usb1/1-4/1-4:1.0/0003:1B1C:1C1E.0004/uevent"]
            .clone(),
    )
    .unwrap();
    assert!(hid.contains("HID_UNIQ=REDACTED-2\n"), "{hid}");
    let manifest = capture.recording.manifest_json();
    for needle in [HID_SERIAL, MOUSE_MAC] {
        assert!(!manifest.contains(needle), "the manifest holds {needle}");
        for (path, contents) in &files {
            assert!(!path.contains(needle), "{path}");
            assert!(
                !String::from_utf8_lossy(contents).contains(needle),
                "{path} holds {needle}"
            );
        }
    }
    assert!(manifest.contains("hid-REDACTED-MAC-1-battery"));
    let supplies = Snapshot::read(&capture.recording.clone().into_root())
        .power
        .supplies;
    assert!(
        supplies
            .value()
            .unwrap()
            .iter()
            .any(|supply| supply.name == "hid-REDACTED-MAC-1-battery"),
        "the battery replays under its placeholder"
    );
    // The host name, the battery's serial number, the HID device's and the mouse's address.
    assert_eq!(capture.private.text_count(), 4);
}

#[test]
fn a_capture_with_the_places_passes_the_checks() {
    let tree = machine();
    let capture = capture::record(&Root::live(tree.path()), Snapshot::read);
    let snapshot =
        capture::to_json(&Snapshot::read(&capture.recording.clone().into_root())).unwrap();
    // Written and read back: here, from the recording's own files.
    let manifest = capture.recording.manifest_json();
    let contents = files(&capture.recording);
    let dir = Path::new("recording");
    let written = Recording::read_from(dir, manifest.as_bytes(), |file| {
        let path = format!(
            "/{}",
            file.strip_prefix(dir.join(recording::TREE))
                .unwrap()
                .display()
        );
        Ok(contents[&path].clone())
    })
    .unwrap();
    capture::check(written, &capture, &snapshot, Snapshot::read).unwrap();
}

#[test]
fn a_planted_value_or_another_recording_fails_the_checks() {
    let tree = machine();
    let mut capture = capture::record(&Root::live(tree.path()), Snapshot::read);
    let snapshot =
        capture::to_json(&Snapshot::read(&capture.recording.clone().into_root())).unwrap();
    capture.private.add_text(HOST);
    let planted = format!("{{\"host\": \"{HOST}\"}}");
    let findings = validate::check_snapshot(&planted, &capture.private);
    assert!(
        findings
            .iter()
            .any(|finding| finding.kind == FindingKind::PrivateValue)
    );
    let other = capture::record(&Root::live(Tree::new().path()), Snapshot::read).recording;
    assert!(matches!(
        capture::check(other, &capture, &snapshot, Snapshot::read),
        Err(CheckError::NotWritten | CheckError::Findings(_))
    ));
}

#[test]
fn a_capture_over_a_replay_keeps_the_recording_and_its_snapshot() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/testdata");
    for name in [
        "captures/desktop-5950x",
        "captures/laptop-13700h",
        "captures/laptop-6600u",
        "built/workstation",
        "built/virtual-machine",
    ] {
        let original = Recording::load(&dir.join(name)).unwrap();
        let snapshot = capture::to_json(&Snapshot::read(&original.clone().into_root())).unwrap();
        let capture = capture::record(&original.clone().into_root(), Snapshot::read);
        assert!(capture.private.is_empty(), "{name}");
        let replayed =
            capture::to_json(&Snapshot::read(&capture.recording.clone().into_root())).unwrap();
        assert_eq!(replayed, snapshot, "{name}");
        for (path, bytes) in capture.recording.files() {
            assert_eq!(
                original
                    .clone()
                    .into_root()
                    .read_bytes(path, Bound::CEILING)
                    .as_deref(),
                Ok(bytes),
                "{name}: {path}"
            );
        }
        assert!(
            validate::check(&capture.recording, &snapshot, &capture.private).is_empty(),
            "{name}"
        );
    }
}
