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

//! What the samples add up to: per sensor its minimum, maximum and average since the last reset,
//! and the last [`RING`] samples.

use std::collections::{BTreeMap, VecDeque};

use serde::{Deserialize, Serialize};

use crate::{reading::Reading, sampler::Sample, sensors::SensorId};

/// How many samples the ring keeps: five minutes at one a second.
pub const RING: usize = 300;

/// The values one sensor gave since the last reset, in the unit of its kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    /// The lowest value.
    pub min: i64,
    /// The highest value.
    pub max: i64,
    /// The sum of the values.
    sum: i128,
    /// How many values.
    pub count: u64,
}

impl Summary {
    /// The summary of one value.
    #[must_use]
    pub fn new(value: i64) -> Self {
        Self {
            min: value,
            max: value,
            sum: i128::from(value),
            count: 1,
        }
    }

    /// Adds a value.
    pub fn add(&mut self, value: i64) {
        self.min = self.min.min(value);
        self.max = self.max.max(value);
        self.sum += i128::from(value);
        self.count += 1;
    }

    /// The average, rounded half away from zero.
    #[must_use]
    pub fn average(&self) -> i64 {
        let count = i128::from(self.count.max(1));
        let half = count / 2;
        let rounded = if self.sum >= 0 {
            (self.sum + half) / count
        } else {
            (self.sum - half) / count
        };
        // An average lies between the minimum and the maximum, so it fits.
        i64::try_from(rounded).unwrap_or(if rounded > 0 { i64::MAX } else { i64::MIN })
    }
}

/// The statistics of a run of samples.
#[derive(Clone, Debug, Default)]
pub struct Statistics {
    sensors: BTreeMap<SensorId, Summary>,
    ring: VecDeque<Sample>,
}

impl Statistics {
    /// Empty statistics.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds `sample`: the value of every sensor whose identity names one channel (two channels
    /// with one identity, two identical devices, are told apart by no sample and counted by none),
    /// and the sample itself to the ring, which drops its oldest beyond [`RING`].
    pub fn record(&mut self, sample: &Sample) {
        if let Reading::Value(sensors) = &sample.sensors {
            for (id, channels) in sensors.by_id() {
                if let [channel] = channels.as_slice()
                    && let Reading::Value(value) = channel.value
                {
                    self.sensors
                        .entry(id.clone())
                        .and_modify(|summary| summary.add(value))
                        .or_insert_with(|| Summary::new(value));
                }
            }
        }
        if self.ring.len() == RING {
            self.ring.pop_front();
        }
        self.ring.push_back(sample.clone());
    }

    /// Forgets the minimum, maximum and average of every sensor; the ring stays.
    pub fn reset(&mut self) {
        self.sensors.clear();
    }

    /// The summary of the sensor `id` since the last reset.
    #[must_use]
    pub fn summary(&self, id: &SensorId) -> Option<Summary> {
        self.sensors.get(id).copied()
    }

    /// The summaries of every sensor since the last reset.
    #[must_use]
    pub const fn summaries(&self) -> &BTreeMap<SensorId, Summary> {
        &self.sensors
    }

    /// The last samples, oldest first.
    #[must_use = "the iterator borrows the samples and reads nothing until it is consumed"]
    pub fn samples(&self) -> impl ExactSizeIterator<Item = &Sample> {
        self.ring.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_average_rounds_half_away_from_zero() {
        let mut summary = Summary::new(1);
        summary.add(2);
        assert_eq!((summary.min, summary.max, summary.average()), (1, 2, 2));
        let mut negative = Summary::new(-1);
        negative.add(-2);
        assert_eq!(negative.average(), -2);
        let mut large = Summary::new(i64::MAX);
        large.add(i64::MAX);
        assert_eq!(large.average(), i64::MAX);
    }
}
