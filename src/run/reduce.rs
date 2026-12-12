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
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{Arc, mpsc},
    time::Duration,
};

use engine::record::{PowerSource, RunSensors};
use engine::{
    cooling::CoolingResult,
    session::LastStepCooling,
    state::{Phase, RunState, Setup},
    supervisor::{EventKind, RunEvent},
};
use machine::{
    Reading, derived,
    derived::Pair,
    load::{self, CpuTimes},
    sampler::Sample,
    sensors::{ChannelKind, Resolution, SensorId, Sensors},
    time::{Clock, SystemClock},
};

use super::runner::Returned;

/// How often the main loop gets a snapshot, at most.
pub(crate) const SNAPSHOT_EVERY: Duration = Duration::from_secs(1);

/// How many buckets of a series' recent tier one shared chunk holds: a snapshot copies the chunks'
/// handles, not their buckets.
const CHUNK: usize = 600;

/// How many buckets the whole run's tier of a series keeps before it merges them two by two.
pub(crate) const BUCKETS: usize = 1200;

/// How long the recent tier of a series keeps every second.
pub(crate) const RECENT: Duration = Duration::from_hours(2);

/// What a series follows.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Line {
    /// A hwmon channel, of this kind.
    Sensor(ChannelKind, SensorId),
    /// The derived power of the run's pair, in microwatts.
    Derived,
    /// The mean clock of every logical CPU, in kHz.
    MeanClock,
    /// The highest clock of a logical CPU, in kHz.
    HighestClock,
    /// The mean clock of the performance cores of a processor with two kinds, in kHz.
    PerformanceClock,
    /// The mean clock of its efficiency cores, in kHz.
    EfficiencyClock,
}

impl Line {
    /// Whether the graph may draw it: the temperatures, the power and the clocks keep every second
    /// of the recent tier; the other sensors only the whole run's.
    pub(crate) const fn drawn(&self) -> bool {
        match self {
            Self::Sensor(kind, _) => matches!(kind, ChannelKind::Temperature | ChannelKind::Power),
            Self::Derived
            | Self::MeanClock
            | Self::HighestClock
            | Self::PerformanceClock
            | Self::EfficiencyClock => true,
        }
    }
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

/// A series over the whole run, in two tiers. The whole run's: buckets one second wide at first,
/// twice as wide each time there are more than [`BUCKETS`], so the whole run fits in a bounded
/// size and no peak is lost. For the lines the graph draws, the recent one too: every second of
/// the last [`RECENT`], in shared chunks of [`CHUNK`] buckets so a snapshot copies the chunks'
/// handles, not their buckets; older chunks are dropped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Series {
    width: Duration,
    whole: Vec<Bucket>,
    recent: Option<Recent>,
    highest: Option<i64>,
}

/// The recent tier of a series: every second of the last [`RECENT`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Recent {
    sealed: VecDeque<Arc<[Bucket]>>,
    open: Vec<Bucket>,
}

impl Recent {
    /// The chunks, oldest first.
    fn chunks(&self) -> impl Iterator<Item = &[Bucket]> {
        self.sealed
            .iter()
            .map(|chunk| &chunk[..])
            .chain(std::iter::once(&self.open[..]))
    }

    /// The start of its first bucket.
    fn start(&self) -> Option<Duration> {
        self.chunks()
            .find_map(|chunk| chunk.first())
            .map(|bucket| bucket.start)
    }

    /// Takes `value` in the second `start`, and drops the chunks older than [`RECENT`].
    fn push(&mut self, start: Duration, value: i64) {
        // A chunk is sealed only when a new second begins: the open one holds the last bucket.
        if let Some(last) = self.open.last_mut()
            && last.start == start
        {
            last.min = last.min.min(value);
            last.max = last.max.max(value);
            return;
        }
        if self.open.len() == CHUNK {
            self.sealed
                .push_back(Arc::from(std::mem::take(&mut self.open)));
        }
        self.open.push(Bucket {
            start,
            min: value,
            max: value,
        });
        while self
            .sealed
            .front()
            .and_then(|chunk| chunk.last())
            .is_some_and(|last| last.start + RECENT < start)
        {
            self.sealed.pop_front();
        }
    }

    /// The buckets that start from `from` to `to`, both included, oldest first.
    fn between(&self, from: Duration, to: Duration) -> impl Iterator<Item = &Bucket> {
        self.chunks()
            .filter(move |chunk| {
                chunk.first().is_some_and(|first| first.start <= to)
                    && chunk.last().is_some_and(|last| last.start >= from)
            })
            .flat_map(move |chunk| {
                let low = chunk.partition_point(|bucket| bucket.start < from);
                let high = chunk.partition_point(|bucket| bucket.start <= to);
                &chunk[low..high]
            })
    }

    /// The last bucket that starts at or before `at`.
    fn at(&self, at: Duration) -> Option<&Bucket> {
        let chunk = self
            .chunks()
            .filter(|chunk| chunk.first().is_some_and(|first| first.start <= at))
            .last()?;
        let index = chunk.partition_point(|bucket| bucket.start <= at);
        index.checked_sub(1).map(|index| &chunk[index])
    }

    /// How many buckets.
    fn len(&self) -> usize {
        self.chunks().map(<[Bucket]>::len).sum()
    }
}

impl Default for Series {
    fn default() -> Self {
        Self {
            width: Duration::from_secs(1),
            whole: Vec::new(),
            recent: None,
            highest: None,
        }
    }
}

/// A bucket and how long it lasts.
pub(crate) type Span = (Bucket, Duration);

impl Series {
    /// A series of a line the graph draws: with its recent tier.
    pub(crate) fn with_recent() -> Self {
        Self {
            recent: Some(Recent::default()),
            ..Self::default()
        }
    }

    /// Where the recent tier starts; none without one.
    fn recent_start(&self) -> Option<Duration> {
        self.recent.as_ref().and_then(Recent::start)
    }

    /// The buckets that overlap `from` to `to`, oldest first, each with how long it lasts: the
    /// whole run's before the recent tier, the recent tier's after.
    pub(crate) fn between(&self, from: Duration, to: Duration) -> impl Iterator<Item = Span> {
        let cut = self.recent_start();
        let width = self.width;
        let whole = self
            .whole
            .iter()
            .filter(move |bucket| {
                cut.is_none_or(|cut| bucket.start < cut)
                    && bucket.start <= to
                    && bucket.start + width > from
            })
            .map(move |bucket| (*bucket, width));
        let recent = self
            .recent
            .iter()
            .flat_map(move |recent| recent.between(from, to))
            .map(|bucket| (*bucket, Duration::from_secs(1)));
        whole.chain(recent)
    }

    /// The bucket that holds `at`, or the last one before it, with how long it lasts.
    pub(crate) fn at(&self, at: Duration) -> Option<Span> {
        if let Some(recent) = &self.recent
            && recent.start().is_some_and(|start| start <= at)
        {
            return recent
                .at(at)
                .map(|bucket| (*bucket, Duration::from_secs(1)));
        }
        let index = self.whole.partition_point(|bucket| bucket.start <= at);
        index
            .checked_sub(1)
            .map(|index| (self.whole[index], self.width))
    }

    /// The whole run's buckets, oldest first.
    pub(crate) fn whole(&self) -> &[Bucket] {
        &self.whole
    }

    /// The width of a bucket of the whole run's tier.
    pub(crate) const fn width(&self) -> Duration {
        self.width
    }

    /// How many buckets it keeps, in both tiers.
    pub(crate) fn len(&self) -> usize {
        self.whole.len() + self.recent.as_ref().map_or(0, Recent::len)
    }

    /// The highest value of the series.
    pub(crate) const fn highest(&self) -> Option<i64> {
        self.highest
    }

    /// Takes `value` at `at`.
    pub(crate) fn push(&mut self, at: Duration, value: i64) {
        self.highest = Some(self.highest.map_or(value, |highest| highest.max(value)));
        if let Some(recent) = &mut self.recent {
            recent.push(Duration::from_secs(at.as_secs()), value);
        }
        let start = bucket_start(at, self.width);
        match self.whole.last_mut() {
            Some(last) if last.start == start => {
                last.min = last.min.min(value);
                last.max = last.max.max(value);
            }
            Some(_) | None => self.whole.push(Bucket {
                start,
                min: value,
                max: value,
            }),
        }
        if self.whole.len() > BUCKETS {
            self.widen();
        }
    }

    /// Doubles the whole run's width: the buckets that fall into one wider bucket are merged.
    fn widen(&mut self) {
        self.width *= 2;
        let mut merged: Vec<Bucket> = Vec::with_capacity(self.whole.len() / 2 + 1);
        for bucket in self.whole.drain(..) {
            let start = bucket_start(bucket.start, self.width);
            match merged.last_mut() {
                Some(last) if last.start == start => {
                    last.min = last.min.min(bucket.min);
                    last.max = last.max.max(bucket.max);
                }
                Some(_) | None => merged.push(Bucket { start, ..bucket }),
            }
        }
        self.whole = merged;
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
    /// The phases of the run, oldest first, shared with the reducer until it adds one.
    pub(crate) bands: Arc<Vec<Band>>,
    /// Each episode of throttling: its start and how long, shared likewise.
    pub(crate) throttles: Arc<Vec<(Duration, Duration)>>,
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

/// What a phase band of the graph is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BandLabel {
    /// A Core by Core turn of this core.
    Turn(engine::test::CoreRef),
    /// A memory round, from 1.
    Round(u64),
    /// A step of a sequence, from 0.
    Step(usize),
}

/// A phase of the run, shaded in the graph: a turn, a memory round, or a sequence's step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Band {
    /// Its start, into the run.
    pub(crate) start: Duration,
    /// Its end; none while it goes on.
    pub(crate) end: Option<Duration>,
    /// What.
    pub(crate) label: BandLabel,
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
    /// The logical CPUs of the efficiency cores, on a processor with two kinds.
    efficiency: BTreeSet<u32>,
    bands: Arc<Vec<Band>>,
    /// Each episode of throttling: its start and how long.
    throttles: Arc<Vec<(Duration, Duration)>>,
    /// The run's own sensors, read by identity alone (its pins but the derived power, its
    /// measured power): a sample where one does not name exactly one channel with a value clears
    /// its latest value.
    own: Vec<SensorId>,
    /// The pinned sensors: the graph may draw them.
    pinned: BTreeSet<SensorId>,
    /// The run's derived pair.
    pair: Option<Pair>,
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
            efficiency: BTreeSet::new(),
            bands: Arc::default(),
            throttles: Arc::default(),
            own: Vec::new(),
            pinned: BTreeSet::new(),
            pair: None,
        }
    }

    /// The same, for a run whose sensors are `sensors` (rule 4): it keeps each pinned sensor and
    /// the measured or derived power while they have a value, and only then.
    #[must_use]
    pub(crate) fn with_sensors(mut self, sensors: &RunSensors) -> Self {
        let derived = derived::sensor_id();
        self.pinned = sensors
            .pinned
            .iter()
            .filter(|id| **id != derived)
            .cloned()
            .collect();
        self.own = self.pinned.iter().cloned().collect();
        match &sensors.power {
            PowerSource::Measured(id) => {
                if !self.own.contains(id) {
                    self.own.push(id.clone());
                }
            }
            PowerSource::Derived(pair) => self.pair = Some(pair.clone()),
            PowerSource::NotMeasured(_) => {}
        }
        self
    }

    /// The same, on a processor whose efficiency cores are the logical CPUs `efficiency`: it
    /// keeps the mean clock of each kind.
    #[must_use]
    pub(crate) fn with_efficiency(mut self, efficiency: BTreeSet<u32>) -> Self {
        self.efficiency = efficiency;
        self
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
        self.phases(event);
    }

    /// Takes the phases and the throttling of `event`, for the graph: in a sequence only its
    /// steps, else the turns of Core by Core or the rounds of the memory test.
    fn phases(&mut self, event: &RunEvent) {
        let at = event.at;
        let sequence = self.state.setup().steps.len() > 1;
        match &event.kind {
            EventKind::Started if sequence => {
                if let Some(step) = self.state.step() {
                    self.open_band(at, BandLabel::Step(step));
                }
            }
            EventKind::TurnStarted { core, .. } if !sequence => {
                self.open_band(at, BandLabel::Turn(*core));
            }
            EventKind::TurnEnded { .. } if !sequence => self.close_band(at),
            EventKind::MemoryTaken { .. } if !sequence => self.open_band(at, BandLabel::Round(1)),
            EventKind::MemoryRound { first, last } if !sequence => self.rounds(at, *first, *last),
            EventKind::Throttled { duration } => {
                Arc::make_mut(&mut self.throttles).push((at.saturating_sub(*duration), *duration));
            }
            EventKind::Finished | EventKind::Interrupted => self.close_band(at),
            EventKind::Started
            | EventKind::Sample(_)
            | EventKind::EngineStarted { .. }
            | EventKind::Verified { .. }
            | EventKind::TurnStarted { .. }
            | EventKind::TurnEnded { .. }
            | EventKind::MemoryPreparing { .. }
            | EventKind::MemoryTaken { .. }
            | EventKind::MemoryProgress { .. }
            | EventKind::MemoryRound { .. }
            | EventKind::Error(_)
            | EventKind::Ended { .. }
            | EventKind::Stopping(_)
            | EventKind::Aborted(_)
            | EventKind::Settled(_)
            | EventKind::SwitchedToBattery
            | EventKind::SelfTests(_) => {}
        }
    }

    /// Opens a band at `at`, closing the one before.
    fn open_band(&mut self, at: Duration, label: BandLabel) {
        self.close_band(at);
        Arc::make_mut(&mut self.bands).push(Band {
            start: at,
            end: None,
            label,
        });
    }

    /// Closes the band that goes on, at `at`.
    fn close_band(&mut self, at: Duration) {
        if self.bands.last().is_some_and(|band| band.end.is_none())
            && let Some(band) = Arc::make_mut(&mut self.bands).last_mut()
        {
            band.end = Some(at.max(band.start));
        }
    }

    /// Memory rounds `first` to `last` ended at `at`: one report can cover several, which share
    /// its time evenly; the next round opens unless the last one is done. A report of more than
    /// [`BUCKETS`] rounds, which no worker sends, gets bands for its last [`BUCKETS`] only, the
    /// first of them from the report's start: whatever a record says, a report adds a bounded
    /// number of bands.
    fn rounds(&mut self, at: Duration, first: u64, last: u64) {
        let cap = u64::try_from(BUCKETS).unwrap_or(u64::MAX);
        let first = first.max(last.saturating_sub(cap - 1)).min(last);
        let start = match self.bands.last() {
            Some(band) => band.end.unwrap_or(band.start),
            None => at,
        };
        if self.bands.last().is_some_and(|band| band.end.is_none()) {
            Arc::make_mut(&mut self.bands).pop();
        }
        let count = u32::try_from(last.saturating_sub(first) + 1).unwrap_or(u32::MAX);
        let share = at.saturating_sub(start) / count;
        let mut from = start;
        for round in first..=last {
            let to = if round == last { at } else { from + share };
            Arc::make_mut(&mut self.bands).push(Band {
                start: from,
                end: Some(to),
                label: BandLabel::Round(round),
            });
            from = to;
        }
        let rounds = self.state.setup().steps.first().and_then(|step| {
            if let Some(engine::state::Layout::Memory { rounds, .. }) = &step.layout {
                *rounds
            } else {
                None
            }
        });
        // The round after the last, unless it was the last; none after the highest round there is.
        if rounds.is_none_or(|rounds| last < rounds)
            && let Some(next) = last.checked_add(1)
        {
            Arc::make_mut(&mut self.bands).push(Band {
                start: at,
                end: None,
                label: BandLabel::Round(next),
            });
        }
    }

    /// Takes the values of one sample.
    fn sample(&mut self, at: Duration, sample: &Sample) {
        self.samples += 1;
        let sensors = sample.sensors.value();
        if let Some(Reading::Value(devices)) = sensors.map(|sensors| &sensors.devices) {
            for device in devices {
                let Reading::Value(channels) = &device.channels else {
                    continue;
                };
                for channel in channels {
                    if let (Some(id), Reading::Value(value)) = (&channel.id, &channel.value)
                        && !self.own.contains(id)
                    {
                        self.push(Line::Sensor(channel.kind, id.clone()), at, *value);
                    }
                }
            }
        }
        self.own_sensors(at, sensors);
        if let Reading::Value(clocks) = &sample.clocks
            && let Reading::Value(cpus) = &clocks.cpus
        {
            let mut sum: u64 = 0;
            let mut count: u64 = 0;
            let mut highest: Option<u64> = None;
            // The sum and the count of the performance cores, then of the efficiency cores.
            let mut kinds = [(0_u64, 0_u64); 2];
            for clock in cpus {
                let khz = clock.current.value().map(|current| current.khz);
                self.cpus.entry(clock.id).or_default().clock_khz = khz;
                if let Some(khz) = khz {
                    sum += khz;
                    count += 1;
                    highest = Some(highest.map_or(khz, |highest| highest.max(khz)));
                    let kind = &mut kinds[usize::from(self.efficiency.contains(&clock.id))];
                    kind.0 += khz;
                    kind.1 += 1;
                }
            }
            if let Some(highest) = highest {
                self.push(
                    Line::HighestClock,
                    at,
                    i64::try_from(highest).unwrap_or(i64::MAX),
                );
            }
            if !self.efficiency.is_empty() {
                for (line, (sum, count)) in [Line::PerformanceClock, Line::EfficiencyClock]
                    .into_iter()
                    .zip(kinds)
                {
                    if let Some(mean) = sum.checked_div(count) {
                        self.push(line, at, i64::try_from(mean).unwrap_or(i64::MAX));
                    }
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

    /// Takes the values of the run's own sensors in a sample whose sensors are `sensors`: a
    /// missing reading clears the latest value rather than keeping the last one, and adds nothing
    /// to the statistics.
    fn own_sensors(&mut self, at: Duration, sensors: Option<&Sensors>) {
        let own = std::mem::take(&mut self.own);
        for id in &own {
            let value = match sensors.map(|sensors| sensors.resolve(id)) {
                Some(Resolution::Unique(channel)) => {
                    channel.value.value().map(|value| (channel.kind, *value))
                }
                Some(Resolution::Ambiguous | Resolution::Missing) | None => None,
            };
            match value {
                Some((kind, value)) => self.push(Line::Sensor(kind, id.clone()), at, value),
                None => self
                    .latest
                    .retain(|line, _| !matches!(line, Line::Sensor(_, other) if other == id)),
            }
        }
        self.own = own;
        let Some(pair) = &self.pair else {
            return;
        };
        match sensors.map(|sensors| derived::value(sensors, pair)) {
            Some(Reading::Value(microwatts)) => self.push(Line::Derived, at, microwatts),
            Some(Reading::NoValue(_)) | None => {
                self.latest.remove(&Line::Derived);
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
        self.lines
            .entry(line.clone())
            .or_insert_with(|| {
                let pinned = matches!(&line, Line::Sensor(_, id) if self.pinned.contains(id));
                if line.drawn() || pinned {
                    Series::with_recent()
                } else {
                    Series::default()
                }
            })
            .push(at, value);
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
            bands: Arc::clone(&self.bands),
            throttles: Arc::clone(&self.throttles),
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
