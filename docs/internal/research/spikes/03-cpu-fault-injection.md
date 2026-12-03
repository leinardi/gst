# Spike 1c: fault injection into the CPU engines

Run on 2026-12-02 on the development machine (Ryzen 9 5950X, kernel 7.0), outside the Flatpak
sandbox. Tooling: [spikes/cpu-fault-injection](../../../../spikes/cpu-fault-injection/README.md).

No core of this CPU could be made to fail
([02-cpu-engines-unstable.md](02-cpu-engines-unstable.md)), so the reporting path of the engines
is validated with software faults instead: when one bit goes wrong inside a running, unmodified
engine, does the engine say so, how, and how fast?

**What this does and does not show.** It shows that an error which reaches the engine's data is
reported, and what the report looks like. It does not show how readily an engine's load provokes
an error on a marginal CPU; that would need a failing core.

## Method

For each trial the engine is started pinned to one core. After a random 2 to 8 s, one of its
running threads is stopped with `ptrace`, one bit is flipped, and the thread continues.

| Mode | What is flipped | Models |
| --- | --- | --- |
| control | nothing; the thread is only stopped and continued | the method itself |
| simd | one bit of XMM0 to 15, or YMM when the thread uses AVX | a wrong result of a computation |
| mem | one bit of a non-zero 8-byte word of the writable memory | a wrong value stored or loaded |
| gpr | one bit of a general-purpose register | wrong pointers, counters, branches |

Outcomes: **detected** (the engine reported a wrong result), **crash** (the engine died from a
signal), **masked** (the engine finished without complaint) and **error** (the run could not be
judged, in practice a hang).

"Masked" is not "missed". Many registers hold nothing that is still needed, much memory is no
longer read, and a flip in the lowest bits of a number is rounded away. For Mlucas and mprime,
which compare a final result with a known value, a flip that changes the result cannot go
unnoticed, so their masked trials are harmless flips by construction. The interesting numbers are
the control row, the ways of reporting and the delays, not the detection percentage.

Engines: Mlucas SSE2 and AVX2 (self-tests at FFT lengths 8K to 512K), OpenDCDiag (all tests in
rotation), and mprime 30.19 in SSE and FMA3 mode as the reference. 12 trials ran in parallel on 12
cores, 588 trials in total.

## Results

| Engine | Mode | Trials | Detected | Crash | Masked | Hang | Delay, median / max |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Mlucas SSE2 | control | 12 | 0 | 0 | 12 | 0 |  |
|  | simd | 60 | 16 | 3 | 41 | 0 | 4.1 / 5.4 s |
|  | mem | 48 | 23 | 0 | 25 | 0 | 1.4 / 5.0 s |
|  | gpr | 24 | 2 | 10 | 11 | 1 | 1.7 / 2.7 s |
| Mlucas AVX2 | control | 12 | 0 | 0 | 12 | 0 |  |
|  | simd | 60 | 21 | 0 | 39 | 0 | 2.0 / 3.3 s |
|  | mem | 48 | 17 | 1 | 30 | 0 | 1.6 / 3.8 s |
|  | gpr | 24 | 2 | 8 | 13 | 1 | 1.8 / 3.2 s |
| OpenDCDiag | control | 12 | 0 | 0 | 12 | 0 |  |
|  | simd | 60 | 18 | 0 | 41 | 1 | see below |
|  | mem | 48 | 32 | 0 | 16 | 0 |  |
|  | gpr | 24 | 19 | 0 | 5 | 0 |  |
| mprime SSE | control | 6 | 0 | 0 | 6 | 0 |  |
|  | simd | 36 | 16 | 0 | 20 | 0 | 0.5 / 0.8 s |
|  | mem | 24 | 13 | 1 | 10 | 0 | 0.6 / 0.9 s |
|  | gpr | 12 | 1 | 3 | 8 | 0 | 0.9 s |
| mprime FMA3 | control | 6 | 0 | 0 | 6 | 0 |  |
|  | simd | 36 | 13 | 0 | 23 | 0 | 0.5 / 0.9 s |
|  | mem | 24 | 7 | 0 | 17 | 0 | 0.6 / 0.9 s |
|  | gpr | 12 | 1 | 5 | 6 | 0 | 0.2 s |

SIMD flips made while the thread was executing the engine's own code (not a library), noticed as
an error or a crash:

| Mlucas SSE2 | Mlucas AVX2 | OpenDCDiag | mprime SSE | mprime FMA3 |
| --- | --- | --- | --- | --- |
| 19 of 42 (45 %) | 21 of 42 (50 %) | 18 of 47 (38 %) | 16 of 36 (44 %) | 13 of 36 (36 %) |

None of the 36 SIMD flips made while Mlucas was outside its own code (in libc) was noticed, as
expected: a thread that waits or copies memory holds no intermediate result in those registers.

## Findings

1. **No false alarms.** All 48 control trials were clean, so stopping and continuing a thread
   does not disturb any engine.
2. **Every engine reports injected errors, at a similar rate.** With 36 to 47 trials per engine
   the percentages above have a wide margin (roughly 15 points either way), and they overlap.
   There is no sign that Mlucas checks less than mprime.
3. **mprime is the fastest to report**: under 1 s, because it checks every iteration. Mlucas
   reports when the current radix set ends: up to 5.4 s here, longer at large FFT lengths.
4. **Mlucas reports through two paths, and neither is an exit code.** The exit code was 0 in
   every non-crash case.
   - 72 of 81 detections: a radix set exceeded the round-off limit and was dropped. Mlucas
     prints `Excessive level of roundoff error detected - this radix set will not be used` and
     then an `INFO` line with a lower count, such as
     `INFO: 4 of 5 radix-sets at FFT length 128 K passed`. For Mlucas this is a tuning result,
     not an error; it only becomes a failure by comparison with what a stable CPU gives.
   - 9 of 81: the final residue differed: `***   Res64 Error   ***` with `current` and
     `should be` values. The summary line is again an `INFO` line with a lower count.
5. **Mlucas can hang.** The same flip (a zero in `r12` turned into a large number while inside
   libc) hung both builds: `pthread_cond_wait: : Success` in the output, then no progress and
   no exit. The injector gave up after 140 s.
6. **Crashes are frequent with pointer faults**: 18 of 48 general-purpose register flips killed
   Mlucas (signals 11, 6 and 7), 8 of 24 killed mprime. A crash is a detection, and it has to
   be attributed to the core that was under test.
7. **OpenDCDiag contains its own crashes and reports the most detail.** Its tests run in child
   processes, so the engine never died; a broken test is a reported failure. A miscompare
   names the test, the logical CPU, the seed, and for the data the address, expected and actual
   values and the bit mask:

   ```yaml
   result: fail
   fail: { cpu-mask: 'X', time-to-fail: 30.552, seed: 'AES:5fef7f2c...' }
   ...
       data-miscompare:
        description: 'Matrix V'
        actual:      '0xbccc2fee (-0x1.985fdcp-6)'
        expected:    '0xbccc2fef (-0x1.985fdep-6)'
        mask:        '0x00000001'
   ```

8. **OpenDCDiag kept running after a failure** although `-F` (stop after the first failure) was
   given: the failure was in the log about 6 s into one run, and the process ended at its 20 s
   limit. The 13 to 18 s "delays" measured for it are therefore the remaining run time, not the
   time to report. Why `-F` had no effect was not investigated at the time. It is the retest
   of a failed test, which `--retest-on-failure=0` turns off: see
   [spike 5](07-engine-modules.md). One trial also overran its time limit and had to be
   killed.

## Consequences for the application

- **Parse, never trust the exit code.** For Mlucas the verdict comes from the residue error
  lines and from the number of accepted radix sets. For OpenDCDiag it comes from the YAML log,
  read while the engine runs, and the app stops the engine itself at the first failure.
- **The round-off path needs a reference that does not come from the machine under test.**
  The spike recorded "what a stable CPU gives" on the same machine, which is circular for a real
  user. The computation is deterministic for a given binary, so either the expected counts ship
  with the app, or the app only uses FFT lengths and exponents where every radix set is accepted
  (8K and 64K to 4096K in these builds), so that any round-off message is an error. To be
  settled when the Mlucas integration is designed.
- **A watchdog on progress is required** for every engine: no output or no completed unit of
  work within a bound means "hang", which is a failure of the core under test.
- **A crash of the engine is a result**, with the signal recorded.
- Mlucas' self-test mode is a tuning tool put to another use. Its production mode (a test
  driven by a work file, with the Gerbicz check and save files) may report errors more directly.
  Not examined.

## Limits

- Bit flips are a model. A marginal core produces errors in particular instructions under
  particular conditions; whether an engine's load triggers them is not measured here.
- Trials ran outside the Flatpak sandbox; `ptrace` is blocked inside it. The engines themselves
  are unchanged, so their reporting is the same.
- Sample sizes are small, and the register and bit were drawn uniformly, not by how long a
  register stays in use.
- AVX-512 builds and large FFT lengths were not part of the campaign.
