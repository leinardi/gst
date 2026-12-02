#!/usr/bin/env bash
# Spike tool, not part of the application. GPL-3.0-or-later.
#
# Builds stress-ng at a pinned release into ~/.cache/gst-spike/heat/tools. No root.
set -euo pipefail
tag=${STRESS_NG_TAG:-V0.22.02}
dest=$HOME/.cache/gst-spike/heat/tools/stress-ng
if [[ ! -x $dest/stress-ng ]]; then
    rm -rf "$dest.tmp"
    git clone --quiet --depth 1 --branch "$tag" https://github.com/ColinIanKing/stress-ng "$dest.tmp"
    make -C "$dest.tmp" -j"$(nproc)" > "$dest.tmp/build.log" 2>&1
    mv "$dest.tmp" "$dest"
fi
"$dest/stress-ng" --version
