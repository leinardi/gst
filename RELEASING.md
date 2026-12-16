# Releasing

The short version. How it works, the channels, the one-time setup and the recovery table are in
[docs/internal/release.md](docs/internal/release.md).

Needs `gh` logged in as the maintainer (a collaborator on `flathub/com.leinardi.Cautes`), their SSH
key on GitHub (the Flathub branches are pushed over SSH; `FLATHUB_URL=https://...` with `gh auth
setup-git` works too), plus `jq`, `curl` and GNU `tar`. Run everything from the trunk,
`rust-rewrite` (`main` from `1.0.0`), up to date.

## `1.0.0`, the first release (once)

The application is renamed Cautes, `com.leinardi.Cautes`, so `1.0.0` goes to Flathub as a new
application and `com.leinardi.gst` is then rebased onto it: the steps are in
[docs/internal/release.md, "The submission of
1.0.0"](docs/internal/release.md#the-submission-of-100). The first beta below is retired and never
run; M8 moves the commands to the new ID.

## The first beta (`0.99.0`, retired)

`flathub/com.leinardi.Cautes` has no `beta` branch yet, so the first release stops at GitHub and
the branch is made from a test build that passed:

```bash
make release-dry-run VERSION=0.99.0       # optional: the dry run of the current branch
make release VERSION=0.99.0 FLATHUB=none  # dispatch, bump PR, [y/N] merge, publish; nothing on Flathub
make flathub-pr VERSION=0.99.0 FLATHUB_BASE=master   # the test build: a PR into master, never merged
make flathub-beta VERSION=0.99.0 TESTED=<commit>     # once its build passed: the commit it printed
scripts/smoke-test.sh --beta 0.99.0                  # once Flathub published beta: install and launch it
gh workflow run beta-check.yaml --ref rust-rewrite -f version=0.99.0   # the same on both CI runners
```

## A release to beta

```bash
make release-dry-run VERSION=0.99.1  # optional: the dry run of the current branch
make release VERSION=0.99.1          # dispatch, bump PR, [y/N] merge, publish, Flathub beta PR
make flathub-merge                   # once Flathub's test build passed: prints its install command, [y/N] merge
```

Before `1.0.0` the version is always given, and is a `0.99.x` or `1.0.0` itself. From `1.0.0`
on, with no `VERSION`, the Release workflow derives it with `svu` from the Conventional Commits
since the last release, and `make release` reads it back from the bump pull request it opens;
check it in the diff before you confirm the merge.

## Stable (`1.0.0` or later)

To beta and stable at once:

```bash
make release FLATHUB_BASE='beta master'   # or FLATHUB_BASE=master: stable only
make flathub-merge                        # the beta PR, once its test build passed
make flathub-merge FLATHUB_BASE=master    # the master PR, likewise
```

Or a release already tested on beta, promoted to stable:

```bash
make flathub-promote VERSION=X.Y.Z
make flathub-merge FLATHUB_BASE=master
```

A `0.x` release goes to beta only: `master` is refused for it.

## When something fails

Fix the cause, then run **the same `make release` command again**. It reads from GitHub what is
already done and continues from there: it never dispatches, merges or publishes twice. Without
`VERSION` it resumes the open bump pull request, or a merged one whose release is not published
yet. Once the release is published, a run without `VERSION` would start the next release, so a
failed Flathub step is resumed with the command the run printed, `make release VERSION=X.Y.Z
FLATHUB_BASE=...`. A failed or cancelled workflow run is offered one re-run of its failed jobs.
The bump pull request's CI is shown, not waited for: `release-publish.yaml` runs CI on the merge
commit before it tags. To fix a real bug first, decline the merge and fix it on the trunk: the
next run refreshes the pull request onto it.

The Flathub step alone can be repeated with `make flathub-pr VERSION=X.Y.Z
[FLATHUB_BASE='beta master']` (or `master` alone): it updates the open Flathub pull request
instead of opening a second one.

`ASSUME_YES=1` answers every `[y/N]` with yes, `ASSUME_YES=0` with no.
