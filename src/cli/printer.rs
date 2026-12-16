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

//! The printer of `cautes run` and `cautes harness run` (docs/architecture.md, "The command line"):
//! the only writer of standard output while a run goes on. The run's event callback hands it a
//! line and returns at once: the lines wait in a queue of [`CAPACITY`], and past it a progress
//! line is dropped and counted, so standard output that stalls, or is closed, never delays a stop
//! or a save. At the end the last lines are queued whatever the queue holds, and the printer gets
//! at most [`DRAIN`] to write them; what it has not written by then is lost, and the process exits
//! all the same, the verdict being in the record.

use std::{
    collections::VecDeque,
    io::{self, Write},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread,
    time::Duration,
};

use machine::time::{Clock as _, SystemClock};

/// How many lines wait for standard output before a progress line is dropped.
pub(crate) const CAPACITY: usize = 1024;

/// How long the last lines have to be written once the run has ended.
pub(crate) const DRAIN: Duration = Duration::from_secs(2);

/// Clears the terminal's current line, where the status line is.
const CLEAR_LINE: &str = "\r\x1b[2K";

/// What waits for the writer.
#[derive(Debug, Default)]
struct Queue {
    lines: VecDeque<String>,
    /// The status line to show, on a terminal: replaced, never queued.
    status: Option<String>,
    /// Progress lines dropped: the queue was full, or standard output closed.
    dropped: u64,
    /// The writer holds lines it has taken and not written yet.
    writing: bool,
    /// The last lines are queued: the writer ends once it has written them.
    finishing: bool,
    /// A write failed: nothing more is written.
    closed: bool,
}

#[derive(Debug, Default)]
struct Shared {
    queue: Mutex<Queue>,
    /// Lines or a status to write, or the end.
    ready: Condvar,
    /// The writer wrote what it took, or stopped.
    progressed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// How the printer ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Finished {
    /// Every queued line was written within the bound.
    pub(crate) complete: bool,
    /// Progress lines dropped on the way.
    pub(crate) dropped: u64,
}

/// The printer: a thread that writes the queued lines to its writer.
#[derive(Debug)]
pub(crate) struct Printer {
    shared: Arc<Shared>,
}

impl Printer {
    /// Starts the printer's thread, writing to `writer`.
    ///
    /// # Errors
    ///
    /// When the thread cannot be started.
    pub(crate) fn start(writer: impl Write + Send + 'static) -> io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let writing = Arc::clone(&shared);
        thread::Builder::new()
            .name("cautes-printer".to_owned())
            .spawn(move || write_all(&writing, writer))?;
        Ok(Self { shared })
    }

    /// The printer of standard output.
    ///
    /// # Errors
    ///
    /// When the thread cannot be started.
    pub(crate) fn stdout() -> io::Result<Self> {
        Self::start(io::stdout())
    }

    /// Queues a progress line, without its newline; past [`CAPACITY`], or once standard output
    /// closed, it is dropped and counted. It never waits for the writer.
    pub(crate) fn line(&self, line: String) {
        let mut queue = self.shared.lock();
        if queue.closed || queue.finishing || queue.lines.len() >= CAPACITY {
            queue.dropped = queue.dropped.saturating_add(1);
            return;
        }
        queue.lines.push_back(line);
        drop(queue);
        self.shared.ready.notify_one();
    }

    /// Shows `status` on the terminal's last line, replacing the one before.
    pub(crate) fn status(&self, status: String) {
        let mut queue = self.shared.lock();
        if queue.closed || queue.finishing {
            return;
        }
        queue.status = Some(status);
        drop(queue);
        self.shared.ready.notify_one();
    }

    /// The progress lines dropped so far.
    pub(crate) fn dropped(&self) -> u64 {
        self.shared.lock().dropped
    }

    /// Queues `last`, whatever the queue holds, and waits at most `bound` for the writer to write
    /// everything queued. A writer still blocked then is left behind: the process exits anyway.
    pub(crate) fn finish(self, last: Vec<String>, bound: Duration) -> Finished {
        let clock = SystemClock::new();
        let mut queue = self.shared.lock();
        queue.finishing = true;
        queue.status = None;
        if !queue.closed {
            queue.lines.extend(last);
        }
        self.shared.ready.notify_one();
        loop {
            if queue.closed || (queue.lines.is_empty() && !queue.writing) {
                break;
            }
            let left = bound.saturating_sub(clock.now());
            if left.is_zero() {
                break;
            }
            queue = self
                .shared
                .progressed
                .wait_timeout(queue, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        let finished = Finished {
            complete: !queue.closed && queue.lines.is_empty() && !queue.writing,
            dropped: queue.dropped,
        };
        drop(queue);
        if finished.dropped > 0 {
            crate::log::diagnostic!("printer_dropped_lines", count = finished.dropped);
        }
        finished
    }
}

/// The printer's thread: writes what is queued until the last lines are written or a write
/// fails.
fn write_all(shared: &Shared, mut writer: impl Write) {
    let mut status_shown = false;
    loop {
        let mut queue = shared.lock();
        while queue.lines.is_empty() && queue.status.is_none() && !queue.finishing {
            queue = shared
                .ready
                .wait(queue)
                .unwrap_or_else(PoisonError::into_inner);
        }
        if queue.lines.is_empty() && queue.status.is_none() && queue.finishing {
            if status_shown {
                // Nothing came after the status: its line is cleared so the prompt starts clean.
                drop(queue);
                let _gone = writer
                    .write_all(CLEAR_LINE.as_bytes())
                    .and_then(|()| writer.flush());
            }
            return;
        }
        let lines: Vec<String> = queue.lines.drain(..).collect();
        let status = queue.status.take();
        queue.writing = true;
        drop(queue);
        let written = write_batch(&mut writer, &lines, status.as_deref(), &mut status_shown);
        let mut queue = shared.lock();
        queue.writing = false;
        if written.is_err() {
            queue.closed = true;
            queue.lines.clear();
            drop(queue);
            shared.progressed.notify_all();
            return;
        }
        drop(queue);
        shared.progressed.notify_all();
    }
}

/// Writes `lines` and then `status`, the status line cleared before a line goes over it.
fn write_batch(
    writer: &mut impl Write,
    lines: &[String],
    status: Option<&str>,
    status_shown: &mut bool,
) -> io::Result<()> {
    let mut text = String::new();
    if *status_shown && (!lines.is_empty() || status.is_some()) {
        text.push_str(CLEAR_LINE);
        *status_shown = false;
    }
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    if let Some(status) = status {
        text.push_str(status);
        *status_shown = true;
    }
    writer.write_all(text.as_bytes())?;
    writer.flush()
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    /// A writer that keeps what it is given.
    #[derive(Clone, Default)]
    struct Kept(Arc<Mutex<Vec<u8>>>);

    impl Write for Kept {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0
                .lock()
                .expect("not poisoned")
                .extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// A writer that never returns: a pipe nobody reads.
    struct Stalled(mpsc::Receiver<()>);

    impl Write for Stalled {
        fn write(&mut self, _bytes: &[u8]) -> io::Result<usize> {
            // Blocks until the test ends and drops the sender.
            let _ended = self.0.recv();
            Err(io::Error::from(io::ErrorKind::BrokenPipe))
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// A writer whose reader is gone.
    struct Closed;

    impl Write for Closed {
        fn write(&mut self, _bytes: &[u8]) -> io::Result<usize> {
            Err(io::Error::from(io::ErrorKind::BrokenPipe))
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    const SHORT: Duration = Duration::from_millis(300);

    #[test]
    fn every_line_is_written_in_order_and_the_status_line_is_cleared() {
        let kept = Kept::default();
        let printer = Printer::start(kept.clone()).expect("a thread");
        printer.line("one".to_owned());
        printer.status("status".to_owned());
        printer.line("two".to_owned());
        let finished = printer.finish(vec!["end".to_owned()], DRAIN);
        assert_eq!(
            finished,
            Finished {
                complete: true,
                dropped: 0
            }
        );
        let text = String::from_utf8(kept.0.lock().expect("not poisoned").clone()).expect("text");
        let without_status = text.replace(CLEAR_LINE, "").replace("status", "");
        assert_eq!(without_status, "one\ntwo\nend\n");
        assert!(!text.ends_with("status"), "{text:?}");
    }

    #[test]
    fn a_stalled_output_drops_and_counts_the_lines_and_the_end_returns_within_its_bound() {
        let (unblock, blocked) = mpsc::channel();
        let printer = Printer::start(Stalled(blocked)).expect("a thread");
        printer.line("first".to_owned());
        let clock = SystemClock::new();
        while !printer.shared.lock().writing && clock.now() < DRAIN {
            thread::sleep(Duration::from_millis(1));
        }
        let started = SystemClock::new();
        for line in 0..CAPACITY + 100 {
            printer.line(format!("line {line}"));
        }
        // The callback never waited for the writer.
        assert!(started.now() < SHORT, "{:?}", started.now());
        // The writer is blocked on the first line; the queue keeps CAPACITY more, the rest are
        // dropped.
        let dropped = printer.dropped();
        assert_eq!(dropped, 100);
        let finishing = SystemClock::new();
        let finished = printer.finish(vec!["end".to_owned()], SHORT);
        let took = finishing.now();
        assert!(!finished.complete);
        assert_eq!(finished.dropped, dropped);
        assert!(took >= SHORT && took < SHORT * 3, "{took:?}");
        drop(unblock);
    }

    #[test]
    fn a_closed_output_ends_the_printer_at_once() {
        let printer = Printer::start(Closed).expect("a thread");
        printer.line("one".to_owned());
        // The writer fails on the first write and stops; later lines are dropped.
        let clock = SystemClock::new();
        while !printer.shared.lock().closed && clock.now() < DRAIN {
            thread::sleep(Duration::from_millis(1));
        }
        printer.line("two".to_owned());
        let finishing = SystemClock::new();
        let finished = printer.finish(vec!["end".to_owned()], DRAIN);
        assert!(finishing.now() < SHORT, "{:?}", finishing.now());
        assert_eq!(
            finished,
            Finished {
                complete: false,
                dropped: 1
            }
        );
    }
}
