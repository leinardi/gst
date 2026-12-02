#!/usr/bin/env bash
# Spike tool, not part of the application. GPL-3.0-or-later.
#
# Runs Mlucas self-tests on one logical CPU until killed, in the current directory.
# Usage: mlucas-loop.sh <Mlucas binary> <cpu> <iterations> <FFT length in K>...
# Only 100, 1000 and 10000 iterations have reference residues. One line per finished self-test
# is appended to log.txt.
set -u
bin=$1 cpu=$2 iters=$3
shift 3
while :; do
    for fft in "$@"; do
        rm -rf "fft$fft" && mkdir "fft$fft" || exit 2
        ( cd "fft$fft" && exec "$bin" -fft "$fft" -iters "$iters" -cpu "$cpu" > out.txt 2>&1 < /dev/null )
        grep -E -h 'radix-sets at FFT length|Res(64|35m1|36m1) Error|Error detected' "fft$fft/out.txt" >> log.txt
    done
done
