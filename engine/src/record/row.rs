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

//! What a run's window keeps of its samples, the same live and read back. A [`SampleReader`] turns
//! each sample into a [`Row`]: the recorder writes it to `samples.csv`, and the window's reducer
//! takes it, from a sample of a run that goes on or from a line of a past run's file, so a past run
//! reduces to what its live run showed. Each logical CPU's last clock and load, which only the
//! end of a run shows, go into the journal once a step ([`Latest`]).

use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

use machine::{
    Reading, derived,
    derived::Pair,
    load::{self, Ticks},
    sampler::Sample,
    sensors::{ChannelKind, Resolution, SensorId},
};

use super::{PowerSource, RunSensors};
use crate::test::CoreRef;

/// The run's own sensors, decided at its start (rule 4): read by identity alone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OwnSensors {
    /// Its pins but the derived power, and its measured power: a sample where one does not name
    /// exactly one channel with a value has none of it.
    pub unique: Vec<SensorId>,
    /// The pins, the derived power left out: the graph may draw them.
    pub pinned: Vec<SensorId>,
    /// The derived pair, when the run's power is derived.
    pub pair: Option<Pair>,
}

impl OwnSensors {
    /// The own sensors of a run whose sensors are `sensors`.
    #[must_use]
    pub fn of(sensors: &RunSensors) -> Self {
        let derived = derived::sensor_id();
        let pinned: Vec<SensorId> = sensors
            .pinned
            .iter()
            .filter(|id| **id != derived)
            .cloned()
            .collect();
        let mut unique = pinned.clone();
        let mut pair = None;
        match &sensors.power {
            PowerSource::Measured(id) => {
                if !unique.contains(id) {
                    unique.push(id.clone());
                }
            }
            PowerSource::Derived(derived) => pair = Some(derived.clone()),
            PowerSource::NotMeasured(_) => {}
        }
        Self {
            unique,
            pinned,
            pair,
        }
    }
}

/// The clocks of a sample, in kHz, over the logical CPUs that have one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Clock {
    /// The mean.
    pub mean: Option<u64>,
    /// The highest.
    pub highest: Option<u64>,
    /// The mean of the performance cores, on a processor with two kinds.
    pub performance: Option<u64>,
    /// The mean of the efficiency cores, likewise.
    pub efficiency: Option<u64>,
}

/// The throttling the processor counted during a run, from its first reading: summed over its
/// cores.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Throttled {
    /// The throttle events.
    pub events: u64,
    /// The time throttled.
    pub time: Duration,
}

/// What the window keeps of one sample.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    /// Each channel with an identity and a value that is not one of the run's own sensors, in
    /// the sample's order: its kind, its identity and its value.
    pub channels: Vec<(ChannelKind, SensorId, i64)>,
    /// Each own sensor, in [`OwnSensors::unique`]'s order: its kind and its value while it names
    /// exactly one channel with a value.
    pub own: Vec<(SensorId, Option<(ChannelKind, i64)>)>,
    /// The derived power, in microwatts, of a run whose power is derived, while it has a value.
    pub derived: Option<i64>,
    /// The clocks; none when no CPU has one.
    pub clock: Clock,
    /// The throttling so far, once the counters were read.
    pub throttled: Option<Throttled>,
}

/// What a logical CPU last showed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CpuLatest {
    /// Its clock, in kHz.
    pub clock_khz: Option<u64>,
    /// Its utilisation over the last sample, from 0 to 1.
    pub load: Option<f64>,
}

/// Each logical CPU's last clock and load, the journal's line at the end of each step.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Latest {
    /// On the run's clock.
    pub at: Duration,
    /// Each logical CPU, in ascending order.
    pub cpus: Vec<LatestCpu>,
}

/// What a logical CPU last showed, in [`Latest`]. A list, not a map: a journal line is read
/// through a buffer that would see a map's numbers as text.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LatestCpu {
    /// The logical CPU.
    pub cpu: u32,
    /// Its clock, in kHz.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock_khz: Option<u64>,
    /// Its utilisation over the last sample, from 0 to 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load: Option<f64>,
}

impl Latest {
    /// The line of `cpus` at `at`.
    #[must_use]
    pub fn of(at: Duration, cpus: &BTreeMap<u32, CpuLatest>) -> Self {
        Self {
            at,
            cpus: cpus
                .iter()
                .map(|(cpu, latest)| LatestCpu {
                    cpu: *cpu,
                    clock_khz: latest.clock_khz,
                    load: latest.load,
                })
                .collect(),
        }
    }

    /// Each CPU's values, by CPU.
    #[must_use]
    pub fn by_cpu(&self) -> BTreeMap<u32, CpuLatest> {
        self.cpus
            .iter()
            .map(|cpu| {
                (
                    cpu.cpu,
                    CpuLatest {
                        clock_khz: cpu.clock_khz,
                        load: cpu.load,
                    },
                )
            })
            .collect()
    }
}

/// Turns the samples of a run into [`Row`]s, keeping what one row needs of the ones before: each
/// CPU's last ticks, each core's first throttle counts, and each CPU's last clock and load.
#[derive(Clone, Debug, Default)]
pub struct SampleReader {
    own: OwnSensors,
    efficiency: BTreeSet<u32>,
    cores: BTreeMap<u32, CoreRef>,
    times: BTreeMap<u32, Ticks>,
    /// Each core's throttle count and time in ms at the first sample that read it, by the core's
    /// first logical CPU.
    throttle_base: BTreeMap<u32, (u64, u64)>,
    throttled: Option<Throttled>,
    cpus: BTreeMap<u32, CpuLatest>,
}

impl SampleReader {
    /// The reader of a run whose own sensors are `own`, on a processor whose efficiency cores are
    /// the logical CPUs `efficiency` (none on a processor with one kind) and whose logical CPUs
    /// belong to the cores `cores`.
    #[must_use]
    pub fn new(own: OwnSensors, efficiency: BTreeSet<u32>, cores: BTreeMap<u32, CoreRef>) -> Self {
        Self {
            own,
            efficiency,
            cores,
            ..Self::default()
        }
    }

    /// The same, with the run's own sensors `own`.
    #[must_use]
    pub fn with_own(mut self, own: OwnSensors) -> Self {
        self.own = own;
        self
    }

    /// The same, on a processor whose efficiency cores are the logical CPUs `efficiency`.
    #[must_use]
    pub fn with_efficiency(mut self, efficiency: BTreeSet<u32>) -> Self {
        self.efficiency = efficiency;
        self
    }

    /// The run's own sensors.
    #[must_use]
    pub const fn own(&self) -> &OwnSensors {
        &self.own
    }

    /// Each logical CPU's last clock and load.
    #[must_use]
    pub const fn latest(&self) -> &BTreeMap<u32, CpuLatest> {
        &self.cpus
    }

    /// What the window keeps of `sample`.
    pub fn read(&mut self, sample: &Sample) -> Row {
        let sensors = sample.sensors.value();
        let mut channels = Vec::new();
        if let Some(Reading::Value(devices)) = sensors.map(|sensors| &sensors.devices) {
            for device in devices {
                let Reading::Value(device_channels) = &device.channels else {
                    continue;
                };
                for channel in device_channels {
                    if let (Some(id), Reading::Value(value)) = (&channel.id, &channel.value)
                        && !self.own.unique.contains(id)
                    {
                        channels.push((channel.kind, id.clone(), *value));
                    }
                }
            }
        }
        let own = self
            .own
            .unique
            .iter()
            .map(|id| {
                let value = match sensors.map(|sensors| sensors.resolve(id)) {
                    Some(Resolution::Unique(channel)) => {
                        channel.value.value().map(|value| (channel.kind, *value))
                    }
                    Some(Resolution::Ambiguous | Resolution::Missing) | None => None,
                };
                (id.clone(), value)
            })
            .collect();
        let derived = self.own.pair.as_ref().and_then(|pair| {
            sensors.and_then(|sensors| match derived::value(sensors, pair) {
                Reading::Value(microwatts) => Some(microwatts),
                Reading::NoValue(_) => None,
            })
        });
        let clock = self.clocks(sample);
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
                let now = Ticks::from(times);
                let utilisation = self
                    .times
                    .insert(*cpu, now)
                    .and_then(|before| load::utilisation_of(before, now));
                self.cpus.entry(*cpu).or_default().load = utilisation;
            }
        }
        Row {
            channels,
            own,
            derived,
            clock,
            throttled: self.throttled,
        }
    }

    /// The clocks of `sample`, each CPU's kept as its last.
    fn clocks(&mut self, sample: &Sample) -> Clock {
        let Reading::Value(clocks) = &sample.clocks else {
            return Clock::default();
        };
        let Reading::Value(cpus) = &clocks.cpus else {
            return Clock::default();
        };
        let mut sum: u64 = 0;
        let mut count: u64 = 0;
        let mut highest: Option<u64> = None;
        // The sum and the count of the performance cores, then of the efficiency cores.
        let mut kinds = [(0_u64, 0_u64); 2];
        for clock in cpus {
            let khz = clock.current.value().map(|current| current.khz);
            self.cpus.entry(clock.id).or_default().clock_khz = khz;
            if let Some(khz) = khz {
                sum = sum.saturating_add(khz);
                count += 1;
                highest = Some(highest.map_or(khz, |highest| highest.max(khz)));
                let kind = &mut kinds[usize::from(self.efficiency.contains(&clock.id))];
                kind.0 = kind.0.saturating_add(khz);
                kind.1 += 1;
            }
        }
        let two_kinds = !self.efficiency.is_empty();
        Clock {
            mean: sum.checked_div(count),
            highest,
            performance: kinds[0].0.checked_div(kinds[0].1).filter(|_| two_kinds),
            efficiency: kinds[1].0.checked_div(kinds[1].1).filter(|_| two_kinds),
        }
    }

    /// Takes the throttle counters of a sample: each core counted once, by its first logical CPU.
    fn throttle(&mut self, throttle: &BTreeMap<u32, Reading<machine::counters::Throttle>>) {
        let mut firsts: BTreeMap<CoreRef, u32> = BTreeMap::new();
        for cpu in throttle.keys() {
            let core = self.cores.get(cpu).copied().unwrap_or(CoreRef {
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
}
