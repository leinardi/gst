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

# Every test kind through the harness of a Devel bundle (make harness-check): installs the given
# .flatpak file into a fresh user installation of its own, as the smoke test does, then runs each
# kind for a short time (Memory and Processor and Memory for one round of 1 GiB; Cooling at most that
# long, with its cooling result) with `gst harness run` and replays its record with
# `gst harness replay`.
# A kind must pass and its record must hold, and replay to, the verdict the run reported; a kind
# this machine cannot run must be refused with its reason, and only where that is expected: the
# Processor Diagnostic on aarch64 (always) or on an x86-64 processor without AVX2, and Cooling
# without a processor temperature sensor. Then a sequence of two steps goes into one record that
# replays to its verdict, and the dry runs of three starts on the demo's machines prepare what the
# window prepares (tests/prepared). The runs read the profile's sensors.toml as the window does: a
# sensor of this machine pinned there must have its value in the checkpoints of All Cores. Everything
# temporary is removed on exit.
#
# Usage: scripts/harness-check.sh <bundle.flatpak> [seconds per kind, default 20]

set -euo pipefail

APP_ID=com.leinardi.gst.Devel
KINDS=(all-cores core-by-core processor-diagnostic memory cooling processor-and-memory)

die() {
	echo "harness-check: $*" >&2
	exit 1
}

if [[ $# -lt 1 || $# -gt 2 ]]; then
	echo "Usage: scripts/harness-check.sh <bundle.flatpak> [seconds]" >&2
	exit 2
fi
bundle=$(realpath "$1")
seconds=${2:-20}
[[ -f $bundle ]] || die "$bundle does not exist"

# Inside a private installation of its own (scripts/private-flatpak.sh), which also gives it a HOME.
if [[ ${HARNESS_CHECK_INNER:-0} != 1 ]]; then
	command -v jq >/dev/null || die "jq is not installed"
	exec env HARNESS_CHECK_INNER=1 "$(dirname "$0")/private-flatpak.sh" "$bundle" "$0" "$bundle" "$seconds"
fi

# The logs go to the private installation's directory, removed on exit.
work=$PRIVATE_FLATPAK_WORK

harness() {
	flatpak run --user --die-with-parent --no-documents-portal --command=gst "$APP_ID" harness "$@"
}

arch=$(uname -m)
failures=0

# A sensor of this machine to pin: the first temperature, fan, voltage or current with a value that
# names one channel, and not the processor's (its package temperature has a checkpoint field of
# its own). The pin goes into the Devel profile's sensors.toml, where the window keeps it.
pin=$(harness machine | jq -c '
	[.sensors.devices.value[]?.channels.value[]? | select(.id != null)] as $all
	| [$all[]
		| select(.kind != "power" and (.value | type == "object" and has("value")))
		| select(.id.driver | IN("k10temp", "coretemp", "zenpower", "cpu_thermal") | not)
		| .id as $id
		| select(([$all[] | select(.id == $id)] | length) == 1)
		| $id]
	| first // empty')
if [[ -n $pin ]]; then
	config=$HOME/.var/app/$APP_ID/config/gst-devel
	mkdir -p "$config"
	jq -r '"format = 1\n\n[[pins]]\ndriver = \(.driver | tojson)\ndevice = \(.device | tojson)\nchannel = \(.channel | tojson)"' <<<"$pin" >"$config/sensors.toml"
	echo "harness-check: pinned $pin in the profile's sensors.toml"
else
	echo "harness-check: no sensor of this machine to pin"
fi

for kind in "${KINDS[@]}"; do
	options=(--seconds "$seconds")
	case $kind in
	# One round of 1 GiB, however long it takes here: only a completed round passes, and a round
	# takes from seconds alone on a desktop to minutes beside every Mlucas on a small runner.
	memory | processor-and-memory) options=(--rounds 1 --memory-gib 1) ;;
	esac
	log=$work/$kind.jsonl
	status=0
	harness run "$kind" "${options[@]}" >"$log" 2>"$work/$kind.log" || status=$?
	last=$(tail -n 1 "$log")
	if [[ $status -eq 4 ]]; then
		reason=$(jq -r '.refused' <<<"$last")
		expected=false
		case $kind/$arch in
		processor-diagnostic/aarch64) expected=true ;;
		# Every refusal of the diagnostic names AVX2: whether this processor has it decides.
		processor-diagnostic/x86_64) grep -qw avx2 /proc/cpuinfo || expected=true ;;
		cooling/*) [[ $reason == *"temperature sensor"* ]] && expected=true ;;
		esac
		if $expected; then
			echo "harness-check: $kind refused here, as expected: $reason"
		else
			echo "harness-check: $kind refused unexpectedly: $reason" >&2
			failures=$((failures + 1))
		fi
		continue
	fi
	if [[ $kind/$arch == processor-diagnostic/aarch64 ]]; then
		echo "harness-check: $kind ran on aarch64 instead of being refused" >&2
		failures=$((failures + 1))
		continue
	fi
	if [[ $status -ne 0 ]]; then
		cat "$work/$kind.log" >&2
		jq -c 'select(.kind | type == "object" and (has("error") or has("aborted") or has("stopping")))' "$log" >&2 || true
		echo "harness-check: $kind ended with status $status: $last" >&2
		failures=$((failures + 1))
		continue
	fi
	directory=$(jq -r '.end.directory' <<<"$last")
	outcome=$(jq -cS '.end.outcome' <<<"$last")
	replayed=$(harness replay "$directory")
	if [[ $(jq -cS '.result' <<<"$replayed") != "$outcome" ||
		$(jq -cS '.replayed' <<<"$replayed") != "$outcome" ]]; then
		echo "harness-check: $kind reported $outcome, its record says $replayed" >&2
		failures=$((failures + 1))
		continue
	fi
	# Cooling ends when its temperatures settle or at its maximum, here the given seconds, and gives
	# the limit it saw.
	if [[ $kind == cooling ]]; then
		cooling=$(jq -c 'select(has("cooling")) | .cooling' "$log")
		if [[ -z $cooling ]]; then
			echo "harness-check: $kind passed without a cooling result" >&2
			failures=$((failures + 1))
			continue
		fi
		echo "harness-check: $kind result: $cooling"
	fi
	# The pin of the profile's sensors.toml reached the run: a checkpoint holds its value.
	if [[ $kind == all-cores && -n $pin ]]; then
		if ! jq -se --argjson id "$pin" \
			'map(select(.line == "checkpoint") | (.pinned // [])[] | select(.[0] == $id)) | length > 0' \
			"$directory/journal.jsonl" >/dev/null; then
			echo "harness-check: no checkpoint of $kind holds the pinned $pin" >&2
			failures=$((failures + 1))
			continue
		fi
		echo "harness-check: $kind's checkpoints hold the pinned sensor's value"
	fi
	echo "harness-check: $kind passed in $(jq -r '.duration.secs' <<<"$outcome") s and replays to the same verdict"
done

# A sequence of two steps: one record, both steps run, the same verdict replayed. The file lives in
# the application's own data directory, which the sandbox sees.
data=$HOME/.var/app/$APP_ID/data
mkdir -p "$data"
cat >"$data/sequence.toml" <<EOF
format = 1
name = "Harness check"

[[step]]
test = "all_cores"

[[step]]
test = "core_by_core"
EOF
status=0
harness run --sequence "$data/sequence.toml" --seconds "$seconds" >"$work/sequence.jsonl" 2>"$work/sequence.log" || status=$?
last=$(tail -n 1 "$work/sequence.jsonl")
outcome=$(jq -cS '.end.outcome' <<<"$last")
if [[ $status -ne 0 || $(jq -r '.steps_ran' <<<"$outcome") != 2 ]]; then
	cat "$work/sequence.log" >&2
	echo "harness-check: the sequence ended with status $status: $last" >&2
	failures=$((failures + 1))
else
	replayed=$(harness replay "$(jq -r '.end.directory' <<<"$last")")
	if [[ $(jq -cS '.replayed' <<<"$replayed") != "$outcome" ]]; then
		echo "harness-check: the sequence reported $outcome, its record says $replayed" >&2
		failures=$((failures + 1))
	else
		echo "harness-check: a sequence of two steps passed and replays to the same verdict"
	fi
fi

# The window of these dry runs has no pin: neither has the profile now.
[[ -z $pin ]] || rm "$config/sensors.toml"

# The dry runs of the window's starts on the demo's machines (tests/prepared, which the unit test
# `the_window_gives_the_dry_runs_of_the_harness_check` checks against the window): the same request
# and warnings from the installed binary, the start time and the versions aside.
prepared=$(dirname "$0")/../tests/prepared
cp "$prepared/undervolt-check.toml" "$data/undervolt-check.toml"
dry_runs=(
	"core-by-core-a.json|core-by-core --time-on-each-core 150 --skip-cores 0:1 --order alternating --both-threads --demo a --condition busy"
	"quick-check-b.json|--built-in quick-check --demo b --condition on-battery --condition little-memory"
	"sequence-e.json|--sequence $data/undervolt-check.toml --demo e --condition power-saver"
)
for dry_run in "${dry_runs[@]}"; do
	fixture=${dry_run%%|*}
	read -ra options <<<"${dry_run#*|}"
	status=0
	line=$(harness run "${options[@]}" --dry-run 2>"$work/$fixture.log") || status=$?
	got=$(jq -cS 'del(.prepared.request.started_unix_ms, .prepared.request.versions)' <<<"$line" 2>/dev/null || true)
	if [[ $status -ne 0 || $got != "$(jq -cS . "$prepared/$fixture")" ]]; then
		cat "$work/$fixture.log" >&2
		echo "harness-check: the dry run of $fixture ended with status $status: $line" >&2
		failures=$((failures + 1))
	else
		echo "harness-check: the dry run of $fixture prepares what the window prepares"
	fi
done

[[ $failures -eq 0 ]] || die "$failures checks failed"
echo "harness-check: every kind passed or was refused as expected on $arch, and so did a sequence and the dry runs"
