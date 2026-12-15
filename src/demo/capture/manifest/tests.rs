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

#[test]
fn the_manifest_is_valid_and_names_each_shot_once() {
    let shots = shots(MANIFEST).expect("the manifest is valid");
    let mut names: Vec<String> = shots.iter().map(|shot| shot.name()).collect();
    let count = names.len();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), count, "every name is unique");
    assert!(names.contains(&"02-a-wide-light".to_owned()));
    assert!(names.contains(&"02-e-narrow-dark".to_owned()));
}

#[test]
fn every_entry_makes_four_shots_a_machine_in_order() {
    const ENTRY: [Entry; 1] = [Entry {
        state: State::FIRST_START,
        machines: &[Machine::Workstation, Machine::Virtual],
        scenario: None,
        view: View::Test,
        dialog: None,
        result: None,
    }];
    let names: Vec<String> = shots(&ENTRY)
        .expect("valid")
        .into_iter()
        .map(Shot::name)
        .collect();
    assert_eq!(
        names,
        [
            "01-d-wide-light",
            "01-d-wide-dark",
            "01-d-narrow-light",
            "01-d-narrow-dark",
            "01-e-wide-light",
            "01-e-wide-dark",
            "01-e-narrow-light",
            "01-e-narrow-dark",
        ]
    );
}

#[test]
fn a_machine_the_state_excludes_is_rejected() {
    // "14 · A test unavailable here" shows on E only (ui.md 675 to 760).
    const ON_A: [Entry; 1] = [Entry {
        state: State::UNAVAILABLE,
        machines: &[Machine::Virtual, Machine::Desktop],
        scenario: None,
        view: View::Test,
        dialog: None,
        result: None,
    }];
    const ON_E: [Entry; 1] = [Entry {
        state: State::UNAVAILABLE,
        machines: &[Machine::Virtual],
        scenario: None,
        view: View::Test,
        dialog: None,
        result: None,
    }];
    // "Cooling test, not settled in time" shows on A only.
    const NOT_SETTLED: [Entry; 1] = [Entry {
        state: State::NOT_SETTLED,
        machines: &[Machine::Workstation],
        scenario: None,
        view: View::Test,
        dialog: None,
        result: None,
    }];
    assert_eq!(
        shots(&ON_A),
        Err(ManifestError::Excluded(
            State::UNAVAILABLE,
            Machine::Desktop
        ))
    );
    assert_eq!(shots(&ON_E).map(|shots| shots.len()), Ok(4));
    assert_eq!(
        shots(&NOT_SETTLED),
        Err(ManifestError::Excluded(
            State::NOT_SETTLED,
            Machine::Workstation
        ))
    );
}

#[test]
fn the_states_of_a_run_are_taken_and_the_hidden_window_is_not() {
    // "8 · Stopping" and "15 · Window closed, with a tray".
    const STOPPING: [Entry; 1] = [Entry {
        state: State::new_const(9),
        machines: &[Machine::Desktop],
        scenario: None,
        view: View::Test,
        dialog: None,
        result: None,
    }];
    const TRAY: [Entry; 1] = [Entry {
        state: State::new_const(16),
        machines: &[Machine::Desktop],
        scenario: None,
        view: View::Test,
        dialog: None,
        result: None,
    }];
    assert_eq!(shots(&STOPPING).map(|shots| shots.len()), Ok(4));
    assert_eq!(
        shots(&TRAY),
        Err(ManifestError::WindowHidden(State::WINDOW_CLOSED))
    );
}

#[test]
fn the_shots_of_m7_are_its_table() {
    let taken = shots(MANIFEST).expect("the manifest is valid");
    let machines = |filter: &dyn Fn(&Shot) -> bool| -> Vec<Machine> {
        let mut machines: Vec<Machine> = taken
            .iter()
            .filter(|shot| filter(shot))
            .map(|shot| shot.machine)
            .collect();
        machines.dedup();
        machines
    };
    // State 17, the alert of a desktop with no tray, on A to E at both widths and both styles.
    assert_eq!(
        machines(&|shot| shot.state == State::NO_TRAY),
        Machine::ALL.to_vec()
    );
    assert_eq!(
        taken
            .iter()
            .filter(|shot| shot.state == State::NO_TRAY)
            .count(),
        Machine::ALL.len() * 4
    );
    // "Quit and Stop the Test?" over state 7 on A.
    let quits: Vec<&Shot> = taken
        .iter()
        .filter(|shot| shot.dialog == Some(Dialog::QuitRunning))
        .collect();
    assert_eq!(quits.len(), 4);
    assert!(quits.iter().all(|shot| {
        shot.state == State::RUNNING
            && shot.machine == Machine::Desktop
            && shot.milestone() == Milestone::M7
    }));
    // Preferences' three subtitles on A: the default's, with no tray, with background denied.
    for scenario in [None, Some(NO_TRAY), Some(DENIED)] {
        assert!(
            machines(&|shot| shot.dialog == Some(Dialog::Preferences) && shot.scenario == scenario)
                .contains(&Machine::Desktop),
            "{scenario:?}"
        );
    }
    assert!(names_of(&taken).contains(&"17-c-narrow-dark".to_owned()));
    assert!(names_of(&taken).contains(&"07-quit-running-a-wide-light".to_owned()));
    assert!(names_of(&taken).contains(&"02-preferences-no-tray-a-wide-light".to_owned()));

    // Nothing else: state 16 hides the window, "A Test Is Running" is state 17's, and the others
    // are on A only.
    let entry = |state, machine: &'static [Machine], scenario, dialog| Entry {
        state,
        machines: machine,
        scenario,
        view: View::Test,
        dialog,
        result: None,
    };
    assert_eq!(
        shots(&[entry(State::WINDOW_CLOSED, &[Machine::Desktop], None, None)]),
        Err(ManifestError::WindowHidden(State::WINDOW_CLOSED))
    );
    for refused in [
        entry(
            State::RUNNING,
            &[Machine::Desktop],
            None,
            Some(Dialog::CloseRunning),
        ),
        entry(
            State::RUNNING,
            &[Machine::Virtual],
            None,
            Some(Dialog::QuitRunning),
        ),
        entry(
            State::IDLE,
            &[Machine::Desktop],
            None,
            Some(Dialog::QuitRunning),
        ),
        entry(
            State::IDLE,
            &[Machine::Virtual],
            Some(NO_TRAY),
            Some(Dialog::Preferences),
        ),
        entry(State::IDLE, &[Machine::Desktop], Some(DENIED), None),
        entry(
            State::NO_TRAY,
            &[Machine::Desktop],
            None,
            Some(Dialog::Preferences),
        ),
    ] {
        assert!(
            matches!(shots(&[refused]), Err(ManifestError::NotInTable(..))),
            "{refused:?}"
        );
    }
}

#[test]
fn two_scenarios_of_one_state_and_machine_are_two_shots() {
    const SCENARIOS: [Entry; 2] = [
        Entry {
            state: State::new_const(8),
            machines: &[Machine::Desktop],
            scenario: None,
            view: View::Test,
            dialog: None,
            result: None,
        },
        Entry {
            state: State::new_const(8),
            machines: &[Machine::Desktop],
            scenario: Some("memory-error"),
            view: View::Test,
            dialog: None,
            result: None,
        },
    ];
    const TWICE: [Entry; 2] = [SCENARIOS[1], SCENARIOS[1]];
    let names: Vec<String> = shots(&SCENARIOS)
        .expect("valid")
        .into_iter()
        .map(Shot::name)
        .collect();
    assert_eq!(names.len(), 8);
    assert!(names.contains(&"08-a-wide-light".to_owned()));
    assert!(names.contains(&"08-memory-error-a-wide-light".to_owned()));
    assert_eq!(
        shots(&TWICE),
        Err(ManifestError::Twice(
            State::new_const(8),
            Machine::Desktop,
            Some("memory-error")
        ))
    );
}

#[test]
fn a_state_listed_twice_on_a_machine_is_rejected() {
    const TWICE: [Entry; 2] = [
        Entry {
            state: State::IDLE,
            machines: &[Machine::Desktop],
            scenario: None,
            view: View::Test,
            dialog: None,
            result: None,
        },
        Entry {
            state: State::IDLE,
            machines: &[Machine::OlderLaptop, Machine::Desktop],
            scenario: None,
            view: View::Test,
            dialog: None,
            result: None,
        },
    ];
    assert_eq!(
        shots(&TWICE),
        Err(ManifestError::Twice(State::IDLE, Machine::Desktop, None))
    );
}

#[test]
fn the_sizes_are_the_prototype_s() {
    assert_eq!(Width::Wide.size(), (1220, 856));
    assert_eq!(Width::Narrow.size(), (400, 820));
    assert!(Width::Narrow.narrow() && !Width::Wide.narrow());
    assert!(Look::Dark.dark() && !Look::Light.dark());
}

#[test]
fn every_store_shot_is_a_review_shot_with_its_own_name() {
    let review = shots(MANIFEST).expect("the manifest is valid");
    let mut names = Vec::new();
    for store in STORE {
        let wide = Shot {
            width: Width::Wide,
            ..store.shot()
        };
        assert!(
            review.contains(&wide),
            "{} is not a state of the manifest on its machine: {}",
            store.name,
            wide.name()
        );
        assert!(
            !store.name.is_empty()
                && store
                    .name
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-'),
            "{}: a name is lower-case letters, digits and hyphens",
            store.name
        );
        assert!(
            !names.contains(&store.name),
            "{} is listed twice",
            store.name
        );
        names.push(store.name);
    }
    assert_eq!(names.first(), Some(&"test"), "the Test view comes first");
}

#[test]
fn a_store_shot_is_in_the_listing_s_window_and_light() {
    assert_eq!(Width::Listing.size(), (1000, 700));
    assert!(
        !Width::ALL.contains(&Width::Listing),
        "the review takes no listing shot"
    );
    for store in STORE {
        assert_eq!(store.shot().width, Width::Listing, "{}", store.name);
        assert_eq!(store.shot().look, Look::Light, "{}", store.name);
    }
}

#[test]
fn the_pages_are_task_8_s_table() {
    let shots = shots(MANIFEST).expect("the manifest is valid");
    let pages = |view: View, dialog: Option<Dialog>, scenario: Option<&str>| -> Vec<Machine> {
        let mut machines: Vec<Machine> = shots
            .iter()
            .filter(|shot| {
                shot.view == view
                    && shot.dialog == dialog
                    && shot.scenario == scenario
                    && (shot.page() || scenario == Some(DERIVED))
            })
            .map(|shot| shot.machine)
            .collect();
        machines.dedup();
        machines
    };
    let only_a = vec![Machine::Desktop];
    let every = Machine::ALL.to_vec();
    // The Sensors view on A to E, A with a sensor hidden and with its fans at zero shown.
    assert_eq!(pages(View::Sensors, None, None), every);
    assert_eq!(pages(View::Sensors, None, Some(HIDDEN)), only_a);
    assert_eq!(pages(View::Sensors, None, Some(FANS)), only_a);
    assert_eq!(pages(View::Sensors, None, Some(DERIVED)), only_a);
    assert_eq!(pages(View::Hardware, None, None), every);
    // The Derived Power and Rename dialogs on A, without and with derived power.
    for dialog in [Dialog::DerivedPower, Dialog::RenameSensor] {
        assert_eq!(
            pages(View::Sensors, Some(dialog), None),
            only_a,
            "{dialog:?}"
        );
        assert_eq!(
            pages(View::Sensors, Some(dialog), Some(DERIVED)),
            only_a,
            "{dialog:?}"
        );
    }
    // Preferences on A to E, both pages; Shortcuts and About on A.
    assert_eq!(pages(View::Test, Some(Dialog::Preferences), None), every);
    assert_eq!(
        pages(View::Test, Some(Dialog::Preferences), Some(DATA)),
        every
    );
    assert_eq!(pages(View::Test, Some(Dialog::Shortcuts), None), only_a);
    assert_eq!(pages(View::Test, Some(Dialog::About), None), only_a);
    // States 7 and 10 on A with derived power; on the others as they are.
    let derived_runs: Vec<State> = shots
        .iter()
        .filter(|shot| shot.scenario == Some(DERIVED) && !shot.page())
        .map(|shot| shot.state)
        .collect();
    assert!(derived_runs.contains(&State::RUNNING) && derived_runs.contains(&State::PASSED));
    for state in [State::RUNNING, State::PASSED] {
        assert!(Machine::ALL.iter().all(|machine| shots.iter().any(|shot| {
            shot.state == state && shot.machine == *machine && shot.scenario.is_none()
        })));
    }
    // Every page of M6a is a shot of state 2; the derived runs are runs.
    for shot in &shots {
        if shot.page()
            && !matches!(
                shot.milestone(),
                Milestone::M6b | Milestone::M7 | Milestone::M7_5
            )
        {
            assert_eq!(shot.state, State::IDLE, "{}", shot.name());
            assert_eq!(shot.milestone(), Milestone::M6a, "{}", shot.name());
        }
    }
    assert!(names_of(&shots).contains(&"02-sensors-rename-sensor-derived-a-wide-light".to_owned()));
    assert!(names_of(&shots).contains(&"02-preferences-data-e-narrow-dark".to_owned()));
    assert!(names_of(&shots).contains(&"07-derived-a-wide-light".to_owned()));
}

fn names_of(shots: &[Shot]) -> Vec<String> {
    shots.iter().map(|shot| shot.name()).collect()
}

#[test]
fn a_page_outside_the_table_is_refused() {
    const DESKTOP: &[Machine] = &[Machine::Desktop];
    // The Derived Power dialog where it is not offered, Rename where there is no sensor, a dialog
    // over the wrong view, a scenario of A on B, a page in another state, About on C, derived
    // power in a run that is not running or passed or not on A, and a Preferences page elsewhere.
    type Outside = (State, Machine, View, Option<Dialog>, Option<&'static str>);
    let outside: [Outside; 9] = [
        (
            State::IDLE,
            Machine::HybridLaptop,
            View::Sensors,
            Some(Dialog::DerivedPower),
            None,
        ),
        (
            State::IDLE,
            Machine::Virtual,
            View::Sensors,
            Some(Dialog::RenameSensor),
            None,
        ),
        (
            State::IDLE,
            Machine::Desktop,
            View::Test,
            Some(Dialog::RenameSensor),
            None,
        ),
        (
            State::IDLE,
            Machine::HybridLaptop,
            View::Sensors,
            None,
            Some(HIDDEN),
        ),
        (State::RUNNING, Machine::Desktop, View::Sensors, None, None),
        (
            State::IDLE,
            Machine::OlderLaptop,
            View::Test,
            Some(Dialog::About),
            None,
        ),
        (
            State::FAILING,
            Machine::Desktop,
            View::Test,
            None,
            Some(DERIVED),
        ),
        (
            State::RUNNING,
            Machine::Workstation,
            View::Test,
            None,
            Some(DERIVED),
        ),
        (
            State::IDLE,
            Machine::Desktop,
            View::Hardware,
            None,
            Some(DATA),
        ),
    ];
    for (state, machine, view, dialog, scenario) in outside {
        let machines = Machine::ALL
            .iter()
            .position(|each| *each == machine)
            .map_or(DESKTOP, |index| &Machine::ALL[index..=index]);
        let entries = [Entry {
            state,
            machines,
            scenario,
            view,
            result: None,
            dialog,
        }];
        assert_eq!(
            shots(&entries),
            Err(ManifestError::NotInTable(
                Page {
                    state,
                    view,
                    result: None,
                    dialog,
                    scenario,
                },
                machine
            )),
            "{entries:?}"
        );
    }
}

/// One page of M6b's table: the state, the view, the result page, the dialog, the scenario and
/// the machines.
type M6bPage = (
    State,
    View,
    Option<PastRun>,
    Option<Dialog>,
    Option<&'static str>,
    Vec<Machine>,
);

/// The plan's table of M6b (docs/internal/roadmap.md, M6b, task 7), in the manifest's order.
fn m6b_table() -> Vec<M6bPage> {
    let on_a = || vec![Machine::Desktop];
    let every = || Machine::ALL.to_vec();
    let history = |run, dialog, scenario, machines| {
        (
            State::IDLE,
            View::History,
            Some(run),
            dialog,
            scenario,
            machines,
        )
    };
    vec![
        // The History view: A to E, and A in state 1, empty.
        (State::IDLE, View::History, None, None, None, every()),
        (State::FIRST_START, View::History, None, None, None, on_a()),
        // The result pages: failed, interrupted, inferred, measured power, no sensors.
        history(PastRun::CoreByCore, None, None, on_a()),
        history(PastRun::Overnight, None, None, on_a()),
        history(PastRun::Cooling, None, None, on_a()),
        history(PastRun::Memory, None, None, vec![Machine::Workstation]),
        history(PastRun::QuickCheck, None, None, vec![Machine::Virtual]),
        // State 13's result, through "Open Result".
        (
            State::INTERRUPTED,
            View::Test,
            Some(PastRun::Interrupted),
            None,
            None,
            every(),
        ),
        // The share dialog: A's Core by Core with both switches off and on; E without sensors.
        history(PastRun::CoreByCore, Some(Dialog::Share), None, on_a()),
        history(
            PastRun::CoreByCore,
            Some(Dialog::Share),
            Some(PRIVATE),
            on_a(),
        ),
        history(
            PastRun::QuickCheck,
            Some(Dialog::Share),
            None,
            vec![Machine::Virtual],
        ),
        // The alerts that delete and clear, on A.
        history(
            PastRun::CoreByCore,
            Some(Dialog::DeleteResult),
            None,
            on_a(),
        ),
        (
            State::IDLE,
            View::History,
            None,
            Some(Dialog::ClearHistory),
            None,
            on_a(),
        ),
        // About's "Troubleshooting" and the report's dialog, on A.
        (
            State::IDLE,
            View::Test,
            None,
            Some(Dialog::About),
            Some(TROUBLESHOOTING),
            on_a(),
        ),
        (
            State::IDLE,
            View::Test,
            None,
            Some(Dialog::Report),
            None,
            on_a(),
        ),
    ]
}

#[test]
fn the_pages_of_m6b_are_task_7_s_table() {
    let shots = shots(MANIFEST).expect("the manifest is valid");
    let mut pages: Vec<M6bPage> = Vec::new();
    for shot in shots
        .iter()
        .filter(|shot| shot.milestone() == Milestone::M6b)
    {
        let key = (
            shot.state,
            shot.view,
            shot.result,
            shot.dialog,
            shot.scenario,
        );
        match pages
            .iter_mut()
            .find(|page| (page.0, page.1, page.2, page.3, page.4) == key)
        {
            Some(page) => {
                if !page.5.contains(&shot.machine) {
                    page.5.push(shot.machine);
                }
            }
            None => pages.push((key.0, key.1, key.2, key.3, key.4, vec![shot.machine])),
        }
    }
    assert_eq!(pages, m6b_table());
    // Preferences' "Data" on A to E and the alert of start-failed on A are M6a's and task 6's.
    let names = names_of(&shots);
    for name in [
        "02-preferences-data-e-wide-light",
        "02-start-failed-a-wide-light",
        "02-history-result-core-by-core-share-private-a-narrow-dark",
        "14-result-interrupted-e-wide-light",
    ] {
        assert!(names.contains(&name.to_owned()), "{name}");
    }
}

/// A page outside M6b's table: the state, the machine, the view, the result page, the dialog and
/// the scenario.
type Outside = (
    State,
    Machine,
    View,
    Option<PastRun>,
    Option<Dialog>,
    Option<&'static str>,
);

/// Views and result pages M6b's table leaves out.
fn outside_m6b_pages() -> [Outside; 6] {
    [
        // The History view's empty state on B; the History view in a run's state.
        (
            State::FIRST_START,
            Machine::HybridLaptop,
            View::History,
            None,
            None,
            None,
        ),
        (
            State::RUNNING,
            Machine::Desktop,
            View::History,
            None,
            None,
            None,
        ),
        // A result page that is not in the table, or not seeded there.
        (
            State::IDLE,
            Machine::Desktop,
            View::History,
            Some(PastRun::Memory),
            None,
            None,
        ),
        (
            State::IDLE,
            Machine::HybridLaptop,
            View::History,
            Some(PastRun::CoreByCore),
            None,
            None,
        ),
        (
            State::IDLE,
            Machine::Desktop,
            View::History,
            Some(PastRun::Interrupted),
            None,
            None,
        ),
        (
            State::INTERRUPTED,
            Machine::Desktop,
            View::Test,
            Some(PastRun::CoreByCore),
            None,
            None,
        ),
    ]
}

/// Dialogs M6b's table leaves out.
fn outside_m6b_dialogs() -> [Outside; 7] {
    [
        // The share dialog of D, E's with its switches on, "Delete Result" on E, a share dialog
        // without its page.
        (
            State::IDLE,
            Machine::Workstation,
            View::History,
            Some(PastRun::Memory),
            Some(Dialog::Share),
            None,
        ),
        (
            State::IDLE,
            Machine::Virtual,
            View::History,
            Some(PastRun::QuickCheck),
            Some(Dialog::Share),
            Some(PRIVATE),
        ),
        (
            State::IDLE,
            Machine::Virtual,
            View::History,
            Some(PastRun::QuickCheck),
            Some(Dialog::DeleteResult),
            None,
        ),
        (
            State::IDLE,
            Machine::Desktop,
            View::History,
            None,
            Some(Dialog::Share),
            None,
        ),
        // "Clear History…", the report and "Troubleshooting" elsewhere than on A.
        (
            State::IDLE,
            Machine::HybridLaptop,
            View::History,
            None,
            Some(Dialog::ClearHistory),
            None,
        ),
        (
            State::IDLE,
            Machine::OlderLaptop,
            View::Test,
            None,
            Some(Dialog::Report),
            None,
        ),
        (
            State::IDLE,
            Machine::Workstation,
            View::Test,
            None,
            Some(Dialog::About),
            Some(TROUBLESHOOTING),
        ),
    ]
}

#[test]
fn a_page_outside_m6b_s_table_is_refused() {
    for (state, machine, view, result, dialog, scenario) in
        outside_m6b_pages().into_iter().chain(outside_m6b_dialogs())
    {
        let index = Machine::ALL
            .iter()
            .position(|each| *each == machine)
            .expect("a machine");
        let entries = [Entry {
            state,
            machines: &Machine::ALL[index..=index],
            scenario,
            view,
            result,
            dialog,
        }];
        assert_eq!(
            shots(&entries),
            Err(ManifestError::NotInTable(
                Page {
                    state,
                    view,
                    result,
                    dialog,
                    scenario,
                },
                machine
            )),
            "{entries:?}"
        );
    }
}

#[test]
fn the_run_of_m7_5_is_a_s_core_by_core_under_load_and_idle() {
    let taken = shots(MANIFEST).expect("the manifest is valid");
    let runs: Vec<&Shot> = taken
        .iter()
        .filter(|shot| shot.milestone() == Milestone::M7_5 && !shot.page())
        .collect();
    assert_eq!(runs.len(), 4);
    assert!(runs.iter().all(|shot| {
        shot.state == State::PASSED
            && shot.machine == Machine::Desktop
            && shot.scenario == Some(LOAD_AND_IDLE)
            && shot.case() == Case::LoadAndIdle
    }));
    assert!(names_of(&taken).contains(&"10-load-and-idle-a-wide-light".to_owned()));
}

#[test]
fn the_page_of_m7_5_is_the_retest_of_a_s_failed_run() {
    let taken = shots(MANIFEST).expect("the manifest is valid");
    let retests: Vec<&Shot> = taken
        .iter()
        .filter(|shot| shot.milestone() == Milestone::M7_5 && shot.page())
        .collect();
    assert_eq!(retests.len(), 4);
    assert!(retests.iter().all(|shot| {
        shot.state == State::IDLE
            && shot.machine == Machine::Desktop
            && shot.view == View::History
            && shot.result == Some(PastRun::CoreByCore)
            && shot.dialog.is_none()
            && shot.scenario == Some(RETEST)
    }));
    assert!(
        names_of(&taken).contains(&"02-history-result-core-by-core-retest-a-wide-light".to_owned())
    );
    // Only A's failed Core by Core: no other run and no other machine.
    let entry = |result, machines: &'static [Machine]| Entry {
        state: State::IDLE,
        machines,
        scenario: Some(RETEST),
        view: View::History,
        dialog: None,
        result: Some(result),
    };
    for refused in [
        entry(PastRun::Overnight, &[Machine::Desktop]),
        entry(PastRun::CoreByCore, &[Machine::Workstation]),
    ] {
        assert!(
            matches!(shots(&[refused]), Err(ManifestError::NotInTable(..))),
            "{refused:?}"
        );
    }
}
