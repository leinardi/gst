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

//! The run record (docs/architecture.md, "The run record"): one directory per run, written while
//! the run goes on so that a frozen machine leaves evidence, and loaded back for the history.
//!
//! A [`Recorder`] belongs to whoever runs a test or a sequence: it takes every [`RunEvent`]
//! without blocking, keeps the run's [`RunState`], and hands the lines to a writer thread that
//! owns the files. [`load`] reads a record back: `result.json` when it is there, else the
//! valid prefix of the journal, replayed.

use std::{
    collections::{BTreeMap, VecDeque},
    fmt,
    fs::{self, File, OpenOptions},
    io::{self, BufWriter, Read, Write},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError},
    thread,
    time::Duration,
};

use std::fmt::Write as _;

use machine::{
    Reading, Snapshot,
    derived::{self, Offer, Pair},
    sampler::Sample,
    sensors::{Channel, ChannelKind, Resolution, SensorId, Sensors},
};
use rustix::{fs::FlockOperation, io::Errno};

use crate::{
    safety::{Safety, package_sensors, package_temperature},
    sequence::BuiltIn,
    state::{Counts, ERROR_CAP, Outcome, RunState, Setup, StepState},
    supervisor::{EventKind, FirstError, RunEvent},
    test::Kind,
};

/// The version of every file of a record.
pub const FORMAT: u32 = 1;

/// How often the journal gets a checkpoint, synced: the last values a frozen run leaves.
pub const CHECKPOINT: Duration = Duration::from_secs(10);

/// How many lines of `samples.csv` are written between two flushes: ten seconds of them.
pub const SAMPLES_PER_FLUSH: u32 = 10;

/// How long the writer has, once the run is over, to write the last lines and `result.json`.
pub const SAVE_BOUND: Duration = Duration::from_secs(5);

/// The bound of the writer's channel: past it samples are dropped and counted.
const CHANNEL: usize = 1024;

/// The routine lines (turns, starts of engines, throttling, checkpoints) kept while the writer is
/// behind; past it they are dropped and counted.
const KEPT: usize = 4096;

/// How a journal line is kept while the writer is behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Keep {
    /// Up to [`KEPT`], then dropped and counted.
    Routine,
    /// An error: up to [`ERROR_CAP`], the errors a state keeps, then dropped and counted.
    Error,
    /// A start, a stop, an abort, an end or the verdict: never dropped. There are a few per step
    /// and per unit.
    Always,
}

/// The largest file of a record [`load`] reads.
const MAX_FILE: u64 = 256 << 20;

/// The run description.
pub const RUN: &str = "run.json";
/// The journal: one [`Line`] per line.
pub const JOURNAL: &str = "journal.jsonl";
/// One line a second.
pub const SAMPLES: &str = "samples.csv";
/// The verdict, once the run is over.
pub const RESULT: &str = "result.json";
/// Held, shared by nobody, by the live run: a record whose lock is held is live.
pub const LIVE: &str = "live.lock";

/// The profile whose records these are: a development build keeps its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    /// `com.leinardi.gst`.
    Default,
    /// `com.leinardi.gst.Devel`.
    Development,
}

/// The name of the application's directory under an XDG home: `gst`, or `gst-devel` for a
/// development build, so that the two builds keep their files apart.
#[must_use]
pub const fn app_dir_name(profile: Profile) -> &'static str {
    match profile {
        Profile::Default => "gst",
        Profile::Development => "gst-devel",
    }
}

/// `$XDG_DATA_HOME/gst/runs`, or `gst-devel` for a development build.
#[must_use]
pub fn runs_dir(data_home: &Path, profile: Profile) -> PathBuf {
    data_home.join(app_dir_name(profile)).join("runs")
}

/// `run.json`: what ran and on what, written once at the start.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RunInfo {
    /// [`FORMAT`].
    pub format: u32,
    /// The test's title or the sequence's name.
    pub title: String,
    /// The steps and what they test.
    pub setup: Setup,
    /// The safety stops in force (rule 4).
    pub safety: Safety,
    /// What an error does.
    pub first_error: FirstError,
    /// The start, in milliseconds since the Unix epoch.
    pub started_unix_ms: u64,
    /// GST and the engines, by name.
    pub versions: BTreeMap<String, String>,
    /// The hardware snapshot, as `machine` serialises it.
    pub snapshot: serde_json::Value,
    /// Where the run came from; `None` in a record written before it was kept, which counts for no
    /// "Last run" caption.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    /// The pinned sensors and the power source, decided at the start; `None` in a record written
    /// before they were kept: see [`RunInfo::sensors`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sensors: Option<RunSensors>,
}

impl RunInfo {
    /// The run's sensors: those decided at its start, or for an older record no pins and the
    /// power source [`legacy_power`] reads from its snapshot.
    #[must_use]
    pub fn sensors(&self) -> RunSensors {
        self.sensors.clone().unwrap_or_else(|| RunSensors {
            pinned: Vec::new(),
            power: legacy_power(&self.snapshot),
        })
    }
}

/// The sensors of a run, decided once when it starts and kept in its record (rule 4), so that a
/// sensor that disappears later cannot change what its result says.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RunSensors {
    /// The pinned sensors, in the order they were pinned: those that named exactly one channel,
    /// and the derived power ([`derived::sensor_id`]) while it was set up.
    #[serde(default)]
    pub pinned: Vec<SensorId>,
    /// Where the run's power comes from.
    pub power: PowerSource,
}

/// Where a run's power comes from.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerSource {
    /// A power sensor that measures the processor ([`derived::eligible_power`]).
    Measured(SensorId),
    /// The product of the user's pair.
    Derived(Pair),
    /// Not measured, and why.
    NotMeasured(Why),
}

/// Why a run's power is not measured.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// Derived power could be set up and was not: "no power sensor, and no derived power set up".
    Derivable,
    /// The only currents and voltages are a battery's or a charger's.
    BatteryOnly,
    /// The machine has no current or voltage sensor.
    NoInputs,
    /// An older record does not say, and the machine it ran on cannot be asked.
    Unknown,
}

impl RunSensors {
    /// The sensors of a run starting on the machine of `snapshot`, with the user's `pinned`
    /// sensors and derived `pair`. A pin that does not name exactly one channel is left out, and
    /// so is the derived power unless it is the power source; the pair counts only where derived
    /// power is offered.
    #[must_use]
    pub fn decide(snapshot: &Snapshot, pinned: &[SensorId], pair: Option<&Pair>) -> Self {
        let power = match derived::offer(&snapshot.sensors, &snapshot.power) {
            Offer::Measured(id) => PowerSource::Measured(id),
            Offer::Available { .. } => pair
                .map_or(PowerSource::NotMeasured(Why::Derivable), |pair| {
                    PowerSource::Derived(pair.clone())
                }),
            Offer::BatteryOnly => PowerSource::NotMeasured(Why::BatteryOnly),
            Offer::NoInputs => PowerSource::NotMeasured(Why::NoInputs),
        };
        let derived = derived::sensor_id();
        let pinned = pinned
            .iter()
            .filter(|id| {
                if **id == derived {
                    matches!(power, PowerSource::Derived(_))
                } else {
                    matches!(snapshot.sensors.resolve(id), Resolution::Unique(_))
                }
            })
            .fold(Vec::new(), |mut kept: Vec<SensorId>, id| {
                if !kept.contains(id) {
                    kept.push(id.clone());
                }
                kept
            });
        Self { pinned, power }
    }
}

/// The power source of a record written before runs kept theirs, read from its snapshot alone:
/// only the sensors' kinds, identities and drivers, since the typed snapshot only serialises and
/// older power supplies lack what tells a battery's sensors apart. A power channel that
/// [`derived::eligible_power`] would take (its identity unique, its driver not a graphics card's)
/// is `Measured`; anything else is `NotMeasured(Unknown)`, never `Derivable`. The machine the
/// application runs on now is never read for it.
#[must_use]
pub fn legacy_power(snapshot: &serde_json::Value) -> PowerSource {
    let channels: Vec<(&str, &serde_json::Value)> = snapshot
        .pointer("/sensors/devices/value")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|device| device.pointer("/channels/value")?.as_array())
        .flatten()
        .filter_map(|channel| Some((channel.get("kind")?.as_str()?, channel.get("id")?)))
        .collect();
    let identity = |id: &serde_json::Value| serde_json::from_value::<SensorId>(id.clone()).ok();
    let ids: Vec<SensorId> = channels.iter().filter_map(|(_, id)| identity(id)).collect();
    channels
        .iter()
        .filter(|(kind, _)| *kind == "power")
        .filter_map(|(_, id)| identity(id))
        .find(|id| {
            derived::is_eligible_driver(&id.driver)
                && ids.iter().filter(|other| *other == id).count() == 1
        })
        .map_or(
            PowerSource::NotMeasured(Why::Unknown),
            PowerSource::Measured,
        )
}

/// Where a run came from: a test started on its own, a built-in sequence or one of the user's.
/// It decides which "Last run" caption of the Test view the run counts for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// A test on its own, from its setup page.
    Test(Kind),
    /// A built-in sequence.
    BuiltIn(BuiltIn),
    /// One of the user's sequences.
    Sequence,
}

/// The last values of a run, every [`CHECKPOINT`].
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Checkpoint {
    /// On the run's clock.
    pub at: Duration,
    /// The package temperature, in millidegrees Celsius.
    pub temperature: Option<i64>,
    /// The mean clock of the CPUs of the running Core by Core turn, else of all CPUs, in kHz.
    pub clock_khz: Option<u64>,
    /// The first voltage sensor labelled "Core", in millivolts.
    pub core_voltage: Option<i64>,
    /// The last values of the first two of the run's pinned sensors that are neither the
    /// package sensor nor the derived power, in their units; absent in older records.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pinned: Vec<(SensorId, i64)>,
}

/// A line of the journal.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "line", rename_all = "snake_case")]
pub enum Line {
    /// An event of the run (never a sample, a verified report or a progress line but the last).
    Event(RunEvent),
    /// The last values.
    Checkpoint(Checkpoint),
}

/// `result.json`: the verdict and what the history lists.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ResultFile {
    /// [`FORMAT`].
    pub format: u32,
    /// How the run ended.
    pub outcome: Outcome,
    /// Each step's state.
    pub steps: Vec<StepState>,
    /// The errors, counted.
    pub counts: Counts,
}

/// Where the writer puts the lines: the files of a record, or a stand-in in tests.
pub trait Sink: Send {
    /// Appends a journal line (with its newline); `sync`: then makes it durable.
    ///
    /// # Errors
    ///
    /// The write or the sync failed.
    fn journal(&mut self, line: &[u8], sync: bool) -> io::Result<()>;
    /// Appends a line of `samples.csv`; `flush`: then hands it to the kernel.
    ///
    /// # Errors
    ///
    /// The write failed.
    fn samples(&mut self, line: &[u8], flush: bool) -> io::Result<()>;
    /// Publishes `result.json`, atomically and durably.
    ///
    /// # Errors
    ///
    /// The write, the sync or the rename failed.
    fn result(&mut self, bytes: &[u8]) -> io::Result<()>;
}

/// The files of a record.
#[derive(Debug)]
pub struct FileSink {
    directory: PathBuf,
    journal: File,
    samples: BufWriter<File>,
}

impl FileSink {
    /// Opens the journal and `samples.csv` of the record in `directory` for appending.
    ///
    /// # Errors
    ///
    /// They cannot be opened.
    pub fn open(directory: &Path) -> io::Result<Self> {
        let append = |name: &str| OpenOptions::new().append(true).open(directory.join(name));
        Ok(Self {
            directory: directory.to_path_buf(),
            journal: append(JOURNAL)?,
            samples: BufWriter::new(append(SAMPLES)?),
        })
    }
}

impl Sink for FileSink {
    fn journal(&mut self, line: &[u8], sync: bool) -> io::Result<()> {
        self.journal.write_all(line)?;
        if sync {
            self.journal.sync_data()?;
        }
        Ok(())
    }

    fn samples(&mut self, line: &[u8], flush: bool) -> io::Result<()> {
        self.samples.write_all(line)?;
        if flush {
            self.samples.flush()?;
        }
        Ok(())
    }

    fn result(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.samples.flush()?;
        let temporary = self.directory.join(format!("{RESULT}.tmp"));
        let mut file = File::create(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&temporary, self.directory.join(RESULT))?;
        sync_dir(&self.directory)
    }
}

fn sync_dir(directory: &Path) -> io::Result<()> {
    File::open(directory)?.sync_all()
}

/// What the writer thread is asked.
enum Message {
    Journal {
        line: Vec<u8>,
        sync: bool,
    },
    Samples {
        line: Vec<u8>,
        flush: bool,
    },
    Result(Vec<u8>),
    /// Answered once everything before it is written (tests).
    #[cfg(feature = "test-util")]
    Settle(mpsc::Sender<()>),
}

/// The writer thread: it owns the sink; the first failure of the journal or of `result.json` is
/// what `finish` reports. A failure of `samples.csv` is logged once and does not hold up the
/// verdict: the journal and the result are the record.
fn write_loop(
    mut sink: Box<dyn Sink>,
    messages: &Receiver<Message>,
    done: &mpsc::Sender<Result<(), String>>,
) {
    let mut failed: Option<String> = None;
    let mut samples_failed = false;
    let note = |result: io::Result<()>, failed: &mut Option<String>| {
        if let Err(error) = result
            && failed.is_none()
        {
            tracing::warn!(%error, "the run record could not be written");
            *failed = Some(error.to_string());
        }
    };
    while let Ok(message) = messages.recv() {
        match message {
            Message::Journal { line, sync } => note(sink.journal(&line, sync), &mut failed),
            Message::Samples { line, flush } => {
                if let Err(error) = sink.samples(&line, flush)
                    && !samples_failed
                {
                    tracing::warn!(%error, "the samples of the run record could not be written");
                    samples_failed = true;
                }
            }
            Message::Result(bytes) => {
                let published = match failed.take() {
                    Some(reason) => Err(reason),
                    None => sink.result(&bytes).map_err(|error| error.to_string()),
                };
                let _gone = done.send(published);
                return;
            }
            #[cfg(feature = "test-util")]
            Message::Settle(answer) => {
                let _gone = answer.send(());
            }
        }
    }
}

/// Resolves when a record's writer thread has exited. A writer that missed the save bound may
/// still publish `result.json` after [`Recorder::finish`] returned; whoever reuses or deletes the
/// record's directory waits for this first.
/// The default is a writer that has already exited.
#[derive(Debug, Default)]
pub struct WriterDone(Option<thread::JoinHandle<()>>);

impl WriterDone {
    /// Whether the writer has exited.
    #[must_use]
    pub fn is_done(&self) -> bool {
        self.0.as_ref().is_none_or(thread::JoinHandle::is_finished)
    }

    /// Blocks until the writer has exited: never on the main thread of an application.
    pub fn wait(mut self) {
        if let Some(handle) = self.0.take()
            && handle.join().is_err()
        {
            tracing::warn!("the record's writer panicked");
        }
    }
}

/// How [`Recorder::finish`] ended the record.
#[derive(Debug)]
#[must_use]
pub struct Finished {
    /// Whether the record was saved within the bound, with its verdict.
    pub saved: Result<Outcome, SaveError>,
    /// The writer thread's exit.
    pub writer: WriterDone,
}

/// Why a record was not saved.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum SaveError {
    /// The writer did not finish within the bound; it may still publish the verdict later.
    #[error("The record was not saved within {} s", .0.as_secs())]
    NotWithin(Duration),
    /// A write failed.
    #[error("The record could not be saved: {0}")]
    Failed(String),
    /// The run is not over: there is no verdict to save.
    #[error("The run is not over")]
    NotOver,
}

/// A column of `samples.csv`.
#[derive(Clone, Debug)]
enum Column {
    /// A temperature or power channel of the first sample: its identity, and its position among
    /// the channels of that identity.
    Channel { id: SensorId, position: usize },
    /// A pinned sensor, or the measured power source: a value only while its identity names one
    /// channel, never one picked by `hwmonN` order.
    Unique(SensorId),
    /// The derived power of the pair.
    Derived(Pair),
}

impl Column {
    /// The sensor it is named by.
    fn id(&self) -> SensorId {
        match self {
            Self::Channel { id, .. } | Self::Unique(id) => id.clone(),
            Self::Derived(_) => derived::sensor_id(),
        }
    }

    /// Its value in a sample whose channels are `channels` (by identity) and `sensors`.
    fn value(
        &self,
        channels: &BTreeMap<&SensorId, Vec<&Channel>>,
        sensors: Option<&Sensors>,
    ) -> Option<i64> {
        match self {
            Self::Channel { id, position } => channels
                .get(id)
                .and_then(|channels| channels.get(*position))
                .filter(|channel| {
                    matches!(channel.kind, ChannelKind::Temperature | ChannelKind::Power)
                })
                .and_then(|channel| channel.value.value().copied()),
            Self::Unique(id) => match sensors.map(|sensors| sensors.resolve(id)) {
                Some(Resolution::Unique(channel)) => channel.value.value().copied(),
                Some(Resolution::Ambiguous | Resolution::Missing) | None => None,
            },
            Self::Derived(pair) => {
                sensors.and_then(|sensors| match derived::value(sensors, pair) {
                    Reading::Value(microwatts) => Some(microwatts),
                    Reading::NoValue(_) => None,
                })
            }
        }
    }

    /// Its header: the identity, and for a second channel of one identity its position, `#2` on.
    fn name(&self) -> String {
        let id = self.id();
        let mut name =
            format!("{}/{}/{}", id.driver, id.device, id.channel).replace([',', '\n', '"'], "_");
        if let Self::Channel { position, .. } = self
            && *position > 0
        {
            let _infallible = write!(name, "#{}", position + 1);
        }
        name
    }
}

/// The record of a live run.
pub struct Recorder {
    directory: PathBuf,
    /// Held exclusive on a descriptor of the recorder's, never the writer's, so a stuck write
    /// cannot keep the record live.
    lock: Option<File>,
    sender: SyncSender<Message>,
    done: Receiver<Result<(), String>>,
    writer: Option<thread::JoinHandle<()>>,
    pending: VecDeque<(Message, Keep)>,
    /// The routine lines and the errors in `pending`.
    routine_kept: usize,
    errors_kept: usize,
    dropped_samples: u64,
    dropped_lines: u64,
    state: RunState,
    safety: Safety,
    started: Option<Duration>,
    last_checkpoint: Option<Duration>,
    last_sample: Option<Sample>,
    progress: Option<RunEvent>,
    /// The columns of `samples.csv`, once the first sample named them.
    columns: Option<Vec<Column>>,
    /// The run's sensors, decided at its start.
    sensors: RunSensors,
    samples_written: u32,
}

impl fmt::Debug for Recorder {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Recorder")
            .field("directory", &self.directory)
            .field("dropped_samples", &self.dropped_samples)
            .field("dropped_lines", &self.dropped_lines)
            .finish_non_exhaustive()
    }
}

impl Recorder {
    /// Starts the record of a run in a new directory below `runs`, durably before any engine
    /// runs: the directory, `run.json` and an empty journal synced, then the directory and
    /// `runs`.
    ///
    /// # Errors
    ///
    /// The directory or a file cannot be made, written or synced.
    pub fn create(runs: &Path, info: &RunInfo) -> io::Result<Self> {
        let (directory, lock) = make_directory(runs, info)?;
        let sink = FileSink::open(&directory)?;
        Self::start(directory, lock, info, Box::new(sink))
    }

    /// The same, with the writer writing to `sink` once the start is on disk (tests).
    ///
    /// # Errors
    ///
    /// As [`Recorder::create`].
    #[cfg(feature = "test-util")]
    pub fn create_with(
        runs: &Path,
        info: &RunInfo,
        sink: impl FnOnce(&Path) -> io::Result<Box<dyn Sink>>,
    ) -> io::Result<Self> {
        let (directory, lock) = make_directory(runs, info)?;
        let sink = sink(&directory)?;
        Self::start(directory, lock, info, sink)
    }

    fn start(
        directory: PathBuf,
        lock: File,
        info: &RunInfo,
        sink: Box<dyn Sink>,
    ) -> io::Result<Self> {
        let (sender, messages) = mpsc::sync_channel(CHANNEL);
        let (finished, done) = mpsc::channel();
        let writer = thread::Builder::new()
            .name("gst-record".to_owned())
            .spawn(move || write_loop(sink, &messages, &finished))?;
        Ok(Self {
            directory,
            lock: Some(lock),
            sender,
            done,
            writer: Some(writer),
            pending: VecDeque::new(),
            routine_kept: 0,
            errors_kept: 0,
            dropped_samples: 0,
            dropped_lines: 0,
            state: RunState::new(info.setup.clone()),
            safety: info.safety.clone(),
            started: None,
            last_checkpoint: None,
            last_sample: None,
            progress: None,
            columns: None,
            sensors: info.sensors(),
            samples_written: 0,
        })
    }

    /// The record's directory.
    #[must_use]
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// The run's state, from every event recorded.
    #[must_use]
    pub const fn state(&self) -> &RunState {
        &self.state
    }

    /// Samples dropped because the writer was behind, and lines that had to be dropped past the
    /// bound of those kept.
    #[must_use]
    pub const fn dropped(&self) -> (u64, u64) {
        (self.dropped_samples, self.dropped_lines)
    }

    /// Takes one event, without blocking: a sample becomes a line of `samples.csv` (dropped and
    /// counted when the writer is behind); a verified report only changes the state; the memory
    /// worker's progress is kept for the next checkpoint; every other event is a journal line,
    /// kept until the writer takes it and synced when it is an error or an end.
    pub fn record(&mut self, event: &RunEvent) {
        self.state.apply(event);
        if matches!(event.kind, EventKind::Started) && self.started.is_none() {
            self.started = Some(event.at);
        }
        match &event.kind {
            EventKind::Sample(sample) => {
                self.sample(sample, event.at);
                self.last_sample = Some((**sample).clone());
            }
            // The verified reports reach the journal as each step's SelfTests, written here.
            EventKind::Verified { .. } | EventKind::SelfTests(_) => {}
            EventKind::MemoryProgress { .. } => self.progress = Some(event.clone()),
            EventKind::Ended { .. } | EventKind::Finished | EventKind::Interrupted => {
                if let Some(progress) = self.progress.take() {
                    self.line(&Line::Event(progress), false, Keep::Always);
                }
                if event.kind == EventKind::Finished {
                    // The step's self-tests, from the verified reports the journal leaves out.
                    let tally = self.state.self_tests_of_step();
                    if !tally.is_empty() {
                        let tally = RunEvent {
                            generation: event.generation,
                            at: event.at,
                            kind: EventKind::SelfTests(tally),
                        };
                        self.line(&Line::Event(tally), false, Keep::Always);
                    }
                }
                self.line(&Line::Event(event.clone()), true, Keep::Always);
            }
            EventKind::Error(_) => self.line(&Line::Event(event.clone()), true, Keep::Error),
            EventKind::Stopping(_) | EventKind::Aborted(_) | EventKind::Settled(_) => {
                self.line(&Line::Event(event.clone()), true, Keep::Always);
            }
            EventKind::Started => self.line(&Line::Event(event.clone()), false, Keep::Always),
            EventKind::EngineStarted { .. }
            | EventKind::TurnStarted { .. }
            | EventKind::TurnEnded { .. }
            | EventKind::MemoryPreparing { .. }
            | EventKind::MemoryTaken { .. }
            | EventKind::MemoryRound { .. }
            | EventKind::Throttled { .. }
            | EventKind::SwitchedToBattery => {
                self.line(&Line::Event(event.clone()), false, Keep::Routine);
            }
        }
        if self
            .last_checkpoint
            .is_none_or(|last| event.at.saturating_sub(last) >= CHECKPOINT)
            && self.started.is_some()
            && self.state.outcome().is_none()
        {
            self.checkpoint(event.at);
        }
        self.flush();
    }

    fn checkpoint(&mut self, at: Duration) {
        self.last_checkpoint = Some(at);
        if let Some(progress) = self.progress.clone() {
            self.line(&Line::Event(progress), false, Keep::Routine);
        }
        let checkpoint = self.last_values(at);
        self.line(&Line::Checkpoint(checkpoint), true, Keep::Routine);
    }

    /// The last values of the last sample (ui.md, "Interrupted runs": `lastValues`).
    fn last_values(&self, at: Duration) -> Checkpoint {
        let Some(sample) = &self.last_sample else {
            return Checkpoint {
                at,
                ..Checkpoint::default()
            };
        };
        let sensors = sample.sensors.value();
        let temperature =
            sensors.and_then(|sensors| package_temperature(sensors, &self.safety.temperatures));
        let turn = self.state.turn().map(|turn| turn.cpus);
        let clocks: Vec<u64> = sample
            .clocks
            .value()
            .and_then(|clocks| clocks.cpus.value())
            .map(|cpus| {
                cpus.iter()
                    .filter(|clock| turn.as_ref().is_none_or(|turn| turn.contains(&clock.id)))
                    .filter_map(|clock| clock.current.value().map(|current| current.khz))
                    .collect()
            })
            .unwrap_or_default();
        let clock_khz = u64::try_from(clocks.len())
            .ok()
            .filter(|count| *count > 0)
            .map(|count| clocks.iter().sum::<u64>() / count);
        let core_voltage = sensors.and_then(|sensors| {
            sensors
                .devices
                .value()?
                .iter()
                .filter_map(|device| device.channels.value())
                .flatten()
                .filter(|channel| channel.kind == ChannelKind::Voltage)
                .find(|channel| {
                    channel
                        .label
                        .value()
                        .is_some_and(|label| label.contains("Core"))
                })
                .and_then(|channel| channel.value.value().copied())
        });
        let pinned = sensors
            .map(|sensors| self.pinned_values(sensors))
            .unwrap_or_default();
        Checkpoint {
            at,
            temperature,
            clock_khz,
            core_voltage,
            pinned,
        }
    }

    /// The values of the first two pinned sensors that are neither a package sensor nor the
    /// derived power, each only where its identity names one channel.
    fn pinned_values(&self, sensors: &Sensors) -> Vec<(SensorId, i64)> {
        let package = package_sensors(sensors, &self.safety.temperatures);
        let derived = derived::sensor_id();
        self.sensors
            .pinned
            .iter()
            .filter(|id| **id != derived && !package.contains(id))
            .take(2)
            .filter_map(|id| match sensors.resolve(id) {
                Resolution::Unique(channel) => {
                    channel.value.value().map(|value| (id.clone(), *value))
                }
                Resolution::Ambiguous | Resolution::Missing => None,
            })
            .collect()
    }

    /// A line of `samples.csv`: the seconds into the run, the mean clock, then every temperature
    /// and power channel of the first sample, by identity and, for a second channel of one
    /// identity (a driver that registers several hwmon devices), by its position: `#2` on; then
    /// each pinned sensor of another kind and the derived power. The run's pins and its measured
    /// power have one column each, by identity, with a value only while it names one channel.
    /// The columns of `samples.csv` on the channels of the first sample.
    fn columns_of(&self, channels: &BTreeMap<&SensorId, Vec<&Channel>>) -> Vec<Column> {
        let channel_columns = channels
            .iter()
            .flat_map(|(id, channels)| {
                channels
                    .iter()
                    .enumerate()
                    .map(move |(position, channel)| (*id, position, channel))
            })
            .filter(|(_, _, channel)| {
                matches!(channel.kind, ChannelKind::Temperature | ChannelKind::Power)
            })
            .map(|(id, position, _)| Column::Channel {
                id: id.clone(),
                position,
            });
        // The run's own sensors (its pins, its measured power) are read by identity alone: one
        // column each, in place of their channels' columns.
        let derived = derived::sensor_id();
        let mut unique: Vec<SensorId> = self
            .sensors
            .pinned
            .iter()
            .filter(|id| **id != derived)
            .cloned()
            .collect();
        if let PowerSource::Measured(id) = &self.sensors.power
            && !unique.contains(id)
        {
            unique.push(id.clone());
        }
        let mut columns: Vec<Column> = Vec::new();
        for column in channel_columns {
            let id = column.id();
            if !unique.contains(&id) {
                columns.push(column);
            } else if !columns.iter().any(|kept| kept.id() == id) {
                columns.push(Column::Unique(id));
            }
        }
        for id in unique {
            if !columns.iter().any(|kept| kept.id() == id) {
                columns.push(Column::Unique(id));
            }
        }
        if let PowerSource::Derived(pair) = &self.sensors.power {
            columns.push(Column::Derived(pair.clone()));
        }
        columns
    }

    fn sample(&mut self, sample: &Sample, at: Duration) {
        let Some(started) = self.started else {
            return;
        };
        let channels = sample
            .sensors
            .value()
            .map(|sensors| sensors.by_id())
            .unwrap_or_default();
        if self.columns.is_none() {
            let columns = self.columns_of(&channels);
            let mut header = String::from("seconds,clock_mean_khz");
            for column in &columns {
                header.push(',');
                header.push_str(&column.name());
            }
            header.push('\n');
            self.columns = Some(columns);
            self.send_sample(header.into_bytes(), true);
        }
        let clocks: Vec<u64> = sample
            .clocks
            .value()
            .and_then(|clocks| clocks.cpus.value())
            .map(|cpus| {
                cpus.iter()
                    .filter_map(|clock| clock.current.value().map(|current| current.khz))
                    .collect()
            })
            .unwrap_or_default();
        let mean = u64::try_from(clocks.len())
            .ok()
            .filter(|count| *count > 0)
            .map(|count| clocks.iter().sum::<u64>() / count);
        let mut row = format!(
            "{},{}",
            at.saturating_sub(started).as_secs(),
            mean.map(|mean| mean.to_string()).unwrap_or_default()
        );
        let sensors = sample.sensors.value();
        for column in self.columns.iter().flatten() {
            row.push(',');
            let value = column.value(&channels, sensors);
            if let Some(value) = value {
                row.push_str(&value.to_string());
            }
        }
        row.push('\n');
        self.samples_written += 1;
        let flush = self.samples_written.is_multiple_of(SAMPLES_PER_FLUSH);
        self.send_sample(row.into_bytes(), flush);
    }

    fn send_sample(&mut self, line: Vec<u8>, flush: bool) {
        // Behind kept lines a sample waits for nothing: it is dropped.
        if !self.pending.is_empty() {
            self.dropped_samples += 1;
            return;
        }
        match self.sender.try_send(Message::Samples { line, flush }) {
            Ok(()) => {}
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => {
                self.dropped_samples += 1;
            }
        }
    }

    /// Keeps a journal line for the writer: a routine line or an error past its bound is dropped
    /// and counted, never a line kept [`Keep::Always`].
    fn line(&mut self, line: &Line, sync: bool, keep: Keep) {
        match serde_json::to_vec(line) {
            Ok(mut bytes) => {
                bytes.push(b'\n');
                let room = match keep {
                    Keep::Routine => self.routine_kept < KEPT,
                    Keep::Error => self.errors_kept < ERROR_CAP,
                    Keep::Always => true,
                };
                if room {
                    self.keep(Message::Journal { line: bytes, sync }, keep);
                } else {
                    self.dropped_lines += 1;
                }
            }
            Err(error) => tracing::warn!(%error, "a journal line could not be serialised"),
        }
    }

    fn keep(&mut self, message: Message, keep: Keep) {
        match keep {
            Keep::Routine => self.routine_kept += 1,
            Keep::Error => self.errors_kept += 1,
            Keep::Always => {}
        }
        self.pending.push_back((message, keep));
    }

    /// Hands the kept lines to the writer, as many as it takes now.
    fn flush(&mut self) {
        while let Some((message, keep)) = self.pending.pop_front() {
            match self.sender.try_send(message) {
                Ok(()) => match keep {
                    Keep::Routine => self.routine_kept -= 1,
                    Keep::Error => self.errors_kept -= 1,
                    Keep::Always => {}
                },
                Err(TrySendError::Full(message)) => {
                    self.pending.push_front((message, keep));
                    return;
                }
                Err(TrySendError::Disconnected(_)) => {
                    self.dropped_lines += 1 + u64::try_from(self.pending.len()).unwrap_or(u64::MAX);
                    self.pending.clear();
                    self.routine_kept = 0;
                    self.errors_kept = 0;
                    return;
                }
            }
        }
    }

    /// Waits until the writer has written everything sent so far (tests).
    #[cfg(feature = "test-util")]
    pub fn settle(&mut self) {
        while !self.pending.is_empty() {
            self.flush();
            thread::yield_now();
        }
        let (answer, answered) = mpsc::channel();
        if self.sender.send(Message::Settle(answer)).is_ok() {
            let _settled = answered.recv();
        }
    }

    /// Ends the record once the run is over: the last lines and `result.json` within `bound`.
    /// The record's lock is released whatever happens; a writer still busy past the bound is left
    /// to finish, and may publish `result.json` later with the verdict returned here: the
    /// returned [`WriterDone`] resolves when it has exited.
    ///
    /// [`Finished::saved`] is [`SaveError::NotOver`] before the run's end,
    /// [`SaveError::NotWithin`] when the writer did not finish within `bound`, and
    /// [`SaveError::Failed`] when a write failed. The verdict is in [`Recorder::state`] either way.
    pub fn finish(mut self, bound: Duration) -> Finished {
        let lock = self.lock.take();
        let saved = self.save(bound);
        drop(lock);
        let writer = WriterDone(self.writer.take());
        // Dropping the recorder closes the writer's channel: a writer that took no result ends
        // once it has written what it holds.
        drop(self);
        Finished { saved, writer }
    }

    /// Leaves the record as a machine that froze leaves it, for the demo's "Freeze the Machine":
    /// every line taken so far is handed to the writer and the journal synced after them, the live
    /// lock is released, and no `result.json` is written, so the record loads as
    /// [`Status::WithoutResult`] with the state of its journal ended as interrupted. A session
    /// never calls it. The returned [`WriterDone`] resolves once the writer has written them: whoever
    /// reuses or deletes the record's directory waits for it.
    #[cfg(feature = "demo")]
    #[must_use]
    pub fn abandon(mut self) -> WriterDone {
        // An empty line that only syncs the journal, after everything kept.
        self.keep(
            Message::Journal {
                line: Vec::new(),
                sync: true,
            },
            Keep::Always,
        );
        while let Some((message, _)) = self.pending.pop_front() {
            // The writer's end is its failure, logged by it; nothing is left to hand it then.
            if self.sender.send(message).is_err() {
                break;
            }
        }
        drop(self.lock.take());
        let writer = WriterDone(self.writer.take());
        // Dropping the recorder closes the writer's channel: it ends once it has written them.
        drop(self);
        writer
    }

    fn save(&mut self, bound: Duration) -> Result<Outcome, SaveError> {
        let Some(outcome) = self.state.outcome().cloned() else {
            return Err(SaveError::NotOver);
        };
        let result = ResultFile {
            format: FORMAT,
            outcome: outcome.clone(),
            steps: self.state.steps(),
            counts: self.state.counts(),
        };
        let bytes = serde_json::to_vec_pretty(&result)
            .map_err(|error| SaveError::Failed(error.to_string()))?;
        self.keep(Message::Result(bytes), Keep::Always);
        // The writer is given the bound in slices of this; the time is counted in slices, not
        // read from a clock, so that the bound holds while the writer is stuck.
        let slice = Duration::from_millis(10);
        let mut waited = Duration::ZERO;
        while !self.pending.is_empty() {
            self.flush();
            if self.pending.is_empty() {
                break;
            }
            if waited >= bound {
                return Err(SaveError::NotWithin(bound));
            }
            thread::sleep(slice);
            waited += slice;
        }
        match self.done.recv_timeout(bound.saturating_sub(waited)) {
            Ok(Ok(())) => Ok(outcome),
            Ok(Err(reason)) => Err(SaveError::Failed(reason)),
            Err(RecvTimeoutError::Timeout) => Err(SaveError::NotWithin(bound)),
            Err(RecvTimeoutError::Disconnected) => {
                Err(SaveError::Failed("the writer ended".to_owned()))
            }
        }
    }
}

/// Makes the record's directory durably: `runs/<start>` (`-2` and on when taken), with the lock
/// file, held from the moment it exists so that the record is never seen as an ended one, then
/// `run.json`, an empty journal and `samples.csv`, all synced, then the directory and `runs`
/// synced. The directory and its held lock.
fn make_directory(runs: &Path, info: &RunInfo) -> io::Result<(PathBuf, File)> {
    fs::create_dir_all(runs)?;
    let base = info.started_unix_ms.to_string();
    let mut directory = runs.join(&base);
    let mut suffix = 2_u32;
    loop {
        match fs::create_dir(&directory) {
            Ok(()) => break,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                directory = runs.join(format!("{base}-{suffix}"));
                suffix += 1;
            }
            Err(error) => return Err(error),
        }
    }
    // Nobody holds the lock of a directory just made: taking it cannot fail but for an error.
    let lock = File::create(directory.join(LIVE))?;
    rustix::fs::flock(&lock, FlockOperation::NonBlockingLockExclusive)?;
    let bytes = serde_json::to_vec_pretty(info).map_err(io::Error::other)?;
    let mut run = File::create(directory.join(RUN))?;
    run.write_all(&bytes)?;
    run.sync_all()?;
    for name in [JOURNAL, SAMPLES] {
        File::create(directory.join(name))?.sync_all()?;
    }
    lock.sync_all()?;
    sync_dir(&directory)?;
    sync_dir(runs)?;
    Ok((directory, lock))
}

/// What a record says about its run.
#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// A live run holds it.
    Live,
    /// The run ended and its verdict was saved.
    Ended(Box<ResultFile>),
    /// No live run holds it and it has no readable verdict: the run was cut (the state's outcome
    /// says Interrupted, or Failed "then interrupted").
    WithoutResult,
}

/// A record read back.
#[derive(Clone, Debug)]
pub struct Loaded {
    /// `run.json`.
    pub info: RunInfo,
    /// What it says.
    pub status: Status,
    /// The journal replayed; for a record without a result, ended as interrupted at its last line.
    pub state: RunState,
    /// The last checkpoint.
    pub last: Option<Checkpoint>,
    /// The time of the journal's last valid line, on the run's clock.
    pub last_at: Option<Duration>,
    /// Lines past the valid prefix (a cut or unreadable tail), ignored.
    pub ignored_lines: usize,
}

/// Why a record cannot be read.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    /// A file cannot be read.
    #[error("{path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// `run.json` does not parse.
    #[error("{path}: {source}")]
    Run {
        /// The file.
        path: PathBuf,
        /// Why.
        source: serde_json::Error,
    },
}

/// Reads a record: `result.json` is authoritative when present and parseable, else the valid
/// prefix of the journal is, replayed and ended as interrupted at its last line when no live run
/// holds the record.
///
/// # Errors
///
/// `run.json` or the journal cannot be read, or `run.json` does not parse.
pub fn load(directory: &Path) -> Result<Loaded, LoadError> {
    let read = |name: &str| -> Result<Option<Vec<u8>>, LoadError> {
        let path = directory.join(name);
        match File::open(&path) {
            Ok(file) => {
                let mut bytes = Vec::new();
                file.take(MAX_FILE)
                    .read_to_end(&mut bytes)
                    .map_err(|source| LoadError::Io { path, source })?;
                Ok(Some(bytes))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(source) => Err(LoadError::Io { path, source }),
        }
    };
    let run_path = directory.join(RUN);
    let run = read(RUN)?.ok_or_else(|| LoadError::Io {
        path: run_path.clone(),
        source: io::ErrorKind::NotFound.into(),
    })?;
    let info: RunInfo = serde_json::from_slice(&run).map_err(|source| LoadError::Run {
        path: run_path,
        source,
    })?;
    let journal = read(JOURNAL)?.unwrap_or_default();
    let mut state = RunState::new(info.setup.clone());
    let mut last = None;
    let mut last_at = None;
    let mut ignored_lines = 0;
    let mut lines = journal.split_inclusive(|byte| *byte == b'\n');
    for line in lines.by_ref() {
        let parsed = line
            .strip_suffix(b"\n")
            .and_then(|line| serde_json::from_slice::<Line>(line).ok());
        let Some(parsed) = parsed else {
            ignored_lines = 1;
            break;
        };
        match parsed {
            Line::Event(event) => {
                last_at = Some(event.at);
                state.apply(&event);
            }
            Line::Checkpoint(checkpoint) => {
                last_at = Some(checkpoint.at);
                last = Some(checkpoint);
            }
        }
    }
    ignored_lines += lines.count();
    let result = read(RESULT)?.and_then(|bytes| serde_json::from_slice::<ResultFile>(&bytes).ok());
    let status = if is_live(directory) {
        Status::Live
    } else if let Some(result) = result {
        Status::Ended(Box::new(result))
    } else {
        state.apply(&RunEvent {
            generation: 0,
            at: last_at.unwrap_or_default(),
            kind: EventKind::Interrupted,
        });
        Status::WithoutResult
    };
    Ok(Loaded {
        info,
        status,
        state,
        last,
        last_at,
        ignored_lines,
    })
}

/// Whether a live run holds the record: its lock cannot be taken.
fn is_live(directory: &Path) -> bool {
    File::open(directory.join(LIVE)).is_ok_and(|lock| {
        rustix::fs::flock(&lock, FlockOperation::NonBlockingLockShared) == Err(Errno::WOULDBLOCK)
    })
}
