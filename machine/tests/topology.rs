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

//! Topology and features of hand-built trees: a hybrid Intel processor, an AMD one with two core
//! complexes and an aarch64 one; and a `cpuinfo` that grows with the machine.

// The whole crate is test code: its helpers may unwrap, as the tests do.
#![cfg(test)]

use std::{collections::BTreeMap, fmt::Write as _, path::Path};

use machine::{
    Failure, Reading, Reason, Root, Snapshot,
    cpulist::CpuList,
    features::{CpuInfo, Diagnostic, Features, MlucasBuild},
    test_util::Tree,
    topology::{ClockGroup, CoreKinds, Topology},
};

/// A hand-built tree of `machine/tests/trees/`.
fn tree(name: &str) -> Root {
    Root::live(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/trees")
            .join(name),
    )
}

fn list(text: &str) -> CpuList {
    text.parse().unwrap()
}

#[test]
fn a_hybrid_intel_processor() {
    let snapshot = Snapshot::read(&tree("intel-hybrid"));
    let topology = &snapshot.topology;
    assert_eq!(topology.online, Reading::Value(list("0-7")));
    let cores: Vec<(u32, String)> = topology
        .cores()
        .into_iter()
        .map(|core| (core.id, core.cpus.to_string()))
        .collect();
    assert_eq!(
        cores,
        [
            (0, "0-1"),
            (4, "2-3"),
            (8, "4"),
            (9, "5"),
            (10, "6"),
            (11, "7")
        ]
        .map(|(id, cpus)| (id, cpus.to_owned()))
    );
    assert_eq!(topology.packages().len(), 1);
    assert_eq!(
        topology.kinds,
        Reading::Value(CoreKinds::Hybrid {
            performance: list("0-3"),
            efficiency: list("4-7")
        })
    );
    assert_eq!(topology.cache_groups(), [list("0-7")]);
    let preference = topology.preference.as_ref().unwrap();
    assert_eq!(preference.get(&0), Some(&70));
    assert_eq!(preference.get(&7), Some(&41));
    assert!(
        topology
            .caches
            .value()
            .unwrap()
            .iter()
            .any(|cache| cache.level == 2
                && cache.cpus == list("4-7")
                && cache.size_bytes == Some(2 << 20))
    );

    let Reading::Value(CpuInfo::X86_64(cpu)) = &snapshot.features.cpu else {
        panic!("{:?}", snapshot.features.cpu);
    };
    assert_eq!(
        (cpu.vendor.as_str(), cpu.family, cpu.model, cpu.stepping),
        ("GenuineIntel", 6, 186, Some(2))
    );
    assert_eq!(cpu.microcode.as_deref(), Some("0x4123"));
    assert_eq!(snapshot.features.mlucas, Some(MlucasBuild::Avx2));
    assert_eq!(snapshot.features.diagnostic, Diagnostic::Available);
    let Reading::Value(vulnerabilities) = &snapshot.features.vulnerabilities else {
        panic!("no vulnerabilities");
    };
    assert_eq!(
        vulnerabilities.get("meltdown"),
        Some(&Reading::Value("Not affected".to_owned()))
    );
}

#[test]
fn an_amd_processor_with_two_cache_groups() {
    let snapshot = Snapshot::read(&tree("amd-two-ccx"));
    let topology = &snapshot.topology;
    assert_eq!(topology.cores().len(), 4);
    assert!(topology.cores().iter().all(|core| core.cpus.len() == 2));
    assert_eq!(topology.cache_groups(), [list("0-1,4-5"), list("2-3,6-7")]);
    assert_eq!(
        topology.kinds,
        Reading::Value(CoreKinds::Uniform),
        "one highest clock: one kind, whatever the ranking"
    );
    let preference = topology.preference.as_ref().unwrap();
    assert_eq!(
        (
            preference[&0],
            preference[&2],
            preference[&3],
            preference[&4]
        ),
        (236, 206, 236, 236)
    );
    assert_eq!(snapshot.features.mlucas, Some(MlucasBuild::Avx2));
    assert_eq!(snapshot.features.diagnostic, Diagnostic::Available);
}

#[test]
fn an_aarch64_processor() {
    let snapshot = Snapshot::read(&tree("aarch64"));
    let Reading::Value(CpuInfo::Aarch64(cpu)) = &snapshot.features.cpu else {
        panic!("{:?}", snapshot.features.cpu);
    };
    assert_eq!(
        (cpu.implementer, cpu.part, cpu.revision),
        (0x41, 0xd03, Some(4))
    );
    assert!(cpu.features.contains("asimd"));
    assert_eq!(snapshot.features.mlucas, Some(MlucasBuild::Asimd));
    assert_eq!(snapshot.features.diagnostic, Diagnostic::NotX86);
    assert_eq!(snapshot.topology.kinds, Reading::Value(CoreKinds::Uniform));
    assert_eq!(
        snapshot.topology.preference, None,
        "no CPPC: the system does not rank the cores"
    );
    assert_eq!(snapshot.topology.cores().len(), 4);
}

#[test]
fn kinds_by_highest_clock_without_hybrid_pmus() {
    let tree = Tree::new();
    tree.file("/sys/devices/system/cpu/online", "0-3\n");
    for (cpu, khz) in [
        (0, 3_000_000),
        (1, 3_000_000),
        (2, 2_000_000),
        (3, 2_000_000),
    ] {
        tree.file(
            &format!("/sys/devices/system/cpu/cpu{cpu}/cpufreq/cpuinfo_max_freq"),
            format!("{khz}\n"),
        );
    }
    let topology = Topology::read(&Root::live(tree.path()));
    assert_eq!(
        topology.kinds,
        Reading::Value(CoreKinds::ByClock {
            groups: vec![
                ClockGroup {
                    max_freq_khz: 3_000_000,
                    cpus: list("0-1")
                },
                ClockGroup {
                    max_freq_khz: 2_000_000,
                    cpus: list("2-3")
                },
            ]
        })
    );
    assert!(topology.cores().is_empty(), "no core_id: no cores to name");
}

/// A `cpuinfo` of `cpus` x86-64 processors, over 2 KiB each.
fn cpuinfo(cpus: u32) -> String {
    let flags = "fpu sse2 avx avx2 fma bmi2 ".repeat(80);
    let mut text = String::new();
    for cpu in 0..cpus {
        write!(
            text,
            "processor\t: {cpu}\nvendor_id\t: AuthenticAMD\ncpu family\t: 25\nmodel\t\t: 1\n\
             model name\t: Big\nflags\t\t: {flags}\n\n"
        )
        .unwrap();
    }
    text
}

#[test]
fn a_cpuinfo_of_512_cpus_is_read_whole() {
    let tree = Tree::new();
    let text = cpuinfo(512);
    assert!(text.len() > 1 << 20, "{} bytes", text.len());
    tree.file("/proc/cpuinfo", text)
        .file("/sys/devices/system/cpu/possible", "0-511\n");
    let features = Features::read(&Root::live(tree.path()));
    assert_eq!(features.mlucas, Some(MlucasBuild::Avx2));
    assert_eq!(features.diagnostic, Diagnostic::Available);
}

#[test]
fn a_cpuinfo_over_its_bound_gives_no_partial_flags() {
    let tree = Tree::new();
    tree.file("/proc/cpuinfo", cpuinfo(512))
        .file("/sys/devices/system/cpu/possible", "0-3\n");
    let features = Features::read(&Root::live(tree.path()));
    let Reading::NoValue(reason) = features.cpu else {
        panic!("{:?}", features.cpu);
    };
    assert!(matches!(reason, Reason::InputTooLarge { .. }), "{reason:?}");
    assert_eq!(reason.to_string(), "input larger than expected");
    assert_eq!(features.mlucas, None);
    assert_eq!(features.diagnostic, Diagnostic::Unknown);
}
#[test]
fn a_cpu_without_a_highest_clock_leaves_the_kinds_unknown() {
    let tree = Tree::new();
    tree.file("/sys/devices/system/cpu/online", "0-1\n").file(
        "/sys/devices/system/cpu/cpu0/cpufreq/cpuinfo_max_freq",
        "3000000\n",
    );
    let topology = Topology::read(&Root::live(tree.path()));
    assert_eq!(topology.kinds, Reading::NoValue(Reason::NoSuchFile));
}

#[test]
fn without_the_online_list_nothing_is_claimed() {
    let tree = Tree::new();
    tree.dir("/sys/devices/system/cpu");
    let topology = Topology::read(&Root::live(tree.path()));
    assert_eq!(topology.online, Reading::NoValue(Reason::NoSuchFile));
    assert_eq!(topology.kinds, Reading::NoValue(Reason::NoSuchFile));
    assert_eq!(topology.caches, Reading::NoValue(Reason::NoSuchFile));
    assert_eq!(topology.cpus, [] as [machine::topology::LogicalCpu; 0]);
    assert_eq!(
        topology.cache_groups(),
        [] as [machine::cpulist::CpuList; 0]
    );
}

#[test]
fn an_implausible_online_list_is_not_expanded() {
    let tree = Tree::new();
    tree.file("/sys/devices/system/cpu/online", "0-4294967295\n");
    let topology = Topology::read(&Root::live(tree.path()));
    assert_eq!(topology.online, Reading::NoValue(Reason::Implausible));
    assert_eq!(topology.cpus, [] as [machine::topology::LogicalCpu; 0]);
    assert_eq!(topology.kinds, Reading::NoValue(Reason::Implausible));
}

#[test]
fn failed_reads_keep_their_reason() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/trees/amd-two-ccx");
    let failures = BTreeMap::from([
        (
            "/sys/devices/system/cpu/vulnerabilities/meltdown".to_owned(),
            Failure::Denied,
        ),
        (
            "/sys/devices/system/cpu/cpu5/cache".to_owned(),
            Failure::NoValueNow,
        ),
    ]);
    let snapshot = Snapshot::read(&Root::live_with_failures(base, failures));
    let Reading::Value(vulnerabilities) = &snapshot.features.vulnerabilities else {
        panic!("no vulnerabilities");
    };
    assert_eq!(
        vulnerabilities.get("meltdown"),
        Some(&Reading::NoValue(Reason::NeedsPrivileges))
    );
    assert_eq!(
        snapshot.topology.caches,
        Reading::NoValue(Reason::NoValueNow)
    );
}
