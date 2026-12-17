# Releasing

The short version. How it works, the one-time setup and the recovery table are in
[docs/internal/release.md](docs/internal/release.md).

Needs `gh` logged in as the maintainer (a collaborator on `flathub/com.leinardi.Cautes`), their SSH
key on GitHub (the Flathub branches are pushed over SSH; `FLATHUB_URL=https://...` with `gh auth
setup-git` works too), plus `jq`, `curl` and GNU `tar`. Run everything from the trunk, `main`,
up to date.

## `1.0.0`, the first release (once)

The application is renamed Cautes, `com.leinardi.Cautes`, so `1.0.0` goes to Flathub as a new
application and `com.leinardi.gst` is then rebased onto it: the steps are in
[docs/internal/release.md, "The submission of
1.0.0"](docs/internal/release.md#the-submission-of-100):

```bash
make release VERSION=1.0.0 FLATHUB=none   # dispatch, bump PR, [y/N] merge, publish; nothing on Flathub
```

then the submission by hand. Once Flathub published it, the publication checkpoint:

```bash
gh workflow run stable-check.yaml -f version=1.0.0   # x86-64 and aarch64 runners
scripts/smoke-test.sh --stable 1.0.0                 # the development machine
```

## A release (after `1.0.0`)

```bash
make release-dry-run [VERSION=X.Y.Z]  # optional: the dry run of the current branch
make release [VERSION=X.Y.Z]          # dispatch, bump PR, [y/N] merge, publish, Flathub master PR
make flathub-merge                    # once Flathub's test build passed: prints its install command, [y/N] merge
```

With no `VERSION`, the Release workflow derives it with `svu` from the Conventional Commits since
the last release, and `make release` reads it back from the bump pull request it opens; check it in
the diff before you confirm the merge. A beta, when one is wanted, is the Flathub repository's own
`beta` branch: `FLATHUB_BASE=beta` (or `'beta master'`) on `make release` and `make flathub-merge`.
A `0.x` release never goes to `master`.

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
[FLATHUB_BASE=beta]` (or `'beta master'`): it updates the open Flathub pull request
instead of opening a second one.

`ASSUME_YES=1` answers every `[y/N]` with yes, `ASSUME_YES=0` with no.
