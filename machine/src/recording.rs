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

//! Recording a machine and replaying it.
//!
//! A [`Recorder`] reads through a recording [`Root`] and keeps, in memory, the first observation of
//! every operation: the bytes of a read, the listing of a directory, the target of a link, the
//! outcome of a failed operation. Once an operation has been observed, the root answers every later
//! call of it from that observation and does not read again, so the readers of the capture and of
//! the replay see the same values. [`Recorder::finish`] redacts the observations (see
//! [`crate::redact`]) into a [`Recording`].
//!
//! On disk a recording is a directory: [`MANIFEST`], authoritative for structure (format, kernel,
//! Flatpak, every file read, every listing, every link, every failed operation with its outcome), and
//! the contents of the files read below [`TREE`], for review. Replay never enumerates the tree:
//! git keeps neither empty directories nor permissions nor `ENODATA`, so the manifest says what
//! exists. This crate writes nothing; [`Recording::manifest_json`] and [`Recording::files`] give
//! what a writer puts there.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io, mem,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
    redact::{PrivateValues, Redactor},
    root::{Bound, Failure, Live, Node, Origin, Outcome, Root},
};

/// The manifest of a recording, in its directory.
pub const MANIFEST: &str = "recording.json";
/// The directory of a recording that holds the contents of the files read.
pub const TREE: &str = "tree";
/// The version of the manifest format.
const FORMAT: u32 = 1;
/// Where the kernel release is read for the manifest.
const OSRELEASE: &str = "/proc/sys/kernel/osrelease";

/// What a recording root observed, by resolved path. Each entry is the first observation.
#[derive(Debug, Default)]
pub(crate) struct Observations {
    pub(crate) reads: BTreeMap<String, Outcome<Vec<u8>>>,
    pub(crate) listings: BTreeMap<String, Outcome<Vec<String>>>,
    /// What every path checked while resolving is.
    pub(crate) nodes: BTreeMap<String, Node>,
    pub(crate) read_links: BTreeMap<String, Outcome<String>>,
    pub(crate) exists: BTreeMap<String, bool>,
}

/// The manifest: everything a replay answers from, but the contents of the files.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Manifest {
    pub(crate) format: u32,
    pub(crate) kernel: Option<String>,
    pub(crate) flatpak: bool,
    pub(crate) files: BTreeSet<String>,
    pub(crate) failed_reads: BTreeMap<String, Failure>,
    pub(crate) listings: BTreeMap<String, Vec<String>>,
    pub(crate) failed_listings: BTreeMap<String, Failure>,
    pub(crate) links: BTreeMap<String, String>,
    pub(crate) failed_links: BTreeMap<String, Failure>,
    pub(crate) exists: BTreeMap<String, bool>,
}

/// A recorded machine: the manifest and the contents of the files read, redacted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recording {
    pub(crate) manifest: Manifest,
    pub(crate) contents: BTreeMap<String, Vec<u8>>,
}

/// A recording that cannot be loaded.
#[derive(Debug, thiserror::Error)]
pub enum LoadRecordingError {
    /// The manifest or a file it lists could not be read.
    #[error("cannot read {path}")]
    Read {
        /// The file.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// The manifest is not a manifest of this format.
    #[error("invalid manifest {path}")]
    Manifest {
        /// The manifest.
        path: PathBuf,
        /// Why.
        #[source]
        source: serde_json::Error,
    },
    /// The manifest is of another version of the format.
    #[error("unsupported recording format {format}, expected {FORMAT}")]
    Format {
        /// The version found.
        format: u32,
    },
    /// The manifest names a path that is not absolute and normal (`..`, `.`, an empty component).
    #[error("invalid path {path:?} in the manifest")]
    Path {
        /// The path.
        path: String,
    },
}

impl Recording {
    /// Loads the recording in `dir`: the manifest, then the contents of every file it lists.
    ///
    /// # Errors
    ///
    /// A [`LoadRecordingError`] when a file cannot be read or the manifest is invalid.
    pub fn load(dir: &Path) -> Result<Self, LoadRecordingError> {
        let manifest_path = dir.join(MANIFEST);
        let text = fs::read(&manifest_path).map_err(|source| LoadRecordingError::Read {
            path: manifest_path.clone(),
            source,
        })?;
        Self::read_from(dir, &text, |file| fs::read(file))
    }

    /// The recording whose manifest is `manifest` (the bytes of [`MANIFEST`] in `dir`), each
    /// file it lists read by `read` from its place below `dir` ([`tree_path`]): from disk, or
    /// from an archive held in memory. It reads nothing else.
    ///
    /// # Errors
    ///
    /// A [`LoadRecordingError`] when `read` fails or the manifest is invalid.
    pub fn read_from(
        dir: &Path,
        manifest: &[u8],
        mut read: impl FnMut(&Path) -> io::Result<Vec<u8>>,
    ) -> Result<Self, LoadRecordingError> {
        let manifest: Manifest =
            serde_json::from_slice(manifest).map_err(|source| LoadRecordingError::Manifest {
                path: dir.join(MANIFEST),
                source,
            })?;
        if manifest.format != FORMAT {
            return Err(LoadRecordingError::Format {
                format: manifest.format,
            });
        }
        manifest.check_paths()?;
        let mut contents = BTreeMap::new();
        for path in &manifest.files {
            let file = tree_path(dir, path)
                .ok_or_else(|| LoadRecordingError::Path { path: path.clone() })?;
            let bytes = read(&file).map_err(|source| LoadRecordingError::Read {
                path: file.clone(),
                source,
            })?;
            contents.insert(path.clone(), bytes);
        }
        Ok(Self { manifest, contents })
    }

    /// A root that replays this recording.
    #[must_use]
    pub fn into_root(self) -> Root {
        Root::replay(self)
    }

    /// The manifest as pretty JSON, ending in a newline.
    #[must_use]
    pub fn manifest_json(&self) -> String {
        // A manifest is maps of strings to strings, lists and plain enums: it always serialises.
        let mut json = serde_json::to_string_pretty(&self.manifest).unwrap_or_default();
        json.push('\n');
        json
    }

    /// The files read, by path in the machine's view, with their redacted contents.
    pub fn files(&self) -> impl Iterator<Item = (&str, &[u8])> {
        self.contents
            .iter()
            .map(|(path, bytes)| (path.as_str(), bytes.as_slice()))
    }

    /// The kernel release the recording was taken on.
    #[must_use]
    pub fn kernel(&self) -> Option<&str> {
        self.manifest.kernel.as_deref()
    }

    /// Whether the recording was taken inside a Flatpak sandbox.
    #[must_use]
    pub const fn is_flatpak(&self) -> bool {
        self.manifest.flatpak
    }

    pub(crate) fn read(&self, path: &str) -> Outcome<Vec<u8>> {
        if let Some(bytes) = self.contents.get(path) {
            return Ok(bytes.clone());
        }
        Err(self
            .manifest
            .failed_reads
            .get(path)
            .copied()
            .unwrap_or(Failure::NotRecorded))
    }

    pub(crate) fn read_dir(&self, path: &str) -> Outcome<Vec<String>> {
        if let Some(names) = self.manifest.listings.get(path) {
            return Ok(names.clone());
        }
        Err(self
            .manifest
            .failed_listings
            .get(path)
            .copied()
            .unwrap_or(Failure::NotRecorded))
    }

    pub(crate) fn read_link(&self, path: &str) -> Outcome<String> {
        if let Some(target) = self.manifest.links.get(path) {
            return Ok(target.clone());
        }
        Err(self
            .manifest
            .failed_links
            .get(path)
            .copied()
            .unwrap_or(Failure::NotRecorded))
    }

    /// What `path` is for resolving: a link with a target that is not UTF-8 is kept as a failed
    /// link with `NotText`.
    pub(crate) fn node(&self, path: &str) -> Node {
        if let Some(target) = self.manifest.links.get(path) {
            return Node::Link(target.clone());
        }
        match self.manifest.failed_links.get(path) {
            Some(Failure::NotText) => Node::BadTarget,
            Some(_) | None => Node::Other,
        }
    }

    pub(crate) fn exists(&self, path: &str) -> bool {
        self.manifest.exists.get(path).copied().unwrap_or(false)
    }
}

impl Manifest {
    fn check_paths(&self) -> Result<(), LoadRecordingError> {
        let paths = self
            .files
            .iter()
            .chain(self.failed_reads.keys())
            .chain(self.listings.keys())
            .chain(self.failed_listings.keys())
            .chain(self.links.keys())
            .chain(self.failed_links.keys())
            .chain(self.exists.keys());
        for path in paths {
            if !is_normal(path) {
                return Err(LoadRecordingError::Path { path: path.clone() });
            }
        }
        Ok(())
    }
}

/// Whether `path` is absolute with only plain components: no `.`, `..` or empty one.
fn is_normal(path: &str) -> bool {
    path == "/"
        || path.strip_prefix('/').is_some_and(|rest| {
            rest.split('/')
                .all(|component| !component.is_empty() && component != "." && component != "..")
        })
}

/// Where the contents of the file `path` (in the machine's view) are kept in the recording in
/// `dir`; `None` for a path that is not absolute and normal.
#[must_use]
pub fn tree_path(dir: &Path, path: &str) -> Option<PathBuf> {
    if path == "/" || !is_normal(path) {
        return None;
    }
    Some(dir.join(TREE).join(path.trim_start_matches('/')))
}

/// Records a machine: hands out a recording [`Root`], then turns what it observed into a
/// [`Recording`].
#[derive(Debug)]
pub struct Recorder {
    root: Root,
    kernel: Option<String>,
    /// Whether what it reads is redacted: not when it reads a recording, which was redacted when
    /// it was taken.
    redacts: bool,
}

/// What [`Recorder::finish`] gives: the redacted recording and the private values redaction
/// replaced, for the check that none is left.
#[derive(Debug)]
pub struct Capture {
    /// The redacted recording.
    pub recording: Recording,
    /// The original values that were replaced.
    pub private: PrivateValues,
}

impl Recorder {
    /// A recorder over the live directory `base`, `/` for the running machine.
    #[must_use]
    pub fn new(base: impl Into<PathBuf>) -> Self {
        Self::from_live(Live::new(base.into(), BTreeMap::new()))
    }

    /// A recorder over `base` whose operations on the given resolved paths give the given failures;
    /// see [`Root::live_with_failures`].
    #[cfg(feature = "test-util")]
    #[must_use]
    pub fn with_failures(base: impl Into<PathBuf>, failures: BTreeMap<String, Failure>) -> Self {
        Self::from_live(Live::new(base.into(), failures))
    }

    /// A recorder that reads through `root`: its live directory, or the recording it replays,
    /// which is taken as it is, already redacted.
    #[must_use]
    pub fn over(root: &Root) -> Self {
        Self::from_origin(root.origin())
    }

    fn from_live(live: Live) -> Self {
        Self::from_origin(Origin::Live(live))
    }

    fn from_origin(origin: Origin) -> Self {
        let redacts = matches!(origin, Origin::Live(_));
        let root = Root::recording(origin);
        let kernel = root
            .read_text(OSRELEASE, Bound::ATTRIBUTE)
            .ok()
            .map(|text| text.trim().to_owned());
        Self {
            root,
            kernel,
            redacts,
        }
    }

    /// The recording root. Its clones share the observations.
    #[must_use]
    pub const fn root(&self) -> &Root {
        &self.root
    }

    /// Redacts what the root observed into a recording. Only files a reader opened are in it. A
    /// recorder over a recording keeps its contents as they are: they were redacted when it was
    /// taken, and its private values are not known.
    #[must_use]
    pub fn finish(self) -> Capture {
        let (observations, flatpak) = self.root.take_observations().unwrap_or_default();
        let mut manifest = Manifest {
            format: FORMAT,
            kernel: self.kernel,
            flatpak,
            exists: observations.exists,
            ..Manifest::default()
        };
        let mut redactor = Redactor::new();
        let mut contents = BTreeMap::new();
        for (path, outcome) in observations.reads {
            match outcome {
                Ok(bytes) => {
                    let redacted = if self.redacts {
                        redactor.redact(&path, &bytes)
                    } else {
                        bytes
                    };
                    manifest.files.insert(path.clone());
                    contents.insert(path, redacted);
                }
                Err(failure) => {
                    manifest.failed_reads.insert(path, failure);
                }
            }
        }
        for (path, outcome) in observations.listings {
            match outcome {
                Ok(names) => {
                    manifest.listings.insert(path, names);
                }
                Err(failure) => {
                    manifest.failed_listings.insert(path, failure);
                }
            }
        }
        for (path, node) in observations.nodes {
            match node {
                Node::Link(target) => {
                    manifest.links.insert(path, target);
                }
                Node::BadTarget => {
                    manifest.failed_links.insert(path, Failure::NotText);
                }
                Node::Other => {}
            }
        }
        for (path, outcome) in observations.read_links {
            match outcome {
                Ok(target) => {
                    manifest.links.insert(path, target);
                }
                Err(failure) => {
                    manifest.failed_links.insert(path, failure);
                }
            }
        }
        let mut recording = Recording { manifest, contents };
        if self.redacts {
            recording.replace_macs(&mut redactor);
        }
        Capture {
            recording,
            private: redactor.into_private(),
        }
    }
}

impl Recording {
    /// Replaces every MAC address in the paths, the listings, the links and the text files with
    /// the redactor's placeholder, the same everywhere, so that the recording replays as it read.
    fn replace_macs(&mut self, redactor: &mut Redactor) {
        let mut path = |text: String| redactor.replace_macs(&text).unwrap_or(text);
        let manifest = &mut self.manifest;
        manifest.files = mem::take(&mut manifest.files)
            .into_iter()
            .map(&mut path)
            .collect();
        manifest.failed_reads = rekey(mem::take(&mut manifest.failed_reads), &mut path);
        manifest.listings = mem::take(&mut manifest.listings)
            .into_iter()
            .map(|(dir, names)| (path(dir), names.into_iter().map(&mut path).collect()))
            .collect();
        manifest.failed_listings = rekey(mem::take(&mut manifest.failed_listings), &mut path);
        manifest.links = mem::take(&mut manifest.links)
            .into_iter()
            .map(|(link, target)| (path(link), path(target)))
            .collect();
        manifest.failed_links = rekey(mem::take(&mut manifest.failed_links), &mut path);
        manifest.exists = rekey(mem::take(&mut manifest.exists), &mut path);
        self.contents = mem::take(&mut self.contents)
            .into_iter()
            .map(|(file, bytes)| {
                let bytes = match String::from_utf8(bytes) {
                    Ok(text) => path(text).into_bytes(),
                    Err(error) => error.into_bytes(),
                };
                (path(file), bytes)
            })
            .collect();
    }
}

/// `map` with each key passed through `key`.
fn rekey<V>(
    map: BTreeMap<String, V>,
    key: &mut impl FnMut(String) -> String,
) -> BTreeMap<String, V> {
    map.into_iter()
        .map(|(name, value)| (key(name), value))
        .collect()
}
