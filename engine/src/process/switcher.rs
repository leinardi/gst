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

//! A guard's load pattern (docs/architecture.md, "Load pattern"): it stops its engine in each idle
//! window of the shared schedule and lets it run again in each load window, and confirms every
//! switch by reading the engine's state in `/proc`. A switch it cannot confirm before its window
//! ends, a signal that fails, or a window it misses, is a failed switch: the guard then ends the
//! engine, and its outcome says so.
//!
//! The boundaries are best effort: the guard can be descheduled anywhere, so on every wake-up it
//! reads the schedule again and applies the phase it is in.

use std::fs;
use std::os::fd::BorrowedFd;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use rustix::io::Errno;
use rustix::process::{self, Signal};

use super::protocol::Status;
use super::tree;
use crate::schedule::{self, Phase, Schedule};

/// How often an unconfirmed switch is tried again within its window.
const RETRY: Duration = Duration::from_millis(2);

/// How long a switch still unconfirmed at the end is read again before it counts as failed: a
/// signal sent an instant before takes that long at most to show in `/proc`.
const SETTLE: Duration = Duration::from_millis(10);

/// How much of a load window must be left for the guard to start its engine in it.
pub(super) const LAUNCH_MARGIN: Duration = Duration::from_millis(20);

/// A schedule and its epoch on the monotonic clock ([`schedule::now`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Pattern {
    pub schedule: Schedule,
    pub epoch: Duration,
}

impl Pattern {
    /// The time since the epoch.
    pub fn since_epoch(&self) -> Duration {
        schedule::now().saturating_sub(self.epoch)
    }

    /// How long to wait before starting the engine: zero inside a load window with at least
    /// [`LAUNCH_MARGIN`] left, else until the next load window opens.
    pub fn wait_before_launch(&self) -> Duration {
        let since = self.since_epoch();
        let at = self.schedule.at(since);
        let start = match at.phase {
            Phase::Load if at.next_switch.saturating_sub(since) >= LAUNCH_MARGIN => {
                return Duration::ZERO;
            }
            Phase::Load => at.next_switch.saturating_add(self.schedule.idle()),
            Phase::Idle => at.next_switch,
        };
        start.saturating_sub(since)
    }
}

/// The test-only ways a guard's switching can be made to misbehave (the `test-util` feature).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Hooks {
    /// Never send the CONT of a switch to a load window, as if it had been sent; create this file
    /// once the first is skipped.
    pub skip_resume: Option<PathBuf>,
    /// Every STOP fails as if the kernel refused it.
    pub fail_stop: bool,
    /// Sleep this long after the engine starts and before every switch.
    pub delay: Option<Duration>,
    /// Before a STOP, wait until the engine has exited (or the window ends).
    pub late_stop: bool,
    /// Write no `idle` or `load` line.
    pub withhold_lines: bool,
}

/// The engine the switches apply to.
#[derive(Clone, Copy)]
pub(super) struct Target<'fd> {
    pub pid: i32,
    pub pidfd: BorrowedFd<'fd>,
}

/// What the engine's state reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Stopped,
    Running,
    /// Exited, waiting to be reaped, or gone.
    Gone,
}

impl Target<'_> {
    fn state(self) -> State {
        match tree::entry(self.pid) {
            None => State::Gone,
            Some(entry) if entry.zombie => State::Gone,
            Some(entry) if entry.stopped => State::Stopped,
            Some(_) => State::Running,
        }
    }
}

/// A switch sent and not yet confirmed.
#[derive(Clone, Copy, Debug)]
struct Pending {
    phase: Phase,
    window: u64,
    /// The end of the window it belongs to, since the epoch: unconfirmed then, it failed.
    deadline: Duration,
}

/// One guard's switching.
#[derive(Debug)]
pub(super) struct Switcher {
    pattern: Pattern,
    hooks: Hooks,
    /// The phase last applied, and its cycle.
    applied: (Phase, u64),
    pending: Option<Pending>,
    windows: Option<(u64, u64)>,
    failed: bool,
    /// Whether it still switches: not once the engine is being ended.
    active: bool,
    skipped: bool,
}

impl Switcher {
    /// The switching of an engine started in load window `launched`: a window that went by since
    /// then without its switch fails the first reconciliation.
    pub fn new(pattern: Pattern, hooks: Hooks, launched: u64) -> Self {
        Self {
            pattern,
            hooks,
            applied: (Phase::Load, launched),
            pending: None,
            windows: None,
            failed: false,
            active: true,
            skipped: false,
        }
    }

    /// Whether a switch failed: the engine must be ended.
    pub const fn failed(&self) -> bool {
        self.failed
    }

    /// The idle windows in which the engine was confirmed stopped.
    pub const fn windows(&self) -> Option<(u64, u64)> {
        self.windows
    }

    /// The test hook's sleep after the engine starts.
    pub fn after_spawn(&self) {
        if let Some(delay) = self.hooks.delay {
            thread::sleep(delay);
        }
    }

    /// How long the guard may sleep before it must look again: until the next switch, or a retry
    /// while one is unconfirmed. `None` once it no longer switches.
    pub fn wake_in(&self) -> Option<Duration> {
        if !self.active || self.failed {
            return None;
        }
        let since = self.pattern.since_epoch();
        let next = self
            .pattern
            .schedule
            .at(since)
            .next_switch
            .saturating_sub(since);
        Some(if self.pending.is_some() {
            next.min(RETRY)
        } else {
            next
        })
    }

    /// Applies the phase the schedule is in: confirms the switch still pending, and makes the next
    /// one when a boundary has passed.
    pub fn reconcile(&mut self, target: Target<'_>, status: &mut dyn FnMut(Status)) {
        if !self.active || self.failed {
            return;
        }
        let since = self.pattern.since_epoch();
        self.confirm(target, since, status);
        if self.failed {
            return;
        }
        let at = self.pattern.schedule.at(since);
        let now = (at.phase, at.window);
        if now == self.applied {
            return;
        }
        if target.state() == State::Gone {
            // The engine ended on its own: its exit, not a missed switch, is its end.
            self.pending = None;
            return;
        }
        let expected = match self.applied {
            (Phase::Load, window) => (Phase::Idle, window),
            (Phase::Idle, window) => (Phase::Load, window.saturating_add(1)),
        };
        if now != expected || self.pending.is_some() {
            // A window went by without its switch.
            self.failed = true;
            return;
        }
        if let Some(delay) = self.hooks.delay {
            thread::sleep(delay);
        }
        self.applied = now;
        self.pending = Some(Pending {
            phase: at.phase,
            window: at.window,
            deadline: at.next_switch,
        });
        self.send(target, at.phase);
        self.confirm(target, self.pattern.since_epoch(), status);
    }

    /// The engine was reaped: a switch still pending has nothing left to apply to, which is not a
    /// failed switch. It no longer switches.
    pub fn engine_exited(&mut self) {
        self.pending = None;
        self.active = false;
    }

    /// The engine is being ended (a `term`, a `kill`, the owner's exit): a switch still pending
    /// is read once more for a moment, and failed if it still is not confirmed. It no longer
    /// switches.
    pub fn resolve(&mut self, target: Target<'_>, status: &mut dyn FnMut(Status)) {
        if !self.active {
            return;
        }
        let until = schedule::now().saturating_add(SETTLE);
        while let Some(pending) = self.pending {
            if self.check(target, pending, status) {
                break;
            }
            if schedule::now() >= until {
                self.pending = None;
                self.failed = true;
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
        self.active = false;
    }

    /// Reads the engine's state for the pending switch: confirms it, retries it within its window,
    /// or fails it after.
    fn confirm(&mut self, target: Target<'_>, since: Duration, status: &mut dyn FnMut(Status)) {
        let Some(pending) = self.pending else {
            return;
        };
        if self.check(target, pending, status) {
            return;
        }
        if since >= pending.deadline {
            self.pending = None;
            self.failed = true;
        } else {
            self.send(target, pending.phase);
        }
    }

    /// Whether the pending switch is settled: confirmed, or the engine is gone.
    fn check(
        &mut self,
        target: Target<'_>,
        pending: Pending,
        status: &mut dyn FnMut(Status),
    ) -> bool {
        let confirmed = match (target.state(), pending.phase) {
            (State::Gone, _) => {
                self.pending = None;
                return true;
            }
            (State::Stopped, Phase::Idle) | (State::Running, Phase::Load) => true,
            (State::Stopped, Phase::Load) | (State::Running, Phase::Idle) => false,
        };
        if confirmed {
            self.pending = None;
            if pending.phase == Phase::Idle {
                self.windows = Some(
                    self.windows
                        .map_or((pending.window, pending.window), |(first, _)| {
                            (first, pending.window)
                        }),
                );
            }
            if !self.hooks.withhold_lines {
                status(Status::Switched(pending.phase, self.pattern.since_epoch()));
            }
        }
        confirmed
    }

    /// Sends the signal of `phase` to the engine and to the rest of its group. A signal the
    /// kernel refuses for any reason but the engine's being gone fails the switch.
    fn send(&mut self, target: Target<'_>, phase: Phase) {
        let signal = match phase {
            Phase::Idle => Signal::STOP,
            Phase::Load => Signal::CONT,
        };
        if phase == Phase::Load
            && let Some(marker) = &self.hooks.skip_resume
        {
            if !self.skipped {
                self.skipped = true;
                let _marked = fs::write(marker, b"");
            }
            return;
        }
        if phase == Phase::Idle && self.hooks.late_stop {
            let left = self.pending.map_or(Duration::ZERO, |pending| {
                pending.deadline.saturating_sub(self.pattern.since_epoch())
            });
            let _exited = super::poll_in(&[Some(target.pidfd)], Some(left));
        }
        let sent = if phase == Phase::Idle && self.hooks.fail_stop {
            Err(Errno::PERM)
        } else {
            process::pidfd_send_signal(target.pidfd, signal)
        };
        match sent {
            Ok(()) => super::guard::signal_group(signal),
            // The engine was reaped: nothing is left to switch, and that is no failure.
            Err(Errno::SRCH) => {}
            Err(_) => {
                self.pending = None;
                self.failed = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::fd::AsFd;
    use std::process::Command;

    use rustix::process::{Pid, PidfdFlags};

    use super::*;

    #[test]
    fn a_signal_that_finds_the_engine_reaped_is_no_failed_switch() {
        let mut child = Command::new("true").spawn().expect("true runs");
        let pid = i32::try_from(child.id()).expect("a pid");
        let pidfd = process::pidfd_open(Pid::from_raw(pid).expect("a pid"), PidfdFlags::empty())
            .expect("a pidfd");
        child.wait().expect("reaped");
        let pattern = Pattern {
            schedule: Schedule::RAPID,
            epoch: schedule::now(),
        };
        let mut switcher = Switcher::new(pattern, Hooks::default(), 0);
        let target = Target {
            pid,
            pidfd: pidfd.as_fd(),
        };
        // The kernel answers ESRCH for a reaped process.
        assert_eq!(
            process::pidfd_send_signal(pidfd.as_fd(), Signal::STOP),
            Err(Errno::SRCH)
        );
        switcher.send(target, Phase::Idle);
        switcher.send(target, Phase::Load);
        assert!(!switcher.failed());
    }
}
