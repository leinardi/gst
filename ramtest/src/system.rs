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

//! What the kernel tells an unprivileged process about memory: `/proc/meminfo`, the pressure
//! file, the worker's own status. Read through [`SystemSource`], so tests can script it.

use std::fs;

/// The readings the worker takes. A reading that fails is `None`, never zero.
pub trait SystemSource: Send + Sync {
    /// A field of `/proc/meminfo` in KiB, such as `MemAvailable`.
    fn meminfo_kib(&self, key: &str) -> Option<u64>;

    /// How much of this process is in swap, in KiB (`VmSwap`).
    fn own_swap_kib(&self) -> Option<u64>;

    /// How much of this process is backed by transparent huge pages, in KiB.
    fn own_huge_pages_kib(&self) -> Option<u64>;

    /// The share of the last 10 s in which some task stalled on memory, in percent.
    fn pressure_avg10(&self) -> Option<f64>;

    /// Makes this process the preferred victim of the out-of-memory killer; the value set.
    fn prefer_as_oom_victim(&self) -> Option<i32>;
}

/// The live machine, through `/proc`.
#[derive(Clone, Copy, Debug, Default)]
pub struct LiveSystem;

/// The value of `key` in a `key: value kB` file such as `/proc/meminfo`.
#[must_use]
pub fn field_kib(text: &str, key: &str) -> Option<u64> {
    text.lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix(':'))
        .and_then(|rest| rest.split_whitespace().next()?.parse().ok())
}

/// The `avg10` of the `some` line of a pressure file.
#[must_use]
pub fn some_avg10(text: &str) -> Option<f64> {
    let some = text.lines().find(|line| line.starts_with("some "))?;
    some.split_whitespace()
        .find_map(|part| part.strip_prefix("avg10=")?.parse().ok())
}

/// The highest `oom_score_adj`: the first process the kernel kills when memory runs out.
pub const OOM_SCORE_ADJ: i32 = 1000;

impl SystemSource for LiveSystem {
    fn meminfo_kib(&self, key: &str) -> Option<u64> {
        field_kib(&fs::read_to_string("/proc/meminfo").ok()?, key)
    }

    fn own_swap_kib(&self) -> Option<u64> {
        field_kib(&fs::read_to_string("/proc/self/status").ok()?, "VmSwap")
    }

    fn own_huge_pages_kib(&self) -> Option<u64> {
        field_kib(
            &fs::read_to_string("/proc/self/smaps_rollup").ok()?,
            "AnonHugePages",
        )
    }

    fn pressure_avg10(&self) -> Option<f64> {
        some_avg10(&fs::read_to_string("/proc/pressure/memory").ok()?)
    }

    fn prefer_as_oom_victim(&self) -> Option<i32> {
        // Raising the score needs no privilege.
        fs::write("/proc/self/oom_score_adj", OOM_SCORE_ADJ.to_string()).ok()?;
        Some(OOM_SCORE_ADJ)
    }
}

/// A system for tests: readings set by the test, `None` until set.
#[cfg(feature = "test-util")]
#[derive(Debug, Default)]
pub struct FakeSystem {
    state: std::sync::Mutex<FakeReadings>,
}

#[cfg(feature = "test-util")]
#[derive(Clone, Debug, Default)]
struct FakeReadings {
    meminfo: std::collections::BTreeMap<String, u64>,
    own_swap_kib: Option<u64>,
    own_huge_pages_kib: Option<u64>,
    pressure_avg10: Option<f64>,
}

#[cfg(feature = "test-util")]
impl FakeSystem {
    /// A machine with `total_kib` of memory, all of it available, no swap in use and no
    /// pressure.
    #[must_use]
    pub fn with_memory(total_kib: u64) -> Self {
        let system = Self::default();
        system.set_meminfo("MemTotal", Some(total_kib));
        system.set_meminfo("MemAvailable", Some(total_kib));
        system.set_meminfo("SwapTotal", Some(0));
        system.set_meminfo("SwapFree", Some(0));
        system.set_own_swap_kib(Some(0));
        system.set_own_huge_pages_kib(Some(0));
        system.set_pressure_avg10(Some(0.0));
        system
    }

    fn state(&self) -> std::sync::MutexGuard<'_, FakeReadings> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Sets a field of `/proc/meminfo`; `None` makes it unreadable.
    pub fn set_meminfo(&self, key: &str, kib: Option<u64>) {
        let mut state = self.state();
        match kib {
            Some(kib) => state.meminfo.insert(key.to_owned(), kib),
            None => state.meminfo.remove(key),
        };
    }

    /// Sets `VmSwap`.
    pub fn set_own_swap_kib(&self, kib: Option<u64>) {
        self.state().own_swap_kib = kib;
    }

    /// Sets `AnonHugePages`.
    pub fn set_own_huge_pages_kib(&self, kib: Option<u64>) {
        self.state().own_huge_pages_kib = kib;
    }

    /// Sets the pressure `some avg10`.
    pub fn set_pressure_avg10(&self, percent: Option<f64>) {
        self.state().pressure_avg10 = percent;
    }
}

#[cfg(feature = "test-util")]
impl SystemSource for FakeSystem {
    fn meminfo_kib(&self, key: &str) -> Option<u64> {
        self.state().meminfo.get(key).copied()
    }

    fn own_swap_kib(&self) -> Option<u64> {
        self.state().own_swap_kib
    }

    fn own_huge_pages_kib(&self) -> Option<u64> {
        self.state().own_huge_pages_kib
    }

    fn pressure_avg10(&self) -> Option<f64> {
        self.state().pressure_avg10
    }

    fn prefer_as_oom_victim(&self) -> Option<i32> {
        Some(OOM_SCORE_ADJ)
    }
}

impl<T: SystemSource + ?Sized> SystemSource for std::sync::Arc<T> {
    fn meminfo_kib(&self, key: &str) -> Option<u64> {
        (**self).meminfo_kib(key)
    }

    fn own_swap_kib(&self) -> Option<u64> {
        (**self).own_swap_kib()
    }

    fn own_huge_pages_kib(&self) -> Option<u64> {
        (**self).own_huge_pages_kib()
    }

    fn pressure_avg10(&self) -> Option<f64> {
        (**self).pressure_avg10()
    }

    fn prefer_as_oom_victim(&self) -> Option<i32> {
        (**self).prefer_as_oom_victim()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_are_read_by_exact_key() {
        let text = "MemTotal:       65811312 kB\nMemAvailable:   40000000 kB\nSwapTotal: 0 kB\n";
        assert_eq!(field_kib(text, "MemTotal"), Some(65_811_312));
        assert_eq!(field_kib(text, "MemAvailable"), Some(40_000_000));
        assert_eq!(field_kib(text, "SwapTotal"), Some(0));
        assert_eq!(field_kib(text, "Mem"), None);
        assert_eq!(field_kib("MemTotal: lots kB", "MemTotal"), None);
    }

    #[test]
    fn pressure_reads_the_some_line() {
        let text = "some avg10=1.50 avg60=0.20 avg300=0.00 total=1234\n\
                    full avg10=9.00 avg60=0.00 avg300=0.00 total=99\n";
        assert_eq!(some_avg10(text), Some(1.5));
        assert_eq!(some_avg10("full avg10=9.00"), None);
    }
}
