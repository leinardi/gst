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

//! The history as the window lists it (ui.md, "History view"): the records of `runs/` that ended,
//! read off the main thread at start after retention (rule 48), then again whenever `runs/`
//! changes. A record still live, or whose writer still holds its lease, is not listed yet: it is
//! watched, and polled every few seconds, until it ends and is saved, so a run that ends (in this
//! window or in `cautes run`) appears with its verdict without a restart, and never as interrupted.

use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock},
    time::Duration,
};

use std::collections::BTreeSet;

use engine::{
    record::{self, Entry, Keep, Standing},
    state::Outcome,
};
use gtk::{
    gio,
    glib::{self, clone, subclass::Signal},
    prelude::*,
    subclass::prelude::*,
};

/// How long changes of `runs/` are gathered before the history is read again.
const SETTLE: Duration = Duration::from_millis(500);

/// How often a record still being written is looked at again.
const POLL: Duration = Duration::from_secs(5);

/// What one read of `runs/` found.
#[derive(Debug, Default)]
pub(crate) struct Scan {
    /// Whether `runs/` is there: one removed and made again (the demo's reseeding) is watched
    /// again.
    pub(crate) present: bool,
    /// The records that ended and were saved, newest first.
    pub(crate) listed: Vec<Entry>,
    /// The records still live or still being written, with their locks as they were read.
    pub(crate) pending: Vec<Pending>,
}

/// A record not listed yet: its directory, and whether its run and its writer held their locks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pending {
    /// The record's directory.
    pub(crate) directory: PathBuf,
    /// Its locks: `live.lock`, `writer.lock`.
    pub(crate) locks: (bool, bool),
}

impl Pending {
    /// The record in `directory` with its locks as they are now. It blocks on file I/O.
    fn read(directory: PathBuf) -> Self {
        let locks = (record::is_live(&directory), record::is_writing(&directory));
        Self { directory, locks }
    }
}

/// Whether the history must be read again for `pending`, whose locks are now as `locks` reads
/// them: one changed since the read, or both are free, the record having ended (also when they
/// were already free as the read stored them, its end having come during that read).
fn needs_read(pending: &[Pending], locks: impl Fn(&Path) -> (bool, bool)) -> bool {
    pending.iter().any(|record| {
        let now = locks(&record.directory);
        now != record.locks || now == (false, false)
    })
}

/// Reads the records of `runs`: those that ended are listed, those still live or being written
/// are pending. Each record's writer lease is looked at before its result is read: a result read
/// while its writer could still publish one is not final, so that record waits for the next read
/// rather than being listed as interrupted. It blocks on file I/O.
pub(crate) fn scan(runs: &Path) -> Scan {
    let writing_before: BTreeSet<PathBuf> = std::fs::read_dir(runs)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|directory| record::is_writing(directory))
        .collect();
    let (listed, pending) = split(record::list(runs), &writing_before, record::is_writing);
    Scan {
        present: runs.is_dir(),
        listed,
        pending: pending.into_iter().map(Pending::read).collect(),
    }
}

/// `entries` split into those listed and the directories of those still pending: live as read,
/// or whose writer held its lease before (`writing_before`) or after (`writing`) they were read.
fn split(
    entries: Vec<Entry>,
    writing_before: &BTreeSet<PathBuf>,
    writing: impl Fn(&Path) -> bool,
) -> (Vec<Entry>, Vec<PathBuf>) {
    let (pending, listed): (Vec<Entry>, Vec<Entry>) = entries.into_iter().partition(|entry| {
        entry.summary.standing == Standing::Live
            || writing_before.contains(&entry.directory)
            || writing(&entry.directory)
    });
    (
        listed,
        pending.into_iter().map(|entry| entry.directory).collect(),
    )
}

/// What a change of the list is told by: each record listed, with its standing and outcome; a
/// record still being written changes nothing listed until it ends.
fn signature(listed: &[Entry]) -> Vec<(String, Standing, Option<Outcome>)> {
    listed
        .iter()
        .map(|entry| {
            (
                entry.name.clone(),
                entry.summary.standing.clone(),
                entry.summary.outcome.clone(),
            )
        })
        .collect()
}

/// Whether a change of a watched directory can change the list: a record or a result made,
/// renamed into place or removed. Appends to a journal or to the samples do not.
fn relevant(event: gio::FileMonitorEvent) -> bool {
    matches!(
        event,
        gio::FileMonitorEvent::Created
            | gio::FileMonitorEvent::Deleted
            | gio::FileMonitorEvent::MovedIn
            | gio::FileMonitorEvent::MovedOut
            | gio::FileMonitorEvent::Renamed
            | gio::FileMonitorEvent::Moved
    )
}

/// What "Clear History" did.
#[derive(Debug, Default)]
pub(crate) struct Cleared {
    /// The directories of the records removed.
    pub(crate) removed: Vec<PathBuf>,
    /// The records kept because their writer was still saving them.
    pub(crate) kept: usize,
    /// The records that could not be removed.
    pub(crate) failed: usize,
}

/// Deletes every record of `runs` it can, also one that does not read (rule 49): a live run's is
/// refused and kept, and so is one whose writer still holds its lease. It blocks on file I/O and
/// on the history's lock.
pub(crate) fn clear(runs: &Path) -> Cleared {
    let mut cleared = Cleared::default();
    let names: Vec<String> = match std::fs::read_dir(runs) {
        Ok(entries) => entries
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| record::is_run_name(name))
            .collect(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return cleared,
        Err(error) => {
            tracing::warn!(
                "The runs in {} could not be listed: {error}",
                runs.display()
            );
            cleared.failed += 1;
            return cleared;
        }
    };
    for name in names {
        match record::delete(runs, &name) {
            Ok(record::Deleted::Removed) => cleared.removed.push(runs.join(&name)),
            Ok(record::Deleted::Gone) | Err(record::DeleteError::Live) => {}
            Err(record::DeleteError::Writing) => cleared.kept += 1,
            Err(error) => {
                tracing::warn!("The run {name} was not deleted: {error}");
                cleared.failed += 1;
            }
        }
    }
    cleared
}

mod imp {
    use gtk::{prelude::*, subclass::prelude::*};

    use super::{Arc, Cell, Entry, LazyLock, PathBuf, RefCell, Signal, gio, glib};

    #[derive(Debug, Default)]
    pub struct History {
        /// The records' directory.
        pub(super) runs: RefCell<PathBuf>,
        /// The records listed, newest first.
        pub(super) listed: RefCell<Arc<Vec<Entry>>>,
        /// What the last read found, to tell a change.
        pub(super) signature: RefCell<Vec<(String, super::Standing, Option<super::Outcome>)>>,
        /// The records not listed yet, with their locks as last read: the poll reads the
        /// history again only when one of them changes.
        pub(super) pending: RefCell<Vec<super::Pending>>,
        /// Whether the history was read once.
        pub(super) loaded: Cell<bool>,
        /// The watch of `runs/`, none while `runs/` is gone.
        pub(super) monitor: RefCell<Option<gio::FileMonitor>>,
        /// The watch of the directory of `runs/`, which sees `runs/` made again.
        pub(super) parent_monitor: RefCell<Option<gio::FileMonitor>>,
        /// The watches of the records still being written.
        pub(super) watched: RefCell<Vec<(PathBuf, gio::FileMonitor)>>,
        /// The read waiting for changes to settle.
        pub(super) settling: RefCell<Option<glib::SourceId>>,
        /// The poll of the records still being written.
        pub(super) poll: RefCell<Option<glib::SourceId>>,
        /// The number of the last read asked for: only its answer is applied.
        pub(super) asked: Cell<u64>,
        /// The number of the last read answered.
        pub(super) answered: Cell<u64>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for History {
        const NAME: &'static str = "StressHistory";
        type Type = super::History;
    }

    impl ObjectImpl for History {
        fn signals() -> &'static [Signal] {
            static SIGNALS: LazyLock<Vec<Signal>> =
                LazyLock::new(|| vec![Signal::builder("changed").build()]);
            SIGNALS.as_ref()
        }

        fn dispose(&self) {
            for source in [self.settling.take(), self.poll.take()]
                .into_iter()
                .flatten()
            {
                source.remove();
            }
            for monitor in [self.monitor.take(), self.parent_monitor.take()]
                .into_iter()
                .flatten()
            {
                monitor.cancel();
            }
            for (_, monitor) in self.watched.take() {
                monitor.cancel();
            }
        }
    }
}

glib::wrapper! {
    /// The history the window lists.
    pub struct History(ObjectSubclass<imp::History>);
}

impl History {
    /// The history of the records in `runs`, not read yet.
    pub(crate) fn new(runs: PathBuf) -> Self {
        let history: Self = glib::Object::new();
        history.imp().runs.replace(runs);
        history
    }

    /// Reads the history the first time: `runs/` created when absent and watched, then the runs
    /// older than `keep` deleted (rule 48) and the rest listed, off the main thread.
    pub(crate) fn start(&self, keep: Keep) {
        let runs = self.runs();
        glib::spawn_future_local(clone!(
            #[weak(rename_to = history)]
            self,
            async move {
                let ticket = history.ask();
                let now = u64::try_from(crate::time::now().as_millisecond()).unwrap_or(0);
                let read = {
                    let runs = runs.clone();
                    gio::spawn_blocking(move || {
                        if let Err(error) = std::fs::create_dir_all(&runs) {
                            tracing::warn!("{} could not be created: {error}", runs.display());
                        }
                        let deleted = record::retain(&runs, keep, now);
                        if !deleted.is_empty() {
                            tracing::info!("{} runs older than kept deleted", deleted.len());
                        }
                        scan(&runs)
                    })
                    .await
                };
                // Watched once retention is done, so its deletions start no read; what changed
                // between the read and the watch is read again.
                history.watch();
                history.answer(ticket, read);
                history.rescan();
            }
        ));
    }

    /// Reads the history again, off the main thread; the latest read wins.
    pub(crate) fn rescan(&self) {
        let runs = self.runs();
        let ticket = self.ask();
        glib::spawn_future_local(clone!(
            #[weak(rename_to = history)]
            self,
            async move {
                let read = gio::spawn_blocking(move || scan(&runs)).await;
                history.answer(ticket, read);
            }
        ));
    }

    /// The records listed, newest first.
    pub(crate) fn listed(&self) -> Arc<Vec<Entry>> {
        Arc::clone(&self.imp().listed.borrow())
    }

    /// Whether the history was read once.
    pub(crate) fn is_loaded(&self) -> bool {
        self.imp().loaded.get()
    }

    /// Whether a read is under way or waits for changes to settle: what the views show may still
    /// change (the demo's capture waits).
    pub(crate) fn is_reading(&self) -> bool {
        let imp = self.imp();
        imp.asked.get() != imp.answered.get() || imp.settling.borrow().is_some()
    }

    /// Calls `changed` whenever the list changes, and once it is first read.
    pub(crate) fn connect_changed<F: Fn() + 'static>(&self, changed: F) -> glib::SignalHandlerId {
        self.connect_local("changed", false, move |_| {
            changed();
            None
        })
    }

    fn runs(&self) -> PathBuf {
        self.imp().runs.borrow().clone()
    }

    fn ask(&self) -> u64 {
        let imp = self.imp();
        imp.asked.set(imp.asked.get() + 1);
        imp.asked.get()
    }

    /// Applies the read `ticket` asked for, unless a later one was asked since. A first read that
    /// failed still counts as read, empty, so the views do not wait for it.
    fn answer(&self, ticket: u64, read: Result<Scan, Box<dyn std::any::Any + Send>>) {
        let imp = self.imp();
        if ticket != imp.asked.get() {
            return;
        }
        imp.answered.set(ticket);
        let scan = read.unwrap_or_else(|_| {
            tracing::error!("Reading the history panicked");
            Scan::default()
        });
        if scan.present && imp.monitor.borrow().is_none() {
            self.watch_runs();
        }
        self.follow_pending(scan.pending);
        let signature = signature(&scan.listed);
        let first = !imp.loaded.replace(true);
        if !first && *imp.signature.borrow() == signature {
            return;
        }
        imp.signature.replace(signature);
        imp.listed.replace(Arc::new(scan.listed));
        self.emit_by_name::<()>("changed", &[]);
    }

    /// Watches `runs/` and its directory: their changes, gathered for a moment, read the history
    /// again.
    fn watch(&self) {
        self.watch_runs();
        let Some(parent) = self.runs().parent().map(gio::File::for_path) else {
            return;
        };
        match parent.monitor_directory(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE) {
            Ok(monitor) => {
                let runs = gio::File::for_path(self.runs());
                monitor.connect_changed(clone!(
                    #[weak(rename_to = history)]
                    self,
                    move |_, file, _, event| {
                        if relevant(event) && file.equal(&runs) {
                            history.settle();
                        }
                    }
                ));
                self.imp().parent_monitor.replace(Some(monitor));
            }
            Err(error) => {
                tracing::debug!("The directory of the history cannot be watched: {error}");
            }
        }
    }

    /// Watches `runs/` itself; `runs/` removed lets go of its watch until it is back.
    fn watch_runs(&self) {
        let runs = gio::File::for_path(self.runs());
        match runs.monitor_directory(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE) {
            Ok(monitor) => {
                monitor.connect_changed(clone!(
                    #[weak(rename_to = history)]
                    self,
                    move |monitor, file, _, event| {
                        if event == gio::FileMonitorEvent::Deleted
                            && file.equal(&gio::File::for_path(history.runs()))
                        {
                            monitor.cancel();
                            history.imp().monitor.replace(None);
                        }
                        if relevant(event) {
                            history.settle();
                        }
                    }
                ));
                self.imp().monitor.replace(Some(monitor));
            }
            Err(error) => tracing::warn!("The history cannot be watched: {error}"),
        }
    }

    /// Reads the history again once changes have settled.
    fn settle(&self) {
        let imp = self.imp();
        if imp.settling.borrow().is_some() {
            return;
        }
        let source = glib::timeout_add_local_once(
            SETTLE,
            clone!(
                #[weak(rename_to = history)]
                self,
                move || {
                    history.imp().settling.take();
                    history.rescan();
                }
            ),
        );
        imp.settling.replace(Some(source));
    }

    /// Watches the records still live or being written, and polls their locks while there are
    /// any: a result renamed into a record is no change of `runs/`, and a lease let go is no change
    /// of any file.
    fn follow_pending(&self, pending: Vec<Pending>) {
        let imp = self.imp();
        let mut watched = imp.watched.take();
        watched.retain(|(directory, monitor)| {
            let keep = pending.iter().any(|record| record.directory == *directory);
            if !keep {
                monitor.cancel();
            }
            keep
        });
        for record in &pending {
            if watched
                .iter()
                .any(|(watching, _)| *watching == record.directory)
            {
                continue;
            }
            let file = gio::File::for_path(&record.directory);
            match file.monitor_directory(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE) {
                Ok(monitor) => {
                    monitor.connect_changed(clone!(
                        #[weak(rename_to = history)]
                        self,
                        move |_, _, _, event| {
                            if relevant(event) {
                                history.settle();
                            }
                        }
                    ));
                    watched.push((record.directory.clone(), monitor));
                }
                Err(error) => {
                    tracing::debug!("{} cannot be watched: {error}", record.directory.display());
                }
            }
        }
        imp.watched.replace(watched);
        let none = pending.is_empty();
        imp.pending.replace(pending);
        if none {
            if let Some(poll) = imp.poll.take() {
                poll.remove();
            }
        } else if imp.poll.borrow().is_none() {
            let poll = glib::timeout_add_local(
                POLL,
                clone!(
                    #[weak(rename_to = history)]
                    self,
                    #[upgrade_or]
                    glib::ControlFlow::Break,
                    move || {
                        history.poll_locks();
                        glib::ControlFlow::Continue
                    }
                ),
            );
            imp.poll.replace(Some(poll));
        }
    }

    /// Reads the locks of the records not listed yet, off the main thread, and the history again
    /// only when one of them changed: a run that ended, a writer that let go.
    fn poll_locks(&self) {
        let pending = self.imp().pending.borrow().clone();
        glib::spawn_future_local(clone!(
            #[weak(rename_to = history)]
            self,
            async move {
                let read = gio::spawn_blocking(move || {
                    needs_read(&pending, |directory| {
                        (record::is_live(directory), record::is_writing(directory))
                    })
                })
                .await;
                if read.unwrap_or(true) {
                    history.rescan();
                }
            }
        ));
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::BTreeMap,
        sync::{Condvar, Mutex},
    };

    use engine::{
        record::{FORMAT, FileSink, Origin, Recorder, RunInfo, RunPrivate, SAVE_BOUND, Sink},
        safety::Safety,
        sequence::OnFailure,
        state::{Layout, Setup, StepSetup, Verdict},
        supervisor::{EventKind, FirstError, RunEvent, StopReason},
        test::Kind,
    };
    use tempfile::TempDir;

    use super::*;

    fn info(started_unix_ms: u64) -> RunInfo {
        RunInfo {
            definition: None,
            format: FORMAT,
            title: "All Cores".to_owned(),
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
            origin: Some(Origin::Test(Kind::AllCores)),
            sensors: None,
        }
    }

    fn event(second: u64, kind: EventKind) -> RunEvent {
        RunEvent {
            generation: 1,
            at: Duration::from_secs(second),
            kind,
        }
    }

    /// A gate the writer waits at before it writes.
    type Gate = Arc<(Mutex<bool>, Condvar)>;

    fn open(gate: &Gate) {
        let (open, opened) = &**gate;
        *open.lock().expect("the gate") = true;
        opened.notify_all();
    }

    /// A sink whose writes wait at its gate.
    struct Gated {
        files: FileSink,
        gate: Gate,
    }

    impl Gated {
        fn wait(&self) {
            let (open, opened) = &*self.gate;
            let mut open = open.lock().expect("the gate");
            while !*open {
                open = opened.wait(open).expect("the gate");
            }
        }
    }

    impl Sink for Gated {
        fn journal(&mut self, line: &[u8], sync: bool) -> std::io::Result<()> {
            self.wait();
            self.files.journal(line, sync)
        }

        fn samples(&mut self, line: &[u8], flush: bool) -> std::io::Result<()> {
            self.wait();
            self.files.samples(line, flush)
        }

        fn result(&mut self, bytes: &[u8]) -> std::io::Result<()> {
            self.wait();
            self.files.result(bytes)
        }
    }

    /// A run the user stopped whose writer waits at `gate`: its result is published after the
    /// recorder's bound, once the gate opens. Its directory.
    fn saved_late(runs: &Path, gate: &Gate) -> PathBuf {
        let gate = Arc::clone(gate);
        let mut recorder =
            Recorder::create_with(runs, &info(2_000), &RunPrivate::default(), |directory| {
                Ok(Box::new(Gated {
                    files: FileSink::open(directory)?,
                    gate,
                }) as Box<dyn Sink>)
            })
            .expect("the record is created");
        recorder.record(&event(0, EventKind::Started));
        recorder.record(&event(5, EventKind::Stopping(StopReason::User)));
        recorder.record(&event(6, EventKind::Finished));
        let directory = recorder.directory().to_path_buf();
        assert!(
            recorder.finish(Duration::from_millis(50)).saved.is_err(),
            "the writer waits"
        );
        directory
    }

    /// A run the user stopped, saved in time.
    fn saved(runs: &Path) -> PathBuf {
        let mut recorder = Recorder::create(runs, &info(1_000), &RunPrivate::default())
            .expect("the record is created");
        recorder.record(&event(0, EventKind::Started));
        recorder.record(&event(5, EventKind::Stopping(StopReason::User)));
        recorder.record(&event(6, EventKind::Finished));
        let directory = recorder.directory().to_path_buf();
        recorder.finish(SAVE_BOUND).saved.expect("saved");
        directory
    }

    /// Waits until `ready` holds, at most ten seconds.
    fn until(mut ready: impl FnMut() -> bool) {
        for _ in 0..1_000 {
            if ready() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("never ready");
    }

    /// An entry named `name` in `/runs` that came to `standing`.
    fn entry(name: &str, standing: Standing, outcome: Option<engine::state::Outcome>) -> Entry {
        Entry {
            name: name.to_owned(),
            directory: PathBuf::from("/runs").join(name),
            info: info(1_000),
            summary: record::Summary {
                standing,
                outcome,
                counts: engine::state::Counts::default(),
                steps: 1,
            },
        }
    }

    #[test]
    fn a_record_whose_writer_held_its_lease_before_it_was_read_is_not_final() {
        // Read without a result while the writer could still publish one, then the lease let go
        // before the check after the read: it waits for the next read, never listed as
        // interrupted.
        let raced = entry("2000", Standing::WithoutResult, None);
        let ended = entry("1000", Standing::Ended, None);
        let live = entry("3000", Standing::Live, None);
        let writing_before: BTreeSet<PathBuf> = [raced.directory.clone()].into_iter().collect();
        let (listed, pending) = split(vec![live, raced, ended], &writing_before, |_| false);
        assert_eq!(
            listed
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>(),
            ["1000"]
        );
        assert_eq!(
            pending,
            [PathBuf::from("/runs/3000"), PathBuf::from("/runs/2000")]
        );
        // One whose lease is taken only after it was read is not final either.
        let (listed, pending) = split(
            vec![entry("4000", Standing::WithoutResult, None)],
            &BTreeSet::new(),
            |_| true,
        );
        assert!(listed.is_empty());
        assert_eq!(pending, [PathBuf::from("/runs/4000")]);
    }

    #[test]
    fn the_poll_reads_again_a_record_that_ended_or_changed() {
        let waiting = |locks| Pending {
            directory: PathBuf::from("/runs/1000"),
            locks,
        };
        // Both locks free already when the read stored them: its end came during that read.
        assert!(needs_read(&[waiting((false, false))], |_| (false, false)));
        assert!(needs_read(&[waiting((true, true))], |_| (false, true)));
        assert!(!needs_read(&[waiting((true, true))], |_| (true, true)));
        assert!(!needs_read(&[waiting((false, true))], |_| (false, true)));
        assert!(!needs_read(&[], |_| (false, false)));
    }

    #[test]
    fn a_verdict_read_again_is_a_change() {
        let outcome = |verdict| engine::state::Outcome {
            verdict,
            then: None,
            duration: Duration::from_secs(6),
            steps_ran: 1,
            steps_skipped: 0,
        };
        let interrupted = Verdict::Interrupted(engine::state::Interruption {
            after: Duration::from_secs(6),
            place: engine::state::Place {
                step: None,
                turn: None,
            },
        });
        let before = signature(&[entry(
            "1000",
            Standing::WithoutResult,
            Some(outcome(interrupted)),
        )]);
        let after = signature(&[entry(
            "1000",
            Standing::Ended,
            Some(outcome(Verdict::Stopped)),
        )]);
        assert_ne!(before, after);
    }

    #[test]
    fn a_result_published_late_is_never_listed_as_interrupted() {
        let runs = TempDir::new().expect("a temporary directory");
        let gate: Gate = Arc::default();
        let directory = saved_late(runs.path(), &gate);
        let pending = scan(runs.path());
        assert!(pending.listed.is_empty(), "{:?}", pending.listed);
        let [waiting] = pending.pending.as_slice() else {
            panic!("{:?}", pending.pending);
        };
        assert_eq!(waiting.directory, directory);
        assert!(waiting.locks.1, "its writer holds its lease");
        open(&gate);
        until(|| !record::is_writing(&directory));
        let published = scan(runs.path());
        assert_eq!(published.pending, [] as [crate::history::Pending; 0]);
        let [entry] = published.listed.as_slice() else {
            panic!("{:?}", published.listed);
        };
        assert_eq!(entry.summary.standing, Standing::Ended);
        assert_eq!(
            entry
                .summary
                .outcome
                .as_ref()
                .map(|outcome| &outcome.verdict),
            Some(&Verdict::Stopped)
        );
    }

    #[test]
    fn clearing_keeps_a_run_still_being_saved() {
        let runs = TempDir::new().expect("a temporary directory");
        let done = saved(runs.path());
        let gate: Gate = Arc::default();
        let busy = saved_late(runs.path(), &gate);
        let cleared = clear(runs.path());
        assert_eq!(cleared.removed, std::slice::from_ref(&done));
        assert_eq!(cleared.kept, 1);
        assert_eq!(cleared.failed, 0);
        assert!(!done.exists() && busy.exists());
        assert_eq!(
            crate::words::history::cleared(cleared.kept),
            "History cleared, except a run still being saved"
        );
        open(&gate);
        until(|| !record::is_writing(&busy));
        let cleared = clear(runs.path());
        assert_eq!(cleared.removed, [busy]);
        assert_eq!(cleared.kept, 0);
    }
}
