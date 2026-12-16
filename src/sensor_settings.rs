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

//! The user's sensor settings: names, hidden sensors, pins and the derived power pair, kept in
//! `sensors.toml` (architecture.md, "The sensor file"), and the one writer thread that saves them
//! in the order they were made. No GTK: the window holds a [`Store`] and the application waits
//! for its writes.
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the Sensors view (M6a task 4) and the run's pins (task 5) use the rest"
    )
)]

use std::{
    collections::BTreeMap,
    fmt, fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
};

use engine::{
    files::{self, CappedReadError},
    session::SensorChoice,
};
use machine::{
    derived::Pair,
    sensors::{Resolution, SensorId, Sensors},
};

/// The version of the format this build reads and writes.
pub(crate) const FORMAT: i64 = 1;

/// The largest file read or written. A thousand renamed sensors take about 150 bytes each.
pub(crate) const MAX_BYTES: u64 = 64 * 1024;

/// The identity of the derived power ([`machine::derived::sensor_id`]): its name, hidden state
/// and pin are kept like any sensor's, so they survive "Turn Off" and apply again when a pair is
/// set up.
pub(crate) fn derived_id() -> SensorId {
    machine::derived::sensor_id()
}

/// What the user set for one sensor.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Entry {
    /// The user's name, trimmed and never empty.
    name: Option<String>,
    hidden: bool,
}

impl Entry {
    fn is_default(&self) -> bool {
        self.name.is_none() && !self.hidden
    }
}

/// Names, hidden sensors, pins and the derived pair. A setting of a sensor that is missing for
/// now, or whose identity has become ambiguous, is kept and applies to no row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SensorSettings {
    sensors: BTreeMap<SensorId, Entry>,
    /// In the order they were pinned, each once.
    pins: Vec<SensorId>,
    derived: Option<Pair>,
}

/// One sensor that the settings can act on: an identity that names exactly one channel of the
/// machine, or the derived power while it is set up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Target {
    id: SensorId,
    /// The name without the user's: the driver's label, else the input name; "Derived power" for
    /// the derived power.
    original: String,
}

impl Target {
    /// Its identity.
    pub(crate) fn id(&self) -> &SensorId {
        &self.id
    }

    /// The name it has without a rename.
    pub(crate) fn original(&self) -> &str {
        &self.original
    }
}

/// Why an identity is no [`Target`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    /// No channel of the machine has it.
    Missing,
    /// Several channels have it: the row offers no menu and no pin toggle.
    Ambiguous,
    /// The derived power, while it is off.
    DerivedOff,
}

/// What Undo of a hide needs.
#[must_use = "Undo needs it"]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Hidden {
    id: SensorId,
    unpinned: bool,
}

impl Hidden {
    /// Whether hiding unpinned it: the toast then says so.
    pub(crate) fn unpinned(&self) -> bool {
        self.unpinned
    }
}

impl SensorSettings {
    /// Settings with nothing set but `pins`, the initial pins: none on a real machine, the seed
    /// on a demo machine.
    pub(crate) fn with_pins(pins: &[SensorId]) -> Self {
        let mut settings = Self::default();
        settings.set_pins(pins);
        settings
    }

    /// `id` as something the settings act on, with `derived_name` as the derived power's
    /// original name.
    ///
    /// # Errors
    ///
    /// [`Refused`] for an identity that names no channel or several, and for the derived power
    /// while it is off.
    pub(crate) fn target(
        &self,
        sensors: &Sensors,
        id: &SensorId,
        derived_name: &str,
    ) -> Result<Target, Refused> {
        if *id == derived_id() {
            return if self.derived.is_some() {
                Ok(Target {
                    id: id.clone(),
                    original: derived_name.to_owned(),
                })
            } else {
                Err(Refused::DerivedOff)
            };
        }
        match sensors.resolve(id) {
            Resolution::Unique(channel) => Ok(Target {
                id: id.clone(),
                original: channel.driver_name(),
            }),
            Resolution::Ambiguous => Err(Refused::Ambiguous),
            Resolution::Missing => Err(Refused::Missing),
        }
    }

    /// The user's name for `id`, if it was renamed.
    pub(crate) fn name(&self, id: &SensorId) -> Option<&str> {
        self.sensors.get(id)?.name.as_deref()
    }

    /// Whether `id` is hidden.
    pub(crate) fn is_hidden(&self, id: &SensorId) -> bool {
        self.sensors.get(id).is_some_and(|entry| entry.hidden)
    }

    /// Whether `id` is in the list of pins.
    pub(crate) fn is_pinned(&self, id: &SensorId) -> bool {
        self.pins.contains(id)
    }

    /// The pins as stored, in order, those that apply to no row included.
    pub(crate) fn pins(&self) -> &[SensorId] {
        &self.pins
    }

    /// The pins that apply on `sensors`, in order: those that name exactly one channel, and the
    /// derived power while it is set up.
    pub(crate) fn pinned<'s>(&'s self, sensors: &Sensors) -> Vec<&'s SensorId> {
        self.pins
            .iter()
            .filter(|id| self.target(sensors, id, "").is_ok())
            .collect()
    }

    /// The derived pair, while derived power is set up.
    pub(crate) fn derived(&self) -> Option<&Pair> {
        self.derived.as_ref()
    }

    /// What a run starts with: the pins as stored and the derived pair; the run keeps those that
    /// apply on its machine (`RunSensors::decide`).
    pub(crate) fn choice(&self) -> SensorChoice {
        SensorChoice {
            pinned: self.pins.clone(),
            derived: self.derived.clone(),
        }
    }

    /// Renames `target` to `name`, trimmed. An empty name, or the original one, removes the
    /// rename (rule 37).
    pub(crate) fn rename(&mut self, target: &Target, name: &str) {
        let name = name.trim();
        let name = (!name.is_empty() && name != target.original).then(|| name.to_owned());
        self.update(&target.id, |entry| entry.name = name);
    }

    /// Hides `target` and unpins it (rule 36).
    pub(crate) fn hide(&mut self, target: &Target) -> Hidden {
        self.update(&target.id, |entry| entry.hidden = true);
        let unpinned = self.unpin(&target.id);
        Hidden {
            id: target.id.clone(),
            unpinned,
        }
    }

    /// Undoes a hide: shows the sensor and, if hiding unpinned it, pins it again at the end.
    pub(crate) fn undo_hide(&mut self, hidden: Hidden) {
        self.update(&hidden.id, |entry| entry.hidden = false);
        if hidden.unpinned && !self.is_pinned(&hidden.id) {
            self.pins.push(hidden.id);
        }
    }

    /// Shows a hidden sensor, without pinning it.
    pub(crate) fn show(&mut self, target: &Target) {
        self.update(&target.id, |entry| entry.hidden = false);
    }

    /// Pins `target` at the end of the list. A hidden sensor is not pinned: hiding unpins, so a
    /// pin never stands for a hidden sensor.
    pub(crate) fn pin(&mut self, target: &Target) {
        if !self.is_hidden(&target.id) && !self.is_pinned(&target.id) {
            self.pins.push(target.id.clone());
        }
    }

    /// Unpins `id`; whether it was pinned.
    pub(crate) fn unpin(&mut self, id: &SensorId) -> bool {
        let before = self.pins.len();
        self.pins.retain(|pinned| pinned != id);
        self.pins.len() != before
    }

    /// Sets derived power up with `pair`, or changes its pair.
    pub(crate) fn set_derived(&mut self, pair: Pair) {
        self.derived = Some(pair);
    }

    /// Turns derived power off. Its name, hidden state and pin are kept for a later pair.
    pub(crate) fn turn_off_derived(&mut self) {
        self.derived = None;
    }

    /// "Reset Names, Hidden Sensors and Pins": no names, nothing hidden, and the initial pins.
    /// The derived pair stays.
    pub(crate) fn reset(&mut self, initial_pins: &[SensorId]) {
        self.sensors.clear();
        self.set_pins(initial_pins);
    }

    fn set_pins(&mut self, pins: &[SensorId]) {
        self.pins.clear();
        for id in pins {
            if !self.pins.contains(id) {
                self.pins.push(id.clone());
            }
        }
    }

    fn update(&mut self, id: &SensorId, change: impl FnOnce(&mut Entry)) {
        let entry = self.sensors.entry(id.clone()).or_default();
        change(entry);
        if entry.is_default() {
            self.sensors.remove(id);
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SensorFile {
    format: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pins: Vec<IdFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    derived: Option<PairFile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    sensor: Vec<EntryFile>,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct IdFile {
    driver: String,
    device: String,
    channel: String,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PairFile {
    current: IdFile,
    voltage: IdFile,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct EntryFile {
    driver: String,
    device: String,
    channel: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    hidden: bool,
}

impl From<IdFile> for SensorId {
    fn from(file: IdFile) -> Self {
        Self {
            driver: file.driver,
            device: file.device,
            channel: file.channel,
        }
    }
}

impl From<&SensorId> for IdFile {
    fn from(id: &SensorId) -> Self {
        Self {
            driver: id.driver.clone(),
            device: id.device.clone(),
            channel: id.channel.clone(),
        }
    }
}

/// Why `sensors.toml` was not read. The file is then kept untouched for the session.
#[derive(Debug)]
pub(crate) enum LoadError {
    /// It could not be read.
    Io(io::Error),
    /// It is larger than [`MAX_BYTES`].
    TooLarge,
    /// It is not UTF-8 text.
    NotText,
    /// It is not TOML, or not this format.
    Syntax(String),
    /// It has no `format` number.
    NoFormat,
    /// It was written by a newer Cautes.
    Future(i64),
    /// Its format number is not one Cautes ever wrote.
    UnknownFormat(i64),
}

impl LoadError {
    /// The kind of the problem, without the parser's message.
    pub(crate) fn problem(&self) -> crate::log::SensorFileProblem {
        use crate::log::SensorFileProblem;
        match self {
            Self::Io(error) => SensorFileProblem::Io(error.kind()),
            Self::TooLarge => SensorFileProblem::TooLarge,
            Self::NotText => SensorFileProblem::NotText,
            Self::Syntax(_) => SensorFileProblem::Syntax,
            Self::NoFormat => SensorFileProblem::NoFormat,
            Self::Future(_) => SensorFileProblem::Future,
            Self::UnknownFormat(_) => SensorFileProblem::UnknownFormat,
        }
    }
}

impl fmt::Display for LoadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "cannot read the file: {error}"),
            Self::TooLarge => write!(formatter, "the file is larger than {MAX_BYTES} bytes"),
            Self::NotText => write!(formatter, "the file is not text"),
            Self::Syntax(error) => write!(formatter, "the file is not valid: {error}"),
            Self::NoFormat => write!(formatter, "the file has no format number"),
            Self::Future(format) => write!(
                formatter,
                "the file has format {format}, newer than this version of Cautes reads"
            ),
            Self::UnknownFormat(format) => write!(
                formatter,
                "the file has format {format}, which no version of Cautes writes"
            ),
        }
    }
}

/// Parses the text of a sensor file.
///
/// # Errors
///
/// [`LoadError`] for text that is not TOML, not format 1, or has a key format 1 does not know.
pub(crate) fn from_toml(text: &str) -> Result<SensorSettings, LoadError> {
    let table: toml::Table =
        toml::from_str(text).map_err(|error| LoadError::Syntax(error.to_string()))?;
    match table.get("format").and_then(toml::Value::as_integer) {
        None => return Err(LoadError::NoFormat),
        Some(FORMAT) => {}
        Some(format) if format > FORMAT => return Err(LoadError::Future(format)),
        Some(format) => return Err(LoadError::UnknownFormat(format)),
    }
    let file: SensorFile =
        toml::from_str(text).map_err(|error| LoadError::Syntax(error.to_string()))?;
    let mut settings = SensorSettings::default();
    let pins: Vec<SensorId> = file.pins.into_iter().map(SensorId::from).collect();
    settings.set_pins(&pins);
    settings.derived = file.derived.map(|pair| Pair {
        current: pair.current.into(),
        voltage: pair.voltage.into(),
    });
    for entry in file.sensor {
        let id = SensorId {
            driver: entry.driver,
            device: entry.device,
            channel: entry.channel,
        };
        let name = entry
            .name
            .map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty());
        settings.update(&id, |stored| {
            stored.name = name.or_else(|| stored.name.take());
            stored.hidden |= entry.hidden;
        });
    }
    // A hand-edited file may pin a sensor it hides: hiding unpins, so the pin goes.
    let hidden: Vec<SensorId> = settings
        .pins
        .iter()
        .filter(|id| settings.is_hidden(id))
        .cloned()
        .collect();
    for id in &hidden {
        settings.unpin(id);
    }
    Ok(settings)
}

/// The text of `settings` in format 1.
///
/// # Errors
///
/// The serialiser's message; it has none for these types.
pub(crate) fn to_toml(settings: &SensorSettings) -> Result<String, String> {
    let file = SensorFile {
        format: FORMAT,
        pins: settings.pins.iter().map(IdFile::from).collect(),
        derived: settings.derived.as_ref().map(|pair| PairFile {
            current: (&pair.current).into(),
            voltage: (&pair.voltage).into(),
        }),
        sensor: settings
            .sensors
            .iter()
            .map(|(id, entry)| EntryFile {
                driver: id.driver.clone(),
                device: id.device.clone(),
                channel: id.channel.clone(),
                name: entry.name.clone(),
                hidden: entry.hidden,
            })
            .collect(),
    };
    toml::to_string(&file).map_err(|error| error.to_string())
}

/// Where the settings are read from and written to; a test gives a slow or failing one.
pub(crate) trait Disk: Send + Sync + 'static {
    /// The contents of `path`, at most [`MAX_BYTES`].
    ///
    /// # Errors
    ///
    /// As [`files::read_capped`].
    fn read(&self, path: &Path) -> Result<Vec<u8>, CappedReadError>;

    /// Replaces `path` with `contents`, atomically, creating its directory.
    ///
    /// # Errors
    ///
    /// The I/O error of any step.
    fn replace(&self, path: &Path, contents: &[u8]) -> io::Result<()>;
}

/// The file system.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct RealDisk;

impl Disk for RealDisk {
    fn read(&self, path: &Path) -> Result<Vec<u8>, CappedReadError> {
        files::read_capped(path, MAX_BYTES)
    }

    fn replace(&self, path: &Path, contents: &[u8]) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        files::replace(path, contents)
    }
}

/// What reading `sensors.toml` gave.
#[derive(Debug)]
pub(crate) enum Loaded {
    /// There is no file yet.
    Absent,
    /// The file's settings.
    Read(SensorSettings),
    /// A file that is kept untouched: changes apply in memory only.
    Kept(LoadError),
}

/// Reads the settings at `path` from `disk`, a file kept untouched reported to the in-memory log
/// by kind. It blocks on file I/O.
pub(crate) fn load(disk: &dyn Disk, path: &Path) -> Loaded {
    let loaded = read(disk, path);
    if let Loaded::Kept(error) = &loaded {
        crate::log::diagnostic!("sensor_file_not_read", problem = error.problem());
    }
    loaded
}

/// What [`load`] reads.
fn read(disk: &dyn Disk, path: &Path) -> Loaded {
    let bytes = match disk.read(path) {
        Ok(bytes) => bytes,
        Err(CappedReadError::Io(error)) if error.kind() == io::ErrorKind::NotFound => {
            return Loaded::Absent;
        }
        Err(CappedReadError::Io(error)) => return Loaded::Kept(LoadError::Io(error)),
        Err(CappedReadError::TooLarge(_)) => return Loaded::Kept(LoadError::TooLarge),
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return Loaded::Kept(LoadError::NotText);
    };
    match from_toml(&text) {
        Ok(settings) => Loaded::Read(settings),
        Err(error) => Loaded::Kept(error),
    }
}

/// The settings of the session and the writer that saves each edit.
#[derive(Debug)]
pub(crate) struct Store {
    settings: SensorSettings,
    initial_pins: Vec<SensorId>,
    /// None when the file is kept untouched, or the writer could not start.
    writer: Option<Writer>,
}

impl Store {
    /// Reads `path` and starts its writer; `initial_pins` are the pins of a machine without a
    /// file, and of a reset. It blocks on file I/O.
    pub(crate) fn open(path: PathBuf, initial_pins: Vec<SensorId>) -> Self {
        Self::open_with(Arc::new(RealDisk), path, initial_pins)
    }

    /// [`Self::open`] on `disk`.
    pub(crate) fn open_with(
        disk: Arc<dyn Disk>,
        path: PathBuf,
        initial_pins: Vec<SensorId>,
    ) -> Self {
        let (settings, writable) = match load(disk.as_ref(), &path) {
            Loaded::Absent => (SensorSettings::with_pins(&initial_pins), true),
            Loaded::Read(settings) => (settings, true),
            Loaded::Kept(error) => {
                tracing::warn!(
                    "The sensor settings {} are kept as they are this session: {error}",
                    path.display()
                );
                (SensorSettings::with_pins(&initial_pins), false)
            }
        };
        let writer = writable
            .then(|| Writer::start(disk, path))
            .and_then(|started| {
                started
                    .map_err(|error| {
                        tracing::error!(
                            "The writer of the sensor settings could not start: {error}"
                        );
                    })
                    .ok()
            });
        Self {
            settings,
            initial_pins,
            writer,
        }
    }

    /// The settings of the session.
    pub(crate) fn settings(&self) -> &SensorSettings {
        &self.settings
    }

    /// The pins of a machine without settings.
    pub(crate) fn initial_pins(&self) -> &[SensorId] {
        &self.initial_pins
    }

    /// Changes the settings with `change` and, if they changed, sends them to the writer.
    pub(crate) fn edit<R>(&mut self, change: impl FnOnce(&mut SensorSettings) -> R) -> R {
        let before = self.settings.clone();
        let result = change(&mut self.settings);
        if self.settings != before
            && let Some(writer) = &self.writer
        {
            writer.save(self.settings.clone());
        }
        result
    }

    /// The edits sent and not yet written; the application stays up until it is zero.
    pub(crate) fn outstanding(&self) -> usize {
        self.writer.as_ref().map_or(0, Writer::outstanding)
    }

    /// Writes what is pending and ends the writer. It blocks until the last write is done.
    pub(crate) fn finish(self) {
        if let Some(writer) = self.writer {
            writer.finish();
        }
    }
}

/// The thread that owns `sensors.toml`: it writes the states it is sent in order, and a newer
/// state replaces a pending older one, never the reverse.
#[derive(Debug)]
struct Writer {
    states: mpsc::Sender<SensorSettings>,
    outstanding: Arc<AtomicUsize>,
    thread: thread::JoinHandle<()>,
}

impl Writer {
    fn start(disk: Arc<dyn Disk>, path: PathBuf) -> io::Result<Self> {
        let (states, received) = mpsc::channel::<SensorSettings>();
        let outstanding = Arc::new(AtomicUsize::new(0));
        let done = Arc::clone(&outstanding);
        let thread = thread::Builder::new()
            .name("cautes-sensor-settings".to_owned())
            .spawn(move || {
                let mut too_large_logged = false;
                // recv gives every state sent before the sender went, so the last is written.
                while let Ok(mut state) = received.recv() {
                    let mut taken = 1;
                    while let Ok(newer) = received.try_recv() {
                        state = newer;
                        taken += 1;
                    }
                    write(disk.as_ref(), &path, &state, &mut too_large_logged);
                    done.fetch_sub(taken, Ordering::AcqRel);
                }
            })?;
        Ok(Self {
            states,
            outstanding,
            thread,
        })
    }

    fn save(&self, settings: SensorSettings) {
        self.outstanding.fetch_add(1, Ordering::AcqRel);
        if self.states.send(settings).is_err() {
            self.outstanding.fetch_sub(1, Ordering::AcqRel);
            tracing::error!("The writer of the sensor settings has stopped");
        }
    }

    fn outstanding(&self) -> usize {
        self.outstanding.load(Ordering::Acquire)
    }

    fn finish(self) {
        drop(self.states);
        if self.thread.join().is_err() {
            tracing::error!("The writer of the sensor settings panicked");
        }
    }
}

/// Writes `state` to `path`, unless its text is above [`MAX_BYTES`]: Cautes never saves a file it
/// would refuse to load. That is logged once; the state stays in memory.
fn write(disk: &dyn Disk, path: &Path, state: &SensorSettings, too_large_logged: &mut bool) {
    let text = match to_toml(state) {
        Ok(text) => text,
        Err(error) => {
            tracing::error!("The sensor settings could not be written as TOML: {error}");
            return;
        }
    };
    if text.len() as u64 > MAX_BYTES {
        if !*too_large_logged {
            *too_large_logged = true;
            tracing::warn!(
                "The sensor settings are larger than {MAX_BYTES} bytes and are kept in memory only"
            );
        }
        return;
    }
    if let Err(error) = disk.replace(path, text.as_bytes()) {
        tracing::warn!(
            "The sensor settings {} could not be saved: {error}",
            path.display()
        );
    }
}

#[cfg(test)]
mod tests;
