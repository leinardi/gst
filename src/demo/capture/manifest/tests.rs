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
    }];
    const ON_E: [Entry; 1] = [Entry {
        state: State::UNAVAILABLE,
        machines: &[Machine::Virtual],
        scenario: None,
        view: View::Test,
        dialog: None,
    }];
    // "Cooling test, not settled in time" shows on A only.
    const NOT_SETTLED: [Entry; 1] = [Entry {
        state: State::NOT_SETTLED,
        machines: &[Machine::Workstation],
        scenario: None,
        view: View::Test,
        dialog: None,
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
fn the_states_of_a_run_are_taken_and_those_of_m7_wait() {
    // "8 · Stopping" and "15 · Window closed, with a tray".
    const STOPPING: [Entry; 1] = [Entry {
        state: State::new_const(9),
        machines: &[Machine::Desktop],
        scenario: None,
        view: View::Test,
        dialog: None,
    }];
    const TRAY: [Entry; 1] = [Entry {
        state: State::new_const(16),
        machines: &[Machine::Desktop],
        scenario: None,
        view: View::Test,
        dialog: None,
    }];
    assert_eq!(shots(&STOPPING).map(|shots| shots.len()), Ok(4));
    assert_eq!(
        shots(&TRAY),
        Err(ManifestError::NotYet(State::new_const(16)))
    );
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
        },
        Entry {
            state: State::new_const(8),
            machines: &[Machine::Desktop],
            scenario: Some("memory-error"),
            view: View::Test,
            dialog: None,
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
        },
        Entry {
            state: State::IDLE,
            machines: &[Machine::OlderLaptop, Machine::Desktop],
            scenario: None,
            view: View::Test,
            dialog: None,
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
    // Every page is a shot of state 2 and of M6a; the derived runs are runs.
    for shot in &shots {
        if shot.page() {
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
            dialog,
        }];
        assert_eq!(
            shots(&entries),
            Err(ManifestError::NotInTable(
                Page {
                    state,
                    view,
                    dialog,
                    scenario,
                },
                machine
            )),
            "{entries:?}"
        );
    }
}
