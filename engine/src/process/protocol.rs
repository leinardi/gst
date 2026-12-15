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

//! The two channels between the supervisor and a guard: the control lines the supervisor sends, the
//! status lines the guard answers with. One line each, ASCII, newline-terminated, written in one
//! call so a line is never split (they are far below `PIPE_BUF`).

use std::fmt;
use std::time::Duration;

use crate::schedule::Phase;

/// The longest line either side writes or accepts, newline included.
pub const MAX_LINE: usize = 128;

/// A request from the supervisor, one line on the control channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// SIGTERM to the engine's group, then SIGKILL to whatever is left after the grace: `term <ms>`.
    Term(Duration),
    /// SIGKILL to the engine's group at once: `kill`.
    Kill,
}

impl Control {
    /// The request a line (without its newline) carries, or `None` for anything else.
    #[must_use]
    pub fn parse(line: &str) -> Option<Self> {
        let mut words = line.split(' ');
        let control = match (words.next()?, words.next()) {
            ("term", Some(millis)) => Self::Term(Duration::from_millis(millis.parse().ok()?)),
            ("kill", None) => Self::Kill,
            _ => return None,
        };
        words.next().is_none().then_some(control)
    }
}

impl fmt::Display for Control {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Term(grace) => write!(formatter, "term {}", millis(*grace)),
            Self::Kill => formatter.write_str("kill"),
        }
    }
}

/// A report from the guard, one line on the status channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// The engine runs, with this pid: `ready <pid>`.
    Ready(u32),
    /// The guard started no engine and is exiting: `failed <what> [<errno>]`.
    Failed(Failure),
    /// The engine and everything it started are gone; the guard's last line.
    Outcome(Outcome),
    /// Under a load pattern, the guard read the engine stopped (`idle <ms>`) or running again
    /// (`load <ms>`) after a switch, this long after the schedule's epoch. Only evidence: such a
    /// line may be dropped or late, and the verdict never reads it.
    Switched(Phase, Duration),
}

/// Why a guard started no engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// Its parent was no longer the owner it was given once it held the lease: `failed owner`.
    OwnerGone,
    /// The engines lock could not be opened or locked, with the error number: `failed lease <errno>`.
    Lease(i32),
    /// The engine could not be executed, with the error number: `failed spawn <errno>`.
    Spawn(i32),
    /// A stop (a request, end of file on the control channel, SIGTERM or SIGHUP) arrived before
    /// the engine was started: `failed stopped`.
    Stopped,
}

/// How an engine ended: `outcome <exit|signal> <number> <cause> <ms> [switch-failed] [windows
/// <first> <last>]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// Its exit code or the signal that ended it.
    pub exit: Exit,
    /// Who ended it.
    pub cause: Cause,
    /// How long it ran, from its start to its exit, as the guard measured it.
    pub ran: Duration,
    /// Under a load pattern, a switch the guard could not confirm: a STOP or a CONT that failed,
    /// or left the engine in the wrong state to the end of its window, or a window the guard
    /// missed (`switch-failed`).
    pub switch_failed: bool,
    /// Under a load pattern, the first and the last idle window of the schedule in which the
    /// guard read the engine stopped; `None` when there was none (`windows <first> <last>`).
    pub windows: Option<(u64, u64)>,
}

impl Outcome {
    /// An outcome with no load pattern: no switch, no window.
    #[must_use]
    pub const fn steady(exit: Exit, cause: Cause, ran: Duration) -> Self {
        Self {
            exit,
            cause,
            ran,
            switch_failed: false,
            windows: None,
        }
    }
}

/// An engine's exit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// It exited with this code.
    Code(i32),
    /// This signal ended it.
    Signal(i32),
}

/// Who ended an engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// The engine itself: no end was requested before it exited.
    Engine,
    /// A `term` request.
    Term,
    /// A `kill` request, SIGTERM to the guard, or a failed switch under a load pattern (the
    /// outcome's `switch-failed` tells it apart).
    Kill,
    /// The owner went away: end of file on the control channel, or SIGHUP to the guard.
    Owner,
}

impl Status {
    /// The report a line (without its newline) carries, or `None` for anything else.
    #[must_use]
    pub fn parse(line: &str) -> Option<Self> {
        let words: Vec<&str> = line.split(' ').collect();
        match words.as_slice() {
            ["ready", pid] => pid.parse().ok().map(Self::Ready),
            ["failed", "owner"] => Some(Self::Failed(Failure::OwnerGone)),
            ["failed", "stopped"] => Some(Self::Failed(Failure::Stopped)),
            ["failed", "lease", errno] => errno
                .parse()
                .ok()
                .map(|errno| Self::Failed(Failure::Lease(errno))),
            ["failed", "spawn", errno] => errno
                .parse()
                .ok()
                .map(|errno| Self::Failed(Failure::Spawn(errno))),
            ["idle", millis] => Some(Self::Switched(
                Phase::Idle,
                Duration::from_millis(millis.parse().ok()?),
            )),
            ["load", millis] => Some(Self::Switched(
                Phase::Load,
                Duration::from_millis(millis.parse().ok()?),
            )),
            ["outcome", kind, number, cause, ran, rest @ ..] => {
                let (switch_failed, rest) = match rest {
                    ["switch-failed", rest @ ..] => (true, rest),
                    rest => (false, rest),
                };
                let windows = match rest {
                    [] => None,
                    ["windows", first, last] => {
                        let (first, last): (u64, u64) = (first.parse().ok()?, last.parse().ok()?);
                        if first > last {
                            return None;
                        }
                        Some((first, last))
                    }
                    _ => return None,
                };
                let number = number.parse().ok()?;
                let exit = match *kind {
                    "exit" => Exit::Code(number),
                    "signal" => Exit::Signal(number),
                    _ => return None,
                };
                let cause = match *cause {
                    "engine" => Cause::Engine,
                    "term" => Cause::Term,
                    "kill" => Cause::Kill,
                    "owner" => Cause::Owner,
                    _ => return None,
                };
                let ran = Duration::from_millis(ran.parse().ok()?);
                Some(Self::Outcome(Outcome {
                    exit,
                    cause,
                    ran,
                    switch_failed,
                    windows,
                }))
            }
            _ => None,
        }
    }
}

impl fmt::Display for Status {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ready(pid) => write!(formatter, "ready {pid}"),
            Self::Failed(Failure::OwnerGone) => formatter.write_str("failed owner"),
            Self::Failed(Failure::Stopped) => formatter.write_str("failed stopped"),
            Self::Failed(Failure::Lease(errno)) => write!(formatter, "failed lease {errno}"),
            Self::Failed(Failure::Spawn(errno)) => write!(formatter, "failed spawn {errno}"),
            Self::Switched(Phase::Idle, at) => write!(formatter, "idle {}", millis(*at)),
            Self::Switched(Phase::Load, at) => write!(formatter, "load {}", millis(*at)),
            Self::Outcome(Outcome {
                exit,
                cause,
                ran,
                switch_failed,
                windows,
            }) => {
                let (kind, number) = match exit {
                    Exit::Code(code) => ("exit", code),
                    Exit::Signal(signal) => ("signal", signal),
                };
                let cause = match cause {
                    Cause::Engine => "engine",
                    Cause::Term => "term",
                    Cause::Kill => "kill",
                    Cause::Owner => "owner",
                };
                write!(
                    formatter,
                    "outcome {kind} {number} {cause} {}",
                    millis(*ran)
                )?;
                if *switch_failed {
                    formatter.write_str(" switch-failed")?;
                }
                if let Some((first, last)) = windows {
                    write!(formatter, " windows {first} {last}")?;
                }
                Ok(())
            }
        }
    }
}

/// Whole milliseconds, saturating.
fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// Splits the complete lines off the front of `buffer`, leaving a partial last line in it. A line
/// longer than [`MAX_LINE`] is dropped whole, and so is one that is not UTF-8.
pub(crate) fn take_lines(buffer: &mut Vec<u8>) -> Vec<String> {
    let mut lines = Vec::new();
    while let Some(end) = buffer.iter().position(|byte| *byte == b'\n') {
        let line: Vec<u8> = buffer.drain(..=end).collect();
        if line.len() <= MAX_LINE
            && let Ok(text) = std::str::from_utf8(&line[..end])
        {
            lines.push(text.to_owned());
        }
    }
    if buffer.len() > MAX_LINE {
        // An overlong partial line: nothing either side writes. Drop it rather than grow.
        buffer.clear();
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_reads_back() {
        let lines = [
            Status::Ready(4242),
            Status::Failed(Failure::OwnerGone),
            Status::Failed(Failure::Stopped),
            Status::Failed(Failure::Lease(11)),
            Status::Failed(Failure::Spawn(2)),
            Status::Outcome(Outcome::steady(
                Exit::Code(1),
                Cause::Engine,
                Duration::from_millis(1500),
            )),
            Status::Outcome(Outcome::steady(
                Exit::Signal(15),
                Cause::Term,
                Duration::ZERO,
            )),
            Status::Outcome(Outcome::steady(
                Exit::Signal(9),
                Cause::Owner,
                Duration::from_secs(9),
            )),
            Status::Outcome(Outcome {
                switch_failed: true,
                ..Outcome::steady(Exit::Signal(9), Cause::Kill, Duration::from_secs(3))
            }),
            Status::Outcome(Outcome {
                windows: Some((2, 7)),
                ..Outcome::steady(Exit::Signal(15), Cause::Term, Duration::from_secs(80))
            }),
            Status::Switched(Phase::Idle, Duration::from_millis(10_500)),
            Status::Switched(Phase::Load, Duration::ZERO),
        ];
        // The longest outcome fits in a line.
        let longest = Status::Outcome(Outcome {
            switch_failed: true,
            windows: Some((u64::MAX, u64::MAX)),
            ..Outcome::steady(Exit::Signal(i32::MIN), Cause::Owner, Duration::MAX)
        });
        assert!(longest.to_string().len() < MAX_LINE, "{longest}");
        for status in lines {
            assert_eq!(Status::parse(&status.to_string()), Some(status));
        }
        for control in [Control::Term(Duration::from_secs(10)), Control::Kill] {
            assert_eq!(Control::parse(&control.to_string()), Some(control));
        }
    }

    #[test]
    fn anything_else_is_refused() {
        for line in [
            "",
            "ready",
            "ready x",
            "ready 1 2",
            "outcome exit 1 nobody 0",
            "outcome core 1 engine 0",
            "failed spawn",
            "outcome exit 1 engine 0 windows 3",
            "outcome exit 1 engine 0 windows 5 4",
            "outcome exit 1 engine 0 windows 1 2 switch-failed",
            "outcome exit 1 engine 0 bogus",
            "idle",
            "load x",
        ] {
            assert_eq!(Status::parse(line), None, "{line:?}");
        }
        for line in ["", "term", "term -1", "kill 3", "term 10 10", "stop"] {
            assert_eq!(Control::parse(line), None, "{line:?}");
        }
    }

    #[test]
    fn lines_are_split_and_bounded() {
        let mut buffer = b"kill\nterm 5\n".to_vec();
        buffer.extend(std::iter::repeat_n(b'x', MAX_LINE + 1));
        buffer.extend(b"\nter");
        assert_eq!(take_lines(&mut buffer), ["kill", "term 5"]);
        assert_eq!(buffer, b"ter");
    }
}
