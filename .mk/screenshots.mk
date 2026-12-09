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

ifndef MK_LOCAL_SCREENSHOTS_INCLUDED
MK_LOCAL_SCREENSHOTS_INCLUDED := 1

# Local snippet (NOT part of make-common): the metainfo screenshots, the store listing's shots of
# the demo's capture (src/demo/capture/manifest.rs, STORE) taken by the installed Devel Flatpak on
# a private headless weston (scripts/demo-capture.sh --store): wide, light, accent blue, C.UTF-8,
# without the Devel stripes. Needs weston and dbus-run-session on the host, next to the Flatpak
# prerequisites.

SCREENSHOTS_DIR ?= data/screenshots

.PHONY: screenshots
screenshots: flatpak-install ## Regenerate the metainfo screenshots into data/screenshots (needs weston)
	scripts/demo-capture.sh --store $(SCREENSHOTS_DIR)

endif  # MK_LOCAL_SCREENSHOTS_INCLUDED
