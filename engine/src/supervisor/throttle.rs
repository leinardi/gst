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

//! The kernel's throttle time, turned into episodes: the largest rise of a CPU's count between two
//! samples continues an episode, and the first sample without one ends it (docs/architecture.md,
//! "Verdicts and state"). A CPU missing from either sample counts no rise.

use std::{collections::BTreeMap, time::Duration};

use machine::{Reading, counters::Counters};

/// The throttle time of each CPU so far, and the episode being summed.
#[derive(Clone, Debug, Default)]
pub struct Throttling {
    last_ms: BTreeMap<u32, u64>,
    episode_ms: u64,
}

impl Throttling {
    /// Takes a sample's counters; an episode that ended with it, and how long it was.
    pub fn sample(&mut self, counters: &Reading<Counters>) -> Option<Duration> {
        let cpus = counters
            .value()
            .and_then(|counters| counters.throttle.value())?;
        let now: BTreeMap<u32, u64> = cpus
            .iter()
            .filter_map(|(cpu, throttle)| {
                throttle
                    .value()
                    .and_then(|throttle| throttle.core_time_ms.value().copied())
                    .map(|ms| (*cpu, ms))
            })
            .collect();
        if now.is_empty() {
            return None;
        }
        let rise = now
            .iter()
            .filter_map(|(cpu, ms)| self.last_ms.get(cpu).map(|last| ms.saturating_sub(*last)))
            .max()
            .unwrap_or(0);
        self.last_ms = now;
        if rise > 0 {
            self.episode_ms += rise;
            None
        } else {
            self.end()
        }
    }

    /// Ends the episode being summed, if there is one: at the end of a run.
    pub fn end(&mut self) -> Option<Duration> {
        let episode = std::mem::take(&mut self.episode_ms);
        (episode > 0).then(|| Duration::from_millis(episode))
    }
}

#[cfg(test)]
mod tests {
    use machine::Reason;
    use machine::counters::{Interrupts, Throttle};

    use super::*;

    fn none<T>() -> Reading<T> {
        Reading::NoValue(Reason::NotSampled)
    }

    fn counters(cpus: &[(u32, u64)]) -> Reading<Counters> {
        Reading::Value(Counters {
            throttle: Reading::Value(
                cpus.iter()
                    .map(|&(cpu, ms)| {
                        (
                            cpu,
                            Reading::Value(Throttle {
                                core_count: 1,
                                core_time_ms: Reading::Value(ms),
                                package_count: none(),
                                package_time_ms: none(),
                            }),
                        )
                    })
                    .collect(),
            ),
            interrupts: Interrupts {
                machine_check: none(),
                thermal: none(),
                deferred_error: none(),
            },
            edac: none(),
            machine_check_banks: none(),
        })
    }

    fn episodes(samples: &[Vec<(u32, u64)>]) -> Vec<Duration> {
        let mut throttling = Throttling::default();
        let mut found: Vec<Duration> = samples
            .iter()
            .filter_map(|cpus| throttling.sample(&counters(cpus)))
            .collect();
        found.extend(throttling.end());
        found
    }

    #[test]
    fn an_episode_is_the_largest_rise_of_a_cpu() {
        // CPU 0 throttled long before the run; CPU 1 throttles during it.
        let samples: Vec<Vec<(u32, u64)>> = [0, 5_000, 20_000, 20_000]
            .iter()
            .map(|&cpu_1| vec![(0, 60_000), (1, cpu_1)])
            .collect();
        assert_eq!(episodes(&samples), [Duration::from_secs(20)]);
    }

    #[test]
    fn a_cpu_missing_from_a_sample_counts_no_rise() {
        let samples = [
            vec![(0, 60_000), (1, 5)],
            vec![(1, 5)],
            vec![(0, 60_000), (1, 5)],
            vec![(0, 60_000), (1, 5)],
        ];
        assert_eq!(episodes(&samples), []);
    }

    #[test]
    fn an_episode_still_running_at_the_end_is_reported() {
        let samples = [vec![(0, 0)], vec![(0, 1_500)]];
        assert_eq!(episodes(&samples), [Duration::from_millis(1_500)]);
    }
}
