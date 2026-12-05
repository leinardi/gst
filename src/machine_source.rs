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

//! The machine the Test view describes: live, or (from task 5 of M4a) a demo machine. One value,
//! an enum rather than a trait, gives the facts read once and the conditions read again while a
//! start is reachable. Every read here may block, so callers run it off the main thread.

use std::path::PathBuf;

use engine::{
    inventory::{CpuMask, Inventory},
    lock,
};
use machine::{
    Root, Snapshot,
    memory::MemInfo,
    sampler::{Source, SourceKind},
};

use crate::paths::Paths;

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
}

/// What the Test view reads once: the machine, the engines and the CPUs GST may use.
#[derive(Clone, Debug)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the Test view reads the facts from M4a's task 7 on"
    )
)]
pub(crate) struct Facts {
    /// The hardware.
    pub(crate) snapshot: Snapshot,
    /// The engines installed.
    pub(crate) inventory: Inventory,
    /// The logical CPUs of the process's affinity; `None` when it could not be read.
    pub(crate) mask: Option<CpuMask>,
}

/// What the Test view reads again at every refresh.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Polled {
    /// `/proc/meminfo`; `None` when it could not be read.
    pub(crate) memory: Option<MemInfo>,
    /// Another run holds the active-run lock.
    pub(crate) running: bool,
}

impl MachineSource {
    /// This machine, with the engines and the lock of `paths`.
    pub(crate) fn live(paths: &Paths) -> Self {
        Self::Live {
            root: Root::live("/"),
            libexec: paths.libexec.clone(),
            runtime: paths.runtime.clone(),
        }
    }

    /// Where the machine is read.
    fn root(&self) -> &Root {
        match self {
            Self::Live { root, .. } => root,
        }
    }

    /// Reads the facts. It blocks on file I/O and runs the engines' probes.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the Test view reads the facts from M4a's task 7 on"
        )
    )]
    pub(crate) fn facts(&self) -> Facts {
        match self {
            Self::Live { root, libexec, .. } => Facts {
                snapshot: Snapshot::read(root),
                inventory: Inventory::probe(libexec),
                mask: CpuMask::current()
                    .inspect_err(|error| {
                        tracing::warn!("The CPU affinity could not be read: {error}");
                    })
                    .ok(),
            },
        }
    }

    /// Reads the free memory and whether another run is active. It blocks on file I/O.
    pub(crate) fn poll(&self) -> Polled {
        let runtime = match self {
            Self::Live { runtime, .. } => runtime.as_deref(),
        };
        Polled {
            memory: MemInfo::read(self.root()).value().copied(),
            running: runtime.is_some_and(lock::another_run),
        }
    }

    /// The sources the sampler reads for the warnings: the load and the power supplies.
    pub(crate) fn sampler_sources(&self) -> Vec<Source> {
        Source::of(self.root())
            .into_iter()
            .filter(|source| matches!(source.kind(), SourceKind::Load | SourceKind::Power))
            .collect()
    }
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
        assert_eq!(source.sampler_sources().len(), 2);
        assert!(
            facts.snapshot.topology.cpus.is_empty(),
            "the tree has no CPU"
        );
        drop(facts.mask);
    }
}
