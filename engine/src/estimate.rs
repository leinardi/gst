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

//! How long a planned test is expected to take, as pure functions (ui.md, "Estimates and duration
//! formats").

use std::time::Duration;

use crate::{
    plan::{Memory, Plan, Span, Work},
    test::Pattern,
};

/// The rate of the memory test used for its estimate, in tenths of GiB/s: the lowest measured in
/// spike 2 (the second laptop, a Core i7-6600U with two channels of DDR4-2133, 14.5 GiB/s with
/// four threads). An estimate; M6 can refine it from the machine's own history.
pub const MEMORY_RATE_TENTHS_GIB: u64 = 145;

/// The baseline the worker reads before it touches its memory (ramtest/src/run.rs,
/// `BASELINE_WINDOW`).
const MEMORY_BASELINE: Duration = Duration::from_secs(2);

/// How long the hold test leaves the memory alone in a round: the worker's default `--hold-secs`,
/// half of it after each of its two patterns.
const HOLD_WAIT: Duration = Duration::from_secs(10);

/// The traffic of one round of a pattern test, in half passes over the memory: a sweep that only
/// writes or only reads is two, one that reads and writes each word four (the eight tests of
/// ramtest/src/patterns.rs). The copy test moves half the memory at a time.
#[must_use]
pub const fn half_passes(pattern: Pattern) -> u64 {
    match pattern {
        // Write and verify, twice.
        Pattern::OwnAddress | Pattern::Random | Pattern::Hold => 8,
        // Fill a half, copy it, verify the copy, invert it in place, copy it back, verify.
        Pattern::MirrorCopy => 9,
        // Write and verify, in scattered orders.
        Pattern::Jump => 4,
        // Sixteen values chained: a fill, fifteen sweeps that read and write, a last verify.
        Pattern::BlockSequential | Pattern::WalkingBits => 2 + 15 * 4 + 2,
        // Three patterns: a fill, a sweep up and one down that read and write, a verify.
        Pattern::MovingInversions => 3 * (2 + 4 + 4 + 2),
    }
}

/// The time to move `half_passes` halves of `bytes` at [`MEMORY_RATE_TENTHS_GIB`].
fn traffic(bytes: u64, half_passes: u64) -> Duration {
    // bytes * half_passes / 2 / (rate / 10 * GiB), in milliseconds.
    let millis = u128::from(bytes) * u128::from(half_passes) * 1000 * 10
        / (2 * u128::from(MEMORY_RATE_TENTHS_GIB) * (1 << 30));
    Duration::from_millis(u64::try_from(millis).unwrap_or(u64::MAX))
}

/// The preparation of the memory worker: its baseline and one pass that fills the memory.
#[must_use]
pub fn memory_preparation(memory: &Memory) -> Duration {
    MEMORY_BASELINE + traffic(memory.size_bytes, 2)
}

/// One round of the memory worker's pattern tests.
#[must_use]
pub fn memory_round(memory: &Memory) -> Duration {
    let patterns = memory.patterns.as_slice();
    let moved = traffic(
        memory.size_bytes,
        patterns.iter().map(|pattern| half_passes(*pattern)).sum(),
    );
    if patterns.contains(&Pattern::Hold) {
        moved + HOLD_WAIT
    } else {
        moved
    }
}

/// The expected time of `plan`; `None` when it runs until stopped. Cooling is estimated at its
/// maximum time until the settling rule is in (M3, task 10).
#[must_use]
pub fn estimate(plan: &Plan) -> Option<Duration> {
    match (&plan.span, &plan.work) {
        (Span::Time(time), _) => Some(*time),
        (Span::Settle { maximum, .. }, _) => Some(*maximum),
        (
            Span::Rounds(rounds),
            Work::CoreByCore {
                turns,
                time_on_each_core,
                ..
            },
        ) => {
            let turns = u32::try_from(turns.len()).unwrap_or(u32::MAX);
            Some(*time_on_each_core * turns * u32::from(*rounds))
        }
        (Span::Rounds(rounds), Work::Memory(memory)) => {
            Some(memory_preparation(memory) + memory_round(memory) * u32::from(*rounds))
        }
        // Rounds belong to Core by Core and Memory only (Test::new).
        (Span::UntilStopped, _)
        | (
            Span::Rounds(_),
            Work::Mlucas { .. } | Work::Diagnostic { .. } | Work::ProcessorAndMemory { .. },
        ) => None,
    }
}
