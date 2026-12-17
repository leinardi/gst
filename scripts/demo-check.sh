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

# Runs the demo's check on the real application and window (src/demo/check.rs), which needs a
# display, the compiled schema and the resource bundle of a Meson build directory: on a private
# headless weston, inside a private D-Bus session that activates nothing and has a runtime directory
# of its own, so nothing of the user's session (portals, gvfs, the document store) is touched.
#
# Usage: scripts/demo-check.sh <meson build directory>

set -euo pipefail

die() {
	echo "demo-check: $*" >&2
	exit 1
}

[[ $# -eq 1 ]] || die "usage: scripts/demo-check.sh <meson build directory>"
build=$(realpath "$1")
for tool in weston dbus-run-session; do
	command -v "$tool" >/dev/null || die "$tool is not installed"
done
[[ -f $build/data/resources/resources.gresource ]] || die "$build is not built: run make meson-compile"

if [[ ${DEMO_CHECK_INNER:-0} != 1 ]]; then
	# The test binary is built out here: cargo may need the user's bus (a snap does).
	cd "$(dirname "$0")/.."
	binary=$(cargo test --locked -p cautes --no-run 2>&1 |
		sed -n 's/.*Executable unittests src\/main.rs (\(.*\))$/\1/p')
	[[ -x $binary ]] || die "the test binary of cautes was not built"
	# The fake engines and the engine guard, for the run with a real session.
	cargo build --locked -p engine --features test-util --bins
	target=$(cargo metadata --format-version 1 --no-deps | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')
	work=$(mktemp -d)
	trap 'rm -rf "$work"' EXIT
	mkdir -m 700 "$work/runtime"
	mkdir "$work/libexec"
	cp "$target/debug/cautes-engine-guard" "$work/libexec/"
	for program in mlucas-sse2 mlucas-avx2 mlucas-avx512 mlucas-asimd opendcdiag cautes-ramtest; do
		ln -s "$target/debug/fake-engine" "$work/libexec/$program"
	done
	cat >"$work/session.conf" <<EOF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:tmpdir=$work</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
EOF
	XDG_RUNTIME_DIR=$work/runtime DEMO_CHECK_INNER=1 DEMO_CHECK_BINARY=$PWD/$binary \
		DEMO_CHECK_LIBEXEC=$work/libexec \
		dbus-run-session --config-file="$work/session.conf" -- "$0" "$build"
	exit
fi

socket=cautes-demo-check
weston --no-config --backend=headless --renderer=pixman --socket="$socket" >"$XDG_RUNTIME_DIR/weston.log" 2>&1 &
weston_pid=$!
trap 'kill "$weston_pid" 2>/dev/null || true' EXIT
for _ in $(seq 50); do
	[[ -S $XDG_RUNTIME_DIR/$socket ]] && break
	sleep 0.1
done
[[ -S $XDG_RUNTIME_DIR/$socket ]] || die "weston did not start"

cd "$(dirname "$0")/.."
WAYLAND_DISPLAY=$socket GDK_BACKEND=wayland GSK_RENDERER=cairo GTK_A11Y=none \
	GSETTINGS_BACKEND=memory GSETTINGS_SCHEMA_DIR="$build/data" \
	CAUTES_TEST_RESOURCES="$build/data/resources/resources.gresource" \
	CAUTES_DEMO_DIR="$PWD/machine/tests/testdata" \
	"$DEMO_CHECK_BINARY" --ignored --exact --test-threads=1 \
	demo::check::the_demo_actions_change_the_menu_the_window_the_style_and_the_machine
echo "demo-check: the demo's menu, window, style and machine follow its actions, so do the Test view and its pages"

# The demo's scripted runs: speed, an injection, a stop, quick switches during a run and its save,
# a writer slower than the save bound, and a freeze.
WAYLAND_DISPLAY=$socket GDK_BACKEND=wayland GSK_RENDERER=cairo GTK_A11Y=none \
	GSETTINGS_BACKEND=memory GSETTINGS_SCHEMA_DIR="$build/data" \
	CAUTES_TEST_RESOURCES="$build/data/resources/resources.gresource" \
	CAUTES_DEMO_DIR="$PWD/machine/tests/testdata" \
	"$DEMO_CHECK_BINARY" --ignored --exact --test-threads=1 \
	demo::check::the_scripted_runs_play_take_injections_stop_and_switch
echo "demo-check: the scripted runs play, take injections, stop, switch and freeze"

# The demo's desktop: a close with each preference on each desktop, states 16 and 17, the tray's
# clicks, "Stop Test" from the tray and from a notification, Quit while hidden, Preferences'
# subtitle following the switches, "Stopping…" and a freeze while hidden.
WAYLAND_DISPLAY=$socket GDK_BACKEND=wayland GSK_RENDERER=cairo GTK_A11Y=none \
	GSETTINGS_BACKEND=memory GSETTINGS_SCHEMA_DIR="$build/data" \
	CAUTES_TEST_RESOURCES="$build/data/resources/resources.gresource" \
	CAUTES_DEMO_DIR="$PWD/machine/tests/testdata" \
	"$DEMO_CHECK_BINARY" --ignored --exact --test-threads=1 \
	demo::check::desktop::the_window_the_tray_and_the_notifications_follow_the_desktop
echo "demo-check: the window, the tray and the notifications follow the demo's desktop"

# The CPU map on D: its switch, a cell's tooltip, and how long an update and a map of 512 CPUs take
# until the frame is painted (printed; architecture.md records the measurements).
WAYLAND_DISPLAY=$socket GDK_BACKEND=wayland GSK_RENDERER=cairo GTK_A11Y=none \
	GSETTINGS_BACKEND=memory GSETTINGS_SCHEMA_DIR="$build/data" \
	CAUTES_TEST_RESOURCES="$build/data/resources/resources.gresource" \
	CAUTES_DEMO_DIR="$PWD/machine/tests/testdata" \
	"$DEMO_CHECK_BINARY" --ignored --exact --test-threads=1 --nocapture \
	demo::check::the_cpu_map_follows_the_run_and_draws_in_time
echo "demo-check: the CPU map follows its switch and the run, and draws in time"

# The graph on A: its ranges, the strip's click, "Back to Now" and the readout, live and on the
# finished run; no frame while nothing changes; how long an 8-hour graph takes until the frame is
# painted (printed; architecture.md records the measurements).
WAYLAND_DISPLAY=$socket GDK_BACKEND=wayland GSK_RENDERER=cairo GTK_A11Y=none \
	GSETTINGS_BACKEND=memory GSETTINGS_SCHEMA_DIR="$build/data" \
	CAUTES_TEST_RESOURCES="$build/data/resources/resources.gresource" \
	CAUTES_DEMO_DIR="$PWD/machine/tests/testdata" \
	"$DEMO_CHECK_BINARY" --ignored --exact --test-threads=1 --nocapture \
	demo::check::the_graph_follows_its_view_and_draws_in_time
echo "demo-check: the graph follows its view, draws nothing while nothing changes, and draws in time"

# The errors and events of a memory run on A: eight injected wrong words in one row with its bit
# histogram, the rows closed at first, the eight newest lines and "Show All {n} Events"; the shot
# memory-error-a into CAUTES_CHECK_SHOTS when it names a directory.
WAYLAND_DISPLAY=$socket GDK_BACKEND=wayland GSK_RENDERER=cairo GTK_A11Y=none \
	GSETTINGS_BACKEND=memory GSETTINGS_SCHEMA_DIR="$build/data" \
	CAUTES_TEST_RESOURCES="$build/data/resources/resources.gresource" \
	CAUTES_DEMO_DIR="$PWD/machine/tests/testdata" \
	"$DEMO_CHECK_BINARY" --ignored --exact --test-threads=1 --nocapture \
	demo::check::the_errors_and_events_of_a_memory_run
echo "demo-check: a memory run's errors share a row with their histogram, and its events show the newest"

# The Cooling result on A: its card with the inferred limit and the finished run's sections, the
# table in two columns in a narrow window; the shot cooling-a into CAUTES_CHECK_SHOTS when it names a
# directory.
WAYLAND_DISPLAY=$socket GDK_BACKEND=wayland GSK_RENDERER=cairo GTK_A11Y=none \
	GSETTINGS_BACKEND=memory GSETTINGS_SCHEMA_DIR="$build/data" \
	CAUTES_TEST_RESOURCES="$build/data/resources/resources.gresource" \
	CAUTES_DEMO_DIR="$PWD/machine/tests/testdata" \
	"$DEMO_CHECK_BINARY" --ignored --exact --test-threads=1 --nocapture \
	demo::check::the_cooling_result_and_the_sections_of_a_finished_run
echo "demo-check: the Cooling result shows its card and the finished run its sections"

# The History view: its five sort keys by header and by menu, its narrow layout, "Keep Runs" in its
# caption, a record written while the window is open and one that ends in another process, a run's
# page, and "Clear History…"; then the same on a first launch without runs/.
WAYLAND_DISPLAY=$socket GDK_BACKEND=wayland GSK_RENDERER=cairo GTK_A11Y=none \
	GSETTINGS_BACKEND=memory GSETTINGS_SCHEMA_DIR="$build/data" \
	CAUTES_TEST_RESOURCES="$build/data/resources/resources.gresource" \
	CAUTES_DEMO_DIR="$PWD/machine/tests/testdata" \
	"$DEMO_CHECK_BINARY" --ignored --exact --test-threads=1 \
	demo::check::the_history_lists_sorts_follows_and_clears
WAYLAND_DISPLAY=$socket GDK_BACKEND=wayland GSK_RENDERER=cairo GTK_A11Y=none \
	GSETTINGS_BACKEND=memory GSETTINGS_SCHEMA_DIR="$build/data" \
	CAUTES_TEST_RESOURCES="$build/data/resources/resources.gresource" \
	CAUTES_DEMO_DIR="$PWD/machine/tests/testdata" \
	"$DEMO_CHECK_BINARY" --ignored --exact --test-threads=1 \
	demo::check::a_first_launch_without_runs_lists_a_run_that_ends_elsewhere
echo "demo-check: the History view sorts, narrows, follows its records and clears"

# The window's starts against the harness's dry run, on this machine: a process of their own.
WAYLAND_DISPLAY=$socket GDK_BACKEND=wayland GSK_RENDERER=cairo GTK_A11Y=none \
	GSETTINGS_BACKEND=memory GSETTINGS_SCHEMA_DIR="$build/data" \
	CAUTES_TEST_RESOURCES="$build/data/resources/resources.gresource" \
	CAUTES_TEST_BINARY="$build/src/cautes" \
	"$DEMO_CHECK_BINARY" --ignored --exact --test-threads=1 \
	start_check::the_window_and_the_dry_run_agree_on_this_machine
echo "demo-check: the window's starts prepare what the harness's dry run prepares, warnings included"

# A real session with the fake engines: start, stop, the record replayed; a window closed and a quit
# during a run, each ending only once the session returned, the lock free.
WAYLAND_DISPLAY=$socket GDK_BACKEND=wayland GSK_RENDERER=cairo GTK_A11Y=none \
	GSETTINGS_BACKEND=memory GSETTINGS_SCHEMA_DIR="$build/data" \
	CAUTES_TEST_RESOURCES="$build/data/resources/resources.gresource" \
	CAUTES_TEST_LIBEXEC="$DEMO_CHECK_LIBEXEC" CAUTES_FAKE_SCRIPT=run \
	"$DEMO_CHECK_BINARY" --ignored --exact --test-threads=1 \
	run_check::a_real_session_starts_stops_and_ends_only_after_it_returned
echo "demo-check: a real session starts, stops, replays its verdict and ends after it returned"
