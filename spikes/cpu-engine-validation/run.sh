#!/usr/bin/env bash
# Spike tool, not part of the application. GPL-3.0-or-later.
#
# CPU engine validation, stage 2: does each engine notice an unstable core, and how fast?
#
# Lowers the Curve Optimizer offset of one core at a time, step by step (volatile, through the
# out-of-tree ryzen_smu module, loaded with insmod and not installed) and at every step runs
# mprime (the reference), Mlucas and OpenDCDiag pinned to that core. --scan first looks for a
# core that fails at all, with the reference engine only. Results go to a log that is synced to
# disk before and after every run, so a hard crash leaves evidence; running the script again
# after a reboot records the crash and continues with the next run.
#
# Zen 3 desktop CPUs (Vermeer) only. See README.md next to this file.
set -euo pipefail

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
WORK=${GST_SPIKE_DIR:-$HOME/.cache/gst-spike/cpu}
TOOLS=$WORK/tools
RESULTS=$WORK/results.tsv
BACKUP=$WORK/co-backup.json
BOOT_ID_FILE=$WORK/co-backup.boot-id

CORES=""
OFFSETS="-10 -15 -20 -25 -30"
DWELL=180
ENGINES="mprime-sse-huge mprime-sse mprime-avx2 mlucas-sse2 mlucas-sse2-large mlucas-avx2 opendcdiag"
ISOLATE=1 ASSUME_YES=0 DRY_RUN=0 PREPARE_ONLY=0 FRESH=0 STOP_ON_FAIL=0

# Pinned sources.
CORECYCLER_URL=https://github.com/Daaboulex/linux-corecycler.git
CORECYCLER_REV=f4d3813527c7d8bde7205232e034c9dd14fd1283
RYZEN_SMU_URL=https://github.com/amkillam/ryzen_smu.git
RYZEN_SMU_REV=d2983668300dd2a598e5a7dc40e71ce0678cc270
MLUCAS_URL=https://github.com/primesearch/Mlucas.git
MLUCAS_REV=de5f779ed7b22f7add04dc5a7a5e3f6f4d4d7ec7
OPENDCDIAG_URL=https://github.com/opendcdiag/opendcdiag.git
OPENDCDIAG_REV=f428e9a0108f1b7b13595b02d7c180f655ab98f7
MPRIME_URL=https://download.mersenne.ca/gimps/v30/30.19/p95v3019b20.linux64.tar.gz
MPRIME_SHA256=4ce2377e03deb4cf189523136e26401ba08f67857a128e420dd030d00cdca601

usage() {
    cat <<EOF
Usage: run.sh [options]
  --scan            look for a core that fails: every core at -30 with mprime-sse-huge only,
                    best-ranked cores first, stopping at the first failure. Same as
                    --cores all --offsets "-30" --engines mprime-sse-huge --stop-on-fail;
                    options given after --scan override these
  --cores "A B"     physical core ids to test in this order, or "all" for every core from
                    the highest to the lowest kernel ranking (default: the highest-ranked core)
  --core N          the same as --cores N
  --offsets "A B"   Curve Optimizer values to try, in order (default: "$OFFSETS")
  --dwell SECONDS   time per engine and offset (default: $DWELL)
  --engines "A B"   engines to run, see engine.sh (default: "$ENGINES")
  --stop-on-fail    stop the whole run after the first offset step with a failure or crash
  --no-isolate      do not move the rest of the system off the tested core
  --fresh           archive earlier results and start over instead of resuming
  --dry-run         prepare everything, show the plan and the current offsets, change nothing
  --prepare-only    download and build without root, then stop (no apt, no module, no offsets)
  --yes             do not ask for confirmation
EOF
}

while (( $# )); do
    case $1 in
        --scan) CORES=all OFFSETS="-30" ENGINES="mprime-sse-huge" STOP_ON_FAIL=1; shift ;;
        --core|--cores) CORES=$2; shift 2 ;;
        --stop-on-fail) STOP_ON_FAIL=1; shift ;;
        --offsets) OFFSETS=$2; shift 2 ;;
        --dwell) DWELL=$2; shift 2 ;;
        --engines) ENGINES=$2; shift 2 ;;
        --no-isolate) ISOLATE=0; shift ;;
        --fresh) FRESH=1; shift ;;
        --dry-run) DRY_RUN=1; shift ;;
        --prepare-only) PREPARE_ONLY=1; shift ;;
        --yes) ASSUME_YES=1; shift ;;
        -h|--help) usage; exit 0 ;;
        *) usage >&2; exit 2 ;;
    esac
done

say() { printf '\n== %s\n' "$*"; }
warn() { printf 'WARNING: %s\n' "$*" >&2; }
die() { printf 'ERROR: %s\n' "$*" >&2; exit 1; }

record() { # event offset engine status seconds detail
    printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$(date -Is)" "$1" "$CORE" "$2" "$3" "$4" "$5" "$6" >> "$RESULTS"
    sync "$RESULTS"
}

co() { sudo python3 -I "$HERE/co.py" "$TOOLS/linux-corecycler/src" "$@"; }

# --- checks -------------------------------------------------------------------------------

(( EUID != 0 )) || die "run this as your normal user; it asks for sudo when it needs it"
cpu_field() { awk -F': ' -v key="$1" '$1 ~ "^"key"[\t ]*$" { print $2; exit }' /proc/cpuinfo; }
[[ $(cpu_field vendor_id) == AuthenticAMD && $(cpu_field "cpu family") == 25 ]] \
    || die "this spike only supports AMD Zen 3 desktop CPUs (family 25)"
model=$(cpu_field model)
(( model >= 32 && model <= 47 )) || die "CPU model $model is not a Zen 3 Vermeer desktop CPU"
[[ $(cpu_field "model name") != *X3D* ]] || die "X3D CPUs are excluded from this spike"
for value in $OFFSETS; do
    [[ $value =~ ^-[0-9]+$ ]] && (( value >= -30 )) || die "offsets must be between -30 and -1, got '$value'"
done
[[ $DWELL =~ ^[0-9]+$ ]] && (( DWELL >= 10 )) || die "--dwell must be at least 10 seconds"

mkdir -p "$TOOLS" "$WORK/runs"

# --- tools --------------------------------------------------------------------------------

install_packages() {
    command -v apt-get > /dev/null || { warn "no apt-get: install build tools yourself if a build fails"; return 0; }
    say "Installing build dependencies with apt"
    sudo apt-get install -y --no-install-recommends \
        build-essential git curl python3 meson ninja-build pkg-config "linux-headers-$(uname -r)" \
        libeigen3-dev libboost-dev libzstd-dev zlib1g-dev util-linux
}

fetch() { # name url rev
    local dir=$TOOLS/$1
    [[ -d $dir/.git ]] || git clone --quiet "$2" "$dir"
    if [[ $(git -C "$dir" rev-parse HEAD) != "$3" ]]; then
        git -C "$dir" fetch --quiet origin
        git -C "$dir" checkout --quiet --detach "$3"
    fi
}

want() { [[ " $ENGINES " == *" $1"* ]]; } # an engine whose name starts with $1 is selected

prepare_tools() {
    say "Fetching and building tools in $TOOLS"
    fetch linux-corecycler "$CORECYCLER_URL" "$CORECYCLER_REV"

    fetch ryzen_smu "$RYZEN_SMU_URL" "$RYZEN_SMU_REV"
    local module=$TOOLS/ryzen_smu/ryzen_smu.ko
    if [[ ! -f $module ]] || [[ $(modinfo -F vermagic "$module" 2>/dev/null) != "$(uname -r) "* ]]; then
        make -C "$TOOLS/ryzen_smu" clean > /dev/null 2>&1 || true
        make -C "$TOOLS/ryzen_smu" -j"$(nproc)" > "$TOOLS/ryzen_smu-build.log" 2>&1 \
            || die "building ryzen_smu failed, see $TOOLS/ryzen_smu-build.log"
    fi

    if want mlucas; then
        fetch mlucas "$MLUCAS_URL" "$MLUCAS_REV"
        local simd
        for simd in sse2 avx2; do
            want "mlucas-$simd" || continue
            [[ -x $TOOLS/mlucas/obj_$simd/Mlucas ]] && continue
            ( cd "$TOOLS/mlucas" && bash makemake.sh "$simd" no_gmp ) > "$TOOLS/mlucas-$simd-build.log" 2>&1 \
                || die "building Mlucas ($simd) failed, see $TOOLS/mlucas-$simd-build.log"
        done
    fi

    if want opendcdiag && [[ ! -x $TOOLS/opendcdiag/build/opendcdiag ]]; then
        fetch opendcdiag "$OPENDCDIAG_URL" "$OPENDCDIAG_REV"
        if ! ( cd "$TOOLS/opendcdiag" \
                && CXXFLAGS="-isystem /usr/include/eigen3 ${CXXFLAGS:-}" meson setup build --buildtype=release \
                && ninja -C build opendcdiag ) > "$TOOLS/opendcdiag-build.log" 2>&1; then
            warn "building OpenDCDiag failed (see $TOOLS/opendcdiag-build.log); continuing without it"
            ENGINES=${ENGINES//opendcdiag/}
        fi
    fi

    if want mprime && [[ ! -x $TOOLS/mprime/mprime ]]; then
        mkdir -p "$TOOLS/mprime"
        curl --fail --location --silent --show-error -o "$TOOLS/mprime.tar.gz" "$MPRIME_URL"
        echo "$MPRIME_SHA256  $TOOLS/mprime.tar.gz" | sha256sum --check --quiet \
            || die "mprime download does not match the expected checksum"
        tar -xzf "$TOOLS/mprime.tar.gz" -C "$TOOLS/mprime"
    fi
}

if (( PREPARE_ONLY )); then
    prepare_tools
    say "Prepared. Engines: $ENGINES"
    exit 0
fi

say "This needs root for: build packages, loading the ryzen_smu module, Curve Optimizer writes, CPU isolation"
sudo -v
( while sudo -n true 2>/dev/null; do sleep 50; done ) &
KEEPALIVE=$!
install_packages
prepare_tools

# --- target core --------------------------------------------------------------------------

mapfile -t TOPOLOGY < <(python3 -I "$HERE/co.py" "$TOOLS/linux-corecycler/src" topology)
(( ${#TOPOLOGY[@]} )) || die "could not read the CPU topology"
cpus_of() { local line; for line in "${TOPOLOGY[@]}"; do [[ ${line%%$'\t'*} == "$1" ]] && { echo "${line#*$'\t'}"; return 0; }; done; return 1; }
# Core ids from the highest to the lowest kernel ranking (ties keep the core id order).
RANKED=$(for line in "${TOPOLOGY[@]}"; do
    first=${line#*$'\t'}; first=${first%%,*}
    rank=$(cat "/sys/devices/system/cpu/cpu$first/cpufreq/amd_pstate_prefcore_ranking" 2>/dev/null || echo 0)
    printf '%s %s\n' "$rank" "${line%%$'\t'*}"
done | sort -k1,1nr -k2,2n | cut -d' ' -f2 | tr '\n' ' ')
case $CORES in
    "") CORES=${RANKED%% *} ;;
    all) CORES=${RANKED% } ;;
esac
for CORE in $CORES; do
    cpus_of "$CORE" > /dev/null || die "no such core id: $CORE"
done
select_core() { # sets CORE, CORE_CPUS and CPU
    CORE=$1
    CORE_CPUS=$(cpus_of "$CORE")
    CPU=${CORE_CPUS%%,*}
}
select_core "${CORES%% *}"

# --- results and resume -------------------------------------------------------------------

if (( FRESH )) && [[ -s $RESULTS ]]; then
    mv "$RESULTS" "$WORK/results-$(date +%Y%m%d-%H%M%S).tsv"
fi
[[ -s $RESULTS ]] || printf 'time\tevent\tcore\toffset\tengine\tstatus\tseconds\tdetail\n' > "$RESULTS"

last_event() { # offset engine -> the last line for this core, offset and engine
    awk -F'\t' -v c="$CORE" -v o="$1" -v e="$2" '$3 == c && $4 == o && $5 == e { line = $0 } END { print line }' "$RESULTS"
}
status_of() { last_event "$1" "$2" | awk -F'\t' '$2 == "END" { print $6 }'; }

# A START without an END means the machine went down during that run.
for CORE in $CORES; do
    for offset in $OFFSETS; do
        for engine in $ENGINES; do
            if [[ $(last_event "$offset" "$engine" | cut -f2) == START ]]; then
                record END "$offset" "$engine" system-crash 0 "no END record: the system went down during this run"
            fi
        done
    done
done
select_core "${CORES%% *}"

# --- plan ---------------------------------------------------------------------------------

runs=0
for _ in $CORES; do for _ in $OFFSETS; do for _ in $ENGINES; do runs=$(( runs + 1 )); done; done; done
say "Plan"
cat <<EOF
  CPU:        $(cpu_field "model name")
  Cores:      $CORES (one at a time; engines run on the first logical CPU of the core)
  Offsets:    $OFFSETS
  Engines:    $ENGINES
  Dwell:      $DWELL s per run, about $(( runs * DWELL / 60 )) minutes if nothing fails
  Stop:       $( (( STOP_ON_FAIL )) && echo "at the first failure" || echo "per core, once every engine fails at an offset")
  Isolation:  $( (( ISOLATE )) && echo "everything else is kept off the tested core" || echo off)
  Results:    $RESULTS
EOF

# --- module and offsets -------------------------------------------------------------------

MODULE_LOADED=0 ISOLATED=0 CO_CHANGED=0 CURRENT_OFFSET="" CURRENT_ENGINE=""
ALL_CPUS=$(cat /sys/devices/system/cpu/online)

cleanup() {
    local code=$?
    trap - EXIT INT TERM
    if [[ -n $CURRENT_ENGINE ]]; then
        record END "$CURRENT_OFFSET" "$CURRENT_ENGINE" aborted 0 "the script was interrupted"
    fi
    if (( CO_CHANGED )); then
        co restore "$BACKUP" && echo "Curve Optimizer offsets restored" \
            || warn "could not restore the offsets; a reboot restores the BIOS values"
    fi
    if (( ISOLATED )); then
        for unit in init.scope system.slice user.slice; do
            sudo systemctl set-property --runtime "$unit" "AllowedCPUs=$ALL_CPUS" || true
        done
    fi
    (( MODULE_LOADED )) && { sudo rmmod ryzen_smu || true; }
    kill "$KEEPALIVE" 2>/dev/null || true
    exit "$code"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

if [[ ! -d /sys/kernel/ryzen_smu_drv ]]; then
    say "Loading the ryzen_smu module (not installed; gone after a reboot)"
    sudo insmod "$TOOLS/ryzen_smu/ryzen_smu.ko" || die "could not load ryzen_smu; check 'sudo dmesg | tail'"
    MODULE_LOADED=1
fi

boot_id=$(cat /proc/sys/kernel/random/boot_id)
if [[ -s $BACKUP && $(cat "$BOOT_ID_FILE" 2>/dev/null) == "$boot_id" ]]; then
    # An earlier run in this boot may have left a changed offset behind: the saved values are
    # the truth. Put them back if the current ones differ.
    if [[ $(co get) != "$(cat "$BACKUP")" ]]; then
        if (( DRY_RUN )); then
            warn "the current offsets differ from the ones saved earlier in this boot; a real run restores them"
        else
            say "Restoring the offsets saved earlier in this boot"
            co restore "$BACKUP"
        fi
    fi
else
    co backup "$BACKUP"
    echo "$boot_id" > "$BOOT_ID_FILE"
fi
base_of() { python3 -I -c 'import json, sys; print(json.load(open(sys.argv[1]))[sys.argv[2]])' "$BACKUP" "$1"; }
say "Current Curve Optimizer offsets (core: value): $(tr -d '{}"' < "$BACKUP")"
echo "Offsets that are not lower than a core's current value are skipped."

if (( DRY_RUN )); then
    say "Dry run: nothing was changed"
    exit 0
fi

if (( ! ASSUME_YES )); then
    cat <<EOF

This will make one core at a time unstable on purpose (cores: $CORES). The machine can freeze or reboot at any moment, and
programs can crash or write bad data. Save your work and close what matters first.
After a crash, run this script again: it records the crash and continues.
EOF
    read -r -p "Type YES to start: " answer
    [[ $answer == YES ]] || die "aborted"
fi

# --- baseline -----------------------------------------------------------------------------

# The computation is deterministic, so one baseline per engine holds for every core.
for engine in $ENGINES; do
    [[ $engine == mlucas-* ]] || continue
    [[ -s $TOOLS/baseline-$engine.txt ]] && continue
    say "Recording the stable baseline of $engine on CPU $CPU"
    bash "$HERE/engine.sh" "$engine" "$CPU" 0 "$WORK/runs/baseline-$engine" "$TOOLS" baseline | tail -n1
    [[ -s $TOOLS/baseline-$engine.txt ]] || die "the baseline of $engine failed on the unmodified CPU"
done

# --- isolation ----------------------------------------------------------------------------

isolate_core() { # keeps everything else off the logical CPUs of the selected core
    (( ISOLATE )) || return 0
    local others="" dir n unit
    for dir in /sys/devices/system/cpu/cpu[0-9]*; do
        n=${dir##*cpu}
        [[ ",$CORE_CPUS," == *",$n,"* ]] && continue
        [[ $n == 0 || $(cat "$dir/online" 2>/dev/null) == 1 ]] && others+="${others:+,}$n"
    done
    echo "Keeping the rest of the system off CPUs $CORE_CPUS"
    ISOLATED=1
    for unit in init.scope system.slice user.slice; do
        sudo systemctl set-property --runtime "$unit" "AllowedCPUs=$others" \
            || warn "could not restrict $unit; other programs may run on the tested core"
    done
}

run_engine() { # engine rundir -> prints the RESULT line
    if (( ISOLATE )); then
        # A scope outside the restricted slices, run as the normal user.
        sudo systemd-run --quiet --scope --slice=gstspike.slice -- \
            setpriv --reuid="$(id -u)" --regid="$(id -g)" --init-groups -- \
            env "PULSE=${PULSE:-1}" bash "$HERE/engine.sh" "$1" "$CPU" "$DWELL" "$2" "$TOOLS" | tail -n1
    else
        bash "$HERE/engine.sh" "$1" "$CPU" "$DWELL" "$2" "$TOOLS" | tail -n1
    fi
}

error_count() { awk '$1 == "MCE:" || $1 == "THR:" { for (i = 2; i <= NF && $i ~ /^[0-9]+$/; i++) sum += $i } END { print sum + 0 }' /proc/interrupts; }

# --- test loop ----------------------------------------------------------------------------

STOPPED=0
for core in $CORES; do
    select_core "$core"
    BASE=$(base_of "$CORE")
    say "Core $CORE (logical CPUs $CORE_CPUS), offset now $BASE"
    isolate_core
    crash_offset=""
    for offset in $OFFSETS; do
        if (( offset >= BASE )); then
            echo "Offset $offset skipped: core $CORE is already at $BASE"
            continue
        fi
        if [[ -n $crash_offset ]]; then
            echo "Offset $offset skipped: the system crashed at $crash_offset on this core"
            continue
        fi
        echo "Curve Optimizer $offset"
        detected=0 total=0
        for engine in $ENGINES; do
            total=$(( total + 1 ))
            status=$(status_of "$offset" "$engine")
            if [[ -n $status && $status != aborted ]]; then
                printf '  %-18s %s (from an earlier run)\n' "$engine" "$status"
            else
                errors_before=$(error_count)
                CURRENT_OFFSET=$offset CURRENT_ENGINE=$engine
                record START "$offset" "$engine" "" "" ""
                CO_CHANGED=1
                co set "$CORE" "$offset" 2> /dev/null || co set "$CORE" "$offset"
                result=$(run_engine "$engine" "$WORK/runs/core$CORE-co$offset-$engine") || true
                co set "$CORE" "$BASE" 2> /dev/null || co set "$CORE" "$BASE"
                IFS=$'\t' read -r tag status seconds detail <<< "$result"
                [[ $tag == RESULT ]] || { status=error seconds=0 detail="no result line from the engine"; }
                detail+="; machine-check and threshold interrupts +$(( $(error_count) - errors_before ))"
                record END "$offset" "$engine" "$status" "$seconds" "$detail"
                CURRENT_OFFSET="" CURRENT_ENGINE=""
                printf '  %-18s %-6s after %4s s  %s\n' "$engine" "$status" "$seconds" "$detail"
            fi
            [[ $status == fail || $status == crash || $status == system-crash ]] && detected=$(( detected + 1 ))
            [[ $status == system-crash ]] && crash_offset=$offset
        done
        if (( detected > 0 && STOP_ON_FAIL )); then
            STOPPED=1
            break
        fi
        if (( detected == total )); then
            echo "Every engine failed at $offset: lower offsets would add nothing for this core."
            break
        fi
    done
    (( STOPPED )) && break
done

say "Results ($RESULTS)"
awk -F'\t' 'NR == 1 || $2 == "END"' "$RESULTS" | cut -f3- | column -t -s $'\t'

failing=$(awk -F'\t' '$2 == "END" && ($6 == "fail" || $6 == "crash" || $6 == "system-crash") { print $3 }' "$RESULTS" | sort -nu | tr '\n' ' ')
if [[ -n $failing ]]; then
    say "Cores with a failure so far: $failing"
    echo "Compare all engines on one of them, for example:"
    echo "  ./run.sh --core ${failing%% *} --offsets \"-24 -27 -30\" --dwell 300"
else
    say "No failure so far"
fi
