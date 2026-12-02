#!/usr/bin/env python3
# Spike tool, not part of the application. GPL-3.0-or-later.
"""Puts the results of probe.py side by side.

Usage: compare.py [--diff] [--values] result.json...
  --diff    only the rows where the results differ
  --values  also print the first value each result read
"""

import json
import sys


def cell(entry):
    if entry is None:
        return "?"
    matched, readable = entry["matched"], entry["readable"]
    if entry["group"] == "calls":
        return entry["sample"]
    if entry["group"] == "dbus":
        # The error text depends on the language of the machine.
        return "yes" if readable else "not reachable"
    if matched == 0:
        return "missing" + (f" ({entry['note']})" if entry["note"] else "")
    if readable == 0:
        return entry["note"] or "unreadable"
    if readable < matched:
        return f"{readable} of {matched} ({entry['note']})"
    return "yes" if matched == 1 else f"yes ({matched})"


def main():
    arguments = sys.argv[1:]
    only_differences = "--diff" in arguments
    values = "--values" in arguments
    results = [json.load(open(path)) for path in arguments if not path.startswith("--")]
    if not results:
        sys.exit(__doc__)
    order = []
    tables = []
    for result in results:
        table = {(entry["group"], entry["name"]): entry for entry in result["items"]}
        tables.append(table)
        order.extend(key for key in table if key not in order)
    print("| Group | Item | " + " | ".join(result["label"] for result in results) + " |")
    print("| --- | --- |" + " --- |" * len(results))
    for key in order:
        cells = [cell(table.get(key)) for table in tables]
        if only_differences and len(set(cells)) == 1:
            continue
        print(f"| {key[0]} | {key[1]} | " + " | ".join(cells) + " |")
        if values:
            for result, table in zip(results, tables):
                entry = table.get(key)
                if entry and entry["sample"] and entry["group"] != "calls":
                    print(f"|  |  {result['label']}: {entry['sample']} |" + " |" * len(results))


if __name__ == "__main__":
    main()
