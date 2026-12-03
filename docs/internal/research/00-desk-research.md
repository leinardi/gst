# Desk research: rewriting GST in Rust and GTK 4

Status: exploratory draft, 2026-12-01. It collects what exists, what the platform allows and which
ideas look worth taking, so that the rewrite analysis can start from facts. The engines and the
privileged helper were examined further in [01-engine-survey.md](01-engine-survey.md), which
supersedes sections 4.6 and 5 where they differ. Decisions taken so far are in section 8.

## 1. Goal and constraints

GST stays what it is: a desktop utility that stresses and monitors hardware (CPU and RAM first).
The rewrite is a new application in Rust, gtk4-rs and libadwaita, following the approach used for
GX52, not a port of the Python code.

Constraints that shape everything below:

- **No hand-maintained hardware tables.** No per-CPU-family or per-model maps, no undocumented
  register or MSR reads. Only public, maintained kernel interfaces, libraries and documented APIs.
- **Flathub first.** The app must be useful inside the Flatpak sandbox, without root.
- **Improve on 0.7.x**, taking ideas from the popular Windows tools where Linux allows it.

How to read the confidence marks:

- **(local)**: checked on the development machine (Ryzen 9 5950X, kernel 7.0, Ubuntu family,
  Flatpak 1.16), in most cases inside a Flatpak started with `--sandbox` (no static permissions).
- **(source)**: a primary source was opened during the research (kernel docs, a manifest, a
  README, a man page).
- **(unverified)**: from memory or a secondary source. Check before relying on it.

Everything marked (local) was seen on one AMD desktop only. Intel, hybrid CPUs, laptops and NVIDIA
are untested.

## 2. Where GST 0.7.7 stands

- Python 3, GTK 3, Glade, RxPY and `injector`; last release 2024-11.
- Flatpak on GNOME 49 with `--filesystem=/sys:ro`, `--talk-name=org.freedesktop.Flatpak`,
  `--share=network` and `--device=dri`.
- Bundles stress-ng **V0.14.05** (current upstream: V0.22.02) and lm-sensors.
- Runs a fixed dictionary of 10 stress-ng command lines plus two "benchmarks" that sum stress-ng
  bogo-ops. `--verify` is a checkbox; a failure is only "exit code is not 0".
- Memory module details come from `pkexec dmidecode` on the host through `flatpak-spawn --host`.
  This is the only reason the app needs the sandbox escape.
- No RAM test, no logging, no history, no safety stop, no per-core testing.

## 3. What exists today

### 3.1 Open-source Linux apps

Direct overlap (GUI stress testers):

| App | Stack | What it does | Flathub |
| --- | --- | --- | --- |
| [Crucible](https://github.com/sugarycandybar/Crucible) | Rust, gtk4-rs, libadwaita | CPU load through bundled `stress-ng --cpu`, GPU load with a Vulkan compute shader, temperature cutoff, copyable spec sheet. No `--verify`, no RAM test. Sandbox: `--device=dri --filesystem=/sys:ro` | yes, since about 2026-05 |
| [Stress](https://github.com/Vindihaaret/stress) | Rust, GTK 4, libadwaita | Own CPU load with a 1 to 100 % duty cycle, EGL GPU load, profiles, graphs that mark test periods and the temperature limit, stop on battery | no |
| [prime95-gtk](https://github.com/OmarAlzand/prime95-gtk) | Rust, GTK 4 | Front-end for a user-supplied `mprime`; one tile per worker with a pass/error light | no |
| [s-tui](https://github.com/amanusk/s-tui) | Python, urwid (terminal) | Temperature, frequency, power and utilisation graphs, built-in stresser, CSV/JSON, unprivileged thermal-throttle flags from sysfs | no |
| [CoolerControl](https://docs.coolercontrol.org/config-advanced/stress-tests.html) | Rust daemon, web UI | "Thermal stress tests" for CPU, GPU, RAM and drives; explicitly a heat generator | no |

(All rows: source, read by the research pass; not re-checked by hand.)

Monitors and information tools:

- **Mission Center** and **Resources** (both Rust, GTK 4, libadwaita): system monitors. Both use
  `--talk-name=org.freedesktop.Flatpak` to run helpers on the host; Mission Center also uses
  `--device=all`. (source)
- **LACT** (Rust, GTK 4): GPU control. Its Flatpak works for monitoring fully sandboxed, and on
  first run offers to install a root systemd service on the host for the rest. (source)
- **CPU-X**: the CPU-Z look-alike. The repository is archived and unmaintained, and it depends on
  libcpuid, which carries its own per-model database. (source) This leaves a vacancy for a
  table-free "CPU page".
- **hardinfo2** (C, GTK 3): system information, sysbench-based benchmarks and an online result
  database. Not found on Flathub. (source)
- **CoreX** (Python, Flathub): sensor dashboard with min/max per sensor, alerts, 30-day history,
  sensor renaming and a pasteable system report. (source)
- **psensor**, **Monitorets**, **GreenWithEnvy**: dead or stale.

Closed source but available on Linux: **OCCT** (official Linux build since 2025-04, claims parity
with Windows, not on Flathub), **mprime**, **y-cruncher**, **Geekbench**, **FurMark 2** (the last
two are on Flathub).

### 3.2 The gap

No open-source Linux GUI does **stability validation**. The existing apps generate heat and draw
graphs. None of them:

- reports computation errors or gives a pass/fail verdict;
- tests RAM for errors;
- offers presets, sequences or per-core cycling;
- records a run as a report (timeline, min/avg/max, errors, throttle events, system specs).

Crucible already occupies "simple Rust and libadwaita stress app on Flathub". The space that is
free is the one OCCT fills on Windows: *is this machine, overclock or undervolt stable?*

### 3.3 What the Windows tools do well

How they detect instability, which is the part worth copying:

- **Self-checking computation.** Prime95 checks FFT round-off error; Linpack-based tools (LinX,
  IntelBurnTest, OCCT Linpack) compare the residual between passes; y-cruncher and stressapptest
  check their own results. Pure userspace, no privileges.
- **OS hardware-error events.** OCCT, HWiNFO and CoreCycler count WHEA errors during the run. The
  Linux counterparts are EDAC counters and machine-check reports (section 4.4).
- **Crash or hang of a worker**, attributed to the core it was pinned to (CoreCycler).
- **Frame-rate consistency** for GPUs (3DMark: worst loop at least 97 % of the best loop).

Features and UX patterns:

| Idea | Seen in | Feasible here |
| --- | --- | --- |
| Test catalogue: CPU (in cache), CPU+RAM, Linpack, memory, combined, monitoring only | OCCT | yes |
| Chained schedules and duration presets | OCCT, AIDA64 profiles | yes |
| Per-core cycling: one pinned thread moved across physical cores to reach single-core boost | CoreCycler, OCCT | yes, with `sched_setaffinity` and sysfs topology |
| Periodic suspend of the load to exercise load transitions | CoreCycler | yes |
| Sensor table with current, min, max, average and reset; CSV logging; alerts | HWiNFO, HWMonitor | yes, from hwmon |
| RAM test with coverage % and elapsed time, stop on error | HCI MemTest, Karhu, TestMem5, OCCT | yes, with caveats (section 5.3) |
| Throttling strip under the temperature graph | AIDA64, ThrottleStop | partly (section 4.2) |
| Local report: specs, sequence, errors, sensor statistics, graphs | OCCT certificates, CPU-Z report | yes, as a local HTML/JSON file |
| CPU page: name, topology, caches, features | CPU-Z | yes, from CPUID and sysfs |
| Benchmark with a reference comparison | CPU-Z, OCCT | only against the user's own history (section 5.5) |
| Cache and memory latency/bandwidth curve | OCCT, AIDA64 | yes, own workload |
| Throttle reasons (PL1, PL2, EDP), PPT/TDC/EDC, Vcore, memory timings, voltage or Curve Optimizer control | ThrottleStop, Ryzen Master, CPU-Z | **no**: model-specific registers |
| Hosted validation database | CPU-Z, OCCT | no: needs infrastructure |

None of these tools was confirmed to stop automatically on a temperature limit by default; AIDA64
tells the user to stop by hand. A configurable thermal cutoff is cheap and a real improvement.

### 3.4 CoreFreq

[CoreFreq](https://github.com/cyring/CoreFreq) is an out-of-tree kernel module (`corefreqk`), a
root daemon and a client. The x86 header references about 128 microarchitecture names and it reads
MSRs and PCI configuration registers directly. (source) It cannot run in a Flatpak and it is
exactly the maintenance burden to avoid. **No code or tables are reusable.**

What it shows that generic interfaces cannot give: Vcore, memory controller timings, per-ratio
turbo tables, package C-state details, BIOS-like toggles.

What it shows that *can* be reproduced from public interfaces:

| CoreFreq view | Generic source |
| --- | --- |
| CPUID dump, brand string, features, cache and topology leaves | CPUID in userspace (`raw-cpuid`), no privilege |
| Effective frequency | `scaling_cur_freq`, `cpuinfo_avg_freq`, `acpi_cppc/feedback_ctrs` |
| Core temperature | `coretemp` / `k10temp` hwmon drivers, which do the model-specific part in the kernel |
| Package energy | powercap RAPL (root-only, section 4.3) |
| C-state residency | cpuidle sysfs |
| Mitigations | `/sys/devices/system/cpu/vulnerabilities` |
| IPC, instructions per second | `perf_event_open`: **blocked** by Flatpak's seccomp filter |

The ideas worth borrowing are its views (frequency, idle, sensors, power, a topology map), not its
data path. The kernel-maintained equivalents, `turbostat` and `cpupower`, are a better reference
for which generic sources exist, but turbostat needs root.

## 4. What Linux and the sandbox allow

### 4.1 Readable with no static permission

Checked inside a Flatpak started with `--sandbox` (local):

- hwmon: all 11 chips and their inputs (`k10temp`, `nvme`, `amdgpu`, `jc42` DIMM temperatures,
  `asus_wmi_sensors` with 32 inputs, network adapters);
- cpufreq, including the amd-pstate files (`amd_pstate_prefcore_ranking`, `boost`,
  `energy_performance_preference`);
- CPU topology (`thread_siblings_list`), caches, microcode version, vulnerabilities;
- `/sys/class/dmi/id` board and BIOS strings (serials are root-only);
- `/sys/class/thermal`, `/sys/class/power_supply`, `/sys/class/drm` (`gpu_busy_percent`),
  `/sys/class/nvme`;
- `/proc/stat`, `/proc/meminfo`, `/proc/cpuinfo`, `/proc/pressure/*`.

Flatpak shares `/sys/block`, `/sys/bus`, `/sys/class`, `/sys/dev` and `/sys/devices` read-only by
default. (source) The `--filesystem=/sys:ro` of the current manifest only adds `/sys/firmware`,
`/sys/kernel`, `/sys/module` and similar, none of which the list above needs.

### 4.2 Generic sources worth using

| Data | Path or API | Notes |
| --- | --- | --- |
| Sensors | `/sys/class/hwmon/hwmon*/` with `*_label`, `*_max`, `*_crit` | Iterate all chips; do not whitelist drivers. Label quality depends on the kernel driver |
| Frequency | `cpufreq/policy*/scaling_cur_freq`, `cpuinfo_{min,max}_freq`, `scaling_driver`, `scaling_governor` |  |
| Preferred cores | `amd_pstate_prefcore_ranking`, `acpi_cppc/highest_perf` | Vendor-neutral through CPPC |
| P-core / E-core | `/sys/bus/event_source/devices/cpu_core/cpus` and `cpu_atom/cpus`, `cpu_capacity`, CPUID leaf 0x1A | Untested: no hybrid machine at hand |
| Topology and cache | `cpu*/topology/*`, `cpu*/cache/index*/*` |  |
| CPU identity | CPUID, `/proc/cpuinfo` flags and bugs |  |
| Thermal throttling | `cpu*/thermal_throttle/*_throttle_count`, `*_total_time_ms` | **Intel only**; absent on the AMD test machine (local). Fallback: frequency drop under constant load near `temp*_crit` |
| Pressure | `/proc/pressure/{cpu,memory,io}` | Useful to keep the RAM test from triggering the OOM killer |
| Memory modules | udev database, `MEMORY_DEVICE_n_*` properties on `/sys/devices/virtual/dmi/id` | Section 4.5 |
| DIMM temperature | `jc42` (DDR4), `spd5118` (DDR5) hwmon | When the driver is bound |
| GPU | amdgpu sysfs and hwmon, DRM fdinfo, i915/xe hwmon; NVML for NVIDIA | NVML comes from the NVIDIA runtime extension and may lag the host driver (unverified) |
| Storage temperature | `nvme` and `drivetemp` hwmon | SMART through UDisks2 on the system bus (unverified) |
| Battery, AC | `/sys/class/power_supply`, UPower |  |

### 4.3 Root-only or blocked

| Data | Why | Consequence |
| --- | --- | --- |
| CPU package power (RAPL `energy_uj`) | Mode 0400 since the PLATYPUS fix (local) | No watts without privilege. The perf `power` PMU is no alternative: it needs `perf_event_paranoid <= 0` and perf is blocked in the sandbox |
| `perf_event_open` (IPC, cycles) | Blocked by Flatpak's seccomp filter (source); the test machine also has `perf_event_paranoid = 4` (local) | No performance counters. Drop the idea |
| Kernel log (`/dev/kmsg`) | Not in the sandbox; `dmesg_restrict = 1` on the host (local) | No kernel messages by default. Machine-check *counts* are readable from `/proc/interrupts` (section 4.4) |
| Raw SMBIOS table | Root-only | Memory modules come from udev instead (section 4.5). Raw SPD is readable for DDR4 (local), so timings and XMP profiles can be decoded: see the engine survey, section 3.2 |
| `/dev/cpu/*/msr` | Root, `CAP_SYS_RAWIO`, blocked by kernel lockdown | Out of scope by constraint anyway |
| `mlock` of large buffers | `ulimit -l` is 8 MiB in the sandbox (local) | The RAM test cannot pin its pages |
| NUMA policy (`mbind`, `set_mempolicy`) | Blocked by seccomp (source) | No per-node memory placement |
| Real-time priority, negative nice | Denied to unprivileged users | `SCHED_IDLE` works, for a "stay responsive" mode |

### 4.4 Hardware errors, the WHEA counterpart

- **EDAC**: `/sys/devices/system/edac/mc/mc*/{ce_count,ue_count}`, world-readable. Only present
  with an EDAC driver, in practice ECC memory. The directory is visible in the sandbox; the test
  machine has no `mc*` node. (local)
- **`HardwareCorrupted`** in `/proc/meminfo`: readable. (source)
- **Machine checks**: `/proc/interrupts` has per-CPU counters for machine-check exceptions and
  polls (`MCE`, `MCP`), threshold interrupts (`THR`) and thermal events (`TRM`), readable in the
  sandbox. (local) Their deltas during a test are the closest thing to a WHEA counter. The text
  of the events goes to the kernel log and to rasdaemon, both privileged.

The honest framing: the primary error detector is the workload's own verification, and kernel
error counters are a bonus.

### 4.5 Memory information without root

udev's `dmi_memory_id` builtin publishes the SMBIOS memory devices as properties of the DMI
device. On the test machine they include size, type, form factor, locator, bank, rank, configured
speed, manufacturer and part number, and they are readable inside the sandbox once
`--filesystem=/run/udev:ro` is granted. (local) This replaces `pkexec dmidecode` and with it the
only reason 0.7.x needs `org.freedesktop.Flatpak`.

Two notes: the properties also include the module **serial number**, which should stay out of
exported reports by default; and coverage on other distributions and older systemd versions is
unverified.

### 4.6 Privileged data: the options

| Option | Used by | Cost |
| --- | --- | --- |
| None: show "needs privilege" and stop there | Crucible, CoreX | Free. No watts, no kernel error log |
| `flatpak-spawn --host pkexec <helper>` | CPU-X, Resources, Mission Center, GST 0.7 | Needs `--talk-name=org.freedesktop.Flatpak`: a linter warning (`finish-args-flatpak-spawn-access`), a reviewer question, an "unsafe" badge in stores, and a password prompt per launch |
| Optional root service installed on the host, reached through a socket | LACT | Cleanest at run time, but a setup step, uninstall hygiene and a second artefact to maintain |
| Existing system D-Bus services through a narrow `--system-talk-name` | Piper, GNOME Power Statistics | Only for what such a service exposes: UPower, UDisks2 (SMART), power profiles |

Recommendation: ship the first version with **no privileged path at all** and no
`org.freedesktop.Flatpak`. That alone is a visible improvement over 0.7.x. No mechanism native to
Flatpak exists for a helper (engine survey, section 3), so it is deferred.

### 4.7 Portals and services

- **Inhibit** portal (suspend and idle) while a test runs.
- **Notification** portal for "test finished" and "error found".
- **Background** portal for long runs with the window closed (unverified).
- **PowerProfileMonitor** portal exposes only "power saver is on": enough to warn before a
  benchmark. Holding the performance profile needs
  `--system-talk-name=org.freedesktop.UPower.PowerProfiles` (unverified).
- **GameMode** portal could be requested for the workers (unverified whether it helps).

## 5. Stress engines

### 5.1 stress-ng

- V0.22.02 (2026-11), GPL-2.0-or-later, actively maintained, already bundled. Crucible shows it
  builds as a Flatpak module with `x-checker-data` automatic updates. (source)
- Documented machine interface: `--yaml`, exit codes (2 means a stressor failed), `fail`-tagged
  log lines, and `--verifiable`, `--stressors` and `--class` to query capabilities at run time
  instead of hardcoding lists. `--taskset` for pinning, `--oom-avoid` for memory tests. (source)
- `--vm` has about 30 verifying memory methods (moving inversions, galpat, walking bits,
  modulo-x, rowhammer). (source)
- Not usable in the sandbox: `--perf`, `--raplstat`, `--klog-check`, `--ignite-cpu`, NUMA and
  ptrace stressors. Which stressors actually fail under the seccomp filter is untested.
- **Limits, in its maintainer's words**: it is not a replacement for Prime95-class CPU error
  detection and not for MemTest86-class memory testing, since it only sees virtual addresses.
  Bogo-ops are "not designed to be used for benchmarking whatsoever". (source)

### 5.2 Other engines

| Engine | Licence | Verdict |
| --- | --- | --- |
| stressapptest | Apache-2.0 | Bundle candidate for memory: CRC-checked copies over about 85 % of RAM. Good at memory interface faults, by its own README not at CPU faults. Low upstream activity (1.0.11, 2023) |
| memtester | GPL-2.0-only | Needs `mlock`; poor fit for the sandbox |
| FIRESTARTER 2 | GPL-3.0 | Has `--error-detection`, but its payloads are selected per microarchitecture and the list ends around Skylake and Zen 2. Skip |
| HPL (Linpack) | BSD | Built-in residual check; heavy to bundle (MPI, BLAS). Better reimplemented small (section 5.3) |
| mprime / Prime95 | Free to use, no redistribution right | Must not be bundled. At most an optional backend for a user-supplied binary |
| y-cruncher | Closed freeware | Same treatment |
| memtest_vulkan | Zlib, Rust | Best open VRAM tester: Vulkan compute write, read back, compare. Candidate to bundle or port |
| gpu-burn | BSD-2 | CUDA only. Skip |

### 5.3 A native verifying engine

> Superseded for the CPU side by the engine survey: Mlucas and OpenDCDiag are open engines with
> real verification, so the mathematics need not be ours. The memory engine stays native.

The first assumption was that no bundled open engine is a strong CPU error detector. A small Rust
engine could be:

- **Deterministic workloads with a known answer**: every worker runs the same computation and
  the results are compared across threads and against a reference. Candidates: FFT squaring with
  a round-off check (`rustfft`), LU solve with a residual check (`faer`), big-integer arithmetic
  checked against GMP (`rug`), hashing.
- **SIMD paths chosen at run time by CPU feature flags** (`std::arch`, `multiversion`): scalar,
  AVX2, AVX-512. Feature detection is CPUID, not a model table.
- **Memory patterns** over a large anonymous mapping, sized from `MemAvailable` and watched
  through PSI, without `mlock`.
- **One process per worker**, pinned with `sched_setaffinity`. A crash, a hang or a wrong result
  is attributed to a core.

Open risk: how do we know the engine detects real instability? It can be tested against a
deliberately unstable Curve Optimizer or undervolt setting on real hardware, and compared with
mprime and y-cruncher on the same setting. This deserves a spike before committing to it.

Honest limit for any in-OS RAM test: it cannot reach memory the kernel holds, cannot map a failing
virtual address to a DIMM without root, and does not replace a boot-time tester. The UI should say
so.

### 5.4 Per-core cycling

Pin the load to one physical core at a time (optionally its SMT sibling too), with a dwell time
per core, a core order, optional periodic suspension of the load, and skip-on-error. It needs only
sysfs topology and `sched_setaffinity`, both verified in the sandbox. On Linux this exists only as
a Python script ([linux-corecycler](https://github.com/Daaboulex/linux-corecycler)) driving
external engines. Combined with the preferred-core ranking from amd-pstate and CPPC, the grid can
also show which cores the scheduler favours.

### 5.5 Benchmarks

stress-ng bogo-ops must not be presented as a score. Options:

- own fixed, versioned workloads ("GST score v1"), compared against the user's previous runs;
- optionally one externally comparable number, for example the 7-Zip LZMA benchmark (unverified).

An online result database is out of scope.

## 6. Ideas for the new GST

Positioning: **a stability tester with a verdict**, plus a good sensor view. Not another heat
generator, not a full system monitor (Mission Center and Resources own that).

### 6.1 Core, the candidate first release

1. **Tests with verification**: CPU, CPU+RAM, memory. Each result is pass, or fail with the core,
   the time and the kind of error.
2. **Per-core cycling** with a core grid coloured untested / running / passed / failed.
3. **Presets and durations** (for example quick 15 min, standard 1 h, overnight 8 h) and the
   possibility to chain tests.
4. **Safety stops**: temperature limit defaulting from hwmon `crit`/`max`, stop on battery,
   stop on first error.
5. **Sensor table**: every hwmon chip, with current, min, max, average, reset and user renaming;
   pick which sensors are graphed.
6. **Graphs** that shade test periods and draw the temperature limit, with frequency and load on
   the same timeline.
7. **Hardware page** without tables: CPU (CPUID features, topology map, caches, preferred-core
   ranking, P/E types, microcode, mitigations), board, memory modules from udev, DIMM
   temperatures.
8. **Run report**: specs, test sequence, errors, sensor statistics and graphs as a local file;
   a log flushed often enough to survive a hard freeze, so the last tested core is known after a
   reset.
9. **Sandbox**: `--device=dri`, `--filesystem=/run/udev:ro`, display sockets. No
   `org.freedesktop.Flatpak`, no `/sys:ro`, no network.
10. Inhibit suspend during a test, notify at the end, warn when power saver is active.

### 6.2 Later

- GPU testing (out of scope for now): VRAM test in the style of memtest_vulkan, then a load test.
- Throttling indicator: Intel counters, and the frequency-drop heuristic elsewhere.
- Benchmarks with local history; cache and memory latency curve.
- CSV logging and threshold alerts.
- EDAC error deltas; optional privileged helper for package power and kernel error events.
- Storage temperature and SMART through UDisks2; storage test.
- Optional backend for a user-supplied `mprime`.
- Command-line mode for headless runs.

### 6.3 Out of scope

Voltage, Curve Optimizer or fan control; throttle reasons and power-limit telemetry; Vcore and
memory timings; kernel modules; MSR access; a hosted result database; bundling proprietary
engines.

## 7. Technology notes

| Need | Candidate | Note |
| --- | --- | --- |
| hwmon | direct sysfs parsing, or `libmedium` (pure Rust) | libsensors adds host configuration the sandbox cannot see |
| `/proc` statistics | `procfs`, or `sysinfo` | `sysinfo` is very active; `procfs` slower |
| CPUID | `raw-cpuid` | Pure Rust, no model database |
| udev properties | `udev` crate, or parse `/run/udev/data` | The `udev` crate links libudev |
| Affinity | `rustix` or `nix` |  |
| D-Bus, portals | `zbus`, `ashpd` |  |
| NVIDIA | `nvml-wrapper`, loaded at run time | Optional |
| AMD GPU | `amdgpu-sysfs` (from LACT) or plain sysfs |  |
| GPU compute | `wgpu` or `ash` |  |
| Math for the engine | `rustfft`, `faer`, `rug` (LGPL, GMP), `multiversion` |  |

Avoid: libcpuid (model database), `hwlocality` (still alpha), `heim`, `perf-event` (blocked).

Architecture consequence, the same split as GX52: a GTK-free core crate (sensors, topology,
engine protocol), worker processes for the load, and the libadwaita application on top. The
engine as a separate binary also gives the command-line mode almost for free.

## 8. Decisions and open questions

Decided on 2026-12-01:

- **Scope: CPU and memory.** No GPU testing for now; GPU appears on the hardware page only.
- **Privileged helper: only if native to Flatpak and Flathub, otherwise later.** No native
  mechanism exists, so later.
- **Hardware information: as much as the public interfaces give.**
- **Test hardware**: the AMD desktop and two Intel laptops with integrated graphics. No NVIDIA,
  no discrete GPU on Intel.

Open:

1. **CPU engine.** Mlucas plus OpenDCDiag under our own orchestration is the proposal; it stands
   or falls with the validation spike.
2. **Memory engine.** Native Rust on the `memtest` crate is the proposal; same condition.
   Settled on 2026-12-02: native Rust without the crate, see
   [spike 2](spikes/04-ram-engine.md).
3. **stress-ng: keep it at all?** Only useful as a heat or cooling test once the verdict comes
   from other engines. Measured on 2026-12-02: not needed for heat either, see
   [spike 3](spikes/05-cpu-heat.md).
4. **Benchmarks: keep them?** 0.7.x has them, but the numbers are bogo-ops.

## 9. Proposed spikes

In the style of the GX52 spikes, each one answers a question with a throwaway prototype:

1. **Sandbox data coverage**: a probe binary run inside a minimal Flatpak that dumps which
   sources of section 4 are present; run it on as many machines as possible.
2. **stress-ng in the sandbox**: which stressors work, what `--verifiable` lists, YAML output,
   live progress, behaviour on termination.
3. **Verifying engines**: see the engine survey, section 5, which replaces this item with a
   validation of Mlucas and OpenDCDiag against mprime.
4. **RAM test without `mlock`**: how much can be allocated, how the OOM killer and systemd-oomd
   react inside the Flatpak scope, and whether PSI gives enough warning. Partly answered by
   [spike 2](spikes/04-ram-engine.md): the test runs unlocked at full speed; a real shortage
   of memory was not provoked, and system-wide PSI did not see pressure confined to a cgroup.
5. **Per-core cycling**: does a pinned single thread reach the expected boost frequency, and how
   are SMT siblings and hybrid cores best handled.
6. **Memory information from udev** on other distributions and systemd versions.
7. **UI prototype**: layout for tests, live view, sensors, hardware and reports.

## 10. Sources

- Kernel: [hwmon sysfs](https://docs.kernel.org/hwmon/sysfs-interface.html),
  [cpufreq](https://docs.kernel.org/admin-guide/pm/cpufreq.html),
  [amd-pstate](https://docs.kernel.org/admin-guide/pm/amd-pstate.html),
  [powercap](https://docs.kernel.org/power/powercap/powercap.html),
  [PSI](https://docs.kernel.org/accounting/psi.html),
  [RAS and EDAC](https://docs.kernel.org/admin-guide/RAS/main.html),
  [Intel thermal throttle](https://docs.kernel.org/admin-guide/thermal/intel_thermal_throttle.html),
  [DRM usage stats](https://docs.kernel.org/gpu/drm-usage-stats.html),
  [CPU sysfs ABI](https://www.kernel.org/doc/Documentation/ABI/testing/sysfs-devices-system-cpu)
- Flatpak and Flathub:
  [sandbox permissions](https://docs.flatpak.org/en/latest/sandbox-permissions.html),
  [flatpak-run.c](https://github.com/flatpak/flatpak/blob/main/common/flatpak-run.c) (sysfs
  directories, seccomp filter),
  [Flathub requirements](https://docs.flathub.org/docs/for-app-authors/requirements),
  [linter rules](https://docs.flathub.org/docs/for-app-authors/linter),
  [LACT Flatpak notes](https://github.com/ilya-zlobintsev/LACT/blob/master/flatpak/README.md)
- udev memory properties:
  [dmi_memory_id.c](https://github.com/systemd/systemd/blob/main/src/udev/dmi_memory_id/dmi_memory_id.c)
- Engines: [stress-ng](https://github.com/ColinIanKing/stress-ng) and its
  [maintainer's comparison with other tools](https://github.com/ColinIanKing/stress-ng/discussions/246),
  [stressapptest](https://github.com/stressapptest/stressapptest),
  [FIRESTARTER](https://github.com/tud-zih-energy/FIRESTARTER),
  [memtest_vulkan](https://github.com/GpuZelenograd/memtest_vulkan),
  [mprime licence](https://www.mersenne.org/legal/),
  [y-cruncher licence](http://www.numberworld.org/y-cruncher/license.html)
- Windows tools: [OCCT features](https://www.ocbase.com/personal-features),
  [OCCT for Linux](https://www.ocbase.com/news/occt-linux-official-release),
  [CoreCycler](https://github.com/sp00n/corecycler),
  [HCI MemTest manual](https://hcidesign.com/memtest/manual.html),
  [AIDA64 stability test](https://www.aida64.com/user-manual/tools/system-stability-test),
  [CPU-Z](https://www.cpuid.com/softwares/cpu-z.html),
  [HWMonitor](https://www.cpuid.com/softwares/hwmonitor.html)
- [CoreFreq](https://github.com/cyring/CoreFreq)
