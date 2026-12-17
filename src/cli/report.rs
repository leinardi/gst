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

//! `cautes report [-o FILE] [--runs]`: the support report (`crate::report`), saved as
//! `cautes-report-<date>.tar.gz` in the current directory (in the Flatpak, the application's data
//! directory: [`default_directory`]) or as FILE.

use std::{fs, path::PathBuf};

use machine::{Root, capture::CheckError};

use super::Command;
use crate::{
    log,
    paths::{self, Paths},
    report::{self, ReportError, Request},
    words::{cli as cli_words, report as words},
};

/// The options of `cautes report`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Options {
    output: Option<PathBuf>,
    runs: bool,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut options = Options::default();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--runs" => options.runs = true,
            "-o" | "--output" => {
                let file = args
                    .next()
                    .filter(|file| !file.is_empty())
                    .ok_or_else(|| cli_words::takes_file(arg))?;
                options.output = Some(PathBuf::from(file));
            }
            other => match other.strip_prefix("--output=") {
                Some(file) if !file.is_empty() => options.output = Some(PathBuf::from(file)),
                Some(_) => return Err(cli_words::takes_file("--output")),
                None => return Err(cli_words::unknown_argument(other)),
            },
        }
    }
    Ok(options)
}

/// The message of a report that was not made.
pub(crate) fn refusal(error: &ReportError) -> String {
    match error {
        ReportError::Capture(CheckError::Findings(_)) => words::capture_refused(),
        ReportError::Capture(CheckError::NotWritten | CheckError::Replay | CheckError::Json(_)) => {
            words::capture_failed()
        }
        ReportError::PrivateValue(file) => words::private_value(file),
        ReportError::TooLarge(_) => words::report_too_large(),
        ReportError::Io(error) => words::not_written(".tar.gz", &error.to_string()),
    }
}

/// Where a report goes without `-o`: the current directory, or in the Flatpak the
/// application's data directory (`~/.var/app/<id>/data`), which the host sees at the same path.
/// The sandbox has no other place of the host to write to, and a file written into its own
/// directories would be gone once the command ends.
fn default_directory() -> PathBuf {
    if Root::live("/").is_flatpak() {
        gtk::glib::user_data_dir()
    } else {
        PathBuf::new()
    }
}

/// Runs `cautes report` with `args`; its exit status.
pub(crate) fn run(args: &[String]) -> u8 {
    let options = match parse(args) {
        Ok(options) => options,
        Err(message) => return super::usage_error(Command::Report, &message),
    };
    let paths = Paths::resolve(paths::profile());
    let request = Request {
        root: Root::live("/"),
        libexec: paths.libexec.clone(),
        runs: options.runs.then(|| paths.runs.clone()),
        host_name: report::host_name(),
        home: Some(gtk::glib::home_dir()),
        now: crate::time::now_local(),
        ring: log::ring(),
    };
    let report = match report::build(&request) {
        Ok(report) => report,
        Err(error) => return super::error(Command::Report, &refusal(&error)),
    };
    let path = options
        .output
        .unwrap_or_else(|| default_directory().join(&report.name));
    let shown = path.display().to_string();
    if let Err(error) = fs::write(&path, &report.bytes) {
        return super::error(
            Command::Report,
            &words::not_written(&shown, &error.to_string()),
        );
    }
    super::print(&words::saved_to(&shown))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| (*arg).to_owned()).collect()
    }

    #[test]
    fn the_options_and_their_refusals() {
        assert_eq!(parse(&[]), Ok(Options::default()));
        assert_eq!(
            parse(&strings(&["-o", "r.tar.gz", "--runs"])),
            Ok(Options {
                output: Some(PathBuf::from("r.tar.gz")),
                runs: true
            })
        );
        assert_eq!(
            parse(&strings(&["--output=r.tar.gz"])),
            Ok(Options {
                output: Some(PathBuf::from("r.tar.gz")),
                runs: false
            })
        );
        assert!(parse(&strings(&["-o"])).is_err());
        assert!(parse(&strings(&["--json"])).is_err());
    }
}
