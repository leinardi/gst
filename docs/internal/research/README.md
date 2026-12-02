# Research for the GST reboot

Working notes for rebuilding GtkStressTesting in Rust with GTK 4 and libadwaita, distributed
through Flathub. Internal: findings and decisions, not user documentation. Last updated
2026-12-02.

## Documents

| Document | Question |
| --- | --- |
| [00-desk-research.md](00-desk-research.md) | What do similar tools do, what does the sandbox allow, which ideas are worth taking? |
| [01-engine-survey.md](01-engine-survey.md) | Which engines verify a CPU and test memory, and can a privileged helper work in Flatpak? |
| [spikes/01-cpu-engines-baseline.md](spikes/01-cpu-engines-baseline.md) | Do Mlucas and OpenDCDiag build and run per core in the sandbox? |
| [spikes/02-cpu-engines-unstable.md](spikes/02-cpu-engines-unstable.md) | Do they find an unstable core? (No core could be made to fail.) |
| [spikes/03-cpu-fault-injection.md](spikes/03-cpu-fault-injection.md) | Do the CPU engines report a wrong bit, how, and how fast? |
| [spikes/04-ram-engine.md](spikes/04-ram-engine.md) | Does a native memory engine work without locking, and does it report faults? |
| [spikes/05-cpu-heat.md](spikes/05-cpu-heat.md) | Which load heats a CPU most, and what should a cooling test report? |
| [spikes/06-data-coverage.md](spikes/06-data-coverage.md) | What can be read without privileges, on five machines, host and sandbox? |
| [spikes/06-data-coverage-table.md](spikes/06-data-coverage-table.md) | The same, item by item. |

The tools behind the spikes are in [`spikes/`](../../../spikes) at the top of the repository,
one directory per spike with its own README. Their raw results are outside the repository, in
`~/.cache/gst-spike` on the development machine.

## Decisions

- **Scope**: CPU and memory. No GPU test for now. As much hardware information as can be
  read. (2026-12-01)
- **No privileged helper in the first version.** Flatpak has no mechanism for one; everything
  is built on what an unprivileged process can read. (2026-12-01)
- **Position**: a stability tester that gives a verdict, not only a load generator.
- **CPU engines**: Mlucas is the primary engine, at a pinned commit with a small patch set
  that is offered upstream, not a fork. OpenDCDiag is in the first release, pinned and
  unpatched. Both are built as Flatpak modules and run as subprocesses. (2026-12-02)
- **Memory engine**: our own code in Rust. The `memtest` crate is a reference for the
  patterns, not a dependency. Validation by fault injection. (2026-12-02)
- **No per-model tables** and no undocumented registers, anywhere.

Proposed and not yet confirmed:

- **Drop stress-ng.** Mlucas AVX2 on all threads is the cooling test.
- **Flatpak permissions**: none, plus `--filesystem=/run/udev:ro` for the memory modules.

## What the patch set for Mlucas has to cover

Found in spikes 1 to 4: an exit status that reflects the result (it is always 0), output a
program can read, the hang after a fault (`pthread_cond_wait`), and running self-tests in a
loop without restarting the process. The expected counts of accepted radix sets per FFT
length are shipped with the application; they are identical on three CPUs.

## Open

- How sensitive Mlucas is on a marginal CPU compared with Prime95: no failing core was
  available. The engine layer should stay pluggable.
- Which memory test finds real errors first: no failing memory was available.
- OpenDCDiag kept running after a failure although `-F` was given.
- Memory engine: filling paced by memory pressure, stopping within a pass, chaining patterns
  as "verify, then write the next".
- Recognising the temperature limit on AMD, where the kernel exposes neither the limit nor a
  throttle counter.
- Distributions outside the Debian family, DDR5 with SPD, AVX-512, ARM.

## Next

1. Mlucas and OpenDCDiag as Flatpak modules, with the patch set.
2. A prototype of the interface.
3. The architecture of the application.
