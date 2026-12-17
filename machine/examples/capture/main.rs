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

//! `capture`: records this machine for the tests of the `machine` crate.
//!
//! - `capture <out-dir>` reads a snapshot through a recording root on `/` and publishes the
//!   redacted tree, `recording.json` and `snapshot.json` as `<out-dir>`, which must not exist.
//! - `capture --snapshot` prints the snapshot as JSON, without recording: the same schema as
//!   `cautes harness machine`, on a host without GTK.
//! - `capture --compare <host-before> <sandbox> <host-after>` compares three snapshot files
//!   (`machine::compare::triple`), prints the comparison as JSON and exits with its status: 0
//!   equal, 1 difference, 2 state change, 4 suspect.
//! - `capture --recurring <comparison>...` prints, as JSON, the suspects found in at least two of
//!   the comparison files (`machine::compare::recurring`), and exits with 1 when there is one.
//! - `capture --scan <dir>` names every file below `<dir>`, a support report unpacked, that holds
//!   one of this machine's private values (never the value), and exits with 1 when there is one.
//!
//! Any failure (a usage error, a file that cannot be read or parsed) exits with 5.
//!
//! It needs no GTK, so a static build (`make machine-capture`) runs on any x86-64 Linux.

mod publish;
mod scan;
mod write;

use std::{
    env, fs,
    io::{self, Write},
    path::Path,
    process::ExitCode,
};

use machine::{
    Root, Snapshot,
    compare::{self, Comparison},
};
use serde::de::DeserializeOwned;

/// The exit status of a failure (a usage error, a file that cannot be read or parsed): one no
/// comparison outcome uses, so a broken input is never taken for a difference.
const FAILED: u8 = 5;

const USAGE: &str = "usage: capture <out-dir> | capture --snapshot | \
                     capture --compare <host-before> <sandbox> <host-after> | \
                     capture --recurring <comparison>... | capture --scan <dir>";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--snapshot"] => print_snapshot(),
        ["--scan", dir] => scan_report(Path::new(dir)),
        ["--compare", before, sandbox, after] => compare_triple([before, sandbox, after]),
        ["--recurring", ref comparisons @ ..] if !comparisons.is_empty() => {
            find_recurring(comparisons)
        }
        [out_dir] if !out_dir.starts_with('-') => {
            publish::capture(Path::new("/"), Path::new(out_dir), Snapshot::read)
                .map(|()| 0)
                .map_err(|err| err.to_string())
        }
        _ => Err(USAGE.to_owned()),
    };
    match result {
        Ok(status) => ExitCode::from(status),
        Err(message) => {
            // Nothing more can be reported if standard error is gone.
            let _ = writeln!(io::stderr().lock(), "capture: {}", message.trim_end());
            ExitCode::from(FAILED)
        }
    }
}

fn print_snapshot() -> Result<u8, String> {
    let json =
        publish::to_json(&Snapshot::read(&Root::live("/"))).map_err(|err| err.to_string())?;
    print(&json).map(|()| 0)
}

fn compare_triple(paths: [&str; 3]) -> Result<u8, String> {
    let [before, sandbox, after] =
        [paths[0], paths[1], paths[2]].map(read_json::<serde_json::Value>);
    let comparison = compare::triple(&before?, &sandbox?, &after?);
    print(&to_json(&comparison)?)?;
    Ok(comparison.outcome.exit_status())
}

fn find_recurring(paths: &[&str]) -> Result<u8, String> {
    let comparisons = paths
        .iter()
        .map(|path| read_json::<Comparison>(path))
        .collect::<Result<Vec<_>, _>>()?;
    let recurring = compare::recurring(&comparisons);
    print(&to_json(&recurring)?)?;
    Ok(u8::from(!recurring.is_empty()))
}

fn read_json<T: DeserializeOwned>(path: &str) -> Result<T, String> {
    let text = fs::read_to_string(path).map_err(|err| format!("{path}: {err}"))?;
    serde_json::from_str(&text).map_err(|err| format!("{path}: {err}"))
}

fn to_json(value: &impl serde::Serialize) -> Result<String, String> {
    serde_json::to_string_pretty(value)
        .map(|json| json + "\n")
        .map_err(|err| err.to_string())
}

fn print(text: &str) -> Result<(), String> {
    io::stdout()
        .lock()
        .write_all(text.as_bytes())
        .map_err(|err| err.to_string())
}

/// Prints the files below `dir` that hold a private value of this machine; 1 when there is one.
fn scan_report(dir: &Path) -> Result<u8, String> {
    let hits = scan::scan(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    let mut out = io::stdout().lock();
    for hit in &hits {
        writeln!(out, "{hit}: holds a private value of this machine")
            .map_err(|err| err.to_string())?;
    }
    if hits.is_empty() {
        writeln!(
            out,
            "no private value of this machine below {}",
            dir.display()
        )
        .map_err(|err| err.to_string())?;
    }
    Ok(u8::from(!hits.is_empty()))
}
