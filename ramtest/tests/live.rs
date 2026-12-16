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

//! `cautes-ramtest` as the application runs it: a process with its standard input held open. The
//! shape and order of its lines, completion, and stops within a second.

#[path = "common/worker.rs"]
mod worker;

use std::time::Duration;

use proptest::prelude::*;
use serde_json::Value;
use worker::{Worker, kind};

/// The bound of a stop: from the command to the end of the process.
const STOP_BOUND: Duration = Duration::from_secs(1);
/// Generous: a debug build filling 1 GiB on a busy CI runner.
const START_TIMEOUT: Duration = Duration::from_secs(60);

const EVENTS: [&str; 6] = [
    "preparing",
    "started",
    "progress",
    "error",
    "notice",
    "done",
];

/// Every line is a version 1 event; `preparing` lines, then `started`, then the rest, `done`
/// last and only once.
fn check_shape(lines: &[Value]) {
    assert!(!lines.is_empty(), "no output");
    for line in lines {
        assert_eq!(line["version"], 1, "{line}");
        assert!(EVENTS.contains(&kind(line)), "unknown event: {line}");
    }
    let started = lines
        .iter()
        .position(|line| kind(line) == "started")
        .expect("a started line");
    assert!(started > 0, "no preparing line before started");
    assert!(
        lines[..started]
            .iter()
            .all(|line| kind(line) == "preparing"),
        "only preparing lines before started: {lines:?}"
    );
    assert!(
        lines[started + 1..]
            .iter()
            .all(|line| !["preparing", "started"].contains(&kind(line))),
        "{lines:?}"
    );
    let last = lines.last().expect("not empty");
    assert_eq!(kind(last), "done", "done is last");
    assert_eq!(
        lines.iter().filter(|line| kind(line) == "done").count(),
        1,
        "one done"
    );
}

#[test]
fn a_completed_run_has_the_documented_shape() {
    let mut worker = Worker::start(&["--size-mib", "64", "--threads", "2", "--hold-secs", "0"]);
    let started = worker.wait_for("started", START_TIMEOUT).expect("started");
    assert_eq!(started["threads"], 2);
    assert_eq!(started["thread_ranges"].as_array().map(Vec::len), Some(2));
    assert_eq!(started["oom_score_adj"], 1000);
    let (status, _) = worker.wait_exit(START_TIMEOUT).expect("one round ends");
    worker.drain();
    check_shape(&worker.seen);
    let done = worker.seen.last().expect("done");
    assert_eq!(done["reason"], "complete");
    assert_eq!(done["rounds"], 1);
    assert_eq!(done["errors"], 0);
    assert_eq!(status.code(), Some(0), "{done}");
    // Standard input was held open throughout: the run completed, it was not stopped by its end.
    assert!(worker.stdin.is_some());
}

/// Sends `stop` (or closes standard input) `delay` after `started` and checks the worker ends
/// within the bound, stopped.
fn stop_within_the_bound(args: &[&str], delay: Duration, by_end_of_input: bool) {
    let mut worker = Worker::start(args);
    worker.wait_for("started", START_TIMEOUT).expect("started");
    std::thread::sleep(delay);
    if by_end_of_input {
        worker.stdin = None;
    } else {
        worker.send("stop");
    }
    let (status, took) = worker
        .wait_exit(Duration::from_secs(10))
        .expect("the worker ends");
    worker.drain();
    assert!(
        took <= STOP_BOUND,
        "{args:?}: ended {took:?} after the stop"
    );
    check_shape(&worker.seen);
    let done = worker.seen.last().expect("done");
    assert_eq!(done["reason"], "stopped", "{done}");
    assert_eq!(status.code(), Some(0), "{done}");
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 8,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    /// A stop at a random point of a pass, on 64 MiB to 1 GiB.
    #[test]
    fn a_stop_at_any_point_ends_the_worker_within_a_second(
        mebibytes in 64u32..=1024,
        delay_ms in 0u64..1500,
    ) {
        let size = mebibytes.to_string();
        stop_within_the_bound(
            &["--size-mib", &size, "--secs", "3600"],
            Duration::from_millis(delay_ms),
            false,
        );
    }
}

#[test]
fn a_stop_during_the_hold_test_ends_the_worker_within_a_second() {
    stop_within_the_bound(
        &["--size-mib", "64", "--tests", "hold", "--hold-secs", "60"],
        Duration::from_millis(500),
        false,
    );
}

#[test]
fn the_end_of_input_during_the_hold_test_ends_the_worker_within_a_second() {
    stop_within_the_bound(
        &["--size-mib", "64", "--tests", "hold", "--hold-secs", "60"],
        Duration::from_millis(500),
        true,
    );
}
