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
