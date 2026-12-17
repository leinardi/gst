#!/usr/bin/env python3
#
# Copyright 2026 Roberto Leinardi.
#
# This program is free software: you can redistribute it and/or modify
# it under the terms of the GNU General Public License as published by
# the Free Software Foundation, either version 3 of the License, or
# (at your option) any later version.
#
# This program is distributed in the hope that it will be useful,
# but WITHOUT ANY WARRANTY; without even the implied warranty of
# MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
# GNU General Public License for more details.
#
# You should have received a copy of the GNU General Public License
# along with this program.  If not, see <https://www.gnu.org/licenses/>.
#
# Copied from spikes/cpu-fault-injection/inject.py (spike 1c, as spike 5 ran it), with three
# changes: trials go through engine-harness.sh, the adapter to `cautes harness trial`; `hang` and
# `disagree` are outcomes of their own instead of `error`; and the Flatpak's Mlucas programs
# count as engines.
"""Fault injection for the CPU engines: does an engine notice one flipped bit?

Starts an engine through engine-harness.sh (one trial of `cautes harness trial`), waits a random time,
stops the busiest engine thread with ptrace, flips ONE bit in one of its registers, lets it
continue, and records what the engine does:

  detected  the engine reported a wrong result
  crash     the engine died from a signal (also a detection, by another path)
  masked    the engine finished without complaint: the bit did not matter, or was missed
  hang      the supervisor and the reference classifier both found a hang
  disagree  the supervisor's outcome and the reference classifier's differ: look at these
  error     the run could not be judged (missing output): look at these by hand

Modes: simd (a bit in XMM0-15, or YMM when the thread uses AVX: wrong data, as from a faulty
computation; many of these registers hold nothing that is still needed), mem (a bit in a
non-zero 8-byte word of the engine's writable memory: wrong data that is certainly stored),
gpr (a bit in a general-purpose register: mostly wrong pointers and counters), control (stop
and continue without changing anything: must never be detected).

This proves the reporting path of each engine and of our parsing. It does not measure how
likely a marginal CPU is to produce an error under that engine's load.

Needs no root: the engine is a descendant of this process, which is what the default ptrace
policy (kernel.yama.ptrace_scope = 1) allows. x86-64 only.
"""

import argparse
import concurrent.futures
import ctypes
import os
import random
import signal
import subprocess
import sys
import threading
import time
from pathlib import Path

PTRACE_DETACH = 17
PTRACE_GETREGSET = 0x4204
PTRACE_SETREGSET = 0x4205
PTRACE_SEIZE = 0x4206
PTRACE_INTERRUPT = 0x4207
NT_PRSTATUS = 1
NT_X86_XSTATE = 0x202
WALL = 0x40000000

XMM_OFFSET = 160  # XMM0-15 in the legacy FXSAVE area, 16 bytes each
XSTATE_BV_OFFSET = 512  # which state components the buffer carries
YMM_HI_OFFSET = 576  # upper halves of YMM0-15 in the standard XSAVE layout
XSTATE_SSE = 1 << 1
XSTATE_AVX = 1 << 2

# user_regs_struct: index of the 64-bit general-purpose registers
GPR = {"r15": 0, "r14": 1, "r13": 2, "r12": 3, "rbp": 4, "rbx": 5, "r11": 6, "r10": 7, "r9": 8,
       "r8": 9, "rax": 10, "rcx": 11, "rdx": 12, "rsi": 13, "rdi": 14, "rsp": 19}
RIP_INDEX = 16

ENGINE_EXES = {"Mlucas", "mprime", "opendcdiag", "mlucas-sse2", "mlucas-avx2", "mlucas-avx512"}
PRINT_LOCK = threading.Lock()


class Iovec(ctypes.Structure):
    _fields_ = [("base", ctypes.c_void_p), ("len", ctypes.c_size_t)]


libc = ctypes.CDLL(None, use_errno=True)
libc.ptrace.argtypes = [ctypes.c_long, ctypes.c_long, ctypes.c_void_p, ctypes.c_void_p]
libc.ptrace.restype = ctypes.c_long


class InjectError(Exception):
    pass


def ptrace(request: int, tid: int, addr: int = 0, data: int | ctypes.c_void_p = 0) -> None:
    ctypes.set_errno(0)
    if libc.ptrace(request, tid, addr, data) == -1:
        raise InjectError(f"ptrace {request:#x} on {tid}: {os.strerror(ctypes.get_errno())}")


def regset(request: int, tid: int, note: int, buffer: ctypes.Array) -> int:
    iov = Iovec(ctypes.cast(buffer, ctypes.c_void_p), ctypes.sizeof(buffer))
    ptrace(request, tid, note, ctypes.cast(ctypes.byref(iov), ctypes.c_void_p))
    return iov.len


def mapping_of(pid: int, address: int) -> str:
    """Name of the mapping an address belongs to: the binary, a library, [heap], or anon."""
    try:
        for line in Path(f"/proc/{pid}/maps").read_text().splitlines():
            parts = line.split()
            low, high = (int(value, 16) for value in parts[0].split("-"))
            if low <= address < high:
                return os.path.basename(parts[5]) if len(parts) > 5 else "anon"
    except (OSError, ValueError):
        pass
    return "?"


def double_part(bit: int) -> str:
    return "sign" if bit == 63 else "exponent" if bit >= 52 else "mantissa"


def flip_memory(pid: int, rng: random.Random) -> str:
    """Flip one bit in a random non-zero 8-byte word of the private writable memory."""
    regions = []
    for line in Path(f"/proc/{pid}/maps").read_text().splitlines():
        parts = line.split()
        name = parts[5] if len(parts) > 5 else ""
        if parts[1].startswith("rw") and parts[1][3] == "p" and name in ("", "[heap]"):
            low, high = (int(value, 16) for value in parts[0].split("-"))
            regions.append((low, high, name or "anon"))
    if not regions:
        raise InjectError("no writable memory found")
    fd = os.open(f"/proc/{pid}/mem", os.O_RDWR)
    try:
        for _ in range(4000):  # most of the address space is untouched and reads as zero
            low, high, name = rng.choices(regions, weights=[r[1] - r[0] for r in regions])[0]
            address = low + rng.randrange((high - low) // 8) * 8
            try:
                word = os.pread(fd, 8, address)
            except OSError:
                continue
            if len(word) != 8 or word == bytes(8):
                continue
            bit = rng.randrange(64)
            changed = (int.from_bytes(word, "little") ^ (1 << bit)).to_bytes(8, "little")
            os.pwrite(fd, changed, address)
            if os.pread(fd, 8, address) != changed:
                raise InjectError("the memory word did not take the new value")
            return f"mem {name} {address:#x} bit {bit} ({double_part(bit)} if a double): {word.hex()} -> {changed.hex()}"
    finally:
        os.close(fd)
    raise InjectError("found no non-zero memory word")


def flip(pid: int, tid: int, mode: str, rng: random.Random) -> str:
    """Stop one thread, flip one bit (or none for control), let it continue. Returns a description."""
    ptrace(PTRACE_SEIZE, tid)
    try:
        ptrace(PTRACE_INTERRUPT, tid)
        _, status = os.waitpid(tid, WALL)
        if not os.WIFSTOPPED(status):
            raise InjectError(f"thread {tid} ended before it could be stopped")

        regs = (ctypes.c_uint64 * 27)()
        regset(PTRACE_GETREGSET, tid, NT_PRSTATUS, regs)
        where = f"in {mapping_of(pid, regs[RIP_INDEX])}"
        if mode == "control":
            return f"nothing changed; {where}"
        if mode == "mem":
            return f"{flip_memory(pid, rng)}; {where}"

        if mode == "gpr":
            name = rng.choice(sorted(GPR))
            bit = rng.randrange(64)
            before = regs[GPR[name]]
            regs[GPR[name]] = before ^ (1 << bit)
            regset(PTRACE_SETREGSET, tid, NT_PRSTATUS, regs)
            check = (ctypes.c_uint64 * 27)()
            regset(PTRACE_GETREGSET, tid, NT_PRSTATUS, check)
            if check[GPR[name]] != before ^ (1 << bit):
                raise InjectError(f"{name} did not take the new value")
            return f"{name} bit {bit}: {before:#018x} -> {before ^ (1 << bit):#018x}; {where}"

        xstate = (ctypes.c_uint8 * 16384)()
        length = regset(PTRACE_GETREGSET, tid, NT_X86_XSTATE, xstate)
        if length < YMM_HI_OFFSET + 256:
            raise InjectError(f"unexpected XSAVE area size {length}")
        components = int.from_bytes(bytes(xstate[XSTATE_BV_OFFSET:XSTATE_BV_OFFSET + 8]), "little")
        reg = rng.randrange(16)
        # Upper YMM halves only when the thread has live AVX state; otherwise they are zero.
        bit = rng.randrange(256 if components & XSTATE_AVX else 128)
        base = (XMM_OFFSET if bit < 128 else YMM_HI_OFFSET) + 16 * reg
        byte = base + (bit % 128) // 8
        before = bytes(xstate[base:base + 16])
        xstate[byte] ^= 1 << (bit % 8)
        components |= XSTATE_SSE if bit < 128 else XSTATE_AVX
        xstate[XSTATE_BV_OFFSET:XSTATE_BV_OFFSET + 8] = list(components.to_bytes(8, "little"))
        sized = (ctypes.c_uint8 * length).from_buffer(xstate)
        regset(PTRACE_SETREGSET, tid, NT_X86_XSTATE, sized)
        check = (ctypes.c_uint8 * 16384)()
        regset(PTRACE_GETREGSET, tid, NT_X86_XSTATE, check)
        after = bytes(check[base:base + 16])
        if after == before or after != bytes(xstate[base:base + 16]):
            raise InjectError("the SIMD register did not take the new value")
        # Bit 0-63 and 64-127 are the two doubles of an XMM register, 128-255 those of the YMM half.
        lane, lane_bit = divmod(bit, 64)
        return (f"{'ymm' if bit >= 128 else 'xmm'}{reg} bit {bit} (double {lane}, {double_part(lane_bit)} bit {lane_bit}): "
                f"{before.hex()} -> {after.hex()}; {where}")
    finally:
        try:
            ptrace(PTRACE_DETACH, tid)
        except InjectError:
            pass


def descendants(pid: int) -> list[int]:
    found, queue = [], [pid]
    while queue:
        current = queue.pop()
        try:
            for task in os.listdir(f"/proc/{current}/task"):
                queue.extend(int(child) for child in Path(f"/proc/{current}/task/{task}/children").read_text().split())
        except OSError:
            continue
        found.append(current)
    return found


def cpu_ticks(pid: int, tid: int) -> tuple[int, bool] | None:
    """CPU time used by a thread, and whether it is on a CPU right now."""
    try:
        fields = Path(f"/proc/{pid}/task/{tid}/stat").read_text().rsplit(")", 1)[1].split()
        return int(fields[11]) + int(fields[12]), fields[0] == "R"  # utime + stime, state
    except (OSError, IndexError, ValueError):
        return None


def busiest_engine_thread(root: int) -> tuple[int, int, str] | None:
    """The engine thread that used the most CPU time during a short sample and is running now.

    A thread that waits (Mlucas hands work back and forth between two threads) holds nothing in
    its SIMD registers that is still needed, so a flip there says nothing about the engine.
    """
    def sample() -> dict[tuple[int, int], tuple[int, bool]]:
        ticks = {}
        for pid in descendants(root):
            try:
                # By executable, not by name: OpenDCDiag renames the threads of its test processes.
                if os.path.basename(os.readlink(f"/proc/{pid}/exe")) not in ENGINE_EXES:
                    continue
                for task in os.listdir(f"/proc/{pid}/task"):
                    value = cpu_ticks(pid, int(task))
                    if value is not None:
                        ticks[(pid, int(task))] = value
            except OSError:
                continue
        return ticks

    first = sample()
    time.sleep(0.15)
    second = sample()
    # Threads younger than the sample (OpenDCDiag starts a process per test run) count as zero.
    best = max(((second[key][0] - first.get(key, second[key])[0], key) for key in second if second[key][1]),
               default=None)
    if best is None:
        time.sleep(0.005)
        return None
    pid, tid = best[1]
    try:
        return pid, tid, os.path.basename(os.readlink(f"/proc/{pid}/exe"))
    except OSError:
        return None


def run_trial(index: int, args: argparse.Namespace, cpu: int, seed: int) -> dict[str, str]:
    rng = random.Random(seed)
    delay = rng.uniform(args.window[0], args.window[1])
    rundir = args.out / args.engine / args.mode / f"trial{index:03d}"
    env = dict(os.environ, PULSE="0")
    started = time.monotonic()
    process = subprocess.Popen(
        ["bash", str(args.engine_sh), args.engine, str(cpu), str(args.dwell), str(rundir), str(args.tools)],
        stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, env=env, start_new_session=True)
    row = {"trial": str(index), "engine": args.engine, "mode": args.mode, "cpu": str(cpu), "seed": str(seed),
           "inject_at": f"{delay:.1f}", "target": "", "outcome": "error", "latency": "", "detail": ""}
    injected_at = None
    try:
        time.sleep(delay)
        deadline = time.monotonic() + 15
        while injected_at is None and time.monotonic() < deadline and process.poll() is None:
            target = busiest_engine_thread(process.pid)
            if target is None:
                continue  # between two engine processes
            try:
                row["target"] = f"{target[2]}: {flip(target[0], target[1], args.mode, rng)}"
                injected_at = time.monotonic()
            except (InjectError, ChildProcessError, ProcessLookupError):
                continue  # the thread went away; pick another
        if injected_at is None:
            row["detail"] = "no injection: found no running engine thread"
        try:
            output, _ = process.communicate(timeout=args.dwell + 120)
        except subprocess.TimeoutExpired:
            row["detail"] = "the engine runner did not finish (hang)"
            return row
        finished = time.monotonic()
        line = next((text for text in reversed(output.splitlines()) if text.startswith("RESULT\t")), None)
        if line is None:
            row["detail"] = "no RESULT line"
            return row
        _, status, _, detail = (line.split("\t") + ["", "", ""])[:4]
        row["detail"] = detail
        if injected_at is None:
            row["detail"] = f"no injection; engine said {status}: {detail}"
        elif status == "pass":
            row["outcome"] = "masked"
        elif status in ("fail", "crash"):
            row["outcome"] = "detected" if status == "fail" else "crash"
            row["latency"] = f"{finished - injected_at:.1f}"
        elif status in ("hang", "disagree"):
            row["outcome"] = status
        return row
    finally:
        if process.poll() is None:
            try:
                os.killpg(process.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            process.wait()
        row["wall"] = f"{time.monotonic() - started:.0f}"


def parse_cpus(text: str) -> list[int]:
    cpus = []
    for part in text.split(","):
        low, _, high = part.partition("-")
        cpus.extend(range(int(low), int(high or low) + 1))
    return cpus


def main() -> None:
    here = Path(__file__).resolve().parent
    cache = Path(os.environ.get("XDG_CACHE_HOME", Path.home() / ".cache")) / "cautes-campaign"
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--engine", required=True, help="an engine name of engine.sh, for example mlucas-avx2")
    parser.add_argument("--mode", choices=("simd", "mem", "gpr", "control"), default="simd")
    parser.add_argument("--trials", type=int, default=20)
    parser.add_argument("--cpus", type=parse_cpus, default=[0], help="logical CPUs to use, one trial each (0-7 or 0,2,4)")
    parser.add_argument("--dwell", type=int, default=20, help="seconds the engine runs if it finds nothing")
    parser.add_argument("--window", type=lambda text: tuple(float(v) for v in text.split(":")), default=(2.0, 8.0),
                        help="inject at a random time in this range of seconds after the start (default 2:8)")
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--tools", type=Path, default=Path("-"), help="unused by engine-harness.sh")
    parser.add_argument("--out", type=Path, default=cache / "fault-injection")
    parser.add_argument("--engine-sh", type=Path, default=here / "engine-harness.sh")
    parser.add_argument("--exe", action="append", default=[],
                        help="another executable name to treat as the engine (repeatable)")
    args = parser.parse_args()
    ENGINE_EXES.update(args.exe)
    if not args.engine_sh.is_file():
        sys.exit(f"inject.py: {args.engine_sh} is missing")

    args.out.mkdir(parents=True, exist_ok=True)
    results = args.out / "results.tsv"
    columns = ["trial", "engine", "mode", "cpu", "seed", "inject_at", "outcome", "latency", "wall", "target", "detail"]
    if not results.exists():
        results.write_text("\t".join(columns) + "\n")

    free = list(args.cpus)
    counts: dict[str, int] = {}

    def job(index: int) -> None:
        with PRINT_LOCK:
            cpu = free.pop()
        try:
            row = run_trial(index, args, cpu, args.seed * 100003 + index)
        finally:
            with PRINT_LOCK:
                free.append(cpu)
        with PRINT_LOCK:
            counts[row["outcome"]] = counts.get(row["outcome"], 0) + 1
            with results.open("a") as handle:
                handle.write("\t".join(row.get(column, "") for column in columns) + "\n")
            latency = f" after {row['latency']} s" if row["latency"] else ""
            target = row["target"].split(": ", 1)[-1]
            target = target.split(":")[0].split(";")[0] + " " + target.rsplit("; ", 1)[-1] if ";" in target else target
            print(f"  {index:3d} {row['outcome']:<8}{latency:<14} {target[:62]:<62} | {row['detail'][:80]}", flush=True)

    print(f"{args.engine}, {args.mode}: {args.trials} trials on CPUs {','.join(map(str, args.cpus))}")
    with concurrent.futures.ThreadPoolExecutor(max_workers=len(args.cpus)) as pool:
        for future in [pool.submit(job, index) for index in range(args.trials)]:
            future.result()
    print("  -> " + ", ".join(f"{name} {count}" for name, count in sorted(counts.items())))


if __name__ == "__main__":
    main()
