# Spike 3: which load heats the CPU most

Run on 2026-12-02 on the development machine (Ryzen 9 5950X with raised power limits, custom
water loop, kernel 7.0, `amd-pstate-epp` with `balance_performance`). Tooling:
[spikes/cpu-heat](../../../../spikes/cpu-heat/README.md).

A stress tester is also used to test the cooling, which needs a load that makes as much heat
as possible. Prime95 with small FFTs is the usual choice and cannot be shipped. The question:
do the engines we plan to bundle heat the CPU as much, or is stress-ng needed for that?

## Method

Each load ran on all 32 logical CPUs for 60 s, followed by 30 s of idle; the figures are means
over the second half of the load. All loads were run once, the nine heaviest a second time in
the opposite order. Everything was read without root, every 2 s:

- **Power**: output current times output voltage of the CPU voltage regulator, from the board's
  `asus_wmi_sensors` driver. This is the power of the cores without the SoC rail. It was not
  compared with RAPL, which needs root, so it ranks the loads and is not an exact wattage.
- **Temperature**: Tctl from `k10temp`, and the water temperature from the board.
- **Clock**: mean `scaling_cur_freq` of all CPUs.

Loads: mprime 30.19 torture test (the reference), Mlucas self-tests in a loop with one process
per logical CPU, OpenDCDiag, six stress-ng 0.22.02 stressors, and the memory engine prototype.

## Results

Two values are the two passes.

| Load | Power, W | Tctl, °C | Clock, MHz |
| --- | --- | --- | --- |
| mprime, FMA3, small FFTs (36K to 248K) | 165 / 159 | 90.2 / 90.2 | 3536 / 3504 |
| mprime, SSE, small FFTs | 165 / 163 | 90.2 / 90.2 | 3653 / 3638 |
| mprime, FMA3, smallest FFTs (4K to 21K) | 161 / 154 | 90.2 / 90.2 | 3594 / 3558 |
| **Mlucas AVX2, FFT 8K to 32K** | 162 / 166 | 88.6 / 90.2 | 3724 / 3733 |
| **Mlucas AVX2, FFT 64K to 256K** | 161 / 164 | 89.2 / 90.3 | 3754 / 3751 |
| Mlucas SSE2, FFT 8K to 32K | 157 / 157 | 88.3 / 88.3 | 3756 / 3739 |
| stress-ng `--cpu-method fft` | 156 / 157 | 88.7 / 89.0 | 3696 / 3696 |
| stress-ng `--cpu-method matrixprod` | 155 | 85.5 | 3951 |
| stress-ng `--fma` | 152 / 152 | 87.1 / 86.9 | 3890 / 3889 |
| stress-ng `--vecfp` | 152 / 152 | 88.0 / 88.0 | 3863 / 3889 |
| stress-ng `--matrix` | 145 | 81.8 | 4037 |
| stress-ng `--cpu` (all methods in turn) | 143 | 86.3 | 4061 |
| OpenDCDiag | 98 | 81.5 | 4013 |
| Memory engine, 8 GiB | 73 | 64.9 | 4183 |
| Idle | 12 | 51.1 |  |

Observations:

- **The heaviest loads all end at the same place: the temperature limit.** 90.2 °C is where
  this CPU regulates itself. Tctl got there 4 to 6 s after the start of a load and stayed. From
  then on the CPU lowers its clock until the heat fits the cooling, so power and temperature
  no longer tell these loads apart; they differ by a few watts, less than one load differs
  between its two passes.
- **Mlucas AVX2 reaches that limit** with the same power as mprime, 161 to 166 W against 154
  to 165 W. In the second pass both Mlucas AVX2 loads sat at 90.2 °C; in the first they stayed
  1 to 1.6 °C below.
- **mprime is still the heavier load per cycle**: at the same power its clock is 5 to 6 %
  lower (3.50 to 3.54 GHz against 3.72 to 3.75 GHz). On a CPU with cooling to spare it would
  draw somewhat more than Mlucas. Not measurable here.
- **stress-ng is below both.** Its best stressor of the six tried, `fft`, gives 156 W and
  89 °C; the default `--cpu` gives 143 W.
- **OpenDCDiag and the memory engine are not heat loads**: 98 W with 69 % of the CPU time in
  use, and 73 W.
- **The power at the limit follows the water.** The water warmed from 37 to 40 °C during the
  37 minutes, and the two mprime FMA3 loads drew 5 and 7 W less in the second pass, with the
  water 2 °C warmer. Temperature above the water divided by power was 0.31 to 0.33 K/W for
  every load at the limit.
- **Mlucas verified while it heated**: 768 self-tests finished in the four AVX2 runs, none
  with an error. OpenDCDiag: 504 test runs passed.

## Second machine: a laptop limited by power

Added on 2026-12-02: TUXEDO InfinityBook Pro Gen8, Core i7-13700H (6 performance and 8
efficiency cores), on mains power. Loads of 90 s on all 20 logical CPUs, means over the second
half. No power figure can be read on this machine without root; its configured limits can:
45 W long term and short term.

| Load | Temperature, °C (highest) | Performance cores, MHz | Efficiency cores, MHz |
| --- | --- | --- | --- |
| mprime, FMA3, small FFTs | 70.4 (73) | 2796 | 1981 |
| mprime, SSE, small FFTs | 71.9 (73) | 2654 | 2123 |
| Mlucas AVX2, FFT 8K to 32K | 72.4 (74) | 2913 | 2150 |
| Mlucas AVX2, FFT 64K to 256K | 72.4 (74) | 2821 | 2022 |
| Mlucas SSE2, FFT 8K to 32K | 72.9 (75) | 2605 | 2320 |
| OpenDCDiag | 63.8 (68) | 2295 | 2005 |
| Memory engine, 8 GiB | 60.9 (68) | 2161 | 1459 |
| Idle | 39.8 | 462 | 418 |

- **Here the limit is power, not temperature.** Every heavy load ran at about 2.8 GHz and
  2.0 GHz from its first seconds, against 4.8 GHz and 3.7 GHz that the cores reach alone. The
  temperature climbed for the whole 90 s and stayed 25 °C below the limit of 100 °C. The
  kernel's throttle counters did not move.
- **The heavy loads are again indistinguishable as heat**: all draw what the limit allows.
  The temperatures differ by less than the order of the runs explains, since each load
  started on a warmer machine than the one before.
- Mlucas finished 392 self-tests without an error, OpenDCDiag 531 test runs.
- With FFT lengths of 8K to 32K the Mlucas processes kept the CPUs busy for 91 to 93 % of
  the time; the rest went into starting the next self-test. On the desktop that share was
  100 %.

## More machines

Added on 2026-12-02, with shorter programmes.

**A laptop with two power limits** (Dell Latitude 7480, Core i7-6600U, 2 cores; limits 25 W
short term and 15 W long term, window 32 s). Loads of 90 s:

| Load | Temperature, °C: peak, then settled | Clock, MHz |
| --- | --- | --- |
| mprime, FMA3, small FFTs | 92, 77 | 2432 |
| Mlucas AVX2, FFT 8K to 32K | 88, 78 | 2661 |
| Mlucas AVX2, FFT 64K to 256K | 91, 78 | 2543 |
| Mlucas SSE2, FFT 8K to 32K | 93, 79 | 2761 |
| Memory engine, 8 GiB | 82, 70 | 2558 |

Every heavy load shows the same two phases: 20 to 30 s at the short-term limit, where the
temperature climbs to around 90 °C, then the long-term limit and 77 to 79 °C. The peak stayed
below the limit of 100 °C and the throttle counters did not move. Mlucas is level with mprime
here too.

**Two machines running TrueNAS**, where no engine could be started (see
[06-data-coverage.md](06-data-coverage.md)), with a plain busy loop on all threads for 75 s:

- Ryzen 5 PRO 5655G: the package power sensor of its integrated graphics rose from 11.7 W to
  65.3 W, the power limit of this CPU, at 4.24 GHz and 82 °C. A power figure that needs
  neither root nor a board-specific driver.
- Xeon E-2124G: 4.1 GHz on all four cores at 55 °C, far from its limits of 71 W and 100 °C.
  With this light load it is the third case: limited by its clock.

## Consequences for the application

1. **The cooling test is Mlucas AVX2 on all logical CPUs**, FFT lengths 8K to 256K, one
   process per CPU. It heats this CPU as much as it can be heated, and it checks its results
   at the same time, so a cooling test that fails computations says so.
2. **stress-ng is not needed**, neither for the verdict nor for heat. That removes it from
   the plan and closes the open point of the desk research.
3. **A maximum temperature is not the result of a cooling test.** Under full load this CPU
   sits at its limit within seconds, whatever the cooler. What tells good cooling from bad is
   the clock and the power the CPU sustains at that temperature, and for a water loop where
   the water settles. The report should say: whether the temperature limit was reached, the
   sustained clock against the highest all-core clock seen, the temperatures of every other
   sensor (water, regulator, DIMMs), and power where a sensor exists.
4. **Recognising the limit without a table.** A CPU under full load ends at one of three
   limits, and the report should name it. *Temperature*: on Intel the sensor carries its limit
   and the kernel counts throttling; `k10temp` exposes neither for the 5950X, where the limit
   shows as a temperature that stops rising while the clock falls. *Power*: the clock drops at
   once and the temperature stays below the limit, as on the laptop; Intel exposes the
   configured limits, and a short-term limit shows as a peak in the first half minute.
   *Clock*: the CPU runs at its highest all-core clock and stays cool. Only the first says
   anything against the cooling.
5. **Duration follows the slowest sensor.** The die settles in seconds, the water was still
   rising after half an hour. The test should run until the slowest temperature stops rising,
   with a configurable limit, and not for a fixed time.
6. **Power is a bonus, not a given.** Without root there is no RAPL. Here the board driver
   gives regulator current and voltage; other machines have nothing, laptops have the battery
   discharge rate. Show power when a sensor exists and never depend on it.
7. **Keep the load continuous.** Restarting Mlucas for every self-test costs up to 9 % of
   the load on slower cores. The patch set should let one process run self-tests in a loop.
8. **The combined test needs Mlucas for the heat.** The memory engine alone leaves the CPU at
   65 °C, so "CPU and memory together" means Mlucas at large FFT lengths or Mlucas next to the
   memory engine, not the memory engine with more threads.

## Limits

- Three machines with engines, one limited by temperature and two by power. In all of them
  the heaviest loads cannot be told apart; a CPU limited by neither under a heavy load would
  show how far Mlucas is behind mprime.
- No AVX-512 here. On CPUs that have it, the AVX-512 build of Mlucas would be the heat mode.
- The power figure is the board's own measurement and was not calibrated.
- 60 s per load is enough for the die and too short for the water. The 3 °C the water gained
  did not change the ranking.
- stress-ng has more stressors than the six tried. The ones chosen are its floating-point
  and vector loads, the usual candidates for heat.
