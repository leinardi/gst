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

//! Writes a recording into a directory, the one place where a recording becomes files.

use std::{fs, io, path::Path};

use machine::recording::{self, Recording};

/// Writes `recording` into the existing, empty directory `dir`: the manifest and every file read.
///
/// # Errors
///
/// The first I/O error; a path the manifest could not hold gives `InvalidData`.
pub fn write_recording(recording: &Recording, dir: &Path) -> io::Result<()> {
    fs::write(dir.join(recording::MANIFEST), recording.manifest_json())?;
    for (path, contents) in recording.files() {
        let file = recording::tree_path(dir, path).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, format!("invalid path {path:?}"))
        })?;
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(file, contents)?;
    }
    Ok(())
}
