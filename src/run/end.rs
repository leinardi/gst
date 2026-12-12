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

//! How a run ended, as the window tells it (ui.md, "When a run cannot start, or its record is not
//! saved"): from what the session returned, by its exact cause.

use std::path::PathBuf;

use engine::{
    lock::{AcquireError, Refused},
    record::SaveError,
    session::{Ended, StartError},
    state::Outcome,
};

use crate::words::{kinds, run::verdict, warnings};

/// How a run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum End {
    /// It never started and nothing changes: a toast with this text.
    Refused(String),
    /// It could not start, or a later step could not: the alert "The test could not be started"
    /// with this body.
    Failed(String),
    /// The session returned with its record.
    Finished {
        /// The record's directory.
        directory: PathBuf,
        /// The verdict, if the run reached one.
        outcome: Option<Box<Outcome>>,
        /// The verdict card's line when the record was not saved.
        not_saved: Option<String>,
    },
    /// The run's thread ended without returning: the alert with no reason but the log's.
    Lost,
    /// The demo froze the machine: the run is gone, and its record, without a result, is in the
    /// history as interrupted.
    Frozen {
        /// The record's directory.
        directory: PathBuf,
    },
}

/// The end of a run that returned `returned`; `step` is the step a live sequence was in (its
/// number from 1, the steps, its test's title), for a start that fails after the run went live.
pub(crate) fn of(returned: Result<&Ended, &StartError>, step: Option<(usize, usize, &str)>) -> End {
    crate::log::session_returned(returned);
    match returned {
        Ok(ended) => End::Finished {
            directory: ended.directory.clone(),
            outcome: ended.outcome.clone().map(Box::new),
            not_saved: match &ended.saved {
                Ok(_) => None,
                Err(SaveError::NotWithin(bound)) => Some(verdict::not_saved_within(*bound)),
                Err(SaveError::Failed(reason)) => Some(verdict::not_saved(reason)),
                Err(SaveError::NotOver) => {
                    tracing::error!("The record was not saved: the run was not over");
                    Some(verdict::not_saved(&verdict::not_over()))
                }
            },
        },
        Err(StartError::Refused(reason)) => End::Refused(kinds::unavailable(reason)),
        Err(StartError::Lock(AcquireError::Refused(Refused::AlreadyRunning))) => {
            End::Refused(warnings::already_running())
        }
        Err(StartError::Lock(AcquireError::Refused(Refused::PreviousEnding))) => {
            End::Refused(verdict::still_ending())
        }
        Err(StartError::Lock(AcquireError::Io { source, .. })) => {
            End::Failed(verdict::start_failed_body(step, &source.to_string()))
        }
        Err(StartError::Record(error) | StartError::Start(error)) => {
            End::Failed(verdict::start_failed_body(step, &error.to_string()))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{io, time::Duration};

    use engine::{plan::Unavailable, record::WriterDone};

    use super::*;

    fn ended(saved: Result<Outcome, SaveError>) -> Ended {
        Ended {
            directory: PathBuf::from("/runs/a"),
            outcome: None,
            saved,
            writer: WriterDone::default(),
        }
    }

    fn not_saved(end: &End) -> Option<&str> {
        match end {
            End::Finished { not_saved, .. } => not_saved.as_deref(),
            End::Refused(_) | End::Failed(_) | End::Lost | End::Frozen { .. } => panic!("{end:?}"),
        }
    }

    #[test]
    fn each_save_error_gives_its_own_sentence() {
        let within = of(
            Ok(&ended(Err(SaveError::NotWithin(Duration::from_secs(5))))),
            None,
        );
        assert_eq!(
            not_saved(&within),
            Some("The record was not saved within 5 s")
        );
        let failed = of(
            Ok(&ended(Err(SaveError::Failed("disk full".to_owned())))),
            None,
        );
        assert_eq!(
            not_saved(&failed),
            Some("The record could not be saved: disk full")
        );
        let not_over = of(Ok(&ended(Err(SaveError::NotOver))), None);
        assert_eq!(
            not_saved(&not_over),
            Some("The record could not be saved: the run was not over")
        );
    }

    #[test]
    fn a_refusal_is_a_toast_and_a_failure_an_alert() {
        let busy = StartError::Lock(AcquireError::Refused(Refused::AlreadyRunning));
        assert_eq!(
            of(Err(&busy), None),
            End::Refused("A test is already running".to_owned())
        );
        let ending = StartError::Lock(AcquireError::Refused(Refused::PreviousEnding));
        assert_eq!(
            of(Err(&ending), None),
            End::Refused("The previous test is still ending".to_owned())
        );
        let refused = StartError::Refused(Unavailable::DiagnosticNotX86);
        assert!(matches!(of(Err(&refused), None), End::Refused(_)));
        let unwritable = StartError::Lock(AcquireError::Io {
            path: PathBuf::from("/run/user/1000/gst"),
            source: io::Error::from(io::ErrorKind::PermissionDenied),
        });
        assert_eq!(
            of(Err(&unwritable), None),
            End::Failed("permission denied".to_owned())
        );
        let later = StartError::Start(io::Error::other("no room"));
        assert_eq!(
            of(Err(&later), Some((2, 3, "Core by Core"))),
            End::Failed("Step 2 of 3, Core by Core, could not be started: no room".to_owned())
        );
    }
}
