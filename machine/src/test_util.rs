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

use crate::spd::crc16;
use std::{fs, os::unix::fs::symlink, path::Path};

use tempfile::TempDir;

pub mod demo;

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

/// A DDR4 SPD image of 512 bytes with valid CRCs, the manufacturer bytes `manufacturer`
/// (continuation count and code, with their parity bits), the serial `serial` and the part number
/// `part` (up to 20 bytes); everything else is zero.
#[must_use]
pub fn ddr4_image(manufacturer: [u8; 2], serial: [u8; 4], part: &str) -> Vec<u8> {
    let mut image = vec![0_u8; 512];
    image[2] = 0x0C;
    image[320..322].copy_from_slice(&manufacturer);
    image[325..329].copy_from_slice(&serial);
    let part = part.as_bytes();
    let length = part.len().min(20);
    image[329..349].fill(b' ');
    image[329..329 + length].copy_from_slice(&part[..length]);
    set_crc(&mut image, 0..126, 126);
    set_crc(&mut image, 128..254, 254);
    image
}

/// A DDR5 SPD image of 1024 bytes with a valid base CRC, as [`ddr4_image`] for DDR5.
#[must_use]
pub fn ddr5_image(manufacturer: [u8; 2], serial: [u8; 4], part: &str) -> Vec<u8> {
    let mut image = vec![0_u8; 1024];
    image[2] = 0x12;
    image[512..514].copy_from_slice(&manufacturer);
    image[517..521].copy_from_slice(&serial);
    let part = part.as_bytes();
    let length = part.len().min(30);
    image[521..551].fill(b' ');
    image[521..521 + length].copy_from_slice(&part[..length]);
    set_crc(&mut image, 0..510, 510);
    image
}

/// Writes the CRC of `covered` at `at`, least significant byte first.
pub fn set_crc(image: &mut [u8], covered: std::ops::Range<usize>, at: usize) {
    let crc = crc16(&image[covered]).to_le_bytes();
    image[at..at + 2].copy_from_slice(&crc);
}
