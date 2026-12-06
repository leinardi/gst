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
    }];
    const ON_E: [Entry; 1] = [Entry {
        state: State::UNAVAILABLE,
        machines: &[Machine::Virtual],
    }];
    // "Cooling test, not settled in time" shows on A only, and arrives with M4b.
    const NOT_SETTLED: [Entry; 1] = [Entry {
        state: State::NOT_SETTLED,
        machines: &[Machine::Desktop],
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
        Err(ManifestError::NotYet(State::NOT_SETTLED))
    );
}

#[test]
fn a_state_listed_twice_on_a_machine_is_rejected() {
    const TWICE: [Entry; 2] = [
        Entry {
            state: State::IDLE,
            machines: &[Machine::Desktop],
        },
        Entry {
            state: State::IDLE,
            machines: &[Machine::OlderLaptop, Machine::Desktop],
        },
    ];
    assert_eq!(
        shots(&TWICE),
        Err(ManifestError::Twice(State::IDLE, Machine::Desktop))
    );
}

#[test]
fn the_sizes_are_the_prototype_s() {
    assert_eq!(Width::Wide.size(), (1220, 856));
    assert_eq!(Width::Narrow.size(), (400, 820));
    assert!(Width::Narrow.narrow() && !Width::Wide.narrow());
    assert!(Look::Dark.dark() && !Look::Light.dark());
}
