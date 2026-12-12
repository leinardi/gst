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

//! The History view as plain data (ui.md, "History view"): a row per finished run, its words, and
//! the order the five sort keys put the rows in, without a display.

use std::{cmp::Ordering, path::PathBuf, time::Duration};

use engine::{
    record::{Entry, Keep, Origin},
    state::Verdict,
};
use jiff::{Timestamp, ZonedDateTime};

use crate::words::{
    format::{self, DateCase},
    history as words,
    run::{Glyph, Tone, verdict},
    sequences,
};

/// A run of the history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    /// Its record's directory, which activating the row opens.
    pub(crate) directory: PathBuf,
    /// Where it stands in the history, newest first: equal keys keep this order.
    pub(crate) position: usize,
    /// Its start, in milliseconds since the Unix epoch.
    pub(crate) started_unix_ms: u64,
    /// "Date": "Mon 30 Nov 19:49".
    pub(crate) date: String,
    /// "Test or Sequence": the test's title or the sequence's name.
    pub(crate) title: String,
    /// The dimmed caption under it: "4 steps", "2 rounds, 3 min per core"; empty when the record
    /// does not tell.
    pub(crate) caption: String,
    /// How long it ran.
    pub(crate) duration: Duration,
    /// "Duration": "1 h 36 min".
    pub(crate) duration_text: String,
    /// Its verdict.
    pub(crate) verdict: Verdict,
    /// "Verdict": the plain word.
    pub(crate) verdict_word: String,
    /// The verdict pill's glyph and tone.
    pub(crate) look: (Glyph, Tone),
    /// The errors found, a memory error as often as it occurred.
    pub(crate) errors: u64,
    /// "Errors": the number, or "None".
    pub(crate) errors_text: String,
    /// The line under the title in a narrow window.
    pub(crate) narrow: String,
    /// The accessible label: "Core by Core, Mon 30 Nov 19:49, Failed".
    pub(crate) label: String,
}

/// The rows of `entries`, in their order (newest first), dated against `now`; a record without a
/// verdict (a live run) has none.
pub(crate) fn rows(entries: &[Entry], now: &ZonedDateTime) -> Vec<Row> {
    entries
        .iter()
        .filter_map(|entry| {
            let outcome = entry.summary.outcome.as_ref()?;
            let info = &entry.info;
            let started = i64::try_from(info.started_unix_ms)
                .ok()
                .and_then(|millis| Timestamp::from_millisecond(millis).ok())
                .unwrap_or(Timestamp::UNIX_EPOCH);
            let date = format::date(started, now, DateCase::Alone);
            let duration_text = format::duration(outcome.duration);
            let counts = entry.summary.counts;
            let errors = counts
                .processor
                .saturating_add(counts.memory)
                .saturating_add(counts.kernel);
            let verdict_word = words::verdict(&outcome.verdict);
            Some(Row {
                directory: entry.directory.clone(),
                position: 0,
                started_unix_ms: info.started_unix_ms,
                narrow: words::narrow_line(&date, &duration_text, errors),
                label: words::row_label(&info.title, &date, &verdict_word),
                date,
                title: info.title.clone(),
                caption: caption(entry),
                duration: outcome.duration,
                duration_text,
                look: verdict::look(&outcome.verdict),
                verdict: outcome.verdict.clone(),
                verdict_word,
                errors,
                errors_text: words::errors(errors),
            })
        })
        .enumerate()
        .map(|(position, row)| Row { position, ..row })
        .collect()
}

/// The caption under a run's title: a sequence's steps, a test's summary from what it ran.
fn caption(entry: &Entry) -> String {
    let info = &entry.info;
    let steps = info.setup.steps.len();
    let sequence = match info.origin {
        Some(Origin::Test(_)) => false,
        Some(Origin::BuiltIn(_) | Origin::Sequence) => true,
        None => steps > 1,
    };
    if sequence {
        return words::steps(steps);
    }
    info.definition
        .as_ref()
        .and_then(|definition| definition.tests.first())
        .map(|test| sequences::step_summary(test, None))
        .unwrap_or_default()
}

/// The caption above the table.
pub(crate) fn caption_of(rows: usize, keep: Keep) -> String {
    words::caption(rows, keep)
}

/// A column the table sorts by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Column {
    /// "Date", by start time.
    #[default]
    Date,
    /// "Test or Sequence", by title as plain strings.
    Title,
    /// "Duration", by seconds.
    Duration,
    /// "Verdict", in the fixed order Passed, Stopped, Aborted, Interrupted, Failed.
    Verdict,
    /// "Errors", by count.
    Errors,
}

impl Column {
    /// Every column, in the table's order.
    pub(crate) const ALL: [Self; 5] = [
        Self::Date,
        Self::Title,
        Self::Duration,
        Self::Verdict,
        Self::Errors,
    ];

    /// Its name in the sort actions' state.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Date => "date",
            Self::Title => "title",
            Self::Duration => "duration",
            Self::Verdict => "verdict",
            Self::Errors => "errors",
        }
    }

    /// The column of `name`.
    pub(crate) fn of_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|column| column.name() == name)
    }

    /// The direction a column starts in: Date newest first, the others ascending.
    pub(crate) const fn first_direction(self) -> Direction {
        match self {
            Self::Date => Direction::Descending,
            Self::Title | Self::Duration | Self::Verdict | Self::Errors => Direction::Ascending,
        }
    }

    /// How `one` and `other` compare by this column's key, ascending; equal keys are equal.
    pub(crate) fn compare(self, one: &Row, other: &Row) -> Ordering {
        match self {
            Self::Date => one.started_unix_ms.cmp(&other.started_unix_ms),
            Self::Title => one.title.cmp(&other.title),
            Self::Duration => one.duration.as_secs().cmp(&other.duration.as_secs()),
            Self::Verdict => rank(&one.verdict).cmp(&rank(&other.verdict)),
            Self::Errors => one.errors.cmp(&other.errors),
        }
    }
}

/// The place of a verdict in the column's fixed order.
const fn rank(verdict: &Verdict) -> u8 {
    match verdict {
        Verdict::Passed => 0,
        Verdict::Stopped => 1,
        Verdict::Aborted(_) => 2,
        Verdict::Interrupted(_) => 3,
        Verdict::Failed => 4,
    }
}

/// Which way a column sorts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Direction {
    /// Smallest first.
    Ascending,
    /// Largest first.
    Descending,
}

impl Direction {
    /// Its name in the sort actions' state.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Ascending => "ascending",
            Self::Descending => "descending",
        }
    }

    /// The direction of `name`.
    pub(crate) fn of_name(name: &str) -> Option<Self> {
        [Self::Ascending, Self::Descending]
            .into_iter()
            .find(|direction| direction.name() == name)
    }

    /// The other direction.
    #[cfg(test)]
    pub(crate) const fn reversed(self) -> Self {
        match self {
            Self::Ascending => Self::Descending,
            Self::Descending => Self::Ascending,
        }
    }
}

/// The order of the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Sort {
    /// The sorted column.
    pub(crate) column: Column,
    /// Its direction.
    pub(crate) direction: Direction,
}

impl Default for Sort {
    /// Date, newest first.
    fn default() -> Self {
        Self::first(Column::Date)
    }
}

impl Sort {
    /// `column` in the direction it starts in.
    pub(crate) const fn first(column: Column) -> Self {
        Self {
            column,
            direction: column.first_direction(),
        }
    }

    /// A column's header activated: the sorted column reverses, another starts in its first
    /// direction. GTK's headers do this, and the view starts Date newest first
    /// ([`crate::widgets::HistoryView`]); the tests hold both to it.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn header(self, column: Column) -> Self {
        if self.column == column {
            Self {
                column,
                direction: self.direction.reversed(),
            }
        } else {
            Self::first(column)
        }
    }

    /// A column chosen in the sort menu: the sorted column keeps its direction, another starts in
    /// its first direction.
    #[must_use]
    pub(crate) fn menu_column(self, column: Column) -> Self {
        if self.column == column {
            self
        } else {
            Self::first(column)
        }
    }

    /// A direction chosen in the sort menu, applied to the sorted column.
    #[must_use]
    pub(crate) const fn menu_direction(self, direction: Direction) -> Self {
        Self {
            column: self.column,
            direction,
        }
    }

    /// How `one` and `other` compare in this order; equal keys keep the history's order (newest
    /// first) whatever the direction.
    pub(crate) fn compare(self, one: &Row, other: &Row) -> Ordering {
        let key = self.column.compare(one, other);
        let key = match self.direction {
            Direction::Ascending => key,
            Direction::Descending => key.reverse(),
        };
        key.then(one.position.cmp(&other.position))
    }
}

/// `rows` in the order `sort` gives.
#[cfg(test)]
pub(crate) fn sorted(rows: &[Row], sort: Sort) -> Vec<&Row> {
    let mut sorted: Vec<&Row> = rows.iter().collect();
    sorted.sort_by(|one, other| sort.compare(one, other));
    sorted
}

#[cfg(test)]
mod tests;
