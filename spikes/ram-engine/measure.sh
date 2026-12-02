#!/usr/bin/env bash
# Runs the measurements of the spike report: throughput against thread count, the memtest
# crate for comparison, a larger run, and the fault-injection campaigns. About 35 minutes.
# Uses 8 GiB for most runs and 24 GiB for one; set BIG_MIB to change the latter.
#
# Results: ~/.cache/gst-spike/ram (or $OUT).
set -u

here=$(cd "$(dirname "$0")" && pwd)
out=${OUT:-$HOME/.cache/gst-spike/ram}
big_mib=${BIG_MIB:-24576}
mkdir -p "$out"
cd "$here" || exit 2
cargo build --release || exit 2

step() {
    printf '\n== %s ==\n' "$*"
}

step "own tests, 8 GiB, by thread count"
for threads in 1 2 4 8 16 32; do
    [ "$threads" -le "$(nproc)" ] || continue
    python3 bench.py --log "$out/own-8g-${threads}t.jsonl" \
        --size-mib 8192 --threads "$threads" --hold-secs 0 --seed 1 | tee "$out/own-8g-${threads}t.txt"
done

step "own tests, 8 GiB, without huge pages"
for threads in 4 "$(nproc)"; do
    python3 bench.py --log "$out/own-8g-4k-${threads}t.jsonl" --no-huge-pages \
        --size-mib 8192 --threads "$threads" --hold-secs 0 --seed 1 | tee "$out/own-8g-4k-${threads}t.txt"
done

step "memtest crate, 8 GiB, one thread per CPU"
python3 bench.py --log "$out/crate-8g.jsonl" --backend crate --size-mib 8192 | tee "$out/crate-8g.txt"

step "own tests, $big_mib MiB, one thread per CPU"
python3 bench.py --log "$out/own-big.jsonl" --size-mib "$big_mib" --seed 1 | tee "$out/own-big.txt"

rm -f "$out/flip.tsv"
step "fault injection: own tests, transient flips"
python3 flip.py --mode transient --trials 400 --out "$out/flip.tsv" | tee "$out/flip-own-transient.txt"
step "fault injection: own tests, stuck bits"
python3 flip.py --mode stuck --trials 200 --out "$out/flip.tsv" | tee "$out/flip-own-stuck.txt"
# The crate reports one error per test and thread, so its tests are kept short (less memory)
# and the flips further apart.
step "fault injection: memtest crate, transient flips"
python3 flip.py --backend crate --size-mib 256 --mode transient --trials 300 --interval 1 \
    --out "$out/flip.tsv" | tee "$out/flip-crate-transient.txt"
step "fault injection: memtest crate, stuck bits"
python3 flip.py --backend crate --size-mib 256 --mode stuck --trials 60 --timeout 120 \
    --out "$out/flip.tsv" | tee "$out/flip-crate-stuck.txt"
step "done"
