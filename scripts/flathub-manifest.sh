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
# Writes the payload of the Flathub repository from the stable manifest of a tagged tree
# (build-aux/com.leinardi.Cautes.json; docs/internal/release.md, "The Flathub payload"). The release
# attaches it as flathub-payload.tar, and every Flathub pull request (scripts/flathub-release.sh)
# carries it. A tagged git source of the app does not supply the manifest's local files, so the
# payload holds them all, at their paths relative to the manifest:
#
#   - the manifest, in which only the app's own source changes: the one `dir` source of the `cautes`
#     module becomes
#
#       {"type": "git", "url": "https://github.com/leinardi/cautes.git", "tag": TAG, "commit": COMMIT,
#        "disable-submodules": true}
#
#     in the same place (the tree's one submodule, `flatpak/`, is the legacy Flathub repository,
#     which the build does not use); everything else (the cargo-sources.json entry, the inline
#     .cargo/config.toml that vendors the crates, the runtime, the SDK extensions, the finish-args
#     and the modules) is the tagged manifest's, unchanged;
#   - every file it refers to, and every file those refer to (cargo-sources.json, the module files
#     of the engines and their patches), found by scripts/flathub-refs.jq.
#
# It fails unless the manifest has exactly one `cautes` module with exactly one `dir` source, when a
# `dir` source or another local source is left anywhere, when a referenced file is missing, and
# when a path a file names leads outside the payload (absolute, or above the manifest's directory).
# The payload directory must not exist yet or be empty; nothing is left in it on a failure.
#
# Usage: scripts/flathub-manifest.sh MANIFEST TAG COMMIT PAYLOAD_DIR
# Writes the manifest indented with four spaces, as Flathub's manifests are, and lists the payload.

set -euo pipefail

die() {
	echo "flathub-manifest: $*" >&2
	exit 1
}

REPOSITORY_URL=https://github.com/leinardi/cautes.git
REFS="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/flathub-refs.jq"

[[ $# -eq 4 ]] || die "usage: flathub-manifest.sh MANIFEST TAG COMMIT PAYLOAD_DIR"
MANIFEST="$1"
TAG="$2"
COMMIT="$3"
PAYLOAD="$4"
[[ -f "${MANIFEST}" ]] || die "${MANIFEST} is not a file"
command -v jq >/dev/null || die "jq is not on PATH"
[[ "${TAG}" =~ ^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]] ||
	die "the tag must be vX.Y.Z (got '${TAG}')"
[[ "${COMMIT}" =~ ^[0-9a-f]{40}$ ]] || die "the commit must be a full 40-hex SHA (got '${COMMIT}')"
if [[ -e "${PAYLOAD}" ]]; then
	[[ -d "${PAYLOAD}" && -z "$(ls -A "${PAYLOAD}")" ]] || die "${PAYLOAD} exists and is not an empty directory"
fi

ROOT="$(cd "$(dirname "${MANIFEST}")" && pwd)"
PAYLOAD="$(realpath -m "${PAYLOAD}")"
NAME="$(basename "${MANIFEST}")"
SOURCE="$(jq -n --arg url "${REPOSITORY_URL}" --arg tag "${TAG}" --arg commit "${COMMIT}" \
	'{type: "git", url: $url, tag: $tag, commit: $commit, "disable-submodules": true}')"

# Written into a staging directory next to the payload, moved there only once complete.
mkdir -p "$(dirname "${PAYLOAD}")"
STAGE="$(mktemp -d "${PAYLOAD}.stage.XXXXXX")"
trap 'rm -rf "${STAGE}"' EXIT

jq --indent 4 --argjson source "${SOURCE}" '
	def is_dir: type == "object" and .type == "dir";
	if (.modules | type) != "array" then error("the manifest has no modules list") else . end
	| ([.modules[] | select(type == "object" and .name == "cautes")] | length) as $apps
	| if $apps != 1 then error("the manifest has \($apps) cautes modules, expected 1") else . end
	| .modules |= map(
		if type == "object" and .name == "cautes" then
			([.sources[]? | select(is_dir)] | length) as $dirs
			| if $dirs != 1 then error("the cautes module has \($dirs) dir sources, expected 1") else . end
			| .sources |= map(if is_dir then $source else . end)
		else . end)
' "${MANIFEST}" >"${STAGE}/${NAME}" || die "could not migrate ${MANIFEST}"

# The files of the payload, relative to the manifest's directory: a queue of JSON files whose
# references are read in turn. A path is resolved against the directory of the file naming it.
declare -A SEEN=(["${NAME}"]=1)
QUEUE=("${NAME}")
while ((${#QUEUE[@]} > 0)); do
	file="${QUEUE[0]}"
	QUEUE=("${QUEUE[@]:1}")
	# The migrated manifest is read from the stage, every other file from the tree.
	if [[ "${file}" == "${NAME}" ]]; then
		read_from="${STAGE}/${NAME}"
	else
		read_from="${ROOT}/${file}"
	fi
	refs="$(jq -r -f "${REFS}" "${read_from}")" || die "${file} is not a JSON manifest or module file"
	while IFS=$'\t' read -r kind path; do
		[[ -n "${kind}" ]] || continue
		[[ "${kind}" != local ]] || die "${file} names the local source '${path}', which a payload cannot hold"
		[[ "${path}" != /* ]] || die "${file} names '${path}', outside the payload"
		dir="$(dirname "${file}")"
		relative="$(realpath -m --relative-to="${ROOT}" "${ROOT}/${dir}/${path}")"
		[[ "${relative}" != .. && "${relative}" != ../* ]] ||
			die "${file} names '${path}', outside the payload"
		[[ -f "${ROOT}/${relative}" ]] || die "${file} names '${path}', which does not exist"
		[[ -z "${SEEN[${relative}]:-}" ]] || continue
		SEEN["${relative}"]=1
		mkdir -p "${STAGE}/$(dirname "${relative}")"
		cp "${ROOT}/${relative}" "${STAGE}/${relative}"
		[[ "${kind}" != json ]] || QUEUE+=("${relative}")
	done <<<"${refs}"
done

# No dir source may be left anywhere: the build would read a directory Flathub does not have.
if (($(jq '[.. | objects | select(.type? == "dir")] | length' "${STAGE}/${NAME}") > 0)); then
	die "a dir source is left outside the cautes module"
fi

mkdir -p "${PAYLOAD}"
cp -R "${STAGE}/." "${PAYLOAD}/"
echo "flathub-manifest: the payload of ${TAG} in ${PAYLOAD}:"
(cd "${PAYLOAD}" && find . -type f -printf '%P\n' | LC_ALL=C sort)
