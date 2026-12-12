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

//! The hwmon sensors: every device and channel, with label, value and limits.
//!
//! A sensor's identity is its driver, the path of its device below `/sys/devices` and its channel
//! (`temp1`), never the `hwmonN` number, which changes between boots. Values and limits are checked
//! for plausibility by kind, with ranges that hold for any machine, not by model: an implausible
//! value is no value, and an implausible limit is kept, marked as discarded with its reason.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{
    reading::{Reading, Reason, read_attribute, read_string},
    root::Root,
};

const HWMON: &str = "/sys/class/hwmon";

/// Every hwmon device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sensors {
    /// The devices, in the order of their `hwmonN` names.
    pub devices: Reading<Vec<SensorDevice>>,
}

/// One hwmon device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SensorDevice {
    /// Its `hwmonN` name, for this boot only.
    pub hwmon: String,
    /// `name`: the driver, `k10temp`, `coretemp`, `nvme`.
    pub driver: Reading<String>,
    /// The device below `/sys/devices` it belongs to: where its `device` link leads, else the
    /// directory above `hwmon/hwmonN`.
    pub device: Reading<String>,
    /// Its channels, by kind and number; no value when its directory cannot be listed.
    pub channels: Reading<Vec<Channel>>,
}

/// What a channel measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    /// `tempN`, in millidegrees Celsius.
    Temperature,
    /// `fanN`, in revolutions per minute.
    Fan,
    /// `inN`, in millivolts.
    Voltage,
    /// `currN`, in milliamperes.
    Current,
    /// `powerN`, in microwatts.
    Power,
}

/// The stable identity of a sensor.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SensorId {
    /// The driver.
    pub driver: String,
    /// The device path below `/sys/devices`.
    pub device: String,
    /// The channel: `temp1`, `fan2`.
    pub channel: String,
}

/// One channel of a device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Channel {
    /// Its identity, when the driver and the device are known.
    pub id: Option<SensorId>,
    /// What it measures.
    pub kind: ChannelKind,
    /// Its number, `N` in `tempN`.
    pub index: u32,
    /// `_label`: `Tctl`, `Package id 0`.
    pub label: Reading<String>,
    /// `_input` (for power, `_average` where there is no `_input`), in the unit of the kind; no
    /// value when it is implausible for the kind.
    pub value: Reading<i64>,
    /// The limits the driver gives.
    pub limits: Vec<Limit>,
}

/// Which limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitKind {
    /// `_lcrit`: critical low.
    LowCritical,
    /// `_min`.
    Min,
    /// `_max`.
    Max,
    /// `_crit`: critical high.
    Critical,
}

impl LimitKind {
    const ALL: [Self; 4] = [Self::LowCritical, Self::Min, Self::Max, Self::Critical];

    const fn suffix(self) -> &'static str {
        match self {
            Self::LowCritical => "lcrit",
            Self::Min => "min",
            Self::Max => "max",
            Self::Critical => "crit",
        }
    }

    const fn is_upper(self) -> bool {
        matches!(self, Self::Max | Self::Critical)
    }
}

/// A limit of a channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limit {
    /// Which limit.
    pub kind: LimitKind,
    /// Its value, in the unit of the channel.
    pub value: Reading<i64>,
    /// Why it does not count, if it does not.
    pub discarded: Option<Discard>,
}

/// Why a limit does not count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Discard {
    /// Outside what is plausible for a limit of its kind.
    Implausible,
}

/// The plausible range of a value and of the limits of a kind, in its unit.
struct Plausible {
    value: (i64, i64),
    upper_limit: (i64, i64),
    lower_limit: (i64, i64),
}

const fn plausible(kind: ChannelKind) -> Plausible {
    match kind {
        // Values from -40 °C (a cold start outdoors) to 150 °C (beyond what silicon survives;
        // firmware placeholders are 255 °C or -128 °C). An upper limit below 30 °C would throttle at
        // room temperature; a lower limit above 40 °C would alarm at room temperature.
        ChannelKind::Temperature => Plausible {
            value: (-40_000, 150_000),
            upper_limit: (30_000, 150_000),
            lower_limit: (-60_000, 40_000),
        },
        // Fans spin from 0 to some 30 000 RPM (server blowers); 65535 is the 16-bit placeholder.
        ChannelKind::Fan => Plausible {
            value: (0, 30_000),
            upper_limit: (1, 30_000),
            lower_limit: (0, 30_000),
        },
        // Board and battery voltages: up to 60 V (a 48 V input with headroom), either sign, since
        // the shunt voltage of a current monitor (`ina2xx`, `ina3221`) is negative when the current
        // flows back.
        ChannelKind::Voltage => Plausible {
            value: (-60_000, 60_000),
            upper_limit: (-60_000, 60_000),
            lower_limit: (-60_000, 60_000),
        },
        // Up to 1000 A: a processor's regulator delivers a few hundred.
        ChannelKind::Current => Plausible {
            value: (-1_000_000, 1_000_000),
            upper_limit: (1, 1_000_000),
            lower_limit: (-1_000_000, 1_000_000),
        },
        // Up to 5 kW: more than any desktop or server power supply.
        ChannelKind::Power => Plausible {
            value: (0, 5_000_000_000),
            upper_limit: (1, 5_000_000_000),
            lower_limit: (0, 5_000_000_000),
        },
    }
}

const fn within(value: i64, (low, high): (i64, i64)) -> bool {
    low <= value && value <= high
}

impl Sensors {
    /// Reads every hwmon device through `root`.
    #[must_use]
    pub fn read(root: &Root) -> Self {
        let devices = match root.read_dir(HWMON) {
            Ok(mut names) => {
                names.sort_by_key(|name| hwmon_number(name));
                Reading::Value(
                    names
                        .into_iter()
                        .map(|name| SensorDevice::read(root, name))
                        .collect(),
                )
            }
            Err(failure) => Reading::NoValue(failure.into()),
        };
        Self { devices }
    }

    /// Every channel with its identity, by identity. Two hwmon devices of one driver under one
    /// device (a driver that registers several) give the same identities; their channels are kept
    /// apart, in the order of their `hwmonN` numbers, rather than one replacing the other.
    #[must_use]
    pub fn by_id(&self) -> BTreeMap<&SensorId, Vec<&Channel>> {
        let Reading::Value(devices) = &self.devices else {
            return BTreeMap::new();
        };
        devices
            .iter()
            .filter_map(|device| device.channels.value())
            .flatten()
            .filter_map(|channel| channel.id.as_ref().map(|id| (id, channel)))
            .fold(BTreeMap::new(), |mut channels, (id, channel)| {
                channels.entry(id).or_insert_with(Vec::new).push(channel);
                channels
            })
    }
}

impl Sensors {
    /// What `id` names on this machine. Whatever acts on one sensor (a setting, a derived value,
    /// a pinned column) acts only on an identity that resolves to exactly one channel, and never
    /// picks one of several by `hwmonN` order.
    #[must_use]
    pub fn resolve(&self, id: &SensorId) -> Resolution<'_> {
        let Reading::Value(devices) = &self.devices else {
            return Resolution::Missing;
        };
        let mut found = devices
            .iter()
            .filter_map(|device| device.channels.value())
            .flatten()
            .filter(|channel| channel.id.as_ref() == Some(id));
        match (found.next(), found.next()) {
            (None, _) => Resolution::Missing,
            (Some(channel), None) => Resolution::Unique(channel),
            (Some(_), Some(_)) => Resolution::Ambiguous,
        }
    }
}

/// What a [`SensorId`] names on a machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolution<'s> {
    /// No channel has it: the sensor is missing for now (a module unplugged, a driver not loaded).
    Missing,
    /// Exactly one channel has it.
    Unique(&'s Channel),
    /// Several channels have it: two hwmon devices under one parent share their identities.
    Ambiguous,
}

/// `N` of `hwmonN`, so that `hwmon10` sorts after `hwmon9`.
fn hwmon_number(name: &str) -> Option<u32> {
    name.strip_prefix("hwmon")?.parse().ok()
}

impl SensorDevice {
    fn read(root: &Root, hwmon: String) -> Self {
        let dir = format!("{HWMON}/{hwmon}");
        let driver = read_string(root, &format!("{dir}/name"));
        let device = device_path(root, &dir);
        let channels = match root.read_dir(&dir) {
            Ok(files) => {
                let mut channels: Vec<(ChannelKind, u32)> =
                    files.iter().filter_map(|file| channel_of(file)).collect();
                channels.sort_unstable();
                channels.dedup();
                Reading::Value(
                    channels
                        .into_iter()
                        .map(|(kind, index)| {
                            let id = match (&driver, &device) {
                                (Reading::Value(driver), Reading::Value(device)) => {
                                    Some(SensorId {
                                        driver: driver.clone(),
                                        device: device.clone(),
                                        channel: format!("{}{index}", prefix(kind)),
                                    })
                                }
                                _ => None,
                            };
                            Channel::read(root, &dir, &files, kind, index, id)
                        })
                        .collect(),
                )
            }
            Err(failure) => Reading::NoValue(failure.into()),
        };
        Self {
            hwmon,
            driver,
            device,
            channels,
        }
    }
}

/// Where the `device` link of the hwmon directory `dir` leads; without one, the directory above
/// `hwmon/hwmonN` of its real path.
fn device_path(root: &Root, dir: &str) -> Reading<String> {
    let link = format!("{dir}/device");
    if root.read_link(&link).is_ok() {
        return root.real_path(&link).into();
    }
    let real = match root.real_path(dir) {
        Ok(real) => real,
        Err(failure) => return Reading::NoValue(failure.into()),
    };
    let parent = real
        .rsplit_once('/')
        .map_or(real.as_str(), |(parent, _)| parent);
    Reading::Value(parent.strip_suffix("/hwmon").unwrap_or(parent).to_owned())
}

impl ChannelKind {
    /// The kind of the channel named `channel` (`temp1`, `in0`); none for a name of no kind.
    #[must_use]
    pub fn of_channel(channel: &str) -> Option<Self> {
        let prefix = channel.trim_end_matches(|character: char| character.is_ascii_digit());
        if prefix.len() == channel.len() {
            return None;
        }
        [
            Self::Temperature,
            Self::Fan,
            Self::Voltage,
            Self::Current,
            Self::Power,
        ]
        .into_iter()
        .find(|kind| self::prefix(*kind) == prefix)
    }
}

const fn prefix(kind: ChannelKind) -> &'static str {
    match kind {
        ChannelKind::Temperature => "temp",
        ChannelKind::Fan => "fan",
        ChannelKind::Voltage => "in",
        ChannelKind::Current => "curr",
        ChannelKind::Power => "power",
    }
}

/// The channel an attribute file belongs to: `temp1_input` is temperature 1.
fn channel_of(file: &str) -> Option<(ChannelKind, u32)> {
    let (channel, _attribute) = file.split_once('_')?;
    let digits = channel.find(|char: char| char.is_ascii_digit())?;
    let (name, number) = channel.split_at(digits);
    let kind = match name {
        "temp" => ChannelKind::Temperature,
        "fan" => ChannelKind::Fan,
        "in" => ChannelKind::Voltage,
        "curr" => ChannelKind::Current,
        "power" => ChannelKind::Power,
        _ => return None,
    };
    Some((kind, number.parse().ok()?))
}

impl Channel {
    /// The name of its input files, `temp1`, `in0`.
    #[must_use]
    pub fn input_name(&self) -> String {
        format!("{}{}", prefix(self.kind), self.index)
    }

    /// The name the driver gives it: its label, else its input name.
    #[must_use]
    pub fn driver_name(&self) -> String {
        self.label
            .value()
            .map_or_else(|| self.input_name(), Clone::clone)
    }

    fn read(
        root: &Root,
        dir: &str,
        files: &[String],
        kind: ChannelKind,
        index: u32,
        id: Option<SensorId>,
    ) -> Self {
        let base = format!("{}{index}", prefix(kind));
        let path = |attribute: &str| format!("{dir}/{base}_{attribute}");
        let has = |attribute: &str| files.contains(&format!("{base}_{attribute}"));
        let range = plausible(kind);
        let value_file = if kind == ChannelKind::Power && !has("input") && has("average") {
            "average"
        } else {
            "input"
        };
        let value = match read_attribute::<i64>(root, &path(value_file)) {
            Reading::Value(value) if !within(value, range.value) => {
                Reading::NoValue(Reason::Implausible)
            }
            reading @ (Reading::Value(_) | Reading::NoValue(_)) => reading,
        };
        let limits = LimitKind::ALL
            .into_iter()
            .filter(|limit| has(limit.suffix()))
            .map(|limit| {
                let reading = read_attribute::<i64>(root, &path(limit.suffix()));
                let discarded = match reading {
                    Reading::Value(limit_value) => discard(kind, limit, limit_value),
                    Reading::NoValue(_) => None,
                };
                Limit {
                    kind: limit,
                    value: reading,
                    discarded,
                }
            })
            .collect();
        Self {
            id,
            kind,
            index,
            label: if has("label") {
                read_string(root, &path("label"))
            } else {
                Reading::NoValue(Reason::NoSuchFile)
            },
            value,
            limits,
        }
    }
}

/// Why the limit `limit` of `value` on a channel of `kind` does not count: only its plausibility
/// for the kind, never the current reading, since a value at or past its limit is the alarm the
/// limit exists for.
#[must_use]
pub fn discard(kind: ChannelKind, limit: LimitKind, value: i64) -> Option<Discard> {
    let range = plausible(kind);
    let plausible_range = if limit.is_upper() {
        range.upper_limit
    } else {
        range.lower_limit
    };
    (!within(value, plausible_range)).then_some(Discard::Implausible)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_channel_of_an_attribute() {
        assert_eq!(
            channel_of("temp1_input"),
            Some((ChannelKind::Temperature, 1))
        );
        assert_eq!(channel_of("in10_max"), Some((ChannelKind::Voltage, 10)));
        assert_eq!(channel_of("power1_average"), Some((ChannelKind::Power, 1)));
        assert_eq!(channel_of("fan2_label"), Some((ChannelKind::Fan, 2)));
        assert_eq!(channel_of("name"), None);
        assert_eq!(channel_of("pwm1_enable"), None);
        assert_eq!(channel_of("temp_input"), None);
    }

    #[test]
    fn discards_implausible_limits() {
        let temperature = ChannelKind::Temperature;
        assert_eq!(discard(temperature, LimitKind::Critical, 100_000), None);
        assert_eq!(
            discard(temperature, LimitKind::Critical, 255_000),
            Some(Discard::Implausible)
        );
        assert_eq!(
            discard(temperature, LimitKind::Max, 0),
            Some(Discard::Implausible)
        );
        assert_eq!(discard(temperature, LimitKind::Min, -5_000), None);
        assert_eq!(
            discard(temperature, LimitKind::Min, -273_150),
            Some(Discard::Implausible)
        );
        assert_eq!(
            discard(ChannelKind::Fan, LimitKind::Max, 65_535),
            Some(Discard::Implausible)
        );
        assert_eq!(discard(ChannelKind::Fan, LimitKind::Min, 300), None);
    }
}
