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

use std::{collections::BTreeSet, path::Path};

use engine::{
    inventory::{CpuMask, Engine, Inventory},
    plan::Plan,
    test::{CoreByCoreOptions, CoreRef, CoreThreads, CpuChoice, Kind, Options, Processor, Test},
};
use machine::Snapshot;

use super::*;
use crate::{cpu_map::Layout, demo::Machine, words::cpu_map as words};

fn chooser(machine: Machine, mask: Option<CpuMask>, choice: Choice) -> Chooser {
    Chooser::new(&Layout::new(&machine.snapshot()), mask, choice)
}

fn only_cpu_3() -> CpuMask {
    CpuMask::new("3".parse().expect("a CPU list"))
}

fn core(core: u32) -> CoreRef {
    CoreRef { package: 0, core }
}

#[test]
fn the_last_selected_cpu_cannot_be_switched_off() {
    let mut chooser = chooser(Machine::OlderLaptop, None, Choice::Cpus(CpuChoice::All));
    assert_eq!(words::cpus_subtitle(&chooser), "All 4");
    assert_eq!(
        words::status(&chooser),
        "Choose which logical CPUs take part. 4 of 4 selected."
    );
    assert!(chooser.toggle(0));
    assert_eq!(chooser.state(0), CellState::NotSelected);
    assert_eq!(words::cpus_subtitle(&chooser), "3 of 4");
    assert!(chooser.toggle(1));
    assert!(chooser.toggle(2));
    assert_eq!(
        chooser.choice(),
        &Choice::Cpus(CpuChoice::Only("3".parse().expect("a list")))
    );
    assert!(!chooser.toggle(3), "the last CPU stays");
    assert_eq!(chooser.state(3), CellState::Selected);
    assert_eq!(
        words::status(&chooser),
        "Choose which logical CPUs take part. 1 of 4 selected."
    );
    // Selecting every CPU again is "All" again.
    for cpu in 0..3 {
        assert!(chooser.toggle(cpu));
    }
    assert_eq!(chooser.choice(), &Choice::Cpus(CpuChoice::All));
    assert_eq!(words::cpus_subtitle(&chooser), "All 4");
}

#[test]
fn select_all_brings_every_cpu_back() {
    let mut chooser = chooser(
        Machine::Desktop,
        None,
        Choice::Cpus(CpuChoice::Only("0-3".parse().expect("a list"))),
    );
    assert_eq!(words::cpus_subtitle(&chooser), "4 of 32");
    assert!(chooser.reset());
    assert_eq!(chooser.choice(), &Choice::Cpus(CpuChoice::All));
    assert!(!chooser.reset(), "nothing left to reset");
    assert_eq!(words::reset(chooser.choice()), "Select All");
    // A saved list of every CPU reads as "All".
    let every = self::chooser(
        Machine::OlderLaptop,
        None,
        Choice::Cpus(CpuChoice::Only("0-3".parse().expect("a list"))),
    );
    assert_eq!(words::cpus_subtitle(&every), "All 4");
    assert_eq!(words::title(chooser.choice()), "Logical CPUs");
}

#[test]
fn a_click_skips_a_whole_core_and_the_last_tested_core_stays() {
    let mut chooser = chooser(Machine::OlderLaptop, None, Choice::Skip(BTreeSet::new()));
    assert_eq!(
        words::status(&chooser),
        "Click a core to skip it, or to test it again. None skipped."
    );
    // CPU 2 is the second thread of core 0.
    assert!(chooser.toggle(2));
    assert_eq!(chooser.state(0), CellState::Skipped);
    assert_eq!(chooser.state(2), CellState::Skipped);
    assert_eq!(chooser.state(1), CellState::Tested);
    assert_eq!(chooser.choice(), &Choice::Skip(BTreeSet::from([core(0)])));
    assert_eq!(
        words::status(&chooser),
        "Click a core to skip it, or to test it again. 1 skipped."
    );
    assert!(!chooser.toggle(3), "core 1 is the last tested core");
    assert!(chooser.toggle(0), "core 0 is tested again");
    assert_eq!(chooser.skipped(), 0);
    assert!(chooser.toggle(1));
    assert!(chooser.reset());
    assert_eq!(chooser.choice(), &Choice::Skip(BTreeSet::new()));
    assert_eq!(words::reset(chooser.choice()), "Skip None");
    assert_eq!(words::title(chooser.choice()), "Cores to Skip");
    assert_eq!(
        words::legend(chooser.choice()),
        [CellState::Tested, CellState::Skipped]
    );
}

#[test]
fn a_cpu_outside_the_mask_is_shown_but_never_chosen() {
    let mut chooser = chooser(
        Machine::Desktop,
        Some(only_cpu_3()),
        Choice::Cpus(CpuChoice::All),
    );
    assert_eq!(chooser.state(0), CellState::Unavailable);
    assert_eq!(chooser.state(3), CellState::Selected);
    assert_eq!(chooser.eligible(), 1);
    assert_eq!(words::cpus_subtitle(&chooser), "All 1");
    assert_eq!(
        words::status(&chooser),
        "Choose which logical CPUs take part. 1 of 1 selected."
    );
    assert!(!chooser.toggle(0), "outside the mask");
    assert!(!chooser.toggle(3), "the last CPU that may be chosen");
    assert_eq!(
        words::state(CellState::Unavailable),
        "Outside the CPUs Cautes may use"
    );

    // A list with nothing inside the mask starts again from all of them.
    let chooser = self::chooser(
        Machine::Desktop,
        Some(only_cpu_3()),
        Choice::Cpus(CpuChoice::Only("0-1".parse().expect("a list"))),
    );
    assert_eq!(chooser.choice(), &Choice::Cpus(CpuChoice::All));
    assert!(chooser.replaced(), "the row stores the choice shown");
    let chooser = self::chooser(
        Machine::Desktop,
        Some(only_cpu_3()),
        Choice::Cpus(CpuChoice::All),
    );
    assert!(!chooser.replaced());
}

#[test]
fn a_core_with_no_cpu_in_the_mask_cannot_be_skipped_or_tested() {
    let mut chooser = chooser(
        Machine::Desktop,
        Some(only_cpu_3()),
        Choice::Skip(BTreeSet::new()),
    );
    // Core 3 holds CPUs 3 and 19: the core may be chosen, so both cells show its state.
    assert_eq!(chooser.state(19), CellState::Tested);
    assert_eq!(chooser.state(0), CellState::Unavailable);
    assert!(
        !chooser.toggle(19),
        "core 3 is the last core that may be tested"
    );
    assert!(!chooser.toggle(0), "core 0 has no CPU in the mask");
    assert_eq!(
        words::status(&chooser),
        "Click a core to skip it, or to test it again. None skipped."
    );

    // Every core that may be tested skipped: the skip starts again from none.
    let chooser = self::chooser(
        Machine::Desktop,
        Some(only_cpu_3()),
        Choice::Skip(BTreeSet::from([core(3), core(5)])),
    );
    assert_eq!(chooser.choice(), &Choice::Skip(BTreeSet::new()));
}

/// The tests a choice belongs to.
fn tests(choice: &Choice) -> Vec<Test> {
    let new = |kind: Kind, options: Options| {
        Test::new(Test::default_for(kind).length(), options).expect("valid options")
    };
    match choice {
        Choice::Cpus(cpus) => vec![
            new(
                Kind::AllCores,
                Options::AllCores(Processor {
                    cpus: cpus.clone(),
                    ..Processor::default()
                }),
            ),
            new(
                Kind::ProcessorDiagnostic,
                Options::ProcessorDiagnostic { cpus: cpus.clone() },
            ),
        ],
        Choice::Skip(skip) => [CoreThreads::One, CoreThreads::Both]
            .into_iter()
            .map(|threads| {
                let Options::CoreByCore {
                    size,
                    instruction_set,
                    ..
                } = Options::default_for(Kind::CoreByCore)
                else {
                    unreachable!("the options of Core by Core");
                };
                new(
                    Kind::CoreByCore,
                    Options::CoreByCore {
                        size,
                        instruction_set,
                        cores: CoreByCoreOptions {
                            threads,
                            skip: skip.clone(),
                            ..CoreByCoreOptions::default()
                        },
                    },
                )
            })
            .collect(),
    }
}

/// Clicks every cell many times in a scrambled order, with a reset now and then, and plans the
/// tests of the choice after each click.
fn every_choice_plans(snapshot: &Snapshot, mask: Option<CpuMask>, start: Choice) {
    let inventory = Inventory::with(Path::new("/app/libexec"), Engine::ALL);
    let plan_mask = mask
        .clone()
        .unwrap_or_else(|| CpuMask::new(snapshot.topology.cpus.iter().map(|cpu| cpu.id).collect()));
    let layout = Layout::new(snapshot);
    let cpus: Vec<u32> = layout.cells().map(|(_, cell)| cell.cpu).collect();
    let mut chooser = Chooser::new(&layout, mask, start);
    let mut state: u64 = 0x5EED;
    for click in 0..400 {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let pick = usize::try_from(state >> 33).unwrap_or(0) % cpus.len();
        if click % 97 == 96 {
            chooser.reset();
        } else {
            chooser.toggle(cpus[pick]);
        }
        for test in tests(chooser.choice()) {
            if let Err(error) = Plan::new(&test, snapshot, &inventory, &plan_mask) {
                panic!("{:?} after click {click}: {error:?}", chooser.choice());
            }
        }
    }
}

#[test]
fn every_choice_the_dialog_allows_plans_on_a() {
    let snapshot = Machine::Desktop.snapshot();
    every_choice_plans(&snapshot, None, Choice::Cpus(CpuChoice::All));
    every_choice_plans(&snapshot, None, Choice::Skip(BTreeSet::new()));
}

#[test]
fn every_choice_the_dialog_allows_plans_on_a_restricted_to_cpu_3() {
    let snapshot = Machine::Desktop.snapshot();
    every_choice_plans(&snapshot, Some(only_cpu_3()), Choice::Cpus(CpuChoice::All));
    every_choice_plans(
        &snapshot,
        Some(only_cpu_3()),
        Choice::Cpus(CpuChoice::Only("0-1".parse().expect("a list"))),
    );
    every_choice_plans(&snapshot, Some(only_cpu_3()), Choice::Skip(BTreeSet::new()));
    every_choice_plans(
        &snapshot,
        Some(only_cpu_3()),
        Choice::Skip(BTreeSet::from([core(3)])),
    );
}

#[test]
fn every_choice_the_dialog_allows_plans_on_b_and_d() {
    for machine in [Machine::HybridLaptop, Machine::Workstation] {
        let snapshot = machine.snapshot();
        every_choice_plans(&snapshot, None, Choice::Cpus(CpuChoice::All));
        every_choice_plans(&snapshot, None, Choice::Skip(BTreeSet::new()));
    }
}
