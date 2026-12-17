# Releases

How a version of Cautes is chosen, written, built, published and listed on Flathub, taken over from
GX52's pipeline in M5 of the [roadmap](roadmap.md). The short version, the commands only, is
[RELEASING.md](../../RELEASING.md).

## What a release produces

- A merged pull request `chore(release): bump version to X.Y.Z` with one commit, which changes the
  version in `Cargo.toml`, `Cargo.lock`, `meson.build` and the metainfo.
- A `vX.Y.Z` tag on the merge commit, created only after the gate and the Flathub check passed.
- A GitHub release with the notes (the merged pull requests) and three assets built from the merge
  commit: two Flatpak bundles, `cautes-x86_64.flatpak` and `cautes-aarch64.flatpak`, and
  `flathub-payload.tar` ([The Flathub payload](#the-flathub-payload)). A `0.x` release is a
  pre-release.
- A pull request on [flathub/com.leinardi.Cautes](https://github.com/flathub/com.leinardi.Cautes)
  into each Flathub branch the release goes to ([Versions and channels](#versions-and-channels)),
  from the branch `cautes/vX.Y.Z-<branch>`, whose tree is the payload, `flathub.json` and the
  README. `make release` opens it; the maintainer merges it with `make flathub-merge` once Flathub's
  bot built it, and Flathub then builds and publishes. The first release, `1.0.0`, goes to Flathub
  another way, as a new application under the new name ([The submission of
  1.0.0](#the-submission-of-100)).

## One version source

The version is the root package's `[package] version` in `Cargo.toml`. `scripts/release-bump.sh`
(`make release-bump VERSION=X.Y.Z`) writes it into exactly four files: that line, the `cautes` entry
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
development build or a `1.0.x`: `1.0.0` itself, or the patch that replaces a `1.0.0` whose
publication failed before its tag. On a `0.x` history svu would turn a `feat` into `0.100.0` and
a breaking change into `1.0.0`. From the first `v1.0.0` on, an omitted version is derived by
svu from the Conventional Commits since the last tag.

## Release notes

The `<release>` the bump writes lists, oldest first, the `feat` and `fix` subjects since the
newest `vX.Y.Z` tag (type, scope and `!` removed, the first letter capitalised), then the
`Release-Note:` trailers of every commit since that tag, as written; with nothing that ships it
says "Maintenance release". The first release of the rewrite and the first stable one (the first
of major 1 or higher, which replaces 0.7.x on Flathub stable) get a fixed description instead,
what a user of 0.7.x must know: the application is rewritten; the tests and their engines changed
(Mlucas, OpenDCDiag and Cautes's own memory test) and stress-ng is gone; nothing is carried over
from 0.7; aarch64 is new; the permissions are fewer. A `<release>` of the rewrite whose tag does not
exist (merged, never published) is removed by the next bump; the legacy entries, every version
below 0.8, always stay.

## The listing

The metainfo is written for Flathub's quality guidelines before the first submission, so that
Cautes does not need the follow-up release GX52 needed after its `1.0.0`:

- the name is shorter than 20 characters and the summary at most 35 (32 now); the
  `metainfo` meta-test checks both, the two brand colours and the captions;
- the description says what Cautes does, the six tests, what a verdict means and its limit ("No test
  can prove that a machine is stable"), and the engines it runs;
- OARS 1.1 with no attribute, stated in a comment: nothing applies;
- `<provides>` names the binary `cautes`, and `<url type="contribute">` the contributing guide;
- the stable and Devel icons are drawn on the 128 grid with the artwork at 7/8 of its former
  size: the content spans about 80 % of the canvas in width (103 of 128 pixels) and stays clear of
  its edges, the rule GX52 met in `df66273`; the Inkscape template, its off-canvas drafts and the
  export path are gone. They were checked beside GNOME's own icons at 32, 64 and 128 pixels, on a
  light and a dark background;
- `appstreamcli validate --strict` is the Meson test `validate-metainfo`; `flatpak-builder-lint
  appstream` passes but for the screenshot URLs, which exist only once the trunk has the images.

## Brand colours

Flathub shows the icon on a banner of the brand colour, so the colours must stand apart from the
icon and be colourful, neither near white nor near black. The icon, redrawn for the rename on
2026-12-16, is a red board (GNOME's Red 3 `#e01b24` on top, Red 4 and 5 `#c01c28` to `#a51d2d` on
its front) with light grey pins (`#deddda`) around a dark chip that holds an orange flame
(`#ffa348` to `#e66100`); the red keeps the colour of the old icon, and its complement is still
blue:

- light: `#99c1f1` (GNOME's Blue 1);
- dark: `#153f7a`, a deep blue darker than GNOME's Blue 5, whose luminance is too close to the
  plate's dark red.

The check follows the guidelines' method, the banner preview: the icon was rendered at banner size
on each candidate colour and compared by eye. The WCAG contrast ratio against the icon's colours
backs the choice where hue alone would not:

| Colour | `#a51d2d` | `#e01b24` | `#deddda` | `#ffa348` |
| --- | --- | --- | --- | --- |
| `#99c1f1` | 4.00 | 2.59 | 1.37 | 1.06 |
| `#153f7a` | 1.39 | 2.15 | 7.64 | 5.23 |

The pins and the flame sit inside the board and never touch the banner; the board's red edge is
what meets it, and both blues stand apart from it by hue.

The documentation site (`docs/stylesheets/brand.css`) takes the icon's red instead, as its accent
on a white or near-black page, where no banner sits behind the icon: `#c01c28` (Red 4) on the light
scheme and `#f66151` (Red 1) on the dark one, where Red 4 is too dark to read. Both pass the
contrast check of the zensical-site skill (6.11:1 and 6.28:1 against the page).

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

Four workflows of `.github/workflows/`, taken from GX52 with the trunk `main` and the reusable
workflows of `leinardi/gh-reusable-workflows` pinned to v1.8.0:

- `release.yaml`, dispatched: the policy (a real run only from the trunk), then version-bump-pr,
  which resolves the version, runs `make release-bump` and opens the bump pull request
  `release/vX.Y.Z` against the trunk. A dry run, from any branch, stops before it pushes and runs
  the gate and the Flathub check on the bumped tree instead.
- `release-publish.yaml`, on the push that merges the bump pull request: release-on-merge decides
  that the push is that merge and that CI passed on it, then the gate and the Flathub check run, the
  three assets are merged into one artifact and checked, and simple-tag-and-release creates the tag
  `vX.Y.Z` by publishing the release with them; a `0.x` release is a pre-release.
- `release-gate.yaml` and `flathub-check.yaml`, called by both.

The reusable workflows use the default branch when they are given none, and the trunk `main` is the
default branch, so no call names a `base_branch`. Before the cutover of M8 the default branch was
`master`, and a release could not be cut; a dry run, which needs no trunk, could. The assets are
`cautes-x86_64.flatpak`, `cautes-aarch64.flatpak` and `flathub-payload.tar`. No workflow reaches a
secret or an environment. The `release_workflows` meta-test keeps all of this, each rule with a
negative control.

## Stubs on master

GitHub dispatches a workflow only when the default branch has a file of that name, and then runs the
file of the ref it is given. Since the cutover of M8 (2026-12-17) `main` is the default branch and
holds the real workflows, and the stubs went with `master`. Until then, when `rust-rewrite` becomes
`main` and the default branch, `master` (the legacy application) carries, besides the stubs of
`scheduled-scan.yaml` and `pre-commit-warmup.yaml`, a stub of `release.yaml` with the same inputs
(`version`, a string, empty by default; `dry_run`, a boolean, `true` by default) and one of
`ci.yaml` with its input `radix-sweep` (a boolean, `false` by default), which version-bump-pr
dispatches on the bump branch. A stub's job only fails, saying to dispatch with the branch of a dry
run. The meta-test cannot read `master`; it checks that the inputs on the trunk are the ones listed
here. `master` is deleted at the cutover, and with it the stubs: from then on the default branch is
the trunk, whose own files GitHub dispatches and schedules.

## The gate

`release-gate.yaml` builds the stable manifest the way Flathub does, on x86_64 and aarch64, in the
container and on the runners of `ci.yaml`'s flatpak job: offline, from a `cargo-sources.json`
generated from the tree's own `Cargo.lock`, with the engine modules. It builds a copy of the
manifest whose `cautes` module has `run-tests` on, `-Dengine_selftest=true` and
`-Dcargo_tests=false` in its `config-opts`, and `--env=CAUTES_ENGINE_SELFTEST_STRICT=1` in the test
arguments, as the Devel manifest has them but `cargo_tests`;
the first two modules are file names, so the filter matches the `cautes` module among the object
entries only. `run-tests` alone would not register the self-test, so the job reads meson's
`testlog.json` in the kept build directory and fails unless it holds exactly one
`cautes:engine-selftest`, passed, and no `cautes:cargo-test`. `cargo test` is left out because
`release-on-merge` has already waited for `ci.yaml` on the same commit, whose flatpak job runs it,
and its release-profile build took 559 s of the gate's 23 minutes on x86_64 in `1.0.1`. The build
is uncached: a module restored from the cache is not built again and its tests would not run. Then
`flatpak-builder-lint` checks the manifest and the exported repository. Off the trunk (a dry run of
a branch), the metainfo's screenshot URLs are pointed at the commit, so its own screenshots are
mirrored.

The timeouts come from the first dry run (`0.99.0`, 2026-12-09). It measured the gate at 19 min
28 s on x86_64 and 11 min 19 s on aarch64, of which `cautes:cargo-test` took 366 s and 307 s and
`cautes:engine-selftest` 55 s and 23 s; the Flathub check's clean builds took 13 min 35 s and 5 min
10 s, and the whole run 21 minutes. So the gate's job has 60 minutes and the clean build 45, about
three times the slower architecture. release-on-merge waits up to 90 minutes for CI on the merge
commit (`ci_timeout_minutes`): the bump changes `Cargo.lock`, so the flatpak jobs of `ci.yaml` build
without their cache there, within their own 75 minutes.

## The Flathub check

`flathub-check.yaml` writes the payload of the Flathub repository with
`scripts/flathub-manifest.sh`, lints its manifest, prints its difference from `master` of the
Flathub repository, and packs it into `flathub-payload.tar`, a
reproducible tar. Then, on x86_64 and aarch64, it unpacks the payload into a clean directory, with
no checkout of Cautes, and builds it there with `flatpak-builder`, as Flathub's builder would. The
tag does not exist yet, and flatpak-builder fetches a named tag even when a commit is given, so the
build uses a test copy of the manifest whose app source is a git source without a tag: the merge
commit on GitHub in a release, and in a dry run a temporary repository holding exactly the bumped
tree as one commit. A jq check proves that the copy differs from the payload's manifest only in that
source, and that the published manifest names both the tag and the commit.

While `build-aux/flathub/first-submission` is committed, the Flathub repository does not exist yet
([The submission of 1.0.0](#the-submission-of-100)): only the difference is skipped, with a
notice, and the payload is still written, linted and built on both architectures. Without the
marker an unreachable repository fails the check. It is a file and not an input because the
publish run that release-on-merge starts carries no input. The marker is deleted in the first
change after `flathub/com.leinardi.Cautes` exists.

## The Flathub payload

The Flathub repository builds from what it holds, not from Cautes's tree: its manifest names its
module files and patches by paths relative to itself, and Flathub's builder reads them there. So
`scripts/flathub-manifest.sh` writes a payload, not only a manifest. The stable manifest's `dir`
source of the `cautes` module becomes a git source naming the tag and the commit the tag points at,
with `disable-submodules` (a safeguard: the tree has had no submodule since M8), and nothing
else in it changes. Then it copies, at the same relative paths, exactly the files the manifest
refers to and, in turn, the files those refer to: the module files of the engines, their patches,
`file` sources and `cargo-sources.json`. `scripts/flathub-refs.jq` lists the references of one
file. It refuses a reference that is missing, absolute or leads above the manifest's directory, a
local source left anywhere (a `dir` source, or any other source with a path: a local git repository
or archive), a
manifest without exactly one `cautes` module with exactly one `dir` source, a malformed tag or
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

`scripts/flathub-release.sh` does what the maintainer pushes to `flathub/com.leinardi.Cautes`, with
their own logins: it keeps a clone in `_flathub/com.leinardi.Cautes` (ignored, cloned on first use;
`FLATHUB_DIR` moves it), builds a branch there, pushes it with git over SSH (`FLATHUB_URL`,
default `git@github.com:flathub/com.leinardi.Cautes.git`; a clone of the same repository under its
HTTPS URL is switched to it), and opens its pull request with `gh` (or updates the one already
open). Nothing is downloaded by hand. `VERSION` defaults to the version the tree carries, which
after a release's merge is the released one.

| Target | Does |
| --- | --- |
| `make flathub-pr [FLATHUB_BASE=beta]` | the pull request of `VERSION` into `master` (or `beta`, once the repository has one, or each of `"beta master"`), from `cautes/vX.Y.Z-<branch>`; `make release` runs it; refused while `build-aux/flathub/first-submission` is committed |
| `make flathub-merge [FLATHUB_BASE=beta]` | waits for Flathub's test build of the open `cautes/*` pull request (`flathub/build` passed on its head commit, no check failed), prints the test build's install command, merges that commit on confirmation |

A `flathub-pr` branch is one commit on the base whose tree is exactly the release: the files of
its payload, and `flathub.json` and `README.md` from `build-aux/flathub/`. Everything else goes,
so a runtime bump or a finish-args change reaches Flathub the same way as a new tag. Its body links
the release and carries `build-aux/flathub/permissions.md`, which explains each permission to
Flathub's reviewers and lists the ones `0.7.x` had that are gone. A re-run rebuilds the branch from
the base and force-pushes it with a lease, and updates the title and body of its open pull request
instead of opening a second one; a release the base already has changes nothing and pushes nothing.
The script never pushes to a Flathub branch itself: what lands there is a merged pull request. It
serves the releases after the first; `1.0.0` is a new submission, made by hand ([The submission of
1.0.0](#the-submission-of-100)).

`flathub.json` keeps `disable-external-data-checker`: Flathub's own checker would otherwise open
pull requests of its own. It has no `only-arches`, so Flathub builds both `x86_64` and
`aarch64`.

## The submission of 1.0.0

The application is renamed Cautes at `1.0.0`, with the new ID `com.leinardi.Cautes`
([architecture.md, "Names"](../architecture.md#names)). Flathub takes a new ID only as a new app,
so the first published release of the rewrite is `1.0.0`, submitted as one, and the old ID is
then rebased onto it. Flathub agreed to this in
[flathub/flathub#11461](https://github.com/flathub/flathub/issues/11461) (closed 2026-12-02), on
condition that the submission asks only for the rewrite's permissions. No beta was published under
the old ID: the beta path of M5 was retired on 2026-12-16 and removed in M8. The scripts, the
workflows and the meta-tests name `flathub/com.leinardi.Cautes`, the repository the submission
creates; until it exists, `build-aux/flathub/first-submission` keeps the Flathub check from
diffing against it and `make flathub-pr` from running. The steps are
the maintainer's, following Flathub's
[submission](https://docs.flathub.org/docs/for-app-authors/submission) and
[renaming](https://docs.flathub.org/docs/for-app-authors/maintenance) guides:

1. The rename is merged, and `make release VERSION=1.0.0 FLATHUB=none` makes the GitHub release
   with its `flathub-payload.tar`. Nothing goes to Flathub yet.
2. Fork [flathub/flathub](https://github.com/flathub/flathub) with "Copy the master branch only"
   unchecked, clone the fork with `--branch=new-pr` and make a branch from `new-pr`. Add the
   payload's manifest `com.leinardi.Cautes.json` (sources at the `v1.0.0` tag), its
   `flathub.json` and the files it names, and check them with `flathub-build --install`,
   `flatpak run com.leinardi.Cautes` and `make flatpak-lint-manifest`.
3. Open the pull request against the base branch `new-pr` (not `master`), titled `Add
   com.leinardi.Cautes`, with the justification of every permission
   (`build-aux/flathub/permissions.md`), the reference to flathub/flathub#11461 and a mention of
   its two reviewers.
4. Once the review's comments are answered, the comment `bot, build` starts a test build for both
   architectures. The gate of `1.0.0` is run on it (roadmap.md, "Gate for 1.0.0"). A change asked
   by the review is a new release, `1.0.1`; a tag is never moved.
5. After approval Flathub merges the submission into a new repository,
   `flathub/com.leinardi.Cautes`, and invites the maintainer, who needs two-factor authentication
   and has a week to accept. The official build is published within a few hours.
6. Verification: `leinardi.com` verifies `com.leinardi.gst` and GX52 by DNS (Flathub's API says
   `"method":"dns"`). In Flathub's developer portal, the new application's "Verification" gives
   its token, which goes into one more TXT record at `_flathub.leinardi.com`, beside the existing
   ones.
7. The publication checkpoint, which Flathub's renaming guide requires before the rebase: the
   official build of `flathub/com.leinardi.Cautes` succeeded, and a fresh install from the public
   `flathub` remote launches on both architectures: `gh workflow run stable-check.yaml -f
   version=1.0.0` on GitHub's x86-64 and aarch64 runners, and `scripts/smoke-test.sh --stable
   1.0.0` on the development machine. Each installs `com.leinardi.Cautes//stable` into an
   installation of its own, requires `flatpak info` to show origin `flathub`, branch `stable`,
   the architecture and the version, then launches that exact ref on a headless weston and quits
   it. A failed or held build stops here: nothing is rebased.
8. `build-aux/flathub/first-submission` is deleted on `main`, so the next release is diffed
   against `flathub/com.leinardi.Cautes` and its pull request is opened there.
9. The end-of-life rebase: a pull request on `flathub/com.leinardi.gst`'s `master` that adds
   only this `flathub.json`, so the old manifest still builds, merged once Flathub's bot built it:

   ```json
   {
     "end-of-life": "The application has been renamed to com.leinardi.Cautes.",
     "end-of-life-rebase": "com.leinardi.Cautes"
   }
   ```

   At their next update, users of `com.leinardi.gst` are asked to move to `com.leinardi.Cautes`.
   Flatpak moves their data directory with them, the download counts are merged, and the old
   listing leaves the website.

From then on a release is `make release` into `flathub/com.leinardi.Cautes`, and a beta, when
one is wanted, is that repository's own `beta` branch.

## How to release

```bash
make release-dry-run [VERSION=X.Y.Z]   # optional: the dry run of the current branch
make release [VERSION=X.Y.Z]           # master (FLATHUB_BASE=beta or "beta master" once beta exists)
make flathub-merge                     # after Flathub's test build of the master PR
```

`make release` (`scripts/release.sh`) drives the whole release with the maintainer's `gh` login.
Before every step it reads back from GitHub what is already done, so **a run that stopped is
resumed by running the same command again** once the cause is fixed; it never dispatches, merges
or publishes twice. A release counts as done only once it is published: a draft left by a
`release-publish.yaml` run that stopped while publishing makes `make release` re-run that run,
not move on to Flathub. `FLATHUB=none` stops every run, the first and the resumed ones, at the
published release, with no Flathub lookup or write (`1.0.0`, [The submission of
1.0.0](#the-submission-of-100)); any other
value but empty is refused before GitHub is asked anything.

`VERSION` is optional from `1.0.0` on: without it, the version is the one `release.yaml` derives
with `svu` ([Versions and channels](#versions-and-channels)), so nothing is derived on the
maintainer's machine and no local `svu` is needed. `make release` reads it back from GitHub: an
open `release/vX.Y.Z` bump pull request into the trunk is resumed; otherwise the newest merged one
whose release is not published yet is; otherwise `release.yaml` is dispatched with no version and
the version is read from the pull request it opens. The merge confirmation, with the diff, is still
the decision point. Once the release is published, a run without `VERSION` starts the next
release, so a failed Flathub step is resumed with the `VERSION` the run prints. A version derived
by an earlier run is kept when the bump pull request is refreshed. With or without `VERSION`, only
a bump pull request opened by `github-actions[bot]` counts (the only one release-on-merge
publishes): one a person opened from `release/vX.Y.Z` is never resumed or merged. The pull
requests are read from the pulls API, every page, not GitHub's search, which can lag behind a pull
request the workflow just opened. A dispatch goes through the REST API with `return_run_details`,
so the run followed is the one GitHub started for it, never another run of the same workflow such
as a dry run dispatched meanwhile.

1. **Dispatch** `release.yaml` on the trunk with `dry_run=false` and wait for it: the policy job,
   then version-bump-pr, which opens the pull request `chore(release): bump version to X.Y.Z` from
   `release/vX.Y.Z` and dispatches CI on it. A failed run is offered one re-run of its failed jobs.
2. **The bump pull request:** if the trunk moved on since it was opened (a fix landed), the release
   is dispatched again, which refreshes it onto the new trunk. Then the state of its CI run is
   shown but not waited for (a run that needs approval may never start, and the bump changes only
   the version files): `release-publish.yaml` waits for CI on the merge commit before it tags
   anything. Its diff is shown, and on confirmation it is approved and merged with a merge commit,
   as an admin (`--admin`: the maintainer is the only reviewer, and their own approval does not
   meet the trunk's review rules) and only at the commit shown (`--match-head-commit`). Do not
   push to the branch or use "Update branch".
3. **The merge push runs `release-publish.yaml`:** release-on-merge checks that the push is the
   merge of exactly that one bump commit and waits for CI on the merge commit (up to 90 minutes),
   the gate builds and tests the merge commit and the Flathub check writes, lints and builds the
   payload, then simple-tag-and-release creates the tag by publishing the release with its three
   assets. `make release` waits for it; a failed or cancelled run is offered one re-run.
4. **The Flathub pull request** into each `FLATHUB_BASE` branch is opened, or updated if one is
   open ([The Flathub pull requests](#the-flathub-pull-requests)).
5. **`make flathub-merge`** waits for Flathub's bot to build the open pull request: its
   `flathub/build` check must have passed on the head commit (`flathub/permissions` passes before
   the build starts, so it does not count), a skipped build or any failed check stops it. It prints
   the command that installs the test build, and on confirmation merges exactly that commit (`gh pr
   merge --match-head-commit`), so a push meanwhile makes the merge fail instead.

Every prompt is a `[y/N]` on the terminal; `ASSUME_YES=1` answers yes and `ASSUME_YES=0` no. The
workflows can still be dispatched by hand (`gh workflow run release.yaml --ref main -f
version=X.Y.Z -f dry_run=false`), and `make release` picks up from whatever state that leaves.

Only one bump runs at a time (version-bump-pr's concurrency group). A newer dispatch of
`release.yaml` that queues behind a running one replaces an older pending one, as GitHub keeps one
pending run per group; dispatch it again if that was the real run.

## Dry runs

`dry_run` is the default of `release.yaml`, and a dry run may run from any ref:
`make release-dry-run [VERSION=X.Y.Z]` dispatches it on the current branch, which has to be
pushed. The policy job and version-bump-pr run exactly as in a real run: the version is resolved
(`svu` included after `1.0.0`, so "nothing to bump" fails the same way), the bump command runs,
and its patch is uploaded; nothing is pushed or opened. Then the gate runs on the dispatched commit
with the patch applied, and the Flathub check on that same patched tree: its manifest and the
`Cargo.lock` behind `cargo-sources.json` come from the bumped tree, and the manifest names the
dispatched commit (no tag exists for it). The summary lists the version and both results.

The diff of a dry run is against `master` of the Flathub repository, and is skipped, with a
notice, while `build-aux/flathub/first-submission` is committed ([The Flathub
check](#the-flathub-check)).

## Recovering a failed run

The recovery path is **`make release VERSION=X.Y.Z` again**, unchanged, once the cause is fixed
(without `VERSION` if the run had none, until the release is published; with `FLATHUB=none` if
the run had it): it resumes from the state GitHub shows, and offers a re-run of a failed run's
jobs, which is the right answer to a transient failure. Every reusable workflow finishes what
exists and fails with "needs a human" on anything that disagrees with it. By hand, the same is
"Re-run failed jobs" on the run.

| Failed at | State | What to do |
| --- | --- | --- |
| `release.yaml` policy or bump | Nothing changed | Fix the input or the history, dispatch again |
| The bump pull request's CI | PR open, nothing released | `make release` does not wait for it; decline the merge, fix on the trunk, and run it again: the PR is refreshed onto the new trunk |
| `release-publish.yaml` cancelled while pending | Bump merged, nothing tagged | A third push of a version file replaced it in release-on-merge's group: "Re-run all jobs" on it |
| `release-publish.yaml` decide | Bump merged, nothing tagged | A transient failure (API, CI timeout): re-run. A refusal (not the one bump commit): revert the change and dispatch a release |
| The gate | Bump merged, **no tag** | A transient failure (runner, network): re-run. If the code is wrong, fix it on the trunk and release the next patch version; the next bump drops the never-published `<release>` entry |
| The Flathub check | Bump merged, **no tag** | As the gate: re-run a transient failure, release the next patch version for a wrong manifest or payload |
| publish (tag, release, assets) | Gate and check passed | Re-run; a draft or a published release is finished, never replaced |
| The Flathub pull request | GitHub release exists | `make release` again (or `make flathub-pr`): the branch is rebuilt and its open pull request updated, not duplicated |
| `make flathub-pr` refuses the payload | GitHub release exists | The release's `flathub-payload.tar` is wrong, and it is never replaced: release the next patch version |
| Flathub's build bot | Flathub PR open | A packaging-only fix lands here and ships with the next release; otherwise release the next patch version, whose Flathub pull request replaces this one (close it) |

A tag is created only after the gate and is never deleted or moved ("Immutable tags" ruleset), so
a version number is never reused for different code.

## One-time setup

- **No bypass identity.** The bump lands through a pull request like any other change, so nothing
  pushes to the protected trunk; tags are created by publishing the release with `GITHUB_TOKEN`.
- **Repository settings**, in `gh-leinardi-iac`, before the first release: GitHub Actions may
  create pull requests (the bump PR); the default branch's ruleset (pull request, review, no
  deletion or force-push) with `ci-result` required, on `main` (on `rust-rewrite` until the
  cutover of 2026-12-17); the "Immutable tags" ruleset. No environment and no secret.
- **No Flathub token.** The Flathub pull requests are opened with the maintainer's own `gh` login,
  a collaborator on `flathub/com.leinardi.Cautes` ([The Flathub pull
  requests](#the-flathub-pull-requests)). A fine-grained personal access token cannot write to a
  public repository of an organisation its owner is not a member of, and a classic one's
  `public_repo` scope would reach every public repository the account can write to.
- **The first release**, `1.0.0`, is a new submission to Flathub, made by hand ([The submission of
  1.0.0](#the-submission-of-100)); `build-aux/flathub/first-submission` is committed until it is
  merged.
- **Private vulnerability reporting** on `leinardi/cautes`, which [SECURITY.md](../../SECURITY.md)
  links to: enabled, and checked once.
- **Dependabot** (`.github/dependabot.yml`): from `1.0.0` on, production Cargo dependencies are
  committed as `fix(deps)` and so trigger a patch release; dev dependencies, actions and
  pre-commit hooks are `chore(deps)`. The GNOME runtime and the `rust-stable` extension have no
  Dependabot ecosystem and are moved by hand.
- **No `CHANGELOG.md`:** the legacy one was retired in M8. A release's notes are its GitHub
  release and the metainfo's `<release>`.
