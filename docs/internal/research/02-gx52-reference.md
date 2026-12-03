# What GST takes from the GX52 reboot

Written on 2026-12-02. GX52 (`../gx52`) was a Python and GTK 3 application and was rebuilt in Rust
with GTK 4 and libadwaita between 2026-10-27 and 2026-11-18, under the same application ID. GST is
doing the same, so this note records what was done there, what GST copies, and what it does
differently. It was read from GX52's repository at commit `92687b6`: its `docs/internal/`,
`AGENTS.md`, the build files, the sources and the git history. Paths below are in that repository
unless they say otherwise.

## How the GX52 reboot went

171 commits in 22 days, on a branch `rust-rewrite` that started from the last Python commit.

| Phase | What it delivered | Commits, about |
| --- | --- | --- |
| Analysis | The decision record `docs/internal/history/rewrite-analysis.md` and a preparation checklist | 3 |
| Housekeeping and spikes | Nine spikes, each recorded as question, what was tried, what worked, decision; code on a `spikes` branch that is never merged | 21 |
| Tooling and reference documents | Make fragments, pre-commit, lints, a stub Cargo workspace; then `architecture.md`, `protocol.md`, `profiles.md`, `release.md` and `roadmap.md` | 10 |
| M0 project setup | Meson, Blueprint and Flatpak scaffold, the `meta` tests, CI on both architectures | 9 |
| M1 device crate | The protocol, with no GTK | 5 |
| M2 device service | Threads, states, a harness that runs without a window | 11 |
| M3 profiles | Storage, legacy import, import and export | 15 |
| M4 interface design | `ui.md` and the prototype | 7 |
| M3 again | The profile model redone to fit the interface | 5 |
| M5 interface | Every view | 39 |
| M6 tray and background | `ksni` tray, Background portal | 2 |
| M7 virtual mouse |  | 6 |
| M8 release pipeline | Workflows, scripts, screenshots, `0.99.0` on the Flathub beta branch | 26 |
| M9 and `1.0.0` | Legacy tree removed, branch renamed to `main`, `1.0.0` | 12 |

The roadmap gave every task a "done when", and dated results were appended to it as tasks finished.
Each code task ended with `make verify` and `make check`, a review by a fresh agent, and a check by
hand where hardware was involved.

## Where GST stands against that

GST has done the analysis and the spikes (the [index](README.md) is its decision record), and it has
its interface prototype already. What is missing is the reference documents and the roadmap, then
M0.

One difference in the starting point is in GST's favour: GX52 designed its interface after its data
model and had to redo the model (the second M3). GST's interface is final before any code exists.

## Copied with only the names changed

- **Cargo workspace skeleton**: `[workspace.lints]` (pedantic clippy; `unwrap_used`, `expect_used`,
  `print_stdout`, `print_stderr`, `wildcard_enum_match_arm`, `allow_attributes` denied;
  `unsafe_code` denied), the release and dev profiles, `rust-toolchain.toml`, `rustfmt.toml`,
  `clippy.toml`, the structure of `deny.toml`.
- **Meson**: `meson.build`, `meson.options` with the `development` profile that appends `.Devel` to
  the application ID, `src/meson.build` that drives cargo, `src/config.rs` that reads the build
  constants with `option_env!` so that plain `cargo build` works, and the `data`, `data/icons`,
  `data/resources` and `po` build files.
- **Data templates**: desktop file, metainfo, GSettings schema with the window-state keys,
  GResource, the three icons (stable, Devel, symbolic), each with its validation test.
- **Interface definition**: Blueprint files compiled to composite templates.
- **Flatpak**: the Devel manifest (network allowed, tests run) and the stable manifest (offline,
  vendored crates from a generated `cargo-sources.json`); the Flathub manifest derived from the
  stable one by a script; `flathub.json`.
- **Make**: the thin `Makefile`, the shared fragments from `make-common` and the local ones (`rust`,
  `meson`, `flatpak`, `flathub`, `release`, `screenshots`, `audit-deps`, `verify`).
- **CI**: all eight workflows (`ci`, `docs`, `release`, `release-publish`, `release-gate`,
  `flathub-check`, `scheduled-scan`, `pre-commit-warmup`), Dependabot, pre-commit and the lint
  configurations.
- **The `meta` crate**: tests of the repository itself (one version source, licence headers,
  workflows, release scripts, translations, lints opted into by every member).
- **Release tooling**: `scripts/release*.sh`, `scripts/flathub-*.sh`, `RELEASING.md`,
  `docs/internal/release.md`.
- **Documentation site**: `zensical.toml`, `tools/docs`, `overrides/home.html`, and the split
  between published pages and `docs/internal/`, which GST already follows.
- **Project files**: `AGENTS.md` with its validation matrix, `CONTRIBUTING.md`, `SECURITY.md`.
- **Code patterns**: a domain crate without GTK behind small traits; an injected clock with a clippy
  ban on reading the time directly; worker threads that report over one `async_channel` and take
  commands over `std::sync::mpsc`; a generation tag on everything asynchronous; state machines that
  decide and return commands instead of acting; `thiserror` and `tracing`; `gettext` with named
  placeholders; tests in `<module>/tests.rs`.
- **Tray and background**: `src/tray.rs`, `src/tray/` and `src/application/background.rs`, including
  their workarounds (the GNOME busy cursor after a tray click, the first registration that `ksni`
  never reports, dialogs that block closing a window).

## Adapted

| GX52 | GST |
| --- | --- |
| One domain crate, `x52` | Two, `machine` and `engine`, and a worker binary for the memory test ([architecture](../../architecture.md#workspace)) |
| Manifests with the application alone | The same, plus the engine modules of [spike 5](spikes/07-engine-modules.md) |
| `--device=all`, a socket of `x52d` | `--device=dri` and `--filesystem=/run/udev:ro`; the tray permission is the same |
| `unsafe_code` denied in the whole workspace | Denied too, except in the memory worker, which has to map memory and read it back, and for one hook in `engine` |
| CI builds and tests the Flatpak on both architectures | The same, and it runs a short self-test of the bundled Mlucas there (and of OpenDCDiag on x86-64), which is the test of the ARM build |
| Screenshot and demo mode over a fake device | The same over recorded machines and scripted runs; the review controls of the prototype are its specification |
| `--device-check`, a harness without GTK | A harness that runs a test without GTK |
| Legacy import of profiles from the old SQLite database | Nothing to import: the old database holds only settings that no longer exist. It is left untouched |
| `rusqlite`, `nusb`, `evdev`, `wayland-*` | Not needed, except `wayland-*` if the tray workaround is kept |
| Hosting moved from GitLab to GitHub | GST is on GitHub already; only the `.gitlab` directory goes |

## Done differently, and why

1. **Lists and live values are GObject models, not a refresh call.** GX52 keeps all state in the
   application object and tells windows to re-read it; only its list of profiles is a model with
   bound properties, although its architecture document describes a device object with them. GST
   shows hundreds of values a second (cells of a CPU map, sensor rows), which is what list models
   and property bindings are for.
2. **The architecture document is kept true.** GX52's has drifted in several places (it names
   `anyhow`, a `--debug` flag and a device object that do not exist). In GST a task that changes
   what the document says changes the document in the same commit, and the review of the task checks
   it.
3. **The Flathub release path starts in its final form.** GX52 designed it three times in three
   days, because no token can safely write to the Flathub organisation; what works is `make release`
   with the maintainer's own `gh` login.
4. **What Flathub's review asked for is checked before the first submission**: a summary of at most
   35 characters, the margin of the icon, brand colours, screenshots. GX52 shipped `1.0.1` for
   these.
5. **The Rust version follows the Flatpak SDK extension from the first commit**, not the newest
   release.
6. **The `flatpak` submodule is removed completely.** In GX52 a leftover gitlink broke the checkout
   in CI.
7. **The tray is checked on KDE Plasma** before `1.0.0`. GX52 dropped that check.
8. **One version of `zbus`.** GX52 carries two, because `ksni` and `ashpd` moved apart. The scaffold
   picks versions of both that agree, or records why not.
9. **The interface is not drawn into the roadmap before it exists.** GX52's `ui.md` came late; GST
   writes its own from the final prototype before the interface milestones are planned in detail.

## Keeping the application ID

What GX52 did, with GST's values:

- **Identity**: `com.leinardi.gst` stays; development builds are `com.leinardi.gst.Devel` and
  install side by side. The name shown to users can still change; see
  [architecture](../../architecture.md#names).
- **Version**: `0.7.7` is the last Python release. Development builds are `0.99.x`, always set by
  hand; the first release is `1.0.0`; after that `svu` derives the version from the commits. Tags
  get a `v` prefix and the old tags stay.
- **Channels**: `0.99.x` goes to the Flathub `beta` branch only. Flathub's `master` keeps the Python
  manifest until the `1.0.0` pull request replaces it.
- **Flathub repository**: the pull request branch is one commit whose tree is exactly the generated
  manifest, `cargo-sources.json`, `flathub.json` and the README. That is what removes the Python
  modules, `pypi-dependencies.json`, `stress-ng`, `lm-sensors` and the submodules.
- **Permissions**: the new manifest drops `--share=network`, `--talk-name=org.freedesktop.Flatpak`,
  `--filesystem=/sys:ro` and the `PATH` override, keeps `--device=dri`, and adds
  `--filesystem=/run/udev:ro` and `--talk-name=org.kde.StatusNotifierWatcher`. GX52's beta went
  through a permission review on Flathub; a shorter list should make that easier here.
- **Architectures**: aarch64 is added. Both are built by default; no `only-arches` for the
  application.
- **Metainfo**: one `<releases>` list, the new entries above the `0.7.x` history, which moves over
  from `data/com.leinardi.gst.appdata.xml`.
- **Branches**: the work stays on `rust-rewrite`. The Python build files are replaced in M0, the
  Python sources stay, unbuilt, until the last milestone, and reach users only through the `0.7.x`
  tags after that. At `1.0.0` the branch is renamed `main` and made the default, and `master` is
  deleted. Until then `master` has to carry stubs of the workflows that GitHub only registers from
  the default branch (manual dispatch and schedules).
- **Users' data**: the sandbox directory is the same because the ID is. GX52 imported its profiles
  once and never touched the old database. GST 0.7 stored only settings, in `gst.db`; they have no
  counterpart, so nothing is imported, and the file is neither read nor deleted.
- **Notes to existing users**: the `1.0.0` release notes say what changed for them: the tests are
  different and `stress-ng` is gone.

## Process rules taken over

- Every code task loads the Rust and GTK skills first, and is done when `make verify` and `make
  check` pass, a review of its diff has no open findings, and the commands the validation matrix of
  `AGENTS.md` lists for the touched files have been run.
- Conventional Commits with a scope, enforced by a hook; the type decides whether the change appears
  in the release notes.
- Milestones land as pull requests into `rust-rewrite`, merged with merge commits.
- Every source file carries the licence header; a file adapted from elsewhere says from where.
- Nothing blocks the main thread. Every string is translatable and every interactive widget has an
  accessible label, from the first commit.
- A suppressed lint carries a reason (`#[expect(..., reason = "...")]`).
- Removing something a user can see needs a line in the documents that retires it.
