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

# The page-cache check of the memory test worker (M2 acceptance): fills the page cache by reading
# a scratch file on disk, then runs one round of cautes-ramtest at its default size, which must come
# partly from reclaimed cache, and requires it to pass on the first attempt.
#
# Usage: scripts/ramtest-page-cache.sh <cautes-ramtest> [scratch-dir]
#
# The scratch file goes in scratch-dir (default /var/tmp), which must be on disk, not tmpfs: tmpfs
# pages are not reclaimable. It grows in steps of 1 GiB, each written then read, until the size the
# default rule selects exceeds MemFree by at least a quarter of itself, so at least that much must
# come from reclaimed cache. The script then records MemFree, MemAvailable, Cached and the selected
# size, runs one round at the default size with standard input held open, and requires done with
# reason complete, one round and no errors, and exit status 0. The scratch file is removed on exit.

set -euo pipefail

usage() {
	echo "Usage: scripts/ramtest-page-cache.sh <cautes-ramtest> [scratch-dir]" >&2
	exit 2
}

[[ $# -ge 1 && $# -le 2 ]] || usage
worker=$1
scratch_dir=${2:-/var/tmp}
[[ -x $worker ]] || {
	echo "ramtest-page-cache: $worker is not executable" >&2
	exit 2
}
if [[ $(stat -f -c %T "$scratch_dir") == tmpfs ]]; then
	echo "ramtest-page-cache: $scratch_dir is tmpfs, whose pages are not reclaimable" >&2
	exit 2
fi

# One step of the scratch file, in MiB, and the disk space left free, in KiB.
STEP_MIB=1024
DISK_SPARE_KIB=$((2 * 1024 * 1024))

work=$(mktemp -d)
scratch=$(mktemp -p "$scratch_dir" ramtest-page-cache.XXXXXX)
trap 'rm -rf "$work" "$scratch"' EXIT

meminfo() {
	awk -v key="$1:" '$1 == key { print $2; exit }' /proc/meminfo
}

# The default size of the worker, in KiB: what is available less the reserve, where the reserve is
# the larger of a tenth of MemTotal and the headroom, and the headroom the smaller of 1 GiB and a
# quarter of MemTotal (architecture.md, "Size, filling and back-off").
default_kib() {
	local total=$1 available=$2 headroom reserve
	headroom=$((total / 4 < 1048576 ? total / 4 : 1048576))
	reserve=$((total / 10 > headroom ? total / 10 : headroom))
	echo $((available - reserve))
}

total=$(meminfo MemTotal)
step=0
while :; do
	free=$(meminfo MemFree)
	available=$(meminfo MemAvailable)
	cached=$(meminfo Cached)
	selected=$(default_kib "$total" "$available")
	# The selected size must exceed MemFree by a quarter of itself: selected - free >= selected / 4.
	if ((selected > 0 && 4 * (selected - free) >= selected)); then
		break
	fi
	if (($(df -k --output=avail "$scratch_dir" | tail -n 1) < STEP_MIB * 1024 + DISK_SPARE_KIB)); then
		echo "ramtest-page-cache: no room in $scratch_dir for more cache after $step GiB" \
			"(MemFree $free KiB, selected $selected KiB)" >&2
		exit 1
	fi
	dd if=/dev/zero of="$scratch" bs=1M count="$STEP_MIB" seek=$((step * STEP_MIB)) \
		conv=notrunc,fsync status=none
	cat "$scratch" >/dev/null
	step=$((step + 1))
done

echo "before launch: MemFree $free KiB, MemAvailable $available KiB, Cached $cached KiB," \
	"selected $selected KiB, scratch file $step GiB"

# Standard input stays open, as under the application: its end would be a stop.
mkfifo "$work/stdin"
exec 3<>"$work/stdin"
status=0
"$worker" --rounds 1 <&3 >"$work/run.jsonl" || status=$?
exec 3>&-

started=$(grep '"event":"started"' "$work/run.jsonl" || true)
done_line=$(grep '"event":"done"' "$work/run.jsonl" || true)
echo "started: ${started:-none}"
echo "done: ${done_line:-none}"
echo "exit status: $status"
if [[ $status -eq 0 && $done_line == *'"reason":"complete"'* && $done_line == *',"errors":0,'* &&
	$done_line == *'"rounds":1,'* ]]; then
	echo "ramtest-page-cache: pass"
else
	echo "ramtest-page-cache: fail" >&2
	exit 1
fi
