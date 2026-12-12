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

//! The sampler on a fake clock: a slow source delays no other and its late result is used for no
//! sample, a source blocked forever keeps one thread, `stop` returns within its bound; and the
//! statistics of the samples.

// The whole crate is test code: its helpers may unwrap, as the tests do.
#![cfg(test)]

use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc::Receiver,
    },
    thread,
    time::Duration,
};

use machine::{
    Reading, Reason, Root,
    clock::Clocks,
    load::Load,
    sampler::{Gate, Sample, Sampler, Source, TICK},
    sensors::Sensors,
    statistics::{RING, Statistics},
    time::{Clock, FakeClock, SystemClock},
};

const SECOND: Duration = Duration::from_secs(1);

fn tree(name: &str) -> Root {
    Root::live(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/trees")
            .join(name),
    )
}

/// A fast load source over an empty root.
fn fast_load() -> Source {
    let root = Root::live(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/trees/empty-root-that-does-not-exist"),
    );
    Source::load(move || Load::read(&root, &Reading::NoValue(Reason::NoSuchFile)))
}

/// Waits until the sampler waits for its next deadline and every read it sent has returned or is
/// itself waiting on the fake clock: then advancing the clock decides the next sample alone.
fn settle(clock: &FakeClock, running: &Sampler) {
    for _ in 0..20_000 {
        if clock.waiters() == 1 + running.pending_reads() {
            return;
        }
        thread::sleep(Duration::from_micros(100));
    }
    panic!(
        "the sampler did not settle: {} waiters, {} reads pending",
        clock.waiters(),
        running.pending_reads()
    );
}

/// The next `count` samples, the clock advanced a second before each.
fn run(
    clock: &FakeClock,
    running: &Sampler,
    received: &Receiver<Sample>,
    count: usize,
) -> Vec<Sample> {
    (0..count)
        .map(|_| {
            settle(clock, running);
            clock.advance(SECOND);
            received.recv_timeout(Duration::from_secs(10)).unwrap()
        })
        .collect()
}

/// The clocks a read returns, told apart by their reason.
fn clocks(reason: Reason) -> Clocks {
    Clocks {
        cpus: Reading::NoValue(reason),
    }
}

#[test]
fn a_slow_source_delays_no_other_and_its_late_result_is_used_for_no_sample() {
    let clock = Arc::new(FakeClock::new());
    let calls = Arc::new(AtomicU32::new(0));
    let slow = {
        let clock = Arc::clone(&clock);
        let calls = Arc::clone(&calls);
        // The first read takes 3 s and returns Implausible; the later ones are instant and
        // return NotListed.
        Source::clocks(move || {
            if calls.fetch_add(1, Ordering::AcqRel) == 0 {
                clock.wait_until(3 * SECOND, &AtomicBool::new(false));
                clocks(Reason::Implausible)
            } else {
                clocks(Reason::NotListed)
            }
        })
    };
    let (running, received) = Sampler::start(
        vec![slow, fast_load()],
        Arc::clone(&clock) as Arc<dyn Clock>,
    )
    .unwrap();
    let samples = run(&clock, &running, &received, 12);

    for (tick, sample) in samples.iter().enumerate() {
        assert_eq!(sample.tick, tick as u64);
        assert_eq!(sample.at, SECOND * (u32::try_from(tick).unwrap() + 1));
        assert!(
            matches!(sample.load, Reading::Value(_)),
            "tick {tick}: the load is on time"
        );
        assert_ne!(
            sample.clocks,
            Reading::Value(clocks(Reason::Implausible)),
            "tick {tick}: the late result is used for no sample"
        );
    }
    for sample in &samples[..2] {
        assert_eq!(sample.clocks, Reading::NoValue(Reason::StillReading));
    }
    assert!(
        samples
            .iter()
            .all(|sample| sample.sensors == Reading::NoValue(Reason::NotSampled)),
        "no source reads the sensors"
    );
    let slowed = samples
        .iter()
        .position(|sample| sample.clocks == Reading::NoValue(Reason::ReadLessOften))
        .expect("the slow source is read less often");
    let back = samples
        .iter()
        .position(|sample| sample.clocks == Reading::Value(clocks(Reason::NotListed)))
        .expect("a read on time brings it back");
    assert!(slowed < back, "{slowed} < {back}");
    assert_eq!(
        samples[back + 1].clocks,
        Reading::Value(clocks(Reason::NotListed)),
        "every second again"
    );
    assert_eq!(running.stop(SECOND).detached, 0);
}

#[test]
fn a_gated_source_is_read_only_while_its_gate_is_open() {
    let clock = Arc::new(FakeClock::new());
    let reads = Arc::new(AtomicU32::new(0));
    let gate = Gate::new();
    let gated = {
        let reads = Arc::clone(&reads);
        Source::clocks(move || {
            reads.fetch_add(1, Ordering::AcqRel);
            clocks(Reason::NotListed)
        })
        .gated(gate.clone())
    };
    let (running, received) = Sampler::start(
        vec![gated, fast_load()],
        Arc::clone(&clock) as Arc<dyn Clock>,
    )
    .unwrap();
    let closed = run(&clock, &running, &received, 3);
    assert_eq!(reads.load(Ordering::Acquire), 0, "no read while closed");
    gate.set(true);
    let open = run(&clock, &running, &received, 3);
    gate.set(false);
    // A read sent before the gate closed still returns into the next sample.
    let _ = run(&clock, &running, &received, 1);
    let read_open = reads.load(Ordering::Acquire);
    let closed_again = run(&clock, &running, &received, 3);

    for sample in closed.iter().chain(&closed_again) {
        assert_eq!(sample.clocks, Reading::NoValue(Reason::NotSampled));
        assert!(
            matches!(sample.load, Reading::Value(_)),
            "the ungated source goes on"
        );
    }
    for sample in &open[1..] {
        assert_eq!(sample.clocks, Reading::Value(clocks(Reason::NotListed)));
    }
    assert_eq!(
        reads.load(Ordering::Acquire),
        read_open,
        "no read once closed again"
    );
    assert_eq!(running.stop(SECOND).detached, 0);
}

#[test]
fn a_source_blocked_forever_keeps_one_thread_and_stop_returns_within_its_bound() {
    let clock = Arc::new(FakeClock::new());
    let blocked = {
        let clock = Arc::clone(&clock);
        Source::sensors(move || {
            clock.wait_until(Duration::MAX, &AtomicBool::new(false));
            unreachable!("the read never returns")
        })
    };
    let (running, received) = Sampler::start(
        vec![blocked, fast_load()],
        Arc::clone(&clock) as Arc<dyn Clock>,
    )
    .unwrap();
    for sample in run(&clock, &running, &received, 30) {
        assert_eq!(sample.sensors, Reading::NoValue(Reason::StillReading));
        assert!(matches!(sample.load, Reading::Value(_)));
        assert_eq!(
            running.worker_threads(),
            2,
            "one thread per source, never replaced"
        );
    }
    let real = SystemClock::new();
    let bound = Duration::from_millis(500);
    let stopped = running.stop(bound);
    let took = real.now();
    assert!(took < bound + SECOND, "stop took {took:?}");
    assert_eq!((stopped.joined, stopped.detached), (1, 1));
    assert!(
        received.recv_timeout(Duration::from_millis(50)).is_err(),
        "no sample after stop"
    );
}

#[test]
fn the_sources_of_a_tree_fill_every_field() {
    let clock = Arc::new(FakeClock::new());
    let (running, received) = Sampler::start(
        Source::of(&tree("amd-two-ccx")),
        Arc::clone(&clock) as Arc<dyn Clock>,
    )
    .unwrap();
    let sample = run(&clock, &running, &received, 1).remove(0);
    assert!(matches!(sample.clocks, Reading::Value(_)));
    assert!(matches!(sample.load, Reading::Value(_)));
    assert!(matches!(sample.sensors, Reading::Value(_)));
    assert!(matches!(sample.counters, Reading::Value(_)));
    assert!(matches!(sample.pressure, Reading::Value(_)));
    assert!(matches!(sample.power, Reading::Value(_)));
    assert_eq!(running.stop(SECOND).joined, 6);
}

#[test]
fn seconds_missed_by_a_stalled_sampler_get_no_sample_and_slow_no_source() {
    let clock = Arc::new(FakeClock::new());
    let (running, received) =
        Sampler::start(vec![fast_load()], Arc::clone(&clock) as Arc<dyn Clock>).unwrap();
    let first = run(&clock, &running, &received, 2);
    assert_eq!(first[1].tick, 1);
    // The sampler's thread misses five deadlines at once.
    settle(&clock, &running);
    clock.advance(5 * SECOND);
    settle(&clock, &running);
    assert!(
        received.try_recv().is_err(),
        "no sample for the missed seconds"
    );
    let after = run(&clock, &running, &received, 4);
    assert_eq!(after[0].tick, 7);
    assert_eq!(after[0].at, 8 * SECOND);
    for sample in &after {
        assert!(
            matches!(sample.load, Reading::Value(_)),
            "tick {}",
            sample.tick
        );
    }
    assert_eq!(running.stop(SECOND).detached, 0);
}

#[test]
fn a_read_that_panics_leaves_honest_counts() {
    let clock = Arc::new(FakeClock::new());
    let (running, received) = Sampler::start(
        vec![Source::power(|| panic!("a broken source")), fast_load()],
        Arc::clone(&clock) as Arc<dyn Clock>,
    )
    .unwrap();
    let samples = run(&clock, &running, &received, 3);
    settle(&clock, &running);
    assert!(
        samples
            .iter()
            .all(|sample| matches!(sample.load, Reading::Value(_)))
    );
    assert_eq!(running.worker_threads(), 1, "the broken worker ended");
    assert_eq!(running.pending_reads(), 0);
    assert_eq!(running.stop(SECOND).joined, 2);
}

#[test]
fn a_dropped_receiver_ends_the_sampler() {
    let clock = Arc::new(FakeClock::new());
    let (running, received) =
        Sampler::start(vec![fast_load()], Arc::clone(&clock) as Arc<dyn Clock>).unwrap();
    drop(received);
    settle(&clock, &running);
    clock.advance(SECOND);
    for _ in 0..20_000 {
        if running.worker_threads() == 0 {
            break;
        }
        thread::sleep(Duration::from_micros(100));
    }
    assert_eq!(running.worker_threads(), 0);
}

/// A sample at `tick` whose sensors are those of the desktop tree, each value shifted by `shift`.
fn sample(tick: u64, sensors: &Sensors, shift: i64) -> Sample {
    let mut sensors = sensors.clone();
    if let Reading::Value(devices) = &mut sensors.devices {
        for device in devices {
            if let Reading::Value(channels) = &mut device.channels {
                for channel in channels {
                    if let Reading::Value(value) = &mut channel.value {
                        *value += shift;
                    }
                }
            }
        }
    }
    Sample {
        tick,
        at: TICK,
        clocks: Reading::NoValue(Reason::StillReading),
        load: Reading::NoValue(Reason::StillReading),
        sensors: Reading::Value(sensors),
        counters: Reading::NoValue(Reason::StillReading),
        pressure: Reading::NoValue(Reason::StillReading),
        power: Reading::NoValue(Reason::StillReading),
    }
}

#[test]
fn statistics_keep_each_sensors_extremes_and_average_and_the_last_samples() {
    let sensors = Sensors::read(&tree("amd-two-ccx"));
    let by_id = sensors.by_id();
    let (id, channel) = by_id
        .iter()
        .find_map(|(id, channels)| match channels.as_slice() {
            [channel] if matches!(channel.value, Reading::Value(_)) => Some((*id, *channel)),
            _ => None,
        })
        .unwrap();
    let Reading::Value(base) = channel.value else {
        unreachable!()
    };
    let mut statistics = Statistics::new();
    for (tick, shift) in [(0, 0), (1, 1000), (2, -1000), (3, 3000)] {
        statistics.record(&sample(tick, &sensors, shift));
    }
    let summary = statistics.summary(id).unwrap();
    assert_eq!(
        (summary.min, summary.max, summary.count),
        (base - 1000, base + 3000, 4)
    );
    assert_eq!(summary.average(), base + 750);

    statistics.reset();
    assert_eq!(statistics.summary(id), None);
    assert_eq!(statistics.samples().len(), 4, "the ring stays");
    for tick in 4..(RING as u64 + 10) {
        statistics.record(&sample(tick, &sensors, 0));
    }
    assert_eq!(statistics.samples().len(), RING);
    assert_eq!(statistics.samples().next().unwrap().tick, 10);
    assert_eq!(statistics.summary(id).unwrap().count, RING as u64 + 6);
}
