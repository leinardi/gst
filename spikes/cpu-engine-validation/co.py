#!/usr/bin/env python3
# Spike tool, not part of the application. GPL-3.0-or-later.
"""Read and write Curve Optimizer offsets through the ryzen_smu module.

Thin wrapper around the SMU code of linux-corecycler (GPL-3.0-or-later), pinned by run.sh.
That code range-checks every write, verifies it by reading the value back, and refuses when it
cannot map a core. Offsets set this way are volatile: they are lost on reboot.

Usage: co.py <linux-corecycler/src> <command> [args]
  topology            print "core_id<TAB>logical cpus" for every physical core (no root needed)
  get                 print the current offsets as JSON (root)
  backup <file>       write the current offsets to <file> (root)
  set <core> <value>  set one core, value between -30 and 0 (root)
  restore <file>      write back the offsets saved by backup (root)
"""

import json
import logging
import sys


def die(message: str) -> None:
    print(f"co.py: {message}", file=sys.stderr)
    sys.exit(1)


def main() -> None:
    if len(sys.argv) < 3:
        die(__doc__ or "usage")
    src, command, *args = sys.argv[1:]
    sys.path.insert(0, src)
    from corecycler.engine.topology import detect_topology
    from corecycler.smu.commands import CPUGeneration, detect_generation, get_commands
    from corecycler.smu.driver import RyzenSMU, core_map_blocked

    logging.basicConfig(level=logging.INFO, format="co.py: %(message)s", stream=sys.stderr)
    topology = detect_topology()

    if command == "topology":
        for core_id in sorted(topology.cores):
            cpus = ",".join(str(cpu) for cpu in topology.cores[core_id].logical_cpus)
            print(f"{core_id}\t{cpus}")
        return

    generation = detect_generation(topology.family, topology.model, topology.model_name)
    if generation is not CPUGeneration.ZEN3_VERMEER:
        die(f"this spike only supports Zen 3 Vermeer desktop CPUs, found {generation.name}")
    if not RyzenSMU.is_available():
        die("the ryzen_smu module is not loaded (/sys/kernel/ryzen_smu_drv is missing)")
    smu = RyzenSMU(get_commands(generation))
    smu.set_topology(topology)
    blocked = core_map_blocked(smu)
    if blocked is not None:
        die(f"cannot map cores to SMU addresses: {blocked}")

    def read_all() -> dict[str, int]:
        offsets = smu.get_all_co_offsets(topology.physical_cores)
        missing = [core for core, value in offsets.items() if value is None]
        if missing:
            die(f"could not read the offset of cores {missing}")
        return {str(core): int(value) for core, value in offsets.items()}

    def write(core: int, value: int) -> None:
        if core not in topology.cores:
            die(f"no such core id: {core}")
        if not -30 <= value <= 0:
            die(f"refusing offset {value}: this tool only writes values from -30 to 0")
        if not smu.set_co_offset(core, value):
            die(f"setting core {core} to {value} failed (see the messages above)")

    if command == "get":
        print(json.dumps(read_all()))
    elif command == "backup" and len(args) == 1:
        with open(args[0], "w", encoding="utf-8") as handle:
            json.dump(read_all(), handle)
        print(f"co.py: saved offsets to {args[0]}", file=sys.stderr)
    elif command == "set" and len(args) == 2:
        write(int(args[0]), int(args[1]))
    elif command == "restore" and len(args) == 1:
        with open(args[0], encoding="utf-8") as handle:
            saved = json.load(handle)
        for core, value in saved.items():
            write(int(core), int(value))
    else:
        die(__doc__ or "usage")


if __name__ == "__main__":
    main()
