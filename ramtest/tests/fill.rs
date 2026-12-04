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

//! The baseline, the paced fill and the back-off, driven in process by a scripted machine: a
//! fake system source whose readings the test changes by phase, and mostly the fake clock.

#[path = "common/buffer.rs"]
mod buffer;

use std::io::{PipeWriter, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use buffer::SharedBuffer;
use ramtest::cli;
use ramtest::clock::{Clock, FakeClock, SystemClock};
use ramtest::output::Output;
use ramtest::record::RunHook;
use ramtest::run::{self, Environment, StartError, Status};
use ramtest::system::{FakeSystem, Sample};
use serde_json::Value;

const GIB_KIB: u64 = 1 << 20;
/// The fake clock, 10 ms a sample.
const FAKE: Time = Time::Fake(Duration::from_millis(10));
const MIB_KIB: u64 = 1 << 10;

/// The machine the script changes: memory, swap and the stall rate.
#[derive(Clone, Debug)]
struct Machine {
    total_kib: u64,
    available_kib: Option<u64>,
    swap_total_kib: u64,
    /// `None` makes `SwapFree` unreadable.
    swap_used_kib: Option<u64>,
    own_swap_kib: Option<u64>,
    /// Memory read back from swap since boot; `None` makes `/proc/vmstat` unreadable.
    swap_in_kib: Option<u64>,
    /// The share of the time stalled, in percent; `None` makes the pressure file unreadable.
    stall_percent: Option<u64>,
}

impl Default for Machine {
    fn default() -> Self {
        Self {
            total_kib: 64 * GIB_KIB,
            available_kib: Some(48 * GIB_KIB),
            swap_total_kib: 8 * GIB_KIB,
            swap_used_kib: Some(GIB_KIB),
            own_swap_kib: Some(0),
            swap_in_kib: Some(GIB_KIB),
            stall_percent: Some(1),
        }
    }
}

/// What the run has written so far, as the script sees it.
#[derive(Clone, Copy, Debug, Default)]
struct Seen {
    /// A `preparing` line of the fill.
    fill: bool,
    started: bool,
    error: bool,
}

impl Seen {
    fn of(events: &[Value]) -> Self {
        let mut seen = Self::default();
        for event in events {
            seen.fill |= event["event"] == "preparing" && event["phase"] == "fill";
            seen.started |= event["event"] == "started";
            seen.error |= event["event"] == "error";
        }
        seen
    }
}

/// The clock of a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Time {
    /// The fake clock, moved this much by every sample and by every sleep of the worker.
    Fake(Duration),
    /// The real clock, for the tests of how fast a stop is obeyed.
    Real,
}

/// A run in a thread over a scripted machine.
struct Scripted {
    output: SharedBuffer,
    commands: Option<PipeWriter>,
    clock: SystemClock,
    run: JoinHandle<Result<Status, StartError>>,
}

type Script = Box<dyn FnMut(&mut Machine, Seen) + Send>;

impl Scripted {
    fn start(args: &[&str], time: Time, mut script: Script, hook: Option<Box<RunHook>>) -> Self {
        let options = cli::parse(args.iter().map(|&arg| arg.to_owned())).expect("valid arguments");
        let output = SharedBuffer::default();
        let fake = Arc::new(FakeClock::new());
        let machine = Arc::new(Mutex::new(Machine::default()));
        let system = {
            let (output, fake) = (output.clone(), Arc::clone(&fake));
            let mut stalled_us: u64 = 0;
            let mut last = Duration::ZERO;
            let real = SystemClock::new();
            FakeSystem::scripted(move || {
                let mut machine = machine.lock().unwrap_or_else(PoisonError::into_inner);
                script(&mut machine, Seen::of(&output.events()));
                let now = match time {
                    Time::Fake(_) => fake.now(),
                    Time::Real => real.now(),
                };
                let elapsed_us =
                    u64::try_from(now.saturating_sub(last).as_micros()).unwrap_or(u64::MAX);
                stalled_us += machine.stall_percent.unwrap_or(0) * elapsed_us / 100;
                last = now;
                if let Time::Fake(step) = time {
                    fake.advance(step);
                }
                Sample {
                    mem_total_kib: Some(machine.total_kib),
                    mem_available_kib: machine.available_kib,
                    swap_total_kib: Some(machine.swap_total_kib),
                    swap_free_kib: machine
                        .swap_used_kib
                        .map(|used| machine.swap_total_kib - used),
                    own_swap_kib: machine.own_swap_kib,
                    swap_in_kib: machine.swap_in_kib,
                    stall_total_us: machine.stall_percent.map(|_| stalled_us),
                }
            })
        };
        let clock: Box<dyn Clock> = match time {
            Time::Fake(_) => Box::new(fake),
            Time::Real => Box::new(SystemClock::new()),
        };
        let (reader, writer) = std::io::pipe().expect("a pipe");
        let environment = Environment::new(
            Box::new(system),
            clock,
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
            clock: SystemClock::new(),
            run,
        }
    }

    /// Waits up to 30 s of real time for a line that `matches`.
    fn wait_for(&self, matches: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..3000 {
            if let Some(found) = self.output.events().into_iter().find(&matches) {
                return found;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("no such line: {:?}", self.output.events());
    }

    /// The status, the lines, and how long the run took to end from now, in real time.
    fn finish(self) -> (Result<Status, StartError>, Vec<Value>, Duration) {
        let from = self.clock.now();
        let status = self.run.join().expect("the run does not panic");
        let took = self.clock.now().saturating_sub(from);
        (status, self.output.events(), took)
    }
}

fn preparing(events: &[Value]) -> Vec<&Value> {
    events
        .iter()
        .filter(|event| event["event"] == "preparing" && event["phase"] == "fill")
        .collect()
}

fn done(events: &[Value]) -> &Value {
    let last = events.last().expect("some output");
    assert_eq!(last["event"], "done", "{events:?}");
    last
}

fn ok(status: Result<Status, StartError>) -> Status {
    status.expect("the run starts")
}

/// One round of one quick test on 512 MiB, sixteen fill steps.
const ONE_ROUND: [&str; 10] = [
    "--size-mib",
    "512",
    "--threads",
    "2",
    "--tests",
    "own-address",
    "--rounds",
    "1",
    "--no-lock",
    "--hold-secs",
];

fn one_round() -> Vec<&'static str> {
    let mut args = ONE_ROUND.to_vec();
    args.push("0");
    args
}

/// Ten minutes of fake time: a run that should have backed off ends complete, not never.
fn until_stopped() -> Vec<&'static str> {
    vec![
        "--size-mib",
        "512",
        "--threads",
        "2",
        "--tests",
        "own-address",
        "--secs",
        "600",
        "--no-lock",
    ]
}

#[test]
fn a_quiet_machine_fills_without_pausing_and_completes() {
    let run = Scripted::start(&one_round(), FAKE, Box::new(|_, _| {}), None);
    let (status, events, _) = run.finish();
    assert_eq!(ok(status), Status::Passed);
    assert!(events.iter().any(|event| event["phase"] == "baseline"));
    assert!(
        preparing(&events)
            .iter()
            .all(|line| line["paused"].is_null())
    );
    let started = events
        .iter()
        .find(|event| event["event"] == "started")
        .expect("started");
    assert_eq!(started["pressure"], "available");
    assert_eq!(started["baseline_swap_kib"], GIB_KIB);
    assert_eq!(done(&events)["reason"], "complete");
}

#[test]
fn less_available_memory_pauses_the_fill_until_it_rises_again() {
    // Low for a while once the fill has begun: the next step would eat into the 1 GiB headroom.
    let mut low = 0;
    let script = move |machine: &mut Machine, seen: Seen| {
        if seen.fill && low < 30 {
            low += 1;
            machine.available_kib = Some(GIB_KIB + 16 * MIB_KIB);
        } else {
            machine.available_kib = Some(48 * GIB_KIB);
        }
    };
    let run = Scripted::start(&one_round(), FAKE, Box::new(script), None);
    let (status, events, _) = run.finish();
    assert_eq!(ok(status), Status::Passed, "{events:?}");
    let lines = preparing(&events);
    let paused = lines
        .iter()
        .position(|line| line["paused"] == "available")
        .expect("the fill paused");
    let resumed = paused
        + lines[paused..]
            .iter()
            .position(|line| line["paused"].is_null())
            .expect("the fill resumed");
    // Nothing was taken while it waited.
    assert_eq!(lines[paused]["bytes"], lines[resumed]["bytes"]);
    assert_eq!(done(&events)["reason"], "complete");
}

#[test]
fn a_steady_background_stall_rate_neither_pauses_the_fill_nor_stops_the_test() {
    // 30 % stalled throughout, the baseline included: the rules look at the rise above it.
    let script = |machine: &mut Machine, _: Seen| machine.stall_percent = Some(30);
    let mut args = until_stopped();
    args.splice(args.len() - 3..args.len() - 1, ["--secs", "5"]);
    let run = Scripted::start(&args, FAKE, Box::new(script), None);
    let (status, events, _) = run.finish();
    assert_eq!(ok(status), Status::Passed, "{events:?}");
    let started = events
        .iter()
        .find(|event| event["event"] == "started")
        .expect("started");
    let baseline = started["baseline_stall_percent"]
        .as_f64()
        .expect("a baseline");
    assert!((baseline - 30.0).abs() < 1.0, "{baseline}");
    assert!(
        preparing(&events)
            .iter()
            .all(|line| line["paused"].is_null())
    );
    assert_eq!(done(&events)["reason"], "complete");
}

#[test]
fn a_stall_spike_during_the_fill_pauses_it_and_does_not_stop_the_test() {
    // 60 % stalled for the first part of the fill only.
    let mut spiked = 0;
    let script = move |machine: &mut Machine, seen: Seen| {
        if seen.fill && !seen.started && spiked < 20 {
            spiked += 1;
            machine.stall_percent = Some(60);
        } else {
            machine.stall_percent = Some(1);
        }
    };
    let mut args = until_stopped();
    args.splice(args.len() - 3..args.len() - 1, ["--secs", "5"]);
    let run = Scripted::start(&args, FAKE, Box::new(script), None);
    let (status, events, _) = run.finish();
    assert_eq!(ok(status), Status::Passed, "{events:?}");
    assert!(
        preparing(&events)
            .iter()
            .any(|line| line["paused"] == "pressure"),
        "{events:?}"
    );
    assert_eq!(done(&events)["reason"], "complete");
}

#[test]
fn a_stall_spike_sustained_after_started_ends_the_test_with_pressure() {
    let script = |machine: &mut Machine, seen: Seen| {
        machine.stall_percent = Some(if seen.started { 60 } else { 1 });
    };
    let run = Scripted::start(&until_stopped(), FAKE, Box::new(script), None);
    let (status, events, _) = run.finish();
    assert_eq!(ok(status), Status::BackedOff, "{events:?}");
    assert_eq!(done(&events)["reason"], "pressure");
    // The rule waited for a full second of test samples.
    let started = events
        .iter()
        .find(|event| event["event"] == "started")
        .expect("started");
    let ended = done(&events)["seconds"].as_f64().expect("seconds")
        - started["seconds"].as_f64().expect("seconds");
    assert!(ended >= 1.0, "{ended}");
}

#[test]
fn swap_in_after_the_fill_ends_the_test_with_swap() {
    // The desktop reads back pages that were pushed out, 20 MiB a sample; the worker's own swap
    // stays at zero.
    let script = |machine: &mut Machine, seen: Seen| {
        if seen.started {
            machine.swap_in_kib = machine.swap_in_kib.map(|kib| kib + 20 * MIB_KIB);
        }
    };
    let run = Scripted::start(&until_stopped(), FAKE, Box::new(script), None);
    let (status, events, _) = run.finish();
    assert_eq!(ok(status), Status::BackedOff);
    assert_eq!(done(&events)["reason"], "swap");
    assert_eq!(done(&events)["errors"], 0);
}

#[test]
fn cold_pages_written_to_swap_during_the_fill_do_not_end_it() {
    // The kernel writes 2 GiB of cold pages out while it reclaims, and nothing reads them back.
    let mut written = 0;
    let script = move |machine: &mut Machine, seen: Seen| {
        if seen.fill {
            written = (written + 256 * MIB_KIB).min(2 * GIB_KIB);
            machine.swap_used_kib = Some(GIB_KIB + written);
        }
    };
    let run = Scripted::start(&one_round(), FAKE, Box::new(script), None);
    let (status, events, _) = run.finish();
    assert_eq!(ok(status), Status::Passed, "{events:?}");
    assert_eq!(done(&events)["reason"], "complete");
}

#[test]
fn swap_in_at_the_baseline_rate_does_not_end_the_test() {
    // 1 MiB read back every sample throughout, the baseline included.
    let script = |machine: &mut Machine, _: Seen| {
        machine.swap_in_kib = machine.swap_in_kib.map(|kib| kib + MIB_KIB);
    };
    let mut args = until_stopped();
    args.splice(args.len() - 3..args.len() - 1, ["--secs", "5"]);
    let run = Scripted::start(&args, FAKE, Box::new(script), None);
    let (status, events, _) = run.finish();
    assert_eq!(ok(status), Status::Passed, "{events:?}");
    assert_eq!(done(&events)["reason"], "complete");
}

#[test]
fn own_swap_rising_after_the_fill_ends_the_test_with_swap() {
    let script = |machine: &mut Machine, seen: Seen| {
        if seen.started {
            machine.own_swap_kib = Some(65 * MIB_KIB);
        }
    };
    let run = Scripted::start(&until_stopped(), FAKE, Box::new(script), None);
    let (status, events, _) = run.finish();
    assert_eq!(ok(status), Status::BackedOff);
    assert_eq!(done(&events)["reason"], "swap");
}

#[test]
fn swap_in_during_the_fill_ends_the_fill_with_swap() {
    let script = |machine: &mut Machine, seen: Seen| {
        if seen.fill {
            machine.swap_in_kib = Some(GIB_KIB + 65 * MIB_KIB);
        }
    };
    let run = Scripted::start(&until_stopped(), FAKE, Box::new(script), None);
    let (status, events, _) = run.finish();
    assert_eq!(ok(status), Status::BackedOff);
    assert!(!events.iter().any(|event| event["event"] == "started"));
    assert_eq!(done(&events)["reason"], "swap");
}

#[test]
fn an_error_then_a_swap_back_off_ends_with_swap_and_status_1() {
    let flipped = Arc::new(AtomicBool::new(false));
    let hook = {
        let flipped = Arc::clone(&flipped);
        move |_thread: usize, live: &mut [u64]| {
            if !flipped.swap(true, Ordering::SeqCst) {
                live[0] ^= 1 << 9;
            }
        }
    };
    let script = |machine: &mut Machine, seen: Seen| {
        if seen.error {
            machine.own_swap_kib = Some(65 * MIB_KIB);
        }
    };
    let run = Scripted::start(
        &until_stopped(),
        FAKE,
        Box::new(script),
        Some(Box::new(hook)),
    );
    let (status, events, _) = run.finish();
    assert_eq!(ok(status), Status::Errors);
    assert_eq!(done(&events)["reason"], "swap");
    assert_eq!(done(&events)["errors"], 1);
}

#[test]
fn a_size_above_the_maximum_is_refused() {
    // 48 GiB available, 1 GiB of headroom: 47 GiB is the most.
    let run = Scripted::start(
        &["--size-mib", "48129", "--no-lock"],
        FAKE,
        Box::new(|_, _| {}),
        None,
    );
    let (status, events, _) = run.finish();
    assert!(
        matches!(status, Err(StartError::OverMaximum { .. })),
        "{status:?}"
    );
    assert!(events.is_empty(), "nothing tested: {events:?}");
}

#[test]
fn a_missing_vmswap_at_start_is_refused() {
    let script = |machine: &mut Machine, _: Seen| machine.own_swap_kib = None;
    let run = Scripted::start(&one_round(), FAKE, Box::new(script), None);
    let (status, _, _) = run.finish();
    assert!(
        matches!(status, Err(StartError::MissingReading("VmSwap"))),
        "{status:?}"
    );
}

#[test]
fn without_pressure_readings_the_worker_runs_degraded_and_still_backs_off_on_swap() {
    let script = |machine: &mut Machine, seen: Seen| {
        machine.stall_percent = None;
        if seen.started {
            machine.swap_in_kib = machine.swap_in_kib.map(|kib| kib + 20 * MIB_KIB);
        }
    };
    let run = Scripted::start(&until_stopped(), FAKE, Box::new(script), None);
    let (status, events, _) = run.finish();
    let notice = events
        .iter()
        .find(|event| event["event"] == "notice")
        .expect("a notice");
    assert_eq!(notice["kind"], "pressure-unavailable");
    let started = events
        .iter()
        .find(|event| event["event"] == "started")
        .expect("started");
    assert_eq!(started["pressure"], "unavailable");
    assert!(started["baseline_stall_percent"].is_null());
    assert_eq!(ok(status), Status::BackedOff);
    assert_eq!(done(&events)["reason"], "swap");
}

/// Swap-in unreadable for `samples` samples of the fill, each a step of 100 ms of clock time.
fn swap_unreadable_for(samples: u32) -> (Status, Vec<Value>) {
    let mut failed = 0;
    let script = move |machine: &mut Machine, seen: Seen| {
        if seen.fill && failed < samples {
            failed += 1;
            machine.swap_in_kib = None;
        } else {
            machine.swap_in_kib = Some(GIB_KIB);
        }
    };
    let run = Scripted::start(
        &one_round(),
        Time::Fake(Duration::from_millis(100)),
        Box::new(script),
        None,
    );
    let (status, events, _) = run.finish();
    (ok(status), events)
}

#[test]
fn a_failed_swap_read_is_skipped_when_a_valid_one_follows_within_a_second() {
    // Five fill steps: half a second of clock time.
    let (status, events) = swap_unreadable_for(5);
    assert_eq!(status, Status::Passed, "{events:?}");
    assert_eq!(done(&events)["reason"], "complete");
}

#[test]
fn failed_swap_reads_for_over_a_second_end_the_run_with_telemetry_lost() {
    // Unreadable from the first step on: over a second of clock time spans more than ten of the
    // sixteen steps, and the fill ends there.
    let (status, events) = swap_unreadable_for(1000);
    assert_eq!(status, Status::BackedOff, "{events:?}");
    assert_eq!(done(&events)["reason"], "telemetry-lost");
    assert!(!events.iter().any(|event| event["event"] == "started"));
    let last = preparing(&events).last().map(|line| line["bytes"].clone());
    assert!(
        last.is_some_and(|bytes| bytes.as_u64() > Some(5 * (32 << 20))),
        "several steps were taken: {events:?}"
    );
}

/// `MemAvailable` unreadable for `samples` samples once the fill has begun.
fn available_unreadable_for(samples: u32) -> (Status, Vec<Value>) {
    let mut failed = 0;
    let script = move |machine: &mut Machine, seen: Seen| {
        if seen.fill && failed < samples {
            failed += 1;
            machine.available_kib = None;
        } else {
            machine.available_kib = Some(48 * GIB_KIB);
        }
    };
    let run = Scripted::start(&one_round(), FAKE, Box::new(script), None);
    let (status, events, _) = run.finish();
    (ok(status), events)
}

#[test]
fn an_unreadable_mem_available_pauses_the_fill_and_it_resumes() {
    // Three samples: 10 ms, then two pauses of 200 ms, well under a second.
    let (status, events) = available_unreadable_for(3);
    assert_eq!(status, Status::Passed, "{events:?}");
    let lines = preparing(&events);
    let paused = lines
        .iter()
        .position(|line| line["paused"] == "telemetry")
        .expect("the fill paused");
    let resumed = paused
        + lines[paused..]
            .iter()
            .position(|line| line["paused"].is_null())
            .expect("the fill resumed");
    // No memory taken while it failed.
    assert_eq!(lines[paused]["bytes"], lines[resumed]["bytes"]);
    assert_eq!(done(&events)["reason"], "complete");
}

#[test]
fn an_unreadable_mem_available_for_over_a_second_ends_with_telemetry_lost() {
    let (status, events) = available_unreadable_for(1000);
    assert_eq!(status, Status::BackedOff, "{events:?}");
    assert_eq!(done(&events)["reason"], "telemetry-lost");
}

#[test]
fn memory_another_program_holds_ends_the_fill_with_fill_timeout() {
    // A background allocation leaves too little for the next step, and does not give it back.
    let script = |machine: &mut Machine, seen: Seen| {
        if seen.fill {
            machine.available_kib = Some(GIB_KIB);
        }
    };
    let run = Scripted::start(&until_stopped(), FAKE, Box::new(script), None);
    let (status, events, _) = run.finish();
    assert_eq!(ok(status), Status::BackedOff, "{events:?}");
    assert_eq!(done(&events)["reason"], "fill-timeout");
    assert!(!events.iter().any(|event| event["event"] == "started"));
}

/// A fill held paused by the source, then `stop` or the end of input: over within a second.
fn stop_during_a_pause(by_end_of_input: bool) {
    let script = |machine: &mut Machine, seen: Seen| {
        if seen.fill {
            machine.available_kib = Some(GIB_KIB);
        }
    };
    let mut run = Scripted::start(&until_stopped(), Time::Real, Box::new(script), None);
    run.wait_for(|event| event["paused"] == "available");
    if by_end_of_input {
        run.commands = None;
    } else {
        let commands = run.commands.as_mut().expect("open");
        writeln!(commands, "stop").expect("written");
    }
    let (status, events, took) = run.finish();
    assert!(took <= Duration::from_secs(1), "{took:?}");
    assert_eq!(ok(status), Status::Passed);
    assert_eq!(done(&events)["reason"], "stopped");
}

#[test]
fn a_stop_during_a_fill_pause_ends_the_worker_within_a_second() {
    stop_during_a_pause(false);
}

#[test]
fn the_end_of_input_during_a_fill_pause_ends_the_worker_within_a_second() {
    stop_during_a_pause(true);
}
