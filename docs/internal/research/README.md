# Research for the GST reboot

Working notes for rebuilding GtkStressTesting in Rust with GTK 4 and libadwaita, distributed
through Flathub. Internal: findings and decisions, not user documentation. Last updated
2026-12-16.

## Documents

| Document | Question |
| --- | --- |
| [00-desk-research.md](00-desk-research.md) | What do similar tools do, what does the sandbox allow, which ideas are worth taking? |
| [01-engine-survey.md](01-engine-survey.md) | Which engines verify a CPU and test memory, and can a privileged helper work in Flatpak? |
| [02-gx52-reference.md](02-gx52-reference.md) | How did GX52 do the same reboot, what is copied from it, what is done differently? |
| [spikes/01-cpu-engines-baseline.md](spikes/01-cpu-engines-baseline.md) | Do Mlucas and OpenDCDiag build and run per core in the sandbox? |
| [spikes/02-cpu-engines-unstable.md](spikes/02-cpu-engines-unstable.md) | Do they find an unstable core? (No core could be made to fail.) |
| [spikes/03-cpu-fault-injection.md](spikes/03-cpu-fault-injection.md) | Do the CPU engines report a wrong bit, how, and how fast? |
| [spikes/04-ram-engine.md](spikes/04-ram-engine.md) | Does a native memory engine work without locking, and does it report faults? |
| [spikes/05-cpu-heat.md](spikes/05-cpu-heat.md) | Which load heats a CPU most, and what should a cooling test report? |
| [spikes/06-data-coverage.md](spikes/06-data-coverage.md) | What can be read without privileges, on five machines, host and sandbox? |
| [spikes/06-data-coverage-table.md](spikes/06-data-coverage-table.md) | The same, item by item. |
| [spikes/07-engine-modules.md](spikes/07-engine-modules.md) | Do the engines build as Flatpak modules, and can a patch set make Mlucas report reliably? |

The brief for the designer of the interface is
[../design/interface-brief.md](../design/interface-brief.md): every feature, the data that
exists, the states and what GTK can draw. The prototype designed from it is in
[`art/prototype`](../../../art/prototype), with the design notes in `Notes.dc.html`.

What is built from all this is described in [../../architecture.md](../../architecture.md), the
interface view by view in [../ui.md](../ui.md), and the order of the work in
[../roadmap.md](../roadmap.md).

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
  patterns, not a dependency. Validation by fault injection. (2026-12-02) The open points of
  spike 2 are closed by M2 (2026-12-04, results in the
  [roadmap](../roadmap.md#m2-the-memory-worker)): the fill takes memory in steps paced by the stall
  rate and swap reads, a stop is checked every 4 MiB of a pass, and Block Sequential and Walking
  Bits verify each word just before writing the next value.
- **No per-model tables** and no undocumented registers, anywhere.
- **Upstream contributions**: bugs are reported as they are found, see
  [Upstream reports](#upstream-reports). New features wait for the first release: the Mlucas
  patches for the exit status, `-loop` and `-report` stay in our manifest until the
  application is released and they have proved themselves there; a public application that
  depends on them makes the request easier to justify. (2026-12-02) Reversed on 2026-12-06: with
  the first two fixes merged and a maintainer asking for follow-ups, the three features are
  proposed now, in [issue 408](https://github.com/primesearch/Mlucas/issues/408), which asks
  first how a failure is counted and how upstream CI should treat the exit status. The patches
  stay until their replacements are in the pinned commit.

- **The reboot follows GX52's**, see [02-gx52-reference.md](02-gx52-reference.md): the same
  application ID, `com.leinardi.gst`; versions `0.99.x` on the Flathub beta branch, then
  `1.0.0`; the same tooling and release path. The name shown to users may still change, and
  has to be decided before the first beta. Nothing is imported from 0.7, whose database held
  only settings. (2026-12-02)
- **The name: Cautes, with a new ID.** The application is renamed Cautes at `1.0.0`, the ID
  included (`com.leinardi.Cautes`), which Flathub accepted in
  [flathub/flathub#11461](https://github.com/flathub/flathub/issues/11461). There is no beta under
  the old ID: `1.0.0` is the first published release of the rewrite, submitted as a new
  application, and `com.leinardi.gst` is rebased onto it. This replaces the ID and the beta of
  the entry above. The name was checked against Flathub, GitHub, crates.io, PyPI, npm and the
  package lists of Arch, Debian and Snap, with no clash; no trademark search was made, by the
  maintainer's choice. The reasons and the full list of names are in [architecture.md,
  "Names"](../../architecture.md#names). (2026-12-16)
- **Architectures**: x86-64 and aarch64. The ARM build is tested in CI on a native runner and
  once by hand on a Raspberry Pi 3. OpenDCDiag stays x86-64 only. (2026-12-02)
- **The licence of Mlucas is GPL-2.0-or-later.** 214 of its source files say "version 2 of
  the License, or (at your option) any later version", and Debian records the package so.
  The `LICENSE` file with the text of version 3 and the "GPLv2" in its README are both
  within that. A few files are under other terms that go with it: `getRealTime.c`
  (CC-BY-3.0), `rng_isaac.*` (public domain), `threadpool.*` (BSD-3-clause and GPL). GST names
  it as GPL-2.0-or-later, installs its licence files, and offers its patches under the same
  terms. Mlucas runs as a separate program. (2026-12-02)
- **No stress-ng.** Mlucas AVX2 on all threads is the cooling test. (2026-12-02)
- **Flatpak permissions**: the display sockets, `--device=dri`, `--filesystem=/run/udev:ro` for
  the memory modules and `--talk-name=org.kde.StatusNotifierWatcher` for the tray icon.
  Nothing else: no `org.freedesktop.Flatpak`, no `/sys`, no network. `--device=dri` was added
  when the architecture was written: without it GTK 4 draws in software, on the processor
  under test. The spikes ran no GTK in the sandbox, so they could not show it. (2026-12-02)
- **First release, features** (2026-12-02):
  - A test continues after an error so that every failing core is found; stopping at the
    first error is an option.
  - Sequences of tests built by the user are in.
  - A history of past runs is in.
  - Memory timings and XMP profiles decoded from SPD are in, where the kernel exposes the
    SPD.
  - A run continues in the background when the window is closed, with a tray icon, as GX52
    does (Background portal and `ksni`).
  - Benchmarks are postponed. Something to compare hardware with is wanted later.
- **Limits read from sensors are checked before use.** Drivers report nonsense: 65261.8 °C on
  an NVMe sensor, 0 °C as maximum and critical value on the DIMM sensors of the development
  machine. A limit counts only when it is plausible for its kind. The stop at a temperature
  is on by default only where the CPU sensor carries a plausible limit (Intel); elsewhere
  the user sets a value, and without one the CPU's own protection is all there is.
  (2026-12-02)

## The engine modules and the patch set for Mlucas

Done in spike 5, in [`spikes/engine-modules`](../../../spikes/engine-modules): a manifest that
builds both engines in the GNOME 51 SDK with no permissions (14.6 MB installed), and four
patches against the pinned Mlucas commit: an exit status that reflects the result, a report
as JSON lines (`-report`), self-tests in a loop without restarting (`-loop`), and an abort
instead of a hang when `pthread_cond_wait` fails.

What the application has to know:

- **Verdict**: a radix set that is halted or gives a wrong residue has failed. One that is
  only rejected for its round-off error has not. No table of expected results is needed.
- **Always pass `-shift 0` with `-loop`**; other residue shifts fail on a healthy CPU.
- **A watchdog on progress is still required**: one injected fault hung the patched engine.
- Both modules build with their own compiler flags, not Flatpak's. OpenDCDiag aborts at
  start with `_FORTIFY_SOURCE=3`.
- OpenDCDiag retests a failed test before `-F` stops it; `--retest-on-failure=0` stops it at
  once.
- Mlucas ships as three binaries (SSE2, AVX2, AVX-512) and OpenDCDiag needs a Haswell-class
  CPU; the application chooses from the CPU flags at run time.

## Interface

Designed as an interactive prototype from the [brief](../design/interface-brief.md), with the
Adwaita design system, and reviewed in three rounds on 2026-12-02. The final prototype is
exported to [`art/prototype`](../../../art/prototype); its README says how to view it. What
the review settled beyond the brief:

- **Structure**: four views (Test, Sensors, Hardware, History). While a test runs, and after
  it ends, the Test view is the run. Tests are called All Cores, Core by Core, Processor
  Diagnostic, Memory, Cooling, and Processor and Memory; Quick Check and Overnight are
  built-in sequences.
- **States of a logical CPU** gained two: "No errors before the stop" for a run that did not
  complete, and "Not part of this test" for second threads in a core-by-core run with one
  thread per core. A run that died with the machine has the verdict "Interrupted".
- **The word "throttling" appears only where the kernel counts it.** Elsewhere the live view
  states a fact, the clock against its peak, and only for loads that use every core at a
  constant rate: All Cores, Cooling, and Processor and Memory. The cause is named in the
  result of the cooling test alone, tagged as inferred.
- **Power is never derived by the application.** Which board sensors belong to the CPU's
  regulator is knowledge about a board. The user can define a derived sensor from one current
  and one voltage sensor; it is a row of its own, tagged as derived. Battery sensors are not
  offered: their product is the whole laptop, and only while it discharges.
- **A temperature bar is drawn only up to a real limit**, the sensor's or the user's. A
  discarded limit is shown as discarded, with its value.
- **Safety settings are global** and repeated on each test page; no overrides per test.
- **The cooling test needs a CPU temperature sensor**, as the diagnostic needs AVX2.
- **Identical sensors without labels** (the DIMM sensors) are not assigned to slots by
  guessing; the user renames them. Matching them through the serial number in the SPD is an
  idea to check.
- **The memory tests are called** Own address, Mirror copy, Random data, Jumps, Block
  sequential, Moving inversions, Walking bits and Hold.
- **The engines are named** in the versions row and credited in the About dialog: Mlucas as a
  snapshot (`v21.0.2-668-ge89657d`) with our changes, OpenDCDiag by its commit, since it has
  no version number.
- Not in the first version: deleting several runs at once.

## Upstream reports

Bugs found by the spikes, by upstream CI and in reviews, reported to the engine projects, and the
features GST patches in.
State as of 2026-12-16.

| Project | Item | About | State |
| --- | --- | --- | --- |
| Mlucas | [issue 398](https://github.com/primesearch/Mlucas/issues/398) | A failed `pthread_cond_wait` makes Mlucas hang | Closed by 399 |
| Mlucas | [pull request 399](https://github.com/primesearch/Mlucas/pull/399) | The fix for 398, our former patch 0001 | Merged 2026-12-05, in the pinned commit |
| Mlucas | [issue 400](https://github.com/primesearch/Mlucas/issues/400) | On ARMv8 the radix-32 carry ignores the request for its most accurate mode | Closed by 401 |
| Mlucas | [pull request 401](https://github.com/primesearch/Mlucas/pull/401) | The fix for 400, our former patch 0005 | Merged 2026-12-05, in the pinned commit |
| Mlucas | [pull request 402](https://github.com/primesearch/Mlucas/pull/402) | The other `pthread` errors of the thread pool, asked for in the review of 399 | Merged 2026-12-07, in the pinned commit |
| Mlucas | [pull request 403](https://github.com/primesearch/Mlucas/pull/403) | The self-test passed a wrong Res64 when the two short residues matched | Merged 2026-12-07, in the pinned commit; the same change is item 3 of [pull request 216](https://github.com/primesearch/Mlucas/pull/216) |
| Mlucas | [pull request 404](https://github.com/primesearch/Mlucas/pull/404) | An index check in the ARMv8 radix-32 carry, asked for in the review of 401 | Merged 2026-12-07, in the pinned commit |
| Mlucas | [issue 405](https://github.com/primesearch/Mlucas/issues/405) | 8K radix set 16,16,16 halts with `ERR_CARRY` in every AVX-512 CI job | Closed, ours: a duplicate, fixed by pull requests 211 and 214, merged 2026-12-10, in the pinned commit |
| Mlucas | [issue 406](https://github.com/primesearch/Mlucas/issues/406) | Wrong residues with clang 14 and 18 AVX-512 builds, leading radices 144, 176, 208 | Closed, ours: a duplicate of pull request 240, merged 2026-12-10, in the pinned commit |
| Mlucas | [issue 407](https://github.com/primesearch/Mlucas/issues/407) | ARMv8 radix sets with leading radix 128, 192, 320, 960 or 1024 halt: two asm macros read `v29` without loading it, which GCC's vectoriser reuses | Closed by 409 |
| Mlucas | [pull request 409](https://github.com/primesearch/Mlucas/pull/409) | The fix for 407, our former patch 0004 | Merged 2026-12-07, in the pinned commit |
| Mlucas | [issue 410](https://github.com/primesearch/Mlucas/issues/410) | ARMv8 radix sets with leading radix 40 (and 60) lose accuracy near pmax: the DWT-weights chain is never, or too rarely, re-seeded | Closed by 411 |
| Mlucas | [pull request 411](https://github.com/primesearch/Mlucas/pull/411) | The fix for 410, our former patch 0005 | Merged 2026-12-07, in the pinned commit |
| Mlucas | [pull request 412](https://github.com/primesearch/Mlucas/pull/412) | An index check in the ARMv8 radix-40 carry, asked for in the review of 411 | Merged 2026-12-08, in the pinned commit |
| Mlucas | [issue 408](https://github.com/primesearch/Mlucas/issues/408) | Our patches 0001 to 0003: exit status, `-loop`, `-report`, and how a failure is counted | Open, ours; the exit status is [pull request 216](https://github.com/primesearch/Mlucas/pull/216)'s, `-report` and `-loop` follow the answer |
| Mlucas | [pull request 389](https://github.com/primesearch/Mlucas/pull/389) | Fix for the assertion `Input a[j] noninteger` with some residue shifts | Not ours, merged 2026-12-10, in the pinned commit; [our comment](https://github.com/primesearch/Mlucas/pull/389#issuecomment-7354954809) had confirmed the fix |
| OpenDCDiag | [issue 514](https://github.com/opendcdiag/opendcdiag/issues/514) | Abort with "buffer overflow detected" | Closed by 1348 |
| OpenDCDiag | [pull request 1348](https://github.com/opendcdiag/opendcdiag/pull/1348) | The fix for 514: plain prototypes for the `__libc_*` allocators | Merged as `ea0d679`, in the pinned commit |

What changes for us when they are merged and the pinned commit is moved past them:

- Pull requests 399 and 401: done, the Mlucas module pinned `657c6e8` and the two patches were
  dropped (2026-12-06).
- Issue 408: each of the patches 0001 to 0003 is dropped only when its replacement is in the pinned
  commit and `make campaign` gives the same verdicts with the real engine. The upstream report
  format may differ from ours, so the Mlucas driver may change with the pin.
- Pull requests 402 to 404, 409 and 411: done, the Mlucas module pins `9a4faa9` and the patches
  0004 and 0005 are gone (2026-12-07).
- Pull requests 211, 214, 240, 389 and 412: done, the Mlucas module pins `e89657d`, upstream
  `main` on 2026-12-16, with the patches 0001 to 0003 brought to its line numbers and otherwise
  unchanged; pull request 216 and issue 408 are still open, so the three patches stay.
- Pull request 389: the assertion is gone. Keep `-shift 0` with `-loop` all the same, because
  the fatal round-off at 16K with some shifts is a limit of the self-test and not part of
  that fix.
- Pull request 1348: done, the OpenDCDiag module pins `bb5eb89` and builds with Flatpak's flags,
  without `cflags-override` (2026-12-06). It now gets the SDK's `-O2` rather than the `-O3` of
  its release build type, and both the SDK and OpenDCDiag define `_FORTIFY_SOURCE`, a redefinition
  the compiler warns about and which no longer matters. The module pins `2fb0a49`, upstream `main`
  on 2026-12-16.

Pull request 389 had failing CI jobs on 2026-12-02 (the new script on ARM, a network error on
32-bit), which may be what holds it back.

## Open

- How sensitive Mlucas is on a marginal CPU compared with Prime95: no failing core was
  available. The engine layer should stay pluggable.
- Which memory test finds real errors first: no failing memory was available.
- The upstream reports above: check their state whenever a pinned commit is moved.
- The ARM build of Mlucas outside the 64K self-test. M0 found (2026-12-03) that the self-test failed
  on every ARMv8 machine tried, GitHub's arm64 runners and qemu-aarch64 alike: the radix-32 carry
  ignored the request for its most accurate mode near the largest exponent of an FFT length. Pull
  request 401 (our former patch 0005) fixes it, and the self-test then has the roundoff of x86.
  Still open: the small self-tests (`-s s`, 100 iterations, 256K to 1920K, measured before that fix)
  fail or warn on 16 of 127 radix sets on ARM and on none on x86, with the leading radices 20, 32,
  40, 60, 128, 192, 320, 960 and 1024. All of them run at the largest exponent of their FFT length,
  where ARMv8 lacks the accurate carry, so the FFT lengths, exponents and radix sets the stress test
  uses on ARM have to allow for it. M3 measured the lengths GST runs (2026-12-05, with that fix,
  every radix set of 8K to 2048K on GitHub's arm64 runner): the sets with the leading radix 128 or
  1024 halt at a roundoff of 0.5 from 128K up, and GST gave `mlucas-asimd` only the others there
  until its patch 0004 for [issue 407](https://github.com/primesearch/Mlucas/issues/407). Found on
  2026-12-07: the halts
  with the leading radices 128, 192, 320, 960 and 1024 come from two ARMv8 asm macros that read
  `v29` without loading it, so they depend on the compiler (GCC halts, clang passes); the losses
  with the leading radices 40 and 60 come from a weights chain re-seeded too rarely
  ([issue 410](https://github.com/primesearch/Mlucas/issues/410)). Both fixes are upstream (pull
  requests 409 and 411, in the pinned commit since `9a4faa9`), and `mlucas-asimd` gets every radix
  set back (2026-12-07): with them every set of 8K to 2048K passes on the arm64 runner, without
  409 the old halts return ([architecture.md](../../architecture.md#engine-drivers)). Still
  open: the sweep covers only the lengths GST runs, at `-shift 0`; the small self-tests (`-s s`)
  were not measured again with the fixes.
  The AVX-512 binary at run time stays untested: no machine has it. The 8K radix set 16,16,16 that
  halted at iteration 1 on every AVX-512 runner of upstream CI
  ([issue 405](https://github.com/primesearch/Mlucas/issues/405)) is fixed by pull requests 211 and
  214, in the pinned commit.
- Recognising the temperature limit on AMD, where the kernel exposes neither the limit nor a
  throttle counter.
- Distributions outside the Debian family, DDR5 with SPD, AVX-512, ARM.
- The tray icon and the Background portal are verified on GNOME through GX52, not on KDE
  Plasma.

## Next

The research is done; what is left is in the [roadmap](../roadmap.md): M8, the release of
`1.0.0`, and the items of "After `1.0.0`".
