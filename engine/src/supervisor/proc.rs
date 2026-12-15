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

//! One engine process of a run: its guard, its streams and what its driver read from them.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, ErrorKind as IoErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::path::Path;
use std::process::ChildStdin;
use std::sync::mpsc::Sender;
use std::time::Duration;

use crate::driver::mlucas::{self, Outcome as RadixOutcome};
use crate::driver::opendcdiag;
use crate::driver::ramtest;
use crate::driver::stream::{Reader, Tail};
use crate::plan::{FftLength, Memory, Span};
use crate::process::{Control, Ending, Flow, Guarded, Launch, Report, Status};
use crate::schedule::Schedule;
use crate::test::Pattern;

use super::Bounds;
use super::event::{ErrorDetail, ErrorKind, EventKind, RunError, Unit};
use super::evidence::Evidence;
use super::judge::{self, Asked, DiagnosticLog, Judgement, WorkerLog};
use super::rounds::Rounds;

/// The most a stream gives per turn: a flooding engine cannot hold the loop.
const BUDGET: usize = 64 << 10;

/// The text kept of an engine's output, for a crash or a hang.
const TAIL: usize = 4 << 10;

/// What an engine process is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Mlucas on a CPU, at the `index`th length of the rotation.
    Mlucas {
        /// The CPU.
        cpu: u32,
        /// The position in the rotation.
        index: usize,
        /// The length.
        length: FftLength,
        /// How long it runs before the rotation.
        slice: Duration,
        /// Its watchdog.
        watchdog: Duration,
    },
    /// OpenDCDiag.
    Diagnostic {
        /// The hard deadline.
        deadline: Duration,
        /// The longest time without a new test entry or result.
        per_test: Duration,
    },
    /// The memory worker.
    Memory {
        /// The longest silence.
        silence: Duration,
    },
}

/// The load pattern of a Core by Core turn: its schedule, and its epoch on both clocks, the
/// machine's monotonic one the guards read and the run's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TurnPattern {
    /// The schedule.
    pub schedule: Schedule,
    /// The epoch on `CLOCK_MONOTONIC` ([`crate::schedule::now`]).
    pub monotonic: Duration,
    /// The epoch on the run's clock.
    pub clock: Duration,
}

impl TurnPattern {
    /// The active clock of a process spawned at `spawned` (both on the run's clock): `now` less
    /// the scheduled idle since its spawn, each idle window counted once. Silence, the
    /// nothing-verified bound and the slice are differences on it, so a pause adds nothing to the
    /// time a worker is allowed.
    #[must_use]
    pub fn active(&self, spawned: Duration, now: Duration) -> Duration {
        let since = |time: Duration| time.saturating_sub(self.clock);
        now.saturating_sub(self.schedule.idle_between(since(spawned), since(now)))
    }
}

/// What the driver reads.
enum Parse {
    Mlucas(Reader<mlucas::Parser>),
    Diagnostic(Box<Reader<opendcdiag::Parser>>),
    Memory(Reader<ramtest::Parser>),
}

/// An engine process and what is known of it.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts of one process: started, killed, report closed, failed"
)]
pub struct Proc {
    role: Role,
    guarded: Guarded,
    stdout: Option<File>,
    stderr: Option<File>,
    stdin: Option<ChildStdin>,
    report: Option<Report>,
    report_closed: bool,
    parse: Parse,
    tail: Tail,
    spawned: Duration,
    ready: bool,
    last_valid: Duration,
    /// When Mlucas last verified a radix set (or became ready).
    last_verified: Duration,
    asked: Option<(Asked, Duration)>,
    killed: bool,
    ending: Option<Ending>,
    verified: u64,
    failed: bool,
    diagnostic: DiagnosticLog,
    worker: WorkerLog,
    /// The memory worker's rounds logged so far.
    rounds: Rounds,
    /// The memory worker's tests of a round, in order, from its `started` line.
    tests: Vec<Pattern>,
    /// Where its raw evidence goes, in the trial mode.
    evidence: Option<Sender<Evidence>>,
    /// The load pattern it runs under.
    pattern: Option<TurnPattern>,
}

/// Raises this process's limit of open files to its hard limit: a run of hundreds of engines
/// holds several descriptors for each.
pub fn raise_file_limit() {
    use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
    let limit = getrlimit(Resource::Nofile);
    if let Err(error) = setrlimit(
        Resource::Nofile,
        Rlimit {
            current: limit.maximum,
            ..limit
        },
    ) {
        tracing::warn!(%error, "the limit of open files could not be raised");
    }
}

/// A child's pipe as a non-blocking file.
fn nonblocking(stream: Option<impl Into<OwnedFd>>) -> io::Result<Option<File>> {
    stream
        .map(|stream| {
            let fd: OwnedFd = stream.into();
            rustix::io::ioctl_fionbio(&fd, true)?;
            Ok(File::from(fd))
        })
        .transpose()
}

impl Proc {
    fn new(
        role: Role,
        mut guarded: Guarded,
        report: Option<Report>,
        parse: Parse,
        now: Duration,
    ) -> io::Result<Self> {
        let stdout = nonblocking(guarded.take_stdout())?;
        let stderr = nonblocking(guarded.take_stderr())?;
        let stdin = guarded.take_stdin();
        Ok(Self {
            role,
            guarded,
            stdout,
            stderr,
            stdin,
            report,
            report_closed: false,
            parse,
            tail: Tail::new(TAIL),
            spawned: now,
            ready: false,
            last_valid: now,
            last_verified: now,
            asked: None,
            killed: false,
            ending: None,
            verified: 0,
            failed: false,
            diagnostic: DiagnosticLog::default(),
            worker: WorkerLog::default(),
            rounds: Rounds::default(),
            tests: Vec::new(),
            evidence: None,
            pattern: None,
        })
    }

    /// The time on its active clock ([`TurnPattern::active`]); the run's clock without a pattern.
    fn active(&self, now: Duration) -> Duration {
        self.pattern
            .map_or(now, |pattern| pattern.active(self.spawned, now))
    }

    /// The idle windows its guard read the engine stopped in, once it has ended.
    pub fn windows(&self) -> Option<(u64, u64)> {
        match self.ending {
            Some(Ending::Outcome(outcome)) => outcome.windows,
            Some(Ending::NotStarted(_) | Ending::GuardFailed) | None => None,
        }
    }

    /// Mlucas on its CPU at its length, reporting on a FIFO in its directory, under the turn's
    /// load pattern if it has one.
    pub fn mlucas(
        guard: &Path,
        lock: &Path,
        directory: &Path,
        program: &Path,
        role: Role,
        pattern: Option<TurnPattern>,
        now: Duration,
    ) -> io::Result<Self> {
        let Role::Mlucas { cpu, length, .. } = role else {
            return Err(io::Error::from(IoErrorKind::InvalidInput));
        };
        let report = Report::create(directory.join("report"))?;
        let arguments: Vec<OsString> = vec![
            "-fft".into(),
            length.kilo.to_string().into(),
            "-iters".into(),
            length.iterations.to_string().into(),
            "-cpu".into(),
            cpu.to_string().into(),
            "-shift".into(),
            "0".into(),
            "-loop".into(),
            "0".into(),
            "-report".into(),
            report.path().as_os_str().to_owned(),
        ];
        let mut launch = Launch::new(guard, lock, directory, program).args(arguments);
        if let Some(pattern) = pattern {
            launch = launch.load_idle(pattern.schedule, pattern.monotonic);
        }
        let guarded = launch.spawn()?;
        let mut proc = Self::new(
            role,
            guarded,
            Some(report),
            Parse::Mlucas(Reader::new(mlucas::Parser)),
            now,
        )?;
        proc.pattern = pattern;
        Ok(proc)
    }

    /// OpenDCDiag on `cpus` for `time`, its YAML log on standard output.
    #[expect(
        clippy::too_many_arguments,
        reason = "each is one fact of the invocation, named at the call"
    )]
    pub fn diagnostic(
        guard: &Path,
        lock: &Path,
        directory: &Path,
        program: &Path,
        cpus: &[u32],
        time: Duration,
        role: Role,
        now: Duration,
    ) -> io::Result<Self> {
        let cpuset: Vec<String> = cpus.iter().map(u32::to_string).collect();
        let arguments = [
            format!("--cpuset={}", cpuset.join(",")),
            "-T".to_owned(),
            format!("{}s", time.as_secs().max(1)),
            "-Y".to_owned(),
            "-o".to_owned(),
            "-".to_owned(),
            "--retest-on-failure=0".to_owned(),
        ];
        let guarded = Launch::new(guard, lock, directory, program)
            .args(arguments)
            .spawn()?;
        Self::new(
            role,
            guarded,
            None,
            Parse::Diagnostic(Box::new(Reader::new(opendcdiag::Parser::new()))),
            now,
        )
    }

    /// The memory worker, its protocol on standard output and its commands on standard input.
    #[expect(
        clippy::too_many_arguments,
        reason = "each is one fact of the invocation, named at the call"
    )]
    pub fn memory(
        guard: &Path,
        lock: &Path,
        directory: &Path,
        memory: &Memory,
        span: &Span,
        seed: u64,
        role: Role,
        now: Duration,
    ) -> io::Result<Self> {
        let tests: Vec<&str> = memory
            .patterns
            .as_slice()
            .iter()
            .map(|pattern| pattern_name(*pattern))
            .collect();
        let mut arguments = vec![
            "--size-mib".to_owned(),
            (memory.size_bytes >> 20).to_string(),
            "--threads".to_owned(),
            memory.threads.to_string(),
            "--tests".to_owned(),
            tests.join(","),
            "--seed".to_owned(),
            seed.to_string(),
        ];
        match span {
            Span::Time(time) | Span::Settle { maximum: time, .. } => {
                arguments.extend(["--secs".to_owned(), time.as_secs().max(1).to_string()]);
            }
            Span::Rounds(rounds) => arguments.extend(["--rounds".to_owned(), rounds.to_string()]),
            // Until stopped: more rounds than any run lasts.
            Span::UntilStopped => arguments.extend(["--rounds".to_owned(), u32::MAX.to_string()]),
        }
        let guarded = Launch::new(guard, lock, directory, &memory.program)
            .args(arguments)
            .spawn()?;
        let limit = match span {
            Span::Rounds(rounds) => Some(u64::from(*rounds)),
            Span::Time(_) | Span::Settle { .. } | Span::UntilStopped => None,
        };
        let mut proc = Self::new(
            role,
            guarded,
            None,
            Parse::Memory(Reader::new(ramtest::Parser)),
            now,
        )?;
        proc.rounds = Rounds::new(limit);
        Ok(proc)
    }

    pub const fn role(&self) -> Role {
        self.role
    }

    pub const fn unit(&self) -> Unit {
        match self.role {
            Role::Mlucas { cpu, .. } => Unit::Cpu(cpu),
            Role::Diagnostic { .. } => Unit::Diagnostic,
            Role::Memory { .. } => Unit::Memory,
        }
    }

    /// Whether the memory worker ended by backing off.
    pub fn backed_off(&self) -> bool {
        self.worker
            .done
            .as_ref()
            .is_some_and(|done| done.reason.is_back_off())
    }

    /// Every descriptor worth waiting on.
    pub fn fds(&self) -> Vec<Option<BorrowedFd<'_>>> {
        vec![
            self.stdout.as_ref().map(AsFd::as_fd),
            self.stderr.as_ref().map(AsFd::as_fd),
            self.report
                .as_ref()
                .filter(|_| !self.report_closed || self.ending.is_some())
                .map(Report::fd),
            Some(self.guarded.status_fd()),
            self.guarded.exit_fd(),
        ]
    }

    /// Whether it has ended and everything it wrote has been read.
    pub fn is_finished(&self) -> bool {
        self.ending.is_some()
            && self.stdout.is_none()
            && self.stderr.is_none()
            && self.report.is_none()
    }

    /// Sends its raw evidence to `evidence` from now on.
    pub fn witness(&mut self, evidence: Option<Sender<Evidence>>) {
        self.evidence = evidence;
    }

    fn testify(&self, evidence: Evidence) {
        if let Some(sender) = &self.evidence {
            let _gone = sender.send(evidence);
        }
    }

    /// The longest silence it is allowed.
    const fn bound(&self) -> Duration {
        match self.role {
            Role::Mlucas { watchdog, .. } => watchdog,
            Role::Diagnostic { per_test, .. } => per_test,
            Role::Memory { silence } => silence,
        }
    }

    /// Its end, once known.
    fn ended(&mut self, ending: Ending, now: Duration) {
        self.ending = Some(ending);
        self.testify(Evidence::Ended {
            unit: self.unit(),
            at: now,
            end: ending.into(),
        });
    }

    /// Reads what came, without blocking: statuses, streams, the guard's end.
    pub fn service(&mut self, now: Duration, events: &mut Vec<EventKind>) -> io::Result<()> {
        for status in self.guarded.read()? {
            if let Status::Switched(phase, since_epoch) = status {
                let (unit, at) = (self.unit(), now);
                self.testify(match phase {
                    crate::schedule::Phase::Idle => Evidence::Idle {
                        unit,
                        at,
                        since_epoch,
                    },
                    crate::schedule::Phase::Load => Evidence::Load {
                        unit,
                        at,
                        since_epoch,
                    },
                });
            }
            if let Status::Ready(pid) = status {
                self.ready = true;
                self.last_valid = self.active(now);
                self.last_verified = self.active(now);
                let fft_kilo = match self.role {
                    Role::Mlucas { length, .. } => Some(length.kilo),
                    Role::Diagnostic { .. } | Role::Memory { .. } => None,
                };
                events.push(EventKind::EngineStarted {
                    unit: self.unit(),
                    pid,
                    fft_kilo,
                });
                self.testify(Evidence::Started {
                    unit: self.unit(),
                    at: now,
                    pid,
                    bound: self.bound(),
                    pattern: self.pattern.map(|pattern| super::evidence::Schedule {
                        load: pattern.schedule.load(),
                        idle: pattern.schedule.idle(),
                        epoch: pattern.clock,
                    }),
                });
            }
        }
        self.read_streams(now, events)?;
        if self.ending.is_none()
            && let Some(ending) = self.guarded.try_end()?
        {
            self.ended(ending, now);
        }
        if self.ending.is_some() {
            if !self.report_closed {
                self.report_closed = true;
                if let Some(report) = &mut self.report {
                    report.engine_ended();
                }
            }
            // The rest of what it wrote, to end of file.
            self.read_streams(now, events)?;
        }
        Ok(())
    }

    fn read_streams(&mut self, now: Duration, events: &mut Vec<EventKind>) -> io::Result<()> {
        let mut bytes = Vec::new();
        let parses_stdout = !matches!(self.parse, Parse::Mlucas(_));
        if read_some(&mut self.stdout, &mut bytes)? || !bytes.is_empty() {
            if parses_stdout {
                self.testify_report(&bytes, now);
                self.feed(&bytes, now, events);
            } else {
                self.tail.push(&bytes);
            }
        }
        bytes.clear();
        read_some(&mut self.stderr, &mut bytes)?;
        self.tail.push(&bytes);
        if let Some(report) = &mut self.report {
            bytes.clear();
            let flow = report.read(&mut bytes, BUDGET)?;
            self.testify_report(&bytes, now);
            self.feed(&bytes, now, events);
            if flow == Flow::Ended {
                self.report = None;
            }
        }
        let ended = self.stdout.is_none();
        if ended {
            self.finish_parse(now, events);
        }
        Ok(())
    }

    fn testify_report(&self, bytes: &[u8], now: Duration) {
        if !bytes.is_empty() {
            self.testify(Evidence::Report {
                unit: self.unit(),
                at: now,
                text: String::from_utf8_lossy(bytes).into_owned(),
            });
        }
    }

    /// The last line of a stream that ended without its newline is counted as cut, never parsed.
    fn finish_parse(&mut self, now: Duration, events: &mut Vec<EventKind>) {
        let mut parsed = Vec::new();
        match &mut self.parse {
            Parse::Mlucas(_) => {}
            Parse::Diagnostic(reader) => {
                reader.finish(|event| parsed.push(Parsed::Diagnostic(event)));
            }
            Parse::Memory(reader) => {
                reader.finish(|event| parsed.push(Parsed::Memory(Box::new(event))));
            }
        }
        for event in parsed {
            self.take(event, now, events);
        }
    }

    fn feed(&mut self, bytes: &[u8], now: Duration, events: &mut Vec<EventKind>) {
        if bytes.is_empty() {
            return;
        }
        let mut parsed = Vec::new();
        match &mut self.parse {
            Parse::Mlucas(reader) => reader.feed(bytes, |event| parsed.push(Parsed::Mlucas(event))),
            Parse::Diagnostic(reader) => {
                reader.feed(bytes, |event| parsed.push(Parsed::Diagnostic(event)));
            }
            Parse::Memory(reader) => {
                reader.feed(bytes, |event| parsed.push(Parsed::Memory(Box::new(event))));
            }
        }
        for event in parsed {
            self.take(event, now, events);
        }
    }

    /// One valid event of the driver: it feeds the watchdog, and may be verified work or an error.
    fn take(&mut self, event: Parsed, now: Duration, events: &mut Vec<EventKind>) {
        self.last_valid = self.active(now);
        let unit = self.unit();
        let error = |kind, detail| {
            EventKind::Error(RunError {
                kind,
                unit,
                detail,
                output: None,
                temperature: None,
                clock_khz: None,
            })
        };
        match event {
            Parsed::Mlucas(event) => {
                if event.is_verified() {
                    self.verified += 1;
                    self.last_verified = self.active(now);
                    events.push(EventKind::Verified { unit });
                }
                if let mlucas::Event::RadixSet {
                    outcome: RadixOutcome::Failed(code),
                    ..
                } = event
                {
                    self.failed = true;
                    let detail = code.map_or(ErrorDetail::None, |code| {
                        ErrorDetail::Code(code.as_str().to_owned())
                    });
                    events.push(error(ErrorKind::WrongResult, detail));
                }
            }
            Parsed::Diagnostic(event) => match event {
                opendcdiag::Event::Result {
                    result: opendcdiag::TestResult::Pass,
                    ..
                } => {
                    self.diagnostic.passed += 1;
                    self.verified += 1;
                    events.push(EventKind::Verified { unit });
                }
                opendcdiag::Event::Failure(failure) => {
                    self.diagnostic.failed = true;
                    events.push(error(
                        ErrorKind::DiagnosticFailure,
                        ErrorDetail::Diagnostic {
                            test: failure.test,
                            cpus: failure.cpus,
                        },
                    ));
                }
                opendcdiag::Event::Exit(exit) => self.diagnostic.exit = Some(exit),
                opendcdiag::Event::TestStarted { .. } | opendcdiag::Event::Result { .. } => {}
            },
            Parsed::Memory(event) => self.take_memory(*event, events),
        }
    }

    /// One valid event of the memory worker.
    fn take_memory(&mut self, event: ramtest::Event, events: &mut Vec<EventKind>) {
        match event {
            ramtest::Event::Progress {
                bytes,
                rate,
                errors,
                system_swap_kib,
                system_swap_total_kib,
                pressure,
                available_kib,
                threads,
                ..
            } => {
                self.verified += 1;
                let position = |test: Option<Pattern>| {
                    test.and_then(|test| self.tests.iter().position(|known| *known == test))
                };
                let slowest = threads
                    .iter()
                    .min_by_key(|thread| (thread.rounds, thread.round, position(thread.test)));
                events.push(EventKind::MemoryProgress {
                    bytes,
                    rate,
                    errors,
                    test: slowest.and_then(|thread| thread.test),
                    round: slowest.map(|thread| thread.round),
                    swap_used_kib: system_swap_kib,
                    swap_total_kib: system_swap_total_kib,
                    pressure,
                    available_kib,
                });
                let counts: Vec<Option<u64>> = threads.iter().map(|thread| thread.rounds).collect();
                if let Some(finished) = self.rounds.progress(&counts, bytes) {
                    events.push(EventKind::MemoryRound {
                        first: finished.first,
                        last: finished.last,
                    });
                }
            }
            ramtest::Event::Error(memory_error) => {
                self.worker.failed = true;
                events.push(EventKind::Error(RunError {
                    kind: ErrorKind::Memory,
                    unit: self.unit(),
                    detail: ErrorDetail::Memory(Box::new(memory_error)),
                    output: None,
                    temperature: None,
                    clock_khz: None,
                }));
            }
            ramtest::Event::Done(done) => {
                if let Some(finished) = self.rounds.done(done.rounds, done.bytes) {
                    events.push(EventKind::MemoryRound {
                        first: finished.first,
                        last: finished.last,
                    });
                }
                self.worker.done = Some(done);
            }
            ramtest::Event::Preparing {
                bytes,
                target_bytes,
                ..
            } => events.push(EventKind::MemoryPreparing {
                bytes,
                target_bytes,
            }),
            ramtest::Event::Started {
                bytes,
                locked_bytes,
                threads,
                tests,
                ..
            } => {
                self.rounds.started(bytes, threads);
                self.tests = tests;
                events.push(EventKind::MemoryTaken {
                    bytes,
                    locked_bytes,
                });
            }
            ramtest::Event::Notice { .. } => {}
        }
    }

    /// Asks it to end, once (a later reason never replaces the first, but a watchdog does).
    pub fn ask(&mut self, why: Asked, now: Duration, bounds: &Bounds) {
        if self.ending.is_some()
            || self
                .asked
                .is_some_and(|(asked, _)| asked == Asked::Stop || asked == Asked::Watchdog)
        {
            return;
        }
        if self.asked.is_some() && why != Asked::Stop {
            return;
        }
        self.asked = Some((why, now));
        self.testify_asked(why, now);
        match self.role {
            Role::Mlucas { .. } | Role::Diagnostic { .. } => {
                super::control(&mut self.guarded, Control::Term(bounds.grace));
            }
            Role::Memory { .. } => {
                let sent = self
                    .stdin
                    .as_mut()
                    .is_some_and(|stdin| stdin.write_all(b"stop\n").is_ok());
                if !sent {
                    self.kill();
                }
            }
        }
    }

    fn kill(&mut self) {
        if !self.killed {
            self.killed = true;
            super::control(&mut self.guarded, Control::Kill);
        }
    }

    fn watchdog(&mut self, now: Duration) {
        if !matches!(self.asked, Some((Asked::Watchdog, _))) {
            self.asked = Some((Asked::Watchdog, now));
            self.testify_asked(Asked::Watchdog, now);
            self.kill();
        }
    }

    fn testify_asked(&self, why: Asked, now: Duration) {
        self.testify(Evidence::Asked {
            unit: self.unit(),
            at: now,
            why: why.into(),
        });
    }

    /// The clock: the startup bound, the watchdog and deadlines, the rotation, the scheduled end,
    /// the worker's stop bound. Under a load pattern the silence, the nothing-verified bound and
    /// the slice are on the active clock, and the startup bound grows by one idle window (the
    /// guard waits for a load window to start its engine). Once a stop was asked the watchdog no
    /// longer makes it a hang: the stop's own bound ends it.
    pub fn watch(&mut self, now: Duration, scheduled_end: bool, bounds: &Bounds) {
        if self.ending.is_some() {
            return;
        }
        let startup = self.pattern.map_or(bounds.startup, |pattern| {
            bounds.startup.saturating_add(pattern.schedule.idle())
        });
        if !self.ready && now.saturating_sub(self.spawned) >= startup {
            match self.guarded.abort() {
                Ok(ending) => self.ended(ending, now),
                Err(error) => tracing::warn!(%error, "a guard could not be ended"),
            }
            return;
        }
        let active = self.active(now);
        let silent = active.saturating_sub(self.last_valid);
        let stopping = matches!(self.asked, Some((Asked::Stop, _)));
        match self.role {
            Role::Mlucas {
                slice, watchdog, ..
            } => {
                if self.ready && !stopping && silent > watchdog {
                    self.watchdog(now);
                } else if self.ready
                    && self.asked.is_none()
                    && active.saturating_sub(self.last_verified) > watchdog
                {
                    // It answers but verifies nothing: ended, never left to run on unbounded.
                    self.asked = Some((Asked::Unverified, now));
                    self.testify_asked(Asked::Unverified, now);
                    self.kill();
                } else if self.verified > 0 && scheduled_end {
                    self.ask(Asked::Scheduled, now, bounds);
                } else if self.verified > 0 && active.saturating_sub(self.spawned) >= slice {
                    self.ask(Asked::Rotation, now, bounds);
                }
            }
            Role::Diagnostic { deadline, per_test } => {
                if self.ready && !stopping && (now >= deadline || silent > per_test) {
                    self.watchdog(now);
                }
            }
            Role::Memory { silence } => {
                if let Some((Asked::Stop, at)) = self.asked
                    && now.saturating_sub(at) > bounds.worker_stop
                {
                    self.kill();
                } else if self.ready && !stopping && silent > silence {
                    self.watchdog(now);
                }
            }
        }
    }

    /// Judges it, once it has finished; the text it left, for an error that is its end.
    pub fn judge(&self) -> (Judgement, Option<String>) {
        let ending = self.ending.unwrap_or(Ending::GuardFailed);
        let asked = self.asked.map(|(asked, _)| asked);
        let judgement = match self.role {
            Role::Mlucas { .. } => judge::mlucas(ending, asked, self.verified > 0, self.failed),
            Role::Diagnostic { .. } => judge::diagnostic(ending, asked, &self.diagnostic),
            Role::Memory { .. } => judge::worker(ending, asked, &self.worker),
        };
        let output = judgement
            .error
            .as_ref()
            .map(|_| String::from_utf8_lossy(&self.tail.contents()).into_owned());
        (judgement, output)
    }
}

/// What a driver parsed.
enum Parsed {
    Mlucas(mlucas::Event),
    Diagnostic(opendcdiag::Event),
    Memory(Box<ramtest::Event>),
}

/// Reads up to [`BUDGET`] bytes without blocking; at end of file the stream is dropped. Whether
/// anything was read.
fn read_some(stream: &mut Option<File>, bytes: &mut Vec<u8>) -> io::Result<bool> {
    let Some(file) = stream else {
        return Ok(false);
    };
    let mut chunk = [0_u8; 8192];
    let mut read_any = false;
    while bytes.len() < BUDGET {
        match file.read(&mut chunk) {
            Ok(0) => {
                *stream = None;
                break;
            }
            Ok(read) => {
                bytes.extend_from_slice(&chunk[..read]);
                read_any = true;
            }
            Err(error) if error.kind() == IoErrorKind::WouldBlock => break,
            Err(error) if error.kind() == IoErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(read_any)
}

/// A pattern's name on the worker's command line.
const fn pattern_name(pattern: Pattern) -> &'static str {
    match pattern {
        Pattern::OwnAddress => "own-address",
        Pattern::MirrorCopy => "mirror-copy",
        Pattern::Random => "random",
        Pattern::Jump => "jump",
        Pattern::BlockSequential => "block-sequential",
        Pattern::MovingInversions => "moving-inversions",
        Pattern::WalkingBits => "walking-bits",
        Pattern::Hold => "hold",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn ms(millis: u64) -> Duration {
        Duration::from_millis(millis)
    }

    #[test]
    fn each_pause_counts_once_on_the_active_clock() {
        // Load from 1 s to 1.6 s on the run's clock, idle to 2 s, load to 2.6 s...
        let pattern = TurnPattern {
            schedule: Schedule::new(ms(600), ms(400)).expect("a schedule"),
            monotonic: Duration::ZERO,
            clock: ms(1_000),
        };
        let spawned = ms(1_000);
        let active = |now| pattern.active(spawned, ms(now));
        assert_eq!(active(1_500), ms(1_500));
        assert_eq!(active(1_800), ms(1_600));
        assert_eq!(active(2_000), ms(1_600));
        // A report 550 ms before, across the pause: 150 ms of silence.
        assert_eq!(active(2_100).saturating_sub(active(1_550)), ms(150));
        // A report 100 ms after the pause adds nothing to the silence allowed after it: 150 ms
        // later is 150 ms of silence, as without a pattern.
        assert_eq!(active(2_250).saturating_sub(active(2_100)), ms(150));
        // A process spawned later counts only the pauses since its spawn.
        let later = pattern.active(ms(2_100), ms(3_100));
        assert_eq!(later, ms(2_700));
    }
}
