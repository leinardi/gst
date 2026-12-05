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

//! Planning on the six captures of M1 and the hand-built trees of `machine`: orders, skips, thread
//! choice, availability and its reasons, the affinity mask, and the estimates.

// The whole crate is test code: its helpers may unwrap, as the tests do.
#![cfg(test)]

use std::{collections::BTreeSet, path::Path, time::Duration};

use engine::{
    estimate::{estimate, memory_preparation, memory_round},
    inventory::{CpuMask, Engine, Inventory},
    plan::{
        MLUCAS_RESIDENT_LARGE, Plan, Span, Unavailable, Work, core_ranks, fft_lengths,
        memory_sizes, radix_set,
    },
    sequence::Sequence,
    test::{
        ComputationSize, CoreByCoreOptions, CoreOrder, CoreRef, CoreThreads, CpuChoice,
        InstructionSet, Kind, Length, MemoryOptions, Minutes, Options, Processor, Rounds, Test,
        Threads,
    },
};
use machine::{Root, Snapshot, cpulist::CpuList, features::MlucasBuild, recording::Recording};

fn machine_dir() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../machine/tests"))
}

fn capture(name: &str) -> Snapshot {
    let dir = machine_dir().join("testdata/captures").join(name);
    Snapshot::read(&Recording::load(&dir).unwrap().into_root())
}

fn tree(name: &str) -> Snapshot {
    Snapshot::read(&Root::live(machine_dir().join("trees").join(name)))
}

fn every_engine() -> Inventory {
    Inventory::with(Path::new("/app/libexec"), Engine::ALL)
}

fn all_cpus(snapshot: &Snapshot) -> CpuMask {
    CpuMask::new(snapshot.topology.cpus.iter().map(|cpu| cpu.id).collect())
}

fn plan(test: &Test, snapshot: &Snapshot) -> Result<Plan, Unavailable> {
    Plan::new(test, snapshot, &every_engine(), &all_cpus(snapshot))
}

fn core_by_core(cores: CoreByCoreOptions) -> Test {
    Test::new(
        Length::Rounds(Rounds::ONE),
        Options::CoreByCore {
            size: engine::test::ComputationSize::All,
            instruction_set: InstructionSet::Automatic,
            cores,
        },
    )
    .unwrap()
}

fn ordered(order: CoreOrder) -> Test {
    core_by_core(CoreByCoreOptions {
        order,
        ..CoreByCoreOptions::default()
    })
}

/// The core numbers of a round of Core by Core.
fn core_order(plan: &Plan, round: u64, seed: u64) -> Vec<u32> {
    plan.round(round, seed)
        .iter()
        .map(|turn| turn.core.core)
        .collect()
}

fn cpus_of(plan: &Plan) -> Vec<u32> {
    match &plan.work {
        Work::Mlucas { cpus, .. }
        | Work::Diagnostic { cpus, .. }
        | Work::ProcessorAndMemory { cpus, .. } => cpus.clone(),
        Work::CoreByCore { .. } | Work::Memory(_) => panic!("no CPUs at once: {plan:?}"),
    }
}

#[test]
fn the_desktop_orders_its_cores_as_ui_md_says() {
    let desktop = capture("desktop-5950x");
    let sequence = plan(&ordered(CoreOrder::InSequence), &desktop).unwrap();
    assert_eq!(core_order(&sequence, 0, 0), (0..16).collect::<Vec<_>>());
    let alternating = plan(&ordered(CoreOrder::Alternating), &desktop).unwrap();
    assert_eq!(
        core_order(&alternating, 0, 0),
        [0, 8, 1, 9, 2, 10, 3, 11, 4, 12, 5, 13, 6, 14, 7, 15]
    );
    // By falling rank, ties in sequence: the two cores ranked 236 first (ui.md: "from 236 (cores 0
    // and 3) down to 166").
    let preferred = plan(&ordered(CoreOrder::PreferredFirst), &desktop).unwrap();
    let ranks = core_ranks(&desktop.topology).unwrap();
    let order: Vec<(u32, u32)> = preferred
        .round(0, 0)
        .iter()
        .map(|turn| (ranks[&turn.core], turn.core.core))
        .collect();
    assert_eq!(&order[..2], [(236, 0), (236, 3)]);
    assert_eq!(order.last().map(|(rank, _)| *rank), Some(166));
    assert!(
        order
            .windows(2)
            .all(|pair| pair[0].0 > pair[1].0 || (pair[0].0 == pair[1].0 && pair[0].1 < pair[1].1)),
        "{order:?}"
    );
}

#[test]
fn one_thread_or_both_and_skipped_cores() {
    let desktop = capture("desktop-5950x");
    let one = plan(&ordered(CoreOrder::InSequence), &desktop).unwrap();
    let turns = one.round(0, 0);
    assert!(turns.iter().all(|turn| turn.cpus.len() == 1));
    assert_eq!(turns[0].cpus, [0]);
    let both = core_by_core(CoreByCoreOptions {
        threads: CoreThreads::Both,
        skip: [3, 5].map(|core| CoreRef { package: 0, core }).into(),
        ..CoreByCoreOptions::default()
    });
    let both = plan(&both, &desktop).unwrap();
    let turns = both.round(0, 0);
    assert_eq!(turns.len(), 14);
    assert!(turns.iter().all(|turn| turn.cpus.len() == 2));
    assert_eq!(turns[0].cpus, [0, 16]);
    assert!(
        turns
            .iter()
            .all(|turn| turn.core.core != 3 && turn.core.core != 5)
    );
}

#[test]
fn random_is_a_new_shuffle_every_round() {
    let desktop = capture("desktop-5950x");
    let random = plan(&ordered(CoreOrder::Random), &desktop).unwrap();
    let first = core_order(&random, 0, 42);
    assert_eq!(first, core_order(&random, 0, 42), "the same seed and round");
    assert_ne!(first, core_order(&random, 1, 42), "another round");
    assert_ne!(first, core_order(&random, 0, 43), "another seed");
    let mut sorted = first.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, (0..16).collect::<Vec<_>>(), "every core once");
}

#[test]
fn the_hybrid_laptop_alternates_and_prefers_its_performance_cores() {
    let laptop = capture("laptop-13700h");
    let alternating = plan(&ordered(CoreOrder::Alternating), &laptop).unwrap();
    assert_eq!(
        core_order(&alternating, 0, 0),
        [0, 25, 4, 26, 8, 27, 12, 28, 16, 29, 20, 30, 24, 31]
    );
    let preferred = plan(&ordered(CoreOrder::PreferredFirst), &laptop).unwrap();
    let order = core_order(&preferred, 0, 0);
    let performance: BTreeSet<u32> = order[..6].iter().copied().collect();
    assert_eq!(performance, BTreeSet::from([0, 4, 8, 12, 16, 20]));
}

#[test]
fn without_a_ranking_preferred_is_the_order_in_sequence() {
    let laptop = capture("laptop-6600u");
    assert!(laptop.topology.preference.is_none());
    let preferred = plan(&ordered(CoreOrder::PreferredFirst), &laptop).unwrap();
    let sequence = plan(&ordered(CoreOrder::InSequence), &laptop).unwrap();
    assert_eq!(core_order(&preferred, 0, 0), core_order(&sequence, 0, 0));
}

#[test]
fn every_capture_plans_what_it_can_run() {
    for name in [
        "desktop-5950x",
        "laptop-13700h",
        "laptop-6600u",
        "nas-5655g",
        "nas-e2124g",
    ] {
        let snapshot = capture(name);
        for kind in Kind::ALL {
            let planned = plan(&Test::default_for(kind), &snapshot);
            assert!(planned.is_ok(), "{name}, {kind}: {planned:?}");
        }
        let all = plan(&Test::default_for(Kind::AllCores), &snapshot).unwrap();
        assert_eq!(
            cpus_of(&all).len(),
            snapshot.topology.cpus.len(),
            "{name}: every logical CPU"
        );
        let Work::Mlucas { mlucas, .. } = &all.work else {
            panic!("{name}: {all:?}");
        };
        assert_eq!(mlucas.build, MlucasBuild::Avx2, "{name}");
        assert_eq!(mlucas.lengths.len(), 9, "{name}: all sizes in turn");
    }
}

#[test]
fn the_arm_machine_refuses_the_diagnostic_and_cooling() {
    let arm = capture("ci-aarch64");
    assert_eq!(
        plan(&Test::default_for(Kind::ProcessorDiagnostic), &arm),
        Err(Unavailable::DiagnosticNotX86)
    );
    assert_eq!(
        plan(&Test::default_for(Kind::Cooling), &arm),
        Err(Unavailable::NoTemperatureSensor)
    );
    let all = plan(&Test::default_for(Kind::AllCores), &arm).unwrap();
    let Work::Mlucas { mlucas, cpus } = &all.work else {
        panic!("{all:?}");
    };
    assert_eq!(mlucas.build, MlucasBuild::Asimd);
    assert_eq!(cpus.len(), 4);
    let avx2 = Test::new(
        Length::Minutes(Minutes::HOUR),
        Options::AllCores(Processor {
            instruction_set: InstructionSet::Avx2,
            ..Processor::default()
        }),
    )
    .unwrap();
    assert_eq!(
        plan(&avx2, &arm),
        Err(Unavailable::InstructionSetMissing(InstructionSet::Avx2))
    );
    assert!(plan(&Test::default_for(Kind::Memory), &arm).is_ok());
    assert!(plan(&Test::default_for(Kind::CoreByCore), &arm).is_ok());
}

fn built(name: &str) -> Snapshot {
    let dir = machine_dir().join("testdata/built").join(name);
    Snapshot::read(&Recording::load(&dir).unwrap().into_root())
}

#[test]
fn the_demo_machines_plan_as_ui_md_says() {
    let vm = built("virtual-machine");
    let diagnostic = plan(&Test::default_for(Kind::ProcessorDiagnostic), &vm).unwrap_err();
    assert_eq!(
        diagnostic,
        Unavailable::DiagnosticFlags {
            missing: vec!["avx2".to_owned(), "bmi2".to_owned(), "fma".to_owned()],
        }
    );
    assert_eq!(
        diagnostic.to_string(),
        "Needs a 64-bit x86 processor with AVX2. This one has SSE2 only."
    );
    let cooling = plan(&Test::default_for(Kind::Cooling), &vm).unwrap_err();
    assert_eq!(cooling, Unavailable::NoTemperatureSensor);
    assert_eq!(
        cooling.to_string(),
        "Needs a processor temperature sensor, and this machine has none."
    );
    for kind in [
        Kind::AllCores,
        Kind::CoreByCore,
        Kind::Memory,
        Kind::ProcessorAndMemory,
    ] {
        assert!(plan(&Test::default_for(kind), &vm).is_ok(), "{kind:?}");
    }
    let workstation = built("workstation");
    for kind in Kind::ALL {
        assert!(
            plan(&Test::default_for(kind), &workstation).is_ok(),
            "{kind:?}"
        );
    }
}

#[test]
fn the_hand_built_trees_plan() {
    let hybrid = tree("intel-hybrid");
    let sequence = plan(&ordered(CoreOrder::InSequence), &hybrid).unwrap();
    assert_eq!(core_order(&sequence, 0, 0), [0, 4, 8, 9, 10, 11]);
    let preferred = plan(&ordered(CoreOrder::PreferredFirst), &hybrid).unwrap();
    assert_eq!(&core_order(&preferred, 0, 0)[..2], [0, 4]);

    let amd = tree("amd-two-ccx");
    let sequence = plan(&ordered(CoreOrder::InSequence), &amd).unwrap();
    let groups: Vec<Vec<u32>> = sequence
        .round(0, 0)
        .iter()
        .map(|turn| turn.cpus.clone())
        .collect();
    assert_eq!(
        groups,
        [[0], [1], [2], [3]],
        "one cache group, then the other"
    );

    let arm = tree("aarch64");
    assert_eq!(
        plan(&Test::default_for(Kind::ProcessorDiagnostic), &arm),
        Err(Unavailable::DiagnosticNotX86)
    );
    for name in ["nas-ryzen", "nas-xeon"] {
        let snapshot = tree(name);
        // Sensor trees: CPUs, but neither cpuinfo nor meminfo, so every reason is the missing
        // reading.
        let reasons: Vec<Option<Unavailable>> = Kind::ALL
            .iter()
            .map(|kind| plan(&Test::default_for(*kind), &snapshot).err())
            .collect();
        let unknown = Some(Unavailable::ProcessorUnknown);
        assert_eq!(
            reasons,
            [
                unknown.clone(),
                unknown.clone(),
                unknown.clone(),
                Some(Unavailable::MemoryUnknown),
                unknown.clone(),
                unknown
            ],
            "{name}"
        );
    }
}

#[test]
fn a_missing_engine_makes_its_tests_unavailable() {
    let desktop = capture("desktop-5950x");
    let mask = all_cpus(&desktop);
    let without = Inventory::with(
        Path::new("/app/libexec"),
        Engine::ALL
            .into_iter()
            .filter(|engine| *engine != Engine::OpenDcDiag),
    );
    let diagnostic = Plan::new(
        &Test::default_for(Kind::ProcessorDiagnostic),
        &desktop,
        &without,
        &mask,
    );
    assert_eq!(
        diagnostic,
        Err(Unavailable::EngineMissing(Engine::OpenDcDiag))
    );
    assert_eq!(
        diagnostic.unwrap_err().to_string(),
        "The OpenDCDiag engine is not installed."
    );
    let no_avx2 = Inventory::with(Path::new("/app/libexec"), [Engine::Ramtest]);
    assert_eq!(
        Plan::new(
            &Test::default_for(Kind::AllCores),
            &desktop,
            &no_avx2,
            &mask
        ),
        Err(Unavailable::EngineMissing(Engine::Mlucas(
            MlucasBuild::Avx2
        )))
    );
    assert_eq!(
        Plan::new(
            &Test::default_for(Kind::ProcessorAndMemory),
            &desktop,
            &Inventory::with(
                Path::new("/app/libexec"),
                [Engine::Mlucas(MlucasBuild::Avx2)]
            ),
            &mask
        ),
        Err(Unavailable::EngineMissing(Engine::Ramtest))
    );
}

#[test]
fn a_sparse_mask_plans_only_allowed_cpus() {
    let desktop = capture("desktop-5950x");
    // Core 0 is CPUs 0 and 16: both left out.
    let mask = CpuMask::new("1-15,17-31".parse::<CpuList>().unwrap());
    let inventory = every_engine();
    let all = Plan::new(
        &Test::default_for(Kind::AllCores),
        &desktop,
        &inventory,
        &mask,
    )
    .unwrap();
    assert_eq!(cpus_of(&all).len(), 30);
    assert!(!cpus_of(&all).contains(&0));
    let cores = Plan::new(&ordered(CoreOrder::InSequence), &desktop, &inventory, &mask).unwrap();
    assert_eq!(core_order(&cores, 0, 0), (1..16).collect::<Vec<_>>());
    let Work::Memory(memory) = Plan::new(
        &Test::default_for(Kind::Memory),
        &desktop,
        &inventory,
        &mask,
    )
    .unwrap()
    .work
    else {
        panic!("a memory plan");
    };
    assert_eq!(memory.threads, 15, "one per core with an allowed CPU");
    // A thread count from a file is capped at the online CPUs of the mask, not at the mask, which
    // can list CPUs that are only possible.
    let many = Test::new(
        Length::Rounds(Rounds::ONE),
        Options::Memory(MemoryOptions {
            threads: Some(Threads::new(64).unwrap()),
            ..MemoryOptions::default()
        }),
    )
    .unwrap();
    let wide = CpuMask::new("0-239".parse::<CpuList>().unwrap());
    let Work::Memory(memory) = Plan::new(&many, &desktop, &inventory, &wide).unwrap().work else {
        panic!("a memory plan");
    };
    assert_eq!(memory.threads, 32);
    // Only CPU 16 of core 0: the core is tested on its second thread.
    let mask = CpuMask::new("16".parse::<CpuList>().unwrap());
    let cores = Plan::new(&ordered(CoreOrder::InSequence), &desktop, &inventory, &mask).unwrap();
    let turns = cores.round(0, 0);
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].cpus, [16]);
    let chosen = Test::new(
        Length::Minutes(Minutes::HOUR),
        Options::AllCores(Processor {
            cpus: CpuChoice::only("0-3".parse().unwrap()).unwrap(),
            ..Processor::default()
        }),
    )
    .unwrap();
    assert_eq!(
        Plan::new(&chosen, &desktop, &inventory, &mask),
        Err(Unavailable::NoCpus)
    );
}

#[test]
fn memory_sizes_follow_the_worker() {
    let desktop = capture("desktop-5950x");
    let info = desktop.memory.info.value().unwrap();
    let (default, maximum) = memory_sizes(info, 0).unwrap();
    let available = info.available_bytes.unwrap();
    assert_eq!(maximum, available - (1 << 30));
    assert_eq!(default, available - info.total_bytes / 10);
    let Work::Memory(memory) = plan(&Test::default_for(Kind::Memory), &desktop)
        .unwrap()
        .work
    else {
        panic!("a memory plan");
    };
    assert_eq!(memory.size_bytes, default / (1 << 20) * (1 << 20));
    assert_eq!(memory.threads, 16);
    assert!(!memory.capped);
    let Work::ProcessorAndMemory { memory, cpus, .. } =
        plan(&Test::default_for(Kind::ProcessorAndMemory), &desktop)
            .unwrap()
            .work
    else {
        panic!("a combined plan");
    };
    assert_eq!(cpus.len(), 32);
    let less = default - 32 * MLUCAS_RESIDENT_LARGE;
    assert_eq!(memory.size_bytes, less / (1 << 20) * (1 << 20));
}

#[test]
fn estimates_add_up() {
    let desktop = capture("desktop-5950x");
    let planner = |test: &Test| plan(test, &desktop);
    let memory = |rounds: u32| {
        let test = Test::default_for(Kind::Memory)
            .with_length(Length::Rounds(Rounds::new(u64::from(rounds)).unwrap()))
            .unwrap();
        let Work::Memory(memory) = plan(&test, &desktop).unwrap().work else {
            panic!("a memory plan");
        };
        memory_preparation(&memory) + memory_round(&memory) * rounds
    };
    let quick = Sequence::quick_check().estimate(planner);
    assert_eq!(quick.total, Some(Duration::from_mins(10) + memory(1)));
    // Pinned: 20,511 MiB at 14.5 GiB/s, 2 s of baseline and a pass that fills (3.381 s), then one
    // round of 100.5 passes (138.830 s) and the 10 s of the hold test.
    assert_eq!(quick.total, Some(Duration::from_millis(752_211)));
    assert_eq!(quick.skipped, 0);
    let overnight = Sequence::overnight().estimate(planner);
    let cores = Duration::from_mins(2 * 16 * 3);
    assert_eq!(
        overnight.total,
        Some(Duration::from_hours(2) + cores + memory(4))
    );
    // On the arm machine every step of both runs; the memory step is about a minute and more.
    let arm = capture("ci-aarch64");
    let quick = Sequence::quick_check().estimate(|test| plan(test, &arm));
    assert_eq!(quick.skipped, 0);
    assert!(quick.total.unwrap() > Duration::from_mins(11));
    let cooling = plan(&Test::default_for(Kind::Cooling), &desktop).unwrap();
    assert!(matches!(cooling.span, Span::Settle { .. }));
    assert_eq!(estimate(&cooling), Some(Duration::from_mins(45)));
    let until = Test::default_for(Kind::AllCores)
        .with_length(Length::UntilStopped)
        .unwrap();
    assert_eq!(estimate(&plan(&until, &desktop).unwrap()), None);
}

#[test]
fn on_armv8_mlucas_runs_only_radix_sets_that_pass_and_covers_them() {
    // x86-64: Mlucas tries every radix set of every length.
    for build in [MlucasBuild::Sse2, MlucasBuild::Avx2, MlucasBuild::Avx512] {
        for length in fft_lengths(ComputationSize::All) {
            assert_eq!(radix_set(build, length.kilo, 0), None);
        }
    }
    // ARMv8: none at the lengths that pass whole, else never a leading radix of 128 or 1024,
    // a different set for each turn, and every product the length.
    for length in fft_lengths(ComputationSize::All) {
        let sets: BTreeSet<&[u32]> = (0..16)
            .filter_map(|turn| radix_set(MlucasBuild::Asimd, length.kilo, turn))
            .collect();
        if length.kilo <= 64 {
            assert!(sets.is_empty(), "{} K", length.kilo);
            continue;
        }
        assert!(sets.len() >= 3, "{} K: {sets:?}", length.kilo);
        assert_ne!(
            radix_set(MlucasBuild::Asimd, length.kilo, 0),
            radix_set(MlucasBuild::Asimd, length.kilo, 1)
        );
        for set in sets {
            assert!(![128, 1024].contains(&set[0]), "{} K: {set:?}", length.kilo);
            // Mlucas's complex radices multiply to half the length in doubles: kilo K = 2 * 512 * kilo.
            assert_eq!(set.iter().product::<u32>(), length.kilo * 512, "{set:?}");
        }
    }
}
