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

//! The machine the Test view describes: live, or a machine of the demo mode. One value, an enum
//! rather than a trait, gives the facts read once and the conditions read again while a start is
//! reachable. Every read here may block, so callers run it off the main thread.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use engine::{
    inventory::{CpuMask, Engine, Inventory},
    lock, safety,
};
use machine::{
    Reading, Reason, Root, Snapshot,
    load::CpuTimes,
    memory::MemInfo,
    power::{Power, PowerSupply},
    sampler::{Source, SourceKind},
};

use crate::{
    config,
    demo::{Machine, Switch, Switches},
    paths::Paths,
};

/// The machine the Test view describes.
#[derive(Clone, Debug)]
pub(crate) enum MachineSource {
    /// This machine.
    Live {
        /// Where the machine is read: `/`, or a tree in tests.
        root: Root,
        /// Where the engines are installed.
        libexec: PathBuf,
        /// The runtime directory of the active-run lock.
        runtime: Option<PathBuf>,
    },
    /// A machine of the demo mode: its recording replayed, every engine it could run, all its
    /// CPUs, and the conditions of the review controls.
    Demo {
        /// The recording, replayed.
        root: Root,
        /// Which machine.
        machine: Machine,
        /// The review controls' "Before the Start".
        switches: Arc<Switches>,
    },
}

/// What the Test view reads once: the machine, the engines and the CPUs Cautes may use.
#[derive(Clone, Debug)]
pub(crate) struct Facts {
    /// The hardware.
    pub(crate) snapshot: Snapshot,
    /// The engines installed.
    pub(crate) inventory: Inventory,
    /// The logical CPUs of the process's affinity; `None` when it could not be read.
    pub(crate) mask: Option<CpuMask>,
    /// The machine's app-specific ID ([`MachineSource::machine_id`]), which a retest compares
    /// with a record's; `None` when it could not be read.
    pub(crate) machine: Option<String>,
}

/// What the Test view reads again at every refresh.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Polled {
    /// `/proc/meminfo`; `None` when it could not be read.
    pub(crate) memory: Option<MemInfo>,
    /// Another run holds the active-run lock.
    pub(crate) running: bool,
}

/// What the sampler and the power profile give for this machine; a demo machine has its review
/// controls instead.
#[derive(Clone, Debug, Default)]
pub(crate) struct Sampled {
    /// The power profile is Power Saver.
    pub(crate) power_saver: bool,
    /// The latest power reading.
    pub(crate) power: Option<Power>,
    /// The load at both ends of the last 10 s of samples.
    pub(crate) load: Option<(CpuTimes, CpuTimes)>,
}

impl MachineSource {
    /// The conditions of the warnings, from `polled` and `sampled` on this machine and from the
    /// review controls on a demo machine: the one gatherer of the window and the harness. Whether
    /// the start tests the memory is the start's to say (`start::warnings`).
    pub(crate) fn gather(&self, polled: Polled, sampled: &Sampled) -> safety::Conditions {
        match self {
            Self::Live { .. } => safety::Conditions {
                power_saver: sampled.power_saver,
                power: sampled.power.clone(),
                load: sampled.load,
                memory: polled.memory,
                tests_memory: false,
                running: polled.running,
            },
            Self::Demo {
                machine, switches, ..
            } => demo_conditions(*machine, switches, polled),
        }
    }

    /// The machine's facts without probing the engines: what the Sensors view is drawn on. It
    /// reads the machine, so it runs off the main thread.
    pub(crate) fn snapshot(&self) -> Snapshot {
        match self {
            Self::Live { root, .. } | Self::Demo { root, .. } => Snapshot::read(root),
        }
    }

    /// The machine's app-specific ID, kept in a run's `private.json` for a retest: this machine's
    /// from `/etc/machine-id`, a demo machine's made up. It reads a file, so it runs off the main
    /// thread.
    pub(crate) fn machine_id(&self) -> Option<String> {
        match self {
            Self::Live { .. } => {
                engine::retest::machine_id(std::path::Path::new(engine::retest::MACHINE_ID))
            }
            Self::Demo { machine, .. } => Some(crate::demo::private::machine_id(*machine)),
        }
    }

    /// This machine, with the engines and the lock of `paths`.
    pub(crate) fn live(paths: &Paths) -> Self {
        Self::Live {
            root: Root::live("/"),
            libexec: paths.libexec.clone(),
            runtime: paths.runtime.clone(),
        }
    }

    /// The demo `machine`, replayed from `root`, with the conditions of `switches`.
    pub(crate) const fn demo(root: Root, machine: Machine, switches: Arc<Switches>) -> Self {
        Self::Demo {
            root,
            machine,
            switches,
        }
    }

    /// Where the machine is read.
    pub(crate) fn root(&self) -> &Root {
        match self {
            Self::Live { root, .. } | Self::Demo { root, .. } => root,
        }
    }

    /// The demo machine and its switches; `None` for this machine.
    pub(crate) fn demo_switches(&self) -> Option<(Machine, &Switches)> {
        match self {
            Self::Live { .. } => None,
            Self::Demo {
                machine, switches, ..
            } => Some((*machine, switches)),
        }
    }

    /// Reads the facts. It blocks on file I/O and looks for the engines.
    pub(crate) fn facts(&self) -> Facts {
        self.facts_with(self.snapshot())
    }

    /// The facts of this machine with its `snapshot`, read already: it looks for the engines and
    /// reads the CPU affinity.
    pub(crate) fn facts_with(&self, snapshot: Snapshot) -> Facts {
        match self {
            Self::Live { libexec, .. } => Facts {
                snapshot,
                inventory: Inventory::probe(libexec),
                mask: CpuMask::current()
                    .inspect_err(|error| {
                        tracing::warn!("The CPU affinity could not be read: {error}");
                    })
                    .ok(),
                machine: self.machine_id(),
            },
            Self::Demo { .. } => {
                let mask = CpuMask::new(snapshot.topology.cpus.iter().map(|cpu| cpu.id).collect());
                Facts {
                    snapshot,
                    inventory: Inventory::with(Path::new(config::LIBEXECDIR), Engine::ALL),
                    mask: Some(mask),
                    machine: self.machine_id(),
                }
            }
        }
    }

    /// Reads the free memory and whether another run is active. It blocks on file I/O.
    pub(crate) fn poll(&self) -> Polled {
        let memory = MemInfo::read(self.root()).value().copied();
        match self {
            Self::Live { runtime, .. } => Polled {
                memory,
                running: runtime.as_deref().is_some_and(lock::another_run),
            },
            Self::Demo { switches, .. } => Polled {
                // "Little Free Memory": a tenth of the memory is free.
                memory: memory.map(|info| {
                    if switches.get(Switch::LittleMemory) {
                        MemInfo {
                            available_bytes: Some(info.total_bytes / 10),
                            ..info
                        }
                    } else {
                        info
                    }
                }),
                running: false,
            },
        }
    }

    /// The sources the application's sampler reads: the load and the power supplies for the
    /// warnings, the sensors, clocks and counters for the Sensors view (memory pressure is read
    /// only by a run's own sampler).
    pub(crate) fn sampler_sources(&self) -> Vec<Source> {
        match self {
            Self::Live { root, .. } => Source::of(root)
                .into_iter()
                .filter(|source| {
                    matches!(
                        source.kind(),
                        SourceKind::Load
                            | SourceKind::Power
                            | SourceKind::Sensors
                            | SourceKind::Clocks
                            | SourceKind::Counters
                    )
                })
                .collect(),
            // The review controls set the load and the power of a demo machine.
            Self::Demo { .. } => Vec::new(),
        }
    }
}

/// The conditions of a demo machine: the review controls' switches, and its free memory.
fn demo_conditions(machine: Machine, switches: &Switches, polled: Polled) -> safety::Conditions {
    // "Other Programs Load the Processor": nine tenths of the time busy over the window.
    let busy = |share: u64| CpuTimes {
        user: share,
        idle: 100 - share,
        ..CpuTimes::default()
    };
    let load = Some((
        CpuTimes::default(),
        busy(if switches.get(Switch::Busy) { 90 } else { 2 }),
    ));
    safety::Conditions {
        power_saver: switches.get(Switch::PowerSaver),
        power: demo_power(machine, switches.get(Switch::OnBattery)),
        load,
        memory: polled.memory,
        tests_memory: false,
        running: polled.running,
    }
}

/// The power supplies of a demo machine, on battery or on mains: "On Battery" works on the
/// laptops B and C only (ui.md 849), whose batteries read as ui.md's Processor card says.
pub(crate) fn demo_power(machine: Machine, on_battery: bool) -> Option<Power> {
    let supply =
        |name: &str, kind: &str, online: Option<bool>, status: Option<(&str, u8)>| PowerSupply {
            name: name.to_owned(),
            kind: Reading::Value(kind.to_owned()),
            scope: Reading::NoValue(Reason::NoSuchFile),
            online: online.map_or(Reading::NoValue(Reason::NoSuchFile), Reading::Value),
            status: status.map_or(Reading::NoValue(Reason::NoSuchFile), |(status, _)| {
                Reading::Value(status.to_owned())
            }),
            current_ua: Reading::NoValue(Reason::NoSuchFile),
            voltage_uv: Reading::NoValue(Reason::NoSuchFile),
            power_uw: Reading::NoValue(Reason::NoSuchFile),
            capacity: status.map_or(Reading::NoValue(Reason::NoSuchFile), |(_, capacity)| {
                Reading::Value(capacity)
            }),
            path: Reading::NoValue(Reason::NoSuchFile),
        };
    machine.laptop().then(|| Power {
        supplies: Reading::Value(vec![
            supply("AC", "Mains", Some(!on_battery), None),
            supply(
                "BAT0",
                "Battery",
                None,
                Some(match (on_battery, machine) {
                    (true, Machine::OlderLaptop) => ("Discharging", 78),
                    (true, _) => ("Discharging", 71),
                    (false, Machine::OlderLaptop) => ("Not charging", 80),
                    (false, _) => ("Charging", 84),
                }),
            ),
        ]),
        zones: Reading::NoValue(Reason::NoSuchFile),
    })
}

#[cfg(test)]
mod tests {
    use machine::test_util::Tree;
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn a_tree_gives_its_facts_and_conditions() {
        let tree = Tree::new();
        tree.file(
            "proc/meminfo",
            "MemTotal:       8388608 kB\nMemAvailable:   4194304 kB\n",
        );
        let runtime = TempDir::new().expect("a temporary directory");
        let source = MachineSource::Live {
            root: Root::live(tree.path()),
            libexec: tree.path().join("libexec"),
            runtime: Some(runtime.path().to_path_buf()),
        };
        let polled = source.poll();
        let memory = polled.memory.expect("the memory is read");
        assert_eq!(memory.total_bytes, 8 * 1024 * 1024 * 1024);
        assert_eq!(memory.available_bytes, Some(4 * 1024 * 1024 * 1024));
        assert!(!polled.running);
        let facts = source.facts();
        assert!(
            engine::inventory::Engine::ALL
                .iter()
                .all(|engine| !facts.inventory.has(*engine)),
            "no engine is installed there"
        );
        assert_eq!(
            source.sampler_sources().len(),
            5,
            "load, power, sensors, clocks and counters"
        );
        assert!(
            facts.snapshot.topology.cpus.is_empty(),
            "the tree has no CPU"
        );
        drop(facts.mask);
    }
}
