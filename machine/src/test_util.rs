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

//! Synthetic roots for tests (feature `test-util`): a temporary directory standing for `/`.

use std::{fs, os::unix::fs::symlink, path::Path};

use tempfile::TempDir;

/// A temporary directory standing for `/`, built from files, directories and links. Every
/// method panics on an I/O error: it is test code.
#[derive(Debug)]
pub struct Tree {
    dir: TempDir,
}

#[expect(
    clippy::unwrap_used,
    clippy::missing_panics_doc,
    reason = "test code: a fixture that cannot be built ends the test"
)]
#[expect(
    clippy::must_use_candidate,
    reason = "the builder methods return the tree for chaining; a call on its own is as common"
)]
impl Tree {
    /// An empty tree.
    pub fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    /// The directory.
    #[must_use]
    pub fn path(&self) -> &Path {
        self.dir.path()
    }

    fn host(&self, path: &str) -> std::path::PathBuf {
        self.dir.path().join(path.trim_start_matches('/'))
    }

    /// Writes the file `path` (in the machine's view), creating its directories.
    pub fn file(&self, path: &str, contents: impl AsRef<[u8]>) -> &Self {
        let host = self.host(path);
        fs::create_dir_all(host.parent().unwrap()).unwrap();
        fs::write(host, contents).unwrap();
        self
    }

    /// Creates the directory `path`.
    pub fn dir(&self, path: &str) -> &Self {
        fs::create_dir_all(self.host(path)).unwrap();
        self
    }

    /// Creates the symbolic link `path` to `target`.
    pub fn link(&self, path: &str, target: &str) -> &Self {
        let host = self.host(path);
        fs::create_dir_all(host.parent().unwrap()).unwrap();
        symlink(target, host).unwrap();
        self
    }
}
impl Default for Tree {
    fn default() -> Self {
        Self::new()
    }
}
