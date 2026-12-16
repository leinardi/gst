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

# Measures every radix set of every FFT length Cautes runs, on the Mlucas build of a Devel bundle, in a
# private installation (scripts/private-flatpak.sh):
#
# 1. sweep: one pass per length with Cautes's arguments and no -radset, so Mlucas tries every radix
#    set, judged by its report;
# 2. loop: the same with -loop 2, the path Cautes takes after the first pass, where both passes must
#    report every radix set the sweep tried and the run must end clean;
# 3. coverage (--coverage): All Cores at sizes Medium and Large through the harness, for two full
#    rotations each, counting the radix sets each process verified at each length.
#
# Each length is clean (every set passed, or was rejected for roundoff, which is not an error),
# failing (a set failed) or incomplete (a timeout, a crash, a missing report or radix set). It
# exits 0 when every length is clean and, with --coverage, every length showed verified work.
# With --expect-407 it checks the opposite, for a bundle built without the fix of
# primesearch/Mlucas#407: it exits 0 only when 128,16,32 at 128K fails with ERR_ROUNDOFF.
#
# Usage: scripts/radix-sweep.sh <bundle.flatpak> <build> <output directory> [--coverage] [--expect-407]

set -euo pipefail

APP_ID=com.leinardi.Cautes.Devel
# The lengths and iterations of engine::plan (SMALL, MEDIUM, LARGE, LONG_ITERATIONS_UP_TO_K).
LENGTHS=(8 16 32 64 128 256 512 1024 2048)
LONG_ITERATIONS_UP_TO_K=512
# The rotation slice of engine::plan (ROTATION_SLICE): coverage runs two full rotations of a size.
SLICE_SECONDS=60

die() {
	echo "radix-sweep: $*" >&2
	exit 1
}

if [[ $# -lt 3 ]]; then
	echo "Usage: scripts/radix-sweep.sh <bundle.flatpak> <build> <output directory> [--coverage] [--expect-407]" >&2
	exit 2
fi
bundle=$(realpath "$1")
build=$2
output=$(realpath -m "$3")
shift 3
coverage=false
expect_407=false
for option in "$@"; do
	case $option in
	--coverage) coverage=true ;;
	--expect-407) expect_407=true ;;
	*) die "unknown option $option" ;;
	esac
done
if $coverage && $expect_407; then
	die "--expect-407 checks a bundle without the fix and stops after the sweep: it takes no --coverage"
fi
[[ -f $bundle ]] || die "$bundle does not exist"
case $build in
sse2 | avx2 | avx512 | asimd) ;;
*) die "the build is one of sse2, avx2, avx512, asimd" ;;
esac

if [[ ${RADIX_SWEEP_INNER:-0} != 1 ]]; then
	command -v jq >/dev/null || die "jq is not installed"
	mkdir -p "$output"
	args=("$bundle" "$build" "$output")
	$coverage && args+=(--coverage)
	$expect_407 && args+=(--expect-407)
	exec env RADIX_SWEEP_INNER=1 "$(dirname "$0")/private-flatpak.sh" "$bundle" "$0" "${args[@]}"
fi

# The working directories live in the application's own data directory, which the sandbox sees.
data=$HOME/.var/app/$APP_ID/data/radix-sweep
mkdir -p "$data"

iterations() {
	if (($1 <= LONG_ITERATIONS_UP_TO_K)); then echo 1000; else echo 100; fi
}

# A generous bound for one pass: the slowest length on the arm64 runner takes minutes.
PASS_TIMEOUT=1800

summary=$output/summary.txt
: >"$summary"
failing=0
incomplete=0

for kilo in "${LENGTHS[@]}"; do
	iters=$(iterations "$kilo")
	for mode in sweep loop; do
		directory=$data/$mode-$kilo
		mkdir -p "$directory"
		arguments=(-fft "$kilo" -iters "$iters" -cpu 0 -shift 0)
		[[ $mode == loop ]] && arguments+=(-loop 2)
		arguments+=(-report report.jsonl)
		status=0
		timeout "$PASS_TIMEOUT" flatpak run --user --die-with-parent --no-documents-portal --cwd="$directory" \
			--command="/app/libexec/mlucas-$build" "$APP_ID" "${arguments[@]}" \
			>"$directory/output.txt" 2>&1 || status=$?
		echo "$status" >"$directory/status"
		cp "$directory/output.txt" "$output/$mode-$kilo.txt"
		cp "$directory/report.jsonl" "$output/$mode-$kilo.jsonl" 2>/dev/null || : >"$output/$mode-$kilo.jsonl"
	done

	sweep=$output/sweep-$kilo.jsonl
	loop=$output/loop-$kilo.jsonl
	# A report cut short by the timeout, or one that is not JSON, makes the length incomplete rather
	# than ending the script.
	unreadable=false
	ids=$(jq -c 'select(.type == "radix_set") | .radix_set' "$sweep" | sort -n | tr '\n' ' ') || unreadable=true
	failed=$(jq -c 'select(.type == "radix_set" and .status == "failed") | "\(.radices | map(tostring) | join(","))=\(.error)"' "$sweep" "$loop" | sort -u | tr -d '"' | tr '\n' ' ') || unreadable=true
	counts=$(jq -r 'select(.type == "radix_set") | .status' "$sweep" | sort | uniq -c | awk '{printf "%s %s, ", $1, $2}') || unreadable=true
	largest=$(jq -s '[.[] | select(.type == "radix_set" and .max_err != null) | .max_err] | max // "none"' "$sweep") || unreadable=true
	sweep_status=$(cat "$data/sweep-$kilo/status")
	loop_status=$(cat "$data/loop-$kilo/status")
	verdict=clean
	reason=""
	if [[ -n $failed ]]; then
		verdict=failing
		reason="failed: $failed"
	elif $unreadable; then
		verdict=incomplete
		reason="a report is not JSON lines"
	elif [[ -z $ids || $sweep_status != 0 || $loop_status != 0 ]]; then
		verdict=incomplete
		reason="sweep exit $sweep_status, loop exit $loop_status"
	elif ! grep -q '"type":"done"' "$loop"; then
		verdict=incomplete
		reason="the loop wrote no done line"
	else
		for pass in 0 1; do
			got=$(jq -c --argjson pass "$pass" 'select(.type == "radix_set" and .pass == $pass) | .radix_set' "$loop" | sort -n | tr '\n' ' ')
			if [[ $got != "$ids" ]]; then
				verdict=incomplete
				reason="loop pass $pass reported radix sets [$got], the sweep [$ids]"
			fi
		done
	fi
	case $verdict in
	failing) failing=$((failing + 1)) ;;
	incomplete) incomplete=$((incomplete + 1)) ;;
	esac
	line="${kilo}K ($iters iterations): $verdict; sweep: ${counts%, }; largest MaxErr $largest${reason:+; $reason}"
	echo "$line" | tee -a "$summary"
done

if $expect_407; then
	if jq -e 'select(.type == "radix_set" and .radices == [128,16,32] and .status == "failed" and .error == "ERR_ROUNDOFF")' "$output/sweep-128.jsonl" >/dev/null; then
		echo "radix-sweep: the known #407 halt shows without the fix: 128,16,32 at 128K failed with ERR_ROUNDOFF" | tee -a "$summary"
		exit 0
	fi
	echo "radix-sweep: expected 128,16,32 at 128K to fail with ERR_ROUNDOFF, and it did not" | tee -a "$summary" >&2
	exit 1
fi

coverage_failures=0
if $coverage; then
	harness() {
		flatpak run --user --die-with-parent --no-documents-portal --command=cautes "$APP_ID" harness "$@"
	}
	for size in medium large; do
		seconds=$((2 * 3 * SLICE_SECONDS + 60))
		log=$output/coverage-$size.jsonl
		status=0
		harness run all-cores --size "$size" --seconds "$seconds" >"$log" 2>"$output/coverage-$size.log" || status=$?
		# Each engine start opens a slice at its length; the verified lines that follow on the same
		# unit belong to it.
		jq -rs '
			reduce (.[] | select(.kind | type == "object")) as $event ({current: {}, slices: []};
				if $event.kind | has("engine_started") then
					($event.kind.engine_started) as $start
					| .slices += [{unit: ($start.unit | tostring), kilo: $start.fft_kilo, verified: 0}]
					| .current[$start.unit | tostring] = (.slices | length - 1)
				elif $event.kind | has("verified") then
					(.current[$event.kind.verified.unit | tostring]) as $index
					| if $index == null then . else .slices[$index].verified += 1 end
				else . end)
			| .slices | group_by(.kilo)[]
			| "\(.[0].kilo)K: \(length) slices, verified radix sets per slice \(map(.verified) | min) to \(map(.verified) | max), \(map(.verified) | add) in all"
		' "$log" | tee -a "$summary" || echo "radix-sweep: the harness output of size $size is not JSON lines" | tee -a "$summary" >&2
		for kilo in $(case $size in medium) echo 64 128 256 ;; large) echo 512 1024 2048 ;; esac); do
			if ! jq -rs --argjson kilo "$kilo" '
				reduce (.[] | select(.kind | type == "object")) as $event ({current: {}, total: 0};
					if $event.kind | has("engine_started") then
						.current[$event.kind.engine_started.unit | tostring] = $event.kind.engine_started.fft_kilo
					elif $event.kind | has("verified") then
						if .current[$event.kind.verified.unit | tostring] == $kilo then .total += 1 else . end
					else . end) | .total > 0' "$log" | grep -q true; then
				echo "radix-sweep: no verified radix set at ${kilo}K in All Cores, size $size" | tee -a "$summary" >&2
				coverage_failures=$((coverage_failures + 1))
			fi
		done
		if [[ $status -ne 0 ]]; then
			echo "radix-sweep: All Cores, size $size, ended with status $status: $(tail -n 1 "$log")" | tee -a "$summary" >&2
			coverage_failures=$((coverage_failures + 1))
		fi
	done
fi

echo "radix-sweep: $failing failing, $incomplete incomplete length(s), $coverage_failures coverage failure(s)" | tee -a "$summary"
[[ $failing -eq 0 && $incomplete -eq 0 && $coverage_failures -eq 0 ]]
