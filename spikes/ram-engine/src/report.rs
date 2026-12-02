// Spike tool, not part of the application. GPL-3.0-or-later.
//! Shared state of a run and the JSON events written to stdout, one per line.

use std::hint::black_box;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use std::{ptr, thread};

/// A JSON string literal.
pub fn quoted(text: &str) -> String {
    let mut literal = String::with_capacity(text.len() + 2);
    literal.push('"');
    for character in text.chars() {
        match character {
            '"' | '\\' => literal.extend(['\\', character]),
            control if control.is_control() => literal.push(' '),
            other => literal.push(other),
        }
    }
    literal.push('"');
    literal
}

/// A test was interrupted because the run is stopping.
#[derive(Debug)]
pub struct Stopped;

#[derive(Clone, Debug)]
pub struct ErrorRecord {
    pub test: String,
    pub address: usize,
    pub expected: u64,
    pub actual: u64,
}

pub struct Shared {
    stop: AtomicBool,
    words_done: AtomicU64,
    errors: AtomicU64,
    flipped_bits: [AtomicU64; 64],
    records: Mutex<Vec<ErrorRecord>>,
    started: Instant,
    /// Errors beyond this many are counted but neither printed nor kept.
    detail_limit: u64,
    quiet: bool,
}

impl Shared {
    pub fn new(detail_limit: u64) -> Self {
        Self::with_output(detail_limit, false)
    }

    fn with_output(detail_limit: u64, quiet: bool) -> Self {
        Self {
            stop: AtomicBool::new(false),
            words_done: AtomicU64::new(0),
            errors: AtomicU64::new(0),
            flipped_bits: [const { AtomicU64::new(0) }; 64],
            records: Mutex::new(Vec::new()),
            started: Instant::now(),
            detail_limit,
            quiet,
        }
    }

    #[cfg(test)]
    pub fn silent() -> Self {
        Self::with_output(u64::MAX, true)
    }

    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    pub fn seconds(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    pub fn bytes_done(&self) -> u64 {
        self.words_done.load(Ordering::Relaxed) * 8
    }

    pub fn errors(&self) -> u64 {
        self.errors.load(Ordering::Relaxed)
    }

    /// Bit positions that differed, with how often, for positions seen at least once.
    pub fn flipped_bits(&self) -> Vec<(usize, u64)> {
        let counts = self
            .flipped_bits
            .iter()
            .map(|count| count.load(Ordering::Relaxed));
        counts.enumerate().filter(|&(_, count)| count > 0).collect()
    }

    #[cfg(test)]
    pub fn records(&self) -> Vec<ErrorRecord> {
        self.records.lock().expect("records lock poisoned").clone()
    }

    pub fn emit(&self, line: &str) {
        if !self.quiet {
            println!("{line}");
        }
    }

    pub fn add_words(&self, words: usize) {
        self.words_done.fetch_add(words as u64, Ordering::Relaxed);
    }

    /// Reports that one thread finished one test over its part of the memory.
    pub fn test_done(&self, thread: usize, test: &str, round: u64, took: Duration, words: u64) {
        self.emit(&format!(
            r#"{{"event":"test","secs":{:.3},"thread":{},"test":{},"round":{},"took":{:.3},"gib":{:.3}}}"#,
            self.seconds(),
            thread,
            quoted(test),
            round,
            took.as_secs_f64(),
            (words * 8) as f64 / (1u64 << 30) as f64,
        ));
    }

    /// Records one wrong word. `reread` says what a second read of the same word gave.
    pub fn error(&self, thread: usize, record: ErrorRecord, reread: &str) {
        let number = self.errors.fetch_add(1, Ordering::Relaxed);
        let difference = record.expected ^ record.actual;
        for (bit, count) in self.flipped_bits.iter().enumerate() {
            if difference >> bit & 1 == 1 {
                count.fetch_add(1, Ordering::Relaxed);
            }
        }
        if number >= self.detail_limit {
            return;
        }
        self.emit(&format!(
            concat!(
                r#"{{"event":"error","secs":{:.3},"thread":{},"test":{},"address":"{:#x}","#,
                r#""expected":"{:#018x}","actual":"{:#018x}","xor":"{:#018x}","reread":"{}"}}"#
            ),
            self.seconds(),
            thread,
            quoted(&record.test),
            record.address,
            record.expected,
            record.actual,
            difference,
            reread,
        ));
        self.records
            .lock()
            .expect("records lock poisoned")
            .push(record);
    }
}

/// Lets a unit test change the memory between a write and its verification.
#[cfg(test)]
pub type Hook<'a> = dyn FnMut(&mut [u64]) + 'a;

/// What one test on one thread needs: where to report, and the parameters of this round.
pub struct Ctx<'a> {
    pub shared: &'a Shared,
    pub thread: usize,
    pub test: &'static str,
    /// Counts the rounds over all tests; tests use it to rotate through their patterns.
    pub round: u64,
    pub seed: u64,
    /// How long the hold test leaves the memory alone before reading it back.
    pub hold: Duration,
    /// Words written or read by this test so far.
    pub words: u64,
    /// Called at every checkpoint with the words that will be verified next.
    #[cfg(test)]
    pub hook: Option<&'a mut Hook<'a>>,
}

impl<'a> Ctx<'a> {
    pub fn new(
        shared: &'a Shared,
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
            words: 0,
            #[cfg(test)]
            hook: None,
        }
    }
}

impl Ctx<'_> {
    /// Marks the point between writing `live` and reading it back.
    ///
    /// The compiler knows what was just written and could answer the verification without
    /// reading memory; passing the slice through an opaque call makes it read again.
    ///
    /// # Errors
    ///
    /// Returns `Stopped` when the run is stopping.
    #[inline(never)]
    pub fn checkpoint(&mut self, live: &mut [u64]) -> Result<(), Stopped> {
        black_box(&mut *live);
        #[cfg(test)]
        if let Some(hook) = self.hook.as_mut() {
            hook(live);
        }
        if self.shared.stopping() {
            Err(Stopped)
        } else {
            Ok(())
        }
    }

    /// Sleeps, waking early when the run is stopping.
    ///
    /// # Errors
    ///
    /// Returns `Stopped` when the run is stopping.
    pub fn wait(&self, duration: Duration) -> Result<(), Stopped> {
        let end = Instant::now() + duration;
        while Instant::now() < end {
            if self.shared.stopping() {
                return Err(Stopped);
            }
            thread::sleep(Duration::from_millis(50).min(end - Instant::now()));
        }
        Ok(())
    }

    pub fn done(&mut self, words: usize) {
        self.words += words as u64;
        self.shared.add_words(words);
    }

    #[cold]
    pub fn mismatch(&self, word: &u64, expected: u64, actual: u64) {
        // SAFETY: `word` is a valid reference; the volatile read only forces a second load.
        let again = unsafe { ptr::read_volatile(word) };
        let reread = match again {
            value if value == actual => "same",
            value if value == expected => "correct",
            _ => "other",
        };
        let record = ErrorRecord {
            test: self.test.to_owned(),
            address: ptr::from_ref(word) as usize,
            expected,
            actual,
        };
        self.shared.error(self.thread, record, reread);
    }
}
