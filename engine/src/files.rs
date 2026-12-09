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

//! The two file operations of the user's settings files: a read with a size cap, and a write by
//! atomic replace (architecture.md, "Persistence").

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read as _, Write as _},
    path::Path,
    process,
    sync::atomic::{AtomicU64, Ordering},
};

/// Why a capped read gave nothing.
#[derive(Debug, thiserror::Error)]
pub enum CappedReadError {
    /// The file could not be read.
    #[error("cannot read the file: {0}")]
    Io(#[from] io::Error),
    /// The file is larger than the cap.
    #[error("the file is larger than {0} bytes")]
    TooLarge(u64),
}

/// The contents of `path`, at most `cap` bytes.
///
/// # Errors
///
/// [`CappedReadError::Io`] for a file that cannot be opened or read, and
/// [`CappedReadError::TooLarge`] for one of more than `cap` bytes.
pub fn read_capped(path: &Path, cap: u64) -> Result<Vec<u8>, CappedReadError> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(cap.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > cap {
        return Err(CappedReadError::TooLarge(cap));
    }
    Ok(bytes)
}

/// Writes `contents` to `path` by atomic replace: a temporary file of its own in the same
/// directory, synced, renamed over `path`, and the directory synced.
///
/// # Errors
///
/// The I/O error of any step. Before the rename `path` is unchanged and the temporary file is
/// removed; when only the sync of the directory fails, `path` already holds the new contents,
/// which a crash before the next sync of the directory can still lose.
pub fn replace(path: &Path, contents: &[u8]) -> io::Result<()> {
    /// Tells apart the temporary files of writes in this process.
    static WRITES: AtomicU64 = AtomicU64::new(0);
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    let temporary = dir.join(format!(
        ".{}.{}.{}.tmp",
        name.to_string_lossy(),
        process::id(),
        WRITES.fetch_add(1, Ordering::Relaxed)
    ));
    let replaced = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.write_all(contents)?;
        file.sync_all()?;
        fs::rename(&temporary, path)
    })();
    if let Err(error) = replaced {
        // Best effort: the temporary file is never read.
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    File::open(dir)?.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_at_the_cap_is_read_and_one_above_is_refused() {
        let dir = tempfile::TempDir::new().expect("a temporary directory");
        let path = dir.path().join("f");
        fs::write(&path, [b'a'; 8]).expect("written");
        assert_eq!(read_capped(&path, 8).expect("read").len(), 8);
        assert!(matches!(
            read_capped(&path, 7),
            Err(CappedReadError::TooLarge(7))
        ));
    }

    #[test]
    fn a_replace_leaves_no_temporary_file() {
        let dir = tempfile::TempDir::new().expect("a temporary directory");
        let path = dir.path().join("f.toml");
        replace(&path, b"one").expect("written");
        replace(&path, b"two").expect("written");
        assert_eq!(fs::read(&path).expect("read"), b"two");
        assert_eq!(fs::read_dir(dir.path()).expect("listed").count(), 1);
    }
}
