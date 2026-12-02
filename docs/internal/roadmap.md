# Roadmap of the rewrite

The order of the work from the project setup to `1.0.0`. What to build is in
[architecture.md](../architecture.md), the [brief](design/interface-brief.md) and the
[prototype](../../art/prototype); why is in the [research](research/README.md); how GX52 did the
same is in the [reference note](research/02-gx52-reference.md).

This document is at the level of milestones: what each delivers, in which order, and when it is
done. The tasks of a milestone, each with its own "done when", are written into it when the
implementation is planned, and dated results are appended as tasks finish, as in GX52.

## Rules for every code task

- **Before starting**: load the skills for Rust and for GTK (`rust-best-practices`,
  `gtk-rs-development`).
- **Done when**, in addition to the task's own condition:
  - `make verify` and `make check` pass;
  - a review of the task's diff by a fresh agent has no open findings;
  - the commands that the validation matrix of `AGENTS.md` lists for the touched files have been
    run;
  - the documents say what the code does, [architecture.md](../architecture.md) included.
- Milestones are pull requests into `rust-rewrite`, merged with merge commits. Commits follow
  Conventional Commits with a scope.
- Something that needs a person (a machine, a desktop, a decision) is listed under "By hand" in its
  milestone, so that it can be done in one sitting.

## The order, and why

1. **The side without a window comes first** (M1 to M3). It is the product, it can be tested
   completely without a display, and it holds the unknowns that are left: the memory worker under
   real memory pressure, the supervisor with hundreds of processes, the engines' report channel in
   the sandbox.
2. **The engines are in the Flatpak from M0.** Whether a clean builder accepts the engine modules on
   both architectures is the largest risk outside the code, so CI builds them from the first week.
3. **A beta goes to Flathub as soon as one test can be run from the window** (M5), before the other
   views exist. GX52 published its beta just before `1.0.0`, got Flathub's remarks on its listing
   only after that, and needed a `1.0.1`.
4. **The interface is built against the demo mode**, which shows any of the five machines of the
   brief in any state. Nobody has to own a machine with 128 CPUs or a failing core.

## Before M0

- **`docs/internal/ui.md`**: the specification of every view, page, dialog and state, written from
  the final prototype. Needed for M4 and M6, not for M0 to M3.
- **The detailed plan** of M0 to M3: tasks with their "done when", in this document.

## M0: project setup

The skeleton that becomes `0.99.0`.

- The tooling of GX52: Makefile and fragments, pre-commit, lints, `rust-toolchain.toml` pinned to
  the Flatpak SDK extension, `deny.toml`, Dependabot, `AGENTS.md`, `CONTRIBUTING.md`, `SECURITY.md`.
- The workspace with its five members as stubs, and the `meta` tests.
- The Meson, Blueprint, GResource, GSettings and gettext scaffold. It **replaces** the Python build
  files: from here on `0.7.7` builds only from its tag. The Python sources stay, unbuilt, until M8.
  The icons and the `0.7.x` release history move into the new metainfo.
- Both Flatpak manifests, with the engine modules and the patch set from `spikes/engine-modules`.
- `ci.yaml`: every check, and the Flatpak built and tested on x86-64 and aarch64 on native runners.

**Done when** the Devel Flatpak builds in CI on both architectures and shows an empty window, and
the bundled Mlucas passes a short self-test on each (`asimd` on aarch64, which closes the open point
about the ARM build), as does OpenDCDiag on x86-64.

**By hand**: stubs of the dispatch and scheduled workflows have to be on `master`, because GitHub
registers those only from the default branch. That is a commit to `master`, to be approved when it
comes up.

## M1: the `machine` crate

- A capture tool that records the files the crate reads from a machine into a tree, without serial
  numbers.
- Topology, features, clocks, load, sensors with identity and checked limits, counters, power
  source, memory totals and pressure, memory modules, firmware names, the sampler.
- The SPD decoder for DDR4 and DDR5 with XMP and EXPO.

**Done when** every reader passes against the trees of the five machines the research measured, and
the values agree with [the table of spike 4](research/spikes/06-data-coverage-table.md).

**By hand**: capture the five machines (the two laptops and the two TrueNAS machines over SSH). SPD
images of DDR5 modules with EXPO or XMP 3.0, if a machine exposes them.

## M2: the memory worker

- `gst-ramtest` from the prototype of spike 2: the eight tests, rounds, the error record, the
  protocol.
- What the spike left open: filling paced by memory pressure, fast back-off, stopping within a pass,
  "verify, then write the next value", locking what the limit allows.

**Done when** the unit tests flip a bit at every checkpoint and every flip is reported; the injector
from outside gives the detection rates of the spike or better; a stop is obeyed within a second; and
the default size passes on the first attempt on a machine where much of the available memory is page
cache (25 of 58 GiB when it failed in the spike).

**By hand**: the default size on the two laptops.

## M3: the `engine` crate

- Tests, sequences and planning.
- The three drivers, against fake engines first and then the real ones.
- The supervisor: processes, watchdog, continue after an error, stopping, the death of the parent.
- `RunState`, verdicts, safety stops and warnings, the cooling result.
- The run record and its replay; interrupted runs.
- The harness that runs a test from the command line.

**Done when** every test kind runs from the harness in the Devel Flatpak and leaves a record that
replays to the same verdict; the supervisor handles 256 fake engines; the fault-injection campaign
of spike 5 gives the same detections through the supervisor as it gave through the exit status; a
record cut at any line loads as Interrupted.

**By hand**: the cooling test on the development machine (limited by temperature) and on a laptop
(limited by power), run until the slowest sensor settles; the recordings become the test data of the
cooling result. A safety stop by unplugging a laptop.

## M4: the window, the Test view and the run

- The application object, single instance, settings, the window with its four views, three of them
  placeholders.
- The demo mode over the machines A to E of the brief (three recorded, two built by hand) and
  scripted runs.
- The Test view: the quick check, the tests with their pages of options, sequences and their editor.
- The run: verdict, CPU map, package and memory cards, graph over time, errors, events; stopping;
  the result.

**Done when** every state of section 13 of the brief that concerns a test can be shown in the demo
mode on each of the five machines, wide and narrow, light and dark, and a real test can be started,
watched, stopped and read on the development machine.

## M5: the release pipeline and a beta on Flathub

- The release workflows and scripts of GX52, `RELEASING.md`, `docs/internal/release.md`.
- The metainfo as Flathub's review wants it: a summary of at most 35 characters, brand colours, the
  icon with its margin, screenshots from the demo mode.
- The one-time migration of the Flathub repository: a pull request for the test build, then the
  `beta` branch.

**Done when** `0.99.0` is installable from the Flathub beta branch on both architectures and its
permission review has passed.

**By hand**: everything on Flathub, with the maintainer's login. The decision about the name of the
application has to be taken before this milestone, since the name is in the metainfo.

## M6: Sensors, Hardware, History

- Sensors: devices and values, statistics, renaming, hiding, pinning, sparklines, derived power.
- Hardware: processor, memory with slots and SPD, machine, versions; copy as text.
- History: the list, opening a past run, interrupted runs, deleting, retention.
- Export as text and JSON. Preferences. The shortcuts and About dialogs.

**Done when** the remaining states of section 13 of the brief can be shown in the demo mode, and a
run recorded by M3's harness opens in the History view.

## M7: background, tray, notifications

- Holding and inhibiting during a run; the Background portal; what closing the window does.
- The tray from GX52, with GST's menu and state icons.
- Notifications with their actions.

**Done when** a test started in the Flatpak survives closing the window with a tray and is offered
to be stopped without one, on GNOME.

**By hand**: the same on KDE Plasma.

## M8: `1.0.0`

- The documentation site and the pages for users.
- The README and the screenshots.
- Removal of the Python tree, the `flatpak` submodule (completely), `.gitlab` and `.pycharm`.
- The branch renamed to `main` and made the default; `master` deleted.
- `1.0.0`, and the pull request that replaces the Python manifest on Flathub's `master`.

**By hand**: one complete run of the Flatpak on a Raspberry Pi 3. It has 1 GiB of memory and a small
GPU, so the size of the memory test (the reserve of the spike would leave nothing) and the renderer
are the things to watch.

### Gate for `1.0.0`

- Every state of the brief is shown in the demo mode and has been looked at.
- Every test kind has run for its default duration on the development machine and on one laptop,
  from the Flathub beta.
- An interrupted run (the machine switched off during a test) is found at the next start.
- The upstream reports in the [index](research/README.md#upstream-reports) have been checked against
  the pinned commits.
- The licences of both engines are installed with the application and named in the About dialog.
- No open finding from Flathub's review of the beta.

## After `1.0.0`

- The Mlucas patches 0002 to 0004 offered upstream.
- Benchmarks, to compare hardware.
- Deleting several runs at once.
- Matching unlabelled memory sensors to slots through the serial number in the SPD.
- What cannot be validated today for lack of hardware: the AVX-512 build at run time, memory with
  real errors, a core that fails.
