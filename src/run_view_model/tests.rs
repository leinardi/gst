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

//! The header, the verdict card and the steps strip of a run, from its events.

use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

use engine::{
    plan::Turn,
    sequence::OnFailure,
    state::{ERROR_CAP, Layout, Setup, StepSetup},
    supervisor::{Abort, ErrorDetail, ErrorKind, EventKind, RunError, RunEvent, StopReason, Unit},
    test::{CoreRef, Kind},
};
use jiff::{Timestamp, tz::TimeZone};

use super::*;
use crate::run::StepOutline;

/// The run's start, in milliseconds since the Unix epoch.
const STARTED: u64 = 1_796_116_500_000;

fn secs(secs: u64) -> Duration {
    Duration::from_secs(secs)
}

fn setup(kinds: &[Kind]) -> Setup {
    Setup {
        steps: kinds
            .iter()
            .map(|kind| StepSetup {
                kind: *kind,
                layout: Some(Layout::Selected {
                    cpus: BTreeSet::from([0, 1]),
                }),
            })
            .collect(),
        on_failure: OnFailure::GoOn,
        cpus: vec![0, 1],
        cores: BTreeMap::new(),
    }
}

fn outline(steps: &[(&str, Option<Duration>)]) -> Outline {
    Outline {
        steps: steps
            .iter()
            .map(|(title, expected)| StepOutline {
                build: None,
                silence: None,
                kind: Kind::AllCores,
                title: (*title).to_owned(),
                summary: "1 hour".to_owned(),
                expected: *expected,
                until_stopped: expected.is_none(),
                cooling_maximum: None,
                ranks: None,
                memory_bytes: None,
            })
            .collect(),
        sequence: steps.len() > 1,
        started_unix_ms: STARTED,
        request: None,
        map: None,
        cards: None,
        graph: None,
        result: None,
        sensors: None,
    }
}

fn event(generation: u64, at: Duration, kind: EventKind) -> RunEvent {
    RunEvent {
        generation,
        at,
        kind,
    }
}

fn error(at: Duration, cpu: u32) -> RunEvent {
    error_in(1, at, cpu)
}

fn error_in(generation: u64, at: Duration, cpu: u32) -> RunEvent {
    event(
        generation,
        at,
        EventKind::Error(RunError {
            kind: ErrorKind::WrongResult,
            unit: Unit::Cpu(cpu),
            detail: ErrorDetail::None,
            output: None,
            temperature: None,
            clock_khz: None,
        }),
    )
}

fn state(kinds: &[Kind], events: &[RunEvent]) -> RunState {
    let mut state = RunState::new(setup(kinds));
    for event in events {
        state.apply(event);
    }
    state
}

fn now() -> ZonedDateTime {
    let millis = i64::try_from(STARTED).unwrap() + 3_600_000;
    Timestamp::from_millisecond(millis)
        .unwrap()
        .to_zoned_datetime(TimeZone::UTC)
}

#[test]
fn a_running_test_shows_its_pill_its_sentence_and_what_is_left() {
    let running = state(&[Kind::AllCores], &[event(1, secs(0), EventKind::Started)]);
    let one_hour = outline(&[("All Cores", Some(secs(3600)))]);
    let header = header("All Cores", &running, &one_hour, secs(60)).unwrap();
    assert_eq!(header.caption, "1 hour");
    assert_eq!(header.pill.0, "Running");
    assert_eq!(
        (header.pill.1, header.pill.2),
        (Glyph::Triangle, Tone::Accent)
    );
    assert_eq!(header.sentence, "No errors so far.");
    assert_eq!(header.elapsed, "1 min elapsed");
    assert_eq!(header.remaining, "59 min left");
    assert!((header.fraction.unwrap() - 1.0 / 60.0).abs() < 1e-9);
    assert_eq!(header.action, Action::Stop);
}

#[test]
fn an_error_fails_the_run_that_goes_on() {
    let failing = state(
        &[Kind::AllCores],
        &[event(1, secs(0), EventKind::Started), error(secs(30), 1)],
    );
    let header = header(
        "All Cores",
        &failing,
        &outline(&[("All Cores", Some(secs(3600)))]),
        secs(60),
    )
    .unwrap();
    assert_eq!(header.pill.0, "Failed · Still Testing");
    assert_eq!(
        header.sentence,
        "1 error on 1 core. The run is failed; the test goes on to find every failing core."
    );
}

#[test]
fn a_run_until_stopped_has_no_bar() {
    let running = state(&[Kind::AllCores], &[event(1, secs(0), EventKind::Started)]);
    let header = header(
        "All Cores",
        &running,
        &outline(&[("All Cores", None)]),
        secs(5),
    )
    .unwrap();
    assert_eq!(header.remaining, "Runs until stopped");
    assert_eq!(header.fraction, None);
}

#[test]
fn stopping_freezes_the_time_and_shows_the_spinner() {
    let stopping = state(
        &[Kind::AllCores],
        &[
            event(1, secs(0), EventKind::Started),
            event(1, secs(120), EventKind::Stopping(StopReason::User)),
        ],
    );
    assert_eq!(elapsed(&stopping, secs(125)), secs(120));
    let header = header(
        "All Cores",
        &stopping,
        &outline(&[("All Cores", Some(secs(3600)))]),
        secs(120),
    )
    .unwrap();
    assert_eq!(header.pill.0, "Stopping");
    assert_eq!(header.action, Action::Stopping);
}

#[test]
fn a_stopped_run_has_its_verdict_and_no_header() {
    let stopped = state(
        &[Kind::AllCores],
        &[
            event(1, secs(0), EventKind::Started),
            event(1, secs(120), EventKind::Stopping(StopReason::User)),
            event(1, secs(122), EventKind::Finished),
        ],
    );
    let one_hour = outline(&[("All Cores", Some(secs(3600)))]);
    assert_eq!(header("All Cores", &stopped, &one_hour, secs(122)), None);
    let card = verdict_card(
        "All Cores",
        &stopped,
        &one_hour,
        TemperatureUnit::Celsius,
        &now(),
    )
    .unwrap();
    assert_eq!(card.title, "Stopped");
    assert_eq!(card.badge, (Glyph::Square, Tone::Neutral));
    assert_eq!(card.sentence, "Stopped after 2 min 02 s, no errors so far.");
    assert_eq!(card.note, "Not a pass: the test did not complete.");
    assert!(
        card.caption.starts_with("All Cores · 1 hour · "),
        "{}",
        card.caption
    );
    assert!(
        card.caption.ends_with(" · ran 2 min 02 s"),
        "{}",
        card.caption
    );
}

#[test]
fn a_sequence_names_its_step_and_shows_the_strip() {
    let kinds = [Kind::AllCores, Kind::Memory];
    let running = state(&kinds, &[event(1, secs(0), EventKind::Started)]);
    let two = outline(&[("All Cores", Some(secs(600))), ("Memory", Some(secs(600)))]);
    let header = header("Quick Check", &running, &two, secs(60)).unwrap();
    assert_eq!(header.caption, "Step 1 of 2: All Cores");
    assert_eq!(header.remaining, "19 min left");
    let pills = step_pills(&running, &two);
    assert_eq!(pills.len(), 2);
    assert_eq!(pills[0].label, "1 · All Cores");
    assert_eq!(
        (
            pills[0].look.glyph,
            pills[0].look.tone,
            pills[0].look.current
        ),
        (Glyph::Triangle, Tone::Accent, true)
    );
    assert_eq!(pills[1].label, "2 · Memory");
    assert_eq!(
        (pills[1].look.glyph, pills[1].look.current),
        (Glyph::Ring, false)
    );
    assert_eq!(pills[1].tooltip, "1 hour");
}

#[test]
fn a_run_of_one_step_has_no_strip() {
    let running = state(&[Kind::AllCores], &[event(1, secs(0), EventKind::Started)]);
    assert_eq!(
        step_pills(&running, &outline(&[("All Cores", Some(secs(60)))])),
        [] as [crate::run_view_model::StepPill; 0]
    );
}

const GIB: u64 = 1 << 30;

/// A run of `steps`, its events applied.
fn run_of(steps: Vec<StepSetup>, events: &[RunEvent]) -> RunState {
    let mut state = RunState::new(Setup {
        steps,
        on_failure: OnFailure::GoOn,
        cpus: (0..32).collect(),
        cores: BTreeMap::new(),
    });
    for event in events {
        state.apply(event);
    }
    state
}

fn all_cores() -> StepSetup {
    StepSetup {
        kind: Kind::AllCores,
        layout: Some(Layout::Selected {
            cpus: BTreeSet::from([0, 1]),
        }),
    }
}

fn memory(rounds: Option<u64>) -> StepSetup {
    StepSetup {
        kind: Kind::Memory,
        layout: Some(Layout::Memory {
            threads: 2,
            rounds,
            patterns: Vec::new(),
        }),
    }
}

fn core(number: u32) -> CoreRef {
    CoreRef {
        package: 0,
        core: number,
    }
}

/// Core by Core over 16 cores, `rounds` of them.
fn core_by_core(rounds: Option<u64>) -> StepSetup {
    StepSetup {
        kind: Kind::CoreByCore,
        layout: Some(Layout::CoreByCore {
            turns: (0..16)
                .map(|number| Turn {
                    core: core(number),
                    cpus: vec![number, number + 16],
                })
                .collect(),
            skipped: BTreeSet::new(),
            rounds,
        }),
    }
}

fn turn(at: Duration, round: u64, number: u32) -> RunEvent {
    event(
        1,
        at,
        EventKind::TurnStarted {
            round,
            core: core(number),
            cpus: vec![number, number + 16],
        },
    )
}

fn progress(at: Duration, round: u64) -> RunEvent {
    event(
        1,
        at,
        EventKind::MemoryProgress {
            bytes: GIB,
            rate: GIB,
            errors: 0,
            test: None,
            round: Some(round),
            swap_used_kib: None,
            swap_total_kib: None,
            pressure: None,
            available_kib: None,
        },
    )
}

#[test]
fn preparing_tells_the_memory_taken_of_the_memory_to_take() {
    let preparing = run_of(
        vec![memory(Some(4))],
        &[
            event(1, secs(0), EventKind::Started),
            event(
                1,
                secs(2),
                EventKind::MemoryPreparing {
                    bytes: 15 * GIB,
                    target_bytes: 30 * GIB,
                },
            ),
        ],
    );
    let header = header(
        "Memory",
        &preparing,
        &outline(&[("Memory", Some(secs(600)))]),
        secs(2),
    )
    .unwrap();
    assert_eq!(header.pill.0, "Preparing");
    assert_eq!(
        (header.pill.1, header.pill.2),
        (Glyph::Clock, Tone::Neutral)
    );
    assert_eq!(
        header.sentence,
        "Taking 30.0 GiB of memory from the system, in steps: 15.0 GiB so far."
    );
}

#[test]
fn a_memory_round_and_a_core_by_core_turn_say_where_the_run_is() {
    let rounds = run_of(
        vec![memory(Some(4))],
        &[
            event(1, secs(0), EventKind::Started),
            event(
                1,
                secs(5),
                EventKind::MemoryTaken {
                    bytes: GIB,
                    locked_bytes: GIB,
                },
            ),
            progress(secs(60), 1),
        ],
    );
    let ten_minutes = outline(&[("Memory", Some(secs(600)))]);
    assert_eq!(
        header("Memory", &rounds, &ten_minutes, secs(60))
            .unwrap()
            .remaining,
        "Round 2 of 4 · 9 min left"
    );
    let mut turns = vec![event(1, secs(0), EventKind::Started)];
    turns.extend((0..10).map(|number| turn(secs(u64::from(number)), 1, number)));
    let turning = run_of(vec![core_by_core(Some(3))], &turns);
    assert_eq!(
        header("Core by Core", &turning, &ten_minutes, secs(60))
            .unwrap()
            .remaining,
        "Core 9 · 10 of 16 cores · round 2 of 3 · 9 min left"
    );
    let one_round = run_of(
        vec![core_by_core(Some(1))],
        &[event(1, secs(0), EventKind::Started), turn(secs(1), 0, 0)],
    );
    assert_eq!(
        header("Core by Core", &one_round, &ten_minutes, secs(60))
            .unwrap()
            .remaining,
        "Core 0 · 1 of 16 cores · 9 min left"
    );
}

#[test]
fn a_cooling_test_ends_when_settled_and_fills_its_bar_against_its_maximum() {
    let cooling = run_of(
        vec![StepSetup {
            kind: Kind::Cooling,
            layout: Some(Layout::Selected {
                cpus: BTreeSet::from([0, 1]),
            }),
        }],
        &[event(1, secs(0), EventKind::Started)],
    );
    let mut thirty = outline(&[("Cooling", Some(secs(1800)))]);
    thirty.steps[0].kind = Kind::Cooling;
    thirty.steps[0].cooling_maximum = Some(secs(1800));
    let header = header("Cooling", &cooling, &thirty, secs(450)).unwrap();
    assert_eq!(header.remaining, "Ends when settled, at most 30 min");
    assert!((header.fraction.unwrap() - 0.25).abs() < 1e-9);
    assert_eq!(
        header.sentence,
        "Waiting for the temperatures to settle. The slowest sensor is still rising. No errors so far."
    );
}

/// The verdict card of `state`, a run of All Cores for an hour.
fn card(state: &RunState) -> VerdictCard {
    verdict_card(
        "All Cores",
        state,
        &outline(&[("All Cores", Some(secs(3600)))]),
        TemperatureUnit::Celsius,
        &now(),
    )
    .unwrap()
}

#[test]
fn a_failed_run_names_its_cores_and_their_first_kind() {
    let failed = run_of(
        vec![all_cores()],
        &[
            event(1, secs(0), EventKind::Started),
            error(secs(10), 3),
            error(secs(20), 5),
            event(1, secs(3600), EventKind::Finished),
        ],
    );
    let card = card(&failed);
    assert_eq!(card.title, "Failed");
    assert_eq!(card.badge, (Glyph::Cross, Tone::Error));
    assert_eq!(
        card.sentence,
        "2 errors on 2 cores: core 3 (wrong result), core 5 (wrong result)."
    );
    assert_eq!(
        card.note,
        "A run that has found an error is failed, whatever happens after it."
    );
}

#[test]
fn an_aborted_run_says_why_and_that_it_is_no_hardware_fault() {
    let aborted = run_of(
        vec![all_cores()],
        &[
            event(1, secs(0), EventKind::Started),
            event(1, secs(30), EventKind::Aborted(Abort::NotStarted)),
            event(1, secs(31), EventKind::Finished),
        ],
    );
    let card = card(&aborted);
    assert!(card.title.starts_with("Aborted: "), "{}", card.title);
    assert_eq!(card.badge, (Glyph::Exclamation, Tone::Warning));
    assert_eq!(card.note, "Not a hardware fault: the test could not go on.");
}

#[test]
fn an_interrupted_run_says_where_it_was() {
    let mut events = vec![event(1, secs(0), EventKind::Started)];
    events.push(turn(secs(7860), 0, 7));
    events.push(event(1, secs(7860 + 160), EventKind::Interrupted));
    let interrupted = run_of(vec![core_by_core(Some(1))], &events);
    let card = card(&interrupted);
    assert_eq!(card.title, "Interrupted");
    assert_eq!(card.badge, (Glyph::BrokenLine, Tone::Warning));
    assert_eq!(
        card.sentence,
        "The machine froze or restarted 2 h 14 min into the run, during Core by Core, Core 7 (CPUs 7 and 23), 2 min 40 s into its turn."
    );
}

#[test]
fn the_strip_marks_errors_skipped_steps_the_current_step_and_the_passed_ones() {
    let skipped = StepSetup {
        kind: Kind::ProcessorDiagnostic,
        layout: None,
    };
    let steps = vec![all_cores(), skipped, all_cores()];
    let three = outline(&[
        ("All Cores", Some(secs(600))),
        ("Processor Diagnostic", Some(secs(600))),
        ("All Cores", Some(secs(600))),
    ]);
    let mut events = vec![
        event(1, secs(0), EventKind::Started),
        error(secs(10), 1),
        event(1, secs(600), EventKind::Finished),
        event(2, secs(601), EventKind::Started),
    ];
    let live = run_of(steps.clone(), &events);
    let pills = step_pills(&live, &three);
    assert_eq!(
        (pills[0].look.glyph, pills[0].look.tone),
        (Glyph::Cross, Tone::Error)
    );
    assert!(pills[1].skipped);
    assert_eq!(pills[1].label, "2 · Processor Diagnostic · Skipped");
    assert_eq!(pills[1].tooltip, "Skipped: not available on this machine");
    assert_eq!(pills[1].look.glyph, Glyph::Dash);
    assert_eq!(
        (
            pills[2].look.glyph,
            pills[2].look.tone,
            pills[2].look.current
        ),
        (Glyph::Triangle, Tone::Accent, true)
    );
    events.push(event(2, secs(1200), EventKind::Finished));
    let done = run_of(steps, &events);
    let pills = step_pills(&done, &three);
    assert_eq!(
        (
            pills[2].look.glyph,
            pills[2].look.tone,
            pills[2].look.current
        ),
        (Glyph::Check, Tone::Success, false)
    );
}

#[test]
fn an_error_after_the_cap_still_marks_its_step() {
    let mut events = vec![event(1, secs(0), EventKind::Started)];
    events.extend((0..ERROR_CAP).map(|_| error(secs(1), 0)));
    events.push(event(1, secs(600), EventKind::Finished));
    events.push(event(2, secs(601), EventKind::Started));
    events.push(error_in(2, secs(602), 1));
    let capped = run_of(vec![all_cores(), all_cores()], &events);
    assert_eq!(capped.errors().0.len(), ERROR_CAP);
    let pills = step_pills(
        &capped,
        &outline(&[
            ("All Cores", Some(secs(600))),
            ("All Cores", Some(secs(600))),
        ]),
    );
    assert_eq!(
        (pills[1].look.glyph, pills[1].look.tone),
        (Glyph::Cross, Tone::Error)
    );
}

/// A's default pins and its derived power: its VRM current times its first core voltage.
fn desktop_sensors() -> engine::session::SensorChoice {
    let snapshot = crate::demo::Machine::Desktop.snapshot();
    let machine::derived::Offer::Available { currents, voltages } =
        machine::derived::offer(&snapshot.sensors, &snapshot.power)
    else {
        panic!("A offers derived power");
    };
    let mut pinned = crate::demo::pins::pins_of(crate::demo::Machine::Desktop, &snapshot);
    pinned.push(machine::derived::sensor_id());
    engine::session::SensorChoice {
        pinned,
        derived: Some(machine::derived::Pair {
            current: currents[0].clone(),
            voltage: voltages[0].clone(),
        }),
    }
}

#[test]
fn a_past_run_without_samples_or_memory_lines_reads_not_recorded() {
    // A Memory test on A with pins and derived power whose record kept no sample and no line of
    // the memory worker: its page tells what is missing as not recorded, not in the words of a
    // live run (ui.md, "Result page").
    use engine::inventory::{CpuMask, Engine, Inventory};
    let snapshot = crate::demo::Machine::Desktop.snapshot();
    let request = crate::start::StartInput::test(
        engine::test::Test::default_for(Kind::Memory),
        crate::start::Preferences {
            stop: crate::settings::TemperatureStop::Machine,
            limit_celsius: None,
            stop_on_battery: true,
            first_error: engine::supervisor::FirstError::GoOn,
        }
        .resolve_on(&snapshot.sensors),
    )
    .with_sensors(desktop_sensors())
    .request(STARTED);
    let inventory = Inventory::with(std::path::Path::new(crate::config::LIBEXECDIR), Engine::ALL);
    let mask = CpuMask::new(snapshot.topology.cpus.iter().map(|cpu| cpu.id).collect());
    let planned = engine::session::Planned::new(&request, &snapshot, &inventory, &mask);
    let runs = tempfile::tempdir().expect("a directory");
    let mut recorder = engine::record::Recorder::create(
        runs.path(),
        &planned.info,
        &engine::record::RunPrivate::default(),
    )
    .expect("a record");
    recorder.record(&event(1, secs(0), EventKind::Started));
    recorder.record(&event(1, secs(60), EventKind::Finished));
    let directory = recorder.directory().to_path_buf();
    recorder
        .finish(engine::record::SAVE_BOUND)
        .saved
        .expect("saved");
    let past = crate::run::replay(&directory, &inventory).expect("reads back");
    let names = crate::sensor_settings::SensorSettings::default();
    let now = now();
    let shown = finished(&FinishedInput {
        title: &past.info.title,
        state: &past.state,
        outline: &past.outline,
        snapshot: &past.snapshot,
        chosen: crate::words::run::map::Value::Clock,
        unit: TemperatureUnit::default(),
        names: &names,
        now: &now,
    });
    let not_recorded = "Not recorded for this run";
    let memory = shown.memory.as_ref().expect("the memory card");
    let parts: Vec<(&str, &str, bool, &str)> = memory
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
    assert_eq!(memory.taking, None);
    assert_eq!(parts[1], ("Locked in place", not_recorded, true, ""));
    assert_eq!(parts[2], ("Pattern test", not_recorded, true, ""));
    assert_eq!(parts[3], ("Throughput", not_recorded, true, ""));
    assert_eq!(parts[5], ("System memory", not_recorded, true, ""));
    let package = shown.package.as_ref().expect("the package card");
    assert_eq!(
        (package.power.value.as_str(), package.power.placeholder),
        (not_recorded, true)
    );
    let Some(cards::Pinned::Card { rows, .. }) = shown.pinned.as_ref() else {
        panic!("A has sensors");
    };
    assert_eq!(rows.len(), 3);
    assert!(
        rows.iter()
            .all(|row| row.placeholder && row.value == not_recorded),
        "{rows:#?}"
    );
    // Nowhere the words of a live run.
    let all = format!("{shown:#?}");
    for live in [
        "No value right now",
        "Not started: taking the memory",
        "moved so far",
    ] {
        assert!(!all.contains(live), "{live}");
    }
}
