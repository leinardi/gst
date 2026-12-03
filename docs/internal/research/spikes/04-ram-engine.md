# Spike 2: RAM engine prototype and fault injection

Run on 2026-12-02 on the development machine (Ryzen 9 5950X, 4 x 16 GiB DDR4-3600, kernel 7.0,
16 GiB of swap, systemd-oomd active). Tooling:
[spikes/ram-engine](../../../../spikes/ram-engine/README.md).

[01-engine-survey.md](../01-engine-survey.md) recommends a native Rust memory engine, because
memtester tests only 8 MiB without root. This spike builds a prototype of that engine and
answers: does it work without locking the memory, how fast is it, does it report a wrong bit
correctly, and is Mozilla's `memtest` crate worth building on?

**What this does and does not show.** The memory of this machine is stable and its timings
were left alone, by decision. All errors here are injected by software. That shows that a wrong
bit in the tested memory is reported, with which details and how fast. It does not show how
well the tests provoke errors on marginal memory, or which test finds them first; that needs a
machine with unstable memory settings.

## The prototype

`ramspike`, about 1250 lines of Rust including its unit tests, with `libc` as the only
dependency of the engine itself:

- One anonymous mapping, sized from `MemAvailable` less a reserve (10 % of the RAM, at least
  1 GiB) or given explicitly. One thread per CPU, each with its own part of the mapping.
- `mlock` is tried and expected to fail; `madvise(MADV_HUGEPAGE)` asks for huge pages;
  `oom_score_adj` is raised to 1000.
- Eight tests. Every one can recompute the value each word must hold, so an error carries the
  address, the expected and the actual value, and what a second read of the word gave.

  | Test | Passes per round | Origin of the idea |
  | --- | --- | --- |
  | `own_address` | 4 | memtest86+, `memtest` crate |
  | `mirror_copy` | 3 | TestMem5 "MirrorMove", stressapptest |
  | `random` | 4 | all testers |
  | `jump` | 2 | TestMem5 patterns with jumps |
  | `block_seq` | 32 | memtester Block Sequential, 16 of its 256 values per round |
  | `moving_inv` | 12 | memtest86+ moving inversions |
  | `walking_bits` | 32 | memtester walking ones and zeros, 8 of 64 positions per round |
  | `hold` | 4 | memtest86+ bit fade, TestMem5 refresh check |

  A round is 93 passes over the memory. `block_seq` and `walking_bits` rotate through their
  patterns from round to round, so that a round stays short and the complete sequences are
  covered after 16 and 8 rounds.
- A monitor reports progress once a second and stops the run when the tested memory goes to
  swap or the system reports memory pressure.
- JSON events on stdout and an exit status (0 pass, 1 errors, 2 could not start, 3 stopped by
  swap or pressure), as a sketch of the protocol between the application and its worker.

## Results

### Without locking

| Run | Round | Moved | Huge pages | Swap | Pressure | Least `MemAvailable` |
| --- | --- | --- | --- | --- | --- | --- |
| 8 GiB (13 % of RAM), 32 threads | 27.0 s | 744 GiB | 8.0 GiB | 0 | 0 | 33.6 GiB |
| 24 GiB (40 % of RAM), 32 threads | 89.3 s | 2232 GiB | 24.0 GiB | 0 | 0 | 17.2 GiB |

`mlock` failed as expected ("Cannot allocate memory") and nothing depended on it. All of the
mapping was backed by huge pages (system setting `madvise`), and none of it went to swap. The
24 GiB round includes the 10 s of the hold test. No test reported an error in any run without
injection, which covers more than 9000 GiB of traffic.

The default size was not run: with 41.6 GiB available it would be 35.5 GiB, 59 % of the RAM,
and a round would take about 2 minutes (estimate from the rates below). The rest is what the
desktop session uses, so the share is higher on a machine that is not otherwise in use.

### Throughput

One round on 8 GiB, hold test without waiting, by number of threads:

| Threads | 1 | 2 | 4 | 8 | 16 | 32 |
| --- | --- | --- | --- | --- | --- | --- |
| Round, seconds | 48.1 | 31.5 | 27.1 | 27.2 | 26.2 | 27.0 |
| GiB/s | 15.5 | 23.6 | 27.5 | 27.4 | 28.4 | 27.6 |

The memory bus is saturated with 4 threads. More threads add heat and concurrent streams, not
traffic.

GiB/s per test:

| Test | 1 thread | 4 threads |
| --- | --- | --- |
| `own_address` | 18.8 | 28.2 |
| `mirror_copy` | 8.2 | 20.5 |
| `random` | 5.1 | 19.4 |
| `jump` | 5.3 | 17.5 |
| `block_seq` | 18.6 | 29.0 |
| `moving_inv` | 19.2 | 23.6 |
| `walking_bits` | 18.5 | 28.4 |
| `hold` (no wait) | 20.7 | 27.1 |

Tests that compute a value per word are limited by the CPU on one thread and by the memory
from four threads on. A complete Block Sequential sequence, 256 values, would take about 2.5
minutes on 8 GiB.

**Huge pages make no difference to the speed.** The same round with `--no-huge-pages` took
26.7 s with 32 threads and 27.8 s with 4. Their remaining benefit is that 2 MiB of virtual
addresses are 2 MiB of contiguous physical memory.

### Fault injection

Three levels, all with zero errors that were not injected:

**Unit tests, at every verification.** Each test calls a checkpoint between writing and
verifying. The unit tests flip one bit there: 52 checkpoints in the eight tests, four words
and bit positions each, 208 flips. Every flip is reported with the right bit, and with the
address of the flipped word (the copy test reports the destination of the copy). The same
tests pass in a release build.

**From outside, one flip** (`flip.py --mode transient`): the release binary runs on 2 GiB with
8 threads; every 0.25 s the process is stopped, one bit of one random word is flipped through
`/proc/PID/mem`, and the process continues.

| Test running at the flip | Flips | Reported |
| --- | --- | --- |
| `own_address` | 10 | 4 (40 %) |
| `mirror_copy` | 7 | 3 (43 %) |
| `random` | 13 | 10 (77 %) |
| `jump` | 11 | 4 (36 %) |
| `block_seq` | 108 | 51 (47 %) |
| `moving_inv` | 39 | 32 (82 %) |
| `walking_bits` | 97 | 48 (49 %) |
| `hold` | 115 | 112 (97 %) |
| **All** | **400** | **264 (66 %)** |

The engine printed 265 errors: every one matches a flip in address and bit (one flip was
reported twice), and it ended with "fail" and exit status 1. Reports came after 0.07 s
(median), 1.04 s at most.

Not reported is not missed. A flip that lands after a word was verified is overwritten by the
next write; no tester can see it. With "write everything, then verify everything" a word waits
for its verification half of the time, hence about 50 %. Moving inversions verify a word just
before writing it again, so a word is nearly always waiting: 82 %. During the hold test all
words wait.

**From outside, a stuck bit** (`flip.py --mode stuck`): one bit of one random word is forced
to 0 or to 1 every 10 ms, like a cell that cannot hold the other value, until the engine
reports it.

|  | Own tests (2 GiB) | `memtest` crate (256 MiB) |
| --- | --- | --- |
| Stuck bits | 200 | 60 |
| Reported | 200 | 60 |
| Delay, median | 0.15 s | 0.03 s |
| Delay, 90 % within | 1.09 s | 0.11 s |
| Delay, longest | 2.86 s | 0.75 s |

Every stuck bit was reported, whichever test was running when it appeared, and by every one of
the eight tests at least 6 times. The delays are not comparable between the columns: a pass
over the crate's smaller memory is 8 times shorter. On real memory the delay scales with the
size: a stuck bit waits for the next pass in which the test expects the other value, at most a
few passes, which is seconds on 32 GiB.

### The memtest crate

Run through the same threads (`--backend crate`), each thread calling the crate's runner on
its part of the memory:

- **Detection is equivalent.** Transient flips: 192 of 300 reported (64 %), none unexplained.
  Stuck bits: 60 of 60. Three more reports came from its block-move test, which names the
  address the wrong word was moved to; thread, bit and time match a stuck bit each.
- **Speed is equivalent per pass.** Its Block Sequential took 155 s on 8 GiB for all 256
  values, against 158 s extrapolated for the prototype.
- **A round is 16 times longer**: 427 s on 8 GiB against 27 s, because every test runs its
  complete sequence. Block Sequential and the walking inversions are 315 s of that.
- **Not built for this use** (from its source): a test returns at the first wrong word, so
  there is no error count, no bit histogram, and the rest of the memory is not checked in that
  test; no progress and no way to stop inside a test, which is minutes on a full memory; a
  timeout that predicts whether a test will finish; its own threads and locking, to be
  switched off. It brings 44 more crates into the build.

### In the Flatpak sandbox

`flatpak run --sandbox` with the GNOME 51 runtime and no added permission but read access to
the binary: the 8 GiB round took 26.3 s (28.3 GiB/s), all in huge pages, `mlock` refused in the
same way, `oom_score_adj` raised. Nothing the engine needs is blocked.

### Backing off

Neither condition can be provoked for real without disturbing the desktop, so both paths were
triggered artificially:

- **Pressure**: with the threshold below zero the run ended after the first second with
  "aborted, memory pressure" and exit status 3.
- **Swap**: 1 GiB tested inside a cgroup limited to 300 MiB (`systemd-run --user --scope
  -p MemoryHigh=300M`). After the first second 750 MiB of the tested memory was in swap, and
  the run was aborted with "swapping" and exit status 3.

Two weaknesses showed:

- **Stopping took 5.7 s.** The workers look at the stop request only between passes, and a
  pass over swapped memory crawls.
- **One sample per second is slow.** The threshold of 64 MiB was passed more than ten times
  over before the first sample. System-wide pressure was still 0.00 at that moment; it does
  not see trouble that is confined to one cgroup.

### On the Intel laptop

Added on 2026-12-02: the same binary on a Core i7-13700H with 2 x 32 GiB DDR5-4800, 20
threads, no swap, 58 GiB available.

| Threads | 1 | 2 | 4 | 8 | 20 |
| --- | --- | --- | --- | --- | --- |
| Round on 8 GiB, seconds | 47.2 | 28.4 | 17.9 | 16.1 | 14.6 |
| GiB/s | 15.8 | 26.2 | 41.5 | 46.2 | 51.1 |

Here the speed still grows up to 20 threads; four threads reach 81 % of it. In the sandbox the
round took the same 14.6 s.

**The default size** was 52.4 GiB, 85 % of the RAM:

- **First attempt: aborted after 6 s, "memory pressure".** 25 GiB of the available memory
  was page cache. Filling the mapping made the kernel drop it, tasks stalled while it did, and
  the pressure reached 10.6 %, above the limit of 10 %. Only half of the mapping had got huge
  pages by then. Nothing was wrong with the machine: the back-off reacted to the cost of
  handing over memory that `MemAvailable` had promised.
- **Second attempt, 75 s later: pass.** The cache was gone. One round took 104.5 s, 4873 GiB
  moved at 46.7 GiB/s, 51.9 GiB in huge pages, pressure 3.1 % at most, `MemAvailable` down to
  6.1 GiB as intended. systemd-oomd did nothing.

### On a second laptop

Added on 2026-12-02: Core i7-6600U (2 cores, 4 threads), 2 x 16 GiB DDR4-2133, Ubuntu 24.04.

- **Speed**: 8.9 GiB/s with one thread, 13.3 with two, 14.5 with four.
- **Locking worked here.** This system allows an eighth of the RAM to be locked, not 8 MiB,
  and a 2 GiB run reported its memory as locked, on the host and in the sandbox.
- **The default size**, 25.1 GiB or 80 % of the RAM, behaved as on the first laptop: the
  first attempt was aborted after 8 s for memory pressure (10.5 %) while the kernel gave up
  its page cache; the second passed in 172.7 s, all in huge pages, pressure 2 % at most,
  `MemAvailable` down to 3.1 GiB, nothing in swap, systemd-oomd silent.

## Consequences for the application

1. **Build the engine natively; do not depend on the `memtest` crate.** The crate finds the
   same faults at the same speed, but its interface does not give counts, progress or
   cancellation, and the tests are a small part of the work. It stays the reference for the
   pattern set. This settles the open point of section 2.5 of the survey.
2. **Locking is not needed** for the test to run, to be fast, or to cover a large share of the
   memory. A privileged path for `mlock` has no evidence in its favour so far. Where the
   system allows more than 8 MiB, lock that much and say so.
3. **How many threads the memory can use depends on the machine.** Four threads move as
   much memory as 32 on the DDR4 desktop; on the DDR5 laptop the speed grows up to all 20.
   One thread per core is the default: it is never slower, and it adds the CPU load and heat
   of a stability test, which is the TestMem5 convention; fewer threads are an
   option for a "memory only" test. The many-instances trick of the memtester days was needed
   for coverage, and one mapping covers everything.
4. **Keep rounds short and rotate patterns.** A round of two minutes on the whole memory
   gives the user a result per test early, and the complete sequences over several rounds.
   The test selection and order stay configurable; whether Block Sequential deserves its
   early place can only be told on unstable memory.
5. **Prefer "verify, then write the next value" where the test allows it.** It halves the
   traffic per pattern and keeps every word under verification all the time, which is what
   catches a bit that flips once (82 % against 47 %). Block Sequential and the walking bits
   can chain their patterns that way.
6. **The worker is a separate process, and stops promptly.** It checks the stop request every
   few MiB, not once per pass; the application can kill it when it does not answer; and it is
   the process the kernel kills first when memory runs out. A killed worker is "aborted",
   never a memory error.
7. **Fill slowly, then back off fast.** Take the memory in steps and let the pressure pace
   the filling: pressure while the kernel gives up its page cache is expected and passes.
   After the filling, sample swap and pressure several times a second and compare with the
   level before the test, since the 10 s average remembers what happened earlier. The sandbox
   hides the application's own cgroup ([06-data-coverage.md](06-data-coverage.md)), so the
   pressure of the whole system is all there is.
8. **The error record**: virtual address, expected, actual, differing bits, result of the
   second read, test and thread; for copy tests both addresses. Details for the first few
   hundred errors, counts and the histogram of bit positions for all.
9. **Huge pages are optional.** Ask for them, report whether they were granted, do not depend
   on them.

## Not done

- **Unstable memory.** No run against bad timings, so no ranking of the tests by how fast
  they find real errors, and no comparison with memtester as root or with stressapptest
  (neither is installed here).
- **A real shortage of memory.** The default size ran on the idle laptop only; on the
  desktop the largest run was 24 GiB. What systemd-oomd does when the test and a busy desktop
  compete, or when memory goes to swap for real, was not tried.
- **Memory with ECC, other platforms.** One machine, DDR4, x86-64.
- **NUMA placement**, which the sandbox blocks anyway (`mbind`).

## Reproducing

```bash
cd spikes/ram-engine
cargo test                 # the flips at every checkpoint
./measure.sh               # throughput, crate comparison, fault injection: about 35 minutes

# In the sandbox (any installed application with a current runtime will do):
flatpak run --sandbox --filesystem="$PWD/target/release:ro" \
    --command="$PWD/target/release/ramspike" com.leinardi.gx52.Devel --size-mib 8192

# Backing off:
./target/release/ramspike --size-mib 1024 --secs 30 --max-psi -1
systemd-run --user --scope -p MemoryHigh=300M \
    ./target/release/ramspike --size-mib 1024 --threads 2 --secs 60
```

Raw results of this run: `~/.cache/gst-spike/ram` (`measure.log`, one `.jsonl` per run,
`flip.tsv` with one line per injected fault).
