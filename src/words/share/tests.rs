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

use super::*;

fn run() -> Shared {
    Shared {
        title: "Memory".to_owned(),
        verdict: "Aborted: Short of Memory".to_owned(),
        sentence: "A sentence.".to_owned(),
        started: "Mon 30 Nov 2026, 19:49".to_owned(),
        ran: Duration::from_secs(7 * 60 + 48),
        host_name: Some("host".to_owned()),
        steps: vec![step_line(None, "Memory", "4 rounds, 30.0 GiB")],
        errors: vec![
            SharedError {
                title: "Memory: 3 errors in “Moving inversions”, round 2".to_owned(),
                details: Details::Labelled(
                    memory_labels()
                        .into_iter()
                        .zip([
                            "0x7f3a5c2e1040",
                            "0xffffffffffffffff",
                            "0xffffffffffffbfff",
                            "bit 14",
                            "correct",
                        ])
                        .map(|(label, value)| (label, value.to_owned()))
                        .collect(),
                ),
            },
            SharedError {
                title: "Reported by the kernel: 1 machine check".to_owned(),
                details: Details::None,
            },
        ],
        cooling: None,
        machine: None,
        sensors: vec![
            SharedSensor {
                name: "A sensor whose name is long".to_owned(),
                device: "Processor".to_owned(),
                minimum: "1".to_owned(),
                average: "2".to_owned(),
                maximum: "3".to_owned(),
            },
            SharedSensor {
                name: "fan1".to_owned(),
                device: "Super I/O".to_owned(),
                minimum: "3,264 RPM".to_owned(),
                average: "3,300 RPM".to_owned(),
                maximum: "3,400 RPM".to_owned(),
            },
        ],
    }
}

#[test]
fn memory_and_kernel_errors_and_the_sensors_line_up() {
    // ui.md, "Text format": the memory details four spaces in, the labels padded to 15; the
    // names padded to the longest plus two; no trailing newline.
    assert_eq!(
        text(&run(), Privacy::default(), "1.0.0"),
        [
            "Cautes 1.0.0 · Memory: ABORTED: SHORT OF MEMORY",
            "A sentence.",
            "Mon 30 Nov 2026, 19:49, ran 7 min 48 s",
            "",
            "Test",
            "  Memory: 4 rounds, 30.0 GiB",
            "",
            "Errors",
            "  Memory: 3 errors in “Moving inversions”, round 2.",
            "    Address        0x7f3a5c2e1040",
            "    Expected       0xffffffffffffffff",
            "    Read           0xffffffffffffbfff",
            "    Bits differ    bit 14",
            "    Second read    correct",
            "  Reported by the kernel: 1 machine check.",
            "",
            "Sensors during the run (min / avg / max)",
            "  A sensor whose name is long  1 / 2 / 3",
            "  fan1                         3,264 RPM / 3,300 RPM / 3,400 RPM",
        ]
        .join("\n")
    );
    assert!(
        text(&run(), BOTH, "1.0.0").contains("ran 7 min 48 s on host\n"),
        "the host name with its switch"
    );
}

const BOTH: Privacy = Privacy {
    serial_numbers: true,
    host_name: true,
};

#[test]
fn the_lines_of_the_steps_the_machine_and_the_cooling() {
    assert_eq!(
        step_line(Some(2), "Memory", "1 round, 30.0 GiB"),
        "2. Memory: 1 round, 30.0 GiB"
    );
    assert_eq!(step_line(None, "Cooling", ""), "Cooling");
    assert_eq!(
        processor_line("AMD EPYC 7543 32-Core Processor", 2, 64, 128),
        "AMD EPYC 7543 32-Core Processor (2 packages, 64 cores, 128 threads)"
    );
    assert_eq!(
        processor_line("QEMU Virtual CPU", 1, 1, 1),
        "QEMU Virtual CPU (1 package, 1 core, 1 thread)"
    );
    assert_eq!(
        serial_line("DIMM_A1", "E1A4C3F2"),
        "DIMM_A1 serial E1A4C3F2"
    );
    assert_eq!(unnamed_slot(2), "Slot 2");
    let firmware = ["American Megatrends Inc.".to_owned(), "4603".to_owned()];
    assert_eq!(
        board_line(Some("ROG CROSSHAIR VII HERO"), &firmware),
        "ROG CROSSHAIR VII HERO, firmware American Megatrends Inc., 4603"
    );
    assert_eq!(board_line(Some("Board"), &[]), "Board");
    assert_eq!(
        board_line(None, &firmware),
        "firmware American Megatrends Inc., 4603"
    );
    assert_eq!(
        cooling_line(Limit::Power, false, Some("2.40 GHz"), None, None),
        "Limited by power. Sustained 2.40 GHz."
    );
    assert_eq!(
        cooling_line(
            Limit::Temperature,
            true,
            Some("3.70 GHz"),
            Some("4.05 GHz, 12 s into the run"),
            Some(Duration::from_mins(20)),
        ),
        "Limited by temperature (inferred). Sustained 3.70 GHz, highest 4.05 GHz, 12 s into the run. Did not settle within 20 min."
    );
}

#[test]
fn the_dialog_s_words_and_the_file_name() {
    assert_eq!(dialog_title("Core by Core"), "Share “Core by Core”");
    assert_eq!(no_host_name(), "Not recorded for this run");
    assert_eq!(copied(), "Result copied as text");
    assert_eq!(
        saved("cautes-result-2026-11-30.json"),
        "Saved as cautes-result-2026-11-30.json"
    );
    // The local start date: 00:30 in Berlin on 1 December is still 30 November in UTC.
    let berlin = jiff::tz::TimeZone::get("Europe/Berlin").expect("the zone");
    let started: jiff::Timestamp = "2026-11-30T23:30Z".parse().expect("an instant");
    let millis = u64::try_from(started.as_millisecond()).expect("after 1970");
    assert_eq!(file_name(millis, &berlin), "cautes-result-2026-12-01.json");
    assert_eq!(
        file_name(millis, &jiff::tz::TimeZone::UTC),
        "cautes-result-2026-11-30.json"
    );
}
