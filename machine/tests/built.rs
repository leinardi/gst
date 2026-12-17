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

//! The demo machines D and E (`machine::test_util::demo`), published under
//! `tests/testdata/built/` as recordings by the capture tool, validated as a capture is: a rebuild
//! must give the committed copy byte for byte (`CAUTES_BLESS=1` rewrites it), and each replays to what
//! the interface brief says of it.

// The whole crate is test code: its helpers may unwrap, as the tests do.
#![cfg(test)]

#[path = "../examples/capture/publish.rs"]
mod publish;
#[path = "../examples/capture/write.rs"]
mod write;

use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
};

use machine::{
    Snapshot,
    features::Diagnostic,
    recording::Recording,
    sensors::ChannelKind,
    test_util::{Tree, demo},
};

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;

/// A builder of a demo machine.
type Build = fn() -> Tree;

/// The built machines, by directory, with their builders.
const BUILT: [(&str, Build); 2] = [
    ("workstation", demo::workstation),
    ("virtual-machine", demo::virtual_machine),
];

fn built(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/testdata/built")
        .join(name)
}

/// Every file below `dir`, by its path relative to it.
fn contents(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn walk(dir: &Path, relative: &Path, found: &mut BTreeMap<PathBuf, Vec<u8>>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries {
            let entry = entry.unwrap();
            let path = relative.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                walk(&entry.path(), &path, found);
            } else {
                found.insert(path, fs::read(entry.path()).unwrap());
            }
        }
    }
    let mut found = BTreeMap::new();
    walk(dir, Path::new(""), &mut found);
    found
}

fn replayed(name: &str) -> Snapshot {
    Snapshot::read(&Recording::load(&built(name)).unwrap().into_root())
}

#[test]
fn each_built_machine_is_what_its_builder_publishes() {
    let bless = env::var_os("CAUTES_BLESS").is_some();
    for (name, build) in BUILT {
        let tree = build();
        let scratch = tempfile::tempdir().unwrap();
        let out = scratch.path().join(name);
        publish::capture(tree.path(), &out, Snapshot::read)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        let rebuilt = contents(&out);
        let committed = built(name);
        if bless {
            if committed.exists() {
                fs::remove_dir_all(&committed).unwrap();
            }
            for (path, bytes) in &rebuilt {
                let file = committed.join(path);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, bytes).unwrap();
            }
        }
        let held = contents(&committed);
        let paths =
            |files: &BTreeMap<PathBuf, Vec<u8>>| files.keys().cloned().collect::<BTreeSet<_>>();
        assert_eq!(
            paths(&held),
            paths(&rebuilt),
            "{name}: the files differ; rebuild with CAUTES_BLESS=1"
        );
        for (path, bytes) in &rebuilt {
            assert!(
                held.get(path) == Some(bytes),
                "{name}: {} differs; rebuild with CAUTES_BLESS=1",
                path.display()
            );
        }
    }
}

#[test]
fn the_workstation_is_the_layout_case() {
    let snapshot = replayed("workstation");
    let cpus = &snapshot.topology.cpus;
    assert_eq!(cpus.len(), 128);
    let packages: BTreeSet<u32> = cpus
        .iter()
        .filter_map(|cpu| cpu.package.value().copied())
        .collect();
    assert_eq!(packages.len(), 2);
    assert!(
        cpus.iter().all(|cpu| cpu.highest_perf.value().is_none()),
        "no core ranking"
    );
    let slots = snapshot.memory.slots.value().unwrap();
    let filled: Vec<(&str, bool)> = slots
        .iter()
        .map(|slot| (slot.locator.as_deref().unwrap(), slot.module.is_some()))
        .collect();
    let expected: Vec<(String, bool)> = (1..=2)
        .flat_map(|package| {
            ['A', 'B', 'C', 'D', 'E', 'F', 'G', 'H']
                .into_iter()
                .map(move |channel| {
                    (
                        format!("P{package}-DIMM{channel}1"),
                        matches!(channel, 'A' | 'C' | 'E' | 'G'),
                    )
                })
        })
        .collect();
    assert_eq!(
        filled,
        expected
            .iter()
            .map(|(name, full)| (name.as_str(), *full))
            .collect::<Vec<_>>()
    );
    let memory = snapshot.memory.info.value().unwrap();
    assert_eq!(memory.total_bytes, 256 * GIB, "256 GiB");
    assert_eq!(memory.available_bytes, Some(241 * GIB), "241 GiB free");
    // Four core complexes per package, each of 8 cores with 32 MiB of level 3 cache.
    let level3: BTreeSet<String> = snapshot
        .topology
        .caches
        .value()
        .unwrap()
        .iter()
        .filter(|cache| cache.level == 3)
        .inspect(|cache| assert_eq!(cache.size_bytes, Some(32 * MIB)))
        .map(|cache| cache.cpus.to_string())
        .collect();
    let complexes: BTreeSet<String> = (0..8)
        .map(|complex| {
            let first = complex * 8;
            format!("{first}-{},{}-{}", first + 7, first + 64, first + 71)
        })
        .collect();
    assert_eq!(level3, complexes);
}

#[test]
fn the_workstation_s_processor_sensors_and_counters() {
    let snapshot = replayed("workstation");
    let json = serde_json::to_value(&snapshot).unwrap();
    let cpu = &json["features"]["cpu"]["value"]["x86_64"];
    assert_eq!(cpu["microcode"], "0xa0011d5");
    assert_eq!(cpu["flags"].as_array().unwrap().len(), 106);
    let controllers = json["counters"]["edac"]["value"].as_array().unwrap();
    assert_eq!(controllers.len(), 2);
    for controller in controllers {
        assert_eq!(controller["driver"]["value"], "amd64_edac");
        assert_eq!(controller["corrected"]["value"], 0);
    }
    let channels: Vec<_> = snapshot
        .sensors
        .devices
        .value()
        .unwrap()
        .iter()
        .flat_map(|device| device.channels.value().unwrap().iter())
        .collect();
    let power: Vec<_> = channels
        .iter()
        .filter(|channel| channel.kind == ChannelKind::Power)
        .collect();
    assert_eq!(power.len(), 1);
    assert_eq!(
        power[0].label.value().map(String::as_str),
        Some("Processors")
    );
    let temperatures: Vec<_> = channels
        .iter()
        .filter(|channel| channel.kind == ChannelKind::Temperature)
        .collect();
    let labels: Vec<&str> = temperatures
        .iter()
        .filter_map(|channel| channel.label.value().map(String::as_str))
        .collect();
    assert_eq!(
        labels,
        ["Tctl", "Tctl", "SYSTIN", "CPUTIN"],
        "one per package, none per core, and the board's"
    );
    let fans = channels
        .iter()
        .filter(|channel| channel.kind == ChannelKind::Fan)
        .count();
    assert_eq!(fans, 3);
    assert!(
        temperatures.iter().all(|channel| channel.limits.is_empty()),
        "no reported limit"
    );
}

#[test]
fn the_virtual_machine_knows_almost_nothing() {
    let snapshot = replayed("virtual-machine");
    assert_eq!(snapshot.topology.cpus.len(), 2);
    let memory = snapshot.memory.info.value().unwrap();
    assert_eq!(memory.total_bytes, 4 * GIB, "4.0 GiB");
    assert_eq!(
        memory.available_bytes,
        Some(3_040_870 * 1024),
        "2.9 GiB free"
    );
    let json = serde_json::to_value(&snapshot).unwrap();
    let flags = json["features"]["cpu"]["value"]["x86_64"]["flags"]
        .as_array()
        .unwrap();
    assert_eq!(flags.len(), 41);
    assert_eq!(snapshot.sensors.devices.value().unwrap().as_slice(), []);
    assert_eq!(snapshot.memory.slots.value().unwrap().as_slice(), []);
    assert!(
        snapshot
            .clocks
            .cpus
            .value()
            .unwrap()
            .iter()
            .all(|cpu| cpu.current.value().is_none()),
        "no clock"
    );
    let Diagnostic::MissingFlags { missing } = &snapshot.features.diagnostic else {
        panic!("{:?}", snapshot.features.diagnostic);
    };
    assert!(missing.iter().any(|flag| flag == "avx2"), "{missing:?}");
}
