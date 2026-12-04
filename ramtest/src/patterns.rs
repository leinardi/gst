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

//! The eight memory tests. Each one writes values it can recompute and reads them back, so a wrong
//! word is reported with its address, the expected and the actual value.
//!
//! Every test calls [`Ctx::checkpoint`] between writing and verifying, with the words that are
//! about to be verified. The unit tests flip a bit there and expect it to be reported. Words are
//! read and written through [`load`] and [`store`], volatile accesses, so every pass really goes
//! to memory; only the copy test copies with `copy_from_slice`, which is the traffic it is for.

use std::ptr;

use crate::record::{Ctx, Stopped};

/// Words per block of the jump test: one 4 KiB page.
pub const BLOCK: usize = 512;

/// A pattern test: its name and the function that runs one round of it over a thread's words.
#[derive(Debug)]
pub struct Test {
    /// The name used on the command line and in the events.
    pub name: &'static str,
    /// Runs one round.
    pub run: fn(&mut [u64], &mut Ctx<'_>) -> Result<(), Stopped>,
}

/// In the default order: a quick addressing check first, then the tests with the most traffic.
pub const TESTS: [Test; 8] = [
    Test {
        name: "own-address",
        run: own_address,
    },
    Test {
        name: "mirror-copy",
        run: mirror_copy,
    },
    Test {
        name: "random",
        run: random,
    },
    Test {
        name: "jump",
        run: jump,
    },
    Test {
        name: "block-sequential",
        run: block_sequential,
    },
    Test {
        name: "moving-inversions",
        run: moving_inversions,
    },
    Test {
        name: "walking-bits",
        run: walking_bits,
    },
    Test {
        name: "hold",
        run: hold,
    },
];

/// Reads `word` from memory, never from a value the compiler kept.
#[expect(
    unsafe_code,
    reason = "a volatile read, so the verification reads memory"
)]
#[inline]
#[must_use]
pub fn load(word: &u64) -> u64 {
    // SAFETY: a reference is valid, aligned and initialised for reads.
    unsafe { ptr::read_volatile(word) }
}

/// Writes `value` to memory, never merged with or dropped for a later write.
#[expect(unsafe_code, reason = "a volatile write, so every pass writes memory")]
#[inline]
pub fn store(word: &mut u64, value: u64) {
    // SAFETY: a mutable reference is valid, aligned and exclusive for writes.
    unsafe { ptr::write_volatile(word, value) };
}

/// A reproducible stream of 64-bit values (xorshift64*).
struct Stream(u64);

impl Stream {
    fn new(seed: u64) -> Self {
        Self(seed | 1) // the generator must not start at zero
    }

    fn next(&mut self) -> u64 {
        let mut state = self.0;
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        self.0 = state;
        state.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
}

/// A value for position `index` that can be recomputed in any order (the `SplitMix64` finaliser).
#[must_use]
pub fn mix(seed: u64, index: u64) -> u64 {
    let mut value = seed.wrapping_add(index.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    value ^ (value >> 31)
}

/// The address of `word` as a value.
fn address_of(word: &u64) -> u64 {
    ptr::from_ref(word).addr() as u64
}

/// Words between two checks of the stop flag: 4 MiB, so that a thread leaves a pass within a few
/// milliseconds of a stop.
pub const CHUNK_WORDS: usize = (4 << 20) / size_of::<u64>();

fn fill_with(
    memory: &mut [u64],
    ctx: &mut Ctx<'_>,
    mut value: impl FnMut() -> u64,
) -> Result<(), Stopped> {
    for chunk in memory.chunks_mut(CHUNK_WORDS) {
        for word in chunk.iter_mut() {
            store(word, value());
        }
        ctx.done(chunk.len())?;
    }
    Ok(())
}

/// Verifies every word against `value`, in order: one verification sweep.
fn verify_with(
    memory: &[u64],
    ctx: &mut Ctx<'_>,
    mut value: impl FnMut() -> u64,
) -> Result<(), Stopped> {
    for chunk in memory.chunks(CHUNK_WORDS) {
        for word in chunk {
            let expected = value();
            let actual = load(word);
            if actual != expected {
                ctx.mismatch(word, None, expected, actual);
            }
        }
        ctx.done(chunk.len())?;
    }
    Ok(())
}

/// Verifies `copy`, copied from `source`: a wrong word is reported with both addresses.
fn verify_copy(
    copy: &[u64],
    source: &[u64],
    ctx: &mut Ctx<'_>,
    mut value: impl FnMut() -> u64,
) -> Result<(), Stopped> {
    for (chunk, from) in copy.chunks(CHUNK_WORDS).zip(source.chunks(CHUNK_WORDS)) {
        for (word, from) in chunk.iter().zip(from) {
            let expected = value();
            let actual = load(word);
            if actual != expected {
                ctx.mismatch(word, Some(from), expected, actual);
            }
        }
        ctx.done(chunk.len())?;
    }
    Ok(())
}

/// Copies `source` over `copy`, chunk by chunk.
fn copy_over(copy: &mut [u64], source: &[u64], ctx: &mut Ctx<'_>) -> Result<(), Stopped> {
    for (chunk, from) in copy.chunks_mut(CHUNK_WORDS).zip(source.chunks(CHUNK_WORDS)) {
        chunk.copy_from_slice(from);
        ctx.done(chunk.len())?;
    }
    Ok(())
}

/// Writes the first of `values`; then, for each next value, one sweep that reads every word,
/// checks it against the value before and writes the next, so a word is verified just before it is
/// overwritten; a last sweep verifies the last value. A checkpoint precedes every sweep that
/// verifies, as many as there are values.
fn chain(memory: &mut [u64], ctx: &mut Ctx<'_>, values: &[u64]) -> Result<(), Stopped> {
    let Some((&first, rest)) = values.split_first() else {
        return Ok(());
    };
    fill_with(memory, ctx, || first)?;
    let mut previous = first;
    for &next in rest {
        ctx.checkpoint(memory)?;
        for chunk in memory.chunks_mut(CHUNK_WORDS) {
            for word in chunk.iter_mut() {
                let actual = load(word);
                if actual != previous {
                    ctx.mismatch(word, None, previous, actual);
                }
                store(word, next);
            }
            ctx.done(chunk.len())?;
        }
        ctx.sweep();
        previous = next;
    }
    ctx.checkpoint(memory)?;
    verify_with(memory, ctx, || previous)?;
    ctx.sweep();
    Ok(())
}

/// Every word holds its own address, then the complement: finds addressing faults.
fn own_address(memory: &mut [u64], ctx: &mut Ctx<'_>) -> Result<(), Stopped> {
    for invert in [0, u64::MAX] {
        for chunk in memory.chunks_mut(CHUNK_WORDS) {
            for word in chunk.iter_mut() {
                let value = address_of(word) ^ invert;
                store(word, value);
            }
            ctx.done(chunk.len())?;
        }
        ctx.checkpoint(memory)?;
        for chunk in memory.chunks(CHUNK_WORDS) {
            for word in chunk {
                let expected = address_of(word) ^ invert;
                let actual = load(word);
                if actual != expected {
                    ctx.mismatch(word, None, expected, actual);
                }
            }
            ctx.done(chunk.len())?;
        }
        ctx.sweep();
    }
    Ok(())
}

/// Random data, then its complement, so that every bit holds both values.
fn random(memory: &mut [u64], ctx: &mut Ctx<'_>) -> Result<(), Stopped> {
    for invert in [0, u64::MAX] {
        let mut stream = Stream::new(ctx.seed);
        fill_with(memory, ctx, || stream.next() ^ invert)?;
        ctx.checkpoint(memory)?;
        let mut stream = Stream::new(ctx.seed);
        verify_with(memory, ctx, || stream.next() ^ invert)?;
        ctx.sweep();
    }
    Ok(())
}

/// The whole memory filled with one byte value at a time, chained: each sweep checks the value
/// before and writes the next. A complete sequence is 256 values; each round does 16 of them, so
/// 16 rounds cover the sequence.
fn block_sequential(memory: &mut [u64], ctx: &mut Ctx<'_>) -> Result<(), Stopped> {
    let round = ctx.round;
    let values: Vec<u64> = (0..=u8::MAX)
        .filter(|byte| u64::from(byte % 16) == round % 16)
        .map(|byte| u64::from(byte) * 0x0101_0101_0101_0101)
        .collect();
    chain(memory, ctx, &values)
}

/// Moving inversions: every pass checks the value left by the pass before and writes the
/// complement, once upwards and once downwards.
fn moving_inversions(memory: &mut [u64], ctx: &mut Ctx<'_>) -> Result<(), Stopped> {
    for pattern in [0, 0x5555_5555_5555_5555, mix(ctx.seed, 0)] {
        fill_with(memory, ctx, || pattern)?;
        ctx.checkpoint(memory)?;
        for chunk in memory.chunks_mut(CHUNK_WORDS) {
            for word in chunk.iter_mut() {
                let actual = load(word);
                if actual != pattern {
                    ctx.mismatch(word, None, pattern, actual);
                }
                store(word, !pattern);
            }
            ctx.done(chunk.len())?;
        }
        ctx.sweep();
        ctx.checkpoint(memory)?;
        // Downwards: the chunks from the end, each from its last word.
        for chunk in memory.rchunks_mut(CHUNK_WORDS) {
            for word in chunk.iter_mut().rev() {
                let actual = load(word);
                if actual != !pattern {
                    ctx.mismatch(word, None, !pattern, actual);
                }
                store(word, pattern);
            }
            ctx.done(chunk.len())?;
        }
        ctx.sweep();
        ctx.checkpoint(memory)?;
        verify_with(memory, ctx, || pattern)?;
        ctx.sweep();
    }
    Ok(())
}

/// A single one, and a single zero, in every word, chained as [`block_sequential`]. Each round
/// does 8 of the 64 positions.
fn walking_bits(memory: &mut [u64], ctx: &mut Ctx<'_>) -> Result<(), Stopped> {
    let round = ctx.round;
    let values: Vec<u64> = (0..u64::BITS)
        .filter(|bit| u64::from(bit % 8) == round % 8)
        .flat_map(|bit| [1 << bit, !(1 << bit)])
        .collect();
    chain(memory, ctx, &values)
}

/// Random data copied from one half to the other and back inverted: block-copy traffic, with
/// reads and writes on different addresses at the same time. The two verifications, one of each
/// half, together are one sweep of the thread's words.
fn mirror_copy(memory: &mut [u64], ctx: &mut Ctx<'_>) -> Result<(), Stopped> {
    let half = memory.len() / 2;
    let (first, rest) = memory.split_at_mut(half);
    let second = &mut rest[..half];

    let mut stream = Stream::new(ctx.seed);
    fill_with(first, ctx, || stream.next())?;
    ctx.checkpoint(first)?;
    copy_over(second, first, ctx)?;
    ctx.checkpoint(second)?;
    let mut stream = Stream::new(ctx.seed);
    verify_copy(second, first, ctx, || stream.next())?;

    for chunk in second.chunks_mut(CHUNK_WORDS) {
        for word in chunk.iter_mut() {
            let inverted = !load(word);
            store(word, inverted);
        }
        ctx.done(chunk.len())?;
    }
    ctx.checkpoint(second)?;
    copy_over(first, second, ctx)?;
    ctx.checkpoint(first)?;
    let mut stream = Stream::new(ctx.seed);
    verify_copy(first, second, ctx, || !stream.next())?;
    ctx.sweep();
    Ok(())
}

fn gcd(left: usize, right: usize) -> usize {
    if right == 0 {
        left
    } else {
        gcd(right, left % right)
    }
}

/// A step that visits every one of `blocks` blocks once when repeated modulo `blocks`, near the
/// given 1/1000 share of the block count so that successive blocks are far apart.
fn coprime_step(blocks: usize, per_mille: usize) -> usize {
    let mut step = (blocks * per_mille / 1000) | 1;
    while gcd(step, blocks) != 1 {
        step += 2;
    }
    step
}

/// Pages written in one scattered order and verified in another, so that neither pass is a
/// sequential stream the hardware can predict.
fn jump(memory: &mut [u64], ctx: &mut Ctx<'_>) -> Result<(), Stopped> {
    /// Blocks between two checks of the stop flag: a chunk's worth.
    const BLOCKS_PER_CHECK: usize = CHUNK_WORDS / BLOCK;
    let blocks = memory.len() / BLOCK;
    if blocks < 2 {
        return Ok(());
    }
    let seed = ctx.seed;
    let value = |block: usize, offset: usize| mix(seed, (block * BLOCK + offset) as u64);

    let step = coprime_step(blocks, 618);
    for visit in 0..blocks {
        let block = visit * step % blocks;
        for (offset, word) in memory[block * BLOCK..][..BLOCK].iter_mut().enumerate() {
            store(word, value(block, offset));
        }
        if (visit + 1) % BLOCKS_PER_CHECK == 0 || visit + 1 == blocks {
            ctx.done(((visit % BLOCKS_PER_CHECK) + 1) * BLOCK)?;
        }
    }
    ctx.checkpoint(&mut memory[..blocks * BLOCK])?;
    let step = coprime_step(blocks, 382);
    for visit in 0..blocks {
        let block = visit * step % blocks;
        for (offset, word) in memory[block * BLOCK..][..BLOCK].iter().enumerate() {
            let expected = value(block, offset);
            let actual = load(word);
            if actual != expected {
                ctx.mismatch(word, None, expected, actual);
            }
        }
        if (visit + 1) % BLOCKS_PER_CHECK == 0 || visit + 1 == blocks {
            ctx.done(((visit % BLOCKS_PER_CHECK) + 1) * BLOCK)?;
        }
    }
    ctx.sweep();
    Ok(())
}

/// All ones, then all zeros, left alone for a while before reading back: finds cells that do
/// not keep their charge.
fn hold(memory: &mut [u64], ctx: &mut Ctx<'_>) -> Result<(), Stopped> {
    for pattern in [u64::MAX, 0] {
        fill_with(memory, ctx, || pattern)?;
        ctx.wait(ctx.hold / 2)?;
        ctx.checkpoint(memory)?;
        verify_with(memory, ctx, || pattern)?;
        ctx.sweep();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::clock::SystemClock;
    use crate::output::Output;
    use crate::record::{ErrorRecord, Shared};

    const WORDS: usize = 8 * BLOCK;
    /// The round the flip tests run: block-sequential and walking-bits rotate with it.
    const ROUND: u64 = 3;
    /// The words and bits flipped at each checkpoint.
    const FLIPS: [(usize, u32); 4] = [(0, 0), (WORDS / 2 + 7, 63), (WORDS - 1, 17), (123, 31)];

    /// Flip one bit at the given checkpoint, in the words handed to that checkpoint.
    #[derive(Clone, Copy)]
    struct Flip {
        checkpoint: usize,
        word: usize,
        bit: u32,
    }

    struct Outcome {
        checkpoints: usize,
        flipped_address: Option<usize>,
        errors: u64,
        records: Vec<ErrorRecord>,
    }

    fn shared() -> Shared {
        Shared::new(1, u64::MAX, Box::new(SystemClock::new()), Output::sink())
    }

    fn run(test: &Test, round: u64, flip: Option<Flip>) -> Outcome {
        let shared = shared();
        let mut memory = vec![0u64; WORDS];
        let mut checkpoints = 0;
        let mut flipped_address = None;
        let mut hook = |live: &mut [u64]| {
            if let Some(flip) = flip
                && flip.checkpoint == checkpoints
            {
                let index = flip.word % live.len();
                live[index] ^= 1 << flip.bit;
                flipped_address = Some(ptr::from_ref(&live[index]).addr());
            }
            checkpoints += 1;
        };
        let mut ctx = Ctx::new(&shared, 0, test.name, round, 42, Duration::ZERO);
        ctx.hook = Some(&mut hook);
        (test.run)(&mut memory, &mut ctx).expect("the run was not asked to stop");
        Outcome {
            checkpoints,
            flipped_address,
            errors: shared.errors(),
            records: shared.records(),
        }
    }

    #[test]
    fn clean_memory_reports_nothing() {
        for test in &TESTS {
            for round in 0..20 {
                let outcome = run(test, round, None);
                assert_eq!(outcome.errors, 0, "{} round {round}", test.name);
                assert!(outcome.checkpoints > 0, "{} has no checkpoint", test.name);
            }
        }
    }

    #[test]
    fn a_flipped_bit_is_reported_at_every_checkpoint() {
        let mut flips = 0;
        for test in &TESTS {
            let checkpoints = run(test, ROUND, None).checkpoints;
            for checkpoint in 0..checkpoints {
                for (word, bit) in FLIPS {
                    let outcome = run(
                        test,
                        ROUND,
                        Some(Flip {
                            checkpoint,
                            word,
                            bit,
                        }),
                    );
                    let at = format!(
                        "{} checkpoint {checkpoint} word {word} bit {bit}",
                        test.name
                    );
                    let flipped = outcome.flipped_address.expect("the hook ran");
                    // A flip the copy test copies onwards is found once in each copy.
                    assert!(outcome.errors >= 1, "nothing reported: {at}");
                    assert_eq!(
                        outcome.errors,
                        outcome.records.len() as u64,
                        "every error detailed: {at}"
                    );
                    for record in &outcome.records {
                        assert_eq!(record.difference(), 1 << bit, "wrong bit: {at}");
                        // A copy of the flipped word is reported with the flipped word as its
                        // source.
                        assert!(
                            record.address == flipped || record.source == Some(flipped),
                            "wrong address: {at}: {record:?}, flipped {flipped:#x}"
                        );
                        assert_eq!(record.test, test.name, "{at}");
                    }
                    if test.name != "mirror-copy" {
                        assert_eq!(outcome.errors, 1, "one flip, one error: {at}");
                    }
                    flips += 1;
                }
            }
        }
        // The spike's count: 52 checkpoints in round 3, four flips each.
        assert_eq!(flips, 208);
    }

    #[test]
    fn a_stopping_run_ends_at_the_next_checkpoint() {
        for test in &TESTS {
            let shared = shared();
            shared.request_stop();
            let mut memory = vec![0u64; WORDS];
            let mut ctx = Ctx::new(&shared, 0, test.name, 0, 42, Duration::ZERO);
            assert!((test.run)(&mut memory, &mut ctx).is_err(), "{}", test.name);
        }
    }

    #[test]
    fn a_stop_in_a_pass_is_seen_at_the_next_chunk() {
        // A fill of four chunks, with the stop requested while the second value is made: the
        // check after the first chunk sees it, so one chunk is written, not four.
        let shared = shared();
        let mut memory = vec![0u64; 4 * CHUNK_WORDS];
        let mut ctx = Ctx::new(&shared, 0, "random", 0, 42, Duration::ZERO);
        let mut made = 0;
        let stopped = fill_with(&mut memory, &mut ctx, || {
            made += 1;
            if made == 2 {
                shared.request_stop();
            }
            7
        });
        assert_eq!(stopped, Err(Stopped));
        assert_eq!(made, CHUNK_WORDS);
        assert_eq!(shared.bytes_done(), (CHUNK_WORDS * 8) as u64);
    }

    #[test]
    fn every_test_leaves_a_pass_at_the_first_chunk_after_a_stop() {
        // Four chunks per pass, and the stop requested as the first chunk ends: every test leaves
        // after that chunk. A stop checked only between passes would let it finish the pass.
        for test in &TESTS {
            let shared = shared();
            let mut memory = vec![0u64; 4 * CHUNK_WORDS];
            let stop = || shared.request_stop();
            let mut ctx = Ctx::new(&shared, 0, test.name, 0, 42, Duration::ZERO);
            ctx.chunk_hook = Some(&stop);
            assert_eq!(
                (test.run)(&mut memory, &mut ctx),
                Err(Stopped),
                "{}",
                test.name
            );
            assert_eq!(
                shared.bytes_done(),
                (CHUNK_WORDS * 8) as u64,
                "{}: one chunk before leaving",
                test.name
            );
        }
    }

    #[test]
    fn jump_steps_visit_every_block_once() {
        for blocks in 2..300 {
            for per_mille in [618, 382] {
                let step = coprime_step(blocks, per_mille);
                let mut seen = vec![false; blocks];
                for visit in 0..blocks {
                    seen[visit * step % blocks] = true;
                }
                assert!(
                    seen.iter().all(|&visited| visited),
                    "{blocks} blocks, step {step}"
                );
            }
        }
    }
}
