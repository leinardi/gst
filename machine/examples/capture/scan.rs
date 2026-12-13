// Copyright 2026 Roberto Leinardi.
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

//! `capture --scan <dir>`: looks for this machine's private values in every file below `<dir>`,
//! such as a support report unpacked, and names each file that holds one, never the value.

use std::{fs, io, path::Path};

use machine::{Root, Snapshot, capture, validate};

/// The files below `dir` that hold one of this machine's private values: those `Redactor`
/// collects over a capture of `/`, the host name among them. A file that is not UTF-8 is also
/// searched for a module's serial number as bytes, as an SPD image holds it.
pub fn scan(dir: &Path) -> io::Result<Vec<String>> {
    let private = capture::record(&Root::live("/"), Snapshot::read).private;
    let mut hits = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        let mut entries = fs::read_dir(&next)?.collect::<Result<Vec<_>, _>>()?;
        entries.sort_by_key(fs::DirEntry::file_name);
        for entry in entries {
            let path = entry.path();
            let kind = entry.file_type()?;
            if kind.is_dir() {
                pending.push(path);
            } else if kind.is_file() {
                let bytes = fs::read(&path)?;
                let binary = std::str::from_utf8(&bytes).is_err();
                if validate::holds_private(&bytes, binary, &private) {
                    hits.push(
                        path.strip_prefix(dir)
                            .unwrap_or(&path)
                            .display()
                            .to_string(),
                    );
                }
            }
        }
    }
    Ok(hits)
}
