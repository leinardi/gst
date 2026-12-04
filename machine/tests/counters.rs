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

//! Clock, load, counters and power source of hand-built trees: what each reads, and the reason of
//! each kind of missing or `ENODATA` file.

// The whole crate is test code: its helpers may unwrap, as the tests do.
#![cfg(test)]

use std::{collections::BTreeMap, path::Path, path::PathBuf};

use machine::{
    Failure, Reading, Reason, Root, Snapshot,
    clock::{ClockSource, Clocks, Frequency},
    counters::Counters,
    cpulist::CpuList,
    load::{Load, utilisation},
    power::Power,
    test_util::Tree,
};

fn base(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/trees")
        .join(name)
}

fn tree(name: &str) -> Root {
    Root::live(base(name))
}

fn cpus(text: &str) -> CpuList {
    text.parse().unwrap()
}

#[test]
fn two_readings_give_the_utilisation() {
    let tree = Tree::new();
    tree.file("/proc/stat", "cpu  300 0 100 600 0 0 0 0 0 0\ncpu0 100 0 0 100 0 0 0 0 0 0\ncpu1 200 0 100 500 0 0 0 0 0 0\n");
    let root = Root::live(tree.path());
    let online = Reading::Value(cpus("0-1"));
    let before = Load::read(&root, &online);
    tree.file("/proc/stat", "cpu  450 0 150 800 0 0 0 0 0 0\ncpu0 175 0 0 125 0 0 0 0 0 0\ncpu1 270 0 150 680 0 0 0 0 0 0\n");
    let after = Load::read(&root, &online);
    let share = |cpu: u32| {
        let (Some(Reading::Value(old)), Some(Reading::Value(new))) =
            (value(&before.cpus).get(&cpu), value(&after.cpus).get(&cpu))
        else {
            panic!("cpu{cpu} has no counters");
        };
        utilisation(old, new)
    };
    assert_eq!(share(0), Some(0.75));
    assert_eq!(share(1), Some(0.4));
    let (Reading::Value(old), Reading::Value(new)) = (before.total, after.total) else {
        panic!("no total");
    };
    assert_eq!(utilisation(&old, &new), Some(0.5));
}

#[test]
fn a_laptop_with_kernel_averages_throttling_a_battery_and_rapl_limits() {
    let snapshot = Snapshot::read(&tree("intel-hybrid"));
    let clock = &value(&snapshot.clocks.cpus)[0];
    assert_eq!(
        clock.current,
        Reading::Value(Frequency {
            khz: 3_900_000,
            source: ClockSource::KernelAverage
        })
    );
    assert_eq!(clock.driver, Reading::Value("intel_pstate".to_owned()));
    assert_eq!(clock.base_khz, Reading::Value(2_400_000));
    let Some(Reading::Value(throttle)) = value(&snapshot.counters.throttle).get(&0) else {
        panic!("{:?}", snapshot.counters.throttle);
    };
    assert_eq!(
        (throttle.core_count, throttle.core_time_ms),
        (3, Reading::Value(14))
    );
    assert_eq!(snapshot.counters.interrupts.thermal, Reading::Value(8));
    assert_eq!(
        snapshot.counters.interrupts.deferred_error,
        Reading::NoValue(Reason::NotListed)
    );
    assert_eq!(snapshot.counters.machine_check_banks, Reading::Value(3));
    let Reading::Value(edac) = &snapshot.counters.edac else {
        panic!("{:?}", snapshot.counters.edac);
    };
    assert_eq!(edac[0].driver, Reading::Value("igen6".to_owned()));
    let Reading::Value(supplies) = &snapshot.power.supplies else {
        panic!("{:?}", snapshot.power.supplies);
    };
    let names: Vec<&str> = supplies.iter().map(|supply| supply.name.as_str()).collect();
    assert_eq!(names, ["AC", "BAT0"]);
    assert_eq!(supplies[0].online, Reading::Value(false));
    assert_eq!(supplies[1].status, Reading::Value("Discharging".to_owned()));
    assert_eq!(supplies[1].current_ua, Reading::Value(1_450_000));
    assert_eq!(
        supplies[1].power_uw,
        Reading::NoValue(Reason::NoSuchFile),
        "no product of current and voltage"
    );
    let Reading::Value(zones) = &snapshot.power.zones else {
        panic!("{:?}", snapshot.power.zones);
    };
    let Reading::Value(constraints) = &zones[0].constraints else {
        panic!("no constraints");
    };
    let limits: Vec<Reading<u64>> = constraints
        .iter()
        .map(|constraint| constraint.limit_uw)
        .collect();
    assert_eq!(
        limits,
        [Reading::Value(45_000_000), Reading::Value(45_000_000)]
    );
    let Some(Reading::Value(times)) = value(&snapshot.load.cpus).get(&7) else {
        panic!("{:?}", snapshot.load.cpus);
    };
    assert_eq!(times.user, 1000);
}

#[test]
fn the_nas_machines_on_kernel_6_12() {
    let ryzen = Snapshot::read(&tree("nas-ryzen"));
    assert_eq!(
        value(&ryzen.clocks.cpus)[0].current,
        Reading::Value(Frequency {
            khz: 3_900_000,
            source: ClockSource::Momentary
        }),
        "no cpuinfo_avg_freq before 7.0"
    );
    let Reading::Value(edac) = &ryzen.counters.edac else {
        panic!("{:?}", ryzen.counters.edac);
    };
    assert_eq!(edac[0].driver, Reading::Value("F19h_M50h".to_owned()));
    assert_eq!(ryzen.power.supplies, Reading::Value(Vec::new()));
    assert_eq!(ryzen.power.zones, Reading::Value(Vec::new()));

    let xeon = Snapshot::read(&tree("nas-xeon"));
    let Reading::Value(edac) = &xeon.counters.edac else {
        panic!("{:?}", xeon.counters.edac);
    };
    assert_eq!(edac[0].driver, Reading::Value("IE31200".to_owned()));
    assert!(matches!(
        value(&xeon.counters.throttle).get(&1),
        Some(Reading::Value(_))
    ));
    let Reading::Value(zones) = &xeon.power.zones else {
        panic!("{:?}", xeon.power.zones);
    };
    let Reading::Value(constraints) = &zones[0].constraints else {
        panic!("no constraints");
    };
    let limits: Vec<Reading<u64>> = constraints
        .iter()
        .map(|constraint| constraint.limit_uw)
        .collect();
    assert_eq!(
        limits,
        [Reading::Value(71_000_000), Reading::Value(100_000_000)]
    );
}

#[test]
fn a_missing_file_of_each_kind_gives_its_reason() {
    let snapshot = Snapshot::read(&tree("amd-two-ccx"));
    assert_eq!(
        value(&snapshot.clocks.cpus)[0].base_khz,
        Reading::NoValue(Reason::NoSuchFile)
    );
    assert_eq!(
        value(&snapshot.counters.throttle).get(&0),
        Some(&Reading::NoValue(Reason::NoSuchFile))
    );
    assert_eq!(
        snapshot.counters.interrupts.thermal,
        Reading::NoValue(Reason::NotListed)
    );
    assert_eq!(
        snapshot.counters.interrupts.deferred_error,
        Reading::Value(0)
    );
    assert_eq!(snapshot.counters.edac, Reading::NoValue(Reason::NoSuchFile));
    assert_eq!(snapshot.power.supplies, Reading::Value(Vec::new()));

    let empty = Tree::new();
    let root = Root::live(empty.path());
    let online = Reading::Value(cpus("0"));
    let load = Load::read(&root, &online);
    assert_eq!(load.total, Reading::NoValue(Reason::NoSuchFile));
    assert_eq!(
        value(&load.cpus).get(&0),
        Some(&Reading::NoValue(Reason::NoSuchFile))
    );
    assert_eq!(
        value(&Clocks::read(&root, &online).cpus)[0].current,
        Reading::NoValue(Reason::NoSuchFile)
    );
    let counters = Counters::read(&root, &online);
    assert_eq!(
        counters.interrupts.machine_check,
        Reading::NoValue(Reason::NoSuchFile)
    );
    assert_eq!(
        counters.machine_check_banks,
        Reading::NoValue(Reason::NoSuchFile)
    );
    let power = Power::read(&root);
    assert_eq!(power.supplies, Reading::NoValue(Reason::NoSuchFile));
    assert_eq!(power.zones, Reading::NoValue(Reason::NoSuchFile));
}

#[test]
fn an_enodata_file_of_each_kind_gives_no_value_now() {
    let rapl = "/sys/devices/virtual/powercap/intel-rapl/intel-rapl:0";
    let battery = "/sys/devices/LNXSYSTM:00/LNXSYBUS:00/PNP0C0A:00/power_supply/BAT0";
    let failures: BTreeMap<String, Failure> = [
        "/sys/devices/system/cpu/cpu0/cpufreq/cpuinfo_avg_freq",
        "/sys/devices/system/cpu/cpu1/thermal_throttle/core_throttle_count",
        "/proc/stat",
        "/proc/interrupts",
        "/sys/devices/system/edac/mc/mc0/ce_count",
        &format!("{battery}/current_now"),
        &format!("{rapl}/constraint_0_power_limit_uw"),
    ]
    .into_iter()
    .map(|path| (path.to_owned(), Failure::NoValueNow))
    .chain([(format!("{rapl}/energy_uj"), Failure::Denied)])
    .collect();
    let snapshot = Snapshot::read(&Root::live_with_failures(base("intel-hybrid"), failures));
    let now = Some(Reason::NoValueNow);
    assert_eq!(
        reason(&value(&snapshot.clocks.cpus)[0].current),
        now,
        "not the momentary value instead"
    );
    assert_eq!(
        value(&snapshot.counters.throttle).get(&1).and_then(reason),
        now
    );
    assert_eq!(reason(&snapshot.load.total), now);
    assert_eq!(value(&snapshot.load.cpus).get(&3).and_then(reason), now);
    assert_eq!(reason(&snapshot.counters.interrupts.thermal), now);
    let Reading::Value(edac) = &snapshot.counters.edac else {
        panic!("{:?}", snapshot.counters.edac);
    };
    assert_eq!(reason(&edac[0].corrected), now);
    let Reading::Value(supplies) = &snapshot.power.supplies else {
        panic!("no supplies");
    };
    assert_eq!(reason(&supplies[1].current_ua), now);
    let Reading::Value(zones) = &snapshot.power.zones else {
        panic!("no zones");
    };
    assert_eq!(reason(&zones[0].energy_uj), Some(Reason::NeedsPrivileges));
    let Reading::Value(constraints) = &zones[0].constraints else {
        panic!("no constraints");
    };
    assert_eq!(reason(&constraints[0].limit_uw), now);
}
/// The reason of a reading without a value.
fn reason<T>(reading: &Reading<T>) -> Option<Reason> {
    match reading {
        Reading::Value(_) => None,
        Reading::NoValue(reason) => Some(*reason),
    }
}

/// The value of a reading that must have one.
fn value<T: std::fmt::Debug>(reading: &Reading<T>) -> &T {
    match reading {
        Reading::Value(value) => value,
        Reading::NoValue(reason) => panic!("no value: {reason}"),
    }
}

#[test]
fn the_control_type_of_powercap_is_no_zone() {
    let power = Power::read(&tree("intel-hybrid"));
    let ids: Vec<&str> = value(&power.zones)
        .iter()
        .map(|zone| zone.id.as_str())
        .collect();
    assert_eq!(ids, ["intel-rapl:0"]);
}

#[test]
fn unknown_online_cpus_leave_the_per_cpu_readings_without_a_value() {
    let root = tree("intel-hybrid");
    let unknown = Reading::NoValue(Reason::NoValueNow);
    assert_eq!(
        reason(&Clocks::read(&root, &unknown).cpus),
        Some(Reason::NoValueNow)
    );
    let load = Load::read(&root, &unknown);
    assert_eq!(reason(&load.cpus), Some(Reason::NoValueNow));
    assert!(
        matches!(load.total, Reading::Value(_)),
        "the machine's row does not need them"
    );
    assert_eq!(
        reason(&Counters::read(&root, &unknown).throttle),
        Some(Reason::NoValueNow)
    );
}

#[test]
fn a_momentary_clock_without_a_value_now() {
    let failures = BTreeMap::from([(
        "/sys/devices/system/cpu/cpu1/cpufreq/scaling_cur_freq".to_owned(),
        Failure::NoValueNow,
    )]);
    let snapshot = Snapshot::read(&Root::live_with_failures(base("nas-xeon"), failures));
    assert_eq!(
        reason(&value(&snapshot.clocks.cpus)[1].current),
        Some(Reason::NoValueNow)
    );
    assert!(matches!(
        value(&snapshot.clocks.cpus)[0].current,
        Reading::Value(_)
    ));
}
