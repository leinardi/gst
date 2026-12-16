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

//! One active run per user (docs/architecture.md, "One run at a time"): two lock files in
//! `$XDG_RUNTIME_DIR/cautes/`. The supervisor holds `active-run.lock` exclusively for the whole run;
//! every guard holds `engines.lock` shared from before it starts its engine until it has reaped
//! everything, through a descriptor the engine inherits. A start takes `active-run.lock` and then
//! `engines.lock`, both exclusively and without waiting, and releases the second before it spawns
//! its guards: while the engines of a run whose owner was killed are still ending, the second
//! fails and the start is refused.
//!
//! The guarantee holds within one lock domain, the runtime directory as the process sees it:
//! each installed Flatpak profile has its own, and so has a native build.

use std::fmt;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use rustix::fs::FlockOperation;
use rustix::io::Errno;

/// The directory of the locks below the runtime directory.
pub const DIRECTORY: &str = "cautes";
/// The lock the supervisor of the active run holds.
pub const ACTIVE_RUN: &str = "active-run.lock";
/// The lock the guards hold shared, through their engines.
pub const ENGINES: &str = "engines.lock";

/// How many times a start tries the active-run lock, and the pause between tries: a probe of
/// [`another_run`] holds it shared for well under a millisecond.
const PROBE_TRIES: u32 = 5;
const PROBE_PAUSE: std::time::Duration = std::time::Duration::from_millis(2);

/// Why a start is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Another run holds the active-run lock.
    AlreadyRunning,
    /// The engines of an earlier run are still ending.
    PreviousEnding,
}

impl fmt::Display for Refused {
    /// The text ui.md gives the refusal.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::AlreadyRunning => "A test is already running",
            Self::PreviousEnding => "The previous test is still ending",
        })
    }
}

/// Why the locks could not be taken.
#[derive(Debug, thiserror::Error)]
pub enum AcquireError {
    /// Another run, or the end of one, holds them.
    #[error("{0}")]
    Refused(Refused),
    /// The directory or a lock file could not be made or opened.
    #[error("the run locks in {path}: {source}")]
    Io {
        /// The file or directory.
        path: PathBuf,
        /// The error.
        source: io::Error,
    },
}

/// The active-run lock, held until dropped, and until every handle [`ActiveRun::share`] made of
/// it is dropped too.
#[derive(Debug)]
pub struct ActiveRun {
    held: File,
    engines: PathBuf,
    /// A trial's lock of its CPU, never read: held until dropped.
    _cpu: Option<File>,
}

impl ActiveRun {
    /// Takes the run locks in `runtime`/[`DIRECTORY`], making the directory (mode 0700) and the
    /// files if needed.
    ///
    /// # Errors
    ///
    /// [`AcquireError::Refused`] when another run holds them or its engines are still ending;
    /// [`AcquireError::Io`] when they cannot be made or opened.
    pub fn acquire(runtime: &Path) -> Result<Self, AcquireError> {
        let directory = runtime.join(DIRECTORY);
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&directory)
            .map_err(|source| AcquireError::Io {
                path: directory.clone(),
                source,
            })?;
        let active = open(&directory.join(ACTIVE_RUN))?;
        // A probe of `another_run` holds it shared for an instant: a few tries see past it.
        let mut taken = false;
        for _ in 0..PROBE_TRIES {
            taken = try_exclusive(&active, &directory.join(ACTIVE_RUN))?;
            if taken {
                break;
            }
            std::thread::sleep(PROBE_PAUSE);
        }
        if !taken {
            return Err(AcquireError::Refused(Refused::AlreadyRunning));
        }
        let engines = directory.join(ENGINES);
        let probe = open(&engines)?;
        if !try_exclusive(&probe, &engines)? {
            return Err(AcquireError::Refused(Refused::PreviousEnding));
        }
        // Released here, before any guard of this run takes it shared.
        drop(probe);
        Ok(Self {
            held: active,
            engines,
            _cpu: None,
        })
    }

    /// The locks of a trial of the harness on `cpu` (`engine::trial`): the machine's active-run
    /// lock shared, so that trials on several CPUs run side by side but no run starts while one
    /// lives, nor a trial while a run does; `trial-cpu<N>.lock` exclusive, one trial per CPU; and
    /// the machine's engines lock for its guards, so that a run is refused until its engines have
    /// ended. Unlike a run's, a trial's start cannot tell the engines of a run whose owner was
    /// killed from those of another trial, so it does not wait for them.
    ///
    /// # Errors
    ///
    /// [`AcquireError::Refused`] while a run holds the machine, or a trial the CPU;
    /// [`AcquireError::Io`] when the locks cannot be made or opened.
    pub fn acquire_trial(runtime: &Path, cpu: u32) -> Result<Self, AcquireError> {
        let directory = runtime.join(DIRECTORY);
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&directory)
            .map_err(|source| AcquireError::Io {
                path: directory.clone(),
                source,
            })?;
        let path = directory.join(ACTIVE_RUN);
        let active = open(&path)?;
        match rustix::fs::flock(&active, FlockOperation::NonBlockingLockShared) {
            Ok(()) => {}
            Err(Errno::WOULDBLOCK) => return Err(AcquireError::Refused(Refused::AlreadyRunning)),
            Err(error) => {
                return Err(AcquireError::Io {
                    path,
                    source: error.into(),
                });
            }
        }
        let path = directory.join(format!("trial-cpu{cpu}.lock"));
        let own = open(&path)?;
        if !try_exclusive(&own, &path)? {
            return Err(AcquireError::Refused(Refused::AlreadyRunning));
        }
        // Made if needed, for the guards to lease.
        let engines = directory.join(ENGINES);
        drop(open(&engines)?);
        Ok(Self {
            held: active,
            engines,
            _cpu: Some(own),
        })
    }

    /// Another handle on the same hold, for one start of the supervisor within a run of several
    /// (a sequence): a flock belongs to the open file description, which the duplicate shares, so
    /// the lock stays held until this handle and every share of it are dropped, and no other run
    /// can start between two steps.
    ///
    /// # Errors
    ///
    /// The descriptor could not be duplicated.
    pub fn share(&self) -> io::Result<Self> {
        Ok(Self {
            held: self.held.try_clone()?,
            engines: self.engines.clone(),
            _cpu: None,
        })
    }

    /// The engines lock, for the guards.
    #[must_use]
    pub fn engines(&self) -> &Path {
        &self.engines
    }
}

/// Whether another run holds the locks in `runtime`, or its engines are still ending: the warning
/// "A test is already running". It holds the active-run lock shared, never exclusive, for an
/// instant: a start that meets it tries again (`acquire`). An error reading the locks counts as no
/// run, which the start itself then reports.
#[must_use]
pub fn another_run(runtime: &Path) -> bool {
    let directory = runtime.join(DIRECTORY);
    let (Ok(active), Ok(engines)) = (
        open(&directory.join(ACTIVE_RUN)),
        open(&directory.join(ENGINES)),
    ) else {
        return false;
    };
    let shared = rustix::fs::flock(&active, FlockOperation::NonBlockingLockShared);
    if shared == Err(Errno::WOULDBLOCK) {
        return true;
    }
    // No run can start while this probe holds the active-run lock shared, so no guard takes a
    // lease meanwhile.
    try_exclusive(&engines, &directory.join(ENGINES)).is_ok_and(|taken| !taken)
}

fn open(path: &Path) -> Result<File, AcquireError> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|source| AcquireError::Io {
            path: path.to_path_buf(),
            source,
        })
}

/// Takes an exclusive lock without waiting; whether it was taken.
fn try_exclusive(file: &File, path: &Path) -> Result<bool, AcquireError> {
    match rustix::fs::flock(file, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(true),
        Err(Errno::WOULDBLOCK) => Ok(false),
        Err(error) => Err(AcquireError::Io {
            path: path.to_path_buf(),
            source: error.into(),
        }),
    }
}

/// The runtime directory of this process: `$XDG_RUNTIME_DIR`.
#[must_use]
pub fn runtime_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|directory| !directory.is_empty())
        .map(PathBuf::from)
        .filter(|directory| fs::metadata(directory).is_ok_and(|metadata| metadata.is_dir()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trials_run_side_by_side_but_never_beside_a_run() {
        let runtime = tempfile::tempdir().unwrap();
        let first = ActiveRun::acquire_trial(runtime.path(), 0).unwrap();
        let second = ActiveRun::acquire_trial(runtime.path(), 1).unwrap();
        // One trial per CPU, and no run while a trial lives.
        assert!(ActiveRun::acquire_trial(runtime.path(), 0).is_err());
        assert!(matches!(
            ActiveRun::acquire(runtime.path()),
            Err(AcquireError::Refused(Refused::AlreadyRunning))
        ));
        assert_eq!(
            first.engines(),
            runtime.path().join(DIRECTORY).join(ENGINES)
        );
        drop((first, second));
        // No trial while a run does.
        let run = ActiveRun::acquire(runtime.path()).unwrap();
        assert!(matches!(
            ActiveRun::acquire_trial(runtime.path(), 0),
            Err(AcquireError::Refused(Refused::AlreadyRunning))
        ));
        drop(run);
        drop(ActiveRun::acquire_trial(runtime.path(), 0).unwrap());
    }

    #[test]
    fn a_share_holds_the_lock_until_every_handle_is_dropped() {
        let runtime = tempfile::tempdir().unwrap();
        let run = ActiveRun::acquire(runtime.path()).unwrap();
        let step = run.share().unwrap();
        drop(step);
        assert!(ActiveRun::acquire(runtime.path()).is_err());
        let step = run.share().unwrap();
        drop(run);
        assert!(ActiveRun::acquire(runtime.path()).is_err());
        drop(step);
        drop(ActiveRun::acquire(runtime.path()).unwrap());
    }

    #[test]
    fn a_second_start_is_refused_until_the_first_ends() {
        let runtime = tempfile::tempdir().unwrap();
        let first = ActiveRun::acquire(runtime.path()).unwrap();
        assert!(matches!(
            ActiveRun::acquire(runtime.path()),
            Err(AcquireError::Refused(Refused::AlreadyRunning))
        ));
        assert!(another_run(runtime.path()));
        drop(first);
        assert!(!another_run(runtime.path()));
        // A probe that holds the lock shared does not refuse a start.
        let active = File::open(runtime.path().join(DIRECTORY).join(ACTIVE_RUN)).unwrap();
        rustix::fs::flock(&active, FlockOperation::LockShared).unwrap();
        let probe = std::thread::spawn(move || {
            std::thread::sleep(PROBE_PAUSE);
            drop(active);
        });
        let during = ActiveRun::acquire(runtime.path()).unwrap();
        probe.join().unwrap();
        drop(during);
        let second = ActiveRun::acquire(runtime.path()).unwrap();
        assert!(second.engines().ends_with("cautes/engines.lock"));
    }

    #[test]
    fn engines_still_ending_refuse_a_start() {
        let runtime = tempfile::tempdir().unwrap();
        let run = ActiveRun::acquire(runtime.path()).unwrap();
        let lease = File::open(run.engines()).unwrap();
        rustix::fs::flock(&lease, FlockOperation::LockShared).unwrap();
        drop(run);
        assert!(matches!(
            ActiveRun::acquire(runtime.path()),
            Err(AcquireError::Refused(Refused::PreviousEnding))
        ));
        drop(lease);
        assert!(ActiveRun::acquire(runtime.path()).is_ok());
    }
}
