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


# Proves the comparison of the campaign before it runs (make campaign-prove): the fake Mlucas
# through `gst harness trial` and scripts/campaign/engine-harness.sh, built from this tree. Its
# run, fail, crash and hang scripts must give pass, fail, crash and hang, with the reference
# classifier agreeing from the raw evidence; a pass followed by exit 2 must be a non-pass on both
# paths; and a trial whose supervisor outcome is deliberately mislabelled (--mislabel) must be
# reported as a disagreement.

set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/../.." && pwd)
cargo build --locked --quiet -p engine --features test-util --bins
cargo build --locked --quiet -p gst
target=$(cargo metadata --format-version 1 --no-deps | jq -r .target_directory)/debug

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -m 700 "$work/runtime" "$work/libexec"
cp "$target/gst-engine-guard" "$work/libexec/"
# The fake reads its script from GST_FAKE_SCRIPT.
cat >"$work/libexec/mlucas-sse2" <<EOF
#!/bin/sh
exec '$target/fake-engine' --fake-driver mlucas "\$@"
EOF
chmod +x "$work/libexec/mlucas-sse2"

failures=0
# <fake script> <expected RESULT status> [trial argument]...
check() {
	local script=$1 expected=$2 line status
	shift 2
	line=$(XDG_RUNTIME_DIR=$work/runtime GST_FAKE_SCRIPT=$script GST_HARNESS="$target/gst" \
		GST_TRIAL_ARGS="--libexec $work/libexec $*" \
		"$here/engine-harness.sh" mlucas-sse2 1 4 "$work/runs/$script$*" | grep '^RESULT')
	status=$(cut -f2 <<<"$line")
	if [[ $status == "$expected" ]]; then
		echo "campaign-prove: $script ${*:+($*) }gives $status, as it must: $(cut -f4 <<<"$line")"
	else
		echo "campaign-prove: $script ${*:+($*) }gives $status instead of $expected: $line" >&2
		failures=$((failures + 1))
	fi
}

cd "$root"
check run pass
check fail fail
check crash crash
check hang hang
check exit-2 crash
check run disagree --mislabel fail

[[ $failures -eq 0 ]] || {
	echo "campaign-prove: $failures cases failed" >&2
	exit 1
}
echo "campaign-prove: every case gives its outcome, and the comparison catches a mislabelled one"
