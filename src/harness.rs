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

//! The development harness: commands run from the command line before GTK starts, in the Devel
//! profile only (`gst harness <command>`). Its output is for developers and scripts, not
//! translated.

use std::io::{self, Write};

use gtk::glib;
use machine::{Root, Snapshot};

/// The first argument that selects the harness.
pub const ARGUMENT: &str = "harness";

const USAGE: &str = "usage: gst harness machine";

/// The harness arguments in the command line `args` (program name first): those after
/// `harness`, when it is the first argument of a development build.
pub fn arguments(args: &[String], devel: bool) -> Option<&[String]> {
    let (first, rest) = args.get(1..)?.split_first()?;
    (devel && first == ARGUMENT).then_some(rest)
}

/// Runs the harness command in `args` (the arguments after `harness`).
pub fn run(args: &[String]) -> glib::ExitCode {
    let result = match args {
        [command] if command == "machine" => print_machine(),
        _ => Err(USAGE.to_owned()),
    };
    match result {
        Ok(()) => glib::ExitCode::SUCCESS,
        Err(message) => {
            tracing::error!("{message}");
            glib::ExitCode::FAILURE
        }
    }
}

/// Prints the snapshot of this machine as JSON, the schema of `capture --snapshot`.
fn print_machine() -> Result<(), String> {
    let snapshot = Snapshot::read(&Root::live("/"));
    let mut stdout = io::stdout().lock();
    serde_json::to_writer_pretty(&mut stdout, &snapshot)
        .map_err(|err| format!("Unable to write the snapshot: {err}"))?;
    writeln!(stdout)
        .and_then(|()| stdout.flush())
        .map_err(|err| format!("Unable to write the snapshot: {err}"))
}
#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| (*arg).to_owned()).collect()
    }

    #[test]
    fn only_a_development_build_takes_the_harness() {
        let args = strings(&["gst", "harness", "machine"]);
        assert_eq!(arguments(&args, true), Some(&args[2..]));
        assert_eq!(arguments(&args, false), None);
        assert_eq!(arguments(&strings(&["gst", "machine"]), true), None);
        assert_eq!(arguments(&strings(&["gst"]), true), None);
    }

    #[test]
    fn an_unknown_command_is_a_usage_error() {
        assert_eq!(run(&strings(&["nope"])), glib::ExitCode::FAILURE);
        assert_eq!(run(&[]), glib::ExitCode::FAILURE);
        assert_eq!(
            run(&strings(&["machine", "extra"])),
            glib::ExitCode::FAILURE
        );
    }
}
