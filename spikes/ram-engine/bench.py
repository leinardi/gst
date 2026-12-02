#!/usr/bin/env python3
"""Runs ramspike and prints how long each test took and how much memory traffic it caused.

Usage: bench.py [--log FILE] [ramspike options]
"""

import json
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent


def main():
    args = sys.argv[1:]
    log = None
    if args[:1] == ["--log"]:
        log = open(args[1], "w")
        args = args[2:]
    process = subprocess.Popen([str(HERE / "target/release/ramspike"), *args],
                               stdout=subprocess.PIPE, text=True)
    start = end = None
    tests = defaultdict(lambda: {"from": float("inf"), "to": 0.0, "gib": 0.0})
    peak = {"swap_kb": 0, "pressure": 0.0, "huge_pages_kb": 0, "available_kb": None}
    for line in process.stdout:
        if log:
            log.write(line)
        event = json.loads(line)
        kind = event["event"]
        if kind == "start":
            start = event
        elif kind == "end":
            end = event
        elif kind == "test" and event["round"] == 0:
            test = tests[event["test"]]
            test["from"] = min(test["from"], event["secs"] - event["took"])
            test["to"] = max(test["to"], event["secs"])
            test["gib"] += event["gib"]
        elif kind == "progress":
            peak["swap_kb"] = max(peak["swap_kb"], event["swap_kb"])
            peak["pressure"] = max(peak["pressure"], event["pressure"])
            peak["huge_pages_kb"] = max(peak["huge_pages_kb"], event["huge_pages_kb"])
            low = peak["available_kb"]
            peak["available_kb"] = event["available_kb"] if low is None else min(low, event["available_kb"])
    status = process.wait()
    if start is None or end is None:
        sys.exit(f"ramspike ended with status {status} before reporting")

    gib = start["bytes"] / 2**30
    print(f"{start['backend']} backend, {gib:.1f} GiB ({100 * start['coverage']:.0f} % of RAM), "
          f"{start['threads']} threads, locked: {start['locked']}")
    own = start["backend"] == "own"
    print(f"{'test':<20} {'seconds':>8} {'passes':>7} {'GiB/s':>7}")
    for name in start["tests"]:
        if name not in tests:
            continue
        test = tests[name]
        seconds = test["to"] - test["from"]
        # The crate does not say how often a test reads and writes the memory.
        passes = f"{test['gib'] / gib:7.1f}" if own else "      ?"
        rate = f"{test['gib'] / seconds:7.1f}" if own and seconds > 0 else "      ?"
        print(f"{name:<20} {seconds:8.2f} {passes} {rate}")
    # Threads do not move from one test to the next at the same moment, so the times above
    # overlap and add up to more than the round.
    if tests:
        total = max(test["to"] for test in tests.values()) - min(test["from"] for test in tests.values())
        print(f"{'first round':<20} {total:8.2f}")
    else:
        print("no test finished")
    print(f"result {end['result']} ({end['reason']}), {end['errors']} errors, {end['secs']} s, "
          f"{end['gib']:.0f} GiB moved, exit status {status}")
    print(f"huge pages {peak['huge_pages_kb'] / 2**20:.1f} GiB, most swap {peak['swap_kb']} kB, "
          f"highest pressure {peak['pressure']}, least MemAvailable "
          f"{(peak['available_kb'] or 0) / 2**20:.1f} GiB")


if __name__ == "__main__":
    main()
