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

//! `fake-engine`: a scripted stand-in for Mlucas, OpenDCDiag and `cautes-ramtest`, for the tests of
//! the supervisor. Built only with the `test-util` feature, never installed.
//!
//! `fake-engine [--fake-driver mlucas|opendcdiag|ramtest] [--fake-script <script>] [<engine
//! arguments>...]`
//!
//! Without `--fake-driver` the driver comes from the program's name (`mlucas-*`, `opendcdiag`,
//! `cautes-ramtest`, as a link in a fake libexec directory); without `--fake-script`, from
//! `CAUTES_FAKE_SCRIPT`. As Mlucas it writes its reports to the file after `-report`; as OpenDCDiag,
//! its YAML log to standard output; as the worker, protocol lines to standard output, and it reads
//! `stop` on standard input. The valid lines are the recorded fixtures of
//! `engine/tests/testdata/engines/`.
//!
//! The scripts, for every driver unless noted:
//!
//! - `pass`: a whole passing run, exit 0.
//! - `run`: valid progress every 100 ms until stopped (SIGTERM, or `stop` for the worker, which
//!   then ends with `done` `stopped` and exit 0).
//! - `fail`: a failing run, exit 1.
//! - `exit`: some valid progress, then exit 1 with no failure and no end.
//! - `exit-2`: a whole passing run, then exit 2 (for the worker: a valid `done`, then exit 2).
//! - `crash`: some valid progress, then death by SIGSEGV.
//! - `hang`: silent until killed; ignores `stop`.
//! - `ignore-stop`: valid progress every 100 ms; SIGTERM and `stop` change nothing.
//! - `verify-then-hang`: valid progress every 100 ms three times, then silent until killed;
//!   SIGTERM and `stop` change nothing.
//! - `garbage`: lines no parser knows, exit 0.
//! - `flood`: valid progress as fast as it can until stopped.
//! - `chatter`: hung but chattering: after the preamble, a malformed line every 10 ms, forever.
//! - `fork`: starts a silent child in its process group and one in a group of its own, names
//!   their pids on standard error (`child <pid>`, `detached <pid>`), then passes and exits 0.
//! - `fifo-late` (Mlucas): opens its report two seconds late, then passes.
//! - `fifo-never` (Mlucas): never opens its report, exit 0.
//! - `fail-at-exit`: valid progress, then a failure written just before exit 1.
//! - `all-skipped` (OpenDCDiag): every test skipped, exit 0.
//! - `done-then-kill` (worker): a valid `done` `complete`, then death by SIGKILL.
//! - `swap` (worker): an error, then `done` `swap`, exit 1.
//! - `fail-then-ignore-stop` (Mlucas, worker): a failure, then valid progress every 100 ms while
//!   SIGTERM and `stop` change nothing.
//! - `skip-only` (Mlucas): a skipped radix set every 100 ms for ever, never verified work.
//! - `back-off` (worker): progress, then `done` `swap` without an error, exit 3.
//! - `rounds-jump` (worker): progress with one round completed, then a line claiming 10^12
//!   rounds (more than its bytes allow), then valid progress every 100 ms until stopped.
//! - `prepare` (worker): a `preparing` line every 100 ms until `stop`, then `done` `stopped`.
//!
//! A command line it does not understand, or a script that does not fit the driver, exits 64; a
//! failure of the fake itself (a reader that is gone, a report it cannot open, Mlucas without
//! `-report`) exits 70 with the error on standard error. No script uses either status.

use std::env;
use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use rustix::process::{self, Signal};
use serde_json::json;

const MLUCAS_PASS: &str = include_str!("../../tests/testdata/engines/mlucas-pass.jsonl");
const MLUCAS_FAIL: &str = include_str!("../../tests/testdata/engines/mlucas-failed-carry.jsonl");
const OPENDCDIAG_PASS: &str = include_str!("../../tests/testdata/engines/opendcdiag-pass.log");
const OPENDCDIAG_FAIL: &str = include_str!("../../tests/testdata/engines/opendcdiag-fail.log");
const OPENDCDIAG_SKIP: &str = include_str!("../../tests/testdata/engines/opendcdiag-skip.log");
/// A radix set Mlucas skipped: valid, never verified work.
const MLUCAS_SKIPPED: &str = r#"{"type":"radix_set","pass":0,"number":"M1327099","fft_k":64,"radix_set":2,"radices":[64,32,16],"iters":1000,"status":"skipped","error":null,"max_err":null,"seconds":0.0}"#;
const GARBAGE: &str = include_str!("../../tests/testdata/engines/garbage.txt");

/// The exit code of a command line the fake does not understand.
const USAGE: u8 = 64;

/// The exit code of the fake's own failure, such as a write to a reader that is gone.
const INTERNAL: u8 = 70;

/// The pause between two lines of a script that paces itself.
const PACE: Duration = Duration::from_millis(100);

/// The pause between two malformed lines of `chatter`.
const CHATTER: Duration = Duration::from_millis(10);

/// The engine the fake stands in for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Driver {
    Mlucas,
    OpenDcDiag,
    Ramtest,
}

impl Driver {
    fn parse(name: &str) -> Option<Self> {
        match name {
            "mlucas" => Some(Self::Mlucas),
            "opendcdiag" => Some(Self::OpenDcDiag),
            "ramtest" => Some(Self::Ramtest),
            _ => None,
        }
    }

    /// The driver a program name stands for.
    fn of_program(program: &Path) -> Option<Self> {
        let name = program.file_name()?.to_str()?;
        if name.starts_with("mlucas") {
            Some(Self::Mlucas)
        } else if name == "opendcdiag" {
            Some(Self::OpenDcDiag)
        } else if name == "cautes-ramtest" {
            Some(Self::Ramtest)
        } else {
            None
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Mlucas => "mlucas",
            Self::OpenDcDiag => "opendcdiag",
            Self::Ramtest => "ramtest",
        }
    }
}

/// What the fake does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Script {
    Pass,
    Run,
    Fail,
    Exit,
    Exit2,
    Crash,
    Hang,
    IgnoreStop,
    Garbage,
    Flood,
    Chatter,
    Fork,
    FifoLate,
    FifoNever,
    FailAtExit,
    AllSkipped,
    DoneThenKill,
    Swap,
    FailThenIgnoreStop,
    SkipOnly,
    BackOff,
    Prepare,
    RoundsJump,
    VerifyThenHang,
}

impl Script {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "pass" => Self::Pass,
            "run" => Self::Run,
            "fail" => Self::Fail,
            "exit" => Self::Exit,
            "exit-2" => Self::Exit2,
            "crash" => Self::Crash,
            "hang" => Self::Hang,
            "ignore-stop" => Self::IgnoreStop,
            "garbage" => Self::Garbage,
            "flood" => Self::Flood,
            "chatter" => Self::Chatter,
            "fork" => Self::Fork,
            "fifo-late" => Self::FifoLate,
            "fifo-never" => Self::FifoNever,
            "fail-at-exit" => Self::FailAtExit,
            "all-skipped" => Self::AllSkipped,
            "done-then-kill" => Self::DoneThenKill,
            "swap" => Self::Swap,
            "fail-then-ignore-stop" => Self::FailThenIgnoreStop,
            "skip-only" => Self::SkipOnly,
            "back-off" => Self::BackOff,
            "prepare" => Self::Prepare,
            "rounds-jump" => Self::RoundsJump,
            "verify-then-hang" => Self::VerifyThenHang,
            _ => return None,
        })
    }

    /// Whether the script makes sense for the driver.
    const fn fits(self, driver: Driver) -> bool {
        match self {
            Self::FifoLate | Self::FifoNever | Self::SkipOnly => matches!(driver, Driver::Mlucas),
            Self::AllSkipped => matches!(driver, Driver::OpenDcDiag),
            Self::DoneThenKill | Self::Swap | Self::BackOff | Self::Prepare | Self::RoundsJump => {
                matches!(driver, Driver::Ramtest)
            }
            Self::FailThenIgnoreStop => !matches!(driver, Driver::OpenDcDiag),
            Self::Pass
            | Self::Run
            | Self::Fail
            | Self::Exit
            | Self::Exit2
            | Self::Crash
            | Self::Hang
            | Self::IgnoreStop
            | Self::Garbage
            | Self::Flood
            | Self::Chatter
            | Self::Fork
            | Self::FailAtExit
            | Self::VerifyThenHang => true,
        }
    }
}

/// Removes `--name value` from the arguments, returning the value.
fn take_option(arguments: &mut Vec<OsString>, name: &str) -> Option<String> {
    let at = arguments.iter().position(|argument| argument == name)?;
    arguments.remove(at);
    (at < arguments.len())
        .then(|| arguments.remove(at))
        .and_then(|value| value.into_string().ok())
}

fn main() -> ExitCode {
    let mut arguments: Vec<OsString> = env::args_os().collect();
    if arguments.is_empty() {
        return ExitCode::from(USAGE);
    }
    let program = PathBuf::from(arguments.remove(0));
    let driver = take_option(&mut arguments, "--fake-driver")
        .map_or_else(|| Driver::of_program(&program), |name| Driver::parse(&name));
    let script = take_option(&mut arguments, "--fake-script")
        .or_else(|| env::var("CAUTES_FAKE_SCRIPT").ok())
        .and_then(|name| Script::parse(&name));
    let report = arguments
        .iter()
        .position(|argument| argument == "-report")
        .and_then(|at| arguments.get(at + 1))
        .map(PathBuf::from);
    let (Some(driver), Some(script)) = (driver, script) else {
        return complain("a driver and a script are needed");
    };
    if !script.fits(driver) {
        return complain("this script does not fit this driver");
    }
    let mut fake = Fake::new(driver, report);
    match fake.run(script, &program) {
        Ok(code) => ExitCode::from(code),
        // The fake's own failure (a reader gone, a report that cannot be opened): a status no
        // script uses, so it never passes for a scripted end.
        Err(error) => {
            let _ignored = writeln!(io::stderr().lock(), "fake-engine: {error}");
            ExitCode::from(INTERNAL)
        }
    }
}

fn complain(message: &str) -> ExitCode {
    let _ignored = writeln!(io::stderr().lock(), "fake-engine: {message}");
    ExitCode::from(USAGE)
}

/// The fake engine at work.
struct Fake {
    driver: Driver,
    report: Option<PathBuf>,
    /// The report file, once Mlucas has opened it.
    opened: Option<File>,
    /// Set by the worker's `stop` (or the end of its standard input).
    stop: Arc<AtomicBool>,
    /// Whether the preamble was written.
    begun: bool,
    /// The worker's completed rounds, in its `progress` lines.
    rounds: u64,
}

impl Fake {
    fn new(driver: Driver, report: Option<PathBuf>) -> Self {
        Self {
            driver,
            report,
            opened: None,
            stop: Arc::new(AtomicBool::new(false)),
            begun: false,
            rounds: 0,
        }
    }

    fn run(&mut self, script: Script, program: &Path) -> io::Result<u8> {
        if self.driver == Driver::Ramtest
            && !matches!(script, Script::Hang | Script::IgnoreStop | Script::Chatter)
        {
            self.listen();
        }
        match script {
            Script::Pass => {
                self.pass()?;
                Ok(0)
            }
            Script::Run => self.progress_until_stopped(PACE),
            Script::Flood => self.progress_until_stopped(Duration::ZERO),
            Script::Fail => {
                self.fail()?;
                Ok(1)
            }
            Script::Exit => {
                self.progress(3)?;
                Ok(1)
            }
            Script::Exit2 => {
                self.pass()?;
                Ok(2)
            }
            Script::Crash => {
                self.progress(2)?;
                // The first SIGSEGV reaches std's handler, which puts back the default; the second
                // ends the process.
                // No core dump for a crash on purpose.
                let limit = process::getrlimit(process::Resource::Core);
                process::setrlimit(
                    process::Resource::Core,
                    process::Rlimit {
                        current: Some(0),
                        ..limit
                    },
                )?;
                let me = process::getpid();
                process::kill_process(me, Signal::SEGV)?;
                process::kill_process(me, Signal::SEGV)?;
                forever()
            }
            Script::Hang => forever(),
            Script::FailThenIgnoreStop => {
                self.progress(1)?;
                self.failure_line()?;
                self.ignore_stops()
            }
            Script::IgnoreStop => self.ignore_stops(),
            Script::VerifyThenHang => self.verify_then_hang(),
            Script::BackOff => self.back_off(),
            Script::Prepare => self.prepare_until_stopped(),
            Script::RoundsJump => self.rounds_jump(),
            Script::SkipOnly => loop {
                self.write_line(MLUCAS_SKIPPED)?;
                thread::sleep(PACE);
            },
            Script::Garbage => {
                self.write(GARBAGE)?;
                Ok(0)
            }
            Script::Chatter => {
                self.begin()?;
                for count in 0_u64.. {
                    self.write(&format!("chatter {count} {{\"type\":\n"))?;
                    thread::sleep(CHATTER);
                }
                Ok(1)
            }
            Script::Fork => {
                self.fork(program)?;
                self.pass()?;
                Ok(0)
            }
            Script::FifoLate => {
                thread::sleep(Duration::from_secs(2));
                self.pass()?;
                Ok(0)
            }
            Script::FifoNever => Ok(0),
            Script::FailAtExit => {
                self.progress(3)?;
                thread::sleep(PACE);
                self.fail_last()?;
                Ok(1)
            }
            Script::AllSkipped => {
                self.write(OPENDCDIAG_SKIP)?;
                Ok(0)
            }
            Script::DoneThenKill => {
                self.pass()?;
                process::kill_process(process::getpid(), Signal::KILL)?;
                forever()
            }
            Script::Swap => {
                self.begin()?;
                self.write_line(&memory_error())?;
                self.write_line(&done("swap", 1, 0))?;
                Ok(1)
            }
        }
    }

    /// Three units of valid progress 100 ms apart, then silence for ever, with SIGTERM caught and
    /// `stop` never read.
    fn verify_then_hang(&mut self) -> io::Result<u8> {
        signal_hook::flag::register(
            signal_hook::consts::SIGTERM,
            Arc::new(AtomicBool::new(false)),
        )?;
        for _ in 0..3 {
            self.progress(1)?;
            thread::sleep(PACE);
        }
        forever()
    }

    /// Valid progress every 100 ms for ever, with SIGTERM caught and `stop` never read.
    fn ignore_stops(&mut self) -> io::Result<u8> {
        signal_hook::flag::register(
            signal_hook::consts::SIGTERM,
            Arc::new(AtomicBool::new(false)),
        )?;
        loop {
            self.progress(1)?;
            thread::sleep(PACE);
        }
    }

    /// The worker reporting one round, then 10^12 that its bytes cannot hold, then valid progress
    /// until stopped.
    fn rounds_jump(&mut self) -> io::Result<u8> {
        self.rounds = 1;
        self.progress(1)?;
        self.write_line(&json!({"event": "progress", "seconds": 1.5, "bytes": 134_217_728, "rate": 67_108_864, "errors": 0, "swap_kib": 0, "system_swap_kib": 0, "swap_in_kib": 0, "pressure": 0.0, "available_kib": 8_388_608, "huge_pages_kib": 0, "threads": [{"test": "own-address", "round": 0, "sweeps": 1, "rounds": 1_000_000_000_000_u64}], "version": 1}).to_string())?;
        self.progress_until_stopped(PACE)
    }

    /// The worker backing off: progress, then `done` `swap` without an error, status 3.
    fn back_off(&mut self) -> io::Result<u8> {
        self.progress(1)?;
        self.write_line(&done("swap", 0, 0))?;
        Ok(3)
    }

    /// The worker taking its memory, a `preparing` line every 100 ms, until stopped.
    fn prepare_until_stopped(&mut self) -> io::Result<u8> {
        for step in 0_u64.. {
            if self.stop.load(Ordering::Acquire) {
                self.write_line(&done("stopped", 0, 0))?;
                return Ok(0);
            }
            self.write_line(&json!({"event": "preparing", "seconds": 0.1, "phase": "fill", "bytes": (step * 1_048_576).min(67_108_864), "target_bytes": 67_108_864, "locked_bytes": 0, "paused": null, "version": 1}).to_string())?;
            thread::sleep(PACE);
        }
        Ok(0)
    }

    /// One failure, with no end after it: Mlucas's `failed` line, the worker's `error`.
    fn failure_line(&mut self) -> io::Result<()> {
        match self.driver {
            Driver::Mlucas => {
                let failed = MLUCAS_FAIL
                    .lines()
                    .find(|line| line.contains("\"failed\""))
                    .unwrap_or_default();
                self.write_line(failed)
            }
            Driver::OpenDcDiag | Driver::Ramtest => self.write_line(&memory_error()),
        }
    }

    /// The worker's command reader: `stop` or the end of standard input sets the stop.
    fn listen(&self) {
        let stop = Arc::clone(&self.stop);
        thread::spawn(move || {
            let stdin = io::stdin();
            for line in stdin.lock().lines() {
                match line {
                    Ok(line) if line.trim() == "stop" => break,
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            stop.store(true, Ordering::Release);
        });
    }

    /// Valid progress every `pace` until stopped: the worker ends with `done` `stopped`; the
    /// others run until a signal ends them.
    fn progress_until_stopped(&mut self, pace: Duration) -> io::Result<u8> {
        loop {
            if self.stop.load(Ordering::Acquire) {
                self.write_line(&done("stopped", 0, 0))?;
                return Ok(0);
            }
            self.progress(1)?;
            if !pace.is_zero() {
                thread::sleep(pace);
            }
        }
    }

    /// The preamble, once: OpenDCDiag's header, the worker's `preparing` and `started`.
    fn begin(&mut self) -> io::Result<()> {
        if self.begun {
            return Ok(());
        }
        self.begun = true;
        match self.driver {
            Driver::Mlucas => Ok(()),
            Driver::OpenDcDiag => {
                let header = OPENDCDIAG_PASS
                    .split_inclusive('\n')
                    .take_while(|line| !line.starts_with("- test:"));
                self.write(&header.collect::<String>())
            }
            Driver::Ramtest => {
                self.write_line(&json!({"event": "preparing", "seconds": 0.0, "phase": "fill", "bytes": 0, "target_bytes": 67_108_864, "locked_bytes": 0, "paused": null, "version": 1}).to_string())?;
                self.write_line(&json!({"event": "started", "seconds": 0.5, "bytes": 67_108_864, "threads": 1, "tests": ["own-address"], "seed": 42, "mapping": {"start": "0x7f0000000000", "end": "0x7f0004000000"}, "thread_ranges": [{"start": "0x7f0000000000", "end": "0x7f0004000000"}], "locked_bytes": 0, "lock_limit_bytes": 8_388_608, "huge_pages_advised": true, "oom_score_adj": 1000, "pressure": "available", "baseline_stall_percent": 0.0, "baseline_swap_kib": 0, "baseline_swap_in_kib_per_sec": 0, "version": 1}).to_string())
            }
        }
    }

    /// `count` units of valid progress after the preamble: a passed radix set, a passed test, a
    /// `progress` line.
    fn progress(&mut self, count: usize) -> io::Result<()> {
        self.begin()?;
        for _ in 0..count {
            match self.driver {
                Driver::Mlucas => self.write(first_line(MLUCAS_PASS))?,
                Driver::OpenDcDiag => self.write(&first_entry(OPENDCDIAG_PASS))?,
                Driver::Ramtest => self.write_line(&json!({"event": "progress", "seconds": 1.0, "bytes": 67_108_864, "rate": 67_108_864, "errors": 0, "swap_kib": 0, "system_swap_kib": 0, "swap_in_kib": 0, "pressure": 0.0, "available_kib": 8_388_608, "huge_pages_kib": 0, "threads": [{"test": "own-address", "round": 0, "sweeps": 1, "rounds": self.rounds}], "version": 1}).to_string())?,
            }
        }
        Ok(())
    }

    /// A whole passing run.
    fn pass(&mut self) -> io::Result<()> {
        match self.driver {
            Driver::Mlucas => self.write(MLUCAS_PASS),
            Driver::OpenDcDiag => self.write(OPENDCDIAG_PASS),
            Driver::Ramtest => {
                self.progress(1)?;
                self.write_line(&done("complete", 0, 1))
            }
        }
    }

    /// A whole failing run.
    fn fail(&mut self) -> io::Result<()> {
        match self.driver {
            Driver::Mlucas => self.write(MLUCAS_FAIL),
            Driver::OpenDcDiag => self.write(OPENDCDIAG_FAIL),
            Driver::Ramtest => {
                self.begin()?;
                self.write_line(&memory_error())?;
                self.write_line(&done("complete", 1, 1))
            }
        }
    }

    /// A failure as the very last thing written.
    fn fail_last(&mut self) -> io::Result<()> {
        match self.driver {
            Driver::Mlucas => {
                let failed = MLUCAS_FAIL
                    .lines()
                    .find(|line| line.contains("\"failed\""))
                    .unwrap_or_default();
                self.write_line(failed)
            }
            Driver::OpenDcDiag => {
                // OpenDCDiag's failure is its whole log: the header written by the progress
                // already, so the failing entries and the exit follow.
                let tail = OPENDCDIAG_FAIL
                    .split_once("\ntests:\n")
                    .map_or(OPENDCDIAG_FAIL, |(_, tail)| tail);
                self.write(tail)
            }
            Driver::Ramtest => {
                self.write_line(&memory_error())?;
                self.write_line(&done("complete", 1, 1))
            }
        }
    }

    /// Starts two silent copies of itself: one in its process group, one in a group of its own.
    fn fork(&self, program: &Path) -> io::Result<()> {
        let me = env::current_exe().unwrap_or_else(|_unknown| program.to_path_buf());
        let mut stderr = io::stderr().lock();
        for (name, own_group) in [("child", false), ("detached", true)] {
            let mut command = Command::new(&me);
            command
                .args(["--fake-driver", self.driver.name(), "--fake-script", "hang"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            if own_group {
                std::os::unix::process::CommandExt::process_group(&mut command, 0);
            }
            let child = command.spawn()?;
            writeln!(stderr, "{name} {}", child.id())?;
        }
        Ok(())
    }

    fn write_line(&mut self, line: &str) -> io::Result<()> {
        self.write(&format!("{line}\n"))
    }

    /// Writes to the report (Mlucas, opened at the first write) or standard output.
    fn write(&mut self, text: &str) -> io::Result<()> {
        if self.driver == Driver::Mlucas {
            if self.opened.is_none()
                && let Some(report) = &self.report
            {
                self.opened = Some(
                    OpenOptions::new()
                        .write(true)
                        .create(true)
                        .truncate(true)
                        .open(report)?,
                );
            }
            return match &mut self.opened {
                Some(file) => file.write_all(text.as_bytes()),
                None => Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "Mlucas has no -report",
                )),
            };
        }
        let mut stdout = io::stdout().lock();
        stdout.write_all(text.as_bytes())?;
        stdout.flush()
    }
}

/// The first line of a fixture, with its newline.
fn first_line(text: &str) -> &str {
    text.split_inclusive('\n').next().unwrap_or_default()
}

/// The first test entry of an OpenDCDiag log.
fn first_entry(log: &str) -> String {
    log.split_inclusive('\n')
        .skip_while(|line| !line.starts_with("- test:"))
        .enumerate()
        .take_while(|(index, line)| {
            *index == 0 || !(line.starts_with("- test:") || line.starts_with("exit:"))
        })
        .map(|(_, line)| line)
        .collect()
}

/// A worker `error` line.
fn memory_error() -> String {
    json!({"event": "error", "seconds": 0.75, "test": "own-address", "thread": 0, "round": 0, "address": "0x7f0000001000", "source": null, "expected": "0x00007f0000001000", "actual": "0x00007f0000001001", "difference": "0x0000000000000001", "reread": "0x00007f0000001001", "reread_kind": "same", "version": 1}).to_string()
}

/// A worker `done` line.
fn done(reason: &str, errors: u64, rounds: u64) -> String {
    let histogram: Vec<[u64; 2]> = if errors > 0 {
        vec![[0, errors]]
    } else {
        Vec::new()
    };
    json!({"event": "done", "seconds": 1.0, "huge_pages_kib": 0, "reason": reason, "errors": errors, "detailed_errors": errors, "bit_histogram": histogram, "rounds": rounds, "bytes": 134_217_728, "notices": 0, "version": 1}).to_string()
}

/// Sleeps until a signal ends the process.
fn forever() -> ! {
    loop {
        thread::sleep(Duration::from_secs(3600));
    }
}
