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

//! Starting and ending engines (docs/architecture.md, "Starting and ending processes"). Every
//! engine runs under a guard, [`GUARD`]: the supervisor starts the guard in a new process group of
//! its own, the guard starts the engine in that group and alone ends it. [`Launch`] starts a guard,
//! [`Guarded`] is the supervisor's handle on it: its control and status channels, and the cleanup
//! after a guard that died before its outcome, the one case where the supervisor kills an engine.
//! [`Report`] is the report channel of a Mlucas process.

pub mod guard;
pub mod protocol;
pub mod report;
mod switcher;
mod tree;

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use machine::time::Clock;
use rustix::event::{PollFd, PollFlags, Timespec};
use rustix::fs::{self as rfs, Mode, OFlags};
use rustix::io::Errno;
use rustix::process::{self as rprocess, Pid, PidfdFlags, Signal, WaitId, WaitIdOptions};

pub use protocol::{Cause, Control, Exit, Failure, Outcome, Status};
pub use report::{Flow, Report};

use crate::schedule::Schedule;

/// The guard's program name, in the libexec directory beside the engines.
pub const GUARD: &str = "cautes-engine-guard";

/// The environment variable that, when set and not empty, replaces the installed libexec
/// directory: where a development build finds the guard and the engines.
pub const LIBEXEC_OVERRIDE: &str = "CAUTES_LIBEXEC_DIR";

/// How long the supervisor waits for a guard's `ready` line before it kills the guard. A guard
/// answers in milliseconds; the bound leaves room for a machine that is already loaded.
pub const STARTUP_BOUND: Duration = Duration::from_secs(10);

/// The name of a guard's control FIFO in its working directory.
const CONTROL: &str = "guard-control";
/// The name of a guard's status FIFO in its working directory.
const STATUS: &str = "guard-status";

/// How long one wait for a guard lasts at most before the clock is read again.
const SLICE: Duration = Duration::from_millis(50);

/// How long the cleanup after a dead guard waits between two passes over `/proc`.
const CLEANUP_PAUSE: Duration = Duration::from_millis(5);

/// The guards this process started and has not reaped: the cleanup after a dead guard never takes
/// a live one for an orphan.
static GUARDS: Mutex<BTreeSet<i32>> = Mutex::new(BTreeSet::new());

/// Where the guard and the engines are: [`LIBEXEC_OVERRIDE`] if set, else `installed`.
#[must_use]
pub fn libexec_dir(installed: &Path) -> PathBuf {
    std::env::var_os(LIBEXEC_OVERRIDE)
        .filter(|directory| !directory.is_empty())
        .map_or_else(|| installed.to_path_buf(), PathBuf::from)
}

/// Makes this process a child subreaper, so a process orphaned below one of its guards comes back
/// to it rather than to init. [`Launch::spawn`] calls it; it can be called any number of times.
///
/// # Errors
///
/// The kernel refuses.
pub fn become_subreaper() -> io::Result<()> {
    rprocess::set_child_subreaper(Some(rprocess::getpid()))?;
    Ok(())
}

/// A test-only way for a guard to misbehave (the `test-util` feature).
#[cfg(feature = "test-util")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hook {
    /// The guard waits for this file to exist before it takes its lease.
    PauseBeforeLease(PathBuf),
    /// The guard kills itself with SIGKILL once its engine runs, before `ready`.
    DieAfterSpawn,
    /// Under a load pattern, the guard never sends the CONT that ends an idle window, as if it
    /// had, and creates this file once it first skips one.
    SkipResume(PathBuf),
    /// Under a load pattern, every STOP fails as if the kernel refused it.
    FailStop,
    /// Under a load pattern, the guard sleeps this long after the engine starts and before every
    /// switch, as a guard the scheduler left out does.
    Delay(Duration),
    /// Under a load pattern, before a STOP the guard waits until the engine has exited.
    LateStop,
    /// Under a load pattern, the guard writes no `idle` or `load` line.
    WithholdSwitchLines,
}

/// How to start one engine under a guard.
#[derive(Clone, Debug)]
pub struct Launch {
    guard: PathBuf,
    lock: PathBuf,
    directory: PathBuf,
    program: PathBuf,
    arguments: Vec<OsString>,
    extra: Vec<OsString>,
    pattern: Vec<OsString>,
    launcher: Vec<OsString>,
}

impl Launch {
    /// The guard program, the engines lock file (which must exist), the engine's working directory
    /// (which must exist, and where the guard's FIFOs are made) and the engine's program.
    #[must_use]
    pub fn new(
        guard: impl Into<PathBuf>,
        lock: impl Into<PathBuf>,
        directory: impl Into<PathBuf>,
        program: impl Into<PathBuf>,
    ) -> Self {
        Self {
            guard: guard.into(),
            lock: lock.into(),
            directory: directory.into(),
            program: program.into(),
            arguments: Vec::new(),
            extra: Vec::new(),
            pattern: Vec::new(),
            launcher: Vec::new(),
        }
    }

    /// Adds arguments for the engine.
    #[must_use]
    pub fn args(mut self, arguments: impl IntoIterator<Item = impl Into<OsString>>) -> Self {
        self.arguments.extend(arguments.into_iter().map(Into::into));
        self
    }

    /// Makes the guard misbehave (tests only).
    #[cfg(feature = "test-util")]
    #[must_use]
    pub fn hook(mut self, hook: Hook) -> Self {
        match hook {
            Hook::PauseBeforeLease(file) => {
                self.extra.push("--test-pause-before-lease".into());
                self.extra.push(file.into());
            }
            Hook::DieAfterSpawn => self.extra.push("--test-die-after-spawn".into()),
            Hook::SkipResume(file) => {
                self.extra.push("--test-skip-resume".into());
                self.extra.push(file.into());
            }
            Hook::FailStop => self.extra.push("--test-fail-stop".into()),
            Hook::Delay(delay) => {
                self.extra.push("--test-delay".into());
                self.extra.push(delay.as_millis().to_string().into());
            }
            Hook::LateStop => self.extra.push("--test-late-stop".into()),
            Hook::WithholdSwitchLines => self.extra.push("--test-withhold-switch-lines".into()),
        }
        self
    }

    /// Runs the engine under the load pattern `schedule`, from `epoch` on the monotonic clock
    /// ([`crate::schedule::now`]): every guard of a turn gets the same epoch.
    #[must_use]
    pub fn load_idle(mut self, schedule: Schedule, epoch: Duration) -> Self {
        self.pattern = vec![
            "--load-idle".into(),
            schedule.load().as_millis().to_string().into(),
            schedule.idle().as_millis().to_string().into(),
            epoch.as_nanos().to_string().into(),
        ];
        self
    }

    /// Starts the guard through `launcher` (a program and its arguments, which must `exec` the rest
    /// of its command line), as a test that launches it with signals blocked does.
    #[cfg(feature = "test-util")]
    #[must_use]
    pub fn launcher(mut self, launcher: impl IntoIterator<Item = impl Into<OsString>>) -> Self {
        self.launcher = launcher.into_iter().map(Into::into).collect();
        self
    }

    /// Starts the guard in a new process group of its own, with its standard input, output and
    /// error (which its engine inherits) piped, and its two channels open.
    ///
    /// # Errors
    ///
    /// The FIFOs cannot be made or opened, the lock file or the directory do not exist, or the
    /// guard cannot be executed.
    pub fn spawn(&self) -> io::Result<Guarded> {
        become_subreaper()?;
        let lease = fs::canonicalize(&self.lock)?;
        let directory = fs::canonicalize(&self.directory)?;
        let control_path = directory.join(CONTROL);
        let status_path = directory.join(STATUS);
        for fifo in [&control_path, &status_path] {
            rfs::mkfifoat(rfs::CWD, fifo, Mode::RUSR | Mode::WUSR)?;
        }
        // Read and write: neither open blocks, and the guard sees end of file on the control
        // channel only once this process has gone.
        let control = rfs::open(&control_path, OFlags::RDWR | OFlags::CLOEXEC, Mode::empty())?;
        let status = rfs::open(
            &status_path,
            OFlags::RDWR | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )?;
        let mut command = match self.launcher.split_first() {
            Some((program, arguments)) => {
                let mut command = Command::new(program);
                command.args(arguments).arg(&self.guard);
                command
            }
            None => Command::new(&self.guard),
        };
        command
            .arg("--owner")
            .arg(std::process::id().to_string())
            .arg("--lock")
            .arg(&lease)
            .arg("--control")
            .arg(&control_path)
            .arg("--status")
            .arg(&status_path)
            .args(&self.pattern)
            .args(&self.extra)
            .arg("--")
            .arg(&self.program)
            .args(&self.arguments)
            .current_dir(&directory)
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Held across the spawn, so a cleanup running beside it never sees the new guard unlisted.
        let mut guards = GUARDS.lock().unwrap_or_else(PoisonError::into_inner);
        let child = command.spawn()?;
        let pid = i32::try_from(child.id()).map_err(|_overflow| ErrorKind::InvalidData)?;
        guards.insert(pid);
        drop(guards);
        let mut guarded = Guarded {
            child,
            pidfd: None,
            group: pid,
            lease,
            control: File::from(control),
            status: File::from(status),
            buffer: Vec::new(),
            ready: None,
            failure: None,
            outcome: None,
            ended: false,
        };
        // The guard is not reaped before Guarded says so, so its pid still names it.
        let pidfd = Pid::from_raw(pid)
            .ok_or(io::Error::from(ErrorKind::InvalidData))
            .and_then(|pid| Ok(rprocess::pidfd_open(pid, PidfdFlags::empty())?));
        match pidfd {
            Ok(pidfd) => guarded.pidfd = Some(pidfd),
            Err(error) => {
                let _ending = guarded.abort();
                return Err(error);
            }
        }
        Ok(guarded)
    }
}

/// How a guard ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// The guard reported how its engine ended, and exited.
    Outcome(Outcome),
    /// The guard started no engine, and said why.
    NotStarted(Failure),
    /// The guard died before its outcome; the supervisor killed and reaped what it had left.
    GuardFailed,
}

/// What [`Guarded::wait_ready`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// The engine runs, with this pid.
    Ready(u32),
    /// The guard ended before its `ready` line, or was ended for not sending it in time.
    Ended(Ending),
}

/// The supervisor's handle on a running guard.
#[derive(Debug)]
pub struct Guarded {
    child: Child,
    pidfd: Option<OwnedFd>,
    group: i32,
    lease: PathBuf,
    control: File,
    status: File,
    buffer: Vec<u8>,
    ready: Option<u32>,
    failure: Option<Failure>,
    outcome: Option<Outcome>,
    ended: bool,
}

impl Guarded {
    /// The guard's pid, which is also its process group's id.
    #[must_use]
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// The engine's pid, once the guard said it is ready.
    #[must_use]
    pub fn engine(&self) -> Option<u32> {
        self.ready
    }

    /// The engine's standard input, once.
    pub fn take_stdin(&mut self) -> Option<ChildStdin> {
        self.child.stdin.take()
    }

    /// The engine's standard output, once.
    pub fn take_stdout(&mut self) -> Option<ChildStdout> {
        self.child.stdout.take()
    }

    /// The engine's standard error, once; the guard writes there too.
    pub fn take_stderr(&mut self) -> Option<ChildStderr> {
        self.child.stderr.take()
    }

    /// The status channel, readable when the guard wrote a line.
    #[must_use]
    pub fn status_fd(&self) -> BorrowedFd<'_> {
        self.status.as_fd()
    }

    /// A pidfd of the guard, readable once it has exited; `None` once it has ended.
    #[must_use]
    pub fn exit_fd(&self) -> Option<BorrowedFd<'_>> {
        self.pidfd.as_ref().map(AsFd::as_fd)
    }

    /// Sends a request on the control channel.
    ///
    /// # Errors
    ///
    /// The write fails.
    pub fn send(&mut self, control: Control) -> io::Result<()> {
        self.control.write_all(format!("{control}\n").as_bytes())
    }

    /// The status lines that arrived since the last call, without blocking.
    ///
    /// # Errors
    ///
    /// The read fails.
    pub fn read(&mut self) -> io::Result<Vec<Status>> {
        let mut chunk = [0_u8; protocol::MAX_LINE];
        loop {
            match self.status.read(&mut chunk) {
                Ok(0) => break,
                Ok(read) => self.buffer.extend_from_slice(&chunk[..read]),
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        let mut statuses = Vec::new();
        for line in protocol::take_lines(&mut self.buffer) {
            let Some(status) = Status::parse(&line) else {
                tracing::warn!(
                    guard = self.group,
                    line,
                    "a status line the supervisor does not understand"
                );
                continue;
            };
            match status {
                Status::Ready(pid) => self.ready = Some(pid),
                Status::Failed(failure) => self.failure = Some(failure),
                Status::Outcome(outcome) => self.outcome = Some(outcome),
                Status::Switched(..) => {}
            }
            statuses.push(status);
        }
        Ok(statuses)
    }

    /// Ends the guard's handle if the guard has exited: reaps it, after cleaning up what it left
    /// when it died without an outcome. `None` while it runs.
    ///
    /// # Errors
    ///
    /// Waiting for or reaping the guard fails.
    pub fn try_end(&mut self) -> io::Result<Option<Ending>> {
        if self.ended {
            return Ok(None);
        }
        if !self.exited(WaitIdOptions::NOHANG)? {
            return Ok(None);
        }
        self.end().map(Some)
    }

    /// Kills the guard (SIGKILL), cleans up what it leaves, and reaps it: for a guard that did not
    /// answer in time or failed to start. A guard that had already written its outcome ends with
    /// it.
    ///
    /// # Errors
    ///
    /// Signalling, waiting for or reaping the guard fails.
    pub fn abort(&mut self) -> io::Result<Ending> {
        if self.ended {
            return Ok(self.ending());
        }
        if let Some(pidfd) = &self.pidfd {
            match rprocess::pidfd_send_signal(pidfd.as_fd(), Signal::KILL) {
                Ok(()) | Err(Errno::SRCH) => {}
                Err(error) => return Err(error.into()),
            }
            self.exited(WaitIdOptions::empty())?;
        } else {
            self.child.kill()?;
        }
        self.end()
    }

    /// Waits up to `bound` for the guard's `ready` line, and aborts the guard when it does not
    /// come in time.
    ///
    /// # Errors
    ///
    /// Reading the channel or ending the guard fails.
    pub fn wait_ready(&mut self, clock: &dyn Clock, bound: Duration) -> io::Result<Start> {
        let deadline = clock.now().saturating_add(bound);
        loop {
            self.read()?;
            if let Some(pid) = self.ready {
                return Ok(Start::Ready(pid));
            }
            if let Some(ending) = self.try_end()? {
                return Ok(Start::Ended(ending));
            }
            let now = clock.now();
            if now >= deadline {
                return self.abort().map(Start::Ended);
            }
            self.wait_slice(deadline.saturating_sub(now))?;
        }
    }

    /// Waits up to `bound` for the guard to end, and aborts it when it does not.
    ///
    /// # Errors
    ///
    /// Reading the channel or ending the guard fails.
    pub fn wait_end(&mut self, clock: &dyn Clock, bound: Duration) -> io::Result<Ending> {
        let deadline = clock.now().saturating_add(bound);
        loop {
            self.read()?;
            if let Some(ending) = self.try_end()? {
                return Ok(ending);
            }
            let now = clock.now();
            if now >= deadline {
                return self.abort();
            }
            self.wait_slice(deadline.saturating_sub(now))?;
        }
    }

    fn wait_slice(&self, left: Duration) -> io::Result<()> {
        let fds = [Some(self.status.as_fd()), self.exit_fd()];
        poll_in(&fds, Some(left.min(SLICE)))
    }

    /// Whether the guard has exited, without reaping it (its zombie keeps its pid and its group's
    /// id from being reused). `options` adds `NOHANG` or not.
    fn exited(&self, options: WaitIdOptions) -> io::Result<bool> {
        let Some(pidfd) = &self.pidfd else {
            return Ok(true);
        };
        loop {
            match rprocess::waitid(
                WaitId::PidFd(pidfd.as_fd()),
                WaitIdOptions::EXITED | WaitIdOptions::NOWAIT | options,
            ) {
                Ok(found) => return Ok(found.is_some()),
                Err(Errno::INTR) => {}
                Err(error) => return Err(error.into()),
            }
        }
    }

    /// Ends the handle on an exited guard.
    fn end(&mut self) -> io::Result<Ending> {
        self.read()?;
        if self.outcome.is_none() {
            clean_up(self.group, &self.lease);
        }
        self.child.wait()?;
        self.pidfd = None;
        self.ended = true;
        GUARDS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.group);
        Ok(self.ending())
    }

    fn ending(&self) -> Ending {
        match (self.outcome, self.failure) {
            (Some(outcome), _) => Ending::Outcome(outcome),
            (None, Some(failure)) => Ending::NotStarted(failure),
            (None, None) => Ending::GuardFailed,
        }
    }
}

impl Drop for Guarded {
    fn drop(&mut self) {
        if !self.ended {
            let _ending = self.abort();
        }
    }
}

/// After a guard died without an outcome: SIGKILL to its process group, which holds the engine
/// whenever one was started, then kill and reap, pass after pass, every process of the group and
/// every one reparented to this process from below the guard (in the group, or holding the
/// guard's lease), until none is left. The guard itself is reaped after, by the caller.
fn clean_up(group: i32, lease: &Path) {
    if let Some(pid) = Pid::from_raw(group) {
        let _gone = rprocess::kill_process_group(pid, Signal::KILL);
    }
    let me = rprocess::getpid().as_raw_nonzero().get();
    loop {
        let guards = GUARDS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let mut left = 0_usize;
        for entry in tree::processes() {
            if entry.pid == group {
                continue;
            }
            let in_group = entry.pgrp == group;
            let adopted = entry.ppid == me
                && !guards.contains(&entry.pid)
                && (in_group || tree::holds(entry.pid, lease));
            if !in_group && !adopted {
                continue;
            }
            left += 1;
            if !entry.zombie {
                tree::signal(
                    &entry,
                    |now| now.pgrp == group || now.ppid == me,
                    Signal::KILL,
                );
            }
            if adopted && let Some(pid) = Pid::from_raw(entry.pid) {
                // Our own child: its pid cannot be reused before this reaps it.
                let _reaped = rprocess::waitid(
                    WaitId::Pid(pid),
                    WaitIdOptions::EXITED | WaitIdOptions::NOHANG,
                );
            }
        }
        if left == 0 {
            return;
        }
        thread::sleep(CLEANUP_PAUSE);
    }
}

/// Waits until one of `fds` is readable or hung up, or `timeout` (none: no limit) passes.
pub(crate) fn poll_in(fds: &[Option<BorrowedFd<'_>>], timeout: Option<Duration>) -> io::Result<()> {
    let mut polled: Vec<PollFd<'_>> = fds
        .iter()
        .flatten()
        .map(|fd| PollFd::new(fd, PollFlags::IN))
        .collect();
    let timeout = timeout.map(|timeout| {
        Timespec::try_from(timeout).unwrap_or(Timespec {
            tv_sec: i64::MAX,
            tv_nsec: 0,
        })
    });
    match rustix::event::poll(&mut polled, timeout.as_ref()) {
        Ok(_) | Err(Errno::INTR) => Ok(()),
        Err(error) => Err(error.into()),
    }
}
