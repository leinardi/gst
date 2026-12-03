# Engine survey: CPU verification, RAM testing and privileged data

Status: exploratory draft, 2026-12-01. Follow-up to
[00-desk-research.md](00-desk-research.md), answering three questions raised after it:

1. Is there an open-source engine that *verifies* CPU computation, or do we build our own?
2. What should the RAM test be built on, given good past results with memtester?
3. Can a privileged helper work natively with Flatpak and Flathub?

Confidence marks as in the first document: **(local)** checked on the development machine
(Ryzen 9 5950X, DDR4, kernel 7.0), **(source)** read or run by the research pass, **(unverified)**.
None of the engines below has been run inside the Flatpak sandbox yet, and none has been tried
against a deliberately unstable system. Both are spikes (section 5).

## 1. CPU verification engines

### 1.1 What a good engine must do

From the two public studies on defective cores (Google's
[Cores that don't count](https://sigops.org/s/conferences/hotos/2021/papers/hotos21-s01-hochschild.pdf),
Meta's [Silent Data Corruptions at Scale](https://arxiv.org/pdf/2102.11245)) and from the
overclocking tools:

- **Varied workloads.** Failures showed up in vector operations, data copies, AES, hashing,
  compression and plain floating point, and were data-pattern dependent.
- **Golden values from elsewhere.** A bad core can return the same wrong answer every time, so
  "compute twice on the same core and compare" misses deterministic errors. Expected results must
  be precomputed or come from another core.
- **Light loads at maximum boost.** CoreCycler's documentation states that light SSE load at full
  single-core boost finds Curve Optimizer errors that heavy AVX load cannot. Heat is not the
  point.
- **Load transitions.** The linux-corecycler documentation claims Curve Optimizer instability
  often shows on C-state wake-up and load changes, hence idle and variable-load phases.
  (its own claim, not measured)

### 1.2 Candidates

| Engine | Licence | State | Verification | Verdict |
| --- | --- | --- | --- | --- |
| [Mlucas](https://github.com/primesearch/Mlucas) | GPL (2-or-later in headers, v3 in LICENSE) | Community-maintained, commit 2026-11 | Lucas-Lehmer/PRP FFT squaring with round-off and Gerbicz checks; self-tests compare residues with a table. Same class of check as Prime95 | **Primary candidate.** Not run yet |
| [OpenDCDiag](https://github.com/opendcdiag/opendcdiag) | Apache-2.0 | Intel project, commits daily, no tagged releases | Eigen GEMM, SVD, sparse Cholesky, zlib and zstd round-trips against golden results | **Second candidate.** Built and run on the Ryzen |
| [RandomX](https://github.com/tevador/RandomX) library | BSD-3 | Active | Deterministic random programs (integer, FP, AES) over a 2 GiB dataset; hashes comparable with a reference | Optional third: stresses CPU, cache and memory controller together |
| [primesieve](https://github.com/kimwalisch/primesieve) `--stress-test` | BSD-2 | Active | Prime counts against a table, per-thread OK/ERROR, exit 1 | Cheap extra; integer and cache only |
| stress-ng `--verify` | GPL-2-or-later | Very active | **Weak**: `matrix`, `fma`, `vecwide`, `fp` compute twice on the same core and `memcmp`; `cpu` uses loose tolerance checks | Heat and breadth only, not a verdict |
| FIRESTARTER `--error-detection` | GPL-3 | v2.2 | Compares register hashes between neighbouring threads: needs 2+ threads, so no single-core test; per-model payload table | Skip |
| Google cpu-check | Apache-2.0 | Dormant since 2021 | Hash, compress, AES, copy, hop to another CPU, compare | Design reference only |
| Google SiliFuzz | Apache-2.0 | Active | Expected states come from a corpus per microarchitecture | Not viable: a table to maintain |
| HPL | BSD with advertising clause |  | Residual check | Skip: needs MPI and BLAS; the check is easy to write on `faer` |
| Prime95/mprime, y-cruncher | Not open, not bundleable |  | The community reference | Reference for comparison in spikes only |

Details that matter for the candidates (source):

- **Mlucas**: SIMD level is chosen at build time (`sse2`, `avx`, `avx2`, `avx512`, `asimd`), so we
  would ship several binaries and pick one from CPUID feature flags. The SSE2 build doubles as
  the light-load, high-boost mode. It has a `-cpu` affinity option and fixed-iteration self-tests
  (`-s`, `-fft`, `-iters`). Output is plain text. Its documentation puts it at 50 to 90 % of
  Prime95's speed.
- **OpenDCDiag**: built here in about 70 s (C++23, Meson, Eigen, Boost headers, zlib, zstd; 3 MB
  stripped). Ran unprivileged on AMD: 20 tests passed, 4 skipped (Intel-only and MSR tests).
  `--cpuset=N` pins to one core. YAML or TAP output with a published schema; a forced failure
  reported the logical CPU, core, offset, expected and actual values and a reproducible seed.
  Limits: the baseline is compiled for Haswell (AVX2 required unless a fallback build is added),
  only one test uses AVX-512, and there is no public report of it catching a marginal desktop
  overclock: it was designed for data-centre defect screening.
- **xmrig** must not be bundled even though it has a RandomX benchmark: it is a miner with a
  compiled-in donation level. Link the library instead.

### 1.3 Recommendation

Do not write the heavy mathematics ourselves, and do not rely on stress-ng for the verdict.

- **Ours, in Rust**: the orchestration, which no engine provides. Per-core cycling (one core at
  full boost, then SMT pairs, then all cores), idle and transition phases, pinning, timeouts,
  parsing results into a per-core verdict, crash and hang attribution, machine-check counters
  (section 3.2).
- **Bundled as subprocesses**: Mlucas as the primary verdict engine and OpenDCDiag as the second,
  for workload variety and its failure reports. Both licences allow it.
- **Possibly later**: RandomX linked through FFI; a few small native kernels (hash, AES, copy,
  verified on a different core) for CPUs the bundled engines do not support.
- **stress-ng**: keep only if a "maximum heat" or cooling test is wanted. It is no longer needed
  for the core feature. Measured on 2026-12-02: Mlucas AVX2 heats the test CPU as much as
  mprime and more than stress-ng ([spike 3](spikes/05-cpu-heat.md)), so stress-ng is not
  needed for heat either.

**Decisions (2026-12-02).** Mlucas is the primary engine, taken at a pinned commit with a small
patch set (exit status, machine-readable output, the hang found by fault injection) that is
offered upstream; it is not forked. OpenDCDiag is part of the first release, at a pinned commit
and without patches. The memory engine is our own code. The reference for Mlucas' round-off
check can be shipped with the application: the counts of accepted radix sets are identical on
the two test machines ([spike 4](spikes/06-data-coverage.md)).

Outcome of the validation (2026-12-02): no core of the test machine could be made to fail, so
the comparison with mprime on a marginal core was not possible
([spike 1b](spikes/02-cpu-engines-unstable.md)). Fault injection shows that Mlucas and
OpenDCDiag report errors that reach their data at about the same rate as mprime
([spike 1c](spikes/03-cpu-fault-injection.md)). The recommendation stands, accepted by argument
rather than by measurement.

## 2. RAM test

### 2.1 What the memtester issue says

[The issue](https://github.com/jnavila/memtester/issues/5) asks for a way to run single tests,
after finding that almost all failures while tightening timings came from **Block Sequential**.
The answer was the existing `MEMTESTER_TEST_MASK` variable; the working value for that test is
`0x200`. The repository is an unofficial mirror; upstream is at 4.7.1.

### 2.2 Why memtester cannot be bundled as is

Read from the 4.7.1 source, then built and run (source):

- **It depends on `mlock`.** When the lock fails with `ENOMEM`, which is what happens above
  `RLIMIT_MEMLOCK`, it shrinks the buffer until the lock succeeds. Unprivileged,
  `memtester 32M` tested exactly 8 MiB. The limit is 8 MiB, soft and hard, on the host and in
  the sandbox (local), and cannot be raised without root. (Other systems allow an eighth of
  the RAM, see [spike 4](spikes/06-data-coverage.md); the design must not count on either.)
  The successful runs of the past were presumably done as root.
- Single-threaded, hence the trick of many instances in parallel.
- It writes the same value to two halves of the buffer and compares them. There is no expected
  value, so it cannot tell which side is wrong, and its "random" data is the same on every run.
- Progress is redrawn with backspaces; there is no machine-readable output and no percentage.
- GPL-2.0-only: shipping the executable is fine, porting its code into a GPL-3 binary is not.

Block Sequential is 256 full write-and-compare passes (bytes 0x00 to 0xFF), far more memory
traffic than most other tests. That is the likely reason it failed first. (interpretation)

### 2.3 What finds marginal memory fastest

- The widely used [DDR4 OC guide](https://github.com/integralfx/MemTestHelper/blob/oc-guide/DDR4%20OC%20Guide.md)
  rates TestMem5 with the anta777 "Extreme" configuration as the fastest, but notes that Karhu
  sometimes fails in 10 minutes where TestMem5 passed 30: no single tester wins everywhere.
- That TestMem5 configuration is 16 tests in 3 cycles, on all cores: random or position-derived
  patterns with jumps, block copies ("MirrorMove") and a refresh-hold check.
- Common traits of the effective testers (synthesis): all cores accessing memory at the same
  time, data with a known expected value, mixed read, write and copy streams with non-sequential
  jumps, long runs, warm DIMMs.

### 2.4 Alternatives

| Option | Unprivileged | Notes |
| --- | --- | --- |
| memtester, N instances | **no**, 8 MiB | Would need a patched `mlock` path |
| [stressapptest](https://github.com/stressapptest/stressapptest) | yes by source (not run) | Apache-2.0. Multi-threaded randomised copies with CRC, 85 % of RAM by default, reports address, read and expected. One algorithm, no test selection. Low activity (last commit 2024-08) |
| stress-ng `--vm` | yes | Many methods; coarse reporting; its man page says not to use it to validate memory |
| [`memtest`](https://github.com/mozilla/memtest) Rust crate | yes | MPL-2.0, Mozilla-hosted, last commit 2025-11. 20 tests: the memtester set plus own-address, moving inversions, block move, modulo-20. Failures carry address, expected and actual. Lock mode can be disabled. Takes a caller-supplied buffer |
| Native Rust engine | yes | Most work, full control |

### 2.5 Recommendation

A **native Rust memory engine**, one worker process with one thread per core, starting from the
`memtest` crate (as a dependency, or at least as the reference for the pattern set and the failure
model) and adding multi-threaded copy and jump tests in the TestMem5 and stressapptest style.

It turns the manual procedure of the past into the default behaviour:

- **Fill the free memory automatically**: size from `MemAvailable` minus a margin, one slice per
  thread, instead of hand-sized instances.
- **Test selection and order**: any test can be run alone, and the default order starts with the
  fast finders. Proposed: own-address; multi-threaded random block copy with checksum;
  random patterns with jumps and moving inversions; **Block Sequential** (kept early because of
  the results above); bit flip, checkerboard, walking bits; modulo-X and a refresh-hold check;
  the arithmetic compare tests and solid bits last.
- **Reporting**: share of `MemTotal` covered, passes per test, and for each error the virtual
  address, expected and actual values and a histogram of flipped bits.

Things the engine must handle because it cannot lock memory:

- **Swap.** Unlocked pages can be swapped out, and the test then exercises the disk. Populate
  and touch all pages, watch `VmSwap` per worker, and mark coverage as degraded when swap
  appears. (The development machine has 16 GiB of swap.)
- **OOM.** The whole app is one cgroup, and systemd-oomd (active here) kills a cgroup at 50 %
  memory pressure over 20 s, GUI included. Watch `/proc/pressure/memory`, shrink before that,
  and raise the worker's `oom_score_adj` so the kernel takes the worker first. A killed worker
  is "aborted, out of memory", never a memory error.
- **Transparent huge pages** through `madvise` work unprivileged (source) and give faster passes
  and 2 MiB contiguous runs.
- **No physical addresses.** A failing address cannot be mapped to a DIMM without root.

Whether full locking is worth a privileged path later (section 3.4) depends on how well the
unlocked test detects errors in practice: spike 2.

**Outcome (2026-12-02).** A prototype of this engine was built and validated with injected
faults ([spike 2](spikes/04-ram-engine.md)); the memory timings were left alone. It tested
24 GiB without locking, entirely in huge pages and with nothing in swap, at about 27 GiB/s, in
the sandbox as well as outside. Every stuck bit forced from outside was reported with the
right address and bit (200 of 200), and no error was reported that was not injected. Three
points of this section changed: the engine does not build on the `memtest` crate, which finds
the same faults at the same speed but stops each test at the first error and reports no
progress; how many threads add memory traffic depends on the machine (4 on the DDR4 desktop,
all 20 on a DDR5 laptop); and no evidence favours a
privileged path for locking. What remains open is the ranking of the tests on memory that
really fails.

## 3. Privileged data and the helper

### 3.1 Is there a native mechanism?

**No.** (source)

- A Flatpak can export only desktop integration files (desktop entry, icons, MetaInfo, session
  D-Bus services, search providers, MIME types). It cannot install polkit actions, system D-Bus
  services, systemd units or udev rules.
- Flatpak 1.17 to 1.19 added nothing in this direction.
- No portal exposes energy, sensors, kernel log or hardware errors.
- `--system-own-name` is never granted on Flathub.

By the rule "add the helper if it works natively, otherwise later", the helper is **later**.

### 3.2 What turned out not to need privilege

This narrows what a helper would be for. All readable in a sandbox with no static permission
unless noted:

| Data | Source | Status |
| --- | --- | --- |
| Machine-check and thermal event counters | `/proc/interrupts`, rows `MCE`, `THR`, `TRM`, `DFR` | (local) Deltas during a test are the WHEA-style signal |
| Raw SPD: timings, XMP profiles, module details | `/sys/bus/i2c/devices/*/eeprom` of the `ee1004` driver, mode 0444 | (local) DDR4. Decoding follows the public JEDEC layout, no CPU tables. DDR5 (`spd5118`) and laptops untested |
| SMBIOS memory devices | udev database, needs `--filesystem=/run/udev:ro` | (local) |
| Whole-system power on battery | UPower `EnergyRate`, needs `--system-talk-name=org.freedesktop.UPower` | (unverified on a laptop) |
| Kernel log with machine-check and EDAC text | `/var/log/journal` with `--filesystem=/var/log/journal:ro`, only for users in `adm`, `systemd-journal` or `wheel`; needs a journal reader in the app | (source) Larger privacy footprint; systemd 260+ also offers a Varlink socket (untested) |
| Firmware and security attributes | fwupd D-Bus | (unverified beyond introspection) |

This corrects the first document, which listed memory timings and kernel hardware-error events as
root-only.

### 3.3 What still needs root

- **CPU package power** (RAPL `energy_uj`, mode 0400 by design since CVE-2020-8694; no proposal
  to relax it was found).
- **Locking large memory** for the RAM test (`RLIMIT_MEMLOCK`).
- **Physical address of a memory error**, to name the DIMM.
- Raw SMBIOS table, board serial numbers, `/dev/kmsg`.

### 3.4 Options for later

| Option | Sandbox escape | Notes |
| --- | --- | --- |
| In-app guide with a host snippet the user installs by hand: a group plus a udev rule that makes `energy_uj` group-readable | none | The pattern GX52 already uses for its udev rule, and OpenRGB for its rules. Covers RAPL only. It reopens the power side channel for members of the group, which the guide must say |
| Optional root service on the host, reached through a socket (`--filesystem=/run/<name>.sock`) | none at run time | The LACT model. Could cover RAPL, locked memory and physical addresses. A second artefact to package and maintain outside Flatpak |
| `flatpak-spawn --host pkexec` | `--talk-name=org.freedesktop.Flatpak` | What 0.7.x does. Only a linter warning today, but the documentation says warnings may become errors |

Flathub's requirements reject apps that need host components for *core* functionality; optional
extras are outside that wording. Reviewer practice was not verified.

## 4. Hardware information: everything available

With the helper deferred, the hardware page can still go far on public interfaces:

- **CPU**: CPUID (brand, family, model, stepping, features, cache and topology leaves, raw leaf
  dump), sysfs topology map, caches, preferred-core ranking, P/E core types, frequency limits and
  driver, governor and energy preference, C-states, microcode, mitigations.
- **Memory**: SMBIOS modules from udev; **SPD decode** (JEDEC timings, XMP and probably EXPO
  profiles, manufacturing date); DIMM temperatures.
- **Board and firmware**: DMI strings; fwupd for firmware versions and security attributes.
- **Devices**: PCI and USB from sysfs, named through the `pci.ids` and `usb.ids` databases of the
  `hwdata` project. These are tables, but maintained upstream and updated automatically with the
  Flatpak module, so within the constraint.
- **GPU** (information only): DRM sysfs, VRAM size, driver; Vulkan and GL strings.
- **Displays**: EDID from `/sys/class/drm/*/edid`.
- **Storage**: model, firmware and temperature from sysfs and hwmon; SMART through UDisks2.
- **Battery**: design and full capacity, cycle count, power draw.
- **System**: kernel, distribution (`/run/host/os-release`), sandbox state.

Items after "Memory" are unverified in detail and need the data-coverage spike.

## 5. Spikes this adds or sharpens

1. **CPU engine validation.** Build Mlucas (SSE2, AVX2, AVX-512) and OpenDCDiag as Flatpak
   modules and run them pinned per core in the sandbox. Then, on the 5950X with a deliberately
   too aggressive Curve Optimizer value, compare time-to-first-error with mprime as the
   reference. An aggressive undervolt on the Intel laptops would give a second data point, if
   their firmware allows one.
2. **RAM engine validation.** Prototype on the `memtest` crate with threads and no `mlock`; run
   it against a known-bad timing set and compare with memtester as root (Block Sequential) and
   with stressapptest. Measure coverage, swap behaviour and what systemd-oomd does.
   Done with injected faults instead of bad timings: [spike 2](spikes/04-ram-engine.md). The
   comparison on failing memory and the behaviour of systemd-oomd are still open.
3. **Unprivileged data on Intel laptops** (done on five machines, two of them Intel laptops:
   [spike 4](spikes/06-data-coverage.md)): `/proc/interrupts` rows, `thermal_throttle` counters,
   SPD driver binding (DDR4 and DDR5), UPower power draw, hybrid core detection.
