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
//! The sequence page as plain data (ui.md 1436 to 1520): the steps with their captions, the total
//! line and every edit, on one machine, built and unit-tested without a display. The page lays it
//! out and saves the sequence through the queue after each edit; a built-in sequence is shown and
//! never changed.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use engine::{
    estimate,
    inventory::CpuMask,
    plan::{Plan, Unavailable, Work},
    sequence::{
        MAX_NAME_CHARS, MAX_STEPS, OnFailure, Repeat, Sequence, SequenceError, SequenceEstimate,
    },
    test::{Kind, Test},
};

use crate::{
    machine_source::Facts,
    sequences::{self, Stored},
    setup_model::{Mode, Setup},
    start::{self, SafetySettings, StartInput},
    test_view_model::SequenceId,
    words::{kinds, sequences as words},
};

#[cfg(test)]
mod tests;

/// A step as its row shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Step {
    /// The test.
    pub(crate) kind: Kind,
    /// Its title.
    pub(crate) title: String,
    /// "10 minutes · about 10 min", or "Not available on this machine: skipped".
    pub(crate) caption: String,
    /// Whether it runs on this machine.
    pub(crate) available: bool,
}

/// The sequence of a page, on one machine.
#[derive(Clone, Debug)]
pub(crate) struct Editor {
    /// The user's file; `None` for a built-in sequence.
    file: Option<PathBuf>,
    sequence: Sequence,
    /// The name as the row holds it, which may be empty or taken until the page is left.
    typed: String,
    /// The name when the page was opened.
    opened: String,
    /// The names of the other sequences shown, built-in ones translated.
    others: Vec<String>,
    facts: Arc<Facts>,
    mask: CpuMask,
}

impl Editor {
    /// The page of `sequence`, kept in `file` (`None` for a built-in one), among sequences
    /// named `others`, on the machine of `facts`.
    pub(crate) fn new(
        file: Option<PathBuf>,
        sequence: Sequence,
        others: Vec<String>,
        facts: Arc<Facts>,
    ) -> Self {
        let mask = facts.mask.clone().unwrap_or_else(|| {
            CpuMask::new(
                facts
                    .snapshot
                    .topology
                    .cpus
                    .iter()
                    .map(|cpu| cpu.id)
                    .collect(),
            )
        });
        // A built-in sequence has no file whatever the caller says: it is never written.
        let file = file.filter(|_| sequence.built_in().is_none());
        let typed = words::name(&sequence);
        Self {
            file,
            opened: sequence.name().to_owned(),
            sequence,
            typed,
            others,
            facts,
            mask,
        }
    }

    /// The page of the sequence `id`, among the built-in sequences and the user's `stored`
    /// ones; `None` when it is not among them (its file is gone or does not load).
    pub(crate) fn open(id: &SequenceId, stored: &[Stored], facts: Arc<Facts>) -> Option<Self> {
        let built_ins = sequences::built_ins();
        let (file, sequence) = match id {
            SequenceId::BuiltIn(which) => (
                None,
                built_ins
                    .iter()
                    .find(|sequence| sequence.built_in() == Some(*which))?
                    .clone(),
            ),
            SequenceId::File(path) => {
                let stored = stored.iter().find(|stored| stored.file == *path)?;
                (Some(path.clone()), stored.sequence.clone())
            }
        };
        let others = built_ins
            .iter()
            .filter(|other| other.built_in() != sequence.built_in())
            .map(words::name)
            .chain(
                stored
                    .iter()
                    .filter(|other| Some(&other.file) != file.as_ref())
                    .map(|other| other.sequence.name().to_owned()),
            )
            .collect();
        Some(Self::new(file, sequence, others, facts))
    }

    /// The user's file, where every edit is saved; `None` for a built-in sequence.
    pub(crate) fn file(&self) -> Option<&Path> {
        self.file.as_deref()
    }

    /// The sequence as edited.
    pub(crate) const fn sequence(&self) -> &Sequence {
        &self.sequence
    }

    /// Whether the sequence is the user's own, so the page edits it.
    pub(crate) const fn editable(&self) -> bool {
        self.file.is_some()
    }

    /// The page's title: the name, a built-in one's translated.
    pub(crate) fn title(&self) -> String {
        words::name(&self.sequence)
    }

    /// The name as the row "Name" holds it.
    pub(crate) fn typed_name(&self) -> &str {
        &self.typed
    }

    fn plan(&self, test: &Test) -> Result<Plan, Unavailable> {
        Plan::new(
            test,
            &self.facts.snapshot,
            &self.facts.inventory,
            &self.mask,
        )
    }

    /// The expected time, the unavailable steps left out (rule 18).
    pub(crate) fn estimate(&self) -> SequenceEstimate {
        self.sequence.estimate(|test| self.plan(test))
    }

    /// The caption under the steps.
    pub(crate) fn total(&self) -> String {
        words::total(&self.sequence, &self.estimate())
    }

    /// Whether any step runs on this machine: "Start" is offered only then, as the engine's
    /// `Planned::refused` decides (ui.md 1401 to 1403).
    pub(crate) fn runs_anything(&self) -> bool {
        let input = StartInput::sequence(self.sequence.clone(), SafetySettings::default());
        start::refused(&input, &self.facts).is_none()
    }

    /// The steps, in order.
    pub(crate) fn steps(&self) -> Vec<Step> {
        self.sequence
            .steps()
            .iter()
            .map(|test| {
                let kind = test.kind();
                let (caption, available) = match self.plan(test) {
                    Ok(plan) => {
                        let summary = words::step_summary(test, planned_memory(&plan));
                        (
                            words::step_caption(&summary, estimate::estimate(&plan)),
                            true,
                        )
                    }
                    Err(_) => (words::step_skipped(), false),
                };
                Step {
                    kind,
                    title: kinds::title(kind),
                    caption,
                    available,
                }
            })
            .collect()
    }

    /// Whether a step of `kind` runs here.
    pub(crate) fn available(&self, kind: Kind) -> bool {
        self.plan(&Test::default_for(kind)).is_ok()
    }

    /// Whether "Add Step" offers `kind`: a test that runs here, while the sequence has room.
    pub(crate) fn can_add(&self, kind: Kind) -> bool {
        self.editable() && self.sequence.steps().len() < MAX_STEPS && self.available(kind)
    }

    /// Fails for a built-in sequence, which is never changed.
    const fn check_editable(&self) -> Result<(), EditError> {
        if self.editable() {
            Ok(())
        } else {
            Err(EditError::BuiltIn)
        }
    }

    /// "Add Step": appends `kind` with its default options.
    ///
    /// # Errors
    ///
    /// [`EditError`] for a built-in sequence or one at its most steps.
    pub(crate) fn add(&mut self, kind: Kind) -> Result<(), EditError> {
        self.check_editable()?;
        Ok(self.sequence.push(Test::default_for(kind))?)
    }

    /// "Remove".
    ///
    /// # Errors
    ///
    /// [`EditError`] for a built-in sequence, the only step, or no such step.
    pub(crate) fn remove(&mut self, index: usize) -> Result<(), EditError> {
        self.check_editable()?;
        self.sequence.remove(index)?;
        Ok(())
    }

    /// "Move Up" and "Move Down": moves step `from` to the place `to`.
    ///
    /// # Errors
    ///
    /// [`EditError`] for a built-in sequence or no such step.
    pub(crate) fn move_step(&mut self, from: usize, to: usize) -> Result<(), EditError> {
        self.check_editable()?;
        Ok(self.sequence.move_step(from, to)?)
    }

    /// A drop: step `from` goes in front of the step that is at `before` now, or last for
    /// `before` past the last step. Returns where it ends up.
    ///
    /// # Errors
    ///
    /// [`EditError`] for a built-in sequence or no such step.
    pub(crate) fn drop_step(&mut self, from: usize, before: usize) -> Result<usize, EditError> {
        self.check_editable()?;
        let count = self.sequence.steps().len();
        if before > count {
            return Err(SequenceError::NoSuchStep(before).into());
        }
        let to = if from < before { before - 1 } else { before };
        self.sequence.move_step(from, to)?;
        Ok(to)
    }

    /// Stores the options of step `index` from its page (rule 16).
    ///
    /// # Errors
    ///
    /// [`EditError`] for a built-in sequence or no such step.
    pub(crate) fn replace(&mut self, index: usize, test: Test) -> Result<(), EditError> {
        self.check_editable()?;
        Ok(self.sequence.replace(index, test)?)
    }

    /// The setup page of step `index`, in step mode.
    pub(crate) fn step_setup(&self, index: usize) -> Option<Setup> {
        let steps = self.sequence.steps();
        let test = steps.get(index)?.clone();
        let last = index + 1 == steps.len();
        Some(Setup::new(
            test,
            Mode::Step { last },
            Arc::clone(&self.facts),
        ))
    }

    /// The row "Name" changed to `typed`: the sequence takes it when it is a name, an empty one
    /// waits until the page is left. Returns whether the sequence's name changed.
    pub(crate) fn set_name(&mut self, typed: &str) -> bool {
        if !self.editable() {
            return false;
        }
        self.typed = typed.chars().take(MAX_NAME_CHARS).collect();
        if self.typed.trim().is_empty() || self.typed == self.sequence.name() {
            return false;
        }
        self.sequence.set_name(&self.typed).is_ok()
    }

    /// Rule 19, when the page is left: an empty name goes back to the one the sequence was opened
    /// with, and a name another sequence has gets " (2)", " (3)" and so on until it is unique.
    /// Returns whether the sequence's name changed.
    pub(crate) fn settle_name(&mut self) -> bool {
        if !self.editable() {
            return false;
        }
        let base = if !self.typed.trim().is_empty() {
            self.typed.clone()
        } else if !self.opened.trim().is_empty() {
            self.opened.clone()
        } else {
            words::fallback_name()
        };
        let mut name = base.clone();
        let mut number = 2;
        while self.others.contains(&name) {
            name = words::numbered_name(&base, number);
            number += 1;
        }
        self.typed.clone_from(&name);
        if name == self.sequence.name() {
            return false;
        }
        self.sequence.set_name(&name).is_ok()
    }

    /// "Repeat".
    ///
    /// # Errors
    ///
    /// [`EditError`] for a built-in sequence or a count outside 1 to 50.
    pub(crate) fn set_repeat(&mut self, times: u64) -> Result<(), EditError> {
        self.check_editable()?;
        self.sequence.set_repeat(Repeat::new(times)?);
        Ok(())
    }

    /// "When a Step Fails".
    ///
    /// # Errors
    ///
    /// [`EditError::BuiltIn`] for a built-in sequence.
    pub(crate) fn set_on_failure(&mut self, on_failure: OnFailure) -> Result<(), EditError> {
        self.check_editable()?;
        self.sequence.set_on_failure(on_failure);
        Ok(())
    }
}

/// Why an edit changed nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum EditError {
    /// The sequence is built in.
    BuiltIn,
    /// The sequence refused it.
    Sequence(SequenceError),
}

impl From<SequenceError> for EditError {
    fn from(error: SequenceError) -> Self {
        Self::Sequence(error)
    }
}

impl std::fmt::Display for EditError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BuiltIn => formatter.write_str("a built-in sequence is never changed"),
            Self::Sequence(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for EditError {}

/// The memory a plan gives its worker, which a memory step's summary names.
const fn planned_memory(plan: &Plan) -> Option<u64> {
    match &plan.work {
        Work::Memory(memory) | Work::ProcessorAndMemory { memory, .. } => Some(memory.size_bytes),
        Work::Mlucas { .. } | Work::CoreByCore { .. } | Work::Diagnostic { .. } => None,
    }
}
