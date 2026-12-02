#!/usr/bin/env python3
# Spike tool, not part of the application. GPL-3.0-or-later.
"""Summarise the results of inject.py: outcomes, detection delay and how failures were reported.

Usage: summary.py [results.tsv]   (default: ~/.cache/gst-spike/fault-injection/results.tsv)
"""

import csv
import os
import re
import statistics
import sys
from collections import Counter, defaultdict
from pathlib import Path

ENGINE_CODE = ("Mlucas", "mprime", "opendcdiag")
OUTCOMES = ("detected", "crash", "masked", "error")
MODES = ("control", "simd", "mem", "gpr")


def how(detail: str) -> str:
    """The way a failure was reported, reduced to a category."""
    for pattern, label in (
        (r"^round-off at FFT", "Mlucas: fewer radix sets accepted (round-off)"),
        (r"^residue mismatch", "Mlucas: residue differs from the reference"),
        (r"TORTURE TEST FAILED|FATAL ERROR|Hardware failure|ILLEGAL SUMOUT|SUM\(INPUTS\)", "mprime: torture test error line"),
        (r"^test (\S+) failed", "OpenDCDiag: test failed"),
        (r"killed by signal (\d+)", "killed by signal"),
        (r"did not finish|timed out", "hang"),
    ):
        match = re.search(pattern, detail)
        if match:
            if label == "killed by signal":
                return f"killed by signal {match.group(1)}"
            if label == "OpenDCDiag: test failed":
                return f"OpenDCDiag: test {match.group(1)} failed"
            return label
    return detail.split(";")[0][:60]


def main() -> None:
    cache = Path(os.environ.get("XDG_CACHE_HOME", Path.home() / ".cache")) / "gst-spike"
    path = Path(sys.argv[1]) if len(sys.argv) > 1 else cache / "fault-injection" / "results.tsv"
    with path.open(newline="") as handle:
        rows = list(csv.DictReader(handle, delimiter="\t", quoting=csv.QUOTE_NONE))
    engines = list(dict.fromkeys(row["engine"] for row in rows))

    print(f"{'engine':<13}{'mode':<9}{'trials':>6}  " + "".join(f"{name:>9}" for name in OUTCOMES)
          + "   delay of detection, s (median / max)")
    for engine in engines:
        for mode in MODES:
            group = [row for row in rows if row["engine"] == engine and row["mode"] == mode]
            if not group:
                continue
            counts = Counter(row["outcome"] for row in group)
            delays = [float(row["latency"]) for row in group if row["outcome"] == "detected" and row["latency"]]
            delay = f"{statistics.median(delays):.1f} / {max(delays):.1f}" if delays else "-"
            print(f"{engine:<13}{mode:<9}{len(group):>6}  " + "".join(f"{counts.get(name, 0):>9}" for name in OUTCOMES)
                  + f"   {delay}")

    print("\nSIMD flips by where the thread was executing (in engine code or elsewhere):")
    for engine in engines:
        by_place: dict[str, Counter] = defaultdict(Counter)
        for row in rows:
            if row["engine"] == engine and row["mode"] == "simd" and "; in " in row["target"]:
                place = row["target"].rsplit("; in ", 1)[1]
                by_place["engine code" if place in ENGINE_CODE else "elsewhere"][row["outcome"]] += 1
        for place, counts in sorted(by_place.items()):
            total = sum(counts.values())
            noticed = counts["detected"] + counts["crash"]
            print(f"  {engine:<13}{place:<12} {noticed:>3} of {total:<3} noticed ({100 * noticed / total:.0f} %)")

    print("\nHow failures were reported:")
    for engine in engines:
        reports = Counter(how(row["detail"]) for row in rows
                          if row["engine"] == engine and row["outcome"] in ("detected", "crash", "error"))
        for label, count in reports.most_common():
            print(f"  {engine:<13}{count:>4}  {label}")

    false_alarms = [row for row in rows if row["mode"] == "control" and row["outcome"] != "masked"]
    print(f"\nControl trials that were not clean: {len(false_alarms)}")
    for row in false_alarms:
        print(f"  {row['engine']} trial {row['trial']}: {row['outcome']}: {row['detail'][:100]}")


if __name__ == "__main__":
    main()
