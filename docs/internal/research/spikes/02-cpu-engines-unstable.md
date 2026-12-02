# Spike 1b: CPU engines on an unstable core

Status: closed without a failing core, 2026-12-02. Second half of the CPU engine validation; the stable baseline is in
[01-cpu-engines-baseline.md](01-cpu-engines-baseline.md). Tooling and how to run it:
[spikes/cpu-engine-validation](../../../../spikes/cpu-engine-validation/README.md).

Question: do Mlucas and OpenDCDiag notice an unstable core, and how fast compared with mprime
(Prime95)? The unstable condition is a negative Curve Optimizer offset set at run time on one
core of the development machine (Ryzen 9 5950X, all offsets 0 in the BIOS).

## Run 1, 2026-12-01: core 0, offsets -10 to -30

Core 0 is one of the two cores the kernel ranks highest. Each engine ran for 180 s per offset,
pinned to CPU 0, with the rest of the system kept off the core.

| Offset | mprime SSE | mprime AVX2 | Mlucas SSE2 | Mlucas AVX2 | OpenDCDiag |
| --- | --- | --- | --- | --- | --- |
| -10 | pass | pass | pass | pass | pass |
| -15 | pass | pass | pass | pass | pass |
| -20 | pass | pass | pass | pass | pass |
| -25 | pass | pass | pass | pass | pass |
| -30 | pass | pass | pass | pass | pass |

No machine-check or threshold interrupts, no crash. mprime ran small FFTs (36K to 248K).

**No engine failed, the reference included, so this run says nothing yet about detection.**
Core 0 is stable at -30 for at least 3 minutes per load. That is short: CoreCycler's default is
6 minutes per core and users run it for hours.

What the run did establish:

- The tooling works end to end with root: module load by `insmod`, offset writes with
  read-back, isolation of the tested core through `AllowedCPUs`, engines started as the normal
  user in a separate scope, restore at the end.
- Highest frequency seen per run rose with the offset: from about 4.77 to 4.80 GHz at offset 0
  to 4.87 to 5.05 GHz at -30. Mlucas reached the highest values (5.05 GHz, SSE2, at -30),
  mprime with small FFTs the lowest (4.87 to 4.91 GHz): the lighter the load, the higher the
  boost.

## Do runtime offsets take effect?

Yes. `probe.sh` alternated core 0 between offset 0 and -15 under a light single-thread load,
6 rounds of 12 s per phase:

| Measure | Offset 0 | Offset -15 | Change per round |
| --- | --- | --- | --- |
| Frequency of CPU 0 | 4767 to 4781 MHz | 4831 to 4848 MHz | +50 to +78 MHz, mean +70 |
| Board CPU core voltage sensor | 1395 to 1403 mV | 1351 to 1363 mV | -34 to -52 mV, mean -45 |
| Package power (RAPL) | 86 to 88 W | 76 to 80 W | -6 to -10 W, mean -8.7 |

All three moved the same way in every round, far above the noise seen between identical phases
(about 2 MHz and 2 mV). So the SMU does not just store the value: the core runs faster at a
lower voltage. Precision Boost Overdrive did not have to be enabled in the BIOS for this.

## Change of strategy

Testing all engines at all offsets on one core took 75 minutes and produced only passes. The
informative runs are those on a core that fails, so the next step is a scan: every core at -30,
reference engine only, stopping at the first failure, then all engines on that core.

The reference load for the scan changes too. CoreCycler's defaults for Curve Optimizer testing
are Prime95 in SSE mode with **huge** FFTs (8960K and up) and a 1 s suspension every 10 s: a
light load at the highest boost frequency with changes between load and idle. Run 1 used small
FFTs, the maximum-heat preset, which reached the lowest boost frequency of all engines. The
tooling now has `mprime-sse-huge`, periodic suspension for mprime and Mlucas, and a large-FFT
Mlucas variant.

## Run 2, 2026-12-02: scan of all cores at -30

`./run.sh --scan`: every core in turn at -30, `mprime-sse-huge` only (SSE, FFT lengths from
8960K, suspended 1 s every 10 s), 180 s per core, best-ranked cores first.

| Core | 0 | 3 | 5 | 1 | 7 | 4 | 6 | 2 | 8 | 9 | 12 | 13 | 14 | 11 | 10 | 15 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Result | pass | pass | pass | pass | pass | pass | pass | pass | pass | pass | pass | pass | pass | pass | pass | pass |
| Max MHz | 4994 | 4864 | 4974 | 4863 | 4851 | 4849 | 4899 | 4850 | 4859 | 4971 | 4851 | 4950 | 4823 | 4999 | 4802 | 4802 |

No error, no machine-check or threshold interrupt, no crash. The kernel reports a frequency limit
of 5086 MHz, so no core ran at the limit under this load.

**This CPU has more margin than the lowest Curve Optimizer value removes in 3 minutes of load.**
-30 is the floor on Zen 3, so there is nothing lower to try at run time. The spike therefore has
no data on how the open engines compare with mprime on a marginal core.

## Decision, 2026-12-02

Do not chase real instability further for the CPU side. The two remaining ways to get a failing
core were a much longer run (hours) or removing margin in the BIOS (a higher boost limit or a
negative voltage offset); both were judged not worth it. Instead:

- The **reporting path** of each engine is validated by software fault injection:
  [03-cpu-fault-injection.md](03-cpu-fault-injection.md).
- **Mlucas is accepted as the verdict engine by argument**, not by measurement: it performs the
  same kind of computation as Prime95 (floating-point FFT squaring of a large number, with a
  round-off check per iteration and a known final residue), and in run 1 its SSE2 build reached
  the highest boost frequency of all engines, which is the condition CoreCycler's documentation
  names as the one that exposes Curve Optimizer errors.

What stays unproven: whether Mlucas and OpenDCDiag provoke an error on a marginal core as readily
as mprime does. The tooling in `spikes/cpu-engine-validation` stays in the repository so the
comparison can be run on any machine that does fail (`./run.sh --scan`, then the command it
prints).
