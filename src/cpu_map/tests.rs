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
use crate::{demo::Machine, words::cpu_map as words};

/// Each group as "{title} ({caption}): Core {N}[ P|E] [cpus], …".
fn groups(machine: Machine) -> Vec<String> {
    let layout = Layout::new(&machine.snapshot());
    layout
        .packages
        .iter()
        .flat_map(|package| &package.groups)
        .map(|group| {
            let cores: Vec<String> = group
                .cores
                .iter()
                .map(|core| {
                    let cpus: Vec<String> =
                        core.cells.iter().map(|cell| cell.cpu.to_string()).collect();
                    let badge = core
                        .kind
                        .map(|kind| format!(" {}", words::kind_badge(kind)))
                        .unwrap_or_default();
                    format!("{}{badge} [{}]", words::core(core.core), cpus.join(" "))
                })
                .collect();
            format!(
                "{} ({}): {}",
                words::group_title(group),
                words::group_caption(group),
                cores.join(", ")
            )
        })
        .collect()
}

#[test]
fn a_has_two_core_complexes_of_eight_cores() {
    let layout = Layout::new(&Machine::Desktop.snapshot());
    assert_eq!(layout.packages.len(), 1);
    assert!(!layout.small);
    let groups = groups(Machine::Desktop);
    assert_eq!(
        groups,
        [
            "Core complex 1 (L3 32 MiB shared · L2 512 KiB per core): Core 0 [0 16], Core 1 [1 17], Core 2 [2 18], Core 3 [3 19], Core 4 [4 20], Core 5 [5 21], Core 6 [6 22], Core 7 [7 23]",
            "Core complex 2 (L3 32 MiB shared · L2 512 KiB per core): Core 8 [8 24], Core 9 [9 25], Core 10 [10 26], Core 11 [11 27], Core 12 [12 28], Core 13 [13 29], Core 14 [14 30], Core 15 [15 31]",
        ]
    );
    let (core, cell) = layout.cells().nth(7).expect("the eighth cell");
    assert_eq!(
        words::cell(core, *cell, crate::cpu_choice::CellState::Selected),
        "CPU 19 · Core 3, second thread · Selected"
    );
}

#[test]
fn b_has_its_performance_cores_and_two_efficiency_clusters() {
    let layout = Layout::new(&Machine::HybridLaptop.snapshot());
    assert!(!layout.small);
    assert_eq!(
        groups(Machine::HybridLaptop),
        [
            "Performance cores (L2 1.25 MiB per core): Core 0 P [0 1], Core 4 P [2 3], Core 8 P [4 5], Core 12 P [6 7], Core 16 P [8 9], Core 20 P [10 11]",
            "Efficiency cluster 1 (L2 2 MiB shared): Core 24 E [12], Core 25 E [13], Core 26 E [14], Core 27 E [15]",
            "Efficiency cluster 2 (L2 2 MiB shared): Core 28 E [16], Core 29 E [17], Core 30 E [18], Core 31 E [19]",
        ]
    );
    let core = layout.core_of(12).expect("the core of CPU 12");
    assert_eq!(words::core_tooltip(core), "Core 24, efficiency core");
    let core = layout.core_of(0).expect("the core of CPU 0");
    assert_eq!(words::core_tooltip(core), "Core 0, performance core");
    let (core, cell) = layout
        .cells()
        .find(|(_, cell)| cell.cpu == 12)
        .expect("CPU 12");
    assert_eq!(
        words::cell(core, *cell, crate::cpu_choice::CellState::NotSelected),
        "CPU 12 · Core 24 · Not selected"
    );
}

#[test]
fn c_has_all_its_cores_in_one_group() {
    assert_eq!(
        groups(Machine::OlderLaptop),
        ["All cores (L3 4 MiB shared · L2 256 KiB per core): Core 0 [0 2], Core 1 [1 3]"]
    );
}

#[test]
fn d_has_two_packages_of_four_core_complexes_in_the_small_form() {
    let layout = Layout::new(&Machine::Workstation.snapshot());
    assert!(layout.small);
    let packages: Vec<(String, String, usize)> = layout
        .packages
        .iter()
        .map(|package| {
            (
                words::package_title(package),
                words::package_caption(package),
                package.groups.len(),
            )
        })
        .collect();
    assert_eq!(
        packages,
        [
            ("Package 0".to_owned(), "4 core complexes".to_owned(), 4),
            ("Package 1".to_owned(), "4 core complexes".to_owned(), 4),
        ]
    );
    let groups = groups(Machine::Workstation);
    assert_eq!(groups.len(), 8);
    assert!(groups[0].starts_with(
        "Core complex 1 (L3 32 MiB shared · L2 512 KiB per core): Core 0 [0 64], Core 1 [1 65],"
    ));
    assert!(
        groups[4].starts_with(
            "Core complex 5 (L3 32 MiB shared · L2 512 KiB per core): Core 0 [32 96],"
        )
    );
    assert!(groups[7].ends_with("Core 31 [63 127]"));
}

#[test]
fn e_has_two_virtual_processors_and_no_cache_layout() {
    let layout = Layout::new(&Machine::Virtual.snapshot());
    assert_eq!(
        groups(Machine::Virtual),
        ["Virtual processors (Cache layout not exposed): Core 0 [0], Core 1 [1]"]
    );
    let (core, cell) = layout.cells().next().expect("CPU 0");
    assert_eq!(
        words::cell(core, *cell, crate::cpu_choice::CellState::Tested),
        "CPU 0 · Core 0 · Tested"
    );
}

#[test]
fn the_best_and_the_second_best_rank_of_each_group_are_marked() {
    let layout = Layout::new(&Machine::Desktop.snapshot());
    let groups: Vec<Vec<CoreRef>> = layout.packages[0]
        .groups
        .iter()
        .map(|group| group.cores.iter().map(|core| core.core).collect())
        .collect();
    let (first, second) = (&groups[0], &groups[1]);
    // The first group: two cores share the best rank and two the second, one is lower, the rest
    // are not ranked. The second group: all equal, so no mark.
    let mut ranks = BTreeMap::from([
        (first[0], 236),
        (first[3], 236),
        (first[5], 231),
        (first[6], 231),
        (first[7], 166),
    ]);
    ranks.extend(second.iter().map(|core| (*core, 200)));
    let marks = layout.rank_marks(&ranks);
    assert_eq!(
        marks,
        BTreeMap::from([
            (first[0], RankMark::Best),
            (first[3], RankMark::Best),
            (first[5], RankMark::Second),
            (first[6], RankMark::Second),
        ])
    );
    // One rank alone in its group marks nothing either.
    assert!(
        layout
            .rank_marks(&BTreeMap::from([(first[0], 236)]))
            .is_empty()
    );
    assert!(layout.rank_marks(&BTreeMap::new()).is_empty());
}
