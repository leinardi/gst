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

//! What the kernel counted: throttling, machine-check and thermal interrupts, memory errors.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{
    cpulist::CpuList,
    reading::{Reading, Reason, read_attribute, read_string},
    root::{Bound, Root},
};

const CPU_DIR: &str = "/sys/devices/system/cpu";
const INTERRUPTS: &str = "/proc/interrupts";
const EDAC: &str = "/sys/devices/system/edac/mc";
const MACHINE_CHECK: &str = "/sys/devices/system/machinecheck";

/// What the kernel counted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counters {
    /// Throttling by core and package (`thermal_throttle`, Intel), by online CPU; no value when the
    /// online CPUs are unknown.
    pub throttle: Reading<BTreeMap<u32, Reading<Throttle>>>,
    /// Interrupts of hardware events, summed over the CPUs.
    pub interrupts: Interrupts,
    /// The memory controllers of EDAC with their error counts.
    pub edac: Reading<Vec<MemoryController>>,
    /// The number of machine-check banks the kernel polls (`bank*` of the first `machinecheckN`).
    pub machine_check_banks: Reading<u32>,
}

/// The throttling counters of one logical CPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Throttle {
    /// How often its core was throttled.
    pub core_count: u64,
    /// How long its core was throttled, in ms.
    pub core_time_ms: Reading<u64>,
    /// How often its package was throttled.
    pub package_count: Reading<u64>,
    /// How long its package was throttled, in ms.
    pub package_time_ms: Reading<u64>,
}

/// Interrupts of hardware events, from `/proc/interrupts`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Interrupts {
    /// `MCE`: machine-check exceptions.
    pub machine_check: Reading<u64>,
    /// `THR`: thermal event interrupts.
    pub thermal: Reading<u64>,
    /// `DFR`: deferred error interrupts (AMD).
    pub deferred_error: Reading<u64>,
}

/// An EDAC memory controller.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryController {
    /// Its directory name, `mc0`.
    pub name: String,
    /// The driver, `mc_name`: `amd64_edac`, `ie31200`.
    pub driver: Reading<String>,
    /// Corrected errors.
    pub corrected: Reading<u64>,
    /// Uncorrected errors.
    pub uncorrected: Reading<u64>,
}

impl Counters {
    /// Reads the counters through `root`, the throttling of the CPUs in `cpus`.
    #[must_use]
    pub fn read(root: &Root, cpus: &Reading<CpuList>) -> Self {
        Self {
            throttle: cpus.as_ref().map(|cpus| {
                cpus.iter()
                    .map(|cpu| (cpu, read_throttle(root, cpu)))
                    .collect()
            }),
            interrupts: read_interrupts(root),
            edac: read_edac(root),
            machine_check_banks: read_banks(root),
        }
    }
}

fn read_throttle(root: &Root, cpu: u32) -> Reading<Throttle> {
    let dir = format!("{CPU_DIR}/cpu{cpu}/thermal_throttle");
    read_attribute(root, &format!("{dir}/core_throttle_count")).map(|core_count| Throttle {
        core_count,
        core_time_ms: read_attribute(root, &format!("{dir}/core_throttle_total_time_ms")),
        package_count: read_attribute(root, &format!("{dir}/package_throttle_count")),
        package_time_ms: read_attribute(root, &format!("{dir}/package_throttle_total_time_ms")),
    })
}

fn read_interrupts(root: &Root) -> Interrupts {
    let bound = root.per_cpu_bound(Bound::INTERRUPTS_BASE, Bound::INTERRUPTS_PER_CPU);
    let text = match root.read_text(INTERRUPTS, bound) {
        Ok(text) => text,
        Err(failure) => {
            let reason = Reading::NoValue(failure.into());
            return Interrupts {
                machine_check: reason,
                thermal: reason,
                deferred_error: reason,
            };
        }
    };
    Interrupts {
        machine_check: interrupt_row(&text, "MCE"),
        thermal: interrupt_row(&text, "THR"),
        deferred_error: interrupt_row(&text, "DFR"),
    }
}

/// The sum of the per-CPU counts of the row `name`: the numbers after `NAME:` up to the first word
/// that is not one (the description).
fn interrupt_row(text: &str, name: &str) -> Reading<u64> {
    let Some(rest) = text.lines().find_map(|line| {
        let (label, rest) = line.split_once(':')?;
        (label.trim() == name).then_some(rest)
    }) else {
        return Reading::NoValue(Reason::NotListed);
    };
    let mut sum: u64 = 0;
    let mut counts = 0;
    for word in rest.split_whitespace() {
        let Ok(count) = word.parse::<u64>() else {
            break;
        };
        sum = sum.saturating_add(count);
        counts += 1;
    }
    if counts == 0 {
        return Reading::NoValue(Reason::Malformed);
    }
    Reading::Value(sum)
}

fn read_edac(root: &Root) -> Reading<Vec<MemoryController>> {
    let names = match root.read_dir(EDAC) {
        Ok(names) => names,
        Err(failure) => return Reading::NoValue(failure.into()),
    };
    Reading::Value(
        names
            .into_iter()
            .filter(|name| {
                name.strip_prefix("mc")
                    .is_some_and(|number| number.bytes().all(|byte| byte.is_ascii_digit()))
            })
            .map(|name| {
                let dir = format!("{EDAC}/{name}");
                MemoryController {
                    driver: read_string(root, &format!("{dir}/mc_name")),
                    corrected: read_attribute(root, &format!("{dir}/ce_count")),
                    uncorrected: read_attribute(root, &format!("{dir}/ue_count")),
                    name,
                }
            })
            .collect(),
    )
}

fn read_banks(root: &Root) -> Reading<u32> {
    let devices = match root.read_dir(MACHINE_CHECK) {
        Ok(devices) => devices,
        Err(failure) => return Reading::NoValue(failure.into()),
    };
    let Some(first) = devices
        .iter()
        .filter_map(|name| name.strip_prefix("machinecheck")?.parse::<u32>().ok())
        .min()
    else {
        return Reading::NoValue(Reason::NotListed);
    };
    match root.read_dir(&format!("{MACHINE_CHECK}/machinecheck{first}")) {
        Ok(names) => {
            let banks = names.iter().filter(|name| name.starts_with("bank")).count();
            Reading::Value(u32::try_from(banks).unwrap_or(u32::MAX))
        }
        Err(failure) => Reading::NoValue(failure.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_an_interrupt_row() {
        let text = "           CPU0       CPU1\n  0:         44          0  IR-IO-APIC    2-edge      timer\n\
                    THR:          3          4   Thermal event interrupts\n\
                    MCE:          0          0   Machine check exceptions\n\
                    MCP:         40         40   Machine check polls\n";
        assert_eq!(interrupt_row(text, "THR"), Reading::Value(7));
        assert_eq!(interrupt_row(text, "MCE"), Reading::Value(0));
        assert_eq!(
            interrupt_row(text, "DFR"),
            Reading::NoValue(Reason::NotListed)
        );
        assert_eq!(
            interrupt_row("THR: x Thermal\n", "THR"),
            Reading::NoValue(Reason::Malformed)
        );
    }
}
