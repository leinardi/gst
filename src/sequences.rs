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

//! The sequences of the Test view: the two built-ins and the user's files in the profile's
//! directory, loaded off the main thread, and the one queue that saves and deletes them, off the
//! main thread too (architecture.md, "Persistence").

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::Duration,
};

use engine::sequence::{BuiltIn, Sequence, file};
use machine::time::{Clock, SystemClock};

/// How long the queue waits after an edit before it writes, so quick edits are written once.
pub(crate) const DEBOUNCE: Duration = Duration::from_millis(500);

/// A sequence of the user's, with the file it lives in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stored {
    /// Its file, named once when the sequence is made and never after its name.
    pub(crate) file: PathBuf,
    /// The sequence.
    pub(crate) sequence: Sequence,
}

/// The built-in sequences, in the order of the Test view.
pub(crate) fn built_ins() -> [Sequence; 3] {
    BuiltIn::ALL.map(BuiltIn::sequence)
}

/// The user's sequences in `directory`, sorted by name. A file that does not load is kept as it
/// is, reported in the log and left out. It blocks on file I/O.
pub(crate) fn load_all(directory: &Path) -> Vec<Stored> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Vec::new(),
        Err(error) => {
            tracing::warn!(
                "The sequences in {} could not be listed: {error}",
                directory.display()
            );
            return Vec::new();
        }
    };
    let mut stored: Vec<Stored> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "toml")
        })
        .filter_map(|path| match file::load(&path) {
            Ok(sequence) => Some(Stored {
                file: path,
                sequence,
            }),
            Err(error) => {
                tracing::warn!("The sequence {} is left out: {error}", path.display());
                None
            }
        })
        .collect();
    stored.sort_by(|left, right| {
        left.sequence
            .name()
            .cmp(right.sequence.name())
            .then_with(|| left.file.cmp(&right.file))
    });
    stored
}

/// A file name for a new sequence in `directory`, unique and unrelated to its name, so renaming
/// it never moves it.
pub(crate) fn new_file(directory: &Path) -> PathBuf {
    directory.join(format!("{}.toml", gtk::glib::uuid_string_random()))
}

/// What the queue does to one file.
enum Job {
    /// Writes the sequence, after [`DEBOUNCE`] without another save of the same file.
    Save(PathBuf, Box<Sequence>),
    /// Cancels the file's pending save, then removes the file; the answer is sent to the reply.
    Delete(PathBuf, async_channel::Sender<Result<(), String>>),
}

/// Runs before each write; a test delays a write with it.
pub(crate) type BeforeWrite = Arc<dyn Fn(&Path) + Send + Sync>;

/// The queue of saves and deletions, one worker thread in order: a deletion waits for a save
/// already being written, and a later save of a file replaces its pending one.
#[derive(Debug, Clone)]
pub(crate) struct Queue {
    jobs: mpsc::Sender<Job>,
    outstanding: Arc<AtomicUsize>,
}

impl Queue {
    /// Starts the queue's thread.
    ///
    /// # Errors
    ///
    /// When the thread cannot be started.
    pub(crate) fn start() -> io::Result<Self> {
        Self::start_with(DEBOUNCE, None)
    }

    /// Starts the queue with `debounce` and a hook before each write.
    ///
    /// # Errors
    ///
    /// When the thread cannot be started.
    pub(crate) fn start_with(
        debounce: Duration,
        before_write: Option<BeforeWrite>,
    ) -> io::Result<Self> {
        let (jobs, received) = mpsc::channel();
        let outstanding = Arc::new(AtomicUsize::new(0));
        let worker = Worker {
            jobs: received,
            outstanding: Arc::clone(&outstanding),
            pending: BTreeMap::new(),
            clock: SystemClock::new(),
            debounce,
            before_write,
        };
        thread::Builder::new()
            .name("cautes-sequences".to_owned())
            .spawn(move || worker.run())?;
        Ok(Self { jobs, outstanding })
    }

    /// Saves `sequence` to `file`, after the debounce; the last of several quick saves wins.
    pub(crate) fn save(&self, file: PathBuf, sequence: Sequence) {
        self.send(Job::Save(file, Box::new(sequence)));
    }

    /// Deletes `file`: its pending save is dropped, a save being written finishes first, and the
    /// answer says whether the file is gone (one never written counts as gone).
    pub(crate) fn delete(&self, file: PathBuf) -> async_channel::Receiver<Result<(), String>> {
        let (reply, answer) = async_channel::bounded(1);
        self.send(Job::Delete(file, reply));
        answer
    }

    /// The jobs sent and not yet done; the application stays up until it is zero.
    pub(crate) fn outstanding(&self) -> usize {
        self.outstanding.load(Ordering::Acquire)
    }

    fn send(&self, job: Job) {
        self.outstanding.fetch_add(1, Ordering::AcqRel);
        if self.jobs.send(job).is_err() {
            self.outstanding.fetch_sub(1, Ordering::AcqRel);
            tracing::error!("The queue of the sequences has stopped");
        }
    }
}

struct Worker {
    jobs: mpsc::Receiver<Job>,
    outstanding: Arc<AtomicUsize>,
    /// The pending saves by file: when each is due, and what it writes.
    pending: BTreeMap<PathBuf, (Duration, Box<Sequence>)>,
    clock: SystemClock,
    debounce: Duration,
    before_write: Option<BeforeWrite>,
}

impl Worker {
    fn run(mut self) {
        loop {
            let next_due = self.pending.values().map(|(due, _)| *due).min();
            let received = match next_due {
                Some(due) => self.jobs.recv_timeout(due.saturating_sub(self.clock.now())),
                None => self.jobs.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match received {
                Ok(Job::Save(file, sequence)) => {
                    let due = self.clock.now() + self.debounce;
                    if self.pending.insert(file, (due, sequence)).is_some() {
                        // The save it replaces is done: superseded.
                        self.done();
                    }
                }
                Ok(Job::Delete(file, reply)) => {
                    let removed = match fs::remove_file(&file) {
                        Ok(()) => Ok(()),
                        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                        Err(error) => {
                            tracing::warn!(
                                "The sequence {} could not be deleted: {error}",
                                file.display()
                            );
                            Err(error.to_string())
                        }
                    };
                    // The pending save goes only with the file: when the removal fails the
                    // sequence stays, and so does its last edit.
                    if removed.is_ok() && self.pending.remove(&file).is_some() {
                        self.done();
                    }
                    // The window may be gone: then nobody waits for the answer.
                    let _unheard = reply.send_blocking(removed);
                    self.done();
                }
                Err(RecvTimeoutError::Timeout) => self.write_due(),
                Err(RecvTimeoutError::Disconnected) => {
                    // The application is going: write what is pending now.
                    let files: Vec<PathBuf> = self.pending.keys().cloned().collect();
                    for file in files {
                        self.write(&file);
                    }
                    return;
                }
            }
        }
    }

    fn write_due(&mut self) {
        let now = self.clock.now();
        let due: Vec<PathBuf> = self
            .pending
            .iter()
            .filter(|(_, (at, _))| *at <= now)
            .map(|(file, _)| file.clone())
            .collect();
        for file in due {
            self.write(&file);
        }
    }

    fn write(&mut self, file: &Path) {
        let Some((_, sequence)) = self.pending.remove(file) else {
            return;
        };
        if let Some(hook) = &self.before_write {
            hook(file);
        }
        let written = file
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| file::save(file, &sequence));
        if let Err(error) = written {
            tracing::warn!(
                "The sequence {} could not be saved: {error}",
                file.display()
            );
        }
        self.done();
    }

    fn done(&self) {
        self.outstanding.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::Mutex,
        time::{Duration, Instant},
    };

    use engine::{
        record::Profile,
        sequence::{OnFailure, Repeat},
        test::{Kind, Test},
    };
    use tempfile::TempDir;

    use super::*;
    use crate::paths::Paths;

    fn sequence(name: &str) -> Sequence {
        Sequence::new(
            name,
            vec![Test::default_for(Kind::AllCores)],
            Repeat::ONCE,
            OnFailure::GoOn,
        )
        .expect("a valid sequence")
    }

    /// Waits until the queue is idle, failing after a few seconds.
    #[expect(
        clippy::disallowed_methods,
        reason = "a test's own deadline, not the code's time"
    )]
    fn idle(queue: &Queue) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while queue.outstanding() > 0 {
            assert!(Instant::now() < deadline, "the queue never became idle");
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn answer(reply: &async_channel::Receiver<Result<(), String>>) -> Result<(), String> {
        reply.recv_blocking().expect("the queue answers")
    }

    #[test]
    fn the_last_of_quick_edits_is_written_once() {
        let dir = TempDir::new().expect("a temporary directory");
        let writes = Arc::new(Mutex::new(Vec::new()));
        let hook: BeforeWrite = {
            let writes = Arc::clone(&writes);
            Arc::new(move |file: &Path| writes.lock().expect("unpoisoned").push(file.to_path_buf()))
        };
        let queue = Queue::start_with(Duration::from_millis(50), Some(hook)).expect("started");
        let file = new_file(&dir.path().join("sequences"));
        for name in ["One", "Two", "Three"] {
            queue.save(file.clone(), sequence(name));
        }
        idle(&queue);
        assert_eq!(writes.lock().expect("unpoisoned").len(), 1);
        assert_eq!(file::load(&file).expect("written").name(), "Three");
    }

    #[test]
    fn a_write_error_is_logged_and_the_queue_goes_on() {
        let dir = TempDir::new().expect("a temporary directory");
        // A file where the directory should be: the save cannot create it.
        let blocked = dir.path().join("blocked");
        fs::write(&blocked, "").expect("written");
        let queue = Queue::start_with(Duration::ZERO, None).expect("started");
        queue.save(blocked.join("a.toml"), sequence("Lost"));
        let good = dir.path().join("sequences").join("b.toml");
        queue.save(good.clone(), sequence("Kept"));
        idle(&queue);
        assert_eq!(file::load(&good).expect("written").name(), "Kept");
    }

    #[test]
    fn a_broken_file_is_left_out_and_untouched() {
        let dir = TempDir::new().expect("a temporary directory");
        let broken = dir.path().join("broken.toml");
        fs::write(&broken, "format = 1\nname = ").expect("written");
        file::save(&dir.path().join("good.toml"), &sequence("Good")).expect("written");
        let loaded = load_all(dir.path());
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].sequence.name(), "Good");
        assert_eq!(
            fs::read_to_string(&broken).expect("kept"),
            "format = 1\nname = "
        );
    }

    #[test]
    fn edit_then_delete_at_once_leaves_no_file() {
        let dir = TempDir::new().expect("a temporary directory");
        // The save is being written, slowly, when the deletion comes.
        let hook: BeforeWrite = Arc::new(|_: &Path| thread::sleep(Duration::from_millis(200)));
        let queue = Queue::start_with(Duration::ZERO, Some(hook)).expect("started");
        let file = new_file(dir.path());
        queue.save(file.clone(), sequence("Doomed"));
        thread::sleep(Duration::from_millis(50));
        let reply = queue.delete(file.clone());
        assert_eq!(answer(&reply), Ok(()));
        idle(&queue);
        assert!(!file.exists());
        assert!(load_all(dir.path()).is_empty(), "a reload does not show it");

        // Pending, not yet written: the deletion cancels the save.
        let queue = Queue::start_with(Duration::from_millis(300), None).expect("started");
        queue.save(file.clone(), sequence("Doomed again"));
        let reply = queue.delete(file.clone());
        assert_eq!(answer(&reply), Ok(()));
        idle(&queue);
        thread::sleep(Duration::from_millis(400));
        assert!(!file.exists());
    }

    #[test]
    fn a_new_sequence_deleted_before_its_first_save_is_gone() {
        let dir = TempDir::new().expect("a temporary directory");
        let queue = Queue::start_with(Duration::ZERO, None).expect("started");
        let reply = queue.delete(new_file(dir.path()));
        assert_eq!(answer(&reply), Ok(()));
        idle(&queue);
    }

    #[test]
    fn a_failed_deletion_is_reported() {
        let dir = TempDir::new().expect("a temporary directory");
        // A directory where the file should be cannot be removed as a file.
        let file = dir.path().join("a.toml");
        fs::create_dir(&file).expect("a directory");
        let queue = Queue::start_with(Duration::ZERO, None).expect("started");
        assert!(answer(&queue.delete(file.clone())).is_err());
        assert!(file.exists());
    }

    #[test]
    fn a_failed_deletion_keeps_the_last_edit() {
        let dir = TempDir::new().expect("a temporary directory");
        let file = dir.path().join("a.toml");
        fs::create_dir(&file).expect("a directory");
        let written = Arc::new(Mutex::new(Vec::new()));
        let hook: BeforeWrite = {
            let written = Arc::clone(&written);
            Arc::new(move |path: &Path| {
                written
                    .lock()
                    .expect("not poisoned")
                    .push(path.to_path_buf());
            })
        };
        let queue = Queue::start_with(Duration::from_millis(200), Some(hook)).expect("started");
        queue.save(file.clone(), sequence("Edited"));
        assert!(answer(&queue.delete(file.clone())).is_err());
        idle(&queue);
        // The sequence stays, so its pending save is still written when due (and fails here,
        // where a directory stands in the way).
        assert_eq!(*written.lock().expect("not poisoned"), [file]);
    }

    #[test]
    fn devel_leaves_the_stable_files_alone() {
        let homes = TempDir::new().expect("a temporary directory");
        let config = homes.path().join("config");
        let data = homes.path().join("data");
        let paths =
            |profile| Paths::under(&config, &data, None, PathBuf::from("/libexec"), profile);
        let stable = paths(Profile::Default);
        let devel = paths(Profile::Development);
        assert_ne!(stable.sequences, devel.sequences);
        let stable_file = stable.sequences.join("mine.toml");
        fs::create_dir_all(&stable.sequences).expect("a directory");
        file::save(&stable_file, &sequence("Stable")).expect("written");
        let before = fs::read(&stable_file).expect("readable");

        let queue = Queue::start_with(Duration::ZERO, None).expect("started");
        let file = new_file(&devel.sequences);
        queue.save(file.clone(), sequence("Devel"));
        queue.save(file.clone(), sequence("Devel, edited"));
        idle(&queue);
        assert_eq!(answer(&queue.delete(file)), Ok(()));
        idle(&queue);

        assert_eq!(fs::read(&stable_file).expect("readable"), before);
        assert_eq!(fs::read_dir(&stable.sequences).expect("listed").count(), 1);
    }

    #[test]
    fn the_built_ins_come_first_in_their_order() {
        let names: Vec<String> = built_ins()
            .iter()
            .map(|sequence| sequence.name().to_owned())
            .collect();
        assert_eq!(names, ["Quick Check", "Overnight", "Undervolt Check"]);
    }
}
