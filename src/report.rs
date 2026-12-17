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

//! The support report (docs/architecture.md, "The support report"): one `.tar.gz` that helps
//! diagnose a problem, built off the main thread from structured data only, and saved only once
//! every file of it was scanned for every private value Cautes knows.
//!
//! - `README.txt`: the summary ([`summary`]), what each file is, what was removed (counts per
//!   kind, never the values) and the rules below.
//! - `hardware.txt`: the Hardware view's text, without serial numbers or sensor names.
//! - `hardware.json`: `{"format": 1, "snapshot": …}`, its sensor identities replaced.
//! - `recording/`: the capture of [`machine::capture`], redacted and checked.
//! - `log.txt`: the diagnostics of the log's ring, sensor identities replaced, the home directory
//!   written as `~`.
//! - `runs/run-<n>/run.json` and `samples.csv`, when the user chooses: the last [`RUNS`] runs,
//!   each a [`extract::RunExtract`], never with its `private.json`.
//!
//! Sensor identities are replaced the same way in every file ([`remap::Remap`]); a title the user
//! wrote becomes "Sequence `<n>`". The archive is at most [`MAX_SIZE`].

mod archive;
pub(crate) mod extract;
mod remap;
pub(crate) mod summary;
#[cfg(test)]
mod tests;

use std::{
    collections::BTreeMap,
    fmt::{self, Write as _},
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use engine::{
    inventory::Inventory,
    record::{self, Standing},
};
use jiff::ZonedDateTime as Zoned;
use machine::{
    Bound, Root, Snapshot,
    capture::{self, CheckError},
    recording::{self, Recording},
    redact::PrivateValues,
    validate,
};

use self::{
    extract::{Extracted, Placeholders},
    remap::Remap,
};
use crate::{
    cli::hardware,
    hardware_view_model::{Installed, Serials},
    log::{self, Ring},
    sensor_settings::SensorSettings,
    words::format::TemperatureUnit,
};

/// How many runs a report includes when the user chooses: the last ones.
pub(crate) const RUNS: usize = 5;

/// The largest archive a report saves: GitHub takes attachments up to 25 MB.
pub(crate) const MAX_SIZE: usize = 20 << 20;

/// The directory of the recording in the archive.
const RECORDING: &str = "recording";

/// What a report is made of.
#[derive(Debug)]
pub(crate) struct Request {
    /// The machine: `/`, or the demo machine's recording replayed.
    pub(crate) root: Root,
    /// Where the engines are installed.
    pub(crate) libexec: PathBuf,
    /// The run records, when the user includes the last runs.
    pub(crate) runs: Option<PathBuf>,
    /// The machine's host name, a private value wherever it would appear.
    pub(crate) host_name: Option<String>,
    /// The home directory, written as `~` in the log.
    pub(crate) home: Option<PathBuf>,
    /// When the report is made, in the local zone.
    pub(crate) now: Zoned,
    /// The diagnostics.
    pub(crate) ring: Arc<Ring>,
}

/// A report, ready to save.
#[derive(Debug)]
pub(crate) struct Report {
    /// Its suggested file name: `cautes-report-<date>.tar.gz`.
    pub(crate) name: String,
    /// The archive.
    pub(crate) bytes: Vec<u8>,
}

/// Why a report was not made.
#[derive(Debug)]
pub(crate) enum ReportError {
    /// The capture or the hardware's snapshot holds what must not be published.
    Capture(CheckError),
    /// A file of the report holds a private value: this file (in the archive).
    PrivateValue(String),
    /// The archive is larger than [`MAX_SIZE`]: this many bytes.
    TooLarge(usize),
    /// The archive could not be written.
    Io(io::Error),
}

impl fmt::Display for ReportError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Capture(error) => write!(formatter, "the capture is refused: {error}"),
            Self::PrivateValue(file) => write!(formatter, "{file} holds a private value"),
            Self::TooLarge(bytes) => {
                write!(formatter, "the report is {bytes} bytes, over {MAX_SIZE}")
            }
            Self::Io(error) => write!(formatter, "the archive could not be written: {error}"),
        }
    }
}

impl std::error::Error for ReportError {}

/// `cautes-report-<date>.tar.gz`, with the local date of `now`.
pub(crate) fn file_name(now: &Zoned) -> String {
    format!("cautes-report-{}.tar.gz", now.strftime("%Y-%m-%d"))
}

/// The host name of this machine, if it can be read.
pub(crate) fn host_name() -> Option<String> {
    Root::live("/")
        .read_text("/proc/sys/kernel/hostname", Bound::ATTRIBUTE)
        .ok()
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

/// Whether `host` tells anything of the machine: not a default every installation of a
/// distribution has (`localhost`, or the distribution's `ID` from `os_release`, such as
/// Fedora's `fedora`), which the report names anyway.
fn identifies(host: &str, os_release: Option<&str>) -> bool {
    let host = host.trim();
    let distribution = os_release
        .into_iter()
        .flat_map(str::lines)
        .find_map(|line| {
            line.strip_prefix("ID=")
                .map(|id| id.trim().trim_matches('"').to_owned())
        });
    !(host.is_empty()
        || host == "localhost"
        || host.starts_with("localhost.")
        || distribution.is_some_and(|id| id == host))
}

/// What was removed, counted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Removed {
    module_serials: usize,
    other_values: usize,
    titles: u32,
    devices: usize,
    outputs: usize,
    private_files: usize,
    snapshots: usize,
}

/// The files of the recording in the archive: its manifest and its tree.
fn recording_files(recording: &Recording) -> Vec<(String, Vec<u8>)> {
    let mut files = vec![(
        format!("{RECORDING}/{}", recording::MANIFEST),
        recording.manifest_json().into_bytes(),
    )];
    for (path, contents) in recording.files() {
        files.push((
            format!("{RECORDING}/{}{path}", recording::TREE),
            contents.to_vec(),
        ));
    }
    files
}

/// The recording as the archive holds it, read back from `files`.
fn read_back(files: &[(String, Vec<u8>)]) -> Result<Recording, CheckError> {
    let by_path: BTreeMap<&str, &[u8]> = files
        .iter()
        .map(|(path, contents)| (path.as_str(), contents.as_slice()))
        .collect();
    let manifest = by_path
        .get(format!("{RECORDING}/{}", recording::MANIFEST).as_str())
        .copied()
        .unwrap_or_default();
    Recording::read_from(Path::new(RECORDING), manifest, |file| {
        by_path
            .get(file.to_string_lossy().as_ref())
            .map(|contents| contents.to_vec())
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
    })
    .map_err(|_| CheckError::NotWritten)
}

/// The files the README lists, one line each, continuation lines indented.
const CONTENTS: &[&str] = &[
    "README.txt: this file.",
    "hardware.txt: the Hardware view as text, without serial numbers or sensor names.",
    "hardware.json: the machine's description (format 1), sensor identities replaced.",
    "recording/: the files Cautes read to describe the machine, and those of a fixed list of",
    "  read-only places (every hwmon device, /proc/modules, the devices behind the sensors and",
    "  the SPD, /sys/class/power_supply, /sys/class/thermal), redacted. recording.json lists",
    "  what was read and what could not be.",
    "log.txt: Cautes's diagnostic events of this session: names, counts, durations, versions",
    "  and kinds, never a path, a title or a message.",
];

/// The rules the README states, continuation lines indented.
const RULES: &[&str] = &[
    "1. Only structured data goes in: numbers, enums, versions and times. A run is written",
    "   field by field, never its record as it is.",
    "2. Titles of your own sequences are replaced by placeholders; sensor names are left out.",
    "3. Sensor identities are replaced the same way in every file: the driver stays, the",
    "   device and the channel become device-<n> and temp1-style names by first appearance.",
    "   The mapping is not included.",
    "4. The recording is redacted (serial numbers, the UUID, the host name) and checked for",
    "   identifiers of a suspect shape before it is included.",
    "5. Every file was scanned for every private value Cautes knows (those of the machine, its",
    "   host name and those kept with each run included) before saving: one found anywhere",
    "   refuses the report.",
];

/// The README: the summary, the files, what was removed and the rules.
fn readme(summary: &str, now: &Zoned, runs: usize, removed: Removed) -> String {
    let mut text = String::from("Cautes support report\n\n");
    text.push_str(summary);
    let _infallible = writeln!(text, "Made: {}", now.strftime("%Y-%m-%d %H:%M %:z"));
    text.push_str("\nThis archive helps diagnose a problem with Cautes. It holds:\n\n");
    for line in CONTENTS {
        let bullet = if line.starts_with(' ') { "" } else { "- " };
        let _infallible = writeln!(text, "{bullet}{line}");
    }
    if runs > 0 {
        let _infallible = writeln!(
            text,
            "- runs/run-<n>/run.json and samples.csv: the last {runs} run(s), newest first: their"
        );
        text.push_str(
            "  setup, verdict, errors, events and sensor values, never an engine's output.\n",
        );
    }
    let removed_lines = [
        ("Serial numbers of memory modules", removed.module_serials),
        (
            "Other private values of the machine (serial numbers of drives, the board and power\n  supplies, the UUID, the host name)",
            removed.other_values,
        ),
        (
            "Titles you wrote, replaced by \"Sequence 1\", \"Sequence 2\"…",
            usize::try_from(removed.titles).unwrap_or(usize::MAX),
        ),
        (
            "Sensor devices whose identity was replaced (device-1, device-2…)",
            removed.devices,
        ),
        (
            "Engine output kept with an error, left out",
            removed.outputs,
        ),
        (
            "Private files of runs (private.json: host name, serial numbers), left out",
            removed.private_files,
        ),
        (
            "Snapshots of runs left out, as they did not pass the check",
            removed.snapshots,
        ),
    ];
    text.push_str("\nRemoved:\n\n");
    for (what, count) in removed_lines {
        let _infallible = writeln!(text, "- {what}: {count}");
    }
    text.push_str("\nThe rules:\n\n");
    for line in RULES {
        let _infallible = writeln!(text, "{line}");
    }
    text
}

/// Makes the report of `request`. It blocks on file I/O and reads the machine: run it off the
/// main thread.
///
/// # Errors
///
/// A [`ReportError`]: the capture did not pass its checks, a file holds a private value, the
/// archive is too large or could not be written.
pub(crate) fn build(request: &Request) -> Result<Report, ReportError> {
    let summary = summary::text(&summary::Facts::read(&request.root, &request.libexec));
    let mut capture = capture::record(&request.root, Snapshot::read);
    let os_release = request
        .root
        .read_text(request.root.os_release_path(), Bound::UDEV_DATA)
        .ok();
    // The redactor took the host name for a private value. One left at a default every
    // installation has tells nothing, and the report names the distribution anyway: kept as a
    // private value, it would refuse every report of such a machine.
    for file in ["/proc/sys/kernel/hostname", "/etc/hostname"] {
        if let Ok(host) = request.root.read_text(file, Bound::ATTRIBUTE)
            && !identifies(&host, os_release.as_deref())
        {
            capture.private.remove_text(&host);
        }
    }
    let snapshot = Snapshot::read(&capture.recording.clone().into_root());
    let snapshot_json = capture::to_json(&snapshot)
        .map_err(|error| ReportError::Capture(CheckError::Json(error)))?;
    let recorded = recording_files(&capture.recording);
    let written = read_back(&recorded).map_err(ReportError::Capture)?;
    capture::check(written, &capture, &snapshot_json, Snapshot::read).map_err(|error| {
        log_refusal(&error);
        ReportError::Capture(error)
    })?;

    let mut private = capture.private.clone();
    if let Some(host) = &request.host_name
        && identifies(host, os_release.as_deref())
    {
        private.add_text(host.clone());
    }
    let mut removed = Removed {
        module_serials: capture.private.serial_count(),
        other_values: private.text_count(),
        ..Removed::default()
    };

    let mut remap = Remap::default();
    let mut hardware_snapshot = snapshot.clone();
    remap.snapshot(&mut hardware_snapshot);
    let hardware_json = capture::to_json(&hardware::json(&hardware_snapshot))
        .map_err(|error| ReportError::Capture(CheckError::Json(error)))?;
    let findings = validate::check_snapshot(&hardware_json, &private);
    if !findings.is_empty() {
        let error = CheckError::Findings(findings);
        log_refusal(&error);
        return Err(ReportError::Capture(error));
    }
    let inventory = Inventory::probe(&request.libexec);
    let hardware_text = hardware::text(
        &snapshot,
        &SensorSettings::default(),
        TemperatureUnit::Celsius,
        Serials::Hidden,
        Installed::of(&inventory),
    );

    let mut files: Vec<(String, Vec<u8>)> = vec![
        ("hardware.txt".to_owned(), hardware_text.into_bytes()),
        ("hardware.json".to_owned(), hardware_json.into_bytes()),
    ];
    files.extend(recorded);

    let runs = add_runs(
        request,
        &inventory,
        &mut remap,
        &mut private,
        &mut removed,
        &mut files,
    )?;

    files.push((
        "log.txt".to_owned(),
        log_text(request, &mut remap).into_bytes(),
    ));
    removed.devices = remap.devices();
    files.insert(
        0,
        (
            "README.txt".to_owned(),
            readme(&summary, &request.now, runs, removed).into_bytes(),
        ),
    );

    scan(&files, &private)?;
    let name = file_name(&request.now);
    let top = name.trim_end_matches(".tar.gz");
    let mtime = u64::try_from(request.now.timestamp().as_second()).unwrap_or_default();
    let bytes = archive::tar_gz(top, &files, mtime).map_err(ReportError::Io)?;
    if bytes.len() > MAX_SIZE {
        return Err(ReportError::TooLarge(bytes.len()));
    }
    Ok(Report { name, bytes })
}

/// Adds the last [`RUNS`] runs of `request`, when it asks for them, to `files` as extracts,
/// and their private values to `private`; returns how many runs it added.
fn add_runs(
    request: &Request,
    inventory: &Inventory,
    remap: &mut Remap,
    private: &mut PrivateValues,
    removed: &mut Removed,
    files: &mut Vec<(String, Vec<u8>)>,
) -> Result<usize, ReportError> {
    let mut placeholders = Placeholders::default();
    let Some(dir) = &request.runs else {
        return Ok(0);
    };
    let mut runs = 0;
    let entries = record::list(dir)
        .into_iter()
        .filter(|entry| entry.summary.standing != Standing::Live)
        .take(RUNS);
    for entry in entries {
        let extracted = extract::extract(
            &entry.directory,
            inventory,
            remap,
            &mut placeholders,
            private,
        );
        let Extracted {
            run,
            samples,
            private: run_private,
            had_private,
            outputs_left_out,
            snapshot_left_out,
        } = match extracted {
            Ok(extracted) => extracted,
            Err(error) => {
                tracing::warn!("A run is left out of the support report: {error}");
                continue;
            }
        };
        runs += 1;
        private.extend(&run_private);
        removed.outputs += outputs_left_out;
        removed.private_files += usize::from(had_private);
        removed.snapshots += usize::from(snapshot_left_out);
        let json = capture::to_json(&run)
            .map_err(|error| ReportError::Capture(CheckError::Json(error)))?;
        files.push((format!("runs/run-{runs}/run.json"), json.into_bytes()));
        files.push((format!("runs/run-{runs}/samples.csv"), samples.into_bytes()));
    }
    removed.titles = placeholders.given();
    Ok(runs)
}

/// The lines of the diagnostic ring, each sensor replaced as in the rest of the report and the
/// home directory written `~`.
fn log_text(request: &Request, remap: &mut Remap) -> String {
    let text = request
        .ring
        .text_with(|value| log::sensor_of(value).map(|id| remap.shown(&id)));
    match request
        .home
        .as_ref()
        .map(|home| home.to_string_lossy().trim_end_matches('/').to_owned())
        .filter(|home| home.len() > 1)
    {
        Some(home) => text.replace(&home, "~"),
        None => text,
    }
}

/// Logs why the capture was refused: each place and what was found there, never the text.
fn log_refusal(error: &CheckError) {
    match error {
        CheckError::Findings(findings) => {
            for finding in findings {
                let what = match &finding.kind {
                    validate::FindingKind::PrivateValue => "a private value".to_owned(),
                    validate::FindingKind::UnknownEeprom => {
                        "an EEPROM of no known layout".to_owned()
                    }
                    validate::FindingKind::Shape { shape, .. } => {
                        format!("an identifier ({shape:?})")
                    }
                };
                tracing::error!(
                    "The support report is not saved: {} holds {what}",
                    finding.place
                );
            }
        }
        CheckError::NotWritten | CheckError::Replay | CheckError::Json(_) => {
            tracing::error!("The support report is not saved: {error}");
        }
    }
}

/// The scan of every file of a report for every value of `private`: an SPD image as bytes too.
///
/// # Errors
///
/// [`ReportError::PrivateValue`] with the first file that holds one, which is logged; the value
/// never is.
fn scan(files: &[(String, Vec<u8>)], private: &PrivateValues) -> Result<(), ReportError> {
    for (path, contents) in files {
        if validate::holds_private(contents, path.ends_with("/eeprom"), private) {
            tracing::error!("The support report is not saved: {path} holds a private value");
            return Err(ReportError::PrivateValue(path.clone()));
        }
    }
    Ok(())
}

/// The summary at the top of the README, for About's Troubleshooting. It blocks on file I/O.
pub(crate) fn summary_of_this_machine(libexec: &Path) -> String {
    summary::text(&summary::Facts::read(&Root::live("/"), libexec))
}
