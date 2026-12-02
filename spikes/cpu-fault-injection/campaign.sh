#!/usr/bin/env bash
# Spike tool, not part of the application. GPL-3.0-or-later.
#
# Runs the fault-injection trials for every engine: control, SIMD register, memory and
# general-purpose register flips. See inject.py and README.md. Needs the tools built by
# ../cpu-engine-validation/run.sh (run.sh --prepare-only is enough) and no root. Takes about
# 40 minutes and loads 12 cores (CPUS=0-3 ./campaign.sh uses fewer and takes longer).
#
# Usage: campaign.sh [--quick]     --quick runs a tenth of the trials
set -euo pipefail

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
CPUS=${CPUS:-0-11}
SCALE=1
[[ ${1:-} == --quick ]] && SCALE=10

if pgrep -f "cpu-engine-validation/engine\.sh" > /dev/null; then
    echo "ERROR: ../cpu-engine-validation/run.sh is running; its CPU isolation and this load disturb each other" >&2
    exit 1
fi

run() { # engine dwell "mode:trials ..."
    local engine=$1 dwell=$2 spec mode trials
    for spec in $3; do
        mode=${spec%%:*} trials=$(( ${spec##*:} / SCALE ))
        (( trials > 0 )) || trials=1
        python3 -I "$HERE/inject.py" --engine "$engine" --mode "$mode" --trials "$trials" \
            --cpus "$CPUS" --dwell "$dwell" --window 2:8
    done
}

# mprime only compares the final residue when a self-test ends, which takes up to a minute
# with all cores busy: a shorter dwell would count silent errors as masked.
# Fewer trials for mprime: it is the reference, and its undetected trials take the full dwell.
CANDIDATE="control:12 simd:60 mem:48 gpr:24"
REFERENCE="control:6 simd:36 mem:24 gpr:12"
run mlucas-sse2 20 "$CANDIDATE"
run mlucas-avx2 20 "$CANDIDATE"
run opendcdiag 20 "$CANDIDATE"
run mprime-sse 75 "$REFERENCE"
run mprime-avx2 75 "$REFERENCE"
