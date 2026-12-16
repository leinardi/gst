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
//! The finished run's sections on the demo's machines: the parameter rows, the hardware, the
//! statistics and the cooling result card.

use std::time::Duration;

use engine::{
    cooling::{Classification, CoolingResult, Limit, Settle, Settled},
    inventory::{CpuMask, Engine, Inventory},
    session::Planned,
    supervisor::FirstError,
    test::{Kind, Test},
};

use super::*;
use crate::{
    demo::Machine,
    run::{Line, Outline, Series, Snapshot, Statistic, Throttled},
    settings::TemperatureStop,
    start::{Preferences, StartInput},
    words::format::TemperatureUnit,
};

const STARTED: u64 = 1_796_116_500_000;
const CELSIUS: TemperatureUnit = TemperatureUnit::Celsius;
const MIN: u64 = 60;

/// The outline of `test` on `machine`, with the default preferences and `first_error`.
fn outline(machine: Machine, test: Test, first_error: FirstError) -> Outline {
    let snapshot = machine.snapshot();
    let safety = Preferences {
        stop: TemperatureStop::Machine,
        limit_celsius: None,
        stop_on_battery: true,
        first_error,
    }
    .resolve_on(&snapshot.sensors);
    let request = StartInput::test(test, safety).request(STARTED);
    let inventory = Inventory::with(std::path::Path::new(crate::config::LIBEXECDIR), Engine::ALL);
    let mask = CpuMask::new(snapshot.topology.cpus.iter().map(|cpu| cpu.id).collect());
    let planned = Planned::new(&request, &snapshot, &inventory, &mask);
    Outline::new(&request, &planned, &snapshot)
}

/// The frames of a run of `kind` on `machine`.
fn frames(machine: Machine, kind: Kind) -> (ResultFrame, CardsFrame) {
    let outline = outline(machine, Test::default_for(kind), FirstError::GoOn);
    (
        (*outline.result.expect("a request made it")).clone(),
        (*outline.cards.expect("a request made it")).clone(),
    )
}

/// The rows of `rows` as pairs of string slices.
fn pairs(rows: &[(String, String)]) -> Vec<(&str, &str)> {
    rows.iter()
        .map(|(title, value)| (title.as_str(), value.as_str()))
        .collect()
}

#[test]
fn the_shared_text_marks_a_step_that_was_skipped() {
    // A sequence whose Processor Diagnostic has no engine here: its row and its line say it was
    // skipped, the step that ran is told as usual.
    let machine = Machine::Desktop;
    let snapshot = machine.snapshot();
    let safety = Preferences {
        stop: TemperatureStop::Machine,
        limit_celsius: None,
        stop_on_battery: true,
        first_error: FirstError::GoOn,
    }
    .resolve_on(&snapshot.sensors);
    let sequence = engine::sequence::Sequence::new(
        "Two",
        vec![
            Test::default_for(Kind::AllCores),
            Test::default_for(Kind::ProcessorDiagnostic),
        ],
        engine::sequence::Repeat::new(1).expect("once"),
        engine::sequence::OnFailure::GoOn,
    )
    .expect("a sequence");
    let request = StartInput::sequence(sequence, safety).request(STARTED);
    let without_diagnostic = Engine::ALL
        .into_iter()
        .filter(|engine| *engine != Engine::OpenDcDiag);
    let inventory = Inventory::with(
        std::path::Path::new(crate::config::LIBEXECDIR),
        without_diagnostic,
    );
    let mask = CpuMask::new(snapshot.topology.cpus.iter().map(|cpu| cpu.id).collect());
    let planned = Planned::new(&request, &snapshot, &inventory, &mask);
    let outline = Outline::new(&request, &planned, &snapshot);
    let frame = outline.result.expect("a request made it");
    assert_eq!(
        frame.shared_steps,
        [
            "1. All Cores: 1 hour, all sizes, AVX2 (automatic)",
            "2. Processor Diagnostic: 15 minutes (skipped: not available on this machine)",
        ]
    );
    assert!(
        frame.steps[1]
            .1
            .ends_with("Skipped: not available on this machine."),
        "{}",
        frame.steps[1].1
    );
}

#[test]
fn a_step_row_names_its_parameters_and_its_engine() {
    // ui.md 2183 to 2204: Core by Core with the defaults on A, which runs the AVX2 build.
    let (frame, _) = frames(Machine::Desktop, Kind::CoreByCore);
    let rows = parameters_rows(&frame, CELSIUS);
    let mlucas = "Mlucas 21.0.2 (development snapshot 9a4faa9, with Cautes’s patches)";
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].0, "Core by Core");
    assert!(
        rows[0].1.ends_with(&format!(
            ", all sizes, AVX2 (automatic), in sequence, one thread per core. Run by {mlucas}."
        )),
        "{}",
        rows[0].1
    );
    assert_eq!(
        pairs(&rows[1..]),
        [
            (
                "When an error is found",
                "Continue, to find every failing core"
            ),
            (
                "Temperature stop",
                "Off: only the processor’s own protection"
            ),
        ]
    );
}

#[test]
fn the_memory_row_names_its_threads_and_patterns_and_the_stop_in_force() {
    // B reports its limit: the stop in force is that one (rule 4: the run's, not the
    // preferences').
    let outline = outline(
        Machine::HybridLaptop,
        Test::default_for(Kind::Memory),
        FirstError::Stop,
    );
    let frame = outline.result.expect("a request made it");
    let rows = parameters_rows(&frame, CELSIUS);
    assert_eq!(rows[0].0, "Memory");
    assert!(
        rows[0]
            .1
            .contains(" threads, 8 of 8 pattern tests. Run by Cautes memory engine "),
        "{}",
        rows[0].1
    );
    assert_eq!(
        pairs(&rows[1..]),
        [
            ("When an error is found", "Stop at the first error"),
            ("Temperature stop", "100.0 °C"),
        ]
    );
    assert_eq!(
        parameters_rows(&frame, TemperatureUnit::Fahrenheit)[2].1,
        "212.0 °F"
    );
}

#[test]
fn the_parameters_of_each_test() {
    let set = |name: &str| Parameter::InstructionSet {
        name: name.to_owned(),
        automatic: true,
    };
    let none: Result<Plan, Unavailable> = Err(Unavailable::DiagnosticNotX86);
    assert_eq!(
        parameters(
            &Test::default_for(Kind::AllCores),
            &none,
            Some(MlucasBuild::Avx2),
            16
        ),
        [
            Parameter::Sizes(engine::test::ComputationSize::All),
            set("AVX2")
        ]
    );
    assert_eq!(
        parameters(
            &Test::default_for(Kind::ProcessorDiagnostic),
            &none,
            Some(MlucasBuild::Avx512),
            16
        ),
        [set("AVX-512")]
    );
    assert_eq!(
        parameters(&Test::default_for(Kind::Cooling), &none, None, 16),
        []
    );
    assert_eq!(
        parameters(&Test::default_for(Kind::Memory), &none, None, 16),
        [Parameter::Patterns(8)]
    );
}

#[test]
fn the_hardware_as_the_run_started() {
    // ui.md 2206 to 2213, on the recordings of A, D and E.
    let version = crate::config::VERSION;
    // A's processor is an x86-64 one: OpenDCDiag is named whatever the build's architecture.
    let versions = format!(
        "Cautes {version} · Mlucas 21.0.2 (development snapshot 9a4faa9, with Cautes’s patches) · OpenDCDiag (snapshot bb5eb89) · Cautes memory engine {version}"
    );
    let (desktop, _) = frames(Machine::Desktop, Kind::AllCores);
    assert_eq!(
        pairs(&desktop.hardware),
        [
            ("Processor", "AMD Ryzen 9 5950X 16-Core Processor"),
            (
                "Memory",
                "4 × 16 GiB DDR4-3600 (Crucial Technology BLM16G40C18U4B.M8FB1)"
            ),
            (
                "Board and firmware",
                "ASUSTeK COMPUTER INC. ROG CROSSHAIR VII HERO · American Megatrends Inc. · 5901 · 2025-10-03"
            ),
            ("System", "Ubuntu 26.04.1 LTS, kernel 7.0.0-44-generic"),
            ("Versions", versions.as_str()),
        ]
    );
    let (workstation, _) = frames(Machine::Workstation, Kind::AllCores);
    assert_eq!(
        workstation.hardware[0].1,
        "2 × AMD EPYC 7543 32-Core Processor"
    );
    assert_eq!(workstation.packages, 2);
    let (virtual_machine, _) = frames(Machine::Virtual, Kind::AllCores);
    assert_eq!(
        pairs(&virtual_machine.hardware[1..3]),
        [
            ("Memory", "4.0 GiB · no module information"),
            (
                "Board and firmware",
                "QEMU Standard PC (Q35 + ICH9, 2009) · SeaBIOS · 1.16.3-debian-1.16.3-2 · 2014-04-01"
            ),
        ]
    );
}

#[test]
fn the_hardware_where_the_machine_gives_less() {
    // A module without its maker and part, one without its type and speed; a system without its
    // distribution; a processor without a name: no empty parentheses, "Unknown" in its place.
    let snapshot = Machine::Desktop.snapshot();
    let mut memory_rows = snapshot.memory.clone();
    if let machine::Reading::Value(slots) = &mut memory_rows.slots {
        for module in slots.iter_mut().filter_map(|slot| slot.module.as_mut()) {
            module.manufacturer_name = None;
            module.part_number = None;
        }
    }
    assert_eq!(memory(&memory_rows), "4 × 16 GiB DDR4-3600");
    let mut memory_rows = snapshot.memory.clone();
    if let machine::Reading::Value(slots) = &mut memory_rows.slots {
        for module in slots.iter_mut().filter_map(|slot| slot.module.as_mut()) {
            module.memory_type = None;
            module.speed_mts = None;
            module.configured_speed_mts = None;
        }
    }
    assert_eq!(
        memory(&memory_rows),
        "4 × 16 GiB (Crucial Technology BLM16G40C18U4B.M8FB1)"
    );
    let mut system_rows = snapshot.system.clone();
    system_rows.os = machine::Reading::NoValue(machine::Reason::NotRecorded);
    assert_eq!(system(&system_rows), "Unknown, kernel 7.0.0-44-generic");
    let mut nameless = snapshot.clone();
    if let machine::Reading::Value(CpuInfo::X86_64(cpu)) = &mut nameless.features.cpu {
        cpu.name = String::new();
    }
    let versions = kinds::built_versions(crate::config::VERSION);
    assert_eq!(hardware(&nameless, 1, &versions)[0].1, "Unknown");
}

#[test]
fn opendcdiag_is_named_by_the_run_s_processor_not_by_the_build() {
    // A run on an Arm processor names no OpenDCDiag, one on an x86-64 processor does, whichever
    // architecture this build is for; a run whose processor is not known follows the build.
    let versions = kinds::built_versions(crate::config::VERSION);
    let names_opendcdiag =
        |snapshot: &machine::Snapshot| hardware(snapshot, 1, &versions)[4].1.contains("OpenDCDiag");
    let x86_64 = Machine::Desktop.snapshot();
    assert!(names_opendcdiag(&x86_64));
    let mut arm = x86_64.clone();
    arm.features.cpu = machine::Reading::Value(CpuInfo::Aarch64(machine::features::ArmCpu {
        implementer: 0x41,
        part: 0xd0c,
        variant: None,
        revision: None,
        features: ["asimd".to_owned()].into(),
    }));
    assert!(!names_opendcdiag(&arm));
    let mut unknown = x86_64;
    unknown.features.cpu = machine::Reading::NoValue(machine::Reason::NotRecorded);
    assert_eq!(names_opendcdiag(&unknown), cfg!(target_arch = "x86_64"));
}

/// A statistic of `values`.
fn statistic(values: &[i64]) -> Statistic {
    let mut statistic = Statistic::of(values[0]);
    for value in &values[1..] {
        statistic.push(*value);
    }
    statistic
}

/// The line of the sensor of `frame` named `name` on the device titled `device`.
fn line(frame: &ResultFrame, name: &str, device: &str) -> Line {
    frame
        .sensors
        .iter()
        .find(|sensor| sensor.name == name && sensor.device == device)
        .unwrap_or_else(|| panic!("{name} on {device}"))
        .line
        .clone()
}

#[test]
fn the_statistics_list_the_package_the_power_four_others_and_the_clock() {
    // ui.md 2172 to 2181 on D: "Processors" follows the package sensor; the two "Tctl" are told
    // apart by their devices.
    let (frame, cards) = frames(Machine::Workstation, Kind::AllCores);
    let mut snapshot = Snapshot::default();
    for (name, device, values) in [
        ("Tctl", "Processor 0", [52_000, 89_600, 91_000]),
        ("Tctl", "Processor 1", [51_000, 88_000, 90_500]),
        (
            "Processors",
            "Power meter",
            [118_000_000, 400_000_000, 452_000_000],
        ),
        ("SYSTIN", "Motherboard", [34_000, 36_000, 38_000]),
        ("CPUTIN", "Motherboard", [38_000, 50_000, 52_000]),
        ("SYS_FAN1", "Motherboard", [0, 1_000, 2_100]),
    ] {
        snapshot
            .statistics
            .insert(line(&frame, name, device), statistic(&values));
    }
    snapshot.statistics.insert(
        Line::MeanClock,
        statistic(&[3_300_000, 3_700_000, 2_800_000]),
    );
    let rows = statistics(&frame, &cards, &snapshot, CELSIUS).expect("D has sensors");
    let shown: Vec<[&str; 5]> = rows
        .iter()
        .map(|row| {
            [
                row.name.as_str(),
                row.device.as_str(),
                row.minimum.as_str(),
                row.average.as_str(),
                row.maximum.as_str(),
            ]
        })
        .collect();
    assert_eq!(
        shown,
        [
            ["Tctl", "Processor 0", "52.0 °C", "77.5 °C", "91.0 °C"],
            ["Processors", "Power meter", "118 W", "323 W", "452 W"],
            ["Tctl", "Processor 1", "51.0 °C", "76.5 °C", "90.5 °C"],
            ["SYSTIN", "Motherboard", "34.0 °C", "36.0 °C", "38.0 °C"],
            ["CPUTIN", "Motherboard", "38.0 °C", "46.7 °C", "52.0 °C"],
            [
                "Mean clock",
                "All logical CPUs",
                "2.80 GHz",
                "3.27 GHz",
                "3.70 GHz"
            ],
        ]
    );
    // E has no sensors: no section.
    let (frame, cards) = frames(Machine::Virtual, Kind::AllCores);
    assert_eq!(statistics(&frame, &cards, &snapshot, CELSIUS), None);
}

#[test]
fn the_statistics_take_the_first_four_other_temperatures() {
    let (frame, cards) = frames(Machine::Desktop, Kind::AllCores);
    let mut snapshot = Snapshot::default();
    for sensor in &frame.sensors {
        snapshot
            .statistics
            .insert(sensor.line.clone(), Statistic::of(40_000));
    }
    let rows = statistics(&frame, &cards, &snapshot, CELSIUS).expect("A has sensors");
    let names: Vec<(&str, &str)> = rows
        .iter()
        .map(|row| (row.name.as_str(), row.device.as_str()))
        .collect();
    assert_eq!(
        names,
        [
            ("Tctl", "Processor"),
            ("Composite", "NVMe drive"),
            ("Sensor 1", "NVMe drive"),
            ("Sensor 2", "NVMe drive"),
            ("temp1", "Network chip"),
        ]
    );
}

/// A snapshot whose cooling result is `result`, with `lines` each a series of one value a
/// second over `seconds`.
fn cooling_snapshot(result: CoolingResult, lines: &[(Line, i64)], seconds: u64) -> Snapshot {
    let mut snapshot = Snapshot {
        cooling: Some(result),
        ..Snapshot::default()
    };
    for (line, value) in lines {
        let mut series = Series::with_recent();
        for second in 0..seconds {
            series.push(Duration::from_secs(second), *value);
        }
        snapshot.lines.insert(line.clone(), series);
        snapshot
            .statistics
            .insert(line.clone(), Statistic::of(*value));
        snapshot.latest.insert(line.clone(), *value);
    }
    snapshot
}

/// The rows of `card` as pairs.
fn card_rows(card: &CoolingCard) -> Vec<(&str, &str)> {
    card.rows
        .iter()
        .map(|row| (row.title.as_str(), row.value.as_str()))
        .collect()
}

#[test]
fn a_cooling_result_limited_by_clock_on_two_processors() {
    // ui.md 2240, 2262 to 2278 on D.
    let (frame, cards) = frames(Machine::Workstation, Kind::Cooling);
    let package = line(&frame, "Tctl", "Processor 0");
    let Line::Sensor(_, package_id) = &package else {
        unreachable!("a sensor's line")
    };
    let result = CoolingResult {
        classification: Classification {
            limit: Limit::Clock,
            inferred: false,
            temperature: Some(71_000),
            clock_khz: Some(3_300_000),
            highest: Some((3_300_000, Duration::from_secs(4))),
        },
        settle: Settle::Settled(Settled {
            sensor: package_id.clone(),
            after: Duration::from_secs(10 * MIN),
        }),
    };
    let snapshot = cooling_snapshot(
        result,
        &[
            (package, 69_600),
            (line(&frame, "Tctl", "Processor 1"), 69_600),
            (line(&frame, "Processors", "Power meter"), 140_000_000),
            (line(&frame, "SYSTIN", "Motherboard"), 36_000),
            (line(&frame, "CPUTIN", "Motherboard"), 52_000),
            (line(&frame, "SYS_FAN1", "Motherboard"), 2_100),
            (line(&frame, "SYS_FAN2", "Motherboard"), 0),
        ],
        600,
    );
    let card = cooling_card(&CoolingInput {
        frame: &frame,
        cards: &cards,
        snapshot: &snapshot,
        unit: CELSIUS,
    })
    .expect("a cooling result");
    assert_eq!(card.limit, Limit::Clock);
    assert_eq!(card.tag, "This machine");
    assert_eq!(
        card.paragraph.as_deref(),
        Some(
            "Both processors run at their highest all-core clock and stay cool, at 71 °C. The cooling is not what limits them."
        )
    );
    assert_eq!(
        (card.not_settled.as_deref(), card.inferred.as_deref()),
        (None, None)
    );
    assert_eq!(
        card_rows(&card),
        [
            ("Sustained clock", "3.30 GHz"),
            ("Highest all-core clock seen", "3.30 GHz, 4 s into the run"),
            ("Power", "140 W, Processors"),
            ("Settling", "Settled after 10 min."),
            ("Tctl (Processor 1) settled at", "69.6 °C"),
            ("SYSTIN (Motherboard) settled at", "36.0 °C"),
            ("CPUTIN (Motherboard) settled at", "52.0 °C"),
            ("SYS_FAN1 (Motherboard) settled at", "2,100 RPM"),
        ]
    );
}

#[test]
fn an_inferred_temperature_limit_settled_by_the_slowest_sensor() {
    // ui.md 2236 to 2278 on A: inferred, "Power" a placeholder, the memory modules in one row.
    let (frame, cards) = frames(Machine::Desktop, Kind::Cooling);
    let water = line(&frame, "Water In", "Motherboard");
    let Line::Sensor(_, water_id) = &water else {
        unreachable!("a sensor's line")
    };
    let result = |settle| CoolingResult {
        classification: Classification {
            limit: Limit::Temperature,
            inferred: true,
            temperature: Some(90_200),
            clock_khz: Some(3_700_000),
            highest: Some((4_050_000, Duration::from_secs(12))),
        },
        settle,
    };
    let modules: Vec<Line> = frame
        .sensors
        .iter()
        .filter(|sensor| sensor.kind == "Memory modules")
        .map(|sensor| sensor.line.clone())
        .collect();
    assert_eq!(modules.len(), 4);
    let mut lines = vec![
        (line(&frame, "Tctl", "Processor"), 90_200),
        (line(&frame, "Tccd1", "Processor"), 80_000),
        (water.clone(), 40_100),
        (line(&frame, "edge", "Graphics card"), 50_000),
        (line(&frame, "CPU Fan", "Motherboard"), 0),
    ];
    lines.extend(modules.into_iter().zip([45_200, 47_600, 46_000, 45_900]));
    let settled = Settle::Settled(Settled {
        sensor: water_id.clone(),
        after: Duration::from_secs(26 * MIN),
    });
    let snapshot = cooling_snapshot(result(settled), &lines, 60);
    let input = CoolingInput {
        frame: &frame,
        cards: &cards,
        snapshot: &snapshot,
        unit: CELSIUS,
    };
    let card = cooling_card(&input).expect("a cooling result");
    assert_eq!(card.tag, "This machine · inferred");
    assert_eq!(
        card.inferred.as_deref(),
        Some(
            "Inferred from behaviour: this processor does not report its temperature limit. The temperature stopped rising at 90.2 °C while the clock fell from 4.05 to 3.70 GHz."
        )
    );
    assert_eq!(
        card_rows(&card),
        [
            ("Sustained clock", "3.70 GHz"),
            ("Highest all-core clock seen", "4.05 GHz, 12 s into the run"),
            (
                "Power",
                "Not measured: no power sensor, and no derived power set up"
            ),
            (
                "Settling",
                "The slowest sensor, Water In, settled after 26 min."
            ),
            (
                "Memory modules (temp1 × 4) settled at",
                "45.2 °C to 47.6 °C"
            ),
            ("Water In (Motherboard) settled at", "40.1 °C"),
        ]
    );
    assert!(card.rows[2].placeholder);
    // Not settled in time: the note, "Settling" and "at the end".
    let snapshot = cooling_snapshot(
        result(Settle::NotWithin(Duration::from_secs(20 * MIN))),
        &lines,
        60,
    );
    let card = cooling_card(&CoolingInput {
        snapshot: &snapshot,
        ..input
    })
    .expect("a cooling result");
    assert_eq!(
        card.not_settled.as_deref(),
        Some(
            "Did not settle within 20 min. The limit above is the one the processor reached in that time; the values below are those at the end."
        )
    );
    assert_eq!(card.rows[3].value, "Did not settle within 20 min");
    assert_eq!(card.rows[5].title, "Water In (Motherboard) at the end");
}

#[test]
fn a_laptop_held_by_its_power_limits() {
    // ui.md 2237 to 2239, 2253 to 2266 on B and C.
    let power = |limit| CoolingResult {
        classification: Classification {
            limit,
            inferred: false,
            temperature: Some(72_000),
            clock_khz: Some(2_500_000),
            highest: Some((2_900_000, Duration::from_secs(1))),
        },
        settle: Settle::NotWithin(Duration::from_secs(45 * MIN)),
    };
    let (frame, cards) = frames(Machine::HybridLaptop, Kind::Cooling);
    let snapshot = Snapshot {
        throttled: Some(Throttled::default()),
        ..cooling_snapshot(power(Limit::Power), &[], 0)
    };
    let card = cooling_card(&CoolingInput {
        frame: &frame,
        cards: &cards,
        snapshot: &snapshot,
        unit: CELSIUS,
    })
    .expect("a cooling result");
    assert_eq!(
        card.paragraph.as_deref(),
        Some(
            "The clock dropped at once to stay within the configured 45 W limit. The temperature settled at 72.0 °C, well below its limit of 100 °C. Typical for laptops."
        )
    );
    assert_eq!(card.rows[2].value, "Not measured. The limit is 45 W");
    assert!(!card.rows[2].placeholder);
    let (frame, cards) = frames(Machine::OlderLaptop, Kind::Cooling);
    let package = line(&frame, "Package id 0", "Processor");
    let mut snapshot = cooling_snapshot(power(Limit::Power), &[(package.clone(), 77_000)], 120);
    let mut hot = Series::with_recent();
    for second in 0..120 {
        hot.push(
            Duration::from_secs(second),
            if second < 30 { 92_000 } else { 77_000 },
        );
    }
    snapshot.lines.insert(package, hot);
    let mut clock = Series::with_recent();
    for second in 0..120 {
        clock.push(
            Duration::from_secs(second),
            if second % 2 == 0 {
                2_400_000
            } else {
                2_700_000
            },
        );
    }
    snapshot.lines.insert(Line::MeanClock, clock);
    let card = cooling_card(&CoolingInput {
        frame: &frame,
        cards: &cards,
        snapshot: &snapshot,
        unit: CELSIUS,
    })
    .expect("a cooling result");
    assert_eq!(
        card.paragraph.as_deref(),
        Some(
            "Two power limits: 25 W for the first half minute, with the processor at 92 °C, then 15 W at a steady 72 °C. The temperature never reached its limit of 100 °C."
        )
    );
    assert_eq!(
        card_rows(&card)[..3],
        [
            ("Sustained clock", "2.40 to 2.70 GHz"),
            ("Highest all-core clock seen", "2.90 GHz, 1 s into the run"),
            ("Power", "Not measured. Limits 25 W, then 15 W"),
        ]
    );
}

#[test]
fn no_cooling_card_without_a_cooling_result() {
    let (frame, cards) = frames(Machine::Desktop, Kind::Cooling);
    assert_eq!(
        cooling_card(&CoolingInput {
            frame: &frame,
            cards: &cards,
            snapshot: &Snapshot::default(),
            unit: CELSIUS,
        }),
        None
    );
}

#[test]
fn the_user_s_names_reach_the_cooling_rows() {
    // Rule 5: a renamed sensor is named by the user in the rows of a finished run.
    let (frame, cards) = frames(Machine::Desktop, Kind::AllCores);
    let mut snapshot = Snapshot::default();
    for sensor in &frame.sensors {
        snapshot
            .statistics
            .insert(sensor.line.clone(), Statistic::of(40_000));
    }
    let composite = frame
        .sensors
        .iter()
        .find(|sensor| sensor.name == "Composite")
        .expect("the drive's sensor");
    let sensors = Machine::Desktop.snapshot().sensors;
    let mut settings = crate::sensor_settings::SensorSettings::default();
    let target = settings
        .target(&sensors, &composite.id, "Composite")
        .expect("a target");
    settings.rename(&target, "SSD");
    let named = frame.named(&settings);
    let rows = statistics(&named, &cards.named(&settings), &snapshot, CELSIUS).expect("rows");
    assert_eq!(
        (rows[1].name.as_str(), rows[1].device.as_str()),
        ("SSD", "NVMe drive")
    );
}
