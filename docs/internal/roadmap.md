# Roadmap of the rewrite

The order of the work from the project setup to `1.0.0`. What to build is in
[architecture.md](../architecture.md), the [brief](design/interface-brief.md) and the
[prototype](../../art/prototype); why is in the [research](research/README.md); how GX52 did the
same is in the [reference note](research/02-gx52-reference.md).

This document holds the order of the work and, for each milestone, its tasks. M0 to M3 and M6a
were planned as ordered tasks, each with its own "done when"; the others got theirs when the
milestone before them ended (those of M4a and M4b from [ui.md](ui.md)).
Dated results are appended to a task as it finishes, as in GX52.

## Rules for every code task

A task marked **(code)** touches code, build files or CI. For each one:

- **Before starting**: load the skills for Rust and for GTK (`rust-best-practices`,
  `gtk-rs-development`).
- **Done when**, in addition to the task's own condition (written "DW, plus" below):
  - `make verify` and `make check` pass;
  - a review of the task's diff by a fresh agent has no open findings;
  - the commands that the validation matrix of `AGENTS.md` lists for the touched files have been
    run;
  - the documents say what the code does, [architecture.md](../architecture.md) included.
- Every **(code)** task from M0 task 3 on says "DW, plus"; the shared conditions apply to it whether
  or not its own condition repeats them.
- **The shared conditions grow with M0.** Before the Meson build exists, `make verify` and
  `make check` are replaced by what can run: in M0 task 1, `pre-commit run --all-files`; in M0
  task 2, that plus `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
  `cargo test` and `cargo deny check`. These are the bootstrap checks. From M0 task 3 on, the
  full conditions apply.
- **A hook or a `meta` test lands with what it checks.** M0 task 1 brings only the hooks that need
  nothing of ours (formatters, linters, licence headers, commit messages); the hook that checks the
  links of the documents comes with `meta` in task 2; the version test across Cargo, Meson and the
  metainfo with the scaffold in task 3; the workflow tests with `ci.yaml` in task 5.
- Milestones are pull requests into `main` (`rust-rewrite` until M8's cutover), merged with merge
  commits. Commits follow Conventional Commits with a scope.
- Something that needs a person (a machine, a desktop, a decision) is listed under "By hand" in its
  milestone, so that it can be done in one sitting.
- **Words without GTK.** From M4a on, what the interface says in words (verdict sentences,
  durations, error lines, the text of the hardware and of the sensors) is produced by code that uses
  no GTK type, so that the window, the text export and the command line of M6b say the same thing
  from one source, translated once.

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
5. **The command line comes with the views it mirrors** (M6a and M6b). Its output is the text and
   JSON that the Hardware, Sensors and History views copy and export, so building both in one
   milestone pair gives that code its two users early, instead of a later milestone reshaping it:
   M6a writes the text of the Hardware view as the function the command line prints, and M6b adds
   the commands with the History view.

## Before M0

- **`docs/internal/ui.md`**: done on 2026-12-03, the specification of every view, page, dialog and
  state, written from the final prototype.
- **The detailed plan** of M0 to M3: done on 2026-12-03, the tasks below.

## M0: project setup

The skeleton that becomes `0.99.0`.

1. **(code) Tooling from GX52**, at its current head: the Makefile and its `.mk` fragments;
   pre-commit with markdownlint, yamllint, the licence headers and Conventional Commits;
   `clippy.toml`, `rustfmt.toml`, `deny.toml`, and `rust-toolchain.toml` pinned to the Rust of the
   GNOME 51 SDK extension; Dependabot, `CODEOWNERS`, the GitHub issue
   and pull request templates; `AGENTS.md` with its validation matrix; the `adversarial-review`
   skill with Cautes's trust boundaries (engine output, configuration files, SPD, sysfs);
   `CONTRIBUTING.md` rewritten, `SECURITY.md`. The Python tree is excluded from the hooks until
   M8. Done when: the bootstrap checks of this task pass, and `make help` lists the targets.
   **Done** on 2026-12-03: `pre-commit run --all-files` passes, `make help` lists the six targets,
   and the commit-msg hook accepts `build(tooling): ...` and refuses a message without a scope or
   type. markdownlint's fixes renumbered the cross-section rules of [ui.md](ui.md), so that file
   disables those rules instead.
2. **(code) Workspace**: the five members (`cautes`, `engine`, `machine`, `ramtest`, `meta`) as
   stubs, edition 2024, with `[workspace.lints]` (which needs the workspace); `unsafe_code` denied
   for the whole workspace. Cargo cannot combine `[lints] workspace = true` with a member's own lint
   table, so `ramtest` is exempted item by item: M2 task 1 adds `#[expect(unsafe_code, reason =
   ...)]` on the items that need it (an unused `expect` fails, so the stub carries none), and task 3
   of M3 adds the one other exception. The `meta` tests: one Rust release across the pins, licence
   headers, every member opts into the workspace lints, the links of the documents, and the hook
   that runs that last test; the version and workflow tests wait for tasks 3 and 5. Done when: the
   bootstrap checks of this task pass, and a member without `[lints] workspace = true` fails `meta`.
   **Done** on 2026-12-03: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
   `cargo test`, `cargo deny check` and `pre-commit run --all-files` pass, and `machine` stripped of
   its opt-in fails `workspace_lints`. The `docs` test skips the files outside the hooks, and a
   `meta` test keeps the two exclude lists equal.
3. **(code) Meson scaffold** with the `gtk-rs-new-app` skill, and the `meta` version test across
   Cargo, Meson and the metainfo, whose three inputs first exist here. It **replaces** the Python
   build files: the root, `data/` and `bin/` Meson files, `build.sh`, `run.sh`, `scripts/*.py`, the
   old files of `data/` and the `.glade` files. From here on `0.7.7` builds only from its tag; the
   Python sources stay, unbuilt, until M8. App ID `com.leinardi.Cautes` with the Devel profile,
   `config.rs` from `option_env!`, the desktop file, the metainfo with the `0.7.x` release history,
   GSettings with the keys of the window state, GResource, the three icons, `po/` with the domain
   `cautes`, an empty `AdwApplicationWindow` from Blueprint. Done when: DW, plus `meson setup`,
   `meson compile` and `meson test` pass on the host, the data files validate, and the empty window
   is shown. **Done** on 2026-12-03: `make verify` and `make check` pass, `meson test` validates the
   desktop file, the metainfo and the schema, and `make meson-run` on a headless weston logs
   "window mapped", shows the empty Devel window in a screenshot and exits 0 on `app.quit`. The
   legacy icon was a sheet of five sizes; both icons are cropped to its 256 px frame.
4. **(code) Flatpak manifests with the engines**: the Devel and the stable manifest. The engine
   modules and the patches 0001 to 0004 move from `spikes/engine-modules` to `build-aux/` (the spike
   folder stays as the record). Mlucas is built for SSE2, AVX2 and AVX-512 on x86-64 and for ASIMD
   on aarch64, OpenDCDiag on x86-64 only, both with their override of the compiler flags, into
   `libexec`, with their licences installed; the permissions are those of
   [architecture.md](../architecture.md). An engine self-test run by `meson test` in the Devel
   build: each Mlucas build the CPU can run, for a short `-loop` with `-shift 0` and `-report`, and
   a short OpenDCDiag run with `--cpuset`. A launch smoke test of the installed bundle: start it
   without a display of its own (`GDK_BACKEND` on a nested or virtual compositor, whichever the CI
   image allows), wait for the window to map, quit through the action, expect exit status 0. Done
   when: DW, plus the Devel Flatpak builds locally and shows the window, and the self-test and the
   smoke test pass. **Done** on 2026-12-03 on the development machine (Ryzen 9 5950X):
   `make flatpak-build` passes `meson test` with the strict self-test (`mlucas-sse2`,
   `mlucas-avx2` and OpenDCDiag pass; no AVX-512 here), `make smoke-test` passes on the fresh
   bundle, and `make flatpak-build-stable` builds offline from a clean state with the binaries and
   both engine licences in place. The smoke test runs on a private D-Bus without service
   activation and its own runtime directory: a first version let the private session start a
   document portal that unmounted the user's `/run/user/<uid>/doc`.
5. **(code) `ci.yaml`** from GX52: all its jobs, the Flatpak matrix on native x86-64 and aarch64
   runners with the engine modules cached, and the `meta` workflow tests. The smoke test of task 4
   runs on the bundle built for each architecture. Done when: DW, plus CI is green on a pull request
   into `rust-rewrite` on both architectures, smoke test included, and the open point about the ARM
   build in the [research index](research/README.md#open) is closed with the result. If no
   compositor works without a display on a runner, launching that architecture's CI artifact becomes
   a "By hand" step of this milestone, and the milestone says so. **Done** on 2026-12-03: CI is
   green on pull request #3 on both architectures, with the strict self-test and the smoke test in
   each Flatpak job (weston runs in the CI image, so no By hand fallback), the offline stable build
   and the SDK checks. The first aarch64 run failed the Mlucas self-test: on ARMv8 the radix-32
   carry ignored Mlucas's request for its most accurate mode, and the radix set 32,8,8,16 halted at
   a roundoff of 0.5 on every ARMv8 machine tried. Patch 0005 fixes it; the ARM open point of the
   [research index](research/README.md#open) records the result and what is left.

**Done when** the Devel Flatpak builds in CI on both architectures and shows an empty window, and
the bundled Mlucas passes a short self-test on each (`asimd` on aarch64, which closes the open point
about the ARM build), as does OpenDCDiag on x86-64. **Done** on 2026-12-03 with task 5.

**By hand**: stubs of the dispatch and scheduled workflows have to be on `master`, because GitHub
registers those only from the default branch. That is a commit to `master`, to be approved when it
comes up. **Done** on 2026-12-03 (2ed9c4c): the stubs dispatch the files of the same name on
`rust-rewrite`.

## M1: the `machine` crate

1. **(code) Root and recording**: everything is read below a given root, with size caps; `ENODATA`
   means no value now; `/run/host/os-release` in Flatpak. A recording root that keeps the first
   observation of every operation (the bytes of a read, a listing, a link, a failed read) and
   answers every later call from it, during the capture as on replay; with the redaction rules:
   serial numbers, the host name and UUIDs, in text files, in the fields of the udev database and in
   the serial and date bytes of the SPD. The capture tool is the `capture` example of the `machine`
   crate, without GTK and built statically (`make machine-capture`), so that it runs on any of the
   machines: `capture <dir>` writes the redacted tree, its manifest and its snapshot, and publishes
   them only once they hold no private value and replay to that snapshot; `capture --snapshot`
   prints the snapshot as JSON. The harness gets its first command, `machine`, which prints the
   same snapshot in the Devel build and the Devel Flatpak. Done when: DW, plus a test reader run
   through the recording root over a synthetic tree, then replayed from the recording (also from a
   git clone of it), gives the same values and failures, `capture` over a synthetic tree writes a
   tree that replays to its snapshot and holds none of its serial numbers, a private value the
   redactor misses fails the capture and publishes nothing, and redaction tests cover a serial in a
   text file, a serial field of the udev database and the serial bytes of an SPD image. The real
   captures wait for task 9: they need the readers of tasks 2 to 7. **Done** on 2026-12-03:
   `machine::Root` (live, recording, replay), `recording`, `redact`, `validate`, `Private`, an
   empty `Snapshot`, the `capture` example and `cautes harness machine`; the integration tests
   `machine/tests/recording.rs` and `machine/tests/capture.rs` cover the list above, with `ENODATA`
   injected through the `test-util` feature, since a directory of files cannot produce it.
2. **(code) Topology and features**: CPUs, cores, packages, caches, core kinds (`cpu_core` and
   `cpu_atom`, else the highest clock), the preference ranking, `/proc/cpuinfo` on x86-64 and
   aarch64, the choice of the Mlucas build, whether OpenDCDiag is available, the mitigations. Done
   when: DW, plus hand-built trees for a hybrid Intel CPU, an AMD CPU with two cache groups and an
   aarch64 `cpuinfo` give the expected topology, core kinds, build choice and availability of the
   diagnostic. **Done** on 2026-12-04:
   `machine::topology` and `machine::features` in the snapshot, with the trees `intel-hybrid`,
   `amd-two-ccx` and `aarch64` of `machine/tests/trees/`; a generated 512-CPU `cpuinfo` (over 1
   MiB) is read whole, and one over its bound gives "input larger than expected" and no build
   choice. Core kinds without the hybrid PMUs are grouped by `cpuinfo_max_freq`, not by CPPC
   `highest_perf`, which AMD sets per core (236 to 166 on the 5950X) as a preference, not a kind;
   kept so on 2026-12-04 after asking, although the plan named CPPC first.
3. **(code) Clock, load, counters, power source**: `cpuinfo_avg_freq`, else the average of
   `scaling_cur_freq`; `/proc/stat`; `thermal_throttle`; interrupts; EDAC; machine checks;
   `power_supply`; powercap. Done when: DW, plus two snapshots of a hand-built tree give the
   expected load, and a missing or `ENODATA` file of each kind gives no value, with its reason.
   **Done** on 2026-12-04: `machine::clock`, `load`, `counters` and `power` in the snapshot. The
   snapshot keeps the raw counters of `/proc/stat`; `load::utilisation` is the difference of two
   readings. The trees `intel-hybrid` and `amd-two-ccx` gain these files, and `nas-ryzen` and
   `nas-xeon` stand in for the TrueNAS machines (kernel 6.12 without `cpuinfo_avg_freq`, the
   `amd64` and `ie31200` EDAC drivers, RAPL limits 71 and 100 W), reduced to two CPUs each. A
   hand-built tree marks an empty directory with `.gitkeep`, which a live root never lists.
4. **(code) Sensors**: hwmon devices and channels, identity by driver, device path and channel,
   labels, plausibility of the limits with the discarded limits kept, power only from sensors. Done
   when: DW, plus the identity survives renumbered `hwmonN` directories in a test tree, and an
   implausible limit is reported as discarded, with its value.
   **Done** on 2026-12-04: `machine::sensors` in the snapshot. A channel's identity is the driver,
   the device its `device` link leads to (else the directory above `hwmon/hwmonN`) and the
   channel; values outside the range of their kind are no value, and limits outside the range of
   limits of their kind are kept with the reason they do not count (the `-273.15 °C` minimum of an
   NVMe drive, a 255 °C placeholder); a value at or past its limit never discards the limit. Power
   is read from `powerN` only, `_average` where there is no `_input`, as on the integrated graphics
   of the Ryzen NAS (`PPT`).
5. **(code) Memory**: `meminfo`, pressure, the modules from the udev database, the SPD files. Done
   when: DW, plus a tree with populated and empty slots gives one entry per slot, and absent SPD
   files give the reason "not exposed for these modules".
   **Done** on 2026-12-04: `machine::memory` in the snapshot, with the identity decoding of
   `machine::spd` (type, length, base CRCs, JEP106 manufacturer with its parity, serial). An image
   is assigned only when its valid serial and manufacturer equal those of exactly one slot; on the
   development machine the four DDR4 images go to their slots by serial, and `0-0051` belongs to
   the third slot, not the second. Redaction keeps exactly the udev fields the reader uses.
6. **(code) SPD decoder** for DDR4 and DDR5 with XMP and EXPO, as pure functions. Done when: DW,
   plus real and published images decode to their documented values, and arbitrary bytes never make
   it panic (property test).
   **Done** on 2026-12-04: `machine::spd::decode` (organisation and size, manufacturers, part
   number, JEDEC base timings, XMP 2.0, XMP 3.0 and EXPO profiles, each block checked by its CRC
   where the format has one), and the decoded image in the memory snapshot. Three published DDR5
   images (`machine/tests/spd/`, GPL-3.0, among them a Team Group UD5-6000 with two XMP and two
   EXPO profiles) and built DDR4 ones decode to their documented values; the real DDR4 images of
   the development machine decode to DDR4-2666 CL19 and XMP DDR4-4000 18-19-19-39 at 1.35 V, and
   are asserted with the captures of task 9. The capture validator no longer scans the binary
   fields of an SPD image (base configuration, manufacturing fields, XMP and EXPO structures) for
   identifier shapes, since DDR5 timing bytes read as text formed a false alphanumeric run; the
   profile names, the manufacturer-specific bytes and the end-user bytes it still scans.
7. **(code) System**: DMI and firmware names, `os-release`, the kernel, graphics cards, drives. Done
   when: DW, plus in a tree laid out as the sandbox sees it, the distribution comes from
   `/run/host/os-release`, and the DMI fields that need root are absent with that reason.
   **Done** on 2026-12-04: `machine::system` in the snapshot: the DMI names, the serials and the
   UUID private (serialised only as present, or with their reason), `os-release` from the host in
   a sandbox (`/usr/lib/os-release` when `/etc/os-release` is absent on the host), `/proc/version`,
   the DRM cards with their PCI ids and driver, and the drives (model, size, rotational, removable;
   the NVMe serial private; no hidden multipath paths or MMC boot areas). The NAS trees gain the
   kernel 6.12, the distribution and the boards of spike 4. The capture validator learned two
   public identifiers: kernel block device names (`nvme0n1p1`) in paths, and drive models in the
   `model` attribute of an NVMe controller or SCSI device and in the drives of the snapshot. On
   the development machine the four drives, the `amdgpu` card and Ubuntu 26.04 are read, the
   serials need root, and the capture validates.
8. **(code) Sampler and statistics**: one sample a second, an injected clock with the clippy ban on
   reading the time directly, slow sources read less often, minimum, maximum, average and the last
   five minutes. Done when: DW, plus a source that takes 3 s does not delay the others in a test.
   **Done** on 2026-12-04: `machine::sampler`, `machine::statistics`, and the `Clock` trait with
   `SystemClock` and `FakeClock` in `machine::time`, since `machine::clock` already holds the CPU
   clocks; `clippy.toml` bans `Instant::now` and `SystemTime::now`. On the fake clock a source
   whose first read takes 3 s delays no other, its late result is used for no sample, it is read
   less often and then every second again; a source blocked forever keeps its one thread over 30
   ticks, and `stop` returns within its bound with that worker detached. Seconds missed by a
   stalled sampler thread get no sample and slow no source.
9. **(code) Captures**: the machines recorded with `capture` now that every reader exists, plus an
   aarch64 tree from a CI job (the Raspberry Pi 3 later). Done when: DW, plus each
   recording replays to the sanitised snapshot taken in the same capture run (not to a fresh live
   read, since clocks and counters move), and contains none of that machine's serial numbers.
   **Done** on 2026-12-04 for the development machine: `machine/tests/testdata/captures/`
   `desktop-5950x`, byte for byte (under `testdata/`, which no hook tidies), replays to its
   `snapshot.json`; a test finds a placeholder in every serial place and no identifier shape. Its
   four SPD images decode to JEDEC DDR4-2666 (`tCKmin` 750 ps) and XMP DDR4-4000 18-19-19-39 at
   1.35 V, udev reports 3600 MT/s rated and configured, and each image goes to its slot by serial.
   The laptops and the 5655G NAS followed: `laptop-13700h` (hybrid, DDR5, with no SPD driver
   bound, so no image), `laptop-6600u` and `nas-5655g`, the NAS from its user's
   runtime directory because `/home` and `/tmp` are `noexec` there. The validator learned the
   interface names that tell where the device sits (`enp0s31f6`), and takes the ones built from
   a MAC address (`enx`...) for one. The Dell's two identical modules carry zero serials: its one
   SPD image decodes and goes to no slot; the NAS's two images go to slots 1 and 3 by serial.
   `machine/tests/expectations/` holds the rows of the spike 4 table for each capture and for the
   NAS trees as far as they reproduce them, checked by a test that refuses an item asserting
   nothing; `amdgpu` keeps 6 channels on the desktop and 4 on the NAS where the table counted 7
   and 5 paths. The dispatch-only `capture` job of `ci.yaml` on `ubuntu-26.04-arm` is ready for
   the aarch64 tree; `ci_gates` accepts a job whose only condition is a manual dispatch as no
   gate. The E-2124G NAS (`nas-e2124g`) followed the same day, and with it the redaction of
   the SPD manufacturer's data and the reserved bytes after it (DDR4 bytes 353 to 383, DDR5 555 to
   639), where its Hynix module
   keeps a lot code and the desktop's Crucial ones a number in ASCII; every capture was retaken
   with it. The aarch64 tree came last, from the `capture` job (`ci-aarch64`): a Hyper-V virtual
   machine on Azure with four Neoverse cores, no cpufreq, no hwmon and no SPD, so core kinds have
   no value (`no_such_file`); Mlucas ASIMD is chosen and the Processor Diagnostic is `not_x86`.
   For it the validator learned the two Hyper-V instance GUIDs that are the same on every virtual
   machine (the SCSI controller and the video device, below the VMBus alone), the redactor the
   firmware filler `None`, and the job uploads the capture as one tar file, since an artifact may
   not hold a file name with a colon.

**Done when** every reader passes against the captures of the five machines the research measured
(`machine/tests/testdata/captures/`), the aarch64 one and the hand-built NAS trees, and the rows of
[the table of spike 4](research/spikes/06-data-coverage-table.md) for each captured machine pass
(`machine/tests/expectations/`). Also, the Devel Flatpak and the host agree:
`scripts/compare-machine.sh <capture>` reads a triple, the host (`capture --snapshot`), the
sandbox (`cautes harness machine`) and the host again, and `capture --compare`
(`machine::compare::triple`) tells **equal** (0); **difference** (1), a stable field (topology,
features, sensor identities and limits, memory modules, system) the sandbox reads otherwise than
both host reads, beyond the os-release path spike 4 expects; **suspect** (4), a live field (clocks,
load counters, counters, memory totals and pressure, sensor values, power supply state) whose
presence or reason differs in the sandbox alone; **state change** (2), the host reads disagree.
A difference fails at once; any other outcome is retried, up to three triples; a suspect found
again in another triple is a difference (`capture --recurring`). It passes with an equal triple
and no difference; with neither it is **inconclusive** (3), which does not pass.

**Result** on 2026-12-04: equal on the first triple on the development machine, laptop 1 (13700H)
and laptop 2 (6600U), the only field apart the expected os-release path. On the laptops the Devel
bundle was installed for the run and removed after it; laptop 2 got the GNOME 51 runtime for it.
CI was green on the pull request, merged as `8de8618`.

**By hand**: the five machines are captured (task 9). No machine exposes a DDR5 SPD image, so the
DDR5 decoder is tested with the published images only.

## M2: the memory worker

1. **(code) From the spike into `ramtest/`**: the eight tests of [spike
   2](research/spikes/04-ram-engine.md), rounds, checkpoints, the error record; every `unsafe` block
   with its safety argument. Done when: DW, plus the 208 checkpoint flips of the spike are all
   reported, in debug and release builds. **Done** on 2026-12-04: `ramtest` is a library with the
   `cautes-ramtest` binary (modules `cli`, `clock`, `output`, `patterns`, `protocol`, `record`,
   `region`, `run`, `system`), the mapping through `rustix` and the pattern loops through
   volatile reads and writes, each `unsafe` item with its `#[expect]` and safety argument; the
   spike's `crate` backend, its comparison code and its signal handler are not carried. The 52
   checkpoints of round 3, four flips each, give 208 flips, all reported with the right bit and
   address (a copied flip also with the flipped word as its source), with `cargo test` and
   `cargo test --release`. Meson installs `cautes-ramtest` into `libexecdir`, and
   `scripts/check-flatpak-app.sh` checks it is in `/app/libexec`.
2. **(code) Protocol**: the lines `started`, `progress`, `error` and `done`, the commands on
   standard input, the exit statuses 0, 1, 2 and 3, details for the first few hundred errors and
   counts with a bit histogram for all of them, `oom_score_adj` at its maximum, a stop checked every
   few MiB. The protocol is written in [architecture.md](../architecture.md); a golden file produced
   by a `ramtest` test is the fixture that the parser of `engine` reads (there is no shared crate).
   Done when: DW, plus a stop sent at random points is obeyed within a second. **Done** on
   2026-12-04: the protocol of [architecture.md](../architecture.md#the-workers-protocol), version
   1, with `preparing`, `notice` and the per-thread `sweeps` beside the four lines named here; the
   golden file `ramtest/tests/golden/session.jsonl` (`CAUTES_BLESS=1` rewrites it); a stop checked
   after every 4 MiB chunk of a pass and of the fill. `ramtest/tests/live.rs` runs `cautes-ramtest`
   with standard input held open: a completed run has the documented shape, ends `complete` with
   one round, no errors and status 0; `stop` at random points (`proptest`, 64 MiB to 1 GiB) and
   `stop` or the end of input during the hold test end it within a second with `stopped`.
   `ramtest/tests/run.rs`: a checkpoint flip then `stop` ends `stopped` with one error and
   status 1. The baseline and the fill's pauses are task 3's.
3. **(code) Size and filling**: the default size and the lower bound of the reserve for small memory
   (settled here, with the Raspberry Pi 3 in mind), filling paced by memory pressure, a baseline
   before the test, a fast back-off that ends with status 3. Done when: DW, plus a test that lowers
   the available memory of a fake system source during the fill makes the worker pause, and one that
   makes the desktop read memory back from swap after the fill makes it end with status 3; on the
   development machine, an allocation started beside a running test ends the test with status 3
   with less than the limit read back from swap by the session. Reworded on 2026-12-04 by the
   maintainer's decision, from "raises swap use" and "without the session being swapped out": the
   swap rule counts memory read back from swap, not swap in use (below). **Done** on 2026-12-04:
   `ramtest::safety` (size rule, headroom, baseline, freshness, swap and pressure rules) and the
   baseline, the paced fill and the back-off in
   `ramtest::run`, as [architecture.md](../architecture.md#size-filling-and-back-off) describes;
   `ramtest/tests/fill.rs` drives them with a scripted fake source and the fake clock. One change
   from the plan, decided with the maintainer: the swap rule counts memory read back from swap
   (`pswpin`) beyond the baseline rate, not swap in use. The first by-hand run ended its own
   default-size fill with `swap` at 9 of 26 GiB: swap in use had risen 165 MiB while the kernel
   reclaimed page cache. Measured again with the rules off, a 35.7 GiB fill wrote 1.8 GiB of cold
   pages out and read 32 MiB back. By hand on the development machine with the new rule
   (`ramtest/examples/hog.rs`): the default size (43 GiB available, 7.8 GiB of it page cache)
   filled and started, 4 MiB read back from swap during the fill; a hog taking 2 GiB a second
   beside the running test ended it after 2.4 GiB with `pressure` and status 3, while the session
   read back 5.5 MiB from swap and had 277 MiB of cold pages written out.
4. **(code) Locking and huge pages**: lock what the limit allows, ask for huge pages, report both.
   Done when: DW, plus the reported values match `VmLck` and `AnonHugePages` of the process.
   **Done** on 2026-12-04: each fill step just made resident is locked while the soft
   `RLIMIT_MEMLOCK`, less what was locked before, allows; `started` gives `locked_bytes` and
   `lock_limit_bytes`, `done` the huge pages read before the mapping is dropped.
   `ramtest/tests/locking.rs` compares the reported values with `/proc/<pid>/status` and
   `smaps_rollup` while the worker runs. By hand, with the release build: on the development machine
   (8 MiB limit), 1 GiB with 8 MiB locked, equal to `VmLck`; on laptop 2 (limit 4 GiB, an eighth of
   its 32 GiB), 6 GiB with 3.9 GiB locked, equal to `VmLck` and to the limit, and 6 GiB in huge
   pages, equal to `AnonHugePages` at every fresh reading.
5. **(code) Verify, then write the next value**, for Block Sequential and Walking Bits. Done when:
   the checkpoint flips of task 1 are still all reported, and the injector's detection rate of a
   transient flip in these two tests, one test per run, is above their rate on the worker before
   the change under the same seeded schedule (the maintainer's decision: the spike's rates, 47 % and
   49 %, came from mixed rounds and are no fair baseline for single-test runs); the other six are
   no worse; and every stuck bit is reported. **Done** on 2026-12-04: one sweep reads each word,
   checks it and writes the next value; the checkpoints sit between the sweeps and still give 208
   flips, all reported. `ramtest/examples/inject.rs`, 2 GiB with 8 threads, 100 flips per test at
   fixed times, seed 7: Block Sequential 45 % before and 95 % after, Walking Bits 51 % and 97 %. The
   six unchanged tests, pooled over 500 trials each (seeds 7 and 11 added at 200 flips): Own Address
   48 % and 48 %, Mirror Copy 44 % and 46 %, Random 50 % and 50 %, Jump 51 % and 55 %; Moving
   Inversions 70 % and 75 %, Hold 100 % and 100 % at 100 flips. Every reported error matched a flip.
   One chained Mirror Copy run (seed 11) saw its worker end after 172 of 200 flips and failed, as
   the rule requires; three reruns did not repeat it, and the first rerun is the one pooled. The
   stuck campaign reported all 160 stuck bits, 20 per test.

**Done when** the unit tests flip a bit at every checkpoint and every flip is reported; the injector
from outside gives, for each test, a detection rate no worse than the worker's before chaining under
the same seeded schedule, and a better one for the chained tests (task 5; the spike's rates came
from mixed rounds and stay as context); a stop is obeyed within a second; and the default size
passes on the first attempt on a machine where much of the available memory is page cache (25 of 58
GiB when it failed in the spike). Also, one round passes in the Devel Flatpak.

**By hand**: the default size on the two laptops.

**Result** on 2026-12-04: the checkpoint flips, the injector's rates and the stop are in tasks 1, 2
and 5. `scripts/ramtest-page-cache.sh` fills the page cache from a scratch file until the default
size exceeds `MemFree` by a quarter of itself, then runs one round at the default size: on the
development machine (15.1 GiB free, 25.6 GiB cached, 36.9 GiB selected) and on laptop 1 (a 17 GiB
scratch file; 39.4 GiB free, 19.3 GiB cached, 52.6 GiB selected) the round ended `complete` with
no errors and exit status 0 on the first attempt. One round of 2 GiB in the Devel Flatpak, through
`flatpak run --command=/app/libexec/cautes-ramtest`, ended the same way, and the engine self-test of
the Devel Flatpak build ran its new round of 64 MiB on x86-64 (aarch64 in CI on the pull request).
By hand, the default size passed on laptop 1 in the page-cache run; laptop 2 was not run, by the
maintainer's choice.

On laptop 2 in M8 (2026-12-17, i7-6600U, 30 GiB, the Devel Flatpak in a private installation), the
same script with a 5 GiB scratch file (19.3 GiB free, 8.8 GiB cached, 25.8 GiB selected) filled the
memory in 45 s and backed off with `pressure` 97 s into the test, exit status 3, no errors; the
journal shows `update-notifier` unresponsive at that moment. Not reproduced: one round at the
default size without the scratch file ran 10.6 min of the test with the stall rate at 0, and the
page-cache run again (7 GiB scratch, 25.8 GiB selected) 11.8 min with the stall rate at most 0.1 %,
both stopped by hand before the round ended. So the check did not pass on laptop 2: the first
attempt backed off, and no round at the default size completed there. The back-off did what it is
for (another program stalled); whether the default size leaves enough for such a desktop is an
accepted gap, moved to "After `1.0.0`".

## M3: the `engine` crate

1. **(code) Tests, sequences, plans**: the six kinds with their options as [ui.md](ui.md) defines
   them, the Quick Check and Overnight sequences, version 1 of the sequence file format with its
   validation; planning and estimates as pure functions; a kind the machine cannot run is
   unavailable, with a reason. Done when: DW, plus planning tests pass on the five recorded
   topologies of M1. **Done** on 2026-12-04: `engine::test` (the six kinds, their options as
   checked values), `engine::sequence` (Quick Check, Overnight, the conversion of rule 17) and
   `engine::sequence::file` (format 1, in [architecture.md](../architecture.md#the-sequence-file)),
   `engine::inventory` (the engine programs found in `libexec`, the affinity mask),
   `engine::plan` and `engine::estimate`. Settled here and written into
   [architecture.md](../architecture.md#tests-plans-and-sequences): the nine FFT lengths and their
   iterations, a rotation slice of 60 s, Automatic capped at AVX2, 96 MiB per Mlucas process in
   Processor and Memory (measured in the Devel Flatpak), the memory rate of 14.5 GiB/s for the
   estimate, the drivers of a processor temperature sensor; the further reasons of unavailability
   are in [ui.md](ui.md#the-six-tests). `engine/tests/plan.rs` plans on the six captures and the
   five hand-built trees: the orders, skipped cores, one thread or both, an inventory without
   OpenDCDiag, a mask without core 0, and the estimates of Quick Check and Overnight. The desktop's
   real ranking differs from the sample order ui.md gives for machine A after its first two cores
   (both 236); the test checks the rule. `engine/tests/sequence_file.rs`: round trips, keys
   with their path, oversized, binary, newer and malformed files.
2. **(code) Parsers**: the report lines of Mlucas, the YAML log of OpenDCDiag read while it is
   written (the parser is settled here), the lines of `cautes-ramtest` from the golden file of M2.
   Unknown lines are counted, sizes are capped, nothing panics. The fixtures are recorded from the
   engines in the Devel Flatpak. Done when: DW, plus fixtures for a pass, a failure, a round-off
   error, truncated output and garbage each map to the expected events, and no input makes a parser
   panic (property tests). **Done** on 2026-12-04: `engine::driver` with `stream` (the capped line
   reader and the ring buffer for text kept for diagnosis), `mlucas`, `opendcdiag` (an
   incremental line parser, not a YAML library, settled here and written into
   [architecture.md](../architecture.md#engine-drivers)) and `ramtest` (protocol version 1;
   `done.reason` kept apart from the exit status). Fixtures in `engine/tests/testdata/engines/`:
   a Mlucas pass and a round-off rejection and an OpenDCDiag pass and an all-skipped run recorded
   in the Devel Flatpak, Mlucas failures with `ERR_CARRY`, `ERR_ROUNDOFF` and
   `ERR_INCORRECT_RES64` from spike 5, an OpenDCDiag failure with a miscompare from spike 1c, a
   cut report and a cut log, and garbage; the worker's is its golden file.
   `engine/tests/parsers.rs` maps each to its events; `proptest` feeds random bytes in random
   pieces (no panic, no more than a line kept) and random cuts of the fixtures (the events of a
   cut are a prefix of the whole; a cut log has no `exit`); a failure after 30 MB of healthy
   output is reported by both line parsers. A last line without its newline is counted as cut and
   not parsed, so a log cut at `result: pa` gives no result.
3. **(code) Processes**: every engine runs under a guard, `cautes-engine-guard` (a binary of
   `engine`, installed in `libexec`), in a new process group of its own and a working directory
   below the run's temporary directory; the guard alone ends its engine (SIGTERM, the grace,
   SIGKILL, through pidfds), sweeps and reaps what the engine left, holds a shared lease on the
   engines lock for as long as any of its processes lives, and reports the engine's end on a status
   FIFO. The engines come from `libexec` with an override by environment variable; the report
   channel of Mlucas is a FIFO (settled here). No item of `engine` is `unsafe`: the workspace's deny
   stays in force everywhere but `ramtest`, and `meta` checks it. Done when: DW, plus the report
   FIFO carries Mlucas's reports in the Devel Flatpak, and outside Flatpak an engine and its
   grandchildren (one in its group, one after `setsid`) are gone after the thread that started the
   guard ends and after the test process is killed with SIGKILL, with the guard's failures, a stop
   while it starts and the engines lock covered as the plan of M3 lists. **Done** on 2026-12-04:
   `engine::process` (`Launch`, `Guarded`, `Report`, the status protocol and the `/proc` sweep) and
   `engine::process::guard`, written into
   [architecture.md](../architecture.md#starting-and-ending-processes) with the startup bound of 10
   s; `nix` (the signal mask) and `signal-hook` (caught SIGTERM and SIGHUP) beside `rustix`.
   `engine/tests/process.rs` runs `/bin/sh` engines: the outcome tells exit 1, SIGSEGV and a
   requested `term`; an engine ends on SIGTERM within the grace also when a launcher blocked and
   ignored SIGTERM and SIGHUP; `term` and `kill` leave no process in the group and none of the
   grandchildren, and a stop sent while the guard starts means it starts nothing; an owner killed
   with SIGKILL and a spawning thread that ends leave nothing; a guard killed before `ready` takes
   only its own engine, a guard killed after `ready` holds the lock through its engine until the
   cleanup, a paused guard whose owner died starts nothing, and a missing guard is an error; a
   report FIFO opened two seconds late, never opened, or written just before the exit is read
   completely; and the bundled Mlucas reports through the FIFO, strict in the Devel Flatpak's tests.
   The `meta` test `unsafe_items` refuses a real exception of `ramtest` copied into `engine`.
4. **(code) Fake engines**: a test binary that follows a script: pass, fail, exit, crash, hang,
   ignore a stop, garbage, flood, "hung but chattering" (no valid report, endless malformed lines),
   and for `cautes-ramtest` "valid `done`, then killed by a signal" and "valid `done`, then exit 2",
   neither of which is a completion. Done when: DW, plus each script behaves as written under a test
   that drives it directly. **Done** on 2026-12-04: `engine/src/bin/fake-engine.rs`, built only with
   the `test-util` feature (so never by Meson), speaks for each driver with the recorded fixtures
   and runs the scripts of the plan of M3 plus `run` (valid progress until stopped) and `exit-2`;
   the driver comes from the program's name, as a link in a fake `libexec`, and the script from
   `CAUTES_FAKE_SCRIPT`. `engine/tests/fake_engine.rs` drives every script under every driver it
   fits and reads the output back through the parsers: passes, failures (one written just before
   exit), an exit or a crash without an end, progress until a stop and a flood of more than 1000
   units in half a second, silence, a stop and SIGTERM ignored, garbage and chatter with no valid
   event, a child left in the group and one outside it, a report FIFO opened two seconds late or
   never, all tests skipped, a valid `done` then SIGKILL, and `swap`.
5. **(code) Supervisor**: one thread waiting on all pipes and children through `async-io` (settled
   here), the bound of the watchdog per computation size (settled here), the three drivers (Mlucas,
   OpenDCDiag, `cautes-ramtest`), a restart after an error unless the run stops at the first error,
   the stopping state, a fake clock, the sampler's input, the generation of a run, `RunEvent` out
   and commands in. Done when: DW, plus the matrix of scripts gives the expected events; "hung but
   chattering" ends as a hang, since malformed lines never feed the watchdog; "error, then stop, no
   answer within the bound, SIGKILL" ends Failed; 256 fake engines run and stop within the stop
   bound; and with the supervisor's process killed with SIGKILL (outside Flatpak), no fake engine is
   left after a short wait. **Done** on 2026-12-04: `engine::supervisor` (one thread per run waiting
   with `poll(2)` on every pipe, FIFO, status channel and guard, settled instead of `async-io`; at
   most 64 KiB per stream per turn), `supervisor::judge` (the termination table of the plan of M3,
   for the three drivers), `supervisor::event` (`RunEvent`, tagged with the generation and the run's
   clock) and `engine::lock` (`active-run.lock` and `engines.lock` in `$XDG_RUNTIME_DIR/cautes/`).
   The bounds are in [architecture.md](../architecture.md#the-supervisor) with their measurements:
   the Mlucas watchdog of 12, 30 and 35 s from the slowest radix set under an all-core load on the
   development machine, times 4 (laptop 2 deferred by the user to a later task), the OpenDCDiag
   deadline `-T` plus 60 s and 360 s without a new test, 5 s of worker silence, a grace of 5 s.
   `engine/tests/supervisor.rs` runs the matrix of fake scripts under the three drivers, stops
   within their bounds (a flood among them, its valid output past every cap parsed; an error then an
   unanswered stop ends Failed), Short of Memory stopping the CPU load, the first error stopping the
   run, the rotation and the restart after an error, Core by Core in turn order, a hang decided on a
   fake clock, kernel counters, 256 engines, a supervisor killed with SIGKILL leaving no engine and
   no overlapping start, two racing starts, and two launches of the installed Devel Flatpak
   contending for the same lock. A Mlucas that verifies nothing is ended within the watchdog, a CPU
   failing three times in a row is not started again, and a kernel error fails the unit `Machine`
   and stops a run set to stop at the first error. The fake engine gained `fail-then-ignore-stop`
   and `skip-only`.
6. **(code) `RunState`**: phases, the states of the CPUs, error kinds with temperature and clock,
   throttling events, sequence steps, verdicts, all through `RunState::apply(&RunEvent)`. Done when:
   DW, plus a property test shows that Failed never changes back. **Done** on 2026-12-04:
   `engine::state` (`RunState`, `Setup` with a `Layout` per step, the CPU states, the errors with
   their temperature and clock, the event log as data, the steps with their verdicts, the outcome
   and its "then …"), described in [architecture.md](../architecture.md#verdicts-and-state). The
   supervisor now reports Core by Core turns and the worker taking its memory, and a stop says
   whether "Stop", the window or quitting asked for it; `Interrupted` is the loader's. A step that
   proved nothing is Aborted, "Nothing verified" (the user's choice). `engine/tests/state.rs` tests
   rules 17 (a failed step ending a sequence that stops, going on, the first-error override, skipped
   steps), 22, 24, 25 and 33, the moment of an error, throttling, Preparing, a run interrupted after
   an error, and a property test over random event sequences that a failed run, step or CPU never
   changes back; the supervisor's Core by Core test feeds its real events to a `RunState`. The memory
   worker's rounds, open then, are logged since M4b (`EventKind::MemoryRound`, `47cc805`).
7. **(code) Safety stops and warnings before the start**, as pure functions over samples. Done when:
   DW, plus each stop fires at the right sample of a recorded series and none fires on the
   recordings of [spike 3](research/spikes/05-cpu-heat.md); and cases for the worker's status 3
   (Aborted, "Short of Memory"), for a switch to battery with the preference off (an event, and the
   run goes on), and for a safety stop after a recorded error (the verdict stays Failed, as
   [ui.md](ui.md) says). **Done** on 2026-12-04: `engine::safety` (the limit in force, the reported
   limit as the lowest plausible `crit` else `max` of the processor's sensors, the battery, a
   `Watch` the supervisor runs on every sample while the run prepares and runs, and the warnings
   before a start), described in [architecture.md](../architecture.md#safety-stops-and-warnings);
   the thresholds of a busy processor (more than a quarter of all logical CPUs over the last 10 s)
   and of little memory (the default size below a quarter of all memory) are written into
   [ui.md](ui.md). The recordings of spike 3 are in `engine/tests/testdata/series/` with a README.
   The worker's status 3 is now the safety stop Short of Memory, and a switch to battery with the
   preference off the event `SwitchedToBattery`. `engine/tests/safety.rs` covers the three paths of
   the limit, a stop at the first sample at the limit of a constructed series and of two recordings,
   no stop on any recording at 95 °C or the reported 100 °C, the reported limit on the captures, the
   battery and the warnings; `engine/tests/supervisor.rs` stops a memory run while it prepares by
   each path of the limit, and turns status 3 into Aborted, Short of Memory, or Failed "then
   aborted" after an error. The warning does not name the busiest programs, which needs a reading
   of `/proc` that `machine` lacks: an accepted gap of `1.0.0` (see "After `1.0.0`").
8. **(code) Run record**: the writer with its flush policy, versioned formats, replay, and
   `result.json` published by an atomic replace. A record whose `result.json` is missing or cannot
   be parsed, and whose directory no live run holds (by a lock the supervisor takes), ended without
   a result: it is Interrupted, or Failed "then interrupted" when an error was already recorded
   (rule 47 of [ui.md](ui.md)). Done when: DW, plus replay gives the live state; eight simulated
   hours on 32 CPUs stay within a few MB; a locked directory is shown as live, not as Interrupted;
   and a `result.json` that cannot be parsed and a journal cut at every line all load as ended
   without a result, never as a load error: Interrupted when cut before the first error, Failed
   "then interrupted" when cut after it, and in both cases with the time and the step where the run
   ended. **Done** on 2026-12-04: `engine::record` (`Recorder` with its writer thread and `Sink`,
   `RunInfo`, the journal's `Line`s, `ResultFile`, `load`), described in
   [architecture.md](../architecture.md#the-run-record): checkpoints every 10 s and errors synced,
   `samples.csv` flushed every 10 lines, a save bound of 5 s. The record is written by whoever runs
   the test, not by the supervisor, since a sequence is several starts of the supervisor and one
   record; so that the journal needs no samples, the supervisor now stamps each error with the
   package temperature and the CPU's clock and reports throttling as `Throttled`, and `RunState`
   reads no sample. `engine/tests/record.rs`: a real run with an error replays to the live state;
   eight simulated hours on 32 CPUs write 2.4 MB of journal and 2.6 MB of samples; a locked record
   loads as live; a journal cut at every byte of its last records, with a `result.json` that does
   not parse, loads as Interrupted before the error and Failed "then interrupted" after it, with
   time and step; a writer that never returns holds up neither a temperature stop (every engine
   ended within the stop bound) nor the end (`finish` returns within its bound, the lock is
   released, a next run starts); and a writer released after the bound publishes the verdict already
   reported and changes no other file; a writer slow until it recovers loses routine lines but no
   error and no end; two channels of one identity keep their own columns of `samples.csv`.
   `engine/tests/supervisor.rs` checks that `Throttled` comes when an episode ends and at the
   run's end. The harness's part (printing the save failure and exiting within the bound) is task
   9's.
9. **(code) Harness**: the commands `run`, `replay` and `machine`; the events are printed and the
   record is written. Done when: DW, plus on each architecture, every test kind the machine supports
   except Cooling runs from the harness in the Devel Flatpak, and its record replays to the same
   verdict; on aarch64 the Processor Diagnostic is refused with its reason. Until task 10, Cooling
   runs for a fixed duration. **Done** on 2026-12-05: `cautes harness run` (a kind or `--sequence`),
   `replay` and `machine` ([architecture.md](../architecture.md#the-harness)), over
   `engine::session`, which plans the steps, runs each start of the supervisor with the live sampler
   into one record and is what the application will use ([A run](../architecture.md#a-run)).
   `scripts/harness-check.sh` (`make harness-check`, and a step of the Devel Flatpak job on a
   dispatch of CI) runs every kind in the Devel Flatpak, then a sequence of two steps, and replays
   each record. On the 5950X every kind passed, Cooling included (20 s), and replayed to the same
   verdict; on GitHub's runners (CI run 47508321064) every kind passed on x86-64 and aarch64 but
   Cooling, refused for want of a temperature sensor, and the Processor Diagnostic on aarch64,
   refused with "This one is not an x86 processor". Found on the way: on aarch64 Mlucas halted
   with `ERR_ROUNDOFF` on every radix set with the leading radix 128 or 1024 from 128K up, so
   Medium and Large failed on a healthy machine; `mlucas-asimd` got one passing radix set per
   process there (`-radset`, measured on the runner) until 2026-12-07, when the fix of Mlucas
   issue 407 (patch 0004) gave it every radix set back, shown by `make radix-sweep`
   ([architecture.md](../architecture.md#engine-drivers)). And a memory worker whose time ended
   before its first round (`complete` with 0 rounds) was judged a worker end; it is "Nothing
   verified" now, the rule of task 6. `engine/tests/session.rs` covers a sequence with a skipped
   step replaying to its verdict, a stop ending the sequence, and a refusal before any record.
10. **(code) Cooling result**, in two steps. First the classification of a series: limited by
    temperature, by power or by clock, tested on the series of spike 3 (temperature on the desktop,
    power on the laptop). Then, with the full-length recordings that "By hand" takes with the
    harness, the settling rule on the slowest chosen sensor, with the maximum time of rule 23 of
    [ui.md](ui.md). Done when: DW, plus the series of the desktop is classified as limited by
    temperature without a limit or a throttle counter in its input; the full-length recordings
    settle on the chosen sensor at the time a person reads off the curve; a recording cut before
    that reaches the maximum and gives "did not settle", with a pass when there were no errors; and
    the Cooling test ends by itself through the harness. **Done** on 2026-12-05: `engine::cooling`
    ([architecture.md](../architecture.md#the-cooling-result)): `classify` names the limit from the
    package temperature and the mean clock, with the limit and the throttle counters where the
    kernel has them; `Settling` ends a Cooling test once every temperature it follows has risen by
    at most 0.5 °C between two windows of 5 min, through a new `Settled` event; `Analysis` gives
    the result, which the harness prints, and `--seconds` is Cooling's maximum there. The series of
    spike 3 classify as the spike found them, the desktop's from behaviour alone; the recordings of
    "By hand" (`engine/tests/testdata/cooling`) settle where their curves read, laptop 1 after 15.6
    min and the desktop after 40.2 min, and cut before that they do not;
    `engine/tests/supervisor.rs` checks that a settled test ends by itself and passes, and one that
    does not settle passes at its maximum. Both machines ended Cooling by themselves through the
    harness. Automatic leaves out the temperatures of graphics cards, which follow the card's own
    load.

**Done when** every test kind the machine supports runs from the harness in the Devel Flatpak and
leaves a record that replays to the same verdict (on aarch64 the Processor Diagnostic is refused
with its reason); the supervisor handles 256 fake engines; the fault-injection campaign of
[spike 5](research/spikes/07-engine-modules.md#validation-by-fault-injection), its scripts pointed
at the harness, gives the same detections through the supervisor as it gave through the exit
status; a record cut at any line loads as Interrupted, or as Failed "then interrupted" when cut
after an error.

**By hand**: the cooling test, through the harness of task 9, on the development machine (limited
by temperature) and on a laptop (limited by power), run until the slowest sensor settles; the
recordings become the test data of task 10. A safety stop by unplugging a laptop.

**Accepted** on 2026-12-05. Every kind runs from the harness in the Devel Flatpak and replays to its
verdict (`make harness-check` on the 5950X, CI run 47508321064 on both architectures, Processor
Diagnostic refused on aarch64); 256 fake engines run and stop within the bound
(`engine/tests/supervisor.rs`); a cut record loads as Interrupted, or Failed "then interrupted"
(`engine/tests/record.rs`). Fault injection through the supervisor: `cautes harness trial` runs a
trial of spike 5 through the real supervisor and prints the raw evidence beside its outcome, and
the campaign (`scripts/campaign/`, [architecture.md](../architecture.md#the-harness)) judges each
trial again with a reference classifier written apart; `make campaign-prove` shows the
comparison works (the fake's four scripts, a pass then exit 2, a mislabelled trial caught), and
on the 5950X all 288 trials of both builds agreed, with totals near the spike's. By hand: the
Cooling recordings of task 10 on the desktop and laptop 1, and the safety stop on laptop 1, whose
run, unplugged 89 s in, stopped as "Aborted, safety: battery" with its 20 engines ended within
40 ms and its record replaying to that verdict. The watchdog measurements on laptop 2 stay open:
the laptop waits for replacement parts, and the user chose on 2026-12-05 to close M3 without
them. Made in M8 (2026-12-17): All Cores at each size for 420 s through the harness on laptop 2
(i7-6600U, 4 logical CPUs, `mlucas-avx2`), all three passed. The longest wait between two verified
outputs of one process, the first pass's radix-set search included, was 0.82 s up to 32K (bound
12 s), 5.48 s up to 256K (bound 30 s) and 10.93 s above, at 512K (bound 35 s).

## M4a: the window and the Test view

- The application object, single instance, settings, the window with its four views, three of them
  placeholders.
- The demo mode over the machines A to E of the brief: A, B and C from the recordings of M1, D (the
  workstation with 128 logical CPUs) and E (the virtual machine) as trees built by hand. It takes a
  fixed time and a fixed style, so that it can capture the window into images on a headless
  compositor, as the screenshot mode of GX52 does; the captures check the states of this milestone
  and of M4b, and become the screenshots of M5.
- The first code without GTK of the rule "Words without GTK": durations, estimates, the names and
  descriptions of the tests and the reasons a test is unavailable.
- The Test view: the quick check, the tests with their pages of options, the warnings before a
  start, the dialog for choosing logical CPUs or cores, sequences and their editor, and the card
  for an interrupted run, read from the run records of M3.

**Done when** the states 1 to 4 and 13 of section 13 of the brief can be shown in the demo mode on
each of the five machines, and state 14 on E, the one machine it shows on (ui.md 675 to 760), wide
and narrow, light and dark, and captured; and on the development
machine "Start" builds the request of `engine::session` that the harness would build for the same
options, warnings included. Starting the run is M4b's.

The tasks of the plan of M4a, with their results:

1. **Words without GTK.** `src/i18n.rs` with `gettext_f` and `ngettext_f`, `src/time.rs` for
   the wall time and the local zone, and `src/words/`. **Done** on 2026-12-05: the formats of
   rules 1 to 3 (durations, estimates in whole minutes, relative dates, temperatures, sizes,
   grouped numbers with the language's separators, "—"), lists of cores and logical CPUs,
   ordinals, the six tests' titles, summaries, descriptions and engine lines, every
   `Unavailable` by an exhaustive match, every `Warning`, the sequences' names, subtitles, step
   summaries and total lines, and the card for an interrupted run. Unit tests compare every
   English string with ui.md, line by line, and the dates in Europe/Berlin across midnight and
   the change from summer time of 26 October 2025. The `words_without_gtk` meta-test fails on a
   GTK path in a scratch copy of `src/words/`; the `translations` meta-test extracts a sample
   with xgettext and the keywords of `po/meson.build` (both forms of `ngettext_f`), and checks
   that every string literal the listed Rust sources pass to a gettext function reaches the
   catalogue, with xgettext 0.23 (Rust read as C) and 1.0 (Rust) alike. Settled in ui.md: the
   wording of `NoMlucasBuild`, that the busy warning names no programs (its samples carry
   none), and what a sequence with no step available here says instead of an estimate. The
   window uses none of it yet: the modules carry an `expect(dead_code)` until task 2.
2. **The application shell.** **Done** on 2026-12-05: the window of ui.md 212 to 280 (a navigation
   view whose root page "main" holds the header bar, a banner for M4b, the four views in an
   `AdwViewStack` and the bottom bar), the switcher in the header bar when wide and the bar at the
   bottom with the view's title in the header bar below 600 sp (one `AdwBreakpoint`), the primary
   menu with "Quit" only (M6 adds the rest), Alt+1 to Alt+4, Ctrl+W and Ctrl+Q, none acting while
   a dialog is open (rule 7); the Test view as a widget of its own in its 920 px clamp, the other
   views as empty placeholders in 1180 px clamps; the default size of 1220 by 720 settled in
   ui.md; `data/resources/style.css` with the quick-check tile, the round badge and the cells of
   the CPU chooser in libadwaita's colours; the symbolic icons of the prototype, its state glyphs
   turned from strokes into filled outlines, in the resource bundle; `src/paths.rs`; and the
   keys of the Test view in the schema, typed in `src/settings.rs` and listed in architecture.md
   ("The keys of the Test view"). The settings test compiles the real schema with `--strict` and
   reads every default on the memory backend. A second launch presents the first window and
   exits 0. The setup and sequence pages' 760 px clamp comes with those pages (tasks 9 and 10).
3. **The machine and the facts behind the Test view.** **Done** on 2026-12-05:
   `src/machine_source.rs` (an enum, live only until task 5: the facts once, the free memory and the
   active-run lock at each refresh), `src/conditions.rs` (the conditions of the warnings, refreshed
   every second while a Start is reachable, with tickets that drop a stale answer; the sampler
   forwarded into an `async-channel` and stopped with the application; power saver from
   `GPowerProfileMonitor`), `src/history_index.rs` and `src/sequences.rs` with its queue. `RunInfo`
   gains an optional `origin`, set by the harness and written to `run.json`, format 1 unchanged; the
   dismissed interrupted run is the GSettings key `dismissed-interrupted-run`. Unit tests: the
   history scan on records made with `Recorder` (a one-step user sequence of All Cores is no All
   Cores run, an interrupted Quick Check is the last Quick Check, an older record without origin
   gives no caption but becomes the card, a broken record is skipped, a dismissal holds, a newer
   completed run hides the card); the queue (the last of several edits written once, a write error
   logged, a broken file untouched, edit then delete with the save held by a test hook, a delete
   before the first save, a failed delete reported with the last edit kept, the stable files byte
   for byte unchanged by Devel); the conditions (a read in flight when they go inactive dropped, the
   forwarding thread ending with its sender, a lock taken by another process and `MemAvailable`
   crossing the threshold both ways seen within the refresh period, nothing read while inactive).
4. **The demo machines D and E.** **Done** on 2026-12-05: `machine::test_util::demo` builds the
   workstation and the virtual machine as trees with what ui.md shows of them: on D 2 packages of
   32 cores and 2 threads, four core complexes of 8 cores with 32 MiB of level 3 cache per package,
   256 GiB with 241 free, `P1-DIMMA1` to `P2-DIMMH1` with A, C, E and G filled, a Tctl per package
   and no limit, the power sensor "Processors", the board's nct6779, two `amd64_edac` controllers,
   the microcode 0x0a0011d5, 106 flags and no core ranking; on E 2 CPUs with the 41 flags of ui.md
   and no AVX, 4.0 GiB with 2.9 free, and no sensors, clocks, caches or module information. The
   `built` test publishes them through the capture tool, validation included, to
   `machine/tests/testdata/built/{workstation,virtual-machine}/` and fails when the committed copy
   differs (`CAUTES_BLESS=1` rewrites it); their replays give those values, and `Plan::new` refuses
   the Processor Diagnostic ("This one has SSE2 only.") and Cooling ("Needs a processor temperature
   sensor, and this machine has none.") on E and plans every test on D. The validation now knows a
   microcode revision in `/proc/cpuinfo` and the snapshot as public: it refused D's, which is a real
   EPYC 7543's, and would have refused a capture of one. Settled here: ui.md is followed where the
   plan said "two cache groups per package" for D; the brief's machine has four.
5. **The demo mode.** **Done** on 2026-12-05: `cautes demo [--machine a|b|c|d|e] [--state <n>]`
   (`src/demo/`), refused by a release build and without `GSETTINGS_BACKEND=memory`, runs the
   window on the machine's recording with a fixed time, a temporary root and `NON_UNIQUE`; the
   recordings are installed for the Devel profile only and the stable check refuses them. The
   history of the review, the interrupted run of state 13 and "Undervolt Check" are written through
   `Recorder` and `sequence::file::save`. The "Demo" section of the primary menu holds property
   actions for the machine, the 19 states, the four switches, the narrow window and the style;
   applying a state resets the base and seeds the machine's history off the main thread with a
   ticket. Unit tests: the arguments (a release build refuses), the refusal without the memory
   backend before anything is set, the fixed time and the session's own directories, every
   recording loading, the seeded records of the five machines loading with `record::load` to the
   verdicts and durations written and giving the Test view its card and its last Quick Check,
   "Undervolt Check" written once, and each action changing what it names. Settled here: the demo's
   menu speaks English only, as the harness does. `make demo-check` runs the real application and
   window on a private headless weston: the "Demo" section leads the primary menu, two quick
   machine choices end on the second with its history alone (the reseeding jobs run one at a
   time, the superseded one touching nothing), state 1 empties the history, and the narrow window
   and the style change the window and libadwaita. Switching from the menu by hand is still to do;
in M8 it was not made apart from the maintainer's short smoke test, an accepted gap moved to
"After `1.0.0`".
6. **Capture of the demo.** **Done** on 2026-12-05: `cautes demo --capture <dir>`
   (`src/demo/capture/`) with GX52's pure driver, its readiness by named conditions and
   `save_png` taken over; one manifest lists each state with the machines it applies to, and
   checking it rejects a machine the state never shows on, a state of a later milestone and a
   state listed twice. Every shot is wide (1220 × 856) or narrow (400 × 820), light or dark, named
   `<state>-<machine>-<width>-<style>.png`, and its readiness checks the machine and the state it
   names. `--list-shots` prints the names and `--never-ready` adds a shot that is never ready.
   `make demo-capture` runs the installed Devel Flatpak on a private headless weston in a private
   D-Bus session into `_demo/captures/` and fails unless every listed shot exists. Unit tests: the
   driver's (a shot never ready fails with its condition, the run's deadline, an input out of
   order), the manifest's (each state on its machines, four shots a machine in order, a machine
   the state excludes and a later milestone rejected), the arguments. The manifest holds the shell
   of the window, state 2, on the five machines: 20 shots; two runs gave byte-identical files, and
   `--never-ready` made the script exit 1 naming the shot and its condition. The "Done when" of
   M4a is corrected to state 14 on E only.
7. **The Test view.** **Done** on 2026-12-06: the view in a 920 clamp with the card for an
   interrupted run (`InterruptedCard`), the quick-check card (`QuickCheckCard`), each with its own
   Blueprint template, and the groups "Tests" and "Sequences", built by one load off the main
   thread under a ticket into a plain model (`src/test_view_model.rs`; the history's own scanner
   of task 3 is folded into it). The card's pairs are those the record holds: the test, when the
   log ended, where the run was, and the last package temperature, clock and core voltage, named
   as the record's snapshot names their sensors; the demo's interrupted run now ends with a turn
   (Core 5 on A) and a sample of the recording, so its checkpoint has values. "Dismiss" stores the
   record; "Open Result" arrives with the result page in M6, and the pinned sensors of ui.md 944
   with pinning in M6, as an optional field of the checkpoint that older records lack. The rows:
   six tests with their summary and "Last run: …", or "Not available on this machine. {reason}"
   with `action-unavailable`; the built-in and the user's sequences with their subtitles and the
   sequence menu, whose "Duplicate" saves a copy and shows its toast and whose "Delete" goes
   through its alert. Opening a test's setup page (task 9), a sequence's page (task 10) and every
   Start (task 11) only log until those tasks. The narrow layout of ui.md 608 to 614 comes from the
   window's breakpoint through the view's `narrow` property. Unit tests without a display: the
   words of the cards and rows, the row models (subtitle, last run, unavailable; E's Diagnostic and
   Cooling with their reasons), the card of the demo's interrupted run on A and E. `make
   demo-check` dismisses the card for good, duplicates a sequence whose name looks like markup
   ("Tom & Jerry <b>", shown as text in its toast) and deletes the copy through its alert. The
   capture's manifest adds states 1, 2 and 13 on the five machines: 60 shots, two
   Flatpak runs byte-identical; checked by hand against ui.md on A and E, wide and narrow. The
   estimates are `engine::estimate`'s in whole minutes (rule 3), not the prototype's examples:
   the Quick Check is about 13 min on A where ui.md says 12 min 11 s, and about 35 min on D, whose
   memory round covers 241 GiB, where ui.md says 16 min 31 s.
8. **The dialog for choosing logical CPUs or cores.** **Done** on 2026-12-06: `CpuChooser`, an
   `AdwDialog` with its own template, in the two modes of ui.md 1350 to 1410. The map is built
   from `src/cpu_map.rs`, a layout without GTK that M4b's live map shares. Its cells are toggle
   buttons with the shape, the number and the label of ui.md, grouped in core boxes, groups and
   packages, in the small form from 24 cores, with the legend. A click takes effect at once,
   updates the status, announces it and emits `changed`. What may be chosen comes from the
   process's affinity mask (`src/cpu_choice.rs`), and the counts, the reset and the limits count
   only that. Settled in ui.md: a CPU outside the mask reads "Outside the CPUs Cautes may use". A
   saved choice that leaves nothing to test opens as "All" or "None skipped". D's caption follows
   A's rule. The grouping on the five machines is tested: A's two core complexes, B's performance
   cores and two efficiency clusters with "P" and "E" and their numbers 0, 4, 8 …, C's one group,
   D's two packages of four core complexes in the small form, and E's "Virtual processors". The
   selection is tested too: the last selectable CPU stays, the last core that can be tested
   stays, a click skips both threads of a core, "Select All" and "Skip None". A walk of 400
   scrambled clicks and resets plans All Cores, Processor Diagnostic and Core by Core, one thread
   and both, after every click without `NoCpus`, on A, B and D and on A restricted to CPU 3.
   `make demo-check` opens the real dialog on D: a key press and a click switch a CPU, the reset
   brings every CPU back, a click skips core 0 of package 1, and "Done" closes it. Its shots
   (`CAUTES_CHECK_SHOTS`) were checked by hand on A, B, D and E, light and dark, wide and narrow.
   The setup page of task 9 opens the dialog; until then its modules carry an `expect(dead_code)`.
   Orca reading a cell on D is the maintainer's hands-on check.
9. **The setup page of a test.** **Done** on 2026-12-06: `SetupPage`, an `AdwNavigationPage` with
   its own template, over a model without GTK, `Setup` in `src/setup_model.rs`, next to
   `test_view_model.rs` rather than in a `src/model/` of its own. The page shows ui.md 1132 to
   1350: the introduction with the engine line of the built engines, "Duration" (Cooling's form
   with "Settled When" listing every temperature with a value), "Processor" (rule 15),
   "Core by Core" (rules 13 and 14, "Preferred cores first" only where the system ranks the
   cores), "Memory" (rules 11 and 12, the pattern tests with their order, the last one on staying
   on) and "Safety and Errors" (the three forms of the temperature stop, the unit, the
   preferences of task 2). An unavailable test shows only its status page, without "Start".
   Every edit goes through `engine::test`; `Test::with_options` is new and keeps the length and
   what rule 17 brings back. "Before You Start" and "Start" come with task 11, and step mode's
   page with task 10. The dialog of task 8 opens from "Choose…", and a saved choice it replaces is
   stored back. `Setup` is tested for every kind on the five machines: the groups and rows,
   defaults and estimates equal to the engine's, the ranges, the Run row's choices, the
   instruction sets, the order and its ranking, the memory rows, the pattern tests, the sensors
   of "Settled When" (22, 21, 10, 4 and none), the three forms of the stop, and Memory set to 8
   rounds, then Until stopped, then a pattern edited, then a step appended, giving back 8 rounds.
   The values that come from the recordings differ from ui.md's samples, as the estimates of task
   7 did: A's memory reads 26.1 GiB free of 60.7 GiB, not 34.2 of 64.0; B ranks its cores 64 to 61
   and 37, not 70 to 66 and 41; and E's Processor and Memory takes 1 GiB at most, the headroom of
   rule 12 being 1 GiB there. The memory engine's version is the application's, "0.0.0" until the
   release sets one. The capture adds state 3 on the five machines and state 14 on E: 84 shots.
   `make demo-check` opens Core by Core on A, changes "Run" and sees its estimate, and finds the
   Processor Diagnostic unavailable on E. It now shows its window, because a key press reaches
   only a realized widget, with `GSK_RENDERER=cairo` as the capture has, since Vulkan warned at
   the window's end on the headless compositor. The rows were checked by hand on A, B and E in its
   shots (`CAUTES_CHECK_SHOTS`). The low findings of task 8's review are fixed here: a replaced
   choice is reported, a list of every CPU reads "All", and the legend is a group. The engine's
   option ranges are public now, and the spin rows take theirs from `Setup`, tested against
   them. A setup page opens only for the last request, while the main page is still shown, and
   `make demo-check` sees two quick requests open the second page only and a request overtaken by
   Alt+2 open none. The pattern rows are updated in place, so a key press keeps its focus, and on
   D "Cores to Skip" names the package.
10. **Sequences and their editor.** **Done** on 2026-12-06: `SequencePage`, an
    `AdwNavigationPage` with its own template, over `Editor` in `src/sequence_model.rs`, next to
    `setup_model.rs`. The page shows ui.md 1436 to 1520: a built-in sequence read-only under its
    card, whose "Duplicate" saves the copy and opens its page, as "New Sequence" now does; for the
    user's own the row "Name" (the title follows it, a name is saved at once, and rule 19 settles
    it when the window pops the page or closes), the steps in a `GtkListBox` with drag and drop on
    the whole row (dimmed while dragged, a line in the accent colour at the top or bottom edge
    where it lands) and the step menu ("Options…", "Move Up", "Move Down", "Remove", each enabled
    where it applies, the focus following the step), "Add Step" with the tests unavailable here
    disabled, the total line, "Repeat" (1 to `Repeat::MAX`, new in the engine), "When a Step
    Fails" and "Delete Sequence", whose alert returns to the main page with the toast "Sequence
    deleted", as the row's "Delete" now does. "Options…" pushes the setup page in step mode;
    its changes are stored in the step at once and saved through the queue of task 3, like every
    edit, and a deleted sequence's page saves nothing more. `Setup::set_last` is gone: a step
    changes place only on the sequence page, where `Sequence` gives a step that stops being the
    last its end. "Start" logs until task 11. Settled in ui.md: the other names include the
    built-in ones as shown, and a name holds at most 200 characters. Unit tests without a display:
    the steps and the total on A, E's skipped Processor Diagnostic left out of the estimate, no
    "Start" when no step runs, moves by the menu and by drops, adding and removing down to one
    step, until stopped only last (appended after, moved first, stored into an earlier step), the
    name settled against built-in and the user's names, the built-in sequence refusing every
    edit, opening a page by its id, and an edited sequence saved with `file::save` and read back
    equal with `file::load`. `make demo-check` opens state 4 on E, then on A edits a new
    sequence through "Add Step", "Move Up" (the focus on the moved step's menu), a drop, "Remove"
    and a step's options, renames it "Quick Check" and finds "Quick Check (2)" in its file and the
    Test view once the page is left, sees "Overnight" read-only, and deletes the sequence from its
    page, which stays deleted after the queue's delay. The capture adds state 4 on the five
    machines: 104 shots, byte-identical in two runs; A reads "About 2 h 04 min in all, 2 times
    through." as ui.md does, and E "About 38 min in all, 2 times through. One step is skipped on
    this machine." Dragging with the mouse is the maintainer's hands-on check: the headless
    compositor has no pointer, so the check drives the drop itself.
11. **Warnings and Start.** **Done** on 2026-12-06: `src/start.rs`, without GTK, prepares every
    start for the window and the harness alike: `StartInput` (the test or the sequence, its
    origin, the safety settings resolved against the machine, a span only the harness sets) and
    `start::prepare`, which gives the request of `engine::session` and its warnings on the
    conditions `MachineSource::gather` collects. The setup page shows "Before You Start" and starts
    at once; the quick-check card, Ctrl+Return, a sequence's menu and its page open the alert
    "Start with warnings" when a warning applies. The lock is read again when a start is prepared
    and when "Start Anyway" is chosen, and a run that began meanwhile gives the toast "A test is
    already running". "Start" logs the request at the debug level until M4b. The harness gains
    `--dry-run`, `--demo` and `--condition`, `--built-in`, and a flag for every option of the
    setup page it could not express (architecture.md, "The harness"); its existing flags keep their
    form. The engine's request types serialise for the line. Unit tests: on the five demo machines,
    with no condition, each alone and all four, and four sets of preferences (one with a limit of
    93.3 °C, 200 °F stored to a tenth, which `--temperature-limit` now takes), the window's
    `Prepared` equals the dry run's for each kind's defaults, a set of changed options per kind,
    both built-in sequences and a user's sequence (1560 comparisons); the spans of `make
    harness-check` give the requests they gave before; the new options are parsed and refused where
    they do not apply, a length on Cooling included; and a start is refused as the session would
    refuse it, though only its steps are planned, so the sequence page asks at each edit. `make
    harness-check` runs three dry runs of the installed binary against `tests/prepared/`, which a
    unit test checks against the window. `make demo-check` sees the
    warnings of state 5 on A, a sequence of the Processor Diagnostic alone without "Start" on E,
    and the unavailable Diagnostic's Start action disabled. Its second part
    (`src/start_check.rs`) runs the real window on this machine, with every engine present as far
    as the inventory looks: the requests of All Cores for 15 minutes and of the Quick Check equal
    those of `--dry-run`, with neither a load nor a run warned of; with busy loops on half of the
    logical CPUs both warn of the load; a run lock taken while the alert is open refuses "Start
    Anyway" with the toast; and with the lock held both warn of the run and the alert opens with
    "Start Anyway" disabled. The lock is taken by the check itself, as a run takes it, since the
    host has no engines to run. The check found the setup page's "Start" action enabled for a test
    that cannot run here, its button only hidden: the action is now disabled with it, as the
    sequence page's is. The capture adds state 5 on the five machines, All Cores with Power Saver
    on, B and C on battery and A, D and E loaded: 124 shots. Its first run drew three dark shots of
    state 5 blank, because the page rebuilt its warning rows at every poll of the conditions; the
    rows are now updated in place, so a poll that changes nothing redraws nothing, and two more
    runs were byte-identical to each other and to the good run before. A start asked for while
    another is prepared or waits in its alert is ignored (`make demo-check` presses Ctrl+Return
    twice and sees one alert at most), and one prepared for a machine the view no longer shows is
    dropped. The dry run lets the main context run while it samples, and reads the power profile
    at the end. The low findings of task 10's review are fixed here too: "Add Step" stops at the
    sequence's limit of steps, a new sequence's page opens only over the page it was asked from,
    and a sequence's pages save nothing while its deletion is pending; should it fail, a page
    saves what it held back meanwhile, such as a name settled when it was left.

## M4b: the run

- The bridge between `engine::session` and the window: the run on a thread of its own, its events
  on the main loop, events of an old generation dropped, "Stop" as a command; the scripted runs of
  the demo mode through the same bridge.
- The run: phases, the header card, verdict, steps strip, CPU map, package and memory cards, pinned
  sensors, graph over time, errors and the bit histogram, events; stopping; the result, the Cooling
  result card and the safety stops. Whether a cell of the CPU map is a widget of its own on machines
  with hundreds of CPUs, or the map draws itself, is settled here, on machine D.

**Done when** the states 5 to 12 of section 13 of the brief, and the cases of its data that concern
a run (a value missing, a limit that is unknown, a result inferred and not measured), can be shown
in the demo mode on each of the five machines, wide and narrow, light and dark, and captured; and a
real test can be started, watched, stopped and read on the development machine. State 15, the
window closed during a run, is M7's.

**Result** on 2026-12-08, written from its pull request (#14, merged as `75d758d`): the bridge
`StressRun` from the engine's session to the window, with view models without GTK
(`src/run_view_model/`) and every word of a run in `src/words/run/`, checked against ui.md by unit
tests; the run view (header, verdict, steps strip, a CPU map with a widget per cell, the package,
memory and pinned sensors cards, the graph over time, the errors with the bit histogram, the events,
and once the run is done "Sensors During the Run", "Parameters", "Hardware and Versions" and the
cooling result); the engine telling the window why a run stopped, its memory rounds and
self-tests; the demo's scripted runs, captured in 488 shots, byte-identical on two runs. `make
verify`, `make check`, `make demo-check`, `make smoke-test`, `make harness-check`, `make
campaign-prove` and `make flatpak-build-stable` passed. Left by hand at the merge: a review of the
captures, Orca on the run view, frame timings under load, and real runs in the installed Devel
Flatpak; all four are part of M8's checks by hand (task 8 and the gate). In M8 real runs were made
in the installed Devel Flatpak (M8's Result, M7.5); the review of the captures is the first item of
the gate for `1.0.0`; Orca on the run view and the frame timings under load were not made, an
accepted gap moved to "After `1.0.0`".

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

**Result** on 2026-12-16: the pipeline, the metainfo and the scripts are in `rust-rewrite`, and its
dry run of `0.99.0` passed on 2026-12-09, but `0.99.0` was never published, so "Done when" was
never met. The beta path is retired: the application is renamed Cautes with a new ID
(architecture.md, "Names"), and Flathub, which agreed to the rename in
[flathub/flathub#11461](https://github.com/flathub/flathub/issues/11461), takes a new ID as a new
submission. The first published release of the rewrite is therefore `1.0.0`, submitted as
`com.leinardi.Cautes` in M8 (release.md, "The submission of 1.0.0"); the scripts' first beta
(`make flathub-beta`) is never run.

## M6a: Sensors, Hardware and the dialogs

M6 was split on 2026-12-09, as M4 was: M6a brings the sensors, derived power and pinning (with
their parts in the run view and the run record), the Hardware view with "Copy as Text", the primary
menu, Preferences (the groups whose effect exists), Keyboard Shortcuts and About; M6b brings the
rest. The specification is ui.md: rules 1 to 9 and 35 to 45, "The Sensors and Hardware views",
"Primary menu", "Preferences dialog", "Keyboard Shortcuts dialog" and "About dialog".

The tasks, each **(code)**:

1. **The sensor settings.** `sensors.toml` (format 1: names, hidden sensors, pins, the derived
   pair) read with a size cap and written in order by one writer thread that holds the
   application while a write is pending; a file Cautes cannot read or does not understand is kept
   untouched.
2. **Derived power and pins in `machine` and the run record.** `machine::derived` (the pair's
   value, what is offered on a machine, the one eligibility rule for the processor's power
   channel, the battery's channels left out); the request's pins and power source, decided once
   at the start and kept in the run record as optional fields, with a narrow reader for older
   records; the pinned sensors' and the derived power's columns, and the pinned values in the
   checkpoint.
3. **The live sensor feed.** The application's sampler widened to every sensor, with session
   statistics and the five-minute ring for each, the derived value, the reset, and the demo's
   deterministic feed.
4. **The Sensors view.** Its view model and words, the pinned card, the Processor card, the
   devices' tables, renaming, hiding with Undo, pinning, fans at zero, and the "Power mode" row
   from what the sandbox can read.
5. **Derived power, pins in the run view, the interrupted card.** The Derived Power dialog and its
   four entry points; the package card's sentence, buttons, tag and caption, the pinned sensors'
   rows, the derived power line and the pinned panels of the graph, all from the run's record; a
   missing reading shown as missing; the interrupted card's last pinned values.
6. **The Hardware view and "Copy as Text".** Processor, instruction sets, memory, modules and
   slots, machine and versions; serial numbers only while the view's switch is on; the copied text
   as ui.md gives it.
7. **The primary menu, Preferences, Shortcuts, About.** Preferences has the groups "Units",
   "Safety Stops", "Errors" and "Sensors"; the groups whose effects come later arrive with them.
8. **The demo and its shots.** A view and a dialog dimension for `cautes demo` and the capture
   manifest, the scenarios `derived`, `hidden` and `fans`, and every combination of view,
   dialog and machine that exists, the others refused.

**Done when** the demo shows every combination of task 8's table, including the brief's data cases
"a sensor with no value right now" (A's Wi-Fi) and "a machine with no sensors at all" (E), and on
B to E the states where derived power is not offered. On the development machine, in the Devel
Flatpak: pins, names, hidden sensors and the derived pair survive a restart; a run shows them and
its record keeps them, so an interrupted run shows the pinned values; "Copy as Text" gives ui.md's
format with no serial number while the switch is off. On one laptop: the Sensors view on its
battery case, and the copied text with no serial numbers.

**By hand**: the checks on the development machine and on a laptop over SSH, the "Power mode"
row's sources (task 4) in the Devel Flatpak on both, and task 3's cost of the wider sampler:
`perf stat` over a minute, the application idle and with a run, before and after the change (it
needs `perf_event_paranoid` lowered, so it is one script with one `sudo`).

**Result** on 2026-12-12: the eight tasks are in pull request #17, green in CI. The demo's capture
holds 612 shots, byte-identical on two runs, among them every combination of task 8's table. On
the development machine, in the Devel Flatpak, pins, names, hidden sensors and the derived pair
survived a restart; a run showed them and kept them in its record, and an interrupted run showed
the pinned values; the "Power mode" row came and went with the system's power saver. After the
maintainer's review "Copy as Text" copies every row of the view instead of a summary, and every
value of the view can be selected (ui.md, "Copy as Text"). Both laptops ran on battery, the Devel
bundle on a private headless weston, driven through the accessibility bus: the Sensors view showed
the battery's sensors and "Discharging", and the copied text of each held no serial number, machine
identifier or host name (the ignored test `no_private_value_of_this_machine_is_in_its_text`). The
"Power mode" row on laptop 1 was checked by hand, since switching the profile over SSH is refused
without `sudo`. Task 3's cost, measured with `perf stat` on 2026-12-09, is in architecture.md: the
clocks and counters are read only while the Sensors view is shown.

**Follow-up** on 2026-12-12, from the maintainer's review of the prototype's loading states: views
filled in late without a sign, and a "Set Up…" seemed to ignore its click. The machine is now read
once and shared by every view, each view shows that it is being read, the Test view has a page for
a machine without any test engine, the History view its empty state, and the row "Versions" marks
a missing engine (ui.md, "Loading" and "No test engine").

## M6b: History, sharing, the command line and the report

- History: the list, opening a past run, interrupted runs, deleting, retention. The result page
  brings "Open Result" to the Test view's card for an interrupted run (ui.md 961).
- Export as text and JSON. Preferences' "History" and "Sharing Results" groups. The share dialog,
  with the button "Share…" of the verdict card, which M4b's card leaves out.
- The command line for users, in every build, handled before GTK starts as the harness is:
  `cautes run` (a test or a sequence, with the options of the Test view, progress on the terminal,
  Ctrl+C as the Stop button), `cautes sensors` (once, or `--watch` with the statistics),
  `cautes hardware` and `cautes history`. It runs through `engine::session` and `machine` like the
  window, so its runs share the active-run lock and appear in History; it prints the text the views
  copy, or `--json` with a version, and its exit statuses are documented. The commands that exist
  only to develop Cautes (`trial`, `replay`, `--mislabel`) stay in the harness, in the Devel
  build.
- The report for support: one archive the user saves and attaches to an issue by hand (nothing is
  sent; the application only offers the link to the issue tracker). It holds a `README.txt` that
  says what is inside and what was removed, the hardware text with the versions, the build, the
  sandbox and the engines found, the same as versioned JSON, the redacted recording of M1 widened
  to a fixed read-only list of places (every hwmon device, `/proc/modules`, the devices behind
  sensors and SPD, the power and thermal classes), the recent log lines (kept in memory, since the
  log goes only to standard error), and, if the user chooses, the records of recent runs. It goes
  through the redaction and the validation of the capture tool, and its recording replays as a
  test fixture, so a report can become a test. It is reached from the Troubleshooting section of
  the About dialog, which M6b adds (with the short summary as its debugging information), from the
  states that point at a problem (no sensors, an engine that could not start, an Aborted run), and
  as `cautes report` on the command line. The issue template asks for it.

The specification is ui.md: rules 3 to 5, 9 and 46 to 51, "Shared formats", "History view",
"Result page", "Interrupted runs", "Share dialog" and its text format, Preferences' "Data" and
"About dialog"; and architecture.md: "The run record", "Persistence", "The harness" and "The demo
mode".

The tasks, each **(code)**:

1. **Records in `engine` and `machine`.** `record::list` with a summary per run, a record that
   appears whole (built in a staging directory and renamed), a writer lease (`writer.lock`)
   beside `live.lock`, `delete` under the history lock, `retain` that keeps every live run and
   the newest finished run of each kind, the readers `events` and `samples` with a size cap and
   `validate_events` in front of any reducer, `private.json` (the host name and the modules'
   slots and serial numbers, taken at the start), the run's `definition` in `RunInfo`, and
   `machine::Snapshot` read back from a record. A record written by M3's harness is committed as
   a fixture.
2. **A past result, its page and deleting it.** A past run replayed through the reducer a live run
   uses, with `result.json` authoritative; the result page from the record alone (rule 4: the
   safety stops, the power source, the pins and the hardware of then); "Open Result" on the
   interrupted card; "Run Again"; deleting with its alert.
3. **The History view and its preferences.** The list, its rows and sections, the interrupted
   runs, "Clear History", the retention of rule 48 and Preferences' "History" group.
4. **The shared text, the JSON export and the share dialog.** ui.md's text format, the versioned
   JSON, the share dialog with its switches, "Share…" on the verdict card and Preferences'
   "Sharing Results" group.
5. **The in-memory log and the command line.** The log ring beside standard error; `cautes run`,
   `sensors`, `hardware`, `history` and `report`, parsed by hand with one run-option parser
   shared with the harness, with documented exit statuses.
6. **The support report.** The `.tar.gz` archive through the capture tool's redaction and
   validation, the About dialog's Troubleshooting section, the buttons where a state points at a
   problem, and the issue template.
7. **The demo and its shots.** `View::History`, `--result`, the dialogs `share`,
   `delete-result`, `clear-history` and `report`, the scenario `start-failed`, the seeded
   runs' private values, and only the combinations of the plan's table, the others refused.

**Done when** the remaining states of section 13 of the brief can be shown in the demo mode, and a
run recorded by M3's harness opens in the History view. Also, in the installed Flatpak, each command
agrees with its view: `cautes hardware` prints the text the Hardware view copies, `cautes sensors`
the values of the Sensors view, `cautes history` its list, and a test started with `cautes run` is
stopped with Ctrl+C, refused while the window runs one, and opens in the History view. And a report
saved on the development machine and on a laptop holds none of their serial numbers, and its
recording replays to the snapshot it was taken with.

**Result** on 2026-12-13: the seven tasks are in pull request #19, green in CI on both
architectures. The demo shows the History view, a past run's page and its dialogs, and its capture
is byte-identical on two runs; the record written by M3's harness is a fixture that opens in the
History view and on its result page. In the installed Devel Flatpak on the development machine
`cautes hardware`, `cautes sensors` and `cautes history` agreed with their views, and `cautes run`
was stopped by Ctrl+C with status 3, kept in History, refused while the window ran a test, and made
the window refuse Start in turn. Two faults found by hand were fixed in the pull request: `flatpak
run` returned the prompt at the first Ctrl+C while the run was still stopping, since its wrapper
dies on SIGINT, so `cautes run` now reads Ctrl+C as a key on a terminal (`make harness-check` types
it on a pseudo-terminal); and a run started after a killed one aborted, because the sandbox gives
Cautes the same process ID every time and the killed run's step directories were still there, so a
step now removes them first. A report saved over SSH on both laptops (i7-13700H and i7-6600U) held
no serial number, product UUID, machine identifier, MAC address or host name, and each recording
replayed to the `hardware.json` it was taken with; the bundle and its data were removed after. CI on
aarch64 also found that a past run's "Versions" row named OpenDCDiag by the build's architecture; it
now follows the run's processor.

## M7: background, tray, notifications

- Holding and inhibiting during a run; the Background portal; what closing the window does.
- Preferences' "Background" and "Notifications" groups, which M6a leaves out because their effects
  are this milestone's; ui.md describes them already.
- The tray from GX52, with Cautes's menu and state icons, and its permission,
  `--talk-name=org.kde.StatusNotifierWatcher`, added back to both manifests (M5 left it out of
  `0.99.0`, whose code has no tray, so that Flathub's review sees only what is used).
- Notifications with their actions.

The specification is ui.md: "Closing the window and quitting", "Tray icon and menu",
"Notifications" and "Notifications sent by a run", rules 33, 34 and 52 to 56, the alerts "A Test
Is Running" and "Quit and Stop the Test?", Preferences' "Background" and "Notifications", and the
demo's states 16 and 17 with the review panels "Window and Desktop"; and architecture.md:
"Threads", the lifecycle and its hold, "Desktop integration" and "Sandbox".

The tasks, the first four **(code)**:

1. **Closing, quitting, holding and the Background portal.** A pure `background` module that
   decides what a close and a quit do from the preference, the desktop (a tray, the background
   permission) and the run; the window hides rather than being destroyed; the alerts "A Test Is
   Running" and "Quit and Stop the Test?"; the settings `close-during-test` and `shown-run`, so
   that a run stopped by closing or quitting opens on its result at the next start;
   Preferences' "Background" group. The Background and Inhibit portals through one `zbus`, with
   the request path known before the call, so a prompt can be withdrawn at a deadline and an
   inhibitor granted late is released; suspend and idle inhibited from `Starting` to `Ended`.
2. **The tray.** GX52's `ksni` tray with its lifecycle and launch workarounds, Cautes's menu
   ("Hide Cautes" or "Show Cautes", the status and temperature lines, "Stop Test" or "Start",
   "Quit") and its seven state icons, the talk-name in both manifests with its justification.
3. **Notifications.** "Cautes Keeps Testing", the first error, the end of a run and a safety stop,
   with their actions `app.show` and `app.stop-test` bound to the run that sent them;
   Preferences' "Notifications" group; D-Bus activation, so "Show" starts Cautes after it has quit.
4. **The demo and its shots.** The switches "Tray Available" and "Background Allowed", "Close the
   Window", states 16 and 17, the dialogs `close-running` and `quit-running`, a recording tray
   and notifier, the new shots, and the actions of `make demo-check`.
5. **Documents and the result.** ui.md's open items settled, architecture.md made true, and the
   result below, dated, after the checks by hand.

**Done when** a test started in the Flatpak survives closing the window with a tray and is offered
to be stopped without one, on GNOME.

**By hand**: the same on KDE Plasma.

**Result** on 2026-12-14: the five tasks are on `m7/background`. The demo shows states 16 and 17
and "Quit and Stop the Test?", follows its desktop in `make demo-check`, and its capture is
byte-identical on two runs. In the installed Devel Flatpak on GNOME 50.1 on the development machine,
with the AppIndicator extension:

- All Cores went on with the window closed, under "Cautes Keeps Testing", and the tray's icon,
  status and temperature followed the run;
- with the preference "Ask" the close asked first, with no desktop prompt;
- with the background permission at "ask", each close brought exactly one prompt, and a prompt left
  unanswered was withdrawn at the 120 s deadline with the "could not find out" alert;
- with the permission at "no", the alert named the permission; allowed again in Settings › Apps,
  the next close in the same process hid the window;
- "Stop Test and Close" opened the next start on the run's result;
- the session listed Cautes's inhibitor ("suspend, idle") during a run, and it was gone after
  `flatpak kill`, which left no engine running; the next start showed the card of the
  interrupted run.

With the extension disabled, Cautes saw the host go while running, the close opened the no-tray
alert, and "Stop Test and Close" ended the run as Stopped, the next start opening on its result. One
fault, found by the demo's new check, was fixed: "Hide Cautes" closed an open "Stop the Test?"
unanswered, and every later "Stop Test" then asked nothing.

Not done:

- **The screen past the idle delay:** postponed, since Steam's overlay inhibited idle on the
  development machine.
- **KDE Plasma:** left out by the maintainer for this milestone.

In M8 neither was made: both are accepted gaps, moved to "After `1.0.0`".

## M7.5: undervolt testing

Comparable tools (CoreCycler, linux-corecycler, Thread Stepper) do three things for people who tune
a curve by hand that Cautes does not; the maintainer decided on 2026-12-14 to add them before
`1.0.0`:

- Retesting the affected cores from a result, to iterate faster while tuning.
- A load pattern in Core by Core: the pinned worker is paused and resumed during its turn, so the
  core keeps switching between idle and boost. The choices are "Steady" (the default), "Load and
  Idle" (10 s of load, 1 s idle, CoreCycler's default) and "Rapid Load and Idle" (500 ms each).
- The built-in "Undervolt Check" sequence, which packages them: Core by Core with one thread, one
  round and Load and Idle, then All Cores, then Processor and Memory.

The pattern ships by argument, not by measurement: spike 1b
([02](research/spikes/02-cpu-engines-unstable.md)) found no failing core on the development
machine even at -30, and the maintainer declined to remove margin in the BIOS. The documents call
it CoreCycler's method, not a proven gain. What was measured: Mlucas passes every radix set under
SIGSTOP and SIGCONT from 10 s/1 s down to 50/50 ms with no loss of throughput, a user-space timer
is accurate to under 0.5 ms, the CCD cools by about 20 °C within a second of a pause, and boost is
back within 20 ms of a resume.

The specification is ui.md: the result page, the verdict card and "Card for an interrupted run"
(the button "Retest Affected Cores…"), "Group \"Core by Core\"" (the row "Load Pattern"), rules 10,
13 and 20, and "Group \"Sequences\"" with its table of built-ins; and architecture.md: "The
supervisor" (the bounds, counted on active time), "Starting and ending processes" (the guard's
protocol), "The run record", "The sequence file" and "The command line".

The tasks, all **(code)**:

1. **The demo's sequence renamed.** The demo's sample user sequence "Undervolt Check" becomes
   "Curve Tuning", with the same steps, repetition and failure policy, so the built-in can take
   the name; its fixture `tests/prepared/undervolt-check.toml` becomes `curve-tuning.toml`.
   DW, plus `make demo-check` and `make demo-capture` byte-identical on two runs.
2. **Retest affected cores.** The affected cores of a run (the failed ones, the core of an
   interruption, the core of the open turn at a cut and at a machine-wide error) gathered by the
   run's state as events arrive, the same live and replayed; one rule in `engine` for the
   workload the retest copies and for whether a record belongs to this machine (an app-specific
   machine ID in the record's private file, never exported, with the processor model and the
   topology as the fallback for older records); the button on the result page, the verdict card
   and the interrupted card, which opens the Core by Core setup with the other cores skipped; and
   `cautes run core-by-core --retest <run-id>`. DW, plus the GUI and the command line build the same
   `Test` from one record, the machine ID is absent from `cautes history --json`, the share and the
   report, and a `make demo-check` step clicks "Retest Affected Cores…" and finds the setup page
   with its skip subtitle.
3. **The load pattern in the engine.** `LoadPattern` in Core by Core's options, one schedule per
   turn shared by every guard of the turn, the guard pausing and resuming its engine and
   confirming each switch (a failed switch ends the worker as `GuardFailed`, after what the engine
   itself reported), the supervisor's watchdogs on an active clock, the confirmed pauses of each
   core in the record, the evidence, the trial and the sequence file. DW, plus
   `make harness-check`, `make campaign-prove` and `make campaign`.
4. **The load pattern in the app and the command line.** The row "Load Pattern" on the setup page,
   the pattern among a result's parameters, in the report and in a step's summary, and
   `--load-pattern`. DW, plus the demo's shots of the row and of a result with the pattern.
5. **The built-in "Undervolt Check", then the documents and the result.** The third built-in in
   the chooser, the sequence list, the tray and `cautes run`; ui.md and architecture.md made true;
   the result below, dated, after the checks by hand. DW, plus the built-in in the tests of the
   Test view's model, the tray, the sequence model and the engine's plan, and the demo's shots of
   the chooser, the sequence list and the tray menu.

Every task also runs `make demo-check`, and `make demo-capture` twice with byte-identical shots.

**Done when**, in the installed Devel Flatpak on the development machine:

- a Core by Core run with "Load and Idle" passes every core, and its result lists the pattern and
  the confirmed pauses of each core, while the CCD temperature saw-tooths in the Sensors view;
- "Rapid Load and Idle" on one core passes too, and Stop during a pause ends the run within the
  grace;
- "Undervolt Check" runs its three steps end to end;
- after `flatpak kill` during its Core by Core step, the interrupted card offers "Retest Affected
  Cores…", which opens Core by Core with every other core skipped, and
  `cautes run core-by-core --retest <id>` starts the same selection;
- `cautes history --json <id>` of that run does not contain the machine ID.

**By hand**:

- One Load and Idle turn watched while `scaling_cur_freq` and Tccd are sampled, to confirm that
  the pattern in the product matches the spike's.
- The slip of the real guard at the phase boundaries, measured with
  `spikes/cpu-engine-validation`, its distribution written into the result.

**Result** on 2026-12-15: the five tasks are on `m7.5/undervolt`. The retest of the affected cores
works from the result page, the verdict card, the interrupted card and `cautes run --retest`; the
load pattern runs in the guard, with every switch confirmed and each core's pauses counted in the
record; the setup page, the step summaries, the CPU map and `cautes run --load-pattern` show it; and
"Undervolt Check" is the third built-in. `make verify`, `make demo-check` and
`make harness-check` pass, `make demo-capture` gives the same 748 shots on two runs, and
`make campaign-prove` and `make campaign` agree on every case, the patterned ones included (a
missed resume, a failed stop, an engine that exits at a switch).

Not done: the checks by hand in the installed Devel Flatpak, "Done when" and "By hand" above, left
out by the maintainer for this milestone. The pattern's behaviour on real hardware rests on spike
1b's measurements and on the trial mode's fake engines, not on a run of the product.

Made in M8 (2026-12-17), on the Devel Flatpak of `fa8f442` in a private installation on the 5950X:
`flatpak kill` 40 s into Core by Core (180 s per core shortened to 30) left it Interrupted on
core 1; `cautes history --json` of that run, 158 KB, does not contain the machine ID; and
`cautes run core-by-core --retest <id>` ran core 1 alone and passed. The maintainer ran a short
smoke test of the installed Devel Flatpak. Still not made, accepted gaps moved to "After `1.0.0`":
Load and Idle and Rapid watched, stopping during a pause, "Undervolt Check" end to end, the
`scaling_cur_freq` and Tccd watch and the guard's slip.

## M8: `1.0.0`

M8 ships the rewrite as `1.0.0` under the new name Cautes and the new ID `com.leinardi.Cautes`
([architecture.md, "Names"](../architecture.md#names)), as a new Flathub submission agreed in
flathub/flathub#11461, followed by the end-of-life rebase of `com.leinardi.gst`
([release.md, "The submission of 1.0.0"](release.md#the-submission-of-100)). No `0.99` beta was
published, so M5's beta path is removed rather than run.

The audit of 2026-12-16 found what M8 absorbs besides its own work: issues are off on the
repository while About, the support report and the issue template point there; checks by hand of
M2, M3, M4a, M7 and M7.5 were skipped with no milestone to land in; the upstream index is stale
and the Mlucas pin is 56 commits behind upstream `main`; Ctrl+. acts over a dialog against the
text of ui.md's rule 7; ui.md has open "Still differs" entries; and parts of AGENTS.md,
architecture.md, this roadmap and the research index describe an older state.

The tasks:

1. **The repository and gh-leinardi-iac**, first. The repository is renamed `leinardi/cautes`
   on the web; the iac pull request that imports it imports `cautes` directly, with issues on,
   `ci-result` required on `rust-rewrite` and Actions allowed to open the bump pull request; the
   local remote follows; the GitLab mirror, if it still pushes to GitHub, is turned off.
2. **(code) The legacy trees removed**: the Python tree and its files, `.pycharm/`, `.gitlab/`,
   the `flatpak` submodule completely, and `CHANGELOG.md` (a release's notes are its GitHub
   release and the metainfo's `<release>`). The lists that skip them shrink together. DW, plus
   `cargo test --locked -p meta` and `make check` over the whole tree.
3. **(code) The rename in code**, total but for the `Stress` GObject prefix: the IDs and their
   files, the resource path, the binary `cautes` and its helpers, the commands, the gettext
   domain, the data and configuration directories, the environment variables, the CSS and icon
   prefixes, every user-visible "GST", the URLs, and `com.leinardi.gst` in the metainfo's
   `provides` and `replaces`. A meta-test `old_names` fails on what is left outside an
   allowlist. 0.7's directories, moved into the new ID's by the rebase, are ignored by
   construction, and a test proves nothing is read or written there. DW, plus `make meson-test`,
   the Flatpak builds, `make smoke-test`, `make demo-check`, `make harness-check` and
   `make demo-capture` twice, byte-identical.
4. **(code) The release pipeline on the new ID**: `flathub-release.sh` without the beta, the
   payload's manifest `com.leinardi.Cautes.json`, an explicit first-submission marker that lets
   `flathub-check.yaml` skip only the diff while `flathub/com.leinardi.Cautes` does not exist,
   the gate's screenshot rewrite on the new metainfo, repository and trunk `main`,
   `beta-check.yaml` replaced by `stable-check.yaml` (a fresh install from the public remote,
   launched, on both architectures), and the fixed notes of `1.0.0`. DW, plus the release
   meta-tests and `make release-dry-run VERSION=1.0.0`, green with the marker.
5. **(code) The upstream pins**: every report of the research index read again against upstream,
   the Mlucas pin moved to upstream `main` if patches 0001 to 0003 still apply and every check
   passes, OpenDCDiag's checked the same way. Done when `make flatpak-build`, `make radix-sweep
   RADIX_SWEEP_OPTIONS=--coverage`, a CI dispatch with `radix-sweep` for aarch64,
   `make flatpak-build-stable` and `make smoke-test` pass.
6. **What the audit left**: ui.md's rule 7 gains the exception for Ctrl+.; each open entry of
   ui.md checked in the demo and closed, by the text or by a fix; the zigzag tray shape for an
   interrupted run dropped; the stale wording made true; M4b's Result written. Done when the
   `docs` meta-test and `make check` pass, plus `make demo-check` and `make demo-capture` twice
   if a view changed.
7. **The documentation site, the README and the screenshots**: a Zensical site as GX52 has it,
   published on GitHub Pages from `main`, with pages for users (getting started, the tests, the
   command line, building, the architecture) and a "Coming from GST" section; the README and the
   community files on the new name; the store shots saying Cautes. Done when the `docs`,
   `metainfo` and `screenshots` meta-tests, `make check` and a strict site build pass.
8. **The checks by hand**, before the merge, on the installed Devel Flatpak and then the stable
   build: M7.5's "Done when" and "By hand"; M7's idle delay and KDE Plasma; M4a's switching from
   the menu; M4b's Orca on the run view and frame timings under load; M3's watchdog and M2's
   default memory size on laptop 2; 0.7's data rehearsed in a
   disposable local user (0.7.7 installed, its directory copied where the rebase puts it, the
   candidate run, the legacy files unchanged); the Raspberry Pi 3 below if the board is at hand,
   or else the run moved to "After `1.0.0`" as an accepted gap. Each result goes into the Result
   of the milestone it was owed to, or below; a check not made is written as an accepted gap.
9. **The merge and the cutover**: the M8 pull request merged; `main` protected in gh-leinardi-iac
   before it exists; `rust-rewrite` renamed `main` and made the default, checked, then the
   named rulesets folded into the default one, the Pages site turned on, `master` deleted (its
   SHA kept), the site published; GitLab left a tombstone commit, its `0.7.7` tag kept (the
   rebase rebuilds from it), the project archived.
10. **`1.0.0`, the submission and the rebase**: the release without a Flathub pull request, the
    submission "Add com.leinardi.Cautes" from its payload, the gate below on its test build,
    the invite and the DNS record, then the publication checkpoint (`stable-check.yaml` on both
    architectures and `scripts/smoke-test.sh --stable` on the development machine), the marker
    deleted, and only then the end-of-life rebase of `com.leinardi.gst`. After the rebase, a
    machine with 0.7.7 installed is offered the move, and the moved 0.7 data is ignored as in the
    rehearsal of task 8. Then GitLab's tombstone commit and the archive of the project, moved here
    from task 9.

Every step that acts outside the repository (the web rename, an apply of gh-leinardi-iac,
`master`, GitLab, Flathub, the DNS record, the test machines) waits for the maintainer's
confirmation.

**By hand**: one complete run of the Flatpak on a Raspberry Pi 3. It has 1 GiB of memory and a small
GPU, so the size of the memory test (the reserve of the spike would leave nothing) and the renderer
are the things to watch. The board was not at hand in M8: an accepted gap, moved to "After `1.0.0`".

**Result** of task 8 on 2026-12-17. 0.7's data, rehearsed without a new user or sudo: a private
installation and home (`scripts/private-flatpak.sh`) got `com.leinardi.gst` 0.7.7 from Flathub,
started once on a headless weston (78 files, `config/gst/gst.db` among them); its directory was
copied into the new ID's, as the rebase does; the candidate was the Devel bundle of `fa8f442`
(`flatpak info` showed its commit). The Devel ID, and so its directory and `cautes-devel`, stood in
for the stable ones: the rehearsal with the stable build under `com.leinardi.Cautes` is an accepted
gap, checked instead after publication by task 10's acceptance (a machine with 0.7.7 rebased, its
moved data ignored). A one-minute All Cores from the command line passed and
the window mapped and quit with status 0. After them every one of the 78 files was unchanged in
both directories, History listed only the new run, and the run was under `data/cautes-devel`. The
one file gone was flatpak's own loader cache in the new directory (`.ld.so`), which flatpak
replaces itself. The maintainer tested the Devel Flatpak of `fa8f442` by hand on laptop 2 and on
the development machine; both went well. The results of M2, M3, M4a, M4b, M7 and M7.5 are in their
milestones.

**Result** of task 9 on 2026-12-17. The M8 pull request (#22) merged as `638ff0b`. In
gh-leinardi-iac, #107 protected `main` before it existed; `rust-rewrite` was then renamed `main`
and made the default branch; #108 folded `ci-result` into the default-branch ruleset, dropped the
named rulesets and turned on Pages (from GitHub Actions, homepage
<https://leinardi.github.io/cautes/>); #109 and #110 brought the `github-pages` environment, its
one policy `main`, into the state. `master` is deleted; its last commit was
`9802da7193fd2ec989d208c446bbee06b077d4b0` (0.7's tree, also on GitLab and under the `0.7.x`
tags). The site is published by this pull request's merge into `main`. GitLab's tombstone commit
and the archive of the project wait, by the maintainer's choice, until the rebase of
`com.leinardi.gst` has happened (task 10); the `0.7.7` tag the rebase rebuilds from stays either way.

### Gate for `1.0.0`

- Every state of the brief is shown in the demo mode and has been looked at.
- An interrupted run (the machine switched off during a test) is found at the next start.
- The upstream reports in the [index](research/README.md#upstream-reports) have been checked against
  the pinned commits.
- The licences of both engines are installed with the application and named in the About dialog.
- No open finding from Flathub's review of the submission.

## After `1.0.0`

- The Mlucas patches 0001 to 0003 replaced by upstream features
  ([issue 408](https://github.com/primesearch/Mlucas/issues/408)) and dropped from the module.
- Benchmarks, to compare hardware.
- Deleting several runs at once.
- Matching unlabelled memory sensors to slots through the serial number in the SPD.
- What cannot be validated today for lack of hardware: the AVX-512 build at run time, memory with
  real errors, a core that fails.
- The small Mlucas self-tests (`-s s`) on ARM, not measured again since the fix that the longer
  ones were measured after ([research index](research/README.md)).
- DDR5 SPD decoding checked on a real module: so far only published images are decoded.
- Distributions outside the Debian family, on which no run has been made.
- The warning of a busy processor naming the busiest programs, which needs a reading of `/proc`
  that `machine` lacks ([architecture.md](../architecture.md#safety-stops-and-warnings)).
- Every test kind run for its default duration on the development machine and on one laptop,
  from the test build of the Flathub submission: a gate item of `1.0.0` until 2026-12-17, dropped
  by the maintainer, who will not run them; the short runs of M8's task 8 stand in.
- The checks by hand that M8 left as accepted gaps: one complete run on a Raspberry Pi 3; M7.5's
  Load and Idle and Rapid watched, stopping during a pause, "Undervolt Check" end to end, the
  `scaling_cur_freq` and Tccd watch and the guard's slip; M7's screen past the idle delay and
  KDE Plasma; M4b's Orca on the run view and frame timings under load; M4a's switching views from
  the menu; M2's default memory size on laptop 2, whose first attempt backed off with `pressure`.
