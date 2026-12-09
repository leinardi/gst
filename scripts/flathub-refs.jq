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
# The local files a Flatpak manifest, or a module file it includes, refers to, one a line as
# "KIND<TAB>PATH", each path as written, relative to the file's own directory (docs/internal/release.md,
# "The Flathub payload"). KIND is
#
#   json    a module file or a list of sources (a string in a "modules" or "sources" list), whose
#           own references count too;
#   file    a patch, or a "file" source, copied as it is;
#   local   a "dir" source, or any other source with a "path" (a local git or archive): a payload
#           cannot hold it.
#
# Read by scripts/flathub-manifest.sh, which writes the payload, and scripts/flathub-release.sh,
# which checks one, so both compute the same set.

[
  (.. | objects | .modules? | arrays | .[] | strings | ["json", .]),
  (.. | objects | .sources? | arrays | .[] | strings | ["json", .]),
  (.. | objects | select(.type? == "patch") | ((.path? | strings), (.paths? | arrays | .[] | strings)) | ["file", .]),
  (.. | objects | select(.type? == "file") | (.path? | strings) | ["file", .]),
  (.. | objects | select(.type? as $type | $type != "patch" and $type != "file" and ($type | type) == "string")
    | (.path? | strings) | ["local", .])
]
| unique[]
| @tsv
