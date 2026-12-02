#!/usr/bin/env bash
# Spike tool, not part of the application. GPL-3.0-or-later.
#
# Runs the patched Mlucas pinned to one logical CPU and judges the run only by what the patches
# add: the exit status and the JSON lines of -report. It never reads the text output. Same
# interface as ../../cpu-engine-validation/engine.sh, so that ../../cpu-fault-injection/inject.py
# can drive it with --engine-sh:
#
#   engine-patched.sh mlucas-{sse2,avx2} <cpu> <seconds> <run dir> <tools dir>
#
# prints RESULT<TAB>status<TAB>seconds<TAB>detail with status pass, fail, crash or error.
#
# The binary is <tools dir>/mlucas/obj_{sse2,avx2}/Mlucas, a build of the patched source outside
# Flatpak. With ENGINE_FLATPAK=1 it is the one of the installed com.leinardi.gst.EngineSpike
# instead, run in its sandbox with access to the run directory only.
set -u

engine=$1 cpu=$2 dwell=$3 rundir=$4 tools=$5
if [[ ${ENGINE_FLATPAK:-0} == 1 ]]; then
    run=(flatpak run --sandbox --die-with-parent "--filesystem=$rundir" "--command=$engine" com.leinardi.gst.EngineSpike)
else
    run=("$tools/mlucas/obj_${engine#mlucas-}/Mlucas")
fi
lengths=(8 64 128 256 512 16 32) # 16K and 32K reject radix sets for round-off on a healthy CPU
fft=${lengths[cpu % ${#lengths[@]}]}
start=$(date +%s)

mkdir -p "$rundir" && cd "$rundir" || { printf 'RESULT\terror\t0\tcannot enter %s\n' "$rundir"; exit 0; }
ulimit -c 0

timeout --signal=KILL "$dwell" "${run[@]}" -fft "$fft" -iters 1000 -cpu "$cpu" -shift 0 -loop 0 -report report.jsonl > out.txt 2>&1 &
child=$!
trap 'kill -KILL "$child" 2>/dev/null; exit 130' INT TERM HUP
wait "$child"
status=$?
seconds=$(( $(date +%s) - start ))

lines=$(wc -l < report.jsonl 2>/dev/null || echo 0)
failed=$(grep -m1 '"status":"failed"' report.jsonl 2>/dev/null)
idle=$(( $(date +%s) - $(stat -c %Y report.jsonl 2>/dev/null || echo 0) ))
# Text that says "error" while the report and the exit status say nothing would be a gap in the patches.
text_error=$(grep -cE 'Res(64|35m1|36m1) Error|ERROR ERROR|Error detected' out.txt)
limit=0
(( status == 124 || status == 137 )) && limit=1 # timeout reports its own kill either way

if (( status == 1 )) && [[ -n $failed ]]; then
    printf 'RESULT\tfail\t%s\tfft=%s exit=1 %s\n' "$seconds" "$fft" "$failed"
elif (( limit )) && (( idle > 12 )); then # stopped at the time limit without recent progress
    printf 'RESULT\terror\t%s\tfft=%s hang: no report line for %s s (%s lines)\n' "$seconds" "$fft" "$idle" "$lines"
elif (( limit )) && [[ -z $failed ]] && (( text_error == 0 )); then
    printf 'RESULT\tpass\t%s\tfft=%s %s report lines\n' "$seconds" "$fft" "$lines"
elif (( status > 128 )); then
    printf 'RESULT\tcrash\t%s\tfft=%s signal %s: %s\n' "$seconds" "$fft" "$(( status - 128 ))" "$(grep -m1 -E 'threadpool:|ASSERT|ERROR' out.txt | cut -c1-120)"
else
    printf 'RESULT\terror\t%s\tfft=%s inconsistent: exit=%s failed-line=%s text-errors=%s\n' "$seconds" "$fft" "$status" "${failed:+yes}" "$text_error"
fi
