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
//!   `gst harness machine`, on a host without GTK.
//!
//! It needs no GTK, so a static build (`make machine-capture`) runs on any x86-64 Linux.

mod publish;
mod write;

use std::{
    env,
    io::{self, Write},
    path::Path,
    process::ExitCode,
};

use machine::{Root, Snapshot};

const USAGE: &str = "usage: capture <out-dir> | capture --snapshot";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--snapshot"] => print_snapshot(),
        [out_dir] if !out_dir.starts_with('-') => {
            publish::capture(Path::new("/"), Path::new(out_dir), Snapshot::read)
                .map_err(|err| err.to_string())
        }
        _ => Err(USAGE.to_owned()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            // Nothing more can be reported if standard error is gone.
            let _ = writeln!(io::stderr().lock(), "capture: {}", message.trim_end());
            ExitCode::FAILURE
        }
    }
}

fn print_snapshot() -> Result<(), String> {
    let json =
        publish::to_json(&Snapshot::read(&Root::live("/"))).map_err(|err| err.to_string())?;
    io::stdout()
        .lock()
        .write_all(json.as_bytes())
        .map_err(|err| err.to_string())
}
