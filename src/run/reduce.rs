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

//! The run's side of the bridge, with no GTK in it: a reducer thread takes every event and every
//! sample of a run in order, from the session's callback over an unbounded channel (so the session
//! never waits on it), and keeps what results need: the series of each sensor and of the mean
//! clock, reduced to the lowest and the highest value of each time bucket so peaks survive, the
//! statistics of the run, the cooling analysis, each CPU's latest clock and load, and the elapsed
//! time. It sends the main loop every event that is not a sample at once, a [`Snapshot`] at most
//! once a second, and, when the session has returned, the final snapshot with the end: built after
//! every event and sample before it.

use std::{
    collections::BTreeMap,
    sync::{Arc, mpsc},
    time::Duration,
};

use engine::{
    cooling::CoolingResult,
    session::LastStepCooling,
    state::{Phase, RunState, Setup},
    supervisor::{EventKind, RunEvent},
};
use machine::{
    Reading,
    load::{self, CpuTimes},
    sampler::Sample,
    sensors::{ChannelKind, SensorId},
    time::{Clock, SystemClock},
};

use super::runner::Returned;

/// How often the main loop gets a snapshot, at most.
pub(crate) const SNAPSHOT_EVERY: Duration = Duration::from_secs(1);

/// How many buckets a series keeps before it merges them two by two.
pub(crate) const BUCKETS: usize = 1200;

/// What a series follows.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Line {
    /// A hwmon channel, of this kind.
    Sensor(ChannelKind, SensorId),
    /// The mean clock of every logical CPU, in kHz.
    MeanClock,
}

/// The lowest and the highest value within one time bucket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bucket {
    /// Where the bucket starts, into the run's clock.
    pub(crate) start: Duration,
    /// The lowest value in it.
    pub(crate) min: i64,
    /// The highest value in it.
    pub(crate) max: i64,
}

/// A series over the whole run: buckets one second wide at first, twice as wide each time there
/// are more than [`BUCKETS`], so the whole run fits and no peak is lost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Series {
    width: Duration,
    buckets: Vec<Bucket>,
}

impl Default for Series {
    fn default() -> Self {
        Self {
            width: Duration::from_secs(1),
            buckets: Vec::new(),
        }
    }
}

impl Series {
    /// The buckets, oldest first.
    pub(crate) fn buckets(&self) -> &[Bucket] {
        &self.buckets
    }

    /// The width of a bucket.
    pub(crate) const fn width(&self) -> Duration {
        self.width
    }

    /// The highest value of the series.
    pub(crate) fn highest(&self) -> Option<i64> {
        self.buckets.iter().map(|bucket| bucket.max).max()
    }

    /// Takes `value` at `at`.
    pub(crate) fn push(&mut self, at: Duration, value: i64) {
        let start = bucket_start(at, self.width);
        match self.buckets.last_mut() {
            Some(last) if last.start == start => {
                last.min = last.min.min(value);
                last.max = last.max.max(value);
            }
            Some(_) | None => self.buckets.push(Bucket {
                start,
                min: value,
                max: value,
            }),
        }
        if self.buckets.len() > BUCKETS {
            self.widen();
        }
    }

    /// Doubles the width: the buckets that fall into one wider bucket are merged.
    fn widen(&mut self) {
        self.width *= 2;
        let mut merged: Vec<Bucket> = Vec::with_capacity(self.buckets.len() / 2 + 1);
        for bucket in self.buckets.drain(..) {
            let start = bucket_start(bucket.start, self.width);
            match merged.last_mut() {
                Some(last) if last.start == start => {
                    last.min = last.min.min(bucket.min);
                    last.max = last.max.max(bucket.max);
                }
                Some(_) | None => merged.push(Bucket { start, ..bucket }),
            }
        }
        self.buckets = merged;
    }
}

/// The start of the bucket of `width` that holds `at`.
fn bucket_start(at: Duration, width: Duration) -> Duration {
    let width = width.as_nanos().max(1);
    let start = at.as_nanos() / width * width;
    Duration::from_nanos(u64::try_from(start).unwrap_or(u64::MAX))
}

/// The lowest, average and highest value of a line over the run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Statistic {
    /// The lowest value.
    pub(crate) min: i64,
    /// The highest value.
    pub(crate) max: i64,
    sum: i128,
    count: u64,
}

impl Statistic {
    /// A statistic of one value.
    pub(crate) const fn of(value: i64) -> Self {
        Self {
            min: value,
            max: value,
            sum: value as i128,
            count: 1,
        }
    }

    /// Takes one more value.
    pub(crate) fn push(&mut self, value: i64) {
        self.min = self.min.min(value);
        self.max = self.max.max(value);
        self.sum += i128::from(value);
        self.count += 1;
    }

    /// The average, rounded towards zero.
    pub(crate) fn average(&self) -> i64 {
        let count = i128::from(self.count.max(1));
        i64::try_from(self.sum / count).unwrap_or(self.max)
    }
}

/// What a logical CPU last showed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct CpuLatest {
    /// Its clock, in kHz.
    pub(crate) clock_khz: Option<u64>,
    /// Its utilisation over the last sample, from 0 to 1.
    pub(crate) load: Option<f64>,
}

/// What the reducer hands the main loop: the reduced data and the elapsed time.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Snapshot {
    /// The time into the run.
    pub(crate) elapsed: Duration,
    /// The series, for the graph.
    pub(crate) lines: BTreeMap<Line, Series>,
    /// The statistics, for "Sensors During the Run" and the package card.
    pub(crate) statistics: BTreeMap<Line, Statistic>,
    /// The latest value of each line.
    pub(crate) latest: BTreeMap<Line, i64>,
    /// Each CPU's latest clock and load.
    pub(crate) cpus: BTreeMap<u32, CpuLatest>,
    /// The cooling result, once the last step, a Cooling test, has completed.
    pub(crate) cooling: Option<CoolingResult>,
    /// The mean clock of the current step, or of the last one once the run is done.
    pub(crate) step_clock: Option<Statistic>,
    /// The throttling the processor counted since the run's first sample; none where it counts
    /// none.
    pub(crate) throttled: Option<Throttled>,
    /// The samples taken so far.
    pub(crate) samples: u64,
}

/// The throttling the processor counted during a run: summed over its cores.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Throttled {
    /// The throttle events.
    pub(crate) events: u64,
    /// The time throttled.
    pub(crate) time: Duration,
}

/// Keeps what results need from every event and sample of a run.
#[derive(Debug)]
pub(crate) struct Reducer {
    state: RunState,
    cooling: Option<LastStepCooling>,
    lines: BTreeMap<Line, Series>,
    statistics: BTreeMap<Line, Statistic>,
    latest: BTreeMap<Line, i64>,
    cpus: BTreeMap<u32, CpuLatest>,
    times: BTreeMap<u32, CpuTimes>,
    started: Option<Duration>,
    samples: u64,
    step_clock: Option<Statistic>,
    /// Each core's throttle count and time in ms at the first sample that read it, by the core's
    /// first logical CPU.
    throttle_base: BTreeMap<u32, (u64, u64)>,
    throttled: Option<Throttled>,
}

impl Reducer {
    /// A reducer for a run of `setup`, with the cooling analysis of its last step if it has one.
    pub(crate) fn new(setup: Setup, cooling: Option<LastStepCooling>) -> Self {
        Self {
            state: RunState::new(setup),
            cooling,
            lines: BTreeMap::new(),
            statistics: BTreeMap::new(),
            latest: BTreeMap::new(),
            cpus: BTreeMap::new(),
            times: BTreeMap::new(),
            started: None,
            samples: 0,
            step_clock: None,
            throttle_base: BTreeMap::new(),
            throttled: None,
        }
    }

    /// Takes one event of the run.
    pub(crate) fn take(&mut self, event: &RunEvent) {
        self.state.apply(event);
        if let Some(cooling) = &mut self.cooling {
            cooling.observe(event);
        }
        if let EventKind::Sample(sample) = &event.kind {
            self.sample(event.at, sample);
        } else if event.kind == EventKind::Started {
            // Each step starts with its own: its mean clock starts again.
            self.started.get_or_insert(event.at);
            self.step_clock = None;
        }
    }

    /// Takes the values of one sample.
    fn sample(&mut self, at: Duration, sample: &Sample) {
        self.samples += 1;
        if let Reading::Value(sensors) = &sample.sensors
            && let Reading::Value(devices) = &sensors.devices
        {
            for device in devices {
                let Reading::Value(channels) = &device.channels else {
                    continue;
                };
                for channel in channels {
                    if let (Some(id), Reading::Value(value)) = (&channel.id, &channel.value) {
                        self.push(Line::Sensor(channel.kind, id.clone()), at, *value);
                    }
                }
            }
        }
        if let Reading::Value(clocks) = &sample.clocks
            && let Reading::Value(cpus) = &clocks.cpus
        {
            let mut sum: u64 = 0;
            let mut count: u64 = 0;
            for clock in cpus {
                let khz = clock.current.value().map(|current| current.khz);
                self.cpus.entry(clock.id).or_default().clock_khz = khz;
                if let Some(khz) = khz {
                    sum += khz;
                    count += 1;
                }
            }
            if let Some(mean) = sum.checked_div(count) {
                let mean = i64::try_from(mean).unwrap_or(i64::MAX);
                self.push(Line::MeanClock, at, mean);
                if self.state.phase() == Phase::Running {
                    match &mut self.step_clock {
                        Some(statistic) => statistic.push(mean),
                        None => self.step_clock = Some(Statistic::of(mean)),
                    }
                }
            }
        }
        if let Reading::Value(counters) = &sample.counters
            && let Reading::Value(throttle) = &counters.throttle
        {
            self.throttle(throttle);
        }
        if let Reading::Value(load) = &sample.load
            && let Reading::Value(cpus) = &load.cpus
        {
            for (cpu, times) in cpus {
                let Reading::Value(times) = times else {
                    continue;
                };
                let utilisation = self
                    .times
                    .insert(*cpu, *times)
                    .and_then(|before| load::utilisation(&before, times));
                self.cpus.entry(*cpu).or_default().load = utilisation;
            }
        }
    }

    /// Takes the throttle counters of a sample: each core counted once, by its first logical CPU.
    fn throttle(&mut self, throttle: &BTreeMap<u32, Reading<machine::counters::Throttle>>) {
        let cores = &self.state.setup().cores;
        let mut firsts: BTreeMap<engine::test::CoreRef, u32> = BTreeMap::new();
        for cpu in throttle.keys() {
            let core = cores.get(cpu).copied().unwrap_or(engine::test::CoreRef {
                package: u32::MAX,
                core: *cpu,
            });
            firsts
                .entry(core)
                .and_modify(|first| *first = (*first).min(*cpu))
                .or_insert(*cpu);
        }
        let mut total = Throttled::default();
        for cpu in firsts.values() {
            let Some(Reading::Value(counted)) = throttle.get(cpu) else {
                continue;
            };
            let now = (
                counted.core_count,
                counted.core_time_ms.value().copied().unwrap_or(0),
            );
            let base = *self.throttle_base.entry(*cpu).or_insert(now);
            total.events += now.0.saturating_sub(base.0);
            total.time += Duration::from_millis(now.1.saturating_sub(base.1));
        }
        self.throttled = Some(total);
    }

    /// Takes `value` of `line` at `at`.
    fn push(&mut self, line: Line, at: Duration, value: i64) {
        self.lines.entry(line.clone()).or_default().push(at, value);
        self.statistics
            .entry(line.clone())
            .and_modify(|statistic| statistic.push(value))
            .or_insert_with(|| Statistic::of(value));
        self.latest.insert(line, value);
    }

    /// The time into the run at `now` on the run's clock: while the run goes on it advances with
    /// the clock between two events; once it stops it is the state's, which no longer advances.
    fn elapsed(&self, now: Duration) -> Duration {
        let state = self.state.elapsed();
        match (self.state.phase(), self.started) {
            (Phase::Preparing | Phase::Running, Some(started)) => {
                state.max(now.saturating_sub(started))
            }
            (Phase::Preparing | Phase::Running | Phase::Stopping | Phase::Done, _) => state,
        }
    }

    /// The reduced data, at `now` on the run's clock.
    pub(crate) fn snapshot(&self, now: Duration) -> Snapshot {
        Snapshot {
            elapsed: self.elapsed(now),
            lines: self.lines.clone(),
            statistics: self.statistics.clone(),
            latest: self.latest.clone(),
            cpus: self.cpus.clone(),
            cooling: self.cooling.as_ref().and_then(LastStepCooling::result),
            samples: self.samples,
            step_clock: self.step_clock,
            throttled: self.throttled,
        }
    }
}

/// What the reducer receives.
#[derive(Debug)]
pub(crate) enum Input {
    /// An event of the run, a sample too.
    Event(Box<RunEvent>),
    /// The run's thread returned.
    Returned(Box<Returned>),
}

/// A message to the main loop, with the application's number of its run.
#[derive(Debug)]
pub(crate) struct Message {
    /// The run it belongs to: the main loop drops a message of an earlier run.
    pub(crate) run: u64,
    /// What.
    pub(crate) body: Body,
}

/// What a message says.
#[derive(Debug)]
pub(crate) enum Body {
    /// An event that is not a sample, at once.
    Event(Box<RunEvent>),
    /// The reduced data, at most once a second.
    Snapshot(Box<Snapshot>),
    /// The session returned: the final snapshot, after every event before it, and what it
    /// returned; `None` when the run's thread ended without returning (it panicked).
    Ended(Box<Snapshot>, Option<Box<Returned>>),
}

/// The reducer's loop: takes `inputs` until the session returns or the sending side is gone,
/// and hands each message to `send`, which tells whether the main loop still listens. Reads the
/// run's clock `clock` for the elapsed time.
pub(crate) fn reduce(
    run: u64,
    mut reducer: Reducer,
    inputs: &mpsc::Receiver<Input>,
    clock: &Arc<dyn Clock>,
    send: &dyn Fn(Message) -> bool,
) {
    let message = |body| Message { run, body };
    // The cadence is real time, whatever the run's clock: a script may run faster.
    let real = SystemClock::new();
    let mut next = real.now() + SNAPSHOT_EVERY;
    loop {
        let wait = next.saturating_sub(real.now());
        match inputs.recv_timeout(wait) {
            Ok(Input::Event(event)) => {
                reducer.take(&event);
                if !matches!(event.kind, EventKind::Sample(_)) && !send(message(Body::Event(event)))
                {
                    return;
                }
            }
            Ok(Input::Returned(returned)) => {
                let snapshot = reducer.snapshot(clock.now());
                send(message(Body::Ended(Box::new(snapshot), Some(returned))));
                return;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                let snapshot = reducer.snapshot(clock.now());
                send(message(Body::Ended(Box::new(snapshot), None)));
                return;
            }
        }
        if real.now() >= next {
            next = real.now() + SNAPSHOT_EVERY;
            if !send(message(Body::Snapshot(Box::new(
                reducer.snapshot(clock.now()),
            )))) {
                return;
            }
        }
    }
}
