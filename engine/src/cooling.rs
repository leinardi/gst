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

//! The cooling result (architecture.md, "The cooling result"): when the temperatures of a Cooling
//! test settled, and which limit holds the processor back under its load, by temperature, power or
//! clock. The supervisor settles the run with [`Settling`]; [`Analysis`] follows the events of a
//! run and gives the result at its end; [`classify`] is the pure function under both.

use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use machine::sampler::Sample;
use machine::sensors::{ChannelKind, SensorId, Sensors};

use crate::safety::package_temperature;
use crate::supervisor::{EventKind, RunEvent};
use crate::test::SettleSensor;

/// The span of each of the two means a settled temperature compares: the last five minutes, and the
/// five before them. Shorter windows fit inside one step of a sensor that reads whole degrees: the
/// desktop's water sensor read 33 °C for three minutes while rising 0.3 °C a minute.
pub const SETTLE_WINDOW: Duration = Duration::from_mins(5);

/// How far apart, at most, the two means of a settled temperature are, in millidegrees Celsius:
/// with [`SETTLE_WINDOW`], a rise of at most 0.1 °C a minute.
pub const SETTLE_CHANGE: i64 = 500;

/// The share of its highest clock, in thousandths, from which a processor runs at its highest
/// all-core clock: "Limited by Clock".
pub const CLOCK_SHARE: u64 = 860;

/// From this sustained temperature, in millidegrees Celsius, a processor that reports no limit and
/// holds its temperature steady is at its limit: "Limited by Temperature", inferred.
pub const INFERRED_FLOOR: i64 = 85_000;

/// How close to a reported limit, in millidegrees Celsius, a sustained temperature is at it.
pub const REPORTED_MARGIN: i64 = 5_000;

/// How far, at most, the 90th percentile of the temperatures of the last half is above their median
/// on a processor held at its temperature limit, in millidegrees Celsius: the temperature reached a
/// ceiling. Lighter moments of the load (Mlucas changing its FFT length) dip below it, so only the
/// upper half counts.
pub const STEADY_SPREAD: i64 = 1_000;

/// The drivers of graphics cards ([`machine::derived::GRAPHICS_DRIVERS`], the one list), whose
/// temperatures Automatic does not follow: they follow the card's own load (the desktop's `amdgpu`
/// rose 2.7 to 4.4 °C within two minutes at the end of its Cooling recording, while every sensor of
/// the processor's heat held), not the processor's.
pub use machine::derived::GRAPHICS_DRIVERS;

/// A temperature that settled: the sensor, and when, from the start of the run.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Settled {
    /// The sensor that decided: the chosen one, or the slowest.
    pub sensor: SensorId,
    /// When its curve flattened, from the start of the run.
    pub after: Duration,
}

/// One temperature channel followed for settling: a channel of a sensor identity, by position.
type Key = (SensorId, usize);

/// The readings of one channel within the two windows.
#[derive(Debug, Default)]
struct Track {
    readings: VecDeque<(Duration, i64)>,
    first: Option<Duration>,
    steady_since: Option<Duration>,
}

impl Track {
    /// Takes a reading at `at` and tells whether the channel is steady then: two windows of
    /// readings, whose means are at most [`SETTLE_CHANGE`] apart.
    fn push(&mut self, at: Duration, value: i64) -> bool {
        let first = *self.first.get_or_insert(at);
        self.readings.push_back((at, value));
        let start = at.saturating_sub(SETTLE_WINDOW.saturating_mul(2));
        while self
            .readings
            .front()
            .is_some_and(|(reading, _)| *reading <= start)
        {
            self.readings.pop_front();
        }
        let steady = at.saturating_sub(first) >= SETTLE_WINDOW.saturating_mul(2) && {
            let middle = at.saturating_sub(SETTLE_WINDOW);
            let (before, recent): (Vec<i64>, Vec<i64>) = {
                let before = self
                    .readings
                    .iter()
                    .filter(|(reading, _)| *reading <= middle)
                    .map(|(_, value)| *value)
                    .collect();
                let recent = self
                    .readings
                    .iter()
                    .filter(|(reading, _)| *reading > middle)
                    .map(|(_, value)| *value)
                    .collect();
                (before, recent)
            };
            match (mean(&before), mean(&recent)) {
                (Some(before), Some(recent)) => {
                    recent.abs_diff(before) <= SETTLE_CHANGE.unsigned_abs()
                }
                _ => false,
            }
        };
        if !steady {
            self.steady_since = None;
        } else if self.steady_since.is_none() {
            self.steady_since = Some(at);
        }
        steady
    }
}

/// The mean of `values`; none when there are none.
fn mean(values: &[i64]) -> Option<i64> {
    let count = i64::try_from(values.len())
        .ok()
        .filter(|count| *count > 0)?;
    Some(values.iter().sum::<i64>() / count)
}

/// Whether the temperatures of a Cooling test have settled, sample after sample: the chosen
/// sensor, or with Automatic every temperature channel of the machine but those of graphics cards
/// ([`GRAPHICS_DRIVERS`]), has changed by at most [`SETTLE_CHANGE`] between the means of the last
/// two [`SETTLE_WINDOW`]s. Each channel's curve
/// flattened one window before it became steady, where the two windows meet: that is when it
/// settled, and the slowest channel decides.
#[derive(Debug)]
pub struct Settling {
    sensor: SettleSensor,
    started: Duration,
    tracks: BTreeMap<Key, Track>,
    settled: Option<Settled>,
}

impl Settling {
    /// Settling on `sensor`, for a run that started at `started` on its clock.
    #[must_use]
    pub const fn new(sensor: SettleSensor, started: Duration) -> Self {
        Self {
            sensor,
            started,
            tracks: BTreeMap::new(),
            settled: None,
        }
    }

    /// Takes the temperatures of a sample taken at `at`; the first time every channel followed is
    /// steady, gives the settled temperature. A channel without a reading in this sample neither
    /// decides nor holds it up.
    pub fn observe(&mut self, at: Duration, sensors: &Sensors) -> Option<Settled> {
        if self.settled.is_some() {
            return None;
        }
        let mut seen = Vec::new();
        for (id, channels) in sensors.by_id() {
            let followed = match &self.sensor {
                SettleSensor::Automatic => !GRAPHICS_DRIVERS.contains(&id.driver.as_str()),
                SettleSensor::Sensor(chosen) => chosen == id,
            };
            if !followed {
                continue;
            }
            for (position, channel) in channels.iter().enumerate() {
                if channel.kind != ChannelKind::Temperature {
                    continue;
                }
                let Some(value) = channel.value.value().copied() else {
                    continue;
                };
                let key = (id.clone(), position);
                let steady = self.tracks.entry(key.clone()).or_default().push(at, value);
                seen.push((key, steady));
            }
        }
        if seen.is_empty() || !seen.iter().all(|(_, steady)| *steady) {
            return None;
        }
        // The latest to become steady; of several at once, the first by identity.
        let (slowest, since) = seen
            .iter()
            .rev()
            .filter_map(|(key, _)| {
                self.tracks
                    .get(key)
                    .and_then(|track| track.steady_since)
                    .map(|since| (key, since))
            })
            .max_by_key(|(_, since)| *since)?;
        let settled = Settled {
            sensor: slowest.0.clone(),
            after: since
                .saturating_sub(SETTLE_WINDOW)
                .saturating_sub(self.started),
        };
        self.settled = Some(settled.clone());
        Some(settled)
    }
}

/// One point of the series a classification reads: the processor's temperature and its mean clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    /// From the start of the run.
    pub at: Duration,
    /// The package temperature, in millidegrees Celsius.
    pub temperature: Option<i64>,
    /// The mean clock of the CPUs under load, in kHz.
    pub clock_khz: Option<u64>,
}

/// What the machine reported, beside the series.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// The mean of the highest clocks (`cpuinfo_max_freq`) of the CPUs under load, in kHz.
    pub max_khz: Option<u64>,
    /// The processor's reported temperature limit, in millidegrees Celsius.
    pub temperature_limit: Option<i64>,
    /// Whether the kernel's throttle counters rose in the last half of the run, where the sustained
    /// values are read: an episode in the first seconds of turbo says nothing of the limit.
    pub throttled: bool,
}

/// What holds the processor back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Limit {
    /// "Limited by Temperature".
    Temperature,
    /// "Limited by Power".
    Power,
    /// "Limited by Clock".
    Clock,
}

/// Which limit held, and the values that show it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Classification {
    /// The limit.
    pub limit: Limit,
    /// Concluded from behaviour, not reported: "This machine · inferred".
    pub inferred: bool,
    /// The sustained temperature: the median of the last half, in millidegrees Celsius.
    pub temperature: Option<i64>,
    /// The sustained clock: the median of the last half, in kHz.
    pub clock_khz: Option<u64>,
    /// The highest mean clock seen, in kHz, and when.
    pub highest: Option<(u64, Duration)>,
}

/// Which limit holds the processor back, from `points` (in time order) and `facts`, in this
/// order: the throttle counters rose in the last half, or the sustained temperature is within
/// [`REPORTED_MARGIN`] of the reported limit: temperature, reported. No limit reported, and the
/// temperature held at a ceiling (the 90th percentile of the last half within [`STEADY_SPREAD`]
/// of its median) at [`INFERRED_FLOOR`] or above: temperature, inferred. The sustained clock is
/// at least [`CLOCK_SHARE`] of the highest (the reported one, or the highest seen when that is
/// higher: a driver may report the base clock): clock. Otherwise the clock is held below its
/// highest at a temperature below the limit: power. The sustained values are those of the last
/// half of the series, by time.
#[must_use]
pub fn classify(points: &[Point], facts: &Facts) -> Classification {
    let end = points.last().map_or(Duration::ZERO, |point| point.at);
    let half = end / 2;
    let last_half: Vec<&Point> = points.iter().filter(|point| point.at >= half).collect();
    let mut temperatures: Vec<i64> = last_half
        .iter()
        .filter_map(|point| point.temperature)
        .collect();
    temperatures.sort_unstable();
    let mut clocks: Vec<u64> = last_half
        .iter()
        .filter_map(|point| point.clock_khz)
        .collect();
    clocks.sort_unstable();
    let temperature = middle(&temperatures);
    let clock_khz = middle(&clocks);
    let highest = points
        .iter()
        .filter_map(|point| point.clock_khz.map(|clock| (clock, point.at)))
        .fold(
            None,
            |highest: Option<(u64, Duration)>, (clock, at)| match highest {
                Some((top, _)) if top >= clock => highest,
                _ => Some((clock, at)),
            },
        );
    let at_reported = matches!(
        (temperature, facts.temperature_limit),
        (Some(temperature), Some(limit)) if temperature >= limit.saturating_sub(REPORTED_MARGIN)
    );
    let max_khz = facts
        .max_khz
        .max(highest.map(|(clock, _)| clock))
        .filter(|max| *max > 0);
    let at_clock = matches!(
        (clock_khz, max_khz),
        (Some(clock), Some(max)) if clock.saturating_mul(1000) / max >= CLOCK_SHARE
    );
    let steady = spread(&temperatures).is_some_and(|spread| spread <= STEADY_SPREAD)
        && temperature.is_some_and(|temperature| temperature >= INFERRED_FLOOR);
    let (limit, inferred) = if facts.throttled || at_reported {
        (Limit::Temperature, false)
    } else if facts.temperature_limit.is_none() && steady {
        (Limit::Temperature, true)
    } else if at_clock {
        (Limit::Clock, false)
    } else {
        (Limit::Power, false)
    };
    Classification {
        limit,
        inferred,
        temperature,
        clock_khz,
        highest,
    }
}

/// The median of sorted `values`: the lower middle one of an even count.
fn middle<T: Copy>(values: &[T]) -> Option<T> {
    values.get(values.len().saturating_sub(1) / 2).copied()
}

/// How far the 90th percentile of sorted `values` is above their median.
fn spread(values: &[i64]) -> Option<i64> {
    let median = middle(values)?;
    let high = values.get(values.len().saturating_sub(1) - values.len() / 10)?;
    Some(high - median)
}

/// How a Cooling test settled.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Settle {
    /// It settled.
    Settled(Settled),
    /// "Did not settle within {maximum} min": it reached its maximum time first.
    NotWithin(Duration),
}

/// The cooling result of a run that completed.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CoolingResult {
    /// Which limit held.
    pub classification: Classification,
    /// How it settled.
    pub settle: Settle,
}

/// The cooling result of a run, from its events: the samples, the throttle episodes and the
/// settled temperature. A run that was stopped or aborted has none.
#[derive(Debug)]
pub struct Analysis {
    processor: Vec<SensorId>,
    temperature_limit: Option<i64>,
    maximum: Duration,
    started: Option<Duration>,
    points: Vec<Point>,
    max_khz: Option<u64>,
    /// When each throttle episode ended, from the start of the run.
    throttled: Vec<Duration>,
    settled: Option<Settled>,
    cut: bool,
}

impl Analysis {
    /// The analysis of a Cooling test of at most `maximum`, on a processor whose temperature
    /// sensors are `processor` and whose reported limit is `temperature_limit`.
    #[must_use]
    pub const fn new(
        processor: Vec<SensorId>,
        temperature_limit: Option<i64>,
        maximum: Duration,
    ) -> Self {
        Self {
            processor,
            temperature_limit,
            maximum,
            started: None,
            points: Vec::new(),
            max_khz: None,
            throttled: Vec::new(),
            settled: None,
            cut: false,
        }
    }

    /// Takes one event of the run.
    pub fn observe(&mut self, event: &RunEvent) {
        match &event.kind {
            EventKind::Started => {
                self.started.get_or_insert(event.at);
            }
            EventKind::Sample(sample) => self.sample(event.at, sample),
            EventKind::Throttled { .. } => {
                if let Some(started) = self.started {
                    self.throttled.push(event.at.saturating_sub(started));
                }
            }
            EventKind::Settled(settled) => self.settled = Some(settled.clone()),
            EventKind::Stopping(_) | EventKind::Aborted(_) | EventKind::Interrupted => {
                self.cut = true;
            }
            EventKind::EngineStarted { .. }
            | EventKind::Verified { .. }
            | EventKind::TurnStarted { .. }
            | EventKind::TurnEnded { .. }
            | EventKind::MemoryPreparing { .. }
            | EventKind::MemoryTaken { .. }
            | EventKind::MemoryProgress { .. }
            | EventKind::MemoryRound { .. }
            | EventKind::SelfTests(_)
            | EventKind::Error(_)
            | EventKind::Ended { .. }
            | EventKind::SwitchedToBattery
            | EventKind::Finished => {}
        }
    }

    fn sample(&mut self, at: Duration, sample: &Sample) {
        let Some(started) = self.started else {
            return;
        };
        let cpus = sample.clocks.value().and_then(|clocks| clocks.cpus.value());
        let current: Vec<u64> = cpus
            .into_iter()
            .flatten()
            .filter_map(|clock| clock.current.value().map(|current| current.khz))
            .collect();
        if self.max_khz.is_none() {
            let highest: Vec<u64> = cpus
                .into_iter()
                .flatten()
                .filter_map(|clock| clock.max_khz.value().copied())
                .collect();
            self.max_khz = mean_khz(&highest);
        }
        self.points.push(Point {
            at: at.saturating_sub(started),
            temperature: sample
                .sensors
                .value()
                .and_then(|sensors| package_temperature(sensors, &self.processor)),
            clock_khz: mean_khz(&current),
        });
    }

    /// The result, once the run has ended; none for a run stopped or aborted, or without samples.
    #[must_use]
    pub fn result(&self) -> Option<CoolingResult> {
        let end = self.points.last()?.at;
        if self.cut {
            return None;
        }
        // The half of classify: an episode that ended within it overlaps it.
        let half = end / 2;
        let facts = Facts {
            max_khz: self.max_khz,
            temperature_limit: self.temperature_limit,
            throttled: self.throttled.iter().any(|ended| *ended >= half),
        };
        Some(CoolingResult {
            classification: classify(&self.points, &facts),
            settle: self
                .settled
                .clone()
                .map_or(Settle::NotWithin(self.maximum), Settle::Settled),
        })
    }
}

/// The mean of clocks in kHz; none when there are none.
fn mean_khz(values: &[u64]) -> Option<u64> {
    let count = u64::try_from(values.len())
        .ok()
        .filter(|count| *count > 0)?;
    Some(values.iter().sum::<u64>() / count)
}
