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
# long, with its cooling result) with `cautes harness run` and replays its record with
# `cautes harness replay`.
# A kind must pass and its record must hold, and replay to, the verdict the run reported; a kind
# this machine cannot run must be refused with its reason, and only where that is expected: the
# Processor Diagnostic on aarch64 (always) or on an x86-64 processor without AVX2, and Cooling
# without a processor temperature sensor. Then a sequence of two steps goes into one record that
# replays to its verdict, and the dry runs of three starts on the demo's machines prepare what the
# window prepares (tests/prepared). The runs read the profile's sensors.toml as the window does: a
# sensor of this machine pinned there must have its value in the checkpoints of All Cores. Last, the
# command line for users: `cautes run` and the harness refuse to start while the other runs (status
# 4), and a `cautes run` stopped by Ctrl+C while its standard output is stalled, or closed, is saved
# within the save bound and exits with the stopped status within the drain bound after it. On a
# terminal (a pseudo-terminal of script(1)), the Ctrl+C key stops `cautes run` with `flatpak run`
# still waiting for it, which exits with the stopped status, and the terminal gets its settings
# back.
# Everything temporary is removed on exit.
#
# Usage: scripts/harness-check.sh <bundle.flatpak> [seconds per kind, default 20]

set -euo pipefail

APP_ID=com.leinardi.Cautes.Devel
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
	flatpak run --user --die-with-parent --no-documents-portal --command=cautes "$APP_ID" harness "$@"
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
	config=$HOME/.var/app/$APP_ID/config/cautes-devel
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
cp "$prepared/curve-tuning.toml" "$data/curve-tuning.toml"
dry_runs=(
	"core-by-core-a.json|core-by-core --time-on-each-core 150 --skip-cores 0:1 --order alternating --both-threads --demo a --condition busy"
	"quick-check-b.json|--built-in quick-check --demo b --condition on-battery --condition little-memory"
	"sequence-e.json|--sequence $data/curve-tuning.toml --demo e --condition power-saver"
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

# The command line for users: lock contention in both directions, then Ctrl+C with standard output
# stalled (a pipe nobody reads) and closed. Each `cautes run` holds the lock until stopped.
cautes() {
	flatpak run --user --die-with-parent --no-documents-portal --command=cautes "$APP_ID" "$@"
}

# Ctrl+C to the sandboxed cautes whose command line starts with "cautes $1": SIGINT to its pid on the
# host, as a terminal sends it to the foreground process.
interrupt() {
	local pid
	pid=$(pgrep -n -f -- "^(/app/bin/)?cautes $1") || {
		echo "harness-check: no process cautes $1" >&2
		return 1
	}
	kill -INT "$pid"
}

# Waits up to 60 s for the file $1 to hold a line for which the jq filter $2 is true.
await_line() {
	local tries
	for ((tries = 0; tries < 120; tries++)); do
		jq -e "$2" "$1" &>/dev/null && return 0
		sleep 0.5
	done
	return 1
}

# The records of the profile, where `cautes run` keeps them as the window does, a name a line: the
# directories that hold a run.json, those still being created (a name with a dot) left out.
profile_runs=$HOME/.var/app/$APP_ID/data/cautes-devel/runs
records() {
	find "$profile_runs" -mindepth 2 -maxdepth 2 -name run.json -printf '%h\n' 2>/dev/null |
		grep -v '/\.[^/]*$' | sort || true
}

# Waits up to 60 s for a record of the profile that is not among the lines of $1, and gives it.
await_record() {
	local tries record
	for ((tries = 0; tries < 120; tries++)); do
		record=$(comm -13 <(printf '%s\n' "$1") <(records) | head -n 1)
		[[ -n $record ]] && {
			echo "$record"
			return 0
		}
		sleep 0.5
	done
	return 1
}

# The seconds from $1 to $2, two times of `date +%s.%N`.
elapsed() {
	awk -v from="$1" -v to="$2" 'BEGIN { printf "%.1f", to - from }'
}

# Whether $1 seconds are at most $2.
within() {
	awk -v took="$1" -v bound="$2" 'BEGIN { exit !(took <= bound) }'
}

# The save bound and the printer's drain bound (engine::record::SAVE_BOUND, cli::printer::DRAIN),
# and the slack of a loaded runner.
SAVE_BOUND=5
DRAIN=2
SLACK=3

# cautes run holds the lock: the harness is refused with 4.
cli_log=$work/cli-run.jsonl
cautes run all-cores --until-stopped --json >"$cli_log" 2>"$work/cli-run.log" &
cli_job=$!
if ! await_line "$cli_log" 'select(.event.kind == "started")'; then
	cat "$work/cli-run.log" >&2
	echo "harness-check: cautes run did not start" >&2
	failures=$((failures + 1))
	kill "$cli_job" 2>/dev/null || true
	wait "$cli_job" || true
else
	status=0
	line=$(harness run all-cores --seconds 5 2>"$work/refused-harness.log") || status=$?
	if [[ $status -ne 4 || $(jq -r '.refused' <<<"$line") != "A test is already running" ]]; then
		echo "harness-check: the harness started beside cautes run, status $status: $line" >&2
		failures=$((failures + 1))
	else
		echo "harness-check: the harness is refused with status 4 while cautes run runs"
	fi
	interrupt "run all-cores --until-stopped --json" || kill "$cli_job"
	status=0
	wait "$cli_job" || status=$?
	last=$(tail -n 1 "$cli_log")
	id=$(jq -r '.end.id' <<<"$last")
	listed=$(cautes history --json | jq -c --arg id "$id" '.runs[] | select(.id == $id)')
	if [[ $status -ne 3 || $(jq -r '.end.outcome.verdict' <<<"$last") != stopped ||
		$(jq -r '.outcome.verdict' <<<"$listed") != stopped ]]; then
		echo "harness-check: cautes run stopped with status $status: $last; its history: $listed" >&2
		failures=$((failures + 1))
	else
		echo "harness-check: cautes run stopped by Ctrl+C with status 3 and is in the history as $id"
	fi
fi

# The harness holds the lock: cautes run is refused with 4.
hold_log=$work/harness-hold.jsonl
harness run all-cores --until-stopped >"$hold_log" 2>"$work/harness-hold.log" &
hold_job=$!
if ! await_line "$hold_log" 'select(.kind == "started")'; then
	cat "$work/harness-hold.log" >&2
	echo "harness-check: the harness did not start" >&2
	failures=$((failures + 1))
	kill "$hold_job" 2>/dev/null || true
	wait "$hold_job" || true
else
	status=0
	line=$(cautes run all-cores --duration 2m --json 2>"$work/refused-cli.log") || status=$?
	if [[ $status -ne 4 || $(jq -r '.format, .refused' <<<"$line" | paste -sd ' ') != "1 A test is already running" ]]; then
		echo "harness-check: cautes run started beside the harness, status $status: $line" >&2
		failures=$((failures + 1))
	else
		echo "harness-check: cautes run is refused with status 4 while the harness runs"
	fi
	interrupt "harness run all-cores --until-stopped" || kill "$hold_job"
	status=0
	wait "$hold_job" || status=$?
	[[ $status -eq 3 ]] || {
		echo "harness-check: the harness stopped with status $status" >&2
		failures=$((failures + 1))
	}
fi

# Ctrl+C with standard output that takes nothing: $1 names the case, $2 is the pipe the run writes
# to. The run must stop, its record be saved within the save bound, and the process exit with the
# stopped status within the drain bound after the save.
stop_with_output() {
	local name=$1 pipe=$2 before record status=0 signalled ended saved
	# The run's record is the one new in the profile's records: no other run is live meanwhile.
	before=$(records)
	cautes run all-cores --until-stopped --json >"$pipe" 2>"$work/$name.log" &
	local job=$!
	if ! record=$(await_record "$before"); then
		cat "$work/$name.log" >&2
		echo "harness-check: the run with $name output did not start" >&2
		failures=$((failures + 1))
		kill "$job" 2>/dev/null || true
		return
	fi
	sleep 3
	signalled=$(date +%s.%N)
	interrupt "run all-cores --until-stopped --json" || kill "$job"
	wait "$job" || status=$?
	ended=$(date +%s.%N)
	if [[ ! -f $record/result.json ]]; then
		cat "$work/$name.log" >&2
		echo "harness-check: the run with $name output left no result" >&2
		failures=$((failures + 1))
		return
	fi
	saved=$(date +%s.%N -r "$record/result.json")
	local verdict
	verdict=$(harness replay "$record" | jq -r '.result.verdict')
	if [[ $status -ne 3 || $verdict != stopped ]] ||
		! within "$(elapsed "$signalled" "$saved")" "$((SAVE_BOUND + SLACK))" ||
		! within "$(elapsed "$saved" "$ended")" "$((DRAIN + SLACK))"; then
		cat "$work/$name.log" >&2
		echo "harness-check: with $name output: status $status, verdict $verdict, saved $(elapsed "$signalled" "$saved") s after Ctrl+C, exited $(elapsed "$saved" "$ended") s after the save" >&2
		failures=$((failures + 1))
		return
	fi
	echo "harness-check: with $name output the run stopped, was saved $(elapsed "$signalled" "$saved") s after Ctrl+C and exited $(elapsed "$saved" "$ended") s later with status 3"
}

# A pipe nobody reads, held open here and filled before the run writes to it, so every write
# blocks.
stalled=$work/stalled.fifo
mkfifo "$stalled"
exec {held}<>"$stalled"
dd if=/dev/zero of="$stalled" bs=4096 count=4096 oflag=nonblock conv=notrunc status=none 2>/dev/null || true
stop_with_output stalled "$stalled"
exec {held}<&-

# A pipe whose reader is gone: every write fails with EPIPE.
closed=$work/closed.fifo
mkfifo "$closed"
true <"$closed" &
stop_with_output closed "$closed"

# Ctrl+C typed on a terminal: `cautes run` reads it as a key, so `flatpak run`, which a signal from
# the terminal would end at once, waits for the run and exits with the stopped status; the
# terminal's settings come back (isig, not -isig). The keys come through a FIFO held open here.
command -v script >/dev/null || die "script (util-linux) is not installed"
keys=$work/keys.fifo
mkfifo "$keys"
exec {typing}<>"$keys"
before=$(records)
typescript=$work/terminal.typescript
script -qefc "flatpak run --user --no-documents-portal --command=cautes $APP_ID run all-cores --until-stopped; status=\$?; stty -a | tr ' ;' '\n\n' | grep -x -- '-*isig'; exit \$status" \
	"$typescript" <"$keys" >"$work/terminal.out" 2>&1 &
terminal_job=$!
if ! record=$(await_record "$before"); then
	cat "$work/terminal.out" >&2
	echo "harness-check: the run on a terminal did not start" >&2
	failures=$((failures + 1))
	kill "$terminal_job" 2>/dev/null || true
else
	sleep 3
	typed=$(date +%s.%N)
	printf '\003' >&"$typing"
	status=0
	wait "$terminal_job" || status=$?
	ended=$(date +%s.%N)
	verdict=$(harness replay "$record" | jq -r '.result.verdict')
	if [[ $status -ne 3 || $verdict != stopped ]] ||
		! grep -q 'Kept in the history' "$typescript" ||
		[[ $(tr -d '\r' <"$typescript" | grep -x -- '-*isig') != isig ]] ||
		! within "$(elapsed "$typed" "$ended")" "$((SAVE_BOUND + DRAIN + SLACK))"; then
		cat "$typescript" >&2
		echo "harness-check: on a terminal: status $status, verdict $verdict, exited $(elapsed "$typed" "$ended") s after Ctrl+C" >&2
		failures=$((failures + 1))
	else
		echo "harness-check: on a terminal, the Ctrl+C key stopped the run, flatpak run exited $(elapsed "$typed" "$ended") s later with status 3 and the terminal's settings came back"
	fi
fi
exec {typing}>&-

[[ $failures -eq 0 ]] || die "$failures checks failed"
echo "harness-check: every kind passed or was refused as expected on $arch, and so did a sequence, the dry runs, the lock between cautes run and the harness, Ctrl+C with a stalled or closed output, and the Ctrl+C key on a terminal"
