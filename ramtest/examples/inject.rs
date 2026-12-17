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

//! The fault injector: runs `cautes-ramtest` one pattern at a time and flips bits of its memory from
//! outside through `/proc/<pid>/mem`, then matches the errors it reports to the flips.
//!
//! `--mode transient` stops the worker every quarter second, flips one bit of one random word and
//! lets it go on; after the last flip it waits until the thread that owns the flipped word has
//! completed two more verification sweeps, so a whole sweep that began after the flip has read it.
//! `--mode stuck` forces one bit of one word every 10 ms until the worker reports it. The flip
//! times, words and bits come from `--seed` alone, so two workers get the same schedule.
//!
//! `cargo run --release -p ramtest --example inject -- --worker target/release/cautes-ramtest
//! --mode transient --tests block-sequential,walking-bits`

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::FileExt;
use std::process::{Child, ChildStdin, Command, ExitCode, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use ramtest::clock::{Clock, SystemClock};
use rustix::process::{Pid, Signal, kill_process};
use serde_json::Value;

/// Between two transient flips.
const FLIP_EVERY: Duration = Duration::from_millis(250);
/// Between two forcings of a stuck bit.
const STUCK_EVERY: Duration = Duration::from_millis(10);
/// The longest wait for a stuck bit to be reported, for `started`, and for the sweeps after the
/// last flip.
const PATIENCE: Duration = Duration::from_secs(120);
/// The fewest trials per pattern that give a rate.
const MIN_TRIALS: usize = 50;
/// Detailed errors asked of the worker, above any planned number of flips (the spike's 400).
const DETAILS: &str = "400";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Transient,
    Stuck,
}

#[derive(Debug)]
struct Args {
    worker: String,
    mode: Mode,
    tests: Vec<String>,
    size_mib: String,
    threads: String,
    flips: usize,
    seed: u64,
}

fn parse() -> Result<Args, String> {
    let mut args = Args {
        worker: "target/release/cautes-ramtest".to_owned(),
        mode: Mode::Transient,
        tests: Vec::new(),
        size_mib: "2048".to_owned(),
        threads: "8".to_owned(),
        flips: 100,
        seed: 1,
    };
    let mut given = std::env::args().skip(1);
    while let Some(flag) = given.next() {
        let value = given.next().ok_or(format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--worker" => args.worker = value,
            "--mode" => {
                args.mode = match value.as_str() {
                    "transient" => Mode::Transient,
                    "stuck" => Mode::Stuck,
                    _ => return Err(format!("--mode: transient or stuck, not {value}")),
                };
            }
            "--tests" => args.tests = value.split(',').map(str::to_owned).collect(),
            "--size-mib" => args.size_mib = value,
            "--threads" => args.threads = value,
            "--flips" => args.flips = value.parse().map_err(|_| format!("--flips {value}"))?,
            "--seed" => args.seed = value.parse().map_err(|_| format!("--seed {value}"))?,
            _ => return Err(format!("unknown option {flag}")),
        }
    }
    if args.tests.is_empty() {
        return Err("--tests names the patterns, one run each".to_owned());
    }
    Ok(args)
}

/// The schedule: a reproducible stream (xorshift64*).
struct Schedule(u64);

impl Schedule {
    fn new(seed: u64, test: usize) -> Self {
        Self((seed ^ (test as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)) | 1)
    }

    fn next(&mut self) -> u64 {
        let mut state = self.0;
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        self.0 = state;
        state.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// A word of the mapping, as an offset in words, and a bit.
    fn target(&mut self, words: u64) -> (u64, u32) {
        let word = self.next() % words;
        let bit = u32::try_from(self.next() % 64).unwrap_or(0);
        (word, bit)
    }
}

fn hex(value: &Value) -> Option<u64> {
    u64::from_str_radix(value.as_str()?.strip_prefix("0x")?, 16).ok()
}

/// One flip: the address of the word and the bit.
#[derive(Clone, Copy, Debug)]
struct Flip {
    address: u64,
    bit: u32,
}

impl Flip {
    /// Whether the `error` line `event` reports this flip: the word or the copy it was copied
    /// from, and the bit.
    fn matches(&self, event: &Value) -> bool {
        let at = hex(&event["address"]) == Some(self.address)
            || hex(&event["source"]) == Some(self.address);
        at && hex(&event["difference"]) == Some(1 << self.bit)
    }
}

/// What `started` says: the mapping and each thread's part of it.
struct Mapping {
    start: u64,
    end: u64,
    parts: Vec<(u64, u64)>,
}

impl Mapping {
    fn words(&self) -> u64 {
        (self.end - self.start) / 8
    }
}

/// A running worker: its process, its input held open, its lines, and what they said.
struct Worker {
    child: Child,
    stdin: Option<ChildStdin>,
    pid: Pid,
    lines: Receiver<Value>,
    mem: File,
    errors: Vec<Value>,
    sweeps: Vec<u64>,
    /// `progress` lines received so far.
    progress: u64,
    done: Option<Value>,
    clock: SystemClock,
}

impl Worker {
    fn start(args: &Args, test: &str) -> Result<Self, String> {
        let mut child = Command::new(&args.worker)
            .args([
                "--tests",
                test,
                "--size-mib",
                &args.size_mib,
                "--threads",
                &args.threads,
            ])
            .args([
                "--secs",
                "100000",
                "--error-details",
                DETAILS,
                "--max-errors",
                DETAILS,
            ])
            .args(["--seed", &args.seed.to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|error| format!("{}: {error}", args.worker))?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        let (sender, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(value) = serde_json::from_str::<Value>(&line)
                    && sender.send(value).is_err()
                {
                    break;
                }
            }
        });
        let pid = Pid::from_child(&child);
        // The parent may write its child's memory under the default Yama scope.
        let mem = OpenOptions::new()
            .read(true)
            .write(true)
            .open(format!("/proc/{}/mem", pid.as_raw_nonzero()))
            .map_err(|error| format!("/proc/{}/mem: {error}", pid.as_raw_nonzero()))?;
        let stdin = child.stdin.take();
        Ok(Self {
            child,
            stdin,
            pid,
            lines,
            mem,
            errors: Vec::new(),
            sweeps: Vec::new(),
            progress: 0,
            done: None,
            clock: SystemClock::new(),
        })
    }

    /// Takes the lines that arrived, waiting up to `wait` for the first; whether one came.
    fn pump(&mut self, wait: Duration) -> bool {
        let first = match self.lines.recv_timeout(wait) {
            Ok(line) => line,
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return false,
        };
        self.take(first);
        while let Ok(line) = self.lines.try_recv() {
            self.take(line);
        }
        true
    }

    /// Takes the lines that arrive until `until` on the clock, or until `done`.
    fn pump_until(&mut self, until: Duration) {
        loop {
            let now = self.clock.now();
            if now >= until || self.done.is_some() {
                return;
            }
            self.pump(until.saturating_sub(now));
        }
    }

    fn take(&mut self, line: Value) {
        match line["event"].as_str() {
            Some("error") => self.errors.push(line),
            Some("progress") => {
                self.progress += 1;
                // A line without a count for every thread leaves no count at all.
                self.sweeps = line["threads"]
                    .as_array()
                    .and_then(|threads| {
                        threads
                            .iter()
                            .map(|thread| thread["sweeps"].as_u64())
                            .collect()
                    })
                    .unwrap_or_default();
            }
            Some("done") => self.done = Some(line),
            _ => {}
        }
    }

    /// Waits for `started`: the mapping and each thread's part.
    fn started(&mut self) -> Result<Mapping, String> {
        let deadline = self.clock.now() + PATIENCE;
        while self.clock.now() < deadline {
            let Ok(line) = self.lines.recv_timeout(Duration::from_millis(100)) else {
                continue;
            };
            if line["event"] == "started" {
                let start = hex(&line["mapping"]["start"]).ok_or("no mapping")?;
                let end = hex(&line["mapping"]["end"]).ok_or("no mapping")?;
                let parts = line["thread_ranges"]
                    .as_array()
                    .ok_or("no thread_ranges")?
                    .iter()
                    .map(|range| Some((hex(&range["start"])?, hex(&range["end"])?)))
                    .collect::<Option<_>>()
                    .ok_or("a malformed thread_ranges entry")?;
                return Ok(Mapping { start, end, parts });
            }
            self.take(line);
            if self.done.is_some() {
                return Err("the worker ended before started".to_owned());
            }
        }
        Err("no started line".to_owned())
    }

    /// Stops the worker, changes the word at `address` with `change`, and lets it go on.
    fn poke(&self, address: u64, change: impl FnOnce(u64) -> u64) -> Result<(), String> {
        kill_process(self.pid, Signal::STOP).map_err(|error| format!("SIGSTOP: {error}"))?;
        // SIGSTOP is asynchronous: write only once every thread has stopped.
        let stopped = self.wait_stopped();
        if let Err(message) = stopped {
            let _continued = kill_process(self.pid, Signal::CONT);
            return Err(message);
        }
        let mut bytes = [0u8; 8];
        let poked = self.mem.read_exact_at(&mut bytes, address).and_then(|()| {
            let word = change(u64::from_ne_bytes(bytes));
            self.mem.write_all_at(&word.to_ne_bytes(), address)
        });
        kill_process(self.pid, Signal::CONT).map_err(|error| format!("SIGCONT: {error}"))?;
        poked.map_err(|error| format!("/proc/pid/mem at {address:#x}: {error}"))
    }

    /// Waits until every thread of the worker is in the stopped state.
    fn wait_stopped(&self) -> Result<(), String> {
        let tasks = format!("/proc/{}/task", self.pid.as_raw_nonzero());
        let deadline = self.clock.now() + Duration::from_secs(1);
        while self.clock.now() < deadline {
            let all = fs::read_dir(&tasks)
                .map_err(|error| format!("{tasks}: {error}"))?
                .filter_map(Result::ok)
                .all(|task| {
                    fs::read_to_string(task.path().join("stat")).is_ok_and(|stat| {
                        // The state follows the command name, which may hold a ')'.
                        stat.rsplit_once(") ")
                            .is_some_and(|(_, rest)| rest.starts_with(['T', 't']))
                    })
                });
            if all {
                return Ok(());
            }
            thread::sleep(Duration::from_micros(200));
        }
        Err("the worker did not stop within a second".to_owned())
    }

    /// Sends `stop`, waits for `done` and the exit; the `done` line.
    fn finish(mut self) -> Result<(Value, Vec<Value>), String> {
        if let Some(stdin) = self.stdin.as_mut() {
            let _sent = writeln!(stdin, "stop");
        }
        let deadline = self.clock.now() + PATIENCE;
        while self.done.is_none() && self.clock.now() < deadline {
            self.pump(Duration::from_millis(100));
        }
        let _status = self.child.wait();
        let done = self.done.take().ok_or("no done line")?;
        Ok((done, std::mem::take(&mut self.errors)))
    }
}

/// What one run gave.
struct Outcome {
    trials: usize,
    detected: usize,
    unmatched: usize,
}

fn transient(args: &Args, test: &str, index: usize) -> Result<Outcome, String> {
    let mut worker = Worker::start(args, test)?;
    let mapping = worker.started()?;
    let mut schedule = Schedule::new(args.seed, index);
    let mut flips = Vec::with_capacity(args.flips);
    // The flips are due at fixed times from the start of the tests, the same for every worker.
    let first = worker.clock.now();
    for due in
        (1..=args.flips).map(|flip| first + FLIP_EVERY * u32::try_from(flip).unwrap_or(u32::MAX))
    {
        worker.pump_until(due);
        if worker.done.is_some() {
            return Err(format!(
                "the run ended after {} of {} flips: {}",
                flips.len(),
                args.flips,
                worker
                    .done
                    .as_ref()
                    .map_or(Value::Null, |done| done["reason"].clone())
            ));
        }
        let (word, bit) = schedule.target(mapping.words());
        let flip = Flip {
            address: mapping.start + word * 8,
            bit,
        };
        worker.poke(flip.address, |value| value ^ (1 << bit))?;
        flips.push(flip);
    }
    // The last flip's word is read by its own thread: its sweep count, from the first progress
    // line sent after the flip, must rise by two, so a whole sweep that began after it has ended.
    let at_flip = worker.progress;
    let last = flips.last().ok_or("no flip")?;
    let owner = mapping
        .parts
        .iter()
        .position(|&(from, to)| (from..to).contains(&last.address))
        .ok_or("the flipped word is in no thread's part")?;
    let deadline = worker.clock.now() + PATIENCE;
    let mut target = None;
    let mut verified = false;
    while !verified && worker.clock.now() < deadline {
        worker.pump(Duration::from_millis(100));
        if worker.done.is_some() {
            return Err("the worker ended before the last flip was verified".to_owned());
        }
        if worker.progress == at_flip {
            continue;
        }
        let sweeps = *worker
            .sweeps
            .get(owner)
            .ok_or("a progress line without the sweeps of every thread")?;
        verified = sweeps >= *target.get_or_insert(sweeps + 2);
    }
    if !verified {
        return Err("the last flip was not verified in time".to_owned());
    }
    let (done, errors) = worker.finish()?;
    check_done(&done, &errors)?;
    let detected = flips
        .iter()
        .filter(|flip| errors.iter().any(|error| flip.matches(error)))
        .count();
    let unmatched = errors
        .iter()
        .filter(|error| !flips.iter().any(|flip| flip.matches(error)))
        .count();
    Ok(Outcome {
        trials: flips.len(),
        detected,
        unmatched,
    })
}

fn stuck(args: &Args, test: &str, index: usize) -> Result<Outcome, String> {
    let mut worker = Worker::start(args, test)?;
    let mapping = worker.started()?;
    let mut schedule = Schedule::new(args.seed, index);
    let mut flips = Vec::new();
    let mut detected = 0;
    for _ in 0..args.flips {
        let (word, bit) = schedule.target(mapping.words());
        let force_one = schedule.next() & 1 == 1;
        let flip = Flip {
            address: mapping.start + word * 8,
            bit,
        };
        flips.push(flip);
        let deadline = worker.clock.now() + PATIENCE;
        while worker.clock.now() < deadline {
            worker.poke(flip.address, |value| {
                if force_one {
                    value | (1 << bit)
                } else {
                    value & !(1 << bit)
                }
            })?;
            worker.pump(STUCK_EVERY);
            if worker.done.is_some() {
                return Err("the worker ended during a stuck bit".to_owned());
            }
            if worker.errors.iter().any(|error| flip.matches(error)) {
                detected += 1;
                break;
            }
        }
    }
    let (done, errors) = worker.finish()?;
    check_done(&done, &errors)?;
    let unmatched = errors
        .iter()
        .filter(|error| !flips.iter().any(|flip| flip.matches(error)))
        .count();
    Ok(Outcome {
        trials: flips.len(),
        detected,
        unmatched,
    })
}

/// A rate needs every error detailed.
fn check_done(done: &Value, errors: &[Value]) -> Result<(), String> {
    let counted = done["errors"].as_u64().ok_or("done without errors")?;
    if counted > errors.len() as u64 {
        return Err(format!(
            "done counts {counted} errors, {} were detailed",
            errors.len()
        ));
    }
    Ok(())
}

fn main() -> ExitCode {
    let args = match parse() {
        Ok(args) => args,
        Err(message) => {
            let _written = writeln!(io::stderr(), "inject: {message}");
            return ExitCode::from(2);
        }
    };
    let mut out = io::stdout();
    let mut failed = false;
    for (index, test) in args.tests.iter().enumerate() {
        let outcome = match args.mode {
            Mode::Transient => transient(&args, test, index),
            Mode::Stuck => stuck(&args, test, index),
        };
        match outcome {
            Ok(outcome) => {
                let rate = outcome.detected * 1000 / outcome.trials.max(1);
                let _written = writeln!(
                    out,
                    "{test}: {} of {} detected ({}.{} %), {} errors matching no flip",
                    outcome.detected,
                    outcome.trials,
                    rate / 10,
                    rate % 10,
                    outcome.unmatched
                );
                if outcome.unmatched > 0
                    || match args.mode {
                        Mode::Transient => outcome.trials < MIN_TRIALS,
                        Mode::Stuck => outcome.detected < outcome.trials,
                    }
                {
                    failed = true;
                }
            }
            Err(message) => {
                let _written = writeln!(out, "{test}: campaign failed: {message}");
                failed = true;
            }
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
