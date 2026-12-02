# Spike 4: what can be read without privileges, on the host and in the sandbox

Run on 2026-12-02 with [spikes/sandbox-probe](../../../../spikes/sandbox-probe/README.md) on five
machines:

| Short name | Machine | CPU | Memory | System |
| --- | --- | --- | --- | --- |
| Desktop | ASUS ROG Crosshair VII Hero | Ryzen 9 5950X | 4 x 16 GiB DDR4 | Ubuntu 26.04, kernel 7.0 |
| Laptop 1 | TUXEDO InfinityBook Pro Gen8 | Core i7-13700H, 6 P and 8 E cores | 2 x 32 GiB DDR5 | Ubuntu 26.04, kernel 7.0 |
| Laptop 2 | Dell Latitude 7480 | Core i7-6600U, 2 cores | 2 x 16 GiB DDR4 | Ubuntu 24.04, kernel 6.8 |
| NAS 1 | ASRock B550M Pro4 | Ryzen 5 PRO 5655G | 2 x 32 GiB DDR4 | TrueNAS 25.10, kernel 6.12 |
| NAS 2 | C246 mini-ITX board | Xeon E-2124G, 4 cores | 1 x 16 GiB DDR4 | TrueNAS 25.10, kernel 6.12 |

The probe reads about 110 items: files under `/proc`, `/sys` and `/run/udev`, five system
calls and three D-Bus properties. On the three Ubuntu machines it ran on the host, inside
`flatpak run --sandbox` (none of the permissions of the application), and inside the same
sandbox with `--filesystem=/run/udev:ro`. TrueNAS has no Flatpak; there it ran on the host
only.

The desk research listed these sources from documentation and from the desktop alone. The
questions here: what does the sandbox take away, and what do other machines offer?

## What the sandbox takes away

Almost nothing, and the same on all three machines (Flatpak 1.14 on Ubuntu 24.04 and the
current one on 26.04):

| Item | Host | Sandbox | Matters? |
| --- | --- | --- | --- |
| Memory modules from the udev database | yes | missing; **yes with `/run/udev:ro`** | yes, one permission |
| UPower and power-profiles-daemon on the system bus | yes | no bus | little: the battery is also in `/sys` |
| Files of the own cgroup (`memory.pressure`, `memory.current`) | yes | missing | yes: no pressure figure for the application alone |
| `/sys/kernel/mm/transparent_hugepage/enabled` | yes | missing | no: the result shows in `/proc/self/smaps_rollup` |
| `set_mempolicy` | allowed | `EPERM` | only for NUMA placement |
| `perf_event_open` | `EACCES` | `EPERM` | no: refused on the host as well |
| `/dev/kmsg`, `/dev/cpu/0/msr`, raw SMBIOS table | denied | missing | no: root only on the host as well |

Everything else is the same inside and outside: CPU topology and caches, clocks, all hwmon
sensors, thermal zones, machine-check and throttle counters, RAPL limits, battery, DMI names,
PSI, `/proc`. Pinning a thread to a CPU works. The limit for locked memory is the same inside
and outside.

## What each machine offers

Unprivileged, and in the sandbox as on the host where a sandbox was tested.

| Data | Desktop | Laptop 1 | Laptop 2 | NAS 1 | NAS 2 |
| --- | --- | --- | --- | --- | --- |
| Model, features, topology, caches | yes | yes | yes | yes | yes |
| Lists of the two kinds of cores | n/a | yes | n/a | n/a | n/a |
| CPU temperature sensors | Tctl, 2 dies | package, 14 cores | package, 2 cores | Tctl | package, 4 cores |
| Temperature limit on the sensor | **no** | 100 °C | 100 °C | **no** | yes |
| Thermal throttle counters | **no** | yes | yes | **no** | yes |
| Machine-check rows in `/proc/interrupts` | yes | yes | yes | yes | yes |
| EDAC memory error counters | no | yes | no | yes | yes |
| RAPL energy (power drawn) | denied | denied | denied | denied | denied |
| RAPL limits, long / short term | none | 45 / 45 W | 15 / 25 W | none | 71 / 100 W |
| Another power figure | regulator current and voltage | battery | battery | package power on the `amdgpu` sensor | none |
| Fan speed | yes | **no** | yes | **no** | **no** |
| Board voltages | yes | no | no | no | no |
| DIMM temperature | 4 | no | no | 2 | 1 |
| SPD EEPROM readable | 4 of 4 | none | 1 of 2 | 2 of 2 | 1 of 1 |
| Memory modules from udev | yes | yes | yes | yes | yes |
| Board and firmware names | yes | yes | yes | yes | yes |
| Locked memory allowed | 8 MiB | 8 MiB | 4 GiB | 8 GiB | 2 GiB |
| `perf_event_open` | refused | refused | refused | allowed | allowed |

Notes:

- **Core kinds** (laptop 1): `/sys/devices/cpu_core/cpus` is 0-11 and `cpu_atom/cpus` 12-19.
  `cpu_capacity` is 1024 on all 20 and does not tell them apart. The highest clock does
  (4.8 and 3.7 GHz), and so does CPPC `highest_perf` (61 and 37).
- **Temperature limit**: all three Intel machines carry `max` and `crit` on every `coretemp`
  sensor and count throttling per core and per package. Both AMD machines have neither.
- **Power**: RAPL energy is root-only everywhere. The Ryzen with integrated graphics reports
  the power of the whole package on the `amdgpu` hwmon device, labelled PPT: 11.7 W idle,
  65.3 W with all threads busy, which is its 65 W limit. The discrete card of the desktop has
  no such value.
- **Locked memory** is an eighth of the RAM on Ubuntu 24.04 and TrueNAS, and 8 MiB on Ubuntu
  26.04; systemd reports a default of 8 MiB on all of them. Where the limit allowed it, the
  memory engine locked its 2 GiB, in the sandbox too.
- **Memory modules from udev** worked with every systemd version met (252, 254, 255, 259),
  with 18 to 24 properties per module. Empty slots are marked.
- **SPD** needs a driver bound to the module. That happened for all DDR4 modules but one, and
  not for the DDR5 modules of laptop 1.

## Smaller findings

Recorded so that they are not found twice. The table of every item on every machine is in
[06-data-coverage-table.md](06-data-coverage-table.md).

**The kernel version changes what exists.**

- `cpuinfo_avg_freq` and `cpu_capacity` exist on kernel 7.0 and not on 6.8 or 6.12. The
  clock has to fall back to `scaling_cur_freq`.
- `scaling_cur_freq` under `intel_pstate` is a momentary value: the same pinned load on a
  performance core read 4.0 GHz in one run and 4.8 GHz in the next. Average it.
- `intel_pstate/turbo_pct` exists on the two Intel machines without hybrid cores and not on
  the hybrid one. `base_frequency` exists on all three.
- `acpi_cppc` exists on both AMD machines and on the 13700H, not on the 6600U or the Xeon.
- The names of the idle states (`cpuidle`) are missing on both AMD machines.
- `perf_event_paranoid` is 4 on Ubuntu, where `perf_event_open` is refused, and 2 on TrueNAS,
  where it works. Inside a Flatpak it is blocked in any case.
- Transparent huge pages are set to `madvise` on Ubuntu and to `always` on TrueNAS.
- `/dev/cpu/N/msr` exists only where the `msr` module is loaded, and is root-only then.

**Sensors.** hwmon devices met on the five machines, by driver name:

| Driver | What it gave | Where |
| --- | --- | --- |
| `k10temp` | Tctl; two die temperatures on the 5950X only | both AMD |
| `coretemp` | package and every core, with limits | all Intel |
| `asus_wmi_sensors` | 9 fans, 14 voltages, 8 temperatures, regulator current | desktop |
| `dell_smm` | 1 fan, 4 temperatures | laptop 2 |
| `amdgpu` | discrete card: fan, clocks, 3 temperatures; integrated: package power, 2 voltages, clock, temperature | both AMD |
| `jc42` | DIMM temperature with limits | 3 machines |
| `nvme`, `drivetemp` | drive temperatures with limits | all; SATA drives on TrueNAS |
| `pch_skylake`, `pch_cannonlake`, `acpitz` | chipset and ACPI temperatures | Intel |
| `BAT0`, `ucsi_source_psy_*` | battery and USB-C charger current and voltage | laptops |
| `iwlwifi_1`, `r8169_*` | Wi-Fi and network chip temperature | where present |

- A sensor file that exists can still fail to read: the Wi-Fi temperature of the desktop
  returns `ENODATA` while the radio is off. Treat that as "no value now", not as an error.
- Neither laptop battery has `power_now`; both have `current_now` and `voltage_now`. UPower's
  `EnergyRate` on the host gives the product.
- Thermal zones: none on the AMD NAS, one unreadable on the desktop, 2 to 9 on Intel.
- RAPL lists 2 domains on AMD, without limit files, and 3 to 7 on Intel.
- EDAC drivers met: `igen6` (13th generation laptop), `amd64` (Ryzen PRO with integrated
  graphics), `ie31200` (Xeon E). Each has `ce_count` and `ue_count`.
- The `MCP` row of `/proc/interrupts` counts routine polls and grows with the uptime. Only
  `MCE`, `THR` and `DFR` point at errors; they were 0 on all five machines.
- The udev database gave 18 to 24 properties per memory module, depending on the firmware.

**Building and running.**

- What the binaries built on the desktop need from the C library: mprime 2.14, the memory
  engine 2.34, Mlucas 2.38, OpenDCDiag 2.43 and a recent C++ library. Ubuntu 24.04 has 2.39,
  the GNOME 50 runtime 2.42, TrueNAS 2.36. Engines have to be built inside the Flatpak SDK;
  a binary from the host is not portable even between two Ubuntu releases.
- `flatpak run --runtime=org.gnome.Platform --runtime-version=51 ... <app>` starts the sandbox
  of an installed application on another installed runtime. Useful for trying a newer
  runtime without rebuilding.
- The probe needs only `python3`, which every GNOME runtime met (40, 44, 51) contains.
- TrueNAS mounts `/home` and `/tmp` with `noexec`.
- systemd reports `DefaultLimitMEMLOCK` as 8 MiB on every machine, also where a session may
  lock an eighth of the RAM. Read the limit of the process, not the setting.
- systemd-oomd stayed silent in every run at the default size. On the laptop without swap it
  logs at start that it cannot use memory pressure fully.

## SPD of DDR5 modules

Added on 2026-12-02. Desk research from the kernel sources (read at v7.0 and later), not
measured: no machine here has a bound `spd5118` driver.

- **When the driver is bound, DDR5 SPD is readable without privileges**, as for DDR4:
  `/sys/bus/i2c/devices/*-005[0-7]/eeprom`, where the sibling file `name` reads `spd5118`.
  1024 bytes, mode 0444, the same in every version since the driver appeared in 6.11. The
  temperature of the module is on the hwmon device below it.
- **Whether it is bound is the unreliable part.** The kernel creates the device from the DMI
  memory entries, on Intel (`i2c-i801`) and on AMD (`i2c-piix4`, port 0) since 6.11. It does
  not when the firmware sets "SPD Write Disable", which the driver needs to switch pages: the
  kernel logs `SPD Write Disable is set`. That gating is in mainline from 7.4 and in Ubuntu's
  7.0 kernel already, and it is the likely reason laptop 1 shows nothing. Other cases:
  soldered LPDDR5 without a hub, more than 8 slots, a muxed bus, 16-bit addressing left on.
- **Nothing can be done without root** when the driver is not bound.
- **Expect** it on self-built desktops with kernel 6.11 or later, and often not on laptops
  and office machines. A read can also fail beyond the first 128 bytes; treat that as
  "not available".
- **Layout**: JEDEC JESD400-5, free with registration. XMP 3.0 and EXPO are in bytes 640 to
  1023 and are known from implementations, not from published specifications. References:
  memtest86+ (`system/spd.c`, base and XMP 3.0) and the Rust crate `spdr` (DDR5 with XMP and
  EXPO). `decode-dimms` of i2c-tools does not decode DDR5.

## Engines on the other machines

The binaries built on the desktop were copied as they were.

- **Laptop 1: Mlucas and OpenDCDiag pass on both kinds of cores**, pinned to one CPU: on a
  performance core at up to 4.8 GHz, on an efficiency core at its full 3.7 GHz. The same runs
  pass inside the sandbox. An efficiency core supports AVX2, so no engine needs a special case
  for it.
- **Mlucas accepts the same radix sets everywhere.** The numbers of radix sets that pass the
  round-off check, per FFT length, are identical on the 5950X, the 13700H and the 6600U, for
  the SSE2 and for the AVX2 build. The fault-injection spike left open where the reference for
  that check should come from, since it must not be taken from the machine under test: the
  counts can be shipped with the application.
- **Laptop 2**: Mlucas, mprime and the memory engine ran. OpenDCDiag did not: this build
  needs a newer C library than the laptop or its newest Flatpak runtime has. That is a
  property of a binary built outside Flatpak, not of OpenDCDiag.
- **TrueNAS**: `/home` and `/tmp` are mounted `noexec`, so no engine was run there, only the
  probe and a plain Python busy loop for the sensors. TrueNAS is not a target of the
  application in any case, as it has no Flatpak.
- The memory engine and the heat comparison on these machines are in
  [04-ram-engine.md](04-ram-engine.md) and [05-cpu-heat.md](05-cpu-heat.md).

## Consequences for the application

1. **Permissions**: none for the core of the application, plus `--filesystem=/run/udev:ro` for
   the memory modules. Talking to UPower is not needed.
2. **Build the interface from what is there.** Fan speed exists on two of five machines, DIMM
   temperature on three, board voltages on one. Every view has to cope with a source that is
   absent, and say so instead of showing an empty graph.
3. **Core kinds**: read `cpu_core/cpus` and `cpu_atom/cpus` where they exist, and otherwise
   group CPUs by their highest clock. `cpu_capacity` is no help. A per-core test should say
   which kind it is testing and expect a different clock from each.
4. **The temperature limit is known on Intel and not on AMD.** On Intel the sensor carries
   its limit and the kernel counts throttling, so "the CPU throttled for N seconds" is a fact
   the report can state. On AMD neither exists, and the limit has to be recognised from the
   behaviour ([05-cpu-heat.md](05-cpu-heat.md)).
5. **Power drawn comes from whatever the machine has.** No machine gives RAPL energy. Four
   of five give something else: a package power sensor, regulator current, battery current
   times voltage on a laptop that runs on battery, and on Intel the configured limits. The
   application should look for a hwmon power or current value on the CPU's devices and treat
   power as optional.
6. **Memory errors the kernel counted**: EDAC is present on three of five machines, a
   laptop among them. Its counters belong in the verdict of a memory test, next to the
   engine's own errors.
7. **No pressure figure of its own.** The sandbox hides the cgroup files, so the memory test
   can only watch the pressure of the whole system and its own swap usage.
8. **Lock what may be locked.** The limit is not 8 MiB everywhere. The memory engine should
   lock as much as the limit allows and test the rest unlocked, and say how much was locked.

## Limits

- Three distributions, all based on Debian. The udev memory properties and the limit for
  locked memory depend on the system; Fedora, Arch and others are not covered.
- No machine with DDR5 and a bound `spd5118` driver, no CPU with AVX-512, no ARM, no Ryzen
  newer than Zen 3.
- The probe says whether a source can be read, not whether its values are right.

Raw results: `~/.cache/gst-spike/probe` (one JSON file per machine and context).
