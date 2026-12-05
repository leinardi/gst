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
fn never_ready_adds_one_last_shot() {
    let plain = planned(false).expect("the manifest is valid");
    let checked = planned(true).expect("the manifest is valid");
    assert_eq!(checked.len(), plain.len() + 1);
    assert_eq!(checked.last(), Some(&Planned::NeverReady));
    assert_eq!(Planned::NeverReady.name(), "never-ready");
    assert!(Planned::NeverReady.timeout() < SHOT_TIMEOUT);
}

#[test]
fn the_list_names_every_shot_s_png() {
    let list = list().expect("the manifest is valid");
    let names: Vec<&str> = list.lines().collect();
    assert_eq!(names.len(), planned(false).expect("valid").len());
    assert!(names.iter().all(|name| {
        std::path::Path::new(name)
            .extension()
            .is_some_and(|extension| extension == "png")
    }));
    assert_eq!(names.first(), Some(&"02-a-wide-light.png"));
}
