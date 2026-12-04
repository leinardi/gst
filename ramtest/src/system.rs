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
//! file, the worker's own status. Read through [`SystemSource`], so tests can script it. A
//! reading that fails is `None`, never zero.

use std::fs;

/// One reading of the safety values, all taken at the same moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sample {
    /// `MemTotal`, in KiB.
    pub mem_total_kib: Option<u64>,
    /// `MemAvailable`, in KiB.
    pub mem_available_kib: Option<u64>,
    /// `SwapTotal`, in KiB.
    pub swap_total_kib: Option<u64>,
    /// `SwapFree`, in KiB.
    pub swap_free_kib: Option<u64>,
    /// The worker's own memory in swap, `VmSwap`, in KiB.
    pub own_swap_kib: Option<u64>,
    /// Memory read back from swap since boot, in KiB: `pswpin` of `/proc/vmstat`, plus `zswpin`
    /// (loads from the compressed pool of zswap) where the kernel counts it.
    pub swap_in_kib: Option<u64>,
    /// The `total` of the `some` line of `/proc/pressure/memory`: microseconds in which some task
    /// stalled on memory, since boot.
    pub stall_total_us: Option<u64>,
}

impl Sample {
    /// System swap in use, `SwapTotal - SwapFree`, when both were read.
    #[must_use]
    pub fn system_swap_kib(&self) -> Option<u64> {
        Some(self.swap_total_kib?.saturating_sub(self.swap_free_kib?))
    }
}

/// The readings the worker takes.
pub trait SystemSource: Send + Sync {
    /// The safety values, now.
    fn sample(&self) -> Sample;

    /// How much of this process is backed by transparent huge pages, in KiB.
    fn own_huge_pages_kib(&self) -> Option<u64>;

    /// How much of this process is locked in memory, `VmLck`, in KiB.
    fn own_locked_kib(&self) -> Option<u64>;

    /// The soft `RLIMIT_MEMLOCK` in bytes; `None` when unlimited.
    fn lock_limit_bytes(&self) -> Option<u64>;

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

/// The value of `key` in a `key value` file such as `/proc/vmstat`.
#[must_use]
pub fn vmstat_field(text: &str, key: &str) -> Option<u64> {
    text.lines().find_map(|line| {
        let (name, value) = line.split_once(' ')?;
        (name == key).then(|| value.trim().parse().ok())?
    })
}

/// Pages read back from swap since boot: `pswpin`, plus `zswpin` when the kernel has zswap
/// statistics. `None` without `pswpin`.
#[must_use]
pub fn swap_in_pages(vmstat: &str) -> Option<u64> {
    let disk = vmstat_field(vmstat, "pswpin")?;
    disk.checked_add(vmstat_field(vmstat, "zswpin").unwrap_or(0))
}

/// The `total` of the `some` line of a pressure file, in microseconds.
#[must_use]
pub fn some_total_us(text: &str) -> Option<u64> {
    let some = text.lines().find(|line| line.starts_with("some "))?;
    some.split_whitespace()
        .find_map(|part| part.strip_prefix("total=")?.parse().ok())
}

/// The size of a page in KiB: 4 on x86-64, 4, 16 or 64 on aarch64.
fn page_kib() -> u64 {
    (rustix::param::page_size() / 1024) as u64
}

/// The highest `oom_score_adj`: the first process the kernel kills when memory runs out.
pub const OOM_SCORE_ADJ: i32 = 1000;

impl SystemSource for LiveSystem {
    fn sample(&self) -> Sample {
        let meminfo = fs::read_to_string("/proc/meminfo").ok();
        let meminfo = |key| meminfo.as_deref().and_then(|text| field_kib(text, key));
        let status = fs::read_to_string("/proc/self/status").ok();
        Sample {
            mem_total_kib: meminfo("MemTotal"),
            mem_available_kib: meminfo("MemAvailable"),
            swap_total_kib: meminfo("SwapTotal"),
            swap_free_kib: meminfo("SwapFree"),
            own_swap_kib: status.as_deref().and_then(|text| field_kib(text, "VmSwap")),
            swap_in_kib: fs::read_to_string("/proc/vmstat")
                .ok()
                .as_deref()
                .and_then(swap_in_pages)
                .and_then(|pages| pages.checked_mul(page_kib())),
            stall_total_us: fs::read_to_string("/proc/pressure/memory")
                .ok()
                .as_deref()
                .and_then(some_total_us),
        }
    }

    fn own_huge_pages_kib(&self) -> Option<u64> {
        field_kib(
            &fs::read_to_string("/proc/self/smaps_rollup").ok()?,
            "AnonHugePages",
        )
    }

    fn own_locked_kib(&self) -> Option<u64> {
        field_kib(&fs::read_to_string("/proc/self/status").ok()?, "VmLck")
    }

    fn lock_limit_bytes(&self) -> Option<u64> {
        rustix::process::getrlimit(rustix::process::Resource::Memlock).current
    }

    fn prefer_as_oom_victim(&self) -> Option<i32> {
        // Raising the score needs no privilege.
        fs::write("/proc/self/oom_score_adj", OOM_SCORE_ADJ.to_string()).ok()?;
        Some(OOM_SCORE_ADJ)
    }
}

/// A system for tests: each [`SystemSource::sample`] calls the script, which may change the
/// readings it returns from one call to the next (and move a fake clock).
#[cfg(feature = "test-util")]
pub struct FakeSystem {
    script: std::sync::Mutex<Box<dyn FnMut() -> Sample + Send>>,
}

#[cfg(feature = "test-util")]
impl std::fmt::Debug for FakeSystem {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("FakeSystem").finish_non_exhaustive()
    }
}

#[cfg(feature = "test-util")]
impl FakeSystem {
    /// A system whose readings come from `script`, called once per sample.
    #[must_use]
    pub fn scripted(script: impl FnMut() -> Sample + Send + 'static) -> Self {
        Self {
            script: std::sync::Mutex::new(Box::new(script)),
        }
    }

    /// A quiet machine with `total_kib` of memory, all of it available, swap and pressure
    /// readable and still.
    #[must_use]
    pub fn with_memory(total_kib: u64) -> Self {
        let sample = Self::quiet(total_kib);
        Self::scripted(move || sample)
    }

    /// The sample of a quiet machine with `total_kib` of memory, all of it available, 1 GiB of
    /// swap free and nothing stalled.
    #[must_use]
    pub fn quiet(total_kib: u64) -> Sample {
        Sample {
            mem_total_kib: Some(total_kib),
            mem_available_kib: Some(total_kib),
            swap_total_kib: Some(1 << 20),
            swap_free_kib: Some(1 << 20),
            own_swap_kib: Some(0),
            swap_in_kib: Some(0),
            stall_total_us: Some(0),
        }
    }
}

#[cfg(feature = "test-util")]
impl SystemSource for FakeSystem {
    fn sample(&self) -> Sample {
        let mut script = self
            .script
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        script()
    }

    fn own_huge_pages_kib(&self) -> Option<u64> {
        Some(0)
    }

    fn own_locked_kib(&self) -> Option<u64> {
        Some(0)
    }

    fn lock_limit_bytes(&self) -> Option<u64> {
        // The common unprivileged limit.
        Some(8 << 20)
    }

    fn prefer_as_oom_victim(&self) -> Option<i32> {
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
    fn pressure_reads_the_total_of_the_some_line() {
        let text = "some avg10=1.50 avg60=0.20 avg300=0.00 total=1234\n\
                    full avg10=9.00 avg60=0.00 avg300=0.00 total=99\n";
        assert_eq!(some_total_us(text), Some(1234));
        assert_eq!(some_total_us("full avg10=9.00 total=5"), None);
        assert_eq!(some_total_us("some avg10=1.00 total=-1"), None);
    }

    #[test]
    fn vmstat_fields_are_read_by_exact_name() {
        let text = "pswpin 97209\npswpout 1906413\npswpin_zero 3\n";
        assert_eq!(vmstat_field(text, "pswpin"), Some(97_209));
        assert_eq!(vmstat_field(text, "pswpout"), Some(1_906_413));
        assert_eq!(vmstat_field(text, "pswp"), None);
        assert_eq!(vmstat_field("pswpin lots", "pswpin"), None);
    }

    #[test]
    fn read_back_counts_zswap_loads_where_the_kernel_has_them() {
        assert_eq!(swap_in_pages("pswpin 100\npswpout 7\n"), Some(100));
        assert_eq!(
            swap_in_pages("pswpin 100\nzswpin 25\nzswpout 9\n"),
            Some(125)
        );
        assert_eq!(swap_in_pages("zswpin 25\n"), None, "pswpin is required");
    }

    #[test]
    fn system_swap_needs_both_readings() {
        let sample = Sample {
            swap_total_kib: Some(100),
            swap_free_kib: Some(30),
            ..Sample::default()
        };
        assert_eq!(sample.system_swap_kib(), Some(70));
        let sample = Sample {
            swap_free_kib: None,
            ..sample
        };
        assert_eq!(sample.system_swap_kib(), None);
    }

    #[test]
    fn the_live_system_reads_this_machine() {
        let sample = LiveSystem.sample();
        assert!(sample.mem_total_kib.is_some_and(|total| total > 0));
        assert!(sample.mem_available_kib.is_some());
        assert!(sample.own_swap_kib.is_some());
        assert!(sample.swap_in_kib.is_some());
    }
}
