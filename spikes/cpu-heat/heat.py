#!/usr/bin/env python3
# Spike tool, not part of the application. GPL-3.0-or-later.
"""How much heat does each CPU load produce?

Runs one load after another on all logical CPUs and samples, without root: the CPU
temperatures (k10temp), the CPU clock, and on boards with the asus_wmi_sensors driver the
output current and voltage of the CPU voltage regulator and the water temperatures. With a
water loop the water warms up slowly during the whole session, so the figure to compare is the
CPU temperature above the water, next to the regulator's output power.

The engines come from ../cpu-engine-validation/run.sh --prepare-only, stress-ng from
./prepare.sh, ramspike from ../ram-engine.
"""

import argparse
import glob
import os
import signal
import statistics
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
CACHE = Path.home() / ".cache/gst-spike"
TOOLS = CACHE / "cpu/tools"
CPUS = os.cpu_count()


def hwmon_inputs(name):
    """label -> path of the *_input files of the first hwmon device with this name."""
    for directory in sorted(glob.glob("/sys/class/hwmon/hwmon*")):
        try:
            if Path(directory, "name").read_text().strip() != name:
                continue
        except OSError:
            continue
        inputs = {}
        for path in sorted(glob.glob(f"{directory}/*_input")):
            label_file = Path(path[: -len("_input")] + "_label")
            label = label_file.read_text().strip() if label_file.exists() else Path(path).name
            inputs.setdefault(label, path)  # some boards repeat a label; the first one counts
        return inputs
    return {}


def cpu_list(path):
    """The CPUs of a kernel list such as 0-11,14."""
    try:
        text = Path(path).read_text().strip()
    except OSError:
        return []
    cpus = []
    for part in filter(None, text.split(",")):
        first, _, last = part.partition("-")
        cpus.extend(range(int(first), int(last or first) + 1))
    return cpus


def read_number(path):
    try:
        return int(Path(path).read_text())
    except (OSError, ValueError, TypeError):
        return None


class Sensors:
    FIELDS = ["tctl", "tccd1", "tccd2", "water_in", "water_out", "vrm_temp", "volts", "amps",
              "watts", "rapl_watts", "ppt_watts", "battery_watts", "mhz", "mhz_p", "mhz_e", "busy",
              "throttle_ms"]

    def __init__(self):
        self.cpu = hwmon_inputs("k10temp") or hwmon_inputs("coretemp")
        self.board = hwmon_inputs("asus_wmi_sensors")
        # AMD processors with integrated graphics report the power of the whole package here.
        self.graphics = hwmon_inputs("amdgpu")
        self.rapl = "/sys/class/powercap/intel-rapl:0/energy_uj"
        # Hybrid Intel CPUs list their two kinds of cores here; elsewhere both are empty.
        self.p_cpus = cpu_list("/sys/devices/cpu_core/cpus")
        self.e_cpus = cpu_list("/sys/devices/cpu_atom/cpus")
        self.last_energy = None
        self.last_stat = None

    def _milli(self, inputs, label):
        value = read_number(inputs.get(label))
        return None if value is None else value / 1000

    def _busy(self):
        fields = [int(x) for x in Path("/proc/stat").read_text().split("\n", 1)[0].split()[1:]]
        idle, total = fields[3] + fields[4], sum(fields[:8])
        last, self.last_stat = self.last_stat, (idle, total)
        if last is None or total == last[1]:
            return None
        return 1 - (idle - last[0]) / (total - last[1])

    def _rapl(self):
        energy, now = read_number(self.rapl), time.monotonic()
        last, self.last_energy = self.last_energy, (energy, now)
        if energy is None or last is None or last[0] is None or energy < last[0]:
            return None
        return (energy - last[0]) / 1e6 / (now - last[1])

    @staticmethod
    def _clock(cpus):
        """Mean clock in MHz of the given CPUs, or of all when cpus is None."""
        if cpus is None:
            paths = glob.glob("/sys/devices/system/cpu/cpu[0-9]*/cpufreq/scaling_cur_freq")
        else:
            paths = [f"/sys/devices/system/cpu/cpu{cpu}/cpufreq/scaling_cur_freq" for cpu in cpus]
        clocks = [clock for clock in map(read_number, paths) if clock]
        return statistics.mean(clocks) / 1000 if clocks else None

    @staticmethod
    def _battery_watts():
        """What the battery delivers; only meaningful when the machine runs on it."""
        for battery in glob.glob("/sys/class/power_supply/BAT*"):
            try:
                if Path(battery, "status").read_text().strip() != "Discharging":
                    continue
            except OSError:
                continue
            power = read_number(battery + "/power_now")
            if power is not None:
                return power / 1e6
            current = read_number(battery + "/current_now")
            voltage = read_number(battery + "/voltage_now")
            if current is not None and voltage is not None:
                return current * voltage / 1e12
        return None

    @staticmethod
    def _throttle_ms():
        """Time the cores spent throttled for temperature since boot (Intel only)."""
        times = [read_number(path) for path in glob.glob(
            "/sys/devices/system/cpu/cpu[0-9]*/thermal_throttle/core_throttle_total_time_ms")]
        times = [value for value in times if value is not None]
        return sum(times) if times else None

    def sample(self):
        volts = self._milli(self.board, "CPU Core Voltage")
        amps = self._milli(self.board, "CPU VRM Output Current")
        return {
            "tctl": self._milli(self.cpu, "Tctl") or self._milli(self.cpu, "Package id 0"),
            "tccd1": self._milli(self.cpu, "Tccd1"),
            "tccd2": self._milli(self.cpu, "Tccd2"),
            "water_in": self._milli(self.board, "Water In"),
            "water_out": self._milli(self.board, "Water Out"),
            "vrm_temp": self._milli(self.board, "CPU VRM Temperature"),
            "volts": volts,
            "amps": amps,
            "watts": volts * amps if volts is not None and amps is not None else None,
            "rapl_watts": self._rapl(),
            "ppt_watts": self._milli(self.graphics, "PPT") / 1000 if self._milli(self.graphics, "PPT") else None,
            "battery_watts": self._battery_watts(),
            "mhz": self._clock(None),
            "mhz_p": self._clock(self.p_cpus) if self.p_cpus else None,
            "mhz_e": self._clock(self.e_cpus) if self.e_cpus else None,
            "busy": self._busy(),
            "throttle_ms": self._throttle_ms(),
        }


def mlucas(build, iterations, lengths):
    binary = TOOLS / f"mlucas/obj_{build}/Mlucas"
    return lambda rundir: [
        (["bash", str(HERE / "mlucas-loop.sh"), str(binary), str(cpu), str(iterations),
          *[str(length) for length in lengths]], rundir / f"cpu{cpu}")
        for cpu in range(CPUS)
    ]


def mprime(simd, smallest, largest):
    def commands(rundir):
        wide = int(simd == "avx2")
        settings = [
            "V30OptionsConverted=1", "StressTester=1", "UsePrimenet=0",
            f"MinTortureFFT={smallest}", f"MaxTortureFFT={largest}", "TortureMem=0",
            "TortureTime=1", f"TortureThreads={CPUS}", "TortureHyperthreading=1",
            f"CpuSupportsAVX={wide}", f"CpuSupportsFMA3={wide}", "CpuSupportsFMA4=0",
            f"CpuSupportsAVX2={wide}", "CpuSupportsAVX512F=0",
        ]
        rundir.mkdir(parents=True, exist_ok=True)
        (rundir / "prime.txt").write_text("\n".join(settings) + "\n")
        (rundir / "local.txt").write_text("\n".join(["ErrorCheck=1", "SumInputsErrorCheck=1",
                                                     *settings]) + "\n")
        return [([str(TOOLS / "mprime/mprime"), "-t", f"-W{rundir}"], rundir)]
    return commands


def opendcdiag(rundir):
    binary = TOOLS / "opendcdiag/build/opendcdiag"
    return [([str(binary), "-T", "1h", "--strict-runtime", "-Y", "-o", "run.yaml"], rundir)]


def stress_ng(*arguments):
    binary = CACHE / "heat/tools/stress-ng/stress-ng"
    return lambda rundir: [([str(binary), *arguments, "--temp-path", str(rundir)], rundir)]


def ramspike(rundir):
    binary = HERE.parent / "ram-engine/target/release/ramspike"
    return [([str(binary), "--size-mib", "8192", "--secs", "3600"], rundir)]


def spin(rundir):
    """A plain busy loop per CPU: no engine, for machines where nothing else may be run."""
    return [([sys.executable, "-c", "while True: pass"], rundir) for _ in range(CPUS)]


N = str(CPUS)
LOADS = {
    "idle": lambda rundir: [],
    "spin": spin,
    # Prime95's "small FFTs" preset is the usual maximum-heat load, "smallest" stays in L2.
    "mprime-avx2-smallest": mprime("avx2", 4, 21),
    "mprime-avx2-small": mprime("avx2", 36, 248),
    "mprime-sse-small": mprime("sse", 36, 248),
    "mlucas-avx2-small": mlucas("avx2", 10000, [8, 16, 32]),
    "mlucas-avx2-medium": mlucas("avx2", 1000, [64, 128, 256]),
    "mlucas-sse2-small": mlucas("sse2", 10000, [8, 16, 32]),
    "opendcdiag": opendcdiag,
    "stress-ng-cpu": stress_ng("--cpu", N),
    "stress-ng-matrixprod": stress_ng("--cpu", N, "--cpu-method", "matrixprod"),
    "stress-ng-fft": stress_ng("--cpu", N, "--cpu-method", "fft"),
    "stress-ng-matrix": stress_ng("--matrix", N),
    "stress-ng-vecfp": stress_ng("--vecfp", N),
    "stress-ng-fma": stress_ng("--fma", N),
    "ramspike": ramspike,
}


def stop(processes):
    for process in processes:
        for sig in (signal.SIGCONT, signal.SIGKILL):
            try:
                os.killpg(process.pid, sig)
            except ProcessLookupError:
                pass
    for process in processes:
        process.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--loads", default=",".join(LOADS), help="comma-separated, in this order")
    parser.add_argument("--secs", type=int, default=60, help="duration of each load")
    parser.add_argument("--cool", type=int, default=30, help="idle time after each load")
    parser.add_argument("--interval", type=float, default=2.0,
                        help="seconds between samples; board sensors do not like fast polling")
    parser.add_argument("--out", default=str(CACHE / "heat"))
    args = parser.parse_args()
    names = args.loads.split(",")
    unknown = [name for name in names if name not in LOADS]
    if unknown:
        sys.exit(f"unknown load {unknown[0]}; known: {', '.join(LOADS)}")

    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    sensors = Sensors()
    sensors.sample()
    fields = Sensors.FIELDS
    summary = []
    with open(out / "samples.tsv", "a") as samples:
        if samples.tell() == 0:
            samples.write("\t".join(["time", "load", "phase", "second", *fields]) + "\n")

        def record(load, phase, started, keep):
            time.sleep(args.interval)
            sample = sensors.sample()
            second = time.monotonic() - started
            cells = ["" if sample[f] is None else f"{sample[f]:.3f}" for f in fields]
            samples.write("\t".join([time.strftime("%H:%M:%S"), load, phase, f"{second:.0f}",
                                     *cells]) + "\n")
            samples.flush()
            if keep is not None and second >= args.secs / 2:
                keep.append(sample)

        for name in names:
            rundir = out / "run" / name
            processes = []
            try:
                for argv, cwd in LOADS[name](rundir):
                    cwd.mkdir(parents=True, exist_ok=True)
                    log = open(cwd / "stdout.txt", "w")
                    processes.append(subprocess.Popen(
                        argv, cwd=cwd, stdout=log, stderr=subprocess.STDOUT,
                        stdin=subprocess.DEVNULL, start_new_session=True))
                started = time.monotonic()
                kept = []
                throttled_before = sensors.sample()["throttle_ms"]
                while time.monotonic() - started < args.secs:
                    record(name, "load", started, kept)
                died = sum(process.poll() is not None for process in processes)
            finally:
                stop(processes)
            row = {"load": name, "died": died, "of": len(processes)}
            for field in fields:
                values = [sample[field] for sample in kept if sample[field] is not None]
                row[field] = statistics.mean(values) if values else None
            row["tctl_max"] = max((s["tctl"] for s in kept if s["tctl"] is not None), default=None)
            # The counter is cumulative: what counts is how much it grew during the load,
            # per second and per CPU.
            throttled_after = sensors.sample()["throttle_ms"]
            row["throttled"] = None
            if throttled_before is not None and throttled_after is not None:
                row["throttled"] = (throttled_after - throttled_before) / 1000 / args.secs / CPUS
            summary.append(row)
            print(f"{name}: {row['watts'] or 0:.0f} W, Tctl {row['tctl'] or 0:.1f} C, "
                  f"{row['mhz'] or 0:.0f} MHz, busy {100 * (row['busy'] or 0):.0f} %"
                  + (f", {died} of {len(processes)} processes ended early" if died else ""),
                  flush=True)
            started = time.monotonic()
            while time.monotonic() - started < args.cool:
                record(name, "cool", started, None)

    def cell(value, digits=1):
        return "" if value is None else f"{value:.{digits}f}"

    header = ["load", "watts", "amps", "volts", "rapl_watts", "ppt_watts", "battery_watts", "tctl",
              "tctl_max", "water", "above_water", "mhz", "mhz_p", "mhz_e", "throttled_pct",
              "busy", "ended_early"]
    lines = ["\t".join(header)]
    for row in sorted(summary, key=lambda row: -(row["watts"] or row["ppt_watts"] or row["tctl"] or 0)):
        water = row["water_in"]
        if water is not None and row["water_out"] is not None:
            water = max(water, row["water_out"])
        above = row["tctl"] - water if water is not None and row["tctl"] is not None else None
        lines.append("\t".join([
            row["load"], cell(row["watts"]), cell(row["amps"]), cell(row["volts"], 3),
            cell(row["rapl_watts"]), cell(row["ppt_watts"]), cell(row["battery_watts"]), cell(row["tctl"]),
            cell(row["tctl_max"]), cell(water), cell(above), cell(row["mhz"], 0),
            cell(row["mhz_p"], 0), cell(row["mhz_e"], 0),
            cell(100 * row["throttled"] if row["throttled"] is not None else None, 0),
            cell(100 * row["busy"] if row["busy"] is not None else None, 0),
            f"{row['died']}/{row['of']}" if row["died"] else "",
        ]))
    (out / f"summary-{time.strftime('%H%M%S')}.tsv").write_text("\n".join(lines) + "\n")
    print()
    print("\n".join(lines))


if __name__ == "__main__":
    main()
