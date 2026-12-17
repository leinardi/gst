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

//! The captures of real machines (`tests/testdata/captures/`, byte for byte as captured): each replays to the snapshot taken in the
//! same run, holds no serial, and agrees with the table of spike 4; the desktop's SPD images
//! decode to what the modules declare.

// The whole crate is test code: its helpers may unwrap, as the tests do.
#![cfg(test)]

#[path = "../examples/capture/publish.rs"]
#[expect(
    dead_code,
    reason = "these tests take only the snapshot's file name and JSON from it"
)]
mod publish;
#[path = "../examples/capture/write.rs"]
#[expect(dead_code, reason = "publish.rs needs it; these tests publish nothing")]
mod write;

use std::{
    fs,
    path::{Path, PathBuf},
};

use machine::{
    Reading, Root, Snapshot,
    recording::{Recording, TREE},
    redact::{SerialClass, classify_spd_serial, classify_text_serial},
    spd::{Checked, Manufacturer, MemoryType},
};
use serde_json::Value;

const CAPTURES: [&str; 6] = [
    "ci-aarch64",
    "desktop-5950x",
    "laptop-13700h",
    "laptop-6600u",
    "nas-5655g",
    "nas-e2124g",
];

fn manifest_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn capture(name: &str) -> PathBuf {
    manifest_dir().join("tests/testdata/captures").join(name)
}

fn replayed(name: &str) -> Snapshot {
    Snapshot::read(&Recording::load(&capture(name)).unwrap().into_root())
}

#[test]
fn each_capture_replays_to_its_snapshot() {
    for name in CAPTURES {
        let published = fs::read_to_string(capture(name).join(publish::SNAPSHOT)).unwrap();
        assert_eq!(
            publish::to_json(&replayed(name)).unwrap(),
            published,
            "{name}"
        );
    }
}

/// Every file of a capture's tree, with its path in the machine's view.
fn files(name: &str) -> Vec<(String, Vec<u8>)> {
    fn walk(dir: &Path, view: &str, found: &mut Vec<(String, Vec<u8>)>) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = format!("{view}/{}", entry.file_name().to_string_lossy());
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                walk(&entry.path(), &path, found);
            } else if kind.is_file() {
                found.push((path, fs::read(entry.path()).unwrap()));
            }
        }
    }
    let mut found = Vec::new();
    walk(&capture(name).join(TREE), "", &mut found);
    found
}

/// A placeholder of the redactor: a serial of seven zeros and a digit from 1, or `REDACTED-<n>`.
fn is_placeholder(text: &str) -> bool {
    let text = text.trim();
    text.strip_prefix("REDACTED-").is_some_and(|number| {
        !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
    }) || (text.len() == 8 && text.starts_with("0000000") && text != "00000000")
}

#[test]
fn no_capture_holds_a_serial() {
    for name in CAPTURES {
        let mut serial_places = 0;
        for (path, contents) in files(name) {
            let file = path.rsplit('/').next().unwrap();
            let text = String::from_utf8_lossy(&contents);
            if path.starts_with("/run/udev/data/") {
                for line in text.lines().filter(|line| line.contains("SERIAL_NUMBER=")) {
                    let value = line.split_once('=').unwrap().1;
                    // A placeholder, or a firmware filler that identifies nothing and is kept.
                    assert!(
                        is_placeholder(value)
                            || classify_text_serial(value) == SerialClass::Sentinel,
                        "{name}: {path}: {line}"
                    );
                    serial_places += 1;
                }
            } else if file == "eeprom" {
                // Where the serial and the manufacturing date sit depends on the memory type.
                let (serial_at, date_at, vendor_bytes) = match contents.get(2) {
                    Some(0x0C) => (325..329, 323..325, 353..384),
                    Some(0x12) => (517..521, 515..517, 555..640),
                    other => panic!("{name}: {path}: memory type {other:02x?}"),
                };
                assert!(
                    contents.len() >= vendor_bytes.end,
                    "{name}: {path}: {} bytes",
                    contents.len()
                );
                let serial: [u8; 4] = contents[serial_at].try_into().unwrap();
                // A placeholder of the redactor, or a serial of zeros the module was given.
                assert!(
                    match classify_spd_serial(serial) {
                        SerialClass::Matchable(_) => serial[..3] == [0, 0, 0],
                        SerialClass::Sentinel => true,
                        SerialClass::Unmatchable => false,
                    },
                    "{name}: {path}: {serial:02x?}"
                );
                assert_eq!(
                    contents[date_at],
                    [0, 0],
                    "{name}: {path}: the date is zeroed"
                );
                let data = &contents[vendor_bytes];
                assert!(
                    data.iter().all(|byte| *byte == 0) || data.iter().all(|byte| *byte == 0xFF),
                    "{name}: {path}: the manufacturer's data is zeroed"
                );
                serial_places += 1;
            } else if [
                "serial",
                "product_serial",
                "board_serial",
                "chassis_serial",
                "product_uuid",
            ]
            .contains(&file)
            {
                assert!(
                    text.trim().starts_with("REDACTED"),
                    "{name}: {path}: {text}"
                );
                serial_places += 1;
            }
            assert!(
                !path.ends_with("/hostname") || text.trim() == "redacted-host",
                "{name}: {path}"
            );
        }
        assert!(
            serial_places > 0,
            "{name}: the capture has serials in their places"
        );
        // And no identifier of a shape the redactor does not know, anywhere.
        let recording = Recording::load(&capture(name)).unwrap();
        let snapshot = fs::read_to_string(capture(name).join(publish::SNAPSHOT)).unwrap();
        let findings = machine::validate::check(
            &recording,
            &snapshot,
            &machine::redact::PrivateValues::default(),
        );
        assert!(findings.is_empty(), "{name}: {findings:?}");
    }
}

/// The JSON of a snapshot.
fn json(snapshot: &Snapshot) -> Value {
    serde_json::from_str(&publish::to_json(snapshot).unwrap()).unwrap()
}

/// Checks the expectations of `name` against `snapshot`: each item a JSON pointer into it, and
/// `expect` (`value`, or the reason of no value), `count` (the items of an array or object) or
/// `equals` (the value itself); an item without one of them, or with another key, fails.
fn check_expectations(name: &str, snapshot: &Value) {
    let path = manifest_dir()
        .join("tests/expectations")
        .join(format!("{name}.json"));
    let expectations: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    let items = expectations["items"].as_array().unwrap();
    assert_ne!(items.as_slice(), [] as [Value; 0]);
    let mut failures = Vec::new();
    for item in items {
        let label = item["item"].as_str().unwrap();
        let place = item["at"].as_str().unwrap();
        let keys: Vec<&str> = item
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert!(
            keys.iter()
                .all(|key| ["item", "at", "expect", "count", "equals"].contains(key))
                && keys
                    .iter()
                    .any(|key| ["expect", "count", "equals"].contains(key)),
            "{name}: {label}: an item asserts with expect, count or equals, and has no other key: {keys:?}"
        );
        let Some(found) = snapshot.pointer(place) else {
            failures.push(format!("{label}: nothing at {place}"));
            continue;
        };
        if let Some(expect) = item.get("expect").and_then(Value::as_str) {
            let got = if found.get("value").is_some() {
                "value"
            } else {
                found
                    .pointer("/no_value/reason")
                    .and_then(Value::as_str)
                    .unwrap_or("not a reading")
            };
            if got != expect {
                failures.push(format!("{label}: {place} is {got}, not {expect}"));
            }
        }
        if let Some(count) = item.get("count").and_then(Value::as_u64) {
            let got = match found {
                Value::Array(items) => items.len(),
                Value::Object(fields) => fields.len(),
                Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => usize::MAX,
            };
            if u64::try_from(got).ok() != Some(count) {
                failures.push(format!("{label}: {place} has {got} items, not {count}"));
            }
        }
        if let Some(equals) = item.get("equals")
            && found != equals
        {
            failures.push(format!("{label}: {place} is {found}, not {equals}"));
        }
    }
    assert!(failures.is_empty(), "{name}:\n{}", failures.join("\n"));
}

#[test]
fn the_captures_agree_with_the_table_of_spike_4() {
    for name in CAPTURES {
        check_expectations(name, &json(&replayed(name)));
    }
    for tree in ["nas-ryzen", "nas-xeon"] {
        let root = Root::live(manifest_dir().join("tests/trees").join(tree));
        check_expectations(tree, &json(&Snapshot::read(&root)));
    }
}

#[test]
fn the_desktop_spd_images_decode_to_what_the_modules_declare() {
    let snapshot = replayed("desktop-5950x");
    let Reading::Value(slots) = &snapshot.memory.slots else {
        panic!("no slots");
    };
    let Reading::Value(images) = &snapshot.memory.images else {
        panic!("no images");
    };
    assert_eq!(images.len(), 4);
    for image in images {
        let Reading::Value(index) = image.slot else {
            panic!("{}: not assigned", image.device);
        };
        let module = slots[usize::try_from(index).unwrap()]
            .module
            .as_ref()
            .unwrap();
        let Reading::Value(spd) = &image.decoded else {
            panic!("{}: not decoded", image.device);
        };
        // The JEDEC base speed, from tCKmin.
        let jedec = spd.jedec.unwrap();
        assert_eq!(
            (jedec.timings.tck_ps, jedec.data_rate_mts),
            (750, 2666),
            "{}",
            image.device
        );
        assert_eq!(jedec.cycles.cl, 19);
        // The XMP profile, as the label gives it: DDR4-4000 18-19-19-39 at 1.35 V.
        let Some(Checked::Valid(xmp)) = &spd.xmp else {
            panic!("{}: no XMP", image.device);
        };
        let [profile] = xmp.profiles.as_slice() else {
            panic!("{}: {} XMP profiles", image.device, xmp.profiles.len());
        };
        let Checked::Valid(profile) = &profile.profile else {
            panic!("bad profile");
        };
        assert_eq!(profile.data_rate_mts, 4000);
        let cycles = profile.cycles;
        assert_eq!(
            [cycles.cl, cycles.trcd, cycles.trp, cycles.tras],
            [18, 19, 19, 39]
        );
        assert_eq!(profile.voltages.vdd_mv, Some(1350));
        // The speeds the firmware reports, rated and configured: what the board was set to.
        assert_eq!(
            (module.speed_mts, module.configured_speed_mts),
            (Some(3600), Some(3600))
        );
        // Type, size, manufacturer and part number against the udev database.
        assert_eq!(spd.memory_type, MemoryType::Ddr4);
        assert_eq!(module.memory_type.as_deref(), Some("DDR4"));
        let size = spd.organisation.unwrap().size_bytes;
        assert_eq!((size, module.size_bytes), (Some(16 << 30), Some(16 << 30)));
        let crucial = Manufacturer {
            bank: 6,
            code: 0x9B,
        };
        assert_eq!(
            (spd.manufacturer, module.manufacturer),
            (Some(crucial), Some(crucial))
        );
        assert_eq!(spd.part_number.as_deref(), Some("BLM16G40C18U4B.M8FB1"));
        assert_eq!(module.part_number.as_deref(), Some("BLM16G40C18U4B.M8FB1"));
    }
    let assigned: Vec<_> = slots.iter().map(|slot| slot.spd.clone()).collect();
    assert_eq!(
        assigned,
        ["0-0050", "0-0052", "0-0051", "0-0053"].map(|device| Reading::Value(format!(
            "/sys/devices/pci0000:00/0000:00:14.0/i2c-0/{device}"
        ))),
        "each image goes to its slot by serial, 0-0051 to the third"
    );
}

#[test]
fn an_image_goes_to_a_slot_only_when_a_serial_points_there() {
    // The NASes: two of four modules, then one of four, have an image, each matched by its serial.
    for (name, slots) in [("nas-5655g", &[1, 3][..]), ("nas-e2124g", &[0][..])] {
        let snapshot = replayed(name);
        let Reading::Value(images) = &snapshot.memory.images else {
            panic!("{name}: no images");
        };
        let assigned: Vec<_> = images.iter().map(|image| image.slot).collect();
        let expected: Vec<_> = slots.iter().copied().map(Reading::Value).collect();
        assert_eq!(assigned, expected, "{name}");
    }
    // The Dell: two identical modules whose firmware serials are zeros. The one image decodes,
    // and goes to neither slot, though its part number fits both.
    let snapshot = replayed("laptop-6600u");
    let Reading::Value(images) = &snapshot.memory.images else {
        panic!("no images");
    };
    let [image] = images.as_slice() else {
        panic!("{} images", images.len());
    };
    assert!(
        matches!(image.slot, Reading::NoValue(_)),
        "{:?}",
        image.slot
    );
    let Reading::Value(spd) = &image.decoded else {
        panic!("not decoded");
    };
    assert_eq!(spd.part_number.as_deref(), Some("F4-2400C16-16GRS"));
    let Reading::Value(slots) = &snapshot.memory.slots else {
        panic!("no slots");
    };
    assert!(
        slots
            .iter()
            .all(|slot| matches!(slot.spd, Reading::NoValue(_)))
    );
}

#[test]
fn each_capture_compared_with_itself_is_equal_and_a_changed_limit_is_not() {
    for name in CAPTURES {
        let host = json(&replayed(name));
        let mut sandbox = host.clone();
        sandbox["system"]["os"]["value"]["path"] = Value::from("/run/host/os-release");
        let comparison = machine::compare::triple(&host, &sandbox, &host);
        assert_eq!(
            comparison.outcome,
            machine::compare::Outcome::Equal,
            "{name}: {comparison:?}"
        );
        sandbox["topology"]["cpus"][0]["id"] = Value::from(999);
        assert_eq!(
            machine::compare::triple(&host, &sandbox, &host).outcome,
            machine::compare::Outcome::Difference,
            "{name}"
        );
    }
}
