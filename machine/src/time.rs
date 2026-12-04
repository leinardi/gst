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

//! Time for the sampler: the [`Clock`] it is given, the system's monotonic clock and, for tests, a
//! fake one that moves only when told to. Reading the time directly is banned in the workspace
//! (`clippy.toml`): [`SystemClock`] is the one place that does.

#[cfg(feature = "test-util")]
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

/// A monotonic clock that threads can wait on.
pub trait Clock: Send + Sync {
    /// The time since the clock's origin.
    fn now(&self) -> Duration;

    /// Blocks the calling thread until the clock reads `deadline` or later, or until `stop` is
    /// set and the thread is unparked; whether the deadline was reached.
    fn wait_until(&self, deadline: Duration, stop: &AtomicBool) -> bool;
}

/// The system's monotonic clock, from the moment it is created.
#[derive(Clone, Copy, Debug)]
pub struct SystemClock {
    origin: Instant,
}

impl SystemClock {
    /// A clock whose origin is now.
    #[must_use]
    pub fn new() -> Self {
        Self {
            origin: Self::instant(),
        }
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "the one place that reads the system's clock: everything else is given a Clock"
    )]
    fn instant() -> Instant {
        Instant::now()
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Duration {
        Self::instant().saturating_duration_since(self.origin)
    }

    fn wait_until(&self, deadline: Duration, stop: &AtomicBool) -> bool {
        loop {
            if stop.load(Ordering::Acquire) {
                return false;
            }
            let now = self.now();
            if now >= deadline {
                return true;
            }
            thread::park_timeout(deadline.saturating_sub(now));
        }
    }
}

/// A clock for tests: it reads 0 until [`FakeClock::advance`] moves it, and wakes the threads
/// whose deadline it reaches when it does.
#[cfg(feature = "test-util")]
#[derive(Debug, Default)]
pub struct FakeClock {
    state: Mutex<FakeState>,
}

#[cfg(feature = "test-util")]
#[derive(Debug, Default)]
struct FakeState {
    now: Duration,
    /// The threads blocked in [`Clock::wait_until`], with their deadlines.
    waiting: Vec<(thread::Thread, Duration)>,
}

#[cfg(feature = "test-util")]
impl FakeClock {
    /// A clock at 0.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Moves the clock forward by `by` and wakes every thread whose deadline it reaches; from then
    /// on they no longer count as [`waiting`](Self::waiters).
    pub fn advance(&self, by: Duration) {
        let mut state = lock(&self.state);
        state.now += by;
        let now = state.now;
        state.waiting.retain(|(waiting, deadline)| {
            let reached = *deadline <= now;
            if reached {
                waiting.unpark();
            }
            !reached
        });
    }

    /// How many threads are blocked on the clock: in [`Clock::wait_until`] with a deadline still
    /// ahead.
    #[must_use]
    pub fn waiters(&self) -> usize {
        lock(&self.state).waiting.len()
    }
}

#[cfg(feature = "test-util")]
impl Clock for FakeClock {
    fn now(&self) -> Duration {
        lock(&self.state).now
    }

    fn wait_until(&self, deadline: Duration, stop: &AtomicBool) -> bool {
        let me = thread::current();
        let reached = loop {
            if stop.load(Ordering::Acquire) {
                break false;
            }
            {
                let mut state = lock(&self.state);
                if state.now >= deadline {
                    break true;
                }
                if !state
                    .waiting
                    .iter()
                    .any(|(waiting, _)| waiting.id() == me.id())
                {
                    state.waiting.push((me.clone(), deadline));
                }
            }
            // An unpark between the check and here makes this return at once.
            thread::park();
        };
        lock(&self.state)
            .waiting
            .retain(|(waiting, _)| waiting.id() != me.id());
        reached
    }
}

/// The guard of `mutex`. A poisoned lock still holds consistent data here: every critical section
/// only assigns plain values.
#[cfg(feature = "test-util")]
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn the_system_clock_moves_forward() {
        let clock = SystemClock::new();
        let start = clock.now();
        assert!(clock.wait_until(start + Duration::from_millis(5), &AtomicBool::new(false)));
        assert!(clock.now() >= start + Duration::from_millis(5));
        assert!(
            !clock.wait_until(Duration::MAX, &AtomicBool::new(true)),
            "stopped"
        );
    }

    #[cfg(feature = "test-util")]
    #[test]
    fn a_fake_clock_wakes_its_waiters_when_it_advances() {
        let clock = Arc::new(FakeClock::new());
        let waiter = {
            let clock = Arc::clone(&clock);
            thread::spawn(move || clock.wait_until(Duration::from_secs(3), &AtomicBool::new(false)))
        };
        while clock.waiters() == 0 {
            thread::yield_now();
        }
        clock.advance(Duration::from_secs(2));
        assert_eq!(clock.now(), Duration::from_secs(2));
        clock.advance(Duration::from_secs(1));
        assert!(waiter.join().unwrap());
        assert_eq!(clock.waiters(), 0);
    }
}
