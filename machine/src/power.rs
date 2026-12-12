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

//! The power source (`power_supply`) and the configured power limits (`powercap`).

use serde::{Deserialize, Serialize};

use crate::{
    reading::{Reading, Reason, read_attribute, read_string},
    root::Root,
};

const POWER_SUPPLY: &str = "/sys/class/power_supply";
const POWERCAP: &str = "/sys/class/powercap";

/// The power source and the power limits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Power {
    /// Every power supply: mains, batteries, USB and the batteries of devices.
    pub supplies: Reading<Vec<PowerSupply>>,
    /// Every powercap zone (RAPL) with its limits.
    pub zones: Reading<Vec<PowerZone>>,
}

/// A power supply, as the kernel reports it; no value is derived from the others.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerSupply {
    /// Its name: `AC`, `BAT0`.
    pub name: String,
    /// `type`: `Mains`, `Battery`, `USB`.
    pub kind: Reading<String>,
    /// `scope`: `Device` for the battery of a peripheral.
    pub scope: Reading<String>,
    /// `online`: whether a mains supply is connected.
    pub online: Reading<bool>,
    /// `status` of a battery: `Charging`, `Discharging`, `Full`.
    pub status: Reading<String>,
    /// `current_now`, in µA.
    pub current_ua: Reading<i64>,
    /// `voltage_now`, in µV.
    pub voltage_uv: Reading<i64>,
    /// `power_now`, in µW, where the supply reports it.
    pub power_uw: Reading<i64>,
    /// `capacity` of a battery, in percent.
    ///
    /// Not serialised, nor is [`Self::path`]: the published snapshots of the captures are kept
    /// byte for byte as captured, and the records' snapshots need neither.
    #[serde(skip, default = "crate::reading::not_recorded")]
    pub capacity: Reading<u8>,
    /// Its directory below `/sys/devices`, links resolved: a hwmon device at or below it belongs
    /// to this supply.
    #[serde(skip, default = "crate::reading::not_recorded")]
    pub path: Reading<String>,
}

impl PowerSupply {
    /// Whether it is a battery (`type` `Battery`), the machine's or a device's.
    #[must_use]
    pub fn is_battery(&self) -> bool {
        self.kind.value().is_some_and(|kind| kind == "Battery")
    }

    /// Whether it is a battery of the machine, not of a device (`scope` `Device`).
    #[must_use]
    pub fn is_system_battery(&self) -> bool {
        self.is_battery() && self.scope.value().is_none_or(|scope| scope != "Device")
    }
}

/// A powercap zone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerZone {
    /// Its directory name: `intel-rapl:0`.
    pub id: String,
    /// `name`: `package-0`, `core`.
    pub name: Reading<String>,
    /// `enabled`.
    pub enabled: Reading<bool>,
    /// `energy_uj`, which only root may read.
    pub energy_uj: Reading<u64>,
    /// The constraints: long term, short term, peak.
    pub constraints: Reading<Vec<PowerConstraint>>,
}

/// One limit of a powercap zone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerConstraint {
    /// Its number, `N` in `constraint_N_*`.
    pub index: u32,
    /// `long_term`, `short_term`, `peak_power`.
    pub name: Reading<String>,
    /// The limit, in µW.
    pub limit_uw: Reading<u64>,
    /// The time window, in µs.
    pub window_us: Reading<u64>,
}

impl Power {
    /// Reads the power supplies and the powercap zones through `root`.
    #[must_use]
    pub fn read(root: &Root) -> Self {
        Self {
            supplies: list(root, POWER_SUPPLY).map(|names| {
                names
                    .into_iter()
                    .map(|name| PowerSupply::read(root, name))
                    .collect()
            }),
            zones: list(root, POWERCAP).map(|names| {
                names
                    .into_iter()
                    .filter(|name| is_zone(name))
                    .map(|id| PowerZone::read(root, id))
                    .collect()
            }),
        }
    }
}

/// Whether an entry of `/sys/class/powercap` is a zone (`intel-rapl:0`, `intel-rapl:0:1`), not the
/// control type that sits beside its zones (`intel-rapl`).
fn is_zone(name: &str) -> bool {
    name.split_once(':').is_some_and(|(kind, numbers)| {
        !kind.is_empty()
            && numbers.split(':').all(|number| {
                !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
            })
    })
}

fn list(root: &Root, dir: &str) -> Reading<Vec<String>> {
    root.read_dir(dir).into()
}

/// A sysfs boolean: `0` or `1`.
fn read_flag(root: &Root, path: &str) -> Reading<bool> {
    match read_attribute::<u8>(root, path) {
        Reading::Value(0) => Reading::Value(false),
        Reading::Value(1) => Reading::Value(true),
        Reading::Value(_) => Reading::NoValue(Reason::Malformed),
        Reading::NoValue(reason) => Reading::NoValue(reason),
    }
}

impl PowerSupply {
    fn read(root: &Root, name: String) -> Self {
        let dir = format!("{POWER_SUPPLY}/{name}");
        Self {
            kind: read_string(root, &format!("{dir}/type")),
            scope: read_string(root, &format!("{dir}/scope")),
            online: read_flag(root, &format!("{dir}/online")),
            status: read_string(root, &format!("{dir}/status")),
            current_ua: read_attribute(root, &format!("{dir}/current_now")),
            voltage_uv: read_attribute(root, &format!("{dir}/voltage_now")),
            power_uw: read_attribute(root, &format!("{dir}/power_now")),
            capacity: read_attribute(root, &format!("{dir}/capacity")),
            path: root.real_path(&dir).into(),
            name,
        }
    }
}

impl PowerZone {
    fn read(root: &Root, id: String) -> Self {
        let dir = format!("{POWERCAP}/{id}");
        let constraints = list(root, &dir).map(|files| {
            let mut indexes: Vec<u32> = files
                .iter()
                .filter_map(|file| {
                    file.strip_prefix("constraint_")?
                        .strip_suffix("_power_limit_uw")?
                        .parse()
                        .ok()
                })
                .collect();
            indexes.sort_unstable();
            indexes
                .into_iter()
                .map(|index| PowerConstraint {
                    index,
                    name: read_string(root, &format!("{dir}/constraint_{index}_name")),
                    limit_uw: read_attribute(
                        root,
                        &format!("{dir}/constraint_{index}_power_limit_uw"),
                    ),
                    window_us: read_attribute(
                        root,
                        &format!("{dir}/constraint_{index}_time_window_us"),
                    ),
                })
                .collect()
        });
        Self {
            name: read_string(root, &format!("{dir}/name")),
            enabled: read_flag(root, &format!("{dir}/enabled")),
            energy_uj: read_attribute(root, &format!("{dir}/energy_uj")),
            constraints,
            id,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_zones_from_the_control_type() {
        assert!(is_zone("intel-rapl:0"));
        assert!(is_zone("intel-rapl:0:1"));
        assert!(is_zone("intel-rapl-mmio:0"));
        assert!(!is_zone("intel-rapl"));
        assert!(!is_zone("intel-rapl:"));
        assert!(!is_zone("intel-rapl:x"));
        assert!(!is_zone(":0"));
    }
}
