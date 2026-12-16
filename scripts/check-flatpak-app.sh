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

# Checks the /app of a Flatpak build directory (make flatpak-build-stable runs it on the stable
# build): the application binary, the memory test worker cautes-ramtest, the engine guard
# cautes-engine-guard and the engines in libexec for the architecture, and under share/licenses the
# licence file of each engine packaged for it (Mlucas on both architectures, OpenDCDiag on x86-64
# only). flatpak-builder records a module's licence files under share/licenses/<app id>/<module>/.
# It also checks that share/cautes/demo, the recordings of the demo mode, is absent: Meson installs
# them for the Devel profile only.
#
# Usage: scripts/check-flatpak-app.sh <build directory> <app id> <arch>

set -euo pipefail

if [[ $# -ne 3 ]]; then
	echo "Usage: scripts/check-flatpak-app.sh <build directory> <app id> <arch>" >&2
	exit 2
fi
app=$1/files
app_id=$2
arch=$3

case $arch in
x86_64)
	engines=(mlucas-sse2 mlucas-avx2 mlucas-avx512 opendcdiag)
	licensed=(mlucas opendcdiag)
	;;
aarch64)
	engines=(mlucas-asimd)
	licensed=(mlucas)
	;;
*)
	echo "check-flatpak-app: unsupported architecture $arch" >&2
	exit 2
	;;
esac

problems=()
[[ -x $app/bin/cautes ]] || problems+=("bin/cautes is missing or not executable")
for engine in cautes-ramtest cautes-engine-guard "${engines[@]}"; do
	[[ -x $app/libexec/$engine ]] || problems+=("libexec/$engine is missing or not executable")
done
for module in "${licensed[@]}"; do
	dir=$app/share/licenses/$app_id/$module
	if ! compgen -G "$dir/*" >/dev/null; then
		problems+=("share/licenses/$app_id/$module holds no licence file")
	fi
done
[[ ! -e $app/share/cautes/demo ]] || problems+=("share/cautes/demo is there: the demo's recordings are for Devel builds only")

if [[ ${#problems[@]} -gt 0 ]]; then
	echo "check-flatpak-app: $app:" >&2
	printf '  %s\n' "${problems[@]}" >&2
	exit 1
fi
echo "check-flatpak-app: bin/cautes, cautes-ramtest, cautes-engine-guard, ${engines[*]} and the licences of ${licensed[*]} are in place, and the demo's recordings are not"
