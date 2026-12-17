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

//! The rules of a retest (src/retest.rs): the machine's app-specific ID, whether a record is this
//! machine's, the workload a retest copies and the cores it skips.

// The whole crate is test code: its helpers may unwrap, as the tests do.
#![cfg(test)]

use std::{collections::BTreeSet, path::Path};

use engine::{
    inventory::CpuMask,
    record::Definition,
    retest::{self, Here, Match, Recorded, Refusal},
    sequence::OnFailure,
    test::{
        ComputationSize, CoreByCoreOptions, CoreOrder, CoreRef, CoreThreads, CoreTime, CpuChoice,
        InstructionSet, Kind, Length, LoadPattern, Minutes, Options, Processor, Rounds, Test,
    },
};
use machine::{Reading, Reason, Snapshot, recording::Recording};

fn capture(name: &str) -> Snapshot {
    let dir = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../machine/tests"))
        .join("testdata/captures")
        .join(name);
    Snapshot::read(&Recording::load(&dir).unwrap().into_root())
}

const HERE: &str = "7420b0a3b5b449c19f13bf8456861fd6";
const ELSEWHERE: &str = "0b1c2d3e4f5a46b7889900aabbccddee";

fn core(core: u32) -> CoreRef {
    CoreRef { package: 0, core }
}

fn applies(
    then: &Snapshot,
    recorded: Option<&str>,
    affected: &BTreeSet<CoreRef>,
    now: &Snapshot,
    here: Option<&str>,
) -> Result<Match, Refusal> {
    let snapshot = serde_json::to_value(then).unwrap();
    retest::applies(
        &Recorded {
            snapshot: &snapshot,
            machine: recorded,
            affected,
        },
        &Here {
            snapshot: now,
            machine: here,
        },
    )
}

#[test]
fn the_machine_id_is_app_specific_by_systemd_s_scheme() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("machine-id");
    std::fs::write(&path, "0123456789abcdef0123456789abcdef\n").unwrap();
    // HMAC-SHA256 keyed with the machine ID over "com.leinardi.Cautes", its first 16 bytes marked as
    // a version 4 UUID (Python's hmac gives 7420b0a3b5b479c11f13bf8456861fd6…).
    assert_eq!(retest::machine_id(&path).as_deref(), Some(HERE));
    assert!(!HERE.contains("0123456789abcdef"));
    for wrong in ["", "0123", "0123456789abcdef0123456789abcdeg"] {
        std::fs::write(&path, wrong).unwrap();
        assert_eq!(retest::machine_id(&path), None, "{wrong:?}");
    }
    assert_eq!(retest::machine_id(&directory.path().join("missing")), None);
}

#[test]
fn a_record_of_this_machine_is_retested() {
    let desktop = capture("desktop-5950x");
    let affected = BTreeSet::from([core(3)]);
    assert_eq!(
        applies(&desktop, Some(HERE), &affected, &desktop, Some(HERE)),
        Ok(Match::Machine)
    );
}

#[test]
fn a_record_copied_from_an_identical_machine_is_refused() {
    let desktop = capture("desktop-5950x");
    let affected = BTreeSet::from([core(3)]);
    assert_eq!(
        applies(&desktop, Some(ELSEWHERE), &affected, &desktop, Some(HERE)),
        Err(Refusal::OtherMachine)
    );
    // Nor when this machine's ID cannot be read.
    assert_eq!(
        applies(&desktop, Some(HERE), &affected, &desktop, None),
        Err(Refusal::OtherMachine)
    );
}

#[test]
fn a_record_from_before_the_id_is_matched_by_number() {
    let desktop = capture("desktop-5950x");
    let affected = BTreeSet::from([core(3)]);
    assert_eq!(
        applies(&desktop, None, &affected, &desktop, Some(HERE)),
        Ok(Match::ByNumber)
    );
    assert_eq!(
        applies(&desktop, None, &affected, &desktop, None),
        Ok(Match::ByNumber)
    );
    // Another processor with a core of the same number is refused.
    let laptop = capture("laptop-6600u");
    assert_eq!(
        applies(
            &laptop,
            None,
            &BTreeSet::from([core(0)]),
            &desktop,
            Some(HERE)
        ),
        Err(Refusal::OtherProcessor)
    );
}

#[test]
fn the_same_id_with_another_topology_is_refused() {
    let desktop = capture("desktop-5950x");
    let mut swapped = desktop.clone();
    // A core of the record whose logical CPUs are others now (another processor in the same
    // installation, or a core taken offline).
    let first = swapped
        .topology
        .cpus
        .iter()
        .find(|cpu| cpu.core.value() == Some(&3))
        .map(|cpu| cpu.id)
        .unwrap();
    swapped.topology.cpus.retain(|cpu| cpu.id != first);
    let affected = BTreeSet::from([core(3)]);
    for (recorded, here) in [(Some(HERE), Some(HERE)), (None, Some(HERE))] {
        assert_eq!(
            applies(&desktop, recorded, &affected, &swapped, here),
            Err(Refusal::TopologyChanged(core(3))),
            "{recorded:?}"
        );
    }
    // A core the machine does not have.
    assert_eq!(
        applies(
            &desktop,
            Some(HERE),
            &BTreeSet::from([core(999)]),
            &desktop,
            Some(HERE)
        ),
        Err(Refusal::Ambiguous)
    );
}

#[test]
fn a_record_that_cannot_tell_its_cores_is_refused() {
    let desktop = capture("desktop-5950x");
    let affected = BTreeSet::from([core(3)]);
    assert_eq!(
        applies(&desktop, Some(HERE), &BTreeSet::new(), &desktop, Some(HERE)),
        Err(Refusal::NothingAffected)
    );
    let mut unread = desktop.clone();
    unread.topology.cpus[0].core = Reading::NoValue(Reason::NoSuchFile);
    assert_eq!(
        applies(&unread, Some(HERE), &affected, &desktop, Some(HERE)),
        Err(Refusal::Ambiguous)
    );
    let nothing = serde_json::Value::Null;
    assert_eq!(
        retest::applies(
            &Recorded {
                snapshot: &nothing,
                machine: Some(HERE),
                affected: &affected,
            },
            &Here {
                snapshot: &desktop,
                machine: Some(HERE),
            },
        ),
        Err(Refusal::NoSetup)
    );
}

fn core_by_core(size: ComputationSize, set: InstructionSet, cores: CoreByCoreOptions) -> Test {
    Test::new(
        Length::Minutes(Minutes::HOUR),
        Options::CoreByCore {
            size,
            instruction_set: set,
            cores,
        },
    )
    .unwrap()
}

fn tuned() -> CoreByCoreOptions {
    CoreByCoreOptions {
        time_on_each_core: CoreTime::from_secs(120).unwrap(),
        order: CoreOrder::Random,
        threads: CoreThreads::Both,
        skip: BTreeSet::from([core(7)]),
        load: LoadPattern::LoadAndIdle,
    }
}

fn retested(size: ComputationSize, set: InstructionSet) -> Test {
    core_by_core(
        size,
        set,
        CoreByCoreOptions {
            order: CoreOrder::InSequence,
            skip: BTreeSet::new(),
            ..tuned()
        },
    )
    .with_length(Length::Rounds(Rounds::ONE))
    .unwrap()
}

fn definition(tests: Vec<Test>) -> Definition {
    Definition {
        tests,
        on_failure: OnFailure::GoOn,
    }
}

#[test]
fn a_core_by_core_step_is_copied_in_sequence_for_one_round() {
    let step = core_by_core(ComputationSize::Large, InstructionSet::Avx2, tuned());
    let all = definition(vec![Test::default_for(Kind::AllCores), step]);
    assert_eq!(
        retest::workload(Some(&all), Some(1)),
        retested(ComputationSize::Large, InstructionSet::Avx2)
    );
}

#[test]
fn another_step_lends_its_processor_options_to_the_first_core_by_core_step() {
    let all_cores = Test::new(
        Length::Minutes(Minutes::HOUR),
        Options::AllCores(Processor {
            size: ComputationSize::Small,
            instruction_set: InstructionSet::Sse2,
            cpus: CpuChoice::All,
        }),
    )
    .unwrap();
    let step = core_by_core(ComputationSize::Large, InstructionSet::Avx2, tuned());
    let sequence = definition(vec![step, all_cores, Test::default_for(Kind::Memory)]);
    // Found in All Cores: its size and instruction set, the Core by Core step's core options.
    assert_eq!(
        retest::workload(Some(&sequence), Some(1)),
        retested(ComputationSize::Small, InstructionSet::Sse2)
    );
    // Found in Memory, which has neither: the Core by Core step whole.
    assert_eq!(
        retest::workload(Some(&sequence), Some(2)),
        retested(ComputationSize::Large, InstructionSet::Avx2)
    );
}

#[test]
fn without_a_core_by_core_step_the_defaults_are_retested() {
    let defaults = Test::default_for(Kind::CoreByCore)
        .with_length(Length::Rounds(Rounds::ONE))
        .unwrap();
    assert_eq!(retest::workload(None, Some(0)), defaults);
    let memory = definition(vec![Test::default_for(Kind::Memory)]);
    assert_eq!(retest::workload(Some(&memory), Some(0)), defaults);
}

#[test]
fn the_cores_to_skip_are_every_other_core_of_the_machine_at_the_start() {
    let desktop = capture("desktop-5950x");
    let all = CpuMask::new(desktop.topology.cpus.iter().map(|cpu| cpu.id).collect());
    let targets = BTreeSet::from([core(3)]);
    let skip = retest::skip_for(&targets, &desktop.topology, &all).unwrap();
    assert_eq!(skip.len(), desktop.topology.cores().len() - 1);
    assert!(!skip.contains(&core(3)));
    // A core that came online after the page opened is skipped, not tested.
    let mut grown = desktop.clone();
    let mut extra = grown.topology.cpus.last().unwrap().clone();
    extra.id += 1;
    extra.core = Reading::Value(900);
    grown.topology.cpus.push(extra);
    let grown_mask = CpuMask::new(grown.topology.cpus.iter().map(|cpu| cpu.id).collect());
    let skip = retest::skip_for(&targets, &grown.topology, &grown_mask).unwrap();
    assert!(skip.contains(&core(900)));
    // A target Cautes may not use, or that is gone, is refused.
    let without = CpuMask::new(
        desktop
            .topology
            .cpus
            .iter()
            .filter(|cpu| cpu.core.value() != Some(&3))
            .map(|cpu| cpu.id)
            .collect(),
    );
    assert_eq!(
        retest::skip_for(&targets, &desktop.topology, &without),
        Err(Refusal::TopologyChanged(core(3)))
    );
    assert_eq!(
        retest::skip_for(&BTreeSet::from([core(999)]), &desktop.topology, &all),
        Err(Refusal::TopologyChanged(core(999)))
    );
}
