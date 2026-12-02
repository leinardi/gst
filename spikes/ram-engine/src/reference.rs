// Spike tool, not part of the application. GPL-3.0-or-later.
//! Mozilla's `memtest` crate as a second backend, to compare what it finds and how fast it is.
//!
//! Each of its tests returns at the first wrong word and reports neither progress nor how much
//! memory traffic it caused, so a test here counts as one pass over the memory.

use std::slice;
use std::time::{Duration, Instant};

use memtest::{Failure, MemLockMode, Outcome, Runner, RunnerArgs, TestKind};

use crate::report::{ErrorRecord, Shared, quoted};

const _: () = assert!(
    size_of::<usize>() == size_of::<u64>(),
    "64-bit targets only"
);
const _: () = assert!(
    align_of::<usize>() == align_of::<u64>(),
    "64-bit targets only"
);

pub fn test_names() -> Vec<String> {
    TestKind::ALL
        .iter()
        .map(|kind| format!("{kind:?}"))
        .collect()
}

pub fn worker(memory: &mut [u64], thread: usize, loops: Option<u64>, shared: &Shared) {
    // SAFETY: usize and u64 have the same size and alignment here (asserted above), every bit
    // pattern is valid for both, and the new slice takes over the exclusive borrow of the old.
    let memory: &mut [usize] =
        unsafe { slice::from_raw_parts_mut(memory.as_mut_ptr().cast(), memory.len()) };
    let args = RunnerArgs {
        // The crate gives up on a test it predicts will not finish in time.
        timeout: Duration::from_secs(24 * 3600),
        mem_lock_mode: MemLockMode::Disabled,
        allow_working_set_resize: false,
        allow_multithread: false,
        allow_early_termination: false,
    };
    for round in 0.. {
        if loops.is_some_and(|loops| round >= loops) {
            return;
        }
        for &kind in TestKind::ALL.iter() {
            if shared.stopping() {
                return;
            }
            let name = format!("{kind:?}");
            let started = Instant::now();
            match Runner::from_test_kinds(&args, vec![kind]).run(memory) {
                Ok(list) => {
                    for report in list.reports {
                        match report.outcome {
                            Ok(Outcome::Pass) => {}
                            Ok(Outcome::Fail(failure)) => record(shared, thread, &name, failure),
                            Err(error) => note(shared, thread, &name, &format!("{error:?}")),
                        }
                    }
                }
                Err(error) => note(shared, thread, &name, &error.to_string()),
            }
            shared.add_words(memory.len());
            shared.test_done(thread, &name, round, started.elapsed(), memory.len() as u64);
        }
    }
}

fn record(shared: &Shared, thread: usize, test: &str, failure: Failure) {
    let record = match failure {
        Failure::UnexpectedValue {
            address,
            expected,
            actual,
        } => ErrorRecord {
            test: test.to_owned(),
            address,
            expected: expected as u64,
            actual: actual as u64,
        },
        // Two words that should be equal are not; the crate does not know which one is wrong.
        Failure::MismatchedValues {
            address1,
            value1,
            value2,
            ..
        } => ErrorRecord {
            test: test.to_owned(),
            address: address1,
            expected: value2 as u64,
            actual: value1 as u64,
        },
    };
    shared.error(thread, record, "not read");
}

fn note(shared: &Shared, thread: usize, test: &str, text: &str) {
    shared.emit(&format!(
        r#"{{"event":"note","secs":{:.3},"thread":{},"test":{},"text":{}}}"#,
        shared.seconds(),
        thread,
        quoted(test),
        quoted(text),
    ));
}
