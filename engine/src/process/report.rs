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

//! The report channel of a Mlucas process: a FIFO in its working directory, given to it as
//! `-report <fifo>` (docs/architecture.md, "Starting and ending processes").
//!
//! The supervisor opens the read end, non-blocking, before the spawn, then a write end of its own,
//! so the reader never sees end of file while Mlucas has not opened the FIFO yet or between its
//! writes. The end of the reports is decided by the process, not by the FIFO: once the guard has
//! reported the engine's exit, [`Report::engine_ended`] closes the supervisor's write end and the
//! reader drains what is left to end of file, so a line written just before the exit is read.

use std::fs::File;
use std::io::{self, ErrorKind, Read};
use std::os::fd::{AsFd, BorrowedFd};
use std::path::{Path, PathBuf};

use rustix::fs::{self as rfs, Mode, OFlags};

/// A report FIFO and the supervisor's two ends of it.
#[derive(Debug)]
pub struct Report {
    path: PathBuf,
    reader: File,
    writer: Option<File>,
}

/// Whether more can come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    /// Nothing more for now; more can come.
    Open,
    /// End of file: the engine has ended and everything it wrote has been read.
    Ended,
}

impl Report {
    /// Makes the FIFO at `path` (which must not exist) and opens both ends.
    ///
    /// # Errors
    ///
    /// The FIFO cannot be made or opened.
    pub fn create(path: PathBuf) -> io::Result<Self> {
        rfs::mkfifoat(rfs::CWD, &path, Mode::RUSR | Mode::WUSR)?;
        let reader = rfs::open(
            &path,
            OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )?;
        // Does not block: the FIFO has a reader.
        let writer = rfs::open(&path, OFlags::WRONLY | OFlags::CLOEXEC, Mode::empty())?;
        Ok(Self {
            path,
            reader: File::from(reader),
            writer: Some(File::from(writer)),
        })
    }

    /// The FIFO's path, for `-report`.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The read end, to poll.
    #[must_use]
    pub fn fd(&self) -> BorrowedFd<'_> {
        self.reader.as_fd()
    }

    /// Closes the supervisor's write end: call it once the engine's outcome is in, then read to
    /// [`Flow::Ended`].
    pub fn engine_ended(&mut self) {
        self.writer = None;
    }

    /// Appends to `buffer` what can be read without blocking, at most `limit` bytes.
    ///
    /// # Errors
    ///
    /// The read fails.
    pub fn read(&mut self, buffer: &mut Vec<u8>, limit: usize) -> io::Result<Flow> {
        let mut chunk = [0_u8; 4096];
        let mut taken = 0;
        while taken < limit {
            let want = chunk.len().min(limit - taken);
            match self.reader.read(&mut chunk[..want]) {
                Ok(0) => return Ok(Flow::Ended),
                Ok(read) => {
                    buffer.extend_from_slice(&chunk[..read]);
                    taken += read;
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        Ok(Flow::Open)
    }
}
