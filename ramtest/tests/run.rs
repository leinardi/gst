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

#![cfg(test)]

//! Whole runs in process: the real mapping and threads, a fake system, commands through a pipe and
//! the output read back.

#[path = "common/buffer.rs"]
mod buffer;

use std::io::{PipeWriter, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use buffer::SharedBuffer;
use ramtest::cli::{self, Options};
use ramtest::clock::SystemClock;
use ramtest::output::Output;
use ramtest::record::RunHook;
use ramtest::run::{self, Environment, StartError, Status};
use ramtest::system::FakeSystem;
use serde_json::Value;

const GIB_KIB: u64 = 1 << 20;

fn options(args: &[&str]) -> Options {
    cli::parse(args.iter().map(|&arg| arg.to_owned())).expect("valid arguments")
}

/// A run in a thread, with its output and the writing end of its commands.
struct InProcess {
    output: SharedBuffer,
    commands: Option<PipeWriter>,
    run: JoinHandle<Result<Status, StartError>>,
}

impl InProcess {
    fn start(args: &[&str], hook: Option<Box<RunHook>>) -> Self {
        let options = options(args);
        let output = SharedBuffer::default();
        let (reader, writer) = std::io::pipe().expect("a pipe");
        let environment = Environment::new(
            Box::new(FakeSystem::with_memory(64 * GIB_KIB)),
            Box::new(SystemClock::new()),
            Output::new(Box::new(output.clone())),
            Box::new(reader),
        );
        let environment = match hook {
            Some(hook) => environment.with_hook(hook),
            None => environment,
        };
        let run = thread::spawn(move || run::run(&options, environment));
        Self {
            output,
            commands: Some(writer),
            run,
        }
    }

    fn send(&mut self, command: &str) {
        let commands = self.commands.as_mut().expect("the commands are open");
        writeln!(commands, "{command}").expect("the command is written");
    }

    /// Waits up to ten seconds for a line of `event`.
    fn wait_for(&self, event: &str) -> Value {
        for _ in 0..1000 {
            if let Some(found) = self
                .output
                .events()
                .into_iter()
                .find(|line| line["event"] == event)
            {
                return found;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("no {event} line: {:?}", self.output.events());
    }

    fn finish(self) -> (Status, Vec<Value>) {
        let status = self
            .run
            .join()
            .expect("the run does not panic")
            .expect("the run starts");
        (status, self.output.events())
    }
}

/// A flip at the first checkpoint, then `stop`: the run ends stopped, and failed.
#[test]
fn an_error_then_a_stop_is_stopped_with_status_1() {
    let flipped = Arc::new(AtomicBool::new(false));
    let hook = {
        let flipped = Arc::clone(&flipped);
        move |_thread: usize, live: &mut [u64]| {
            if !flipped.swap(true, Ordering::SeqCst) {
                live[0] ^= 1 << 5;
            }
        }
    };
    let mut run = InProcess::start(
        &[
            "--size-mib",
            "8",
            "--threads",
            "1",
            "--tests",
            "random",
            "--secs",
            "3600",
            "--no-lock",
        ],
        Some(Box::new(hook)),
    );
    let error = run.wait_for("error");
    assert_eq!(error["difference"], "0x0000000000000020");
    run.send("stop");
    let (status, events) = run.finish();
    let done = events.last().expect("a done line");
    assert_eq!(done["event"], "done");
    assert_eq!(done["reason"], "stopped");
    assert_eq!(done["errors"], 1);
    assert_eq!(done["bit_histogram"], serde_json::json!([[5, 1]]));
    assert_eq!(status, Status::Errors);
}

/// An unknown command is a counted notice, and the run goes on until `stop`.
#[test]
fn an_unknown_command_is_a_counted_notice() {
    let mut run = InProcess::start(
        &[
            "--size-mib",
            "8",
            "--threads",
            "1",
            "--secs",
            "3600",
            "--no-lock",
        ],
        None,
    );
    run.wait_for("started");
    run.send("pause please");
    let notice = run.wait_for("notice");
    assert_eq!(notice["kind"], "unknown-command");
    assert_eq!(notice["detail"], "pause please");
    run.send("stop");
    let (status, events) = run.finish();
    let done = events.last().expect("a done line");
    assert_eq!(done["reason"], "stopped");
    assert_eq!(done["notices"], 1);
    assert_eq!(done["errors"], 0);
    assert_eq!(status, Status::Passed);
}

/// A stop already waiting when the fill begins: `done`, stopped, without `started`; nothing was
/// tested, nothing failed.
#[test]
fn a_stop_during_the_fill_ends_before_started() {
    let mut run = InProcess::start(
        // Large enough that the fill is still running when the reader has read the stop.
        &[
            "--size-mib",
            "512",
            "--threads",
            "1",
            "--secs",
            "3600",
            "--no-lock",
        ],
        None,
    );
    run.send("stop");
    let (status, events) = run.finish();
    let (done, before) = events.split_last().expect("a done line");
    assert!(
        before.iter().all(|line| line["event"] == "preparing"),
        "only preparing lines before done: {events:?}"
    );
    assert_eq!(done["event"], "done");
    assert_eq!(done["reason"], "stopped");
    assert_eq!(done["rounds"], 0);
    assert_eq!(done["errors"], 0);
    assert_eq!(status, Status::Passed);
}

/// The end of the commands is a stop: the application is gone.
#[test]
fn the_end_of_the_commands_is_a_stop() {
    let mut run = InProcess::start(
        &[
            "--size-mib",
            "8",
            "--threads",
            "1",
            "--secs",
            "3600",
            "--no-lock",
        ],
        None,
    );
    run.wait_for("started");
    run.commands = None;
    let (status, events) = run.finish();
    assert_eq!(events.last().expect("a done line")["reason"], "stopped");
    assert_eq!(status, Status::Passed);
}
/// Each thread's completed rounds are read before the bytes moved: with the report held between
/// the two reads while rounds end, every report's bytes still cover every thread's rounds.
#[test]
fn a_report_never_counts_more_rounds_than_its_bytes_moved() {
    let options = options(&[
        "--size-mib",
        "8",
        "--threads",
        "2",
        "--tests",
        "own-address",
        "--secs",
        "3",
        "--no-lock",
    ]);
    let output = SharedBuffer::default();
    let (reader, _writer) = std::io::pipe().expect("a pipe");
    let environment = Environment::new(
        Box::new(FakeSystem::with_memory(64 * GIB_KIB)),
        Box::new(SystemClock::new()),
        Output::new(Box::new(output.clone())),
        Box::new(reader),
    )
    .with_report_hook(Box::new(|| thread::sleep(Duration::from_millis(300))));
    let status = run::run(&options, environment).expect("the run starts");
    assert_eq!(status, Status::Passed);
    let events = output.events();
    let started = events
        .iter()
        .find(|line| line["event"] == "started")
        .expect("a started line");
    let part =
        started["bytes"].as_u64().expect("bytes") / started["threads"].as_u64().expect("threads");
    let mut reports = 0;
    let mut most = 0;
    for line in events.iter().filter(|line| line["event"] == "progress") {
        reports += 1;
        let bytes = line["bytes"].as_u64().expect("bytes");
        let counts: Vec<u64> = line["threads"]
            .as_array()
            .expect("threads")
            .iter()
            .map(|thread| thread["rounds"].as_u64().expect("rounds"))
            .collect();
        most = most.max(counts.iter().copied().max().unwrap_or(0));
        // Every thread moved its part once per round at least: together, the sum of the counts.
        let rounds: u64 = counts.iter().sum();
        assert!(
            rounds * part <= bytes,
            "{rounds} rounds of {part} bytes in {bytes}: {line}"
        );
    }
    assert!(reports > 0 && most > 0, "no round was reported: {events:?}");
    let done = events.last().expect("a done line");
    assert!(done["rounds"].as_u64().expect("rounds") >= 1);
}
