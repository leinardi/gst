#!/usr/bin/env python3
"""Fault injection for the memory engine prototype.

Starts ramspike, changes bits in the memory under test from outside through /proc/PID/mem, and
checks that the engine reports each change with the right address and bit.

Two fault models:

  transient  one bit of one word is flipped once. The engine can only notice while the word
             holds a value that is still going to be verified; a flip that lands after the
             verification is overwritten by the next write. So the detection rate is well below
             100 % by construction, and what matters is that every reported error is one of
             the flips.
  stuck      one bit of one word is forced to 0 or to 1 every few milliseconds, like a cell
             that cannot hold the other value. The engine must notice as soon as a test
             expects the other value there; the time until it does is the result.

The engine is stopped (SIGSTOP) while a word is changed, so a change never races a write of
the engine. Writing another process's memory needs it to be a child of this one (the default
kernel.yama.ptrace_scope = 1 allows that) and does not need root.
"""

import argparse
import contextlib
import json
import os
import random
import signal
import statistics
import subprocess
import sys
import threading
import time
from collections import Counter, defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
WORD = 8


class Engine:
    """A running ramspike and the events it has printed so far."""

    def __init__(self, command):
        self.process = subprocess.Popen(command, stdout=subprocess.PIPE, text=True)
        self.lock = threading.Lock()
        self.ready = threading.Event()
        self.start = None
        self.end = None
        self.zero = None
        self.errors = []
        self.finished = {}  # thread -> name of the last test it completed
        self.completed = Counter()  # thread -> number of tests it completed
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        for line in self.process.stdout:
            try:
                event = json.loads(line)
            except ValueError:
                continue
            with self.lock:
                kind = event.get("event")
                if kind == "start":
                    self.start = event
                    self.zero = time.monotonic()
                    self.ready.set()
                elif kind == "error":
                    self.errors.append(event)
                elif kind == "test":
                    self.finished[event["thread"]] = event["test"]
                    self.completed[event["thread"]] += 1
                elif kind == "end":
                    self.end = event
        self.ready.set()

    def now(self):
        """Seconds on the engine's clock, give or take the time its first line took to arrive."""
        return time.monotonic() - self.zero

    def current_test(self, thread):
        tests = self.start["tests"]
        with self.lock:
            last = self.finished.get(thread)
        return tests[0] if last is None else tests[(tests.index(last) + 1) % len(tests)]

    def tests_done(self):
        """How many tests the slowest thread has completed."""
        with self.lock:
            return min(self.completed[thread] for thread in range(self.start["threads"]))

    def errors_at(self, addresses, mask, since):
        with self.lock:
            return [
                error for error in self.errors
                if int(error["address"], 16) in addresses
                and int(error["xor"], 16) == mask and error["secs"] >= since
            ]


@contextlib.contextmanager
def paused(pid):
    """Every thread of the process is stopped inside the block."""
    os.kill(pid, signal.SIGSTOP)
    try:
        deadline = time.monotonic() + 5
        while True:
            states = []
            for task in os.listdir(f"/proc/{pid}/task"):
                try:
                    stat = Path(f"/proc/{pid}/task/{task}/stat").read_text()
                except OSError:
                    continue
                states.append(stat.rsplit(")", 1)[1].split()[0])
            if states and all(state in "Tt" for state in states):
                break
            if time.monotonic() > deadline:
                raise RuntimeError(f"process {pid} did not stop: {states}")
            time.sleep(0.0002)
        yield
    finally:
        os.kill(pid, signal.SIGCONT)


class Memory:
    def __init__(self, engine):
        self.pid = engine.process.pid
        self.fd = os.open(f"/proc/{self.pid}/mem", os.O_RDWR)
        self.start = int(engine.start["region_start"], 16)
        self.threads = engine.start["threads"]
        self.chunk = engine.start["bytes"] // self.threads  # bytes per thread

    def read(self, address):
        return int.from_bytes(os.pread(self.fd, WORD, address), "little")

    def write(self, address, value):
        os.pwrite(self.fd, value.to_bytes(WORD, "little"), address)

    def pick(self, rng):
        """A random word: (address, thread, addresses where an error may be reported)."""
        thread = rng.randrange(self.threads)
        words = self.chunk // WORD
        index = rng.randrange(words)
        base = self.start + thread * self.chunk
        address = base + index * WORD
        # The copy test finds a wrong source word at the destination, half a chunk away.
        half = words // 2
        partner = base + ((index + half) % (2 * half)) * WORD
        return address, thread, {address, partner}


def transient(engine, memory, rng):
    address, thread, places = memory.pick(rng)
    bit = rng.randrange(64)
    with paused(memory.pid):
        at = engine.now()
        test = engine.current_test(thread)
        memory.write(address, memory.read(address) ^ (1 << bit))
    return {"mode": "transient", "at": at, "thread": thread, "test": test, "address": address,
            "bit": bit, "forced": "", "writes": 1, "places": places}


def stuck(engine, memory, rng, period, timeout):
    address, thread, places = memory.pick(rng)
    bit = rng.randrange(64)
    value = rng.randrange(2)
    mask = 1 << bit
    with paused(memory.pid):
        at = engine.now()
        test = engine.current_test(thread)
    writes = 0
    while engine.now() - at < timeout and engine.process.poll() is None:
        with paused(memory.pid):
            word = memory.read(address)
            forced = word | mask if value else word & ~mask
            if forced != word:
                memory.write(address, forced)
                writes += 1
        if engine.errors_at(places, mask, at - 0.05):
            break
        time.sleep(period)
    return {"mode": "stuck", "at": at, "thread": thread, "test": test, "address": address,
            "bit": bit, "forced": value, "writes": writes, "places": places}


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--mode", choices=["transient", "stuck"], default="transient")
    parser.add_argument("--trials", type=int, default=200)
    parser.add_argument("--backend", choices=["own", "crate"], default="own")
    parser.add_argument("--size-mib", type=int, default=2048)
    parser.add_argument("--threads", type=int, default=8)
    parser.add_argument("--tests", help="comma-separated tests of the own backend (default: all)")
    parser.add_argument("--hold-secs", type=int, default=2)
    parser.add_argument("--interval", type=float, default=0.25,
                        help="seconds between transient flips")
    parser.add_argument("--period", type=float, default=0.01,
                        help="seconds between two forcings of a stuck bit")
    parser.add_argument("--timeout", type=float, default=60,
                        help="seconds to wait for a stuck bit to be reported")
    parser.add_argument("--settle", type=float, default=0,
                        help="seconds to wait after the last trial (default: two rounds)")
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--binary", default=str(HERE / "target/release/ramspike"))
    parser.add_argument("--out", help="append one line per trial to this TSV file")
    args = parser.parse_args()

    command = [args.binary, "--size-mib", str(args.size_mib), "--threads", str(args.threads),
               "--secs", "86400", "--backend", args.backend, "--hold-secs", str(args.hold_secs),
               "--seed", str(args.seed), "--no-lock", "--max-errors", "1000000",
               "--error-details", "1000000"]
    if args.tests:
        command += ["--tests", args.tests]
    engine = Engine(command)
    engine.ready.wait(30)
    if engine.start is None:
        sys.exit("the engine did not start")
    memory = Memory(engine)
    rng = random.Random(args.seed)
    tests = engine.start["tests"]

    # Let every thread finish its first test, so that all the memory has been written once,
    # and measure how long a round of all tests takes.
    while engine.tests_done() < 1 and engine.process.poll() is None:
        time.sleep(0.05)
    round_started = engine.now()
    while engine.tests_done() < 1 + len(tests) and engine.process.poll() is None:
        time.sleep(0.05)
    round_secs = engine.now() - round_started
    print(f"{args.backend} backend, {args.threads} threads, {args.size_mib} MiB, "
          f"one round of {len(tests)} tests takes {round_secs:.1f} s", flush=True)

    trials = []
    for number in range(args.trials):
        if engine.process.poll() is not None:
            break
        if args.mode == "transient":
            trials.append(transient(engine, memory, rng))
            time.sleep(args.interval)
        else:
            trials.append(stuck(engine, memory, rng, args.period, args.timeout))
        if (number + 1) % 50 == 0:
            print(f"  {number + 1} of {args.trials} trials", flush=True)
    time.sleep(args.settle or 2 * round_secs + 1)
    if engine.process.poll() is None:
        engine.process.send_signal(signal.SIGINT)
    status = engine.process.wait(300)
    time.sleep(0.3)

    # Attribute every reported error to a trial.
    explained = set()
    for trial in trials:
        mask = 1 << trial["bit"]
        hits = []
        for index, error in enumerate(engine.errors):
            if (int(error["address"], 16) in trial["places"] and int(error["xor"], 16) == mask
                    and error["secs"] >= trial["at"] - 0.05):
                hits.append(error)
                explained.add(index)
        trial["hits"] = hits
        trial["delay"] = hits[0]["secs"] - trial["at"] if hits else None
    unexplained = [error for index, error in enumerate(engine.errors) if index not in explained]

    if args.out:
        with open(args.out, "a") as out:
            if out.tell() == 0:
                out.write("backend\tmode\tseed\ttrial\tat\tthread\ttest_at_injection\taddress\t"
                          "bit\tforced\twrites\toutcome\tdelay\treported_by\treread\treports\n")
            for number, trial in enumerate(trials):
                hits = trial["hits"]
                row = [args.backend, trial["mode"], args.seed, number, f"{trial['at']:.3f}",
                       trial["thread"], trial["test"], hex(trial["address"]), trial["bit"],
                       trial["forced"], trial["writes"], "detected" if hits else "not reported",
                       f"{trial['delay']:.3f}" if hits else "", hits[0]["test"] if hits else "",
                       hits[0]["reread"] if hits else "", len(hits)]
                out.write("\t".join(str(cell) for cell in row) + "\n")

    detected = [trial for trial in trials if trial["hits"]]
    print(f"\n{args.mode}: {len(detected)} of {len(trials)} detected "
          f"({100 * len(detected) / max(1, len(trials)):.0f} %)")
    delays = sorted(trial["delay"] for trial in detected)
    if delays:
        print(f"delay until reported: median {statistics.median(delays):.2f} s, "
              f"90 % within {delays[int(0.9 * (len(delays) - 1))]:.2f} s, "
              f"longest {delays[-1]:.2f} s")
    by_test = defaultdict(lambda: [0, 0])
    for trial in trials:
        by_test[trial["test"]][0] += 1
        by_test[trial["test"]][1] += bool(trial["hits"])
    print("by the test that was running when the fault appeared:")
    for test in tests:
        total, found = by_test[test]
        if total:
            print(f"  {test:<20} {found:>4} of {total:<4} ({100 * found / total:.0f} %)")
    reporters = Counter(trial["hits"][0]["test"] for trial in detected)
    print("reported by:", ", ".join(f"{name} {count}" for name, count in reporters.most_common()))
    if args.mode == "stuck":
        silent = [trial for trial in trials if not trial["hits"]]
        never = sum(trial["writes"] == 0 for trial in silent)
        print(f"not reported within {args.timeout:.0f} s: {len(silent)} "
              f"(the forcing never changed the word in {never} of them)")
    end = engine.end or {}
    print(f"errors reported by the engine: {end.get('errors')} "
          f"(with details: {len(engine.errors)}), not explained by a trial: {len(unexplained)}")
    for error in unexplained[:10]:
        print("  unexplained:", json.dumps(error))
    print(f"engine result: {end.get('result')}, exit status {status}")
    expected_status = 1 if engine.errors else 0
    consistent = (not unexplained and status == expected_status
                  and end.get("errors") == len(engine.errors))
    print("VERDICT:", "consistent" if consistent else "INCONSISTENT")
    sys.exit(0 if consistent else 1)


if __name__ == "__main__":
    main()
