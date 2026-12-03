# Spike 4, appendix: every probed item on every machine

Generated on 2026-12-02 by `spikes/sandbox-probe/compare.py` from the results described in
[06-data-coverage.md](06-data-coverage.md). "sandbox" is `flatpak run --sandbox` with no
permission; "+ udev" adds `--filesystem=/run/udev:ro`. `yes (20)` means 20 paths, all
readable; `missing` means the path does not exist there; `denied` means it exists and may not
be read; `?` means the machine has no such hwmon device. The values that were read are not
in this table.

| Group | Item | 5950X host | 5950X sandbox | 5950X sandbox + udev | 13700H host | 13700H sandbox | 13700H sandbox + udev | 6600U host | 6600U sandbox | 6600U sandbox + udev | 5655G NAS host | E-2124G NAS host |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| cpu | model and features | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| cpu | cpuinfo | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| cpu | online | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| cpu | smt active | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| cpu | core_id | yes (32) | yes (32) | yes (32) | yes (20) | yes (20) | yes (20) | yes (4) | yes (4) | yes (4) | yes (12) | yes (4) |
| cpu | thread siblings | yes (32) | yes (32) | yes (32) | yes (20) | yes (20) | yes (20) | yes (4) | yes (4) | yes (4) | yes (12) | yes (4) |
| cpu | cluster_id | yes (32) | yes (32) | yes (32) | yes (20) | yes (20) | yes (20) | yes (4) | yes (4) | yes (4) | yes (12) | yes (4) |
| cpu | hybrid: performance cores | missing | missing | missing | yes | yes | yes | missing | missing | missing | missing | missing |
| cpu | hybrid: efficiency cores | missing | missing | missing | yes | yes | yes | missing | missing | missing | missing | missing |
| cpu | cpu_capacity | yes (32) | yes (32) | yes (32) | yes (20) | yes (20) | yes (20) | missing | missing | missing | missing | missing |
| cpu | CPPC highest_perf | yes (32) | yes (32) | yes (32) | yes (20) | yes (20) | yes (20) | missing | missing | missing | yes (12) | missing |
| cpu | CPPC nominal_freq | yes (32) | yes (32) | yes (32) | yes (20) | yes (20) | yes (20) | missing | missing | missing | yes (12) | missing |
| cpu | cache size | yes (4) | yes (4) | yes (4) | yes (4) | yes (4) | yes (4) | yes (4) | yes (4) | yes (4) | yes (4) | yes (4) |
| cpu | cache shared_cpu_list | yes (4) | yes (4) | yes (4) | yes (4) | yes (4) | yes (4) | yes (4) | yes (4) | yes (4) | yes (4) | yes (4) |
| cpu | microcode version | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| cpu | vulnerabilities | yes (19) | yes (19) | yes (19) | yes (19) | yes (19) | yes (19) | yes (14) | yes (14) | yes (14) | yes (17) | yes (17) |
| cpu | idle states | missing | missing | missing | yes (4) | yes (4) | yes (4) | yes (9) | yes (9) | yes (9) | missing | yes (9) |
| cpu | /proc/stat | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| cpu | /proc/loadavg | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| cpu | pressure (PSI) cpu | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| clock | scaling_driver | yes (32) | yes (32) | yes (32) | yes (20) | yes (20) | yes (20) | yes (4) | yes (4) | yes (4) | yes (12) | yes (4) |
| clock | scaling_governor | yes (32) | yes (32) | yes (32) | yes (20) | yes (20) | yes (20) | yes (4) | yes (4) | yes (4) | yes (12) | yes (4) |
| clock | scaling_cur_freq | yes (32) | yes (32) | yes (32) | yes (20) | yes (20) | yes (20) | yes (4) | yes (4) | yes (4) | yes (12) | yes (4) |
| clock | cpuinfo_avg_freq | yes (32) | yes (32) | yes (32) | yes (20) | yes (20) | yes (20) | missing | missing | missing | missing | missing |
| clock | cpuinfo_max_freq | yes (32) | yes (32) | yes (32) | yes (20) | yes (20) | yes (20) | yes (4) | yes (4) | yes (4) | yes (12) | yes (4) |
| clock | base_frequency | missing | missing | missing | yes (20) | yes (20) | yes (20) | yes (4) | yes (4) | yes (4) | missing | yes (4) |
| clock | energy_performance_preference | yes (32) | yes (32) | yes (32) | yes (20) | yes (20) | yes (20) | yes (4) | yes (4) | yes (4) | yes (12) | yes (4) |
| clock | amd_pstate_prefcore_ranking | yes (32) | yes (32) | yes (32) | missing | missing | missing | missing | missing | missing | yes (12) | missing |
| clock | intel_pstate status | missing | missing | missing | yes | yes | yes | yes | yes | yes | missing | yes |
| clock | intel_pstate no_turbo | missing | missing | missing | yes | yes | yes | yes | yes | yes | missing | yes |
| clock | intel_pstate turbo_pct | missing | missing | missing | missing | missing | missing | yes | yes | yes | missing | yes |
| clock | amd_pstate status | yes | yes | yes | missing | missing | missing | missing | missing | missing | yes | missing |
| clock | cpufreq boost | yes | yes | yes | missing | missing | missing | missing | missing | missing | yes | missing |
| errors | thermal_throttle core count | missing | missing | missing | yes (20) | yes (20) | yes (20) | yes (4) | yes (4) | yes (4) | missing | yes (4) |
| errors | thermal_throttle core time | missing | missing | missing | yes (20) | yes (20) | yes (20) | yes (4) | yes (4) | yes (4) | missing | yes (4) |
| errors | thermal_throttle package count | missing | missing | missing | yes (20) | yes (20) | yes (20) | yes (4) | yes (4) | yes (4) | missing | yes (4) |
| errors | thermal_throttle package time | missing | missing | missing | yes (20) | yes (20) | yes (20) | yes (4) | yes (4) | yes (4) | missing | yes (4) |
| errors | machinecheck devices | yes (32) | yes (32) | yes (32) | yes (20) | yes (20) | yes (20) | yes (4) | yes (4) | yes (4) | yes (12) | yes (4) |
| errors | EDAC memory controllers | missing | missing | missing | yes (2) | yes (2) | yes (2) | missing | missing | missing | yes | yes |
| errors | EDAC corrected errors | missing | missing | missing | yes (2) | yes (2) | yes (2) | missing | missing | missing | yes | yes |
| errors | kernel log /dev/kmsg | denied | missing | missing | denied | missing | missing | denied | missing | missing | denied | denied |
| thermal | thermal zone type | yes | yes | yes | yes (4) | yes (4) | yes (4) | yes (9) | yes (9) | yes (9) | missing | yes (2) |
| thermal | thermal zone temp | error ENODATA | error ENODATA | error ENODATA | yes (4) | yes (4) | yes (4) | yes (9) | yes (9) | yes (9) | missing | yes (2) |
| thermal | thermal zone trip points | yes (8) | yes (8) | yes (8) | yes (17) | yes (17) | yes (17) | yes (36) | yes (36) | yes (36) | missing | yes (3) |
| thermal | cooling device type | yes (44) | yes (44) | yes (44) | yes (29) | yes (29) | yes (29) | yes (8) | yes (8) | yes (8) | yes (12) | yes (5) |
| power | RAPL domain name | yes (2) | yes (2) | yes (2) | yes (3) | yes (3) | yes (3) | yes (7) | yes (7) | yes (7) | yes (2) | yes (4) |
| power | RAPL energy_uj | denied | denied | denied | denied | denied | denied | denied | denied | denied | denied | denied |
| power | RAPL long-term limit | missing | missing | missing | yes (3) | yes (3) | yes (3) | yes (7) | yes (7) | yes (7) | missing | yes (4) |
| power | RAPL short-term limit | missing | missing | missing | yes | yes | yes | yes (4) | yes (4) | yes (4) | missing | yes |
| power | RAPL long-term window | missing | missing | missing | yes (3) | yes (3) | yes (3) | yes (7) | yes (7) | yes (7) | missing | yes (4) |
| power | power supply type | missing | missing | missing | yes (3) | yes (3) | yes (3) | yes (2) | yes (2) | yes (2) | missing | missing |
| power | mains online | missing | missing | missing | yes | yes | yes | yes | yes | yes | missing | missing |
| power | battery status | missing | missing | missing | yes | yes | yes | yes | yes | yes | missing | missing |
| power | battery power_now | missing | missing | missing | missing | missing | missing | missing | missing | missing | missing | missing |
| power | battery current_now | missing | missing | missing | yes | yes | yes | yes | yes | yes | missing | missing |
| power | battery voltage_now | missing | missing | missing | yes | yes | yes | yes | yes | yes | missing | missing |
| power | battery energy_now | missing | missing | missing | missing | missing | missing | missing | missing | missing | missing | missing |
| power | platform profile | missing | missing | missing | missing | missing | missing | missing | missing | missing | missing | missing |
| power | platform profile choices | missing | missing | missing | missing | missing | missing | missing | missing | missing | missing | missing |
| memory | /proc/meminfo | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| memory | pressure (PSI) memory | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| memory | /proc/swaps | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| memory | /proc/vmstat | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| memory | transparent huge pages | yes | missing | missing | yes | missing | missing | yes | missing | missing | yes | yes |
| memory | overcommit_memory | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| memory | swappiness | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| memory | NUMA node meminfo | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| memory | SPD eeprom, DDR4 (ee1004) | yes (4) | yes (4) | yes (4) | missing | missing | missing | yes | yes | yes | yes (2) | yes |
| memory | SPD eeprom, DDR5 (spd5118) | missing | missing | missing | missing | missing | missing | missing | missing | missing | missing | missing |
| memory | i2c device names | yes (23) | yes (23) | yes (23) | yes (15) | yes (15) | yes (15) | yes (14) | yes (14) | yes (14) | yes (14) | yes (10) |
| memory | raw SMBIOS table | denied | missing | missing | denied | missing | missing | denied | missing | missing | denied | denied |
| board | DMI sys_vendor | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| board | DMI product_name | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| board | DMI board_name | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| board | DMI bios_version | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| board | DMI bios_date | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| board | DMI chassis_type | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| board | DMI product_serial | denied | denied | denied | denied | denied | denied | denied | denied | denied | denied | denied |
| system | os-release | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| system | host os-release (in a Flatpak) | missing | yes | yes | missing | yes | yes | missing | yes | yes | missing | missing |
| system | kernel release | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| system | kernel command line | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| system | perf_event_paranoid | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| system | ptrace_scope | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| system | MSR device | denied | missing | missing | denied | missing | missing | denied | missing | missing | missing | missing |
| gpu | DRM card vendor | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| gpu | DRM card device | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| gpu | Intel GPU clock | missing | missing | missing | yes | yes | yes | yes | yes | yes | missing | yes |
| gpu | AMD GPU load | yes | yes | yes | missing | missing | missing | missing | missing | missing | yes | missing |
| storage | block device model | yes (4) | yes (4) | yes (4) | yes | yes | yes | yes | yes | yes | yes (8) | yes (6) |
| errors | /proc/interrupts MCE (machine-check exceptions) | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| errors | /proc/interrupts MCP (machine-check polls) | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| errors | /proc/interrupts THR (threshold interrupts) | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| errors | /proc/interrupts TRM (thermal events) | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| errors | /proc/interrupts DFR (deferred errors) | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| sensors | hwmon nvme | yes (3) | yes (3) | yes (3) | yes (3) | yes (3) | yes (3) | ? | ? | ? | yes (3) | yes (3) |
| sensors | hwmon r8169_0_500:00 | yes | yes | yes | ? | ? | ? | ? | ? | ? | ? | ? |
| sensors | hwmon amdgpu | yes (7) | yes (7) | yes (7) | ? | ? | ? | ? | ? | ? | yes (5) | ? |
| sensors | hwmon k10temp | yes (3) | yes (3) | yes (3) | ? | ? | ? | ? | ? | ? | yes | ? |
| sensors | hwmon asus | missing | missing | missing | ? | ? | ? | ? | ? | ? | ? | ? |
| sensors | hwmon jc42 | yes | yes | yes | ? | ? | ? | ? | ? | ? | yes | yes |
| sensors | hwmon iwlwifi_1 | unreadable | unreadable | unreadable | yes | yes | yes | yes | yes | yes | ? | ? |
| sensors | hwmon asus_wmi_sensors | yes (32) | yes (32) | yes (32) | ? | ? | ? | ? | ? | ? | ? | ? |
| memory | udev SMBIOS memory devices | yes (4) | missing | yes (4) | yes (2) | missing | yes (2) | yes (2) | missing | yes (2) | yes (4) | yes (4) |
| system | own cgroup | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes |
| system | own cgroup memory.pressure | yes | missing | missing | yes | missing | missing | yes | missing | missing | yes | yes |
| system | own cgroup memory.current | yes | missing | missing | yes | missing | missing | yes | missing | missing | yes | yes |
| system | own cgroup memory.max | yes | missing | missing | yes | missing | missing | yes | missing | missing | yes | yes |
| system | own cgroup memory.swap.current | yes | missing | missing | yes | missing | missing | yes | missing | missing | yes | yes |
| system | own cgroup cpu.pressure | yes | missing | missing | yes | missing | missing | yes | missing | missing | yes | yes |
| calls | pin to one CPU (sched_setaffinity) | ok, 32 CPUs allowed | ok, 32 CPUs allowed | ok, 32 CPUs allowed | ok, 20 CPUs allowed | ok, 20 CPUs allowed | ok, 20 CPUs allowed | ok, 4 CPUs allowed | ok, 4 CPUs allowed | ok, 4 CPUs allowed | ok, 12 CPUs allowed | ok, 4 CPUs allowed |
| calls | memory lock limit (RLIMIT_MEMLOCK) | soft 8 MiB, hard 8 MiB | soft 8 MiB, hard 8 MiB | soft 8 MiB, hard 8 MiB | soft 8 MiB, hard 8 MiB | soft 8 MiB, hard 8 MiB | soft 8 MiB, hard 8 MiB | soft 3997 MiB, hard 3997 MiB | soft 3997 MiB, hard 3997 MiB | soft 3997 MiB, hard 3997 MiB | soft 7959 MiB, hard 7959 MiB | soft 1979 MiB, hard 1979 MiB |
| calls | lock 64 MiB (mlock) | refused: ENOMEM | refused: ENOMEM | refused: ENOMEM | refused: ENOMEM | refused: ENOMEM | refused: ENOMEM | ok, 64 MiB locked | ok, 64 MiB locked | ok, 64 MiB locked | ok, 64 MiB locked | ok, 64 MiB locked |
| calls | performance counters (perf_event_open) | refused: EACCES | refused: EPERM | refused: EPERM | refused: EACCES | refused: EPERM | refused: EPERM | refused: EACCES | refused: EPERM | refused: EPERM | ok | ok |
| calls | NUMA policy (set_mempolicy) | ok | refused: EPERM | refused: EPERM | ok | refused: EPERM | refused: EPERM | ok | refused: EPERM | refused: EPERM | ok | ok |
| dbus | UPower OnBattery | yes | not reachable | not reachable | yes | not reachable | not reachable | yes | not reachable | not reachable | not reachable | not reachable |
| dbus | UPower display device EnergyRate | yes | not reachable | not reachable | yes | not reachable | not reachable | yes | not reachable | not reachable | not reachable | not reachable |
| dbus | power-profiles-daemon ActiveProfile | yes | not reachable | not reachable | yes | not reachable | not reachable | yes | not reachable | not reachable | not reachable | not reachable |
| sensors | hwmon AC0 | ? | ? | ? | missing | missing | missing | ? | ? | ? | ? | ? |
| sensors | hwmon acpitz | ? | ? | ? | yes (2) | yes (2) | yes (2) | yes | yes | yes | ? | ? |
| sensors | hwmon BAT0 | ? | ? | ? | yes (2) | yes (2) | yes (2) | yes (2) | yes (2) | yes (2) | ? | ? |
| sensors | hwmon ucsi_source_psy_USBC000:001 | ? | ? | ? | yes (2) | yes (2) | yes (2) | ? | ? | ? | ? | ? |
| sensors | hwmon coretemp | ? | ? | ? | yes (15) | yes (15) | yes (15) | yes (3) | yes (3) | yes (3) | ? | yes (5) |
| sensors | hwmon AC | ? | ? | ? | ? | ? | ? | missing | missing | missing | ? | ? |
| sensors | hwmon pch_skylake | ? | ? | ? | ? | ? | ? | yes | yes | yes | ? | ? |
| sensors | hwmon dell_smm | ? | ? | ? | ? | ? | ? | yes (5) | yes (5) | yes (5) | ? | ? |
| sensors | hwmon drivetemp | ? | ? | ? | ? | ? | ? | ? | ? | ? | yes | yes |
| sensors | hwmon pch_cannonlake | ? | ? | ? | ? | ? | ? | ? | ? | ? | ? | yes |
