# Spike 1a: CPU engines in the sandbox, stable baseline

Run on 2026-12-01 on the development machine (Ryzen 9 5950X, kernel 7.0), which was in normal
desktop use at the time. It answers the first half of the CPU engine validation proposed in
[01-engine-survey.md](../01-engine-survey.md): do Mlucas and OpenDCDiag build and run, pinned
per core, inside an unprivileged Flatpak? The second half, whether they catch an unstable CPU,
is not done (see "Not covered").

## Setup

- Sandbox: `flatpak run --sandbox` on the GNOME 51 runtime, with read-write access to one
  scratch directory and no other permission.
- **Mlucas** v20.1.1 at commit `de5f779`, built inside `org.gnome.Sdk//51` (GCC 16.2) with
  `makemake.sh avx2 no_gmp` and `makemake.sh sse2 no_gmp`. Each build took under 20 s on 32
  threads. Binaries: 12 MB (AVX2) and 27 MB (SSE2), unstripped.
- **OpenDCDiag** at the head of its main branch, built on the host by the research pass (C++23,
  Meson) and run in the sandbox unchanged. Not yet built inside the SDK.

## Results

### Mlucas, one physical core at a time

Command per core: `Mlucas -fft 64 -iters 1000 -cpu N`. This runs 1000 squaring iterations for
each of the 5 radix sets available at a 64K FFT length and compares the residues with the
precomputed ones. Frequency is `scaling_cur_freq` of the pinned CPU sampled every 100 ms.

| Core | Preferred-core rank | SSE2 pass | SSE2 ms | SSE2 max MHz | AVX2 pass | AVX2 ms | AVX2 max MHz |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 0 | 236 | 5/5 | 2674 | 4739 | 5/5 | 1542 | 4728 |
| 1 | 226 | 5/5 | 2675 | 4635 | 5/5 | 1544 | 4622 |
| 2 | 206 | 5/5 | 2674 | 4576 | 5/5 | 1544 | 4552 |
| 3 | 236 | 5/5 | 2674 | 4744 | 5/5 | 1542 | 4716 |
| 4 | 216 | 5/5 | 2775 | 4586 | 5/5 | 1543 | 4574 |
| 5 | 231 | 5/5 | 2672 | 4658 | 5/5 | 1544 | 4761 |
| 6 | 211 | 5/5 | 2776 | 4615 | 5/5 | 1542 | 4570 |
| 7 | 221 | 5/5 | 2774 | 4593 | 5/5 | 1542 | 4562 |
| 8 | 201 | 5/5 | 2885 | 4570 | 5/5 | 1649 | 4518 |
| 9 | 196 | 5/5 | 2779 | 4582 | 5/5 | 1544 | 4521 |
| 10 | 171 | 5/5 | 2779 | 4504 | 5/5 | 1647 | 4442 |
| 11 | 176 | 5/5 | 2778 | 4499 | 5/5 | 1647 | 4483 |
| 12 | 191 | 5/5 | 2778 | 4531 | 5/5 | 1545 | 4487 |
| 13 | 186 | 5/5 | 2776 | 4532 | 5/5 | 1647 | 4513 |
| 14 | 181 | 5/5 | 2779 | 4472 | 5/5 | 1648 | 4436 |
| 15 | 166 | 5/5 | 2881 | 4488 | 5/5 | 1546 | 4438 |

- All 32 runs passed, exit code 0.
- **Pinning works in the sandbox** (`-cpu N`, plain `sched_setaffinity`), and a single pinned
  thread reaches boost frequency: 4.4 to 4.75 GHz, against a 3.4 GHz base clock.
- The frequency reached follows `amd_pstate_prefcore_ranking`: the two cores ranked 236 reach
  about 4.74 GHz, the core ranked 166 about 4.49 GHz. The ranking is a usable hint for the core
  grid.
- The SSE2 build is about 1.8 times slower and reaches the same or slightly higher frequency, so
  it is a valid "light load" mode.
- A whole cycle over 16 cores with both builds took 70 s.
- Machine-check counters in `/proc/interrupts` (`MCE`, `THR`, `TRM`) stayed at 0. `MCP`, the
  periodic poll, is a non-zero count that did not change during the run and is not an error
  count.

### OpenDCDiag, one core

Command: `opendcdiag --cpuset=c5 -T 20s --strict-runtime -Y -o run.yaml`.

- Exit code 0, final line `exit: pass`, 21 s.
- The YAML log has one entry per test run with `result: pass|skip|fail`, the seed, the iteration
  and timestamps. The Intel-only tests (`ifs`, `ifs_array_bist`) report
  `result: skip` with a reason.
- 22 tests are listed by `--list-tests`.
- The time options (`-T`, `-t`, `--strict-runtime`) make the run length controllable, which
  suits per-core dwell times.

### Mlucas at other FFT lengths, and how it reports problems

Found while preparing the stage 2 tooling ([spikes/cpu-engine-validation](../../../../spikes/cpu-engine-validation/README.md)):

- **The exit code is 0 whatever the outcome.** A result has to be read from the output.
- **Round-off rejections happen on a stable CPU.** The self-test uses the largest exponent an
  FFT length allows, so some radix sets exceed the round-off limit by design: at 16K only 1 of
  3 radix sets is accepted, at 32K 3 of 4 (AVX2) or 4 of 4 (SSE2). The residues still match.
  At 8K, 64K, 128K, 256K and 512K all sets pass.
- So "N of M radix sets passed" is only meaningful against a baseline recorded on the same
  CPU. A hard error is a different message: `Res64 Error` (also `Res35m1`, `Res36m1`) when the
  residue differs from the precomputed one, or `Error detected - this radix set will not be
  used`.
- Time for one length with all its radix sets, AVX2, one core: 0.4 s at 8K, 3.4 s at 128K, 22 s
  at 512K, 62 s at 1024K, 112 s at 2048K.

mprime 30.19 was also run on one stable core for 40 s in SSE and FMA3 mode, as the reference for
stage 2: no errors, and its settings select the instruction set as expected.

## What this settles

- Both engines run unprivileged in the Flatpak sandbox and can be pinned to one core.
- Mlucas is a trivial Flatpak module (a shell script and a C compiler, no dependencies when
  built with `no_gmp`).
- A per-core cycle is cheap: a few seconds per core is enough for a complete, verified unit of
  work.

## Not covered

- **Detection.** Nothing here shows that either engine catches an unstable core. That needs a
  deliberately unstable setting (Curve Optimizer set at run time through the out-of-tree
  `ryzen_smu` module, as root) and mprime as the reference.
- **Real failures.** No residue mismatch has been seen yet, only read in the source. The output
  is plain text and needs parsing.
- **Longer and larger runs.** Only the 64K FFT length (fits in the core's cache) was run. Larger
  lengths that reach into RAM, the `-s` self-test suites, multi-threaded runs and SMT sibling
  pairs are untested. Each Mlucas start also repeats a short initialisation, so a long test
  needs either many invocations or a larger iteration count.
- **AVX-512** builds (no such CPU here) and the build with GMP.
- **OpenDCDiag built inside the SDK**, where Eigen and Boost headers have to be added as modules.
- A quiet machine: the system was under other load, so times and frequencies are indicative.
