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

//! The cards of a run on the demo's machines: every sentence's choice per machine.

use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

use engine::{
    inventory::{CpuMask, Engine, Inventory},
    sequence::OnFailure,
    session::Planned,
    state::{Setup, StepSetup},
    supervisor::{EventKind, FirstError, RunEvent},
};

use super::*;
use crate::{
    demo::Machine,
    run::{CpuLatest, Outline, Statistic, Throttled},
    settings::TemperatureStop,
    start::{Preferences, StartInput},
};

const STARTED: u64 = 1_796_116_500_000;

/// The frames of `machine` for a run of `kind` with the default preferences.
fn frames(machine: Machine, kind: Kind) -> (CardsFrame, MapFrame) {
    frames_with(machine, kind, TemperatureStop::Machine, None)
}

/// The frames of `machine` for a run of `kind` with the temperature stop `stop` at
/// `limit_celsius`.
fn frames_with(
    machine: Machine,
    kind: Kind,
    stop: TemperatureStop,
    limit_celsius: Option<f64>,
) -> (CardsFrame, MapFrame) {
    frames_sensed(
        machine,
        kind,
        stop,
        limit_celsius,
        engine::session::SensorChoice::default(),
    )
}

/// The frames of `machine` for a run of `kind` with the pins and the derived pair `sensors`.
fn frames_sensed(
    machine: Machine,
    kind: Kind,
    stop: TemperatureStop,
    limit_celsius: Option<f64>,
    sensors: engine::session::SensorChoice,
) -> (CardsFrame, MapFrame) {
    let snapshot = machine.snapshot();
    let safety = Preferences {
        stop,
        limit_celsius,
        stop_on_battery: true,
        first_error: FirstError::GoOn,
    }
    .resolve_on(&snapshot.sensors);
    let input =
        StartInput::test(engine::test::Test::default_for(kind), safety).with_sensors(sensors);
    let request = input.request(STARTED);
    let inventory = Inventory::with(std::path::Path::new(crate::config::LIBEXECDIR), Engine::ALL);
    let mask = CpuMask::new(snapshot.topology.cpus.iter().map(|cpu| cpu.id).collect());
    let planned = Planned::new(&request, &snapshot, &inventory, &mask);
    let outline = Outline::new(&request, &planned, &snapshot);
    (
        (*outline.cards.unwrap()).clone(),
        (*outline.map.unwrap()).clone(),
    )
}

fn state(map: &MapFrame, kind: Kind, events: &[(u64, EventKind)]) -> RunState {
    let cpus: Vec<u32> = map.layout.cells().map(|(_, cell)| cell.cpu).collect();
    let layout = if kind == Kind::Memory {
        Layout::Memory {
            threads: 2,
            rounds: Some(4),
            patterns: engine::test::Pattern::STANDARD.to_vec(),
        }
    } else {
        Layout::Selected {
            cpus: cpus.iter().copied().collect::<BTreeSet<u32>>(),
        }
    };
    let mut state = RunState::new(Setup {
        steps: vec![StepSetup {
            kind,
            layout: Some(layout),
        }],
        on_failure: OnFailure::GoOn,
        cpus,
        cores: BTreeMap::new(),
    });
    for (second, kind) in events {
        state.apply(&RunEvent {
            generation: 1,
            at: Duration::from_secs(*second),
            kind: kind.clone(),
        });
    }
    state
}

fn running(map: &MapFrame, kind: Kind) -> RunState {
    state(map, kind, &[(0, EventKind::Started)])
}

fn done(map: &MapFrame, kind: Kind) -> RunState {
    state(
        map,
        kind,
        &[(0, EventKind::Started), (60, EventKind::Finished)],
    )
}

/// The statistic of the values `values`.
fn statistic(values: &[i64]) -> Statistic {
    let mut snapshot_values = values.iter();
    let mut statistic = Statistic::of(*snapshot_values.next().unwrap());
    for value in snapshot_values {
        statistic.push(*value);
    }
    statistic
}

/// A snapshot whose package temperature is `millidegrees` now and whose mean clock is `khz`
/// now, after `peak`.
fn snapshot(frame: &CardsFrame, millidegrees: i64, khz: i64, peak: i64) -> Snapshot {
    let mut snapshot = Snapshot::default();
    for (id, _) in &frame.package {
        let line = Line::Sensor(ChannelKind::Temperature, id.clone());
        snapshot.latest.insert(line.clone(), millidegrees);
        snapshot
            .statistics
            .insert(line, statistic(&[millidegrees - 10_000, millidegrees]));
    }
    snapshot.latest.insert(Line::MeanClock, khz);
    snapshot
        .statistics
        .insert(Line::MeanClock, statistic(&[peak, khz]));
    snapshot.step_clock = Some(statistic(&[khz]));
    snapshot
}

fn input<'input>(state: &'input RunState, snapshot: &'input Snapshot) -> CardsInput<'input> {
    CardsInput {
        state,
        snapshot,
        memory_bytes: Some(30 << 30),
        unit: TemperatureUnit::Celsius,
    }
}

#[test]
fn each_machine_has_its_frame() {
    let (desktop, _) = frames(Machine::Desktop, Kind::AllCores);
    assert_eq!(
        desktop
            .package
            .iter()
            .map(|(_, name)| name.as_str())
            .collect::<Vec<_>>(),
        ["Tctl"]
    );
    assert_eq!(
        (desktop.reported, desktop.stop, desktop.power.is_some()),
        (None, None, false)
    );
    assert_eq!(desktop.power_note, PowerNote::NoSensor);
    assert!(!desktop.counts_throttling && desktop.has_sensors);
    let (hybrid, _) = frames(Machine::HybridLaptop, Kind::AllCores);
    assert_eq!(hybrid.package[0].1, "Package id 0");
    assert_eq!(hybrid.reported, Some(100_000));
    assert_eq!(
        hybrid.stop.map(|limit| limit.source),
        Some(LimitSource::Reported)
    );
    assert_eq!(hybrid.power_note, PowerNote::Limit(45_000_000));
    assert!(hybrid.counts_throttling);
    let (older, _) = frames(Machine::OlderLaptop, Kind::AllCores);
    assert_eq!(older.power_note, PowerNote::Limits(25_000_000, 15_000_000));
    assert!(older.counts_throttling);
    let (workstation, _) = frames(Machine::Workstation, Kind::AllCores);
    assert_eq!(workstation.package.len(), 2);
    let (_, name, device) = workstation.power.clone().unwrap();
    assert_eq!(
        (name.as_str(), device.as_str()),
        ("Processors", "Power meter")
    );
    let (virtual_machine, _) = frames(Machine::Virtual, Kind::AllCores);
    assert!(virtual_machine.package.is_empty() && !virtual_machine.has_sensors);
    assert_eq!(virtual_machine.power_note, PowerNote::NoSensors);
}

#[test]
fn a_and_d_report_no_limit_and_draw_no_bar() {
    for machine in [Machine::Desktop, Machine::Workstation] {
        let (frame, map) = frames(machine, Kind::AllCores);
        let state = running(&map, Kind::AllCores);
        let snapshot = snapshot(&frame, 71_400, 3_700_000, 4_050_000);
        let card = package_card(&frame, &map, &input(&state, &snapshot));
        assert_eq!(card.heading, "Package");
        assert_eq!(card.temperature.value, "71.4 °C");
        assert_eq!(card.temperature.line, "Tctl, now");
        assert_eq!(card.bar, None, "{machine:?}");
        assert_eq!(
            card.sentence.as_deref(),
            Some(
                "This processor reports no limit, and none is set: only its own protection applies."
            )
        );
        assert_eq!(card.clock.value, "3.70");
        assert_eq!(card.clock.line, "GHz mean · highest 4.05");
        // No throttling counted: the clock against its peak.
        let peak = card.peak.unwrap();
        assert_eq!(peak.value, "Below its peak");
        assert_eq!(
            peak.line,
            "3.70 GHz now; the highest all-core clock in this run was 4.05 GHz."
        );
        assert_eq!(card.throttling, None);
    }
}

#[test]
fn a_reported_limit_draws_the_bar_and_the_laptops_count_throttling() {
    let (frame, map) = frames(Machine::HybridLaptop, Kind::AllCores);
    let state = running(&map, Kind::AllCores);
    let mut snapshot = snapshot(&frame, 96_000, 2_400_000, 2_400_000);
    snapshot.throttled = Some(Throttled {
        events: 3,
        time: Duration::from_secs(14),
    });
    for (core, cell) in map.layout.cells() {
        let khz = match core.kind {
            Some(CoreKind::Efficiency) => 2_000_000,
            Some(CoreKind::Performance) | None => 2_800_000,
        };
        snapshot.cpus.insert(
            cell.cpu,
            CpuLatest {
                clock_khz: Some(khz),
                load: None,
            },
        );
    }
    let card = package_card(&frame, &map, &input(&state, &snapshot));
    let bar = card.bar.unwrap();
    assert!((bar.fraction - 0.95).abs() < 1e-9);
    assert!(bar.warning);
    assert_eq!((bar.low.as_str(), bar.high.as_str()), ("20°", "Limit 100°"));
    assert_eq!(
        card.sentence.as_deref(),
        Some("Limit 100.0 °C, reported by the processor. The test stops there.")
    );
    assert_eq!(card.clock.value, "2.80 / 2.00");
    assert_eq!(
        card.clock.line,
        "GHz, mean of performance / efficiency cores · highest 2.40"
    );
    assert_eq!(card.peak, None);
    let throttling = card.throttling.unwrap();
    assert_eq!(
        (throttling.value.as_str(), throttling.line.as_str()),
        ("14 s", "3 events, counted by the processor")
    );
    assert_eq!(card.power.value, "Not measured");
    assert!(card.power.placeholder);
    assert_eq!(
        card.power.line,
        "This laptop reports its power limit (45 W), not what it draws."
    );
    // No event yet.
    snapshot.throttled = Some(Throttled::default());
    let card = package_card(&frame, &map, &input(&state, &snapshot));
    assert_eq!(
        card.throttling.map(|part| (part.value, part.line)),
        Some((
            "None".to_owned(),
            "Counted by the processor: 0 events".to_owned()
        ))
    );
    let (older, older_map) = frames(Machine::OlderLaptop, Kind::AllCores);
    let card = package_card(
        &older,
        &older_map,
        &input(&running(&older_map, Kind::AllCores), &snapshot),
    );
    assert_eq!(
        card.power.line,
        "This laptop reports its power limits (25 W, then 15 W), not what it draws."
    );
}

#[test]
fn a_finished_run_tells_the_highest_and_the_averages() {
    let (frame, map) = frames(Machine::Workstation, Kind::AllCores);
    let state = done(&map, Kind::AllCores);
    let mut snapshot = snapshot(&frame, 71_400, 3_700_000, 4_050_000);
    let (id, _, _) = frame.power.clone().unwrap();
    let power = Line::Sensor(ChannelKind::Power, id);
    snapshot.latest.insert(power.clone(), 118_000_000);
    snapshot
        .statistics
        .insert(power, statistic(&[110_000_000, 130_000_000]));
    let card = package_card(&frame, &map, &input(&state, &snapshot));
    assert_eq!(card.heading, "Package During the Run");
    assert_eq!(card.temperature.value, "71.4 °C");
    assert_eq!(
        card.temperature.line,
        "Tctl, highest during the run · average 66.4 °C"
    );
    assert_eq!(card.clock.value, "3.88");
    assert_eq!(
        card.clock.line,
        "GHz, mean over the run · highest moment 4.05"
    );
    assert_eq!(
        card.peak.map(|part| part.line),
        Some("Mean 3.70 GHz; the highest all-core clock in this run was 4.05 GHz.".to_owned())
    );
    assert_eq!(card.power.value, "120 W");
    assert_eq!(card.power.line, "Processors · Power meter, average");
    // Live, the power now.
    let live = running(&map, Kind::AllCores);
    let card = package_card(&frame, &map, &input(&live, &snapshot));
    assert_eq!(
        (card.power.value.as_str(), card.power.line.as_str()),
        ("118 W", "Processors · Power meter")
    );
}

#[test]
fn a_machine_without_sensors_or_clocks_says_so() {
    let (frame, map) = frames(Machine::Virtual, Kind::AllCores);
    let state = running(&map, Kind::AllCores);
    let card = package_card(&frame, &map, &input(&state, &Snapshot::default()));
    assert_eq!(
        (
            card.temperature.value.as_str(),
            card.temperature.line.as_str(),
            card.temperature.placeholder
        ),
        (
            "Not measured",
            "This machine has no temperature sensor.",
            true
        )
    );
    assert_eq!((card.bar, card.sentence), (None, None));
    assert_eq!(
        (card.clock.value.as_str(), card.clock.line.as_str()),
        ("Not known", "This machine exposes no clock information.")
    );
    assert_eq!(card.peak, None);
    assert_eq!(card.power.line, "No sensors on this machine.");
    assert_eq!(card.throttling, None);
    assert_eq!(
        pinned(&frame, &input(&state, &Snapshot::default()), false),
        Pinned::NoSensors(
            "This machine has no sensors: no temperature, clock or power to show. The test still checks every result.".to_owned()
        )
    );
    let (desktop, map) = frames(Machine::Desktop, Kind::AllCores);
    let state = running(&map, Kind::AllCores);
    assert_eq!(
        pinned(&desktop, &input(&state, &Snapshot::default()), true),
        Pinned::Card {
            caption: "Whole run · highest value".to_owned(),
            hint: "Pin sensors in the Sensors view to keep them in view here.".to_owned(),
            rows: Vec::new(),
        }
    );
}

#[test]
fn the_peak_is_shown_only_while_every_core_is_loaded() {
    let (frame, map) = frames(Machine::Desktop, Kind::AllCores);
    let snapshot = snapshot(&frame, 60_000, 4_030_000, 4_050_000);
    for (kind, shown) in [
        (Kind::AllCores, true),
        (Kind::Cooling, true),
        (Kind::ProcessorDiagnostic, false),
        (Kind::Memory, false),
    ] {
        let state = running(&map, kind);
        let card = package_card(&frame, &map, &input(&state, &snapshot));
        assert_eq!(card.peak.is_some(), shown, "{kind:?}");
        if shown {
            assert_eq!(card.peak.unwrap().value, "At its peak");
        }
    }
}

#[test]
fn the_memory_card_follows_the_memory_test() {
    let (frame, map) = frames(Machine::Desktop, Kind::Memory);
    assert_eq!(
        memory_card(
            &frame,
            &input(&running(&map, Kind::AllCores), &Snapshot::default())
        ),
        None
    );
    let preparing = state(
        &map,
        Kind::Memory,
        &[
            (0, EventKind::Started),
            (
                1,
                EventKind::MemoryPreparing {
                    bytes: 15 << 30,
                    target_bytes: 30 << 30,
                },
            ),
        ],
    );
    let card = memory_card(&frame, &input(&preparing, &Snapshot::default())).unwrap();
    assert_eq!(
        card.taking,
        Some(("Taken 15.0 GiB of 30.0 GiB".to_owned(), 0.5))
    );
    let values: Vec<(&str, &str, bool, &str)> = card
        .values
        .iter()
        .map(|part| {
            (
                part.label.as_str(),
                part.value.as_str(),
                part.placeholder,
                part.line.as_str(),
            )
        })
        .collect();
    assert_eq!(values[0].0, "Under test");
    assert_eq!(values[0].1, "30.0 GiB");
    assert!(values[0].3.starts_with("of ") && values[0].3.ends_with(" free when it started"));
    assert_eq!(
        values[2],
        ("Pattern test", "Not started: taking the memory", true, "")
    );
    assert_eq!(
        values[3],
        (
            "Throughput",
            "Not started: taking the memory",
            true,
            "0 GiB moved so far"
        )
    );
    assert_eq!(values[4], ("Errors", "None", false, ""));
}

#[test]
fn the_memory_card_tells_the_pattern_the_throughput_and_the_system() {
    let (frame, map) = frames(Machine::Desktop, Kind::Memory);
    let progress = EventKind::MemoryProgress {
        bytes: 412 << 30,
        rate: 25 << 30,
        errors: 0,
        test: Some(engine::test::Pattern::STANDARD[4]),
        round: Some(1),
        swap_used_kib: Some(20 * 1024),
        swap_total_kib: Some(16 << 20),
        pressure: Some(0.0),
        available_kib: Some(27 << 20),
    };
    let running = state(
        &map,
        Kind::Memory,
        &[
            (0, EventKind::Started),
            (
                30,
                EventKind::MemoryTaken {
                    bytes: 30 << 30,
                    locked_bytes: 214_748_365,
                },
            ),
            (60, progress.clone()),
        ],
    );
    let card = memory_card(&frame, &input(&running, &Snapshot::default())).unwrap();
    assert_eq!(card.taking, None);
    let lines: Vec<(&str, &str)> = card
        .values
        .iter()
        .map(|part| (part.value.as_str(), part.line.as_str()))
        .collect();
    assert_eq!(lines[1].0, "0.2 GiB");
    assert_eq!(lines[2], ("5 of 8: Block sequential", "Round 2 of 4"));
    assert_eq!(lines[3], ("25.0 GiB/s", "412 GiB moved so far"));
    assert_eq!(
        lines[5],
        (
            "27.0 GiB available",
            "Swap 0.02 of 16.0 GiB in use · pressure None"
        )
    );
    // Processor and Memory runs all eight patterns.
    let both = state(
        &map,
        Kind::ProcessorAndMemory,
        &[
            (0, EventKind::Started),
            (
                30,
                EventKind::MemoryTaken {
                    bytes: 30 << 30,
                    locked_bytes: 0,
                },
            ),
            (60, progress),
        ],
    );
    let card = memory_card(&frame, &input(&both, &Snapshot::default())).unwrap();
    assert_eq!(card.values[2].value, "All eight, in turn");
    assert_eq!(card.values[2].line, "");
}

#[test]
fn a_stop_set_in_preferences_draws_the_bar_to_it() {
    let (frame, map) = frames_with(
        Machine::HybridLaptop,
        Kind::AllCores,
        TemperatureStop::On,
        Some(95.0),
    );
    let state = running(&map, Kind::AllCores);
    let laptop = snapshot(&frame, 93_000, 2_400_000, 2_400_000);
    let card = package_card(&frame, &map, &input(&state, &laptop));
    let bar = card.bar.unwrap();
    assert!((bar.fraction - 73.0 / 75.0).abs() < 1e-9);
    assert!(bar.warning);
    assert_eq!(bar.high, "Stop at 95°");
    assert_eq!(
        card.sentence.as_deref(),
        Some(concat!(
            "Limit 100.0 °C, reported by the processor. ",
            "The test stops at 95.0 °C, set in Preferences."
        ))
    );
    // Without a reported limit the user's stop still draws the bar.
    let (frame, map) = frames_with(
        Machine::Desktop,
        Kind::AllCores,
        TemperatureStop::On,
        Some(90.0),
    );
    let state = running(&map, Kind::AllCores);
    let snapshot = snapshot(&frame, 65_000, 3_800_000, 3_800_000);
    let card = package_card(&frame, &map, &input(&state, &snapshot));
    let bar = card.bar.unwrap();
    assert!((bar.fraction - 45.0 / 70.0).abs() < 1e-9);
    assert!(!bar.warning);
    assert_eq!(bar.high, "Stop at 90°");
    assert_eq!(
        card.sentence.as_deref(),
        Some("This processor reports no limit. The test stops at 90.0 °C, set in Preferences.")
    );
}

#[test]
fn with_the_stop_off_the_bar_runs_to_the_reported_limit() {
    let (frame, map) = frames_with(
        Machine::HybridLaptop,
        Kind::AllCores,
        TemperatureStop::Off,
        Some(95.0),
    );
    let state = running(&map, Kind::AllCores);
    let snapshot = snapshot(&frame, 60_000, 2_400_000, 2_400_000);
    let card = package_card(&frame, &map, &input(&state, &snapshot));
    let bar = card.bar.unwrap();
    assert!((bar.fraction - 0.5).abs() < 1e-9);
    assert_eq!(bar.high, "Limit 100°");
    assert_eq!(
        card.sentence.as_deref(),
        Some("Limit 100.0 °C, reported by the processor. The safety stop is off.")
    );
}

#[test]
fn the_locked_bytes_are_the_current_steps() {
    let (frame, map) = frames(Machine::Desktop, Kind::Memory);
    let snapshot = Snapshot::default();
    let taken = |locked_bytes| EventKind::MemoryTaken {
        bytes: 30 << 30,
        locked_bytes,
    };
    let mut events = vec![(0, EventKind::Started), (1, taken(1 << 30))];
    // More lines than the log keeps.
    for round in 0..=500 {
        events.push((
            2,
            EventKind::MemoryRound {
                first: round,
                last: round,
            },
        ));
    }
    let state = state(&map, Kind::Memory, &events);
    let card = memory_card(&frame, &input(&state, &snapshot)).unwrap();
    assert_eq!(card.values[1].value, "1.0 GiB");
    assert!(!card.values[1].placeholder);
}

#[test]
fn the_user_s_names_reach_the_package_card() {
    // Rule 5: the package sensor and the power sensor under the user's names.
    let (frame, map) = frames(Machine::Desktop, Kind::AllCores);
    let sensors = Machine::Desktop.snapshot().sensors;
    let id = frame.package[0].0.clone();
    let mut settings = crate::sensor_settings::SensorSettings::default();
    let target = settings.target(&sensors, &id, "Tctl").expect("a target");
    settings.rename(&target, "CPU");
    let named = frame.named(&settings);
    let state = running(&map, Kind::AllCores);
    let snapshot = snapshot(&named, 71_400, 3_700_000, 4_050_000);
    let card = package_card(&named, &map, &input(&state, &snapshot));
    assert_eq!(card.temperature.line, "CPU, now");
    let (frame, _) = frames(Machine::Workstation, Kind::AllCores);
    let (id, _, _) = frame.power.clone().expect("D's power sensor");
    let sensors = Machine::Workstation.snapshot().sensors;
    let target = settings
        .target(&sensors, &id, "Processors")
        .expect("a target");
    settings.rename(&target, "Wall");
    let (_, name, device) = frame.named(&settings).power.expect("the power sensor");
    assert_eq!((name.as_str(), device.as_str()), ("Wall", "Power meter"));
}

/// A's default pins and, with `derived`, its VRM current times its first core voltage.
fn desktop_sensors(derived: bool) -> engine::session::SensorChoice {
    let snapshot = Machine::Desktop.snapshot();
    let machine::derived::Offer::Available { currents, voltages } =
        machine::derived::offer(&snapshot.sensors, &snapshot.power)
    else {
        panic!("A offers derived power");
    };
    let mut pinned = crate::demo::pins::pins_of(Machine::Desktop, &snapshot);
    if derived {
        pinned.push(machine::derived::sensor_id());
    }
    engine::session::SensorChoice {
        pinned,
        derived: derived.then(|| machine::derived::Pair {
            current: currents[0].clone(),
            voltage: voltages[0].clone(),
        }),
    }
}

#[test]
fn a_offers_derived_power_until_it_is_set_up() {
    // ui.md 1992 to 2012, A without a pair: the sentence, then "Set Up Derived Power…".
    let (frame, map) = frames_sensed(
        Machine::Desktop,
        Kind::AllCores,
        TemperatureStop::Machine,
        None,
        desktop_sensors(false),
    );
    let state = running(&map, Kind::AllCores);
    let card = package_card(&frame, &map, &input(&state, &Snapshot::default()));
    assert_eq!(
        (
            card.power.value.as_str(),
            card.power.placeholder,
            card.power.tag.as_deref()
        ),
        ("Not measured", true, None)
    );
    assert_eq!(
        card.power.line,
        "This machine has no power sensor. A current and a voltage sensor of the board can give a derived value."
    );
    assert_eq!(
        card.power.button,
        Some(("Set Up Derived Power…".to_owned(), DERIVED_POWER_ACTION))
    );
    let graph = graph::GraphFrame::new(&frame, &map);
    assert_eq!(
        graph.panels[2].note.as_deref(),
        Some("Not measured: no power sensor, and no derived power set up")
    );
    assert_eq!(graph.derived, None);
}

#[test]
fn a_with_derived_power_and_pins() {
    let (frame, map) = frames_sensed(
        Machine::Desktop,
        Kind::AllCores,
        TemperatureStop::Machine,
        None,
        desktop_sensors(true),
    );
    let inputs = "CPU VRM Output Current (curr1) × CPU Core Voltage (in0)";
    let mut snapshot = snapshot(&frame, 80_000, 4_000_000, 4_100_000);
    snapshot.latest.insert(Line::Derived, 162_400_000);
    snapshot
        .statistics
        .insert(Line::Derived, statistic(&[150_000_000, 170_000_000]));
    // Live: the derived power now, tagged, with its inputs and "Change…".
    let state = running(&map, Kind::AllCores);
    let card = package_card(&frame, &map, &input(&state, &snapshot));
    assert_eq!(
        (card.power.value.as_str(), card.power.tag.as_deref()),
        ("162 W", Some("Derived"))
    );
    assert_eq!(card.power.line, inputs);
    assert_eq!(
        card.power.button,
        Some(("Change…".to_owned(), DERIVED_POWER_ACTION))
    );
    // The user's name for it comes first.
    let mut names = crate::sensor_settings::SensorSettings::default();
    names.set_derived(desktop_sensors(true).derived.expect("the pair"));
    let target = names
        .target(
            &Machine::Desktop.snapshot().sensors,
            &machine::derived::sensor_id(),
            "Derived power",
        )
        .expect("the derived power");
    names.rename(&target, "VRM power");
    let renamed = frame.named(&names);
    let card = package_card(&renamed, &map, &input(&state, &snapshot));
    assert_eq!(card.power.line, format!("VRM power: {inputs}"));
    // Without a value now: "No value right now".
    snapshot.latest.remove(&Line::Derived);
    let card = package_card(&frame, &map, &input(&state, &snapshot));
    assert_eq!(
        (card.power.value.as_str(), card.power.placeholder),
        ("No value right now", true)
    );
    // The pinned sensors card: the two pins, then the derived power.
    let Pinned::Card { rows, .. } = pinned(&frame, &input(&state, &snapshot), false) else {
        panic!("A has sensors");
    };
    let names: Vec<(&str, &str)> = rows
        .iter()
        .map(|row| (row.name.as_str(), row.device.as_str()))
        .collect();
    assert_eq!(
        names,
        [
            ("Water In", "Motherboard"),
            ("CPU VRM Temperature", "Motherboard"),
            ("Derived power", inputs),
        ]
    );
    assert!(
        rows.iter()
            .all(|row| row.placeholder && row.value == "No value right now")
    );
    // The graph: the derived power's panel and line, a panel per pin, and the caption.
    let graph = graph::GraphFrame::new(&frame, &map);
    let titles: Vec<&str> = graph
        .panels
        .iter()
        .map(|panel| panel.title.as_str())
        .collect();
    assert_eq!(
        titles,
        [
            "Temperature · Tctl",
            "Clock · mean, and highest (dashed)",
            "Power · derived",
            "Water In · Motherboard",
            "CPU VRM Temperature · Motherboard",
        ]
    );
    assert_eq!(graph.panels[2].lines[0].line, Line::Derived);
    assert_eq!(graph.panels[2].lines[0].name, "Derived power");
    assert!(graph.panels[3].pinned && !graph.panels[3].limited);
    assert!(
        graph::caption(&graph, false, &[]).starts_with(&format!("Derived power: {inputs}. ")),
        "{}",
        graph::caption(&graph, false, &[])
    );
}

#[test]
fn d_measures_its_power_and_offers_nothing() {
    let (frame, map) = frames(Machine::Workstation, Kind::AllCores);
    assert!(!frame.derivable && frame.derived.is_none());
    let mut snapshot = snapshot(&frame, 60_000, 3_000_000, 3_100_000);
    let (id, _, _) = frame.power.clone().expect("the power meter");
    snapshot
        .latest
        .insert(Line::Sensor(ChannelKind::Power, id), 118_000_000);
    let state = running(&map, Kind::AllCores);
    let card = package_card(&frame, &map, &input(&state, &snapshot));
    assert_eq!((card.power.tag, card.power.button), (None, None));
    assert_eq!(card.power.value, "118 W");
    let graph = graph::GraphFrame::new(&frame, &map);
    assert_eq!(graph.panels[2].title, "Power · Processors");
}

#[test]
fn e_has_no_power_to_offer() {
    let (frame, map) = frames(Machine::Virtual, Kind::AllCores);
    let state = running(&map, Kind::AllCores);
    let card = package_card(&frame, &map, &input(&state, &Snapshot::default()));
    assert_eq!(card.power.button, None);
    let graph = graph::GraphFrame::new(&frame, &map);
    assert_eq!(
        graph.panels[2].note.as_deref(),
        Some("Not measured on this machine")
    );
    assert_eq!(graph.panels.len(), 3);
}
