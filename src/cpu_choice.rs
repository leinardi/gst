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

//! What the dialog for choosing logical CPUs or cores holds, without GTK: the choice of one test's
//! row ("Logical CPUs" or "Cores to Skip", rule 13), what each cell shows, and the limits of a
//! click (ui.md 1350 to 1410).
//!
//! What may be chosen comes from the process's affinity, not from the topology: a logical CPU
//! outside the mask, or a core with none of its CPUs inside it, is shown but cannot be chosen, and
//! the counts, "Select All", "Skip None" and the limit that keeps one CPU or core to test count
//! those that can. So no choice the dialog leaves makes `Plan::new` refuse the test with
//! `NoCpus`.

use std::collections::BTreeSet;

use engine::{
    inventory::CpuMask,
    test::{CoreRef, CpuChoice},
};

use crate::cpu_map::Layout;

#[cfg(test)]
mod tests;

/// The choice the dialog edits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    /// The row "Logical CPUs".
    Cpus(CpuChoice),
    /// The row "Cores to Skip" of Core by Core.
    Skip(BTreeSet<CoreRef>),
}

/// What a cell shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CellState {
    /// "Logical CPUs": the CPU takes part.
    Selected,
    /// "Logical CPUs": it does not.
    NotSelected,
    /// "Cores to Skip": its core is tested.
    Tested,
    /// "Cores to Skip": its core is skipped.
    Skipped,
    /// Outside the process's affinity, or in a core with no CPU inside it: never chosen.
    Unavailable,
}

/// The choice of one row, on one machine and mask.
#[derive(Clone, Debug)]
pub(crate) struct Chooser {
    /// The logical CPUs of each core, in the order of the map.
    cores: Vec<(CoreRef, Vec<u32>)>,
    /// The mask; `None` when it could not be read, and every CPU may be chosen.
    mask: Option<CpuMask>,
    choice: Choice,
    /// Whether [`Chooser::new`] replaced the choice it was given.
    replaced: bool,
}

impl Chooser {
    /// The chooser of `choice` on the machine of `layout`. A choice that leaves nothing to test
    /// here (a list of CPUs all outside the mask, or every core that could be tested skipped)
    /// starts again from all of them.
    #[must_use]
    pub(crate) fn new(layout: &Layout, mask: Option<CpuMask>, choice: Choice) -> Self {
        let cores = layout
            .cores()
            .map(|core| (core.core, core.cells.iter().map(|cell| cell.cpu).collect()))
            .collect();
        let mut chooser = Self {
            cores,
            mask,
            choice,
            replaced: false,
        };
        match &chooser.choice {
            Choice::Cpus(_) if chooser.selected() == 0 => {
                chooser.choice = Choice::Cpus(CpuChoice::All);
                chooser.replaced = true;
            }
            Choice::Skip(_) if chooser.tested() == 0 => {
                chooser.choice = Choice::Skip(BTreeSet::new());
                chooser.replaced = true;
            }
            Choice::Cpus(_) | Choice::Skip(_) => {}
        }
        chooser
    }

    /// The choice as it stands.
    #[must_use]
    pub(crate) const fn choice(&self) -> &Choice {
        &self.choice
    }

    /// Whether the choice given left nothing to test here and was replaced: the row that opened
    /// the dialog stores [`Chooser::choice`] then, so what it holds is what the dialog shows.
    #[must_use]
    pub(crate) const fn replaced(&self) -> bool {
        self.replaced
    }

    /// Whether the process may run on `cpu`.
    fn allowed(&self, cpu: u32) -> bool {
        self.mask.as_ref().is_none_or(|mask| mask.contains(cpu))
    }

    /// The logical CPUs that may be chosen, in the order of the map.
    fn eligible_cpus(&self) -> impl Iterator<Item = u32> + '_ {
        self.cores
            .iter()
            .flat_map(|(_, cpus)| cpus.iter().copied())
            .filter(|cpu| self.allowed(*cpu))
    }

    /// The cores that may be chosen: those with a CPU in the mask.
    fn eligible_cores(&self) -> impl Iterator<Item = CoreRef> + '_ {
        self.cores
            .iter()
            .filter(|(_, cpus)| cpus.iter().any(|cpu| self.allowed(*cpu)))
            .map(|(core, _)| *core)
    }

    /// The core of `cpu`.
    fn core_of(&self, cpu: u32) -> Option<CoreRef> {
        self.cores
            .iter()
            .find(|(_, cpus)| cpus.contains(&cpu))
            .map(|(core, _)| *core)
    }

    /// How many logical CPUs may be chosen: the {N} of "{n} of {N} selected" and of "All {n}".
    #[must_use]
    pub(crate) fn eligible(&self) -> usize {
        self.eligible_cpus().count()
    }

    /// How many of those are selected.
    #[must_use]
    pub(crate) fn selected(&self) -> usize {
        match &self.choice {
            Choice::Cpus(choice) => self
                .eligible_cpus()
                .filter(|cpu| choice.contains(*cpu))
                .count(),
            Choice::Skip(_) => 0,
        }
    }

    /// How many cores that may be chosen are skipped.
    #[must_use]
    pub(crate) fn skipped(&self) -> usize {
        match &self.choice {
            Choice::Skip(skip) => self
                .eligible_cores()
                .filter(|core| skip.contains(core))
                .count(),
            Choice::Cpus(_) => 0,
        }
    }

    /// How many cores that may be chosen are tested.
    fn tested(&self) -> usize {
        match &self.choice {
            Choice::Skip(skip) => self
                .eligible_cores()
                .filter(|core| !skip.contains(core))
                .count(),
            Choice::Cpus(_) => 0,
        }
    }

    /// What the cell of `cpu` shows. In "Cores to Skip" a core is chosen as a whole, so a CPU
    /// outside the mask in a core that may be chosen shows its core's state.
    #[must_use]
    pub(crate) fn state(&self, cpu: u32) -> CellState {
        match &self.choice {
            Choice::Cpus(_) if !self.allowed(cpu) => CellState::Unavailable,
            Choice::Cpus(choice) if choice.contains(cpu) => CellState::Selected,
            Choice::Cpus(_) => CellState::NotSelected,
            Choice::Skip(skip) => match self.core_of(cpu) {
                Some(core) if self.eligible_cores().any(|other| other == core) => {
                    if skip.contains(&core) {
                        CellState::Skipped
                    } else {
                        CellState::Tested
                    }
                }
                Some(_) | None => CellState::Unavailable,
            },
        }
    }

    /// A click on the cell of `cpu`: switches the CPU, or its whole core, unless that would leave
    /// nothing to test. Whether the choice changed.
    pub(crate) fn toggle(&mut self, cpu: u32) -> bool {
        match self.state(cpu) {
            CellState::Unavailable => false,
            CellState::Selected if self.selected() <= 1 => false,
            CellState::Tested if self.tested() <= 1 => false,
            CellState::Selected | CellState::NotSelected => {
                let Choice::Cpus(choice) = &self.choice else {
                    return false;
                };
                let chosen: Vec<u32> = self
                    .eligible_cpus()
                    .filter(|other| (*other == cpu) != choice.contains(*other))
                    .collect();
                self.choice = Choice::Cpus(if chosen.len() == self.eligible() {
                    CpuChoice::All
                } else {
                    CpuChoice::Only(chosen.into_iter().collect())
                });
                true
            }
            CellState::Tested | CellState::Skipped => {
                let core = self.core_of(cpu);
                let (Choice::Skip(skip), Some(core)) = (&mut self.choice, core) else {
                    return false;
                };
                if !skip.remove(&core) {
                    skip.insert(core);
                }
                true
            }
        }
    }

    /// "Select All" or "Skip None". Whether the choice changed.
    pub(crate) fn reset(&mut self) -> bool {
        let reset = match self.choice {
            Choice::Cpus(_) => Choice::Cpus(CpuChoice::All),
            Choice::Skip(_) => Choice::Skip(BTreeSet::new()),
        };
        let changed = reset != self.choice;
        self.choice = reset;
        changed
    }
}
