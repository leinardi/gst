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

//! The logical CPUs, cores, packages and caches, the kinds of cores and the preference ranking.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{
    cpulist::CpuList,
    reading::{Reading, Reason, read_attribute},
    root::{Bound, Root},
};

const CPU_DIR: &str = "/sys/devices/system/cpu";
/// The CPUs of the performance and efficiency PMUs of a hybrid Intel processor.
const HYBRID_PERFORMANCE: &str = "/sys/devices/cpu_core/cpus";
const HYBRID_EFFICIENCY: &str = "/sys/devices/cpu_atom/cpus";
/// The most logical CPUs a list may name before it is implausible: the largest `NR_CPUS` of the
/// kernel's configurations (`MAXSMP` on x86-64 is 8192).
const MAX_CPUS: u64 = 8192;

/// The online CPUs: an empty list is malformed, and one beyond [`MAX_CPUS`] implausible.
pub(crate) fn read_online(root: &Root) -> Reading<CpuList> {
    match read_attribute::<CpuList>(root, &format!("{CPU_DIR}/online")) {
        Reading::Value(list) if list.is_empty() => Reading::NoValue(Reason::Malformed),
        Reading::Value(list) if list.len() > MAX_CPUS => Reading::NoValue(Reason::Implausible),
        reading @ (Reading::Value(_) | Reading::NoValue(_)) => reading,
    }
}

/// The structure of the processor.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Topology {
    /// The logical CPUs online.
    pub online: Reading<CpuList>,
    /// Every online logical CPU, in ascending order.
    pub cpus: Vec<LogicalCpu>,
    /// The caches, each once, by level, type and the CPUs that share it; no value when a cache of
    /// an online CPU could not be read.
    pub caches: Reading<Vec<Cache>>,
    /// The kinds of cores; no value when the CPUs or a highest clock could not be read.
    pub kinds: Reading<CoreKinds>,
    /// The preference ranking of the logical CPUs, CPPC `highest_perf` by CPU, where the system
    /// ranks them: present on every CPU and not all equal.
    pub preference: Option<BTreeMap<u32, u32>>,
}

/// One logical CPU.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogicalCpu {
    /// Its number.
    pub id: u32,
    /// `physical_package_id`.
    pub package: Reading<u32>,
    /// `core_id`, unique within its package.
    pub core: Reading<u32>,
    /// `cluster_id`.
    pub cluster: Reading<u32>,
    /// The logical CPUs of its core, itself included.
    pub thread_siblings: Reading<CpuList>,
    /// CPPC `highest_perf`.
    pub highest_perf: Reading<u32>,
    /// `cpuinfo_max_freq`, in kHz.
    pub max_freq_khz: Reading<u64>,
}

/// A cache and the CPUs that share it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Cache {
    /// 1, 2, 3.
    pub level: u8,
    /// What it holds.
    pub kind: CacheKind,
    /// Its size in bytes, if the kernel gives it.
    pub size_bytes: Option<u64>,
    /// The logical CPUs that share it.
    pub cpus: CpuList,
}

/// What a cache holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheKind {
    /// Data.
    Data,
    /// Instructions.
    Instruction,
    /// Both.
    Unified,
}

/// The kinds of cores of the processor.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoreKinds {
    /// One kind of core.
    Uniform,
    /// A hybrid processor whose kernel names the kinds (`cpu_core` and `cpu_atom`).
    Hybrid {
        /// The logical CPUs of the performance cores.
        performance: CpuList,
        /// The logical CPUs of the efficiency cores.
        efficiency: CpuList,
    },
    /// Kinds told apart by their highest clock, fastest first.
    ByClock {
        /// The groups of logical CPUs of one highest clock.
        groups: Vec<ClockGroup>,
    },
}

impl CoreKinds {
    /// The logical CPUs of the efficiency cores, on a processor with two kinds; else none.
    #[must_use]
    pub fn efficiency_cpus(&self) -> BTreeSet<u32> {
        match self {
            Self::Uniform => BTreeSet::new(),
            Self::Hybrid { efficiency, .. } => efficiency.iter().collect(),
            Self::ByClock { groups } => match groups.as_slice() {
                [_, slow] => slow.cpus.iter().collect(),
                _ => BTreeSet::new(),
            },
        }
    }
}

/// The logical CPUs of one highest clock.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockGroup {
    /// `cpuinfo_max_freq`, in kHz.
    pub max_freq_khz: u64,
    /// The logical CPUs.
    pub cpus: CpuList,
}

/// A core: the logical CPUs of one core of one package.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Core {
    /// The package.
    pub package: u32,
    /// The core number within the package.
    pub id: u32,
    /// Its logical CPUs.
    pub cpus: CpuList,
}

impl Topology {
    /// Reads the topology through `root`.
    #[must_use]
    pub fn read(root: &Root) -> Self {
        let online = read_online(root);
        let ids: Vec<u32> = online
            .value()
            .map(|list| list.iter().collect())
            .unwrap_or_default();
        let cpus: Vec<LogicalCpu> = ids.iter().map(|id| LogicalCpu::read(root, *id)).collect();
        let (caches, kinds) = match &online {
            Reading::Value(_) => (read_caches(root, &ids), core_kinds(root, &cpus)),
            Reading::NoValue(reason) => (Reading::NoValue(*reason), Reading::NoValue(*reason)),
        };
        let preference = preference(&cpus);
        Self {
            online,
            cpus,
            caches,
            kinds,
            preference,
        }
    }

    /// The cores, by package and core number; CPUs without both are left out.
    #[must_use]
    pub fn cores(&self) -> Vec<Core> {
        let mut cores: BTreeMap<(u32, u32), Vec<u32>> = BTreeMap::new();
        for cpu in &self.cpus {
            if let (Some(package), Some(core)) = (cpu.package.value(), cpu.core.value()) {
                cores.entry((*package, *core)).or_default().push(cpu.id);
            }
        }
        cores
            .into_iter()
            .map(|((package, id), cpus)| Core {
                package,
                id,
                cpus: cpus.into_iter().collect(),
            })
            .collect()
    }

    /// The packages.
    #[must_use]
    pub fn packages(&self) -> BTreeSet<u32> {
        self.cpus
            .iter()
            .filter_map(|cpu| cpu.package.value().copied())
            .collect()
    }

    /// The groups of logical CPUs that share a last-level cache: each list of CPUs of the caches of
    /// the highest level. Two on a Ryzen 9 5950X (one per core complex), one on most others.
    #[must_use]
    pub fn cache_groups(&self) -> Vec<CpuList> {
        let Reading::Value(caches) = &self.caches else {
            return Vec::new();
        };
        let Some(level) = caches.iter().map(|cache| cache.level).max() else {
            return Vec::new();
        };
        let groups: BTreeSet<Vec<u32>> = caches
            .iter()
            .filter(|cache| cache.level == level)
            .map(|cache| cache.cpus.iter().collect())
            .collect();
        groups
            .into_iter()
            .map(|cpus| cpus.into_iter().collect())
            .collect()
    }
}

impl LogicalCpu {
    fn read(root: &Root, id: u32) -> Self {
        let dir = format!("{CPU_DIR}/cpu{id}");
        Self {
            id,
            package: read_attribute(root, &format!("{dir}/topology/physical_package_id")),
            core: read_attribute(root, &format!("{dir}/topology/core_id")),
            cluster: read_attribute(root, &format!("{dir}/topology/cluster_id")),
            thread_siblings: read_attribute(root, &format!("{dir}/topology/thread_siblings_list")),
            highest_perf: read_attribute(root, &format!("{dir}/acpi_cppc/highest_perf")),
            max_freq_khz: read_attribute(root, &format!("{dir}/cpufreq/cpuinfo_max_freq")),
        }
    }
}

/// Every cache of the given CPUs, each once; the reason of the first that cannot be read.
fn read_caches(root: &Root, ids: &[u32]) -> Reading<Vec<Cache>> {
    let mut caches = BTreeSet::new();
    for id in ids {
        let dir = format!("{CPU_DIR}/cpu{id}/cache");
        let indexes = match root.read_dir(&dir) {
            Ok(indexes) => indexes,
            Err(failure) => return Reading::NoValue(failure.into()),
        };
        for index in indexes.iter().filter(|name| name.starts_with("index")) {
            match read_cache(root, &format!("{dir}/{index}")) {
                Reading::Value(cache) => {
                    caches.insert(cache);
                }
                Reading::NoValue(reason) => return Reading::NoValue(reason),
            }
        }
    }
    Reading::Value(caches.into_iter().collect())
}

fn read_cache(root: &Root, dir: &str) -> Reading<Cache> {
    let level = match read_attribute::<u8>(root, &format!("{dir}/level")) {
        Reading::Value(level) => level,
        Reading::NoValue(reason) => return Reading::NoValue(reason),
    };
    let kind = match root.read_text(&format!("{dir}/type"), Bound::ATTRIBUTE) {
        Ok(text) => match text.trim() {
            "Data" => CacheKind::Data,
            "Instruction" => CacheKind::Instruction,
            "Unified" => CacheKind::Unified,
            _ => return Reading::NoValue(Reason::Malformed),
        },
        Err(failure) => return Reading::NoValue(failure.into()),
    };
    let cpus = match read_attribute::<CpuList>(root, &format!("{dir}/shared_cpu_list")) {
        Reading::Value(cpus) => cpus,
        Reading::NoValue(reason) => return Reading::NoValue(reason),
    };
    let size_bytes = root
        .read_text(&format!("{dir}/size"), Bound::ATTRIBUTE)
        .ok()
        .and_then(|text| parse_size(text.trim()));
    Reading::Value(Cache {
        level,
        kind,
        size_bytes,
        cpus,
    })
}

/// A cache size as the kernel writes it: `512K`, `32768K`, `1M`.
fn parse_size(text: &str) -> Option<u64> {
    let (digits, unit) = match text.char_indices().find(|(_, char)| !char.is_ascii_digit()) {
        Some((index, _)) => text.split_at(index),
        None => (text, ""),
    };
    let number: u64 = digits.parse().ok()?;
    let factor: u64 = match unit {
        "" => 1,
        "K" => 1 << 10,
        "M" => 1 << 20,
        "G" => 1 << 30,
        _ => return None,
    };
    number.checked_mul(factor)
}

/// The kinds of cores: the hybrid PMUs where the kernel has them, else groups of one highest clock
/// (`cpuinfo_max_freq`), and no value when a CPU has none. Not CPPC `highest_perf`: AMD ranks every
/// core differently with it (236 to 166 on a 5950X), which is a preference, not a kind.
fn core_kinds(root: &Root, cpus: &[LogicalCpu]) -> Reading<CoreKinds> {
    let performance: Reading<CpuList> = read_attribute(root, HYBRID_PERFORMANCE);
    let efficiency: Reading<CpuList> = read_attribute(root, HYBRID_EFFICIENCY);
    if let (Reading::Value(performance), Reading::Value(efficiency)) = (performance, efficiency) {
        return Reading::Value(CoreKinds::Hybrid {
            performance,
            efficiency,
        });
    }
    let mut groups: BTreeMap<u64, Vec<u32>> = BTreeMap::new();
    for cpu in cpus {
        match cpu.max_freq_khz {
            Reading::Value(khz) => groups.entry(khz).or_default().push(cpu.id),
            Reading::NoValue(reason) => return Reading::NoValue(reason),
        }
    }
    if groups.len() < 2 {
        return Reading::Value(CoreKinds::Uniform);
    }
    Reading::Value(CoreKinds::ByClock {
        groups: groups
            .into_iter()
            .rev()
            .map(|(max_freq_khz, cpus)| ClockGroup {
                max_freq_khz,
                cpus: cpus.into_iter().collect(),
            })
            .collect(),
    })
}

/// The ranking where every CPU has a `highest_perf` and they are not all equal.
fn preference(cpus: &[LogicalCpu]) -> Option<BTreeMap<u32, u32>> {
    let ranking: BTreeMap<u32, u32> = cpus
        .iter()
        .map(|cpu| cpu.highest_perf.value().map(|perf| (cpu.id, *perf)))
        .collect::<Option<_>>()?;
    let distinct: BTreeSet<u32> = ranking.values().copied().collect();
    (distinct.len() > 1).then_some(ranking)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cache_sizes() {
        assert_eq!(parse_size("512K"), Some(512 * 1024));
        assert_eq!(parse_size("32768K"), Some(32 * 1024 * 1024));
        assert_eq!(parse_size("1M"), Some(1024 * 1024));
        assert_eq!(parse_size("64"), Some(64));
        assert_eq!(parse_size("1T"), None);
        assert_eq!(parse_size("K"), None);
    }
}
