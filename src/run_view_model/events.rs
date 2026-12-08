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

//! The events section as plain data (ui.md 2132 to 2168): the lines of the run's log, newest
//! first, built from the run's state and outline without a display; `widgets::EventsSection`
//! lays them out.

use std::time::Duration;

use engine::state::{Layout, LogEntry, LogKind, RunState};

use super::errors;
use crate::{
    run::Outline,
    words::run::{
        Glyph, Tone, clock_time,
        events::{self as words, Context},
    },
};

/// The lines shown at first.
pub(crate) const FEW: usize = 8;

/// The most lines "Show All {n} Events" shows.
pub(crate) const MOST: usize = 400;

/// One line of the events.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EventRow {
    /// "0:27:00".
    pub(crate) time: String,
    /// "Core 8 finished its turn: no errors".
    pub(crate) text: String,
    /// Its glyph.
    pub(crate) glyph: Glyph,
    /// Its colour.
    pub(crate) tone: Tone,
}

/// Where a line goes among the lines of its second: "Started …" first, "Ended: …" last.
const fn rank(kind: &LogKind) -> u8 {
    match kind {
        LogKind::Started => 0,
        LogKind::Ended(_) => 2,
        LogKind::TurnEnded { .. }
        | LogKind::MemoryRound { .. }
        | LogKind::MemoryTaken { .. }
        | LogKind::StepFinished { .. }
        | LogKind::StepSkipped { .. }
        | LogKind::Error(_)
        | LogKind::Throttled { .. }
        | LogKind::Stop(_)
        | LogKind::SwitchedToBattery => 1,
    }
}

/// The rounds a step runs, when it runs a number of them.
fn rounds(state: &RunState, step: usize) -> Option<u64> {
    match state.setup().steps.get(step)?.layout.as_ref()? {
        Layout::CoreByCore { rounds, .. } | Layout::Memory { rounds, .. } => *rounds,
        Layout::Selected { .. } => None,
    }
}

/// The lines of a run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Events {
    /// The newest lines, newest first: at most [`MOST`].
    pub(crate) rows: Vec<EventRow>,
    /// How many lines the run has.
    pub(crate) total: usize,
}

/// The lines of the run titled `title`, newest first (ui.md 2132 to 2162).
pub(crate) fn events(state: &RunState, outline: &Outline, title: &str) -> Events {
    let (log, _dropped) = state.log();
    let kept: Vec<&LogEntry> = log.collect();
    let lines: Vec<(&LogEntry, usize)> = kept
        .iter()
        .copied()
        .zip(steps_of(&kept, state.step()))
        .collect();
    let titles: Vec<String> = outline
        .steps
        .iter()
        .map(|step| step.title.clone())
        .collect();
    let total = lines.len();
    let rows = newest_first(lines)
        .into_iter()
        .take(MOST)
        .map(|(entry, step)| {
            let error = if let LogKind::Error(error) = &entry.kind {
                errors::short(error, state)
            } else {
                String::new()
            };
            let context = Context {
                title,
                steps: &titles,
                rounds: rounds(state, step),
                error: &error,
            };
            let (glyph, tone) = words::look(&entry.kind);
            EventRow {
                time: clock_time(Duration::from_secs(entry.at.as_secs())),
                text: words::text(&entry.kind, &context),
                glyph,
                tone,
            }
        })
        .collect();
    Events { rows, total }
}

/// The step of each of `lines`, the log's kept lines: a step's lines come before the line that
/// finishes or skips it. The oldest kept line's step is the one the first such line names, since
/// the log may have dropped the lines before it; without one, `current`'s.
fn steps_of(lines: &[&LogEntry], current: Option<usize>) -> Vec<usize> {
    let boundary = |entry: &LogEntry| match entry.kind {
        LogKind::StepFinished { step } | LogKind::StepSkipped { step } => Some(step),
        LogKind::Started
        | LogKind::TurnEnded { .. }
        | LogKind::MemoryRound { .. }
        | LogKind::MemoryTaken { .. }
        | LogKind::Error(_)
        | LogKind::Throttled { .. }
        | LogKind::Stop(_)
        | LogKind::SwitchedToBattery
        | LogKind::Ended(_) => None,
    };
    let mut step = lines
        .iter()
        .find_map(|entry| boundary(entry))
        .or(current)
        .unwrap_or(0);
    lines
        .iter()
        .map(|entry| {
            let of = step;
            if let Some(done) = boundary(entry) {
                step = done + 1;
            }
            of
        })
        .collect()
}

/// `lines` newest first: by the second, and within one second as they happened but "Started …"
/// last and "Ended: …" first, the reverse of the order they are read in (ui.md 2160 to 2162).
fn newest_first<T>(mut lines: Vec<(&LogEntry, T)>) -> Vec<(&LogEntry, T)> {
    lines.sort_by_key(|(entry, _)| (entry.at.as_secs(), rank(&entry.kind)));
    lines.reverse();
    lines
}

#[cfg(test)]
mod tests;
