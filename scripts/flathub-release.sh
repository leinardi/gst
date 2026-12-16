#!/usr/bin/env bash
#
# Copyright 2026 Roberto Leinardi.
#
# This program is free software: you can redistribute it and/or modify
# it under the terms of the GNU General Public License as published by
# the Free Software Foundation, either version 3 of the License, or
# (at your option) any later version.
#
# This program is distributed in the hope that it will be useful,
# but WITHOUT ANY WARRANTY; without even the implied warranty of
# MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
# GNU General Public License for more details.
#
# You should have received a copy of the GNU General Public License
# along with this program.  If not, see <https://www.gnu.org/licenses/>.
#
# The maintainer's side of the Flathub repository (docs/internal/release.md, "The Flathub pull
# requests"). It keeps a clone of flathub/com.leinardi.Cautes under FLATHUB_DIR, prepares a branch
# there, pushes it with the maintainer's own git login and opens its pull request with the
# maintainer's gh login (or updates the one already open). It never pushes to `master`, and pushes
# `beta` only to create it.
#
#   pr VERSION BASE    a branch cautes/vVERSION-BASE from BASE (beta or master) of one commit whose
#                      tree is the release vVERSION: the files of its flathub-payload.tar asset,
#                      build-aux/flathub/flathub.json and build-aux/flathub/README.md, and nothing
#                      else (the first one removes the legacy Python tree and its submodules).
#                      Against master before 1.0.0 it is the test build of the beta branch (never
#                      merged).
#   beta VERSION SHA   creates `beta` at SHA, the head of the open cautes/vVERSION-master pull
#                      request, once Flathub's test build (BUILD_CHECK) passed on that very commit
#                      and the branch still points at it; then closes that pull request. The push
#                      is create-only (it fails if `beta` exists). Run again, it finishes closing
#                      the pull request when `beta` already points at SHA, and stops when it points
#                      elsewhere.
#   merge BASE         waits for the open cautes/* pull request into BASE to pass Flathub's test
#                      build (the BUILD_CHECK check, on its head commit, with no other check
#                      failing), prints the test build's install command, and merges that commit on
#                      confirmation (ASSUME_YES=1 answers yes, ASSUME_YES=0 no). A 0.x pull request
#                      into master, the test build of the beta branch, is refused.
#
# The payload is downloaded from the release and checked before anything is extracted or pushed:
# its entries are regular files and directories only (no link, no device), with relative paths
# whose components never start with a dot (no .., no .git), each listed once; its files are
# com.leinardi.Cautes.json and cargo-sources.json at the top and files under modules/ and patches/,
# and exactly the files the manifest refers to (scripts/flathub-refs.jq), whatever it names; and
# the manifest names the tag and the commit the tag points at. It is extracted into a fresh
# temporary directory, never into the clone, and the tree there is checked again before it is
# copied. Re-running `pr` rebuilds its branch from the base and force-pushes it (with a lease), so
# it also refreshes an open pull request.
#
# Usage: scripts/flathub-release.sh pr VERSION BASE | beta VERSION SHA | merge BASE
#
# Environment: FLATHUB_DIR (the directory holding the Flathub clone, required), FLATHUB_URL (what
# it clones and pushes to, default the SSH URL of the Flathub repository; an existing clone of the
# same repository under another URL is switched to it), and for the tests UPSTREAM_URL and
# RELEASES_URL (default: the GitHub repository and its release downloads), GH (default: gh), POLL_SECONDS (default 30), WAIT_SECONDS (how long merge waits for
# the test build, default 7200) and BUILD_CHECK (the check of Flathub's test build, default
# flathub/build).

set -euo pipefail
# The checks parse tar's verbose listing and sort paths: one locale for both.
export LC_ALL=C

die() {
	echo "flathub-release: $*" >&2
	exit 1
}

APP_ID=com.leinardi.Cautes
FLATHUB_REPO="flathub/${APP_ID}"
FLATHUB_URL="${FLATHUB_URL:-git@github.com:${FLATHUB_REPO}.git}"
UPSTREAM_URL="${UPSTREAM_URL:-https://github.com/leinardi/cautes.git}"
RELEASE_PAGES=https://github.com/leinardi/cautes/releases
RELEASES_URL="${RELEASES_URL:-${RELEASE_PAGES}}"
GH="${GH:-gh}"
POLL_SECONDS="${POLL_SECONDS:-30}"
WAIT_SECONDS="${WAIT_SECONDS:-7200}"
BUILD_CHECK="${BUILD_CHECK:-flathub/build}"
FILES_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../build-aux/flathub" && pwd)"
REFS="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/flathub-refs.jq"
PAYLOAD_ASSET=flathub-payload.tar
APP_SOURCE='.modules[] | select(type == "object" and .name == "cautes") | .sources[]
	| select(type == "object" and .type == "git")'
# A path in the payload: relative, its components made of these characters and never starting
# with a dot, so no .., no .git, no hidden file; a directory entry may end in a slash.
PAYLOAD_PATH='^[A-Za-z0-9_+-][A-Za-z0-9._+-]*(/[A-Za-z0-9_+-][A-Za-z0-9._+-]*)*/?$'

usage() {
	die "usage: flathub-release.sh pr VERSION BASE | beta VERSION SHA | merge BASE"
}

check_version() {
	[[ "$1" =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]] ||
		die "the version must be X.Y.Z (got '$1')"
}

# OWNER/NAME of a GitHub URL in its HTTPS, SSH or scp-like form, or the URL itself for anything
# else (a local path), so the two spellings of one repository compare equal.
github_repository() {
	local url="${1%.git}"
	url="${url#https://github.com/}"
	url="${url#ssh://git@github.com/}"
	url="${url#git@github.com:}"
	echo "${url}"
}

# The clone, fetched and clean, in the working directory.
open_clone() {
	[[ -n "${FLATHUB_DIR:-}" ]] || die "FLATHUB_DIR is not set"
	local clone="${FLATHUB_DIR}/${APP_ID}"
	if [[ ! -d "${clone}/.git" ]]; then
		mkdir -p "${FLATHUB_DIR}"
		git clone --quiet "${FLATHUB_URL}" "${clone}"
	fi
	cd "${clone}"
	local origin
	origin="$(git config --get remote.origin.url)"
	if [[ "${origin}" != "${FLATHUB_URL}" ]]; then
		[[ "$(github_repository "${origin}")" == "$(github_repository "${FLATHUB_URL}")" ]] ||
			die "${clone} is a clone of ${origin}, not ${FLATHUB_URL}"
		git remote set-url origin "${FLATHUB_URL}"
		echo "${clone}: origin is now ${FLATHUB_URL} (was ${origin})."
	fi
	[[ -z "$(git status --porcelain)" ]] || die "${clone} has uncommitted changes"
	git fetch --quiet --prune origin
}

has_branch() {
	git show-ref --verify --quiet "refs/remotes/origin/$1"
}

# The commit tag $1 names on the upstream repository (the peeled one for an annotated tag).
tag_commit() {
	local refs
	refs="$(git ls-remote "${UPSTREAM_URL}" "refs/tags/$1" "refs/tags/$1^{}")"
	[[ -n "${refs}" ]] || die "the tag $1 does not exist on ${UPSTREAM_URL}"
	awk -v peeled="refs/tags/$1^{}" '
		$2 == peeled { found = $1 } { last = $1 } END { print (found != "" ? found : last) }' <<<"${refs}"
}

# Downloads asset $2 of release $1 into directory $3.
download() {
	curl -fsSL --retry 3 -o "$3/$2" "${RELEASES_URL}/download/$1/$2" ||
		die "could not download $2 of the release $1"
}

# Rebuilds branch $1 from origin/$2, lets the caller change the tree, commits it with message $3,
# and pushes it. Exits 0 with a note when the tree equals the base's.
commit_and_push() {
	local branch="$1" base="$2" message="$3"
	git add --all
	if git diff --cached --quiet "origin/${base}"; then
		echo "Nothing to change: ${base} already has this tree."
		git switch --quiet --detach "origin/${base}"
		git branch --quiet -D "${branch}"
		exit 0
	fi
	git commit --quiet --no-verify -m "${message}"
	git --no-pager show --stat --format='%s' HEAD
	git push --quiet --force-with-lease origin "HEAD:refs/heads/${branch}"
}

# The URL of the open pull request of branch $1 into $2, empty when there is none.
open_pull_request() {
	"${GH}" pr list --repo "${FLATHUB_REPO}" --head "$1" --base "$2" --state open \
		--json url --jq '.[0].url // empty'
}

# Opens the pull request of branch $1 into $2 with title $3 and body $4, or updates the open one.
publish_pull_request() {
	local url
	url="$(open_pull_request "$1" "$2")"
	if [[ -n "${url}" ]]; then
		"${GH}" pr edit "${url}" --repo "${FLATHUB_REPO}" --title "$3" --body "$4" >/dev/null
		echo
		echo "Updated the pull request: ${url}"
	else
		url="$("${GH}" pr create --repo "${FLATHUB_REPO}" --base "$2" --head "$1" --title "$3" --body "$4")"
		echo
		echo "Opened the pull request: ${url}"
	fi
}

pr() {
	local version="$1" base="$2"
	check_version "${version}"
	check_base "${base}"
	local tag="v${version}" branch="cautes/v${version}-${base}"
	local commit
	commit="$(tag_commit "${tag}")"

	# Fetched, checked and extracted before the clone is touched, so a refused release leaves it as
	# it was.
	ASSETS="$(mktemp -d)"
	trap 'rm -rf "${ASSETS}"' EXIT
	download "${tag}" "${PAYLOAD_ASSET}" "${ASSETS}"
	check_payload "${ASSETS}/${PAYLOAD_ASSET}" "${tag}" "${commit}"
	local files
	files="$(payload_files "${ASSETS}/${PAYLOAD_ASSET}")"
	mkdir "${ASSETS}/payload"
	tar --extract --no-same-owner --no-same-permissions --file="${ASSETS}/${PAYLOAD_ASSET}" \
		--directory="${ASSETS}/payload" || die "could not extract the release's ${PAYLOAD_ASSET}"
	[[ -z "$(find "${ASSETS}/payload" -mindepth 1 ! -type f ! -type d -print -quit)" ]] ||
		die "the extracted payload holds something other than files and directories"
	[[ "$(cd "${ASSETS}/payload" && find . -type f -printf '%P\n' | LC_ALL=C sort)" == "${files}" ]] ||
		die "the extracted payload is not the files its listing named"

	open_clone
	has_branch "${base}" || die "${FLATHUB_REPO} has no ${base} branch yet: run 'pr ${version} master' and 'beta ${version} SHA' first"
	local legacy=true
	# The Rust manifest vendors the crates from cargo-sources.json; the legacy Python one does not.
	if git show "origin/${base}:${APP_ID}.json" 2>/dev/null |
		jq -e '[.modules[]? | select(type == "object" and .name == "cautes") | .sources[]?
			| select(. == "cargo-sources.json")] | length > 0' >/dev/null 2>&1; then
		legacy=false
	fi

	git switch --quiet --force-create "${branch}" "origin/${base}"
	# Everything goes, the submodules too: the tree is the payload, flathub.json and the README.
	git rm -r --quiet -- .
	if [[ -f .gitmodules ]]; then
		rm -f .gitmodules
	fi
	cp -R "${ASSETS}/payload/." .
	cp "${FILES_DIR}/flathub.json" flathub.json
	cp "${FILES_DIR}/README.md" README.md

	local title body
	if [[ "${legacy}" == true ]]; then
		title="Migrate to the Rust rewrite (${tag})"
	else
		title="Update to ${tag}"
	fi
	body="Release: ${RELEASE_PAGES}/tag/${tag}

The manifest, cargo-sources.json, the module files of the engines and their patches are the release's flathub-payload.tar; flathub.json and README.md come from build-aux/flathub in leinardi/cautes.

$(cat "${FILES_DIR}/permissions.md")"
	if [[ "${legacy}" == true ]]; then
		body="${body}

Replaces the Python application (0.7.x) with the Rust rewrite and removes the files only it used (the Python modules, the PyPI dependencies, stress-ng, lm-sensors and the submodules)."
	fi
	if [[ "${base}" == master && "${version}" == 0.* ]]; then
		title="${title}: test build for the beta branch"
		body="${body}

Test build for the new beta branch: not to be merged into master. Once the build passes, beta is created at this pull request's tested head commit, and this pull request is closed."
	fi
	commit_and_push "${branch}" "${base}" "${title}"
	publish_pull_request "${branch}" "${base}" "${title}" "${body}"
	if [[ "${base}" == master && "${version}" == 0.* ]]; then
		echo
		echo "Once the bot's test build passes, with the head commit it built:"
		echo "  make flathub-beta VERSION=${version} TESTED=$(git rev-parse HEAD)"
	fi
}

# The regular files of payload $1, one a line, sorted, from its listing (nothing is extracted).
payload_files() {
	tar --list --verbose --numeric-owner --file="$1" |
		awk 'substr($1, 1, 1) == "-" { print $6 }' | LC_ALL=C sort
}

# Checks payload $1 of tag $2 at commit $3 from its listing and the files read out of it, before
# anything is extracted.
check_payload() {
	local tar="$1" tag="$2" commit="$3" listing
	listing="$(tar --list --verbose --numeric-owner --file="${tar}")" ||
		die "the release's ${PAYLOAD_ASSET} is not a tar archive"
	[[ -n "${listing}" ]] || die "the release's ${PAYLOAD_ASSET} is empty"
	local line type name
	while IFS= read -r line; do
		type="${line:0:1}"
		# Mode, owner, size, date, time, name: a name with a blank, or a link's "-> target", has more.
		name="$(awk 'NF == 6 { print $6 }' <<<"${line}")"
		[[ "${type}" == - || "${type}" == d ]] ||
			die "${PAYLOAD_ASSET} holds an entry that is not a regular file or a directory: ${line}"
		[[ -n "${name}" && "${name}" =~ ${PAYLOAD_PATH} ]] ||
			die "${PAYLOAD_ASSET} holds a path that is not allowed: ${line}"
		name="${name%/}"
		if [[ "${type}" == d ]]; then
			[[ "${name}" == modules || "${name}" == patches || "${name}" == modules/* || "${name}" == patches/* ]] ||
				die "${PAYLOAD_ASSET} holds a directory outside modules/ and patches/: ${name}"
		else
			[[ "${name}" == "${APP_ID}.json" || "${name}" == cargo-sources.json ||
				"${name}" == modules/* || "${name}" == patches/* ]] ||
				die "${PAYLOAD_ASSET} holds a file outside the manifest, cargo-sources.json, modules/ and patches/: ${name}"
		fi
	done <<<"${listing}"
	local duplicates
	duplicates="$(awk '{ name = $6; sub(/\/$/, "", name); print name }' <<<"${listing}" | LC_ALL=C sort | uniq -d)"
	[[ -z "${duplicates}" ]] || die "${PAYLOAD_ASSET} lists an entry more than once: ${duplicates//$'\n'/, }"

	local files
	files="$(payload_files "${tar}")"
	grep -qxF "${APP_ID}.json" <<<"${files}" || die "${PAYLOAD_ASSET} has no ${APP_ID}.json"
	tar --extract --to-stdout --file="${tar}" "${APP_ID}.json" |
		jq -e --arg tag "${tag}" --arg commit "${commit}" \
			"[${APP_SOURCE}] | length == 1 and .[0].tag == \$tag and .[0].commit == \$commit" >/dev/null ||
		die "the release's ${APP_ID}.json does not name ${tag} at ${commit}"

	# The files the manifest refers to, read out of the archive one by one (to stdout, never to
	# disk), resolved against the directory of the file naming them.
	local -A wanted=(["${APP_ID}.json"]=1)
	local queue=("${APP_ID}.json") file refs kind path relative
	while ((${#queue[@]} > 0)); do
		file="${queue[0]}"
		queue=("${queue[@]:1}")
		grep -qxF "${file}" <<<"${files}" || die "${PAYLOAD_ASSET} has no ${file}, which the manifest refers to"
		refs="$(tar --extract --to-stdout --file="${tar}" "${file}" | jq -r -f "${REFS}")" ||
			die "${file} in ${PAYLOAD_ASSET} is not a JSON manifest or module file"
		while IFS=$'\t' read -r kind path; do
			[[ -n "${kind}" ]] || continue
			[[ "${kind}" != local ]] || die "${file} names the local source '${path}'"
			[[ "${path}" != /* ]] || die "${file} names '${path}', outside the payload"
			relative="$(realpath -m --relative-to=/payload "/payload/$(dirname "${file}")/${path}")"
			[[ "${relative}" != .. && "${relative}" != ../* ]] || die "${file} names '${path}', outside the payload"
			[[ -z "${wanted[${relative}]:-}" ]] || continue
			wanted["${relative}"]=1
			if [[ "${kind}" == json ]]; then
				queue+=("${relative}")
			else
				grep -qxF "${relative}" <<<"${files}" || die "${PAYLOAD_ASSET} has no ${relative}, which ${file} refers to"
			fi
		done <<<"${refs}"
	done
	local expected
	expected="$(printf '%s\n' "${!wanted[@]}" | LC_ALL=C sort)"
	[[ "${files}" == "${expected}" ]] || die "${PAYLOAD_ASSET} does not hold exactly the files the manifest refers to:
$(diff <(echo "${expected}") <(echo "${files}") || true)"
}

beta() {
	local version="$1" tested="$2"
	check_version "${version}"
	[[ "${tested}" =~ ^[0-9a-f]{40}$ ]] || die "the tested commit must be a full 40-hex SHA (got '${tested}')"
	local source="cautes/v${version}-master"
	open_clone
	local url
	url="$(open_pull_request "${source}" master)"
	if has_branch beta; then
		# A retry: the push succeeded before, only the close is left. beta elsewhere stops here.
		[[ "$(git rev-parse origin/beta)" == "${tested}" ]] ||
			die "${FLATHUB_REPO} already has a beta branch, at $(git rev-parse --short origin/beta), not ${tested:0:12}: update it with 'pr VERSION beta'"
		echo "beta is already at ${tested:0:12}."
	else
		[[ -n "${url}" ]] || die "no open pull request from ${source} into master: run 'pr ${version} master' first"
		has_branch "${source}" || die "no ${source} branch: run 'pr ${version} master' first"
		# The branch, the pull request's head and the commit Flathub built must be one commit.
		local head
		head="$("${GH}" pr view "${url}" --repo "${FLATHUB_REPO}" --json headRefOid --jq .headRefOid)"
		[[ "${head}" == "${tested}" ]] ||
			die "the head of ${url} is ${head:-unknown}, not the tested ${tested:0:12}: it moved, so its build must pass again"
		[[ "$(git rev-parse "origin/${source}")" == "${tested}" ]] ||
			die "${source} is at $(git rev-parse --short "origin/${source}"), not the tested ${tested:0:12}"
		git merge-base --is-ancestor origin/master "${tested}" ||
			die "${source} is not based on the current master: run 'pr ${version} master' again"
		local checks build failed
		checks="$("${GH}" pr checks "${url}" --repo "${FLATHUB_REPO}" --json name,bucket \
			--jq '.[] | "\(.bucket) \(.name)"' 2>/dev/null || true)"
		failed="$(grep -E '^(fail|cancel) ' <<<"${checks}" || true)"
		[[ -z "${failed}" ]] || die "the checks of ${url} failed:
${failed}"
		build="$(awk -v name="${BUILD_CHECK}" '$2 == name { print $1 }' <<<"${checks}")"
		[[ "${build}" == pass ]] || die "${BUILD_CHECK} has not passed on ${url} (${build:-not reported}): wait for Flathub's test build"
		# The checks just read are the head's: a push between the two reads would be a build of
		# another commit.
		head="$("${GH}" pr view "${url}" --repo "${FLATHUB_REPO}" --json headRefOid --jq .headRefOid)"
		[[ "${head}" == "${tested}" ]] ||
			die "the head of ${url} moved to ${head:-unknown} while its checks were read: run it again"
		# Create-only: the empty lease fails the push if beta appeared meanwhile.
		git push --quiet --force-with-lease=refs/heads/beta: origin "${tested}:refs/heads/beta"
		echo "Created beta at ${tested:0:12}: its official build starts now."
	fi
	if [[ -n "${url}" ]]; then
		"${GH}" pr close "${url}" --repo "${FLATHUB_REPO}" \
			--comment "beta was created at ${tested:0:12}, the head this pull request's test build passed on; this test build is not merged into master."
		echo "Closed the test-build pull request: ${url}"
	fi
}

check_base() {
	[[ "$1" == beta || "$1" == master ]] || die "the base must be beta or master (got '$1')"
}

# Asks $1; yes only on an explicit y. ASSUME_YES=1 answers yes and ASSUME_YES=0 no, unasked.
confirm() {
	if [[ "${ASSUME_YES:-}" == 1 ]]; then
		echo "$1 [y/N] y (ASSUME_YES)"
		return 0
	fi
	if [[ "${ASSUME_YES:-}" == 0 ]]; then
		echo "$1 [y/N] n (ASSUME_YES)"
		return 1
	fi
	local answer=""
	if ! { exec 3</dev/tty; } 2>/dev/null; then
		echo "$1 [y/N] n (no terminal)"
		return 1
	fi
	read -r -u 3 -p "$1 [y/N] " answer || true
	exec 3<&-
	[[ "${answer}" == [yY] || "${answer}" == [yY][eE][sS] ]]
}

merge() {
	local base="$1"
	check_base "${base}"
	local found
	found="$("${GH}" pr list --repo "${FLATHUB_REPO}" --base "${base}" --state open \
		--json url,headRefName --jq '.[] | select(.headRefName | startswith("cautes/")) | "\(.url) \(.headRefName)"')"
	[[ -n "${found}" ]] || die "no open cautes/* pull request into ${base}: run make release or make flathub-pr first"
	[[ "$(wc -l <<<"${found}")" -eq 1 ]] || die "more than one open cautes/* pull request into ${base}:
${found}"
	local url head
	read -r url head <<<"${found}"
	[[ ! ("${base}" == master && "${head}" =~ ^cautes/v0\.) ]] ||
		die "${url} is a 0.x release into master, the test build of the beta branch: create beta with make flathub-beta instead"

	# The commit the checks are read for and the merge is pinned to: a push to the branch meanwhile
	# makes the merge fail instead of merging a commit nobody saw built.
	local commit
	commit="$("${GH}" pr view "${url}" --repo "${FLATHUB_REPO}" --json headRefOid --jq .headRefOid)"
	[[ "${commit}" =~ ^[0-9a-f]{40}$ ]] || die "could not read the head commit of ${url} (got '${commit}')"

	# Flathub's bot reports on the head commit; other checks (flathub/permissions) can pass before
	# the build has started, so the build's own check must be there and have passed. Any failed
	# check stops it, and a skipped build is no build.
	local checks failed build waited=0
	while :; do
		checks="$("${GH}" pr checks "${url}" --repo "${FLATHUB_REPO}" --json name,bucket \
			--jq '.[] | "\(.bucket) \(.name)"' 2>/dev/null || true)"
		failed="$(grep -E '^(fail|cancel) ' <<<"${checks}" || true)"
		[[ -z "${failed}" ]] || die "the checks of ${url} failed:
${failed}"
		build="$(awk -v name="${BUILD_CHECK}" '$2 == name { print $1 }' <<<"${checks}")"
		[[ "${build}" != skipping ]] || die "${BUILD_CHECK} was skipped on ${url}: there is no test build to merge"
		[[ "${build}" != pass ]] || break
		((waited < WAIT_SECONDS)) || die "${BUILD_CHECK} has not passed on ${url} after ${WAIT_SECONDS} seconds"
		((waited == 0)) && echo "Waiting for ${BUILD_CHECK} on ${url} (Flathub's test build)."
		sleep "${POLL_SECONDS}"
		((waited += POLL_SECONDS))
	done
	echo "The test build of ${url} passed, at ${commit:0:12}:"
	local line
	while read -r line; do
		echo "  ${line}"
	done <<<"${checks}"
	local ref
	ref="$("${GH}" pr view "${url}" --repo "${FLATHUB_REPO}" --json comments --jq '.comments[].body' |
		grep -oE 'https://dl\.flathub\.org/build-repo/[0-9]+/[^ )>"]+\.flatpakref' | tail -n 1 || true)"
	if [[ -n "${ref}" ]]; then
		echo "Try the test build: flatpak install --user ${ref}"
	fi
	confirm "Merge ${url} into ${base}, publishing it on Flathub?" ||
		die "not merged: run make flathub-merge again to merge it"
	"${GH}" pr merge "${url}" --repo "${FLATHUB_REPO}" --merge --match-head-commit "${commit}"
	echo "Merged: Flathub's official build of ${base} starts now, and publishes it within a few hours."
}

command -v jq >/dev/null || die "jq is not on PATH"
command -v curl >/dev/null || die "curl is not on PATH"
command -v tar >/dev/null || die "tar is not on PATH"
command -v "${GH}" >/dev/null || die "${GH} is not on PATH"
case "${1:-}" in
pr)
	[[ $# -eq 3 ]] || usage
	pr "$2" "$3"
	;;
beta)
	[[ $# -eq 3 ]] || usage
	beta "$2" "$3"
	;;
merge)
	[[ $# -eq 2 ]] || usage
	merge "$2"
	;;
*) usage ;;
esac
