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

//! The records as a history: listed with a summary each, deleted, and pruned by age (rule 48).
//! Every change to `runs/` that could meet another goes through `runs/.history.lock`: a start
//! holds it shared while it builds its record, a deletion or a clean-up exclusive, so that two
//! processes (the window and `cautes`) take turns and none sees a record half made or half removed.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
    time::Duration,
};

use rustix::{fs::FlockOperation, io::Errno};

use super::{LIVE, LoadError, Origin, RunInfo, Status, WRITER, read};
use crate::{
    sequence::BuiltIn,
    state::{Counts, Outcome},
    test::Kind,
};

/// The history's lock, in `runs/`.
pub(super) const HISTORY_LOCK: &str = ".history.lock";
/// The prefix of a record being made.
pub(super) const CREATING: &str = ".creating-";
/// The prefix of a record being deleted.
pub(super) const DELETING: &str = ".deleting-";

/// How the history's lock is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hold {
    /// By a start, beside other starts.
    Shared,
    /// By a deletion or a clean-up, alone.
    Exclusive,
}

/// Takes the history's lock of `runs`, waiting for it: never on the main thread of an
/// application.
pub(super) fn lock(runs: &Path, hold: Hold) -> io::Result<File> {
    let file = open_lock(runs)?;
    let operation = match hold {
        Hold::Shared => FlockOperation::LockShared,
        Hold::Exclusive => FlockOperation::LockExclusive,
    };
    rustix::fs::flock(&file, operation)?;
    Ok(file)
}

/// Takes the history's lock of `runs` exclusively if nobody holds it.
fn try_lock(runs: &Path) -> io::Result<Option<File>> {
    let file = open_lock(runs)?;
    match rustix::fs::flock(&file, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(Some(file)),
        Err(Errno::WOULDBLOCK) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn open_lock(runs: &Path) -> io::Result<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(runs.join(HISTORY_LOCK))
}

/// Whether `name` is a name the record itself gives a run's directory: the start in milliseconds,
/// then `-2` and on when it was taken.
#[must_use]
pub fn is_run_name(name: &str) -> bool {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    match name.split_once('-') {
        Some((start, suffix)) => digits(start) && digits(suffix),
        None => digits(name),
    }
}

/// A lock of a record, tried without waiting.
enum RecordLock {
    /// Taken: held until dropped.
    Taken(#[expect(dead_code, reason = "held for its lock, never read")] File),
    /// The record has no such file: written before it was kept.
    Absent,
    /// Someone holds it.
    Held,
}

/// Takes the lock `name` of the record in `directory` exclusively, without waiting.
fn take_record_lock(directory: &Path, name: &str) -> io::Result<RecordLock> {
    let file = match File::open(directory.join(name)) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(RecordLock::Absent),
        Err(error) => return Err(error),
    };
    match rustix::fs::flock(&file, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(RecordLock::Taken(file)),
        Err(Errno::WOULDBLOCK) => Ok(RecordLock::Held),
        Err(error) => Err(error.into()),
    }
}

/// Whether someone holds the lock `name` of the record in `directory`.
pub(super) fn is_held(directory: &Path, name: &str) -> bool {
    File::open(directory.join(name)).is_ok_and(|lock| {
        rustix::fs::flock(&lock, FlockOperation::NonBlockingLockShared) == Err(Errno::WOULDBLOCK)
    })
}

/// Whether the writer of the record in `directory` may still write: its lease is held. A record
/// written before the lease has none, and counts on [`LIVE`] alone.
#[must_use]
pub fn is_writing(directory: &Path) -> bool {
    is_held(directory, WRITER)
}

/// What a record's run came to, as the history lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    /// A live run holds it.
    Live,
    /// The run ended and its verdict was saved.
    Ended,
    /// No run holds it and it has no readable verdict: the run was cut.
    WithoutResult,
}

/// A record's summary: what a row of the history shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    /// What the run came to.
    pub standing: Standing,
    /// The verdict (with an aborted run's reason), the duration and the steps that ran; none
    /// while the run is live.
    pub outcome: Option<Outcome>,
    /// The errors found.
    pub counts: Counts,
    /// The run's steps.
    pub steps: usize,
}

/// A record in the history.
#[derive(Clone, Debug)]
pub struct Entry {
    /// Its directory's name.
    pub name: String,
    /// Its directory.
    pub directory: PathBuf,
    /// `run.json`.
    pub info: RunInfo,
    /// What it came to.
    pub summary: Summary,
}

/// The records already reported as not loading, so each is logged once.
static REPORTED: LazyLock<Mutex<BTreeSet<PathBuf>>> = LazyLock::new(Mutex::default);

fn report_once(directory: &Path, error: &LoadError) {
    let first = REPORTED.lock().map_or(true, |mut reported| {
        reported.insert(directory.to_path_buf())
    });
    if first {
        tracing::warn!("The record {} is skipped: {error}", directory.display());
    }
}

/// The records in `runs`, newest first, each with its summary. For a record with a result only
/// `run.json` and `result.json` are read; the journal is replayed only for one without. A
/// record that does not read is logged once and left out; a directory whose name starts with a
/// dot (a record being made or deleted) is never listed. When nobody else holds the history's
/// lock, the leftovers of a start or a deletion that crashed are removed first. It blocks on file
/// I/O.
#[must_use]
pub fn list(runs: &Path) -> Vec<Entry> {
    let names = match fs::read_dir(runs) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Vec::new(),
        Err(error) => {
            tracing::warn!(
                "The runs in {} could not be listed: {error}",
                runs.display()
            );
            return Vec::new();
        }
    };
    let names: Vec<String> = names
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    if names
        .iter()
        .any(|name| name.starts_with('.') && name != HISTORY_LOCK)
    {
        clean_up(runs, &names);
    }
    let mut entries: Vec<Entry> = names
        .into_iter()
        .filter(|name| !name.starts_with('.'))
        .filter_map(|name| {
            let directory = runs.join(&name);
            if !directory.is_dir() {
                return None;
            }
            match entry(&directory, name) {
                Ok(entry) => Some(entry),
                // A record deleted while it was read is no broken one.
                Err(_) if !directory.exists() => None,
                Err(error) => {
                    report_once(&directory, &error);
                    None
                }
            }
        })
        .collect();
    entries.sort_by(|newer, older| {
        (older.info.started_unix_ms, &older.name).cmp(&(newer.info.started_unix_ms, &newer.name))
    });
    entries
}

fn entry(directory: &Path, name: String) -> Result<Entry, LoadError> {
    let info = read::read_info(directory)?;
    let steps = info.setup.steps.len();
    let summary = if super::is_live(directory) {
        Summary {
            standing: Standing::Live,
            outcome: None,
            counts: Counts::default(),
            steps,
        }
    } else if let Some(result) = read::read_result(directory)? {
        Summary {
            standing: Standing::Ended,
            outcome: Some(result.outcome),
            counts: result.counts,
            steps,
        }
    } else {
        let loaded = super::load(directory)?;
        Summary {
            standing: match loaded.status {
                Status::Live => Standing::Live,
                Status::Ended(_) => Standing::Ended,
                Status::WithoutResult => Standing::WithoutResult,
            },
            outcome: loaded.state.outcome().cloned(),
            counts: loaded.state.counts(),
            steps,
        }
    };
    Ok(Entry {
        name,
        directory: directory.to_path_buf(),
        info,
        summary,
    })
}

/// Removes, under the history's lock and only when nobody else holds it, what a crash left in
/// `runs`: a record being made whose start no longer holds its live lock, and a record being
/// deleted. Only real directories (never a symbolic link) whose name is one the record gives are
/// touched.
fn clean_up(runs: &Path, names: &[String]) {
    let Ok(Some(_history)) = try_lock(runs) else {
        return;
    };
    for name in names {
        let (creating, run) = if let Some(run) = name.strip_prefix(CREATING) {
            (true, run)
        } else if let Some(run) = name.strip_prefix(DELETING) {
            (false, run)
        } else {
            continue;
        };
        if !is_run_name(run) {
            continue;
        }
        let directory = runs.join(name);
        let is_directory = fs::symlink_metadata(&directory).is_ok_and(|meta| meta.is_dir());
        if !is_directory || (creating && is_held(&directory, LIVE)) {
            continue;
        }
        if let Err(error) = fs::remove_dir_all(&directory) {
            tracing::warn!("{} could not be removed: {error}", directory.display());
        }
    }
}

/// What [`delete`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deleted {
    /// The record was removed.
    Removed,
    /// There was no such record: someone else removed it first.
    Gone,
}

/// Why a record was not deleted.
#[derive(Debug, thiserror::Error)]
pub enum DeleteError {
    /// The name is not one the record gives a run.
    #[error("{0} is not the name of a run")]
    NotARun(String),
    /// A live run holds the record.
    #[error("the run is still going on")]
    Live,
    /// The record's writer may still write to it.
    #[error("the run's record is still being written")]
    Writing,
    /// A file could not be locked, renamed or removed.
    #[error("{path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
}

/// Deletes the record `name` in `runs`. It takes the history's lock, then the record's live
/// lock and its writer's lease, and holds all three while it renames the record out of the
/// history (`.deleting-<name>`) and removes it, so that a crash halfway never leaves a half
/// record to list. It waits for the history's lock: never on the main thread of an application.
///
/// # Errors
///
/// [`DeleteError`]: a name the record never gives, a run or a writer that still holds the
/// record, or a file that could not be locked, renamed or removed.
pub fn delete(runs: &Path, name: &str) -> Result<Deleted, DeleteError> {
    if !is_run_name(name) {
        return Err(DeleteError::NotARun(name.to_owned()));
    }
    let io = |path: &Path| {
        let path = path.to_path_buf();
        move |source| DeleteError::Io { path, source }
    };
    let _history = match lock(runs, Hold::Exclusive) {
        Ok(history) => history,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Deleted::Gone),
        Err(error) => return Err(io(&runs.join(HISTORY_LOCK))(error)),
    };
    let directory = runs.join(name);
    match fs::symlink_metadata(&directory) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return Err(DeleteError::NotARun(name.to_owned())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Deleted::Gone),
        Err(error) => return Err(io(&directory)(error)),
    }
    let live = take_record_lock(&directory, LIVE).map_err(io(&directory.join(LIVE)))?;
    if matches!(live, RecordLock::Held) {
        return Err(DeleteError::Live);
    }
    let writer = take_record_lock(&directory, WRITER).map_err(io(&directory.join(WRITER)))?;
    if matches!(writer, RecordLock::Held) {
        return Err(DeleteError::Writing);
    }
    let deleting = runs.join(format!("{DELETING}{name}"));
    fs::rename(&directory, &deleting).map_err(io(&directory))?;
    super::sync_dir(runs).map_err(io(runs))?;
    fs::remove_dir_all(&deleting).map_err(io(&deleting))?;
    drop((live, writer));
    Ok(Deleted::Removed)
}

/// "Keep Runs" (Preferences › Data): how long a run is kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Keep {
    /// "Forever".
    #[default]
    Forever,
    /// "For a year": 365 days.
    Year,
    /// "For 3 months": 91 days.
    ThreeMonths,
    /// "For a month": 30 days.
    Month,
}

impl Keep {
    /// How long a run is kept; none for ever.
    #[must_use]
    pub const fn period(self) -> Option<Duration> {
        const DAY: u64 = 24 * 60 * 60;
        match self {
            Self::Forever => None,
            Self::Year => Some(Duration::from_secs(365 * DAY)),
            Self::ThreeMonths => Some(Duration::from_secs(91 * DAY)),
            Self::Month => Some(Duration::from_secs(30 * DAY)),
        }
    }
}

/// What a run is the newest of, for retention: its origin, or its title for a record without
/// one. Two user sequences of different names are different keys.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Test(Kind),
    BuiltIn(BuiltIn),
    Sequence(String),
    Title(String),
}

fn key(info: &RunInfo) -> Key {
    match info.origin {
        Some(Origin::Test(kind)) => Key::Test(kind),
        Some(Origin::BuiltIn(built_in)) => Key::BuiltIn(built_in),
        Some(Origin::Sequence) => Key::Sequence(info.title.clone()),
        None => Key::Title(info.title.clone()),
    }
}

/// Deletes the runs of `runs` that started before `now_unix_ms` less `keep` (rule 48), through
/// [`delete`]; the names deleted. Never a live run or one whose writer may still write: those
/// are protected on their own and do not count as the newest of their key. Never the newest of
/// the other runs of each key (the test, the built-in sequence, the user's sequence by name, or
/// the title of a record without an origin), so that "Last run" stays true. It blocks on file I/O.
#[must_use]
pub fn retain(runs: &Path, keep: Keep, now_unix_ms: u64) -> Vec<String> {
    let Some(period) = keep.period() else {
        return Vec::new();
    };
    let period_ms = u64::try_from(period.as_millis()).unwrap_or(u64::MAX);
    let cutoff = now_unix_ms.saturating_sub(period_ms);
    let settled: Vec<Entry> = list(runs)
        .into_iter()
        .filter(|entry| entry.summary.standing != Standing::Live && !is_writing(&entry.directory))
        .collect();
    // The list is newest first: the first of each key is its newest.
    let mut newest: BTreeMap<Key, &str> = BTreeMap::new();
    for entry in &settled {
        newest.entry(key(&entry.info)).or_insert(&entry.name);
    }
    let kept: BTreeSet<&str> = newest.into_values().collect();
    settled
        .iter()
        .filter(|entry| entry.info.started_unix_ms < cutoff && !kept.contains(entry.name.as_str()))
        .filter_map(|entry| match delete(runs, &entry.name) {
            Ok(Deleted::Removed) => Some(entry.name.clone()),
            Ok(Deleted::Gone) => None,
            Err(error) => {
                tracing::warn!("The run {} was not deleted: {error}", entry.name);
                None
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_names_the_record_gives_are_run_names() {
        for name in ["1765400000000", "1765400000000-2", "0-15"] {
            assert!(is_run_name(name), "{name}");
        }
        for name in [
            "", "-2", "12-", "12-a", "../12", "12/3", ".12", "12-2-3", "a12",
        ] {
            assert!(!is_run_name(name), "{name}");
        }
    }
}
