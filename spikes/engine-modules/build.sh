#!/usr/bin/env bash
# Spike tool, not part of the application. GPL-3.0-or-later.
#
# Builds the engines as Flatpak modules and installs the result for the current user as
# com.leinardi.gst.EngineSpike, an application with no permissions that only holds the engine
# binaries. Needs flatpak-builder and the GNOME 51 runtime and SDK. No root.
#
# Usage: build.sh [extra flatpak-builder options, for example --arch=aarch64]
# Remove it again with: flatpak uninstall --user com.leinardi.gst.EngineSpike
set -euo pipefail

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
WORK=${GST_SPIKE_DIR:-$HOME/.cache/gst-spike/flatpak}
mkdir -p "$WORK"

flatpak-builder --user --install --force-clean \
    --state-dir="$WORK/state" --repo="$WORK/repo" "$@" \
    "$WORK/build" "$HERE/com.leinardi.gst.EngineSpike.json"
