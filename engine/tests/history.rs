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

//! The records as a history: listed with a summary, appearing whole, deleted under the history's
//! lock while no run and no writer holds them, pruned by age without losing the newest run of
//! each kind; a past run's journal validated before any reducer sees it; the definition and the
//! private values kept beside the record.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use machine::time::{Clock as _, SystemClock};

use engine::record::{
    self, Definition, DeleteError, Deleted, FORMAT, FileSink, Keep, ModuleSerial, Origin, Recorder,
    RunInfo, RunPrivate, SAVE_BOUND, SaveError, Sink, Standing,
};
use engine::safety::Safety;
use engine::sequence::{BuiltIn, OnFailure};
use engine::state::{Layout, Setup, StepSetup, Verdict};
use engine::supervisor::{
    Abort, ErrorDetail, ErrorKind, EventKind, FirstError, RunError, RunEvent, SafetyStop,
    StopReason, Unit, UnitResult,
};
use engine::test::{Kind, Length, Rounds, Test};

/// Unwrapping in the helpers as in the tests: a failure is the test's failure.
trait Must<T> {
    fn must(self) -> T;
}

impl<T, E: std::fmt::Debug> Must<T> for Result<T, E> {
    fn must(self) -> T {
        self.unwrap_or_else(|error| panic!("{error:?}"))
    }
}

impl<T> Must<T> for Option<T> {
    fn must(self) -> T {
        self.unwrap_or_else(|| panic!("nothing there"))
    }
}

fn info_of(
    title: &str,
    origin: Option<Origin>,
    started_unix_ms: u64,
    steps: Vec<StepSetup>,
) -> RunInfo {
    RunInfo {
        format: FORMAT,
        title: title.to_owned(),
        setup: Setup {
            steps,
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
        sensors: None,
        definition: None,
    }
}

fn all_cores() -> Vec<StepSetup> {
    vec![StepSetup {
        kind: Kind::AllCores,
        layout: Some(Layout::Selected {
            cpus: [0, 1].into_iter().collect(),
        }),
    }]
}

fn memory(rounds: Option<u64>) -> Vec<StepSetup> {
    vec![StepSetup {
        kind: Kind::Memory,
        layout: Some(Layout::Memory {
            threads: 2,
            rounds,
            patterns: Vec::new(),
        }),
    }]
}

fn info(title: &str, origin: Option<Origin>, started_unix_ms: u64) -> RunInfo {
    info_of(title, origin, started_unix_ms, all_cores())
}

fn event(second: u64, kind: EventKind) -> RunEvent {
    RunEvent {
        generation: 1,
        at: Duration::from_secs(second),
        kind,
    }
}

fn private() -> RunPrivate {
    RunPrivate::default()
}

/// Waits until `directory` is no longer live and its writer is done.
fn settle(directory: &Path) {
    for _ in 0..500 {
        let entry = record::list(directory.parent().must())
            .into_iter()
            .find(|entry| entry.directory == directory);
        if entry.is_none_or(|entry| entry.summary.standing != Standing::Live)
            && !record::is_writing(directory)
        {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("{} stayed live", directory.display());
}

/// A run the user stopped, saved with its result: its directory.
fn ended(runs: &Path, info: &RunInfo) -> PathBuf {
    let mut recorder = Recorder::create(runs, info, &private()).must();
    recorder.record(&event(0, EventKind::Started));
    recorder.record(&event(5, EventKind::Stopping(StopReason::User)));
    recorder.record(&event(6, EventKind::Finished));
    let directory = recorder.directory().to_path_buf();
    let finished = recorder.finish(SAVE_BOUND);
    finished.saved.must();
    finished.writer.wait();
    settle(&directory);
    directory
}

/// A run cut without a result: its directory.
fn interrupted(runs: &Path, info: &RunInfo) -> PathBuf {
    let mut recorder = Recorder::create(runs, info, &private()).must();
    recorder.record(&event(0, EventKind::Started));
    recorder.settle();
    let directory = recorder.directory().to_path_buf();
    drop(recorder);
    settle(&directory);
    directory
}

/// A run that goes on: the recorder, which keeps it live.
fn live(runs: &Path, info: &RunInfo) -> Recorder {
    let mut recorder = Recorder::create(runs, info, &private()).must();
    recorder.record(&event(0, EventKind::Started));
    recorder
}

fn name(directory: &Path) -> String {
    directory.file_name().must().to_string_lossy().into_owned()
}

#[test]
fn list_gives_live_ended_and_interrupted_runs_newest_first_and_skips_a_broken_one() {
    let runs = tempfile::tempdir().must();
    let ended = ended(
        runs.path(),
        &info("All Cores", Some(Origin::Test(Kind::AllCores)), 1_000),
    );
    let cut = interrupted(
        runs.path(),
        &info("Memory", Some(Origin::Test(Kind::Memory)), 2_000),
    );
    let going = live(runs.path(), &info("Quick Check", None, 3_000));
    let broken = runs.path().join("4000");
    fs::create_dir(&broken).must();
    fs::write(broken.join("run.json"), "{ not json").must();
    let entries = record::list(runs.path());
    let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, [name(going.directory()), name(&cut), name(&ended)]);
    assert_eq!(entries[0].summary.standing, Standing::Live);
    assert_eq!(entries[0].summary.outcome, None);
    assert_eq!(entries[1].summary.standing, Standing::WithoutResult);
    assert!(matches!(
        entries[1].summary.outcome.as_ref().must().verdict,
        Verdict::Interrupted(_)
    ));
    assert_eq!(entries[2].summary.standing, Standing::Ended);
    let outcome = entries[2].summary.outcome.as_ref().must();
    assert_eq!(outcome.verdict, Verdict::Stopped);
    assert_eq!(outcome.duration, Duration::from_secs(6));
    assert_eq!(entries[2].summary.steps, 1);
    // The broken record is still there, only skipped.
    assert!(broken.is_dir());
    drop(going);
}

#[test]
fn a_record_appears_whole() {
    let runs = tempfile::tempdir().must();
    let (paused_tx, paused) = mpsc::channel();
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let start = {
        let runs = runs.path().to_path_buf();
        let gate = Arc::clone(&gate);
        thread::spawn(move || {
            Recorder::create_paused(
                &runs,
                &info("All Cores", Some(Origin::Test(Kind::AllCores)), 1_000),
                &private(),
                |staging| {
                    paused_tx.send(staging.to_path_buf()).must();
                    let (open, opened) = &*gate;
                    let mut open = open.lock().must();
                    while !*open {
                        open = opened.wait(open).must();
                    }
                },
            )
        })
    };
    let staging = paused.recv().must();
    assert!(staging.is_dir());
    assert!(name(&staging).starts_with(".creating-"));
    // Held up before run.json, the start is not a record yet, broken or otherwise, and a
    // clean-up leaves it alone.
    assert!(record::list(runs.path()).is_empty());
    assert!(staging.is_dir(), "a start in progress is never cleaned up");
    {
        let (open, opened) = &*gate;
        *open.lock().must() = true;
        opened.notify_all();
    }
    let mut recorder = start.join().must().must();
    let entries = record::list(runs.path());
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].summary.standing, Standing::Live);
    assert_eq!(entries[0].directory, recorder.directory());
    assert!(!staging.exists());
    recorder.record(&event(0, EventKind::Started));
    drop(recorder);
}

#[test]
fn a_crashed_start_is_cleaned_up() {
    let runs = tempfile::tempdir().must();
    ended(runs.path(), &info("All Cores", None, 1_000));
    let crashed = runs.path().join(".creating-2000");
    fs::create_dir(&crashed).must();
    fs::write(crashed.join("live.lock"), "").must();
    assert_eq!(record::list(runs.path()).len(), 1);
    assert!(!crashed.exists());
}

#[test]
fn a_live_record_is_not_deleted() {
    let runs = tempfile::tempdir().must();
    let going = live(runs.path(), &info("All Cores", None, 1_000));
    let error = record::delete(runs.path(), &name(going.directory())).unwrap_err();
    assert!(matches!(error, DeleteError::Live), "{error:?}");
    assert!(going.directory().is_dir());
    drop(going);
}

#[test]
fn a_name_the_record_never_gives_is_refused() {
    let runs = tempfile::tempdir().must();
    for name in ["..", "../runs", ".history.lock", "abc", "1/2"] {
        assert!(
            matches!(
                record::delete(runs.path(), name),
                Err(DeleteError::NotARun(_))
            ),
            "{name}"
        );
    }
    assert!(matches!(
        record::delete(runs.path(), "123"),
        Ok(Deleted::Gone)
    ));
}

type Gate = Arc<(Mutex<bool>, Condvar)>;

fn wait(gate: &Gate) {
    let (open, opened) = &**gate;
    let mut open = open.lock().must();
    while !*open {
        open = opened.wait(open).must();
    }
}

fn open(gate: &Gate) {
    let (open, opened) = &**gate;
    *open.lock().must() = true;
    opened.notify_all();
}

/// Where a gated writer waits for its gate.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Held {
    /// At its first write: a writer held up before it starts.
    Start,
    /// At `result.json`: a writer that publishes past the save bound.
    Result,
}

struct Gated {
    files: FileSink,
    gate: Gate,
    held: Held,
}

impl Sink for Gated {
    fn journal(&mut self, line: &[u8], sync: bool) -> io::Result<()> {
        if self.held == Held::Start {
            wait(&self.gate);
        }
        self.files.journal(line, sync)
    }

    fn samples(&mut self, line: &[u8], flush: bool) -> io::Result<()> {
        if self.held == Held::Start {
            wait(&self.gate);
        }
        self.files.samples(line, flush)
    }

    fn result(&mut self, bytes: &[u8]) -> io::Result<()> {
        wait(&self.gate);
        self.files.result(bytes)
    }
}

/// A stopped run whose writer waits at `held` until the gate opens, finished within a short
/// bound: the directory, the writer and the gate.
fn stalled(runs: &Path, held: Held) -> (PathBuf, record::WriterDone, Gate) {
    let gate: Gate = Arc::new((Mutex::new(false), Condvar::new()));
    let sink_gate = Arc::clone(&gate);
    let mut recorder = Recorder::create_with(
        runs,
        &info("All Cores", None, 1_000),
        &private(),
        move |directory| {
            Ok(Box::new(Gated {
                files: FileSink::open(directory)?,
                gate: sink_gate,
                held,
            }) as Box<dyn Sink>)
        },
    )
    .must();
    recorder.record(&event(0, EventKind::Started));
    recorder.record(&event(5, EventKind::Stopping(StopReason::User)));
    recorder.record(&event(6, EventKind::Finished));
    let directory = recorder.directory().to_path_buf();
    let bound = Duration::from_millis(200);
    let finished = recorder.finish(bound);
    assert_eq!(finished.saved, Err(SaveError::NotWithin(bound)));
    (directory, finished.writer, gate)
}

#[test]
fn a_writer_stalled_past_the_save_bound_holds_off_deletion_until_its_late_result() {
    let runs = tempfile::tempdir().must();
    let (directory, writer, gate) = stalled(runs.path(), Held::Result);
    // The live lock is gone, but the writer may still publish.
    assert!(record::is_writing(&directory));
    let error = record::delete(runs.path(), &name(&directory)).unwrap_err();
    assert!(matches!(error, DeleteError::Writing), "{error:?}");
    open(&gate);
    writer.wait();
    assert!(directory.join(record::RESULT).is_file(), "the late result");
    assert!(!record::is_writing(&directory));
    assert_eq!(
        record::delete(runs.path(), &name(&directory)).must(),
        Deleted::Removed
    );
    assert!(!directory.exists());
}

#[test]
fn a_writer_held_up_before_its_first_write_holds_off_deletion_until_its_last_line() {
    let runs = tempfile::tempdir().must();
    let (directory, writer, gate) = stalled(runs.path(), Held::Start);
    assert_eq!(
        fs::read(directory.join(record::JOURNAL)).must(),
        [] as [u8; 0]
    );
    let error = record::delete(runs.path(), &name(&directory)).unwrap_err();
    assert!(matches!(error, DeleteError::Writing), "{error:?}");
    open(&gate);
    writer.wait();
    let journal = fs::read_to_string(directory.join(record::JOURNAL)).must();
    assert!(
        journal.trim_end().ends_with("\"kind\":\"finished\"}"),
        "{journal}"
    );
    assert_eq!(
        record::delete(runs.path(), &name(&directory)).must(),
        Deleted::Removed
    );
}

/// Run by [`two_deleters_in_two_processes_take_turns`] in a process of its own: deletes the
/// record named by `CAUTES_DELETE_NAME` in `CAUTES_DELETE_RUNS` and prints what it did.
#[test]
#[ignore = "a helper process of another test"]
fn delete_in_a_process_of_its_own() {
    let (Ok(runs), Ok(name)) = (
        std::env::var("CAUTES_DELETE_RUNS"),
        std::env::var("CAUTES_DELETE_NAME"),
    ) else {
        return;
    };
    match record::delete(Path::new(&runs), &name) {
        Ok(deleted) => writeln!(io::stdout(), "DELETED {deleted:?}").must(),
        Err(error) => panic!("{error}"),
    }
}

#[test]
fn two_deleters_in_two_processes_take_turns() {
    let runs = tempfile::tempdir().must();
    let directory = ended(runs.path(), &info("All Cores", None, 1_000));
    let deleters: Vec<_> = (0..2)
        .map(|_| {
            Command::new(std::env::current_exe().must())
                .args([
                    "--exact",
                    "delete_in_a_process_of_its_own",
                    "--ignored",
                    "--nocapture",
                ])
                .env("CAUTES_DELETE_RUNS", runs.path())
                .env("CAUTES_DELETE_NAME", name(&directory))
                .stdout(std::process::Stdio::piped())
                .spawn()
                .must()
        })
        .collect();
    let mut said: Vec<String> = deleters
        .into_iter()
        .map(|deleter| {
            let output = deleter.wait_with_output().must();
            assert!(output.status.success(), "a deleter failed");
            String::from_utf8_lossy(&output.stdout).into_owned()
        })
        .collect();
    said.sort();
    let said: Vec<&str> = said
        .iter()
        .map(|output| {
            output
                .lines()
                .find(|line| line.starts_with("DELETED"))
                .unwrap_or_default()
        })
        .collect();
    assert_eq!(said, ["DELETED Gone", "DELETED Removed"]);
    assert!(!directory.exists());
    assert!(record::list(runs.path()).is_empty());
}

#[test]
fn a_deletion_cut_between_its_rename_and_its_removal_leaves_nothing_listed() {
    let runs = tempfile::tempdir().must();
    let kept = ended(runs.path(), &info("All Cores", None, 1_000));
    let directory = ended(runs.path(), &info("All Cores", None, 2_000));
    let deleting = runs.path().join(format!(".deleting-{}", name(&directory)));
    fs::rename(&directory, &deleting).must();
    let entries = record::list(runs.path());
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].directory, kept);
    assert!(!deleting.exists(), "the leftover is removed");
}

#[test]
fn a_leftover_that_is_a_link_or_has_a_foreign_name_is_left_alone() {
    let runs = tempfile::tempdir().must();
    let outside = tempfile::tempdir().must();
    fs::write(outside.path().join("keep"), "mine").must();
    ended(runs.path(), &info("All Cores", None, 1_000));
    let link = runs.path().join(".deleting-2000");
    std::os::unix::fs::symlink(outside.path(), &link).must();
    let foreign = runs.path().join(".deleting-photos");
    fs::create_dir(&foreign).must();
    let creating_link = runs.path().join(".creating-3000");
    std::os::unix::fs::symlink(outside.path(), &creating_link).must();
    assert_eq!(record::list(runs.path()).len(), 1);
    assert!(fs::symlink_metadata(&link).is_ok());
    assert!(fs::symlink_metadata(&creating_link).is_ok());
    assert!(foreign.is_dir());
    assert_eq!(
        fs::read_to_string(outside.path().join("keep")).must(),
        "mine"
    );
}

#[test]
fn retain_deletes_at_the_edge_of_each_period_and_keeps_the_newest_of_each_kind() {
    let now = 1_800_000_000_000;
    for keep in [Keep::Year, Keep::ThreeMonths, Keep::Month] {
        let runs = tempfile::tempdir().must();
        let period = u64::try_from(keep.period().must().as_millis()).must();
        let cutoff = now - period;
        let memory = Some(Origin::Test(Kind::Memory));
        let older = ended(runs.path(), &info("Memory", memory, cutoff - 1));
        let at_edge = ended(runs.path(), &info("Memory", memory, cutoff));
        let newest = ended(runs.path(), &info("Memory", memory, now - 1));
        // The only Quick Check, old as it is, is the newest of its kind.
        let quick = ended(
            runs.path(),
            &info(
                "Quick Check",
                Some(Origin::BuiltIn(BuiltIn::QuickCheck)),
                1_000,
            ),
        );
        let deleted = record::retain(runs.path(), keep, now);
        assert_eq!(deleted, [name(&older)], "{keep:?}");
        for kept in [&at_edge, &newest, &quick] {
            assert!(kept.is_dir(), "{keep:?}: {}", kept.display());
        }
    }
}

#[test]
fn retain_keeps_the_newest_finished_run_of_a_kind_while_a_newer_one_is_live() {
    let runs = tempfile::tempdir().must();
    let now = 1_800_000_000_000;
    let all = Some(Origin::Test(Kind::AllCores));
    let oldest = ended(runs.path(), &info("All Cores", all, 1_000));
    let finished = ended(runs.path(), &info("All Cores", all, 2_000));
    let old_live = live(runs.path(), &info("All Cores", all, 3_000));
    // Two user sequences of different names are kept apart, and a record without an origin
    // counts by its title.
    let mine = ended(runs.path(), &info("Mine", Some(Origin::Sequence), 4_000));
    let yours = ended(runs.path(), &info("Yours", Some(Origin::Sequence), 5_000));
    let untitled = ended(runs.path(), &info("Old Record", None, 6_000));
    let deleted = record::retain(runs.path(), Keep::Month, now);
    assert_eq!(deleted, [name(&oldest)]);
    for kept in [&finished, &mine, &yours, &untitled] {
        assert!(kept.is_dir(), "{}", kept.display());
    }
    assert!(old_live.directory().is_dir(), "a live run is never deleted");
    assert_eq!(
        record::retain(runs.path(), Keep::Forever, now),
        [] as [String; 0]
    );
    drop(old_live);
}

fn round(first: u64, last: u64) -> EventKind {
    EventKind::MemoryRound { first, last }
}

fn memory_error() -> EventKind {
    EventKind::Error(RunError {
        kind: ErrorKind::Memory,
        unit: Unit::Memory,
        detail: ErrorDetail::None,
        output: None,
        temperature: None,
        clock_khz: None,
    })
}

fn taken() -> EventKind {
    EventKind::MemoryTaken {
        bytes: 1 << 30,
        locked_bytes: 1 << 30,
    }
}

#[test]
fn an_impossible_round_range_or_an_error_back_in_time_ends_the_prefix() {
    let info = info_of("Memory", None, 1_000, memory(Some(4)));
    for (bad, why) in [
        (event(3, round(3, 2)), "first after last"),
        (event(3, round(0, 1)), "round 0"),
        (event(3, round(1, u64::MAX)), "past the ceiling"),
        (event(1, memory_error()), "an error back in time"),
        (event(3, EventKind::Interrupted), "only the loader adds it"),
        (
            event(
                3,
                EventKind::EngineStarted {
                    unit: Unit::Cpu(9),
                    pid: 1,
                    fft_kilo: None,
                },
            ),
            "a CPU the machine does not have",
        ),
    ] {
        let events = [
            event(0, EventKind::Started),
            event(2, taken()),
            bad,
            event(4, round(1, 1)),
        ];
        assert_eq!(record::validate_events(&info, None, &events), 2, "{why}");
    }
    // A journal that does not begin with the run's start has no usable prefix.
    assert_eq!(
        record::validate_events(&info, None, &[event(0, taken())]),
        0
    );
}

#[test]
fn nothing_lies_past_the_end_of_the_result_and_the_save_bound() {
    let runs = tempfile::tempdir().must();
    let directory = ended(runs.path(), &info("All Cores", None, 1_000));
    let result: record::ResultFile =
        serde_json::from_slice(&fs::read(directory.join(record::RESULT)).must()).must();
    let info = record::load(&directory).must().info;
    let late = SAVE_BOUND + Duration::from_secs(7);
    let events = [
        event(0, EventKind::Started),
        RunEvent {
            generation: 1,
            at: late,
            kind: EventKind::Finished,
        },
    ];
    assert_eq!(record::validate_events(&info, Some(&result), &events), 1);
    assert_eq!(record::validate_events(&info, None, &events), 2);
}

#[test]
fn a_timed_memory_run_with_a_round_and_then_an_error_validates_whole() {
    let info = info_of("Memory", None, 1_000, memory(None));
    let events = [
        event(0, EventKind::Started),
        event(1, taken()),
        event(30, round(1, 1)),
        event(40, round(2, 5)),
        event(41, memory_error()),
        event(
            42,
            EventKind::Ended {
                unit: Unit::Memory,
                result: UnitResult::Failed,
            },
        ),
        event(43, EventKind::Finished),
    ];
    assert_eq!(record::validate_events(&info, None, &events), events.len());
}

fn progress(round: u64) -> EventKind {
    EventKind::MemoryProgress {
        bytes: round << 30,
        rate: 1 << 30,
        errors: 0,
        test: None,
        round: Some(round),
        swap_used_kib: None,
        swap_total_kib: None,
        pressure: None,
        available_kib: None,
    }
}

#[test]
fn a_journal_with_deferred_progress_from_the_real_recorder_validates_whole() {
    let runs = tempfile::tempdir().must();
    let info = info_of("Memory", None, 1_000, memory(Some(2)));
    let mut recorder = Recorder::create(runs.path(), &info, &private()).must();
    for recorded in [
        event(0, EventKind::Started),
        event(1, taken()),
        event(2, progress(0)),
        event(3, memory_error()),
        event(5, progress(0)),
        // A checkpoint (every 10 s) writes the progress held back, with its own time, 5 s.
        event(11, round(1, 1)),
        event(12, progress(1)),
        event(13, memory_error()),
        // The end writes the progress held back, 12 s, after the error of 13 s.
        event(
            14,
            EventKind::Ended {
                unit: Unit::Memory,
                result: UnitResult::Failed,
            },
        ),
        event(15, EventKind::Finished),
    ] {
        recorder.record(&recorded);
    }
    let directory = recorder.directory().to_path_buf();
    let finished = recorder.finish(SAVE_BOUND);
    finished.saved.must();
    finished.writer.wait();
    let journal = fs::read_to_string(directory.join(record::JOURNAL)).must();
    let times: Vec<u64> = journal
        .lines()
        .filter(|line| line.contains("memory_progress"))
        .map(|line| {
            let value: serde_json::Value = serde_json::from_str(line).must();
            value["at"]["secs"].as_u64().must()
        })
        .collect();
    assert!(
        times.windows(2).any(|pair| pair[0] >= pair[1]) || times.contains(&5),
        "{times:?}"
    );
    let events = record::events(&directory).must();
    assert_eq!(events.ignored_lines, 0, "{journal}");
    assert_eq!(
        events.events.len() + events.checkpoints.len(),
        journal.lines().count()
    );
    assert_eq!(events.events.last().must().kind, EventKind::Finished);
}

#[test]
fn the_definition_round_trips_and_an_old_or_invalid_one_reads_as_none() {
    let runs = tempfile::tempdir().must();
    let test = Test::default_for(Kind::Memory)
        .with_length(Length::Rounds(Rounds::new(8).must()))
        .must()
        .with_length(Length::UntilStopped)
        .must();
    let definition = Definition {
        tests: vec![test, Test::default_for(Kind::CoreByCore)],
        on_failure: OnFailure::Stop,
    };
    let mut written = info("Curve Tuning", Some(Origin::Sequence), 1_000);
    written.definition = Some(definition.clone());
    let directory = ended(runs.path(), &written);
    let loaded = record::load(&directory).must();
    assert_eq!(loaded.info.definition, Some(definition));
    // A definition that does not check out is none; the record still loads.
    let run = directory.join(record::RUN);
    let mut value: serde_json::Value = serde_json::from_slice(&fs::read(&run).must()).must();
    value["definition"]["tests"][0]["length"] = serde_json::json!({"rounds": 0});
    fs::write(&run, serde_json::to_vec(&value).must()).must();
    assert_eq!(record::load(&directory).must().info.definition, None);
    value.as_object_mut().must().remove("definition");
    fs::write(&run, serde_json::to_vec(&value).must()).must();
    assert_eq!(record::load(&directory).must().info.definition, None);
}

#[test]
fn the_private_values_are_kept_beside_the_record_for_the_user_alone() {
    let runs = tempfile::tempdir().must();
    let values = RunPrivate {
        format: FORMAT,
        host_name: Some("nas-01".to_owned()),
        modules: vec![ModuleSerial {
            slot: Some("DIMM_A1".to_owned()),
            serial: Some("1A2B3C4D".to_owned()),
        }],
        machine: Some("5f3c0e2a9b7d4c41a2e86f0b1d3c5e7a".to_owned()),
    };
    let mut recorder =
        Recorder::create(runs.path(), &info("All Cores", None, 1_000), &values).must();
    recorder.record(&event(0, EventKind::Started));
    let directory = recorder.directory().to_path_buf();
    drop(recorder);
    assert_eq!(record::private(&directory), Some(values.clone()));
    let mode = fs::metadata(directory.join(record::PRIVATE))
        .must()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    let run = fs::read_to_string(directory.join(record::RUN)).must();
    assert!(!run.contains("nas-01") && !run.contains("1A2B3C4D") && !run.contains("5f3c0e2a"));
    assert!(
        !format!("{values:?}").contains("1A2B3C4D"),
        "Debug shows no serial"
    );
    assert!(
        !format!("{values:?}").contains("5f3c0e2a"),
        "Debug shows no machine ID"
    );
    fs::remove_file(directory.join(record::PRIVATE)).must();
    assert_eq!(record::private(&directory), None);
}

/// The committed records: M3's harness (before the origin, the sensors, the lease and the
/// private values) and M4b's.
const FIXTURES: [&str; 6] = [
    "m3-harness",
    "m4b-desktop",
    "m4b-laptop",
    "m4b-graphics-power",
    "m4b-workstation",
    "m4b-virtual-machine",
];

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/testdata/records")
        .join(name)
}

#[test]
fn every_committed_record_lists_loads_validates_and_reads_back_its_snapshot() {
    let runs = tempfile::tempdir().must();
    for (index, name) in FIXTURES.into_iter().enumerate() {
        let to = runs.path().join(format!("{}", 1_000 + index));
        fs::create_dir(&to).must();
        for entry in fs::read_dir(fixture(name)).must() {
            let entry = entry.must();
            fs::copy(entry.path(), to.join(entry.file_name())).must();
        }
        let loaded = record::load(&to).must();
        assert_eq!(loaded.ignored_lines, 0, "{name}");
        let events = record::events(&to).must();
        assert_eq!(events.ignored_lines, 0, "{name}");
        let snapshot: machine::Snapshot = serde_json::from_value(loaded.info.snapshot.clone())
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(
            serde_json::to_value(&snapshot).must(),
            loaded.info.snapshot,
            "{name}"
        );
        assert_eq!(loaded.info.definition, None, "{name}");
        assert_eq!(record::private(&to), None, "{name}");
    }
    let entries = record::list(runs.path());
    assert_eq!(entries.len(), FIXTURES.len());
    assert!(
        entries
            .iter()
            .all(|entry| entry.summary.standing != Standing::Live)
    );
}

#[test]
fn listing_500_records_reads_each_once() {
    let runs = tempfile::tempdir().must();
    let template = ended(
        runs.path(),
        &info("All Cores", Some(Origin::Test(Kind::AllCores)), 1),
    );
    for index in 2..=500_u64 {
        let to = runs.path().join(index.to_string());
        fs::create_dir(&to).must();
        for entry in fs::read_dir(&template).must() {
            let entry = entry.must();
            fs::copy(entry.path(), to.join(entry.file_name())).must();
        }
    }
    let clock = SystemClock::new();
    let started = clock.now();
    let entries = record::list(runs.path());
    let took = clock.now().saturating_sub(started);
    assert_eq!(entries.len(), 500);
    writeln!(
        io::stderr(),
        "record::list of 500 records with a result: {took:?}"
    )
    .must();
    assert!(took < Duration::from_secs(10), "{took:?}");
}

#[test]
fn a_start_whose_writer_cannot_begin_leaves_no_record() {
    let runs = tempfile::tempdir().must();
    let failed = Recorder::create_with(
        runs.path(),
        &info("All Cores", None, 1_000),
        &private(),
        |_| Err(io::Error::other("no sink")),
    );
    assert!(failed.is_err());
    assert!(record::list(runs.path()).is_empty());
    let left: Vec<String> = fs::read_dir(runs.path())
        .must()
        .map(|entry| entry.must().file_name().to_string_lossy().into_owned())
        .filter(|name| name != ".history.lock")
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn retain_protects_a_record_whose_writer_holds_its_lease_and_does_not_count_it_as_newest() {
    let runs = tempfile::tempdir().must();
    let now = 1_800_000_000_000;
    let older = ended(runs.path(), &info("All Cores", None, 500));
    // Newer, of the same key, its live lock released and its writer still holding the lease.
    let (stalled, writer, gate) = stalled(runs.path(), Held::Result);
    assert_eq!(
        record::retain(runs.path(), Keep::Month, now),
        [] as [String; 0]
    );
    assert!(older.is_dir(), "the newest settled run of its key");
    assert!(
        stalled.is_dir(),
        "a writer that may still write is never deleted"
    );
    open(&gate);
    writer.wait();
    assert_eq!(
        record::retain(runs.path(), Keep::Month, now),
        [name(&older)]
    );
    assert!(stalled.is_dir());
}

#[test]
fn events_of_a_journal_cut_at_every_byte_are_its_whole_lines() {
    let runs = tempfile::tempdir().must();
    let info = info_of("Memory", None, 1_000, memory(Some(2)));
    let mut recorder = Recorder::create(runs.path(), &info, &private()).must();
    for recorded in [
        event(0, EventKind::Started),
        event(1, taken()),
        event(2, progress(0)),
        event(3, memory_error()),
        event(11, round(1, 1)),
        event(12, progress(1)),
        event(
            14,
            EventKind::Ended {
                unit: Unit::Memory,
                result: UnitResult::Failed,
            },
        ),
        event(15, EventKind::Finished),
    ] {
        recorder.record(&recorded);
    }
    let directory = recorder.directory().to_path_buf();
    let finished = recorder.finish(SAVE_BOUND);
    finished.saved.must();
    finished.writer.wait();
    let journal = fs::read(directory.join(record::JOURNAL)).must();
    let whole = record::events(&directory).must();
    let lines = journal.split(|byte| *byte == b'\n').count() - 1;
    assert_eq!(whole.events.len() + whole.checkpoints.len(), lines);
    let copy = runs.path().join("cut");
    fs::create_dir(&copy).must();
    for entry in fs::read_dir(&directory).must() {
        let entry = entry.must();
        fs::copy(entry.path(), copy.join(entry.file_name())).must();
    }
    for cut in 0..=journal.len() {
        fs::write(copy.join(record::JOURNAL), &journal[..cut]).must();
        let events = record::events(&copy).must();
        let complete = journal[..cut].split(|byte| *byte == b'\n').count() - 1;
        let partial = usize::from(journal[..cut].last().is_some_and(|byte| *byte != b'\n'));
        assert_eq!(
            events.events.len() + events.checkpoints.len(),
            complete,
            "cut at {cut}"
        );
        assert_eq!(events.ignored_lines, partial, "cut at {cut}");
        // What it gives is the whole journal's beginning.
        assert_eq!(
            events.events[..],
            whole.events[..events.events.len()],
            "cut at {cut}"
        );
    }
}

#[test]
fn an_interrupted_record_replays_to_the_cores_its_live_run_had() {
    let runs = tempfile::tempdir().must();
    let turns: Vec<engine::plan::Turn> = (0..2)
        .map(|core| engine::plan::Turn {
            core: engine::test::CoreRef { package: 0, core },
            cpus: vec![core],
        })
        .collect();
    let info = info_of(
        "Core by Core",
        None,
        1_000,
        vec![StepSetup {
            kind: Kind::CoreByCore,
            layout: Some(Layout::CoreByCore {
                turns,
                skipped: std::collections::BTreeSet::new(),
                rounds: Some(1),
            }),
        }],
    );
    let core = |core| engine::test::CoreRef { package: 0, core };
    let events = [
        event(0, EventKind::Started),
        event(
            1,
            EventKind::TurnStarted {
                round: 0,
                core: core(0),
                cpus: vec![0],
            },
        ),
        event(
            2,
            EventKind::TurnEnded {
                round: 0,
                core: core(0),
                cpus: vec![0],
                completed: true,
                load: None,
            },
        ),
        event(
            3,
            EventKind::TurnStarted {
                round: 0,
                core: core(1),
                cpus: vec![1],
            },
        ),
    ];
    let mut recorder = Recorder::create(runs.path(), &info, &private()).must();
    let mut live = engine::state::RunState::new(info.setup.clone());
    for recorded in &events {
        recorder.record(recorded);
        live.apply(recorded);
    }
    let directory = recorder.directory().to_path_buf();
    recorder.abandon().wait();
    // The machine froze in core 1's turn: the live state is cut where the journal ends.
    live.apply(&event(3, EventKind::Interrupted));
    let loaded = record::load(&directory).must();
    assert_eq!(loaded.status, record::Status::WithoutResult);
    assert_eq!(
        loaded.state.affected_cores(),
        &std::collections::BTreeSet::from([core(1)])
    );
    assert_eq!(loaded.state.affected_cores(), live.affected_cores());
    assert_eq!(loaded.state.affected_step(), live.affected_step());
}

/// A Core by Core record of two turns on cores 0 and 1, as the supervisor writes one.
fn core_by_core_info() -> RunInfo {
    let turns: Vec<engine::plan::Turn> = (0..2)
        .map(|core| engine::plan::Turn {
            core: engine::test::CoreRef { package: 0, core },
            cpus: vec![core],
        })
        .collect();
    info_of(
        "Core by Core",
        None,
        1_000,
        vec![StepSetup {
            kind: Kind::CoreByCore,
            layout: Some(Layout::CoreByCore {
                turns,
                skipped: std::collections::BTreeSet::new(),
                rounds: Some(1),
            }),
        }],
    )
}

#[test]
fn a_cut_or_an_error_of_the_machine_replays_to_the_cores_its_live_run_had() {
    let core = |core| engine::test::CoreRef { package: 0, core };
    let started = |core_number| EventKind::TurnStarted {
        round: 0,
        core: core(core_number),
        cpus: vec![core_number],
    };
    let ended_turn = |core_number| EventKind::TurnEnded {
        round: 0,
        core: core(core_number),
        cpus: vec![core_number],
        completed: false,
        load: None,
    };
    let kernel = EventKind::Error(RunError {
        kind: ErrorKind::ReportedByKernel,
        unit: Unit::Machine,
        detail: ErrorDetail::Kernel {
            counter: "machine check".to_owned(),
            by: 1,
        },
        output: None,
        temperature: None,
        clock_khz: None,
    });
    for cut in [
        EventKind::Aborted(Abort::GuardFailed),
        EventKind::Stopping(StopReason::Safety(SafetyStop::Battery)),
        kernel,
    ] {
        let runs = tempfile::tempdir().must();
        let info = core_by_core_info();
        let mut recorder = Recorder::create(runs.path(), &info, &private()).must();
        let mut live = engine::state::RunState::new(info.setup.clone());
        // The supervisor's order: the cut, then the turn, the unit and the step end.
        for (second, kind) in [
            (0, EventKind::Started),
            (1, started(1)),
            (2, cut.clone()),
            (3, ended_turn(1)),
            (
                3,
                EventKind::Ended {
                    unit: Unit::Cpu(1),
                    result: UnitResult::Aborted,
                },
            ),
            (3, EventKind::Finished),
        ] {
            let next_event = event(second, kind);
            recorder.record(&next_event);
            live.apply(&next_event);
        }
        let directory = recorder.directory().to_path_buf();
        recorder.finish(record::SAVE_BOUND).saved.must();
        settle(&directory);
        let loaded = record::load(&directory).must();
        assert!(matches!(loaded.status, record::Status::Ended(_)), "{cut:?}");
        assert_eq!(
            loaded.state.affected_cores(),
            &std::collections::BTreeSet::from([core(1)]),
            "{cut:?}"
        );
        assert_eq!(
            loaded.state.affected_cores(),
            live.affected_cores(),
            "{cut:?}"
        );
        assert_eq!(
            loaded.state.affected_step(),
            live.affected_step(),
            "{cut:?}"
        );
    }
}

#[test]
fn a_record_replays_the_pauses_its_live_run_had() {
    let runs = tempfile::tempdir().must();
    let info = core_by_core_info();
    let mut recorder = Recorder::create(runs.path(), &info, &private()).must();
    let mut live = engine::state::RunState::new(info.setup.clone());
    let core = |core| engine::test::CoreRef { package: 0, core };
    let mut events = vec![event(0, EventKind::Started)];
    for (second, number, pauses) in [(1, 0, 4), (3, 1, 0)] {
        events.push(event(
            second,
            EventKind::TurnStarted {
                round: 0,
                core: core(number),
                cpus: vec![number],
            },
        ));
        events.push(event(
            second + 1,
            EventKind::TurnEnded {
                round: 0,
                core: core(number),
                cpus: vec![number],
                completed: true,
                load: Some(engine::supervisor::LoadIdle {
                    pattern: engine::test::LoadPattern::RapidLoadAndIdle,
                    pauses,
                }),
            },
        ));
    }
    events.push(event(5, EventKind::Finished));
    for recorded in &events {
        recorder.record(recorded);
        live.apply(recorded);
    }
    let directory = recorder.directory().to_path_buf();
    recorder.finish(record::SAVE_BOUND).saved.must();
    settle(&directory);
    let loaded = record::load(&directory).must();
    let (pattern, pauses) = loaded.state.pauses().must();
    assert_eq!(pattern, engine::test::LoadPattern::RapidLoadAndIdle);
    assert_eq!(
        pauses,
        &std::collections::BTreeMap::from([(core(0), 4), (core(1), 0)])
    );
    assert_eq!(live.pauses(), loaded.state.pauses());
}
