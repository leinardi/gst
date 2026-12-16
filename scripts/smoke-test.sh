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
#

# Launch smoke test of a Devel bundle (make smoke-test): installs the given .flatpak file into a
# fresh user installation of its own, starts it on a private headless weston inside a private D-Bus
# session, waits for the window to map, quits it through app.quit and requires exit status 0. It
# tests the bundle just built, never what is installed on the machine. The GNOME runtime comes from
# the system installation, or is installed from Flathub into the temporary one when it is absent.
# Everything temporary is removed on exit.
#
# With --beta VERSION it tests what Flathub's beta branch publishes instead
# (docs/internal/release.md, "The first beta"): com.leinardi.Cautes//beta installed from the
# flathub-beta remote into the same fresh installation, its flatpak info required to show origin
# flathub-beta, branch beta, this machine's architecture and VERSION, and then that exact ref
# launched and quit as above.
#
# Usage: scripts/smoke-test.sh <bundle.flatpak> | --beta VERSION

set -euo pipefail

APP_ID=com.leinardi.Cautes.Devel
BETA_APP_ID=com.leinardi.Cautes
FLATHUB_REPO_FILE=https://dl.flathub.org/repo/flathub.flatpakrepo
FLATHUB_BETA_REPO_FILE=https://dl.flathub.org/beta-repo/flathub-beta.flatpakrepo
RUNTIME=org.gnome.Platform//51
# How long the window gets to map, in seconds.
MAP_TIMEOUT=60
# How long the application gets to exit after app.quit, in seconds.
EXIT_TIMEOUT=20

die() {
	echo "smoke-test: $*" >&2
	exit 1
}

usage() {
	echo "Usage: scripts/smoke-test.sh <bundle.flatpak> | --beta VERSION" >&2
	exit 2
}

args=("$@")
bundle=
version=
if [[ $# -eq 2 && $1 == --beta ]]; then
	version=$2
	[[ $version =~ ^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]] ||
		die "the version must be X.Y.Z (got '$version')"
	APP_ID=$BETA_APP_ID
	ref=$APP_ID//beta
elif [[ $# -eq 1 && $1 != -* ]]; then
	bundle=$(realpath "$1")
	[[ -f $bundle ]] || die "$bundle does not exist"
	ref=$APP_ID
	args=("$bundle")
else
	usage
fi
for tool in flatpak weston dbus-run-session gdbus; do
	command -v "$tool" >/dev/null || die "$tool is not installed"
done

# The inner part runs inside dbus-run-session, so the application, gdbus and flatpak share a
# private session bus that ends with the test. Nothing of the user's session may be touched: the bus
# has no service directories, so nothing (a portal, gvfs) is activated on it, and the inner part has
# a runtime directory of its own, where weston's socket lives too.
if [[ ${SMOKE_TEST_INNER:-0} != 1 ]]; then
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
	SMOKE_TEST_INNER=1 SMOKE_TEST_WORK=$work XDG_RUNTIME_DIR=$work/runtime \
		dbus-run-session --config-file="$work/session.conf" -- "$0" "${args[@]}"
	exit
fi

work=$SMOKE_TEST_WORK
export FLATPAK_USER_DIR=$work/flatpak
# The application's data and settings (~/.var/app) go to a home of the test's own.
export HOME=$work/home
mkdir -p "$FLATPAK_USER_DIR" "$HOME"

if ! flatpak info --system "$RUNTIME" >/dev/null 2>&1; then
	echo "smoke-test: $RUNTIME is not in the system installation; installing it into the temporary one"
	flatpak remote-add --user --if-not-exists flathub "$FLATHUB_REPO_FILE"
	flatpak install --user --noninteractive flathub "$RUNTIME"
fi
if [[ -n $bundle ]]; then
	flatpak install --user --noninteractive --bundle "$bundle"
else
	flatpak remote-add --user --if-not-exists flathub "$FLATHUB_REPO_FILE"
	flatpak remote-add --user --if-not-exists flathub-beta "$FLATHUB_BETA_REPO_FILE"
	flatpak install --user --noninteractive flathub-beta "$ref"
	# flatpak info's labels are translated: read them in C.
	info=$(LC_ALL=C flatpak info --user "$ref")
	echo "$info"
	field() {
		awk -v key="$1" '{ name = $0; sub(/^ */, "", name); sub(/:.*/, "", name) }
			name == key { value = $0; sub(/^[^:]*: */, "", value); print value; exit }' <<<"$info"
	}
	arch=$(flatpak --default-arch)
	for want in "Origin=flathub-beta" "Branch=beta" "Arch=$arch" "Version=$version"; do
		got=$(field "${want%%=*}")
		[[ $got == "${want#*=}" ]] ||
			die "flatpak info shows ${want%%=*} '$got', want '${want#*=}'"
	done
	echo "smoke-test: $ref $version from flathub-beta, $arch"
fi

socket=cautes-smoke-$$
weston_log=$work/weston.log
app_log=$work/app.log
weston --no-config --backend=headless --renderer=pixman --socket="$socket" >"$weston_log" 2>&1 &
weston_pid=$!
app_pid=

cleanup() {
	if [[ -n $app_pid ]]; then
		kill "$app_pid" 2>/dev/null || true
	fi
	kill "$weston_pid" 2>/dev/null || true
	wait 2>/dev/null || true
}
trap cleanup EXIT

runtime_dir=${XDG_RUNTIME_DIR:?XDG_RUNTIME_DIR is not set}
for _ in $(seq 1 100); do
	[[ -S $runtime_dir/$socket ]] && break
	kill -0 "$weston_pid" 2>/dev/null || { cat "$weston_log" >&2; die "weston exited"; }
	sleep 0.1
done
[[ -S $runtime_dir/$socket ]] || { cat "$weston_log" >&2; die "weston did not create its socket"; }

WAYLAND_DISPLAY=$socket flatpak run --user --die-with-parent --no-documents-portal \
	--env=RUST_LOG=cautes=debug --nosocket=x11 --nosocket=fallback-x11 "$ref" >"$app_log" 2>&1 &
app_pid=$!

mapped=false
for _ in $(seq 1 $((MAP_TIMEOUT * 10))); do
	if grep -q 'window mapped' "$app_log"; then
		mapped=true
		break
	fi
	kill -0 "$app_pid" 2>/dev/null || break
	sleep 0.1
done
if ! $mapped; then
	cat "$app_log" >&2
	die "the window did not map within $MAP_TIMEOUT s"
fi

object_path=/$(tr . / <<<"$APP_ID")
gdbus call --session --dest "$APP_ID" --object-path "$object_path" \
	--method org.gtk.Actions.Activate quit '[]' '{}' >/dev/null

status=
for _ in $(seq 1 $((EXIT_TIMEOUT * 10))); do
	if ! kill -0 "$app_pid" 2>/dev/null; then
		status=0
		wait "$app_pid" || status=$?
		break
	fi
	sleep 0.1
done
app_pid_was=$app_pid
app_pid=
if [[ -z $status ]]; then
	app_pid=$app_pid_was
	cat "$app_log" >&2
	die "the application did not exit within $EXIT_TIMEOUT s of app.quit"
fi
if [[ $status -ne 0 ]]; then
	cat "$app_log" >&2
	die "the application exited with status $status"
fi
echo "smoke-test: the window mapped and the application quit with status 0"
