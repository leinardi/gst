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

//! A snapshot reads back from its JSON (the run record keeps it so): the machines A to E and every
//! capture go from JSON to a snapshot and back to the same JSON, with no private value in it.

// The whole crate is test code: its helpers may unwrap, as the tests do.
#![cfg(test)]

use std::path::Path;

use machine::{Snapshot, recording::Recording};

/// The recordings of the machines A to E (ui.md, "The machines A to E"), then the other captures.
const RECORDINGS: [&str; 8] = [
    "captures/desktop-5950x",
    "captures/laptop-13700h",
    "captures/laptop-6600u",
    "built/workstation",
    "built/virtual-machine",
    "captures/ci-aarch64",
    "captures/nas-5655g",
    "captures/nas-e2124g",
];

fn snapshot(name: &str) -> Snapshot {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/testdata")
        .join(name);
    Snapshot::read(&Recording::load(&dir).unwrap().into_root())
}

#[test]
fn each_snapshot_reads_back_to_the_same_json() {
    for name in RECORDINGS {
        let json = serde_json::to_value(snapshot(name)).unwrap();
        let back: Snapshot =
            serde_json::from_value(json.clone()).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(serde_json::to_value(&back).unwrap(), json, "{name}");
    }
}

#[test]
fn a_private_value_comes_back_absent() {
    let read = snapshot("captures/desktop-5950x");
    let back: Snapshot = serde_json::from_value(serde_json::to_value(&read).unwrap()).unwrap();
    let slots = back.memory.slots.value().unwrap();
    assert!(slots.iter().any(|slot| slot.module.is_some()));
    for module in slots.iter().filter_map(|slot| slot.module.as_ref()) {
        assert_eq!(module.serial.expose(), &None);
    }
    for image in back.memory.images.value().unwrap() {
        assert_eq!(image.bytes.expose().as_slice(), [] as [u8; 0]);
    }
}

#[test]
fn an_unknown_os_release_file_does_not_read_back() {
    let mut json = serde_json::to_value(snapshot("captures/desktop-5950x")).unwrap();
    let path = json.pointer_mut("/system/os/value/path").unwrap();
    *path = "/home/someone/os-release".into();
    assert!(serde_json::from_value::<Snapshot>(json).is_err());
}
