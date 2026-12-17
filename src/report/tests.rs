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

//! The support report: its layout, its scan, and what never reaches it: a title or a snapshot's
//! unknown field of a legacy record, an engine's output, a sensor's device path, a sequence's file
//! name; the recording of a report replays to its snapshot on every demo machine.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use engine::record;
use jiff::{Timestamp, tz::TimeZone};
use machine::{
    Root, Snapshot,
    recording::{self, Recording},
    redact::PrivateValues,
    sensors::SensorId,
};
use serde_json::Value;
use tracing_subscriber::layer::SubscriberExt as _;

use super::*;
use crate::{
    demo::{Machine, seed},
    log::{DiagnosticLayer, Ring},
};

/// The demo's wall time: Tuesday 1 December 2026, 10:15 in Berlin.
const NOW_MS: i64 = 1_796_116_500_000;
/// A serial number no machine and no `private.json` knows.
const UNKNOWN_SERIAL: &str = "SN9F3K2L7Q";
/// A host name no machine and no `private.json` knows.
const UNKNOWN_HOST: &str = "workbench-42";

fn now() -> Zoned {
    Timestamp::from_millisecond(NOW_MS)
        .expect("the demo's time")
        .to_zoned_datetime(TimeZone::get("Europe/Berlin").expect("the zone"))
}

fn recording_dir(machine: Machine) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("machine/tests/testdata")
        .join(machine.recording())
}

fn root(machine: Machine) -> Root {
    Recording::load(&recording_dir(machine))
        .expect("the recording loads")
        .into_root()
}

fn request(machine: Machine, runs: Option<&Path>, ring: Arc<Ring>) -> Request {
    Request {
        root: root(machine),
        libexec: PathBuf::from("/nonexistent/libexec"),
        runs: runs.map(Path::to_path_buf),
        host_name: None,
        home: Some(PathBuf::from("/home/tester")),
        now: now(),
        ring,
    }
}

/// The report's files by their path below its directory.
fn files(report: &Report) -> BTreeMap<String, Vec<u8>> {
    let top = format!("{}/", report.name.trim_end_matches(".tar.gz"));
    archive::unpack(&report.bytes)
        .expect("the archive unpacks")
        .into_iter()
        .map(|(path, contents)| {
            let inner = path
                .strip_prefix(&top)
                .unwrap_or_else(|| panic!("{path} is outside {top}"))
                .to_owned();
            (inner, contents)
        })
        .collect()
}

fn text(files: &BTreeMap<String, Vec<u8>>, path: &str) -> String {
    String::from_utf8(files[path].clone()).expect("text")
}

/// Asserts that no file of `files` holds any of `needles`.
fn holds_none(files: &BTreeMap<String, Vec<u8>>, needles: &[&str]) {
    for (path, contents) in files {
        let contents = String::from_utf8_lossy(contents);
        for needle in needles {
            assert!(!contents.contains(needle), "{path} holds {needle:?}");
        }
    }
}

/// The seeded history of `machine`, written below a temporary directory.
fn seeded(machine: Machine) -> tempfile::TempDir {
    let runs = tempfile::TempDir::new().expect("a temporary directory");
    let snapshot = machine.snapshot();
    let started = u64::try_from(NOW_MS).expect("positive");
    let history = seed::history(machine, started);
    let pins = engine::session::SensorChoice {
        pinned: crate::demo::pins::pins_of(machine, &snapshot),
        derived: None,
    };
    seed::write_runs(
        runs.path(),
        machine,
        &snapshot,
        &history,
        &pins,
        &crate::demo::private::private(machine, &snapshot),
    )
    .expect("the history is written");
    runs
}

fn json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).expect("reads")).expect("parses")
}

fn write_json(path: &Path, value: &Value) {
    fs::write(path, serde_json::to_vec(value).expect("serialises")).expect("writes");
}

fn run_json(files: &BTreeMap<String, Vec<u8>>, run: usize) -> Value {
    serde_json::from_slice(&files[&format!("runs/run-{run}/run.json")]).expect("an extract")
}

#[test]
fn the_archive_s_layout() {
    let runs = seeded(Machine::Desktop);
    let report = build(&request(
        Machine::Desktop,
        Some(runs.path()),
        Arc::new(Ring::new()),
    ))
    .expect("the report is made");
    assert_eq!(report.name, "cautes-report-2026-12-01.tar.gz");
    assert!(report.bytes.len() <= MAX_SIZE);
    let stored = archive::unpack(&report.bytes).expect("unpacks");
    assert_eq!(
        stored[0].0, "cautes-report-2026-12-01/README.txt",
        "README first"
    );
    let files = files(&report);
    for path in [
        "README.txt",
        "hardware.txt",
        "hardware.json",
        "log.txt",
        "recording/recording.json",
    ] {
        assert!(files.contains_key(path), "{path}");
    }
    assert!(
        files
            .keys()
            .any(|path| path.starts_with("recording/tree/sys/"))
    );
    let listed = record::list(runs.path()).len();
    let included = files
        .keys()
        .filter(|path| path.starts_with("runs/") && path.ends_with("/run.json"))
        .count();
    assert_eq!(included, listed.min(RUNS));
    for run in 1..=included {
        assert!(files.contains_key(&format!("runs/run-{run}/samples.csv")));
        assert_eq!(run_json(&files, run)["format"], 1);
    }
    assert!(!files.keys().any(|path| path.ends_with(record::PRIVATE)));
    let readme = text(&files, "README.txt");
    assert!(readme.starts_with("Cautes support report\n\nCautes "));
    assert!(readme.contains("Removed:"));
    assert!(readme.contains("The rules:"));
    let hardware: Value = serde_json::from_slice(&files["hardware.json"]).expect("JSON");
    assert_eq!(hardware["format"], 1);
    // The serial numbers of A's private.json never appear, nor its host name.
    let private = crate::demo::private::private(Machine::Desktop, &Machine::Desktop.snapshot());
    let mut needles: Vec<String> = private
        .modules
        .iter()
        .filter_map(|module| module.serial.clone())
        .collect();
    needles.extend(private.host_name.clone());
    // Nor the machine's ID, which only a retest reads.
    needles.extend(private.machine.clone());
    assert!(private.machine.is_some());
    assert_ne!(needles, [] as [String; 0]);
    holds_none(
        &files,
        &needles.iter().map(String::as_str).collect::<Vec<_>>(),
    );
}

#[test]
fn the_scan_refuses_a_planted_serial_number() {
    let mut private = PrivateValues::default();
    private.add_serial("1A2B3C4D");
    private.add_text("threadripper");
    let clean = vec![(
        "log.txt".to_owned(),
        b"0.000 started version=1.0.0\n".to_vec(),
    )];
    assert!(scan(&clean, &private).is_ok());
    for planted in [
        &b"{\"title\": \"module 1a2b3c4d\"}"[..],
        b"host threadripper here",
    ] {
        let files = vec![
            clean[0].clone(),
            ("runs/run-1/run.json".to_owned(), planted.to_vec()),
        ];
        assert!(
            matches!(scan(&files, &private), Err(ReportError::PrivateValue(file)) if file == "runs/run-1/run.json")
        );
    }
    let image = vec![(
        "recording/tree/sys/bus/i2c/devices/0-0050/eeprom".to_owned(),
        vec![0x1A, 0x2B, 0x3C, 0x4D],
    )];
    assert!(scan(&image, &private).is_err(), "an SPD image's bytes");
}

/// The newest run's record of `runs`.
fn newest(runs: &Path) -> PathBuf {
    record::list(runs)
        .into_iter()
        .next()
        .expect("a run")
        .directory
}

#[test]
fn a_legacy_record_s_title_and_unknown_field_do_not_reach_the_report() {
    let runs = seeded(Machine::Desktop);
    let directory = newest(runs.path());
    let path = directory.join(record::RUN);
    let mut info = json(&path);
    let object = info.as_object_mut().expect("an object");
    object.remove("origin");
    object.insert(
        "title".to_owned(),
        Value::String(format!("Retired module {UNKNOWN_SERIAL}")),
    );
    info["snapshot"]
        .as_object_mut()
        .expect("a snapshot")
        .insert(
            "mystery_field".to_owned(),
            Value::String("MYSTERY-7Q2X".to_owned()),
        );
    write_json(&path, &info);
    let report = build(&request(
        Machine::Desktop,
        Some(runs.path()),
        Arc::new(Ring::new()),
    ))
    .expect("the report is made");
    let files = files(&report);
    holds_none(&files, &[UNKNOWN_SERIAL, "mystery_field", "MYSTERY-7Q2X"]);
    let run = run_json(&files, 1);
    assert_eq!(
        run["title"],
        serde_json::json!({"placeholder": "Sequence 1"})
    );
    assert!(run["snapshot"].is_object(), "the snapshot itself stays");
}

#[test]
fn an_engine_s_output_and_a_sensor_s_device_path_do_not_reach_the_report() {
    let runs = seeded(Machine::Desktop);
    // The failed run of A, whose CPU 5 crashed.
    let directory = record::list(runs.path())
        .into_iter()
        .find(|entry| entry.summary.counts.processor > 0)
        .expect("a failed run")
        .directory;
    let journal = fs::read_to_string(directory.join(record::JOURNAL)).expect("the journal");
    let mut crashed = false;
    let lines: Vec<String> = journal
        .lines()
        .map(|line| {
            let mut value: Value = serde_json::from_str(line).expect("a line");
            if let Some(error) = value.pointer_mut("/kind/error") {
                // The engine crashed on SIGSEGV, and its last words name the machine.
                error["kind"] = Value::String("crash".to_owned());
                error["detail"] = serde_json::json!({"signal": 11});
                error["output"] = Value::String(format!("Segmentation fault on {UNKNOWN_HOST}\n"));
                crashed = true;
            }
            serde_json::to_string(&value).expect("serialises")
        })
        .collect();
    assert!(crashed, "the record has a crash");
    fs::write(directory.join(record::JOURNAL), lines.join("\n") + "\n").expect("writes");
    let device = format!("pci0000:00/0000:00:18.3/{UNKNOWN_SERIAL}");
    let pinned = SensorId {
        driver: "k10temp".to_owned(),
        device: device.clone(),
        channel: "temp3".to_owned(),
    };
    let path = directory.join(record::RUN);
    let mut info = json(&path);
    let id = serde_json::to_value(&pinned).expect("an identity");
    info["sensors"]["pinned"] = Value::Array(vec![id.clone()]);
    info["safety"]["temperatures"] = Value::Array(vec![id.clone()]);
    write_json(&path, &info);
    let ring = Arc::new(Ring::new());
    tracing::subscriber::with_default(
        tracing_subscriber::registry().with(DiagnosticLayer::with_ring(Arc::clone(&ring))),
        || crate::log::diagnostic!("sensor_test", id = pinned.clone()),
    );
    let report = build(&request(Machine::Desktop, Some(runs.path()), ring)).expect("made");
    let files = files(&report);
    holds_none(&files, &[UNKNOWN_HOST, UNKNOWN_SERIAL, &device]);
    let run = (1..=RUNS)
        .map(|run| run_json(&files, run))
        .find(|run| {
            run["errors"]
                .as_array()
                .is_some_and(|errors| errors.iter().any(|error| error["kind"] == "crash"))
        })
        .expect("the failed run is in");
    let crash = run["errors"]
        .as_array()
        .and_then(|errors| errors.iter().find(|error| error["kind"] == "crash"))
        .expect("the crash");
    assert_eq!(crash["cpus"], serde_json::json!([5]));
    assert_eq!(crash["signal"], 11);
    assert!(crash.get("output").is_none());
    let remapped = &run["pinned"][0];
    assert_eq!(remapped["driver"], "k10temp");
    assert!(
        remapped["device"]
            .as_str()
            .is_some_and(|device| device.starts_with("device-"))
    );
    assert_eq!(
        &run["safety"]["temperatures"][0], remapped,
        "the same identity"
    );
    let shown = format!(
        "k10temp/{}/{}",
        remapped["device"].as_str().expect("text"),
        remapped["channel"].as_str().expect("text")
    );
    assert!(text(&files, "log.txt").contains(&format!("sensor_test id={shown}")));
}

#[test]
fn a_malformed_sequence_read_while_the_ring_records_leaves_nothing_of_it() {
    let sequences = tempfile::TempDir::new().expect("a directory");
    fs::write(
        sequences
            .path()
            .join(format!("{UNKNOWN_SERIAL} on {UNKNOWN_HOST}.toml")),
        format!("name = \"{UNKNOWN_SERIAL} on {UNKNOWN_HOST}\"\n[[[ broken"),
    )
    .expect("writes");
    let ring = Arc::new(Ring::new());
    tracing::subscriber::with_default(
        tracing_subscriber::registry().with(DiagnosticLayer::with_ring(Arc::clone(&ring))),
        || {
            let loaded = crate::sequences::load_all(sequences.path());
            crate::log::diagnostic!("sequences_read", count = loaded.len());
        },
    );
    let report = build(&request(Machine::Desktop, None, ring)).expect("made");
    let files = files(&report);
    assert!(text(&files, "log.txt").contains("sequences_read count="));
    holds_none(&files, &[UNKNOWN_SERIAL, UNKNOWN_HOST]);
}

#[test]
fn the_recording_of_a_report_replays_to_its_snapshot_on_every_demo_machine() {
    for machine in Machine::ALL {
        let report = build(&request(machine, None, Arc::new(Ring::new()))).expect("made");
        let files = files(&report);
        let written = Recording::read_from(
            Path::new(RECORDING),
            &files[&format!("{RECORDING}/{}", recording::MANIFEST)],
            |file| {
                files
                    .get(file.to_string_lossy().as_ref())
                    .cloned()
                    .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
            },
        )
        .expect("the recording reads back");
        let replayed = Snapshot::read(&written.into_root());
        assert_eq!(replayed, machine.snapshot(), "{machine:?}");
        let mut remapped = replayed;
        Remap::default().snapshot(&mut remapped);
        let hardware: Value = serde_json::from_slice(&files["hardware.json"]).expect("JSON");
        assert_eq!(
            hardware["snapshot"],
            serde_json::to_value(&remapped).expect("serialises"),
            "{machine:?}"
        );
    }
}

/// A report saved by `cautes report` in the Devel Flatpak on the development machine (its
/// recording and `hardware.json`, as unpacked): the recording replays to the snapshot the report
/// was made with, which its `hardware.json` holds with the sensors replaced.
#[test]
fn the_recording_of_a_report_of_a_real_machine_replays_to_its_snapshot() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/report/testdata/desktop-flatpak");
    let mut replayed = Snapshot::read(
        &Recording::load(&fixture.join(RECORDING))
            .expect("the recording loads")
            .into_root(),
    );
    Remap::default().snapshot(&mut replayed);
    let hardware = json(&fixture.join("hardware.json"));
    assert_eq!(
        hardware["snapshot"],
        serde_json::to_value(&replayed).expect("serialises")
    );
}

#[test]
fn the_log_holds_the_lines_of_the_ring_with_the_home_directory_as_a_tilde() {
    let ring = Arc::new(Ring::new());
    tracing::subscriber::with_default(
        tracing_subscriber::registry().with(DiagnosticLayer::with_ring(Arc::clone(&ring))),
        || {
            crate::log::diagnostic!("printer_dropped_lines", count = 3_u64);
            crate::log::diagnostic!("started", version = crate::log::Version::APP);
        },
    );
    let report = build(&request(Machine::Virtual, None, Arc::clone(&ring))).expect("made");
    let files = files(&report);
    assert_eq!(text(&files, "log.txt"), ring.text());
    assert!(text(&files, "log.txt").contains("printer_dropped_lines count=3\n"));

    // No diagnostic carries a path today; one that did would show the home directory as `~`.
    ring.push_line("opened", &[("file", "/home/tester/.config/cautes/x.toml")]);
    let report = build(&request(Machine::Virtual, None, Arc::clone(&ring))).expect("made");
    let log = text(&self::files(&report), "log.txt");
    assert!(
        log.contains("opened file=~/.config/cautes/x.toml\n"),
        "{log}"
    );
    assert!(!log.contains("/home/tester"), "{log}");
}

/// A machine left at its distribution's host name, `fedora`: the os-release and the snapshot name
/// the distribution, and the report is made all the same.
#[test]
fn a_machine_named_after_its_distribution_has_a_report() {
    let tree = machine::test_util::Tree::new();
    tree.file("/proc/sys/kernel/hostname", "fedora\n")
        .file("/proc/sys/kernel/osrelease", "7.0.0-test\n")
        .file(
            "/etc/os-release",
            "NAME=\"Fedora Linux\"\nID=fedora\nVERSION_ID=43\nPRETTY_NAME=\"Fedora Linux 43\"\n",
        );
    let request = Request {
        root: Root::live(tree.path()),
        host_name: Some("fedora".to_owned()),
        ..request(Machine::Virtual, None, Arc::new(Ring::new()))
    };
    let report = build(&request).expect("the report is made");
    let files = files(&report);
    assert!(text(&files, "hardware.json").contains("fedora"));
    assert!(
        text(&files, "README.txt").contains("the UUID, the host name): 0\n"),
        "{}",
        text(&files, "README.txt")
    );
}

#[test]
fn a_default_host_name_is_no_private_value() {
    let fedora = "NAME=\"Fedora Linux\"\nID=fedora\n";
    assert!(!identifies("fedora", Some(fedora)));
    assert!(!identifies("localhost", None));
    assert!(!identifies("localhost.localdomain", None));
    assert!(identifies("threadripper", Some(fedora)));
    assert_eq!(file_name(&now()), "cautes-report-2026-12-01.tar.gz");
}
