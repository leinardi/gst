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

//! Safety stops and the warnings before a start (docs/architecture.md, "Safety stops and
//! warnings"): pure functions over samples and the run's settings. The supervisor checks every
//! sample of a run with a [`Watch`], while it prepares as while it runs; the window asks
//! [`warnings`] before a start.

use machine::{
    load::{CpuTimes, utilisation},
    memory::MemInfo,
    power::Power,
    sampler::Sample,
    sensors::{ChannelKind, LimitKind, SensorId, Sensors},
};

use crate::{plan, supervisor::SafetyStop};

/// Other programs make the processor busy above this share of all logical CPUs.
pub const BUSY_SHARE: f64 = 0.25;

/// The temperature stop of Preferences (ui.md, "Safety and Errors").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TemperaturePreference {
    /// The switch.
    pub enabled: bool,
    /// The user's value, in millidegrees Celsius; none until the user sets one.
    pub user_limit: Option<i64>,
}

/// Where the limit in force comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitSource {
    /// "its own reported limit".
    Reported,
    /// "the limit set in Preferences".
    User,
}

/// The stop temperature in force for a run (rule 4: it is stored with the run).
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Limit {
    /// In millidegrees Celsius.
    pub millidegrees: i64,
    /// Where it comes from.
    pub source: LimitSource,
}

/// The limit in force: none when the preference is off, else the user's value when set, else
/// the processor's reported limit (ui.md, "Safety stops").
#[must_use]
pub fn limit_in_force(preference: TemperaturePreference, reported: Option<i64>) -> Option<Limit> {
    if !preference.enabled {
        return None;
    }
    preference
        .user_limit
        .map(|millidegrees| Limit {
            millidegrees,
            source: LimitSource::User,
        })
        .or_else(|| {
            reported.map(|millidegrees| Limit {
                millidegrees,
                source: LimitSource::Reported,
            })
        })
}

/// The processor's reported limit: the lowest plausible `crit` of its temperature sensors, else
/// the lowest plausible `max`; none when it reports neither (AMD's `k10temp`).
#[must_use]
pub fn reported_limit(sensors: &Sensors, processor: &[SensorId]) -> Option<i64> {
    let by_id = sensors.by_id();
    let limits = |kind: LimitKind| {
        processor
            .iter()
            .filter_map(|id| by_id.get(id))
            .flatten()
            .filter(|channel| channel.kind == ChannelKind::Temperature)
            .flat_map(|channel| &channel.limits)
            .filter(|limit| limit.kind == kind && limit.discarded.is_none())
            .filter_map(|limit| limit.value.value().copied())
            .min()
    };
    limits(LimitKind::Critical).or_else(|| limits(LimitKind::Max))
}

/// The labels of a package temperature, by preference: Intel's `coretemp` package, AMD's `Tdie`
/// (without the offset some Ryzen add to `Tctl`), AMD's `Tctl`.
pub const PACKAGE_LABELS: [&str; 3] = ["Package id", "Tdie", "Tctl"];

/// The package temperature, in millidegrees Celsius: the hottest channel of the processor's
/// sensors labelled as a package (several on a machine with several packages), else the hottest
/// of them all.
#[must_use]
pub fn package_temperature(sensors: &Sensors, processor: &[SensorId]) -> Option<i64> {
    let by_id = sensors.by_id();
    let channels: Vec<_> = processor
        .iter()
        .filter_map(|id| by_id.get(id))
        .flatten()
        .filter(|channel| channel.kind == ChannelKind::Temperature)
        .collect();
    let hottest = |label: Option<&str>| {
        channels
            .iter()
            .filter(|channel| {
                label.is_none_or(|label| {
                    channel
                        .label
                        .value()
                        .is_some_and(|name| name.starts_with(label))
                })
            })
            .filter_map(|channel| channel.value.value().copied())
            .max()
    };
    PACKAGE_LABELS
        .iter()
        .find_map(|label| hottest(Some(label)))
        .or_else(|| hottest(None))
}

/// The package sensors among the processor's temperature identities `processor`: those labelled
/// with the first of [`PACKAGE_LABELS`] that any has, else all of them.
#[must_use]
pub fn package_sensors<'s>(sensors: &'s Sensors, processor: &[SensorId]) -> Vec<&'s SensorId> {
    let by_id = sensors.by_id();
    let channels: Vec<_> = processor
        .iter()
        .filter_map(|id| by_id.get_key_value(id))
        .flat_map(|(id, channels)| channels.iter().map(move |channel| (*id, *channel)))
        .filter(|(_, channel)| channel.kind == ChannelKind::Temperature)
        .collect();
    let labelled = |wanted: &str| -> Vec<&'s SensorId> {
        let mut ids: Vec<&'s SensorId> = channels
            .iter()
            .filter(|(_, channel)| {
                channel
                    .label
                    .value()
                    .is_some_and(|label| label.starts_with(wanted))
            })
            .map(|(id, _)| *id)
            .collect();
        ids.dedup();
        ids
    };
    PACKAGE_LABELS
        .iter()
        .map(|wanted| labelled(wanted))
        .find(|ids| !ids.is_empty())
        .unwrap_or_else(|| {
            let mut ids: Vec<&'s SensorId> = channels.iter().map(|(id, _)| *id).collect();
            ids.dedup();
            ids
        })
}

/// Whether a laptop runs on battery: none on a machine without a system battery, or when nothing
/// says. With a mains supply whose `online` can be read, on battery when none is online; else
/// when a battery discharges. An unreadable value is unknown, never "offline".
#[must_use]
pub fn on_battery(power: &Power) -> Option<bool> {
    let supplies = power.supplies.value()?;
    let kind = |supply: &&machine::power::PowerSupply, wanted: &str| {
        supply.kind.value().is_some_and(|kind| kind == wanted)
    };
    let batteries: Vec<_> = supplies
        .iter()
        .filter(|supply| supply.is_system_battery())
        .collect();
    if batteries.is_empty() {
        return None;
    }
    let mains: Vec<bool> = supplies
        .iter()
        .filter(|supply| kind(supply, "Mains"))
        .filter_map(|supply| supply.online.value().copied())
        .collect();
    if !mains.is_empty() {
        return Some(!mains.contains(&true));
    }
    let statuses: Vec<&String> = batteries
        .iter()
        .filter_map(|battery| battery.status.value())
        .collect();
    (!statuses.is_empty()).then(|| statuses.iter().any(|status| *status == "Discharging"))
}

/// What a run's safety checks act on: settled before the start and stored with the run.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Safety {
    /// The stop temperature in force.
    pub limit: Option<Limit>,
    /// "Stop When Switched to Battery".
    pub stop_on_battery: bool,
    /// The processor's temperature sensors.
    pub temperatures: Vec<SensorId>,
}

/// What a sample asks of a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Stop it, aborted.
    Stop(SafetyStop),
    /// A laptop switched to battery with the preference off: an event, the run goes on.
    SwitchedToBattery,
}

/// The checks of a run, sample after sample; it remembers whether the laptop was on battery.
#[derive(Clone, Debug, Default)]
pub struct Watch {
    on_battery: Option<bool>,
}

impl Watch {
    /// A watch that has seen no sample.
    #[must_use]
    pub const fn new() -> Self {
        Self { on_battery: None }
    }

    /// Checks one sample: a temperature at or above the limit in force stops the run; a switch
    /// from mains to battery stops it with the preference on, and is an event with it off.
    pub fn check(&mut self, safety: &Safety, sample: &Sample) -> Option<Action> {
        let battery = sample.power.value().and_then(on_battery);
        let switched = self.on_battery == Some(false) && battery == Some(true);
        if battery.is_some() {
            self.on_battery = battery;
        }
        if let Some(limit) = safety.limit
            && let Some(reached) = sample
                .sensors
                .value()
                .and_then(|sensors| package_temperature(sensors, &safety.temperatures))
            && reached >= limit.millidegrees
        {
            return Some(Action::Stop(SafetyStop::Temperature { reached, limit }));
        }
        if switched {
            return Some(if safety.stop_on_battery {
                Action::Stop(SafetyStop::Battery)
            } else {
                Action::SwitchedToBattery
            });
        }
        None
    }
}

/// A condition that may spoil a result (ui.md, "Warnings before a start"), in the order shown.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Warning {
    /// "Power Saver mode is on".
    PowerSaver,
    /// "The laptop runs on battery".
    OnBattery,
    /// "Something else is using the processor": the share of all logical CPUs other programs use.
    Busy {
        /// From 0 to 1.
        share: f64,
    },
    /// "Little memory is free".
    LittleMemory {
        /// `MemAvailable`, in bytes.
        free: u64,
        /// `MemTotal`, in bytes.
        total: u64,
    },
    /// "A test is already running".
    AlreadyRunning,
}

/// What the warnings are decided from, gathered by the caller.
#[derive(Clone, Debug, Default)]
pub struct Conditions {
    /// The power profile is Power Saver (power-profiles-daemon, read by the application).
    pub power_saver: bool,
    /// The power supplies.
    pub power: Option<Power>,
    /// The processor's times at the start and at the end of the last samples (10 s of them).
    pub load: Option<(CpuTimes, CpuTimes)>,
    /// The memory.
    pub memory: Option<MemInfo>,
    /// The test, or an available step of the sequence, is Memory or Processor and Memory.
    pub tests_memory: bool,
    /// Another run holds the active-run lock.
    pub running: bool,
}

/// The warnings that apply, in the order ui.md lists them. While a run holds the lock, the load and
/// the free memory are that run's own: neither warns of other programs or of little memory then.
#[must_use]
pub fn warnings(conditions: &Conditions) -> Vec<Warning> {
    let mut warnings = Vec::new();
    if conditions.power_saver {
        warnings.push(Warning::PowerSaver);
    }
    if conditions.power.as_ref().and_then(on_battery) == Some(true) {
        warnings.push(Warning::OnBattery);
    }
    if !conditions.running
        && let Some(share) = conditions
            .load
            .as_ref()
            .and_then(|(before, after)| utilisation(before, after))
        && share > BUSY_SHARE
    {
        warnings.push(Warning::Busy { share });
    }
    if conditions.tests_memory
        && !conditions.running
        && let Some(info) = &conditions.memory
        && let Some(free) = info.available_bytes
        && little_memory(info)
    {
        warnings.push(Warning::LittleMemory {
            free,
            total: info.total_bytes,
        });
    }
    if conditions.running {
        warnings.push(Warning::AlreadyRunning);
    }
    warnings
}

/// Little memory: the memory test's default size would be below a quarter of all memory; never
/// without `MemAvailable`, which says nothing about it.
#[must_use]
pub fn little_memory(info: &MemInfo) -> bool {
    plan::memory_sizes(info, 0).is_some_and(|(default, _)| default < info.total_bytes / 4)
}
