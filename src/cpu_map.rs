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

//! The structure of the CPU map, without GTK: packages, inside them the groups of cores that share
//! a cache, inside them a box per core and in it a cell per logical CPU (ui.md, "Dialog for
//! choosing logical CPUs or cores" and the Run view's "Structure"). The dialog for choosing logical
//! CPUs or cores draws it now; M4b's live map draws the same structure with its own cells.

use std::collections::BTreeMap;

use engine::{plan::cores_in_sequence, test::CoreRef};
use machine::{
    Snapshot,
    cpulist::CpuList,
    features::CpuInfo,
    topology::{Cache, CacheKind, CoreKinds, Topology},
};

#[cfg(test)]
mod tests;

/// From this many cores the map takes its small form: the cells show their shape alone, and the
/// core boxes have no heading (ui.md, Main 1261-1264).
pub(crate) const SMALL_FROM_CORES: usize = 24;

/// The map of a machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    /// The packages, by number.
    pub(crate) packages: Vec<Package>,
    /// Whether the map takes its small form.
    pub(crate) small: bool,
}

/// A package and its groups of cores.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Package {
    /// `physical_package_id`.
    pub(crate) id: u32,
    /// Its groups, in the order of the processor's structure.
    pub(crate) groups: Vec<Group>,
}

/// A group of cores that share a cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Group {
    /// What the group is, for its title.
    pub(crate) name: GroupName,
    /// The caches of level 2 and above its caption names, highest level first; `None` when the
    /// machine does not expose its caches.
    pub(crate) caches: Option<Vec<CacheNote>>,
    /// Its cores.
    pub(crate) cores: Vec<CoreBox>,
}

/// What a group of cores is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GroupName {
    /// One of several groups of a package that share a last-level cache, numbered from 1 across
    /// the machine: "Core complex 1".
    CoreComplex(u32),
    /// The one group of a package: "All cores".
    AllCores,
    /// The one group of a virtual machine that exposes no caches: "Virtual processors".
    VirtualProcessors,
    /// The performance cores of a processor with two kinds of cores.
    PerformanceCores,
    /// The efficiency cores that share a cache, numbered from 1 across the machine.
    EfficiencyCluster(u32),
    /// The efficiency cores, when they share no cache below the last level.
    EfficiencyCores,
}

/// A cache a group's caption names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CacheNote {
    /// 2, 3.
    pub(crate) level: u8,
    /// Its size in bytes.
    pub(crate) size_bytes: u64,
    /// Whether the group's cores share it or each has its own.
    pub(crate) sharing: Sharing,
}

/// How the cores of a group hold a cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sharing {
    /// One cache for all the group's cores: "L3 32 MiB shared".
    Shared,
    /// One for each core: "L2 512 KiB per core".
    PerCore,
}

/// A core and its logical CPUs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CoreBox {
    /// The core, by package and `core_id`.
    pub(crate) core: CoreRef,
    /// Its kind, on a processor with two kinds of cores.
    pub(crate) kind: Option<CoreKind>,
    /// A cell per logical CPU, in ascending order.
    pub(crate) cells: Vec<Cell>,
}

/// The kind of a core on a processor with two kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CoreKind {
    /// A performance core, "P".
    Performance,
    /// An efficiency core, "E".
    Efficiency,
}

/// A core's mark among the cores of its group, by the system's preference rank: the best and the
/// second best of a group that shares a cache (ui.md, "Preference rank").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RankMark {
    /// The highest rank of its group, "★".
    Best,
    /// The second highest, "●".
    Second,
}

/// A logical CPU in its core's box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Cell {
    /// The logical CPU's number.
    pub(crate) cpu: u32,
    /// Which thread of its core it is, when the core has two.
    pub(crate) thread: Option<Thread>,
}

/// A thread of a core with two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Thread {
    /// The lower-numbered logical CPU.
    First,
    /// The other.
    Second,
}

/// The cores of a group, under the key that put them there.
type KeyedGroup = (GroupKey, Vec<CoreBox>);

/// The key that puts cores in one group.
#[derive(Clone, Debug, PartialEq, Eq)]
enum GroupKey {
    /// The cores that share this last-level cache, or the package's cores without caches.
    Uniform(Option<CpuList>),
    /// The performance cores.
    Performance,
    /// The efficiency cores that share this cache below the last level.
    Efficiency(Option<CpuList>),
}

impl Layout {
    /// The map of the machine `snapshot` describes.
    #[must_use]
    pub(crate) fn new(snapshot: &Snapshot) -> Self {
        let topology = &snapshot.topology;
        let virtual_machine = is_virtual(snapshot);
        let cores = cores_in_sequence(topology);
        let caches: Option<Vec<Cache>> = topology.caches.value().map(|caches| {
            caches
                .iter()
                .filter(|cache| cache.level >= 2 && cache.kind != CacheKind::Instruction)
                .cloned()
                .collect()
        });
        let caches = caches.as_deref();
        let top_level = caches.and_then(|caches| caches.iter().map(|cache| cache.level).max());
        let mut packages: Vec<(u32, Vec<KeyedGroup>)> = Vec::new();
        for core in &cores {
            let first = core.cpus.iter().next();
            let kind = first.and_then(|cpu| kind_of(topology, cpu));
            let cache_of = |level: Option<u8>| {
                let (cpu, level, caches) = (first?, level?, caches?);
                caches
                    .iter()
                    .find(|cache| cache.level == level && cache.cpus.contains(cpu))
                    .map(|cache| cache.cpus.clone())
            };
            let key = match kind {
                None => GroupKey::Uniform(cache_of(top_level)),
                Some(CoreKind::Performance) => GroupKey::Performance,
                Some(CoreKind::Efficiency) => {
                    let below = top_level.and_then(|level| level.checked_sub(1));
                    GroupKey::Efficiency(
                        cache_of(below)
                            .filter(|cpus| cpus.iter().any(|cpu| !core.cpus.contains(cpu))),
                    )
                }
            };
            let cells = cells(&core.cpus);
            let core_box = CoreBox {
                core: CoreRef {
                    package: core.package,
                    core: core.id,
                },
                kind,
                cells,
            };
            if packages.last().is_none_or(|(id, _)| *id != core.package) {
                packages.push((core.package, Vec::new()));
            }
            let Some((_, groups)) = packages.last_mut() else {
                continue;
            };
            match groups.iter_mut().find(|(other, _)| *other == key) {
                Some((_, members)) => members.push(core_box),
                None => groups.push((key, vec![core_box])),
            }
        }
        let complexes = packages.iter().any(|(_, groups)| {
            groups
                .iter()
                .filter(|(key, _)| matches!(key, GroupKey::Uniform(_)))
                .count()
                > 1
        });
        let mut complex = 0;
        let mut cluster = 0;
        let packages = packages
            .into_iter()
            .map(|(id, groups)| Package {
                id,
                groups: groups
                    .into_iter()
                    .map(|(key, cores)| {
                        let name = match &key {
                            GroupKey::Uniform(_) if complexes => {
                                complex += 1;
                                GroupName::CoreComplex(complex)
                            }
                            GroupKey::Uniform(_) if caches.is_none() && virtual_machine => {
                                GroupName::VirtualProcessors
                            }
                            GroupKey::Uniform(_) => GroupName::AllCores,
                            GroupKey::Performance => GroupName::PerformanceCores,
                            GroupKey::Efficiency(Some(_)) => {
                                cluster += 1;
                                GroupName::EfficiencyCluster(cluster)
                            }
                            GroupKey::Efficiency(None) => GroupName::EfficiencyCores,
                        };
                        Group {
                            name,
                            caches: caches.map(|caches| notes(caches, &cores)),
                            cores,
                        }
                    })
                    .collect(),
            })
            .collect();
        Self {
            packages,
            small: cores.len() >= SMALL_FROM_CORES,
        }
    }

    /// The core boxes, in the order of the map.
    pub(crate) fn cores(&self) -> impl Iterator<Item = &CoreBox> {
        self.packages
            .iter()
            .flat_map(|package| &package.groups)
            .flat_map(|group| &group.cores)
    }

    /// The mark of each core of `ranks` that has the best or the second best rank of its group.
    /// Cores of equal rank share a mark; a group with fewer than two different ranks has none.
    pub(crate) fn rank_marks(&self, ranks: &BTreeMap<CoreRef, u32>) -> BTreeMap<CoreRef, RankMark> {
        let mut marks = BTreeMap::new();
        for group in self.packages.iter().flat_map(|package| &package.groups) {
            let mut distinct: Vec<u32> = group
                .cores
                .iter()
                .filter_map(|core| ranks.get(&core.core).copied())
                .collect();
            distinct.sort_unstable_by_key(|rank| std::cmp::Reverse(*rank));
            distinct.dedup();
            let [best, second, ..] = distinct[..] else {
                continue;
            };
            for core in &group.cores {
                let mark = match ranks.get(&core.core) {
                    Some(&rank) if rank == best => RankMark::Best,
                    Some(&rank) if rank == second => RankMark::Second,
                    _ => continue,
                };
                marks.insert(core.core, mark);
            }
        }
        marks
    }

    /// The cells, in the order of the map.
    pub(crate) fn cells(&self) -> impl Iterator<Item = (&CoreBox, &Cell)> {
        self.cores()
            .flat_map(|core| core.cells.iter().map(move |cell| (core, cell)))
    }

    /// The box of the core that holds `cpu`.
    #[must_use]
    #[cfg(test)]
    pub(crate) fn core_of(&self, cpu: u32) -> Option<&CoreBox> {
        self.cores()
            .find(|core| core.cells.iter().any(|cell| cell.cpu == cpu))
    }
}

/// Whether the machine is a virtual one: its processor has the flag `hypervisor`.
fn is_virtual(snapshot: &Snapshot) -> bool {
    matches!(
        snapshot.features.cpu.value(),
        Some(CpuInfo::X86_64(cpu)) if cpu.flags.contains("hypervisor")
    )
}

/// The kind of the core of `cpu`, on a processor with two kinds of cores: the kernel's own
/// names, or two highest clocks, the faster for performance.
fn kind_of(topology: &Topology, cpu: u32) -> Option<CoreKind> {
    match topology.kinds.value()? {
        CoreKinds::Uniform => None,
        CoreKinds::Hybrid {
            performance,
            efficiency,
        } => {
            if performance.contains(cpu) {
                Some(CoreKind::Performance)
            } else if efficiency.contains(cpu) {
                Some(CoreKind::Efficiency)
            } else {
                None
            }
        }
        CoreKinds::ByClock { groups } => match groups.as_slice() {
            [fast, _] if fast.cpus.contains(cpu) => Some(CoreKind::Performance),
            [_, slow] if slow.cpus.contains(cpu) => Some(CoreKind::Efficiency),
            _ => None,
        },
    }
}

/// A cell per logical CPU of a core, with its thread when the core has two.
fn cells(cpus: &CpuList) -> Vec<Cell> {
    let ids: Vec<u32> = cpus.iter().collect();
    let two = ids.len() == 2;
    ids.iter()
        .enumerate()
        .map(|(index, cpu)| Cell {
            cpu: *cpu,
            thread: two.then_some(if index == 0 {
                Thread::First
            } else {
                Thread::Second
            }),
        })
        .collect()
}

/// The caches a group's caption names, highest level first: per level, one cache the group's cores
/// share and no other core does, or one cache of each core alone. A cache that reaches beyond the
/// group (the last-level cache of a hybrid processor) belongs to no group's caption.
fn notes(caches: &[Cache], cores: &[CoreBox]) -> Vec<CacheNote> {
    let group: Vec<u32> = cores
        .iter()
        .flat_map(|core| core.cells.iter().map(|cell| cell.cpu))
        .collect();
    let mut levels: Vec<u8> = caches.iter().map(|cache| cache.level).collect();
    levels.sort_unstable();
    levels.reverse();
    levels.dedup();
    levels
        .into_iter()
        .filter_map(|level| {
            let reached: Vec<&Cache> = caches
                .iter()
                .filter(|cache| {
                    cache.level == level && group.iter().any(|cpu| cache.cpus.contains(*cpu))
                })
                .collect();
            let within = |cache: &Cache| cache.cpus.iter().all(|cpu| group.contains(&cpu));
            let size = reached.first()?.size_bytes?;
            match reached.as_slice() {
                [one] if within(one) && cores.len() > 1 => Some(CacheNote {
                    level,
                    size_bytes: size,
                    sharing: Sharing::Shared,
                }),
                _ if reached.len() == cores.len()
                    && cores.iter().all(|core| {
                        reached.iter().any(|cache| {
                            cache
                                .cpus
                                .iter()
                                .all(|cpu| core.cells.iter().any(|cell| cell.cpu == cpu))
                        })
                    }) =>
                {
                    Some(CacheNote {
                        level,
                        size_bytes: size,
                        sharing: Sharing::PerCore,
                    })
                }
                _ => None,
            }
        })
        .collect()
}
