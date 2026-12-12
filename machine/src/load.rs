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

//! The time each logical CPU spent busy and idle (`/proc/stat`), and the utilisation between two
//! readings.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{
    cpulist::CpuList,
    reading::{Reading, Reason},
    root::{Bound, Root},
};

const STAT: &str = "/proc/stat";

/// The raw counters of `/proc/stat`. One reading has no utilisation; [`utilisation`] is the
/// difference of two.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Load {
    /// The counters of the whole machine (the `cpu` row).
    pub total: Reading<CpuTimes>,
    /// The counters of each online CPU (`cpuN` rows); no value when the online CPUs are unknown.
    pub cpus: Reading<BTreeMap<u32, Reading<CpuTimes>>>,
}

/// The time a CPU spent in each state, in clock ticks (`USER_HZ`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CpuTimes {
    /// Normal processes in user mode.
    pub user: u64,
    /// Niced processes in user mode.
    pub nice: u64,
    /// Kernel mode.
    pub system: u64,
    /// Idle.
    pub idle: u64,
    /// Waiting for I/O; idle as far as the CPU goes.
    pub iowait: u64,
    /// Servicing interrupts.
    pub irq: u64,
    /// Servicing soft interrupts.
    pub softirq: u64,
    /// Taken by the hypervisor for other guests.
    pub steal: u64,
}

impl CpuTimes {
    /// The ticks spent idle (`idle` and `iowait`).
    #[must_use]
    pub const fn idle_ticks(&self) -> u64 {
        self.idle.saturating_add(self.iowait)
    }

    /// Every tick counted (`guest` and `guest_nice` are part of `user` and `nice` already).
    #[must_use]
    pub const fn total_ticks(&self) -> u64 {
        self.user
            .saturating_add(self.nice)
            .saturating_add(self.system)
            .saturating_add(self.idle)
            .saturating_add(self.iowait)
            .saturating_add(self.irq)
            .saturating_add(self.softirq)
            .saturating_add(self.steal)
    }
}

/// The two counts of a CPU's times that its utilisation is made of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ticks {
    /// [`CpuTimes::total_ticks`].
    pub total: u64,
    /// [`CpuTimes::idle_ticks`].
    pub idle: u64,
}

impl From<&CpuTimes> for Ticks {
    fn from(times: &CpuTimes) -> Self {
        Self {
            total: times.total_ticks(),
            idle: times.idle_ticks(),
        }
    }
}

/// The share of time busy between two readings of one CPU, from 0 to 1; `None` when no tick
/// passed or a counter went backwards (a CPU taken offline and back resets its counters).
#[must_use]
pub fn utilisation(before: &CpuTimes, after: &CpuTimes) -> Option<f64> {
    utilisation_of(Ticks::from(before), Ticks::from(after))
}

/// The same, of the ticks of the two readings.
#[must_use]
pub fn utilisation_of(before: Ticks, after: Ticks) -> Option<f64> {
    let total = after.total.checked_sub(before.total)?;
    let idle = after.idle.checked_sub(before.idle)?;
    if total == 0 || idle > total {
        return None;
    }
    let busy = total - idle;
    // Ticks of one interval fit an f64 exactly far beyond any real interval.
    #[expect(
        clippy::cast_precision_loss,
        reason = "tick counts of one interval are far below 2^52"
    )]
    Some(busy as f64 / total as f64)
}

impl Load {
    /// Reads `/proc/stat` through `root` for the CPUs in `cpus`; a CPU without its row has
    /// [`Reason::NotListed`], and the CPUs have no value when `cpus` has none.
    #[must_use]
    pub fn read(root: &Root, cpus: &Reading<CpuList>) -> Self {
        let bound = root.per_cpu_bound(Bound::STAT_BASE, Bound::STAT_PER_CPU);
        let text = match root.read_text(STAT, bound) {
            Ok(text) => text,
            Err(failure) => {
                let reason = Reason::from(failure);
                return Self {
                    total: Reading::NoValue(reason),
                    cpus: cpus.as_ref().map(|cpus| {
                        cpus.iter()
                            .map(|cpu| (cpu, Reading::NoValue(reason)))
                            .collect()
                    }),
                };
            }
        };
        let mut rows: BTreeMap<&str, Reading<CpuTimes>> = BTreeMap::new();
        for line in text.lines() {
            let mut fields = line.split_whitespace();
            let Some(name) = fields.next().filter(|name| name.starts_with("cpu")) else {
                continue;
            };
            rows.insert(
                name,
                parse_times(fields).map_or(Reading::NoValue(Reason::Malformed), Reading::Value),
            );
        }
        let mut row = |name: &str| {
            rows.remove(name)
                .unwrap_or(Reading::NoValue(Reason::NotListed))
        };
        let total = row("cpu");
        Self {
            total,
            cpus: cpus.as_ref().map(|cpus| {
                cpus.iter()
                    .map(|cpu| (cpu, row(&format!("cpu{cpu}"))))
                    .collect()
            }),
        }
    }
}

/// The counters of a row: at least the first four (older kernels stop there), each a number.
fn parse_times<'text>(fields: impl Iterator<Item = &'text str>) -> Option<CpuTimes> {
    let numbers: Vec<u64> = fields.map(str::parse).collect::<Result<_, _>>().ok()?;
    if numbers.len() < 4 {
        return None;
    }
    let field = |index: usize| numbers.get(index).copied().unwrap_or(0);
    Some(CpuTimes {
        user: field(0),
        nice: field(1),
        system: field(2),
        idle: field(3),
        iowait: field(4),
        irq: field(5),
        softirq: field(6),
        steal: field(7),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn times(busy: u64, idle: u64) -> CpuTimes {
        CpuTimes {
            user: busy,
            idle,
            ..CpuTimes::default()
        }
    }

    #[test]
    fn utilisation_is_the_busy_share_of_the_ticks_between_readings() {
        assert_eq!(utilisation(&times(100, 100), &times(175, 125)), Some(0.75));
        assert_eq!(utilisation(&times(100, 100), &times(100, 200)), Some(0.0));
        assert_eq!(
            utilisation(&times(100, 100), &times(100, 100)),
            None,
            "no tick passed"
        );
        assert_eq!(
            utilisation(&times(100, 100), &times(50, 100)),
            None,
            "counters went back"
        );
    }

    #[test]
    fn parses_rows_of_any_kernel() {
        let row = "1 2 3 4 5 6 7 8 9 10";
        assert_eq!(
            parse_times(row.split_whitespace()).map(|times| times.steal),
            Some(8)
        );
        assert_eq!(
            parse_times("1 2 3 4".split_whitespace()).map(|times| times.idle),
            Some(4)
        );
        assert_eq!(parse_times("1 2 3".split_whitespace()), None);
        assert_eq!(parse_times("1 2 x 4".split_whitespace()), None);
    }
}
