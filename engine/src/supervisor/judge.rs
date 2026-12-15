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

//! The termination table (docs/architecture.md, "The termination table"): how one engine process
//! ended, from the guard's outcome, why the supervisor ended it if it did, and the positive evidence
//! the engine gave. The same functions serve the drivers and the campaign's reference classifier.

use crate::driver::opendcdiag::Exit as DiagnosticExit;
use crate::driver::ramtest::{Done, Reason};
use crate::process::{Cause, Ending, Exit, Failure, Outcome};

use super::event::{Abort, ErrorDetail, ErrorKind};

/// Why the supervisor ended a process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// The Mlucas rotation to the next length.
    Rotation,
    /// The scheduled end: the time, the rounds, a Core by Core turn, the trial's dwell.
    Scheduled,
    /// A user stop, a safety stop, or the stop of the whole run after an error or an abort.
    Stop,
    /// The watchdog or a deadline: the engine stopped answering.
    Watchdog,
    /// Mlucas kept answering but verified nothing within the watchdog bound (radix sets it
    /// skipped, and nothing else).
    Unverified,
}

/// How a process ended, for its unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// A Mlucas slice was accepted: the next length follows on the same CPU.
    Slice,
    /// It passed.
    Pass,
    /// It was stopped: not an error, not a pass.
    Stopped,
    /// It ended by itself with no error and proved nothing.
    NothingVerified,
    /// It failed; the error was reported while it ran or comes with this judgement.
    Failed,
    /// It could not run to its end.
    Aborted(Abort),
}

/// The judgement of one process: its end and, when the end itself is the error, that error.
#[derive(Clone, Debug, PartialEq)]
pub struct Judgement {
    /// Its end.
    pub end: End,
    /// The error its end is, if any (a crash, a hang, an exit that says "wrong result").
    pub error: Option<(ErrorKind, ErrorDetail)>,
}

impl Judgement {
    const fn end(end: End) -> Self {
        Self { end, error: None }
    }

    const fn error(kind: ErrorKind, detail: ErrorDetail) -> Self {
        Self {
            end: End::Failed,
            error: Some((kind, detail)),
        }
    }
}

/// What a guard's ending says before any driver rule: a process that never started, a guard that
/// failed, or the outcome to judge.
fn outcome(ending: Ending) -> Result<Outcome, Judgement> {
    match ending {
        Ending::Outcome(outcome) => Ok(outcome),
        Ending::NotStarted(Failure::Stopped) => Err(Judgement::end(End::Stopped)),
        Ending::NotStarted(Failure::OwnerGone | Failure::Lease(_) | Failure::Spawn(_)) => {
            Err(Judgement::end(End::Aborted(Abort::NotStarted)))
        }
        Ending::GuardFailed => Err(Judgement::end(End::Aborted(Abort::GuardFailed))),
    }
}

/// A process that did not end by itself: under a load pattern a failed switch, whatever its work
/// or the reason it was ended; by the watchdog a hang; otherwise what the reason allows. `None` for
/// a process that ended by itself, whose own exit is its evidence, a failed switch or not.
fn asked(asked: Option<Asked>, outcome: Outcome, verified: bool) -> Option<Judgement> {
    if matches!(outcome.cause, Cause::Engine) {
        return None;
    }
    if outcome.switch_failed {
        return Some(Judgement::end(End::Aborted(Abort::GuardFailed)));
    }
    Some(match (asked, outcome.cause) {
        (Some(Asked::Watchdog), _) => Judgement::error(ErrorKind::Hang, ErrorDetail::None),
        // It answered, so it did not hang; it proved nothing since its last verified work.
        (Some(Asked::Unverified), _) => Judgement::end(End::NothingVerified),
        (Some(Asked::Rotation), _) if verified => Judgement::end(End::Slice),
        (Some(Asked::Scheduled), _) if verified => Judgement::end(End::Pass),
        // The guard ended it because this process went away: never by our own hand.
        (_, Cause::Owner) => Judgement::end(End::Aborted(Abort::GuardFailed)),
        (Some(Asked::Rotation | Asked::Scheduled | Asked::Stop) | None, _) => {
            Judgement::end(End::Stopped)
        }
    })
}

/// A process that ended by itself outside its documented completion: a crash.
fn crash(exit: Exit) -> Judgement {
    match exit {
        Exit::Signal(signal) => Judgement::error(ErrorKind::Crash, ErrorDetail::Signal(signal)),
        Exit::Code(code) => Judgement::error(ErrorKind::Crash, ErrorDetail::Exit(code)),
    }
}

/// A Mlucas process. `verified`: it reported at least one verified radix set; `failed`: it wrote
/// a `failed` line (reported as a wrong result when it was read).
#[must_use]
pub fn mlucas(ending: Ending, by: Option<Asked>, verified: bool, failed: bool) -> Judgement {
    if failed {
        return Judgement::end(End::Failed);
    }
    let outcome = match outcome(ending) {
        Ok(outcome) => outcome,
        Err(judgement) => return judgement,
    };
    if let Some(judgement) = asked(by, outcome, verified) {
        return judgement;
    }
    match outcome.exit {
        Exit::Code(1) => Judgement::error(ErrorKind::WrongResult, ErrorDetail::None),
        // -loop 0 never ends by itself: any other exit, 0 included, is "worker crashed".
        exit @ (Exit::Code(_) | Exit::Signal(_)) => crash(exit),
    }
}

/// What OpenDCDiag's log said.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiagnosticLog {
    /// Tests that passed.
    pub passed: u64,
    /// Whether a test failed (each failure was reported when it was read).
    pub failed: bool,
    /// The final `exit:` line.
    pub exit: Option<DiagnosticExit>,
}

/// An OpenDCDiag process: it passes only with exit 0, `exit: pass`, a passed test and no failed
/// one (the gate of tests/engine-selftest.sh).
#[must_use]
pub fn diagnostic(ending: Ending, by: Option<Asked>, log: &DiagnosticLog) -> Judgement {
    if log.failed {
        return Judgement::end(End::Failed);
    }
    let outcome = match outcome(ending) {
        Ok(outcome) => outcome,
        Err(judgement) => return judgement,
    };
    if let Some(judgement) = asked(by, outcome, false) {
        return judgement;
    }
    match (outcome.exit, &log.exit) {
        (Exit::Code(0), Some(DiagnosticExit::Pass)) if log.passed > 0 => Judgement::end(End::Pass),
        (Exit::Code(0), Some(DiagnosticExit::Pass)) => Judgement::end(End::NothingVerified),
        (Exit::Code(1), Some(DiagnosticExit::Fail)) => {
            Judgement::error(ErrorKind::DiagnosticFailure, ErrorDetail::None)
        }
        (exit, _) => crash(exit),
    }
}

/// What the memory worker said.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkerLog {
    /// Whether it reported an error (each reported when it was read).
    pub failed: bool,
    /// Its `done` line.
    pub done: Option<Done>,
}

/// The memory worker: it passes only with `done` `complete`, at least one round, no error and
/// exit 0 (docs/architecture.md, "The memory test worker"); `complete` without a round (its time
/// ended first) is nothing verified.
#[must_use]
pub fn worker(ending: Ending, by: Option<Asked>, log: &WorkerLog) -> Judgement {
    let failed = log.failed || log.done.as_ref().is_some_and(|done| done.errors > 0);
    let backed_off = log
        .done
        .as_ref()
        .is_some_and(|done| done.reason.is_back_off());
    let outcome = match outcome(ending) {
        Ok(outcome) => outcome,
        Err(_) if failed => return Judgement::end(End::Failed),
        Err(judgement) => return judgement,
    };
    if matches!(outcome.cause, Cause::Engine) {
        let done = log.done.as_ref();
        return match (outcome.exit, done) {
            (_, Some(_)) | (Exit::Code(1), None) if failed => Judgement::end(End::Failed),
            (Exit::Code(0), Some(done)) if done.reason == Reason::Complete && done.rounds >= 1 => {
                Judgement::end(End::Pass)
            }
            // Its time ended before a round did: it proved nothing (a pass needs a round).
            (Exit::Code(0), Some(done)) if done.reason == Reason::Complete => {
                Judgement::end(End::NothingVerified)
            }
            (Exit::Code(0), Some(done)) if done.reason == Reason::Stopped => {
                Judgement::end(End::Stopped)
            }
            (Exit::Code(3), Some(_)) if backed_off => {
                Judgement::end(End::Aborted(Abort::ShortOfMemory))
            }
            (Exit::Code(2), None) => Judgement::end(End::Aborted(Abort::NotStarted)),
            // A valid end, then a signal or a status it does not document for it.
            (_, Some(_)) => Judgement::end(End::Aborted(Abort::WorkerEnd)),
            (exit, None) => crash(exit),
        };
    }
    if failed {
        return Judgement::end(End::Failed);
    }
    asked(by, outcome, false).unwrap_or_else(|| Judgement::end(End::Stopped))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn ended(exit: Exit, cause: Cause) -> Ending {
        Ending::Outcome(Outcome::steady(exit, cause, Duration::ZERO))
    }

    const TERM: Exit = Exit::Signal(15);

    fn switch_failed(exit: Exit, cause: Cause) -> Ending {
        Ending::Outcome(Outcome {
            switch_failed: true,
            ..Outcome::steady(exit, cause, Duration::ZERO)
        })
    }

    #[test]
    fn a_failed_switch_is_judged_after_the_engine_s_own_end_and_before_any_asked_end() {
        // The engine ended by itself: its exit is the evidence, the failed switch changes nothing.
        assert_eq!(
            mlucas(
                switch_failed(Exit::Code(1), Cause::Engine),
                None,
                true,
                false
            ),
            Judgement::error(ErrorKind::WrongResult, ErrorDetail::None)
        );
        assert_eq!(
            mlucas(
                switch_failed(Exit::Signal(11), Cause::Engine),
                None,
                true,
                false
            ),
            Judgement::error(ErrorKind::Crash, ErrorDetail::Signal(11))
        );
        // A wrong result it reported comes first too.
        assert_eq!(
            mlucas(
                switch_failed(TERM, Cause::Term),
                Some(Asked::Scheduled),
                true,
                true
            )
            .end,
            End::Failed
        );
        // Otherwise the guard's failure, whatever the work and the reason: never a pass.
        for asked in [
            None,
            Some(Asked::Scheduled),
            Some(Asked::Rotation),
            Some(Asked::Stop),
            Some(Asked::Watchdog),
            Some(Asked::Unverified),
        ] {
            for (exit, cause) in [(TERM, Cause::Term), (Exit::Signal(9), Cause::Kill)] {
                assert_eq!(
                    mlucas(switch_failed(exit, cause), asked, true, false),
                    Judgement::end(End::Aborted(Abort::GuardFailed)),
                    "{asked:?} {cause:?}"
                );
            }
        }
    }

    #[test]
    fn the_mlucas_rows() {
        let term = ended(TERM, Cause::Term);
        assert_eq!(
            mlucas(term, Some(Asked::Rotation), true, false).end,
            End::Slice
        );
        assert_eq!(
            mlucas(term, Some(Asked::Scheduled), true, false).end,
            End::Pass
        );
        assert_eq!(
            mlucas(term, Some(Asked::Stop), true, false).end,
            End::Stopped
        );
        assert_eq!(
            mlucas(term, Some(Asked::Scheduled), false, false).end,
            End::Stopped
        );
        let hang = mlucas(
            ended(Exit::Signal(9), Cause::Kill),
            Some(Asked::Watchdog),
            true,
            false,
        );
        assert_eq!(hang.error, Some((ErrorKind::Hang, ErrorDetail::None)));
        for verified in [false, true] {
            let unverified = mlucas(
                ended(Exit::Signal(9), Cause::Kill),
                Some(Asked::Unverified),
                verified,
                false,
            );
            assert_eq!(unverified, Judgement::end(End::NothingVerified));
        }
        let wrong = mlucas(ended(Exit::Code(1), Cause::Engine), None, true, false);
        assert_eq!(
            wrong.error,
            Some((ErrorKind::WrongResult, ErrorDetail::None))
        );
        assert_eq!(
            mlucas(ended(Exit::Code(1), Cause::Engine), None, true, true),
            Judgement::end(End::Failed)
        );
        let crash = mlucas(ended(Exit::Signal(11), Cause::Engine), None, true, false);
        assert_eq!(
            crash.error,
            Some((ErrorKind::Crash, ErrorDetail::Signal(11)))
        );
        for code in [0, 2] {
            let unexpected = mlucas(
                ended(Exit::Code(code), Cause::Engine),
                Some(Asked::Scheduled),
                true,
                false,
            );
            assert_eq!(
                unexpected.error,
                Some((ErrorKind::Crash, ErrorDetail::Exit(code)))
            );
        }
        assert_eq!(
            mlucas(Ending::GuardFailed, None, true, false).end,
            End::Aborted(Abort::GuardFailed)
        );
        assert_eq!(
            mlucas(Ending::NotStarted(Failure::Spawn(2)), None, false, false).end,
            End::Aborted(Abort::NotStarted)
        );
        assert_eq!(
            mlucas(
                Ending::NotStarted(Failure::Stopped),
                Some(Asked::Stop),
                false,
                false
            )
            .end,
            End::Stopped
        );
    }

    #[test]
    fn the_diagnostic_rows() {
        let pass = DiagnosticLog {
            passed: 3,
            failed: false,
            exit: Some(DiagnosticExit::Pass),
        };
        assert_eq!(
            diagnostic(ended(Exit::Code(0), Cause::Engine), None, &pass).end,
            End::Pass
        );
        let skipped = DiagnosticLog {
            passed: 0,
            ..pass.clone()
        };
        assert_eq!(
            diagnostic(ended(Exit::Code(0), Cause::Engine), None, &skipped).end,
            End::NothingVerified
        );
        let failed = DiagnosticLog {
            failed: true,
            exit: Some(DiagnosticExit::Fail),
            ..pass.clone()
        };
        assert_eq!(
            diagnostic(ended(Exit::Code(1), Cause::Engine), None, &failed).end,
            End::Failed
        );
        let cut = DiagnosticLog {
            exit: None,
            ..pass.clone()
        };
        assert_eq!(
            diagnostic(ended(Exit::Code(0), Cause::Engine), None, &cut).error,
            Some((ErrorKind::Crash, ErrorDetail::Exit(0)))
        );
        let hang = diagnostic(
            ended(Exit::Signal(9), Cause::Kill),
            Some(Asked::Watchdog),
            &cut,
        );
        assert_eq!(hang.error, Some((ErrorKind::Hang, ErrorDetail::None)));
        assert_eq!(
            diagnostic(ended(TERM, Cause::Term), Some(Asked::Stop), &cut).end,
            End::Stopped
        );
    }

    fn done(reason: Reason, errors: u64, rounds: u64) -> Done {
        Done {
            reason,
            errors,
            detailed_errors: errors,
            bit_histogram: Vec::new(),
            rounds,
            bytes: 0,
            notices: 0,
            huge_pages_kib: None,
        }
    }

    #[test]
    fn the_worker_rows() {
        let engine = |code| ended(Exit::Code(code), Cause::Engine);
        let complete = WorkerLog {
            failed: false,
            done: Some(done(Reason::Complete, 0, 1)),
        };
        assert_eq!(worker(engine(0), None, &complete).end, End::Pass);
        let no_round = WorkerLog {
            failed: false,
            done: Some(done(Reason::Complete, 0, 0)),
        };
        assert_eq!(worker(engine(0), None, &no_round).end, End::NothingVerified);
        let stopped = WorkerLog {
            failed: false,
            done: Some(done(Reason::Stopped, 0, 0)),
        };
        assert_eq!(
            worker(engine(0), Some(Asked::Stop), &stopped).end,
            End::Stopped
        );
        let swap = WorkerLog {
            failed: true,
            done: Some(done(Reason::Swap, 1, 0)),
        };
        assert_eq!(worker(engine(1), None, &swap).end, End::Failed);
        let backed = WorkerLog {
            failed: false,
            done: Some(done(Reason::Pressure, 0, 0)),
        };
        assert_eq!(
            worker(engine(3), None, &backed).end,
            End::Aborted(Abort::ShortOfMemory)
        );
        assert_eq!(
            worker(engine(2), None, &WorkerLog::default()).end,
            End::Aborted(Abort::NotStarted)
        );
        assert_eq!(
            worker(ended(Exit::Signal(9), Cause::Engine), None, &complete).end,
            End::Aborted(Abort::WorkerEnd)
        );
        assert_eq!(
            worker(engine(2), None, &complete).end,
            End::Aborted(Abort::WorkerEnd)
        );
        let crash = worker(
            ended(Exit::Signal(11), Cause::Engine),
            None,
            &WorkerLog::default(),
        );
        assert_eq!(
            crash.error,
            Some((ErrorKind::Crash, ErrorDetail::Signal(11)))
        );
        let hang = worker(
            ended(Exit::Signal(9), Cause::Kill),
            Some(Asked::Watchdog),
            &WorkerLog::default(),
        );
        assert_eq!(hang.error, Some((ErrorKind::Hang, ErrorDetail::None)));
        let killed = worker(
            ended(Exit::Signal(9), Cause::Kill),
            Some(Asked::Stop),
            &WorkerLog {
                failed: true,
                done: None,
            },
        );
        assert_eq!(killed.end, End::Failed);
        assert_eq!(
            worker(
                ended(Exit::Signal(9), Cause::Kill),
                Some(Asked::Stop),
                &WorkerLog::default()
            )
            .end,
            End::Stopped
        );
    }
}
