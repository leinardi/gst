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

//! The engine parsers on the recorded fixtures (`tests/testdata/engines/`, its README names their
//! source) and the worker's golden file; and on input no engine writes: random bytes, random cuts,
//! and a failure after more healthy output than any bound.

// The whole crate is test code: its helpers may unwrap, as the tests do.
#![cfg(test)]

use std::{fmt::Write as _, fs, path::Path};

use engine::driver::{
    mlucas::{self, Outcome},
    opendcdiag::{self, Exit, TestResult},
    ramtest::{self, Reason},
    stream::{Counts, ParseLine, Reader},
};
use proptest::prelude::*;

fn fixture(name: &str) -> Vec<u8> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/testdata/engines");
    fs::read(dir.join(name)).unwrap()
}

fn golden() -> Vec<u8> {
    fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../ramtest/tests/golden/session.jsonl"))
        .unwrap()
}

/// The events and counts of `bytes`, read in pieces of `piece` bytes.
fn read<P: ParseLine>(parser: P, bytes: &[u8], piece: usize) -> (Vec<P::Event>, Counts) {
    let mut reader = Reader::new(parser);
    let mut events = Vec::new();
    for chunk in bytes.chunks(piece.max(1)) {
        reader.feed(chunk, |event| events.push(event));
        assert!(reader.buffered() <= P::MAX_LINE);
    }
    reader.finish(|event| events.push(event));
    (events, reader.counts())
}

fn outcomes(events: &[mlucas::Event]) -> Vec<Outcome> {
    events
        .iter()
        .filter_map(|event| match event {
            mlucas::Event::RadixSet { outcome, .. } => Some(outcome.clone()),
            mlucas::Event::FftLength { .. } | mlucas::Event::Done { .. } => None,
        })
        .collect()
}

#[test]
fn mlucas_fixtures() {
    let (events, counts) = read(mlucas::Parser, &fixture("mlucas-pass.jsonl"), 7);
    assert_eq!(counts.unknown, 0);
    assert_eq!(outcomes(&events), vec![Outcome::Passed; 10]);
    assert_eq!(
        events.last(),
        Some(&mlucas::Event::Done {
            passes: 2,
            failed: 0
        })
    );

    let (events, _) = read(mlucas::Parser, &fixture("mlucas-roundoff.jsonl"), 4096);
    assert_eq!(
        outcomes(&events),
        [Outcome::Passed, Outcome::Passed, Outcome::Roundoff]
    );
    assert!(events.iter().all(|event| !event.is_failure()));

    for (name, code) in [
        ("mlucas-failed-carry.jsonl", "ERR_CARRY"),
        ("mlucas-failed-roundoff.jsonl", "ERR_ROUNDOFF"),
        ("mlucas-failed-residue.jsonl", "ERR_INCORRECT_RES64"),
    ] {
        let (events, counts) = read(mlucas::Parser, &fixture(name), 64);
        assert_eq!(counts.unknown, 0, "{name}");
        let failures: Vec<&mlucas::Event> =
            events.iter().filter(|event| event.is_failure()).collect();
        assert_eq!(failures.len(), 1, "{name}");
        let mlucas::Event::RadixSet {
            outcome: Outcome::Failed(Some(error)),
            ..
        } = failures[0]
        else {
            panic!("{name}: {failures:?}");
        };
        assert_eq!(error.as_str(), code);
        assert!(
            matches!(events.last(), Some(mlucas::Event::Done { failed: 1, .. })),
            "{name}"
        );
    }

    let (events, counts) = read(mlucas::Parser, &fixture("mlucas-truncated.jsonl"), 13);
    assert_eq!(outcomes(&events), vec![Outcome::Passed; 5]);
    assert_eq!((counts.unknown, counts.cut), (0, 1));
}

fn results(events: &[opendcdiag::Event]) -> Vec<TestResult> {
    events
        .iter()
        .filter_map(|event| match event {
            opendcdiag::Event::Result { result, .. } => Some(result.clone()),
            opendcdiag::Event::TestStarted { .. }
            | opendcdiag::Event::Failure(_)
            | opendcdiag::Event::Exit(_) => None,
        })
        .collect()
}

fn exits(events: &[opendcdiag::Event]) -> Vec<Exit> {
    events
        .iter()
        .filter_map(|event| match event {
            opendcdiag::Event::Exit(exit) => Some(exit.clone()),
            opendcdiag::Event::TestStarted { .. }
            | opendcdiag::Event::Result { .. }
            | opendcdiag::Event::Failure(_) => None,
        })
        .collect()
}

#[test]
fn opendcdiag_fixtures() {
    let (events, counts) = read(
        opendcdiag::Parser::new(),
        &fixture("opendcdiag-pass.log"),
        333,
    );
    assert_eq!(counts.unknown, 0);
    let passing = results(&events);
    assert_eq!(
        passing
            .iter()
            .filter(|result| **result == TestResult::Pass)
            .count(),
        149
    );
    assert_eq!(
        passing
            .iter()
            .filter(|result| **result == TestResult::Skip)
            .count(),
        1
    );
    assert_eq!(exits(&events), [Exit::Pass]);

    let (events, counts) = read(
        opendcdiag::Parser::new(),
        &fixture("opendcdiag-skip.log"),
        50,
    );
    assert_eq!(counts.unknown, 0);
    assert_eq!(results(&events), [TestResult::Skip, TestResult::Skip]);
    assert_eq!(
        exits(&events),
        [Exit::Pass],
        "a log that proves nothing still says pass"
    );

    let (events, counts) = read(
        opendcdiag::Parser::new(),
        &fixture("opendcdiag-fail.log"),
        1000,
    );
    assert_eq!(counts.unknown, 0);
    let failures: Vec<&opendcdiag::Failure> = events
        .iter()
        .filter_map(|event| match event {
            opendcdiag::Event::Failure(failure) => Some(failure),
            opendcdiag::Event::TestStarted { .. }
            | opendcdiag::Event::Result { .. }
            | opendcdiag::Event::Exit(_) => None,
        })
        .collect();
    assert_eq!(failures.len(), 1);
    let failure = failures[0];
    assert_eq!(failure.test, "eigen_gemm_float_dynamic_square");
    assert_eq!(failure.cpus, [1]);
    assert_eq!(failure.cpu_mask.as_deref(), Some("X"));
    assert_eq!(failure.time_to_fail, Some(6.536));
    assert_eq!(failure.miscompares.len(), 1);
    let miscompare = &failure.miscompares[0];
    assert_eq!(miscompare.kind.as_deref(), Some("float"));
    assert_eq!(miscompare.address.as_deref(), Some("0x74d4080a4439"));
    assert_eq!(
        miscompare.actual.as_deref(),
        Some("0xbf5f8db2 (-0x1.bf1b64p-1)")
    );
    assert_eq!(
        miscompare.expected.as_deref(),
        Some("0xbf5f8cb2 (-0x1.bf1964p-1)")
    );
    assert_eq!(miscompare.mask.as_deref(), Some("0x00000100"));
    assert_eq!(exits(&events), [Exit::Fail]);

    let (events, counts) = read(
        opendcdiag::Parser::new(),
        &fixture("opendcdiag-cut.log"),
        77,
    );
    assert_eq!((counts.unknown, counts.cut), (0, 1));
    assert!(exits(&events).is_empty(), "a cut log has no end");
    assert_eq!(results(&events).len(), 39);
}

#[test]
fn a_failed_entry_keeps_within_its_bounds() {
    let value = "z".repeat(300);
    let mask = "X".repeat(8192);
    let mut log = format!(
        "tests:\n- test: {value}\n  result: fail\n  fail: {{ cpu-mask: '{mask}', time-to-fail: 1.0 }}\n  threads:\n"
    );
    for thread in 0..70 {
        write!(
            log,
            "  - thread: {thread}\n    id: {{ logical: {thread}, package: 0 }}\n    state: failed\n    messages:\n"
        )
        .unwrap();
        if thread < 10 {
            write!(
                log,
                "    - level: error\n      data-miscompare:\n       type: {value}\n       address: '{value}'\n       actual: '{value}'\n       expected: '{value}'\n       mask: '{value}'\n"
            )
            .unwrap();
        }
    }
    log.push_str("exit: fail\n");
    let (events, counts) = read(opendcdiag::Parser::new(), log.as_bytes(), 4096);
    assert_eq!((counts.unknown, counts.overlong), (0, 0));
    let failure = events
        .iter()
        .find_map(|event| match event {
            opendcdiag::Event::Failure(failure) => Some(failure),
            opendcdiag::Event::TestStarted { .. }
            | opendcdiag::Event::Result { .. }
            | opendcdiag::Event::Exit(_) => None,
        })
        .unwrap();
    assert_eq!(failure.cpus, (0..64).collect::<Vec<u32>>());
    assert_eq!(failure.miscompares.len(), 8);
    assert_eq!(
        failure.more,
        6 + 2,
        "the threads and miscompares beyond the bounds"
    );
    assert_eq!(failure.test.len(), 128);
    assert_eq!(
        failure.cpu_mask.as_deref(),
        Some(mask.as_str()),
        "the mask is kept whole"
    );
    for miscompare in &failure.miscompares {
        for value in [
            &miscompare.kind,
            &miscompare.address,
            &miscompare.actual,
            &miscompare.expected,
            &miscompare.mask,
        ] {
            assert_eq!(value.as_ref().map(String::len), Some(128));
        }
    }
}

#[test]
fn the_worker_golden_file() {
    let (events, counts) = read(ramtest::Parser, &golden(), 100);
    assert_eq!(counts.unknown, 0);
    assert_eq!(events.len(), 7);
    let ramtest::Event::Error(error) = &events[4] else {
        panic!("{events:?}");
    };
    assert_eq!(error.address, 0x7f00_1fff_f000);
    assert_eq!(error.source, Some(0x7f00_0000_1000));
    assert_eq!(error.difference, 1);
    let ramtest::Event::Progress {
        swap_kib,
        system_swap_kib,
        system_swap_total_kib,
        pressure,
        available_kib,
        threads,
        ..
    } = &events[3]
    else {
        panic!("{events:?}");
    };
    assert_eq!(*swap_kib, Some(0));
    assert_eq!(
        (*system_swap_kib, *system_swap_total_kib),
        (Some(2048), Some(8 << 20))
    );
    assert_eq!((*pressure, *available_kib), (Some(0.25), Some(12 << 20)));
    let threads: Vec<_> = threads
        .iter()
        .map(|thread| (thread.test, thread.round, thread.rounds))
        .collect();
    assert_eq!(
        threads,
        [
            (Some(engine::test::Pattern::MirrorCopy), 1, Some(1)),
            (Some(engine::test::Pattern::OwnAddress), 0, Some(0)),
        ]
    );
    // A line of a worker that does not write the completed rounds still parses.
    let older = r#"{"event":"progress","seconds":1.0,"bytes":1,"rate":1,"errors":0,"swap_kib":0,"pressure":null,"available_kib":1,"threads":[{"test":null,"round":0,"sweeps":0}],"version":1}"#;
    let Some(ramtest::Event::Progress { threads, .. }) = ramtest::parse_line(older) else {
        panic!("an older progress line");
    };
    assert_eq!(threads[0].rounds, None);
    let ramtest::Event::Done(done) = &events[6] else {
        panic!("{events:?}");
    };
    assert_eq!(done.reason, Reason::Stopped);
    assert_eq!((done.errors, done.rounds), (1, 0));
    assert_eq!(done.bit_histogram, [(0, 1)]);
}

#[test]
fn errors_then_a_back_off_keep_both() {
    let line = r#"{"event":"done","seconds":9.0,"huge_pages_kib":null,"reason":"swap","errors":3,"detailed_errors":3,"bit_histogram":[[5,3]],"rounds":0,"bytes":1,"notices":0,"version":1}"#;
    let Some(ramtest::Event::Done(done)) = ramtest::parse_line(line) else {
        panic!("a done line");
    };
    assert_eq!(done.reason, Reason::Swap);
    assert!(done.reason.is_back_off());
    assert_eq!(done.errors, 3);
}

#[test]
fn garbage_gives_no_event() {
    let garbage = fixture("garbage.txt");
    let (events, counts) = read(mlucas::Parser, &garbage, 9);
    assert!(events.is_empty(), "{events:?}");
    assert_eq!(counts.unknown, counts.lines);
    let (events, counts) = read(ramtest::Parser, &garbage, 9);
    assert!(events.is_empty(), "{events:?}");
    assert_eq!(counts.unknown, counts.lines);
    let (events, counts) = read(opendcdiag::Parser::new(), &garbage, 9);
    assert!(events.is_empty(), "{events:?}");
    assert!(counts.unknown >= 3, "{counts:?}");
}

#[test]
fn a_failure_after_more_than_any_bound_is_seen() {
    let passed = br#"{"type":"radix_set","pass":0,"number":"M1327099","fft_k":64,"radix_set":0,"radices":[64,32,16],"iters":1000,"status":"passed","error":null,"max_err":0.289062500,"seconds":0.277}"#;
    let failed = br#"{"type":"radix_set","pass":9,"number":"M1327099","fft_k":64,"radix_set":3,"radices":[32,8,8,16],"iters":1000,"status":"failed","error":"ERR_ROUNDOFF","max_err":0.5,"seconds":null}"#;
    let mut stream = Vec::with_capacity(32 << 20);
    while stream.len() < 30 << 20 {
        stream.extend_from_slice(passed);
        stream.push(b'\n');
    }
    stream.extend_from_slice(failed);
    stream.push(b'\n');
    let (events, counts) = read(mlucas::Parser, &stream, 65536);
    assert!(events.last().is_some_and(mlucas::Event::is_failure));
    assert_eq!(counts.unknown, 0);
    assert!(counts.bytes > 30 << 20);

    let entry =
        b"- test: zlib\n  details: { quality: production }\n  result: pass\n  test-runtime: 1.0\n";
    let mut log = b"command-line: 'opendcdiag'\ntests:\n".to_vec();
    while log.len() < 30 << 20 {
        log.extend_from_slice(entry);
    }
    log.extend_from_slice(b"- test: zstd\n  result: fail\n  fail: { cpu-mask: '.X', time-to-fail: 1.5 }\nexit: fail\n");
    let (events, counts) = read(opendcdiag::Parser::new(), &log, 65536);
    assert_eq!(counts.unknown, 0);
    assert_eq!(exits(&events), [Exit::Fail]);
    assert!(events.iter().any(|event| matches!(
        event,
        opendcdiag::Event::Failure(failure) if failure.test == "zstd"
    )));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn random_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..8192), piece in 1usize..512) {
        read(mlucas::Parser, &bytes, piece);
        read(ramtest::Parser, &bytes, piece);
        read(opendcdiag::Parser::new(), &bytes, piece);
    }

    #[test]
    fn random_cuts_give_a_prefix_of_the_events(cut in 0usize..=1000, piece in 1usize..4096) {
        for name in ["mlucas-pass.jsonl", "mlucas-failed-residue.jsonl"] {
            let bytes = fixture(name);
            let (all, _) = read(mlucas::Parser, &bytes, 4096);
            let end = bytes.len() * cut / 1000;
            let (some, _) = read(mlucas::Parser, &bytes[..end], piece);
            prop_assert_eq!(&all[..some.len()], &some[..]);
        }
        let bytes = golden();
        let (all, _) = read(ramtest::Parser, &bytes, 4096);
        let end = bytes.len() * cut / 1000;
        let (some, _) = read(ramtest::Parser, &bytes[..end], piece);
        prop_assert_eq!(&all[..some.len()], &some[..]);
        for name in ["opendcdiag-fail.log", "opendcdiag-pass.log"] {
            let bytes = fixture(name);
            let end = bytes.len() * cut / 1000;
            let (some, counts) = read(opendcdiag::Parser::new(), &bytes[..end], piece);
            prop_assert_eq!(counts.unknown, 0);
            if end < bytes.len() {
                prop_assert!(exits(&some).is_empty());
            }
        }
    }
}
