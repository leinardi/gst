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

//! The scripted runs: each state on each machine at its moment, played through the player.

use std::{
    sync::{Arc, mpsc},
    thread,
    time::Duration,
};

use engine::{
    record::{self, Status},
    safety::{self, Limit, LimitSource},
    session::Stop,
    state::{AbortReason, Phase, RunState, Then, Verdict},
    supervisor::{ErrorKind, EventKind, FirstError, RunEvent, SafetyStop, StopReason, Unit},
};

use super::*;
use crate::{
    demo::{
        player::{Command, Control, DemoClock, Player},
        simulate::{self, Effect, Live, Simulated},
    },
    history_index,
    run::{Play, Returned},
    settings::TemperatureStop,
    start::Preferences,
};

/// The demo's start: the fixed time, in milliseconds.
const STARTED: u64 = 1_796_116_500_000;

/// What a play gave: its events, in order, and what it returned.
pub(super) struct Played {
    pub(super) scenario: Scenario,
    pub(super) events: Vec<RunEvent>,
    pub(super) returned: Returned,
    pub(super) runs: tempfile::TempDir,
}

impl Played {
    /// The state of every event.
    pub(super) fn state(&self) -> RunState {
        let mut state = RunState::new(self.scenario.planned.info.setup.clone());
        for event in &self.events {
            state.apply(event);
        }
        state
    }
}

/// Plays `scenario` on `machine` with its clock standing at `at`: everything up to then, and
/// the run's end when it is there; a run that goes on is discarded once it is quiet.
pub(super) fn play_at(scenario: Scenario, machine: Machine, at: Duration) -> Played {
    play(
        scenario,
        machine,
        DemoClock::new(at, 1, true),
        &[],
        Command::Discard,
    )
}

/// Plays `scenario` on `machine` on `clock`; once it is quiet, sends `commands` one by one,
/// each time until it is quiet again, then `last`. Quiet is half a second with no event while the
/// clock is settled: on a paused clock the player must be waiting on it, since on a busy machine
/// (two CPUs, the tests in parallel) half a second can pass in the middle of a run.
pub(super) fn play(
    scenario: Scenario,
    machine: Machine,
    clock: DemoClock,
    commands: &[Command],
    last: Command,
) -> Played {
    let snapshot = machine.snapshot();
    let runs = tempfile::tempdir().unwrap();
    let control = Arc::new(Control::new(clock));
    let player = Player::new(
        scenario.clone(),
        machine,
        &snapshot,
        runs.path().to_path_buf(),
        Arc::clone(&control),
    );
    let (sender, received) = mpsc::channel();
    let playing = thread::spawn(move || {
        let stop = Stop::new();
        let mut on_event = |event: &RunEvent| drop(sender.send(event.clone()));
        Box::new(player).play(&stop, &mut on_event)
    });
    let mut events = Vec::new();
    let mut commands = commands.iter().copied().chain([last]);
    loop {
        match received.recv_timeout(Duration::from_millis(500)) {
            Ok(event) => events.push(event),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if !control.clock().settled() {
                    continue;
                }
                if let Some(command) = commands.next() {
                    control.send(command);
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let mut returned = playing.join().unwrap();
    // The record is read back by the tests: its writer may still be flushing it when the run
    // returns (the save bound passed on a busy machine), so it is waited for here.
    if let Returned::Session(Ok(ended)) = &mut returned {
        std::mem::take(&mut ended.writer).wait();
    }
    Played {
        scenario,
        events,
        returned,
        runs,
    }
}

/// The safety settings of Preferences as they are at first, on `machine`.
pub(super) fn safety(machine: Machine) -> SafetySettings {
    Preferences {
        stop: TemperatureStop::Machine,
        limit_celsius: None,
        stop_on_battery: true,
        first_error: FirstError::GoOn,
    }
    .resolve_on(&machine.snapshot().sensors)
}

/// The demo's default pins on `machine`, without derived power.
pub(super) fn pins(machine: Machine) -> engine::session::SensorChoice {
    engine::session::SensorChoice {
        pinned: crate::demo::pins::pins_of(machine, &machine.snapshot()),
        derived: None,
    }
}

/// The scenario of state `number` on `machine`.
pub(super) fn scenario(number: u32, machine: Machine) -> Option<Scenario> {
    let state = State::new(number).unwrap();
    Scenario::of_state(
        state,
        machine,
        Case::Plain,
        &machine.snapshot(),
        safety(machine),
        pins(machine),
        STARTED,
    )
}

/// State `number` on `machine` at its moment.
pub(super) fn play_state(number: u32, machine: Machine) -> Option<Played> {
    let scenario = scenario(number, machine)?;
    let moment = scenario.moment;
    Some(play_at(scenario, machine, moment))
}

/// Minutes and seconds.
fn ms(minutes: u64, seconds: u64) -> Duration {
    Duration::from_secs(minutes * 60 + seconds)
}

/// The errors of a state: their kinds and CPUs.
fn errors(state: &RunState) -> Vec<(ErrorKind, Vec<u32>)> {
    state
        .errors()
        .0
        .iter()
        .map(|entry| (entry.error.kind, entry.cpus.clone()))
        .collect()
}

/// The verdict and the duration of a finished run.
fn ended(state: &RunState) -> (Verdict, Option<Then>, Duration) {
    let outcome = state.outcome().expect("the run is over");
    (
        outcome.verdict.clone(),
        outcome.then.clone(),
        outcome.duration,
    )
}

/// The memory test's estimate on `machine`.
fn memory_estimate(machine: Machine) -> Duration {
    memory_length(&machine.snapshot()).expect("the memory test runs everywhere")
}

#[test]
fn preparing_is_half_way_through_taking_the_memory() {
    // 5 · Preparing: half way through taking its memory.
    for machine in Machine::ALL {
        let played = play_state(6, machine).unwrap();
        let state = played.state();
        assert_eq!(state.phase(), Phase::Preparing, "{machine:?}");
        let (taken, target) = state.preparing().expect("preparing");
        assert!(taken < target, "{machine:?}: {taken} of {target}");
        assert_eq!(state.elapsed(), played.scenario.moment, "{machine:?}");
    }
}

#[test]
fn running_shows_the_core_or_the_time_of_the_brief() {
    // 6 · Running, no errors: the tenth core on A, the eighth on B, the second round on C.
    for (machine, elapsed, turn) in [
        (Machine::Desktop, ms(28, 15), Some((0, 9))),
        (Machine::HybridLaptop, ms(22, 2), Some((0, 7))),
        (Machine::OlderLaptop, ms(6, 40), Some((1, 0))),
        (Machine::Workstation, ms(25, 0), None),
        (Machine::Virtual, ms(5, 0), None),
    ] {
        let state = play_state(7, machine).unwrap().state();
        assert_eq!(state.phase(), Phase::Running, "{machine:?}");
        assert_eq!(state.elapsed(), elapsed, "{machine:?}");
        assert_eq!(
            state.turn().map(|turn| (turn.round, turn.index)),
            turn,
            "{machine:?}"
        );
        assert!(errors(&state).is_empty(), "{machine:?}");
        assert_eq!(state.step(), Some(0));
    }
}

#[test]
fn the_errors_of_the_brief_while_running_and_once_failed() {
    // 7 · Running, errors found, and 10 · Failed: the same errors.
    let expected = |machine| match machine {
        Machine::Desktop => vec![
            (ErrorKind::WrongResult, vec![19]),
            (ErrorKind::Crash, vec![5]),
        ],
        Machine::HybridLaptop => vec![
            (ErrorKind::WrongResult, vec![13]),
            (ErrorKind::Hang, vec![2]),
        ],
        Machine::OlderLaptop => vec![(ErrorKind::WrongResult, vec![2])],
        Machine::Workstation => vec![
            (ErrorKind::WrongResult, vec![70]),
            (ErrorKind::ReportedByKernel, vec![]),
        ],
        Machine::Virtual => vec![(ErrorKind::WrongResult, vec![1])],
    };
    for machine in Machine::ALL {
        let running = play_state(8, machine).unwrap().state();
        assert_eq!(
            (running.phase(), running.elapsed()),
            (Phase::Running, ms(47, 10))
        );
        assert_eq!(errors(&running), expected(machine), "{machine:?}");
        assert!(running.failed());
        let failed = play_state(11, machine).unwrap().state();
        assert_eq!(
            ended(&failed),
            (Verdict::Failed, None, ms(60, 0)),
            "{machine:?}"
        );
        assert_eq!(errors(&failed), expected(machine), "{machine:?}");
        // The errors are stamped as the supervisor stamps them, from the last sample.
        let first = &failed.errors().0[0];
        assert_eq!(
            first.temperature.is_some(),
            machine != Machine::Virtual,
            "{machine:?}"
        );
    }
}

#[test]
fn the_memory_errors_case_of_state_8_is_a_failing_memory_run() {
    let scenario = Scenario::of_state(
        State::FAILING,
        Machine::Desktop,
        Case::MemoryErrors,
        &Machine::Desktop.snapshot(),
        safety(Machine::Desktop),
        pins(Machine::Desktop),
        STARTED,
    )
    .unwrap();
    let moment = scenario.moment;
    let running = play_at(scenario, Machine::Desktop, moment).state();
    assert_eq!(running.phase(), Phase::Running);
    assert!(running.failed());
    let (errors, _) = running.errors();
    assert_eq!(errors.len(), 6);
    assert!(errors.iter().all(|entry| matches!(
        &entry.error.detail,
        ErrorDetail::Memory(error) if error.round == 0 && error.test == Pattern::OwnAddress
    )));
}

#[test]
fn the_load_and_idle_case_of_state_10_counts_each_core_s_pauses() {
    let scenario = Scenario::of_state(
        State::PASSED,
        Machine::Desktop,
        Case::LoadAndIdle,
        &Machine::Desktop.snapshot(),
        safety(Machine::Desktop),
        pins(Machine::Desktop),
        STARTED,
    )
    .unwrap();
    let moment = scenario.moment;
    let passed = play_at(scenario, Machine::Desktop, moment).state();
    assert_eq!(ended(&passed), (Verdict::Passed, None, ms(48, 0)));
    let (pattern, pauses) = passed.pauses().expect("the pauses of a patterned run");
    assert_eq!(pattern, engine::test::LoadPattern::LoadAndIdle);
    // 3 min on each of the 16 cores, an idle window after every 10 s of load: 16 whole windows.
    assert_eq!(pauses.len(), 16);
    assert!(pauses.values().all(|count| *count == 16), "{pauses:?}");
    // The plain state keeps "Steady".
    assert!(
        play_state(10, Machine::Desktop)
            .unwrap()
            .state()
            .pauses()
            .is_none()
    );
}

#[test]
fn stopping_and_passed() {
    // 8 · Stopping, and 9 · Passed.
    for machine in Machine::ALL {
        let stopping = play_state(9, machine).unwrap().state();
        assert_eq!(
            (stopping.phase(), stopping.elapsed()),
            (Phase::Stopping, ms(20, 10))
        );
        let passed = play_state(10, machine).unwrap().state();
        let length = match machine {
            Machine::Desktop => ms(48, 0),
            Machine::HybridLaptop => ms(42, 0),
            Machine::OlderLaptop => ms(6, 0),
            Machine::Workstation | Machine::Virtual => ms(60, 0),
        };
        assert_eq!(
            ended(&passed),
            (Verdict::Passed, None, length),
            "{machine:?}"
        );
    }
}

#[test]
fn stopped_after_12_min_or_half_the_estimate() {
    // 11 · Stopped by the user: after 12 min, or at half the estimate of a shorter test.
    for machine in Machine::ALL {
        let estimate = memory_estimate(machine);
        let after = if estimate > ms(12, 0) {
            ms(12, 0)
        } else {
            Duration::from_secs(estimate.as_secs() / 2)
        };
        let stopped = play_state(12, machine).unwrap().state();
        assert_eq!(
            ended(&stopped),
            (Verdict::Stopped, None, after),
            "{machine:?}"
        );
        assert_eq!(
            stopped.elapsed(),
            after.saturating_sub(Duration::from_secs(3)),
            "{machine:?}"
        );
    }
}

#[test]
fn aborted_by_each_safety_stop() {
    // 12 · Aborted by a safety stop.
    let limit = Limit {
        millidegrees: 90_000,
        source: LimitSource::User,
    };
    for (machine, reason, after) in [
        (
            Machine::Desktop,
            SafetyStop::Temperature {
                reached: 90_100,
                limit,
            },
            ms(0, 7),
        ),
        (Machine::HybridLaptop, SafetyStop::Battery, ms(23, 0)),
        (Machine::OlderLaptop, SafetyStop::Battery, ms(23, 0)),
        (Machine::Workstation, SafetyStop::ShortOfMemory, ms(4, 48)),
        (
            Machine::Virtual,
            SafetyStop::ShortOfMemory,
            Duration::from_secs(memory_estimate(Machine::Virtual).as_secs() / 2),
        ),
    ] {
        let aborted = play_state(13, machine).unwrap();
        let state = aborted.state();
        let verdict = Verdict::Aborted(AbortReason::Safety(reason));
        assert_eq!(ended(&state), (verdict, None, after), "{machine:?}");
        if machine == Machine::Desktop {
            // The processor reached 90.1 °C, by the samples too.
            let hottest = aborted
                .events
                .iter()
                .filter_map(|event| {
                    let EventKind::Sample(sample) = &event.kind else {
                        return None;
                    };
                    sample.sensors.value().and_then(|sensors| {
                        safety::package_temperature(
                            sensors,
                            &aborted.scenario.planned.info.safety.temperatures,
                        )
                    })
                })
                .max();
            assert_eq!(hottest, Some(90_100));
        }
    }
}

/// The cooling result of `played`, a Cooling run on `machine`, as the window's reducer analyses it.
fn cooling_result(played: &Played, machine: Machine) -> engine::cooling::CoolingResult {
    let snapshot = machine.snapshot();
    let processor = &played.scenario.planned.info.safety.temperatures;
    let mut analysis = engine::session::LastStepCooling::of(
        &played.scenario.planned,
        safety::reported_limit(&snapshot.sensors, processor),
    )
    .expect("a Cooling run");
    for event in &played.events {
        analysis.observe(event);
    }
    analysis.result().expect("a Cooling run that completed")
}

#[test]
fn each_machine_is_held_as_its_cooling_result_tells() {
    // ui.md 2236 to 2243: A at its temperature, inferred, settled by the water; B by one power
    // limit and C by two; D by nothing, and cool.
    use engine::cooling::{Limit as Held, Settle};
    for (machine, held, inferred) in [
        (Machine::Desktop, Held::Temperature, true),
        (Machine::HybridLaptop, Held::Power, false),
        (Machine::OlderLaptop, Held::Power, false),
        (Machine::Workstation, Held::Clock, false),
    ] {
        let played = play_state(18, machine).unwrap();
        let result = cooling_result(&played, machine);
        assert_eq!(
            (result.classification.limit, result.classification.inferred),
            (held, inferred),
            "{machine:?}: {result:?}"
        );
        let Settle::Settled(settled) = result.settle else {
            panic!("{machine:?} settles");
        };
        let processor = played
            .scenario
            .planned
            .info
            .safety
            .temperatures
            .contains(&settled.sensor);
        assert_eq!(processor, machine != Machine::Desktop, "{machine:?}");
    }
    // A's clock falls as it warms up: the highest early, the sustained one lower.
    let played = play_state(18, Machine::Desktop).unwrap();
    let classification = cooling_result(&played, Machine::Desktop).classification;
    let (highest, _) = classification.highest.unwrap();
    assert!(classification.clock_khz.unwrap() < highest * 9 / 10);
    // D stays cool, below the floor of an inferred limit.
    let played = play_state(18, Machine::Workstation).unwrap();
    let classification = cooling_result(&played, Machine::Workstation).classification;
    assert!(classification.temperature.unwrap() < engine::cooling::INFERRED_FLOOR);
}

#[test]
fn the_cooling_results_settle_or_run_their_maximum() {
    // The Cooling result, settled; on E its setup page instead. Not settled in time on A.
    for (machine, settles) in [
        (Machine::Desktop, ms(26, 0)),
        (Machine::HybridLaptop, ms(7, 0)),
        (Machine::OlderLaptop, ms(4, 0)),
        (Machine::Workstation, ms(10, 0)),
    ] {
        let cooling = play_state(18, machine).unwrap();
        assert_eq!(
            ended(&cooling.state()),
            (Verdict::Passed, None, settles),
            "{machine:?}"
        );
        let settled = cooling.events.iter().find_map(|event| {
            if let EventKind::Settled(settled) = &event.kind {
                Some(settled.after)
            } else {
                None
            }
        });
        assert_eq!(settled, Some(settles), "{machine:?}");
    }
    assert!(scenario(18, Machine::Virtual).is_none());
    let not_settled = play_state(19, Machine::Desktop).unwrap();
    assert_eq!(
        ended(&not_settled.state()),
        (Verdict::Passed, None, ms(20, 0))
    );
    assert!(
        !not_settled
            .events
            .iter()
            .any(|event| matches!(event.kind, EventKind::Settled(_)))
    );
}

#[test]
fn the_same_timeline_twice_gives_identical_events() {
    for (number, machine) in [
        (8, Machine::Desktop),
        (7, Machine::OlderLaptop),
        (6, Machine::Workstation),
    ] {
        let first = play_state(number, machine).unwrap();
        let second = play_state(number, machine).unwrap();
        assert_eq!(first.events.len(), second.events.len());
        assert_eq!(
            format!("{:?}", first.events),
            format!("{:?}", second.events)
        );
    }
}

#[test]
fn the_recorded_run_replays_to_the_shown_verdict() {
    for (number, machine) in [
        (11, Machine::Desktop),
        (13, Machine::HybridLaptop),
        (10, Machine::OlderLaptop),
    ] {
        let played = play_state(number, machine).unwrap();
        let shown = played.state();
        let Returned::Session(Ok(ended)) = &played.returned else {
            panic!("{number}: {:?}", played.returned);
        };
        assert!(ended.saved.is_ok(), "{:?}", ended.saved);
        assert_eq!(ended.outcome.as_ref(), shown.outcome());
        let loaded = record::load(&ended.directory).unwrap();
        let Status::Ended(result) = &loaded.status else {
            panic!("{number}: {:?}", loaded.status);
        };
        assert_eq!(Some(&result.outcome), shown.outcome());
        assert_eq!(loaded.state.outcome(), shown.outcome());
        assert_eq!(loaded.state.counts(), shown.counts());
    }
}

#[test]
fn a_freeze_leaves_an_interrupted_record_without_a_result() {
    // Before an error: interrupted; after one: failed, then interrupted.
    for (number, failed) in [(7, false), (8, true)] {
        let machine = Machine::HybridLaptop;
        let played = play(
            scenario(number, machine).unwrap(),
            machine,
            DemoClock::new(scenario(number, machine).unwrap().moment, 1, true),
            &[Command::Simulate(Simulated::Freeze)],
            Command::Discard,
        );
        let Returned::Frozen { directory, writer } = played.returned else {
            panic!("{:?}", played.returned);
        };
        writer.wait();
        assert!(!directory.join(record::RESULT).exists());
        let loaded = record::load(&directory).unwrap();
        assert_eq!(loaded.status, Status::WithoutResult);
        let outcome = loaded.state.outcome().unwrap();
        match (failed, &outcome.verdict, &outcome.then) {
            (false, Verdict::Interrupted(_), None)
            | (true, Verdict::Failed, Some(Then::Interrupted(_))) => {}
            other => panic!("{other:?}"),
        }
        // The Test view's card names it.
        let index = history_index::scan(played.runs.path(), "");
        let interrupted = index.interrupted.expect("the card for the run");
        assert_eq!(interrupted.loaded.state.outcome(), Some(outcome));
    }
}

#[test]
fn a_stopping_state_stays_stopping_while_its_clock_is_pinned() {
    // The capture pins the clock at the moment: the four shots of "8 · Stopping" see it stopping.
    let machine = Machine::Workstation;
    let played = play(
        scenario(9, machine).unwrap(),
        machine,
        DemoClock::new(ms(20, 10), 600, true),
        &[
            Command::Simulate(Simulated::Throttling),
            Command::Simulate(Simulated::Throttling),
        ],
        Command::Discard,
    );
    let state = played.state();
    assert_eq!(state.phase(), Phase::Stopping);
    assert!(
        !played
            .events
            .iter()
            .any(|event| event.kind == EventKind::Finished)
    );
}

/// What `simulated` does to the run of `played` on `machine`, as it is at the end of its play.
fn check(simulated: Simulated, machine: Machine, played: &Played) -> Result<Effect, &'static str> {
    let state = played.state();
    let info = &played.scenario.planned.info;
    let live = Live {
        state: &state,
        limit: info.safety.limit,
        stop_on_battery: info.safety.stop_on_battery,
    };
    simulate::check(
        simulated,
        machine,
        !info.safety.temperatures.is_empty(),
        Some(live),
    )
}

#[test]
fn the_injections_and_the_stops_act_where_the_brief_says() {
    // No run.
    assert_eq!(
        simulate::check(Simulated::WrongResult, Machine::Desktop, true, None),
        Err("Start a test first: errors are injected into a running test.")
    );
    assert_eq!(
        simulate::check(Simulated::TemperatureLimit, Machine::Desktop, true, None),
        Err("Start a test first.")
    );
    assert_eq!(
        simulate::check(Simulated::Freeze, Machine::Desktop, true, None),
        Err("Start a test first: the freeze happens during a run.")
    );
    // Core by Core on A: per-CPU workers, no memory test, no diagnostic, no throttle counters, no
    // limit in force.
    let core_by_core = play_state(7, Machine::Desktop).unwrap();
    let on_a = |simulated| check(simulated, Machine::Desktop, &core_by_core);
    assert!(
        matches!(on_a(Simulated::WrongResult), Ok(Effect::Event(EventKind::Error(error))) if matches!(error.unit, Unit::Cpu(9 | 25)))
    );
    assert_eq!(
        on_a(Simulated::MemoryError),
        Err("Memory errors need a running memory test.")
    );
    assert_eq!(
        on_a(Simulated::DiagnosticFailure),
        Err("Diagnostic failures need the Processor Diagnostic test.")
    );
    assert!(on_a(Simulated::Kernel).is_ok());
    assert!(
        on_a(Simulated::Throttling)
            .unwrap_err()
            .starts_with("Only machines B and C count throttling.")
    );
    assert!(
        on_a(Simulated::TemperatureLimit)
            .unwrap_err()
            .starts_with("No temperature limit is set")
    );
    assert_eq!(
        on_a(Simulated::Battery),
        Err("Only a laptop can switch to battery.")
    );
    assert_eq!(
        on_a(Simulated::ShortOfMemory),
        Err("Memory pressure stops only a memory test.")
    );
    assert_eq!(on_a(Simulated::Freeze), Ok(Effect::Freeze));
    // All Cores on B: throttling counted, the reported limit in force, a laptop.
    let all_cores = play_state(8, Machine::HybridLaptop).unwrap();
    let on_b = |simulated| check(simulated, Machine::HybridLaptop, &all_cores);
    assert!(on_b(Simulated::Throttling).is_ok());
    assert!(matches!(
        on_b(Simulated::TemperatureLimit),
        Ok(Effect::Abort(SafetyStop::Temperature { .. }))
    ));
    assert_eq!(
        on_b(Simulated::Battery),
        Ok(Effect::Abort(SafetyStop::Battery))
    );
    // All Cores on E: no hardware error counters, no temperature sensor.
    let virtual_machine = play_state(7, Machine::Virtual).unwrap();
    let on_e = |simulated| check(simulated, Machine::Virtual, &virtual_machine);
    assert_eq!(
        on_e(Simulated::Kernel),
        Err("This machine has no hardware error counters.")
    );
    assert_eq!(
        on_e(Simulated::TemperatureLimit),
        Err("This machine has no temperature sensor.")
    );
    // Preparing the memory test: no injection, but the safety stops.
    let preparing = play_state(6, Machine::Workstation).unwrap();
    let on_d = |simulated| check(simulated, Machine::Workstation, &preparing);
    assert_eq!(
        on_d(Simulated::MemoryError),
        Err("Start a test first: errors are injected into a running test.")
    );
    assert_eq!(
        on_d(Simulated::ShortOfMemory),
        Ok(Effect::Abort(SafetyStop::ShortOfMemory))
    );
}

#[test]
fn the_injections_and_the_stops_while_testing_memory_stopping_or_over() {
    // The memory test running: memory errors, no per-CPU workers.
    let memory = play_state(12, Machine::Workstation);
    let memory = play_at(memory.unwrap().scenario, Machine::Workstation, ms(5, 0));
    let on_memory = |simulated| check(simulated, Machine::Workstation, &memory);
    assert!(on_memory(Simulated::MemoryError).is_ok());
    assert_eq!(
        on_memory(Simulated::WrongResult),
        Err("The memory test has no per-CPU workers. Inject a memory error instead.")
    );
    // Stopping: only the freeze.
    let stopping = play_state(9, Machine::Desktop).unwrap();
    let on_stopping = |simulated| check(simulated, Machine::Desktop, &stopping);
    assert_eq!(
        on_stopping(Simulated::Hang),
        Err("Start a test first: errors are injected into a running test.")
    );
    assert_eq!(
        on_stopping(Simulated::ShortOfMemory),
        Err("Start a test first.")
    );
    assert_eq!(on_stopping(Simulated::Freeze), Ok(Effect::Freeze));
    // Over: not even the freeze.
    let passed = play_state(10, Machine::Desktop).unwrap();
    assert_eq!(
        check(Simulated::Freeze, Machine::Desktop, &passed),
        Err("Start a test first: the freeze happens during a run.")
    );
    // No worker runs on a healthy CPU: every running CPU of C's turn has an error.
    let older = play_state(7, Machine::OlderLaptop).unwrap();
    let mut state = older.state();
    for (cpu, _) in state
        .cpus()
        .into_iter()
        .filter(|(_, cpu)| *cpu == engine::state::CpuState::Running)
    {
        state.apply(&RunEvent {
            generation: 1,
            at: ms(6, 40),
            kind: EventKind::Error(error(
                ErrorKind::WrongResult,
                Unit::Cpu(cpu),
                engine::supervisor::ErrorDetail::None,
            )),
        });
    }
    let live = Live {
        state: &state,
        limit: None,
        stop_on_battery: true,
    };
    assert_eq!(
        simulate::check(Simulated::Crash, Machine::OlderLaptop, true, Some(live)),
        Err("No worker is running on a healthy CPU right now.")
    );
}

#[test]
fn what_is_simulated_becomes_events_of_the_run() {
    // An error goes to a running CPU, stamped; a switch to battery aborts on B, as Preferences say.
    let machine = Machine::HybridLaptop;
    let scenario = scenario(7, machine).unwrap();
    let moment = scenario.moment;
    let played = play(
        scenario,
        machine,
        DemoClock::new(moment, 1, false),
        &[
            Command::Simulate(Simulated::WrongResult),
            Command::Simulate(Simulated::Throttling),
            Command::Simulate(Simulated::Battery),
        ],
        // Nothing once it stops: it ends by itself.
        Command::Simulate(Simulated::Throttling),
    );
    let state = played.state();
    let error = &state.errors().0[0];
    assert_eq!(error.error.kind, ErrorKind::WrongResult);
    assert!(error.temperature.is_some() && error.clock_khz.is_some());
    assert!(
        played
            .events
            .iter()
            .any(|event| matches!(event.kind, EventKind::Throttled { .. }))
    );
    assert_eq!(
        ended(&state).0,
        Verdict::Failed,
        "a safety stop after an error: failed, then aborted"
    );
    assert_eq!(
        state.outcome().unwrap().then,
        Some(Then::Aborted(AbortReason::Safety(SafetyStop::Battery)))
    );
    assert!(played.events.iter().any(|event| event.kind == EventKind::Stopping(StopReason::Safety(SafetyStop::Battery))));
}
