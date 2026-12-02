#!/usr/bin/env python3
# Spike tool, not part of the application. GPL-3.0-or-later.
"""Which hardware data can an unprivileged process read here?

Reads nothing but public kernel interfaces (/proc, /sys, /run/udev, a few system calls and two
D-Bus properties) and prints one JSON document. Run it on the host and inside a Flatpak
sandbox, then compare the two with compare.py. Needs only the Python standard library. Nothing
is written and nothing needs root.

Usage: probe.py [label] > result.json
"""

import ctypes
import errno
import glob
import json
import os
import platform
import re
import resource
import shutil
import subprocess
import sys

CPU = "/sys/devices/system/cpu"
EACH_CPU = CPU + "/cpu[0-9]*"

# (group, name, glob). Every match is opened and read; the result records how many paths
# matched, how many could be read and the first value.
FILES = [
    ("cpu", "cpuinfo", "/proc/cpuinfo"),
    ("cpu", "online", CPU + "/online"),
    ("cpu", "smt active", CPU + "/smt/active"),
    ("cpu", "core_id", EACH_CPU + "/topology/core_id"),
    ("cpu", "thread siblings", EACH_CPU + "/topology/thread_siblings_list"),
    ("cpu", "cluster_id", EACH_CPU + "/topology/cluster_id"),
    ("cpu", "hybrid: performance cores", "/sys/devices/cpu_core/cpus"),
    ("cpu", "hybrid: efficiency cores", "/sys/devices/cpu_atom/cpus"),
    ("cpu", "cpu_capacity", EACH_CPU + "/cpu_capacity"),
    ("cpu", "CPPC highest_perf", EACH_CPU + "/acpi_cppc/highest_perf"),
    ("cpu", "CPPC nominal_freq", EACH_CPU + "/acpi_cppc/nominal_freq"),
    ("cpu", "cache size", CPU + "/cpu0/cache/index*/size"),
    ("cpu", "cache shared_cpu_list", CPU + "/cpu0/cache/index*/shared_cpu_list"),
    ("cpu", "microcode version", CPU + "/cpu0/microcode/version"),
    ("cpu", "vulnerabilities", CPU + "/vulnerabilities/*"),
    ("cpu", "idle states", CPU + "/cpu0/cpuidle/state*/name"),
    ("cpu", "/proc/stat", "/proc/stat"),
    ("cpu", "/proc/loadavg", "/proc/loadavg"),
    ("cpu", "pressure (PSI) cpu", "/proc/pressure/cpu"),
    ("clock", "scaling_driver", EACH_CPU + "/cpufreq/scaling_driver"),
    ("clock", "scaling_governor", EACH_CPU + "/cpufreq/scaling_governor"),
    ("clock", "scaling_cur_freq", EACH_CPU + "/cpufreq/scaling_cur_freq"),
    ("clock", "cpuinfo_avg_freq", EACH_CPU + "/cpufreq/cpuinfo_avg_freq"),
    ("clock", "cpuinfo_max_freq", EACH_CPU + "/cpufreq/cpuinfo_max_freq"),
    ("clock", "base_frequency", EACH_CPU + "/cpufreq/base_frequency"),
    ("clock", "energy_performance_preference", EACH_CPU + "/cpufreq/energy_performance_preference"),
    ("clock", "amd_pstate_prefcore_ranking", EACH_CPU + "/cpufreq/amd_pstate_prefcore_ranking"),
    ("clock", "intel_pstate status", CPU + "/intel_pstate/status"),
    ("clock", "intel_pstate no_turbo", CPU + "/intel_pstate/no_turbo"),
    ("clock", "intel_pstate turbo_pct", CPU + "/intel_pstate/turbo_pct"),
    ("clock", "amd_pstate status", CPU + "/amd_pstate/status"),
    ("clock", "cpufreq boost", CPU + "/cpufreq/boost"),
    ("errors", "thermal_throttle core count", EACH_CPU + "/thermal_throttle/core_throttle_count"),
    ("errors", "thermal_throttle core time", EACH_CPU + "/thermal_throttle/core_throttle_total_time_ms"),
    ("errors", "thermal_throttle package count", EACH_CPU + "/thermal_throttle/package_throttle_count"),
    ("errors", "thermal_throttle package time", EACH_CPU + "/thermal_throttle/package_throttle_total_time_ms"),
    ("errors", "machinecheck devices", "/sys/devices/system/machinecheck/machinecheck[0-9]*/check_interval"),
    ("errors", "EDAC memory controllers", "/sys/devices/system/edac/mc/mc[0-9]*/mc_name"),
    ("errors", "EDAC corrected errors", "/sys/devices/system/edac/mc/mc[0-9]*/ce_count"),
    ("errors", "kernel log /dev/kmsg", "/dev/kmsg"),
    ("thermal", "thermal zone type", "/sys/class/thermal/thermal_zone*/type"),
    ("thermal", "thermal zone temp", "/sys/class/thermal/thermal_zone*/temp"),
    ("thermal", "thermal zone trip points", "/sys/class/thermal/thermal_zone*/trip_point_*_temp"),
    ("thermal", "cooling device type", "/sys/class/thermal/cooling_device*/type"),
    ("power", "RAPL domain name", "/sys/class/powercap/intel-rapl*/name"),
    ("power", "RAPL energy_uj", "/sys/class/powercap/intel-rapl*/energy_uj"),
    ("power", "RAPL long-term limit", "/sys/class/powercap/intel-rapl*/constraint_0_power_limit_uw"),
    ("power", "RAPL short-term limit", "/sys/class/powercap/intel-rapl*/constraint_1_power_limit_uw"),
    ("power", "RAPL long-term window", "/sys/class/powercap/intel-rapl*/constraint_0_time_window_us"),
    ("power", "power supply type", "/sys/class/power_supply/*/type"),
    ("power", "mains online", "/sys/class/power_supply/A*/online"),
    ("power", "battery status", "/sys/class/power_supply/BAT*/status"),
    ("power", "battery power_now", "/sys/class/power_supply/BAT*/power_now"),
    ("power", "battery current_now", "/sys/class/power_supply/BAT*/current_now"),
    ("power", "battery voltage_now", "/sys/class/power_supply/BAT*/voltage_now"),
    ("power", "battery energy_now", "/sys/class/power_supply/BAT*/energy_now"),
    ("power", "platform profile", "/sys/firmware/acpi/platform_profile"),
    ("power", "platform profile choices", "/sys/firmware/acpi/platform_profile_choices"),
    ("memory", "/proc/meminfo", "/proc/meminfo"),
    ("memory", "pressure (PSI) memory", "/proc/pressure/memory"),
    ("memory", "/proc/swaps", "/proc/swaps"),
    ("memory", "/proc/vmstat", "/proc/vmstat"),
    ("memory", "transparent huge pages", "/sys/kernel/mm/transparent_hugepage/enabled"),
    ("memory", "overcommit_memory", "/proc/sys/vm/overcommit_memory"),
    ("memory", "swappiness", "/proc/sys/vm/swappiness"),
    ("memory", "NUMA node meminfo", "/sys/devices/system/node/node[0-9]*/meminfo"),
    ("memory", "SPD eeprom, DDR4 (ee1004)", "/sys/bus/i2c/drivers/ee1004/*/eeprom"),
    ("memory", "SPD eeprom, DDR5 (spd5118)", "/sys/bus/i2c/drivers/spd5118/*/eeprom"),
    ("memory", "i2c device names", "/sys/bus/i2c/devices/*/name"),
    ("memory", "raw SMBIOS table", "/sys/firmware/dmi/tables/DMI"),
    ("board", "DMI sys_vendor", "/sys/class/dmi/id/sys_vendor"),
    ("board", "DMI product_name", "/sys/class/dmi/id/product_name"),
    ("board", "DMI board_name", "/sys/class/dmi/id/board_name"),
    ("board", "DMI bios_version", "/sys/class/dmi/id/bios_version"),
    ("board", "DMI bios_date", "/sys/class/dmi/id/bios_date"),
    ("board", "DMI chassis_type", "/sys/class/dmi/id/chassis_type"),
    ("board", "DMI product_serial", "/sys/class/dmi/id/product_serial"),
    ("system", "os-release", "/etc/os-release"),
    ("system", "host os-release (in a Flatpak)", "/run/host/os-release"),
    ("system", "kernel release", "/proc/sys/kernel/osrelease"),
    ("system", "kernel command line", "/proc/cmdline"),
    ("system", "perf_event_paranoid", "/proc/sys/kernel/perf_event_paranoid"),
    ("system", "ptrace_scope", "/proc/sys/kernel/yama/ptrace_scope"),
    ("system", "MSR device", "/dev/cpu/0/msr"),
    ("gpu", "DRM card vendor", "/sys/class/drm/card[0-9]/device/vendor"),
    ("gpu", "DRM card device", "/sys/class/drm/card[0-9]/device/device"),
    ("gpu", "Intel GPU clock", "/sys/class/drm/card[0-9]/gt_cur_freq_mhz"),
    ("gpu", "AMD GPU load", "/sys/class/drm/card[0-9]/device/gpu_busy_percent"),
    ("storage", "block device model", "/sys/block/*/device/model"),
]


def read(path, limit=4096):
    """(state, text): state is ok, denied or error."""
    try:
        with open(path, "rb") as handle:
            data = handle.read(limit)
    except PermissionError:
        return "denied", ""
    except OSError as error:
        return "error", errno.errorcode.get(error.errno, str(error.errno))
    return "ok", data.decode("utf-8", "replace").strip()


def item(group, name, matched, readable, sample="", note=""):
    return {"group": group, "name": name, "matched": matched, "readable": readable,
            "sample": " ".join(str(sample).split())[:160], "note": note}


def probe_files():
    for group, name, pattern in FILES:
        paths = sorted(glob.glob(pattern))
        states = [read(path) for path in paths]
        good = [text for state, text in states if state == "ok"]
        bad = sorted({state if state == "denied" else f"error {text}"
                      for state, text in states if state != "ok"})
        yield item(group, name, len(paths), len(good), good[0] if good else "", ", ".join(bad))


def probe_cpuinfo():
    state, text = read("/proc/cpuinfo", 1 << 22)
    if state != "ok":
        return
    model = re.search(r"model name\s*:\s*(.+)", text)
    flags = re.search(r"flags\s*:\s*(.+)", text)
    flags = set(flags.group(1).split()) if flags else set()
    wanted = ["sse2", "avx", "avx2", "fma", "avx512f", "avx_vnni", "aes", "sha_ni", "hwp", "hybrid"]
    have = [flag for flag in wanted if flag in flags]
    yield item("cpu", "model and features", 1, 1,
               f"{model.group(1) if model else '?'}; {len(flags)} flags; of interest: {' '.join(have)}")


def probe_interrupts():
    state, text = read("/proc/interrupts", 1 << 22)
    if state != "ok":
        yield item("errors", "/proc/interrupts", 1, 0, note=state)
        return
    for row, meaning in [("MCE", "machine-check exceptions"), ("MCP", "machine-check polls"),
                         ("THR", "threshold interrupts"), ("TRM", "thermal events"),
                         ("DFR", "deferred errors")]:
        line = next((l for l in text.splitlines() if l.strip().startswith(row + ":")), None)
        if line is None:
            yield item("errors", f"/proc/interrupts {row} ({meaning})", 0, 0)
        else:
            total = sum(int(cell) for cell in line.split()[1:] if cell.isdigit())
            yield item("errors", f"/proc/interrupts {row} ({meaning})", 1, 1, f"sum {total}")


def probe_hwmon():
    for directory in sorted(glob.glob("/sys/class/hwmon/hwmon*")):
        state, name = read(directory + "/name")
        kinds = {}
        labels = []
        readable = matched = 0
        extras = set()
        for path in sorted(glob.glob(directory + "/*_input")):
            matched += 1
            base = path[: -len("_input")]
            kind = re.match(r"[a-z]+", os.path.basename(base)).group(0)
            value_state, _ = read(path)
            readable += value_state == "ok"
            kinds[kind] = kinds.get(kind, 0) + 1
            label_state, label = read(base + "_label")
            if label_state == "ok" and label:
                labels.append(label)
            for extra in ("max", "crit", "alarm", "crit_alarm"):
                if os.path.exists(f"{base}_{extra}"):
                    extras.add(extra)
        summary = ", ".join(f"{count} {kind}" for kind, count in sorted(kinds.items()))
        yield item("sensors", f"hwmon {name if state == 'ok' else '?'}", matched, readable,
                   f"{summary}; limits: {' '.join(sorted(extras)) or 'none'}; "
                   f"labels: {', '.join(labels[:12])}")


def probe_udev_memory():
    path = "/run/udev/data/+dmi:id"
    state, text = read(path, 1 << 20)
    if state != "ok":
        yield item("memory", "udev SMBIOS memory devices", int(os.path.exists(path)), 0,
                   note=state if os.path.exists(path) else "")
        return
    devices = sorted(set(re.findall(r"MEMORY_DEVICE_(\d+)_", text)), key=int)
    keys = sorted(set(re.findall(r"MEMORY_DEVICE_\d+_([A-Z0-9_]+)=", text)))
    empty = len(re.findall(r"MEMORY_DEVICE_\d+_PRESENT=0", text))
    types = sorted(set(re.findall(r"MEMORY_DEVICE_\d+_TYPE=(.+)", text)))
    speeds = sorted(set(re.findall(r"MEMORY_DEVICE_\d+_CONFIGURED_SPEED_MTS=(.+)", text)))
    yield item("memory", "udev SMBIOS memory devices", len(devices), len(devices),
               f"{len(devices)} slots, {empty} marked empty; types {types}; "
               f"configured speeds {speeds}; {len(keys)} keys: {' '.join(keys)}")


def probe_cgroup():
    state, text = read("/proc/self/cgroup")
    relative = text.split("::", 1)[1].strip() if state == "ok" and "::" in text else None
    yield item("system", "own cgroup", 1, int(relative is not None), relative or "")
    for name in ("memory.pressure", "memory.current", "memory.max", "memory.swap.current",
                 "cpu.pressure"):
        path = f"/sys/fs/cgroup{relative}/{name}" if relative else ""
        exists = bool(relative) and os.path.exists(path)
        file_state, value = read(path) if exists else ("", "")
        yield item("system", f"own cgroup {name}", int(exists), int(file_state == "ok"), value,
                   file_state if exists and file_state != "ok" else "")


def call(function):
    try:
        return function()
    except OSError as error:
        return "refused: " + errno.errorcode.get(error.errno, str(error.errno))
    except Exception as error:  # the probe must not die on one item
        return f"failed: {type(error).__name__}: {error}"


def probe_calls():
    libc = ctypes.CDLL(None, use_errno=True)

    def syscall(*arguments):
        ctypes.set_errno(0)
        result = libc.syscall(*arguments)
        if result < 0:
            raise OSError(ctypes.get_errno(), "syscall")
        return result

    def affinity():
        before = os.sched_getaffinity(0)
        os.sched_setaffinity(0, {min(before)})
        os.sched_setaffinity(0, before)
        return f"ok, {len(before)} CPUs allowed"

    def memlock():
        soft, hard = resource.getrlimit(resource.RLIMIT_MEMLOCK)
        show = lambda limit: "unlimited" if limit == resource.RLIM_INFINITY else f"{limit >> 20} MiB"
        return f"soft {show(soft)}, hard {show(hard)}"

    def mlock():
        size = 64 << 20
        libc.mmap.restype = ctypes.c_void_p
        libc.mmap.argtypes = [ctypes.c_void_p, ctypes.c_size_t, ctypes.c_int, ctypes.c_int,
                              ctypes.c_int, ctypes.c_long]
        address = libc.mmap(None, size, 3, 0x22, -1, 0)
        if address in (None, ctypes.c_void_p(-1).value):
            raise OSError(ctypes.get_errno(), "mmap")
        ctypes.set_errno(0)
        result = libc.mlock(ctypes.c_void_p(address), ctypes.c_size_t(size))
        code = ctypes.get_errno()
        libc.munmap(ctypes.c_void_p(address), ctypes.c_size_t(size))
        if result != 0:
            raise OSError(code, "mlock")
        return "ok, 64 MiB locked"

    def perf():
        attributes = (ctypes.c_ubyte * 128)()
        ctypes.memmove(attributes, (0).to_bytes(4, "little") + (128).to_bytes(4, "little"), 8)
        attributes[40] = 0x60  # exclude_kernel, exclude_hv
        descriptor = syscall(298, ctypes.byref(attributes), 0, -1, -1, 0)
        os.close(descriptor)
        return "ok"

    def mempolicy():
        syscall(238, 0, None, 0)  # set_mempolicy(MPOL_DEFAULT)
        return "ok"

    x86 = platform.machine() == "x86_64"
    checks = [("pin to one CPU (sched_setaffinity)", affinity),
              ("memory lock limit (RLIMIT_MEMLOCK)", memlock),
              ("lock 64 MiB (mlock)", mlock)]
    if x86:
        checks += [("performance counters (perf_event_open)", perf),
                   ("NUMA policy (set_mempolicy)", mempolicy)]
    for name, function in checks:
        result = call(function)
        yield item("calls", name, 1, int(not result.startswith(("refused", "failed"))), result)


def probe_dbus():
    gdbus = shutil.which("gdbus")
    checks = [
        ("UPower OnBattery", "org.freedesktop.UPower", "/org/freedesktop/UPower",
         "org.freedesktop.UPower", "OnBattery"),
        ("UPower display device EnergyRate", "org.freedesktop.UPower",
         "/org/freedesktop/UPower/devices/DisplayDevice", "org.freedesktop.UPower.Device",
         "EnergyRate"),
        ("power-profiles-daemon ActiveProfile", "org.freedesktop.UPower.PowerProfiles",
         "/org/freedesktop/UPower/PowerProfiles", "org.freedesktop.UPower.PowerProfiles",
         "ActiveProfile"),
    ]
    for name, destination, path, interface, key in checks:
        if gdbus is None:
            yield item("dbus", name, 0, 0, note="no gdbus here")
            continue
        try:
            done = subprocess.run(
                [gdbus, "call", "--system", "--dest", destination, "--object-path", path,
                 "--method", "org.freedesktop.DBus.Properties.Get", interface, key],
                capture_output=True, text=True, timeout=10)
            good = done.returncode == 0
            yield item("dbus", name, 1, int(good), done.stdout if good else "",
                       "" if good else done.stderr.strip().splitlines()[-1][:120])
        except (OSError, subprocess.TimeoutExpired, IndexError) as error:
            yield item("dbus", name, 1, 0, note=type(error).__name__)


def main():
    label = sys.argv[1] if len(sys.argv) > 1 else "unnamed"
    items = []
    for probe in (probe_cpuinfo, probe_files, probe_interrupts, probe_hwmon, probe_udev_memory,
                  probe_cgroup, probe_calls, probe_dbus):
        items.extend(probe())
    json.dump({
        "label": label,
        "sandbox": os.path.exists("/.flatpak-info"),
        "machine": platform.machine(),
        "kernel": platform.release(),
        "python": platform.python_version(),
        "items": items,
    }, sys.stdout, indent=1)
    print()


if __name__ == "__main__":
    main()
