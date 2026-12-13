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

//! The clock of each logical CPU and the frequency driver's settings.

use serde::{Deserialize, Serialize};

use crate::{
    cpulist::CpuList,
    reading::{Reading, read_attribute, read_string},
    root::Root,
};

const CPU_DIR: &str = "/sys/devices/system/cpu";

/// The clocks of the online logical CPUs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Clocks {
    /// Each CPU's clock, in ascending order; no value when the online CPUs are unknown.
    pub cpus: Reading<Vec<CpuClock>>,
}

/// The clock of one logical CPU.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CpuClock {
    /// The CPU.
    pub id: u32,
    /// The current clock.
    pub current: Reading<Frequency>,
    /// `scaling_driver`: `amd-pstate-epp`, `intel_pstate`, `acpi-cpufreq`.
    pub driver: Reading<String>,
    /// `scaling_governor`.
    pub governor: Reading<String>,
    /// `cpuinfo_min_freq`, in kHz.
    pub min_khz: Reading<u64>,
    /// `cpuinfo_max_freq`, in kHz.
    pub max_khz: Reading<u64>,
    /// `base_frequency` (Intel), in kHz.
    pub base_khz: Reading<u64>,
}

/// A clock and how the kernel measured it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Frequency {
    /// In kHz.
    pub khz: u64,
    /// Where it comes from.
    pub source: ClockSource,
}

/// Where a clock comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClockSource {
    /// `cpuinfo_avg_freq` (kernel 7.0): the average since the last read, measured by the kernel.
    KernelAverage,
    /// `scaling_cur_freq`: a momentary value, which the sampler averages over its period.
    Momentary,
}

impl Clocks {
    /// Reads the clocks of `cpus` through `root`.
    #[must_use]
    pub fn read(root: &Root, cpus: &Reading<CpuList>) -> Self {
        Self {
            cpus: cpus
                .as_ref()
                .map(|cpus| cpus.iter().map(|id| CpuClock::read(root, id)).collect()),
        }
    }
}

impl CpuClock {
    fn read(root: &Root, id: u32) -> Self {
        let dir = format!("{CPU_DIR}/cpu{id}/cpufreq");
        Self {
            id,
            current: current(root, &dir),
            driver: read_string(root, &format!("{dir}/scaling_driver")),
            governor: read_string(root, &format!("{dir}/scaling_governor")),
            min_khz: read_attribute(root, &format!("{dir}/cpuinfo_min_freq")),
            max_khz: read_attribute(root, &format!("{dir}/cpuinfo_max_freq")),
            base_khz: read_attribute(root, &format!("{dir}/base_frequency")),
        }
    }
}

/// `cpuinfo_avg_freq` where the kernel has it, else `scaling_cur_freq`. A `cpuinfo_avg_freq` that
/// exists without a value now stays the reading: the momentary value is no substitute for it.
fn current(root: &Root, dir: &str) -> Reading<Frequency> {
    let average_path = format!("{dir}/cpuinfo_avg_freq");
    if root.exists(&average_path) {
        return read_attribute(root, &average_path).map(|khz| Frequency {
            khz,
            source: ClockSource::KernelAverage,
        });
    }
    read_attribute(root, &format!("{dir}/scaling_cur_freq")).map(|khz| Frequency {
        khz,
        source: ClockSource::Momentary,
    })
}
