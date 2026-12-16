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

# The engine self-test of the Devel Flatpak (meson test, registered by tests/meson.build when the
# engine_selftest option is on). It runs each bundled Mlucas build the CPU can run for a short loop of
# its self-tests, and on x86-64 a short OpenDCDiag run, on the first CPU of its own affinity mask;
# then one round of the memory test worker cautes-ramtest on 64 MiB.
#
# Usage: tests/engine-selftest.sh <libexecdir>
#
# A failing engine fails the test. With CAUTES_ENGINE_SELFTEST_STRICT=1 (set by the Devel manifest's
# test-args) the test also fails unless OpenDCDiag ran and passed on x86-64, or mlucas-asimd ran and
# passed on aarch64: the milestone needs those positive runs, and a CPU that cannot run them must not
# pass silently. cautes-ramtest runs on every CPU and must pass in either mode. The last line names
# what ran, for the log.

set -euo pipefail

usage() {
	echo "Usage: tests/engine-selftest.sh <libexecdir>" >&2
	exit 2
}

[[ $# -eq 1 ]] || usage
libexec=$1
strict=${CAUTES_ENGINE_SELFTEST_STRICT:-0}

# How long one engine may run before it counts as hung.
ENGINE_TIMEOUT=300

summary=()
failures=0

fail() {
	echo "engine-selftest: $*" >&2
	failures=$((failures + 1))
}

# The first CPU of this process's affinity mask: CPU 0 may be offline or outside the mask.
cpus=$(sed -n 's/^Cpus_allowed_list:[[:space:]]*//p' /proc/self/status)
cpu=${cpus%%[,-]*}
if ! [[ $cpu =~ ^[0-9]+$ ]]; then
	echo "engine-selftest: cannot read the affinity mask (Cpus_allowed_list: '$cpus')" >&2
	exit 1
fi

arch=$(uname -m)
# The CPU flags: "flags" on x86-64, "Features" on aarch64; the first CPU's line stands for all.
flags=" $(awk -F: '/^(flags|Features)[[:space:]]*:/ { print $2; exit }' /proc/cpuinfo) "

has_flags() {
	local flag
	for flag in "$@"; do
		[[ $flags == *" $flag "* ]] || return 1
	done
}

# The Mlucas builds this CPU can run, by the flags each build needs.
builds=()
case $arch in
x86_64)
	builds+=(sse2)
	has_flags avx2 fma && builds+=(avx2)
	has_flags avx512f && builds+=(avx512)
	;;
aarch64)
	has_flags asimd && builds+=(asimd)
	;;
*)
	echo "engine-selftest: unsupported architecture $arch" >&2
	exit 1
	;;
esac
if [[ ${#builds[@]} -eq 0 ]]; then
	echo "engine-selftest: no Mlucas build can run on this CPU (flags:$flags)" >&2
	exit 1
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# run_mlucas <simd>: three loops of the 64K self-tests, judged by the exit status and the report
# only (spike 5): exit 0, no "failed" line, at least one "passed" line and a "done" line with no
# failure.
run_mlucas() {
	local simd=$1 dir status=0
	dir="$work/mlucas-$simd"
	mkdir -p "$dir"
	(cd "$dir" && timeout "$ENGINE_TIMEOUT" "$libexec/mlucas-$simd" -fft 64 -iters 1000 \
		-cpu "$cpu" -shift 0 -loop 3 -report report.jsonl >output.txt 2>&1) || status=$?
	if [[ $status -ne 0 ]]; then
		fail "mlucas-$simd exited with status $status on CPU $cpu"
		tail -n 20 "$dir/output.txt" >&2 || true
		# The report names the radix set, its status and its error level, which the text tail
		# may not reach.
		cat "$dir/report.jsonl" >&2 || true
		return 1
	fi
	if grep -q '"status":"failed"' "$dir/report.jsonl"; then
		fail "mlucas-$simd reported a failed radix set on CPU $cpu"
		return 1
	fi
	if ! grep -q '"status":"passed"' "$dir/report.jsonl" ||
		! grep -q '"type":"done".*"failed":0' "$dir/report.jsonl"; then
		fail "mlucas-$simd wrote no passing report on CPU $cpu"
		cat "$dir/report.jsonl" >&2 || true
		return 1
	fi
}

mlucas_asimd=no
for simd in "${builds[@]}"; do
	if run_mlucas "$simd"; then
		summary+=("mlucas-$simd pass")
		[[ $simd == asimd ]] && mlucas_asimd=pass
	else
		summary+=("mlucas-$simd fail")
	fi
done

# OpenDCDiag: x86-64 only, and its build targets Haswell, so it needs AVX2, FMA and BMI2.
opendcdiag=
if [[ $arch != x86_64 ]]; then
	opendcdiag="not run: not built for $arch"
elif ! has_flags avx2 fma bmi2; then
	opendcdiag="not run: the CPU lacks AVX2, FMA or BMI2"
else
	status=0
	(cd "$work" && timeout "$ENGINE_TIMEOUT" "$libexec/opendcdiag" --cpuset="$cpu" -T 10s -Y \
		-o - >opendcdiag.yaml 2>&1) || status=$?
	# A positive run: exit 0, the closing "exit: pass", at least one test passed and none failed
	# (a run where every test was skipped proves nothing).
	if [[ $status -eq 0 ]] && grep -qx 'exit: pass' "$work/opendcdiag.yaml" &&
		grep -qx '  result: pass' "$work/opendcdiag.yaml" &&
		! grep -qx '  result: fail' "$work/opendcdiag.yaml"; then
		opendcdiag=pass
	elif [[ $status -eq 0 ]]; then
		fail "opendcdiag exited with status 0 on CPU $cpu but its log shows no passing run"
		tail -n 40 "$work/opendcdiag.yaml" >&2 || true
		opendcdiag=fail
	else
		fail "opendcdiag exited with status $status on CPU $cpu"
		tail -n 40 "$work/opendcdiag.yaml" >&2 || true
		opendcdiag=fail
	fi
fi
summary+=("opendcdiag $opendcdiag")

# cautes-ramtest: one round of every test on 64 MiB, judged by its done line and its exit status.
# Its standard input stays open, as under the application: its end would be a stop. The FIFO is
# opened for reading and writing, so it always has a writer.
mkfifo "$work/ramtest-stdin"
exec 3<>"$work/ramtest-stdin"
status=0
timeout "$ENGINE_TIMEOUT" "$libexec/cautes-ramtest" --size-mib 64 --rounds 1 <&3 \
	>"$work/ramtest.jsonl" 2>"$work/ramtest.err" || status=$?
exec 3>&-
done_line=$(grep '"event":"done"' "$work/ramtest.jsonl" || true)
if [[ $status -eq 0 && $done_line == *'"reason":"complete"'* && $done_line == *',"errors":0,'* &&
	$done_line == *'"rounds":1,'* ]]; then
	ramtest=pass
else
	fail "cautes-ramtest exited with status $status; done: ${done_line:-none}"
	tail -n 20 "$work/ramtest.err" "$work/ramtest.jsonl" >&2 || true
	ramtest=fail
fi
summary+=("cautes-ramtest $ramtest")

if [[ $strict == 1 ]]; then
	if [[ $arch == x86_64 && $opendcdiag != pass ]]; then
		fail "strict: OpenDCDiag must run and pass on x86-64 (opendcdiag $opendcdiag)"
	fi
	if [[ $arch == aarch64 && $mlucas_asimd != pass ]]; then
		fail "strict: mlucas-asimd must run and pass on aarch64"
	fi
fi

summary_line=$(IFS=,; echo "${summary[*]}")
mode=normal
[[ $strict == 1 ]] && mode=strict
echo "engine-selftest ($mode): CPU $cpu, $arch: ${summary_line//,/, }"
[[ $failures -eq 0 ]]
