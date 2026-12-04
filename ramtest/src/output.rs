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

//! Where the events go: one JSON object per line, written whole and flushed.

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use crate::protocol::{Event, Line};

/// The line-oriented output of a run, shared by its threads.
pub struct Output {
    writer: Mutex<Box<dyn Write + Send>>,
    broken: AtomicBool,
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
            writer: Mutex::new(writer),
            broken: AtomicBool::new(false),
        }
    }

    /// Lines thrown away, for tests that look at the run state instead.
    #[must_use]
    pub fn sink() -> Self {
        Self::new(Box::new(std::io::sink()))
    }

    /// Writes `event` as one line. A failed write (the reader is gone) marks the output broken
    /// and is not retried.
    pub fn emit(&self, event: &Event) {
        if self.is_broken() {
            return;
        }
        let Ok(mut line) = serde_json::to_vec(&Line::new(event)) else {
            self.broken.store(true, Ordering::Release);
            return;
        };
        line.push(b'\n');
        let mut writer = self.writer.lock().unwrap_or_else(PoisonError::into_inner);
        if writer
            .write_all(&line)
            .and_then(|()| writer.flush())
            .is_err()
        {
            self.broken.store(true, Ordering::Release);
        }
    }

    /// Whether a write has failed: nobody reads the events any more.
    #[must_use]
    pub fn is_broken(&self) -> bool {
        self.broken.load(Ordering::Acquire)
    }
}
