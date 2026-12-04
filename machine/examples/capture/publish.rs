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

//! A capture, published only once it is known to be clean.
//!
//! The machine is read through a recording root, the observations are redacted, and the recording
//! and the snapshot of its replay are written into a staging directory beside the output. The staging
//! is then loaded back and checked: no private value, no identifier of a suspect shape
//! ([`machine::validate`]), the same recording as in memory, and a replay that gives its
//! `snapshot.json`. Only then is it renamed to the output; on any failure it is removed.

use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
};

use machine::{
    Bound, Root,
    recording::{LoadRecordingError, Recorder, Recording},
    validate::{self, Finding},
};
use serde::Serialize;

use crate::write::write_recording;

/// The snapshot of a recording, beside its manifest.
pub const SNAPSHOT: &str = "snapshot.json";

/// Why nothing was published.
#[derive(Debug)]
pub enum CaptureError {
    /// The output directory exists already.
    Exists(PathBuf),
    /// A staging directory of an earlier capture is still there.
    StagingExists(PathBuf),
    /// The output has no parent directory or no name.
    InvalidOutput(PathBuf),
    /// Writing or renaming failed.
    Io {
        /// What was written.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The snapshot does not serialise.
    Json(serde_json::Error),
    /// The staging could not be loaded back.
    Load(LoadRecordingError),
    /// The staging holds what must not be published.
    Findings(Vec<Finding>),
    /// The staging loaded back is not the recording that was written.
    NotWritten,
    /// The replay of the staging does not give its snapshot.
    Replay,
}

impl fmt::Display for CaptureError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exists(path) => write!(formatter, "{} exists already", path.display()),
            Self::StagingExists(path) => write!(
                formatter,
                "the staging directory {} of an earlier capture exists; remove it",
                path.display()
            ),
            Self::InvalidOutput(path) => write!(formatter, "invalid output {}", path.display()),
            Self::Io { path, source } => write!(formatter, "{}: {source}", path.display()),
            Self::Json(source) => write!(formatter, "cannot serialise the snapshot: {source}"),
            Self::Load(source) => write!(formatter, "cannot load the staging back: {source}"),
            Self::Findings(findings) => {
                writeln!(formatter, "the capture holds what must not be published:")?;
                for finding in findings {
                    writeln!(formatter, "  {finding}")?;
                }
                Ok(())
            }
            Self::NotWritten => formatter.write_str("the staging is not the recording written"),
            Self::Replay => formatter.write_str("the staging does not replay to its snapshot"),
        }
    }
}

/// Removes the staging directory when dropped, unless it was published.
struct Staging {
    path: PathBuf,
    published: bool,
}

impl Drop for Staging {
    fn drop(&mut self) {
        if !self.published {
            // Best effort: the error that ended the capture is the one reported.
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

fn io_error(path: &Path) -> impl FnOnce(io::Error) -> CaptureError + '_ {
    |source| CaptureError::Io {
        path: path.to_owned(),
        source,
    }
}

/// Records the directory `source` (`/` for this machine) with `read`, and publishes the
/// recording and its snapshot as `out_dir`, which must not exist.
///
/// # Errors
///
/// A [`CaptureError`]; then neither `out_dir` nor its staging directory exists.
pub fn capture<S: Serialize>(
    source: &Path,
    out_dir: &Path,
    read: impl Fn(&Root) -> S,
) -> Result<(), CaptureError> {
    if fs::symlink_metadata(out_dir).is_ok() {
        return Err(CaptureError::Exists(out_dir.to_owned()));
    }
    let (Some(parent), Some(name)) = (out_dir.parent(), out_dir.file_name()) else {
        return Err(CaptureError::InvalidOutput(out_dir.to_owned()));
    };
    let staging_path = parent.join(format!(".{}.staging", name.to_string_lossy()));
    if fs::symlink_metadata(&staging_path).is_ok() {
        return Err(CaptureError::StagingExists(staging_path));
    }

    let recorder = Recorder::new(source);
    read(recorder.root());
    let mut capture = recorder.finish();
    // The host name is private wherever it appears, read or not.
    if let Ok(host_name) =
        Root::live(source).read_text("/proc/sys/kernel/hostname", Bound::ATTRIBUTE)
    {
        capture.private.add_text(host_name);
    }
    let snapshot = to_json(&read(&capture.recording.clone().into_root()))?;

    fs::create_dir(&staging_path).map_err(io_error(&staging_path))?;
    let mut staging = Staging {
        path: staging_path,
        published: false,
    };
    write_recording(&capture.recording, &staging.path).map_err(io_error(&staging.path))?;
    let snapshot_path = staging.path.join(SNAPSHOT);
    fs::write(&snapshot_path, &snapshot).map_err(io_error(&snapshot_path))?;

    let loaded = Recording::load(&staging.path).map_err(CaptureError::Load)?;
    let findings = validate::check(&loaded, &snapshot, &capture.private);
    if !findings.is_empty() {
        return Err(CaptureError::Findings(findings));
    }
    if loaded != capture.recording {
        return Err(CaptureError::NotWritten);
    }
    let replayed = to_json(&read(&loaded.into_root()))?;
    if replayed != snapshot {
        return Err(CaptureError::Replay);
    }
    fs::rename(&staging.path, out_dir).map_err(io_error(out_dir))?;
    staging.published = true;
    Ok(())
}

/// `value` as pretty JSON with a final newline.
///
/// # Errors
///
/// [`CaptureError::Json`] if it does not serialise.
pub fn to_json(value: &impl Serialize) -> Result<String, CaptureError> {
    let mut json = serde_json::to_string_pretty(value).map_err(CaptureError::Json)?;
    json.push('\n');
    Ok(json)
}
