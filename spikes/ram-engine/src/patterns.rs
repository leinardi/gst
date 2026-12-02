// Spike tool, not part of the application. GPL-3.0-or-later.
//! The memory tests. Each one writes values it can recompute and reads them back, so a wrong
//! word is reported with its address, the expected and the actual value.
//!
//! Every test calls [`Ctx::checkpoint`] between writing and verifying, with the words that are
//! about to be verified. The unit tests flip a bit there and expect it to be reported.

use std::ptr;

use crate::report::{Ctx, Stopped};

/// Words per block of the jump test: one 4 KiB page.
pub const BLOCK: usize = 512;

pub struct Test {
    pub name: &'static str,
    pub run: fn(&mut [u64], &mut Ctx<'_>) -> Result<(), Stopped>,
}

/// In the default order: quick addressing check first, then the tests with the most traffic.
pub const TESTS: [Test; 8] = [
    Test {
        name: "own_address",
        run: own_address,
    },
    Test {
        name: "mirror_copy",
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
        name: "block_seq",
        run: block_seq,
    },
    Test {
        name: "moving_inv",
        run: moving_inv,
    },
    Test {
        name: "walking_bits",
        run: walking_bits,
    },
    Test {
        name: "hold",
        run: hold,
    },
];

/// A reproducible stream of 64-bit values (xorshift64*).
struct Stream(u64);

impl Stream {
    fn new(seed: u64) -> Self {
        Self(seed | 1) // the generator must not start at zero
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
}

/// A value for position `index` that can be recomputed in any order (SplitMix64 finaliser).
pub fn mix(seed: u64, index: u64) -> u64 {
    let mut z = seed.wrapping_add(index.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn fill_with(memory: &mut [u64], ctx: &mut Ctx<'_>, mut value: impl FnMut() -> u64) {
    for word in memory.iter_mut() {
        *word = value();
    }
    ctx.done(memory.len());
}

fn verify_with(memory: &[u64], ctx: &mut Ctx<'_>, mut value: impl FnMut() -> u64) {
    for word in memory {
        let expected = value();
        let actual = *word;
        if actual != expected {
            ctx.mismatch(word, expected, actual);
        }
    }
    ctx.done(memory.len());
}

fn fill_and_verify(memory: &mut [u64], ctx: &mut Ctx<'_>, pattern: u64) -> Result<(), Stopped> {
    memory.fill(pattern);
    ctx.done(memory.len());
    ctx.checkpoint(memory)?;
    verify_with(memory, ctx, || pattern);
    Ok(())
}

/// Every word holds its own address, then the complement: finds addressing faults.
fn own_address(memory: &mut [u64], ctx: &mut Ctx<'_>) -> Result<(), Stopped> {
    for invert in [0, u64::MAX] {
        for word in memory.iter_mut() {
            *word = ptr::from_mut(word) as usize as u64 ^ invert;
        }
        ctx.done(memory.len());
        ctx.checkpoint(memory)?;
        for word in memory.iter() {
            let expected = ptr::from_ref(word) as usize as u64 ^ invert;
            let actual = *word;
            if actual != expected {
                ctx.mismatch(word, expected, actual);
            }
        }
        ctx.done(memory.len());
    }
    Ok(())
}

/// Random data, then its complement, so that every bit holds both values.
fn random(memory: &mut [u64], ctx: &mut Ctx<'_>) -> Result<(), Stopped> {
    for invert in [0, u64::MAX] {
        let mut stream = Stream::new(ctx.seed);
        fill_with(memory, ctx, || stream.next() ^ invert);
        ctx.checkpoint(memory)?;
        let mut stream = Stream::new(ctx.seed);
        verify_with(memory, ctx, || stream.next() ^ invert);
    }
    Ok(())
}

/// The whole memory filled with one byte value at a time. A complete sequence is 256 values;
/// each round does 16 of them, so 16 rounds cover the sequence.
fn block_seq(memory: &mut [u64], ctx: &mut Ctx<'_>) -> Result<(), Stopped> {
    let round = ctx.round;
    for byte in (0..=u8::MAX).filter(|byte| u64::from(byte % 16) == round % 16) {
        fill_and_verify(memory, ctx, u64::from(byte) * 0x0101_0101_0101_0101)?;
    }
    Ok(())
}

/// Moving inversions: every pass checks the value left by the pass before and writes the
/// complement, once upwards and once downwards.
fn moving_inv(memory: &mut [u64], ctx: &mut Ctx<'_>) -> Result<(), Stopped> {
    for pattern in [0, 0x5555_5555_5555_5555, mix(ctx.seed, 0)] {
        memory.fill(pattern);
        ctx.done(memory.len());
        ctx.checkpoint(memory)?;
        for word in memory.iter_mut() {
            let actual = *word;
            if actual != pattern {
                ctx.mismatch(word, pattern, actual);
            }
            *word = !pattern;
        }
        ctx.done(memory.len());
        ctx.checkpoint(memory)?;
        for word in memory.iter_mut().rev() {
            let actual = *word;
            if actual != !pattern {
                ctx.mismatch(word, !pattern, actual);
            }
            *word = pattern;
        }
        ctx.done(memory.len());
        ctx.checkpoint(memory)?;
        verify_with(memory, ctx, || pattern);
    }
    Ok(())
}

/// A single one, and a single zero, in every word. Each round does 8 of the 64 positions.
fn walking_bits(memory: &mut [u64], ctx: &mut Ctx<'_>) -> Result<(), Stopped> {
    let round = ctx.round;
    for bit in (0..u64::BITS).filter(|bit| u64::from(bit % 8) == round % 8) {
        fill_and_verify(memory, ctx, 1 << bit)?;
        fill_and_verify(memory, ctx, !(1 << bit))?;
    }
    Ok(())
}

/// Random data copied from one half to the other and back inverted: block-copy traffic, with
/// reads and writes on different addresses at the same time.
fn mirror_copy(memory: &mut [u64], ctx: &mut Ctx<'_>) -> Result<(), Stopped> {
    let half = memory.len() / 2;
    let (first, rest) = memory.split_at_mut(half);
    let second = &mut rest[..half];

    let mut stream = Stream::new(ctx.seed);
    fill_with(first, ctx, || stream.next());
    ctx.checkpoint(first)?;
    second.copy_from_slice(first);
    ctx.done(half);
    ctx.checkpoint(second)?;
    let mut stream = Stream::new(ctx.seed);
    verify_with(second, ctx, || stream.next());

    for word in second.iter_mut() {
        *word = !*word;
    }
    ctx.done(half);
    ctx.checkpoint(second)?;
    first.copy_from_slice(second);
    ctx.done(half);
    ctx.checkpoint(first)?;
    let mut stream = Stream::new(ctx.seed);
    verify_with(first, ctx, || !stream.next());
    Ok(())
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 { a } else { gcd(b, a % b) }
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
            *word = value(block, offset);
        }
    }
    ctx.done(blocks * BLOCK);
    ctx.checkpoint(&mut memory[..blocks * BLOCK])?;
    let step = coprime_step(blocks, 382);
    for visit in 0..blocks {
        let block = visit * step % blocks;
        for (offset, word) in memory[block * BLOCK..][..BLOCK].iter().enumerate() {
            let expected = value(block, offset);
            let actual = *word;
            if actual != expected {
                ctx.mismatch(word, expected, actual);
            }
        }
    }
    ctx.done(blocks * BLOCK);
    Ok(())
}

/// All ones, then all zeros, left alone for a while before reading back: finds cells that do
/// not keep their charge.
fn hold(memory: &mut [u64], ctx: &mut Ctx<'_>) -> Result<(), Stopped> {
    for pattern in [u64::MAX, 0] {
        memory.fill(pattern);
        ctx.done(memory.len());
        ctx.wait(ctx.hold / 2)?;
        ctx.checkpoint(memory)?;
        verify_with(memory, ctx, || pattern);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::report::{ErrorRecord, Shared};

    const WORDS: usize = 8 * BLOCK;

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

    fn run(test: &Test, round: u64, flip: Option<Flip>) -> Outcome {
        let shared = Shared::silent();
        let mut memory = vec![0u64; WORDS];
        let mut checkpoints = 0;
        let mut flipped_address = None;
        let mut hook = |live: &mut [u64]| {
            if let Some(flip) = flip
                && flip.checkpoint == checkpoints
            {
                let index = flip.word % live.len();
                live[index] ^= 1 << flip.bit;
                flipped_address = Some(ptr::from_ref(&live[index]) as usize);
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
        for test in &TESTS {
            let checkpoints = run(test, 3, None).checkpoints;
            for checkpoint in 0..checkpoints {
                for (word, bit) in [(0, 0), (WORDS / 2 + 7, 63), (WORDS - 1, 17), (123, 31)] {
                    let outcome = run(
                        test,
                        3,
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
                    assert!(outcome.errors >= 1, "nothing reported: {at}");
                    let flipped = outcome.flipped_address.expect("the hook ran");
                    let found = outcome.records.iter().any(|record| {
                        // The copy test finds a flip in the source at the destination address.
                        let same_place = record.address == flipped || test.name == "mirror_copy";
                        record.expected ^ record.actual == 1 << bit && same_place
                    });
                    assert!(found, "wrong report: {at}: {:?}", outcome.records);
                }
            }
        }
    }

    #[test]
    fn a_stopping_run_ends_at_the_next_checkpoint() {
        for test in &TESTS {
            let shared = Shared::silent();
            shared.request_stop();
            let mut memory = vec![0u64; WORDS];
            let mut ctx = Ctx::new(&shared, 0, test.name, 0, 42, Duration::ZERO);
            assert!((test.run)(&mut memory, &mut ctx).is_err(), "{}", test.name);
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
