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

//! `private.json`: the values of a run that identify the machine, kept beside `run.json` so that
//! a result shared later names the modules that were tested, not those in the machine today, and a
//! retest can tell whether the record is this machine's (docs/architecture.md, "The run record").
//! `run.json` holds none of them.

use std::{
    fmt,
    fs::{File, OpenOptions},
    io::{self, Read as _, Write as _},
    os::unix::fs::OpenOptionsExt as _,
    path::Path,
};

use machine::Snapshot;

use super::{FORMAT, MAX_FILE, PRIVATE};

/// `private.json`: the host name, each module's slot and serial number, and the machine's
/// app-specific ID, taken at the start. Its `Debug` shows none of them.
#[derive(Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RunPrivate {
    /// [`FORMAT`].
    pub format: u32,
    /// The host name, when it could be read.
    #[serde(default)]
    pub host_name: Option<String>,
    /// The memory modules, in the order of their slots.
    #[serde(default)]
    pub modules: Vec<ModuleSerial>,
    /// The machine's app-specific ID ([`crate::retest::machine_id`]), when it could be read; none
    /// in a record written before it was kept. It is never exported, shared or reported, whatever
    /// the privacy settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
}

/// A memory module of a run: its slot and its serial number.
#[derive(Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ModuleSerial {
    /// The slot's name, as the firmware gives it: `DIMM_A1`.
    #[serde(default)]
    pub slot: Option<String>,
    /// The serial number, when the firmware gives one.
    #[serde(default)]
    pub serial: Option<String>,
}

impl fmt::Debug for RunPrivate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RunPrivate")
            .field("format", &self.format)
            .field("host_name", &self.host_name.as_ref().map(|_| ".."))
            .field("modules", &self.modules.len())
            .field("machine", &self.machine.as_ref().map(|_| ".."))
            .finish()
    }
}

impl fmt::Debug for ModuleSerial {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ModuleSerial")
            .field("slot", &self.slot)
            .field("serial", &self.serial.as_ref().map(|_| ".."))
            .finish()
    }
}

impl RunPrivate {
    /// The private values of the machine of `snapshot`: the only place of `engine` that reads a
    /// [`machine::Private`] value (the `private_values` meta-test).
    #[must_use]
    pub fn of(snapshot: &Snapshot) -> Self {
        Self {
            format: FORMAT,
            host_name: snapshot
                .system
                .host_name
                .value()
                .map(|name| name.expose().clone())
                .filter(|name| !name.is_empty()),
            modules: snapshot
                .memory
                .slots
                .value()
                .into_iter()
                .flatten()
                .filter_map(|slot| {
                    let module = slot.module.as_ref()?;
                    Some(ModuleSerial {
                        slot: slot.locator.clone(),
                        serial: module.serial.expose().clone(),
                    })
                })
                .collect(),
            machine: None,
        }
    }

    /// Whether it holds nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.host_name.is_none() && self.modules.is_empty() && self.machine.is_none()
    }
}

/// Writes `private.json` in `directory`, readable by the user alone, synced.
pub(super) fn write(directory: &Path, private: &RunPrivate) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(private).map_err(io::Error::other)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(directory.join(PRIVATE))?;
    file.write_all(&bytes)?;
    file.sync_all()
}

/// Reads `private.json` of the record in `directory`: `None` for a record written before it was
/// kept, or one whose file does not read.
#[must_use]
pub fn private(directory: &Path) -> Option<RunPrivate> {
    let file = File::open(directory.join(PRIVATE)).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_FILE).read_to_end(&mut bytes).ok()?;
    serde_json::from_slice(&bytes).ok()
}
