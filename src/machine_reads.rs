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

//! The machine's facts, read once a machine and shared by every view: the Test view's facts, and
//! the snapshot the Sensors and Hardware views, Preferences and the Derived Power dialog are drawn
//! on. The reads block, so they run off the main thread; a read under way makes another caller
//! wait for it rather than read the machine a second time (ui.md, "Loading").

use std::sync::{Arc, Mutex, PoisonError, TryLockError};

use machine::Snapshot;

use crate::machine_source::{Facts, MachineSource};

/// A value read from one machine.
type Read<T> = Mutex<Option<(Arc<MachineSource>, Arc<T>)>>;

/// The reads of the machine shown, kept until the machine changes.
#[derive(Debug, Default)]
pub(crate) struct MachineReads {
    snapshot: Read<Snapshot>,
    facts: Read<Facts>,
}

impl MachineReads {
    /// The snapshot of `source`, read the first time it is asked for. It blocks.
    pub(crate) fn snapshot(&self, source: &Arc<MachineSource>) -> Arc<Snapshot> {
        let mut read = self.snapshot.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(snapshot) = of(read.as_ref(), source) {
            return snapshot;
        }
        let snapshot = Arc::new(source.snapshot());
        *read = Some((Arc::clone(source), Arc::clone(&snapshot)));
        snapshot
    }

    /// The facts of `source`: its snapshot, the engines installed and the CPUs Cautes may use, read
    /// the first time they are asked for. It blocks.
    pub(crate) fn facts(&self, source: &Arc<MachineSource>) -> Arc<Facts> {
        let mut read = self.facts.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(facts) = of(read.as_ref(), source) {
            return facts;
        }
        let snapshot = self.snapshot(source);
        let facts = Arc::new(source.facts_with(Snapshot::clone(&snapshot)));
        *read = Some((Arc::clone(source), Arc::clone(&facts)));
        facts
    }

    /// The snapshot of `source` if it is read already; `None` while it is being read. It does not
    /// block.
    pub(crate) fn snapshot_read(&self, source: &Arc<MachineSource>) -> Option<Arc<Snapshot>> {
        match self.snapshot.try_lock() {
            Ok(read) => of(read.as_ref(), source),
            Err(TryLockError::Poisoned(read)) => of(read.into_inner().as_ref(), source),
            Err(TryLockError::WouldBlock) => None,
        }
    }

    /// The facts of `source` if they are read already; `None` while they are being read. It does
    /// not block.
    pub(crate) fn facts_read(&self, source: &Arc<MachineSource>) -> Option<Arc<Facts>> {
        match self.facts.try_lock() {
            Ok(read) => of(read.as_ref(), source),
            Err(TryLockError::Poisoned(read)) => of(read.into_inner().as_ref(), source),
            Err(TryLockError::WouldBlock) => None,
        }
    }

    /// Forgets the engines found, so that the next facts look for them again ("Check Again"); the
    /// snapshot is kept.
    pub(crate) fn forget_engines(&self) {
        *self.facts.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

/// The value read from `source`, if `read` is of it.
fn of<T>(
    read: Option<&(Arc<MachineSource>, Arc<T>)>,
    source: &Arc<MachineSource>,
) -> Option<Arc<T>> {
    read.filter(|(of, _)| Arc::ptr_eq(of, source))
        .map(|(_, value)| Arc::clone(value))
}

#[cfg(test)]
mod tests {
    use machine::{Root, test_util::Tree};

    use super::*;

    fn source(tree: &Tree) -> Arc<MachineSource> {
        Arc::new(MachineSource::Live {
            root: Root::live(tree.path()),
            libexec: tree.path().join("libexec"),
            runtime: None,
        })
    }

    #[test]
    fn a_machine_is_read_once_and_another_afresh() {
        let tree = Tree::new();
        let reads = MachineReads::default();
        let first = source(&tree);
        assert!(reads.snapshot_read(&first).is_none(), "nothing is read yet");
        let facts = reads.facts(&first);
        let snapshot = reads
            .snapshot_read(&first)
            .expect("the facts read the snapshot");
        assert!(Arc::ptr_eq(&reads.snapshot(&first), &snapshot), "read once");
        assert!(Arc::ptr_eq(&reads.facts(&first), &facts), "read once");
        let second = source(&tree);
        assert!(
            reads.snapshot_read(&second).is_none(),
            "another machine is not read yet"
        );
        assert!(!Arc::ptr_eq(&reads.snapshot(&second), &snapshot));
    }

    #[test]
    fn check_again_looks_for_the_engines_and_keeps_the_snapshot() {
        let tree = Tree::new();
        let reads = MachineReads::default();
        let machine = source(&tree);
        let facts = reads.facts(&machine);
        let snapshot = reads.snapshot(&machine);
        reads.forget_engines();
        assert!(reads.facts_read(&machine).is_none());
        assert!(!Arc::ptr_eq(&reads.facts(&machine), &facts));
        assert!(Arc::ptr_eq(&reads.snapshot(&machine), &snapshot));
    }
}
