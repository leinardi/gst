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
# Adapted from GX52's scripts/screenshots.sh (same author and licence) at 3ff21b7.

# Captures the shots of the demo's manifest (src/demo/capture/manifest.rs) with the installed Devel
# Flatpak (make demo-capture installs it first): the demo's capture runs on a private headless
# weston, inside a private D-Bus session that activates nothing and has a runtime directory of its
# own (as scripts/smoke-test.sh), in an environment built from scratch, so the host's desktop,
# locale, theme and scale never reach the shots. Every shot the application lists must come out of
# the run. --never-ready adds a last shot that is never ready: the run must then fail, naming it.
# --store takes the store listing's screenshots instead (make screenshots), which must be the
# images the metainfo names, in its order.
#
# Usage: scripts/demo-capture.sh [--store] [--never-ready] [OUTPUT_DIR]   (default: _demo/captures)

set -euo pipefail

readonly APP_ID=com.leinardi.Cautes.Devel
readonly METAINFO=data/com.leinardi.Cautes.metainfo.xml.in.in
# How long weston gets to create its socket, polled every 100 ms.
readonly WESTON_TRIES=100
# The output is larger than the widest shot (src/demo/capture/manifest.rs, Width), at scale 1.
readonly WESTON_WIDTH=1600
readonly WESTON_HEIGHT=1200
# How long the whole capture may take, in seconds.
readonly LIMIT=900

die() {
	printf 'demo-capture: %s\n' "$*" >&2
	exit 1
}

repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
never_ready=
store=
while [[ ${1:-} == --* ]]; do
	case $1 in
	--never-ready) never_ready=--never-ready ;;
	--store) store=--store ;;
	*) die "unknown option $1" ;;
	esac
	shift
done
# A relative output is the caller's; the default is the repository's.
out=$(realpath -m "${1:-$repo/_demo/captures}")

for tool in weston flatpak dbus-run-session; do
	command -v "$tool" >/dev/null || die "$tool is not installed"
done
flatpak info "$APP_ID" >/dev/null 2>&1 || die "$APP_ID is not installed: run make flatpak-install"

# The outer part starts the private session; the inner part runs inside it.
if [[ ${DEMO_CAPTURE_INNER:-0} != 1 ]]; then
	work=$(mktemp -d)
	trap 'rm -rf "$work"' EXIT
	mkdir -m 700 "$work/runtime"
	cat >"$work/session.conf" <<EOF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:dir=$work/runtime</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
EOF
	DEMO_CAPTURE_INNER=1 XDG_RUNTIME_DIR=$work/runtime \
		dbus-run-session --config-file="$work/session.conf" -- \
		"$0" ${store:+"$store"} ${never_ready:+"$never_ready"} "$out"
	exit
fi

cd "$repo"
: "${XDG_RUNTIME_DIR:?XDG_RUNTIME_DIR must be set}"
: "${DBUS_SESSION_BUS_ADDRESS:?DBUS_SESSION_BUS_ADDRESS must be set}"

# The environment weston and the application start from: what flatpak run needs, nothing else.
base_env=(
	"HOME=$HOME"
	"PATH=$PATH"
	"XDG_RUNTIME_DIR=$XDG_RUNTIME_DIR"
	"DBUS_SESSION_BUS_ADDRESS=$DBUS_SESSION_BUS_ADDRESS"
)

mkdir -p "$out"
capture=$(mktemp -d "$out/.capture.XXXXXX")
weston_log=$XDG_RUNTIME_DIR/weston.log
weston_pid=
cleanup() {
	if [[ -n $weston_pid ]]; then
		kill "$weston_pid" 2>/dev/null || true
		wait "$weston_pid" 2>/dev/null || true
	fi
	rm -rf "$capture"
}
trap cleanup EXIT

readonly SOCKET=cautes-demo-capture
env -i "${base_env[@]}" weston --no-config --backend=headless --renderer=pixman \
	--socket="$SOCKET" --width="$WESTON_WIDTH" --height="$WESTON_HEIGHT" --scale=1 \
	--idle-time=0 >"$weston_log" 2>&1 &
weston_pid=$!
for ((try = 0; try < WESTON_TRIES; try++)); do
	[[ -S $XDG_RUNTIME_DIR/$SOCKET ]] && break
	kill -0 "$weston_pid" 2>/dev/null || {
		cat "$weston_log" >&2
		die "weston exited"
	}
	sleep 0.1
done
[[ -S $XDG_RUNTIME_DIR/$SOCKET ]] || {
	cat "$weston_log" >&2
	die "weston did not create its socket"
}

# Every variable the application reads is set or unset here, over anything the sandbox would pass
# on. An empty GTK_THEME is not the same as none: it drops the libadwaita and app stylesheets.
run_app() {
	env -i "${base_env[@]}" WAYLAND_DISPLAY="$SOCKET" \
		timeout --kill-after=10 "$LIMIT" flatpak run --die-with-parent --no-documents-portal \
		--env=LC_ALL=C.UTF-8 --env=LANG=C.UTF-8 --unset-env=LANGUAGE \
		--env=GSETTINGS_BACKEND=memory --env=GDK_BACKEND=wayland --env=GSK_RENDERER=cairo \
		--unset-env=GTK_THEME --unset-env=GDK_SCALE --unset-env=GDK_DPI_SCALE \
		--unset-env=GTK_DEBUG --env=ADW_DEBUG_HIGH_CONTRAST=0 --env=ADW_DEBUG_ACCENT_COLOR=blue \
		--nosocket=x11 --nosocket=fallback-x11 --nodevice=all --filesystem="$capture" \
		"$APP_ID" demo "$@"
}

mapfile -t shots < <(run_app --list-shots ${store:+"$store"})
((${#shots[@]} > 0)) || die "the application lists no shot"
if [[ -n $store ]]; then
	[[ -r $repo/$METAINFO ]] || die "cannot read $repo/$METAINFO"
	mapfile -t named < <(grep -oE 'data/screenshots/[a-z0-9-]+\.png' "$repo/$METAINFO" | sed 's|.*/||')
	[[ "${shots[*]}" == "${named[*]}" ]] ||
		die "the store shots (${shots[*]}) are not the metainfo's screenshots (${named[*]:-none}), in order"
fi

app_log=$XDG_RUNTIME_DIR/app.log
if ! run_app --capture "$capture" ${store:+"$store"} ${never_ready:+"$never_ready"} 2>&1 | tee "$app_log"; then
	failure=$(grep -o 'Capture: .*' "$app_log" | tail -n 1)
	die "the capture failed: ${failure:-see the log above}"
fi
[[ -z $never_ready ]] || die "the capture passed with --never-ready"

for shot in "${shots[@]}"; do
	[[ -f $capture/$shot ]] || die "the capture did not save $shot"
done
for shot in "${shots[@]}"; do
	mv -f "$capture/$shot" "$out/$shot"
done
printf 'demo-capture: saved %d shots into %s\n' "${#shots[@]}" "$out"
