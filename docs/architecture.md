# Architecture

How the Rust rewrite of Cautes is put together: the crates, the processes and threads, where state
lives, what is stored, and how it is tested. It follows GX52 where the two applications are alike;
[the reference note][gx52-reference] says what is copied and what differs.
The facts about engines, sensors and the sandbox come from the
[research][research]; the interface comes from the [prototype][prototype].

A task that changes what this document says changes the document in the same commit.

## Overview

Cautes runs test engines as child processes, watches the machine while they run, and turns what they
report into a verdict.

```text
                     +--------------------------------------------+
                     |  cautes (GTK 4, libadwaita)                   |
                     |  views, tray, notifications, settings      |
                     +------^----------------------+--------------+
                 events     |                      |  commands
                     +------+----------------------v--------------+
                     |  engine: plan, supervisor, verdict,        |
                     |  safety stops, run record                  |
                     +---^-----------^-------------^--------------+
            samples      |           | pipes       | pipes
   +---------------------+--+   +----+--------+  +-+-------------+  +-------------+
   | machine: topology,     |   | mlucas-*    |  | cautes-ramtest   |  | opendcdiag  |
   | sensors, counters,     |   | one per     |  | one process,  |  | one process |
   | memory modules         |   | logical CPU |  | many threads  |  |             |
   +------------------------+   +-------------+  +---------------+  +-------------+
```

Everything below the top box has no GTK in it and runs a complete test without a window.

## Workspace

One Cargo workspace, edition 2024, licence GPL-3.0-or-later, lints from `[workspace.lints]` as in
GX52.

| Member | Kind | Purpose | May depend on |
| --- | --- | --- | --- |
| `.` (`cautes`) | binary | The application: GTK, libadwaita, tray, portals | everything below |
| `engine/` | library, binary `cautes-engine-guard` | Tests, sequences, engine drivers, supervisor, verdicts, safety stops, cooling analysis, run records | `machine` |
| `machine/` | library | Reads the machine: topology, CPU features, sensors, counters, memory modules, SPD, firmware names | nothing of ours |
| `ramtest/` | binary `cautes-ramtest` | The memory test worker | nothing of ours |
| `meta/` | tests | Tests of the repository itself, as in GX52 | nothing of ours |

Rules the compiler enforces through these boundaries:

- `machine`, `engine` and `ramtest` do not depend on GLib or GTK.
- `machine` starts no process and writes nothing. It only reads, below a root directory it is given.
  The one exception is test code: its `test-util` feature builds synthetic trees in temporary
  directories.
- `unsafe_code` is denied for the whole workspace, and every member opts into the workspace lints,
  so an exception is made item by item with `#[expect(unsafe_code, reason = "...")]`. `ramtest` is
  the only member with such items: it maps memory and reads it back in ways the compiler must not
  optimise away. Every block states its safety argument. The application has one, `set_locale` in
  `src/main.rs`: `gettextrs::setlocale` is an `unsafe fn`, and the commands call it first in
  `main`, while the process has one thread, so that their words are translated (GTK sets the
  window's locale in `startup`). `engine` starts and ends processes without any (see
  [Starting and ending processes](#starting-and-ending-processes)), and the `unsafe_items`
  meta-test keeps the exceptions in `ramtest` and that one function.

The version is the root package's, set by the release workflow (`scripts/release-bump.sh`) in
`Cargo.toml`, `Cargo.lock`, `meson.build` and a `<release>` of the metainfo. The other members
keep `0.0.0`: none is published, and the version shown for `cautes-ramtest` (the setup page, a
run's result) is the application's, the worker being built with it.

Mlucas and OpenDCDiag are not Cargo members. They are modules of the Flatpak manifest, built from
pinned commits ([spike 5][spike-7]).

## Names

**The application is renamed Cautes at `1.0.0`** (decided 2026-12-16). In Roman Mithraism Cautes
is the torchbearer with the raised, burning torch; in Latin *cautes* is a rocky crag, and the
adverb *caute* means "carefully": fire, solidity and care, for an application that loads a machine
and judges it carefully. The old name had two faults: "Gtk" in "GtkStressTesting", and `gst`, which
reads as GStreamer (and is the binary of GNU Smalltalk). The rename is total, the application ID
included. Flathub agreed to it in
[flathub/flathub#11461](https://github.com/flathub/flathub/issues/11461), on condition that the
rewrite is submitted under the new ID with only its own permissions, and the old ID is rebased onto
it (docs/internal/release.md, "The submission of 1.0.0").

Until M8 the code carried the old names, as in 0.7; M8 made the change:

| What | Before | From `1.0.0` |
| --- | --- | --- |
| Name shown to users | GST (GtkStressTesting) | Cautes |
| Application ID, GSettings schema, D-Bus name, desktop file, icons | `com.leinardi.gst` | `com.leinardi.Cautes` |
| Development builds | `com.leinardi.gst.Devel` | `com.leinardi.Cautes.Devel` |
| Resource path | `/com/leinardi/gst/` | `/com/leinardi/Cautes/` |
| Binary and command | `gst` | `cautes` |
| Gettext domain | `gst` | `cautes` |
| Data and configuration directories | `gst`, `gst-devel` | `cautes`, `cautes-devel` |
| Repository | `leinardi/gst` | `leinardi/cautes` |

The metainfo of `com.leinardi.Cautes` lists `com.leinardi.gst` under `provides` and `replaces`.
When Flathub rebases the old ID onto the new one, Flatpak moves the user's data directory with it,
so the old directory of 0.7 arrives in the new one: the application ignores what it does not know
(`src/paths.rs` tests it on a 0.7-shaped tree). The `old_names` meta-test keeps the old names out
of the tree but where they are the subject.
The data of the development builds is not moved; nothing else of the rewrite was ever published.

- **GObject type names do not start with `Gst`.** That prefix belongs to GStreamer, which GTK can
  load for media. The types use the prefix `Stress`: `StressApplication`, `StressWindow`,
  `StressCpuMap`. The prefix stays after the rename.
- The engines are named to the user as they are: Mlucas by the version of its snapshot and
  OpenDCDiag by its commit, since it has no version number, in the Hardware view and the About
  dialog. Mlucas is GPL-2.0-or-later (its source files say so, and Debian records it so; the GPL 3
  text in its `LICENSE` file is within "or later"), OpenDCDiag is Apache-2.0. Both run as separate
  programs.

## The `machine` crate

Everything Cautes knows about the computer, read without privileges from `/sys`, `/proc` and
`/run/udev`. Every reader takes a `Root`, the directory that stands for `/`, so that a recorded tree
is as good as a live one. That is the seam for tests and for the demo mode.

| Module | Reads | Notes |
| --- | --- | --- |
| `topology` | `/sys/devices/system/cpu` | Logical CPUs, cores, packages, shared caches. Kinds of cores from `cpu_core` and `cpu_atom`, else by highest clock. Preference ranking where the kernel has one |
| `features` | `/proc/cpuinfo`, `cpu/vulnerabilities` | Name, family, model, stepping, microcode, flags, the state of the kernel's mitigations. Chooses the Mlucas build (SSE2, AVX2, AVX-512, ASIMD) and says whether OpenDCDiag can run (x86-64 with AVX2, FMA and BMI2) |
| `clock` | `cpufreq` | Clock per logical CPU: `cpuinfo_avg_freq` where it exists, else `scaling_cur_freq` averaged; driver, governor, limits |
| `load` | `/proc/stat` | The time counters per logical CPU; utilisation is the difference of two readings |
| `sensors` | `/sys/class/hwmon` | Every device and channel, with label, value and limits |
| `counters` | `thermal_throttle`, `/proc/interrupts`, EDAC, machine-check | Throttling and hardware errors the kernel counted |
| `power` | `power_supply`, powercap | On mains or battery, a battery's charge, each supply's directory; configured power limits where they are readable |
| `derived` | `sensors`, `power` | What derived power is on the machine (`offer`), the one rule for the processor's power channel (`eligible_power`), and the product of the user's pair (`value`) |
| `memory` | `/proc/meminfo`, `/proc/pressure`, the udev database, SPD EEPROM files | Totals, swap, pressure; one entry per slot; what a module declares about itself |
| `spd` | bytes from `memory` | Decoder for DDR4 and DDR5 SPD, XMP and EXPO; pure functions over a byte slice |
| `capture` | the snapshot's files and a fixed list of places | The support report's recording: a snapshot read through `Recorder` with every hwmon device, `/proc/modules`, the devices behind the sensors and the SPD, `/sys/class/power_supply` and `/sys/class/thermal` (a power supply's `serial_number` is never read), redacted by `Redactor`; the capture tool's checks (`check`): the recording written back replays to the snapshot and passes `validate` |
| `system` | `/sys/class/dmi/id`, `os-release`, `/proc/version`, `/sys` | Vendor, product, board, firmware, kernel, distribution; graphics cards and drives by name. In a Flatpak the distribution is read from `/run/host/os-release`, since `/etc/os-release` is the runtime's |

What the research settled for this crate:

- **Absent is a value.** Every item is an `Option` or a list that can be empty, with the reason
  where one is known ("needs administrator rights", "no such sensor", "not exposed for these
  modules"). A file that exists and fails to read (`ENODATA`) is "no value now", not an error.
- **A sensor has a stable identity**: driver name, device path below `/sys/devices` and channel,
  never the `hwmonN` number, which changes between boots. Names, pins and hidden flags given by the
  user are keyed by it.
- **Limits are checked before they are used.** A limit counts only when it is plausible for its kind
  and lies above the current value's sane range; a discarded limit is kept with its value so that
  the interface can show it as discarded.
- **No tables of models.** Nothing in this crate maps a CPU or board to a property. Power is
  whatever a sensor reports as power; a product of current and voltage exists only as a sensor the
  user defined.
- **Derived power** (`machine::derived`). The processor's power channel is the first power
  channel, in the order of the devices, whose driver is not a graphics card's (`amdgpu`,
  `nouveau`, `i915`, `xe`, `radeon`) and whose identity names it alone (`eligible_power`); the
  run's package card, the setup's offer, a run's power source and the reader of older records all
  use this one rule. Where there is none, the setup is offered (`Offer::Available`) with every
  current and voltage channel but a power supply's (a hwmon device at or below a supply's
  directory: a battery, a USB-C charger) and a graphics card's; with no candidate it is
  `BatteryOnly` on a machine with a battery, else `NoInputs`. Only identities that name exactly
  one channel (`Sensors::resolve`) count: an ambiguous input is no candidate, and a saved input
  that has become ambiguous gives no value (`Reason::Ambiguous`), never one picked by `hwmonN`
  order. A supply's charge (`capacity`) and directory are read but not serialised, so the
  published snapshots of the captures stay as captured.
- **Serial numbers** are read but marked as private; they leave the crate only through an explicit
  call.

A `Sampler` reads the changing values once a second: clocks, load, sensors, counters, memory
pressure, power source. Each source has one thread, never replaced, with at most one read in
flight. A source that is slow to read is read less often rather than delaying the others: a read
still in flight at the end of its second gives "still reading", its late result is used for no
sample, and the source is read every 2, 4, up to 16 seconds until a read is on time again. A read
that never returns costs its source's one thread. The sampler takes its time from a
`machine::time::Clock` (`machine::clock` is the clock of the CPUs), so tests drive it with a fake
one.

The demo machines D and E of the interface brief, which no capture covers, are built under
`test-util` (`machine::test_util::demo`) with what ui.md shows of them. D is a workstation: 2
packages of 32 cores with 2 threads each, four core complexes of 8 cores and 32 MiB of level 3
cache per package, 256 GiB of which 241 are free, the slots `P1-DIMMA1` to `P2-DIMMH1` with A, C, E
and G of each processor filled, a Tctl per package without a reported limit, the power sensor
"Processors", a Super I/O chip with three fans and two temperatures, two `amd64_edac` memory
controllers, and no core ranking. E is a virtual machine: 2 logical CPUs without AVX, 4.0 GiB of
which 2.9 are free, and no sensor, clock, cache or module information. The `built` test publishes
each through the capture tool, validation included, and fails when the copy in
`machine/tests/testdata/built/` differs; `CAUTES_BLESS=1` rewrites it.

`Statistics` is a plain value fed with samples: for every sensor the minimum, maximum and average
since the last reset, and the last five minutes for a sparkline. It exists with or without a test.

## The `engine` crate

### Tests, plans and sequences

A `Test` is one of six kinds with its options: All Cores, Core by Core, Processor Diagnostic,
Memory, Cooling, Processor and Memory. A `Sequence` is an ordered list of tests with durations, a
repeat count and what to do when a step fails; Quick Check, Overnight and Undervolt Check are built
in (`sequence::BuiltIn`, whose `sequence()` gives each one's steps).

A test and the `machine` snapshot give a `Plan`: which engine processes run on which logical CPUs,
in which order and for how long. Planning is a pure function, so "core by core, one thread per core,
preferred cores first, on a CPU with two kinds of cores" is a unit test. A plan also says when a
test cannot run, and why: the diagnostic without AVX2, the cooling test without a CPU temperature
sensor.

- **Options are values.** Each option of [ui.md][ui-setup-page-of-a-test] is a type
  that checks its range when it is made (`engine::test`), so a test with an out-of-range option
  cannot exist. Rounds exist for Core by Core and Memory only; Cooling has its maximum time
  instead of a length.
- **What the snapshot lacks is passed in.** `Plan::new(test, snapshot, inventory, mask)` also
  takes the `Inventory` of engine programs found in `libexec` (a regular file with an execute
  bit), and the `CpuMask` of the process, its affinity, read from `Cpus_allowed_list` of
  `/proc/self/status` (the same mask as `sched_getaffinity`, without the 1024 CPUs of a fixed
  `cpu_set_t`). Only online CPUs in the mask are planned; a core with none of its CPUs in the mask
  is left out of Core by Core, and the memory test's default threads count only the cores with
  one.
- **Computation sizes**, the FFT lengths a Mlucas process runs: Small 8K, 16K and 32K, which stay
  in the cache and were the hottest of [spike 3][spike-5]; Medium
  64K, 128K and 256K; Large 512K, 1024K and 2048K, the validation engine's set of [spike
  1a][spike-1]. "All sizes, in turn" goes through the
  nine. Each self-test runs 1000 iterations up to 512K and 100 above, because Mlucas has reference
  residues for 100, 1000 and 10000 iterations only. A process runs one length with `-loop 0` and
  is replaced by the next length of its size after `ROTATION_SLICE`, 60 s: a start costs about
  0.14 s ([spike 5][spike-7-the-loop]: 20 passes at 64K
  took 30.9 s as 20 starts and 28.2 s in one loop).
- **The Mlucas build**: "Automatic" is the build `machine` chooses, capped at AVX2 (an AVX-512
  processor gets `mlucas-avx2`); SSE2, AVX2 and AVX-512 can be chosen where the processor has
  them, and an instruction set it lacks makes the test unavailable.
- **Core by Core**: skipped cores are removed first. "In sequence" sorts the cores by package, by
  the group of cores that share the last-level cache and by core number; "Alternating" takes in
  turn from the two halves of that list, the first the larger; "Random" shuffles it for each
  round from a seed the run draws once; "Preferred cores first" sorts by the highest
  `highest_perf` of a core's CPUs, falling, with ties in sequence order, and is the order in
  sequence where the system ranks nothing. One thread per core is its first CPU in the mask.
- **Memory**: the default size is the worker's ([below](#size-filling-and-back-off)), the most is
  what is available less the headroom, and a size above the most this machine can give now
  (from a sequence file, say) is capped to it and the plan says so. Below 64 MiB the test is
  unavailable. Threads default to one per core.
- **Processor and Memory** takes 96 MiB per Mlucas process from the memory test's default and
  maximum: the resident size of one process at Large, measured in the Devel Flatpak on
  2026-12-04 (AVX2 build, 20 s per length: at most 26 MB at 512K, 55 MB at 1024K, 91 MB at 2048K),
  rounded up.
- **Cooling** runs Small on every logical CPU in the mask. It needs a processor temperature
  sensor: a temperature channel that reports a value, of a driver that measures the processor
  (`k10temp`, `zenpower`, `coretemp`, and the SoC zone `cpu_thermal` of a Raspberry Pi). A
  chosen settle sensor the machine does not have becomes Automatic.
- **Estimates** are pure functions of a plan (`engine::estimate`): a fixed time is that time;
  Core by Core in rounds is the time on each core times the cores times the rounds; Memory in
  rounds is a preparation (the 2 s baseline and one pass that fills) plus the rounds, each the
  traffic of its pattern tests (counted in passes over the memory, a pass that reads and writes
  each word as two) at 14.5 GiB/s plus the 10 s of the hold test. That rate is the lowest of
  [spike 2][spike-4], the second laptop with four threads, so
  the estimate is on the long side; M6b can refine it from the machine's history. Cooling is
  estimated at its maximum time, the most it can take: when it settles depends on the cooling,
  from minutes on a laptop to most of an hour on a water loop. A sequence sums
  the steps that are available on this machine, over all repetitions, and has no estimate when
  its last step runs until stopped.
- **Sequences**: one to 100 steps, "Repeat" 1 to 50, "When a Step Fails" go on or stop, a name
  that is not blank and at most 200 characters. Only the last step can run until stopped: an
  edit that leaves such a step elsewhere converts it as rule 17 of ui.md says. A test set to
  "Until stopped" keeps the rounds (Core by Core, Memory) or the time (the others) it had, and the
  conversion brings that back, else the default rounds or 1 hour. A file with such a step
  elsewhere than last is refused.

### Engine drivers

Each driver knows how to start one engine, how to read what it reports, and how to map that to
common events: progress, error, ended.

| Driver | Process | Reports through | An error is |
| --- | --- | --- | --- |
| Mlucas | One per logical CPU under test: `mlucas-<build> -fft <length> -iters <1000, or 100 above 512K> -cpu N -shift 0 -loop 0 -report <fifo>` in an empty directory of its own | JSON lines on a FIFO in that directory | a `failed` line or exit status 1: wrong result. Death by a signal: crash. No line within the bound: hang |
| OpenDCDiag | One, with `--cpuset` and `--retest-on-failure=0` | Its YAML log on a pipe | a test with `result: fail`, with the logical CPU and, for wrong data, expected and actual values |
| Memory | `cautes-ramtest`, one process | JSON lines on its standard output | an `error` event: address (both addresses for a copy test), expected, actual, bits, second read, test, thread |

- Mlucas text output goes to a small ring buffer (4 KiB, with every engine's standard error) kept
  for diagnosis and attached to a crash or a hang; its start-up text is on standard output and never
  parsed.
- `-shift 0` is always passed with `-loop`. Other shifts fail on a healthy CPU.
- Mlucas tries every radix set of the length, on every architecture. Until 2026-12-07 a process on
  ARMv8 was given one radix set (`-radset`) from 128K up, because the sets with the leading radix
  128 or 1024 halted with `ERR_ROUNDOFF` on a healthy machine: 2 of the 5 sets at 128K, 1 of 7 at
  256K, 1 of 9 at 512K, 3 of 12 at 1024K and 3 of 10 at 2048K. That was a bug of Mlucas
  ([issue 407](https://github.com/primesearch/Mlucas/issues/407)), fixed by pull request 409, in the
  pinned commit since 2026-12-07 (a patch of the Mlucas module before). `make radix-sweep`
  (`scripts/radix-sweep.sh`, also a step of CI on a dispatch) runs every radix set of every length
  Cautes uses in the bundled build, with and without `-loop`, and checks that the Medium and Large
  plans verify work at each of their lengths. On GitHub's runners every set passed on x86-64 and
  aarch64 (CI run 47881906013); without the fix the same sets halted on aarch64 as before (CI run
  47888923571).
- A round-off rejection (`"status":"roundoff"`) is not an error.
- The cooling test and the processor half of Processor and Memory are Mlucas plans: every logical
  CPU, small sizes for heat, large sizes next to the memory test.
- What an engine prints is untrusted input, see [Untrusted input](#untrusted-input).
- **The parsers** (`engine::driver`) read a stream line by line through one `Reader`, which keeps at
  most one line (1 KiB for Mlucas, 16 KiB for OpenDCDiag, whose `cpu-mask` has a character per CPU,
  1 MiB for the worker, whose `progress` names every thread), discards a longer line up to its
  newline and counts it, and reads any amount: a failure after hours of healthy output is still
  seen. A line it does not understand is counted and logged once; a last line without its newline
  was cut, and is counted, never parsed. Mlucas's lines and the worker's are JSON objects read into
  typed values: a line with an unknown type, event or status, a `failed` line whose error code is
  not `ERR_` and capitals, digits or underscores, or a worker line of a version other than 1 is
  unknown, not guessed. OpenDCDiag's log is read by an incremental line parser for the part Cautes
  uses, not by a YAML library, because the document is incomplete until its end and a crash leaves
  it cut (the heat spike's 514-line file): `- test:` starts an entry, `result:` gives its result,
  `fail:`, the threads whose `state` is `failed` with their `logical` CPU and the `data-miscompare`
  fields are kept for a failed entry (the whole `cpu-mask`, at most 64 threads and 8 miscompares,
  each value at most 128 bytes, and a count of what is beyond) and handed out when the entry ends or
  the log does, and `exit:` ends the log. Other lines are known by their YAML shape and skipped; a
  line of no such shape is unknown. Each fixture is in `engine/tests/testdata/engines/`, with its
  source.

### The supervisor

One supervisor thread per run (`engine::supervisor`) owns the engine processes. It starts them as
the plan says, reads all their pipes on one thread (no thread per child: a machine can have 256
logical CPUs), applies the watchdog, takes the samples of the `Sampler`, and sends `RunEvent`s,
each tagged with the run's generation and the time on the run's clock, to whoever listens; commands
(`Stop` and `End`) come in on a channel. A Cooling test ends itself: the supervisor follows its
temperatures on the samples and ends it as scheduled once they settle ([The cooling
result](#the-cooling-result)).

- **One thread, `poll(2)`**: the thread that starts every guard (the kernel ties a guard's
  parent-death signal to it) waits on every pipe, report FIFO, status channel and guard pidfd at
  once, at most 50 ms at a time so that commands, samples and the clock are seen, and lives until
  every engine has ended and been reaped. Settled here instead of an `async-io` executor: one thread
  already owns every descriptor and nothing else in the run would be asynchronous; 256 fake engines
  start, run and stop within the bound (`engine/tests/supervisor.rs`). The thread raises its soft
  limit of open files to the hard limit, since each engine holds several.
- **Fairness**: at most 64 KiB per stream per turn, so a flooding engine starves neither the others,
  the clock nor a stop; valid output past every cap is still parsed.
- **Positive evidence**: a Mlucas slice counts only once it has reported a verified radix set
  (`passed`, or `roundoff` with a correct residue); the rotation to the next length and the
  scheduled end wait for one, within the watchdog: a process that keeps reporting radix sets it
  skipped, and verifies nothing for longer than the watchdog, is killed and counts as "nothing
  verified". A CPU passes only when every process it ran passed. OpenDCDiag passes only with exit 0,
  `exit: pass`, at least one `result: pass` and no `result: fail` (every test skipped is "nothing
  verified", never a pass). The worker passes with the rule of [its
  protocol](#the-workers-protocol). Before a result is final, the process's pipes and FIFO are
  drained to end of file.
- **Continue after an error** is the default: a Mlucas process that failed is restarted on its CPU
  at the next length unless "stop at the first error" is set; the CPU stays failed. After three
  failed processes in a row on one CPU (`RESTARTS`) it is not started again for the rest of the run,
  so a binary that dies at its start is not started on every turn of the loop. An engine that could
  not be started or whose guard failed aborts the run, and so does a memory worker that backed off
  ("Short of Memory", the safety stop below), which in Processor and Memory stops the CPU load too.
  In Processor and Memory the worker's end is the run's scheduled end.
- **Errors reported by the kernel**: a rise between two samples of an EDAC corrected or uncorrected
  count, of the `MCE` or of the `DFR` interrupts is an error of its own kind, with the counter and
  the rise. No engine owns it: it belongs to the unit `Machine`, which ends Failed, and it counts
  as the first error for "stop at the first error".
- **Stopping** is a state of its own: `term` with the grace to the guard of Mlucas and OpenDCDiag,
  `stop` on the worker's standard input and `kill` to its guard one second later; a killed process
  is never an error, but a run that had an error stays Failed.
- **Time** comes from the injected clock (`machine::time::Clock`); every deadline and bound is read
  on it, so a test with a fake clock decides a hang when its clock says so. Reading the time
  directly is banned by clippy, as in GX52.

The bounds, settled here (`supervisor::Bounds::DEFAULT`). The Mlucas watchdog comes from the
development machine alone for now: the measurement on the slowest machine at hand (laptop 2, an
i7-6600U) was deferred on 2026-12-04 to a later task, which may raise it.

| Bound | Value | Source |
| --- | --- | --- |
| Mlucas watchdog, rotation up to 32K | 12 s | slowest radix set under an all-core load 1.3 s (32 processes of `mlucas-sse2` at 32K, 5950X, Devel Flatpak), times 4, at least the 12 s of [spike 5][spike-7] |
| Mlucas watchdog, up to 256K | 30 s | 7.6 s at 256K, the same way, times 4 |
| Mlucas watchdog, above | 35 s | 8.3 s at 2048K (100 iterations), the same way, times 4 |
| OpenDCDiag deadline | its `-T` plus 60 s | it ran past `-T` by up to 12.4 s (`-T 10s` on one CPU, three runs) and by 3.5 s (`-T 20s` on 32 CPUs) |
| OpenDCDiag without a new test or result | 360 s | its own per-test timeout, 300 s in its header (`timing`), plus 60 s |
| Worker silence | 5 s | it writes a line every second in every phase |
| Guard startup | 10 s | `process::STARTUP_BOUND` |
| Grace between SIGTERM and SIGKILL | 5 s | Mlucas exits within 0.06 s of SIGTERM, OpenDCDiag within 0.007 s |
| Worker between `stop` and `kill` | 1 s | [its protocol](#the-workers-protocol) |

The **termination table** (`supervisor::judge`), one for the drivers and the campaign's reference
classifier alike, by the guard's outcome (who ended the process, how) and why the supervisor asked:

| End of a Mlucas process | Outcome for the process | The CPU when nothing else failed |
| --- | --- | --- |
| `term` for rotation, after verified work | slice accepted, next length follows | as its other slices; a rotation that meets the scheduled end is a pass, one that meets a stop is a stop |
| `term` at the scheduled end (time, rounds, a turn, the trial's dwell), after verified work | pass | Passed |
| `term` for a user stop or a safety stop | not an error | "No errors before the stop" |
| any `term` before verified work | not an error, not a pass | "No errors before the stop" |
| `kill` by the watchdog | hang | Failed |
| `kill` after the watchdog's time without verified work, the process still reporting | nothing verified | "Nothing verified" when it is the CPU's only end |
| own exit 1, or a `failed` line | wrong result | Failed |
| own death by a signal | crash | Failed |
| own exit with any other status, 0 included (`-loop 0` never ends by itself) | unexpected exit, "worker crashed" | Failed |
| any end but its own, with `switch-failed` (a [load pattern](#load-pattern) switch the guard could not confirm), whatever the reason and the work before | the guard failed | Aborted |

OpenDCDiag and the worker follow the same split: a scheduled end with the driver's positive
evidence passes, a stop is "no errors before the stop", anything the engine did by itself outside
its documented completion is an error of its kind (OpenDCDiag's own exit 1 with `exit: fail` is a
diagnostic failure; a worker's valid `done` followed by a signal or another status, Aborted). Once a
stop was asked, the watchdog no longer makes a silent process a hang: the stop's own bound (the
grace, or the worker's) ends it, and a kill after a stop stays a stop. A scheduled end or a rotation
keeps the watchdog.

### One run at a time

One active run per user, and its lock lives as long as its engines (`engine::lock`): two lock
files in `$XDG_RUNTIME_DIR/cautes/`. The supervisor holds `active-run.lock` exclusively for the
run; every guard holds `engines.lock` shared, through a descriptor its engine inherits, from before
it starts its engine until it has reaped everything. A start takes `active-run.lock` and then
`engines.lock`, both exclusively and without waiting, and releases the second before it spawns its
guards: a start while another run is live is refused ("A test is already running"), and one while
the engines of a run whose owner was killed are still ending is refused ("The previous test is
still ending"). The guarantee holds within one **lock domain**, the runtime directory as the process
sees it: every launch of one installed Flatpak sees the same one (two launches of the Devel
Flatpak contend, `engine/tests/supervisor.rs`), the Devel and the stable application see the same
path but different directories, and a native build has its own, so across domains nothing is
enforced. The application and the harness share it.

### Starting and ending processes

- Engines and the guard are found in the package's `libexec` directory, a build constant; a
  development build outside Flatpak points to another directory through `CAUTES_LIBEXEC_DIR`
  (`process::libexec_dir`). An engine that is not found makes its tests unavailable, with that
  reason.
- Every engine runs under a **guard**, `cautes-engine-guard` (a binary of `engine`, installed in
  `libexec`), because the kernel's parent-death signal reaches only a direct child and is cleared
  across `fork`, while OpenDCDiag runs its tests in subprocesses. The supervisor starts the guard in
  a new process group of its own, so the group's id is the guard's pid and is known the moment the
  spawn returns, with standard input, output and error piped (the engine inherits them, so the
  worker's standard input keeps its single reader) and a working directory of its own below the
  run's temporary directory. Two FIFOs in that directory are the guard's channels
  (`process::protocol`): control, from the supervisor (`term <ms>`, `kill`), and status, from the
  guard (`ready <pid>`, `failed owner|lease|spawn|stopped`, and one last `outcome <exit|signal>
  <number> <engine|term|kill|owner> <ms>`). The supervisor opens both for reading and writing, so no
  open blocks and the guard sees end of file on the control channel only once the supervisor is
  gone.
- The guard, in this order: asks for SIGHUP when its parent dies; catches SIGTERM and SIGHUP (a
  caught handler is reset by `exec`, while an ignored signal would stay ignored in the engine) and
  unblocks both (a launcher may have blocked them, and the mask survives `exec`); becomes a child
  subreaper; opens its channels; takes a shared lease on the engines lock, on a descriptor without
  close-on-exec, so the engine and everything it starts hold the lease until the last of them has
  exited; checks that its parent is still the owner it was given, and that no stop arrived
  meanwhile; and only then starts the engine in its own process group and writes `ready`. A guard
  that finds its owner gone or a stop pending starts nothing and says so.
- **The guard alone ends engines.** `term` sends SIGTERM to the group, waits the grace, then sends
  SIGKILL; `kill`, end of file on the control channel or SIGHUP (the owner is gone), and SIGTERM to
  the guard itself, kill at once. Processes are found in `/proc` but signalled only through pidfds,
  once the process the pidfd opened has been checked to have the listed start time and to belong
  still to the group or the guard, so a reused pid is never hit. Whatever ended the engine, the
  guard then kills and reaps every process left in its group and every one reparented to it, pass
  after pass until none is left, releases its lease and writes the outcome. The supervisor takes the
  engine's end from that line, never from the guard's exit status.
- The supervisor is a child subreaper too. A guard that has not written `ready` within the startup
  bound, 10 s (`process::STARTUP_BOUND`; a guard answers in milliseconds), is killed. A guard that
  dies before its outcome, at any point, is the one case where the supervisor kills an engine:
  SIGKILL to the guard's process group (its id cannot be reused while the guard's zombie is not
  reaped, so the guard is reaped only after), then it kills and reaps whatever was reparented to it
  from below the guard (in the group, or holding the lease), and the step ends Aborted ("The
  engine's supervisor process failed"), or Failed when an error was already received. The engines
  lock stays held until the last of those processes is gone.
- The kernel ties the parent-death signal to the thread that started the guard, so the supervisor
  starts guards from the thread that lives as long as its run; a guard whose thread ends ends its
  engine, as when the owner dies.
- No `unsafe`: `rustix` for the pidfds, FIFOs, locks and waits, `nix` for the signal mask,
  `signal-hook` for the caught handlers. In Flatpak the sandbox's process namespace also ends
  everything with the application.
- The report channel of Mlucas is a FIFO in its working directory, given as `-report <fifo>`
  (`process::Report`). The supervisor opens it for reading, non-blocking, before the spawn, then a
  write end of its own, so the reader never sees end of file while Mlucas has not opened it yet or
  between its writes. The end of the reports is decided by the process, not the FIFO: once the guard
  has reported the engine's exit, the supervisor closes its write end and drains the FIFO to end of
  file, so a line written just before the exit is read. Standard output is drained into a small ring
  buffer, never parsed.

### Load pattern

Core by Core's "Load Pattern" (`test::LoadPattern`) stops the engine for a moment now and then, so
that the core drops to idle and climbs back to its highest clock: "Load and Idle" runs it 10 s, then
stops it 1 s; "Rapid Load and Idle" 500 ms each. The method is CoreCycler's; the transitions it
adds are where some undervolted cores fail, which Cautes does not measure.

- **One schedule** (`schedule::Schedule`): a load window and an idle window in turn, from an epoch
  on `CLOCK_MONOTONIC`, which every process of the machine shares. Where a moment falls, its window
  and the next switch are a pure function of the time since the epoch, so every party agrees on
  each window without telling the others. A schedule takes a load window of at least 50 ms and an
  idle window of at most 5 s.
- **The guard switches.** With `--load-idle <load ms> <idle ms> <epoch ns>`
  (`process::Launch::load_idle`), the guard starts its engine only inside a load window with at
  least 20 ms of it left, and otherwise waits for the next one, serving its stops as it does while
  starting (a `term`, a `kill` or the owner's exit during the wait ends it as `failed stopped`, with
  nothing started). It then sends SIGSTOP to the engine and its group at the start of each idle
  window and SIGCONT at the start of each load window. The boundaries are best effort: Linux can
  deschedule the guard anywhere, so on every wake-up it reads the schedule again and applies the
  phase it is in.
- **Every switch is confirmed.** After each STOP or CONT the guard reads the engine's state in
  `/proc/<pid>/stat` (`T` after a STOP, anything else after a CONT), and tries again on its next
  wake-up. A signal the kernel refuses, a state still wrong when the window ends, or a window that
  went by without its switch, is a failed switch: the guard kills the engine, and its outcome has
  the cause `kill` and ends with `switch-failed`. A signal that finds the engine already exited is
  not one: the engine's own exit is reported as without a pattern. Before a `term`, a `kill` or the
  owner's exit ends the engine, a switch still waiting is read once more and fails if it is still
  not confirmed; on a `term` the guard stops switching, sends SIGTERM, then SIGCONT, which confirms
  nothing.
- **What the guard reports.** A status line `idle <ms>` or `load <ms>` (the time since the epoch)
  for each switch it confirms, written without blocking and only evidence, and in its outcome
  `windows <first> <last>`: the range of idle windows, by their cycle from the epoch, in which it
  read the engine stopped. The range has no gap, because a missed window is a failed switch.
- **One epoch per turn.** The supervisor fixes the epoch when a Core by Core turn starts, on both
  clocks (the machine's monotonic one for the guards, the run's for itself), and gives it to every
  engine of the turn, both threads of a core and every restart.
- **The active clock.** A patterned engine's silence, its time without verified work and its slice
  are measured on an active clock: the run's clock less the scheduled idle since the engine's spawn,
  each idle window counted once. The schedule decides it, not the guard's status lines, so a line
  dropped or late changes nothing; a resume that never comes is a failed switch, and the watchdog
  still catches a dwell long enough. The startup bound grows by one idle window, the time a guard
  may wait to start its engine. The turn's end, the scheduled end, the stop bound and the grace stay
  on the run's clock, and so does the estimate.
- **The judgement** (the termination table): an engine that ended by itself is judged by its own
  exit, a failed switch or not, so a wrong result or a crash is never hidden; otherwise a failed
  switch ends the engine Aborted, "The engine's supervisor process failed", whatever it verified or
  why it was ended, so it is never a pass.
- **Pauses.** A pause of a core is an idle window of the schedule in which every thread of the core
  was confirmed stopped: per CPU, the union of the windows the guards of its engines reported (a
  restart's included); per core, the windows all its CPUs share. `TurnEnded` carries them as
  `load` (`supervisor::LoadIdle`: the pattern and the count), computed when the turn ends and
  stored, so a replayed record shows what the live run showed. Windows are counted, never time: no
  paused or active time is claimed. `RunState::pauses` sums them per core over its turns, and the
  CPU map gives each core's count in its tooltip (ui.md, "CPU map card").
- **Where it is chosen.** The setup page's row "Load Pattern", the sequence file's `load_pattern`
  and `cautes run --load-pattern`; it shows in the step's summary ("1 round, 2 min per core, load
  and idle"), so in the sequence page, the history and the result's parameters.

### Verdicts and state

`RunState` is a plain value, changed only by `RunState::apply(&RunEvent)`. It holds the phase, the
state of every logical CPU, the errors, the events and the verdict; for a sequence, the steps with a
verdict each and one overall.

- Verdicts: Passed, Failed, Stopped, Aborted, Interrupted. A run with an error is Failed whatever
  happens after it. A safety stop gives Aborted. Interrupted is never produced by a live run; it is
  what a record without an end becomes.
- States of a logical CPU: not yet tested, waiting, running, passed, failed, skipped, not part of
  this test, no errors before the stop.
- Error kinds: wrong result, crash, hang, diagnostic failure, memory error, reported by the kernel.
  Each carries the logical CPU or address, the time into the test, and the temperature and clock at
  that moment.
- Throttling is an event, not an error, and exists only where the kernel counts it: "the CPU
  throttled for 14 s".

The same function serves three users: the supervisor, to know the verdict; the application, to show
a run; and the history, which opens a past run by replaying its record. A past result and a live one
are the same data in the same widgets.

`engine::state` holds it, built with a `Setup`: the steps (a single test is a run of one step), each
with its `Layout` (the CPUs it tests at once, the Core by Core turns with the CPUs of skipped cores
and the rounds, or the memory worker's threads) or none when its test is not available here; what a
failed step does to a sequence; the machine's logical CPUs and the core of each. It keeps no text:
the window words what it holds. It reads no sample: what it needs of them comes in other events,
so that the journal, which keeps no samples, replays to the same state.

- **Events it needs besides the engines'**: the supervisor reports each Core by Core turn
  (`TurnStarted`, `TurnEnded` with whether the turn ran its time) and the worker taking its memory
  (`MemoryPreparing`, `MemoryTaken`), and a stop says who asked: "Stop" (`User`), the window closed
  (`WindowClosed`) or Cautes quit (`Quit`). `Interrupted` is never emitted live: the record's loader
  adds it to a record without an end.
- **Steps**: each `Started` of the supervisor begins the next available step; unavailable steps
  before it are marked skipped and logged at that time. `next_step()` names the step the next start
  runs, and is none once a stop or abort came, the last step ended, or a failed step ended a
  sequence that stops (rule 17: the failing step runs to its end first). "Stop at the first error"
  ends the whole run at the error whatever the sequence says. The step that was running when a run
  stopped, was aborted or was interrupted takes that verdict (rule 24); the steps after it stay
  waiting.
- **CPU states** follow ui.md, "Which state a CPU has", with two choices of this task: a CPU that
  had an error in any step reads Failed in every later step too ("so far" is the run), and once a
  step of CPUs tested at once has ended, a CPU reads Passed only when the supervisor ended its unit
  as Passed, so a CPU whose engine verified nothing reads "No errors before the stop". Core by Core
  counts the turns each CPU completed without an error: a core passes with one per round; a run of
  a time or until stopped counts the rounds the most advanced core ran.
- **Errors** keep the time into the run, the step, their CPUs (none for memory and the kernel), and
  the package temperature and the CPU's clock of the last sample, which the supervisor stamps on
  each error (`RunError::temperature`, `clock_khz`). The first 1000 are kept
  (`ERROR_CAP`), the rest counted. A unit the supervisor ended as Failed fails the run even without
  an error event, which the supervisor never sends but a record could hold.
- **Throttling**: the supervisor turns the throttle time the kernel counts for each CPU into
  episodes: the largest rise of a CPU between two samples continues one (a CPU missing from either
  sample counts none), and the first sample without a rise, or the end of the run, reports it as
  `Throttled`, logged as "the CPU throttled for 14 s".
- **The event log** keeps its newest 400 lines (`LOG_CAP`, the most ui.md shows); "Ended: …" is
  always the last.
- **Memory rounds**: the supervisor logs `MemoryRound { first, last }` when the lowest completed
  count over the worker's threads (`progress`, `threads[].rounds`) passes the last round logged,
  one event per report however many rounds it covers, and at `done` the rounds up to
  `done.rounds` not logged yet, never beyond. A finished round is never inferred from the round a
  thread is in: a thread can end its only round still reporting round 0. The counts are untrusted:
  a report whose counts are above the plan's rounds, above what the bytes it reports allow (a
  thread's round moves its part, `bytes / threads` of the `started` line, at least once, so the
  sum of the counts times the part is at most the bytes moved; at `done`, every thread's part
  `done.rounds` times), for threads the `started` line did not announce, or going down, is
  counted as malformed (logged once) and its counts ignored; a `done.rounds` lower than a round
  already logged leaves the log as it is (published events are never retracted) and is logged as a
  warning. Rounds feed the event log and the memory card only; the verdict stays on the pass rule
  of "The worker's protocol".
  `MemoryProgress` carries the slowest thread's pattern test and the round it is in, system swap
  in use and its size, the pressure and the available memory, all optional in the journal so a
  record written before them loads (format 1 unchanged); the `Layout` of a Memory step adds its
  rounds and its pattern tests the same way.
- **Self-tests** (rule 27): `RunState::self_tests` counts, per CPU and per step, the verified
  reports of Mlucas on that CPU and of OpenDCDiag on each of its CPUs, with the time of the last;
  the memory worker's seconds are no self-tests. The journal keeps no verified report, so the
  recorder writes each step's counts as one `SelfTests` line before its `Finished`, and a record
  replays to the counts the live state had (a step cut by a freeze has none).
- **Nothing verified**: a step that reached its scheduled end with an engine that proved nothing
  (every diagnostic test skipped, a Mlucas that verified no radix set) is Aborted, with the reason
  `NothingVerified`; never a pass. Without a stop a step passes only when every unit the supervisor
  ended passed, so a CPU one of whose processes verified nothing does not pass the run. Decided with
  the user on 2026-12-04; its short reason and sentence are in ui.md ("Safety stops"), as are those
  of the supervisor's other aborts.
- **Affected cores** (M7.5): `RunState::affected_cores` gathers, as the events arrive, the cores
  "Retest Affected Cores…" tests again: each core with a processor error, the core whose Core by
  Core turn ran when the machine froze or restarted (whatever the verdict, so a run Failed "then
  interrupted" counts both), and the core whose turn ran when an abort, a safety stop or an error
  without CPUs (the kernel's count, a machine check) arrived; the error itself stays the
  machine's. A stop by the user affects no core. They are taken when the event arrives, before the
  cap on error details, because the supervisor sends `TurnEnded` (which closes the open turn), then
  `Ended`, then `Finished`: at the end the turn is gone. `affected_step` keeps the step of the
  first. A replayed record gives the same cores as its live run.

### Retesting the affected cores

`engine::retest` holds the one rule the window and `cautes run core-by-core --retest` share (M7.5):

- **The workload** (`retest::workload`): the step during which the first affected core was found,
  from the record's `definition`. A Core by Core step is copied whole; for another kind, the first
  Core by Core step of the run is, or Core by Core's defaults when there is none, with the
  computation size and the instruction set of the step where the core was found when it has them
  (All Cores, Processor and Memory). Of the group "Core by Core" the time on each core and the
  threads carry over; the order becomes "In sequence" and the length one round. A record without a
  definition retests Core by Core's defaults.
- **Whether the record is this machine's** (`retest::applies`). A record names cores as `(package,
  core)`, which another machine has too, so a record keeps the machine's app-specific ID in
  `private.json`: HMAC-SHA256 keyed with `/etc/machine-id` (readable inside the Flatpak) over the
  text of Cautes's application ID, its first 16 bytes marked as a version 4 UUID, after the scheme
  of systemd's `sd_id128_get_machine_app_specific` (which takes a 128-bit application ID, so the
  values differ). At most 64 bytes of the file are read. The raw machine ID is never stored. With
  both IDs known, a retest needs them equal and every affected core to have the logical CPUs it had:
  a processor swapped under the same installation is refused. A record from before M7.5 has no ID:
  it is retested when the processor model (the model name on x86-64, the implementer, part and
  variant on aarch64) and the logical CPUs of every affected core match, and the setup page says the
  cores are matched by number. Everything else is refused: another ID, an ID that cannot be read
  here, a record whose cores cannot be told apart (a logical CPU without its package or core), or
  one whose snapshot holds no topology.
- **The cores to skip** (`retest::skip_for`): the setup keeps the target cores, and at the start
  every core of the machine as it is then but the targets is skipped, so a core that came online
  since the page opened is skipped, not tested; a target that is gone, or has no CPU in the
  affinity, refuses the start.
- **The ID never leaves the machine.** The session writes it into `private.json` from its
  `Environment` (the window's machine source reads it, a demo machine has its own); the export,
  the shared text and the support report never carry it, whatever the privacy switches, and the
  report counts it among the private values it scans for.

### Safety stops and warnings

Pure functions over samples: a temperature at or above the limit in force (the sensor's own, where
plausible, or the user's), a laptop that went to battery, memory that ran short (which the worker
reports itself). Each ends the run as Aborted with its reason. The checks before a start (power
saver, battery, a busy CPU, little free memory) are the same kind of function and only warn.

`engine::safety` holds them; the run's `Safety` (the limit in force, "Stop When Switched to
Battery", the processor's temperature sensors) is settled before the start and goes into the record
(rule 4).

- **The limit in force** (`limit_in_force`): none with the preference off; else the user's value
  when set; else the processor's reported limit. The reported limit is the lowest plausible `crit`
  of the processor's temperature sensors, else the lowest plausible `max` (desk research, "Safety
  stops"): 100 °C on the Intel captures, where the Xeon E-2124G also reports a `max` of 80 °C, and
  none on AMD's `k10temp`. The temperature compared is the package temperature, as ui.md says: the
  hottest channel labelled `Package id` (`coretemp`), else `Tdie`, else `Tctl` (`k10temp`), else the
  hottest channel of those sensors; an error records the same value.
- **When**: the supervisor checks every sample with a `Watch`, while the run prepares as while it
  runs, and no longer once it is stopping. A stop is `Stopping(Safety(…))` right after the sample's
  event; the temperature stop carries the temperature reached and the limit, for the sentence.
- **Battery**: a laptop is a machine with a system battery (not a device's, such as a mouse's); it
  is on battery when no mains supply is online, or without a readable mains supply when a battery
  discharges; an unreadable value is unknown, never "offline", so a failed read is no switch. Only a
  switch from mains to battery during the run counts: it stops the run with the preference on, and
  is the event `SwitchedToBattery` with it off. A run that starts on battery had the warning before
  its start.
- **Short of Memory**: the worker's status 3 (it backed off) is the safety stop Short of Memory;
  after an error the run stays Failed, "then aborted".
- **Warnings** (`warnings`), in ui.md's order: Power Saver (read by the application from
  power-profiles-daemon), on battery, a busy processor, little memory (only when a memory test can
  run), another run (`lock::another_run`). Busy is other programs using more than a quarter of all
  logical CPUs (`BUSY_SHARE`) over the last 10 s of samples; little memory is the memory test's
  default size below a quarter of all memory, never claimed without `MemAvailable`. The probe for
  another run holds the active-run lock shared for an instant, and a start tries the lock five times
  2 ms apart, so a probe never refuses a start. The user's "Stop At" is not range-checked here: the
  settings keep it within ui.md's 50 to 110 °C. Naming the busiest programs needs a reading of
  `/proc` that `machine` does not have; the warning gives the share alone, an accepted gap of
  `1.0.0` ([roadmap][roadmap-after-100]).

### The cooling result

`engine::cooling`, in two parts, with the numbers below.

**Settling.** The supervisor follows the temperatures of a Cooling test on every sample
(`Settling`): the sensor chosen under "Settled When", or with Automatic every temperature channel of
the machine but those of graphics cards (`amdgpu`, `radeon`, `nouveau`, `i915`, `xe`), whose
temperature follows the card's own load, not the processor's. A channel is steady when the means of
its last two windows differ by at most the change below, and the test settles at the first sample at
which every channel it follows is steady. Each curve flattened where its two windows meet, one
window before it became steady: that is when the test "settled after", named with the channel that
became steady last, the slowest. The supervisor then sends `Settled` (a journal line) and ends the
test as scheduled. When the maximum time comes first the test ends there, passes when it found no
errors, and did not settle (rule 23 of [ui.md][ui]). Nothing settles within the first
two windows, ten minutes.

**The limit.** `classify` reads the series of the package temperature and the mean clock of the CPUs
under load, and the sustained values are the medians of its last half. In this order: the throttle
counters rose in that half, or the sustained temperature is within the margin of the reported limit
(`crit`): temperature, reported. No limit reported and the temperature held at a ceiling (its 90th
percentile within the spread of its median) from the floor up: temperature, inferred from
behaviour, the 5950X's case, whose `k10temp` reports neither a limit nor a throttle count. The
sustained clock is at least the clock share of the mean highest clock (`cpuinfo_max_freq`, or the
highest mean clock seen when that is higher, since `acpi-cpufreq` reports the base clock): clock.
Anything else holds the clock below its highest at a temperature below the limit: power. Measured
power takes no part: most machines have no power sensor without root ([spike
3][spike-5], finding 6). `Analysis` follows the events of a run and
gives the result of a Cooling test that ended as scheduled, settled or at its maximum; a run stopped
or aborted has none (ui.md, "Cooling result card"). `session::LastStepCooling` feeds it the events
of a run's last step when that step is a Cooling test that can run here (the generation of the last
start of the supervisor), so a sequence that ends with Cooling gives the same result as a Cooling
test on its own; the harness prints it, and the window shows it on its card.

| Number | Value | Source |
| --- | --- | --- |
| Window | 5 min | windows of 2 min fit inside one step of a sensor that reads whole degrees: the desktop's water sensor (`asus_wmi_sensors`) read 33 °C for three minutes while rising 0.3 °C a minute, and was called settled after 10 minutes instead of the 20 its curve reads |
| Change | 0.5 °C | with the window, a rise of at most 0.1 °C a minute; the laptop's NVMe drive held 27.9 °C from minute 14, its third sensor still rising 0.06 °C a minute |
| Clock share | 86 % | servers at their highest all-core clock under load on every CPU: 91 % (Xeon E-2124G) and 95 % (Ryzen 5 PRO 5655G); the highest of a laptop held by power, 82 % (i7-6600U, Mlucas SSE2) |
| Floor | 85 °C | the 5950X (limit 90 °C) held Tctl at 88.3 to 90.3 °C under every Mlucas and mprime load; the laptops held by power stayed at 72 to 79 °C |
| Spread | 1 °C | the 5950X's 90th percentile is within 0.4 °C of its median, though it dips to 86 °C when Mlucas changes its length |
| Margin | 5 °C | not measured: no recorded machine came within 20 °C of a reported limit |

The recordings of [spike 3][spike-5]
(`engine/tests/testdata/series`) are classified as the spike found them: the desktop limited by
temperature, inferred, the laptops by power, the two servers by clock. Full-length Cooling
recordings taken with the harness (`engine/tests/testdata/cooling`) settle where the curves read:
laptop 1 after 15.6 min on its NVMe drive (read off the curve: 14 min), its package alone after 7.4
min (flat from minute 4: a sensor that settles within seconds is read up to one window late, which
the slowest sensor, being slow, is not); cut at 15 min it reaches its maximum unsettled. The
desktop, its water already at 36 °C from a run an hour before, settled after 40.2 min on its NVMe
drive, which steps up a whole degree every nine minutes or so, the last time at minute 38; the water
was flat from minute 24, the regulator from minute 32, and the memory modules still rose 0.08 °C a
minute, within the change; cut at 40 min it reaches its maximum unsettled. Through the harness both
ended by themselves: the desktop after 45 min, limited by temperature, inferred; laptop 1, from
cold, after 17.5 min (settled after 12.5 min, on its NVMe drive), limited by power.

### The run record

Written by the supervisor while the test runs, so that a run records itself with the window closed
and a frozen machine leaves evidence. One directory per run in `$XDG_DATA_HOME/cautes/runs/`:

| File | Content | Written |
| --- | --- | --- |
| `run.json` | Test or sequence with its options, the hardware snapshot, versions, start time | Once, at the start |
| `journal.jsonl` | `RunEvent`s, one per line: phases, steps of a sequence, turns of cores, errors, throttling, safety stops, and a progress checkpoint every few seconds | Appended; flushed to disk at every error and at every checkpoint |
| `samples.csv` | One line per second, columns declared in the first line | Appended; flushed every few seconds |
| `result.json` | Verdict, per step for a sequence, and the summary shown in the history list | Once, at the end |
| `private.json` | The host name, each memory module's slot and serial number, and the machine's app-specific ID (`RunPrivate`), mode 0600 | Once, at the start |
| `live.lock`, `writer.lock` | Held by the live run, and by the writer until its last write | Created at the start |

A directory without `result.json` that no live run owns is an interrupted run: its journal says what
was running when it ended. Progress is recorded as checkpoints, not per report, so that eight hours
on 32 CPUs stay a few megabytes.

`engine::record` writes and reads it. The directory is `runs/<start in Unix milliseconds>`
(`cautes-devel` instead of `cautes` for the development build), with `live.lock` and `writer.lock`
beside the files.

`run.json` holds no private value. `private.json` keeps the values a shared result may name, as
they were when the run started: the host name (`/proc/sys/kernel/hostname`, read into the
snapshot as a `Private` that is never serialised) and each module's slot and serial number, so
that a result shared after a failing module was swapped names the module that was tested. It also
keeps the machine's app-specific ID for a retest ("Retesting the affected cores"), which nothing
shares.
`RunPrivate::of` is the one function of `engine` that reads a `Private` value (the
`private_values` meta-test). A record without it (one written before M6b) has no serial numbers
and no host name to share. `run.json` also keeps the run's `definition` (`Definition`: every
step's test with its options as chosen, the CPU choice, the requested memory, and what a failed
step does), the input a new start plans from ("Run Again"), since the setup cannot rebuild it; a
record without one, or with one that does not check out as `engine::test` checks a test, reads it
as none and loads the same. The snapshot reads back into a `machine::Snapshot` (every type of it
deserialises; a private field comes back without its value, a field the snapshot leaves out of its
JSON as not recorded); a snapshot that does not read back leaves a result without its hardware,
and never stops the record from loading.

`run.json` (`RunInfo`) carries the run's `origin` when its caller gave one: `{"test": "<kind>"}`
for a test started on its own, `{"built_in": "quick_check"}`, `"overnight"` or `"undervolt_check"`
for a built-in sequence, `"sequence"` for one of the user's. The field is optional and format 1 is
unchanged: a record written before it loads with no origin, and none is inferred from its title or
steps, so it gives the Test view no "Last run" caption but can still be its interrupted card.

`run.json` also carries the run's `sensors` (`RunSensors`), decided once when the run is planned
(`RunSensors::decide`, from the request's `SensorChoice`: the user's pins and derived pair): the
pinned sensors that named exactly one channel then, the derived power among them only while it is
the source, and the power source, `{"measured": <identity>}`, `{"derived": {current, voltage}}`
or `{"not_measured": "derivable" | "battery_only" | "no_inputs"}`. The record keeps that one
decision so that everything about power in a run follows it and a sensor that disappears after the
start cannot change a result's words: the samples' columns follow it now; the graph's panel and
note, the package card and the result follow it from M6a task 5, and only the setup buttons and
the names then follow the current settings. A record without the field has no pins,
and its power source comes from `record::legacy_power`, which reads only the kinds, identities and
drivers of its snapshot's sensors: a power channel `eligible_power` would take is `measured`,
anything else `not_measured: "unknown"`, never `derivable` (whether its inputs were a battery's
cannot be known); the machine the application runs on is never read for it. Format 1 is unchanged:
every addition is optional.

- **Who writes**: a `Recorder` belongs to whoever runs the test or the sequence (the harness, the
  application), since a sequence is several starts of the supervisor and one record. It takes each
  `RunEvent` without blocking and keeps the run's `RunState`; a writer thread owns the files and
  takes its lines over a channel of 1024. Blocking record I/O never runs on the supervisor's loop
  nor on the caller's: when the writer is behind, samples are dropped and counted, and journal
  lines are kept in memory until it takes them. Routine lines (turns, starts of engines,
  throttling, checkpoints) are kept up to 4096 and errors up to 1000 (`ERROR_CAP`), past which
  they are dropped and counted; starts, stops, aborts, ends and the verdict are never dropped, so
  a writer that recovers still writes the run's end and its errors before `result.json`.
- **What the journal keeps**: one `Line` per line, an event, a checkpoint or each CPU's last
  values, each with `format` 1 in the files around it, and its `seq`: everything the recorder
  takes that becomes a line, of the journal or of `samples.csv`, gets the next number of one
  counter as it is taken, before it reaches the writer, so a past run's events and samples can be
  put back in the order they came in, and a number missing is an item dropped. No sample (they go
  to `samples.csv`), no verified report (each step's self-tests per CPU are one `SelfTests` line
  before its `Finished`), and of the memory worker's progress only the latest, at each checkpoint
  and before the run's end. Errors,
  stops, aborts and ends are synced (`fdatasync`) as they are written, so an error survives a
  reset once its line is written: the window is the time the writer takes to reach it, a few
  milliseconds unless it is behind. A checkpoint every 10 s (`CHECKPOINT`), synced too, carries
  the last values (`lastValues` of ui.md: the package temperature, the clock of the running turn's
  CPUs or the mean clock, the first voltage labelled "Core", and `pinned`, the values of the first
  two of the run's pinned sensors that are neither a package sensor nor the derived power, absent
  in older records). Before each step's `Finished` a `latest` line keeps each CPU's last clock
  and load (`Latest`), which only the end of a run shows (the CPU map): a per-CPU column on every
  sample would not keep eight hours on 32 CPUs within a few megabytes. `samples.csv`
  (`SAMPLES_HEADER`: the seconds into the run, the mean clock, the time on the run's clock in ms,
  `seq`, the highest clock, the mean clocks of the performance and of the efficiency cores of a
  processor with two kinds, and the throttle events and time counted since the run's first reading;
  then every channel of the first sample by identity, a second channel of one identity marked `#2`
  and on, then each pinned sensor of another kind and the derived power, `cautes/derived/power1`;
  the run's pins and its measured power have one column each, by identity, with a value only
  while the identity names one channel) is flushed every 10 lines and never synced. A record
  before M6b has only the seconds, the mean clock and the temperature and power channels. A
  failure to write it is logged and does not hold up `result.json`. Each line is a `Row`, made
  by a `SampleReader`: the same type the window's reducer takes from a live sample, so a past run
  reduces to what its live run showed.
  Eight simulated hours on 32 CPUs, with a restart of each CPU every minute, write a journal under
  3 MB and samples under 5 MB (`eight_hours_on_32_cpus_stay_a_few_megabytes`).
- **Durability at the start**: before any engine runs the record is built where no listing
  looks, in `runs/.creating-<name>`, under `runs/.history.lock` held shared: `live.lock` and
  `writer.lock` are created and locked at once, then `run.json`, `private.json`, an empty
  journal and `samples.csv` are created and synced, then the directory. It is then renamed to
  `runs/<name>` without replacing anything (`renameat2` with `RENAME_NOREPLACE`; a name taken
  meanwhile moves on to `-2` and on) and `runs/` is synced, so a record appears whole, already
  live; the locks are on open descriptors and survive the rename. A file system that takes no
  flags on a rename (NFS and eCryptfs answer `EINVAL`) gets a plain rename, still under the
  history's lock: a directory is never renamed onto one that holds anything, and a record always
  holds its files, so a taken name is still refused. A start that crashed leaves its
  `.creating-` directory, which the next listing removes once nobody holds its `live.lock`; a
  start that fails once its record is published (`runs/` not synced, the writer's files not
  opened, its thread not spawned) takes the record out again while it still holds its locks, so
  no record of a run that never began is listed as interrupted.
- **The writer's lease**: `writer.lock` is locked on the caller's thread when the record is made
  and moved into the writer thread when it is spawned, which unlocks it only after its last write
  (the sink and its buffered samples gone). With `live.lock` held by the recorder until `finish`,
  one of the two is held from the start to the writer's last line, including a `result.json`
  published past the save bound. A record without `writer.lock` was written before the lease;
  only `live.lock` counts for it, and a Cautes from before M6b still writing beside this one is not
  supported.
- **The end**: `Recorder::finish` hands the writer `result.json` and waits at most the save bound,
  5 s (`SAVE_BOUND`). It releases the record's lock whatever happens: the lock is held on a
  descriptor of the recorder's, never the writer's. Past the bound it reports "The record was not
  saved within 5 s" with the verdict, which the caller shows, and the writer is left to finish: it
  may publish `result.json` later, and then that file holds the verdict already reported, the
  terminal lines are written before it and nothing after it. `finish` returns, beside the outcome,
  a `WriterDone` that resolves when the writer thread has exited: at once after a save within the
  bound, and after the late publication otherwise. `result.json` goes to a temporary
  file, synced, renamed, and the directory synced. It holds, beside the verdict, the counts of the
  samples and journal lines dropped (`dropped`) and the cooling result of a run whose last step is
  a Cooling test (`cooling`, from the session's own `LastStepCooling`), both absent in older
  records.
- **Loading** (`record::load`): a record whose `live.lock` is held is live. Otherwise
  `result.json`, when present and parseable, is authoritative; else the valid prefix of the
  journal is, replayed: a line without its newline, or that does not parse, ends the prefix and is
  counted with the lines after it, never a load error. The journal and `samples.csv` are read up
  to 64 MiB (`MAX_READ`), and every line is checked before any reducer sees it
  (`validate_events`): its time lies between the run's start (the first line, a start) and the
  end `result.json` gives plus the save bound; the lines the recorder writes in order never go
  back in time (the memory worker's progress is exempt: the recorder holds it back and writes it
  after newer lines, or again at a checkpoint, with its own time); the steps, the turns' cores and
  the CPUs exist in the record's setup; a memory round has `1 <= first <= last` and, where the
  step's layout has a ceiling, `last` within it. The first line that fails ends the prefix like
  one that does not parse. The reducer of the result page draws at most `BUCKETS` bands for one
  report of rounds, whatever it claims. `record::events` and `record::samples` read a past run
  the same way: the valid events and checkpoints, and `samples.csv` by the identity of each
  column, up to the first line that is cut, has another number of fields, holds something other
  than a number, or goes back in time. Such a record ends at its last line as
  Interrupted, or Failed "then interrupted" after an error (rule 47), with the time and the step
  and turn of that line. This is also what a failed save leaves: History shows the record as its
  files prove it, and a journal that reached the run's end replays to the verdict itself.
- **A past run** (`run::replay`, the result page): its journal's events, its samples and each
  step's last CPU values go through the reducer a live run uses, in the order of their numbers (a
  record before M6b by time, a sample after the events of its second), and `result.json`
  outweighs them: the verdict, its reason, the error counts, the duration and the cooling result
  are its (`RunState::conclude`). A record without it ends as interrupted where its journal ends.
  The run is planned again from its `definition` on its own snapshot, with the record's safety,
  sensors and engine versions (rule 4; `run.json` keeps the engines' versions since M6b). A
  record that dropped samples or lines (its counts, or a gap in the numbers), or whose samples end
  early, carries a note, as does one whose journal stops making sense. Every scripted run of the
  demo that ends replays to the live view exactly; a frozen one keeps its verdict and log, without
  the samples not yet written and each CPU's last values.
- **The history** (`record::list`, `delete`, `retain`): `list` gives every record newest
  first with a `Summary` (live, ended or without a result; the outcome with an aborted run's
  reason and the duration; the errors counted; the steps). A record with `result.json` costs two
  small reads (`run.json` and `result.json`); only one without is replayed. 500 records with a
  result list in 28 ms (debug build, the development machine). A record that does not read is
  logged once and left out, and one deleted while it was read is no broken one. Every directory
  whose name starts with a dot is skipped. `delete` takes `runs/.history.lock` exclusively, so a
  window and a `cautes` command delete in turn, then the record's `live.lock` and `writer.lock`
  without waiting: a record whose run or writer holds either is refused. Holding all three it
  renames the record to `runs/.deleting-<name>`, syncs `runs/` and removes it, so a crash halfway
  leaves nothing a listing would show as interrupted. When nobody holds the history's lock, `list`
  removes the leftovers: a `.deleting-` or `.creating-` directory (never a symbolic link) whose
  name is one the record gives a run (`record::is_run_name`), the second only once its
  `live.lock` is free. `retain` (rule 48) deletes, through `delete`, the runs that started
  before now less "Keep Runs" (a month is 30 days, 3 months 91, a year 365), never a live run or
  one whose writer holds its lease, and never the newest of the other runs of each key: the
  origin (a test, a built-in sequence, a user's sequence by name) or, for a record without one,
  the title. A live run is protected on its own and is not the newest of its key, so it cannot cost
  the only finished run of its kind its place.
- **The window's history** (`src/history.rs`): at start one blocking task makes `runs/` when it is
  absent, runs `retain` and then `list`, and the Test view's index (`history_index::index`)
  and the History view are built from the same entries; `runs/` is watched once retention is
  done, and read once more. A record still live, or whose writer holds its lease, is not listed:
  the list holds the runs that ended and were saved. Each record's lease is looked at before
  `list` reads it, and again after: a record read while its writer could still publish its
  result waits for the next read, so a result saved late is never shown as interrupted. A
  `gio::FileMonitor` on `runs/` (and one on its directory, which sees `runs/` removed and made
  again) gathers the changes that add, rename or remove a file for 500 ms into a new `list` off
  the main thread, the latest one winning; a journal or samples appended to changes nothing.
  Neither a result renamed into a record nor a lease let go changes `runs/`, so each record not
  yet listed is watched as well, and its two locks are read every 5 s off the main thread: the
  history is read again only when one of them changed, and the poll stops when no record is left
  waiting. Views are told only when a record listed, its standing or its outcome changes. "Clear
  History" deletes every record through `delete` off the main thread, also one that does not
  read; a live record or one still being written is refused and kept.

### The export

"Save as JSON…" in the share dialog writes a run record as one file (ui.md rule 50), made by
`engine::record::export(directory, Privacy)` off the main thread and written through the file
chooser portal (`gtk::FileDialog`, then `gio::File::replace_contents`):

```json
{"format": 1, "run": {…}, "result": {…}, "journal": [{…}, …], "samples": "seconds,…", "private": {}}
```

- `run` is `run.json` and `result` is `result.json`, or `null` for a record without one (an
  interrupted run). `journal` holds the journal's lines up to the first that does not parse, each
  as its object; `samples` is `samples.csv` as text. Both are read up to `MAX_READ`, the two JSON
  files up to the record's own cap, like every read of a record.
- `private` holds only what the two switches allow, the same settings as Preferences' "Sharing
  Results" (`include-serial-numbers`, `include-host-name`, both off by default): `host_name`, and
  `modules` with each module's `slot` and `serial`, from `private.json`. With both off it is
  `{}`, and since `run.json` holds no private value (its machine description is redacted when it
  is written), the file names neither the machine nor its modules. The machine's ID in
  `private.json` is never exported, whatever the switches.
- The shared text (`words::share::text`) follows the same switches. It is made by
  `run_view_model::share` from what the result page shows (`run_view_model::finished`), the run
  read back by `run::replay` with its `private.json`, so the page and the text cannot disagree; the
  Test view's "Share…" reads the run's saved record the same way, and is insensitive until the
  record is saved. The demo gives each machine the host name of the brief and a serial number to
  each filled slot (`demo::private`), kept in `private.json` by its seeded and played runs.

### A run

`engine::session` runs a test or a sequence the way the harness and the application start one, so
both share it. `Planned::new` plans every step on this machine (a step whose test is not available
here keeps its reason and is skipped) and settles what `run.json` holds before the start: the
setup of each step, the safety stops in force (rule 4), the snapshot. `session::run` refuses a run
none of whose steps can run, with the reason of its first step, and takes the active-run lock,
before any record exists: a refused start leaves nothing in History. It then creates the record and
holds the lock until the record has ended, across every step, so no other run starts between two
steps of a sequence (each start of the supervisor gets a share of it, `ActiveRun::share`, a
duplicate of the locked descriptor). While the run's state has a next step it makes the step's
directory below `$XDG_RUNTIME_DIR/cautes` (first removing the `run-*` directories a killed run left:
under the lock none is live, and in the Flatpak a leftover can carry this run's process ID), starts
a sampler and the supervisor (each step a generation), records each event and hands it on, and ends
at `Finished`. A `session::Stop` stops the run, which also ends a sequence: it holds no request or
one `StopRequest`, "Stop" (`User`, also SIGINT or SIGTERM in the harness through `stop_on_signals`,
the interrupt key of a terminal through `Stop::on_terminal_keys`), the window closed
(`WindowClosed`) or Cautes quit (`Quit`); the first request wins and is the stop the run logs.
Requested before a step
starts, the step is recorded as started and stopped at once for that reason with no engine
started, so the run still ends Stopped and is saved. The record is ended within the save bound
whatever happens, and `Ended::writer` (a `WriterDone`) resolves once the record's writer thread
has exited, which a caller that reuses or deletes the directory waits for. A step that cannot
start after the first leaves the record without a verdict, so it loads as interrupted. The
`Environment` is `Send` (its sampler sources are made by a `Send` closure), so the application
builds it off its main thread and moves it to the thread that runs the session.

## The memory worker

`cautes-ramtest` grows out of the prototype of [spike 2][spike-4]:
one anonymous mapping, eight pattern tests in short rounds.

- **Size**: by default `MemAvailable` less a reserve of a tenth of `MemTotal`, at least the
  headroom `min(1 GiB, MemTotal / 4)`. Above 4 GiB that is the spike's rule (a tenth, at least
  1 GiB); below, the floor shrinks with the memory. An explicit size is accepted up to
  `MemAvailable` less the headroom, and refused above it with status 2; the worker keeps the
  headroom in every case. **Threads**: one per core by default, as the spike concluded; the
  prototype's cap at 16 is dropped ([ui.md][ui-tests-and-sequences]).
- A separate process, so that it is what the kernel kills first when memory runs out
  (`oom_score_adj` at its highest), and so that the application can kill it.
- It takes its memory in steps and lets memory pressure pace the filling; then it samples swap and
  pressure several times a second, compares them with the level before the test, and backs off
  fast; see [Size, filling and back-off](#size-filling-and-back-off).
- It checks for a stop request after every chunk of 4 MiB of a pass and of the fill, not once per
  pass.
- It locks what the limit allows and says how much; it asks for huge pages and says whether it got
  them. It depends on neither.
- Tests verify a word just before writing the next value where the pattern allows it: Block
  Sequential and Walking Bits chain their values, one sweep reading, checking and rewriting each
  word.
- Details for the first few hundred errors; counts and the histogram of bit positions for all.

It is validated as in the spike: a flip at every checkpoint in the unit tests, and flips from
outside through `/proc/PID/mem` by `ramtest/examples/inject.rs`, one test per run, transient
flips every quarter second or a bit held stuck until it is reported.

### Size, filling and back-off

| `MemTotal` | Headroom | Reserve | Default with all of it available |
| --- | --- | --- | --- |
| 1 GiB | 256 MiB | 256 MiB | 768 MiB |
| 2 GiB | 512 MiB | 512 MiB | 1.5 GiB |
| 4 GiB | 1 GiB | 1 GiB | 3 GiB |
| 64 GiB | 1 GiB | 6.4 GiB | 57.6 GiB |

- **Readings.** Required to start: `MemTotal`, `MemAvailable`, `pswpin` of `/proc/vmstat` (memory
  read back from swap) and the worker's own `VmSwap`; one missing at the start is status 2.
  `/proc/pressure/memory` is optional: without it the worker runs degraded, says so in `started`
  (`"pressure": "unavailable"`) and in a `notice`, paces the fill by `MemAvailable` alone and
  backs off on the swap rules alone. A reading is never taken as 0 when it fails: each safety
  reading keeps the time of its last valid value, and one without a valid value for more than a
  second ends the run with `telemetry-lost`, in the fill and in the test alike.
- **Baseline.** Before the mapping is touched, two seconds read every 200 ms: the stall rate of the
  system (the change of the pressure counter `some total` over the window) and the rate at which
  memory is read back from swap; the system swap in use, `SwapTotal - SwapFree`, is recorded.
- **Fill.** Huge pages are asked for first (`MADV_HUGEPAGE` on the whole mapping); then the
  mapping is made resident in chunks of 4 MiB (`MADV_POPULATE_WRITE`, or a write to each page on a
  kernel without it), in steps of 32 MiB. Each step just made resident is locked with `mlock`
  while the budget lasts, the soft `RLIMIT_MEMLOCK` less what the worker had locked before, so
  locking never faults in untouched memory or runs ahead of the pacing; a refusal ends the
  locking and is reported (`locked_bytes`), never a failure.
  After each step the worker reads the machine and pauses, reading again every 200 ms, while the
  stall rate over the step is more than 10 percentage points above the baseline, while the next
  step would leave less than the headroom available, or while `MemAvailable` cannot be read; so
  the kernel can give up its page cache. Pressure only pauses the fill; swap ends it (below). A
  fill that has not been able to take a step for 30 seconds ends with `fill-timeout`: pausing can
  wait for the page cache, not for memory another program took, and the worker does not shrink
  its size behind the user's back.
- **Back-off.** In the fill and in the test, more than 64 MiB read back from swap over the last ten
  seconds beyond what the baseline rate allows in that time (an allowance capped at the same
  64 MiB, so a burst caught in the baseline hides no later one; the window starts afresh with each
  phase), which means the desktop is being swapped out and needs its pages back, or the worker's
  own `VmSwap` above 64 MiB ends the run with `swap`. Read back counts `pswpin` and, where the
  kernel has zswap statistics, `zswpin`. Swap in use is not
  the measure: reclaiming page cache, the kernel also writes cold pages out (1.8 GiB while 35.7 GiB
  were filled on the development machine, of which 32 MiB were read back), and that harms nobody.
  In the test, sampled every 200 ms, a stall rate over the last second more than 10 percentage
  points above the baseline ends it with `pressure`; the window starts afresh with the test, so no
  sample of the fill counts, and the rule applies once a full second of test samples exists. A
  back-off stops the threads within their chunk, drops the mapping and exits with 3
  (`--max-swap-mib` and `--max-pressure` change the two limits).

### The worker's protocol

Version 1. Standard output carries one JSON object per line, each with `"event"` and
`"version": 1`. `seconds` counts from the start of the worker; addresses and 64-bit words are
hexadecimal strings; a reading the worker could not take is `null`, never 0. The golden file
`ramtest/tests/golden/session.jsonl` holds one line of each event and is the fixture of the parser
in `engine`.

| Event | When | Fields |
| --- | --- | --- |
| `preparing` | Once a second while the baseline is taken and the memory is filled, and at once when the fill pauses, changes why or resumes | `phase` (`baseline`, `fill`), `bytes` made resident, `target_bytes`, `locked_bytes`, `paused` (`null`, `pressure`, `available`, `telemetry`) |
| `started` | Once, when the fill and the locking are done and the tests begin | `bytes`, `threads`, `tests`, `seed`, `mapping` and `thread_ranges` (`start`, `end`), `locked_bytes`, `lock_limit_bytes` (`null` when unlimited), `huge_pages_advised`, `oom_score_adj`, `pressure` (`available`, `unavailable`), `baseline_stall_percent`, `baseline_swap_kib` (`null` when unreadable), `baseline_swap_in_kib_per_sec` |
| `progress` | Once a second while the tests run | `bytes` moved, `rate` (bytes per second), `errors`, `swap_kib` (own `VmSwap`), `system_swap_kib`, `system_swap_total_kib`, `swap_in_kib` (read back from swap since the test began), `pressure` (the stall rate over the last second, in percent), `available_kib`, `huge_pages_kib` (read every fifth second), `threads`: per thread `test`, `round`, `sweeps` and `rounds` (completed) |
| `error` | A wrong word, for the first `--error-details` (200) | `test`, `thread`, `round`, `address`, `source` (the word a copy test copied, else `null`), `expected`, `actual`, `difference`, `reread` and `reread_kind` (`same`, `correct`, `other`) |
| `notice` | A warning that is not an error | `kind` (`unknown-command`, `pressure-unavailable`), `detail` (at most 80 characters) |
| `done` | Last, once | `reason`, `huge_pages_kib` (read before the mapping is dropped), `errors` (all of them), `detailed_errors`, `bit_histogram` (`[bit, count]` for every bit ever wrong), `rounds` completed by every thread, `bytes`, `notices` |

`sweeps` counts the completed verification sweeps over all of a thread's words (the two halves of
the copy test count as one); the fault injector waits on it. `rounds` counts the thread's
completed rounds; a report reads every thread's count first and the bytes moved after them, so a
round that ends while the report is collected can only make `bytes` larger than the counts need,
never smaller. `rounds` and `system_swap_total_kib` extend version 1: the parser reads a line
without them, with none.

Commands are lines on standard input, read by one thread: `stop`. The end of standard input is a
stop too: the application is gone. Any other line is a `notice`, counted in `done`; lines are read
in pieces of at most 256 bytes. A worker whose output nobody reads any more stops as well. A stop
or a back-off before the tests begin ends with `done` and no `started`.

`reason` says how the run ended and is independent of whether it failed: `complete` (the rounds
or the time asked for), `stopped` (by command or the end of input), `errors-limit`, `swap`,
`pressure`, `fill-timeout`, `telemetry-lost`. The exit status, in this order of precedence:

| Status | Meaning |
| --- | --- |
| 2 | Could not start: bad arguments, a size over the maximum, the mapping refused. Nothing was tested; no `started` and no `done` line, at most `preparing` lines |
| 1 | An error was found, however the run ended |
| 3 | No error, and the worker backed off: `swap`, `pressure`, `fill-timeout`, `telemetry-lost` |
| 0 | No error, and the run ended `complete` or `stopped` |

Exit status 0 alone is not a pass. A run passed only when its `done` line (version 1) says
`complete` with at least one round and no errors, and the reaped exit status agrees: 0;
`complete` with no round (its time ended before a round did) is "Nothing verified". A valid
`done` followed by a signal or another status is no completion: the run is Aborted, or Failed
when an `error` line was received. `stopped` becomes the verdict Stopped, never Passed. With
errors the verdict is Failed whatever the reason, which only says how it ended ("then stopped",
"then aborted"): Failed never changes back.

A stop is cooperative and bounded: every thread checks after each chunk, the fill between chunks,
and every wait (the hold test, a fill pause, the baseline) sleeps in slices of at most 50 ms, so
the worker ends within a second of the command unless it is blocked inside the kernel on a single
fault (memory in swap, reclaim under pressure). The supervisor sends `stop`, waits one second,
then ends the worker with SIGKILL. A worker ended that way is Aborted when no valid `error` line
had been received, and Failed ("then aborted") after one.

## Processes, threads and data flow

No tokio. The main thread runs the GLib main context; everything else is threads and `async-io`, as
in GX52.

| Thread | Lives | Does |
| --- | --- | --- |
| Main | always | GTK, the application state, the sensor statistics, all decisions about windows, tray and notifications |
| `sampler` | always | `machine::Sampler`, once a second |
| `run` | during a run | The supervisor: processes, watchdog, safety stops |
| `cautes-record` | during a run | The run record's writer: the only thread that writes its files |
| tray | while a tray host exists | `ksni`'s own executor |
| `zbus` | once the portal is asked | `zbus`'s own executor: the portal's messages, read by tasks of the main loop |
| blocking pool | on demand | `gio::spawn_blocking` for files: history, export, sequences |

- Workers send to the main thread over one `async_channel`, read in a `glib::spawn_future_local`
  loop. The main thread sends commands (`Stop`) over `std::sync::mpsc`, which never blocks it.
- The `sampler` feeds two listeners: the main thread, for the Sensors view, and the supervisor of a
  run, for its stops and its record.
- Everything asynchronous carries the generation of the run it belongs to. Events of an earlier run
  are dropped.
- The main thread reads no file in `/sys` and starts no process.
- With the window hidden the application updates the tray and nothing else; the run does not depend
  on it.

## State in the application

`StressApplication` owns the state: the machine snapshot, the latest sample and the sensor
statistics, the `RunState` of the current run, the sequences, the sensor settings, the history
index.

- **Lists are models.** Sensors, logical CPUs, events, errors, history entries, sequences and their
  steps are GObjects in `gio::ListStore`s, updated by a minimal splice so that rows keep focus, and
  bound to rows through properties. This is where Cautes leaves GX52's refresh-everything pattern,
  because of the number of values that change every second.
- **Drawn widgets take a value.** The CPU map, the graph, sparklines, the bit histogram and the
  temperature bar each have one setter that takes a plain struct and queues a redraw.
- **Widgets change state through actions and methods of the application**, never by reaching into
  each other.
- **At most one update a second** reaches the widgets from samples; errors and changes of phase
  arrive at once.

### The run's bridge

`StressRun` (`src/run/`), owned by `StressApplication`, is the one place a run lives. A start
takes a new run number, plans the request and builds the `Environment` off the main thread (the
machine's facts, the engines in the profile's `libexec`, the runs and runtime directories,
`Bounds::DEFAULT`, `SystemClock`), and moves them to a thread "cautes-run" that calls
`session::run`. The session's callback hands every event, samples too, to a reducer thread
"cautes-run-reduce" over an unbounded `std::sync::mpsc` channel, so the session never waits on the
window. The reducer applies them to a `RunState` of its own and keeps what results need: each
sensor's series and the mean clock's (with the highest clock, and the mean of each kind of core on a
processor with two), in time buckets of their lowest and highest value so peaks survive. Every
line keeps the whole run in at most 1,200 buckets, one second wide at first and doubled whenever
there are more; the lines the graph draws (temperatures, power and the clocks) keep, besides,
every second of the last two hours, in shared chunks of 600 buckets so a snapshot copies the
chunks' handles, not their values, the older chunks dropped. A line so takes at most about 9,000
buckets of 24 bytes, about 210 KiB, however long the run. The phases of the run for the graph
(each Core by Core turn, each memory round, or in a sequence each step) and each episode of
throttling are shared with the snapshots until the next one is added; then the lowest, average
and highest of each; the mean clock of the current step alone, for "Clock against its peak" on a
finished run; the throttling the processor counted since the first sample, each core once, by its
first logical CPU; each CPU's latest clock and load; the cooling analysis of a last Cooling step
(`LastStepCooling`); and the elapsed time, which advances with the run's clock between events
while the run goes on. The run's own sensors (`RunSensors`, from the outline: its pins, a
measured power channel and the derived pair) are read by identity: a sample where one does not
name exactly one channel with a value, or where an input of the pair has none, clears its latest
value, so the cards read "No value right now" rather than an old value, and adds nothing to its
statistics. The derived power is a line of its own, and a pinned sensor of any kind keeps every
second of the last two hours like a line the graph draws. It sends the main loop, over one
`async-channel`, every event that is not a sample at once and a snapshot of the reduced data at
most once a second of real time. When the session returns it sends the final snapshot, made after
every event and sample before it, with what the session returned. Every message carries the run
number; the main side drops one of an earlier run.

A `Runner` is the session or a script of events on its own clock (the demo's runs and the tests),
behind the same messages; a start in the demo never builds a session, since its machines are
recordings and the engines would run on the host. `StressRun`'s lifecycle is apart from the run's
phase: idle, starting, live, ending (the run is over or stopping and the session has not returned:
it stops engines, saves the record, releases the lock) and ended once the session returned, whatever
it returned; a refused start goes back to idle. The application holds itself from starting until
ended, and a start is refused at once while the run is busy, not from the next lock poll (rule 20).
How each end is told is in ui.md, "When a run cannot start, or its record is not saved".

A close or a quit that stops the run (ui.md, "Closing the window and quitting") stops it with
`StopRequest::WindowClosed` or `StopRequest::Quit`, hides the window and quits once the session
has returned, so a quit is never logged as a closed window, and the process ends only after the
record is saved (or its save failed, which is logged) and the lock released. Nothing is written when
the stop is chosen: the application keeps a quit intent, because the run may still be starting,
with no recorder yet, or be refused and never get a record. When `ended` brings a saved record
(`End::Finished` without `not_saved`), the key `shown-run` gets its directory's name, and the
next start opens that result (rule 56); any other end leaves the key alone. The key is checked with
`engine::record::is_run_name` before it is resolved under `runs/`, and a name that fails, or a
record that cannot be read, is forgotten and logged once. A run that goes live forgets it, and so do
"Done" and deleting or clearing that record.

## Interface

Blueprint files compiled to composite templates, one per window, page, dialog and custom widget. The
structure is the prototype's: a view switcher with Test, Sensors, Hardware and History; pushed pages
for setting up a test, editing a sequence and opening a past result; while a test runs and after it
ends, the Test view is the run.

The elements that are not stock widgets, from the design notes of the prototype:

| Element | Built as |
| --- | --- |
| CPU map | A custom widget per cell (state shape, number, value) in boxes per core, cache group and package; a selectable variant for choosing CPUs. From 24 cores up cells drop their value |
| Graph over time | One custom widget drawing stacked panels with `GtkSnapshot`: series reduced to the pixels shown, shaded phases, marks, a readout under the pointer, an overview strip |
| Sparkline, temperature bar, bit histogram, slot diagram | Small custom widgets, each drawing one value |
| State glyphs, verdict badge, state pill, limit cards, steps strip | Symbolic icons and style classes on stock widgets |
| Sensor and history tables | `GtkColumnView` over the list models; two columns when narrow |
| Event log, sequence steps | `GtkListView`; `GtkListBox` with drag and drop |

A verdict or a state is never told by colour alone: it is a word, a shape and a colour.

Text that a run, an export or the command line could also say (durations, estimates, dates,
temperatures and sizes, the tests' names and descriptions, why a test is unavailable, the warnings,
the sequences' summaries, the card for an interrupted run) comes from `src/words/`, which uses no
GTK, GLib or GIO path (the rule "Words without GTK" of the roadmap, checked by the
`words_without_gtk` meta-test), so that the window, the text export and `cautes run` say the same
thing, translated once. It formats with `gettext_f` and `ngettext_f` of `src/i18n.rs`, whose
placeholders are named (`"Only {free} of {total} is free, …"`) so that a translator can move them;
`po/meson.build` gives xgettext their keywords. Strings that only the window says stay in the
Blueprint templates. The interface never shows an engine type's `Display`, which is English for
logs and the harness.

The wall time and the local time zone, which only date things for people, are read through
`src/time.rs` alone (clippy's `disallowed-methods` bans jiff's and the standard library's other
readers), so that the demo mode can fix both before anything reads them; the time that measures a
run is `machine::time::Clock`. The local zone may read `/etc/localtime`, so it is read off the
main thread.

The run view (`src/widgets/run_view.rs`) replaces the chooser in the Test view from the moment
the run goes live until "Done", or until the next run; a refused start, one that fails before it
goes live, and the demo's freeze leave the chooser, which reads the history again whenever it comes
back. What it shows is made without a display by `src/run_view_model.rs` from the run's
`RunState` and its `Outline` (`src/run/outline.rs`: each step's title, summary and expected time,
from the request and its plans, kept with the run so the window needs no engine to tell what is
left), and the view changes a widget only when its text or value changes. The verdict's caption
dates the run in the local time zone, which the view reads off the main thread once, since it may
read a file. The window follows the run for the banner on the other views, the needs-attention mark
on the Test page, and `win.stop-test`, enabled while the run is preparing or running, which opens
"Stop the Test?" from the header's "Stop" and from Ctrl+. also over another dialog (rule 7). "Run
Again" starts the request's test or sequence again through the warnings; a sequence of the user's
is rebuilt from the request's steps, its repeats folded back.

The complete specification of every view is [internal/ui.md][ui].

## Persistence

| What | Where | Format |
| --- | --- | --- |
| Window state and preferences (units, safety stops, what happens at an error and when the window closes, notifications, how long history is kept, privacy of exports) | GSettings, schema `com.leinardi.Cautes` (its own for `.Devel`) | keys |
| The user's sequences | `$XDG_CONFIG_HOME/cautes/sequences/`, one file each | TOML, [format 1](#the-sequence-file) |
| Sensor names, hidden and pinned sensors, the derived power pair | `$XDG_CONFIG_HOME/cautes/sensors.toml` (`cautes-devel` for Devel) | TOML, [format 1](#the-sensor-file) |
| Runs | `$XDG_DATA_HOME/cautes/runs/`, see [The run record](#the-run-record) | JSON, JSON lines, CSV |

- Files are written by atomic replace, off the main thread, and read with a size cap.
- A file that does not parse is kept, reported once, and ignored; it is never overwritten by a
  default. For `sensors.toml`, which is one file for every setting, the session's changes then apply
  in memory only (see [The sensor file](#the-sensor-file)).
- Formats carry a version number from the first release.
- Nothing is imported from 0.7. Its `gst.db` held only settings and is neither read nor deleted.
- Exports (text for a forum, JSON) are built from a run record and leave out serial numbers and the
  host name unless the user asks.

### The keys of the Test view

The setup page's group "Safety and Errors" and Preferences (M6a) read and write the same keys:

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `temperature-unit` | `s`: `celsius`, `fahrenheit` | `celsius` | The unit of every temperature shown |
| `temperature-stop` | `s`: `machine`, `on`, `off` | `machine` | The temperature stop. `machine` means never set: on where the processor reports a limit, off where it does not (ui.md, "Group Safety and Errors"), decided against the machine when a run starts, so the per-machine default holds until the user changes it |
| `temperature-limit` | `md` | nothing | The user's limit in degrees Celsius to a tenth, 50 to 110; nothing until set, and then the processor's reported limit (or 95 °C on the page) applies |
| `stop-on-battery` | `b` | true | Stop a run on a laptop that switches to battery |
| `when-error-found` | `s`: `continue`, `stop` | `continue` | Go on to find every failing core, or stop at the first error |
| `dismissed-interrupted-run` | `s` | `""` | The directory name of the interrupted run whose card was dismissed, so that a later interrupted run shows its card again (rule 46) |

`src/settings.rs` types them; a stored value it does not know reads as the default, and a limit out
of range as none.

The application's directories are resolved once, when it starts, into one value (`src/paths.rs`)
that is passed down, and never read from the environment later: the sequences under
`$XDG_CONFIG_HOME/cautes/sequences/` (`cautes-devel` for the Devel build), the sensor settings in
`$XDG_CONFIG_HOME/cautes/sensors.toml`, the runs under
`record::runs_dir`, the runtime directory of the active-run lock, and the engines' directory
(`CAUTES_LIBEXEC_DIR` or the configured libexec).

What the Test view reads comes off the main thread:

- **The machine** (`src/machine_source.rs`): the snapshot, the engine inventory and the CPU mask
  once; the free memory (`MemAvailable`) and the active-run lock again every second
  (`src/conditions.rs`) while a Start is reachable (the Test view, or a page pushed over it, in a
  mapped window), each answer carrying a ticket so that one from before a stop is dropped. The
  application's one sampler, which runs for as long as the application does, reads the load, the
  power supplies and the sensors, and the clocks and the counters only while the Sensors view is
  shown in a mapped window (a `machine::sampler::Gate`, opened by `Conditions::set_sensors_shown`;
  its Processor card is their only reader, and a field behind a closed gate is `NotSampled`, which
  the card reads as the snapshot's values); its samples are forwarded from its
  `mpsc` receiver into an `async-channel` by a thread of their own, the load averaged over 10 s;
  power saver comes from `GPowerProfileMonitor`. A run keeps its own sampler in
  `engine::session`, so a run has two.
- **The sensors** (`src/sensor_feed.rs`): the forwarding thread also feeds each sample into the
  `SensorFeed` behind a mutex, which keeps the statistics of every sensor (minimum, average and
  maximum since Cautes started or since "Reset Minimum, Average and Maximum", ui.md rule 38) and the
  last 300 samples, from which a pin's graph and sparkline are projected, so that a sensor pinned
  after five minutes shows its last five minutes at once. For the longer ranges of the pinned
  graph it also keeps the last hour of every sensor in spans of ten samples, each its lowest,
  average and highest value (360 spans of 32 bytes, so a hundred sensors take about 1.2 MB), and
  counts the samples since it started, the time Cautes has recorded: the graph hatches the part of
  its range before that. The derived power's statistics, five minutes and spans belong to the
  active pair: a change of pair or "Turn Off" drops them, setting a pair up starts them afresh,
  and the physical sensors' are never touched by it. The main thread reads the feed when the
  conditions' `changed` arrives, once a tick. A demo machine has no
  sampler: its recorded values, varied by a fixed pattern (`src/demo/feed.rs`), fill twelve
  minutes and five seconds of history at once, read off the main thread, then come one a second,
  except in a capture, where they stop after the history so that a shot is the same every time.
- **The history** (`src/history_index.rs`): one `record::list` of the runs directory gives the
  last standalone run of each test and the last Quick Check, by origin, and the newest record when
  it is interrupted and was not dismissed, loaded for its card; a newer completed run means no
  card. A record that does not load is skipped and logged once.
- **The sequences** (`src/sequences.rs`): the built-ins and the user's files, sorted, a broken file
  left out and logged. Saves and deletions go through one queue on a thread of its own, debounced by
  500 ms per file and run in order: a deletion cancels the file's pending save once the file is gone
  (a failed one keeps it), and a file that was never written counts as deleted. The application is
  held while the queue has work, and the pending saves are written when it shuts down.

The Test view (`src/widgets/test_view.rs`) asks for all three in one load off the main thread: the
facts of the machine, read once a machine and kept, the history scan and the sequences, from which
`src/test_view_model.rs` builds what the view shows as plain data, words included: the card for an
interrupted run, the quick-check card, a row per test with its subtitle, last run or reason, and a
row per sequence with its subtitle and estimate. Each load carries a ticket, and only the last one
asked for is shown. It loads again when the machine changes (the conditions' `source-changed`),
when the temperature unit changes, when the Test view is shown again, and after its own actions:
"Dismiss" stores the record's name in `dismissed-interrupted-run`; "New Sequence" and "Duplicate"
save a file of the user's through the queue and load once it is written; "Delete" asks first
(ui.md, "Delete a sequence") and loads once the file is gone. The card's pairs are those the record
holds: the test, when the log ended and where the run was, from the interruption the journal
replays, and the package temperature, clock and core voltage of the last checkpoint, named as the
record's snapshot names their sensors. The cards and the view each have their Blueprint template;
the window's narrow breakpoint sets the view's `narrow` property, which stacks the cards and
narrows the margins (ui.md, "Narrow window").

A test's setup page (`src/widgets/setup_page.rs`) shows a `Setup` (`src/setup_model.rs`),
which holds the test, the page's mode (a run, or a step of a sequence and whether it is the
last) and the facts of the machine, and derives everything else: the groups and rows this test
and this machine have,
the choices of each combo row, the ranges of the spin rows and the estimate (`Plan::new`, then
`estimate::estimate`). Every edit goes through `engine::test`: an option through
`Test::with_options`, which keeps the length and the rounds or time a run until stopped keeps for
rule 17; a length through `Test::with_length`; and a step that is not the last opens with an end,
through `Test::with_an_end`. The page writes the model into its rows and emits `changed` after
each edit; the group "Safety and Errors" reads and writes the preferences. The Test view opens a
page once the machine's facts are read off the main thread, and drops it when the machine changed
meanwhile.

A sequence's page (`src/widgets/sequence_page.rs`) shows an `Editor` (`src/sequence_model.rs`):
the sequence, its file (none for a built-in one, which is never changed), the names of the other
sequences and the facts of the machine. It derives the steps' captions, the total line and which
tests "Add Step" offers, and every edit goes through `engine::sequence`, whose `Sequence` gives a
step that stops being the last an end (rule 17). After each edit the page saves the sequence
through the queue of the sequences and shows the model again; a step's options open its setup page
in step mode, whose `changed` stores the step. The window settles the name (rule 19) when it pops
the page or closes, and a deleted sequence's page saves nothing more. The Test view opens a page
once the facts and the sequences are read off the main thread, under the same ticket as a setup
page.

A start goes through `src/start.rs`, without GTK, which the window and the harness's dry run share:
a `StartInput` holds the test or the sequence, its origin, the safety settings already resolved
against the machine (`Preferences::resolve` turns a temperature stop never set into on or off by
the processor's reported limit) and a span only the harness sets; `start::prepare` gives the
`Prepared` request of `engine::session` with its warnings (`safety::warnings` on the conditions
`MachineSource::gather` collects: the power profile, the power supplies and the load of the last
10 s, the free memory and the active-run lock). The setup page's "Before You Start" follows the
conditions and its "Start" starts at once; every other start (the quick-check card, Ctrl+Return, a
sequence's menu and page) opens the alert "Start with warnings" when a warning applies. Each start
reads the conditions again off the main thread, and "Start Anyway" reads the lock once more: a run
that began meanwhile refuses the start with the toast "A test is already running". "Start" is an
action, disabled with its button where the test cannot run here or while a run is live, and on a
sequence's page where no step can run (`start::refused`). Until M4b runs it, a start logs its
`Prepared` line at the debug level.

The CPU map is built in two layers. `src/cpu_map.rs` turns a snapshot's topology into packages,
groups of cores, core boxes and cells without GTK, so the dialog for choosing logical CPUs or cores
and M4b's live map show the same structure. Cores come in the order of `cores_in_sequence`. On a
processor with two kinds of cores the performance cores form one group and the efficiency cores one
group per cache they share below the last level; otherwise the cores that share a last-level cache
form a group, a "Core complex" when a package has several. A group's caption names, per level from
2 up, a cache its cores share and no other core does, or one cache per core; a cache that reaches
beyond the group, such as the last-level cache of a hybrid processor, is left out. From 24 cores
the map takes its small form. `src/cpu_choice.rs` holds the choice the dialog edits, the
"Logical CPUs" of a test or the "Cores to Skip" of Core by Core, and what each cell shows. What may
be chosen comes from the process's affinity mask, as `Plan::new` plans it. A CPU outside the
mask, or a core with none of its CPUs inside it, is shown but cannot be chosen. The counts, the
reset and the limit that keeps one CPU or core to test count only those that can be chosen, so the
dialog never leaves a choice that `Plan::new` refuses with `NoCpus`. The dialog
(`src/widgets/cpu_chooser.rs`) shows the cells as toggle buttons and emits `changed` after each
click.

In a run the same structure is the live map (`src/widgets/cpu_map.rs`, `StressCpuMap`). Its
machine, a `MapFrame` (`src/run_view_model/map.rs`: the layout, the sensor of each core's
temperature where `coretemp` has one, and whether the machine tells clocks), is made once a run
with its outline, off the main thread with the plan; `map_view` turns the run's state and the
latest samples into each cell's state, value and tooltip, each core header's rank and
temperature, the legend and the Memory test's note, without GTK. The widget builds a box per
package, group, core and cell, like the chooser, only when the machine changes, and an update
changes only the cells whose state, value or tooltip changed. The tooltip is also the cell's
accessible label.

The package, memory and pinned sensors cards follow the same split. A `CardsFrame`
(`src/run_view_model/cards.rs`), made with the outline, holds what the machine says once: the
package temperature sensors (the processor's channels with the preferred label of
`safety::PACKAGE_LABELS`), the limit the processor reports and the stop in force, a real power
sensor (a power channel of any driver but a graphics card's), what a laptop reports of its power
limits (the package powercap zone, the short limit first), whether the processor counts its
throttling, and the memory free at the start. `package_card`, `memory_card` and `pinned` make
each card's sentences from it, the run's state and the samples; `StressPackageCard` (with its
drawn `StressTemperatureBar`) and `StressMemoryCard` lay them out and change a value only when
its text changes. The frame also holds the run's power source and pins from `RunSensors` (rule 4):
a derived pair names its inputs as the snapshot named them ("{label} ({input})", or "{input} of
{device}"), and a pin its sensor and device; `CardsFrame::named` puts the user's names on them
when the cards are drawn (rule 5). The power reads the derived power with its tag, its inputs and
"Change…", or on A the machine's sentence and "Set Up Derived Power…"; both buttons open the
Derived Power dialog (`win.derived-power`). The pinned sensors card has a row per pin,
`StressPinnedRows`, with a 60-column sparkline drawn by a `GtkDrawingArea` in the accent
colour: the last five minutes while live, the whole run when done.

The Derived Power dialog, `StressDerivedPowerDialog`, opens from the run's package card, the
Sensors view's Processor card and the derived power's row menu through `win.derived-power`,
which reads the machine off the main thread and opens it only where `derived::offer` is
`Available`, with the candidates of that moment. Its items and "Derived power now"
(`src/derived_power_model.rs`, no GTK) follow the sensor feed's latest sample at each
"changed" of the conditions; "Use This Pair" and "Turn Off" edit `sensors.toml` through the
application, so a pair set up during a run applies from the next one.

The graph over time is one drawn widget, `StressGraph` (`src/widgets/graph.rs`), in
`StressGraphCard` with its bar and caption. A `GraphFrame` (`src/run_view_model/graph.rs`), made
with the outline, holds its panels: the package temperature, the clock (the mean and the highest,
dashed, or each kind's mean) and a real power sensor, each with its note where the machine has
none, and the stop in force for the limit line. For each draw the model reduces every line to the
plot's pixel columns, each column the lowest and highest value of the buckets that overlap it, so a
one-second peak survives eight hours on 800 pixels. The widget draws a line through the middle of
each column and fills the envelope between the lowest and highest values, which costs less than
stroking a line up and down every column (what the first measurements drew). A time shown older
than the last two hours is drawn from the whole run's buckets, coarser on a long run: "5 Minutes"
moved back there shows the envelope of those buckets. Only the phases in the time shown are looked
at, one narrower than a pixel is not shaded, and a label is laid out only for a band wide enough
for one. The scales, the limit line (drawn when the temperature comes within 16 degrees of it), the
axis steps, the ranges and their view, the readout and the caption are the model's, tested without
GTK. The widget keeps the view (the range,
and its end while the user has moved it back with a click on the overview strip) and draws again
only when its input changes (a new snapshot, at most once a second while the run goes on, none
after it), when the view, the pointer or its size change, or when the style manager's accent,
dark style or contrast change; its colours come from hidden children styled by the CSS. The
drawing is one image to assistive technology, labelled; the readout is part of the drawing. A
check on A's 32 CPUs (`make demo-check`, Cairo on a headless weston, which paints the whole
window each frame) drew an 8-hour run with 4,800 phases in 7.1 ms from layout to paint for the
whole run, 11.4 ms for the last hour, 8.0 ms for 5 minutes, and moved the readout in 11.5 ms; with
nothing changing, no frame was drawn in 2 s. The power panel draws the derived power where the run
measures it, the caption names its inputs, and the first three pinned sensors that are not power
have a panel each, with a scale by kind (fans and currents from zero); only the processor's
temperature panel draws the limit line. The window keeps the frame with the user's names and
makes it again only when the run or the names change.

The errors and the events are two sections under the graph, made by models without GTK. The
errors' (`src/run_view_model/errors.rs`) make a row per error the state kept, oldest first, but
the wrong words of one pattern test and round that come one after another share a row with the
bit histogram of all of them. A processor error's row takes its CPU's core, thread and kind of
core from the outline's map, the size from the start of its CPU's engine (`ErrorEntry::fft_kilo`),
the instruction set from its step's Mlucas build (for the Processor Diagnostic the processor's
widest) and a hang's silence from the step's watchdog; its time into the test counts from the
step's start, which the state keeps (`ErrorEntry::into_step`). `StressErrorsSection` gives each
row its own boxed list with an `AdwExpanderRow`, updates a row that changes (a memory row that
grows) in place, open or closed as it was, and closes them all for a new run;
`StressBitHistogram` is a small drawn widget, one image to assistive technology labelled with the
wrong bits, its colours from hidden children. The
events' model (`src/run_view_model/events.rs`) orders the log's lines newest first by the second
and, within one second, "Ended: …" first and "Started …" last, and gives each line its step for
"in round {r}" even when the log's cap dropped the line that began it; `StressEventsSection`
shows the eight newest or, with "Show All {n} Events", up to 400 in a `GtkListView` on its card,
and a new run goes back to eight. The Test view makes both again only when the errors kept, the
run's end, the temperature unit or the log change.

A finished run adds the cooling result card under its verdict and three sections at the end,
made by `src/run_view_model/result.rs` without GTK from a `ResultFrame` the outline keeps (rule
4: what applied during the run): the machine's temperature, fan and power sensors by name and
device, a device numbered where several share a title ("Processor 1"); each step's parameter row,
from the request and its plan (the instruction set the plan resolved, the memory threads it
planned); and the hardware and versions as the run started. "Sensors During the Run" takes the
statistics of the reducer; "Temperature stop" is the stop the run had in force, from the cards'
frame. The cooling card reads the engine's `CoolingResult` with the series: the package's hottest
in the first half minute under two power limits, the last half's clock for each kind of core or
its range, the power sensor's average over the last two minutes, the other sensors' last values.
`StressCoolingCard` lays out the three limits (stacked in a narrow window) and its rows;
`StressResultSections` shows the statistics in a `GtkColumnView` on a card, in two columns with a
dimmed line under each sensor in a narrow window, and the two groups of property rows. The
demo's Cooling runs hold their clocks as each machine's limit would (`demo::script::Clocking`):
A's fall as it warms up and it settles on its water sensor, B's and C's are held by one or two
power limits, and D stays cool at its highest.

### The sequence file

`engine::sequence::file`, format 1. A file is read up to 64 KiB; a larger one, one that is not
text or not TOML, and one with an unknown, mistyped or inapplicable key are refused with the path
of the key (`step[1].rounds`); a `format` above 1 is refused as written by a newer Cautes. A step
holds its test and only the options that differ from that test's defaults.

```toml
format = 1
name = "Curve Tuning"
repeat = 2                        # 1 to 50; absent: 1
when_a_step_fails = "stop"        # or "go_on", the default

[[step]]
test = "core_by_core"             # all_cores, core_by_core, processor_diagnostic, memory,
                                  # cooling, processor_and_memory
time_on_each_core_seconds = 120   # 30 to 1800, in steps of 30
order = "preferred_first"         # in_sequence, alternating, random, preferred_first

[[step]]
test = "all_cores"
minutes = 15                      # or rounds = N (Core by Core, Memory), or until_stopped = true
computation_size = "small"        # all, small, medium, large
```

With `until_stopped = true`, a step may also hold the `rounds` (Core by Core, Memory) or the
`minutes` (the others) it keeps for when it can no longer run until stopped. The other keys:
`instruction_set` (`automatic`, `sse2`, `avx2`, `avx512`) for All Cores, Core by
Core and Processor and Memory; `cpus`, a CPU list as the kernel writes it, for All Cores, the
Processor Diagnostic and Processor and Memory; `threads_per_core` (`one`, `both`),
`skip_cores` (`[{ package = 0, core = 3 }]`) and `load_pattern` (`steady`, `load_and_idle`,
`rapid_load_and_idle`) for Core by Core; `memory_mib`, a multiple of 512,
for Memory and Processor and Memory; `memory_threads` and `patterns` (the worker's test names, in
order) for Memory; `maximum_minutes` (10 to 180, in steps of 5) and `settle_sensor` (`{ driver,
device, channel }`) for Cooling.

### The sensor file

`src/sensor_settings.rs`, format 1: the user's names, hidden sensors and pins, and the derived power
pair, in one file. A sensor is named by its identity (`machine::sensors::SensorId`: the driver, the
device path below `/sys` and the channel, never `hwmonN`); the derived power has the reserved
identity `{ driver = "cautes", device = "derived", channel = "power1" }`, so its name, hidden state
and pin are kept like any sensor's and survive "Turn Off".

```toml
format = 1

[[pins]]                          # in the order they were pinned
driver = "nct6798"
device = "/sys/devices/platform/nct6775.656"
channel = "temp7"

[derived]                         # absent while derived power is off
current = { driver = "nct6798", device = "/sys/devices/platform/nct6775.656", channel = "curr1" }
voltage = { driver = "nct6798", device = "/sys/devices/platform/nct6775.656", channel = "in0" }

[[sensor]]                        # only sensors with a setting
driver = "nct6798"
device = "/sys/devices/platform/nct6775.656"
channel = "temp7"
name = "Loop"                     # trimmed, never empty

[[sensor]]
driver = "nct6798"
device = "/sys/devices/platform/nct6775.656"
channel = "temp1"
hidden = true                     # absent: shown; a hidden sensor is never pinned
```

- A rename is trimmed; an empty name, or one equal to the driver's label (or, without a label, to
  the input name, `temp1`), removes the rename (ui.md rule 37).
- Hiding unpins (rule 36); Undo shows the sensor and pins it again at the end of the list. A hidden
  sensor is not pinned. A pin on the derived power is ignored while derived power is off.
- "Reset Names, Hidden Sensors and Pins" clears the names and the hidden sensors and returns the
  pins to the initial set; the derived pair stays.
- A setting of an identity that names no channel now (a module unplugged, a driver not loaded) is
  kept. Two hwmon devices under one parent can share their identities (`Sensors::resolve` gives
  `Ambiguous`): renaming, hiding and pinning act only on an identity that names exactly one
  channel, and a setting saved while it was unique applies to no row, and is kept, once it is
  ambiguous.
- The file is read up to 64 KiB, off the main thread when the application starts. A file that
  cannot be read, is larger, is not text or not TOML, has an unknown key, or has a `format` other
  than 1 is kept untouched and reported once in the log; that session's changes apply in memory
  only and never overwrite it.
- One writer thread owns the file. Each edit sends the whole new state, and the states are written
  in the order they were made, by atomic replace (`engine::files::replace`); a newer state replaces
  a pending older one, never the reverse, so Hide then Undo ends with the sensor shown. The
  application is held while a write is pending, and at shutdown the writer writes what is pending
  before the process ends. A state whose text is above 64 KiB is not written (logged once) and stays
  in memory, so Cautes never saves a file it would refuse to load.

## Desktop integration

As GX52, with what a test adds:

- **Single instance** through `GApplication`; a second start presents the window, hidden or not.
  Started by D-Bus activation for a notification's action (`--gapplication-service`), Cautes makes
  its window only when the action shows it.
- **During a run** the application holds itself and inhibits suspend and idle, from `Starting` to
  `Ended`, also while the window is hidden (`src/inhibit.rs`). Not `gtk::Application::inhibit`:
  GTK 4.22's portal backend calls `Inhibit` synchronously with no bound on the wait, and its
  Wayland path can return a cookie when the call underneath failed. The Inhibit portal is asked
  through `src/portal.rs`, and a grant that comes after the run ended is released at once; a
  request not answered within 10 s is a diagnostic in the ring, and the run goes on. On a host
  without the portal, `org.freedesktop.login1` (`sleep:idle`, `block`) and
  `org.freedesktop.ScreenSaver` are asked by the same rules. If Cautes exits with a request
  outstanding, its connection closes and the portal drops the requests of a sender that has gone.
- **The portal's requests** (`src/portal.rs`): `RequestBackground` and `Inhibit` by the portal's
  request protocol on one `zbus` connection. The request's path is computed before the call from
  the sender's unique name and a fresh `handle_token`, and its `Response` is subscribed to first,
  so `Request.Close` can withdraw a prompt at any time; a path the call returns that differs is
  used instead. Each request is a task that always awaits its method reply. A cancellation is a
  state: it stays pending, `Close` retried a second apart, until a `Close` succeeds or the request
  is known to have ended (a background request by any response or an error, an inhibition only by
  an error or a failed response: its success is what makes the `Close` necessary).
- **Closing the window** (`src/background.rs`, pure, and `src/application/background.rs`): the
  window hides rather than being destroyed, so "Show Cautes" returns to the same Test view, sensor
  feed and open result; its state is saved at every hide. With no run it hides and a hold keeps
  Cautes in the tray where there is a tray and the right to run in the background, and Cautes quits
  otherwise. During a run the preference decides, as ui.md orders it: "Stop the test" stops; with
  no tray, or "Ask", the alert "A Test Is Running" asks; "Keep testing in the background" hides on a
  grant. The background right is one of `Unasked`, `Pending`, `Allowed`, `Denied`, `Failed`
  and `Unsupported`. An unsandboxed Cautes is `Unsupported`, since the portal watches only
  sandboxed apps, and hides without asking; so does a portal without the Background interface.
  A sandboxed Cautes hides only on the `Allowed` of the close attempt itself: the permission can be
  "ask", which prompts on every request, so a request is sent only when the window is about to
  hide, once per close attempt, never at start-up or at a run's start, with `autostart` off. The
  last reply feeds only Preferences' subtitle. Each close is an attempt bound to its run; a newer
  close, "Keep Window Open", the alert closed, a quit, the run's end and the window shown again
  cancel it, and its open request is withdrawn. A request waits for the one before it to be over,
  so at most one prompt is ever open, and a prompt still open at Cautes's 120 s deadline is
  withdrawn and counts as `Failed`. "Keep testing in the background" waits up to 2 s for the
  reply with the window shown, then asks with the "still asking" body; a reply that comes while
  the alert is open updates it in place, and never hides the window by itself. Every hide checks
  the tray at that moment: gone, the window stays and the no-tray alert opens, or Cautes quits with
  no run. A right revoked while the window is hidden is the portal's to act on: if it ends Cautes,
  the run is found as interrupted at the next start, as any killed run.
- **Tray**: `ksni`, a model behind a mutex, the menu rebuilt on request (`src/tray.rs`): show or
  hide first, then the state of the run and the package temperature, both disabled, then "Stop
  Test", "Stopping…" or the submenu "Start" of the built-in starts, then Quit. The model is pure
  (`src/tray_model.rs`), built from the run, the finished run the Test view shows and the latest
  sample; the main thread publishes it only when it changed, on every change of the run, of the
  window's visibility and, while a tray host shows the icon, of every sample. The icon is one of
  seven symbolic shapes, installed under the application's ID so that Flatpak exports them. GX52's
  tray modules are taken over with their workarounds: the start's generations
  (`src/tray/lifecycle.rs`) and the end of a click's launch over `gtk_shell1`
  (`src/tray/launch.rs`). Whether a host shows the icon is what the close decisions read as "a
  tray"; a host lost while the window is hidden shows the window. "Hide Cautes" closes the window's
  dialogs, then closes it as its close button does (ui.md, rule 55). The demo starts no tray: its
  tray is the model, published while its switch "Tray Available" is on.
- **Notifications** (`src/notify.rs`): `gio::Notification` for the end of a run, the first error, a
  safety stop, and every time the window hides while the test goes on. Each kind has one stable
  ID (`keeps-testing`, `first-error`, `end`, a safety stop's too), so a notification replaces the
  one before it of its kind, an earlier process's included; a run going live withdraws them all.
  The buttons are the application actions `app.show` and `app.stop-test`, whose string target
  names the kind, the run (`RunToken`) and its record: the application records the run each kind
  was last sent for, and an action withdraws or stops only for that run, so a late action of an
  earlier run shows the window and nothing else. The desktop file is D-Bus activatable, with a
  D-Bus service that starts Cautes for an action when it is not running; such a cold "Show" opens
  the record's result. While the run stops, its notifications are sent again without "Stop Test".
  The first error comes from the run's `first-error` signal, emitted after its lists follow the
  count. The demo sends to a recording.
- **Power saver**: the system bus is not reachable in the sandbox, so `power-profiles-daemon` cannot
  be asked, and nothing else names the mode: `/sys/firmware/acpi/platform_profile` is absent on
  the development machine and on the laptop checked. `GPowerProfileMonitor` goes through the
  portal (`org.freedesktop.portal.PowerProfileMonitor`, `power-saver-enabled`); on 2026-12-09, on
  the development machine in GNOME, the portal seen from the Flatpak turned true within a second of
  Power Saver being chosen in the system menu and false when Balanced was chosen again. So the
  Sensors and Hardware views show "Power Saver" while it is on and no mode otherwise (ui.md, rule
  40). A profile cannot be switched from outside the desktop session (polkit refuses
  `powerprofilesctl set` over SSH), so the check on a laptop is by hand. The power source comes
  from `machine`.

## Untrusted input

Text from an engine, a file in the configuration directory, an SPD EEPROM and a sensor file are all
input that can be wrong.

- Parsers are strict about what they use and ignore what they do not know. Sizes are capped. No
  parser panics; the lints deny `unwrap` and `expect` outside tests. Files the user's own
  settings come from, like a sequence, refuse an unknown key with its path instead, so that a typo
  is reported rather than silently ignored.
- A line from an engine that does not parse is logged once and counted; it never becomes a verdict.
  Only the documented signals do: a `failed` line, an exit status, a signal, silence.
- Numbers from sensors are checked for plausibility before they are compared with anything.
- Strings from firmware are shown as text, never as markup.

## Errors and logging

- `thiserror` enums in every crate; no `anyhow`.
- `tracing` to standard error, filter from `RUST_LOG`, logged once where an error is handled and
  never per sample.
- An in-memory log beside it (`src/log.rs`) keeps the last 2,000 diagnostic events, formatted
  when read, for the report's `log.txt` and About's summary. It keeps no log message, since a
  message carries free text (a sequence's file name, a parser's error): only the events of the
  target `cautes::diagnostic`, each with a fixed name (`run_not_started`, `record_not_saved`,
  `sensor_file_not_read`, `safety_stop`, `run_aborted`, `printer_dropped_lines`, `started`) and
  fields of the types that implement `log::Safe`: counts, durations, Cautes's version, sensor
  identities and enums, an error as its kind. The `diagnostic!` macro takes nothing else, so a
  path, a title or a message as a field does not compile. Nothing else writes the target: the
  `diagnostics` meta-test refuses its name outside `src/log.rs`, and a module whose path would be
  it. The layer is strict besides: it keeps an event only in the macro's shape (a name as a string,
  every other field a value of `log::Safe`), and drops whole an event with a message, a second
  name, or a number, a boolean or an error written by hand. They log at the debug level, so
  standard error is unchanged unless `RUST_LOG` asks for them. A sensor identity a diagnostic
  carries is registered when it is formatted (`log::sensor_of`), so the report's `log.txt` writes
  it replaced as in the rest of the report.
- What reaches the user: a toast for something that happened, a banner for a condition that lasts, a
  dialog when a decision is needed, a status page when a view has nothing to show and can say why.
- A problem with an engine is a result of the run (Aborted, with the reason), not an error dialog.

### The support report

"Save Support Report…" (ui.md, "Support report") and `cautes report [-o FILE] [--runs]` make one
archive, `cautes-report-<date>.tar.gz` (`src/report.rs`, `report::build`, off the main thread),
whose files are in English for whoever reads the issue. Its top directory is
`cautes-report-<date>/`, its files mode 0644 and dated at the moment it was made:

- `README.txt` first: the summary (Cautes's version and build, the Flatpak runtime and Flatpak's
  version from `/.flatpak-info`, the architecture, the kernel, the engines and their versions;
  the top of it is About's debugging information), the moment it was made, the files, how many
  values of each kind were removed, and the rules below.
- `hardware.txt` (`cli::hardware::text`, serial numbers hidden, default sensor settings so no
  name of the user's) and `hardware.json` (`{"format": 1, "snapshot": …}`), sensor identities
  replaced.
- `recording/`: the recording of `machine::capture`, which passes the capture tool's checks
  before anything else is made. Besides the snapshot's redaction, a HID device's `HID_UNIQ` (a
  USB serial number or a Bluetooth address) is replaced, and every MAC address, wherever it is (a
  Bluetooth device's battery is `hid-<MAC>-battery` in paths, listings, links and files), becomes
  `REDACTED-MAC-<n>`, the same everywhere, so the recording still replays.
- `log.txt`: the diagnostic ring (`src/log.rs`), the home directory written `~`.
- With "Include the Last Five Runs" (`--runs`): `runs/run-<n>/run.json` and `samples.csv` for
  the five newest runs that are not live, newest first. A run is never copied: it is read field
  by field into `report::RunExtract` (`src/report/extract.rs`), an allowlist of kinds, numbers,
  enums, versions and times: the setup, the verdict and the reason as an enum, the durations and
  counts, each error as its kind, CPU, core, size, instruction set, round, moment and signal
  (never an engine's output), each event as its kind and moment, the samples as numbers, the
  snapshot through `Snapshot`'s `Deserialize` and `Serialize` (left out unless it passes
  `validate::check_snapshot`). A title the user wrote becomes "Sequence 1", "Sequence 2"… by first
  appearance; sensor names are left out. `private.json` is never included, but its host name and
  serial numbers join the private values.

Sensor identities are replaced the same way in every file (`report::Remap`): the driver stays,
the device becomes `device-<n>` and the channel a `temp1`-style name by first appearance; the
mapping is not included. Before the archive is written, every file is scanned for every private
value Cautes knows: those `Redactor` collected, the host name, and those of each run included. A
host name that is `localhost` or the distribution's ID identifies no one and is not among them,
even where `Redactor` took it. A hit refuses the
report and logs the file, never the value; so does a capture that fails its checks, which logs
each place and the kind found there. A report above 20 MiB compressed is refused too. The archive
is `tar` and `flate2` with its pure Rust backend (`miniz_oxide`), deterministic for one moment.

## Sandbox, modules and architectures

- **Permissions**: the display sockets, `--device=dri` so that GTK draws with the GPU and not with
  the processor under test, `--filesystem=/run/udev:ro`, and the tray's
  `--talk-name=org.kde.StatusNotifierWatcher` (M7). Nothing else: a release asks Flathub's review
  only for what its code uses.
- **Licences**: the licence files of both engines are installed with the application.
- **Modules**: `mlucas` (three builds on x86-64, one on aarch64) with the patch set, `opendcdiag`
  with its build dependencies (x86-64 only), then the application, all in `build-aux/`. The engines
  are installed in `/app/libexec` (`mlucas-sse2`, `mlucas-avx2`, `mlucas-avx512` or
  `mlucas-asimd`, and `opendcdiag`), outside `PATH`. Both engines override Flatpak's compiler
  flags. The Devel build's `meson test` runs a self-test of the bundled engines
  (`tests/engine-selftest.sh`): each Mlucas build the CPU can run and, on x86-64, a short
  OpenDCDiag run; it must pass OpenDCDiag on x86-64 and `mlucas-asimd` on aarch64.
- **Architectures**: x86-64 and aarch64. On aarch64 the Processor Diagnostic is unavailable and says
  why. The aarch64 build is tested in CI on a native runner, which builds the Flatpak and runs a
  short self-test of the bundled Mlucas (on x86-64 also a short run of OpenDCDiag), and once by hand
  on a Raspberry Pi 3.
- Outside Flatpak the application runs the same way when the engines are installed next to it; that
  is how it is developed, not a supported way to ship it.

## Testing

| What | How |
| --- | --- |
| `machine` | Recorded trees of the five machines the research measured (a desktop, two laptops, two servers) as fixtures; every reader runs against each. The `capture` example of the crate records a tree, strips serial numbers and publishes it only once it holds no private value and replays to its snapshot. `scripts/compare-machine.sh` reads the host, the Devel Flatpak and the host again and compares them (`machine::compare`): stable fields equal, live ones equal in presence and reason |
| `machine::spd` | Byte images of real modules and the published examples |
| Planning, verdicts, safety stops, cooling result | Unit tests of pure functions; recorded series |
| Supervisor | Fake engines: `fake-engine`, a test-only binary of `engine` (the `test-util` feature, never installed) that speaks for Mlucas, OpenDCDiag or the worker and follows a script (pass, fail, exit, crash, hang, ignore a stop, garbage, flood, chatter, fork, the FIFO opened late or never, and the rest its documentation lists), run by the real supervisor with a fake clock |
| `cautes-ramtest` | Flips at every checkpoint; from outside with the injector, `ramtest/examples/inject.rs` |
| Real engines | A short self-test in the Flatpak build on both architectures; the fault-injection campaigns of the spikes as a manual target |
| Run records | Replay of recorded journals; a record cut off at every line gives Interrupted and never fails to load |
| Application logic | Tests without a display: GSettings with the memory backend, list models, the tray model |
| Interface | A development-only demo mode: machines and scripted runs behind the real interface. Its machines are the five of the brief, A to E: three are recordings, the 128-thread workstation and the virtual machine are trees built by hand, since nobody measured one. It is what the review controls of the prototype are, and it makes the screenshots |
| The repository | The `meta` crate |

Beside the command line for users, two development-only entry points run before GTK starts, as in
GX52: the demo mode, and a harness that runs a test from the command line and prints its events.

### The command line

`cautes <command>` is taken before the harness, the demo and GTK, in every build (`src/cli/`). A
plain `cautes`, or `cautes` with GTK's own options, opens the window as before. Each command takes
`--help`, and `cautes help` lists them. Their words (`words::cli`) are translated as the window's:
`main` sets the locale of the environment before anything else when a command is given
(`set_locale`, see [Workspace](#workspace)). The directories are the profile's (`paths::profile()`):
`cautes/` for a stable build, `cautes-devel/` for Devel.

- `cautes run <test> [options]` and `cautes run --sequence <name> [options]` run a test or a
  sequence as the window does: the Test view's options, parsed by `src/cli/run_args.rs`, the one
  parser of `cautes run` and `cautes harness run`; `--duration` takes the setup page's time in whole
  minutes (`45m`, `2h`, `1h30m`). `--sequence` names one of the user's sequences, or a built-in one,
  by its name, or a sequence file. A built-in name comes first: a sequence of the user's saved under
  a name that became a built-in's (such as "Undervolt Check" in M7.5) is reached by its file. The
  safety settings are the window's Preferences (the GSettings schema, its defaults where it is not
  installed), resolved on the live sensors as a start from the window resolves them
  (`start::Preferences::resolve_on`); `--stop-at-first-error`,
  `--continue-at-first-error`, `--temperature-limit` (which also turns the stop on),
  `--no-temperature-stop`, `--stop-on-battery` and `--no-stop-on-battery` override one each, for
  that run. The options of the harness's checks (`--built-in`, `--seconds`, `--libexec`,
  `--runs`, `--sensors`, and `--dry-run`, `--demo`, `--condition`) are refused: `cautes run`
  starts the installed engines, for each step's own length, and keeps its record where the window
  reads it. The run starts with the window's `sensors.toml` and is recorded in the profile's
  records with its origin, so it appears in History and in "Last run". Ctrl+C is the Stop button
  (`stop_on_signals`): the run ends as Stopped and is saved. On a terminal in the foreground the
  run reads Ctrl+C as a key instead (`Stop::on_terminal_keys`, `engine::terminal`): the
  terminal sends no signals for its keys and echoes nothing until the run ends, and its interrupt
  key requests the same stop. Under `flatpak run` the terminal's foreground process group holds
  the sandbox's wrapper too, which a SIGINT from the terminal ends at once: the shell would take
  the terminal back while the run was still stopping and lose its exit status. While a run goes
  on, Ctrl+Z and Ctrl+\ do nothing; `kill -INT` and `kill -TERM` still stop it. The terminal's
  settings come back when the run ends (not when the process is killed with SIGKILL: `stty sane`
  then restores them). A run started in the background leaves the terminal alone, except in the
  sandbox, where the foreground cannot be told and the run stops on SIGTTOU until brought to the
  foreground, as any program that sets the terminal does. It is refused while the window or
  another `cautes run` holds the active-run lock, and when nothing of it can run here.
  - `cautes run core-by-core --retest <id>` (M7.5) retests the affected cores of the run `id` of
    `cautes history`, as "Retest Affected Cores…" does, through `engine::retest`
    ("Retesting the affected cores"): the record's workload, every other core of the machine as
    it is at the start skipped. The options given override what the retest copies (`--size`,
    `--instruction-set`, `--time-on-each-core`, `--order`, `--both-threads`, `--load-pattern`, a
    length);
    `--skip-cores` is refused with it, and so is another test than Core by Core. A run that is
    not ended, or that cannot be retested here, is an error with its reason. The harness does not
    take it.
  - Output: a line per event that matters, the window's words for it (a step started, finished or
    skipped, an error, a stop, the end), and on a terminal a status line once a second with the
    banner's words; then the verdict and the record's identifier. With `--json`, JSON lines
    `{"format": 1, "event": …}` (every event but the samples), `{"format": 1, "cooling": …}`,
    `{"format": 1, "refused": "<reason>"}` and a last `{"format": 1, "end": {"id", "directory",
    "outcome", "not_saved", "dropped_lines"}}`.
  - The printer (`cli::printer`): output never runs on the session's loop. The event callback puts
    a line on a queue of 1024 and returns; a printer thread writes standard output. When the queue
    is full, progress lines are dropped and counted. After the record is saved the end line is
    queued and the printer gets at most 2 s to drain; if standard output has not taken it by then,
    or is closed (`EPIPE`), the process exits anyway with the verdict's status and the lines not
    written are lost: the verdict is in the record and in `cautes history`. So a stalled pipe delays
    neither a stop nor a save. `cautes harness run` prints through the same printer.
- `cautes sensors [--all] [--watch] [--json]` prints the Sensors view's groups and rows
  (`sensors_view_model`) with the user's names, the hidden sensors left out unless `--all`.
  `--watch` samples the sensors once a second and prints them again, in place on a terminal and as
  a block a second otherwise, with the minimum, average and maximum since it started. `--json`:
  `{"format": 1, "groups": [{"title", "caption", "rows": [{"name", "sensor", "kind", "value",
  "minimum", "average", "maximum", "hidden", "text"}]}]}`, the values raw as the kernel gives
  them and `text` the words of the view.
- `cautes hardware [--serial-numbers] [--json]` prints `hardware_view_model::text`, the text "Copy
  as Text" copies, without the serial numbers unless `--serial-numbers`. `--json` is `{"format": 1,
  "snapshot": …}`, the snapshot without its private values (`--serial-numbers` is refused with
  it).
- `cautes history [--json]` prints the History table, newest first, each run with its identifier,
  its record's name; `--json` is `{"format": 1, "runs": [{"id", "title", "started_unix_ms",
  "origin", "outcome", "counts"}]}`. `cautes history <id> [--serial-numbers] [--host-name]` prints
  the run's shared text (`words::share::text` of `run_view_model::share::shared`), and with
  `--json` its export (`record::export`) under the same privacy. It only reads the records:
  "Keep Runs" is the window's.
- `cautes report [-o FILE] [--runs]` saves the support report (see
  [The support report](#the-support-report)) as `FILE`, or `cautes-report-<date>.tar.gz` in the
  current directory (in the Flatpak, in the application's data directory,
  `~/.var/app/<id>/data`: the sandbox writes nowhere else the host sees), with the last five runs
  when `--runs` is given, and prints where. A report
  that would hold a private value, fails its checks or is too large is an error (status 1), and
  nothing is written.

Exit statuses: 0 success or passed, 1 error, 2 failed, 3 another verdict (or none), 4 refused, 5
the record not saved, 64 a usage error. `cautes harness run` shares 0 to 5, a refusal of the lock
included.

### The harness

`cautes harness` is taken before GTK starts, by a development build only (`config::is_devel`):

- `machine` prints the snapshot as JSON.
- `run <kind> [options]` and `run --sequence <file> [options]` plan the test, or the sequence's
  runs, and run them through `engine::session` with the live sampler, from the engines in
  `LIBEXECDIR` (`/app/libexec` in the Flatpak), or in `CAUTES_LIBEXEC_DIR` when it is set (as for
  the application), or in `--libexec`, which overrides both, into the Devel
  profile's records (`cautes-devel/runs`; `--runs` overrides it). Every event but the samples is
  printed as a JSON line, through the printer of `cautes run`, and a last line `{"end": {...}}`
  gives the record's directory, the outcome and why the record was not saved, if it was not.
  `--seconds` runs every step for that long instead of its own length; on Cooling it is the
  maximum time, and the test still ends when its temperatures settle, after which a line
  `{"cooling": {...}}` gives its cooling result. `--rounds` on Processor and Memory is the memory
  worker's rounds, which end the test. `--built-in`, `--seconds`, `--libexec`, `--runs` and
  `--sensors` are the harness's alone (`Caller::Harness`). Its safety settings do not come from
  Preferences, so that its checks do not depend on the profile: the temperature stop on without a
  limit of the user's, no stop on battery, an error does not end the run, each overridden by the
  same options as for `cautes run`. The other options, parsed by `src/cli/run_args.rs` as those of
  `cautes run`, set the length (`--minutes`, `--duration`, `--rounds`, `--until-stopped`),
  the CPUs, the memory
  size, "stop at the first error", the temperature stop and the stop on battery, and the options
  of the setup page: `--size` and `--instruction-set` by their names in the sequence file,
  `--time-on-each-core <seconds>` (a multiple of 30), `--skip-cores <package>:<core>,...`,
  `--order`, `--both-threads`, `--load-pattern steady|load-and-idle|rapid`, `--threads`,
  `--patterns <name>,...` in their order,
  `--settle-sensor <driver>,<device>,<channel>` and `--maximum-minutes`; `--memory-gib` takes a
  whole or half GiB (`8`, `8.5`). An option that does not apply to the kind is refused.
  `--built-in quick-check|overnight|undervolt-check` runs a built-in sequence with its built-in
  origin, and `--sequence <file>` a user's sequence with that origin. A test this machine cannot
  run prints `{"refused": "<reason>"}`. The run starts with the pins and the derived pair of the
  Devel profile's `sensors.toml`, as a start from the window does (none without the file, or with
  one Cautes does not read); `--sensors <file>` names another file, which must read.
  With `--dry-run` nothing starts: after sampling the machine for 10 s, as the window has, it
  prints the `Prepared` line of `start::prepare`, `{"prepared": {"request": ..., "warnings":
  [...]}}`, the request the window would start for the same options. `--demo <a-e>` takes a demo
  machine's recording instead, with no load sampled, and `--condition` (`power-saver`,
  `on-battery`, `busy`, `little-memory`, repeatable) fixes its conditions.
- `replay <directory>` loads a record and prints its status, the verdict of `result.json` and the
  verdict its journal replays to, with the steps and the counts.
- `trial --build <b> --cpu <n> --fft <K> --dwell <s>` runs what one trial of the fault-injection
  campaign of [spike 5][spike-7-validation-by-fault-injection]
  ran, one Mlucas on one CPU at one length for the dwell (`engine::trial`), through the real
  supervisor, driver and watchdog, with no rotation (the slice is twice the dwell) and no restart
  after a failure (the run stops at its first error). It holds the machine's active-run lock
  shared, a lock of its CPU exclusive and the machine's engines lock for its guards, so that the
  campaign runs trials on several CPUs side by side, one per CPU, but no run starts beside a trial
  nor a trial beside a run (`lock::ActiveRun::acquire_trial`). It prints,
  independently of the outcome, the raw evidence the supervisor's `Settings::evidence` collects
  (`supervisor::evidence`): the start with the watchdog bound in force, every read of the report
  with the time on the run's clock it was read, what the supervisor asked of the process (the
  scheduled end, which is the dwell, a stop, the watchdog), and the guard's terminal outcome (exit
  code or signal, and whether the engine ended itself or the guard's `term` or `kill` did); then a
  last line `{"trial": {...}}` with the supervisor's outcome (pass, fail, crash, hang, guard_failed
  or other) and the bound. `--load-pattern <steady|load-and-idle|rapid>` runs the trial as one Core
  by Core turn on its CPU for the dwell under that [load pattern](#load-pattern): the start then
  carries the schedule and its epoch on the run's clock, each switch the guard confirmed is an
  `idle` or `load` piece of evidence, and the outcome says whether a switch failed. `--mislabel
  <outcome>` prints that outcome instead, for the campaign's own test.

The exit status of `run`: 0 passed, 2 failed, 3 another verdict (or none: a step after the first
could not start), 4 refused here or while another run holds the active-run lock (printed as
`{"refused": "<reason>"}`), 5 record not saved, because the save bound passed or a write
failed (the verdict is printed all the same), 1 any other error. `--temperature-limit` takes the
50 to 110 °C of Preferences with at most one decimal, as Preferences stores it (`93.3`).
`scripts/harness-check.sh` (`make harness-check`, and a step of the Devel Flatpak job on a dispatch
of the CI workflow) installs the bundle into a fresh user installation and runs every kind for 20 s
(Memory, and Processor and Memory, for one round of 1 GiB instead: a round takes seconds alone on a
desktop and minutes beside every Mlucas on a small runner, and only a completed round passes),
then a sequence of two steps, and requires each to pass and its record to hold and replay to the
verdict the run reported. A kind may be refused only where that is expected: the Processor
Diagnostic on aarch64, or on x86-64 without AVX2, and Cooling without a processor temperature
sensor. Three dry runs on demo machines (a Core by Core with changed options on A, the Quick Check
on B, a user's sequence on E, each with fixed conditions) must then print the lines of
`tests/prepared/`, the start time and the versions aside; a unit test checks the same files
against the window's starts. It installs the bundle with `scripts/private-flatpak.sh`, which runs a
command against a bundle in a fresh user installation of its own, with a private session bus and
HOME.

The fault-injection campaign (`scripts/campaign/`) runs the trials of spike 5 through the trial
mode. `inject.py` is the spike's injector, copied, with `hang` and `disagree` as outcomes of their
own; it flips one bit of a running Mlucas through `ptrace` from the host (the sandboxed engine is
its descendant) and runs each trial through `engine-harness.sh`, the adapter that speaks the
`RESULT` line of the spike's `engine-patched.sh`. The adapter judges each trial twice: the
supervisor's outcome, and `classify.py`, a reference classifier written apart from the supervisor's
code that reads the raw evidence alone: fail on a `failed` line or exit 1 (under a load pattern, an
exit 1 the engine did not make itself after a failed switch is guard_failed instead); crash on a
signal nobody asked the guard for; under a load pattern, guard_failed on an end the engine did not
make itself with a switch the guard could not confirm; hang on a kill the dwell did not request
after a gap longer than the bound (before the first line, between two lines, or from the last line
to the end; under a load pattern less the scheduled idle in it, each window once, as the
supervisor's active clock does), so that a kill by the watchdog is judged by the timestamps and not
by the kill; pass on verified lines and an end the dwell requested; any other end by the engine
itself, exit 0 included, a crash, as in the table above. The two must agree, or the trial is
`disagree`. `make campaign-prove` proves the comparison first on the fake Mlucas built from the
tree: its `run`, `fail`, `crash` and `hang` scripts give pass, fail, crash and hang on both paths,
and so do `run`, `fail` and `hang` under `--load-pattern rapid`, a guard that skips a resume (its
test-only `--test-skip-resume`) gives guard_failed on both, a pass followed by exit 2 is a crash on
both, and a trial mislabelled with `--mislabel` is reported as a disagreement. `make campaign` then
runs the spike's 144 trials on each Mlucas build of the processor (`scripts/campaign/campaign.sh`,
in a private installation of the bundle). On the 5950X on 2026-12-05 all 288 trials agreed, none
disagreed and none went unjudged:

| Build | Mode | Trials | Detected | Crash | Masked | Hang | Spike 5 (detected, crash, masked, hang) |
| --- | --- | --- | --- | --- | --- | --- | --- |
| AVX2 | control | 12 | 0 | 0 | 12 | 0 | 0, 0, 12, 0 |
|  | simd | 60 | 21 | 0 | 39 | 0 | 20, 0, 40, 0 |
|  | mem | 48 | 15 | 0 | 33 | 0 | 15, 0, 33, 0 |
|  | gpr | 24 | 4 | 8 | 12 | 0 | 2, 9, 13, 0 |
| SSE2 | control | 12 | 0 | 0 | 12 | 0 | 0, 0, 12, 0 |
|  | simd | 60 | 27 | 0 | 33 | 0 | 20, 2, 38, 0 |
|  | mem | 48 | 23 | 2 | 23 | 0 | 26, 1, 21, 0 |
|  | gpr | 24 | 4 | 5 | 15 | 0 | 1, 9, 13, 1 |

No false alarm in the 24 control trials; every detection was a `failed` line with exit 1 on both
paths; the spread from the spike's totals is that of random flips (the hang of spike 5 needs a
pointer moved while the thread is in libc, which no flip of this campaign hit).

### The demo mode

`cautes demo [--machine a|b|c|d|e] [--state <n>] [--view <view>] [--result <run>] [--dialog
<dialog>]` runs the real window on one of the five machines of the review (ui.md, "The machines A to
E"), for building and checking the interface against them (`src/demo/`). Like the harness it is
parsed before GTK and only a development build accepts it. It refuses to start unless
`GSETTINGS_BACKEND=memory`, before it changes anything, so the user's settings are never touched:

```bash
GSETTINGS_BACKEND=memory meson devenv -C _build ./src/cautes demo --machine d --state 14
```

- **The machine** is its recording replayed (`Recording::load`, then `into_root`): the captures
  of A, B and C and the built D and E, which Meson installs under `share/cautes/demo/` for the Devel
  profile only (`CAUTES_DEMO_DIR` overrides it, and `meson devenv` reads the source tree); the
  stable Flatpak carries none, which `scripts/check-flatpak-app.sh` checks. Every engine counts as
  installed and every CPU as allowed. The conditions of the warnings are the review controls'
  switches, the free memory the recording's unless "Little Free Memory" is on; no sampler runs.
- **The time** is fixed before anything reads it (`time::set`): Tuesday 1 December 2026, 10:15 in
  Europe/Berlin.
- **The files** are in a temporary directory removed when the application ends, and the
  application does not take the single instance's name (`NON_UNIQUE`), so a running Devel instance
  is untouched.
- **The seeded data** is written through `Recorder` from scripted events, never as JSON by hand:
  the history of each machine (ui.md, "Seeded runs in the prototype"), the interrupted run of state
  13, and the user's sequence "Curve Tuning". Each run of the history is played through the
  demo's player at once, as a live run of its kind on its machine (`Scenario::of_seeded`): its
  samples, the memory worker's lines, the clocks and temperatures of its errors, its Cooling result;
  a run the machine froze in stops writing at its moment, without a result.
- **The review controls** are the properties of one object (`demo::controls::Demo`), each with a
  property action `app.demo-<property>`, in a "Demo" section at the top of the primary menu:
  machine, state, the simulation's speed (1×, 10×, 60×, 600×), the four "Before the Start"
  switches, "Window and Desktop" ("Tray Available" and "Background Running Allowed", both on by
  default, with "Close the Window", `app.demo-close-window`, the close button while the window is
  shown), "Narrow Window" (400 × 820, the wide window 1220 × 856) and the style; what the panel
  injects into the running test and its safety stops and freeze are the application's action
  `app.demo-simulate` (`demo::simulate`), each checked against the run of the shown machine and
  refused with the panel's line of ui.md, shown as a toast.
  The demo spawns no tray and asks no portal: "Tray Available" is whether the desktop shows a tray,
  whose model is published but served to no host, "Background Running Allowed" answers every close
  attempt, and the notifications go to the recording. Since no host shows the icon and the demo is
  not the single instance, a second launch cannot reach a hidden window either: outside the capture
  and the checks, which click the tray through the code, a hidden window is shown again after 5 s
  with a toast that says why.
  Choosing a state or a machine resets the base of ui.md (the window shown on the Test view's main
  page, no close attempt and no notification left, the switches off but the desktop's on, no card
  dismissed, the close preference and the temperature stop at their defaults) and writes the
  machine's
  history again off the main thread, the last choice winning: the jobs run one at a time, and one
  that is no longer the last stops before it touches the files. A run that plays goes first: the
  demo lets it go at once (its record left without a result) and waits until its session returned;
  its record's writer (`WriterDone`) goes to a slot the reseed drains under its lock, waiting for
  each writer to exit, even past the save bound, before it removes the directory, whichever choice
  took the writer. Choices made meanwhile collapse to the last, and a start in the Test view is a
  choice too: it takes a ticket, is prepared under the same lock, and plays only if no later choice
  was made. States 6 to 13 and 16 to 19 then play the state's run; 16 and 17 close the window once
  the run stands at its moment, state 16 with a tray (hidden, "Cautes Keeps Testing"), state 17 with
  "Tray Available" off (the alert "A Test Is Running"). "Freeze the Machine" also shows the window
  and removes the notifications. The switches a state turns on are not simulations in the run let
  go.
- **The scripted runs** (`demo::script`, `demo::player`) go through the run's bridge as a
  `Runner::Player`, so the window cannot tell them from a session. A scenario plans the state's
  test on the machine's recording as a real start does, and schedules its events (a turn, a worker,
  a self-test, the memory worker's progress and rounds, the errors and the stops of the state);
  samples, one a second, are the recording's values moved by the load of the run's state, never
  random, so the same scenario gives the same events. The play starts at the state's moment: what
  comes before is played at once, then the run goes on live on the demo's clock, which the speed
  control makes faster. Every event goes through `Recorder` into the demo's history, so the run's
  record replays; "Freeze the Machine" ends it with `Recorder::abandon` (the engine's feature
  `demo`, never called by a session): the journal synced, the lock released, no `result.json`,
  so the history shows the card of the interrupted run. A start made in the Test view in the demo
  plays a script of its test from its beginning. The menu is a development
  tool and, like the harness, speaks English only.
- **The check** `make demo-check` (`scripts/demo-check.sh`) runs the ignored test
  `demo::check` on the real application and window, on a private headless weston in a private
  D-Bus session that activates nothing: the "Demo" section leads the primary menu, a machine
  chosen twice quickly ends on the second with its history alone, state 1 leaves no history, and
  "Narrow Window" and the style change the window's width and libadwaita's colour scheme. A second
  test plays the scripted runs: an injection taken and one refused, the speed, a stop whose record
  replays the verdict, quick changes of machine during a run and during its stop and save, a writer
  slower than the save bound that the reseed waits for, and the freeze. A third injects eight
  wrong words into the memory run of state 6 on A: one row with its bit histogram, the rows closed
  at first, the eight newest events and "Show All {n} Events"; with `CAUTES_CHECK_SHOTS` it saves
  the shot `memory-error-a`. Another opens the alert of `start-failed` on A, takes its response
  "Save a Support Report…" to the report's dialog (its body, its responses, the switch off), and
  checks that the primary menu's item and the window action open the same dialog. Another opens the
  pages of M6b on A as `--result` and `--dialog` do: Core by Core's page with its share dialog and
  "Delete This Result?", the alert of "Clear History…", About's "Troubleshooting", and state 13's
  run through "Open Result". Another (`demo::check::desktop`) follows the desktop: Preferences'
  subtitle with the switches, an idle close into the tray, state 16's notification and tray model,
  the tray's "Show Cautes", "Hide Cautes" and "Stop Test", "Stop Test" from the notification and
  "Stopping…", Quit while hidden, a close with "Ask" and with neither a tray nor the right,
  a freeze while hidden, state 17, and the preference "Stop the test" ending the run and the
  window.
- **The capture** `cautes demo --capture <dir>` (`src/demo/capture/`, taken over from GX52's
  screenshot mode) takes the shots of one manifest, a table in the code that lists each state with
  the machines it applies to; checking it rejects a machine the state never shows on (state 14 is
  E's only, as ui.md forces it), state 16, which hides the window, and a state listed twice under
  one scenario. An entry
  may name a scenario of its state (the graph or the errors scrolled into view, a data case), so
  that two shots of one state and machine are distinct. A scenario can also be a case of the
  state's run (`demo::Case`), which the capture asks for through the action `demo-case`, not in
  the menu: `memory-error` plays state 8 on A as a Memory run with six wrong words scripted into
  it, its row open and its bit histogram in view; `start-failed` shows over state 2 on A the alert
  "Could Not Start the Test", its body a permission refused, with its response "Save Support
  Report…". Each entry makes four shots a machine, wide
  and narrow, light and dark, saved as `<state>-<machine>-<width>-<style>.png` or
  `<state>-<scenario>-<machine>-<width>-<style>.png`, the state's number in the review control's
  list on two digits. In a capture the scripted run's clock stands still at the state's moment, so
  a run never moves on between the shots of its state (a stopping run stays stopping), and a shot of
  a run is ready only once the run of the state stands at its moment. A pure driver orders the run:
  set a shot up through the review controls' actions, poll its readiness by named conditions, which
  always check the machine and the state the shot names so that none can pass on another, wait two
  frames, and save the window through its own renderer with the rounded corners and the shadow; a
  shot not ready in 20 s, or a run past its deadline, fails naming the shot and the condition, and
  the process exits with 1. The animations are off and the fonts pinned. `--list-shots` prints the
  file names, and `--never-ready` adds a last shot that never becomes ready, the check of that
  failure. `make demo-capture` (`scripts/demo-capture.sh`) runs the installed Devel Flatpak on a
  private headless weston, in a private D-Bus session and an environment built from scratch, into
  `_demo/captures/` (not kept in git), and fails unless every listed shot was saved. Each task of
  M4a adds the states it builds to the manifest, with the readiness of each: the Test view (task 7)
  adds states 1, 2 and 13 on every machine, each ready once the view shows what it read last of the
  shot's machine, with the first-start wording for state 1 and the interrupted card for state 13
  alone. M4b's run view (task 5) adds the run states 5 to 12 on every machine, each ready once its
  scripted run stands at its moment. M6a (task 8) adds the demo's pages: an entry also names a
  view (`demo::View`: Test, Sensors, Hardware) and a dialog over it (`demo::Dialog`: Derived
  Power, Preferences, Keyboard Shortcuts, About, Rename Sensor), and checking the manifest
  refuses any combination outside the task's table (`in_table`), such as the Derived Power dialog
  on B, which offers no setup, or Rename on E, which has no sensor. The pages show over state 2,
  their names put the view and the dialog after the state (`02-sensors-rename-sensor-derived-a-…`).
  The cases `derived` and `hidden` set A's sensor settings when they are applied (derived power on
  the VRM current and the second "CPU Core Voltage"; "CPU Fan" hidden and "Show Hidden Sensors"
  on) and set them back, by the reset and derived power turned off, when another case is; settings
  changed by hand stay otherwise. A page is ready once its view has drawn the shot's machine,
  scrolled to the row it shows (the hidden sensor, the fans at zero behind "Show", the derived
  power), and its dialog, opened once, shows what the shot asks: the power now in the Derived
  Power dialog and "Turn Off" only with derived power, Preferences' page and the machine read.
  `cautes demo --view sensors|hardware|history` and `--dialog <name>` open a page by hand once the
  first state is applied; the dialogs of a sensor's row bring the Sensors view with them. M6b (task
  7) adds the History view (`demo::View::History`), the result page of a seeded run
  (`demo::PastRun`, `--result`: A's Core by Core, Memory, Cooling and Overnight, every machine's
  Memory and Quick Check, and state 13's interrupted run, opened through "Open Result" of its card)
  and the dialogs `share` and `delete-result` over that page, `clear-history` over the History view
  and `report`; the manifest refuses any combination outside the plan's table (`result_in_table`
  beside `in_table`). A History view is ready once the history is read and the view lists the seeded
  runs of the shot's machine, newest first (none in state 1); a result page once the record of its
  run is listed and its page, opened once, is on top. The share dialog's switches, which are
  Preferences' too, are on for the shot `private` only, and the scenario `troubleshooting` shows
  About on its page "Troubleshooting". The seeded records keep each machine's host name and serial
  numbers (`demo::private`), which the share dialog shows with its switches on. M7 (task 4) adds
  state 17 on every machine, ready once its run stands at its moment and the alert of a desktop
  with no tray shows its two responses; `quit-running` ("Quit and Stop the Test?") over state 7 on
  A; and Preferences on A with the scenarios `no-tray` and `background-denied`, each ready once
  the subtitle of "Closing the Window During a Test" is the desktop's. `--dialog close-running`
  ("A Test Is Running" with the preference "Ask": its body and three responses) and `quit-running`
  open by hand over the live run of state 6, 7 or 8, and the arguments refuse them over any other
  state; `close-running` has no shot, being outside the plan's table of M7, which captures that
  alert as state 17's.
- **The store screenshots** `cautes demo --capture <dir> --store` (`make screenshots`, through
  `scripts/demo-capture.sh --store`) take a second, short list of the same code, `STORE`: five
  states of the manifest on one machine each, in a 1000 × 700 window (the largest Flathub's quality
  guidelines accept), light, without the Devel stripes, each saved under the name the metainfo
  gives its image in `data/screenshots/`. The script fails unless the list is the metainfo's
  images, in order; the `screenshots` meta-test keeps every named image a committed PNG and no
  other PNG there.

## Decided during implementation

Left open on purpose, each settled by the first task that needs it:

- Whether a cell of the CPU map is a widget of its own on machines with hundreds of CPUs, or the map
  draws itself. Settled in M4b: a widget per cell. The criterion: one update of every cell, the
  change and the frame that shows it, within one frame of the display (16.7 ms at 60 Hz), and no
  visible stall when the map is built. `make demo-check` prints both: the time to change the
  widgets, and the frame after it from its layout to its paint (the frame clock's `layout` to
  `after-paint`), the wait for that frame left out. Measured with the debug build on the
  development machine (Ryzen 9 5950X), in a window on its GNOME Wayland session, with the GL
  renderer and the accessibility bus on:
  - idle: every cell of D (128 CPUs) updated in 1.7 to 1.9 ms, its frame 0.8 to 4.7 ms; a made-up
    machine of 512 CPUs (`MapFrame::synthetic`) built in 29.8 ms, its frame 5.3 ms, and every
    cell updated in 1.6 ms, its frame 0.7 ms;
  - under an All Cores run of `cautes harness` on all 32 CPUs: D updated in 4.0 to 4.8 ms, its frame
    1.5 to 8.8 ms (13.6 ms at most in all); the 512 CPUs built in 60.2 ms, its frame 10.1 ms, and
    updated in 1.7 ms, its frame 1.1 ms.

  An update fits a frame even under load. The build takes about four frames on 512 CPUs under load,
  once a run and only for another machine, while the view turns to the run anyway; a drawn widget
  would save that once and lose a real accessible object per cell. `make demo-check` repeats the
  measurement on its headless weston (Cairo renderer, no accessibility) and prints it; those
  numbers are not the criterion.
- **The initial pins** (M6a). A real machine starts with no pins. The prototype's pins (A "Water
  In" and "CPU VRM Temperature", B "Composite", C "fan1") are the demo's seed; "Reset Names, Hidden
  Sensors and Pins" returns to that set, which is empty outside the demo.
- **Rule 4 for sensors** (M6a). A run keeps its pins and its power source in its record: a
  measured channel, a derived pair, or why power is not measured. The source is decided at the
  start, so a result shows what was set up then. Names follow the current `sensors.toml`
  everywhere (rule 5).
- **The cost of the application's sampler** (M6a). Widening it to every sensor, the clocks and the
  counters (task 3) took the debug build, on the Test view of a headless weston, from 0.08 s of CPU
  a minute to 2.00 s idle and from 0.09 s to 2.82 s with every CPU busy (`perf stat` over 60 s, the
  development machine). The clocks and the counters were about a third of that, read every second
  for a card only the Sensors view shows; behind a gate open only while that view is shown, the
  cost fell to 1.41 s idle and 1.96 s busy, the rest mostly the sensors, which the statistics since
  Cautes started (rule 38) need on every view.
- **What is kept only for the session** (M6a): the sensors' statistics and their reset, which
  rule 38 ties to the session ("since Cautes started"); the demo keeps them per machine. "Show
  Hidden Sensors" and the fans-at-zero choice per device follow with the Sensors view.
- **A sensor file Cautes does not read** (M6a). `sensors.toml` holds every sensor setting in one
  file, so a file that cannot be read, is too large, does not parse or has a newer format is kept
  untouched for the session: the changes apply in memory only, and the file is reported once.
  Overwriting it with the session's state would lose every setting a newer Cautes wrote, or that a
  repair of the file would bring back.
- **The Hardware view's serial numbers** (M6a). "Show Serial Numbers" is off at every start and
  never saved, so a screenshot or a copied text shows no serial unless the user turned it on in
  that session. Only while it is on does the view model read a serial (`Private::expose`); the
  `private_values` meta-test allows that call in `src/` only in `hardware_view_model`. The copied
  text never holds the host name, and with the switch off none of the values `machine::redact`
  collects: a test checks it on the demo's machines, and an ignored one on the machine it runs on
  (`cargo test -p cautes -- --ignored this_machine`).
- **What a module declares** (M6a). A module's SPD gives one set of standard times, which hold at
  every slower grade: the view shows the module's own JEDEC grade and the next two slower ones,
  fastest first, each counted in that grade's clock with the JEDEC rounding, so the values come from
  the module and not from a table. The chips' maker is named only for the makers of memory chips
  in JEP106 that Cautes knows (Micron, SK hynix, Samsung, Winbond, Elpida, Nanya); another leaves
  the row out. The date a module was made and the kernel's order of the processor's flags are read
  with the snapshot but not serialised, since a recording redacts the date and the sorted set
  already holds the flags.
- **The private values of a run** (M6b). A record keeps the host name and each module's slot and
  serial number in `private.json` beside `run.json` (mode 0600, optional, format 1), taken at the
  start, so that a result shared later names the modules that were tested and not those in the
  machine today. `run.json` stays free of private values, and a record without the file has no
  serial lines and no host name to share.
- **A graphics card's name** (M6a). Cautes carries no list of PCI devices, so "Graphics" names a
  card by the maker of its vendor id and its driver, "AMD graphics (amdgpu)", or "Graphics
  ({driver})" for another maker, rather than the marketing names of the prototype.
- **The dialogs of the primary menu** (M6a). Preferences has the groups "Units", "Safety Stops"
  and "Errors" on "General" and "Sensors" on "Data" since M6a, "History" and "Sharing Results"
  since M6b, and "Background" and "Notifications" since M7. Its temperature stop
  follows the same rule as the setup page's (`preferences_model::stop_form`), and the setup page
  and the Test view follow every preference at once (rule 16). "Copy Hardware Information" is a
  window action (`win.copy-hardware`): the text is the machine of that window, with the serial
  numbers its Hardware view shows, and the toast is that window's. The application replaces the
  `app.shortcuts` action libadwaita adds for `shortcuts-dialog.ui`, so that Ctrl+? does nothing
  while a dialog is open (rule 7), as Ctrl+, and "About Cautes" do. The About dialog reads the
  metainfo, which the GResource bundles, and names the engines at the versions the build pins
  (`words::kinds::built_versions`); a build still at 0.0.0 has no release to show the notes of.
- **The command line** (M6b). It is parsed by hand, like the harness, without clap: the run options
  are one parser, `src/cli/run_args.rs`, for `cautes run` and `cautes harness run`, whose refusals
  are usage errors (status 64 for `cautes run`, 1 for the harness as before). `--sequence` of
  `cautes run` takes a sequence's name, the way the user knows it, and a file for the harness's
  checks; a name two of the user's sequences share is refused rather than guessed. `cautes run` does
  not show the warnings before a start, which the window asks about; a refusal of the lock, or of
  the machine, is status 4. `cautes run` follows the window's safety Preferences, which only its
  flags override, while the harness keeps fixed settings of its own and alone takes the options of
  its checks (`--built-in`, `--seconds`, `--libexec`, `--runs`, `--sensors`), so a user's run cannot
  start other engines or keep its record where History does not look. The commands set the locale
  with the application's one `unsafe` item, `set_locale`, decided with the user on 2026-12-12: the
  first thing `main` does for a command, while the process has one thread.
- **The support report** (M6b). The archive is `.tar.gz`, written by `tar` and `flate2` with the
  pure Rust backend, so no C library joins the build. libadwaita 1.9's About dialog has no place
  for a link on its "Troubleshooting" page, so "Save Support Report…" is an item of the primary
  menu, and About's "Troubleshooting" shows the summary and links to the issue tracker. The
  report's files are in English, for whoever reads the issue, while the dialog and `cautes report`
  speak the user's language. A host name that is `localhost` or the distribution's ID is not a
  private value: it would refuse every report of a machine left at its default. A Recorder over a
  recording replayed (the demo's machines) keeps that recording as it is, already redacted.
  "Save Support Report…" is on the card of every aborted run, whatever the reason.
- **One `zbus`, no `ashpd`** (M7). `ksni` sits on `zbus` 5, and Cautes depends on `zbus` 5 itself,
  without default features and on `async-io`, so there is one `zbus` and no tokio. `ashpd` 0.13
  returns a request only once both its method reply and its `Response` came, and keeps its path to
  itself, so Cautes could never close a prompt still on screen; `src/portal.rs` makes the two calls
  Cautes needs by the request protocol instead. Its tests run against a fake portal on a
  peer-to-peer connection over a socket pair, with no session bus.
- **What a close does** (M7). The decisions are pure (`background::close`, `background::quit`)
  and the close attempts a state machine (`background::Attempts`) whose effects the application
  applies, so every rule of ui.md and of the Background portal is tested without a display. A
  sandboxed Cautes whose reply is pending or failed keeps its window: the alert says "Cautes is
  still asking the desktop whether it may run in the background, …" or "Cautes could not find out
  whether …", with "Keep Window Open" and "Stop Test and Close". A run is told apart across
  processes by a `RunToken`, a nonce drawn once per process joined with its number, since
  `StressRun::number` restarts in each process.
- **The run shown after a stop to quit** (M7). Rule 56 is `shown-run`, written when the run's
  saved record is known and cleared by a run that goes live, so a start that is refused after
  "Stop and Quit" leaves the earlier result to show. The result opens as the page of a past run,
  replayed as M6b's result page is.
- **The first error under "Stop the sequence"** (M7, decided by the maintainer on 2026-12-14,
  amending M7's plan, which had it say "The test stops."). The failing step runs to its end (rule
  17), so the first-error notification says that the test continues and offers "Stop Test"; only
  "Stop at the first error" gives "The test stops." without "Stop Test" (ui.md, "Still differs from
  the decisions").
- **"Hide Cautes" is a close** (M7). ui.md's rule 55 said that "Hide Cautes" never stops a test,
  while its tray menu says that it does exactly what closing the window does; M7's plan took the
  menu's reading, so one path decides every hide, and rule 55 now says so. With the preference "Stop
  the test", "Hide Cautes" during a run stops it and quits.
- **An alert closed unanswered is asked again** (M7). "Hide Cautes" closes every dialog without an
  answer, and libadwaita does not end `choose` for an alert closed that way, so "Stop the Test?"
  and "Quit and Stop the Test?" are asked again when the one stored is no longer on screen, and only
  the alert that answered clears its slot.
- **The demo's desktop** (M7). The demo runs in a private D-Bus session that activates nothing, so
  it spawns no `ksni` and asks no portal: two switches of "Window and Desktop" stand for the tray
  host and the background right, the tray is the published model and the notifications the
  recording. States 16 and 17 close the window themselves once their run stands at its moment, so
  "Cautes Keeps Testing" offers "Stop Test" as ui.md shows it.

[gx52-reference]: https://github.com/leinardi/cautes/blob/main/docs/internal/research/02-gx52-reference.md
[research]: https://github.com/leinardi/cautes/blob/main/docs/internal/research/README.md
[prototype]: https://github.com/leinardi/cautes/tree/main/art/prototype
[spike-7]: https://github.com/leinardi/cautes/blob/main/docs/internal/research/spikes/07-engine-modules.md
[ui-setup-page-of-a-test]: https://github.com/leinardi/cautes/blob/main/docs/internal/ui.md#setup-page-of-a-test
[spike-5]: https://github.com/leinardi/cautes/blob/main/docs/internal/research/spikes/05-cpu-heat.md
[spike-1]: https://github.com/leinardi/cautes/blob/main/docs/internal/research/spikes/01-cpu-engines-baseline.md
[spike-7-the-loop]: https://github.com/leinardi/cautes/blob/main/docs/internal/research/spikes/07-engine-modules.md#the-loop
[spike-4]: https://github.com/leinardi/cautes/blob/main/docs/internal/research/spikes/04-ram-engine.md
[roadmap-after-100]: https://github.com/leinardi/cautes/blob/main/docs/internal/roadmap.md#after-100
[ui]: https://github.com/leinardi/cautes/blob/main/docs/internal/ui.md
[ui-tests-and-sequences]: https://github.com/leinardi/cautes/blob/main/docs/internal/ui.md#tests-and-sequences
[spike-7-validation-by-fault-injection]: https://github.com/leinardi/cautes/blob/main/docs/internal/research/spikes/07-engine-modules.md#validation-by-fault-injection
