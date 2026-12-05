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

//! What the Test view shows of the history: the last run of each test started on its own, the last
//! Quick Check, and the card for an interrupted run. The scan reads every record, so it runs off
//! the main thread.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
};

use engine::{
    record::{self, Loaded, Origin, Status},
    sequence::BuiltIn,
    state::Verdict,
    test::Kind,
};
use gtk::gio;

use crate::conditions::Tickets;

/// A run as a "Last run" caption gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LastRun {
    /// How it ended.
    pub(crate) verdict: Verdict,
    /// Its start, in milliseconds since the Unix epoch.
    pub(crate) started_unix_ms: u64,
}

/// The newest run, cut by a freeze or a restart: the card "The Last Test Did Not Finish".
#[derive(Clone, Debug)]
pub(crate) struct InterruptedRun {
    /// The record's directory name, which a dismissal stores.
    pub(crate) name: String,
    /// The record, replayed.
    pub(crate) loaded: Box<Loaded>,
}

/// What the Test view shows of the history.
#[derive(Clone, Debug, Default)]
pub(crate) struct HistoryIndex {
    /// Whether any record loads: the quick-check card's first-start wording ends with the first.
    pub(crate) has_runs: bool,
    /// The last run of each test started on its own.
    pub(crate) last_tests: BTreeMap<Kind, LastRun>,
    /// The last Quick Check.
    pub(crate) last_quick_check: Option<LastRun>,
    /// The newest record, when it has no result and was not dismissed.
    pub(crate) interrupted: Option<InterruptedRun>,
}

/// The records already reported as not loading, so each is logged once.
static REPORTED: LazyLock<Mutex<BTreeSet<PathBuf>>> = LazyLock::new(Mutex::default);

/// The scans the Test view asks for, run off the main thread: an answer older than the last one
/// applied is dropped, so a slow scan never overwrites what a newer one found (a dismissal, a run
/// that ended).
#[derive(Debug, Default)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the Test view scans the history from M4a's task 7 on"
    )
)]
pub(crate) struct Scanner {
    tickets: Tickets,
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the Test view scans the history from M4a's task 7 on"
    )
)]
impl Scanner {
    /// Scans `runs` off the main thread; `None` when a newer scan answered first.
    pub(crate) async fn scan(&self, runs: PathBuf, dismissed: String) -> Option<HistoryIndex> {
        self.answer(move || scan(&runs, &dismissed)).await
    }

    async fn answer(
        &self,
        read: impl FnOnce() -> HistoryIndex + Send + 'static,
    ) -> Option<HistoryIndex> {
        let ticket = self.tickets.issue();
        let Ok(index) = gio::spawn_blocking(read).await else {
            tracing::warn!("Scanning the history panicked");
            return None;
        };
        self.tickets.accept(ticket).then_some(index)
    }
}

/// Scans the records in `runs`. `dismissed` is the directory name of the interrupted record the
/// user dismissed, which brings no card back; a later one does (rule 46).
pub(crate) fn scan(runs: &Path, dismissed: &str) -> HistoryIndex {
    let mut index = HistoryIndex::default();
    let entries = match fs::read_dir(runs) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return index,
        Err(error) => {
            tracing::warn!(
                "The runs in {} could not be listed: {error}",
                runs.display()
            );
            return index;
        }
    };
    let mut newest: Option<(u64, String, Loaded)> = None;
    for entry in entries.flatten() {
        let directory = entry.path();
        if !directory.is_dir() {
            continue;
        }
        let loaded = match record::load(&directory) {
            Ok(loaded) => loaded,
            Err(error) => {
                report_once(&directory, &error);
                continue;
            }
        };
        index.has_runs = true;
        let name = entry.file_name().to_string_lossy().into_owned();
        let started = loaded.info.started_unix_ms;
        if let Some(verdict) = verdict(&loaded) {
            let last = LastRun {
                verdict,
                started_unix_ms: started,
            };
            match loaded.info.origin {
                Some(Origin::Test(kind)) => keep_newer(
                    index.last_tests.entry(kind).or_insert_with(|| last.clone()),
                    last,
                ),
                Some(Origin::BuiltIn(BuiltIn::QuickCheck)) => match &mut index.last_quick_check {
                    Some(kept) => keep_newer(kept, last),
                    None => index.last_quick_check = Some(last),
                },
                // A record written before the origin was kept says nothing of where it came from,
                // and none is inferred.
                Some(Origin::BuiltIn(BuiltIn::Overnight) | Origin::Sequence) | None => {}
            }
        }
        let is_newer = newest
            .as_ref()
            .is_none_or(|(kept, kept_name, _)| (started, &name) > (*kept, kept_name));
        if is_newer {
            newest = Some((started, name, loaded));
        }
    }
    index.interrupted = newest.and_then(|(_, name, loaded)| {
        (matches!(loaded.status, Status::WithoutResult) && name != dismissed).then(|| {
            InterruptedRun {
                name,
                loaded: Box::new(loaded),
            }
        })
    });
    index
}

/// How a record's run ended: its result, or what replaying it gives when it has none (an
/// interrupted run, or a failed one when it had found an error); none while it is live.
fn verdict(loaded: &Loaded) -> Option<Verdict> {
    match &loaded.status {
        Status::Ended(result) => Some(result.outcome.verdict.clone()),
        Status::WithoutResult => loaded
            .state
            .outcome()
            .map(|outcome| outcome.verdict.clone()),
        Status::Live => None,
    }
}

/// Keeps in `kept` whichever of the two started last.
fn keep_newer(kept: &mut LastRun, other: LastRun) {
    if other.started_unix_ms > kept.started_unix_ms {
        *kept = other;
    }
}

fn report_once(directory: &Path, error: &record::LoadError) {
    let first = REPORTED.lock().map_or(true, |mut reported| {
        reported.insert(directory.to_path_buf())
    });
    if first {
        tracing::warn!("The record {} is skipped: {error}", directory.display());
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeMap, rc::Rc, sync::mpsc, time::Duration};

    use gtk::glib;

    use engine::{
        record::{FORMAT, Recorder, RunInfo, SAVE_BOUND},
        safety::Safety,
        sequence::OnFailure,
        state::{Layout, Setup, StepSetup},
        supervisor::{EventKind, FirstError, RunEvent, StopReason},
    };
    use tempfile::TempDir;

    use super::*;

    fn info(title: &str, origin: Option<Origin>, started_unix_ms: u64) -> RunInfo {
        RunInfo {
            format: FORMAT,
            title: title.to_owned(),
            setup: Setup {
                steps: vec![StepSetup {
                    kind: Kind::AllCores,
                    layout: Some(Layout::Selected {
                        cpus: [0, 1].into_iter().collect(),
                    }),
                }],
                on_failure: OnFailure::GoOn,
                cpus: vec![0, 1],
                cores: BTreeMap::new(),
            },
            safety: Safety {
                limit: None,
                stop_on_battery: false,
                temperatures: Vec::new(),
            },
            first_error: FirstError::GoOn,
            started_unix_ms,
            versions: BTreeMap::new(),
            snapshot: serde_json::Value::Null,
            origin,
        }
    }

    fn event(second: u64, kind: EventKind) -> RunEvent {
        RunEvent {
            generation: 1,
            at: Duration::from_secs(second),
            kind,
        }
    }

    /// A run the user stopped, with its result.
    fn completed(runs: &Path, info: &RunInfo) -> Verdict {
        let mut recorder = Recorder::create(runs, info).expect("the record is created");
        recorder.record(&event(0, EventKind::Started));
        recorder.record(&event(5, EventKind::Stopping(StopReason::User)));
        recorder.record(&event(6, EventKind::Finished));
        let directory = recorder.directory().to_path_buf();
        let verdict = recorder
            .finish(SAVE_BOUND)
            .expect("the result is saved")
            .verdict;
        wait_unlocked(&directory);
        verdict
    }

    /// Waits until the record in `directory` is no longer live: the writer's thread lets go of its
    /// live lock as it ends, just after the recorder's end.
    fn wait_unlocked(directory: &Path) {
        for _ in 0..200 {
            if !matches!(
                record::load(directory).map(|loaded| loaded.status),
                Ok(Status::Live)
            ) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// A run cut without a result: its directory name.
    fn interrupted(runs: &Path, info: &RunInfo) -> String {
        let mut recorder = Recorder::create(runs, info).expect("the record is created");
        recorder.record(&event(0, EventKind::Started));
        recorder.record(&event(30, EventKind::Started));
        recorder.settle();
        let directory = recorder.directory().to_path_buf();
        let name = recorder
            .directory()
            .file_name()
            .expect("a directory name")
            .to_string_lossy()
            .into_owned();
        drop(recorder);
        wait_unlocked(&directory);
        name
    }

    #[test]
    fn an_empty_or_missing_directory_has_no_history() {
        let runs = TempDir::new().expect("a temporary directory");
        let index = scan(&runs.path().join("missing"), "");
        assert!(!index.has_runs);
        let index = scan(runs.path(), "");
        assert!(!index.has_runs && index.last_tests.is_empty() && index.interrupted.is_none());
    }

    #[test]
    fn the_last_run_of_each_test_on_its_own() {
        let runs = TempDir::new().expect("a temporary directory");
        let all_cores = Some(Origin::Test(Kind::AllCores));
        completed(runs.path(), &info("All Cores", all_cores, 1_000));
        let verdict = completed(runs.path(), &info("All Cores", all_cores, 3_000));
        completed(runs.path(), &info("All Cores", all_cores, 2_000));
        // A one-step sequence of the user's named like the test is not a run of the test.
        completed(
            runs.path(),
            &info("All Cores", Some(Origin::Sequence), 4_000),
        );
        let index = scan(runs.path(), "");
        assert!(index.has_runs);
        assert_eq!(
            index.last_tests.get(&Kind::AllCores),
            Some(&LastRun {
                verdict,
                started_unix_ms: 3_000
            })
        );
        assert_eq!(index.last_tests.len(), 1);
        assert!(index.last_quick_check.is_none());
        assert!(index.interrupted.is_none(), "the newest run has a result");
    }

    #[test]
    fn an_interrupted_quick_check_is_the_last_quick_check_and_the_card() {
        let runs = TempDir::new().expect("a temporary directory");
        let quick_check = Some(Origin::BuiltIn(BuiltIn::QuickCheck));
        completed(runs.path(), &info("Quick Check", quick_check, 1_000));
        let name = interrupted(runs.path(), &info("Quick Check", quick_check, 2_000));
        let index = scan(runs.path(), "");
        let last = index.last_quick_check.expect("a last quick check");
        assert_eq!(last.started_unix_ms, 2_000);
        assert!(
            matches!(last.verdict, Verdict::Interrupted(_)),
            "{:?}",
            last.verdict
        );
        let card = index.interrupted.expect("the card");
        assert_eq!(card.name, name);
        assert_eq!(card.loaded.info.title, "Quick Check");
    }

    #[test]
    fn an_older_record_gives_no_caption_but_still_the_card() {
        let runs = TempDir::new().expect("a temporary directory");
        completed(
            runs.path(),
            &info("All Cores", Some(Origin::Test(Kind::AllCores)), 1_000),
        );
        let name = interrupted(runs.path(), &info("All Cores", None, 2_000));
        let index = scan(runs.path(), "");
        assert_eq!(
            index
                .last_tests
                .get(&Kind::AllCores)
                .map(|last| last.started_unix_ms),
            Some(1_000),
            "the record without an origin counts for no caption"
        );
        assert_eq!(index.interrupted.map(|card| card.name), Some(name));
    }

    #[test]
    fn a_newer_completed_run_means_no_card() {
        let runs = TempDir::new().expect("a temporary directory");
        interrupted(
            runs.path(),
            &info("Core by Core", Some(Origin::Test(Kind::CoreByCore)), 1_000),
        );
        completed(
            runs.path(),
            &info("Memory", Some(Origin::Test(Kind::Memory)), 2_000),
        );
        let index = scan(runs.path(), "");
        assert!(index.interrupted.is_none());
        assert!(
            index.last_tests.contains_key(&Kind::CoreByCore),
            "it is still a last run"
        );
    }

    #[test]
    fn a_dismissed_card_stays_away_until_a_later_interruption() {
        let runs = TempDir::new().expect("a temporary directory");
        let origin = Some(Origin::Test(Kind::CoreByCore));
        let first = interrupted(runs.path(), &info("Core by Core", origin, 1_000));
        assert!(scan(runs.path(), &first).interrupted.is_none());
        let second = interrupted(runs.path(), &info("Core by Core", origin, 2_000));
        assert_eq!(
            scan(runs.path(), &first).interrupted.map(|card| card.name),
            Some(second)
        );
    }

    #[test]
    fn a_broken_record_is_skipped() {
        let runs = TempDir::new().expect("a temporary directory");
        let broken = runs.path().join("broken");
        fs::create_dir(&broken).expect("a directory");
        fs::write(broken.join("run.json"), "{ not json").expect("written");
        completed(
            runs.path(),
            &info("All Cores", Some(Origin::Test(Kind::AllCores)), 1_000),
        );
        let index = scan(runs.path(), "");
        assert!(index.last_tests.contains_key(&Kind::AllCores));
        assert!(index.interrupted.is_none());
    }

    #[test]
    fn an_older_scan_answering_late_is_dropped() {
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                let scanner = Rc::new(Scanner::default());
                let (release, held) = mpsc::channel::<()>();
                let older = context.spawn_local({
                    let scanner = Rc::clone(&scanner);
                    async move {
                        scanner
                            .answer(move || {
                                held.recv().ok();
                                HistoryIndex::default()
                            })
                            .await
                    }
                });
                let newer = context.spawn_local({
                    let scanner = Rc::clone(&scanner);
                    async move {
                        scanner
                            .answer(|| HistoryIndex {
                                has_runs: true,
                                ..HistoryIndex::default()
                            })
                            .await
                    }
                });
                let newer = context.block_on(newer).expect("not cancelled");
                assert!(newer.is_some_and(|index| index.has_runs));
                release.send(()).expect("the older scan waits");
                let older = context.block_on(older).expect("not cancelled");
                assert!(
                    older.is_none(),
                    "the older scan answered after the newer one"
                );
                let missing = TempDir::new().expect("a temporary directory");
                let latest = context
                    .block_on(scanner.scan(missing.path().join("runs"), String::new()))
                    .expect("the latest scan applies");
                assert!(!latest.has_runs);
            })
            .expect("the context is free");
    }
}
