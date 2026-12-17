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

//! The live sensor values of a demo machine: its recorded values, varied a little from second to
//! second by a fixed pattern, so that the Sensors view and the pinned graphs move as they do on a
//! real machine and a capture is the same every time. A sensor recorded without a value (A's
//! Wi-Fi "temp1") stays without one.

use std::time::Duration;

use machine::{Reading, Reason, Snapshot, sampler::Sample, sensors::ChannelKind};

use crate::sensor_feed::SensorFeed;

/// The history a demo machine starts with: "since Cautes started, 12 min 05 s ago" (ui.md).
pub(crate) const HISTORY: Duration = Duration::from_secs(12 * 60 + 5);

/// The steps of the variation, one a second, in tenths of the step of each kind.
const PATTERN: [i64; 8] = [0, 2, 3, 2, 0, -2, -3, -2];

/// The samples of a demo machine at rest.
#[derive(Clone, Debug)]
pub(crate) struct IdleSamples {
    base: Sample,
}

impl IdleSamples {
    /// The samples of the machine of `snapshot`.
    pub(crate) fn new(snapshot: &Snapshot) -> Self {
        Self {
            base: Sample {
                tick: 0,
                at: Duration::ZERO,
                clocks: Reading::Value(snapshot.clocks.clone()),
                load: Reading::Value(snapshot.load.clone()),
                sensors: Reading::Value(snapshot.sensors.clone()),
                counters: Reading::Value(snapshot.counters.clone()),
                pressure: Reading::NoValue(Reason::NotRecorded),
                power: Reading::Value(snapshot.power.clone()),
            },
        }
    }

    /// The sample at `second`: each value moved by the pattern, shifted by the channel's place so
    /// that the sensors do not move in step. A fan at zero stays at zero.
    pub(crate) fn sample(&self, second: u64) -> Sample {
        let mut sample = self.base.clone();
        sample.tick = second;
        sample.at = Duration::from_secs(second);
        let Reading::Value(sensors) = &mut sample.sensors else {
            return sample;
        };
        let Reading::Value(devices) = &mut sensors.devices else {
            return sample;
        };
        let mut place: u64 = 0;
        for device in devices.iter_mut() {
            let Reading::Value(channels) = &mut device.channels else {
                continue;
            };
            for channel in channels.iter_mut() {
                place += 3;
                let Reading::Value(value) = &mut channel.value else {
                    continue;
                };
                let index = usize::try_from((second + place) % 8).unwrap_or_default();
                let step = PATTERN[index];
                *value += match channel.kind {
                    // A tenth of a degree, a tenth of a percent of a fan, a millivolt, ten
                    // milliamperes, a fifth of a percent of a power.
                    ChannelKind::Temperature => step * 100,
                    ChannelKind::Fan if *value == 0 => 0,
                    ChannelKind::Fan => *value * step / 1000,
                    ChannelKind::Voltage => step,
                    ChannelKind::Current => step * 10,
                    ChannelKind::Power => *value * step / 500,
                };
            }
        }
        sample
    }
}

/// Fills `feed` with the history of a demo machine, from its start to [`HISTORY`].
pub(crate) fn fill(feed: &mut SensorFeed, samples: &IdleSamples) {
    for second in 0..=HISTORY.as_secs() {
        feed.push(&samples.sample(second));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::Machine;

    #[test]
    fn a_demo_machine_starts_with_twelve_minutes_and_full_rings() {
        let snapshot = Machine::Desktop.snapshot();
        let samples = IdleSamples::new(&snapshot);
        let mut feed = SensorFeed::new();
        let machine::derived::Offer::Available { currents, voltages } =
            machine::derived::offer(&snapshot.sensors, &snapshot.power)
        else {
            panic!("A offers derived power");
        };
        let pair = machine::derived::Pair {
            current: currents[0].clone(),
            voltage: voltages[0].clone(),
        };
        feed.set_pair(Some(&pair));
        fill(&mut feed, &samples);
        let derived = feed.series(&machine::derived::sensor_id());
        assert_eq!(
            derived.len(),
            machine::statistics::RING,
            "the derived power has its history"
        );
        assert!(derived.iter().all(Option::is_some));
        assert_eq!(feed.elapsed(), HISTORY);
        let by_id = snapshot.sensors.by_id();
        let wifi = by_id
            .keys()
            .find(|id| id.driver.starts_with("iwlwifi"))
            .expect("A's Wi-Fi");
        assert_eq!(feed.current(wifi), None, "a sensor with no value right now");
        let tctl = by_id
            .iter()
            .find(|(_, channels)| {
                channels[0]
                    .label
                    .value()
                    .is_some_and(|label| label == "Tctl")
            })
            .map(|(id, _)| *id)
            .expect("A's Tctl");
        let series = feed.series(tctl);
        assert_eq!(series.len(), machine::statistics::RING);
        assert!(series.iter().all(Option::is_some));
        let summary = feed.summary(tctl).expect("a summary");
        assert!(summary.min < summary.max, "it moves");
    }

    #[test]
    fn the_same_second_gives_the_same_sample() {
        let samples = IdleSamples::new(&Machine::Desktop.snapshot());
        assert_eq!(samples.sample(42), samples.sample(42));
    }
}
