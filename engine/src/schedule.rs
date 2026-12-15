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

//! The schedule of a load pattern (docs/architecture.md, "Load pattern"): a load window and an
//! idle window in turn, from an epoch the supervisor fixes when a turn starts. Each is a pure
//! function of the time since that epoch, so the supervisor, the guards of a turn and the record
//! agree on every window without telling each other.
//!
//! Window `n` is the `n`-th cycle from the epoch: its load window first, then its idle window.

use std::time::Duration;

/// The shortest load window a schedule takes.
pub const MIN_LOAD: Duration = Duration::from_millis(50);

/// The longest idle window a schedule takes: a guard waits at most this long before it starts its
/// engine, and the supervisor's watchdogs, of 12 s and more, stay well above it.
pub const MAX_IDLE: Duration = Duration::from_secs(5);

/// A load window and an idle window, in turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Schedule {
    load: Duration,
    idle: Duration,
}

/// Why a schedule is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ScheduleError {
    /// The load window is shorter than [`MIN_LOAD`].
    #[error("a load window of {0:?} is shorter than {MIN_LOAD:?}")]
    LoadTooShort(Duration),
    /// The idle window is empty or longer than [`MAX_IDLE`].
    #[error("an idle window of {0:?} is not between 1 ns and {MAX_IDLE:?}")]
    IdleOutOfRange(Duration),
}

/// Which window a moment is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Phase {
    /// The engine runs.
    Load,
    /// The engine is stopped.
    Idle,
}

/// Where a moment falls in a schedule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct At {
    /// The window it is in.
    pub phase: Phase,
    /// The cycle it is in, from 0 at the epoch.
    pub window: u64,
    /// The next switch, since the epoch.
    pub next_switch: Duration,
}

impl Schedule {
    /// "Load and Idle": 10 s of load, then 1 s idle.
    pub const LOAD_AND_IDLE: Self = Self {
        load: Duration::from_secs(10),
        idle: Duration::from_secs(1),
    };

    /// "Rapid Load and Idle": 500 ms of load, then 500 ms idle.
    pub const RAPID: Self = Self {
        load: Duration::from_millis(500),
        idle: Duration::from_millis(500),
    };

    /// # Errors
    ///
    /// [`ScheduleError`] when `load` is shorter than [`MIN_LOAD`], or `idle` is empty or longer
    /// than [`MAX_IDLE`].
    pub fn new(load: Duration, idle: Duration) -> Result<Self, ScheduleError> {
        if load < MIN_LOAD {
            return Err(ScheduleError::LoadTooShort(load));
        }
        if idle.is_zero() || idle > MAX_IDLE {
            return Err(ScheduleError::IdleOutOfRange(idle));
        }
        Ok(Self { load, idle })
    }

    /// The load window.
    #[must_use]
    pub const fn load(self) -> Duration {
        self.load
    }

    /// The idle window.
    #[must_use]
    pub const fn idle(self) -> Duration {
        self.idle
    }

    /// One cycle: a load window and an idle window.
    #[must_use]
    pub fn period(self) -> Duration {
        self.load.saturating_add(self.idle)
    }

    /// Where `since_epoch` falls: its window, its cycle and the next switch.
    #[must_use]
    pub fn at(self, since_epoch: Duration) -> At {
        let (period, load) = (self.period().as_nanos(), self.load.as_nanos());
        let time = since_epoch.as_nanos();
        let window = time / period;
        let start = window * period;
        let (phase, next) = if time - start < load {
            (Phase::Load, start + load)
        } else {
            (Phase::Idle, start + period)
        };
        At {
            phase,
            window: u64::try_from(window).unwrap_or(u64::MAX),
            next_switch: nanos(next),
        }
    }

    /// The idle time the schedule has between `from` and `to`, both since the epoch: each idle
    /// window counted once, for the part of it inside the interval. Zero when `to` is not after
    /// `from`.
    #[must_use]
    pub fn idle_between(self, from: Duration, to: Duration) -> Duration {
        self.idle_until(to).saturating_sub(self.idle_until(from))
    }

    /// The idle time from the epoch to `since_epoch`.
    fn idle_until(self, since_epoch: Duration) -> Duration {
        let (period, load, idle) = (
            self.period().as_nanos(),
            self.load.as_nanos(),
            self.idle.as_nanos(),
        );
        let time = since_epoch.as_nanos();
        let whole = (time / period) * idle;
        let part = (time % period).saturating_sub(load);
        nanos(whole + part)
    }
}

/// The monotonic clock an epoch is read on (`CLOCK_MONOTONIC`), which every process of the machine
/// shares: the supervisor fixes the epoch, its guards read the time since.
#[must_use]
pub fn now() -> Duration {
    let now = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    Duration::new(
        u64::try_from(now.tv_sec).unwrap_or(0),
        u32::try_from(now.tv_nsec).unwrap_or(0),
    )
}

/// Nanoseconds as a duration, saturating.
fn nanos(value: u128) -> Duration {
    let secs = u64::try_from(value / 1_000_000_000).unwrap_or(u64::MAX);
    let rest = u32::try_from(value % 1_000_000_000).unwrap_or(0);
    Duration::new(secs, rest)
}
