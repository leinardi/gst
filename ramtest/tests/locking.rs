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

//! What `cautes-ramtest` reports of its locked memory and huge pages against what the kernel says
//! of the process meanwhile: `VmLck` of `/proc/<pid>/status` and `AnonHugePages` of
//! `smaps_rollup`.

#[path = "common/worker.rs"]
mod worker;

use std::fs;
use std::time::Duration;

use ramtest::system::field_kib;
use worker::{Worker, kind};

const TIMEOUT: Duration = Duration::from_secs(60);

fn proc_kib(pid: u32, file: &str, key: &str) -> u64 {
    let text = fs::read_to_string(format!("/proc/{pid}/{file}")).expect("the worker's /proc file");
    field_kib(&text, key).unwrap_or_else(|| panic!("{key} in /proc/{pid}/{file}"))
}

#[test]
fn reported_locked_bytes_and_huge_pages_match_the_kernel() {
    let mut worker = Worker::start(&["--size-mib", "64", "--threads", "2", "--secs", "60"]);
    let pid = worker.child.id();
    let started = worker.wait_for("started", TIMEOUT).expect("started");
    let locked = started["locked_bytes"].as_u64().expect("locked_bytes");
    assert_eq!(
        proc_kib(pid, "status", "VmLck") * 1024,
        locked,
        "VmLck against {started}"
    );
    // The whole mapping where the limit allows it, else as much as the limit allows.
    let size = started["bytes"].as_u64().expect("bytes");
    match started["lock_limit_bytes"].as_u64() {
        Some(limit) => assert_eq!(locked, size.min(limit / 4096 * 4096), "{started}"),
        None => assert_eq!(locked, size, "{started}"),
    }
    // Huge pages are read every fifth second: the 1st, 6th and 11th progress lines carry a fresh
    // reading. Each is compared with the kernel's value read just after it arrived, and with
    // the one read after the line before it: within one sample.
    let mut previous = None;
    let mut matched = Vec::new();
    for line in 0..11 {
        let progress = worker.wait_for("progress", TIMEOUT).expect("progress");
        assert_eq!(kind(&progress), "progress");
        let kernel = proc_kib(pid, "smaps_rollup", "AnonHugePages");
        if line % 5 == 0 {
            let reported = progress["huge_pages_kib"]
                .as_u64()
                .expect("huge pages read");
            matched.push(reported == kernel || Some(reported) == previous);
        }
        previous = Some(kernel);
    }
    assert!(
        matched.iter().all(|&same| same),
        "{matched:?}: {:?}",
        worker.seen
    );
    worker.send("stop");
    worker.wait_exit(TIMEOUT).expect("the worker ends");
    worker.drain();
    let done = worker.seen.last().expect("done");
    assert_eq!(done["reason"], "stopped");
    assert!(done["huge_pages_kib"].is_u64(), "{done}");
}
