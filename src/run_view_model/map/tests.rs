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

//! The CPU map card from a run's state and samples, on the demo's machines.

use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

use engine::{
    sequence::OnFailure,
    state::{Layout, RunState, Setup, StepSetup},
    supervisor::{ErrorDetail, ErrorKind, EventKind, RunError, RunEvent, StopReason, Unit},
};

use super::*;
use crate::{demo::Machine, run::CpuLatest};

fn frame(machine: Machine) -> MapFrame {
    MapFrame::new(&machine.snapshot())
}

fn setup(frame: &MapFrame, kind: Kind, layout: Layout) -> Setup {
    let cpus: Vec<u32> = frame.layout.cells().map(|(_, cell)| cell.cpu).collect();
    let cores = frame
        .layout
        .cells()
        .map(|(core, cell)| (cell.cpu, core.core))
        .collect();
    Setup {
        steps: vec![StepSetup {
            kind,
            layout: Some(layout),
        }],
        on_failure: OnFailure::GoOn,
        cpus,
        cores,
    }
}

fn all_cores(frame: &MapFrame, events: &[EventKind]) -> RunState {
    let cpus = frame.layout.cells().map(|(_, cell)| cell.cpu).collect();
    run(
        setup(frame, Kind::AllCores, Layout::Selected { cpus }),
        events,
    )
}

fn run(setup: Setup, events: &[EventKind]) -> RunState {
    let mut state = RunState::new(setup);
    for (second, kind) in events.iter().enumerate() {
        state.apply(&RunEvent {
            generation: 1,
            at: Duration::from_secs(second as u64),
            kind: kind.clone(),
        });
    }
    state
}

fn view(frame: &MapFrame, state: &RunState, snapshot: &Snapshot, chosen: Value) -> MapView {
    map_view(
        frame,
        &MapInput {
            state,
            snapshot,
            ranks: None,
            chosen,
            unit: TemperatureUnit::Celsius,
        },
    )
}

#[test]
fn intel_processors_have_a_temperature_per_core_and_amd_ones_do_not() {
    for machine in [Machine::HybridLaptop, Machine::OlderLaptop] {
        let frame = frame(machine);
        let cores: BTreeSet<CoreRef> = frame.layout.cores().map(|core| core.core).collect();
        let sensed: BTreeSet<CoreRef> = frame.core_temperatures.keys().copied().collect();
        assert_eq!(sensed, cores, "{machine:?}");
    }
    for machine in [Machine::Desktop, Machine::Workstation, Machine::Virtual] {
        assert!(!frame(machine).has_core_temperatures(), "{machine:?}");
    }
}

#[test]
fn a_machine_without_clocks_offers_no_clock_and_shows_the_self_tests() {
    let virtual_machine = frame(Machine::Virtual);
    assert!(!virtual_machine.has_clock);
    assert_eq!(
        virtual_machine.choices(),
        [Value::Temperature, Value::SelfTests, Value::Load]
    );
    assert_eq!(virtual_machine.shown(Value::Clock), Value::SelfTests);
    let desktop = frame(Machine::Desktop);
    assert!(desktop.has_clock);
    assert_eq!(desktop.choices().first(), Some(&Value::Clock));
    assert_eq!(desktop.shown(Value::Clock), Value::Clock);
}

#[test]
fn a_running_test_shows_every_cpu_with_its_clock() {
    let frame = frame(Machine::Desktop);
    let state = all_cores(&frame, &[EventKind::Started]);
    let snapshot = Snapshot {
        cpus: BTreeMap::from([(
            0,
            CpuLatest {
                clock_khz: Some(4_312_000),
                load: Some(1.0),
            },
        )]),
        ..Snapshot::default()
    };
    let map = view(&frame, &state, &snapshot, Value::Clock);
    assert_eq!(map.heading, "Logical CPUs");
    assert_eq!(map.caption, "32 logical CPUs on 16 cores · clock in GHz");
    assert_eq!(map.switch, Some(Value::Clock));
    assert_eq!(map.cells.len(), 32);
    assert!(
        map.cells
            .values()
            .all(|cell| cell.state == CpuState::Running)
    );
    assert_eq!(map.cells[&0].value, "4.31");
    assert_eq!(map.cells[&1].value, "");
    assert_eq!(map.legend, [CpuState::Running]);
    assert_eq!(map.note, None);
    assert!(map.cores.values().all(|core| core.temperature.is_none()));
}

#[test]
fn load_is_full_on_a_tested_cpu_and_measured_elsewhere() {
    let frame = frame(Machine::Desktop);
    let snapshot = Snapshot {
        cpus: BTreeMap::from([(
            0,
            CpuLatest {
                clock_khz: None,
                load: Some(0.123),
            },
        )]),
        ..Snapshot::default()
    };
    let idle = all_cores(&frame, &[]);
    let preparing = view(&frame, &idle, &snapshot, Value::Load);
    assert_eq!(preparing.cells[&0].value, "12 %");
    let running = all_cores(&frame, &[EventKind::Started]);
    assert_eq!(
        view(&frame, &running, &snapshot, Value::Load).cells[&0].value,
        "100 %"
    );
}

#[test]
fn a_failed_cpu_joins_the_legend_after_the_running_ones() {
    let frame = frame(Machine::Desktop);
    let state = all_cores(
        &frame,
        &[
            EventKind::Started,
            EventKind::Error(RunError {
                kind: ErrorKind::WrongResult,
                unit: Unit::Cpu(3),
                detail: ErrorDetail::None,
                output: None,
                temperature: None,
                clock_khz: None,
            }),
        ],
    );
    let map = view(&frame, &state, &Snapshot::default(), Value::SelfTests);
    assert_eq!(map.cells[&3].state, CpuState::Failed);
    assert_eq!(map.legend, [CpuState::Running, CpuState::Failed]);
}

#[test]
fn a_finished_run_tells_its_values_are_from_the_end() {
    let frame = frame(Machine::Desktop);
    let state = all_cores(
        &frame,
        &[
            EventKind::Started,
            EventKind::Stopping(StopReason::User),
            EventKind::Finished,
        ],
    );
    let map = view(&frame, &state, &Snapshot::default(), Value::Load);
    assert_eq!(
        map.caption,
        "32 logical CPUs on 16 cores · utilisation, at the end"
    );
    assert!(
        map.cells
            .values()
            .all(|cell| cell.state == CpuState::NoErrorsBeforeStop && cell.value == "100 %")
    );
}

#[test]
fn the_memory_test_names_the_processor_hides_the_switch_and_adds_its_note() {
    let frame = frame(Machine::Desktop);
    let state = run(
        setup(
            &frame,
            Kind::Memory,
            Layout::Memory {
                threads: 16,
                rounds: Some(1),
                patterns: Vec::new(),
            },
        ),
        &[EventKind::Started],
    );
    let map = view(&frame, &state, &Snapshot::default(), Value::SelfTests);
    assert_eq!(map.heading, "Processor");
    assert_eq!(map.caption, "32 logical CPUs on 16 cores");
    assert_eq!(map.switch, None);
    assert_eq!(
        map.note.as_deref(),
        Some("The memory test uses 16 threads; its result is not per CPU.")
    );
    assert!(map.cells.values().all(|cell| cell.value.is_empty()));
}

#[test]
fn the_temperature_goes_to_the_core_header() {
    let frame = frame(Machine::OlderLaptop);
    let state = all_cores(&frame, &[EventKind::Started]);
    let (core, sensor) = frame.core_temperatures.first_key_value().unwrap();
    let snapshot = Snapshot {
        latest: BTreeMap::from([(
            Line::Sensor(ChannelKind::Temperature, sensor.clone()),
            56_400,
        )]),
        ..Snapshot::default()
    };
    let map = view(&frame, &state, &snapshot, Value::Temperature);
    assert!(
        map.caption.ends_with("· temperature per core"),
        "{}",
        map.caption
    );
    assert_eq!(map.cores[core].temperature.as_deref(), Some("56°"));
    assert!(map.cells.values().all(|cell| cell.value.is_empty()));
    let clock = view(&frame, &state, &snapshot, Value::Clock);
    assert_eq!(clock.cores[core].temperature, None);
}

#[test]
fn the_ranks_go_to_the_core_header() {
    let frame = frame(Machine::Desktop);
    let state = all_cores(&frame, &[EventKind::Started]);
    let first = frame.layout.cores().next().unwrap().core;
    let ranks = BTreeMap::from([(first, 236)]);
    let map = map_view(
        &frame,
        &MapInput {
            state: &state,
            snapshot: &Snapshot::default(),
            ranks: Some(&ranks),
            chosen: Value::Clock,
            unit: TemperatureUnit::Celsius,
        },
    );
    assert_eq!(map.cores[&first].rank.as_deref(), Some("236"));
    // One rank in its group: no best and no second best.
    assert_eq!(map.cores[&first].mark, None);
    assert!(
        map.cores
            .iter()
            .filter(|(core, _)| **core != first)
            .all(|(_, view)| view.rank.is_none())
    );
    // No mark drawn, so no note to explain one.
    assert_eq!(map.note, None);
}

#[test]
fn the_best_and_second_best_cores_of_a_group_are_marked() {
    let frame = frame(Machine::Desktop);
    let state = all_cores(&frame, &[EventKind::Started]);
    let group: Vec<CoreRef> = frame.layout.packages[0].groups[0]
        .cores
        .iter()
        .map(|core| core.core)
        .collect();
    // Two cores share the best rank, one has the second, the rest are lower.
    let mut ranks: BTreeMap<CoreRef, u32> = group.iter().map(|core| (*core, 166)).collect();
    ranks.insert(group[0], 236);
    ranks.insert(group[3], 236);
    ranks.insert(group[5], 231);
    let map = map_view(
        &frame,
        &MapInput {
            state: &state,
            snapshot: &Snapshot::default(),
            ranks: Some(&ranks),
            chosen: Value::Clock,
            unit: TemperatureUnit::Celsius,
        },
    );
    let mark = |index: usize| map.cores[&group[index]].mark;
    assert_eq!(mark(0), Some(RankMark::Best));
    assert_eq!(mark(3), Some(RankMark::Best));
    assert_eq!(mark(5), Some(RankMark::Second));
    assert_eq!(mark(1), None);
    assert_eq!(
        map.cores[&group[0]].tooltip,
        "Core 0, preference 236, the best of its cache group"
    );
    assert_eq!(map.note, Some(words::rank_note()));
}

fn run_at(setup: Setup, events: &[(u64, EventKind)]) -> RunState {
    let mut state = RunState::new(setup);
    for (second, kind) in events {
        state.apply(&RunEvent {
            generation: 1,
            at: Duration::from_secs(*second),
            kind: kind.clone(),
        });
    }
    state
}

fn states(map: &MapView, cpus: &[u32]) -> Vec<CpuState> {
    cpus.iter().map(|cpu| map.cells[cpu].state).collect()
}

#[test]
fn a_remembered_temperature_falls_back_where_no_core_has_one() {
    for (machine, shown, suffix) in [
        (Machine::Desktop, Value::Clock, "· clock in GHz"),
        (Machine::Virtual, Value::SelfTests, "· self-tests completed"),
    ] {
        let frame = frame(machine);
        assert_eq!(frame.shown(Value::Temperature), shown, "{machine:?}");
        let state = all_cores(&frame, &[EventKind::Started]);
        let map = view(&frame, &state, &Snapshot::default(), Value::Temperature);
        assert_eq!(map.switch, Some(shown), "{machine:?}");
        assert!(map.caption.ends_with(suffix), "{}", map.caption);
    }
    let laptop = frame(Machine::HybridLaptop);
    assert_eq!(laptop.shown(Value::Temperature), Value::Temperature);
}

#[test]
fn the_small_form_tells_the_core_temperature_in_each_cell() {
    let mut frame = MapFrame::synthetic(2, 16);
    assert!(frame.layout.small);
    let core = CoreRef {
        package: 0,
        core: 0,
    };
    let sensor = SensorId {
        driver: "coretemp".to_owned(),
        device: "/sys/devices/platform/coretemp.0".to_owned(),
        channel: "temp2".to_owned(),
    };
    frame.core_temperatures.insert(core, sensor.clone());
    let state = all_cores(&frame, &[EventKind::Started]);
    let snapshot = Snapshot {
        latest: BTreeMap::from([(Line::Sensor(ChannelKind::Temperature, sensor), 56_400)]),
        ..Snapshot::default()
    };
    let map = view(&frame, &state, &snapshot, Value::Temperature);
    assert_eq!(
        map.cells[&0].tooltip,
        "CPU 0 · Core 0, first thread · Running · 56.4 °C"
    );
    assert_eq!(
        map.cells[&32].tooltip,
        "CPU 32 · Core 0, second thread · Running · 56.4 °C"
    );
    assert_eq!(
        map.cells[&1].tooltip,
        "CPU 1 · Core 1, first thread · Running"
    );
    // With another value shown, or in the large form, the tooltip names no temperature.
    let clock = view(&frame, &state, &snapshot, Value::Clock);
    assert_eq!(
        clock.cells[&0].tooltip,
        "CPU 0 · Core 0, first thread · Running"
    );
}

/// Core by Core on A, one thread per core, core 3 skipped, one round.
fn core_by_core(frame: &MapFrame) -> Setup {
    let turns = frame
        .layout
        .cores()
        .filter(|core| core.core.core != 3)
        .map(|core| engine::plan::Turn {
            core: core.core,
            cpus: vec![core.cells[0].cpu],
        })
        .collect();
    setup(
        frame,
        Kind::CoreByCore,
        Layout::CoreByCore {
            turns,
            skipped: BTreeSet::from([3, 19]),
            rounds: Some(1),
        },
    )
}

fn turn_ended(core: u32) -> EventKind {
    EventKind::TurnEnded {
        round: 0,
        core: CoreRef { package: 0, core },
        cpus: vec![core],
        completed: true,
        load: None,
    }
}

fn turn(core: u32) -> EventKind {
    EventKind::TurnStarted {
        round: 0,
        core: CoreRef { package: 0, core },
        cpus: vec![core],
    }
}

#[test]
fn a_core_s_tooltip_counts_its_pauses_under_a_load_pattern() {
    let frame = frame(Machine::Desktop);
    let paused = |core, pauses| EventKind::TurnEnded {
        round: 0,
        core: CoreRef { package: 0, core },
        cpus: vec![core],
        completed: true,
        load: Some(engine::supervisor::LoadIdle {
            pattern: engine::test::LoadPattern::LoadAndIdle,
            pauses,
        }),
    };
    let live = run_at(
        core_by_core(&frame),
        &[
            (0, EventKind::Started),
            (0, turn(0)),
            (180, paused(0, 16)),
            (180, turn(1)),
            (360, paused(1, 1)),
            (360, turn(2)),
        ],
    );
    let map = view(&frame, &live, &Snapshot::default(), Value::Clock);
    let core = |core| &map.cores[&CoreRef { package: 0, core }].tooltip;
    assert_eq!(core(0), "Core 0, Load and Idle · 16 pauses");
    assert_eq!(core(1), "Core 1, Load and Idle · 1 pause");
    // The core whose turn runs has no count yet.
    assert_eq!(core(2), "Core 2");
    assert_eq!(
        map.note.as_deref(),
        Some(crate::words::run::map::pauses_note().as_str())
    );
    // Steady: no count and no note.
    let steady = run_at(
        core_by_core(&frame),
        &[(0, EventKind::Started), (0, turn(0)), (180, turn_ended(0))],
    );
    let map = view(&frame, &steady, &Snapshot::default(), Value::Clock);
    assert_eq!(
        map.cores[&CoreRef {
            package: 0,
            core: 0
        }]
            .tooltip,
        "Core 0"
    );
    assert_eq!(map.note, None);
}

#[test]
fn core_by_core_shows_each_core_by_its_turns() {
    let frame = frame(Machine::Desktop);
    let live = run_at(
        core_by_core(&frame),
        &[
            (0, EventKind::Started),
            (0, turn(0)),
            (180, turn_ended(0)),
            (180, turn(1)),
        ],
    );
    let map = view(&frame, &live, &Snapshot::default(), Value::Clock);
    // CPU 0 had its turn, CPU 1 has it, CPU 2 waits, core 3 is skipped, the second threads are
    // not part of the test.
    assert_eq!(
        states(&map, &[0, 1, 2, 3, 16, 19]),
        [
            CpuState::Passed,
            CpuState::Running,
            CpuState::Waiting,
            CpuState::Skipped,
            CpuState::NotPartOfTest,
            CpuState::Skipped,
        ]
    );
    assert_eq!(
        map.legend,
        [
            CpuState::Waiting,
            CpuState::Running,
            CpuState::Passed,
            CpuState::Skipped,
            CpuState::NotPartOfTest,
        ]
    );
    assert_eq!(map.cells[&1].value, "");
    assert_eq!(
        view(&frame, &live, &Snapshot::default(), Value::Load).cells[&1].value,
        "100 %"
    );
    // Stopped: the cores without a turn were not tested.
    let stopped = run_at(
        core_by_core(&frame),
        &[
            (0, EventKind::Started),
            (0, turn(0)),
            (180, turn_ended(0)),
            (180, turn(1)),
            (200, EventKind::Stopping(StopReason::User)),
            (202, EventKind::Finished),
        ],
    );
    let map = view(&frame, &stopped, &Snapshot::default(), Value::Clock);
    assert_eq!(
        states(&map, &[0, 2, 3, 16]),
        [
            CpuState::Passed,
            CpuState::NotYetTested,
            CpuState::Skipped,
            CpuState::NotPartOfTest,
        ]
    );
    assert_eq!(map.legend.last(), Some(&CpuState::NotPartOfTest));
    assert!(map.legend.contains(&CpuState::NotYetTested));
}

#[test]
fn the_other_tests_of_the_processor_leave_out_the_cpus_not_selected() {
    let frame = frame(Machine::Desktop);
    let selected: BTreeSet<u32> = (0..8).collect();
    for kind in [
        Kind::AllCores,
        Kind::ProcessorDiagnostic,
        Kind::Cooling,
        Kind::ProcessorAndMemory,
    ] {
        let layout = || Layout::Selected {
            cpus: selected.clone(),
        };
        // Processor and Memory runs once it has taken its memory.
        let mut started = vec![(0, EventKind::Started)];
        if kind == Kind::ProcessorAndMemory {
            started.push((
                1,
                EventKind::MemoryTaken {
                    bytes: 1 << 34,
                    locked_bytes: 0,
                },
            ));
        }
        let live = run_at(setup(&frame, kind, layout()), &started);
        let map = view(&frame, &live, &Snapshot::default(), Value::Clock);
        assert_eq!(
            states(&map, &[0, 8]),
            [CpuState::Running, CpuState::NotSelected],
            "{kind:?}"
        );
        assert_eq!(map.legend, [CpuState::Running, CpuState::NotSelected]);
        // Completed: each unit passed; Processor Diagnostic's unit is the diagnostic.
        let units: Vec<Unit> = if kind == Kind::ProcessorDiagnostic {
            vec![Unit::Diagnostic]
        } else {
            selected.iter().map(|cpu| Unit::Cpu(*cpu)).collect()
        };
        let mut events = started.clone();
        events.extend(units.into_iter().map(|unit| {
            (
                60,
                EventKind::Ended {
                    unit,
                    result: engine::supervisor::UnitResult::Passed,
                },
            )
        }));
        events.push((60, EventKind::Finished));
        let completed = run_at(setup(&frame, kind, layout()), &events);
        let map = view(&frame, &completed, &Snapshot::default(), Value::Clock);
        assert_eq!(
            states(&map, &[0, 8]),
            [CpuState::Passed, CpuState::NotSelected],
            "{kind:?}"
        );
        assert_eq!(map.legend, [CpuState::Passed, CpuState::NotSelected]);
    }
    // Processor and Memory while it takes its memory: the chosen CPUs wait.
    let preparing = run_at(
        setup(
            &frame,
            Kind::ProcessorAndMemory,
            Layout::Selected {
                cpus: selected.clone(),
            },
        ),
        &[
            (0, EventKind::Started),
            (
                1,
                EventKind::MemoryPreparing {
                    bytes: 1 << 30,
                    target_bytes: 1 << 34,
                },
            ),
        ],
    );
    let map = view(&frame, &preparing, &Snapshot::default(), Value::Load);
    assert_eq!(
        states(&map, &[0, 8]),
        [CpuState::Waiting, CpuState::NotSelected]
    );
    assert_eq!(map.legend, [CpuState::Waiting, CpuState::NotSelected]);
}

#[test]
fn self_tests_count_per_cpu_and_tell_the_last_one() {
    let frame = frame(Machine::Desktop);
    let verified = |cpu| EventKind::Verified {
        unit: Unit::Cpu(cpu),
    };
    let state = run_at(
        setup(
            &frame,
            Kind::AllCores,
            Layout::Selected {
                cpus: frame.layout.cells().map(|(_, cell)| cell.cpu).collect(),
            },
        ),
        &[
            (0, EventKind::Started),
            (1, verified(0)),
            (2, verified(0)),
            (5, verified(1)),
        ],
    );
    let snapshot = Snapshot {
        cpus: BTreeMap::from([(
            0,
            CpuLatest {
                clock_khz: Some(2_810_000),
                load: Some(1.0),
            },
        )]),
        ..Snapshot::default()
    };
    let map = view(&frame, &state, &snapshot, Value::SelfTests);
    assert_eq!(
        map.caption,
        "32 logical CPUs on 16 cores · self-tests completed"
    );
    assert_eq!(map.cells[&0].value, "2");
    assert_eq!(map.cells[&1].value, "1");
    assert_eq!(map.cells[&2].value, "");
    assert_eq!(
        map.cells[&0].tooltip,
        "CPU 0 · Core 0, first thread · Running · 2.81 GHz · 2 self-tests · last 3 s ago"
    );
    // Load names the load in the tooltip too.
    let load = view(&frame, &state, &snapshot, Value::Load);
    assert_eq!(
        load.cells[&0].tooltip,
        "CPU 0 · Core 0, first thread · Running · 2.81 GHz · load 100 % · 2 self-tests · last 3 s ago"
    );
}

#[test]
fn a_machine_without_clocks_names_no_clock() {
    let frame = frame(Machine::Virtual);
    let state = all_cores(&frame, &[EventKind::Started]);
    let snapshot = Snapshot {
        cpus: BTreeMap::from([(
            0,
            CpuLatest {
                clock_khz: Some(2_000_000),
                load: None,
            },
        )]),
        ..Snapshot::default()
    };
    let map = view(&frame, &state, &snapshot, Value::Clock);
    assert_eq!(map.switch, Some(Value::SelfTests));
    assert_eq!(map.cells[&0].tooltip, "CPU 0 · Core 0 · Running");
}
