# CPU engine validation, stage 2

Spike tooling for [the engine survey](../../docs/internal/research/01-engine-survey.md), not part
of the application. It answers: do Mlucas and OpenDCDiag notice an unstable core, and how fast
compared with mprime (Prime95)?

**It makes one CPU core unstable on purpose.** The machine can freeze or reboot, and programs can
crash or write bad data. Save your work first.

```bash
./run.sh --dry-run   # build everything, load the module, show the plan and the current offsets
./run.sh --scan      # step 1: find a core that fails (reference engine only, stops at the first)
./run.sh --core N --offsets "-24 -27 -30" --dwell 300   # step 2: all engines on that core
```

## Strategy

Testing every engine at every offset on every core is slow and mostly produces "pass". The
only informative runs are on a core that actually fails, so the work is split:

1. **Scan.** `--scan` sets each core in turn to -30, the lowest value Zen 3 accepts, and runs
   only `mprime-sse-huge` for the dwell time, best-ranked cores first. It stops at the first
   failure. At most 16 runs (48 minutes with the default dwell), unattended.
2. **Compare.** On the failing core, run all engines at a few offsets around the failure. The
   script prints the command at the end of the scan.

`mprime-sse-huge` (SSE, FFT lengths from 8960K, suspended for 1 s every 10 s) mirrors the
defaults CoreCycler uses for Curve Optimizer testing: a light load that reaches the highest
boost frequency, with changes between load and idle.

If no core fails at -30 in the scan, the remaining options are a longer dwell
(`--scan --dwell 600`, CoreCycler's default is 6 minutes per core and people run it for hours),
or raising the boost frequency limit in the BIOS (Precision Boost Overdrive, "Max CPU Boost
Clock Override") so that -30 is no longer enough voltage.

Zen 3 desktop CPUs (Ryzen 5000, not X3D) on a Debian or Ubuntu system only.

## What it does

1. Installs build packages with apt, then downloads at pinned commits and builds in
   `~/.cache/gst-spike/cpu/tools`: the [ryzen_smu](https://github.com/amkillam/ryzen_smu) kernel
   module, [linux-corecycler](https://github.com/Daaboulex/linux-corecycler) (only its SMU code
   is used), Mlucas (SSE2 and AVX2), OpenDCDiag, and the mprime binary from mersenne.org
   (checksum verified).
2. Loads the module with `insmod`. Nothing is installed; it is gone after a reboot and is
   unloaded at the end.
3. Saves the current Curve Optimizer offsets of all cores.
4. Records what Mlucas reports on the unmodified core (some radix sets exceed the round-off
   limit even on a stable CPU, so results are compared with this baseline).
5. Moves everything else off the tested core (`AllowedCPUs` on `user.slice`, `system.slice` and
   `init.scope`, until reboot or the end of the script), to keep bad computations away from
   other programs.
6. For each core, each offset (default -10, -15, -20, -25, -30) and each engine: sets the offset
   on that one core, runs the engine pinned to it for the dwell time (default 180 s), puts the
   offset back.
7. For a core, stops lowering the offset once every engine fails at a step, or after a system
   crash. With `--stop-on-fail` (part of `--scan`) the whole run stops at the first failure.
8. Restores the saved offsets, lifts the isolation, unloads the module.

Offsets set this way are volatile: a reboot always brings back the BIOS values.

## Results

`~/.cache/gst-spike/cpu/results.tsv`, one `START` and one `END` line per run, synced to disk each
time. Status values:

| Status | Meaning |
| --- | --- |
| `pass` | No error in the dwell time |
| `fail` | The engine reported a wrong result; `seconds` is the time to the first error |
| `crash` | The engine process died from a signal |
| `system-crash` | The machine went down during the run (found on the next start) |
| `aborted` | The script was interrupted; the run is repeated next time |
| `error` | The run could not be judged |

After a freeze or reboot, run `./run.sh` again: it continues where it stopped. `--fresh` starts
over. Per-run output is in `~/.cache/gst-spike/cpu/runs/`.

## Do the offsets take effect?

The SMU confirms every write by read-back, but that only shows the value is stored. `probe.sh`
checks the physical effect: it keeps the core busy with a light load and alternates between the
current offset and a test offset, measuring frequency, the board's CPU core voltage sensor and
package power in each phase. A working negative offset gives a higher frequency, a lower
voltage, or both, in every round.

```bash
./probe.sh                      # core 0, offset -15, 6 rounds, about 2.5 minutes
./probe.sh --core 3 --offset -20
```

Run it only after `run.sh` has finished. Between two identical phases the measurement noise was
about 2 MHz and 2 mV on the development machine, so the thresholds (15 MHz, 8 mV, 0.5 W in the
same direction in every round) leave a wide margin.

## Options

`./run.sh --help`. Useful ones: `--cores "0 3 5"` or `--cores all`, `--offsets "-20 -25 -30"`,
`--dwell 600`, `--engines "mprime-sse-huge mlucas-sse2"`, `--stop-on-fail`, `--no-isolate`,
`--yes`.

Engines (see the header of `engine.sh`):

| Engine | Load |
| --- | --- |
| `mprime-sse`, `mprime-avx2` | Prime95 torture test, small FFTs (36K to 248K): maximum heat |
| `mprime-sse-huge`, `mprime-avx2-huge` | The same with FFTs from 8960K: light load, highest boost |
| `mlucas-sse2`, `mlucas-avx2` | Mlucas self-tests, 8K to 512K, 1000 iterations |
| `mlucas-sse2-large`, `mlucas-avx2-large` | Mlucas self-tests, 1024K to 4096K, 100 iterations |
| `opendcdiag` | All OpenDCDiag tests in rotation |

mprime and Mlucas are suspended for 1 s every 10 s; `PULSE=0 ./run.sh ...` turns that off.

## Caveats

- The first full run (one core, five engines, five offsets) worked end to end on the development
  machine. The multi-core loop, `--scan` and `--stop-on-fail` were added afterwards and tested
  only against stubs for sudo, the SMU and the engines, not with root.
- `co.py` and the pinned linux-corecycler code run as root from a directory your user can write
  to. Fine for a spike on a personal machine, not a pattern for the application.
- Mlucas finishes the FFT length it is on before stopping, so its runs can exceed the dwell time
  by up to a minute.
- Uses the kernel core id as the Curve Optimizer core index, with the mapping logic of
  linux-corecycler, which refuses to write when the mapping is ambiguous.
