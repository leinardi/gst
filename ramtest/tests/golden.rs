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

//! The golden session: one of each event, written through the real serializer from a scripted
//! session with nothing live in it (fixed addresses, the fake clock, the fake system source). It
//! is the fixture the parser of `engine` reads. `CAUTES_BLESS=1` rewrites it.

#[path = "common/buffer.rs"]
mod buffer;

use std::time::Duration;

use buffer::SharedBuffer;
use ramtest::clock::{Clock, FakeClock};
use ramtest::output::Output;
use ramtest::protocol::{
    self, Address, Event, NoticeKind, Pause, Phase, PressureState, Range, Reason, ThreadProgress,
};
use ramtest::record::ErrorRecord;
use ramtest::system::Sample;

const GOLDEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/session.jsonl");
const GIB: u64 = 1 << 30;
const GIB_USIZE: usize = 1 << 30;
const MAPPING: usize = 0x7f00_0000_0000;

fn seconds(clock: &FakeClock) -> f64 {
    clock.now().as_secs_f64()
}

/// The baseline, a fill with a pause, and the start.
fn prologue(output: &Output, clock: &FakeClock) {
    let bytes = GIB;
    let half = MAPPING + GIB_USIZE / 2;

    output.emit(&Event::Preparing {
        seconds: seconds(clock),
        phase: Phase::Baseline,
        bytes: 0,
        target_bytes: bytes,
        locked_bytes: 0,
        paused: None,
    });
    clock.advance(Duration::from_secs(2));
    output.emit(&Event::Preparing {
        seconds: seconds(clock),
        phase: Phase::Fill,
        bytes: bytes / 2,
        target_bytes: bytes,
        locked_bytes: 8 << 20,
        paused: Some(Pause::Pressure),
    });
    clock.advance(Duration::from_millis(1500));
    output.emit(&Event::Started {
        seconds: seconds(clock),
        bytes,
        threads: 2,
        tests: ["own-address", "mirror-copy"].to_vec(),
        seed: 42,
        mapping: Range {
            start: Address(MAPPING),
            end: Address(MAPPING + GIB_USIZE),
        },
        thread_ranges: vec![
            Range {
                start: Address(MAPPING),
                end: Address(half),
            },
            Range {
                start: Address(half),
                end: Address(MAPPING + GIB_USIZE),
            },
        ],
        locked_bytes: 8 << 20,
        lock_limit_bytes: Some(8 << 20),
        huge_pages_advised: true,
        oom_score_adj: Some(1000),
        pressure: PressureState::Available,
        baseline_stall_percent: Some(0.5),
        baseline_swap_kib: Some(2048),
        baseline_swap_in_kib_per_sec: 4,
    });
}

/// The session: the prologue, a second of tests, an error found by the copy test, an unknown
/// command, then `stop` and the end.
fn session() -> Vec<u8> {
    let buffer = SharedBuffer::default();
    let output = Output::new(Box::new(buffer.clone()));
    let clock = FakeClock::new();
    let sample = Sample {
        mem_total_kib: Some(16 * GIB / 1024),
        mem_available_kib: Some(12 * GIB / 1024),
        swap_total_kib: Some(8 * GIB / 1024),
        swap_free_kib: Some(8 * GIB / 1024 - 2048),
        own_swap_kib: Some(0),
        swap_in_kib: Some(40_960),
        stall_total_us: Some(123_456),
    };
    let half = MAPPING + GIB_USIZE / 2;
    prologue(&output, &clock);
    clock.advance(Duration::from_secs(1));
    output.emit(&Event::Progress {
        seconds: seconds(&clock),
        bytes: 12 * GIB,
        rate: 12 * GIB,
        errors: 0,
        swap_kib: sample.own_swap_kib,
        system_swap_kib: sample.system_swap_kib(),
        system_swap_total_kib: sample.swap_total_kib,
        swap_in_kib: Some(1024),
        pressure: Some(0.25),
        available_kib: sample.mem_available_kib,
        huge_pages_kib: Some(512 << 10),
        threads: vec![
            ThreadProgress {
                test: Some("mirror-copy"),
                round: 1,
                sweeps: 2,
                rounds: 1,
            },
            ThreadProgress {
                test: Some("own-address"),
                round: 0,
                sweeps: 1,
                rounds: 0,
            },
        ],
    });
    clock.advance(Duration::from_millis(250));
    output.emit(&Event::error(
        &ErrorRecord {
            test: "mirror-copy",
            thread: 0,
            round: 0,
            address: half - 0x1000,
            source: Some(MAPPING + 0x1000),
            expected: 0x0123_4567_89ab_cdef,
            actual: 0x0123_4567_89ab_cdee,
            reread: 0x0123_4567_89ab_cdee,
        },
        clock.now(),
    ));
    clock.advance(Duration::from_millis(250));
    output.emit(&Event::notice(
        NoticeKind::UnknownCommand,
        "pause",
        clock.now(),
    ));
    // Then `stop` arrives.
    clock.advance(Duration::from_millis(100));
    let mut histogram = [0; 64];
    histogram[0] = 1;
    output.emit(&Event::Done {
        seconds: seconds(&clock),
        huge_pages_kib: Some(512 << 10),
        reason: Reason::Stopped,
        errors: 1,
        detailed_errors: 1,
        bit_histogram: protocol::histogram_pairs(&histogram),
        rounds: 0,
        bytes: 13 * GIB,
        notices: 1,
    });
    let events = buffer.events();
    let kinds: Vec<&str> = events
        .iter()
        .map(|event| event["event"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(
        kinds,
        [
            "preparing",
            "preparing",
            "started",
            "progress",
            "error",
            "notice",
            "done"
        ]
    );
    assert!(events.iter().all(|event| event["version"] == 1));
    buffer.bytes()
}

#[test]
fn the_session_matches_the_golden_file() {
    let produced = session();
    if std::env::var_os("CAUTES_BLESS").is_some_and(|bless| bless == "1") {
        std::fs::write(GOLDEN, &produced).expect("the golden file is written");
    }
    let golden = std::fs::read(GOLDEN).expect("the golden file exists; CAUTES_BLESS=1 writes it");
    assert!(
        golden == produced,
        "the session differs from {GOLDEN}; run with CAUTES_BLESS=1 if the change is intended:\n{}",
        String::from_utf8_lossy(&produced)
    );
}
