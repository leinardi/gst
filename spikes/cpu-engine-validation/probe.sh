#!/usr/bin/env bash
# Spike tool, not part of the application. GPL-3.0-or-later.
#
# Checks whether a runtime Curve Optimizer offset has a physical effect: see probe.py.
# Uses the tools prepared by run.sh. Do not run it while run.sh is running.
#
# Usage: probe.sh [--core N] [--offset -15] [--rounds 6] [--phase 12]
set -euo pipefail

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
WORK=${GST_SPIKE_DIR:-$HOME/.cache/gst-spike/cpu}
TOOLS=$WORK/tools
BACKUP=$WORK/co-backup.json

die() { printf 'ERROR: %s\n' "$*" >&2; exit 1; }

(( EUID != 0 )) || die "run this as your normal user; it asks for sudo when it needs it"
[[ -f $TOOLS/ryzen_smu/ryzen_smu.ko && -d $TOOLS/linux-corecycler/src ]] \
    || die "tools are missing: run ./run.sh --dry-run first"
if pgrep -f "$HERE/engine.sh" > /dev/null || pgrep -f "bash .*run\.sh" > /dev/null; then
    die "run.sh is still running; wait until it has finished"
fi

sudo -v
MODULE_LOADED=0
cleanup() {
    local code=$?
    trap - EXIT
    # If the probe died before putting its offset back, the values saved by run.sh in this
    # boot are the reference.
    if [[ -s $BACKUP && $(cat "$WORK/co-backup.boot-id" 2>/dev/null) == "$(cat /proc/sys/kernel/random/boot_id)" ]]; then
        current=$(sudo python3 -I "$HERE/co.py" "$TOOLS/linux-corecycler/src" get 2>/dev/null || true)
        if [[ -n $current && $current != "$(cat "$BACKUP")" ]]; then
            sudo python3 -I "$HERE/co.py" "$TOOLS/linux-corecycler/src" restore "$BACKUP" || true
        fi
    fi
    (( MODULE_LOADED )) && { sudo rmmod ryzen_smu || true; }
    exit "$code"
}
trap cleanup EXIT

if [[ ! -d /sys/kernel/ryzen_smu_drv ]]; then
    sudo insmod "$TOOLS/ryzen_smu/ryzen_smu.ko" || die "could not load ryzen_smu"
    MODULE_LOADED=1
fi
sudo python3 -I "$HERE/probe.py" "$TOOLS/linux-corecycler/src" "$@"
