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

//! The sensors a run keeps (M6a): the pins and the power source decided at the start and kept in
//! its record, the pinned values of its checkpoints, the derived power's column, and the power
//! source of records written before runs kept theirs.

// The whole crate is test code: its helpers may unwrap, as the tests do.
#![cfg(test)]

use std::{collections::BTreeMap, fs, path::Path, time::Duration};

use engine::{
    record::{self, FORMAT, Origin, PowerSource, Recorder, RunInfo, RunSensors, Why},
    safety::Safety,
    sequence::OnFailure,
    state::{Layout, Setup, StepSetup},
    supervisor::{EventKind, FirstError, RunEvent},
    test::Kind,
};
use machine::{
    Reading, Reason, Root, Snapshot,
    derived::{self, Pair},
    sampler::Sample,
    sensors::SensorId,
    test_util::Tree,
};

fn records() -> &'static Path {
    Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/testdata/records"
    ))
}

fn none<T>() -> Reading<T> {
    Reading::NoValue(Reason::NotSampled)
}

const BOARD: &str = "/sys/devices/platform/nct6775.656/hwmon/hwmon2";

fn board_id(channel: &str) -> SensorId {
    SensorId {
        driver: "nct6798".to_owned(),
        device: "/sys/devices/platform/nct6775.656".to_owned(),
        channel: channel.to_owned(),
    }
}

/// A board with a processor temperature, "Water In", a current, a core voltage and a fan.
fn board(tree: &Tree, current_ma: i64) {
    for (name, value) in [
        ("name", "nct6798".to_owned()),
        ("temp1_input", "70000".to_owned()),
        ("temp1_label", "Tctl".to_owned()),
        ("temp7_input", "31500".to_owned()),
        ("temp7_label", "Water In".to_owned()),
        ("curr1_input", current_ma.to_string()),
        ("in0_input", "1200".to_owned()),
        ("in0_label", "CPU Core Voltage".to_owned()),
        ("fan1_input", "1200".to_owned()),
    ] {
        tree.file(&format!("{BOARD}/{name}"), format!("{value}\n"));
    }
    tree.link(&format!("{BOARD}/device"), "../..").link(
        "/sys/class/hwmon/hwmon2",
        "../../devices/platform/nct6775.656/hwmon/hwmon2",
    );
}

fn read(tree: &Tree) -> Snapshot {
    Snapshot::read(&Root::live(tree.path()))
}

fn pair() -> Pair {
    Pair {
        current: board_id("curr1"),
        voltage: board_id("in0"),
    }
}

fn info(snapshot: &Snapshot, sensors: Option<RunSensors>) -> RunInfo {
    RunInfo {
        definition: None,
        format: FORMAT,
        title: "All Cores".to_owned(),
        setup: Setup {
            steps: vec![StepSetup {
                kind: Kind::AllCores,
                layout: Some(Layout::Selected {
                    cpus: [0].into_iter().collect(),
                }),
            }],
            on_failure: OnFailure::GoOn,
            cpus: vec![0],
            cores: BTreeMap::new(),
        },
        safety: Safety {
            limit: None,
            stop_on_battery: false,
            temperatures: vec![board_id("temp1")],
        },
        first_error: FirstError::GoOn,
        started_unix_ms: 1_764_000_000_000,
        versions: BTreeMap::new(),
        snapshot: serde_json::to_value(snapshot).unwrap(),
        origin: Some(Origin::Test(Kind::AllCores)),
        sensors,
    }
}

fn sample(snapshot: &Snapshot) -> Sample {
    Sample {
        tick: 0,
        at: Duration::ZERO,
        clocks: none(),
        load: none(),
        sensors: Reading::Value(snapshot.sensors.clone()),
        counters: none(),
        pressure: none(),
        power: none(),
    }
}

/// Records a run of eleven seconds of `samples` (one checkpoint at 10 s), then leaves it as an
/// interrupted run does; the record's directory.
fn interrupted_run(runs: &Path, info: &RunInfo, samples: &[Sample]) -> std::path::PathBuf {
    let mut recorder =
        Recorder::create(runs, info, &engine::record::RunPrivate::default()).unwrap();
    let event = |second: u64, kind| RunEvent {
        generation: 1,
        at: Duration::from_secs(second),
        kind,
    };
    recorder.record(&event(0, EventKind::Started));
    for second in 1..=11 {
        let sample = &samples[usize::try_from(second).unwrap() % samples.len()];
        recorder.record(&event(second, EventKind::Sample(Box::new(sample.clone()))));
    }
    let directory = recorder.directory().to_path_buf();
    recorder.abandon().wait();
    directory
}

#[test]
fn records_written_before_the_sensors_were_kept_load_unchanged() {
    for name in [
        "m4b-desktop",
        "m4b-laptop",
        "m4b-workstation",
        "m4b-virtual-machine",
        "m4b-graphics-power",
    ] {
        let directory = records().join(name);
        let loaded = record::load(&directory).unwrap();
        assert_eq!(loaded.info.sensors, None, "{name}");
        let original: serde_json::Value =
            serde_json::from_slice(&fs::read(directory.join(record::RUN)).unwrap()).unwrap();
        assert_eq!(
            serde_json::to_value(&loaded.info).unwrap(),
            original,
            "{name}: run.json reads and writes back unchanged"
        );
        let last = loaded.last.unwrap();
        assert!(last.pinned.is_empty(), "{name}");
        assert_eq!(last.at, Duration::from_secs(10), "{name}");
        assert!(loaded.info.sensors().pinned.is_empty(), "{name}: no pins");
    }
}

#[test]
fn older_records_take_their_power_source_from_their_snapshot_alone() {
    let power = |name: &str| {
        record::load(&records().join(name))
            .unwrap()
            .info
            .sensors()
            .power
    };
    assert_eq!(
        power("m4b-laptop"),
        PowerSource::NotMeasured(Why::Unknown),
        "the battery's current and voltage never make it derivable"
    );
    let PowerSource::Measured(id) = power("m4b-workstation") else {
        panic!("D measures its power");
    };
    assert_eq!(id.driver, "acpi_power_meter");
    assert_eq!(
        power("m4b-virtual-machine"),
        PowerSource::NotMeasured(Why::Unknown)
    );
    assert_eq!(
        power("m4b-graphics-power"),
        PowerSource::NotMeasured(Why::Unknown),
        "a graphics card's power is never the processor's"
    );
    assert_eq!(power("m4b-desktop"), PowerSource::NotMeasured(Why::Unknown));
}

#[test]
fn an_ambiguous_power_channel_of_an_older_record_is_not_measured() {
    let channel = serde_json::json!({
        "id": {"driver": "dual", "device": "/sys/devices/platform/dual.0", "channel": "power1"},
        "kind": "power",
    });
    let device = serde_json::json!({"channels": {"value": [channel]}});
    let snapshot = serde_json::json!({"sensors": {"devices": {"value": [device.clone(), device]}}});
    assert_eq!(
        record::legacy_power(&snapshot),
        PowerSource::NotMeasured(Why::Unknown)
    );
    let one = serde_json::json!({"sensors": {"devices": {"value": [device]}}});
    assert!(matches!(
        record::legacy_power(&one),
        PowerSource::Measured(_)
    ));
}

/// A second hwmon device of the board's driver under the same parent: every identity of the board
/// that it has too becomes ambiguous.
fn board_twice(tree: &Tree) {
    let second = "/sys/devices/platform/nct6775.656/hwmon/hwmon9";
    tree.file(&format!("{second}/name"), "nct6798\n")
        .file(&format!("{second}/temp7_input"), "99000\n")
        .file(&format!("{second}/in0_input"), "5000\n")
        .link(&format!("{second}/device"), "../..")
        .link(
            "/sys/class/hwmon/hwmon9",
            "../../devices/platform/nct6775.656/hwmon/hwmon9",
        );
}

#[test]
fn a_pinned_column_has_no_value_while_its_identity_is_ambiguous() {
    let unique = {
        let tree = Tree::new();
        board(&tree, 9000);
        read(&tree)
    };
    let ambiguous = {
        let tree = Tree::new();
        board(&tree, 9000);
        board_twice(&tree);
        read(&tree)
    };
    let sensors = RunSensors::decide(&unique, &[board_id("temp7"), board_id("in0")], None);
    let runs = tempfile::tempdir().unwrap();
    // The first sample (at second 1) has the board alone; the second device then comes and goes.
    let samples = [sample(&ambiguous), sample(&unique)];
    let directory = interrupted_run(runs.path(), &info(&unique, Some(sensors)), &samples);
    let csv = fs::read_to_string(directory.join(record::SAMPLES)).unwrap();
    let mut lines = csv.lines();
    let header: Vec<&str> = lines.next().unwrap().split(',').collect();
    let water = "nct6798//sys/devices/platform/nct6775.656/temp7";
    assert_eq!(
        header
            .iter()
            .filter(|column| column.starts_with(water))
            .count(),
        1,
        "one column for the pin, never a #2: {header:?}"
    );
    let water = header.iter().position(|column| *column == water).unwrap();
    let voltage = header
        .iter()
        .position(|column| *column == "nct6798//sys/devices/platform/nct6775.656/in0")
        .unwrap();
    let rows: Vec<Vec<&str>> = lines.map(|line| line.split(',').collect()).collect();
    assert_eq!((rows[0][water], rows[0][voltage]), ("31500", "1200"));
    assert_eq!(
        (rows[1][water], rows[1][voltage]),
        ("", ""),
        "ambiguous: no value, never the first by hwmonN"
    );
    assert_eq!(rows[2][water], "31500");
}

#[test]
fn the_run_s_sensors_are_decided_from_the_offer_and_the_settings() {
    let tree = Tree::new();
    board(&tree, 9000);
    let snapshot = read(&tree);
    let derived = derived::sensor_id();
    let pins = [board_id("temp7"), derived.clone(), board_id("temp9")];
    let off = RunSensors::decide(&snapshot, &pins, None);
    assert_eq!(off.power, PowerSource::NotMeasured(Why::Derivable));
    assert_eq!(
        off.pinned,
        [board_id("temp7")],
        "a missing pin and the derived power while off are left out"
    );
    let on = RunSensors::decide(&snapshot, &pins, Some(&pair()));
    assert_eq!(on.power, PowerSource::Derived(pair()));
    assert_eq!(on.pinned, [board_id("temp7"), derived]);

    let empty = read(&Tree::new());
    assert_eq!(
        RunSensors::decide(&empty, &[], Some(&pair())).power,
        PowerSource::NotMeasured(Why::NoInputs),
        "a pair counts only where derived power is offered"
    );
}

#[test]
fn a_record_with_the_new_fields_round_trips() {
    let tree = Tree::new();
    board(&tree, 9000);
    let snapshot = read(&tree);
    let sensors = RunSensors::decide(&snapshot, &[board_id("temp7")], Some(&pair()));
    let info = info(&snapshot, Some(sensors.clone()));
    let text = serde_json::to_string(&info).unwrap();
    let back: RunInfo = serde_json::from_str(&text).unwrap();
    assert_eq!(back, info);
    assert_eq!(back.sensors(), sensors);
}

#[test]
fn an_interrupted_run_s_checkpoint_brings_back_the_pinned_values() {
    let tree = Tree::new();
    board(&tree, 9000);
    let snapshot = read(&tree);
    // The package sensor and the derived power are left out; the first two others are kept.
    let pins = [
        board_id("temp1"),
        derived::sensor_id(),
        board_id("temp7"),
        board_id("fan1"),
        board_id("in0"),
    ];
    let sensors = RunSensors::decide(&snapshot, &pins, Some(&pair()));
    let runs = tempfile::tempdir().unwrap();
    let directory = interrupted_run(
        runs.path(),
        &info(&snapshot, Some(sensors)),
        &[sample(&snapshot)],
    );
    let loaded = record::load(&directory).unwrap();
    assert_eq!(
        loaded.last.unwrap().pinned,
        [(board_id("temp7"), 31_500), (board_id("fan1"), 1_200)]
    );
}

#[test]
fn the_derived_column_follows_the_pair_and_a_pinned_voltage_has_its_own() {
    let runs = tempfile::tempdir().unwrap();
    let snapshots: Vec<Snapshot> = [9000, 10_000]
        .into_iter()
        .map(|current| {
            let tree = Tree::new();
            board(&tree, current);
            read(&tree)
        })
        .collect();
    let sensors = RunSensors::decide(&snapshots[0], &[board_id("in0")], Some(&pair()));
    let samples: Vec<Sample> = snapshots.iter().map(sample).collect();
    let directory = interrupted_run(runs.path(), &info(&snapshots[0], Some(sensors)), &samples);
    let csv = fs::read_to_string(directory.join(record::SAMPLES)).unwrap();
    let mut lines = csv.lines();
    let header: Vec<&str> = lines.next().unwrap().split(',').collect();
    let column = |name: &str| header.iter().position(|column| *column == name).unwrap();
    let derived = column("cautes/derived/power1");
    let voltage = column("nct6798//sys/devices/platform/nct6775.656/in0");
    let rows: Vec<Vec<&str>> = lines.map(|line| line.split(',').collect()).collect();
    // Second 1 is the second sample (10 A), second 2 the first (9 A), and so on.
    assert_eq!(rows[0][derived], "12000000");
    assert_eq!(rows[1][derived], "10800000");
    assert!(rows.iter().all(|row| row[voltage] == "1200"));
}

#[test]
fn a_run_without_derived_power_keeps_its_note_once_its_inputs_are_gone() {
    let tree = Tree::new();
    board(&tree, 9000);
    let snapshot = read(&tree);
    let sensors = RunSensors::decide(&snapshot, &[], None);
    assert_eq!(sensors.power, PowerSource::NotMeasured(Why::Derivable));
    // The board's sensors disappear during the run.
    let gone = sample(&read(&Tree::new()));
    let runs = tempfile::tempdir().unwrap();
    let directory = interrupted_run(runs.path(), &info(&snapshot, Some(sensors)), &[gone]);
    let loaded = record::load(&directory).unwrap();
    assert_eq!(
        loaded.info.sensors().power,
        PowerSource::NotMeasured(Why::Derivable)
    );
}
