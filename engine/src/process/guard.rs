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

//! `cautes-engine-guard`: the process between the supervisor and one engine
//! (docs/architecture.md, "Starting and ending processes").
//!
//! `cautes-engine-guard --owner <pid> --lock <file> --control <fifo> --status <fifo> [--load-idle
//! <load ms> <idle ms> <epoch ns>] -- <program> [<argument>...]`
//!
//! In this order it asks for SIGHUP when its parent dies, catches SIGTERM and SIGHUP (a caught
//! handler, unlike an ignored signal, is reset by `exec`) and unblocks both, becomes a child
//! subreaper, opens its two channels, takes its shared lease on the engines lock, checks that its
//! parent is still the owner, and only then starts the engine in its own process group, with the
//! lease's descriptor inherited. It ends the engine when asked, when the owner goes away, or not
//! at all; whatever ends it, the guard then kills and reaps every process left in its group and
//! every one that was reparented to it, releases its lease, and writes the engine's outcome.
//!
//! With `--load-idle`, the engine runs under a load pattern (docs/architecture.md, "Load pattern"): the guard starts
//! it only inside a load window of the schedule that begins at the epoch (on `CLOCK_MONOTONIC`),
//! stops it in every idle window and lets it run again in every load window.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, ExitStatus};
use std::thread;
use std::time::Duration;

use machine::time::{Clock, SystemClock};
use nix::sys::signal::{SigSet, SigmaskHow, Signal as Blocked, pthread_sigmask};
use rustix::fs::{self as rfs, FlockOperation, Mode, OFlags};
use rustix::io::Errno;
use rustix::process::{self, Pid, PidfdFlags, Signal, WaitId, WaitIdOptions};

use super::protocol::{self, Cause, Control, Exit, Failure, Outcome, Status};
use super::switcher::{self, Pattern, Switcher, Target};
use super::tree::{self, Entry};
use crate::schedule::Schedule;

/// The exit code of a command line the guard does not understand.
const USAGE: u8 = 2;

/// How long the final sweep waits between two passes over `/proc`.
const SWEEP_PAUSE: Duration = Duration::from_millis(5);

/// The guard's command line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandLine {
    owner: i32,
    lock: PathBuf,
    control: PathBuf,
    status: PathBuf,
    pattern: Option<Pattern>,
    program: PathBuf,
    arguments: Vec<OsString>,
    hooks: Hooks,
}

/// Test-only points where a guard can be made to misbehave (the `test-util` feature).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Hooks {
    /// Wait for this file to exist before taking the lease.
    pause_before_lease: Option<PathBuf>,
    /// Kill itself with SIGKILL once the engine runs, before `ready`.
    die_after_spawn: bool,
    /// How its switching misbehaves under a load pattern.
    switching: switcher::Hooks,
}

/// What is wrong with a command line.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CommandLineError {
    /// An option the guard does not know.
    #[error("unknown option {0:?}")]
    Unknown(OsString),
    /// An option without its value, or a value that does not parse.
    #[error("{0} needs a valid value")]
    Value(&'static str),
    /// A required option is missing.
    #[error("{0} is required")]
    Missing(&'static str),
}

impl CommandLine {
    /// Parses the arguments after the program name.
    ///
    /// # Errors
    ///
    /// An unknown option, a missing or invalid value, or no program after `--`.
    pub fn parse(arguments: impl IntoIterator<Item = OsString>) -> Result<Self, CommandLineError> {
        let mut arguments = arguments.into_iter();
        let mut owner = None;
        let (mut lock, mut control, mut status) = (None, None, None);
        let mut pattern = None;
        #[cfg_attr(
            not(feature = "test-util"),
            expect(unused_mut, reason = "only the test-only hooks are set after this")
        )]
        let mut hooks = Hooks::default();
        loop {
            let Some(option) = arguments.next() else {
                return Err(CommandLineError::Missing("--"));
            };
            let Some(name) = option.to_str() else {
                return Err(CommandLineError::Unknown(option));
            };
            match name {
                "--" => break,
                "--owner" => {
                    let value = arguments.next().and_then(|value| value.into_string().ok());
                    owner = Some(
                        value
                            .and_then(|value| value.parse::<i32>().ok())
                            .filter(|pid| *pid > 0)
                            .ok_or(CommandLineError::Value("--owner"))?,
                    );
                }
                "--lock" => lock = Some(path(arguments.next(), "--lock")?),
                "--control" => control = Some(path(arguments.next(), "--control")?),
                "--status" => status = Some(path(arguments.next(), "--status")?),
                "--load-idle" => {
                    let mut number = || {
                        arguments
                            .next()
                            .and_then(|value| value.into_string().ok())
                            .and_then(|value| value.parse::<u64>().ok())
                            .ok_or(CommandLineError::Value("--load-idle"))
                    };
                    let (load, idle, epoch) = (number()?, number()?, number()?);
                    let schedule =
                        Schedule::new(Duration::from_millis(load), Duration::from_millis(idle))
                            .map_err(|_out_of_bounds| CommandLineError::Value("--load-idle"))?;
                    pattern = Some(Pattern {
                        schedule,
                        epoch: Duration::from_nanos(epoch),
                    });
                }
                #[cfg(feature = "test-util")]
                "--test-pause-before-lease" => {
                    hooks.pause_before_lease =
                        Some(path(arguments.next(), "--test-pause-before-lease")?);
                }
                #[cfg(feature = "test-util")]
                "--test-die-after-spawn" => hooks.die_after_spawn = true,
                #[cfg(feature = "test-util")]
                "--test-skip-resume" => {
                    hooks.switching.skip_resume =
                        Some(path(arguments.next(), "--test-skip-resume")?);
                }
                #[cfg(feature = "test-util")]
                "--test-fail-stop" => hooks.switching.fail_stop = true,
                #[cfg(feature = "test-util")]
                "--test-delay" => {
                    let millis = arguments
                        .next()
                        .and_then(|value| value.into_string().ok())
                        .and_then(|value| value.parse::<u64>().ok())
                        .ok_or(CommandLineError::Value("--test-delay"))?;
                    hooks.switching.delay = Some(Duration::from_millis(millis));
                }
                #[cfg(feature = "test-util")]
                "--test-late-stop" => hooks.switching.late_stop = true,
                #[cfg(feature = "test-util")]
                "--test-withhold-switch-lines" => hooks.switching.withhold_lines = true,
                _ => return Err(CommandLineError::Unknown(option)),
            }
        }
        let program = path(arguments.next(), "--")?;
        Ok(Self {
            owner: owner.ok_or(CommandLineError::Missing("--owner"))?,
            lock: lock.ok_or(CommandLineError::Missing("--lock"))?,
            control: control.ok_or(CommandLineError::Missing("--control"))?,
            status: status.ok_or(CommandLineError::Missing("--status"))?,
            pattern,
            program,
            arguments: arguments.collect(),
            hooks,
        })
    }
}

fn path(value: Option<OsString>, option: &'static str) -> Result<PathBuf, CommandLineError> {
    value
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .ok_or(CommandLineError::Value(option))
}

/// The guard's `main`: `arguments` is the whole command line, program name first.
#[must_use = "the exit code is the guard's report to the supervisor"]
pub fn main(arguments: impl IntoIterator<Item = OsString>) -> ExitCode {
    let arguments = match CommandLine::parse(arguments.into_iter().skip(1)) {
        Ok(arguments) => arguments,
        Err(error) => {
            complain(&error);
            return ExitCode::from(USAGE);
        }
    };
    match run(&arguments, &SystemClock::new()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            complain(&error);
            ExitCode::FAILURE
        }
    }
}

/// One line on standard error, which the guard shares with its engine: the supervisor keeps its
/// tail.
fn complain(error: &dyn std::error::Error) {
    let _ignored = writeln!(io::stderr().lock(), "cautes-engine-guard: {error}");
}

/// Runs the guard to the end.
fn run(arguments: &CommandLine, clock: &dyn Clock) -> io::Result<()> {
    process::set_parent_process_death_signal(Some(Signal::HUP))?;
    let signals = Signals::catch()?;
    let mut mask = SigSet::empty();
    mask.add(Blocked::SIGTERM);
    mask.add(Blocked::SIGHUP);
    pthread_sigmask(SigmaskHow::SIG_UNBLOCK, Some(&mask), None).map_err(io::Error::from)?;
    process::set_child_subreaper(Some(process::getpid()))?;
    let mut control = Channel::open(&arguments.control)?;
    let Some(mut status) = StatusWriter::open(&arguments.status)? else {
        // No reader: the owner is already gone.
        return Ok(());
    };
    if let Some(file) = &arguments.hooks.pause_before_lease {
        while !file.exists() {
            thread::sleep(SWEEP_PAUSE);
        }
    }
    let lease = match take_lease(&arguments.lock) {
        Ok(lease) => lease,
        Err(error) => {
            status.send(Status::Failed(Failure::Lease(errno(&error))));
            return Err(error);
        }
    };
    if process::getppid() != Pid::from_raw(arguments.owner) {
        status.send(Status::Failed(Failure::OwnerGone));
        return Ok(());
    }
    if let Some(pattern) = &arguments.pattern
        && !wait_for_load(pattern, &mut control, &signals)?
    {
        status.send(Status::Failed(Failure::Stopped));
        return Ok(());
    }
    if stop_pending(&mut control, &signals)? {
        status.send(Status::Failed(Failure::Stopped));
        return Ok(());
    }
    // The load window the engine starts in: every switch from there on must be made.
    let launched = arguments
        .pattern
        .map(|pattern| pattern.schedule.at(pattern.since_epoch()).window);
    let started = clock.now();
    let child = match Command::new(&arguments.program)
        .args(&arguments.arguments)
        .spawn()
    {
        Ok(child) => child,
        Err(error) => {
            status.send(Status::Failed(Failure::Spawn(errno(&error))));
            return Ok(());
        }
    };
    let mut engine = match Engine::new(child) {
        Ok(engine) => engine,
        Err((mut child, error)) => {
            // Not reaped yet, so its pid still names it.
            let _killed = child.kill();
            let _swept = sweep();
            return Err(error);
        }
    };
    if arguments.hooks.die_after_spawn {
        process::kill_process(process::getpid(), Signal::KILL)?;
    }
    status.send(Status::Ready(engine.child.id()));
    let mut switcher = arguments.pattern.zip(launched).map(|(pattern, launched)| {
        Switcher::new(pattern, arguments.hooks.switching.clone(), launched)
    });
    let supervised = supervise(
        &mut engine,
        &mut Ends {
            control: &mut control,
            signals: &signals,
            status: &mut status,
        },
        switcher.as_mut(),
        clock,
    );
    let ran = clock.now().saturating_sub(started);
    // Whatever went wrong, nothing the engine started outlives the guard.
    if supervised.is_err() {
        kill_all();
    }
    let swept = sweep();
    if swept.is_err() {
        kill_all();
    }
    drop(lease);
    let (exit, cause) = supervised?;
    swept?;
    status.send(Status::Outcome(Outcome {
        exit,
        cause,
        ran,
        switch_failed: switcher.as_ref().is_some_and(Switcher::failed),
        windows: switcher.as_ref().and_then(Switcher::windows),
    }));
    Ok(())
}

/// Under a load pattern, waits until a load window with enough of it left to start the engine in,
/// serving the stops as the start does: `false` when one arrived (nothing is started then).
fn wait_for_load(pattern: &Pattern, control: &mut Channel, signals: &Signals) -> io::Result<bool> {
    loop {
        let wait = pattern.wait_before_launch();
        if wait.is_zero() {
            return Ok(true);
        }
        super::poll_in(
            &[
                control.fd(),
                Some(signals.term.as_fd()),
                Some(signals.hup.as_fd()),
            ],
            Some(wait),
        )?;
        if stop_pending(control, signals)? {
            return Ok(false);
        }
    }
}

/// What can end the engine, and where the guard reports.
struct Ends<'a> {
    control: &'a mut Channel,
    signals: &'a Signals,
    status: &'a mut StatusWriter,
}

/// Whether a stop arrived while the guard was starting: a request or end of file on the control
/// channel, or a caught SIGTERM or SIGHUP. Then the engine is never started.
fn stop_pending(control: &mut Channel, signals: &Signals) -> io::Result<bool> {
    let requested = !control.read()?.is_empty();
    let hup = Signals::take(&signals.hup);
    let term = Signals::take(&signals.term);
    Ok(requested || hup || term)
}

/// The OS error number of an error, 0 if it has none.
fn errno(error: &io::Error) -> i32 {
    error.raw_os_error().unwrap_or(0)
}

/// Opens the engines lock without close-on-exec, so the engine and all it starts inherit the
/// lease, and takes it shared.
fn take_lease(lock: &Path) -> io::Result<OwnedFd> {
    let lease = rfs::open(lock, OFlags::RDONLY | OFlags::NOCTTY, Mode::empty())?;
    rfs::flock(&lease, FlockOperation::LockShared)?;
    Ok(lease)
}

/// Waits for the engine to exit, ending it when asked or when the owner goes, and switching it
/// under a load pattern (a failed switch ends it too); its exit and who ended it.
fn supervise(
    engine: &mut Engine,
    ends: &mut Ends<'_>,
    mut switcher: Option<&mut Switcher>,
    clock: &dyn Clock,
) -> io::Result<(Exit, Cause)> {
    let mut cause = None;
    let mut deadline: Option<Duration> = None;
    if let Some(switcher) = switcher.as_deref_mut() {
        switcher.after_spawn();
    }
    loop {
        if let Some(exit) = engine.exit()? {
            if let Some(switcher) = switcher.as_deref_mut() {
                switcher.engine_exited();
            }
            return Ok((exit, cause.unwrap_or(Cause::Engine)));
        }
        let target = Target {
            pid: engine.pid(),
            pidfd: engine.pidfd.as_fd(),
        };
        if let Some(switcher) = switcher.as_deref_mut() {
            switcher.reconcile(target, &mut |line| ends.status.send(line));
            if switcher.failed() && cause.is_none() {
                // A failed switch ends the engine at once; the outcome says why.
                cause = Some(Cause::Kill);
                kill_all();
            }
        }
        let timeout = [
            deadline.map(|deadline| deadline.saturating_sub(clock.now())),
            switcher.as_deref().and_then(Switcher::wake_in),
        ]
        .into_iter()
        .flatten()
        .min();
        super::poll_in(
            &[
                ends.control.fd(),
                Some(engine.pidfd.as_fd()),
                Some(ends.signals.term.as_fd()),
                Some(ends.signals.hup.as_fd()),
            ],
            timeout,
        )?;
        let mut kill = false;
        let mut term = false;
        for request in ends.control.read()? {
            match request {
                Request::Control(Control::Term(grace)) => {
                    if cause.is_none() {
                        cause = Some(Cause::Term);
                        term = true;
                        deadline = Some(clock.now().saturating_add(grace));
                    }
                }
                Request::Control(Control::Kill) => {
                    cause.get_or_insert(Cause::Kill);
                    kill = true;
                }
                Request::Closed => {
                    cause.get_or_insert(Cause::Owner);
                    kill = true;
                }
            }
        }
        if Signals::take(&ends.signals.hup) {
            cause.get_or_insert(Cause::Owner);
            kill = true;
        }
        if Signals::take(&ends.signals.term) {
            cause.get_or_insert(Cause::Kill);
            kill = true;
        }
        if deadline.is_some_and(|deadline| clock.now() >= deadline) {
            deadline = None;
            kill = true;
        }
        if (term || kill)
            && let Some(switcher) = switcher.as_deref_mut()
        {
            // Every switch is settled before the engine is ended: the CONT of the teardown below
            // confirms none.
            switcher.resolve(
                Target {
                    pid: engine.pid(),
                    pidfd: engine.pidfd.as_fd(),
                },
                &mut |line| ends.status.send(line),
            );
        }
        if term {
            signal_group(Signal::TERM);
            if switcher.is_some() {
                // A stopped engine acts on SIGTERM only once it runs again.
                signal_group(Signal::CONT);
            }
        }
        if kill {
            kill_all();
        }
    }
}

/// Signals every other process of the guard's group.
pub(super) fn signal_group(signal: Signal) {
    let me = process::getpid().as_raw_nonzero().get();
    let group = process::getpgrp().as_raw_nonzero().get();
    for entry in tree::processes() {
        if entry.pid != me && entry.pgrp == group && !entry.zombie {
            tree::signal(&entry, |now| now.pgrp == group, signal);
        }
    }
}

/// SIGKILL to every other process of the guard's group and to every child it has, the adopted
/// ones included. Returns how many processes are still around, zombies included.
fn kill_all() -> usize {
    let me = process::getpid().as_raw_nonzero().get();
    let group = process::getpgrp().as_raw_nonzero().get();
    let ours = |entry: &Entry| entry.pid != me && (entry.pgrp == group || entry.ppid == me);
    let left: Vec<Entry> = tree::processes().into_iter().filter(ours).collect();
    for entry in left.iter().filter(|entry| !entry.zombie) {
        tree::signal(entry, ours, Signal::KILL);
    }
    left.len()
}

/// Once the engine has been reaped: kills and reaps what is left of the group and every process
/// that was reparented to the guard, pass after pass, until none is left.
fn sweep() -> io::Result<()> {
    loop {
        let left = kill_all();
        loop {
            match process::waitid(WaitId::All, WaitIdOptions::EXITED | WaitIdOptions::NOHANG) {
                Ok(Some(_)) | Err(Errno::INTR) => {}
                Ok(None) | Err(Errno::CHILD) => break,
                Err(error) => return Err(error.into()),
            }
        }
        if left == 0 {
            return Ok(());
        }
        thread::sleep(SWEEP_PAUSE);
    }
}

/// The engine: the child the guard started, and a pidfd to wait on it.
struct Engine {
    child: Child,
    pidfd: OwnedFd,
}

impl Engine {
    /// The engine with a pidfd on it, or the child back with the error.
    fn new(child: Child) -> Result<Self, (Child, io::Error)> {
        // The child is not reaped until Engine::exit, so its pid still names it.
        let pidfd = i32::try_from(child.id())
            .ok()
            .and_then(Pid::from_raw)
            .ok_or_else(|| io::Error::from(ErrorKind::InvalidData))
            .and_then(|pid| Ok(process::pidfd_open(pid, PidfdFlags::empty())?));
        match pidfd {
            Ok(pidfd) => Ok(Self { child, pidfd }),
            Err(error) => Err((child, error)),
        }
    }

    /// Its pid; it is not reaped before [`Engine::exit`] returns its exit, so the pid names it.
    fn pid(&self) -> i32 {
        i32::try_from(self.child.id()).unwrap_or(i32::MAX)
    }

    /// Its exit, once it has exited (and been reaped).
    fn exit(&mut self) -> io::Result<Option<Exit>> {
        Ok(self.child.try_wait()?.map(exit_of))
    }
}

/// An exit status as an [`Exit`].
fn exit_of(status: ExitStatus) -> Exit {
    match (status.code(), status.signal()) {
        (Some(code), _) => Exit::Code(code),
        (None, Some(signal)) => Exit::Signal(signal),
        // Neither: stopped or continued, which wait never reports here.
        (None, None) => Exit::Code(-1),
    }
}

/// The control channel's read end.
struct Channel {
    file: Option<File>,
    buffer: Vec<u8>,
}

/// What the control channel brought.
enum Request {
    Control(Control),
    /// End of file: the owner is gone.
    Closed,
}

impl Channel {
    fn open(path: &Path) -> io::Result<Self> {
        let fd = rfs::open(
            path,
            OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )?;
        Ok(Self {
            file: Some(File::from(fd)),
            buffer: Vec::new(),
        })
    }

    fn fd(&self) -> Option<std::os::fd::BorrowedFd<'_>> {
        self.file.as_ref().map(AsFd::as_fd)
    }

    /// The requests that arrived since the last call, without blocking.
    fn read(&mut self) -> io::Result<Vec<Request>> {
        let Some(file) = &mut self.file else {
            return Ok(Vec::new());
        };
        let mut closed = false;
        let mut chunk = [0_u8; protocol::MAX_LINE];
        loop {
            match file.read(&mut chunk) {
                Ok(0) => {
                    closed = true;
                    break;
                }
                Ok(read) => self.buffer.extend_from_slice(&chunk[..read]),
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        let mut requests: Vec<Request> = protocol::take_lines(&mut self.buffer)
            .iter()
            .filter_map(|line| Control::parse(line))
            .map(Request::Control)
            .collect();
        if closed {
            self.file = None;
            requests.push(Request::Closed);
        }
        Ok(requests)
    }
}

/// The status channel's write end. Lines go out without blocking: a supervisor that stopped reading
/// cannot hold the guard, and a lost line reads as a guard that failed.
struct StatusWriter {
    file: File,
}

impl StatusWriter {
    /// Opens the status channel, `None` when it has no reader (the owner is gone).
    fn open(path: &Path) -> io::Result<Option<Self>> {
        match rfs::open(
            path,
            OFlags::WRONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        ) {
            Ok(fd) => Ok(Some(Self {
                file: File::from(fd),
            })),
            Err(Errno::NXIO) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn send(&mut self, status: Status) {
        let _ignored = self.file.write_all(format!("{status}\n").as_bytes());
    }
}

/// SIGTERM and SIGHUP, caught: each wakes a socket of its own.
struct Signals {
    term: UnixStream,
    hup: UnixStream,
}

impl Signals {
    fn catch() -> io::Result<Self> {
        Ok(Self {
            term: Self::catch_one(signal_hook::consts::SIGTERM)?,
            hup: Self::catch_one(signal_hook::consts::SIGHUP)?,
        })
    }

    fn catch_one(signal: i32) -> io::Result<UnixStream> {
        let (read, write) = UnixStream::pair()?;
        read.set_nonblocking(true)?;
        signal_hook::low_level::pipe::register(signal, write)?;
        Ok(read)
    }

    /// Whether the signal arrived since the last call.
    fn take(mut stream: &UnixStream) -> bool {
        let mut arrived = false;
        let mut chunk = [0_u8; 16];
        while let Ok(read) = stream.read(&mut chunk) {
            if read == 0 {
                break;
            }
            arrived = true;
        }
        arrived
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &[&str]) -> Result<CommandLine, CommandLineError> {
        CommandLine::parse(line.iter().map(OsString::from))
    }

    #[test]
    fn a_command_line_parses() {
        let arguments = parse(&[
            "--owner",
            "42",
            "--lock",
            "/run/l",
            "--control",
            "c",
            "--status",
            "s",
            "--",
            "/bin/x",
            "-a",
            "b",
        ])
        .unwrap();
        assert_eq!(arguments.owner, 42);
        assert_eq!(arguments.program, Path::new("/bin/x"));
        assert_eq!(
            arguments.arguments,
            [OsString::from("-a"), OsString::from("b")]
        );
        assert_eq!(arguments.hooks, Hooks::default());
    }

    #[test]
    fn a_load_pattern_parses_and_one_out_of_bounds_is_refused() {
        let line = |load: &str| {
            parse(&[
                "--owner",
                "42",
                "--lock",
                "l",
                "--control",
                "c",
                "--status",
                "s",
                "--load-idle",
                load,
                "1000",
                "123456789",
                "--",
                "/bin/x",
            ])
        };
        let pattern = line("10000").unwrap().pattern.unwrap();
        assert_eq!(pattern.schedule, Schedule::LOAD_AND_IDLE);
        assert_eq!(pattern.epoch, Duration::from_nanos(123_456_789));
        assert_eq!(line("10"), Err(CommandLineError::Value("--load-idle")));
        assert_eq!(line("x"), Err(CommandLineError::Value("--load-idle")));
    }

    #[test]
    fn a_bad_command_line_is_refused() {
        assert_eq!(
            parse(&["--owner", "0"]),
            Err(CommandLineError::Value("--owner"))
        );
        assert_eq!(
            parse(&["--lock", "l"]),
            Err(CommandLineError::Missing("--"))
        );
        assert_eq!(
            parse(&["--lock", "l", "--"]),
            Err(CommandLineError::Value("--"))
        );
        assert_eq!(
            parse(&["--lock", "l", "--control", "c", "--status", "s", "--", "x"]),
            Err(CommandLineError::Missing("--owner"))
        );
        assert_eq!(
            parse(&["--bogus"]),
            Err(CommandLineError::Unknown("--bogus".into()))
        );
    }
}
