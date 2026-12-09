# Releases

How a version of GST is chosen, written, built, published and listed on Flathub. M5 of the
[roadmap](roadmap.md) builds it from GX52's pipeline; the Flathub steps and the recovery are added
with their tasks.

## One version source

The version is the root package's `[package] version` in `Cargo.toml`. `scripts/release-bump.sh`
(`make release-bump VERSION=X.Y.Z`) writes it into exactly four files: that line, the `gst` entry
of `Cargo.lock`, the `version:` of the `project()` call in `meson.build` and a new top
`<release>` of the metainfo. It refuses a tree with uncommitted changes to tracked files, checks
every input before the first write, and restores the tracked files when anything after the write
fails or anything but those four files changed. `make release-version` prints the version the tree
carries. The other members of the workspace keep `0.0.0` ([architecture.md,
"Workspace"](../architecture.md#workspace)). The `version` meta-test keeps the four in agreement.

## Versions and channels

A release is higher than every earlier one: the `vX.Y.Z` tags, the legacy tags `0.5.0` to `0.7.7`
without `v`, and never below `0.7.7`, the last release of the Python application, even without
its tags. `scripts/release-policy.sh` checks the version asked for before anything is resolved.
Until a `vX.Y.Z` tag of 1.0.0 or higher exists, the version is given explicitly and is a `0.99.x`
development build or `1.0.0` itself: on a `0.x` history svu would turn a `feat` into `0.100.0`
and a breaking change into `1.0.0`. From the first `v1.0.0` on, an omitted version is derived by
svu from the Conventional Commits since the last tag.

## Release notes

The `<release>` the bump writes lists, oldest first, the `feat` and `fix` subjects since the
newest `vX.Y.Z` tag (type, scope and `!` removed, the first letter capitalised), then the
`Release-Note:` trailers of every commit since that tag, as written; with nothing that ships it
says "Maintenance release". The first release of the rewrite and the first stable one (the first
of major 1 or higher, which replaces 0.7.x on Flathub stable) get a fixed description instead,
what a user of 0.7.x must know: the application is rewritten; the tests and their engines changed
(Mlucas, OpenDCDiag and GST's own memory test) and stress-ng is gone; nothing is carried over from
0.7; aarch64 is new; the permissions are fewer. A `<release>` of the rewrite whose tag does not
exist (merged, never published) is removed by the next bump; the legacy entries, every version
below 0.8, always stay.

## The listing

The metainfo is written for Flathub's quality guidelines before the first submission, so that
GST does not need the follow-up release GX52 needed after its `1.0.0`:

- the name is shorter than 20 characters and the summary at most 35 (32 now); the
  `metainfo` meta-test checks both, the two brand colours and the captions;
- the description says what GST does, the six tests, what a verdict means and its limit ("No test
  can prove that a machine is stable"), and the engines it runs;
- OARS 1.1 with no attribute, stated in a comment: nothing applies;
- `<provides>` names the binary `gst`, and `<url type="contribute">` the contributing guide;
- the stable and Devel icons are drawn on the 128 grid with the artwork at 7/8 of its former
  size: the content spans about 80 % of the canvas in width (103 of 128 pixels) and stays clear of
  its edges, the rule GX52 met in `df66273`; the Inkscape template, its off-canvas drafts and the
  export path are gone. They were checked beside GNOME's own icons at 32, 64 and 128 pixels, on a
  light and a dark background;
- `appstreamcli validate --strict` is the Meson test `validate-metainfo`; `flatpak-builder-lint
  appstream` passes but for the screenshot URLs, which exist only once the trunk has the images.

## Brand colours

Flathub shows the icon on a banner of the brand colour, so the colours must stand apart from the
icon and be colourful, neither near white nor near black. The icon is a red plate (`#be1c0c` to
`#ff1c0c`) with yellow pins (`#eab305` to `#ffda64`); its complement is blue:

- light: `#99c1f1` (GNOME's Blue 1);
- dark: `#153f7a`, a deep blue darker than GNOME's Blue 5, whose luminance is too close to the
  plate's dark red.

The check follows the guidelines' method, the banner preview: the icon was rendered at banner size
on each candidate colour and compared by eye. The WCAG contrast ratio against the icon's colours
backs the choice where hue alone would not:

| Colour | `#be1c0c` | `#ff1c0c` | `#eab305` | `#ffda64` |
| --- | --- | --- | --- | --- |
| `#99c1f1` | 3.35 | 2.07 | 1.03 | 1.37 |
| `#153f7a` | 1.66 | 2.68 | 5.41 | 7.64 |

The pins sit inside the plate and never touch the banner; the plate's edge, red with a light rim,
is what meets it.

## Screenshots

`make screenshots` regenerates the five images of the listing into `data/screenshots/` with the
installed Devel Flatpak, through `scripts/demo-capture.sh --store` ([architecture.md, "The demo
mode"](../architecture.md#the-demo-mode)): a 1000 × 700 window (the largest the guidelines accept),
light, accent blue, `C.UTF-8`, no Devel stripes, the rounded corners and the shadow drawn by the
capture. The list is `STORE` in `src/demo/capture/manifest.rs`, in the metainfo's order, and the
script fails unless the two agree. Two runs give byte-identical files.

| Image | State, machine | Caption |
| --- | --- | --- |
| `test.png` (default) | 2, A | Choose a test, a sequence or the quick check |
| `errors.png` | 8, A | Watch a run find errors, each named by the core it came from |
| `passed.png` | 10 at its graph, A | Read the temperature and the clock of a passed run over time |
| `cpu-map.png` | 7, D | Follow every logical CPU of a large workstation |
| `setup.png` | 3, B | Set the options of a test before it starts |

The images are committed and the metainfo links them on the trunk's raw URL, not the tag's: the
release gate mirrors them before the tag exists. The `screenshots` meta-test keeps every named
image a committed PNG and no other PNG in the directory.

## The workflows

Four workflows of `.github/workflows/`, taken from GX52 with the trunk `rust-rewrite` (`main` from
M8) and the reusable workflows of `leinardi/gh-reusable-workflows` pinned to v1.8.0:

- `release.yaml`, dispatched: the policy (a real run only from the trunk), then version-bump-pr,
  which resolves the version, runs `make release-bump` and opens the bump pull request
  `release/vX.Y.Z` against the trunk. A dry run, from any branch, stops before it pushes and runs
  the gate and the Flathub check on the bumped tree instead.
- `release-publish.yaml`, on the push that merges the bump pull request: release-on-merge decides
  that the push is that merge and that CI passed on it, then the gate and the Flathub check run, the
  three assets are merged into one artifact and checked, and simple-tag-and-release creates the tag
  `vX.Y.Z` by publishing the release with them; a `0.x` release is a pre-release.
- `release-gate.yaml` and `flathub-check.yaml`, called by both.

The reusable workflows use the default branch when they are given none, and GST's default branch
is `master`, the legacy application, until M8: every call names `base_branch: rust-rewrite`. The
assets are `gst-x86_64.flatpak`, `gst-aarch64.flatpak` and `flathub-payload.tar`. No workflow
reaches a secret or an environment. The `release_workflows` meta-test keeps all of this, each rule
with a negative control.

## Stubs on master

GitHub dispatches a workflow only when the default branch has a file of that name, and then runs
the file of the ref it is given. So `master` carries, besides the stub of `scheduled-scan.yaml`, a
stub of `release.yaml` with the same inputs (`version`, a string, empty by default; `dry_run`, a
boolean, `true` by default) and one of `ci.yaml` with its input `radix-sweep` (a boolean, `false`
by default), which version-bump-pr dispatches on the bump branch. A stub's job only fails, saying
to dispatch with `--ref rust-rewrite` or the branch of a dry run. The meta-test cannot read
`master`; it checks that the inputs on the trunk are the ones listed here.

## The gate

`release-gate.yaml` builds the stable manifest the way Flathub does, on x86_64 and aarch64, in the
container and on the runners of `ci.yaml`'s flatpak job: offline, from a `cargo-sources.json`
generated from the tree's own `Cargo.lock`, with the engine modules. It builds a copy of the
manifest whose `gst` module has `run-tests` on, `-Dengine_selftest=true` in its `config-opts`, and
`--env=GST_ENGINE_SELFTEST_STRICT=1` in the test arguments, as the Devel manifest has them; the
first two modules are file names, so the filter matches the `gst` module among the object entries
only. `run-tests` alone would not register the self-test, so the job reads meson's
`testlog.json` in the kept build directory and fails unless it holds exactly one
`gst:engine-selftest`, passed. The build is uncached: a module restored from the cache is not built
again and its tests would not run. Then `flatpak-builder-lint` checks the manifest and the
exported repository. Off the trunk (a dry run of a branch), the metainfo's screenshot URLs are
pointed at the commit, so its own screenshots are mirrored.

The job's timeout is 120 minutes until the first dry run measures it.

## The Flathub check

`flathub-check.yaml` writes the payload of the Flathub repository with
`scripts/flathub-manifest.sh`, lints its manifest, prints its difference from the Flathub branch
(`beta`, or `master` before `beta` exists), and packs it into `flathub-payload.tar`, a
reproducible tar. Then, on x86_64 and aarch64, it unpacks the payload into a clean directory, with
no checkout of GST, and builds it there with `flatpak-builder`, as Flathub's builder would. The tag
does not exist yet, and flatpak-builder fetches a named tag even when a commit is given, so the
build uses a test copy of the manifest whose app source is a git source without a tag: the merge
commit on GitHub in a release, and in a dry run a temporary repository holding exactly the bumped
tree as one commit. A jq check proves that the copy differs from the payload's manifest only in that
source, and that the published manifest names both the tag and the commit.

## The Flathub payload

The Flathub repository builds from what it holds, not from GST's tree: its manifest names its
module files and patches by paths relative to itself, and Flathub's builder reads them there. So
`scripts/flathub-manifest.sh` writes a payload, not only a manifest. The stable manifest's `dir`
source of the `gst` module becomes a git source naming the tag and the commit the tag points at,
with `disable-submodules` (the legacy `flatpak/` submodule is no part of the build), and nothing
else in it changes. Then it copies, at the same relative paths, exactly the files the manifest
refers to and, in turn, the files those refer to: the module files of the engines, their patches,
`file` sources and `cargo-sources.json`. `scripts/flathub-refs.jq` lists the references of one
file. It refuses a reference that is missing, absolute or leads above the manifest's directory, a
local source left anywhere (a `dir` source, or any other source with a path: a local git repository
or archive), a
manifest without exactly one `gst` module with exactly one `dir` source, a malformed tag or
commit, and a payload directory already in use; a refusal leaves no payload behind.

`scripts/flathub-release.sh` trusts the payload no more than any other download. Before anything
is extracted it reads the listing of `flathub-payload.tar`: regular files and directories only,
relative paths whose components never start with a dot (no `..`, no `.git`), each listed once,
the manifest and `cargo-sources.json` at the top and everything else under `modules/` and
`patches/`. It reads the manifest out of the archive to check the tag and the commit, follows its
references through the same jq filter, and wants the archive's files to be exactly those. It
extracts into a fresh temporary directory, checks the tree there once more, and only then touches
the clone. The `flathub_manifest` and `flathub_release` meta-tests drive both scripts, the
refusals included.

## The Flathub pull requests

`scripts/flathub-release.sh` does what the maintainer pushes to `flathub/com.leinardi.gst`, with
their own logins: it keeps a clone in `_flathub/com.leinardi.gst` (ignored, cloned on first use;
`FLATHUB_DIR` moves it), builds a branch there, pushes it with git over SSH (`FLATHUB_URL`,
default `git@github.com:flathub/com.leinardi.gst.git`; a clone of the same repository under its
HTTPS URL is switched to it), and opens its pull request with `gh` (or updates the one already
open). Nothing is downloaded by hand. `VERSION` defaults to the version the tree carries, which
after a release's merge is the released one.

| Target | Does |
| --- | --- |
| `make flathub-pr [FLATHUB_BASE=master]` | the pull request of `VERSION` into `beta` (or `master`, or each of `"beta master"`), from `gst/vX.Y.Z-<branch>`; `make release` runs it |
| `make flathub-promote` | the same into `master`, for `1.0.0` or later: the promotion to stable |
| `make flathub-merge [FLATHUB_BASE=master]` | waits for Flathub's test build of the open `gst/*` pull request (`flathub/build` passed on its head commit, no check failed), prints the test build's install command, merges that commit on confirmation; a `0.x` pull request into `master` is refused |
| `make flathub-beta TESTED=<commit>` | once: creates `beta` at the tested head of `gst/vX.Y.Z-master`, and closes that pull request |

A `flathub-pr` branch is one commit on the base whose tree is exactly the release: the files of
its payload, and `flathub.json` and `README.md` from `build-aux/flathub/`. Everything else goes,
which is what migrates the legacy tree (the Python modules, the PyPI dependencies, stress-ng,
lm-sensors and the submodules), and a runtime bump or a finish-args change reaches Flathub the same
way as a new tag. Its body links the release and carries `build-aux/flathub/permissions.md`, which
explains each permission to Flathub's reviewers and lists the ones `0.7.x` had that are gone. A
re-run rebuilds the branch from the base and force-pushes it with a lease, and updates the title
and body of its open pull request instead of opening a second one; a release the base already has
changes nothing and pushes nothing. The script never pushes to `master`, and pushes `beta` only
to create it: after that first push Flathub protects it.

`flathub.json` keeps `disable-external-data-checker`: Flathub's own checker would otherwise open
pull requests of its own. It has no `only-arches`, so Flathub builds both `x86_64` and
`aarch64`.

## The first beta

`flathub/com.leinardi.gst` has no `beta` branch yet, and only Flathub's bot builds what reaches
it, so the first one is made from a test build that passed. `0.99.0` goes this way, each step the
maintainer's, run by hand:

1. `make release VERSION=0.99.0 FLATHUB=none`: the release on GitHub, with its
   `flathub-payload.tar`, and nothing on Flathub. `FLATHUB=none` is the GitHub-only mode of
   `scripts/release.sh`: no Flathub lookup and no write, on the first run and on every resumed
   one. Without it the run would end opening a pull request into a `beta` that does not exist.
2. `make flathub-pr VERSION=0.99.0 FLATHUB_BASE=master`: the test build. Its pull request into
   `master` migrates the legacy tree; it is never merged, and `make flathub-merge` refuses it.
   The script prints the next command with the head commit it pushed.
3. Once Flathub's `flathub/build` check passed on that commit:
   `make flathub-beta VERSION=0.99.0 TESTED=<the printed commit>`. It checks that the pull
   request's head, the branch and `TESTED` are one commit based on the current `master`, and
   that the build passed on it, then creates `beta` there with a create-only push and closes the
   pull request. A head that moved needs its build to pass again. Run again after a push whose
   close failed, it only closes; with `beta` at another commit, it stops.
4. Flathub's official build of `beta` publishes it to the `flathub-beta` remote.

From then on a `0.99.x` release is `make release VERSION=0.99.x` (into `beta`, the default)
and `make flathub-merge`. `master` keeps the Python application until `1.0.0`, which goes to
`master` with `make flathub-promote`.
