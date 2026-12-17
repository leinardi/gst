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

//! What the Test view shows when no run is on display (ui.md 905 to 1114), as plain data: built off
//! the main thread from the machine's facts, the history and the sequences, and unit-tested without
//! a display. The view only lays it out.

use std::{cell::Cell, path::PathBuf};

use engine::{
    inventory::{CpuMask, Engine, Inventory},
    plan::{Plan, Unavailable},
    sequence::{BuiltIn, Sequence},
    test::{Kind, Test},
};
use jiff::{Timestamp, ZonedDateTime};

use crate::{
    history_index::{HistoryIndex, LastRun},
    machine_source::Facts,
    sensor_settings::SensorSettings,
    sequences::{self, Stored},
    words::{format::TemperatureUnit, interrupted, kinds, sequences as sequence_words, test_view},
};

/// What the Test view shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Model {
    /// The machine and its engines are still being read: the rows wait with a spinner and open
    /// nothing, and the quick check cannot start (ui.md, "Loading").
    pub(crate) checking: bool,
    /// The page shown instead of the tests when no test engine is installed.
    pub(crate) no_engines: Option<NoEngines>,
    /// The history holds no run: the History view shows its empty state.
    pub(crate) no_runs: bool,
    /// The card "The Last Test Did Not Finish", when the newest run was cut.
    pub(crate) interrupted: Option<InterruptedCard>,
    /// The quick-check card.
    pub(crate) quick_check: QuickCheckCard,
    /// The rows of the group "Tests", in the order of ui.md.
    pub(crate) tests: Vec<TestRow>,
    /// The rows of the group "Sequences": the built-ins, then the user's by name.
    pub(crate) sequences: Vec<SequenceRow>,
}

/// The card of an interrupted run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InterruptedCard {
    /// The record's directory name, which "Dismiss" stores.
    pub(crate) name: String,
    /// The text and the pairs.
    pub(crate) card: interrupted::Card,
    /// What "Retest Affected Cores…" offers: the core whose turn the freeze cut, and those that
    /// failed before it.
    pub(crate) retest: crate::retest::Offer,
}

/// The quick-check card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct QuickCheckCard {
    /// "Is Anything Broken in This Machine?" or "Check This Machine".
    pub(crate) title: String,
    /// The dimmed text.
    pub(crate) text: String,
    /// "Last quick check: …", when the history has one; or that the machine is being read, that
    /// the quick check cannot run here, or which of its steps it skips.
    pub(crate) caption: Option<String>,
    /// Whether "Start Quick Check" can be pressed.
    pub(crate) startable: bool,
}

/// The page "No Test Engines Installed".
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NoEngines {
    /// The status page's description, with the directory Cautes looked in.
    pub(crate) description: String,
    /// The engines, each with the tests it runs: a title and a subtitle.
    pub(crate) engines: Vec<(String, String)>,
}

/// A row of the group "Tests".
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TestRow {
    /// The test.
    pub(crate) kind: Kind,
    /// Its title.
    pub(crate) title: String,
    /// Its summary and last run, or why it cannot run here.
    pub(crate) subtitle: String,
    /// The icon of its prefix.
    pub(crate) icon: &'static str,
    /// Whether it can run on this machine.
    pub(crate) available: bool,
    /// The row waits for the machine to be read: a spinner, and it opens nothing.
    pub(crate) checking: bool,
}

/// Which sequence a row is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SequenceId {
    /// A built-in one.
    BuiltIn(BuiltIn),
    /// One of the user's, in its file.
    File(PathBuf),
}

impl SequenceId {
    /// The target of the actions of its menu.
    pub(crate) fn to_target(&self) -> String {
        match self {
            Self::BuiltIn(BuiltIn::QuickCheck) => "built-in:quick-check".to_owned(),
            Self::BuiltIn(BuiltIn::Overnight) => "built-in:overnight".to_owned(),
            Self::BuiltIn(BuiltIn::UndervoltCheck) => "built-in:undervolt-check".to_owned(),
            Self::File(file) => format!("file:{}", file.display()),
        }
    }

    /// The sequence of an action's `target`.
    pub(crate) fn from_target(target: &str) -> Option<Self> {
        match target {
            "built-in:quick-check" => Some(Self::BuiltIn(BuiltIn::QuickCheck)),
            "built-in:overnight" => Some(Self::BuiltIn(BuiltIn::Overnight)),
            "built-in:undervolt-check" => Some(Self::BuiltIn(BuiltIn::UndervoltCheck)),
            _ => target
                .strip_prefix("file:")
                .filter(|path| !path.is_empty())
                .map(|path| Self::File(PathBuf::from(path))),
        }
    }
}

/// A row of the group "Sequences".
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SequenceRow {
    /// Which one.
    pub(crate) id: SequenceId,
    /// Its name.
    pub(crate) name: String,
    /// "Built in · All Cores, Memory · about 12 min".
    pub(crate) subtitle: String,
    /// The icon of its prefix.
    pub(crate) icon: &'static str,
    /// The sequence.
    pub(crate) sequence: Sequence,
    /// The row waits for the machine to be read: a spinner, and it opens nothing.
    pub(crate) checking: bool,
}

impl SequenceRow {
    /// Whether it is built in: viewed, not edited, and never deleted.
    pub(crate) const fn built_in(&self) -> bool {
        matches!(self.id, SequenceId::BuiltIn(_))
    }
}

/// The loads of the Test view: each one asked for gets a ticket, and only the answer to the last one
/// asked for is shown, so neither an older answer arriving late nor one asked before a change (a
/// dismissal, a deletion) can bring back what the change removed.
#[derive(Debug, Default)]
pub(crate) struct Loads {
    asked: Cell<u64>,
    answered: Cell<u64>,
}

impl Loads {
    /// A ticket for a new load, which makes every earlier one stale.
    pub(crate) fn ask(&self) -> u64 {
        let ticket = self.asked.get() + 1;
        self.asked.set(ticket);
        ticket
    }

    /// Whether the answer to `ticket` is to be shown: only the last one asked for is.
    pub(crate) fn answer(&self, ticket: u64) -> bool {
        let last = ticket == self.asked.get();
        if last {
            self.answered.set(ticket);
        }
        last
    }

    /// Whether `ticket` is still the last load asked for, without answering it: a load may show
    /// what it has so far.
    pub(crate) fn is_last(&self, ticket: u64) -> bool {
        ticket == self.asked.get()
    }

    /// Whether the last load asked for has been shown.
    pub(crate) fn settled(&self) -> bool {
        self.asked.get() > 0 && self.answered.get() == self.asked.get()
    }
}

/// The icon of a test's row (ui.md 1022 to 1029).
pub(crate) const fn test_icon(kind: Kind) -> &'static str {
    match kind {
        Kind::AllCores => "cautes-cpu-symbolic",
        Kind::CoreByCore => "cautes-cores-symbolic",
        Kind::ProcessorDiagnostic => "cautes-diag-symbolic",
        Kind::Memory => "cautes-memory-symbolic",
        Kind::Cooling => "cautes-cool-symbolic",
        Kind::ProcessorAndMemory => "cautes-combined-symbolic",
    }
}

/// The number of `kind` in an action's target: its place in [`Kind::ALL`].
pub(crate) fn kind_index(kind: Kind) -> u32 {
    Kind::ALL
        .iter()
        .position(|other| *other == kind)
        .and_then(|index| u32::try_from(index).ok())
        .unwrap_or_default()
}

/// The kind numbered `index` in an action's target.
pub(crate) fn kind_at(index: u32) -> Option<Kind> {
    Kind::ALL.get(usize::try_from(index).ok()?).copied()
}

/// The icon of a test that cannot run here.
const UNAVAILABLE_ICON: &str = "action-unavailable-symbolic";

/// A record's start as a timestamp.
fn timestamp(unix_ms: u64) -> Timestamp {
    i64::try_from(unix_ms)
        .ok()
        .and_then(|ms| Timestamp::from_millisecond(ms).ok())
        .unwrap_or(Timestamp::UNIX_EPOCH)
}

/// What the Test view shows on the machine of `facts`, with `history` and the user's sequences
/// `user`, dates relative to `now` and temperatures in `unit`. It plans every test and
/// sequence, so it runs off the main thread.
pub(crate) fn build(
    facts: &Facts,
    history: &HistoryIndex,
    user: &[Stored],
    now: &ZonedDateTime,
    unit: TemperatureUnit,
    names: &SensorSettings,
) -> Model {
    // An affinity that could not be read allows every CPU: the run itself finds out.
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
    let plan = |test: &Test| Plan::new(test, &facts.snapshot, &facts.inventory, &mask);
    let first_start = !history.has_runs;
    let quick_check = Sequence::quick_check();
    let estimate = quick_check.estimate(plan);
    let skipped: Vec<(Kind, Unavailable)> = quick_check
        .steps()
        .iter()
        .filter_map(|step| plan(step).err().map(|why| (step.kind(), why)))
        .collect();
    let runs_nothing = skipped.len() == quick_check.steps().len();
    let caption = if let Some((_, why)) = skipped.first().filter(|_| runs_nothing) {
        Some(test_view::not_available(why))
    } else if let Some((_, why)) = skipped.first() {
        let titles: Vec<String> = skipped
            .iter()
            .map(|(kind, _)| kinds::title(*kind))
            .collect();
        Some(test_view::quick_check_skips(&titles, why))
    } else {
        history.last_quick_check.as_ref().map(|last| {
            test_view::last_quick_check(&last.verdict, timestamp(last.started_unix_ms), now)
        })
    };
    let quick_check = QuickCheckCard {
        title: test_view::quick_check_title(first_start),
        text: test_view::quick_check_text(
            first_start,
            (!runs_nothing).then_some(estimate.total).flatten(),
        ),
        caption,
        startable: !runs_nothing,
    };
    let tests = Kind::ALL
        .into_iter()
        .map(|kind| {
            test_row(
                kind,
                plan(&Test::default_for(kind)).err().as_ref(),
                history.last_tests.get(&kind),
                now,
            )
        })
        .collect();
    let sequences = sequence_ids(user)
        .map(|(id, sequence)| SequenceRow {
            subtitle: sequence_words::subtitle(&sequence, &sequence.estimate(plan)),
            name: sequence_words::name(&sequence),
            icon: sequence_icon(&sequence),
            id,
            sequence,
            checking: false,
        })
        .collect();
    Model {
        checking: false,
        no_engines: no_engines(&facts.inventory),
        no_runs: !history.has_runs,
        interrupted: history.interrupted.as_ref().map(|run| InterruptedCard {
            name: run.name.clone(),
            card: interrupted::card(&run.loaded, now, unit, names),
            retest: crate::retest::Offer::of(
                &run.loaded.info,
                &run.loaded.state,
                run.private.as_ref(),
                facts,
            ),
        }),
        quick_check,
        tests,
        sequences,
    }
}

/// The built-in sequences, then the user's `user`, each with its id.
fn sequence_ids(user: &[Stored]) -> impl Iterator<Item = (SequenceId, Sequence)> + '_ {
    let built_ins = sequences::built_ins().into_iter().map(|sequence| {
        let id = SequenceId::BuiltIn(sequence.built_in().unwrap_or(BuiltIn::QuickCheck));
        (id, sequence)
    });
    let users = user.iter().map(|stored| {
        (
            SequenceId::File(stored.file.clone()),
            stored.sequence.clone(),
        )
    });
    built_ins.chain(users)
}

/// The icon of a sequence's row (ui.md 1114).
fn sequence_icon(sequence: &Sequence) -> &'static str {
    if sequence.built_in() == Some(BuiltIn::QuickCheck) {
        "cautes-quick-symbolic"
    } else {
        "view-list-ordered-symbolic"
    }
}

/// The row of `kind`: unavailable for `unavailable`, else with its last run on its own.
pub(crate) fn test_row(
    kind: Kind,
    unavailable: Option<&Unavailable>,
    last: Option<&LastRun>,
    now: &ZonedDateTime,
) -> TestRow {
    let last = last.map(|last| test_view::LastRun {
        verdict: &last.verdict,
        started: timestamp(last.started_unix_ms),
    });
    TestRow {
        kind,
        title: kinds::title(kind),
        subtitle: test_view::test_subtitle(kind, unavailable, last, now),
        icon: if unavailable.is_some() {
            UNAVAILABLE_ICON
        } else {
            test_icon(kind)
        },
        available: unavailable.is_none(),
        checking: false,
    }
}

/// What the Test view shows while the machine and its engines are being read, from `history` and
/// the user's sequences `user`: every row in place with its summary and a spinner, the quick check
/// without its length and unable to start (ui.md, "Loading").
pub(crate) fn checking(
    history: &HistoryIndex,
    user: &[Stored],
    now: &ZonedDateTime,
    unit: TemperatureUnit,
    names: &SensorSettings,
) -> Model {
    let first_start = !history.has_runs;
    let tests = Kind::ALL
        .into_iter()
        .map(|kind| TestRow {
            kind,
            title: kinds::title(kind),
            subtitle: kinds::summary(kind),
            icon: test_icon(kind),
            available: false,
            checking: true,
        })
        .collect();
    let sequences = sequence_ids(user)
        .map(|(id, sequence)| SequenceRow {
            subtitle: sequence_words::subtitle_without_length(&sequence),
            name: sequence_words::name(&sequence),
            icon: sequence_icon(&sequence),
            id,
            sequence,
            checking: true,
        })
        .collect();
    Model {
        checking: true,
        no_engines: None,
        no_runs: !history.has_runs,
        // The machine is not read yet: the retest shows once it is.
        interrupted: history.interrupted.as_ref().map(|run| InterruptedCard {
            name: run.name.clone(),
            card: interrupted::card(&run.loaded, now, unit, names),
            retest: crate::retest::Offer::Hidden,
        }),
        quick_check: QuickCheckCard {
            title: test_view::quick_check_title(first_start),
            text: test_view::quick_check_text(first_start, None),
            caption: Some(test_view::checking_caption()),
            startable: false,
        },
        tests,
        sequences,
    }
}

/// The page "No Test Engines Installed" when `inventory` holds no engine at all (ui.md, "No test
/// engine").
pub(crate) fn no_engines(inventory: &Inventory) -> Option<NoEngines> {
    if Engine::ALL.into_iter().any(|engine| inventory.has(engine)) {
        return None;
    }
    let titles =
        |tests: &[Kind]| -> Vec<String> { tests.iter().map(|kind| kinds::title(*kind)).collect() };
    let mut engines = vec![(
        "Mlucas".to_owned(),
        test_view::engine_runs(&titles(&[
            Kind::AllCores,
            Kind::CoreByCore,
            Kind::Cooling,
            Kind::ProcessorAndMemory,
        ])),
    )];
    if cfg!(target_arch = "x86_64") {
        engines.push((
            "OpenDCDiag".to_owned(),
            test_view::engine_runs(&titles(&[Kind::ProcessorDiagnostic])),
        ));
    }
    engines.push((
        kinds::memory_engine(),
        test_view::engine_runs(&titles(&[Kind::Memory, Kind::ProcessorAndMemory])),
    ));
    let program = inventory.path(Engine::Ramtest);
    let directory = program.parent().unwrap_or(&program);
    Some(NoEngines {
        description: test_view::no_engines_description(&directory.display().to_string()),
        engines,
    })
}

#[cfg(test)]
mod tests;
