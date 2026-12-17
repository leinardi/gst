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


# The fault-injection campaign of spike 5 through the supervisor (make campaign): the spike's
# trials (control, SIMD register, memory and general-purpose register flips) on each Mlucas build
# of this processor, each trial one `cautes harness trial` of the installed Devel Flatpak judged
# twice, by the supervisor and by the reference classifier (engine-harness.sh, classify.py).
# Prints the totals by build and mode, to compare with spike 5's, and fails when any trial's two
# judgements disagree or a trial could not be judged.
#
# Runs against the given Devel bundle installed into a private installation
# (scripts/private-flatpak.sh). Needs no root: the injector runs on the host and the sandboxed
# engine is its descendant. Loads 12 CPUs for about 15 minutes; CPUS=0-3 uses fewer and takes
# longer; --quick runs a tenth of the trials. The results go to _flatpak/campaign/<time>/.
#
# Usage: scripts/campaign/campaign.sh <bundle.flatpak> [--quick] [builds, default: sse2, and avx2
#        where the processor has it]

set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
if [[ ${CAMPAIGN_INNER:-0} != 1 ]]; then
	[[ $# -ge 1 ]] || {
		echo "Usage: scripts/campaign/campaign.sh <bundle.flatpak> [--quick] [builds]" >&2
		exit 2
	}
	out=$PWD/_flatpak/campaign/$(date +%Y%m%d-%H%M%S)
	mkdir -p "$out"
	exec env CAMPAIGN_INNER=1 CAMPAIGN_OUT="$out" "$here/../private-flatpak.sh" "$1" "$0" "${@:2}"
fi
export CAUTES_HARNESS="flatpak run --user --die-with-parent --no-documents-portal --command=cautes com.leinardi.Cautes.Devel"
out=$CAMPAIGN_OUT
cpus=${CPUS:-0-11}
scale=1
if [[ ${1:-} == --quick ]]; then
	scale=10
	shift
fi
builds=("$@")
if [[ ${#builds[@]} -eq 0 ]]; then
	builds=(sse2)
	grep -qw avx2 /proc/cpuinfo && builds+=(avx2)
fi

for build in "${builds[@]}"; do
	# The spike's numbers of trials, and its dwell of 20 s.
	for spec in control:12 simd:60 mem:48 gpr:24; do
		mode=${spec%%:*} trials=$((${spec##*:} / scale))
		((trials > 0)) || trials=1
		python3 -I "$here/inject.py" --engine "mlucas-$build" --mode "$mode" --trials "$trials" \
			--cpus "$cpus" --dwell 20 --window 2:8 --out "$out"
	done
done

echo "campaign: $out/results.tsv"
awk -F'\t' 'NR > 1 { key = $2 "\t" $3; trials[key]++; count[key, $7]++; total[$7]++ }
	END {
		split("detected crash masked hang disagree error", names, " ")
		printf "%-13s%-9s%7s", "engine", "mode", "trials"
		for (i = 1; i <= 6; i++) printf "%10s", names[i]
		printf "\n"
		for (key in trials) {
			split(key, part, "\t")
			printf "%-13s%-9s%7d", part[1], part[2], trials[key]
			for (i = 1; i <= 6; i++) printf "%10d", count[key, names[i]]
			printf "\n"
		}
		bad = total["disagree"] + total["error"]
		exit bad > 0
	}' "$out/results.tsv" || {
	echo "campaign: some trials disagree or could not be judged; see $out" >&2
	exit 1
}
echo "campaign: every trial's supervisor outcome agrees with its own evidence"
