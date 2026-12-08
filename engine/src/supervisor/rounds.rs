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

//! The memory worker's rounds, from the completed counts its `progress` lines carry (docs/
//! architecture.md, "The worker's protocol"): a round is finished when the slowest thread has
//! completed it, and logged once. The counts are untrusted output and checked before use; they
//! feed the event log and the memory card only, never a verdict.

/// One event for every report: the rounds from `first` to `last` (counted from 1) finished.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Finished {
    /// The first round finished since the last report, from 1.
    pub first: u64,
    /// The last one.
    pub last: u64,
}

/// What the worker announced in its `started` line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Roster {
    threads: usize,
    /// The bytes of one thread's part: a round of that thread moves each of its words at least
    /// once, so the rounds of all threads together move at least the sum of their counts times
    /// this.
    part_bytes: u64,
}

/// The rounds logged so far, and the counts they were read from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rounds {
    /// The plan's rounds, for a run of a number of them.
    limit: Option<u64>,
    roster: Option<Roster>,
    counts: Vec<u64>,
    logged: u64,
    malformed: u64,
}

impl Rounds {
    /// The rounds of a worker asked for `limit` rounds, or for a time or until stopped (none).
    #[must_use]
    pub fn new(limit: Option<u64>) -> Self {
        Self {
            limit,
            ..Self::default()
        }
    }

    /// The worker's `started` line: `bytes` under test by `threads` threads.
    pub fn started(&mut self, bytes: u64, threads: u32) {
        let threads = usize::try_from(threads).unwrap_or(usize::MAX);
        let part_bytes = u64::try_from(threads)
            .ok()
            .filter(|threads| *threads > 0)
            .map_or(0, |threads| bytes / threads);
        self.roster = Some(Roster {
            threads,
            part_bytes,
        });
        self.counts = vec![0; threads.min(MAX_THREADS)];
    }

    /// A `progress` line: each thread's completed rounds (none from a worker that does not
    /// report them) and the bytes moved. The rounds that the slowest thread has newly completed,
    /// when they pass the checks; a line that fails them is counted as malformed and its counts
    /// are ignored.
    pub fn progress(&mut self, counts: &[Option<u64>], bytes: u64) -> Option<Finished> {
        if counts.iter().all(Option::is_none) {
            return None;
        }
        let counts: Option<Vec<u64>> = counts.iter().copied().collect();
        let Some(counts) = counts.filter(|counts| self.plausible(counts, bytes)) else {
            self.malformed("progress");
            return None;
        };
        let lowest = counts.iter().copied().min().unwrap_or(0);
        self.counts = counts;
        self.log_to(lowest)
    }

    /// The `done` line: `rounds` completed by every thread, `bytes` moved. The rounds up to it
    /// not logged yet, never beyond; a count lower than a round already logged leaves the log as
    /// it is.
    pub fn done(&mut self, rounds: u64, bytes: u64) -> Option<Finished> {
        if rounds < self.logged {
            tracing::warn!(
                rounds,
                logged = self.logged,
                "the memory worker ended with fewer rounds than it reported finished"
            );
            return None;
        }
        if rounds == self.logged {
            return None;
        }
        if !self.allowed(rounds, bytes) {
            self.malformed("done");
            return None;
        }
        self.log_to(rounds)
    }

    /// Lines whose counts failed the checks.
    #[cfg(test)]
    #[must_use]
    pub const fn malformed_lines(&self) -> u64 {
        self.malformed
    }

    /// The highest round logged, from 1; 0 before the first.
    #[cfg(test)]
    #[must_use]
    pub const fn logged(&self) -> u64 {
        self.logged
    }

    fn log_to(&mut self, lowest: u64) -> Option<Finished> {
        if lowest <= self.logged {
            return None;
        }
        let finished = Finished {
            first: self.logged + 1,
            last: lowest,
        };
        self.logged = lowest;
        Some(finished)
    }

    /// One count per thread of the roster, none going down, none above the plan's rounds, and
    /// all of them together within what the bytes moved allow.
    fn plausible(&self, counts: &[u64], bytes: u64) -> bool {
        let Some(roster) = self.roster else {
            return false;
        };
        let moved = counts
            .iter()
            .try_fold(0_u64, |sum, count| sum.checked_add(*count))
            .and_then(|sum| sum.checked_mul(roster.part_bytes));
        counts.len() == roster.threads
            && counts.len() == self.counts.len()
            && counts
                .iter()
                .zip(&self.counts)
                .all(|(count, before)| count >= before && self.within_limit(*count))
            && moved.is_some_and(|moved| moved <= bytes)
    }

    /// `rounds` completed by every thread: within the plan's rounds, and within what the bytes
    /// moved allow (every thread's part that many times).
    fn allowed(&self, rounds: u64, bytes: u64) -> bool {
        let Some(roster) = self.roster else {
            return false;
        };
        let moved = u64::try_from(roster.threads)
            .ok()
            .and_then(|threads| threads.checked_mul(roster.part_bytes))
            .and_then(|round| round.checked_mul(rounds));
        self.within_limit(rounds) && moved.is_some_and(|moved| moved <= bytes)
    }

    fn within_limit(&self, count: u64) -> bool {
        self.limit.is_none_or(|limit| count <= limit)
    }

    fn malformed(&mut self, line: &str) {
        self.malformed += 1;
        if self.malformed == 1 {
            tracing::warn!(
                line,
                "the memory worker reported rounds it cannot have completed; further ones are only \
                 counted"
            );
        }
    }
}

/// More threads than a machine has logical CPUs (the worker's line cap holds 8192 of them).
const MAX_THREADS: usize = 8192;

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1 << 30;

    /// A worker of `threads` threads over 1 GiB, asked for `limit` rounds.
    fn rounds(threads: u32, limit: Option<u64>) -> Rounds {
        let mut rounds = Rounds::new(limit);
        rounds.started(GIB, threads);
        rounds
    }

    #[test]
    fn a_round_is_logged_once_the_slowest_thread_finished_it() {
        let mut rounds = rounds(2, None);
        assert_eq!(rounds.progress(&[Some(1), Some(0)], 10 * GIB), None);
        assert_eq!(rounds.progress(&[Some(2), Some(0)], 10 * GIB), None);
        assert_eq!(
            rounds.progress(&[Some(2), Some(1)], 10 * GIB),
            Some(Finished { first: 1, last: 1 })
        );
        assert_eq!(rounds.progress(&[Some(2), Some(1)], 11 * GIB), None);
        assert_eq!(rounds.malformed_lines(), 0);
    }

    #[test]
    fn one_report_of_several_rounds_logs_one_range() {
        let mut rounds = rounds(1, Some(10));
        assert_eq!(
            rounds.progress(&[Some(1)], GIB),
            Some(Finished { first: 1, last: 1 })
        );
        assert_eq!(
            rounds.progress(&[Some(4)], 4 * GIB),
            Some(Finished { first: 2, last: 4 })
        );
    }

    #[test]
    fn a_one_round_run_logs_its_round_from_done() {
        let mut rounds = rounds(2, Some(1));
        assert_eq!(rounds.progress(&[Some(0), Some(0)], GIB / 2), None);
        assert_eq!(
            rounds.done(1, 2 * GIB),
            Some(Finished { first: 1, last: 1 })
        );
        // Never beyond done.rounds, and never twice.
        assert_eq!(rounds.done(1, 2 * GIB), None);
    }

    #[test]
    fn implausible_counts_are_malformed_and_ignored() {
        let mut rounds = rounds(1, None);
        assert_eq!(
            rounds.progress(&[Some(1)], GIB),
            Some(Finished { first: 1, last: 1 })
        );
        // More rounds than the bytes moved allow.
        assert_eq!(rounds.progress(&[Some(1_000_000_000_000)], 2 * GIB), None);
        // Above the plan's rounds.
        let mut limited = self::rounds(1, Some(3));
        assert_eq!(limited.progress(&[Some(4)], 100 * GIB), None);
        // A count that goes down.
        assert_eq!(rounds.progress(&[Some(0)], 3 * GIB), None);
        // A thread the roster does not have.
        assert_eq!(rounds.progress(&[Some(2), Some(2)], 4 * GIB), None);
        // Overflowing the bytes.
        assert_eq!(rounds.progress(&[Some(u64::MAX)], u64::MAX), None);
        assert_eq!(rounds.malformed_lines(), 4);
        assert_eq!(limited.malformed_lines(), 1);
        // The accepted counts are those before: a plausible line goes on from them.
        assert_eq!(
            rounds.progress(&[Some(2)], 2 * GIB),
            Some(Finished { first: 2, last: 2 })
        );
    }

    #[test]
    fn the_rounds_of_all_threads_together_must_fit_the_bytes() {
        // Two threads of 512 MiB: 2 GiB moved hold two rounds of each, not four.
        let mut rounds = rounds(2, None);
        assert_eq!(rounds.progress(&[Some(4), Some(4)], 2 * GIB), None);
        assert_eq!(rounds.malformed_lines(), 1);
        assert_eq!(
            rounds.progress(&[Some(2), Some(2)], 2 * GIB),
            Some(Finished { first: 1, last: 2 })
        );
        // At the end, every thread's part that many times.
        assert_eq!(rounds.done(3, 2 * GIB), None);
        assert_eq!(rounds.malformed_lines(), 2);
        assert_eq!(
            rounds.done(3, 3 * GIB),
            Some(Finished { first: 3, last: 3 })
        );
    }

    #[test]
    fn counts_before_the_roster_are_malformed() {
        let mut rounds = Rounds::new(None);
        assert_eq!(rounds.progress(&[Some(1)], GIB), None);
        assert_eq!(rounds.done(1, GIB), None);
        assert_eq!(rounds.malformed_lines(), 2);
    }

    #[test]
    fn a_worker_without_counts_logs_only_at_done() {
        let mut rounds = rounds(1, None);
        assert_eq!(rounds.progress(&[None], 5 * GIB), None);
        assert_eq!(rounds.malformed_lines(), 0);
        assert_eq!(
            rounds.done(3, 5 * GIB),
            Some(Finished { first: 1, last: 3 })
        );
    }

    #[test]
    fn a_lower_done_keeps_the_logged_rounds() {
        let mut rounds = rounds(1, None);
        assert_eq!(
            rounds.progress(&[Some(3)], 3 * GIB),
            Some(Finished { first: 1, last: 3 })
        );
        assert_eq!(rounds.done(2, 3 * GIB), None);
        assert_eq!(rounds.logged(), 3);
        assert_eq!(rounds.malformed_lines(), 0);
    }
}
