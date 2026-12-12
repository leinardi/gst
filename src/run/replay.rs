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

//! A past run read back from its record and reduced as its live run was (docs/architecture.md,
//! "The history"): its journal's events, its samples and each step's last values of each CPU go
//! through the reducer a live run uses, in the order the recorder took them, and `result.json`,
//! when there is one, outweighs them: the verdict, its reason, the error counts, the duration
//! and the cooling result are its. A record cut short or written by a writer that fell behind
//! shows what it holds, with a note.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    time::Duration,
};

use engine::{
    inventory::Inventory,
    record::{self, Latest, LoadError, OwnSensors, ResultFile, Row, RunInfo, SampleRow, Status},
    state::RunState,
    supervisor::{EventKind, RunEvent},
};

use super::{Outline, Snapshot, reduce::Reducer};

/// What a past run's page notes about its record.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Notes {
    /// Part of the run's data was not saved: the recorder dropped samples or lines, or the samples'
    /// file ends where it stops making sense.
    pub(crate) partial: bool,
    /// Part of the run's log could not be read: the journal ends where it stops making sense.
    pub(crate) log_cut: bool,
    /// The record is older than the columns that tell each CPU's clocks and throttling: the graph
    /// has no highest clock, no clock of each kind and no throttling, and the CPU map no values.
    pub(crate) legacy: bool,
}

/// A past run, as its page shows it.
#[derive(Debug)]
pub(crate) struct Past {
    /// The record's directory.
    pub(crate) directory: PathBuf,
    /// `run.json`.
    pub(crate) info: RunInfo,
    /// What the window tells about it.
    pub(crate) outline: Outline,
    /// Its state, ended: by its verdict, or as interrupted at its last line.
    pub(crate) state: RunState,
    /// What the reducer kept.
    pub(crate) snapshot: Snapshot,
    /// `result.json`, when it was saved.
    pub(crate) result: Option<ResultFile>,
    /// The time of the journal's last valid line, on the run's clock.
    pub(crate) last_at: Option<Duration>,
    /// What the page notes.
    pub(crate) notes: Notes,
    /// `private.json`: what a shared result may name of the machine, when the record kept it.
    pub(crate) private: Option<record::RunPrivate>,
}

/// One item of a record, in the order the recorder took it.
#[derive(Debug)]
enum Item<'record> {
    Event(&'record RunEvent),
    Row(Duration, &'record Row),
    Latest(&'record Latest),
}

/// Reads the record in `directory` back, planned again with the engines of `inventory`.
///
/// # Errors
///
/// `run.json` or a file of the record cannot be read, or `run.json` does not parse.
pub(crate) fn replay(directory: &Path, inventory: &Inventory) -> Result<Past, LoadError> {
    let loaded = record::load(directory)?;
    let info = loaded.info;
    let result = match &loaded.status {
        Status::Ended(result) => Some((**result).clone()),
        Status::Live | Status::WithoutResult => None,
    };
    let events = record::events(directory)?;
    let sensors = info.sensors();
    let samples = record::samples(directory, &OwnSensors::of(&sensors))?;
    let snapshot: Option<machine::Snapshot> = serde_json::from_value(info.snapshot.clone()).ok();
    let outline = Outline::of_record(&info, snapshot.as_ref(), inventory);
    let numbered = samples.numbered
        && events
            .seqs
            .iter()
            .chain(&events.checkpoint_seqs)
            .all(Option::is_some);
    let items = if numbered {
        by_number(&events, &samples.rows)
    } else {
        by_time(&events.events, &samples.rows)
    };
    let mut reducer = Reducer::new(info.setup.clone(), None)
        .with_sensors(&sensors)
        .with_efficiency(info.efficiency());
    let mut now = Duration::ZERO;
    for item in items {
        match item {
            Item::Event(event) => {
                now = now.max(event.at);
                reducer.take(event);
            }
            Item::Row(at, row) => reducer.row(at, row),
            Item::Latest(latest) => reducer.latest(latest),
        }
    }
    match (&result, &loaded.status) {
        (Some(result), _) => reducer.conclude(result),
        (None, Status::WithoutResult) => {
            let at = loaded.last_at.unwrap_or(now);
            now = now.max(at);
            reducer.take(&RunEvent {
                generation: 0,
                at,
                kind: EventKind::Interrupted,
            });
        }
        (None, Status::Live | Status::Ended(_)) => {}
    }
    let mut snapshot_of_run = reducer.snapshot(now);
    snapshot_of_run.cooling = result.as_ref().and_then(|result| result.cooling.clone());
    let dropped = result
        .as_ref()
        .and_then(|result| result.dropped)
        .is_some_and(|dropped| dropped.samples > 0 || dropped.lines > 0);
    let notes = Notes {
        partial: dropped
            || samples.ignored_lines > 0
            || (numbered && has_gaps(&events, &samples.rows)),
        log_cut: events.ignored_lines > 0,
        legacy: !samples.numbered,
    };
    Ok(Past {
        directory: directory.to_path_buf(),
        info,
        outline,
        state: reducer.state().clone(),
        snapshot: snapshot_of_run,
        result,
        last_at: loaded.last_at,
        notes,
        private: record::private(directory),
    })
}

/// The items of a record whose lines are numbered, in the order of their numbers.
fn by_number<'record>(
    events: &'record record::Events,
    rows: &'record [SampleRow],
) -> Vec<Item<'record>> {
    let mut items: Vec<(u64, Item<'record>)> = Vec::new();
    for (event, seq) in events.events.iter().zip(&events.seqs) {
        items.push((seq.unwrap_or_default(), Item::Event(event)));
    }
    for (seq, latest) in &events.latest {
        items.push((seq.unwrap_or_default(), Item::Latest(latest)));
    }
    for row in rows {
        let at = Duration::from_millis(row.ms.unwrap_or_default());
        items.push((row.seq.unwrap_or_default(), Item::Row(at, &row.row)));
    }
    // Each source is in order and the numbers are unique: a stable sort merges them.
    items.sort_by_key(|(seq, _)| *seq);
    items.into_iter().map(|(_, item)| item).collect()
}

/// The items of an older record, by time: the samples at whole seconds into the run, each after
/// the events of its second.
fn by_time<'record>(events: &'record [RunEvent], rows: &'record [SampleRow]) -> Vec<Item<'record>> {
    let started = events.first().map_or(Duration::ZERO, |event| event.at);
    let mut items = Vec::with_capacity(events.len() + rows.len());
    let mut rows = rows.iter().peekable();
    for event in events {
        let second = event.at.saturating_sub(started).as_secs();
        while let Some(row) = rows.next_if(|row| row.seconds < second) {
            items.push(Item::Row(
                started + Duration::from_secs(row.seconds),
                &row.row,
            ));
        }
        items.push(Item::Event(event));
    }
    for row in rows {
        items.push(Item::Row(
            started + Duration::from_secs(row.seconds),
            &row.row,
        ));
    }
    items
}

/// Whether a number is missing between the first and the last of a numbered record: an item the
/// recorder dropped.
fn has_gaps(events: &record::Events, rows: &[SampleRow]) -> bool {
    let numbers: BTreeSet<u64> = events
        .seqs
        .iter()
        .chain(&events.checkpoint_seqs)
        .chain(events.latest.iter().map(|(seq, _)| seq))
        .chain(rows.iter().map(|row| &row.seq))
        .flatten()
        .copied()
        .collect();
    let (Some(first), Some(last)) = (numbers.first(), numbers.last()) else {
        return false;
    };
    u64::try_from(numbers.len()).unwrap_or(u64::MAX) != last - first + 1
}
