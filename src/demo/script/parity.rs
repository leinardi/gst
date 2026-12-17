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

//! Each scripted run that ends, recorded by the recorder, reads back to what its live run showed
//! at its end (M6b: the live-versus-replay comparison).

use std::time::Duration;

use engine::{
    record, safety,
    session::{LastStepCooling, SensorChoice},
    supervisor::{EventKind, RunEvent},
};
use jiff::{Timestamp, ZonedDateTime, tz::TimeZone};

use super::{
    tests::{Played, pins, play_at, safety as preferences},
    *,
};
use crate::{
    demo::pins::cases_of,
    run::{self, Reducer},
    run_view_model,
};

/// The demo's start, as its other tests have it.
const STARTED: u64 = 1_796_116_500_000;

/// The states whose runs end.
const ENDED: [State; 7] = [
    State::PASSED,
    State::FAILED,
    State::STOPPED,
    State::ABORTED,
    State::INTERRUPTED,
    State::COOLING,
    State::NOT_SETTLED,
];

/// When the views are made: an hour after the start.
fn now() -> ZonedDateTime {
    let millis = i64::try_from(STARTED).unwrap() + 3_600_000;
    Timestamp::from_millisecond(millis)
        .unwrap()
        .to_zoned_datetime(TimeZone::UTC)
}

/// `state` on `machine` in `case`, with `sensors`, played to its end.
fn played(state: State, machine: Machine, case: Case, sensors: SensorChoice) -> Option<Played> {
    let scenario = Scenario::of_state(
        state,
        machine,
        case,
        &machine.snapshot(),
        preferences(machine),
        sensors,
        STARTED,
    )?;
    let moment = scenario.moment;
    Some(play_at(scenario, machine, moment))
}

/// The parts of the finished view of `played` that differ between its live run and its record,
/// with the two forms of the first that does.
fn differences(played: &Played, machine: Machine) -> Vec<String> {
    differences_of(
        &played.scenario,
        &played.events,
        played.runs.path(),
        machine,
    )
}

/// The same, of the run of `scenario` whose events were `events` and whose record is below
/// `runs`.
fn differences_of(
    scenario: &Scenario,
    events: &[RunEvent],
    runs: &std::path::Path,
    machine: Machine,
) -> Vec<String> {
    let info = &scenario.planned.info;
    let snapshot = machine.snapshot();
    let limit = safety::reported_limit(&snapshot.sensors, &info.safety.temperatures);
    let efficiency = scenario
        .outline
        .map
        .as_ref()
        .map_or_else(Default::default, |map| map.efficiency());
    let mut live = Reducer::new(
        info.setup.clone(),
        LastStepCooling::of(&scenario.planned, limit),
    )
    .with_efficiency(efficiency)
    .with_sensors(&info.sensors());
    for event in events {
        live.take(event);
    }
    let entries = record::list(runs);
    assert_eq!(entries.len(), 1, "one record");
    let past = run::replay(&entries[0].directory, &inventory()).expect("the record reads back");
    let mut now = events.last().map_or(Duration::ZERO, |event| event.at);
    if past.result.is_none() {
        let at = past.last_at.unwrap_or(now);
        now = now.max(at);
        live.take(&RunEvent {
            generation: 0,
            at,
            kind: EventKind::Interrupted,
        });
    }
    let live_snapshot = live.snapshot(now);
    let when = now_zoned();
    let shown = run_view_model::finished_view(
        &info.title,
        live.state(),
        &scenario.outline,
        &live_snapshot,
        &when,
    );
    let read = run_view_model::finished_view(
        &past.info.title,
        &past.state,
        &past.outline,
        &past.snapshot,
        &when,
    );
    let mut differences = Vec::new();
    if shown.len() != read.len() {
        differences.push(format!(
            "parts: {:?} against {:?}",
            shown.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
            read.iter().map(|(name, _)| *name).collect::<Vec<_>>()
        ));
    }
    for ((name, live), (_, replayed)) in shown.iter().zip(&read) {
        if live != replayed {
            let first = live
                .lines()
                .zip(replayed.lines())
                .position(|(one, other)| one != other)
                .unwrap_or(0);
            let around = |text: &str| {
                text.lines()
                    .skip(first.saturating_sub(3))
                    .take(8)
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            differences.push(format!(
                "{name}: live\n{}\nreplayed\n{}",
                around(live),
                around(replayed)
            ));
        }
    }
    differences
}

fn now_zoned() -> ZonedDateTime {
    now()
}

#[test]
fn every_run_that_ends_reads_back_to_its_live_view() {
    let mut failures = Vec::new();
    let mut sequences = 0;
    for state in ENDED {
        for machine in Machine::ALL {
            let Some(played) = played(state, machine, Case::Plain, pins(machine)) else {
                continue;
            };
            sequences += usize::from(played.scenario.outline.sequence);
            for difference in differences(&played, machine) {
                failures.push(format!("{state:?} on {machine:?}: {difference}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    assert_eq!(
        sequences, 0,
        "the states run tests; the sequence is played below"
    );
}

#[test]
fn a_sequence_reads_back_to_its_live_view() {
    let sequence = engine::sequence::Sequence::quick_check();
    for machine in Machine::ALL {
        let request = Request {
            title: sequence.name().to_owned(),
            tests: sequence.runs().cloned().collect(),
            on_failure: sequence.on_failure(),
            first_error: engine::supervisor::FirstError::GoOn,
            temperature: engine::safety::TemperaturePreference::default(),
            stop_on_battery: true,
            span: None,
            started_unix_ms: STARTED,
            versions: crate::words::kinds::version_map(crate::config::VERSION),
            origin: record::Origin::BuiltIn(engine::sequence::BuiltIn::QuickCheck),
            sensors: pins(machine),
        };
        let scenario = Scenario::of_request(&request, &machine.snapshot());
        let ends = scenario.ends_at();
        let played = play_at(scenario, machine, ends);
        assert!(played.scenario.outline.sequence);
        let differences = differences(&played, machine);
        assert!(
            differences.is_empty(),
            "{machine:?}: {}",
            differences.join("\n\n")
        );
    }
}

#[test]
fn a_frozen_run_reads_back_to_its_live_verdict_and_log_ended_as_interrupted() {
    // Before an error: interrupted; after one: failed, then interrupted.
    for state in [State::RUNNING, State::FAILING] {
        for machine in [Machine::Desktop, Machine::HybridLaptop] {
            let scenario = Scenario::of_state(
                state,
                machine,
                Case::Plain,
                &machine.snapshot(),
                preferences(machine),
                pins(machine),
                STARTED,
            )
            .unwrap();
            let moment = scenario.moment;
            let played = super::tests::play(
                scenario,
                machine,
                crate::demo::player::DemoClock::new(moment, 1, true),
                &[crate::demo::player::Command::Simulate(
                    crate::demo::simulate::Simulated::Freeze,
                )],
                crate::demo::player::Command::Discard,
            );
            let Played {
                scenario,
                events,
                returned,
                runs,
            } = played;
            let crate::run::Returned::Frozen { writer, .. } = returned else {
                panic!("{returned:?}");
            };
            writer.wait();
            // A machine that froze took its last samples not yet written and each CPU's last
            // values with it: what the samples made is the record's, the rest is the live run's.
            // Its end is where its journal ends, as the card of an interrupted run tells it.
            let entries = record::list(runs.path());
            let loaded = record::load(&entries[0].directory).unwrap();
            let past = crate::run::replay(&entries[0].directory, &inventory()).unwrap();
            assert_eq!(past.state.outcome(), loaded.state.outcome());
            assert!(past.result.is_none());
            // The page of the frozen run: interrupted, its duration up to where its journal ends,
            // and "Run Again" from what it kept.
            let (past, shown) = result_of(runs.path());
            let verdict = shown.verdict.expect("a verdict");
            let title = if state == State::RUNNING {
                "Interrupted"
            } else {
                "Failed"
            };
            assert!(verdict.title.starts_with(title), "{}", verdict.title);
            assert!(verdict.caption.contains(" · ran "), "{}", verdict.caption);
            assert!(past.outline.request.is_some());
            let differences: Vec<String> = differences_of(&scenario, &events, runs.path(), machine)
                .into_iter()
                .filter(|difference| {
                    ![
                        "map:",
                        "package:",
                        "memory:",
                        "pinned:",
                        "graph:",
                        "sections:",
                        "verdict:",
                        "header:",
                    ]
                    .iter()
                    .any(|part| difference.starts_with(part))
                })
                .collect();
            assert!(
                differences.is_empty(),
                "{state:?} on {machine:?}: {}",
                differences.join("\n\n")
            );
        }
    }
}

#[test]
fn a_run_with_derived_power_reads_back_to_its_live_view() {
    let machine = Machine::Desktop;
    let cases = cases_of(machine, &machine.snapshot()).expect("A offers derived power");
    let sensors = SensorChoice {
        derived: Some(cases.derived),
        ..pins(machine)
    };
    for state in [State::PASSED, State::COOLING] {
        let played = played(state, machine, Case::DerivedPower, sensors.clone()).unwrap();
        assert!(matches!(
            played.scenario.planned.info.sensors().power,
            record::PowerSource::Derived(_)
        ));
        let differences = differences(&played, machine);
        assert!(differences.is_empty(), "{}", differences.join("\n\n"));
    }
}

/// The page of the one record below `runs` (the result variant of the run view) and the past run
/// it shows.
fn result_of(runs: &std::path::Path) -> (run::Past, run_view_model::Finished) {
    let entries = record::list(runs);
    let past = run::replay(&entries[0].directory, &inventory()).expect("the record reads back");
    let shown = run_view_model::finished(&run_view_model::FinishedInput {
        title: &past.info.title,
        state: &past.state,
        outline: &past.outline,
        snapshot: &past.snapshot,
        chosen: crate::words::run::map::Value::Clock,
        unit: crate::words::format::TemperatureUnit::default(),
        names: &crate::sensor_settings::SensorSettings::default(),
        now: &now(),
    });
    (past, shown)
}

#[test]
fn the_result_variant_tells_the_run_as_its_record_kept_it() {
    // A failed, A's Cooling result, D's measured power and E without sensors; each from what its
    // record kept, with "Run Again" (the interrupted run is the frozen one above).
    let page = |state: State, machine: Machine| {
        let played = played(state, machine, Case::Plain, pins(machine)).expect("the state");
        let (past, shown) = result_of(played.runs.path());
        assert!(past.outline.request.is_some(), "{state:?} on {machine:?}");
        let verdict = shown.verdict.as_ref().expect("a verdict");
        assert!(
            verdict.caption.contains(" · ran "),
            "{state:?} on {machine:?}: {}",
            verdict.caption
        );
        shown
    };
    let failed = page(State::FAILED, Machine::Desktop);
    assert_eq!(failed.verdict.expect("a verdict").title, "Failed");
    assert_eq!(failed.cooling, None);
    let cooling = page(State::COOLING, Machine::Desktop);
    assert_eq!(
        cooling.cooling.map(|card| card.limit),
        Some(engine::cooling::Limit::Temperature)
    );
    let measured = page(State::PASSED, Machine::Workstation);
    let statistics = measured
        .sections
        .and_then(|sections| sections.statistics)
        .expect("D has sensors");
    assert!(
        statistics.iter().any(|row| row.average.ends_with(" W")),
        "{statistics:?}"
    );
    let virtual_machine = page(State::PASSED, Machine::Virtual);
    let sections = virtual_machine.sections.expect("its sections");
    assert_eq!(sections.statistics, None);
    assert_ne!(sections.parameters, [] as [(String, String); 0]);
}
