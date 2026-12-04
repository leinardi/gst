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

//! The rules that keep the worker from pushing the machine into swap: the default size and the
//! headroom, the baseline taken before the test, the freshness of the readings, and the swap and
//! pressure rules. Pure functions and small state, driven by [`crate::run`].

use std::collections::VecDeque;
use std::time::Duration;

use crate::system::Sample;

/// KiB in a GiB.
const GIB_KIB: u64 = 1 << 20;

/// The headroom the worker always leaves: `min(1 GiB, MemTotal / 4)`, in KiB.
#[must_use]
pub fn headroom_kib(total_kib: u64) -> u64 {
    GIB_KIB.min(total_kib / 4)
}

/// The reserve the default size leaves: a tenth of `MemTotal`, at least the headroom, in KiB.
#[must_use]
pub fn reserve_kib(total_kib: u64) -> u64 {
    (total_kib / 10).max(headroom_kib(total_kib))
}

/// The default size: what is available less the reserve, in bytes.
#[must_use]
pub fn default_bytes(available_kib: u64, total_kib: u64) -> u64 {
    available_kib.saturating_sub(reserve_kib(total_kib)) * 1024
}

/// The largest size the worker accepts: what is available less the headroom, in bytes.
#[must_use]
pub fn max_bytes(available_kib: u64, total_kib: u64) -> u64 {
    available_kib.saturating_sub(headroom_kib(total_kib)) * 1024
}

/// The share of the time from `from` to `to` in which some task stalled on memory, in percent,
/// from two readings `(time, stall total in microseconds)`.
#[must_use]
pub fn stall_percent(from: (Duration, u64), to: (Duration, u64)) -> Option<f64> {
    let elapsed = to.0.checked_sub(from.0)?.as_secs_f64();
    if elapsed <= 0.0 {
        return None;
    }
    let stalled = u32::try_from(to.1.checked_sub(from.1)?).ok()?;
    Some(f64::from(stalled) / 1e6 / elapsed * 100.0)
}

/// What the machine looked like before the test touched the mapping.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Baseline {
    /// The stall rate, in percent; `None` without pressure readings.
    pub stall_percent: Option<f64>,
    /// The rate at which memory was read back from swap, in KiB per second.
    pub swap_in_kib_per_sec: u64,
    /// System swap in use, in KiB, for the record (`None` when unreadable): writing cold pages out
    /// is no harm, so no rule uses it.
    pub system_swap_kib: Option<u64>,
}

/// The span over which memory read back from swap is judged.
pub const SWAP_IN_SPAN: Duration = Duration::from_secs(10);

/// Memory read back from swap over the last [`SWAP_IN_SPAN`] of a phase, beyond what the baseline
/// rate allows in the same time: the desktop reading back pages the worker pushed out. It starts
/// empty at the beginning of each phase. The baseline's allowance is capped at the limit, so a
/// burst caught in the baseline cannot hide a later one.
#[derive(Clone, Debug, Default)]
pub struct SwapIn {
    samples: VecDeque<(Duration, u64)>,
}

impl SwapIn {
    /// Adds the read-back total `swap_in_kib` read at `now`.
    pub fn push(&mut self, now: Duration, swap_in_kib: u64) {
        self.samples.push_back((now, swap_in_kib));
        while self
            .samples
            .get(1)
            .is_some_and(|&(time, _)| now.saturating_sub(time) >= SWAP_IN_SPAN)
        {
            self.samples.pop_front();
        }
    }

    /// The KiB read back over the window beyond the baseline's allowance for it, which is the
    /// baseline rate over the window's span, at most `cap_kib`.
    #[must_use]
    pub fn excess_kib(&self, baseline: &Baseline, cap_kib: u64) -> u64 {
        let (Some(&(first_time, first)), Some(&(last_time, last))) =
            (self.samples.front(), self.samples.back())
        else {
            return 0;
        };
        let span_ms =
            u64::try_from(last_time.saturating_sub(first_time).as_millis()).unwrap_or(u64::MAX);
        let allowance = (baseline.swap_in_kib_per_sec.saturating_mul(span_ms) / 1000).min(cap_kib);
        last.saturating_sub(first).saturating_sub(allowance)
    }
}

/// The limits of the back-off.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    /// Memory read back from swap beyond the baseline rate in a phase, or the worker's own swap,
    /// beyond which the worker backs off, in KiB.
    pub swap_kib: u64,
    /// Percentage points of stall rate above the baseline beyond which the test backs off.
    pub test_pressure_points: f64,
    /// Percentage points of stall rate above the baseline beyond which the fill pauses.
    pub fill_pressure_points: f64,
}

impl Limits {
    /// Whether a swap rule is broken: more than the limit read back from swap over the window of
    /// `swap_in` beyond the baseline's allowance (the desktop is being swapped out and in again), or
    /// the worker's own swap in `sample` above the limit.
    #[must_use]
    pub fn swap_exceeded(&self, sample: &Sample, swap_in: &SwapIn, baseline: &Baseline) -> bool {
        let read_back = swap_in.excess_kib(baseline, self.swap_kib) > self.swap_kib;
        let own = sample.own_swap_kib.is_some_and(|own| own > self.swap_kib);
        read_back || own
    }

    /// Whether a stall rate is above the baseline by more than `points`.
    #[must_use]
    pub fn above(stall_percent: f64, baseline: &Baseline, points: f64) -> bool {
        stall_percent > baseline.stall_percent.unwrap_or(0.0) + points
    }
}

/// How long a safety reading may go without a valid value.
pub const STALE_AFTER: Duration = Duration::from_secs(1);

/// The time of the last valid value of each safety reading, on the worker's clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Freshness {
    available: Duration,
    swap_in: Duration,
    own_swap: Duration,
    /// `None` in the degraded mode without pressure readings.
    pressure: Option<Duration>,
}

/// The safety reading that went stale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stale {
    /// `MemAvailable`.
    Available,
    /// `pswpin` of `/proc/vmstat`.
    SwapIn,
    /// The worker's `VmSwap`.
    OwnSwap,
    /// The pressure file.
    Pressure,
}

impl Freshness {
    /// Every reading fresh at `now`; pressure is watched only when `with_pressure`.
    #[must_use]
    pub fn new(now: Duration, with_pressure: bool) -> Self {
        Self {
            available: now,
            swap_in: now,
            own_swap: now,
            pressure: with_pressure.then_some(now),
        }
    }

    /// Records the valid values of `sample`, taken at `now`; a failed reading is skipped.
    pub fn observe(&mut self, now: Duration, sample: &Sample) {
        if sample.mem_available_kib.is_some() {
            self.available = now;
        }
        if sample.swap_in_kib.is_some() {
            self.swap_in = now;
        }
        if sample.own_swap_kib.is_some() {
            self.own_swap = now;
        }
        if let Some(pressure) = self.pressure.as_mut()
            && sample.stall_total_us.is_some()
        {
            *pressure = now;
        }
    }

    /// The first reading without a valid value for more than [`STALE_AFTER`] at `now`.
    #[must_use]
    pub fn stale(&self, now: Duration) -> Option<Stale> {
        let old = |last: Duration| now.saturating_sub(last) > STALE_AFTER;
        if old(self.available) {
            Some(Stale::Available)
        } else if old(self.swap_in) {
            Some(Stale::SwapIn)
        } else if old(self.own_swap) {
            Some(Stale::OwnSwap)
        } else if self.pressure.is_some_and(old) {
            Some(Stale::Pressure)
        } else {
            None
        }
    }
}

/// The stall readings of the test, for the stall rate over the last second. It starts empty at
/// the beginning of the test: no sample of the fill counts.
#[derive(Clone, Debug, Default)]
pub struct PressureWindow {
    samples: VecDeque<(Duration, u64)>,
}

/// The span the test's pressure rule looks at.
pub const PRESSURE_SPAN: Duration = Duration::from_secs(1);

impl PressureWindow {
    /// Adds the stall total `total_us` read at `now`.
    pub fn push(&mut self, now: Duration, total_us: u64) {
        self.samples.push_back((now, total_us));
        // Keep the newest sample at least a span old, and nothing older.
        while self
            .samples
            .get(1)
            .is_some_and(|&(time, _)| now.saturating_sub(time) >= PRESSURE_SPAN)
        {
            self.samples.pop_front();
        }
    }

    /// The stall rate over the last [`PRESSURE_SPAN`] or a little more, in percent; `None` until the
    /// window holds a full span of samples.
    #[must_use]
    pub fn rate(&self) -> Option<f64> {
        let first = *self.samples.front()?;
        let last = *self.samples.back()?;
        if last.0.saturating_sub(first.0) < PRESSURE_SPAN {
            return None;
        }
        stall_percent(first, last)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = GIB_KIB;

    #[test]
    fn the_size_rule_for_1_2_4_and_64_gib() {
        // (MemTotal, headroom, reserve), all in KiB: the headroom is min(1 GiB, total / 4), the
        // reserve a tenth of the total and at least the headroom.
        for (total, headroom, reserve) in [
            (GIB, GIB / 4, GIB / 4),
            (2 * GIB, GIB / 2, GIB / 2),
            (4 * GIB, GIB, GIB),
            (64 * GIB, GIB, 64 * GIB / 10),
        ] {
            assert_eq!(headroom_kib(total), headroom, "{total} KiB");
            assert_eq!(reserve_kib(total), reserve, "{total} KiB");
        }
        // A 1 GiB Raspberry Pi 3 with 800 MiB available tests 544 MiB, keeping 256 MiB.
        assert_eq!(default_bytes(800 << 10, GIB), 544 << 20);
        assert_eq!(max_bytes(800 << 10, GIB), 544 << 20);
        // 64 GiB with 40 GiB available: the default keeps 6.4 GiB, the maximum 1 GiB.
        assert_eq!(
            default_bytes(40 * GIB, 64 * GIB),
            (40 * GIB - 64 * GIB / 10) * 1024
        );
        assert_eq!(max_bytes(40 * GIB, 64 * GIB), 39 * GIB * 1024);
        // Less available than the reserve: nothing.
        assert_eq!(default_bytes(GIB / 2, 4 * GIB), 0);
    }

    #[test]
    fn the_stall_rate_is_a_share_of_the_time() {
        let from = (Duration::from_secs(1), 1_000);
        let to = (Duration::from_secs(3), 401_000);
        assert_eq!(stall_percent(from, to), Some(20.0));
        assert_eq!(stall_percent(to, from), None, "backwards");
        assert_eq!(stall_percent(from, from), None, "no time");
        assert_eq!(
            stall_percent(from, (Duration::from_secs(2), 0)),
            None,
            "a counter that went down"
        );
    }

    fn sample(swap_in_kib: u64, own_swap_kib: u64) -> Sample {
        Sample {
            swap_in_kib: Some(swap_in_kib),
            own_swap_kib: Some(own_swap_kib),
            ..Sample::default()
        }
    }

    const LIMITS: Limits = Limits {
        swap_kib: 64 << 10,
        test_pressure_points: 10.0,
        fill_pressure_points: 10.0,
    };

    fn baseline(swap_in_kib_per_sec: u64) -> Baseline {
        Baseline {
            stall_percent: None,
            swap_in_kib_per_sec,
            system_swap_kib: Some(5 << 20),
        }
    }

    #[test]
    fn read_back_beyond_the_baseline_rate_over_the_window_breaks_the_swap_rule() {
        // 1 MiB a second read back before the test; then 1 MiB a second plus a burst.
        let baseline = baseline(1 << 10);
        let mut swap_in = SwapIn::default();
        let at = Duration::from_secs;
        for second in 0..=10 {
            swap_in.push(at(second), (1000 + second) << 10);
        }
        // Ten seconds at the baseline rate: nothing beyond it.
        assert_eq!(swap_in.excess_kib(&baseline, LIMITS.swap_kib), 0);
        assert!(!LIMITS.swap_exceeded(&sample(0, 0), &swap_in, &baseline));
        // 74 MiB in the next second: over the last ten seconds, 84 MiB against 10 allowed.
        swap_in.push(at(11), (1011 + 74) << 10);
        assert_eq!(swap_in.excess_kib(&baseline, LIMITS.swap_kib), 74 << 10);
        assert!(LIMITS.swap_exceeded(&sample(0, 0), &swap_in, &baseline));
        // A slow trickle above the baseline never adds up beyond the window.
        let mut trickle = SwapIn::default();
        for second in 0..=3600 {
            trickle.push(at(second), (2 << 10) * second);
        }
        assert_eq!(trickle.excess_kib(&baseline, LIMITS.swap_kib), 10 << 10);
    }

    #[test]
    fn a_burst_in_the_baseline_does_not_hide_a_later_one() {
        // 20 MiB a second caught in the baseline: the allowance is capped at the limit.
        let baseline = baseline(20 << 10);
        let mut swap_in = SwapIn::default();
        let at = Duration::from_secs;
        swap_in.push(at(1800), 0);
        swap_in.push(at(1810), 130 << 10);
        assert_eq!(swap_in.excess_kib(&baseline, LIMITS.swap_kib), 66 << 10);
        assert!(LIMITS.swap_exceeded(&sample(0, 0), &swap_in, &baseline));
    }

    #[test]
    fn own_swap_above_the_limit_breaks_the_swap_rule() {
        let baseline = baseline(0);
        let swap_in = SwapIn::default();
        assert!(!LIMITS.swap_exceeded(&sample(0, 64 << 10), &swap_in, &baseline));
        assert!(LIMITS.swap_exceeded(&sample(0, (64 << 10) + 1), &swap_in, &baseline));
        assert!(
            !LIMITS.swap_exceeded(&Sample::default(), &swap_in, &baseline),
            "unread"
        );
    }

    #[test]
    fn a_reading_goes_stale_after_a_second_without_a_valid_value() {
        let at = Duration::from_millis;
        let mut freshness = Freshness::new(at(0), true);
        let good = Sample {
            mem_available_kib: Some(1),
            stall_total_us: Some(0),
            ..sample(0, 0)
        };
        let no_swap = Sample {
            swap_in_kib: None,
            ..good
        };
        freshness.observe(at(500), &no_swap);
        freshness.observe(at(900), &good);
        freshness.observe(at(1800), &no_swap);
        assert_eq!(freshness.stale(at(1900)), None, "valid 1 s ago");
        freshness.observe(at(1950), &no_swap);
        assert_eq!(freshness.stale(at(1950)), Some(Stale::SwapIn));
        let mut degraded = Freshness::new(at(0), false);
        let no_pressure = Sample {
            stall_total_us: None,
            ..good
        };
        degraded.observe(at(2000), &no_pressure);
        assert_eq!(degraded.stale(at(2000)), None, "pressure is not watched");
    }

    #[test]
    fn the_window_gives_a_rate_only_after_a_full_second() {
        let mut window = PressureWindow::default();
        let at = Duration::from_millis;
        window.push(at(0), 0);
        window.push(at(200), 100_000);
        assert_eq!(window.rate(), None);
        for step in 2..=5 {
            window.push(at(step * 200), step * 100_000);
        }
        // 500 ms stalled over one second.
        assert_eq!(window.rate(), Some(50.0));
        window.push(at(1200), 500_000);
        // From 200 ms to 1200 ms: 400 ms stalled.
        assert_eq!(window.rate(), Some(40.0));
    }
}
