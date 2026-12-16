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
# through `cautes harness trial` and scripts/campaign/engine-harness.sh, built from this tree. Its
# run, fail, crash and hang scripts must give pass, fail, crash and hang, with the reference
# classifier agreeing from the raw evidence; a pass followed by exit 2 must be a non-pass on both
# paths; under a load pattern (--load-pattern rapid) run, fail and hang must still give pass, fail
# and hang, and a guard that skips a resume (its test-only --test-skip-resume) the guard's failure;
# and a trial whose supervisor outcome is deliberately mislabelled (--mislabel) must be reported as
# a disagreement.

set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/../.." && pwd)
cargo build --locked --quiet -p engine --features test-util --bins
cargo build --locked --quiet -p cautes
target=$(cargo metadata --format-version 1 --no-deps | jq -r .target_directory)/debug

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -m 700 "$work/runtime" "$work/libexec"
cp "$target/cautes-engine-guard" "$work/libexec/"
# The fake reads its script from CAUTES_FAKE_SCRIPT.
cat >"$work/libexec/mlucas-sse2" <<EOF
#!/bin/sh
exec '$target/fake-engine' --fake-driver mlucas "\$@"
EOF
chmod +x "$work/libexec/mlucas-sse2"
# The same engines under a guard that never resumes its engine after an idle window.
mkdir -m 700 "$work/libexec-skip"
cp "$work/libexec/mlucas-sse2" "$work/libexec-skip/"
cat >"$work/libexec-skip/cautes-engine-guard" <<EOF
#!/bin/sh
exec '$target/cautes-engine-guard' --test-skip-resume '$work/skipped' "\$@"
EOF
chmod +x "$work/libexec-skip/cautes-engine-guard"

failures=0
# <fake script> <expected RESULT status> [trial argument]...
check() {
	local script=$1 expected=$2 line status
	shift 2
	line=$(XDG_RUNTIME_DIR=$work/runtime CAUTES_FAKE_SCRIPT=$script CAUTES_HARNESS="$target/cautes" \
		CAUTES_TRIAL_ARGS="--libexec $work/libexec $*" \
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
check run pass --load-pattern rapid
check fail fail --load-pattern rapid
check hang hang --load-pattern rapid
check run guard_failed --load-pattern rapid --libexec "$work/libexec-skip"
check run disagree --mislabel fail

[[ $failures -eq 0 ]] || {
	echo "campaign-prove: $failures cases failed" >&2
	exit 1
}
echo "campaign-prove: every case gives its outcome, under a load pattern too, and the comparison" \
	"catches a mislabelled one"
