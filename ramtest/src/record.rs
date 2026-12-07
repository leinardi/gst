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

//! The state a run shares between its threads, the error record, and the context a pattern test
//! runs in.

use std::hint::black_box;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
#[cfg(any(test, feature = "test-util"))]
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use crate::clock::Clock;
use crate::output::Output;
use crate::protocol::{Event, Reread};

/// A test was interrupted because the run is stopping.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stopped;

/// One wrong word: where, what was expected, what was read, and what a second read gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ErrorRecord {
    /// The test that found it.
    pub test: &'static str,
    /// The thread that found it.
    pub thread: usize,
    /// The round of that thread.
    pub round: u64,
    /// The virtual address of the wrong word.
    pub address: usize,
    /// For a copy test, the address the word was copied from.
    pub source: Option<usize>,
    /// The value the word should hold.
    pub expected: u64,
    /// The value read.
    pub actual: u64,
    /// The value of a second read of the same word, right after the first.
    pub reread: u64,
}

impl ErrorRecord {
    /// The bits that differ.
    #[must_use]
    pub fn difference(&self) -> u64 {
        self.expected ^ self.actual
    }

    /// What the second read says: the same wrong value, the right one, or another.
    #[must_use]
    pub fn reread_kind(&self) -> Reread {
        if self.reread == self.actual {
            Reread::Same
        } else if self.reread == self.expected {
            Reread::Correct
        } else {
            Reread::Other
        }
    }
}

/// Where one worker thread is: its test, its round, how many verification sweeps and rounds it
/// has completed, for the `progress` line.
#[derive(Debug, Default)]
pub struct ThreadState {
    /// The index in [`crate::patterns::TESTS`] of the running test, plus one; 0 before the first.
    test: AtomicUsize,
    round: AtomicU64,
    sweeps: AtomicU64,
    completed: AtomicU64,
}

impl ThreadState {
    /// The running test, as its index in [`crate::patterns::TESTS`], and the round.
    pub fn begin(&self, test: usize, round: u64) {
        self.round.store(round, Ordering::Relaxed);
        self.test.store(test + 1, Ordering::Relaxed);
    }

    /// The index in [`crate::patterns::TESTS`] of the running test, if one has begun.
    #[must_use]
    pub fn test(&self) -> Option<usize> {
        self.test.load(Ordering::Relaxed).checked_sub(1)
    }

    /// The round of the running test.
    #[must_use]
    pub fn round(&self) -> u64 {
        self.round.load(Ordering::Relaxed)
    }

    /// Verification sweeps over all of the thread's words completed so far.
    #[must_use]
    pub fn sweeps(&self) -> u64 {
        self.sweeps.load(Ordering::Acquire)
    }

    /// Counts the thread's rounds completed so far: released after the words of those rounds
    /// were counted, so a reader that reads this first and the words after never sees fewer words
    /// than the rounds moved.
    pub fn complete_rounds(&self, rounds: u64) {
        self.completed.store(rounds, Ordering::Release);
    }

    /// The rounds the thread has completed.
    #[must_use]
    pub fn completed_rounds(&self) -> u64 {
        self.completed.load(Ordering::Acquire)
    }
}

/// Called in every `progress` report between reading the threads' completed rounds and the
/// bytes moved (tests that let a round end there).
#[cfg(any(test, feature = "test-util"))]
pub type ReportHook = dyn Fn() + Send + Sync;

/// A checkpoint hook for tests that drive a whole run: called with the thread and the words
/// about to be verified.
#[cfg(any(test, feature = "test-util"))]
pub type RunHook = dyn Fn(usize, &mut [u64]) + Send + Sync;

/// What the threads of a run share: the stop flag, the counters, the error records and the
/// output.
pub struct Shared {
    stop: AtomicBool,
    words_done: AtomicU64,
    errors: AtomicU64,
    bit_histogram: [AtomicU64; 64],
    threads: Vec<ThreadState>,
    /// The detailed errors, kept for the tests that check them; the run only writes them.
    #[cfg(any(test, feature = "test-util"))]
    records: Mutex<Vec<ErrorRecord>>,
    #[cfg(any(test, feature = "test-util"))]
    hook: Option<Box<RunHook>>,
    #[cfg(any(test, feature = "test-util"))]
    report_hook: Option<Box<ReportHook>>,
    /// Errors beyond this many are counted but neither written nor kept.
    detail_limit: u64,
    clock: Box<dyn Clock>,
    output: Output,
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Shared")
            .field("stop", &self.stop)
            .field("errors", &self.errors)
            .field("detail_limit", &self.detail_limit)
            .finish_non_exhaustive()
    }
}

impl Shared {
    /// The state of a new run of `threads` threads that writes its events to `output` and details
    /// the first `detail_limit` errors.
    #[must_use]
    pub fn new(threads: usize, detail_limit: u64, clock: Box<dyn Clock>, output: Output) -> Self {
        Self {
            stop: AtomicBool::new(false),
            words_done: AtomicU64::new(0),
            errors: AtomicU64::new(0),
            bit_histogram: [const { AtomicU64::new(0) }; 64],
            threads: (0..threads).map(|_| ThreadState::default()).collect(),
            #[cfg(any(test, feature = "test-util"))]
            records: Mutex::new(Vec::new()),
            #[cfg(any(test, feature = "test-util"))]
            hook: None,
            #[cfg(any(test, feature = "test-util"))]
            report_hook: None,
            detail_limit,
            clock,
            output,
        }
    }

    /// Calls `hook` at every checkpoint of every thread, for tests that flip bits in a whole run.
    #[cfg(any(test, feature = "test-util"))]
    #[must_use]
    pub fn with_hook(mut self, hook: Box<RunHook>) -> Self {
        self.hook = Some(hook);
        self
    }

    /// Sets the checkpoint hook and the report hook, those given (tests).
    #[cfg(any(test, feature = "test-util"))]
    #[must_use]
    pub fn with_hooks(
        mut self,
        hook: Option<Box<RunHook>>,
        report: Option<Box<ReportHook>>,
    ) -> Self {
        if hook.is_some() {
            self.hook = hook;
        }
        if report.is_some() {
            self.report_hook = report;
        }
        self
    }

    /// Runs the report hook, if a test set one.
    pub fn between_report_reads(&self) {
        #[cfg(any(test, feature = "test-util"))]
        if let Some(hook) = &self.report_hook {
            hook();
        }
    }

    /// Asks every thread to leave at its next check.
    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::Release);
    }

    /// Whether the run is stopping.
    #[must_use]
    pub fn stopping(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    /// The clock of the run.
    #[must_use]
    pub fn clock(&self) -> &dyn Clock {
        &*self.clock
    }

    /// The output of the run.
    #[must_use]
    pub fn output(&self) -> &Output {
        &self.output
    }

    /// The state of each worker thread.
    #[must_use]
    pub fn threads(&self) -> &[ThreadState] {
        &self.threads
    }

    /// Bytes written or read by all threads so far.
    #[must_use]
    pub fn bytes_done(&self) -> u64 {
        self.words_done.load(Ordering::Relaxed) * 8
    }

    /// Wrong words found so far.
    #[must_use]
    pub fn errors(&self) -> u64 {
        self.errors.load(Ordering::Relaxed)
    }

    /// Wrong words written in detail so far.
    #[must_use]
    pub fn detailed_errors(&self) -> u64 {
        self.errors().min(self.detail_limit)
    }

    /// For each of the 64 bit positions, how many wrong words had it wrong.
    #[must_use]
    pub fn bit_histogram(&self) -> [u64; 64] {
        std::array::from_fn(|bit| self.bit_histogram[bit].load(Ordering::Relaxed))
    }

    /// The records of the detailed errors, in the order they were found.
    #[cfg(any(test, feature = "test-util"))]
    #[must_use]
    pub fn records(&self) -> Vec<ErrorRecord> {
        self.records
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn add_words(&self, words: usize) {
        self.words_done.fetch_add(words as u64, Ordering::Relaxed);
    }

    /// Counts one wrong word and, while under the detail limit, writes it.
    fn error(&self, record: &ErrorRecord) {
        let number = self.errors.fetch_add(1, Ordering::Relaxed);
        let difference = record.difference();
        for (bit, count) in self.bit_histogram.iter().enumerate() {
            if difference >> bit & 1 == 1 {
                count.fetch_add(1, Ordering::Relaxed);
            }
        }
        if number >= self.detail_limit {
            return;
        }
        self.output.emit(&Event::error(record, self.clock.now()));
        #[cfg(any(test, feature = "test-util"))]
        self.records
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(record.clone());
    }
}

/// Lets a unit test change the memory between a write and its verification.
#[cfg(any(test, feature = "test-util"))]
pub type Hook<'hook> = dyn FnMut(&mut [u64]) + 'hook;

/// What one test on one thread needs: where to report, and the parameters of this round.
pub struct Ctx<'run> {
    shared: &'run Shared,
    /// The thread running the test.
    pub thread: usize,
    /// The name of the test.
    pub test: &'static str,
    /// The round of this thread; tests use it to rotate through their patterns.
    pub round: u64,
    /// The seed of this test in this round.
    pub seed: u64,
    /// How long the hold test leaves the memory alone before reading it back.
    pub hold: Duration,
    /// Called at every checkpoint with the words that will be verified next.
    #[cfg(any(test, feature = "test-util"))]
    pub hook: Option<&'run mut Hook<'run>>,
    /// Called at the end of every chunk, before the stop flag is checked.
    #[cfg(any(test, feature = "test-util"))]
    pub chunk_hook: Option<&'run dyn Fn()>,
}

impl<'run> Ctx<'run> {
    /// The context of `test` on `thread` in `round`.
    #[must_use]
    pub fn new(
        shared: &'run Shared,
        thread: usize,
        test: &'static str,
        round: u64,
        seed: u64,
        hold: Duration,
    ) -> Self {
        Self {
            shared,
            thread,
            test,
            round,
            seed,
            hold,
            #[cfg(any(test, feature = "test-util"))]
            hook: None,
            #[cfg(any(test, feature = "test-util"))]
            chunk_hook: None,
        }
    }

    /// Marks the point between writing `live` and reading it back.
    ///
    /// # Errors
    ///
    /// [`Stopped`] when the run is stopping.
    #[inline(never)]
    pub fn checkpoint(&mut self, live: &mut [u64]) -> Result<(), Stopped> {
        // The verification reads with volatile loads anyway; this keeps the compiler from
        // assuming anything about the words across the checkpoint.
        black_box(&mut *live);
        #[cfg(any(test, feature = "test-util"))]
        if let Some(hook) = self.hook.as_mut() {
            hook(live);
        } else if let Some(hook) = self.shared.hook.as_ref() {
            hook(self.thread, live);
        }
        self.check()
    }

    /// Sleeps in slices of at most 50 ms, leaving early when the run is stopping.
    ///
    /// # Errors
    ///
    /// [`Stopped`] when the run is stopping.
    pub fn wait(&self, duration: Duration) -> Result<(), Stopped> {
        const SLICE: Duration = Duration::from_millis(50);
        let clock = self.shared.clock();
        let end = clock.now() + duration;
        loop {
            self.check()?;
            let now = clock.now();
            if now >= end {
                return Ok(());
            }
            clock.sleep(SLICE.min(end.saturating_sub(now)));
        }
    }

    /// Counts `words` written or read, a chunk of a pass, and checks the stop flag.
    ///
    /// # Errors
    ///
    /// [`Stopped`] when the run is stopping.
    pub fn done(&mut self, words: usize) -> Result<(), Stopped> {
        self.shared.add_words(words);
        #[cfg(any(test, feature = "test-util"))]
        if let Some(hook) = self.chunk_hook {
            hook();
        }
        self.check()
    }

    /// Counts one completed verification sweep over all of the thread's words.
    pub fn sweep(&self) {
        if let Some(state) = self.shared.threads.get(self.thread) {
            state.sweeps.fetch_add(1, Ordering::Release);
        }
    }

    fn check(&self) -> Result<(), Stopped> {
        if self.shared.stopping() {
            Err(Stopped)
        } else {
            Ok(())
        }
    }

    /// Reports the wrong word `word`, read as `actual` where `expected` was due; `source` is the
    /// word it was copied from, for a copy test.
    #[cold]
    pub fn mismatch(&self, word: &u64, source: Option<&u64>, expected: u64, actual: u64) {
        let reread = crate::patterns::load(word);
        self.shared.error(&ErrorRecord {
            test: self.test,
            thread: self.thread,
            round: self.round,
            address: std::ptr::from_ref(word).addr(),
            source: source.map(|source| std::ptr::from_ref(source).addr()),
            expected,
            actual,
            reread,
        });
    }
}
