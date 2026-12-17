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
#
# The host-against-Flatpak comparison of the machine readers (M1 acceptance). A triple is three
# snapshots read one after the other: on the host with `capture --snapshot`, in the sandbox of
# the installed Devel Flatpak with `cautes harness machine`, and on the host again; `capture
# --compare` tells what they mean (machine::compare). A difference in a stable field fails at
# once; any other outcome than equal is retried with a new triple, up to three. A suspect (a live
# field the sandbox alone reads differently) found again in another triple is a difference; one
# that does not recur is transient. The result needs an equal triple and no difference.
#
# Exit status: 0 equal, 1 difference, 3 inconclusive (no equal triple in three, no difference:
# rerun later, or find what keeps changing), 2 usage or a read that failed.
#
# Usage: scripts/compare-machine.sh <capture-binary> [<results-dir>]
#
# <capture-binary> is the capture example (make machine-capture builds a static one, which runs
# on a machine without the toolchain). The snapshots and comparisons stay in <results-dir>, a new
# temporary directory when it is not given.

set -euo pipefail

APP_ID=${CAUTES_APP_ID:-com.leinardi.Cautes.Devel}
TRIPLES=3

die() {
	echo "compare-machine: $*" >&2
	exit 2
}

if [[ $# -lt 1 || $# -gt 2 ]]; then
	echo "Usage: scripts/compare-machine.sh <capture-binary> [<results-dir>]" >&2
	exit 2
fi
capture=$(realpath "$1")
[[ -x $capture ]] || die "$capture is not an executable"
command -v flatpak >/dev/null || die "flatpak is not installed"
flatpak info "$APP_ID" >/dev/null 2>&1 || die "$APP_ID is not installed"
results=${2:-$(mktemp -d)}
mkdir -p "$results"
echo "compare-machine: results in $results"

comparisons=()
equal=0
for triple in $(seq 1 "$TRIPLES"); do
	dir=$results/triple-$triple
	mkdir -p "$dir"
	"$capture" --snapshot >"$dir/host-before.json" || die "triple $triple: the host read failed"
	flatpak run "$APP_ID" harness machine >"$dir/sandbox.json" ||
		die "triple $triple: the sandbox read failed"
	"$capture" --snapshot >"$dir/host-after.json" || die "triple $triple: the host read failed"
	status=0
	"$capture" --compare "$dir/host-before.json" "$dir/sandbox.json" "$dir/host-after.json" \
		>"$dir/comparison.json" || status=$?
	comparisons+=("$dir/comparison.json")
	case $status in
	0)
		echo "triple $triple: equal"
		equal=1
		break
		;;
	1)
		echo "triple $triple: difference in a stable field, see $dir/comparison.json"
		exit 1
		;;
	2) echo "triple $triple: the host changed while it was read" ;;
	4) echo "triple $triple: suspect, see $dir/comparison.json" ;;
	5) die "triple $triple: capture --compare could not read the snapshots, see above" ;;
	*) die "triple $triple: capture --compare exited with $status" ;;
	esac
done

status=0
"$capture" --recurring "${comparisons[@]}" >"$results/recurring.json" || status=$?
case $status in
0) ;;
1)
	echo "difference: a suspect recurs, see $results/recurring.json"
	exit 1
	;;
5) die "capture --recurring could not read the comparisons, see above" ;;
*) die "capture --recurring exited with $status" ;;
esac
if [[ $equal == 1 ]]; then
	if [[ ${#comparisons[@]} -gt 1 ]]; then
		echo "equal; the earlier triples were transient"
	else
		echo "equal"
	fi
	exit 0
fi
echo "inconclusive: no equal triple in $TRIPLES"
exit 3
