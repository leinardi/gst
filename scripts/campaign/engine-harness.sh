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


# One trial of the fault-injection campaign through the supervisor: the adapter between
# scripts/campaign/inject.py and `cautes harness trial`, with the interface of the spike's
# engine-patched.sh (docs/internal/research/spikes/07-engine-modules.md):
#
#   engine-harness.sh mlucas-<build> <cpu> <seconds> <run dir> [ignored]
#
# runs one Mlucas of that build on that CPU for the dwell, at the length the spike gave that CPU,
# keeps what the trial printed in <run dir>/trial.jsonl, judges it again with classify.py from the
# raw evidence alone, and prints RESULT<TAB>status<TAB>seconds<TAB>detail: the supervisor's
# outcome (pass, fail, crash, hang, guard_failed, or error for anything else) when the reference
# agrees, or disagree with both.
#
# CAUTES_HARNESS is the harness command (default: the installed Devel Flatpak); CAUTES_TRIAL_ARGS adds
# arguments to the trial (--libexec, --load-pattern, --mislabel).

set -u

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
engine=$1 cpu=$2 dwell=$3 rundir=$4
read -r -a harness <<<"${CAUTES_HARNESS:-flatpak run --die-with-parent --command=cautes com.leinardi.Cautes.Devel}"
read -r -a extra <<<"${CAUTES_TRIAL_ARGS:-}"
# The spike's lengths by CPU; 16K and 32K reject radix sets for round-off on a healthy CPU.
lengths=(8 64 128 256 512 16 32)
fft=${lengths[cpu % ${#lengths[@]}]}
start=$(date +%s)

mkdir -p "$rundir" || {
	printf 'RESULT\terror\t0\tcannot make %s\n' "$rundir"
	exit 0
}
"${harness[@]}" harness trial --build "${engine#mlucas-}" --cpu "$cpu" --fft "$fft" \
	--dwell "$dwell" "${extra[@]}" >"$rundir/trial.jsonl" 2>"$rundir/trial.log" &
child=$!
trap 'kill -KILL "$child" 2>/dev/null; exit 130' INT TERM HUP
wait "$child"
status=$?
seconds=$(($(date +%s) - start))

supervisor=$(jq -r 'select(has("trial")) | .trial.outcome' "$rundir/trial.jsonl" 2>/dev/null)
if [[ $status -ne 0 || -z $supervisor ]]; then
	printf 'RESULT\terror\t%s\tfft=%s the trial ended with status %s: %s\n' "$seconds" "$fft" \
		"$status" "$(tail -n 1 "$rundir/trial.log" | cut -c1-120)"
	exit 0
fi
IFS=$'\t' read -r _ reference reason < <(python3 -I "$here/classify.py" "$rundir/trial.jsonl")
if [[ $supervisor != "$reference" ]]; then
	printf 'RESULT\tdisagree\t%s\tfft=%s supervisor %s, reference %s: %s\n' "$seconds" "$fft" \
		"$supervisor" "$reference" "$reason"
	exit 0
fi
case $supervisor in
pass | fail | crash | hang | guard_failed) result=$supervisor ;;
*) result=error ;;
esac
printf 'RESULT\t%s\t%s\tfft=%s %s (both)\n' "$result" "$seconds" "$fft" "$reason"
