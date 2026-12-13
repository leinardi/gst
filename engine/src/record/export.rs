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

//! The JSON export of a run (ui.md rule 50, docs/architecture.md, "The export"): the run record in
//! one file, with its private values only as far as the user's switches allow.

use std::path::Path;

use serde_json::{Map, Value, json};

use super::{
    FORMAT, JOURNAL, LoadError, MAX_FILE, PRIVATE, RESULT, RUN, SAMPLES,
    read::{MAX_READ, read_capped},
};

/// Which private values a shared result carries: both are off unless the user turns them on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Privacy {
    /// The memory modules' serial numbers.
    pub serial_numbers: bool,
    /// The host name.
    pub host_name: bool,
}

/// The record in `directory` as one JSON document: `{"format": 1, "run": …, "result": …|null,
/// "journal": [ … ], "samples": "…", "private": { … }}`. The journal's lines are kept up to the
/// first that does not parse, the journal and the samples up to [`MAX_READ`] each; `private`
/// holds the host name and the modules' serial numbers only as `privacy` allows. Blocks on file
/// I/O.
///
/// # Errors
///
/// `run.json` or another file of the record cannot be read, or `run.json` does not parse.
pub fn export(directory: &Path, privacy: Privacy) -> Result<Vec<u8>, LoadError> {
    let run_path = directory.join(RUN);
    let run_bytes = read_capped(directory, RUN, MAX_FILE)?.ok_or_else(|| LoadError::Io {
        path: run_path.clone(),
        source: std::io::Error::from(std::io::ErrorKind::NotFound),
    })?;
    let run: Value = serde_json::from_slice(&run_bytes).map_err(|source| LoadError::Run {
        path: run_path,
        source,
    })?;
    let result = read_capped(directory, RESULT, MAX_FILE)?
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .unwrap_or(Value::Null);
    let journal: Vec<Value> = read_capped(directory, JOURNAL, MAX_READ)?
        .unwrap_or_default()
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .map_while(|line| serde_json::from_slice(line).ok())
        .collect();
    let samples = read_capped(directory, SAMPLES, MAX_READ)?.unwrap_or_default();
    let samples = String::from_utf8_lossy(&samples).into_owned();
    let mut private = Map::new();
    if let Some(kept) = read_capped(directory, PRIVATE, MAX_FILE)?
        .and_then(|bytes| serde_json::from_slice::<super::RunPrivate>(&bytes).ok())
    {
        if privacy.host_name
            && let Some(host) = kept.host_name
        {
            private.insert("host_name".to_owned(), Value::String(host));
        }
        if privacy.serial_numbers && !kept.modules.is_empty() {
            let modules = kept
                .modules
                .iter()
                .map(|module| json!({"slot": module.slot, "serial": module.serial}))
                .collect();
            private.insert("modules".to_owned(), Value::Array(modules));
        }
    }
    let document = json!({
        "format": FORMAT,
        "run": run,
        "result": result,
        "journal": journal,
        "samples": samples,
        "private": private,
    });
    serde_json::to_vec_pretty(&document).map_err(|source| LoadError::Run {
        path: directory.join(RUN),
        source,
    })
}
