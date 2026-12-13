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

//! The capture of a machine for a support report, and the checks a capture passes before it leaves
//! the machine (the `capture` example's too).
//!
//! A capture records, through one recording root ([`Recorder`]), what a reader opens (the
//! snapshot's files) and a fixed list of read-only places, [`read_places`], then redacts it
//! ([`crate::redact`]):
//!
//! | Place | What is read |
//! | --- | --- |
//! | Every hwmon device, `/sys/class/hwmon/*` | Every attribute it lists |
//! | The device behind each hwmon device (its `device` link) | `name`, `uevent`, `modalias`, `vendor`, `device`, `subsystem_vendor`, `subsystem_device`, `class`, `revision`, and the `driver` and `subsystem` links |
//! | `/proc/modules` | The loaded modules |
//! | The devices behind the SPD (`/sys/bus/i2c/drivers/{ee1004,spd5118}/*`) | `name`, `uevent`, `modalias`, `vendor`, `device`, `subsystem_vendor`, `subsystem_device`, `class`, `revision`, and the `driver` and `subsystem` links |
//! | Every power supply, `/sys/class/power_supply/*` | Every attribute it lists but `serial_number`, which nothing needs |
//! | `/sys/class/thermal/*` | A zone's `type`, `temp`, `mode`, `policy`, `available_policies` and trip points; a cooling device's `type`, `max_state` and `cur_state` |
//!
//! Every read goes through a [`Root`] and nothing is written: [`check`] takes a recording as it
//! was read back from wherever its caller wrote it.
//!
//! [`Recorder`]: crate::recording::Recorder

use std::fmt;

use serde::Serialize;

use crate::{
    recording::{Capture, Recorder, Recording},
    root::{Bound, Root},
    validate::{self, Finding},
};

/// The entries of a hwmon device or a power supply that are not attributes: directories and links.
const NOT_ATTRIBUTES: [&str; 10] = [
    "device",
    "subsystem",
    "power",
    "driver",
    "of_node",
    "firmware_node",
    "hwmon",
    "wakeup",
    "extensions",
    "peripheral",
];

/// The attributes never read: a serial number nothing needs, which would only make a private
/// value to find.
const NOT_READ: [&str; 1] = ["serial_number"];

/// What is read of the device behind a hwmon device or an SPD.
const DEVICE_ATTRIBUTES: [&str; 9] = [
    "name",
    "uevent",
    "modalias",
    "vendor",
    "device",
    "subsystem_vendor",
    "subsystem_device",
    "class",
    "revision",
];

/// The drivers whose devices hold the SPD; the same as the memory reader's.
const SPD_DRIVERS: [&str; 2] = ["ee1004", "spd5118"];

/// What is read of a thermal zone, besides its trip points.
const ZONE_ATTRIBUTES: [&str; 5] = ["type", "temp", "mode", "policy", "available_policies"];

/// What is read of a cooling device.
const COOLING_ATTRIBUTES: [&str; 3] = ["type", "max_state", "cur_state"];

/// `/proc/modules`: a line of some 60 bytes per module, a few hundred modules.
const MODULES: Bound = Bound::bytes(1024 * 1024);

/// Reads the report's fixed list of places through `root` (the table of the module), for a
/// recording root to observe. What cannot be read is a failure the recording keeps.
pub fn read_places(root: &Root) {
    for hwmon in root.read_dir("/sys/class/hwmon").unwrap_or_default() {
        let dir = format!("/sys/class/hwmon/{hwmon}");
        read_attributes(root, &dir);
        if root.read_link(&format!("{dir}/device")).is_ok() {
            read_device(root, &format!("{dir}/device"));
        }
    }
    let _unread = root.read_bytes("/proc/modules", MODULES);
    for driver in SPD_DRIVERS {
        let dir = format!("/sys/bus/i2c/drivers/{driver}");
        for device in root.read_dir(&dir).unwrap_or_default() {
            if root.read_link(&format!("{dir}/{device}")).is_ok() {
                read_device(root, &format!("{dir}/{device}"));
            }
        }
    }
    for supply in root.read_dir("/sys/class/power_supply").unwrap_or_default() {
        read_attributes(root, &format!("/sys/class/power_supply/{supply}"));
    }
    for entry in root.read_dir("/sys/class/thermal").unwrap_or_default() {
        let dir = format!("/sys/class/thermal/{entry}");
        let names: Vec<String> = if entry.starts_with("thermal_zone") {
            let trips = root
                .read_dir(&dir)
                .unwrap_or_default()
                .into_iter()
                .filter(|name| name.starts_with("trip_point_"));
            ZONE_ATTRIBUTES
                .iter()
                .map(|name| (*name).to_owned())
                .chain(trips)
                .collect()
        } else if entry.starts_with("cooling_device") {
            COOLING_ATTRIBUTES
                .iter()
                .map(|name| (*name).to_owned())
                .collect()
        } else {
            Vec::new()
        };
        for name in names {
            let _unread = root.read_bytes(&format!("{dir}/{name}"), Bound::ATTRIBUTE);
        }
    }
}

/// Reads every attribute the directory `dir` lists.
fn read_attributes(root: &Root, dir: &str) {
    for name in root.read_dir(dir).unwrap_or_default() {
        if !NOT_ATTRIBUTES.contains(&name.as_str())
            && !NOT_READ.contains(&name.as_str())
            && !name.starts_with("hwmon")
        {
            let _unread = root.read_bytes(&format!("{dir}/{name}"), Bound::ATTRIBUTE);
        }
    }
}

/// Reads what the report keeps of the device at `dir`.
fn read_device(root: &Root, dir: &str) {
    for name in DEVICE_ATTRIBUTES {
        let _unread = root.read_bytes(&format!("{dir}/{name}"), Bound::ATTRIBUTE);
    }
    for link in ["driver", "subsystem"] {
        let _unread = root.read_link(&format!("{dir}/{link}"));
    }
}

/// Records what `read` reads and the report's places through a recorder over `root` (live, or a
/// recording replayed), and redacts it.
pub fn record<S>(root: &Root, read: impl FnOnce(&Root) -> S) -> Capture {
    let recorder = Recorder::over(root);
    read(recorder.root());
    read_places(recorder.root());
    recorder.finish()
}

/// Why a capture must not leave the machine.
#[derive(Debug)]
pub enum CheckError {
    /// It holds what must not be published.
    Findings(Vec<Finding>),
    /// The recording read back is not the recording that was written.
    NotWritten,
    /// The recording does not replay to its snapshot.
    Replay,
    /// The snapshot of the replay does not serialise.
    Json(serde_json::Error),
}

impl fmt::Display for CheckError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Findings(findings) => {
                writeln!(formatter, "the capture holds what must not be published:")?;
                for finding in findings {
                    writeln!(formatter, "  {finding}")?;
                }
                Ok(())
            }
            Self::NotWritten => {
                formatter.write_str("the recording read back is not the one written")
            }
            Self::Replay => formatter.write_str("the recording does not replay to its snapshot"),
            Self::Json(source) => write!(formatter, "cannot serialise the snapshot: {source}"),
        }
    }
}

impl std::error::Error for CheckError {}

/// The checks of a capture before it leaves the machine: `written`, its recording as read back
/// from where it was written, holds no private value of `capture` and no identifier of a suspect
/// shape ([`validate::check`], with `snapshot`, the JSON of the replay's snapshot), is
/// `capture`'s recording, and replays with `read` to `snapshot`.
///
/// # Errors
///
/// The first check that fails.
pub fn check<S: Serialize>(
    written: Recording,
    capture: &Capture,
    snapshot: &str,
    read: impl FnOnce(&Root) -> S,
) -> Result<(), CheckError> {
    let findings = validate::check(&written, snapshot, &capture.private);
    if !findings.is_empty() {
        return Err(CheckError::Findings(findings));
    }
    if written != capture.recording {
        return Err(CheckError::NotWritten);
    }
    let replayed = to_json(&read(&written.into_root())).map_err(CheckError::Json)?;
    if replayed != snapshot {
        return Err(CheckError::Replay);
    }
    Ok(())
}

/// `value` as pretty JSON with a final newline: how a snapshot is written beside its recording.
///
/// # Errors
///
/// The error of `serde_json` if it does not serialise.
pub fn to_json(value: &impl Serialize) -> Result<String, serde_json::Error> {
    let mut json = serde_json::to_string_pretty(value)?;
    json.push('\n');
    Ok(json)
}
