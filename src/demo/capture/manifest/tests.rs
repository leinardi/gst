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
    }];
    const ON_E: [Entry; 1] = [Entry {
        state: State::UNAVAILABLE,
        machines: &[Machine::Virtual],
        scenario: None,
    }];
    // "Cooling test, not settled in time" shows on A only.
    const NOT_SETTLED: [Entry; 1] = [Entry {
        state: State::NOT_SETTLED,
        machines: &[Machine::Workstation],
        scenario: None,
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
    }];
    const TRAY: [Entry; 1] = [Entry {
        state: State::new_const(16),
        machines: &[Machine::Desktop],
        scenario: None,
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
        },
        Entry {
            state: State::new_const(8),
            machines: &[Machine::Desktop],
            scenario: Some("memory-error"),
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
        },
        Entry {
            state: State::IDLE,
            machines: &[Machine::OlderLaptop, Machine::Desktop],
            scenario: None,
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
