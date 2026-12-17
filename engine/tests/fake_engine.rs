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

//! The fake engines (`engine/src/bin/fake-engine.rs`), driven directly: each script does what it
//! is written to do, read back through the parsers the supervisor uses.

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::Duration;

use engine::driver::stream::Reader;
use engine::driver::{mlucas, opendcdiag, ramtest};
use engine::process::{Flow, Report};
use machine::time::{Clock, SystemClock};
use rustix::process::{Pid, Signal};

const FAKE: &str = env!("CARGO_BIN_EXE_fake-engine");

/// How long a script may take to do what it says.
const BOUND: Duration = Duration::from_secs(20);

/// How long a script that should keep running is watched.
const WATCH: Duration = Duration::from_millis(500);

/// A fake engine under test, with its report file (Mlucas) or its standard output collected.
struct Run {
    child: Child,
    output: Option<thread::JoinHandle<Vec<u8>>>,
    stderr: Option<thread::JoinHandle<Vec<u8>>>,
    report: Option<PathBuf>,
    _directory: tempfile::TempDir,
}

fn start(driver: &str, script: &str) -> Run {
    let directory = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
    let report = (driver == "mlucas").then(|| directory.path().join("report.jsonl"));
    let mut command = Command::new(FAKE);
    command.args(["--fake-driver", driver, "--fake-script", script]);
    if let Some(report) = &report {
        command.args(["-fft", "64", "-report"]).arg(report);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("fake-engine: {error}"));
    let output = Some(drain(child.stdout.take()));
    let stderr = Some(drain(child.stderr.take()));
    Run {
        child,
        output,
        stderr,
        report,
        _directory: directory,
    }
}

fn drain(stream: Option<impl Read + Send + 'static>) -> thread::JoinHandle<Vec<u8>> {
    let mut stream = stream.unwrap_or_else(|| panic!("no stream"));
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _read = stream.read_to_end(&mut bytes);
        bytes
    })
}

impl Run {
    /// Waits for the exit within the bound.
    fn wait(&mut self) -> ExitStatus {
        let clock = SystemClock::new();
        loop {
            if let Some(status) = self
                .child
                .try_wait()
                .unwrap_or_else(|error| panic!("wait: {error}"))
            {
                return status;
            }
            assert!(clock.now() < BOUND, "the fake did not end");
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// Whether it still runs after the watch.
    fn keeps_running(&mut self) -> bool {
        thread::sleep(WATCH);
        self.child
            .try_wait()
            .unwrap_or_else(|error| panic!("wait: {error}"))
            .is_none()
    }

    fn signal(&self, signal: Signal) {
        let pid = Pid::from_raw(i32::try_from(self.child.id()).unwrap_or_default())
            .unwrap_or_else(|| panic!("pid"));
        rustix::process::kill_process(pid, signal).unwrap_or_else(|error| panic!("kill: {error}"));
    }

    fn stop(&mut self) {
        let stdin = self.child.stdin.as_mut().unwrap_or_else(|| panic!("stdin"));
        stdin
            .write_all(b"stop\n")
            .unwrap_or_else(|error| panic!("stop: {error}"));
    }

    /// What it wrote: the report for Mlucas, standard output otherwise; once it has ended.
    fn written(&mut self) -> (Vec<u8>, Vec<u8>) {
        let join = |handle: Option<thread::JoinHandle<Vec<u8>>>| {
            handle
                .map(|handle| {
                    handle
                        .join()
                        .unwrap_or_else(|_panic| panic!("a stream reader panicked"))
                })
                .unwrap_or_default()
        };
        let output = join(self.output.take());
        let stderr = join(self.stderr.take());
        match &self.report {
            Some(report) => (fs::read(report).unwrap_or_default(), stderr),
            None => (output, stderr),
        }
    }
}

impl Drop for Run {
    /// A failed test leaves no fake running.
    fn drop(&mut self) {
        let _killed = self.child.kill();
        let _reaped = self.child.wait();
    }
}

fn mlucas_events(bytes: &[u8]) -> (Vec<mlucas::Event>, u64) {
    let mut events = Vec::new();
    let mut reader = Reader::new(mlucas::Parser);
    reader.feed(bytes, |event| events.push(event));
    reader.finish(|event| events.push(event));
    (events, reader.counts().unknown)
}

fn opendcdiag_events(bytes: &[u8]) -> (Vec<opendcdiag::Event>, u64) {
    let mut events = Vec::new();
    let mut reader = Reader::new(opendcdiag::Parser::new());
    reader.feed(bytes, |event| events.push(event));
    reader.finish(|event| events.push(event));
    (events, reader.counts().unknown)
}

fn ramtest_events(bytes: &[u8]) -> (Vec<ramtest::Event>, u64) {
    let mut events = Vec::new();
    let mut reader = Reader::new(ramtest::Parser);
    reader.feed(bytes, |event| events.push(event));
    reader.finish(|event| events.push(event));
    (events, reader.counts().unknown)
}

/// What a run says, summed up the same way for every driver.
#[derive(Debug, Default, PartialEq, Eq)]
struct Said {
    /// Units of verified work: passed radix sets, passed tests, `progress` lines.
    progress: usize,
    /// Failures: a failed radix set, a failed test, an `error` line.
    failures: usize,
    /// The end: Mlucas's `done`, OpenDCDiag's `exit`, the worker's `done` reason.
    end: Option<String>,
    /// Lines the parser did not know.
    unknown: u64,
}

fn summary(driver: &str, bytes: &[u8]) -> Said {
    let mut said = Said::default();
    match driver {
        "mlucas" => {
            let (events, unknown) = mlucas_events(bytes);
            said.unknown = unknown;
            for event in events {
                said.progress += usize::from(event.is_verified());
                said.failures += usize::from(event.is_failure());
                if let mlucas::Event::Done { .. } = event {
                    said.end = Some("done".to_owned());
                }
            }
        }
        "opendcdiag" => {
            let (events, unknown) = opendcdiag_events(bytes);
            said.unknown = unknown;
            for event in events {
                match event {
                    opendcdiag::Event::Result {
                        result: opendcdiag::TestResult::Pass,
                        ..
                    } => said.progress += 1,
                    opendcdiag::Event::Failure(_) => said.failures += 1,
                    opendcdiag::Event::Exit(exit) => said.end = Some(format!("{exit:?}")),
                    opendcdiag::Event::Result { .. } | opendcdiag::Event::TestStarted { .. } => {}
                }
            }
        }
        _ => {
            let (events, unknown) = ramtest_events(bytes);
            said.unknown = unknown;
            for event in events {
                match event {
                    ramtest::Event::Progress { .. } => said.progress += 1,
                    ramtest::Event::Error(_) => said.failures += 1,
                    ramtest::Event::Done(done) => said.end = Some(format!("{:?}", done.reason)),
                    ramtest::Event::Preparing { .. }
                    | ramtest::Event::Started { .. }
                    | ramtest::Event::Notice { .. } => {}
                }
            }
        }
    }
    said
}

const DRIVERS: [&str; 3] = ["mlucas", "opendcdiag", "ramtest"];

fn end_of_pass(driver: &str) -> &'static str {
    match driver {
        "mlucas" => "done",
        "opendcdiag" => "Pass",
        _ => "Complete",
    }
}

#[test]
fn pass_passes_and_exit_2_passes_then_exits_2() {
    for driver in DRIVERS {
        for (script, code) in [("pass", 0), ("exit-2", 2)] {
            let mut run = start(driver, script);
            assert_eq!(run.wait().code(), Some(code), "{driver} {script}");
            let (bytes, _) = run.written();
            let said = summary(driver, &bytes);
            assert!(
                said.progress > 0 && said.failures == 0,
                "{driver} {script}: {said:?}"
            );
            assert_eq!(
                said.end.as_deref(),
                Some(end_of_pass(driver)),
                "{driver} {script}"
            );
        }
    }
}

#[test]
fn fail_and_fail_at_exit_fail() {
    for driver in DRIVERS {
        for script in ["fail", "fail-at-exit"] {
            let mut run = start(driver, script);
            assert_eq!(run.wait().code(), Some(1), "{driver} {script}");
            let (bytes, _) = run.written();
            let said = summary(driver, &bytes);
            assert!(said.failures > 0, "{driver} {script}: {said:?}");
            if script == "fail-at-exit" {
                // The failure is the last thing written (the worker's done follows its error).
                let text = String::from_utf8_lossy(&bytes);
                let last = text.lines().last().unwrap_or_default();
                let expected = match driver {
                    "mlucas" => "\"status\":\"failed\"",
                    "opendcdiag" => "exit: fail",
                    _ => "\"errors\":1",
                };
                assert!(last.contains(expected), "{driver}: {last}");
            }
        }
    }
}

#[test]
fn exit_and_crash_end_without_an_end() {
    for driver in DRIVERS {
        let mut run = start(driver, "exit");
        assert_eq!(run.wait().code(), Some(1), "{driver}");
        let said = summary(driver, &run.written().0);
        assert!(
            said.progress > 0 && said.failures == 0 && said.end.is_none(),
            "{driver}: {said:?}"
        );

        let mut run = start(driver, "crash");
        assert_eq!(run.wait().signal(), Some(11), "{driver}");
        let said = summary(driver, &run.written().0);
        assert!(
            said.progress > 0 && said.end.is_none(),
            "{driver}: {said:?}"
        );
    }
}

#[test]
fn run_and_flood_go_on_until_stopped() {
    for driver in DRIVERS {
        for script in ["run", "flood"] {
            let mut run = start(driver, script);
            assert!(run.keeps_running(), "{driver} {script}");
            if driver == "ramtest" {
                run.stop();
                assert_eq!(run.wait().code(), Some(0), "{driver} {script}");
            } else {
                run.signal(Signal::TERM);
                assert_eq!(run.wait().signal(), Some(15), "{driver} {script}");
            }
            let said = summary(driver, &run.written().0);
            let least = if script == "flood" { 1000 } else { 2 };
            assert!(
                said.progress >= least && said.failures == 0,
                "{driver} {script}: {said:?}"
            );
            assert_eq!(
                said.end.as_deref(),
                (driver == "ramtest").then_some("Stopped"),
                "{driver} {script}"
            );
        }
    }
}

#[test]
fn hang_is_silent_and_ignore_stop_ignores_it() {
    for driver in DRIVERS {
        let mut run = start(driver, "hang");
        run.stop();
        assert!(run.keeps_running(), "{driver}");
        run.signal(Signal::TERM);
        assert_eq!(run.wait().signal(), Some(15), "{driver}");
        assert_eq!(run.written().0, Vec::<u8>::new(), "{driver}");

        let mut run = start(driver, "ignore-stop");
        // Running for a while first: its handler is in place.
        assert!(run.keeps_running(), "{driver}");
        run.stop();
        run.signal(Signal::TERM);
        assert!(run.keeps_running(), "{driver}");
        run.signal(Signal::KILL);
        assert_eq!(run.wait().signal(), Some(9), "{driver}");
        let said = summary(driver, &run.written().0);
        assert!(
            said.progress > 0 && said.end.is_none(),
            "{driver}: {said:?}"
        );
    }
}

#[test]
fn garbage_and_chatter_say_nothing_valid() {
    for driver in DRIVERS {
        let mut run = start(driver, "garbage");
        assert_eq!(run.wait().code(), Some(0), "{driver}");
        let said = summary(driver, &run.written().0);
        assert!(said.unknown > 0, "{driver}: {said:?}");
        assert_eq!(
            (said.progress, said.failures, said.end),
            (0, 0, None),
            "{driver}"
        );

        let mut run = start(driver, "chatter");
        run.stop();
        assert!(run.keeps_running(), "{driver}");
        run.signal(Signal::KILL);
        run.wait();
        let said = summary(driver, &run.written().0);
        assert_eq!(
            (said.progress, said.failures, said.end.clone()),
            (0, 0, None),
            "{driver}"
        );
        assert!(said.unknown > 10, "{driver}: {said:?}");
    }
}

/// The live state of a process: its state letter and its process group.
fn stat(pid: i32) -> Option<(String, i32)> {
    let text = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let (_, fields) = text.rsplit_once(')')?;
    let fields: Vec<&str> = fields.split_ascii_whitespace().collect();
    Some(((*fields.first()?).to_owned(), fields.get(2)?.parse().ok()?))
}

#[test]
fn fork_leaves_a_child_in_its_group_and_one_outside() {
    for driver in DRIVERS {
        let mut run = start(driver, "fork");
        let fake = i32::try_from(run.child.id()).unwrap_or_default();
        let group = stat(fake).map(|(_, group)| group);
        assert_eq!(run.wait().code(), Some(0), "{driver}");
        let (bytes, stderr) = run.written();
        assert!(summary(driver, &bytes).end.is_some(), "{driver}");
        let stderr = String::from_utf8_lossy(&stderr).into_owned();
        let pid_of = |name: &str| -> i32 {
            stderr
                .lines()
                .find_map(|line| line.strip_prefix(name)?.trim().parse().ok())
                .unwrap_or_else(|| panic!("{driver}: no {name} in {stderr:?}"))
        };
        let (child, detached) = (pid_of("child "), pid_of("detached "));
        let _reap = Killed(vec![child, detached]);
        let (child_state, child_group) =
            stat(child).unwrap_or_else(|| panic!("{driver}: the child is gone"));
        let (detached_state, detached_group) =
            stat(detached).unwrap_or_else(|| panic!("{driver}: the detached child is gone"));
        assert!(child_state != "Z" && detached_state != "Z", "{driver}");
        assert_eq!(Some(child_group), group, "{driver}");
        assert_eq!(detached_group, detached, "{driver}");
    }
}

/// Kills its processes when dropped, so a failed assertion leaves none behind.
struct Killed(Vec<i32>);

impl Drop for Killed {
    fn drop(&mut self) {
        for pid in self.0.iter().filter_map(|pid| Pid::from_raw(*pid)) {
            let _gone = rustix::process::kill_process(pid, Signal::KILL);
        }
    }
}

/// Whether the process holds a descriptor to `file`.
fn holds(pid: u32, file: &Path) -> bool {
    fs::read_dir(format!("/proc/{pid}/fd")).is_ok_and(|entries| {
        entries
            .filter_map(Result::ok)
            .any(|entry| fs::read_link(entry.path()).is_ok_and(|target| target == file))
    })
}

/// Mlucas on a real FIFO: `fifo-late` opens it two seconds late and passes, `fifo-never` never
/// opens it.
#[test]
fn the_fifo_scripts_open_late_or_never() {
    let directory = tempfile::tempdir().unwrap();
    for (script, opens) in [("fifo-late", true), ("fifo-never", false)] {
        let mut report = Report::create(directory.path().join(script)).unwrap();
        let mut child = Command::new(FAKE)
            .args([
                "--fake-driver",
                "mlucas",
                "--fake-script",
                script,
                "-report",
            ])
            .arg(report.path())
            .spawn()
            .unwrap();
        thread::sleep(Duration::from_secs(1));
        assert!(
            !holds(child.id(), report.path()),
            "{script} opened its report within a second"
        );
        let status = child.wait().unwrap();
        assert_eq!(status.code(), Some(0), "{script}");
        report.engine_ended();
        let mut bytes = Vec::new();
        let clock = SystemClock::new();
        while report.read(&mut bytes, 1 << 20).unwrap() == Flow::Open {
            assert!(clock.now() < BOUND);
            thread::sleep(Duration::from_millis(10));
        }
        let said = summary("mlucas", &bytes);
        assert_eq!(said.end.is_some(), opens, "{script}: {said:?}");
        assert_eq!(bytes.is_empty(), !opens, "{script}");
    }
}

#[test]
fn the_driver_only_scripts() {
    let mut run = start("opendcdiag", "all-skipped");
    assert_eq!(run.wait().code(), Some(0));
    let (events, _) = opendcdiag_events(&run.written().0);
    let results: Vec<&opendcdiag::TestResult> = events
        .iter()
        .filter_map(|event| match event {
            opendcdiag::Event::Result { result, .. } => Some(result),
            opendcdiag::Event::TestStarted { .. }
            | opendcdiag::Event::Failure(_)
            | opendcdiag::Event::Exit(_) => None,
        })
        .collect();
    assert!(
        !results.is_empty()
            && results
                .iter()
                .all(|result| **result == opendcdiag::TestResult::Skip),
        "{results:?}"
    );
    assert!(events.contains(&opendcdiag::Event::Exit(opendcdiag::Exit::Pass)));

    let mut run = start("ramtest", "done-then-kill");
    assert_eq!(run.wait().signal(), Some(9));
    assert_eq!(
        summary("ramtest", &run.written().0).end.as_deref(),
        Some("Complete")
    );

    let mut run = start("ramtest", "swap");
    assert_eq!(run.wait().code(), Some(1));
    let said = summary("ramtest", &run.written().0);
    assert_eq!((said.failures, said.end.as_deref()), (1, Some("Swap")));

    for (driver, script) in [
        ("ramtest", "fifo-late"),
        ("mlucas", "all-skipped"),
        ("opendcdiag", "swap"),
        ("opendcdiag", "nonsense"),
    ] {
        let status = Command::new(FAKE)
            .args([
                "--fake-driver",
                driver,
                "--fake-script",
                script,
                "-report",
                "/dev/null",
            ])
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(64), "{driver} {script}");
    }
}

/// The driver comes from the program's name and the script from the environment, as when the
/// fake stands in a libexec directory.
#[test]
fn a_link_named_after_an_engine_is_that_engine() {
    let directory = tempfile::tempdir().unwrap();
    let link = directory.path().join("cautes-ramtest");
    std::os::unix::fs::symlink(FAKE, &link).unwrap();
    let mut child = Command::new(&link)
        .env("CAUTES_FAKE_SCRIPT", "pass")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let lines: Vec<String> = BufReader::new(child.stdout.take().unwrap())
        .lines()
        .map_while(Result::ok)
        .collect();
    assert_eq!(child.wait().unwrap().code(), Some(0));
    assert!(
        lines
            .last()
            .is_some_and(|line| line.contains("\"complete\"")),
        "{lines:?}"
    );
    drop(File::open(&link).unwrap());
}
