# AGENTS.md

## What this is

Cautes is a GNOME desktop application that stress-tests the processor and the memory of a Linux
machine, watches the machine while the tests run and turns what the test engines report into a
verdict. It is distributed through Flathub as `com.leinardi.Cautes`. Until `1.0.0` it was GST,
`com.leinardi.gst`, which is rebased onto the new ID ([architecture.md,
"Names"](docs/architecture.md#names)).

The application was rewritten from Python + GTK 3 to Rust + gtk4-rs + libadwaita on the
`rust-rewrite` branch, renamed `main` at M8 and now the trunk and default branch; M8 removed the
legacy `0.7.x` Python sources, which the `0.7.x` tags and GitLab keep. What to build is in
[`docs/architecture.md`](docs/architecture.md) and the interface specification
[`docs/internal/ui.md`](docs/internal/ui.md); the order of the work, task by task, is in
[`docs/internal/roadmap.md`](docs/internal/roadmap.md); why is in the research
([`docs/internal/research/README.md`](docs/internal/research/README.md)).

Layout ([architecture.md, "Workspace"](docs/architecture.md#workspace)): a Cargo workspace whose
root package `cautes` in `src/` is the application; `engine/` runs the tests and turns what the
engines report into verdicts; `machine/` reads the machine; `ramtest/` is the memory test worker
`cautes-ramtest`; `meta/` holds the repository meta-tests (`meta/tests/`). The application is built
by Meson following the GNOME Rust app layout (`meson.build`, `data/`, `po/`), with Blueprint
templates, a GResource bundle, a GSettings schema and gettext. It shows the Test, Sensors, Hardware
and History views, sequences, a past run's result page, the share and support report dialogs,
Preferences, Keyboard Shortcuts and About; it keeps running in the background with a tray icon,
sends notifications and asks before a running test is closed. Its command line for users is
`cautes run`, `cautes sensors`, `cautes hardware`, `cautes history` and `cautes report` (in
`src/cli/`); Devel builds add the demo mode, `cautes demo` (`src/demo/`). The engine guard
`cautes-engine-guard` and `cautes-ramtest` are installed into `libexec`. The Flatpak
manifests are in `build-aux/`: the Devel and the stable one, both with the engine modules
(`build-aux/modules/`, Mlucas with the patches in `build-aux/patches/mlucas/`, OpenDCDiag on
x86-64), which install into `/app/libexec`.
CI is `.github/workflows/ci.yaml`: pre-commit on every file, the meta-tests, cargo-deny, the
Devel Flatpak with `meson test` and the smoke test on x86-64 and aarch64, the stable build, and
the checks that need the GNOME SDK; its `ci-result` job is the one required check.
Releases come from GX52's pipeline: `release.yaml` opens the bump pull request,
`release-publish.yaml` tags and publishes its merge after the gate (`release-gate.yaml`) and the
Flathub check (`flathub-check.yaml`, the payload of `scripts/flathub-manifest.sh`), and
`make release` (`scripts/release.sh`) drives it all with the maintainer's `gh` login; the Flathub
pull requests are the maintainer's (`scripts/flathub-release.sh`). `1.0.0` is a new submission to
Flathub, made by hand, and `build-aux/flathub/first-submission` stays committed until
`flathub/com.leinardi.Cautes` exists. The commands are in [`RELEASING.md`](RELEASING.md), the rest
in [`docs/internal/release.md`](docs/internal/release.md).

## Common commands

```bash
make verify-rust   # rust-build, rust-fmt-check, rust-clippy (-D warnings), rust-test, rust-doc
make rust-build    # cargo build --workspace --all-targets --all-features --locked
make rust-test     # cargo test --workspace --locked (meta-tests included)
make rust-clippy   # cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
make rust-fmt      # cargo fmt --all
make rust-fmt-check  # cargo fmt --all --check
make rust-doc      # cargo doc --workspace --all-features --no-deps --locked, warnings as errors
make rust-deny     # cargo deny --workspace check (network required)
make audit-deps    # cargo deny --workspace check advisories (network required)
make verify        # verify-rust and meson-test: every check a change has to pass
make check         # pre-commit on all files: the authoritative local gate
make check-stage   # pre-commit on staging area only
make pre-commit-install  # install the pre-commit and commit-msg hooks
make help          # every target with its one-line description

make meson-setup   # meson setup _build -Dprofile=development (once; Meson reconfigures itself)
make meson-compile # build the Devel app (com.leinardi.Cautes.Devel) with Meson
make meson-test    # meson test: cargo test of cautes, engine, machine, ramtest; desktop, metainfo, schema
make meson-run     # meson devenv -C _build ./src/cautes: run uninstalled
make meson-install # meson install -C _build
make demo-check    # the demo's actions on the real window, on a private headless weston

make flatpak-build # Devel Flatpak into _flatpak/repo via org.flatpak.Builder (meson test: engine self-test)
make flatpak-install  # the same without meson test (FLATPAK_TESTS=1 runs it), installed for the user
make flatpak-bundle   # _flatpak/com.leinardi.Cautes.Devel.flatpak
make smoke-test    # flatpak-bundle, then launch it on a headless weston: window mapped, app.quit, exit 0
make demo-capture  # flatpak-install, then every shot of the demo's manifest into _demo/captures
make harness-check # flatpak-bundle, then every test kind and a sequence through cautes harness, replayed
make radix-sweep   # flatpak-bundle, then every Mlucas radix set of every FFT length Cautes uses
make campaign-prove  # the campaign's comparison proved on the fake Mlucas through cautes harness trial
make campaign      # flatpak-bundle, campaign-prove, then spike 5's fault injection through the trial mode
make flatpak-build-stable  # the stable manifest offline from a clean state, then its binaries and licences
make flatpak-lint-manifest # flatpak-builder-lint on both manifests (also a pre-commit hook)
make flatpak-lint-repo     # flatpak-builder-lint on _flatpak/repo
make cargo-sources # regenerate build-aux/cargo-sources.json from Cargo.lock (network required)
make screenshots   # the metainfo's screenshots into data/screenshots, from the demo (weston)

make release-version  # the version the tree carries (Cargo.toml [package] version)
make release-bump VERSION=X.Y.Z  # write it into Cargo.toml, Cargo.lock, meson.build, metainfo (no commit)
make release-dry-run [VERSION=X.Y.Z]  # dispatch the release dry run of the current (pushed) branch
make release [VERSION=X.Y.Z] [FLATHUB=none]  # a whole release, resumable (RELEASING.md)
make flathub-pr VERSION=X.Y.Z [FLATHUB_BASE=beta]  # the Flathub pull request of a release (after 1.0.0)
make flathub-merge [FLATHUB_BASE=beta]  # merge the built Flathub pull request on confirmation
```

The application and the Meson targets need the GTK 4 and libadwaita development files on the host,
at the versions the crate features require (GNOME 50: GTK 4.22, libadwaita 1.9), plus Meson,
`blueprint-compiler` and the two validators `meson setup` refuses to run without
(`desktop-file-validate`, `appstreamcli`); CONTRIBUTING.md has the install command. The Flatpak
targets need `flatpak` with the `org.flatpak.Builder` Flatpak from Flathub; `cargo-sources` needs
`uv` and `curl`; `smoke-test`, `demo-check` and `demo-capture` need `weston` and
`dbus-run-session`.

The Makefile pulls shared snippets from `leinardi/make-common@v1` into `.mk/` on first run. To
refresh: `make mk-common-update`. Repo-local targets go in their own `.mk/<fragment>.mk`, listed in
the Makefile's `MK_LOCAL_FILES`; never add recipes to the Makefile itself.

### Generated or vendored: never hand-edit

- `.mk/{help,pre-commit,zensical}.mk` and `scripts/bootstrap-mk-common.sh`: fetched from
  make-common (under its MIT license) and refreshed with `make mk-common-update`; a change is
  ported upstream.

## Conventions worth knowing

- Every Rust and shell source, the Makefile and the repo-local `.mk` fragments carry the
  GPL-3.0-or-later header (the IntelliJ `GPL-3.0-or-later` copyright profile), with the year of the
  file's first commit, after any shebang. `scripts/check-license-headers.sh` (the
  `check-license-headers` hook) checks the whole tree; make-common's files and Rust fixtures under
  `testdata/` are exempt. A file reused from another project of the same author under another
  licence adds a provenance comment below the header (`Adapted from <repo>/<path> at <commit>,
  originally <MIT|Apache-2.0>-licensed, Copyright (c) <year> Roberto Leinardi`), complete, and
  never the original licence block. GX52 is the same author and licence: a file taken from it keeps
  its header and any provenance comment it already has.
- Outside the hooks: `spikes/` (kept as the record) and `art/prototype/`. The list is the
  `exclude` of `.pre-commit-config.yaml` and, because the licence checker lists files
  itself, `EXCLUDED_PREFIXES` and `EXCLUDED_PATHS` in `scripts/check-license-headers.sh`: change
  both together (the `license_headers` meta-test fails when they differ). The `docs` meta-test
  skips the same files.
- GObject type names use the prefix `Stress` (`StressApplication`, `StressWindow`), never `Gst`,
  which belongs to GStreamer.
- The lint set lives once, in the root `[workspace.lints]`; every member opts in with
  `[lints] workspace = true` (the `workspace_lints` meta-test checks it) and adds no lint table of
  its own. `unsafe_code` is denied for the whole workspace. `ramtest` (the memory test worker) is
  the only member that uses `unsafe`, with `#[expect(unsafe_code, reason = "...")]` and a safety
  argument on each item that needs it (the `unsafe_items` meta-test). The one exception
  outside it is `set_locale` in `src/main.rs`, which sets the commands' locale while the
  process has one thread; the meta-test allows that function and nothing else in the
  application. `engine` starts and ends processes through the safe APIs of `rustix`, `nix` and
  `signal-hook` (architecture.md).
- `machine`, `engine` and `ramtest` depend on no GLib or GTK crate; `machine` starts no process
  and writes nothing (but the temporary trees of its `test-util` feature, for tests).
- Nothing blocks the GTK main thread. Engines, sensors and file I/O run in their own processes,
  threads or async tasks; the UI reaches them through channels.
- Engines run as the user, never as root, and their output is untrusted input: only the documented
  signals become a verdict.
- Every user-visible string is translatable from the first commit, and every interactive widget
  has an accessible label.
- The app ID is `com.leinardi.Cautes`; development builds use `com.leinardi.Cautes.Devel` so both
  can be installed side by side.
- Prose in Markdown wraps at 100 columns (markdownlint in `make check`).

## Project skills

Skills live in `.agents/skills/` (symlinked as `.claude/skills`). Load them before the work, not
after review:

- `adversarial-review` — for any review request ("review my diff", "is this ready to merge").

For Rust and GTK code, also load the user-level `gtk-rs-development` and `rust-best-practices`
skills (and `gtk-rs-review` / `rust-review` when reviewing).

## Quality rules not enforced by tooling

- **Reuse before writing.** Check the workspace for an existing helper before adding one, and
  check GX52 for a component that can be taken over instead of rewritten.
- **Deletion smell.** Removing a user-visible surface (a setting, a test option, a documented
  behaviour) and flipping its test to assert absence needs a line in `docs/**` that retires it; a
  commit message is not enough.
- **Suppressions show their work.** A new `#[expect(...)]` or `# shellcheck disable=` explains
  why the fix does not apply here, not which rule fired; `#[expect]` carries it in
  `reason = "..."`.

## Validation matrix

Run before considering an edit done. `make check` applies to every row.

| You edited | Run |
| --- | --- |
| `**/*.rs`, `clippy.toml`, `rustfmt.toml` | `make verify`, then `make check-stage` |
| a `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `deny.toml` | `make verify`, `make rust-deny` (network) |
| `**/*.blp`, `meson.build`, `meson.options`, `src/meson.build`, `data/**`, `po/**` | `make meson-test`, `cargo test --locked -p meta --test translations`, `make check` (blueprint and meson format hooks); `make meson-run` when the change is visible |
| `meson.build`, `data/com.leinardi.Cautes.metainfo.xml.in.in` (the version) | `cargo test --locked -p meta --test version` |
| `build-aux/*.json`, `build-aux/modules/**`, `build-aux/patches/**` | `make flatpak-lint-manifest`, `make flatpak-build` (engine self-test, strict), `make smoke-test`, `make flatpak-build-stable` |
| `tests/engine-selftest.sh`, `tests/meson.build` | `make flatpak-build` (it runs only there) |
| `scripts/smoke-test.sh` | `make smoke-test`; once a release is published, `scripts/smoke-test.sh --stable X.Y.Z` |
| `scripts/demo-check.sh`, `src/demo/**`, `src/application.rs`, `src/window.rs` | `make demo-check` |
| `scripts/demo-capture.sh`, `src/demo/capture/**`, a view or card the manifest shows | `make demo-capture`, twice: the shots byte-identical |
| `scripts/harness-check.sh`, `scripts/private-flatpak.sh`, `src/harness.rs`, `src/cli/**`, `engine/src/session.rs` | `make harness-check` |
| `scripts/radix-sweep.sh`, a Mlucas patch, the FFT lengths of `engine/src/plan.rs` | `make radix-sweep RADIX_SWEEP_OPTIONS=--coverage`, and a CI dispatch with `radix-sweep` for aarch64 |
| `scripts/campaign/**`, `engine/src/trial.rs`, `engine/src/supervisor/evidence.rs` | `make campaign-prove`; `make campaign` when the trial or the judgement changes |
| `scripts/check-flatpak-app.sh` | `make flatpak-build-stable` |
| `.mk/meson.mk`, `.mk/verify.mk`, `.mk/flatpak.mk` | `make help`, and the targets the edit touched |
| `meta/**` | `make verify` |
| `scripts/check-license-headers.sh` | `cargo test --locked -p meta --test license_headers` |
| `.pre-commit-config.yaml`, `Makefile`, `.mk/**` | `make check`, `cargo test --locked -p meta` (vacuous flags, whole-tree hooks, the exclude lists), `make help` |
| `.github/**` | `make check` (actionlint, yamllint, prettier), `cargo test --locked -p meta --test vacuous_flags --test ci_gates --test toolchain` |
| `.github/workflows/release*.yaml`, `.github/workflows/flathub-check.yaml`, `.github/workflows/stable-check.yaml`, `build-aux/flathub/first-submission` | the `.github/**` row, `cargo test --locked -p meta --test release_workflows`, and `make release-dry-run` once pushed |
| `scripts/release.sh`, `scripts/release-bump.sh`, `scripts/release-policy.sh`, `.mk/release.mk` | `cargo test --locked -p meta --test release_driver --test release_bump --test release_policy --test version` |
| `scripts/flathub-*.sh`, `scripts/flathub-refs.jq`, `build-aux/flathub/**`, `.mk/flathub.mk` | `cargo test --locked -p meta --test flathub_manifest --test flathub_release` |
| `data/screenshots/**`, the store shots of `src/demo/capture/manifest.rs`, the metainfo | `make screenshots` (the shots byte-identical on a second run), `cargo test --locked -p meta --test metainfo --test screenshots` |
| `.markdownlint-cli2.yaml`, `.yamllint.yaml`, `.prettierrc.json`, `.prettierignore`, `checkmake.ini`, `.editorconfig` | `make check` |
| `.claude/settings.json` | `make check` (check-json); run its hook once by editing a `.rs` file in Claude Code |
| `scripts/hooks/rustfmt-on-edit.sh` | shellcheck (in `make check`); run it once by editing a `.rs` file in Claude Code |
| `zensical.toml`, `tools/docs/**`, `overrides/**`, `docs/stylesheets/**`, `docs/assets/**`, `.github/workflows/docs.yaml`, a page of `docs/` outside `docs/internal/` | `make docs-build` (the strict site build into the ignored `site/`), and the Markdown row |
| `docs/**/*.md`, other Markdown | `cargo test --locked -p meta --test docs` (the `docs-links` hook); prose wraps at 100 columns (markdownlint in `make check`) |
| `.agents/skills/**` | the Markdown row |

## Commit messages

All commits MUST be Conventional Commits 1.0.0 **with a scope**:
`<type>(<scope>)[!]: <description>`, optional blank-line body and footers. Enforced by the
`conventional-pre-commit` `commit-msg` hook (`--force-scope`). Types: `feat`, `fix`, `docs`,
`test`, `refactor`, `perf`, `build`, `ci`, `chore`, `style`, `revert`. Breaking changes use `!`
before `:` or a `BREAKING CHANGE:` footer. Examples: `build(tooling): copy the tooling of GX52`,
`ci(dependabot): group cargo updates`.

From `1.0.0` on, release versions are derived from the commits since the last tag, as in GX52, so
a wrong type ships a wrong version: `feat` is a minor, `fix` a patch, `!` a major, and every other
type bumps nothing. Pick the type by whether the change should ship, not by what kind of change it
is. Milestones land in `main` as merge commits, so every commit counts, not just the pull
request title.
