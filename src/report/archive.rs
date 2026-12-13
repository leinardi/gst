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

//! The support report's archive: a `.tar.gz` written in memory with the `tar` and `flate2`
//! crates (pure Rust, `miniz_oxide`), every file below one directory, plain files only.

use std::io::{self, Write as _};

use flate2::{Compression, write::GzEncoder};

/// `files` (paths relative to the archive's directory, and contents) as a `.tar.gz` whose
/// entries are below `top`, each a regular file of mode 0644 dated `mtime` (Unix seconds).
///
/// # Errors
///
/// A path the format cannot hold.
pub(crate) fn tar_gz(top: &str, files: &[(String, Vec<u8>)], mtime: u64) -> io::Result<Vec<u8>> {
    let mut builder = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    builder.mode(tar::HeaderMode::Deterministic);
    for (path, contents) in files {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Regular);
        header.set_size(u64::try_from(contents.len()).unwrap_or(u64::MAX));
        header.set_mode(0o644);
        header.set_mtime(mtime);
        builder.append_data(&mut header, format!("{top}/{path}"), contents.as_slice())?;
    }
    let mut encoder = builder.into_inner()?;
    encoder.flush()?;
    encoder.finish()
}

/// The files of a `.tar.gz`, with their paths as stored, in order (tests).
#[cfg(test)]
pub(crate) fn unpack(bytes: &[u8]) -> io::Result<Vec<(String, Vec<u8>)>> {
    use std::io::Read as _;

    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
    let mut files = Vec::new();
    for entry in archive.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.to_string_lossy().into_owned();
        let mut contents = Vec::new();
        entry.read_to_end(&mut contents)?;
        files.push((path, contents));
    }
    Ok(files)
}
