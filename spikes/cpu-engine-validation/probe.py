#!/usr/bin/env python3
# Spike tool, not part of the application. GPL-3.0-or-later.
"""Check whether a runtime Curve Optimizer offset has a physical effect.

Keeps one logical CPU busy with a light single-thread load and alternates the core between its
current offset and a test offset, several times. In every phase it measures the frequency of
that CPU, the board's CPU core voltage sensor (when one exists) and the package power (RAPL).
A negative offset that works lets the core run faster, at a lower voltage, or both; an offset
that is stored but ignored changes nothing.

Usage: probe.py <linux-corecycler/src> [--core N] [--offset -15] [--rounds 6] [--phase 12]
       --simulate measures without touching the SMU (both phases are identical; for testing).
"""

import argparse
import glob
import os
import signal
import statistics
import sys
import time

SETTLE_S = 2.0
SAMPLE_S = 0.2


def die(message: str) -> None:
    print(f"probe.py: {message}", file=sys.stderr)
    sys.exit(1)


def read_int(path: str) -> int | None:
    try:
        with open(path, encoding="ascii") as handle:
            return int(handle.read().strip())
    except (OSError, ValueError):
        return None


def find_vcore_sensor() -> str | None:
    """Path of a hwmon input labelled as the CPU core voltage, if the board exposes one."""
    for label_path in sorted(glob.glob("/sys/class/hwmon/hwmon*/in*_label")):
        try:
            with open(label_path, encoding="ascii") as handle:
                label = handle.read().strip().lower()
        except OSError:
            continue
        if label in ("cpu core voltage", "vcore", "cpu vcore", "vddcr_cpu", "svi2_core"):
            return label_path.replace("_label", "_input")
    return None


def find_energy_counter() -> tuple[str, int] | None:
    """Package energy counter (microjoules) and its wrap-around range."""
    for zone in sorted(glob.glob("/sys/class/powercap/intel-rapl:[0-9]*")):
        if zone.count(":") != 1:
            continue
        energy = read_int(f"{zone}/energy_uj")
        wrap = read_int(f"{zone}/max_energy_range_uj")
        if energy is not None and wrap:
            return f"{zone}/energy_uj", wrap
    return None


def spin(cpu: int) -> int:
    """Start a child that keeps one logical CPU busy. Returns its pid."""
    pid = os.fork()
    if pid == 0:
        try:
            os.sched_setaffinity(0, {cpu})
            while True:
                pass
        finally:
            os._exit(0)
    return pid


def measure(cpu: int, seconds: float, vcore_path: str | None, energy: tuple[str, int] | None) -> dict[str, float]:
    base = f"/sys/devices/system/cpu/cpu{cpu}/cpufreq"
    # cpuinfo_avg_freq is the kernel's measured average frequency; scaling_cur_freq is the fallback.
    freq_path = f"{base}/cpuinfo_avg_freq" if read_int(f"{base}/cpuinfo_avg_freq") else f"{base}/scaling_cur_freq"
    time.sleep(SETTLE_S)
    freqs: list[int] = []
    volts: list[int] = []
    energy_start = read_int(energy[0]) if energy else None
    started = time.monotonic()
    while time.monotonic() - started < seconds:
        value = read_int(freq_path)
        if value:
            freqs.append(value)
        if vcore_path:
            value = read_int(vcore_path)
            if value:
                volts.append(value)
        time.sleep(SAMPLE_S)
    elapsed = time.monotonic() - started
    result = {"mhz": statistics.fmean(freqs) / 1000 if freqs else float("nan")}
    if volts:
        result["mv"] = statistics.fmean(volts)
    energy_end = read_int(energy[0]) if energy else None
    if energy and energy_start is not None and energy_end is not None:
        delta = energy_end - energy_start
        if delta < 0:
            delta += energy[1]
        result["watt"] = delta / 1e6 / elapsed
    return result


def consistent(diffs: list[float], threshold: float) -> bool:
    """All rounds moved the same way and the mean move is larger than the threshold."""
    if not diffs:
        return False
    same_sign = all(d > 0 for d in diffs) or all(d < 0 for d in diffs)
    return same_sign and abs(statistics.fmean(diffs)) >= threshold


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("src")
    parser.add_argument("--core", type=int, default=0)
    parser.add_argument("--offset", type=int, default=-15)
    parser.add_argument("--rounds", type=int, default=6)
    parser.add_argument("--phase", type=float, default=12.0)
    parser.add_argument("--simulate", action="store_true")
    args = parser.parse_args()
    if not -30 <= args.offset < 0:
        die("--offset must be between -30 and -1")
    if args.phase <= SETTLE_S:
        die(f"--phase must be longer than {SETTLE_S} seconds")

    sys.path.insert(0, args.src)
    from corecycler.engine.topology import detect_topology

    topology = detect_topology()
    if args.core not in topology.cores:
        die(f"no such core id: {args.core}")
    cpu = topology.cores[args.core].logical_cpus[0]

    smu = None
    base = 0
    if not args.simulate:
        from corecycler.smu.commands import CPUGeneration, detect_generation, get_commands
        from corecycler.smu.driver import RyzenSMU, core_map_blocked

        generation = detect_generation(topology.family, topology.model, topology.model_name)
        if generation is not CPUGeneration.ZEN3_VERMEER:
            die(f"this spike only supports Zen 3 Vermeer desktop CPUs, found {generation.name}")
        if not RyzenSMU.is_available():
            die("the ryzen_smu module is not loaded")
        smu = RyzenSMU(get_commands(generation))
        smu.set_topology(topology)
        blocked = core_map_blocked(smu)
        if blocked is not None:
            die(f"cannot map cores to SMU addresses: {blocked}")
        current = smu.get_co_offset(args.core)
        if current is None:
            die(f"could not read the offset of core {args.core}")
        base = current
        if args.offset >= base:
            die(f"core {args.core} is already at {base}; pick a lower --offset")

    def apply(value: int) -> None:
        if smu is not None and not smu.set_co_offset(args.core, value):
            raise RuntimeError(f"setting core {args.core} to {value} failed")

    vcore_path = find_vcore_sensor()
    energy = find_energy_counter()
    print(f"Core {args.core} (CPU {cpu}): comparing offset {base} with {args.offset}, "
          f"{args.rounds} rounds of {args.phase:.0f} s per phase")
    print(f"Voltage sensor: {vcore_path or 'none found'}; package power: {'RAPL' if energy else 'not readable'}")

    def stop(signum, frame):  # noqa: ARG001
        raise KeyboardInterrupt

    signal.signal(signal.SIGTERM, stop)
    child = spin(cpu)
    rows: list[tuple[dict[str, float], dict[str, float]]] = []
    try:
        for index in range(args.rounds):
            # Alternate which phase comes first so slow drift (temperature) cancels out.
            order = (base, args.offset) if index % 2 == 0 else (args.offset, base)
            results = {}
            for value in order:
                apply(value)
                results[value] = measure(cpu, args.phase - SETTLE_S, vcore_path, energy)
            rows.append((results[base], results[args.offset]))
            a, b = rows[-1]
            line = f"  round {index + 1}: {a['mhz']:7.0f} MHz -> {b['mhz']:7.0f} MHz"
            if "mv" in a and "mv" in b:
                line += f"   {a['mv']:6.0f} mV -> {b['mv']:6.0f} mV"
            if "watt" in a and "watt" in b:
                line += f"   {a['watt']:5.1f} W -> {b['watt']:5.1f} W"
            print(line, flush=True)
    finally:
        try:
            apply(base)
        finally:
            os.kill(child, signal.SIGKILL)
            os.waitpid(child, 0)
    if not rows:
        die("no complete round")

    print()
    verdicts = []
    for key, unit, threshold in (("mhz", "MHz", 15.0), ("mv", "mV", 8.0), ("watt", "W", 0.5)):
        diffs = [b[key] - a[key] for a, b in rows if key in a and key in b]
        if not diffs:
            continue
        moved = consistent(diffs, threshold)
        verdicts.append(moved)
        print(f"  {unit:>3}: mean change {statistics.fmean(diffs):+8.1f}, per round "
              f"{' '.join(f'{d:+.1f}' for d in diffs)}  -> {'consistent change' if moved else 'no clear change'}")
    print()
    if args.simulate:
        print("Simulation: both phases were identical, so no clear change is the expected outcome.")
    elif any(verdicts):
        print(f"RESULT: the offset has a physical effect on core {args.core}.")
    else:
        print(f"RESULT: no measurable effect. The SMU stores the offset but core {args.core} "
              "behaves the same; Precision Boost Overdrive may have to be enabled in the BIOS.")


if __name__ == "__main__":
    main()
