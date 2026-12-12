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

//! The live values of the machine's sensors for the Sensors view and the pinned graphs (ui.md
//! rule 38): the statistics of every sensor since GST started or since the last reset, the last
//! five minutes of every sensor, and the derived power of the active pair. No GTK: the
//! conditions' forwarding thread feeds it once a tick, and the main thread reads it.
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the Sensors view (M6a task 4) and the run view (task 5) read it"
    )
)]

use std::{collections::VecDeque, time::Duration};

use machine::{
    Reading,
    derived::{self, Pair},
    sampler::Sample,
    sensors::{Resolution, SensorId},
    statistics::{RING, Statistics, Summary},
};

/// Since when the statistics run, on the sampler's clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Since {
    /// Since the first sample: "since GST started".
    Started(Duration),
    /// Since "Reset Minimum, Average and Maximum".
    Reset(Duration),
}

/// The derived power of one pair: its own statistics and five minutes, dropped with the pair, so
/// that a value of another pair never shows under this pair's name.
#[derive(Clone, Debug)]
struct DerivedSeries {
    pair: Pair,
    summary: Option<Summary>,
    ring: VecDeque<Option<i64>>,
}

/// The sensors' statistics and recent values.
#[derive(Clone, Debug, Default)]
pub(crate) struct SensorFeed {
    statistics: Statistics,
    since: Option<Since>,
    derived: Option<DerivedSeries>,
}

impl SensorFeed {
    /// A feed with no sample yet.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Adds a sample: the statistics of every sensor whose identity names one channel, the ring,
    /// and the derived power of the active pair.
    pub(crate) fn push(&mut self, sample: &Sample) {
        self.since.get_or_insert(Since::Started(sample.at));
        self.statistics.record(sample);
        if let Some(derived) = &mut self.derived {
            let value = match &sample.sensors {
                Reading::Value(sensors) => derived::value(sensors, &derived.pair).value().copied(),
                Reading::NoValue(_) => None,
            };
            if let Some(value) = value {
                match &mut derived.summary {
                    Some(summary) => summary.add(value),
                    None => derived.summary = Some(Summary::new(value)),
                }
            }
            if derived.ring.len() == RING {
                derived.ring.pop_front();
            }
            derived.ring.push_back(value);
        }
    }

    /// Follows the derived pair: a new pair, or none, drops the statistics and the ring of the
    /// one before; the same pair keeps them. The physical sensors are never touched. Whether the
    /// pair changed.
    pub(crate) fn set_pair(&mut self, pair: Option<&Pair>) -> bool {
        if self.derived.as_ref().map(|derived| &derived.pair) == pair {
            return false;
        }
        self.derived = pair.map(|pair| DerivedSeries {
            pair: pair.clone(),
            summary: None,
            ring: VecDeque::new(),
        });
        true
    }

    /// The active pair of the derived power.
    pub(crate) fn derived_pair(&self) -> Option<&Pair> {
        self.derived.as_ref().map(|derived| &derived.pair)
    }

    /// "Reset Minimum, Average and Maximum": forgets every summary, the derived power's too, and
    /// stamps the time of the last sample. The rings stay.
    pub(crate) fn reset(&mut self) {
        self.statistics.reset();
        if let Some(derived) = &mut self.derived {
            derived.summary = None;
        }
        if let Some(at) = self.latest().map(|sample| sample.at) {
            self.since = Some(Since::Reset(at));
        }
    }

    /// Since when the statistics run; `None` before the first sample.
    pub(crate) fn since(&self) -> Option<Since> {
        self.since
    }

    /// How long the statistics have run, to the last sample.
    pub(crate) fn elapsed(&self) -> Duration {
        let Some(Since::Started(start) | Since::Reset(start)) = self.since else {
            return Duration::ZERO;
        };
        self.latest()
            .map_or(Duration::ZERO, |sample| sample.at.saturating_sub(start))
    }

    /// The last sample.
    pub(crate) fn latest(&self) -> Option<&Sample> {
        self.statistics.samples().last()
    }

    /// The minimum, average and maximum of `id` since the statistics started; the derived
    /// power's ([`derived::sensor_id`]) while a pair is active.
    pub(crate) fn summary(&self, id: &SensorId) -> Option<Summary> {
        if *id == derived::sensor_id() {
            return self.derived.as_ref().and_then(|derived| derived.summary);
        }
        self.statistics.summary(id)
    }

    /// The value of `id` in the last sample, where its identity names one channel.
    pub(crate) fn current(&self, id: &SensorId) -> Option<i64> {
        if *id == derived::sensor_id() {
            return self
                .derived
                .as_ref()
                .and_then(|derived| derived.ring.back().copied().flatten());
        }
        self.latest().and_then(|sample| value_of(sample, id))
    }

    /// The last five minutes of `id`, oldest first, one entry a sample: a sensor pinned now has
    /// them at once.
    pub(crate) fn series(&self, id: &SensorId) -> Vec<Option<i64>> {
        if *id == derived::sensor_id() {
            return self
                .derived
                .as_ref()
                .map(|derived| derived.ring.iter().copied().collect())
                .unwrap_or_default();
        }
        self.statistics
            .samples()
            .map(|sample| value_of(sample, id))
            .collect()
    }
}

/// The value of `id` in `sample`, where its identity names one channel.
fn value_of(sample: &Sample, id: &SensorId) -> Option<i64> {
    match &sample.sensors {
        Reading::Value(sensors) => match sensors.resolve(id) {
            Resolution::Unique(channel) => channel.value.value().copied(),
            Resolution::Ambiguous | Resolution::Missing => None,
        },
        Reading::NoValue(_) => None,
    }
}

#[cfg(test)]
mod tests;
