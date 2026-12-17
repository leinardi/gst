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

use std::{collections::BTreeSet, rc::Rc, time::Duration};

use engine::{
    driver::ramtest::{MemoryError, Reread},
    sequence::OnFailure,
    state::{Layout, RunState, Setup, StepSetup},
    supervisor::{
        ErrorDetail, ErrorKind, EventKind, RunError, RunEvent, SafetyStop, StopReason, Unit,
    },
    test::{CoreRef, Kind as TestKind, Pattern},
};

use super::*;

const fn secs(secs: u64) -> Duration {
    Duration::from_secs(secs)
}

/// Eight cores of two threads: CPU n and n + 8 on core n.
fn setup(kind: TestKind, layout: Layout) -> Setup {
    Setup {
        steps: vec![StepSetup {
            kind,
            layout: Some(layout),
        }],
        on_failure: OnFailure::GoOn,
        cpus: (0..16).collect(),
        cores: (0..16)
            .map(|cpu| {
                (
                    cpu,
                    CoreRef {
                        package: 0,
                        core: cpu % 8,
                    },
                )
            })
            .collect(),
    }
}

fn all_cores() -> Setup {
    setup(
        TestKind::AllCores,
        Layout::Selected {
            cpus: (0..16).collect::<BTreeSet<u32>>(),
        },
    )
}

fn run(setup: Setup, events: Vec<(u64, EventKind)>) -> RunState {
    let mut state = RunState::new(setup);
    for (at, kind) in events {
        state.apply(&RunEvent {
            generation: 1,
            at: secs(at),
            kind,
        });
    }
    state
}

fn cpu_error(cpu: u32) -> EventKind {
    EventKind::Error(RunError {
        kind: ErrorKind::WrongResult,
        unit: Unit::Cpu(cpu),
        detail: ErrorDetail::None,
        output: None,
        temperature: None,
        clock_khz: None,
    })
}

fn memory_error() -> EventKind {
    EventKind::Error(RunError {
        kind: ErrorKind::Memory,
        unit: Unit::Memory,
        detail: ErrorDetail::Memory(Box::new(MemoryError {
            test: Pattern::MovingInversions,
            thread: 3,
            round: 1,
            address: 0x7f3a_5c2e_1040,
            source: None,
            expected: u64::MAX,
            actual: u64::MAX ^ (1 << 14),
            difference: 1 << 14,
            reread: u64::MAX,
            reread_kind: Reread::Correct,
        })),
        output: None,
        temperature: None,
        clock_khz: None,
    })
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

/// The first error of a run of all cores that found `error`.
fn first(error: EventKind, stops: bool) -> Notification {
    let state = run(all_cores(), vec![(0, EventKind::Started), (10, error)]);
    let entry = state.errors().0.first().expect("an error").clone();
    first_error(&entry, &state, stops)
}

#[test]
fn a_processor_error_names_its_core_and_offers_stop() {
    assert_eq!(
        first(cpu_error(11), false),
        Notification {
            title: "Error Found on Core 3".to_owned(),
            body: "CPU 11 (core 3): wrong result. The test continues, to find every failing core."
                .to_owned(),
            stop_test: true,
        }
    );
}

#[test]
fn a_memory_error_and_one_of_the_kernel_name_no_core() {
    assert_eq!(
        first(memory_error(), false),
        Notification {
            title: "Error Found".to_owned(),
            body: "Memory: 1 error in “Moving inversions”. The test goes on, to count every error."
                .to_owned(),
            stop_test: true,
        }
    );
    // Rule 34: the kernel's error names its count.
    assert_eq!(
        first(kernel_error(), false),
        Notification {
            title: "Error Found".to_owned(),
            body: "Kernel: 1 machine check. The test continues.".to_owned(),
            stop_test: true,
        }
    );
}

#[test]
fn a_run_that_stops_at_its_first_error_says_so_and_offers_no_stop() {
    assert_eq!(
        first(cpu_error(2), true),
        Notification {
            title: "Error Found on Core 2".to_owned(),
            body: "CPU 2 (core 2): wrong result. The test stops.".to_owned(),
            stop_test: false,
        }
    );
    assert_eq!(
        first(memory_error(), true).body,
        "Memory: 1 error in “Moving inversions”. The test stops."
    );
}

#[test]
fn keeps_testing_names_the_run() {
    assert_eq!(
        keeps_testing("All Cores"),
        Notification {
            title: "Cautes Keeps Testing".to_owned(),
            body: "All Cores goes on in the background. The Cautes icon in the top bar shows the window or stops the test."
                .to_owned(),
            stop_test: true,
        }
    );
}

fn ended(events: Vec<(u64, EventKind)>) -> Option<(EndPreference, Notification)> {
    let mut all = vec![(0, EventKind::Started)];
    all.extend(events);
    end(
        "All Cores",
        &run(all_cores(), all),
        TemperatureUnit::Celsius,
    )
}

fn end_of(events: Vec<(u64, EventKind)>) -> (EndPreference, String, String) {
    let (preference, notification) = ended(events).expect("an end");
    assert!(!notification.stop_test, "an end offers only Show");
    (preference, notification.title, notification.body)
}

#[test]
fn each_end_has_its_title_and_the_verdicts_sentence() {
    assert_eq!(
        end_of(vec![(3600, EventKind::Finished)]),
        (
            EndPreference::End,
            "Test Passed".to_owned(),
            "All Cores. No errors in 1 h.".to_owned()
        )
    );
    assert_eq!(
        end_of(vec![
            (120, EventKind::Stopping(StopReason::User)),
            (120, EventKind::Finished)
        ]),
        (
            EndPreference::End,
            "Test Stopped".to_owned(),
            "All Cores. Stopped after 2 min, no errors so far.".to_owned()
        )
    );
    assert_eq!(
        end_of(vec![
            (10, cpu_error(3)),
            (20, cpu_error(13)),
            (3600, EventKind::Finished)
        ]),
        (
            EndPreference::End,
            "Test Failed: 2 Errors".to_owned(),
            "All Cores. 2 errors on 2 cores: core 3 (wrong result), core 5 (wrong result)."
                .to_owned()
        )
    );
    assert_eq!(
        end_of(vec![(10, cpu_error(3)), (3600, EventKind::Finished)]).1,
        "Test Failed: 1 Error"
    );
}

#[test]
fn a_safety_stop_is_notified_under_its_own_preference_unless_the_run_had_failed() {
    let battery = || {
        (
            30,
            EventKind::Stopping(StopReason::Safety(SafetyStop::Battery)),
        )
    };
    assert_eq!(
        end_of(vec![battery(), (30, EventKind::Finished)]),
        (
            EndPreference::SafetyStop,
            "Test Aborted: Switched to Battery".to_owned(),
            "All Cores. The laptop switched to battery 30 s into the run.".to_owned()
        )
    );
    // Rule 34: failed, then aborted, is the end of a failed run.
    let (preference, title, body) = end_of(vec![
        (10, cpu_error(3)),
        battery(),
        (30, EventKind::Finished),
    ]);
    assert_eq!(preference, EndPreference::End);
    assert_eq!(title, "Test Failed: 1 Error");
    assert!(
        body.starts_with("All Cores. 1 error on 1 core: core 3 (wrong result). Then aborted"),
        "{body}"
    );
}

#[test]
fn a_run_not_done_or_interrupted_sends_no_end() {
    assert_eq!(ended(vec![]), None);
    assert_eq!(ended(vec![(600, EventKind::Interrupted)]), None);
}

#[test]
fn a_target_reads_back_what_it_writes() {
    let target = Target {
        kind: Kind::End,
        token: RunToken::in_process(0xab, 4),
        record: Some("2026-12-14T18-00-00".to_owned()),
    };
    assert_eq!(
        target.to_string(),
        "end|00000000000000ab:4|2026-12-14T18-00-00"
    );
    assert_eq!(Target::parse(&target.to_string()), Some(target));
    let bare = Target {
        kind: Kind::KeepsTesting,
        token: RunToken::in_process(1, 1),
        record: None,
    };
    assert_eq!(Target::parse(&bare.to_string()), Some(bare));
    for text in ["", "end", "end|1:1", "other|1:1|", "end|x|", "end|1|"] {
        assert_eq!(Target::parse(text), None, "{text:?}");
    }
}

/// A process's notifications, sent to `recording`.
fn process(recording: &Rc<Recording>, nonce: u64) -> Notifications {
    Notifications::new(Rc::clone(recording) as Rc<dyn Notifier>, nonce)
}

fn target(kind: Kind, token: RunToken) -> Target {
    Target {
        kind,
        token,
        record: None,
    }
}

fn shown(recording: &Recording) -> Vec<Kind> {
    Kind::ALL
        .into_iter()
        .filter(|kind| recording.shown(*kind).is_some())
        .collect()
}

#[test]
fn a_runs_life_sends_and_withdraws_by_stable_id() {
    let recording = Rc::new(Recording::default());
    let notifications = process(&recording, 1);
    let run = RunToken::in_process(1, 1);
    notifications.run_started();
    notifications.send(
        Kind::KeepsTesting,
        keeps_testing("All Cores"),
        target(Kind::KeepsTesting, run),
    );
    notifications.send(
        Kind::FirstError,
        first(cpu_error(11), false),
        target(Kind::FirstError, run),
    );
    assert_eq!(shown(&recording), [Kind::KeepsTesting, Kind::FirstError]);
    // Stopping: both are sent again, without "Stop Test".
    notifications.stopping(run);
    for kind in [Kind::KeepsTesting, Kind::FirstError] {
        let again = recording.shown(kind).expect("still shown");
        assert!(!again.notification.stop_test, "{kind:?}");
        assert_eq!(again.target.token, run);
    }
    notifications.withdraw(Kind::KeepsTesting);
    assert_eq!(shown(&recording), [Kind::FirstError]);
    // The next run withdraws what is left.
    notifications.run_started();
    assert_eq!(shown(&recording), [] as [crate::notify::Kind; 0]);
}

#[test]
fn stopping_leaves_another_runs_notifications_alone() {
    let recording = Rc::new(Recording::default());
    let notifications = process(&recording, 1);
    let run = RunToken::in_process(1, 1);
    notifications.send(
        Kind::KeepsTesting,
        keeps_testing("All Cores"),
        target(Kind::KeepsTesting, run),
    );
    notifications.stopping(RunToken::in_process(1, 2));
    assert!(
        recording
            .shown(Kind::KeepsTesting)
            .is_some_and(|shown| shown.notification.stop_test)
    );
}

#[test]
fn an_action_is_current_only_for_the_run_that_owns_its_kind() {
    let recording = Rc::new(Recording::default());
    let notifications = process(&recording, 1);
    let first_run = RunToken::in_process(1, 1);
    let second_run = RunToken::in_process(1, 2);
    notifications.send(
        Kind::KeepsTesting,
        keeps_testing("All Cores"),
        target(Kind::KeepsTesting, second_run),
    );
    assert_eq!(
        notifications.owner(&target(Kind::KeepsTesting, second_run)),
        Owner::Current
    );
    assert_eq!(
        notifications.owner(&target(Kind::KeepsTesting, first_run)),
        Owner::Stale,
        "run A's action after run B sent its own"
    );
    assert_eq!(
        notifications.owner(&target(Kind::FirstError, first_run)),
        Owner::Stale,
        "this process's own, already withdrawn"
    );
    assert_eq!(
        notifications.owner(&target(Kind::KeepsTesting, RunToken::in_process(2, 1))),
        Owner::Stale,
        "another process's, of a kind this one has sent"
    );
    assert_eq!(
        notifications.owner(&target(Kind::End, RunToken::in_process(2, 1))),
        Owner::Cold,
        "another process's, of a kind this one has not sent"
    );
}

#[test]
fn a_new_process_withdraws_and_replaces_the_notifications_of_the_one_before() {
    // The desktop keeps them by stable ID, across processes.
    let recording = Rc::new(Recording::default());
    let before = process(&recording, 1);
    let old_run = RunToken::in_process(1, 1);
    before.send(
        Kind::End,
        Notification {
            title: "Test Passed".to_owned(),
            body: "All Cores. No errors in 1 h.".to_owned(),
            stop_test: false,
        },
        target(Kind::End, old_run),
    );
    before.send(
        Kind::FirstError,
        first(cpu_error(1), false),
        target(Kind::FirstError, old_run),
    );
    let after = process(&recording, 2);
    let new_run = RunToken::in_process(2, 1);
    after.send(
        Kind::FirstError,
        first(cpu_error(4), false),
        target(Kind::FirstError, new_run),
    );
    assert_eq!(
        recording
            .shown(Kind::FirstError)
            .map(|shown| shown.target.token),
        Some(new_run),
        "the same kind replaces the old one"
    );
    assert_eq!(after.owner(&target(Kind::End, old_run)), Owner::Cold);
    after.run_started();
    assert!(shown(&recording).is_empty(), "a new run withdraws them all");
}

#[test]
fn an_error_of_no_cpu_names_no_core() {
    let state = run(
        all_cores(),
        vec![
            (0, EventKind::Started),
            (
                10,
                EventKind::Error(RunError {
                    kind: ErrorKind::DiagnosticFailure,
                    unit: Unit::Diagnostic,
                    detail: ErrorDetail::None,
                    output: None,
                    temperature: None,
                    clock_khz: None,
                }),
            ),
        ],
    );
    let entry = state.errors().0.first().expect("an error").clone();
    let notification = first_error(&entry, &state, false);
    assert_eq!(notification.title, "Error Found");
    assert!(
        notification.body.ends_with(". The test continues."),
        "{}",
        notification.body
    );
}

/// The setup of all cores on the demo's `machine`, its CPUs on their cores as a run plans them.
fn machine_setup(machine: crate::demo::Machine) -> Setup {
    let snapshot = machine.snapshot();
    let cpus: Vec<u32> = snapshot.topology.cpus.iter().map(|cpu| cpu.id).collect();
    let cores = engine::plan::cores_in_sequence(&snapshot.topology)
        .into_iter()
        .flat_map(|core| {
            let reference = CoreRef {
                package: core.package,
                core: core.id,
            };
            core.cpus
                .iter()
                .map(move |cpu| (cpu, reference))
                .collect::<Vec<_>>()
        })
        .collect();
    Setup {
        steps: vec![StepSetup {
            kind: TestKind::AllCores,
            layout: Some(Layout::Selected {
                cpus: cpus.iter().copied().collect(),
            }),
        }],
        on_failure: OnFailure::GoOn,
        cpus,
        cores,
    }
}

#[test]
fn the_first_error_of_each_machine_names_the_core_of_its_cpu() {
    use crate::demo::Machine;
    let cases = [
        (
            Machine::Desktop,
            "Error Found on Core 15",
            "CPU 31 (core 15): wrong result. The test continues, to find every failing core.",
        ),
        (
            Machine::HybridLaptop,
            "Error Found on Core 31",
            "CPU 19 (core 31): wrong result. The test continues, to find every failing core.",
        ),
        (
            Machine::OlderLaptop,
            "Error Found on Core 1",
            "CPU 3 (core 1): wrong result. The test continues, to find every failing core.",
        ),
        (
            Machine::Workstation,
            "Error Found on Core 31",
            "CPU 127 (core 31): wrong result. The test continues, to find every failing core.",
        ),
        (
            Machine::Virtual,
            "Error Found on Core 1",
            "CPU 1 (core 1): wrong result. The test continues, to find every failing core.",
        ),
    ];
    let mut found = Vec::new();
    for (machine, _, _) in cases {
        let setup = machine_setup(machine);
        let last = *setup.cpus.last().expect("a CPU");
        let state = run(setup, vec![(0, EventKind::Started), (10, cpu_error(last))]);
        let entry = state.errors().0.first().expect("an error").clone();
        let notification = first_error(&entry, &state, false);
        found.push((machine, notification.title, notification.body));
    }
    let expected: Vec<_> = cases
        .iter()
        .map(|(machine, title, body)| (*machine, (*title).to_owned(), (*body).to_owned()))
        .collect();
    assert_eq!(found, expected);
}

#[test]
fn a_sequence_ends_with_its_steps_counted() {
    let mut setup = all_cores();
    setup.steps.push(StepSetup {
        kind: TestKind::Memory,
        layout: Some(Layout::Memory {
            threads: 2,
            rounds: Some(1),
            patterns: Vec::new(),
        }),
    });
    let mut state = RunState::new(setup);
    for (generation, at, kind) in [
        (1, 0, EventKind::Started),
        (1, 600, EventKind::Finished),
        (2, 600, EventKind::Started),
        (2, 1200, EventKind::Finished),
    ] {
        state.apply(&RunEvent {
            generation,
            at: secs(at),
            kind,
        });
    }
    let (preference, notification) =
        end("Quick Check", &state, TemperatureUnit::Celsius).expect("an end");
    assert_eq!(preference, EndPreference::End);
    assert_eq!(notification.title, "Test Passed");
    assert_eq!(
        notification.body,
        "Quick Check. No errors in 20 min over 2 steps."
    );
}

#[test]
fn stop_the_sequence_lets_the_step_go_on_so_the_first_error_says_it_continues() {
    // Rule 17, decided in M7: the failing step runs to its end, so "Stop Test" still applies.
    let mut setup = all_cores();
    setup.on_failure = OnFailure::Stop;
    setup.steps.push(setup.steps[0].clone());
    let state = run(setup, vec![(0, EventKind::Started), (10, cpu_error(11))]);
    let entry = state.errors().0.first().expect("an error").clone();
    assert_eq!(
        first_error(&entry, &state, false),
        Notification {
            title: "Error Found on Core 3".to_owned(),
            body: "CPU 11 (core 3): wrong result. The test continues, to find every failing core."
                .to_owned(),
            stop_test: true,
        }
    );
}
