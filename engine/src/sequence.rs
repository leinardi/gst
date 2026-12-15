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

//! Sequences: tests that run one after another, with a repeat count and what to do when a step
//! fails (ui.md, "Sequence page", rules 10, 16 to 18).

pub mod file;

use std::{fmt, time::Duration};

use crate::{
    estimate,
    plan::{Plan, Unavailable},
    test::{CoreByCoreOptions, Kind, Length, LoadPattern, Minutes, Options, Rounds, Test},
};

/// The most steps a sequence may have: far beyond what a person builds by hand, and a bound on what
/// a file can ask for.
pub const MAX_STEPS: usize = 100;

/// The longest name, in characters.
pub const MAX_NAME_CHARS: usize = 200;

/// What is wrong with a sequence.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SequenceError {
    /// No step.
    #[error("a sequence has at least one step")]
    NoSteps,
    /// More than [`MAX_STEPS`].
    #[error("a sequence has at most {MAX_STEPS} steps, not {0}")]
    TooManySteps(usize),
    /// An empty or blank name (rule 19).
    #[error("the name is empty")]
    EmptyName,
    /// A name longer than [`MAX_NAME_CHARS`].
    #[error("the name is longer than {MAX_NAME_CHARS} characters")]
    LongName,
    /// "Repeat" outside 1 to 50.
    #[error("the repeat count must be 1 to 50, not {0}")]
    Repeat(u64),
    /// A step that runs until stopped but is not the last (rule 17).
    #[error("only the last step can run until stopped, not step {0}")]
    UntilStoppedNotLast(usize),
    /// A step index beyond the steps.
    #[error("there is no step {0}")]
    NoSuchStep(usize),
}

/// "Repeat": times through the whole sequence, 1 to 50.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Repeat(u8);

impl Repeat {
    /// Once.
    pub const ONCE: Self = Self(1);
    /// The most times through.
    pub const MAX: Self = Self(50);

    /// # Errors
    ///
    /// [`SequenceError::Repeat`] outside 1 to 50.
    pub fn new(times: u64) -> Result<Self, SequenceError> {
        match u8::try_from(times) {
            Ok(times) if (Self::ONCE.0..=Self::MAX.0).contains(&times) => Ok(Self(times)),
            Ok(_) | Err(_) => Err(SequenceError::Repeat(times)),
        }
    }

    /// The count.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }
}

/// "When a Step Fails".
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum OnFailure {
    /// "Go on to the next step".
    #[default]
    GoOn,
    /// "Stop the sequence": the failing step runs to its end, then the sequence ends as failed.
    Stop,
}

/// The built-in sequences (rule 10).
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum BuiltIn {
    /// "Quick Check".
    QuickCheck,
    /// "Overnight".
    Overnight,
    /// "Undervolt Check".
    UndervoltCheck,
}

impl BuiltIn {
    /// Every built-in sequence, in the order of the Test view.
    pub const ALL: [Self; 3] = [Self::QuickCheck, Self::Overnight, Self::UndervoltCheck];

    /// Its sequence.
    #[must_use]
    pub fn sequence(self) -> Sequence {
        match self {
            Self::QuickCheck => Sequence::quick_check(),
            Self::Overnight => Sequence::overnight(),
            Self::UndervoltCheck => Sequence::undervolt_check(),
        }
    }
}

/// A sequence: a name, its steps, a repeat count and what to do when a step fails.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sequence {
    name: String,
    built_in: Option<BuiltIn>,
    steps: Vec<Test>,
    repeat: Repeat,
    on_failure: OnFailure,
}

/// The expected time of a sequence on this machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SequenceEstimate {
    /// The time of every repetition of the available steps; `None` when the last step runs until
    /// stopped.
    pub total: Option<Duration>,
    /// The steps of the list that are unavailable here and are skipped, counted once.
    pub skipped: usize,
}

impl Sequence {
    /// A sequence of the user's own.
    ///
    /// # Errors
    ///
    /// [`SequenceError`] for a blank or long name, no steps or too many, or a step that runs until
    /// stopped before the last.
    pub fn new(
        name: &str,
        steps: Vec<Test>,
        repeat: Repeat,
        on_failure: OnFailure,
    ) -> Result<Self, SequenceError> {
        check_name(name)?;
        check_steps(&steps)?;
        Ok(Self {
            name: name.to_owned(),
            built_in: None,
            steps,
            repeat,
            on_failure,
        })
    }

    /// "Quick Check": All Cores for 10 minutes, then Memory for 1 round.
    #[must_use]
    pub fn quick_check() -> Self {
        Self {
            name: "Quick Check".to_owned(),
            built_in: Some(BuiltIn::QuickCheck),
            steps: vec![
                with_length(Kind::AllCores, Length::Minutes(Minutes::TEN)),
                with_length(Kind::Memory, Length::Rounds(Rounds::ONE)),
            ],
            repeat: Repeat::ONCE,
            on_failure: OnFailure::GoOn,
        }
    }

    /// "Overnight": All Cores for 1 hour; Core by Core for 2 rounds, 3 minutes on each core;
    /// Memory for 4 rounds; Processor and Memory for 1 hour.
    #[must_use]
    pub fn overnight() -> Self {
        Self {
            name: "Overnight".to_owned(),
            built_in: Some(BuiltIn::Overnight),
            steps: vec![
                with_length(Kind::AllCores, Length::Minutes(Minutes::HOUR)),
                with_length(Kind::CoreByCore, Length::Rounds(Rounds::TWO)),
                with_length(Kind::Memory, Length::Rounds(Rounds::FOUR)),
                with_length(Kind::ProcessorAndMemory, Length::Minutes(Minutes::HOUR)),
            ],
            repeat: Repeat::ONCE,
            on_failure: OnFailure::GoOn,
        }
    }

    /// "Undervolt Check": Core by Core for 1 round, 3 minutes on each core, one thread per core,
    /// under the load pattern "Load and Idle"; All Cores for 1 hour; Processor and Memory for 1
    /// hour. The transitions of the pattern and the long loads after it are where an undervolt
    /// that passes a steady load can still fail.
    #[must_use]
    pub fn undervolt_check() -> Self {
        let core_by_core = Test::default_for(Kind::CoreByCore);
        let core_by_core = match core_by_core.options() {
            Options::CoreByCore {
                size,
                instruction_set,
                cores,
            } => core_by_core
                .with_options(Options::CoreByCore {
                    size: *size,
                    instruction_set: *instruction_set,
                    cores: CoreByCoreOptions {
                        load: LoadPattern::LoadAndIdle,
                        ..cores.clone()
                    },
                })
                .unwrap_or_else(|_| core_by_core.clone()),
            Options::AllCores(_)
            | Options::ProcessorDiagnostic { .. }
            | Options::Memory(_)
            | Options::Cooling { .. }
            | Options::ProcessorAndMemory { .. } => core_by_core.clone(),
        };
        Self {
            name: "Undervolt Check".to_owned(),
            built_in: Some(BuiltIn::UndervoltCheck),
            steps: vec![
                core_by_core,
                with_length(Kind::AllCores, Length::Minutes(Minutes::HOUR)),
                with_length(Kind::ProcessorAndMemory, Length::Minutes(Minutes::HOUR)),
            ],
            repeat: Repeat::ONCE,
            on_failure: OnFailure::GoOn,
        }
    }

    /// The name; a built-in sequence's is its English name, which the interface translates.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Which built-in sequence this is; `None` for the user's own.
    #[must_use]
    pub const fn built_in(&self) -> Option<BuiltIn> {
        self.built_in
    }

    /// The steps, once.
    #[must_use]
    pub fn steps(&self) -> &[Test] {
        &self.steps
    }

    /// "Repeat".
    #[must_use]
    pub const fn repeat(&self) -> Repeat {
        self.repeat
    }

    /// "When a Step Fails".
    #[must_use]
    pub const fn on_failure(&self) -> OnFailure {
        self.on_failure
    }

    /// The steps as a run goes through them: the list, as often as "Repeat" says.
    pub fn runs(&self) -> impl Iterator<Item = &Test> {
        (0..self.repeat.0).flat_map(|_| self.steps.iter())
    }

    /// A copy of the user's own under `name`, as "Duplicate" makes.
    ///
    /// # Errors
    ///
    /// As [`Sequence::new`] for the name.
    pub fn duplicate(&self, name: &str) -> Result<Self, SequenceError> {
        Self::new(name, self.steps.clone(), self.repeat, self.on_failure)
    }

    /// Renames the sequence.
    ///
    /// # Errors
    ///
    /// As [`Sequence::new`] for the name.
    pub fn set_name(&mut self, name: &str) -> Result<(), SequenceError> {
        check_name(name)?;
        name.clone_into(&mut self.name);
        Ok(())
    }

    /// Sets "Repeat".
    pub const fn set_repeat(&mut self, repeat: Repeat) {
        self.repeat = repeat;
    }

    /// Sets "When a Step Fails".
    pub const fn set_on_failure(&mut self, on_failure: OnFailure) {
        self.on_failure = on_failure;
    }

    /// Appends `test` as the last step; the step before it no longer runs until stopped.
    ///
    /// # Errors
    ///
    /// [`SequenceError::TooManySteps`] beyond [`MAX_STEPS`].
    pub fn push(&mut self, test: Test) -> Result<(), SequenceError> {
        if self.steps.len() >= MAX_STEPS {
            return Err(SequenceError::TooManySteps(self.steps.len() + 1));
        }
        self.steps.push(test);
        self.settle_lengths();
        Ok(())
    }

    /// Replaces step `index` (from 0). A step that runs until stopped anywhere but last is
    /// converted as rule 17 says.
    ///
    /// # Errors
    ///
    /// [`SequenceError::NoSuchStep`].
    pub fn replace(&mut self, index: usize, test: Test) -> Result<(), SequenceError> {
        let step = self
            .steps
            .get_mut(index)
            .ok_or(SequenceError::NoSuchStep(index))?;
        *step = test;
        self.settle_lengths();
        Ok(())
    }

    /// Removes step `index`.
    ///
    /// # Errors
    ///
    /// [`SequenceError::NoSuchStep`], or [`SequenceError::NoSteps`] for the only step.
    pub fn remove(&mut self, index: usize) -> Result<Test, SequenceError> {
        if index >= self.steps.len() {
            return Err(SequenceError::NoSuchStep(index));
        }
        if self.steps.len() == 1 {
            return Err(SequenceError::NoSteps);
        }
        Ok(self.steps.remove(index))
    }

    /// Moves step `from` to the place `to`, as dragging or "Move Up" and "Move Down" do.
    ///
    /// # Errors
    ///
    /// [`SequenceError::NoSuchStep`] for either index.
    pub fn move_step(&mut self, from: usize, to: usize) -> Result<(), SequenceError> {
        let count = self.steps.len();
        for index in [from, to] {
            if index >= count {
                return Err(SequenceError::NoSuchStep(index));
            }
        }
        let step = self.steps.remove(from);
        self.steps.insert(to, step);
        self.settle_lengths();
        Ok(())
    }

    /// Rule 17's conversion: a step that runs until stopped anywhere but last gets an end, as
    /// [`Test::with_an_end`] says.
    fn settle_lengths(&mut self) {
        let last = self.steps.len().saturating_sub(1);
        for step in self.steps.iter_mut().take(last) {
            if step.runs_until_stopped() {
                *step = step.with_an_end();
            }
        }
    }

    /// The expected time on this machine, with `plan` planning each step: unavailable steps are
    /// skipped and left out (rule 18).
    #[must_use]
    pub fn estimate(&self, plan: impl Fn(&Test) -> Result<Plan, Unavailable>) -> SequenceEstimate {
        let plans: Vec<Option<Plan>> = self.steps.iter().map(|test| plan(test).ok()).collect();
        let skipped = plans.iter().filter(|plan| plan.is_none()).count();
        let until_stopped = self.steps.last().is_some_and(Test::runs_until_stopped)
            && plans.last().is_some_and(Option::is_some);
        let total = (!until_stopped).then(|| {
            let once: Duration = plans.iter().flatten().filter_map(estimate::estimate).sum();
            once * u32::from(self.repeat.0)
        });
        SequenceEstimate { total, skipped }
    }
}

impl fmt::Display for BuiltIn {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::QuickCheck => "Quick Check",
            Self::Overnight => "Overnight",
            Self::UndervoltCheck => "Undervolt Check",
        })
    }
}

/// A step's test with its default options and this length.
fn with_length(kind: Kind, length: Length) -> Test {
    Test::default_for(kind)
        .with_length(length)
        .unwrap_or_else(|_| Test::default_for(kind))
}

fn check_name(name: &str) -> Result<(), SequenceError> {
    if name.trim().is_empty() {
        return Err(SequenceError::EmptyName);
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(SequenceError::LongName);
    }
    Ok(())
}

fn check_steps(steps: &[Test]) -> Result<(), SequenceError> {
    if steps.is_empty() {
        return Err(SequenceError::NoSteps);
    }
    if steps.len() > MAX_STEPS {
        return Err(SequenceError::TooManySteps(steps.len()));
    }
    let last = steps.len() - 1;
    if let Some(index) = steps.iter().take(last).position(Test::runs_until_stopped) {
        return Err(SequenceError::UntilStoppedNotLast(index + 1));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn until_stopped(kind: Kind) -> Test {
        Test::default_for(kind)
            .with_length(Length::UntilStopped)
            .expect("every kind can run until stopped")
    }

    #[test]
    fn until_stopped_only_last() {
        let steps = vec![
            until_stopped(Kind::AllCores),
            Test::default_for(Kind::Memory),
        ];
        assert_eq!(
            Sequence::new("Mine", steps, Repeat::ONCE, OnFailure::GoOn),
            Err(SequenceError::UntilStoppedNotLast(1))
        );
        let steps = vec![
            Test::default_for(Kind::Memory),
            until_stopped(Kind::AllCores),
        ];
        assert!(Sequence::new("Mine", steps, Repeat::ONCE, OnFailure::GoOn).is_ok());
    }

    #[test]
    fn a_converted_step_keeps_its_rounds() {
        let eight = Length::Rounds(Rounds::new(8).expect("in range"));
        let memory = Test::default_for(Kind::Memory)
            .with_length(eight)
            .and_then(|test| test.with_length(Length::UntilStopped))
            .expect("valid lengths");
        let mut sequence =
            Sequence::new("Mine", vec![memory], Repeat::ONCE, OnFailure::GoOn).expect("valid");
        sequence
            .push(Test::default_for(Kind::AllCores))
            .expect("room for a step");
        assert_eq!(sequence.steps()[0].length(), eight);
    }

    #[test]
    fn edits_convert_a_step_that_is_no_longer_last() {
        let mut sequence = Sequence::new(
            "Mine",
            vec![until_stopped(Kind::CoreByCore)],
            Repeat::ONCE,
            OnFailure::Stop,
        )
        .expect("one step");
        sequence
            .push(until_stopped(Kind::AllCores))
            .expect("room for a step");
        assert_eq!(sequence.steps()[0].length(), Length::Rounds(Rounds::ONE));
        sequence
            .push(until_stopped(Kind::Memory))
            .expect("room for a step");
        assert_eq!(sequence.steps()[1].length(), Length::Minutes(Minutes::HOUR));
        sequence.move_step(2, 0).expect("both steps exist");
        assert_eq!(sequence.steps()[0].length(), Length::Rounds(Rounds::FOUR));
        assert_eq!(sequence.remove(5), Err(SequenceError::NoSuchStep(5)));
    }

    #[test]
    fn names_and_counts_are_checked() {
        let steps = || vec![Test::default_for(Kind::Memory)];
        assert_eq!(
            Sequence::new("  ", steps(), Repeat::ONCE, OnFailure::GoOn),
            Err(SequenceError::EmptyName)
        );
        assert_eq!(
            Sequence::new("Mine", vec![], Repeat::ONCE, OnFailure::GoOn),
            Err(SequenceError::NoSteps)
        );
        assert_eq!(Repeat::new(0), Err(SequenceError::Repeat(0)));
        assert_eq!(Repeat::new(51), Err(SequenceError::Repeat(51)));
        let mut sequence =
            Sequence::new("Mine", steps(), Repeat::ONCE, OnFailure::GoOn).expect("valid");
        assert_eq!(sequence.remove(0), Err(SequenceError::NoSteps));
        assert_eq!(sequence.set_name(""), Err(SequenceError::EmptyName));
        sequence.set_name("Other").expect("a name");
        assert_eq!(sequence.name(), "Other");
    }

    #[test]
    fn a_run_repeats_the_list() {
        let mut sequence = Sequence::quick_check()
            .duplicate("Quick Check (Copy)")
            .expect("a name");
        sequence.set_repeat(Repeat::new(3).expect("in range"));
        assert_eq!(sequence.runs().count(), 6);
        assert_eq!(sequence.built_in(), None);
        assert_eq!(Sequence::overnight().built_in(), Some(BuiltIn::Overnight));
        let undervolt = Sequence::undervolt_check();
        assert_eq!(undervolt.built_in(), Some(BuiltIn::UndervoltCheck));
        assert_eq!(undervolt.name(), "Undervolt Check");
        assert_eq!(
            undervolt.steps().iter().map(Test::kind).collect::<Vec<_>>(),
            [Kind::CoreByCore, Kind::AllCores, Kind::ProcessorAndMemory]
        );
        let Options::CoreByCore { cores, .. } = undervolt.steps()[0].options() else {
            panic!("{:?}", undervolt.steps()[0].options());
        };
        assert_eq!(cores.load, LoadPattern::LoadAndIdle);
        assert_eq!(
            cores,
            &CoreByCoreOptions {
                load: LoadPattern::LoadAndIdle,
                ..CoreByCoreOptions::default()
            }
        );
        assert_eq!(undervolt.steps()[0].length(), Length::Rounds(Rounds::ONE));
        assert_eq!(
            undervolt.steps()[2].length(),
            Length::Minutes(Minutes::HOUR)
        );
        assert_eq!(
            (undervolt.repeat(), undervolt.on_failure()),
            (Repeat::ONCE, OnFailure::GoOn)
        );
        for built_in in BuiltIn::ALL {
            assert_eq!(built_in.sequence().built_in(), Some(built_in));
        }
    }
}
