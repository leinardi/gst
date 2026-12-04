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

//! Where the events go: one JSON object per line, written whole and flushed. `done` closes the
//! output: nothing is written after it.

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use crate::protocol::{Event, Line};

/// The line-oriented output of a run, shared by its threads.
pub struct Output {
    state: Mutex<State>,
    broken: AtomicBool,
}

struct State {
    writer: Box<dyn Write + Send>,
    /// `notice` lines written.
    notices: u64,
    /// `done` has been written.
    closed: bool,
}

impl std::fmt::Debug for Output {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Output")
            .field("broken", &self.broken)
            .finish_non_exhaustive()
    }
}

impl Output {
    /// Lines written to `writer`.
    #[must_use]
    pub fn new(writer: Box<dyn Write + Send>) -> Self {
        Self {
            state: Mutex::new(State {
                writer,
                notices: 0,
                closed: false,
            }),
            broken: AtomicBool::new(false),
        }
    }

    /// Lines thrown away, for tests that look at the run state instead.
    #[must_use]
    pub fn sink() -> Self {
        Self::new(Box::new(std::io::sink()))
    }

    /// Writes `event` as one line, unless `done` has been written. A failed write (the reader is
    /// gone) marks the output broken and is not retried.
    pub fn emit(&self, event: &Event) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.closed {
            return;
        }
        if self.write(&mut state, event) && matches!(event, Event::Notice { .. }) {
            state.notices += 1;
        }
    }

    /// Writes the last line, `done`, made by `done` from the count of `notice` lines written
    /// before it; nothing is written after it.
    pub fn finish(&self, done: impl FnOnce(u64) -> Event) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.closed {
            return;
        }
        let event = done(state.notices);
        self.write(&mut state, &event);
        state.closed = true;
    }

    /// Whether a write has failed: nobody reads the events any more.
    #[must_use]
    pub fn is_broken(&self) -> bool {
        self.broken.load(Ordering::Acquire)
    }

    /// Writes one line; whether it was written.
    fn write(&self, state: &mut State, event: &Event) -> bool {
        if self.is_broken() {
            return false;
        }
        let Ok(mut line) = serde_json::to_vec(&Line::new(event)) else {
            self.broken.store(true, Ordering::Release);
            return false;
        };
        line.push(b'\n');
        let written = state
            .writer
            .write_all(&line)
            .and_then(|()| state.writer.flush());
        if written.is_err() {
            self.broken.store(true, Ordering::Release);
        }
        written.is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{NoticeKind, Reason};
    use std::time::Duration;

    fn done(notices: u64) -> Event {
        Event::Done {
            seconds: 0.0,
            huge_pages_kib: None,
            reason: Reason::Stopped,
            errors: 0,
            detailed_errors: 0,
            bit_histogram: Vec::new(),
            rounds: 0,
            bytes: 0,
            notices,
        }
    }

    #[test]
    fn done_counts_the_notices_before_it_and_nothing_follows_it() {
        let output = Output::sink();
        let notice = Event::notice(NoticeKind::UnknownCommand, "x", Duration::ZERO);
        output.emit(&notice);
        output.emit(&notice);
        let mut counted = None;
        output.finish(|notices| {
            counted = Some(notices);
            done(notices)
        });
        assert_eq!(counted, Some(2));
        output.emit(&notice);
        output.finish(|_| panic!("a second done"));
    }
}
