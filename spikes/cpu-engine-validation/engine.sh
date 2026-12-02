#!/usr/bin/env bash
# Spike tool, not part of the application. GPL-3.0-or-later.
#
# Runs one engine pinned to one logical CPU for a given time and prints one line:
#   RESULT<TAB>status<TAB>seconds<TAB>detail
# status: pass, fail (the engine reported a computation error), crash (the engine died from a
# signal), error (the run could not be judged).
#
# Usage: engine.sh <engine> <cpu> <seconds> <run dir> <tools dir> [baseline]
#   engine: mprime-{sse,avx2}       Prime95 torture test, small FFTs (36K to 248K): maximum heat
#           mprime-{sse,avx2}-huge  the same with huge FFTs (8960K and up): light load, highest
#                                   boost; with SSE this is CoreCycler's default for Curve
#                                   Optimizer testing
#           mlucas-{sse2,avx2}        Mlucas self-tests, FFT lengths 8K to 512K
#           mlucas-{sse2,avx2}-large  the same at 1024K to 4096K
#           opendcdiag
#   baseline (mlucas only): run every FFT length once and record what a stable CPU gives.
#
# PULSE=0 in the environment disables the periodic suspension of mprime and Mlucas (1 s every
# 10 s, as CoreCycler does by default, to exercise changes between load and idle).
set -u

engine=$1 cpu=$2 dwell=$3 rundir=$4 tools=$5 mode=${6:-test}
freq_file=/sys/devices/system/cpu/cpu$cpu/cpufreq/scaling_cur_freq
start=$(date +%s)
freq_max=0
pulse=${PULSE:-1} pulses=0 last_pulse=$start
child=""

# Background children of a non-interactive shell ignore Ctrl-C, so stop the engine explicitly.
trap '[[ -n $child ]] && { kill -CONT "$child"; kill -KILL "$child"; } 2>/dev/null; exit 130' INT TERM HUP

mkdir -p "$rundir" && cd "$rundir" || { printf 'RESULT\terror\t0\tcannot enter %s\n' "$rundir"; exit 0; }

elapsed() { echo $(( $(date +%s) - start )); }

sample_freq() {
    local khz
    khz=$(cat "$freq_file" 2>/dev/null || echo 0)
    (( khz > freq_max )) && freq_max=$khz
    return 0
}

finish() { # status detail
    printf 'RESULT\t%s\t%s\t%s; max %s MHz; %s suspensions\n' "$1" "$(elapsed)" "$2" "$(( freq_max / 1000 ))" "$pulses"
    exit 0
}

maybe_pulse() { # pid: suspend the process for 1 s every 10 s
    (( pulse )) || return 0
    (( $(date +%s) - last_pulse >= 10 )) || return 0
    kill -STOP "$1" 2>/dev/null || return 0
    sleep 1
    kill -CONT "$1" 2>/dev/null
    last_pulse=$(date +%s)
    pulses=$(( pulses + 1 ))
}

stop_process() { # pid
    kill -CONT "$1" 2>/dev/null
    kill -TERM "$1" 2>/dev/null
    for _ in 1 2 3 4 5 6 7 8 9 10; do
        kill -0 "$1" 2>/dev/null || return 0
        sleep 0.5
    done
    kill -KILL "$1" 2>/dev/null
}

# Error lines of the Prime95 torture test, as listed by linux-corecycler from the Prime95 source.
mprime_errors='FATAL ERROR|ERROR: ILLEGAL SUMOUT|Possible hardware failure|Hardware failure detected|Maximum number of warnings exceeded|TORTURE TEST FAILED|Torture Test completed .* - [1-9][0-9]* errors|ERROR: SUM\(INPUTS\) != SUM\(OUTPUTS\)|ERROR: Illegal double encountered|ERROR: FFT data has been zeroed|Warning: ILLEGAL SUMOUT|Warning: SUMOUT MISMATCH'

run_mprime() { # sse|avx2 min-fft max-fft (in K)
    local avx=0 fma=0 avx2=0 pid rc hit
    [[ $1 == avx2 ]] && { avx=1; fma=1; avx2=1; }
    rm -f results.txt prime.log prime.spl
    # One worker, one thread, in-place FFTs; settings follow linux-corecycler's mprime backend.
    cat > prime.txt <<EOF
V30OptionsConverted=1
StressTester=1
UsePrimenet=0
NumCPUs=1
CoresPerTest=1
MinTortureFFT=$2
MaxTortureFFT=$3
TortureMem=0
TortureTime=1
TortureHyperthreading=0
TortureThreads=1
CpuSupportsAVX=$avx
CpuSupportsFMA3=$fma
CpuSupportsFMA4=0
CpuSupportsAVX2=$avx2
CpuSupportsAVX512F=0
EnableSetAffinity=0
EOF
    { echo ErrorCheck=1; echo SumInputsErrorCheck=1; grep -v EnableSetAffinity prime.txt; } > local.txt
    taskset -c "$cpu" "$tools/mprime/mprime" -t "-W$rundir" > out.txt 2>&1 < /dev/null &
    pid=$!
    child=$pid
    while :; do
        sleep 1
        sample_freq
        maybe_pulse "$pid"
        hit=$(grep -E -m1 -h "$mprime_errors" out.txt results.txt 2>/dev/null | head -n1)
        if [[ -n $hit ]]; then
            stop_process "$pid"
            finish fail "$hit"
        fi
        if ! kill -0 "$pid" 2>/dev/null; then
            wait "$pid"; rc=$?
            (( rc > 128 )) && finish crash "mprime killed by signal $(( rc - 128 ))"
            finish error "mprime exited early with code $rc: $(tail -n1 out.txt)"
        fi
        if (( $(elapsed) >= dwell )); then
            stop_process "$pid"
            finish pass "no error reported"
        fi
    done
}

run_mlucas() { # sse2|avx2 iterations "fft lengths in K"
    local bin="$tools/mlucas/obj_$1/Mlucas" baseline="$tools/baseline-$engine.txt"
    local iters=$2 lengths=$3 fft rc line expected pass=0 pid run_start
    [[ -x $bin ]] || finish error "missing $bin"
    if [[ $mode == baseline ]]; then
        : > "$baseline.tmp"
    elif [[ ! -s $baseline ]]; then
        finish error "missing baseline $baseline"
    fi
    while :; do
        for fft in $lengths; do
            rm -rf "fft$fft" && mkdir "fft$fft"
            # Mlucas pins itself with -cpu; a fresh directory keeps earlier cfg files out.
            # Only 100, 1000 and 10000 iterations have precomputed reference residues.
            ( cd "fft$fft" && exec "$bin" -fft "$fft" -iters "$iters" -cpu "$cpu" > out.txt 2>&1 < /dev/null ) &
            pid=$!
            child=$pid
            run_start=$(date +%s)
            while kill -0 "$pid" 2>/dev/null; do
                sample_freq
                [[ $mode == baseline ]] || maybe_pulse "$pid"
                sleep 0.5
                if (( $(date +%s) - run_start > 900 )); then
                    stop_process "$pid"
                    finish error "Mlucas timed out at FFT ${fft}K"
                fi
            done
            wait "$pid"; rc=$?
            (( rc > 128 )) && finish crash "Mlucas killed by signal $(( rc - 128 )) at FFT ${fft}K"
            if grep -E -q 'Res(64|35m1|36m1) Error|Error detected - this radix set' "fft$fft/out.txt"; then
                finish fail "residue mismatch at FFT ${fft}K after $pass clean runs"
            fi
            line=$(grep -E -o '[0-9]+ of [0-9]+ radix-sets at FFT length [0-9]+ K' "fft$fft/out.txt" | head -n1)
            [[ -n $line ]] || finish error "no summary line at FFT ${fft}K (exit code $rc)"
            if [[ $mode == baseline ]]; then
                echo "$line" >> "$baseline.tmp"
            else
                # Some radix sets exceed the round-off limit even on a stable CPU; compare with
                # what this CPU gave before any change instead of expecting all to pass.
                expected=$(grep -E " length $fft K\$" "$baseline")
                if [[ $line != "$expected" ]]; then
                    finish fail "round-off at FFT ${fft}K: got '$line', stable baseline '$expected'; after $pass clean runs"
                fi
            fi
            pass=$(( pass + 1 ))
            if [[ $mode != baseline ]] && (( $(elapsed) >= dwell )); then
                finish pass "$pass verified runs"
            fi
        done
        if [[ $mode == baseline ]]; then
            mv "$baseline.tmp" "$baseline"
            finish pass "baseline recorded for $pass FFT lengths"
        fi
    done
}

run_opendcdiag() {
    local bin="$tools/opendcdiag/build/opendcdiag" pid rc hit
    [[ -x $bin ]] || finish error "missing $bin"
    rm -f run.yaml
    # A plain number in --cpuset is a logical processor. -F stops at the first failure.
    "$bin" "--cpuset=$cpu" -T "${dwell}s" --strict-runtime -F -Y -o run.yaml > out.txt 2>&1 < /dev/null &
    pid=$!
    child=$pid
    while kill -0 "$pid" 2>/dev/null; do
        sample_freq
        sleep 1
        if (( $(elapsed) > dwell + 120 )); then
            stop_process "$pid"
            finish error "opendcdiag did not stop in time"
        fi
    done
    wait "$pid"; rc=$?
    hit=$(grep -B8 -m1 'result: fail' run.yaml 2>/dev/null | grep -m1 -- '- test:' | sed 's/.*test: //')
    [[ -n $hit ]] && finish fail "test $hit failed"
    (( rc > 128 )) && finish crash "opendcdiag killed by signal $(( rc - 128 ))"
    (( rc != 0 )) && finish fail "exit code $rc: $(tail -n1 run.yaml 2>/dev/null)"
    grep -q '^exit: pass' run.yaml || finish error "no 'exit: pass' line in the log"
    finish pass "$(grep -c 'result: pass' run.yaml) test runs passed"
}

case $engine in
    mprime-sse) run_mprime sse 36 248 ;;
    mprime-avx2) run_mprime avx2 36 248 ;;
    mprime-sse-huge) run_mprime sse 8960 32768 ;;
    mprime-avx2-huge) run_mprime avx2 8960 51200 ;;
    mlucas-sse2) run_mlucas sse2 1000 '8 16 32 64 128 256 512' ;;
    mlucas-avx2) run_mlucas avx2 1000 '8 16 32 64 128 256 512' ;;
    mlucas-sse2-large) run_mlucas sse2 100 '1024 2048 4096' ;;
    mlucas-avx2-large) run_mlucas avx2 100 '1024 2048 4096' ;;
    opendcdiag) run_opendcdiag ;;
    *) finish error "unknown engine $engine" ;;
esac
