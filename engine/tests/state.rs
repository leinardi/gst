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

//! The state of a run, from constructed events: the rules of docs/internal/ui.md it decides (17, 22,
//! 24, 25, 33), the CPU states, the errors and their moment, and a property test over random event
//! sequences: a run that found an error stays Failed.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use engine::plan::Turn;
use engine::safety::{Limit, LimitSource};
use engine::sequence::OnFailure;
use engine::state::{
    AbortReason, CpuState, LOG_CAP, Layout, LogKind, Phase, RunState, Setup, StepSetup, StepState,
    Then, Verdict,
};
use engine::supervisor::{
    Abort, ErrorDetail, ErrorKind, EventKind, RunError, RunEvent, SafetyStop, StopReason, Unit,
    UnitResult,
};
use engine::test::{CoreRef, Kind, Pattern};
use proptest::prelude::*;

/// Events at whole seconds, in the order given.
struct Feed {
    state: RunState,
    second: u64,
}

impl Feed {
    fn new(setup: Setup) -> Self {
        Self {
            state: RunState::new(setup),
            second: 0,
        }
    }

    /// The next event, one second after the last.
    fn then(&mut self, kind: EventKind) -> &mut Self {
        self.second += 1;
        self.at(kind)
    }

    /// The next event, in the same second.
    fn at(&mut self, kind: EventKind) -> &mut Self {
        self.state.apply(&RunEvent {
            generation: 1,
            at: Duration::from_secs(self.second),
            kind,
        });
        self
    }
}

fn selected(kind: Kind, cpus: &[u32]) -> StepSetup {
    StepSetup {
        kind,
        layout: Some(Layout::Selected {
            cpus: cpus.iter().copied().collect(),
        }),
    }
}

fn unavailable(kind: Kind) -> StepSetup {
    StepSetup { kind, layout: None }
}

fn setup(steps: Vec<StepSetup>, on_failure: OnFailure) -> Setup {
    Setup {
        steps,
        on_failure,
        cpus: (0..4).collect(),
        cores: (0..4)
            .map(|cpu| {
                (
                    cpu,
                    CoreRef {
                        package: 0,
                        core: cpu % 2,
                    },
                )
            })
            .collect(),
    }
}

fn all_cores() -> Setup {
    setup(vec![selected(Kind::AllCores, &[0, 1, 2])], OnFailure::Stop)
}

fn error(cpu: u32) -> EventKind {
    EventKind::Error(RunError {
        kind: ErrorKind::WrongResult,
        unit: Unit::Cpu(cpu),
        detail: ErrorDetail::Code("ERR_CARRY".to_owned()),
        output: None,
        temperature: None,
        clock_khz: None,
    })
}

fn ended(cpu: u32, result: UnitResult) -> EventKind {
    EventKind::Ended {
        unit: Unit::Cpu(cpu),
        result,
    }
}

fn last_log(state: &RunState) -> Vec<LogKind> {
    let (log, _dropped) = state.log();
    log.map(|entry| entry.kind.clone()).collect()
}

fn outcome(state: &RunState) -> (Verdict, Option<Then>) {
    let outcome = state
        .outcome()
        .unwrap_or_else(|| panic!("the run is not over"));
    (outcome.verdict.clone(), outcome.then.clone())
}

#[test]
fn a_test_that_runs_to_its_end_passes() {
    let mut feed = Feed::new(all_cores());
    feed.at(EventKind::Started);
    assert_eq!(feed.state.phase(), Phase::Running);
    assert_eq!(feed.state.cpu_state(0), CpuState::Running);
    assert_eq!(feed.state.cpu_state(3), CpuState::NotSelected);
    feed.then(ended(0, UnitResult::Passed))
        .at(ended(1, UnitResult::Passed))
        .at(ended(2, UnitResult::Passed))
        .at(EventKind::Finished);
    assert_eq!(outcome(&feed.state), (Verdict::Passed, None));
    assert_eq!(feed.state.phase(), Phase::Done);
    assert_eq!(feed.state.cpu_state(0), CpuState::Passed);
    assert_eq!(feed.state.next_step(), None);
    assert_eq!(
        last_log(&feed.state),
        [LogKind::Started, LogKind::Ended(Verdict::Passed)]
    );
}

#[test]
fn rule_22_stop_at_the_first_error() {
    let mut feed = Feed::new(all_cores());
    feed.at(EventKind::Started)
        .then(error(1))
        .at(EventKind::Stopping(StopReason::FirstError))
        .then(ended(0, UnitResult::NoErrorsBeforeStop))
        .at(ended(1, UnitResult::Failed))
        .at(ended(2, UnitResult::NoErrorsBeforeStop))
        .at(EventKind::Finished);
    assert_eq!(
        outcome(&feed.state),
        (
            Verdict::Failed,
            Some(Then::FirstError {
                after: Duration::from_secs(1)
            })
        )
    );
    assert_eq!(
        feed.state.cpus(),
        [
            (0, CpuState::NoErrorsBeforeStop),
            (1, CpuState::Failed),
            (2, CpuState::NoErrorsBeforeStop),
            (3, CpuState::NotSelected),
        ]
    );
    assert_eq!(
        feed.state.failed_cores(),
        BTreeMap::from([(
            CoreRef {
                package: 0,
                core: 1
            },
            ErrorKind::WrongResult
        )])
    );
}

#[test]
fn rule_17_a_failed_step_ends_a_sequence_that_stops() {
    let steps = vec![
        selected(Kind::AllCores, &[0, 1]),
        selected(Kind::ProcessorDiagnostic, &[0, 1]),
        selected(Kind::Cooling, &[0, 1]),
    ];
    // "Stop the sequence": the failing step runs to its end, then the sequence ends as failed.
    let mut feed = Feed::new(setup(steps.clone(), OnFailure::Stop));
    feed.at(EventKind::Started).then(error(0));
    assert_eq!(feed.state.phase(), Phase::Running);
    feed.then(ended(0, UnitResult::Failed))
        .at(ended(1, UnitResult::Passed))
        .at(EventKind::Finished);
    assert_eq!(outcome(&feed.state), (Verdict::Failed, None));
    assert_eq!(
        feed.state.steps(),
        [
            StepState::Ended(Verdict::Failed),
            StepState::Waiting,
            StepState::Waiting
        ]
    );
    assert_eq!(feed.state.next_step(), None);

    // "Go on": the next steps run, and the sequence is failed at its end.
    let mut feed = Feed::new(setup(steps.clone(), OnFailure::GoOn));
    feed.at(EventKind::Started)
        .then(error(0))
        .then(EventKind::Finished);
    assert_eq!(feed.state.next_step(), Some(1));
    for _ in 1..3 {
        feed.then(EventKind::Started).then(EventKind::Finished);
    }
    assert_eq!(outcome(&feed.state), (Verdict::Failed, None));
    assert_eq!(
        feed.state.steps(),
        [
            StepState::Ended(Verdict::Failed),
            StepState::Ended(Verdict::Passed),
            StepState::Ended(Verdict::Passed)
        ]
    );

    // "Stop at the first error" overrides "Go on": the run ends at the error, as failed.
    let mut feed = Feed::new(setup(steps, OnFailure::GoOn));
    feed.at(EventKind::Started)
        .then(error(1))
        .at(EventKind::Stopping(StopReason::FirstError))
        .then(EventKind::Finished);
    assert_eq!(feed.state.next_step(), None);
    assert_eq!(
        outcome(&feed.state),
        (
            Verdict::Failed,
            Some(Then::FirstError {
                after: Duration::from_secs(1)
            })
        )
    );
    assert_eq!(feed.state.steps()[1], StepState::Waiting);
}

#[test]
fn rule_17_skipped_steps_are_logged_and_counted() {
    let steps = vec![
        unavailable(Kind::ProcessorDiagnostic),
        selected(Kind::AllCores, &[0]),
        unavailable(Kind::ProcessorDiagnostic),
        selected(Kind::Cooling, &[0]),
    ];
    let mut feed = Feed::new(setup(steps, OnFailure::Stop));
    assert_eq!(feed.state.next_step(), Some(1));
    feed.at(EventKind::Started).then(EventKind::Finished);
    assert_eq!(feed.state.next_step(), Some(3));
    feed.then(EventKind::Started).then(EventKind::Finished);
    let outcome = feed.state.outcome().unwrap();
    assert_eq!((outcome.steps_ran, outcome.steps_skipped), (2, 2));
    assert_eq!(outcome.verdict, Verdict::Passed);
    assert_eq!(
        last_log(&feed.state),
        [
            LogKind::Started,
            LogKind::StepSkipped { step: 0 },
            LogKind::StepFinished { step: 1 },
            LogKind::StepSkipped { step: 2 },
            LogKind::StepFinished { step: 3 },
            LogKind::Ended(Verdict::Passed),
        ]
    );
}

#[test]
fn rule_24_the_step_where_a_run_ended_shows_that_verdict() {
    let steps = vec![
        selected(Kind::AllCores, &[0]),
        selected(Kind::Cooling, &[0]),
        selected(Kind::AllCores, &[0]),
    ];
    let cases = [
        (EventKind::Stopping(StopReason::User), Verdict::Stopped),
        (
            EventKind::Stopping(StopReason::Safety(HOT)),
            Verdict::Aborted(AbortReason::Safety(HOT)),
        ),
        (
            EventKind::Aborted(Abort::GuardFailed),
            Verdict::Aborted(AbortReason::Engine(Abort::GuardFailed)),
        ),
    ];
    for (cut, verdict) in cases {
        let mut feed = Feed::new(setup(steps.clone(), OnFailure::Stop));
        feed.at(EventKind::Started)
            .then(EventKind::Finished)
            .then(EventKind::Started)
            .then(cut)
            .then(EventKind::Finished);
        assert_eq!(
            feed.state.steps(),
            [
                StepState::Ended(Verdict::Passed),
                StepState::Ended(verdict.clone()),
                StepState::Waiting
            ]
        );
        assert_eq!(outcome(&feed.state), (verdict, None));
    }

    let mut feed = Feed::new(setup(steps, OnFailure::Stop));
    feed.at(EventKind::Started)
        .then(EventKind::Finished)
        .then(EventKind::Started)
        .then(EventKind::Interrupted);
    let StepState::Ended(Verdict::Interrupted(interruption)) = &feed.state.steps()[1] else {
        panic!("{:?}", feed.state.steps());
    };
    assert_eq!(interruption.after, Duration::from_secs(3));
    assert_eq!(interruption.place.step, Some(1));
    assert_eq!(feed.state.steps()[2], StepState::Waiting);
}

/// A temperature stop at the user's 90 °C.
const HOT: SafetyStop = SafetyStop::Temperature {
    reached: 90_100,
    limit: Limit {
        millidegrees: 90_000,
        source: LimitSource::User,
    },
};

fn core_by_core(rounds: Option<u64>) -> Setup {
    let turns = vec![
        Turn {
            core: CoreRef {
                package: 0,
                core: 0,
            },
            cpus: vec![0],
        },
        Turn {
            core: CoreRef {
                package: 0,
                core: 1,
            },
            cpus: vec![1],
        },
    ];
    setup(
        vec![StepSetup {
            kind: Kind::CoreByCore,
            layout: Some(Layout::CoreByCore {
                turns,
                skipped: BTreeSet::from([2]),
                rounds,
            }),
        }],
        OnFailure::Stop,
    )
}

fn turn(round: u64, core: u32, started: bool, completed: bool) -> EventKind {
    let core_ref = CoreRef { package: 0, core };
    if started {
        EventKind::TurnStarted {
            round,
            core: core_ref,
            cpus: vec![core],
        }
    } else {
        EventKind::TurnEnded {
            round,
            core: core_ref,
            cpus: vec![core],
            completed,
            load: None,
        }
    }
}

#[test]
fn rule_25_a_core_passes_only_when_all_its_rounds_have_passed() {
    let mut feed = Feed::new(core_by_core(Some(2)));
    feed.at(EventKind::Started).at(turn(0, 0, true, false));
    assert_eq!(
        feed.state.cpus(),
        [
            (0, CpuState::Running),
            (1, CpuState::Waiting),
            (2, CpuState::Skipped),
            (3, CpuState::NotPartOfTest),
        ]
    );
    let place = feed.state.turn().unwrap();
    assert_eq!((place.round, place.index), (0, 0));
    feed.then(turn(0, 0, false, true))
        .at(turn(0, 1, true, false));
    // Between rounds a core that has finished a turn reads "Waiting".
    assert_eq!(feed.state.cpu_state(0), CpuState::Waiting);
    assert_eq!(feed.state.turn().unwrap().index, 1);
    feed.then(turn(0, 1, false, true))
        .at(turn(1, 0, true, false))
        .then(turn(1, 0, false, true));
    assert_eq!(feed.state.cpu_state(0), CpuState::Passed);
    assert_eq!(feed.state.cpu_state(1), CpuState::Waiting);

    // Stopped in the second round: a core with some of its turns reads "No errors before the
    // stop"; one with none, "Not yet tested".
    let mut feed = Feed::new(core_by_core(Some(2)));
    feed.at(EventKind::Started)
        .at(turn(0, 0, true, false))
        .then(turn(0, 0, false, true))
        .at(turn(0, 1, true, false))
        .then(EventKind::Stopping(StopReason::User))
        .at(turn(0, 1, false, false))
        .at(EventKind::Finished);
    assert_eq!(feed.state.cpu_state(0), CpuState::NoErrorsBeforeStop);
    assert_eq!(feed.state.cpu_state(1), CpuState::NotYetTested);
    assert_eq!(outcome(&feed.state).0, Verdict::Stopped);

    // An error in a turn: the core fails, the turn's line says so.
    let mut feed = Feed::new(core_by_core(Some(1)));
    feed.at(EventKind::Started)
        .at(turn(0, 0, true, false))
        .then(error(0))
        .then(turn(0, 0, false, true))
        .at(turn(0, 1, true, false))
        .then(turn(0, 1, false, true))
        .at(EventKind::Finished);
    assert_eq!(feed.state.cpu_state(0), CpuState::Failed);
    assert_eq!(feed.state.cpu_state(1), CpuState::Passed);
    assert!(last_log(&feed.state).contains(&LogKind::TurnEnded {
        core: CoreRef {
            package: 0,
            core: 0
        },
        round: 0,
        failed: true
    }));

    // A run of a time: the rounds it ran decide.
    let mut feed = Feed::new(core_by_core(None));
    feed.at(EventKind::Started)
        .at(turn(0, 0, true, false))
        .then(turn(0, 0, false, true))
        .at(turn(0, 1, true, false))
        .then(turn(0, 1, false, true))
        .at(turn(1, 0, true, false))
        .then(turn(1, 0, false, true))
        .at(EventKind::Finished);
    assert_eq!(feed.state.cpu_state(0), CpuState::Passed);
    assert_eq!(feed.state.cpu_state(1), CpuState::NoErrorsBeforeStop);
}

#[test]
fn rule_33_a_stop_logs_the_request_then_the_end() {
    for by in [StopReason::User, StopReason::WindowClosed, StopReason::Quit] {
        let mut feed = Feed::new(all_cores());
        feed.at(EventKind::Started).then(EventKind::Stopping(by));
        assert_eq!(feed.state.phase(), Phase::Stopping);
        let elapsed = feed.state.elapsed();
        // The time no longer advances while stopping.
        feed.then(EventKind::Verified { unit: Unit::Cpu(0) });
        assert_eq!(feed.state.elapsed(), elapsed);
        feed.then(ended(0, UnitResult::NoErrorsBeforeStop))
            .at(EventKind::Finished);
        assert_eq!(
            last_log(&feed.state),
            [
                LogKind::Started,
                LogKind::Stop(by),
                LogKind::Ended(Verdict::Stopped)
            ]
        );
        let log: Vec<Duration> = feed.state.log().0.map(|entry| entry.at).collect();
        assert_eq!(
            log,
            [
                Duration::ZERO,
                Duration::from_secs(1),
                Duration::from_secs(3)
            ]
        );
    }

    // After an error a stop is the "then" of a failed run; "Ended: …" stays last in its second.
    let mut feed = Feed::new(all_cores());
    feed.at(EventKind::Started)
        .then(error(2))
        .then(EventKind::Stopping(StopReason::User))
        .at(EventKind::Finished);
    assert_eq!(
        outcome(&feed.state),
        (
            Verdict::Failed,
            Some(Then::Stopped {
                by: StopReason::User,
                after: Duration::from_secs(2)
            })
        )
    );
    assert!(matches!(
        last_log(&feed.state).last(),
        Some(LogKind::Ended(Verdict::Failed))
    ));
}

fn memory_error() -> EventKind {
    EventKind::Error(RunError {
        kind: ErrorKind::Memory,
        unit: Unit::Memory,
        detail: ErrorDetail::None,
        output: None,
        temperature: None,
        clock_khz: None,
    })
}

#[test]
fn a_memory_error_fails_the_run_at_once() {
    let memory = || {
        setup(
            vec![StepSetup {
                kind: Kind::Memory,
                layout: Some(Layout::Memory {
                    threads: 1,
                    rounds: None,
                    patterns: Vec::new(),
                }),
            }],
            OnFailure::Stop,
        )
    };
    let mut feed = Feed::new(memory());
    feed.at(EventKind::Started).then(memory_error());
    assert!(feed.state.failed());
    feed.then(EventKind::Interrupted);
    let (verdict, then) = outcome(&feed.state);
    assert_eq!(verdict, Verdict::Failed);
    assert!(matches!(then, Some(Then::Interrupted(_))), "{then:?}");

    let mut feed = Feed::new(memory());
    feed.at(EventKind::Started)
        .then(memory_error())
        .then(EventKind::Stopping(StopReason::User))
        .then(EventKind::Finished);
    assert_eq!(
        outcome(&feed.state),
        (
            Verdict::Failed,
            Some(Then::Stopped {
                by: StopReason::User,
                after: Duration::from_secs(2)
            })
        )
    );
}

#[test]
fn a_step_passes_only_when_every_unit_passed() {
    let mut feed = Feed::new(all_cores());
    feed.at(EventKind::Started)
        .then(ended(0, UnitResult::Passed))
        .at(ended(1, UnitResult::NoErrorsBeforeStop))
        .at(ended(2, UnitResult::Passed))
        .at(EventKind::Finished);
    assert_eq!(
        outcome(&feed.state).0,
        Verdict::Aborted(AbortReason::NothingVerified)
    );
    assert_eq!(feed.state.cpu_state(1), CpuState::NoErrorsBeforeStop);
}

#[test]
fn a_switch_to_battery_with_the_preference_off_is_an_event() {
    let mut feed = Feed::new(all_cores());
    feed.at(EventKind::Started)
        .then(EventKind::SwitchedToBattery);
    assert_eq!(feed.state.phase(), Phase::Running);
    feed.then(EventKind::Finished);
    assert_eq!(outcome(&feed.state), (Verdict::Passed, None));
    assert_eq!(
        last_log(&feed.state),
        [
            LogKind::Started,
            LogKind::SwitchedToBattery,
            LogKind::Ended(Verdict::Passed)
        ]
    );
}

#[test]
fn an_error_keeps_its_moment_and_throttling_is_an_event() {
    let mut feed = Feed::new(all_cores());
    feed.at(EventKind::Started)
        .then(EventKind::Throttled {
            duration: Duration::from_secs(14),
        })
        .then(EventKind::Error(RunError {
            kind: ErrorKind::WrongResult,
            unit: Unit::Cpu(1),
            detail: ErrorDetail::None,
            output: None,
            temperature: Some(81_500),
            clock_khz: Some(4_200_000),
        }))
        .then(EventKind::Error(RunError {
            kind: ErrorKind::ReportedByKernel,
            unit: Unit::Machine,
            detail: ErrorDetail::Kernel {
                counter: "machine check".to_owned(),
                by: 2,
            },
            output: None,
            temperature: Some(82_000),
            clock_khz: None,
        }));
    let (errors, dropped) = feed.state.errors();
    assert_eq!(dropped, 0);
    assert_eq!(errors.len(), 2);
    assert_eq!(errors[0].at, Duration::from_secs(2));
    assert_eq!(errors[0].cpus, [1]);
    assert_eq!(errors[0].temperature, Some(81_500));
    assert_eq!(errors[0].clock_khz, Some(4_200_000));
    assert_eq!(errors[1].clock_khz, None);
    let counts = feed.state.counts();
    assert_eq!((counts.processor, counts.memory, counts.kernel), (1, 0, 2));
    assert!(last_log(&feed.state).contains(&LogKind::Throttled {
        duration: Duration::from_secs(14)
    }));
    assert!(feed.state.failed());
}

#[test]
fn an_error_keeps_the_size_its_cpu_runs() {
    let mut feed = Feed::new(all_cores());
    feed.at(EventKind::Started)
        .at(EventKind::EngineStarted {
            unit: Unit::Cpu(0),
            pid: 100,
            fft_kilo: Some(6_144),
        })
        .at(EventKind::EngineStarted {
            unit: Unit::Cpu(1),
            pid: 101,
            fft_kilo: None,
        })
        .then(error(0))
        .then(error(1));
    let (errors, _dropped) = feed.state.errors();
    assert_eq!(errors[0].fft_kilo, Some(6_144));
    assert_eq!(errors[1].fft_kilo, None);
}

#[test]
fn an_error_counts_its_time_into_its_step_from_the_steps_start() {
    let steps = vec![
        selected(Kind::AllCores, &[0, 1]),
        selected(Kind::AllCores, &[0, 1]),
    ];
    let mut feed = Feed::new(setup(steps, OnFailure::GoOn));
    feed.at(EventKind::Started)
        .then(ended(0, UnitResult::Passed))
        .at(ended(1, UnitResult::Passed))
        .at(EventKind::Finished)
        .then(EventKind::Started)
        .then(error(0));
    let (errors, _dropped) = feed.state.errors();
    assert_eq!(errors[0].step, 1);
    assert_eq!(errors[0].at, Duration::from_secs(3));
    assert_eq!(errors[0].into_step, Duration::from_secs(1));
}

#[test]
fn memory_prepares_then_runs_on_its_threads() {
    let steps = vec![StepSetup {
        kind: Kind::Memory,
        layout: Some(Layout::Memory {
            threads: 2,
            rounds: None,
            patterns: Vec::new(),
        }),
    }];
    let mut feed = Feed::new(setup(steps, OnFailure::Stop));
    feed.at(EventKind::Started).at(EventKind::MemoryPreparing {
        bytes: 1 << 30,
        target_bytes: 4 << 30,
    });
    assert_eq!(feed.state.phase(), Phase::Preparing);
    assert_eq!(feed.state.preparing(), Some((1 << 30, 4 << 30)));
    assert_eq!(feed.state.cpu_state(0), CpuState::Idle);
    feed.then(EventKind::MemoryTaken {
        bytes: 4 << 30,
        locked_bytes: 1 << 20,
    });
    assert_eq!(feed.state.phase(), Phase::Running);
    assert_eq!(
        feed.state.cpus(),
        [
            (0, CpuState::Running),
            (1, CpuState::Running),
            (2, CpuState::Idle),
            (3, CpuState::Idle),
        ]
    );
    feed.then(EventKind::MemoryProgress {
        bytes: 1 << 33,
        rate: 1 << 30,
        errors: 3,
        test: Some(Pattern::MirrorCopy),
        round: Some(1),
        swap_used_kib: Some(2048),
        swap_total_kib: Some(16 << 20),
        pressure: Some(2.5),
        available_kib: Some(8 << 20),
    })
    .then(EventKind::MemoryRound { first: 1, last: 1 });
    let memory = feed.state.memory().unwrap();
    assert_eq!(memory.test, Some(Pattern::MirrorCopy));
    assert_eq!((memory.round, memory.rounds_finished), (Some(1), 1));
    assert_eq!(
        (memory.swap_used_kib, memory.swap_total_kib),
        (Some(2048), Some(16 << 20))
    );
    assert_eq!(
        (memory.pressure, memory.available_kib),
        (Some(2.5), Some(8 << 20))
    );
    assert!(last_log(&feed.state).contains(&LogKind::MemoryRound { first: 1, last: 1 }));
    // Memory seconds are no self-tests.
    feed.then(EventKind::Verified { unit: Unit::Memory });
    assert_eq!(feed.state.self_tests(0), None);
    feed.then(EventKind::Finished);
    assert_eq!(feed.state.counts().memory, 3);
    assert_eq!(outcome(&feed.state).0, Verdict::Failed);
}

#[test]
fn each_memory_step_keeps_its_locked_bytes_past_the_log() {
    let memory = || StepSetup {
        kind: Kind::Memory,
        layout: Some(Layout::Memory {
            threads: 2,
            rounds: None,
            patterns: Vec::new(),
        }),
    };
    let mut feed = Feed::new(setup(vec![memory(), memory()], OnFailure::GoOn));
    feed.at(EventKind::Started);
    assert_eq!(feed.state.locked_bytes(), None);
    feed.then(EventKind::MemoryTaken {
        bytes: 4 << 30,
        locked_bytes: 1 << 20,
    });
    // More lines than the log keeps: the MemoryTaken line drops out of it.
    for round in 0..=u64::try_from(LOG_CAP).unwrap() {
        feed.then(EventKind::MemoryRound {
            first: round,
            last: round,
        });
    }
    assert!(
        !last_log(&feed.state)
            .iter()
            .any(|kind| matches!(kind, LogKind::MemoryTaken { .. }))
    );
    assert_eq!(feed.state.locked_bytes(), Some(1 << 20));
    // The next step locks nothing until it has taken its own memory.
    feed.then(EventKind::Ended {
        unit: Unit::Memory,
        result: UnitResult::Passed,
    })
    .then(EventKind::Finished)
    .then(EventKind::Started);
    assert_eq!(feed.state.locked_bytes(), None);
    feed.then(EventKind::MemoryTaken {
        bytes: 4 << 30,
        locked_bytes: 2 << 20,
    });
    assert_eq!(feed.state.locked_bytes(), Some(2 << 20));
}

#[test]
fn a_journal_line_of_memory_progress_written_before_its_detail_loads() {
    let line = r#"{"memory_progress":{"bytes":8,"rate":4,"errors":0}}"#;
    let kind: EventKind = serde_json::from_str(line).unwrap();
    assert_eq!(
        kind,
        EventKind::MemoryProgress {
            bytes: 8,
            rate: 4,
            errors: 0,
            test: None,
            round: None,
            swap_used_kib: None,
            swap_total_kib: None,
            pressure: None,
            available_kib: None,
        }
    );
    let layout: Layout = serde_json::from_str(r#"{"memory":{"threads":2}}"#).unwrap();
    assert_eq!(
        layout,
        Layout::Memory {
            threads: 2,
            rounds: None,
            patterns: Vec::new()
        }
    );
}

#[test]
fn self_tests_are_counted_per_cpu_and_per_step() {
    let mut feed = Feed::new(setup(
        vec![
            selected(Kind::AllCores, &[0, 1]),
            selected(Kind::ProcessorDiagnostic, &[0, 1, 2]),
        ],
        OnFailure::GoOn,
    ));
    feed.at(EventKind::Started)
        .then(EventKind::Verified { unit: Unit::Cpu(0) })
        .then(EventKind::Verified { unit: Unit::Cpu(0) })
        .then(EventKind::Verified { unit: Unit::Cpu(1) });
    let zero = feed.state.self_tests(0).unwrap();
    assert_eq!(zero.count, 2);
    assert_eq!(feed.state.self_tests(1).unwrap().count, 1);
    assert!(feed.state.self_tests(1).unwrap().last > zero.last);
    assert_eq!(feed.state.self_tests(2), None);
    feed.then(EventKind::Ended {
        unit: Unit::Cpu(0),
        result: UnitResult::Passed,
    })
    .then(EventKind::Ended {
        unit: Unit::Cpu(1),
        result: UnitResult::Passed,
    })
    .then(EventKind::Finished)
    .then(EventKind::Started)
    .then(EventKind::Verified {
        unit: Unit::Diagnostic,
    });
    // A new step counts afresh; a diagnostic test counts on each of its CPUs.
    for cpu in [0, 1, 2] {
        assert_eq!(feed.state.self_tests(cpu).unwrap().count, 1, "CPU {cpu}");
    }
}

#[test]
fn an_interrupted_run_after_an_error_is_failed_then_interrupted() {
    let mut feed = Feed::new(core_by_core(Some(2)));
    feed.at(EventKind::Started)
        .at(turn(0, 0, true, false))
        .then(error(0))
        .then(EventKind::Interrupted);
    let (verdict, then) = outcome(&feed.state);
    assert_eq!(verdict, Verdict::Failed);
    let Some(Then::Interrupted(interruption)) = then else {
        panic!("{then:?}");
    };
    assert_eq!(interruption.after, Duration::from_secs(2));
    let place = interruption.place.turn.unwrap();
    assert_eq!((place.round, place.into_turn), (0, Duration::from_secs(2)));
    assert_eq!(interruption.place.step, None);
}

#[test]
fn nothing_verified_is_never_a_pass() {
    let mut feed = Feed::new(setup(
        vec![selected(Kind::ProcessorDiagnostic, &[0, 1])],
        OnFailure::Stop,
    ));
    feed.at(EventKind::Started)
        .then(EventKind::Ended {
            unit: Unit::Diagnostic,
            result: UnitResult::NothingVerified,
        })
        .at(EventKind::Finished);
    assert_eq!(
        outcome(&feed.state).0,
        Verdict::Aborted(AbortReason::NothingVerified)
    );
    assert_eq!(feed.state.cpu_state(0), CpuState::NoErrorsBeforeStop);
}

fn any_event() -> impl Strategy<Value = EventKind> {
    prop_oneof![
        Just(EventKind::Started),
        Just(EventKind::Finished),
        Just(EventKind::Interrupted),
        (0_u32..4).prop_map(error),
        Just(memory_error()),
        (1_u64..3).prop_map(|by| EventKind::Error(RunError {
            kind: ErrorKind::ReportedByKernel,
            unit: Unit::Machine,
            detail: ErrorDetail::Kernel {
                counter: "machine check".to_owned(),
                by,
            },
            output: None,
            temperature: None,
            clock_khz: None,
        })),
        (0_u32..4, 0_u8..5).prop_map(|(cpu, result)| ended(
            cpu,
            match result {
                0 => UnitResult::Passed,
                1 => UnitResult::Failed,
                2 => UnitResult::NoErrorsBeforeStop,
                3 => UnitResult::NothingVerified,
                _ => UnitResult::Aborted,
            }
        )),
        (0_u8..5).prop_map(|reason| EventKind::Stopping(match reason {
            0 => StopReason::User,
            1 => StopReason::Quit,
            2 => StopReason::WindowClosed,
            3 => StopReason::FirstError,
            _ => StopReason::Safety(SafetyStop::Battery),
        })),
        Just(EventKind::Aborted(Abort::NotStarted)),
        (0_u64..3, 0_u32..2, any::<bool>(), any::<bool>())
            .prop_map(|(round, core, started, completed)| turn(round, core, started, completed)),
        Just(EventKind::MemoryTaken {
            bytes: 1,
            locked_bytes: 0
        }),
    ]
}

proptest! {
    #[test]
    fn a_run_that_failed_never_changes_back(
        events in prop::collection::vec(any_event(), 1..60),
        sequence in any::<bool>(),
    ) {
        let steps = if sequence {
            vec![
                selected(Kind::AllCores, &[0, 1, 2, 3]),
                unavailable(Kind::ProcessorDiagnostic),
                core_by_core(Some(2)).steps.remove(0),
            ]
        } else {
            vec![selected(Kind::AllCores, &[0, 1, 2])]
        };
        let mut feed = Feed::new(setup(steps, OnFailure::GoOn));
        let mut failed_cpus = BTreeSet::new();
        let mut failed_steps = BTreeSet::new();
        for event in events {
            feed.then(event);
            let state = &feed.state;
            if !failed_cpus.is_empty() {
                prop_assert!(state.failed());
            }
            for (cpu, cpu_state) in state.cpus() {
                if failed_cpus.contains(&cpu) {
                    prop_assert_eq!(cpu_state, CpuState::Failed);
                }
                if cpu_state == CpuState::Failed {
                    failed_cpus.insert(cpu);
                }
            }
            for (step, step_state) in state.steps().into_iter().enumerate() {
                if failed_steps.contains(&step) {
                    prop_assert_eq!(&step_state, &StepState::Ended(Verdict::Failed));
                }
                if step_state == StepState::Ended(Verdict::Failed) {
                    failed_steps.insert(step);
                }
            }
            if state.failed() && let Some(outcome) = state.outcome() {
                prop_assert_eq!(&outcome.verdict, &Verdict::Failed);
            }
        }
    }
}

fn core(core: u32) -> CoreRef {
    CoreRef { package: 0, core }
}

fn kernel_error() -> EventKind {
    EventKind::Error(RunError {
        kind: ErrorKind::ReportedByKernel,
        unit: Unit::Machine,
        detail: ErrorDetail::Kernel {
            counter: "machine check".to_owned(),
            by: 1,
        },
        output: None,
        temperature: None,
        clock_khz: None,
    })
}

/// The end of a turn cut short, in the supervisor's order: the turn, the unit, then the step.
fn cut_turn(feed: &mut Feed, core: u32, result: UnitResult) {
    feed.at(turn(0, core, false, false))
        .at(ended(core, result))
        .at(EventKind::Finished);
}

#[test]
fn a_run_that_passed_has_no_affected_core() {
    let mut feed = Feed::new(core_by_core(Some(1)));
    feed.at(EventKind::Started);
    for cpu in 0..2 {
        feed.then(turn(0, cpu, true, false))
            .then(turn(0, cpu, false, true));
    }
    feed.at(ended(0, UnitResult::Passed))
        .at(ended(1, UnitResult::Passed))
        .at(EventKind::Finished);
    assert_eq!(outcome(&feed.state).0, Verdict::Passed);
    assert!(feed.state.affected_cores().is_empty());
    assert_eq!(feed.state.affected_step(), None);
}

#[test]
fn the_cores_with_a_processor_error_are_affected() {
    let mut feed = Feed::new(all_cores());
    feed.at(EventKind::Started)
        .then(error(1))
        .then(ended(1, UnitResult::Failed))
        .at(ended(0, UnitResult::Passed))
        .at(EventKind::Finished);
    assert_eq!(outcome(&feed.state).0, Verdict::Failed);
    assert_eq!(feed.state.affected_cores(), &BTreeSet::from([core(1)]));
    assert_eq!(feed.state.affected_step(), Some(0));
}

#[test]
fn the_core_whose_turn_ran_when_the_machine_froze_is_affected() {
    let mut feed = Feed::new(core_by_core(Some(1)));
    feed.at(EventKind::Started)
        .then(turn(0, 0, true, false))
        .then(turn(0, 0, false, true))
        .then(turn(0, 1, true, false))
        .then(EventKind::Interrupted);
    assert!(matches!(outcome(&feed.state).0, Verdict::Interrupted(_)));
    assert_eq!(feed.state.affected_cores(), &BTreeSet::from([core(1)]));
}

#[test]
fn a_failed_core_and_a_freeze_on_another_are_both_affected() {
    let mut feed = Feed::new(core_by_core(Some(1)));
    feed.at(EventKind::Started)
        .then(turn(0, 0, true, false))
        .then(error(0))
        .then(turn(0, 0, false, false))
        .at(ended(0, UnitResult::Failed))
        .then(turn(0, 1, true, false))
        .then(EventKind::Interrupted);
    let (verdict, then) = outcome(&feed.state);
    assert_eq!(verdict, Verdict::Failed);
    assert!(matches!(then, Some(Then::Interrupted(_))), "{then:?}");
    assert_eq!(
        feed.state.affected_cores(),
        &BTreeSet::from([core(0), core(1)])
    );
}

#[test]
fn the_core_whose_turn_an_abort_or_a_safety_stop_cut_is_affected() {
    for cut in [
        EventKind::Aborted(Abort::GuardFailed),
        EventKind::Stopping(StopReason::Safety(HOT)),
    ] {
        let mut feed = Feed::new(core_by_core(Some(1)));
        feed.at(EventKind::Started)
            .then(turn(0, 0, true, false))
            .then(turn(0, 0, false, true))
            .then(turn(0, 1, true, false))
            .then(cut.clone());
        // The turn closes after the cut: the core was taken when the cut arrived.
        cut_turn(&mut feed, 1, UnitResult::Aborted);
        assert!(
            matches!(outcome(&feed.state).0, Verdict::Aborted(_)),
            "{cut:?}"
        );
        assert_eq!(
            feed.state.affected_cores(),
            &BTreeSet::from([core(1)]),
            "{cut:?}"
        );
    }
}

#[test]
fn a_stop_by_the_user_affects_no_core() {
    let mut feed = Feed::new(core_by_core(Some(1)));
    feed.at(EventKind::Started)
        .then(turn(0, 0, true, false))
        .then(EventKind::Stopping(StopReason::User));
    cut_turn(&mut feed, 0, UnitResult::NoErrorsBeforeStop);
    assert_eq!(outcome(&feed.state).0, Verdict::Stopped);
    assert!(feed.state.affected_cores().is_empty());
}

#[test]
fn an_error_of_the_machine_affects_the_core_whose_turn_ran() {
    let mut feed = Feed::new(core_by_core(Some(1)));
    feed.at(EventKind::Started)
        .then(turn(0, 0, true, false))
        .then(kernel_error())
        .then(turn(0, 0, false, false))
        .at(ended(0, UnitResult::Passed))
        .then(turn(0, 1, true, false))
        .then(turn(0, 1, false, true))
        .at(ended(1, UnitResult::Passed))
        .at(EventKind::Finished);
    assert_eq!(outcome(&feed.state).0, Verdict::Failed);
    assert_eq!(feed.state.affected_cores(), &BTreeSet::from([core(0)]));
    // The error itself stays the machine's.
    assert!(feed.state.failed_cores().is_empty());
}

#[test]
fn past_the_cap_on_error_details_the_cores_are_still_gathered() {
    let mut feed = Feed::new(all_cores());
    feed.at(EventKind::Started);
    for _ in 0..engine::state::ERROR_CAP {
        feed.at(error(0));
    }
    feed.then(error(1));
    assert_eq!(feed.state.errors().1, 1);
    assert_eq!(
        feed.state.affected_cores(),
        &BTreeSet::from([core(0), core(1)])
    );
}

#[test]
fn the_step_of_the_first_affected_core_is_kept() {
    let mut feed = Feed::new(setup(
        vec![
            selected(Kind::AllCores, &[0, 1]),
            selected(Kind::AllCores, &[0, 1]),
        ],
        OnFailure::GoOn,
    ));
    feed.at(EventKind::Started)
        .then(ended(0, UnitResult::Passed))
        .at(ended(1, UnitResult::Passed))
        .at(EventKind::Finished)
        .then(EventKind::Started)
        .then(error(0))
        .then(error(1));
    assert_eq!(feed.state.affected_step(), Some(1));
}
