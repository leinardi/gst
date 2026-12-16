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

//! The shared text of the demo's runs (ui.md, "Text format"): the played runs of the states that
//! end and the seeded history, read back from their records as the share dialog reads them.

use engine::{record, record::Privacy};
use jiff::tz::TimeZone;

use super::{
    tests::{Played, pins, play_at, safety as preferences},
    *,
};
use crate::{
    demo::seed,
    run::{self, Past},
    run_view_model::share::shared,
    sensor_settings::SensorSettings,
    words::{format::TemperatureUnit, share::text},
};

/// The demo's start, as its other tests have it.
const STARTED: u64 = 1_796_116_500_000;

/// Both switches on.
const BOTH: Privacy = Privacy {
    serial_numbers: true,
    host_name: true,
};

fn berlin() -> TimeZone {
    TimeZone::get("Europe/Berlin").expect("the zone")
}

/// The one record below `runs`, read back.
fn past_of(runs: &std::path::Path) -> Past {
    let entries = record::list(runs);
    assert_eq!(entries.len(), 1, "one record");
    run::replay(&entries[0].directory, &inventory()).expect("the record reads back")
}

/// `state` on `machine`, played to its end and read back.
fn played(state: State, machine: Machine) -> (Played, Past) {
    let scenario = Scenario::of_state(
        state,
        machine,
        Case::Plain,
        &machine.snapshot(),
        preferences(machine),
        pins(machine),
        STARTED,
    )
    .expect("the state has a run");
    let moment = scenario.moment;
    let played = play_at(scenario, machine, moment);
    let past = past_of(played.runs.path());
    (played, past)
}

/// The text of `past` in Celsius, with `privacy`.
fn text_of(past: &Past, privacy: Privacy) -> String {
    text(
        &shared(
            past,
            TemperatureUnit::Celsius,
            &SensorSettings::default(),
            &jiff::Timestamp::from_millisecond(i64::try_from(STARTED).expect("in range"))
                .expect("the demo's start")
                .to_zoned_datetime(berlin()),
        ),
        privacy,
        "1.0.0",
    )
}

/// The seeded history of `machine`, with its interrupted run, read back, newest first.
fn seeded(machine: Machine) -> (tempfile::TempDir, Vec<Past>) {
    let runs = tempfile::TempDir::new().expect("a temporary directory");
    let snapshot = machine.snapshot();
    let mut history = seed::history(machine, STARTED);
    history.insert(0, seed::interrupted(machine, STARTED));
    seed::write_runs(
        runs.path(),
        machine,
        &snapshot,
        &history,
        &pins(machine),
        &crate::demo::private::private(machine, &snapshot),
    )
    .expect("the history is written");
    let pasts = record::list(runs.path())
        .iter()
        .map(|entry| run::replay(&entry.directory, &inventory()).expect("reads back"))
        .collect();
    (runs, pasts)
}

/// The text of A's failed run, with both switches on: the structure of the brief's example.
const FAILED_ON_A: &[&str] = &[
    "Cautes 1.0.0 · All Cores: FAILED",
    "2 errors on 2 cores: core 3 (wrong result), core 5 (worker crashed).",
    "Tue 1 Dec 2026, 09:15, ran 1 h on threadripper",
    "",
    "Test",
    "  All Cores: 1 hour, all sizes, AVX2 (automatic)",
    "",
    "Errors",
    "  CPU 19 (core 3, second thread): wrong result after 21 min 43 s.",
    "  Size 8K, AVX2. 95.0 °C, 4.73 GHz.",
    "  CPU 5 (core 5, first thread): worker crashed after 38 min 16 s (segmentation fault).",
    "  Size 8K, AVX2. 94.5 °C, 4.73 GHz.",
    "",
    "Machine",
    "  AMD Ryzen 9 5950X 16-Core Processor (1 package, 16 cores, 32 threads)",
    "  4 × 16 GiB DDR4-3600 (Crucial Technology BLM16G40C18U4B.M8FB1)",
    "    DIMM_A1 serial E1A4C3F2",
    "    DIMM_A2 serial E1A4C40B",
    "    DIMM_B1 serial E1A4C3E9",
    "    DIMM_B2 serial E1A4C411",
    "  ASUSTeK COMPUTER INC. ROG CROSSHAIR VII HERO, firmware American Megatrends Inc., 5901, 2025-10-03",
    "  Ubuntu 26.04.1 LTS, kernel 7.0.0-44-generic",
    "  Cautes {VERSION} · Mlucas 21.0.2 (development snapshot 9a4faa9, with Cautes’s patches) · OpenDCDiag (snapshot bb5eb89) · Cautes memory engine {VERSION}",
    "",
    "Sensors during the run (min / avg / max)",
    "  Tctl                 70.6 °C / 93.9 °C / 95.0 °C",
    "  Water In             32.1 °C / 37.9 °C / 38.2 °C",
    "  CPU VRM Temperature  41.1 °C / 46.9 °C / 47.2 °C",
    "  Composite            34.9 °C / 40.7 °C / 41.0 °C",
    "  Sensor 1             34.9 °C / 40.7 °C / 41.0 °C",
    "  Sensor 2             35.9 °C / 41.7 °C / 42.0 °C",
    "  temp1                45.1 °C / 50.9 °C / 51.2 °C",
    "  Mean clock           4.67 GHz / 4.70 GHz / 4.73 GHz",
];

/// The lines of [`FAILED_ON_A`] that `keep` keeps, with the version built.
fn expected(keep: impl Fn(&str) -> bool) -> String {
    FAILED_ON_A
        .iter()
        .filter(|line| keep(line))
        .map(|line| line.replace("{VERSION}", crate::config::VERSION))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn a_failed_run_on_a_reads_as_the_brief_s_example_is_laid_out() {
    let (_played, past) = played(State::FAILED, Machine::Desktop);
    assert_eq!(text_of(&past, BOTH), expected(|_| true));
    // With both switches off, the third line ends after the duration and the serial lines go.
    let off = text_of(&past, Privacy::default());
    assert_eq!(
        off,
        expected(|line| !line.contains(" serial ")).replace(" on threadripper", "")
    );
    // Each switch alone.
    let host = text_of(
        &past,
        Privacy {
            serial_numbers: false,
            host_name: true,
        },
    );
    assert!(host.contains("ran 1 h on threadripper") && !host.contains("serial"));
    let serials = text_of(
        &past,
        Privacy {
            serial_numbers: true,
            host_name: false,
        },
    );
    assert!(!serials.contains("threadripper") && serials.contains("    DIMM_A1 serial E1A4C3F2"));
}

/// The block of `heading` in `text`: its lines up to the next empty one.
fn block<'text>(text: &'text str, heading: &str) -> Vec<&'text str> {
    text.split("\n\n")
        .find(|block| block.starts_with(heading))
        .map(|block| block.lines().collect())
        .unwrap_or_default()
}

#[test]
fn the_cooling_block_tells_the_limit_the_clocks_and_a_test_that_did_not_settle() {
    let (_played, past) = played(State::COOLING, Machine::Desktop);
    assert_eq!(
        block(&text_of(&past, BOTH), "Cooling\n"),
        [
            "Cooling",
            "  Limited by temperature (inferred). Sustained 3.98 GHz, highest 4.73 GHz, 1 s into the run.",
        ]
    );
    let (_played, past) = played(State::NOT_SETTLED, Machine::Desktop);
    assert_eq!(
        block(&text_of(&past, BOTH), "Cooling\n"),
        [
            "Cooling",
            "  Limited by clock. Sustained 4.43 GHz, highest 4.73 GHz, 1 s into the run. Did not settle within 20 min.",
        ]
    );
    // The Cooling test of the seeded history played as A's Cooling result: its limit inferred.
    let (_runs, pasts) = seeded(Machine::Desktop);
    let cooling = pasts
        .iter()
        .find(|past| past.info.title == "Cooling")
        .expect("the seeded Cooling test");
    assert_eq!(
        block(&text_of(cooling, BOTH), "Cooling\n"),
        [
            "Cooling",
            "  Limited by temperature (inferred). Sustained 3.98 GHz, highest 4.73 GHz, 1 s into the run.",
        ]
    );
}

#[test]
fn a_sequence_numbers_its_steps_and_overnight_tells_where_it_froze() {
    let (_runs, pasts) = seeded(Machine::Desktop);
    let text = |title: &str| {
        let past = pasts
            .iter()
            .find(|past| past.info.title == title)
            .unwrap_or_else(|| panic!("{title}"));
        text_of(past, BOTH)
    };
    let overnight = text("Overnight");
    assert_eq!(
        overnight.lines().take(3).collect::<Vec<_>>(),
        [
            "Cautes 1.0.0 · Overnight: INTERRUPTED",
            "The machine froze or restarted 2 h 12 min into the run, during Core by Core (step 2 of 4), Core 7 (CPU 7) in round 2, 2 min 40 s into its turn.",
            "Thu 26 Nov 2026, 23:00, ran 2 h 12 min on threadripper",
        ]
    );
    assert_eq!(
        block(&overnight, "Test\n"),
        [
            "Test",
            "  1. All Cores: 1 hour, all sizes, AVX2 (automatic)",
            "  2. Core by Core: 2 rounds, 3 min per core, all sizes, AVX2 (automatic), in sequence, one thread per core",
            "  3. Memory: 4 rounds, 20.0 GiB, 16 threads, 8 of 8 pattern tests",
            "  4. Processor and Memory: 1 hour, large sizes, AVX2 (automatic)",
        ]
    );
    assert_eq!(
        block(&text("Quick Check"), "Test\n"),
        [
            "Test",
            "  1. All Cores: 10 minutes, all sizes, AVX2 (automatic)",
            "  2. Memory: 1 round, 20.0 GiB, 16 threads, 8 of 8 pattern tests",
        ]
    );
}

#[test]
fn e_has_no_sensor_block_and_d_tells_its_two_tctl_rows_apart() {
    let (_played, past) = played(State::PASSED, Machine::Virtual);
    let text = text_of(&past, BOTH);
    assert!(!text.contains("Sensors during the run"), "{text}");
    assert_eq!(
        block(&text, "Machine\n")[1..3],
        [
            "  QEMU Virtual CPU version 2.5+ (1 package, 2 cores, 2 threads)",
            "  4.0 GiB · no module information",
        ]
    );
    let (_played, past) = played(State::PASSED, Machine::Workstation);
    let text = text_of(&past, BOTH);
    let sensors = block(&text, "Sensors during the run");
    assert_eq!(sensors[0], "Sensors during the run (min / avg / max)");
    // The names are padded to the longest plus two, and the two "Tctl" carry their device.
    assert_eq!(
        sensors[1],
        "  Tctl (Processor 0)  52.4 °C / 86.1 °C / 87.0 °C"
    );
    assert_eq!(
        sensors[3],
        "  Tctl (Processor 1)  52.4 °C / 86.1 °C / 87.0 °C"
    );
    assert!(sensors[2].starts_with("  Processors          "));
}

#[test]
fn the_seeded_runs_open_with_their_verdict_and_start() {
    // A to E, newest first, the interrupted run of state 13 first.
    let mut firsts = Vec::new();
    for machine in Machine::ALL {
        let (_runs, pasts) = seeded(machine);
        for past in &pasts {
            let on = text_of(past, BOTH);
            let off = text_of(past, Privacy::default());
            let on: Vec<&str> = on.lines().take(3).collect();
            let off: Vec<&str> = off.lines().take(3).collect();
            assert_eq!(on[..2], off[..2]);
            let host = crate::demo::private::host_name(machine);
            assert_eq!(on[2], format!("{} on {host}", off[2]));
            firsts.push(format!("{} | {}", on[0], off[2]));
        }
    }
    assert_eq!(
        firsts,
        [
            "Cautes 1.0.0 · Core by Core: INTERRUPTED | Tue 1 Dec 2026, 07:15, ran 17 min 40 s",
            "Cautes 1.0.0 · Core by Core: FAILED | Mon 30 Nov 2026, 19:49, ran 1 h 36 min",
            "Cautes 1.0.0 · Memory: PASSED | Sun 29 Nov 2026, 18:30, ran 7 min 48 s",
            "Cautes 1.0.0 · Cooling: PASSED | Sat 28 Nov 2026, 20:00, ran 26 min",
            "Cautes 1.0.0 · Overnight: INTERRUPTED | Thu 26 Nov 2026, 23:00, ran 2 h 12 min",
            "Cautes 1.0.0 · Quick Check: PASSED | Tue 24 Nov 2026, 19:00, ran 12 min 11 s",
            "Cautes 1.0.0 · Core by Core: INTERRUPTED | Tue 1 Dec 2026, 07:15, ran 15 min 40 s",
            "Cautes 1.0.0 · Memory: PASSED | Mon 30 Nov 2026, 18:30, ran 4 min 01 s",
            "Cautes 1.0.0 · Quick Check: PASSED | Tue 24 Nov 2026, 19:00, ran 12 min 16 s",
            "Cautes 1.0.0 · Core by Core: INTERRUPTED | Tue 1 Dec 2026, 07:15, ran 3 min 40 s",
            "Cautes 1.0.0 · Memory: PASSED | Mon 30 Nov 2026, 18:30, ran 4 min 25 s",
            "Cautes 1.0.0 · Quick Check: PASSED | Tue 24 Nov 2026, 19:00, ran 12 min 19 s",
            "Cautes 1.0.0 · All Cores: INTERRUPTED | Tue 1 Dec 2026, 07:15, ran 30 min 30 s",
            "Cautes 1.0.0 · Memory: PASSED | Mon 30 Nov 2026, 18:30, ran 10 min 44 s",
            "Cautes 1.0.0 · Quick Check: PASSED | Tue 24 Nov 2026, 19:00, ran 16 min 31 s",
            "Cautes 1.0.0 · All Cores: INTERRUPTED | Tue 1 Dec 2026, 07:15, ran 30 min 30 s",
            "Cautes 1.0.0 · Memory: PASSED | Mon 30 Nov 2026, 18:30, ran 42 s",
            "Cautes 1.0.0 · Quick Check: PASSED | Tue 24 Nov 2026, 19:00, ran 10 min 22 s",
        ]
    );
}

#[test]
fn with_both_switches_off_no_private_value_is_shared() {
    for machine in Machine::ALL {
        let (runs, pasts) = seeded(machine);
        for (entry, past) in record::list(runs.path()).iter().zip(&pasts) {
            let private = past
                .private
                .clone()
                .expect("the record kept its private values");
            let values: Vec<String> = private
                .host_name
                .iter()
                .cloned()
                .chain(
                    private
                        .modules
                        .iter()
                        .filter_map(|module| module.serial.clone()),
                )
                .collect();
            assert!(!values.is_empty(), "{machine:?}");
            let text = text_of(past, Privacy::default());
            let json = String::from_utf8(
                record::export(&entry.directory, Privacy::default()).expect("exported"),
            )
            .expect("UTF-8");
            for value in &values {
                assert!(
                    !text.contains(value.as_str()),
                    "{machine:?}: {value} in\n{text}"
                );
                assert!(
                    !json.contains(value.as_str()),
                    "{machine:?}: {value} in the JSON"
                );
            }
            // With both on, each is there.
            let text = text_of(past, BOTH);
            let json = String::from_utf8(record::export(&entry.directory, BOTH).expect("exported"))
                .expect("UTF-8");
            for value in &values {
                assert!(text.contains(value.as_str()), "{machine:?}: {value}");
                assert!(json.contains(value.as_str()), "{machine:?}: {value}");
            }
        }
    }
}

/// The texts of `machine`'s seeded runs, newest first, each with both switches on, then both off;
/// this build's version as `{VERSION}` on the line of the versions, the only one that names it. The
/// seeded records carry a version of their own, which a release may share: replaced everywhere, it
/// would turn their headers into the placeholder too.
fn seeded_texts(machine: Machine) -> String {
    let (_runs, pasts) = seeded(machine);
    let mut texts = Vec::new();
    for past in &pasts {
        for (switches, privacy) in [("on", BOTH), ("off", Privacy::default())] {
            let mut versions = 0;
            let text = text_of(past, privacy)
                .split_inclusive('\n')
                .map(|line| {
                    if line.contains(" · Mlucas ") {
                        versions += 1;
                        line.replace(crate::config::VERSION, "{VERSION}")
                    } else {
                        line.to_owned()
                    }
                })
                .collect::<String>();
            assert_eq!(
                versions, 1,
                "{}: the line of the versions is not found once",
                past.info.title
            );
            texts.push(format!("===== {} ({switches})\n{text}", past.info.title));
        }
    }
    format!("{}\n", texts.join("\n\n"))
}

#[test]
fn the_seeded_runs_read_as_their_golden_texts() {
    // Every seeded run on A to E, with both switches on and off, against
    // `testdata/shared-<letter>.txt`; `CAUTES_BLESS=1` writes them again.
    let directory =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/demo/script/testdata");
    for machine in Machine::ALL {
        let texts = seeded_texts(machine);
        let file = directory.join(format!("shared-{}.txt", machine.letter()));
        if std::env::var_os("CAUTES_BLESS").is_some() {
            std::fs::create_dir_all(&directory).expect("the directory");
            std::fs::write(&file, &texts).expect("written");
        }
        let golden = std::fs::read_to_string(&file)
            .unwrap_or_else(|error| panic!("{}: {error}", file.display()));
        assert_eq!(
            texts, golden,
            "{machine:?}: CAUTES_BLESS=1 writes the texts again"
        );
    }
}
