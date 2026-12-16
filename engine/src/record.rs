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
//! valid prefix of the journal, replayed. [`list`], [`delete`] and [`retain`] keep the records as
//! a history; [`events`] and [`samples`] read a past run back for its result page.
//!
//! Everything the recorder takes that becomes a line, of the journal or of `samples.csv`, is given
//! the next number of one counter (`seq`) as it is taken, so a past run's events and samples can
//! be put back in the order they came in; a number missing is an item that was dropped.

mod export;
mod history;
mod private;
mod read;
mod row;

pub use self::{
    export::{Privacy, export},
    history::{
        DeleteError, Deleted, Entry, Keep, Standing, Summary, delete, is_run_name, is_writing,
        list, retain,
    },
    private::{ModuleSerial, RunPrivate, private},
    read::{Events, MAX_READ, SampleRow, Samples, events, samples, validate_events},
    row::{Clock, CpuLatest, Latest, LatestCpu, OwnSensors, Row, SampleReader, Throttled},
};

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fmt,
    fs::{self, File, OpenOptions},
    io::{self, BufWriter, Write},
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
    topology::CoreKinds,
};
use rustix::{fs::FlockOperation, io::Errno};

use crate::{
    cooling::CoolingResult,
    safety::{Safety, package_sensors, package_temperature},
    sequence::{BuiltIn, OnFailure},
    session::LastStepCooling,
    state::{Counts, ERROR_CAP, Outcome, RunState, Setup, StepState},
    supervisor::{EventKind, FirstError, RunEvent},
    test::{Kind, Test},
};

/// The version of every file of a record.
pub const FORMAT: u32 = 1;

/// How often the journal gets a checkpoint, synced: the last values a frozen run leaves.
pub const CHECKPOINT: Duration = Duration::from_secs(10);

/// The columns of `samples.csv` before the sensors'. `seconds` into the run and the mean clock in
/// kHz; then, absent in older records, the time on the run's clock in ms, the line's number
/// (`seq`), the highest clock, the mean clocks of the performance and of the efficiency cores of a
/// processor with two kinds, and the throttle events and time in ms counted since the run's first
/// reading of them. A cell left empty has no value.
pub const SAMPLES_HEADER: &str = "seconds,clock_mean_khz,ms,seq,clock_highest_khz,\
     clock_performance_khz,clock_efficiency_khz,throttle_events,throttle_ms";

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
enum Backlog {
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
/// The writer's lease: held from the start until the writer's last write, which can come after
/// the live lock is released (a late `result.json`). A record without it was written before it
/// was kept.
pub const WRITER: &str = "writer.lock";
/// The run's private values ([`RunPrivate`]), readable by the user alone; absent in a record
/// written before they were kept.
pub const PRIVATE: &str = "private.json";

/// The profile whose records these are: a development build keeps its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    /// `com.leinardi.Cautes`.
    Default,
    /// `com.leinardi.Cautes.Devel`.
    Development,
}

/// The name of the application's directory under an XDG home: `cautes`, or `cautes-devel` for a
/// development build, so that the two builds keep their files apart.
#[must_use]
pub const fn app_dir_name(profile: Profile) -> &'static str {
    match profile {
        Profile::Default => "cautes",
        Profile::Development => "cautes-devel",
    }
}

/// `$XDG_DATA_HOME/cautes/runs`, or `cautes-devel` for a development build.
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
    /// Cautes and the engines, by name.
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
    /// The test or the sequence as the user defined it, which a new start plans from ("Run
    /// Again"); `None` in a record written before it was kept, or when what it holds is not a
    /// valid definition (the rest of the record still loads).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "lenient_definition"
    )]
    pub definition: Option<Definition>,
}

/// A definition read back: `None` when it does not hold a valid one.
fn lenient_definition<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Definition>, D::Error> {
    let value = <serde_json::Value as serde::Deserialize>::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).ok())
}

/// What a run was asked to be: the input its start planned from. Its setup cannot rebuild it (a
/// layout keeps only the CPUs chosen, the memory test's leaves out the memory asked for, a skipped
/// step keeps none).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Definition {
    /// The steps: one test, or a sequence's runs, each with its options as chosen.
    pub tests: Vec<Test>,
    /// What a failed step does to a sequence.
    pub on_failure: OnFailure,
}

impl RunInfo {
    /// The logical CPUs of the efficiency cores of the machine the run ran on, on a processor with
    /// two kinds ([`machine::topology::CoreKinds::efficiency_cpus`]); none when its snapshot does
    /// not tell.
    #[must_use]
    pub fn efficiency(&self) -> BTreeSet<u32> {
        self.snapshot
            .get("topology")
            .and_then(|topology| topology.get("kinds"))
            .and_then(|kinds| serde_json::from_value::<Reading<CoreKinds>>(kinds.clone()).ok())
            .and_then(|kinds| kinds.value().map(CoreKinds::efficiency_cpus))
            .unwrap_or_default()
    }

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
    /// Each logical CPU's last clock and load, at the end of a step; absent in older records.
    Latest(Latest),
}

/// A journal line as written: the line's fields and its number in the order of everything the
/// recorder took (`seq`), which a record written before the numbers were kept lacks.
#[derive(serde::Serialize)]
struct NumberedRef<'line> {
    seq: u64,
    #[serde(flatten)]
    line: &'line Line,
}

/// What the recorder had to drop because its writer was behind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Dropped {
    /// Lines of `samples.csv`.
    pub samples: u64,
    /// Lines of the journal.
    pub lines: u64,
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
    /// What the recorder dropped; absent in a record written before it was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dropped: Option<Dropped>,
    /// The cooling result of a run whose last step is a Cooling test that completed; absent
    /// otherwise, and in a record written before it was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooling: Option<CoolingResult>,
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
    sink: Box<dyn Sink>,
    lease: File,
    messages: &Receiver<Message>,
    done: &mpsc::Sender<Result<(), String>>,
) {
    write_all(sink, messages, done);
    // The lease ends after the writer's last write: the sink, and its buffered samples, are gone.
    drop(lease);
}

fn write_all(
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
    /// A channel of the first sample: its identity, and its position among the channels of that
    /// identity.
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
    pending: VecDeque<(Message, Backlog)>,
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
    /// What becomes of each sample.
    reader: SampleReader,
    samples_written: u32,
    /// The number the next line taken gets.
    seq: u64,
    /// The cooling analysis of the run's last step, when it is a Cooling test.
    cooling: Option<LastStepCooling>,
    /// Whether a full channel waits for the writer instead of dropping (the demo's records).
    lossless: bool,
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
    /// runs and whole: built under a staging name with its live lock and its writer's lease held,
    /// `run.json`, `private` as `private.json`, an empty journal and `samples.csv` synced, then
    /// renamed into the history and `runs` synced. The lease moves into the writer thread, which
    /// lets it go after its last write.
    ///
    /// # Errors
    ///
    /// The directory or a file cannot be made, written or synced.
    pub fn create(runs: &Path, info: &RunInfo, private: &RunPrivate) -> io::Result<Self> {
        let made = make_directory(runs, info, private, |_| {})?;
        let sink = FileSink::open(&made.directory).map(|sink| Box::new(sink) as Box<dyn Sink>);
        Self::start(made, info, sink)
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
        private: &RunPrivate,
        sink: impl FnOnce(&Path) -> io::Result<Box<dyn Sink>>,
    ) -> io::Result<Self> {
        let made = make_directory(runs, info, private, |_| {})?;
        let sink = sink(&made.directory);
        Self::start(made, info, sink)
    }

    /// The same as [`Recorder::create`], calling `pause` with the record's directory while it is
    /// being made, its locks held, before `run.json` is written (tests: a start held up there).
    ///
    /// # Errors
    ///
    /// As [`Recorder::create`].
    #[cfg(feature = "test-util")]
    pub fn create_paused(
        runs: &Path,
        info: &RunInfo,
        private: &RunPrivate,
        pause: impl FnOnce(&Path),
    ) -> io::Result<Self> {
        let made = make_directory(runs, info, private, pause)?;
        let sink = FileSink::open(&made.directory).map(|sink| Box::new(sink) as Box<dyn Sink>);
        Self::start(made, info, sink)
    }

    /// Starts the writer of the record `made` on `sink`; a sink that could not be opened, or a
    /// writer that could not be spawned, withdraws the record while its locks are still held.
    fn start(made: Made, info: &RunInfo, sink: io::Result<Box<dyn Sink>>) -> io::Result<Self> {
        let Made {
            directory,
            live,
            lease,
        } = made;
        let sink = match sink {
            Ok(sink) => sink,
            Err(error) => {
                withdraw(&directory);
                return Err(error);
            }
        };
        let (sender, messages) = mpsc::sync_channel(CHANNEL);
        let (finished, done) = mpsc::channel();
        // The lease moves into the writer, locked since the record was made: from the start to the
        // writer's last write, one of the two locks is always held. A writer that cannot be spawned
        // hands the lease back with its closure, dropped after the record is withdrawn.
        let spawned = thread::Builder::new()
            .name("cautes-record".to_owned())
            .spawn(move || write_loop(sink, lease, &messages, &finished));
        let writer = match spawned {
            Ok(writer) => writer,
            Err(error) => {
                withdraw(&directory);
                return Err(error);
            }
        };
        Ok(Self {
            directory,
            lock: Some(live),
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
            reader: SampleReader::new(
                OwnSensors::of(&info.sensors()),
                info.efficiency(),
                info.setup.cores.clone(),
            ),
            samples_written: 0,
            seq: 0,
            cooling: None,
            lossless: false,
        })
    }

    /// Makes the recorder wait for its writer when the channel is full, instead of dropping a
    /// sample or keeping a line back: the demo's player hands on the events of a step at once
    /// when it skips ahead, and its record has to read back to what it showed live. A session
    /// never calls it, as a run's engines must never wait on the disk.
    #[cfg(feature = "demo")]
    pub const fn lossless(&mut self) {
        self.lossless = true;
    }

    /// The record's directory.
    #[must_use]
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// Keeps the cooling analysis of the run's last step, fed every event recorded from now on,
    /// and writes its result into `result.json`.
    pub fn analyse_cooling(&mut self, cooling: LastStepCooling) {
        self.cooling = Some(cooling);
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
        if let Some(cooling) = &mut self.cooling {
            cooling.observe(event);
        }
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
                    self.line(&Line::Event(progress), false, Backlog::Always);
                }
                if event.kind == EventKind::Finished && !self.reader.latest().is_empty() {
                    let latest = Latest::of(event.at, self.reader.latest());
                    self.line(&Line::Latest(latest), false, Backlog::Always);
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
                        self.line(&Line::Event(tally), false, Backlog::Always);
                    }
                }
                self.line(&Line::Event(event.clone()), true, Backlog::Always);
            }
            EventKind::Error(_) => self.line(&Line::Event(event.clone()), true, Backlog::Error),
            EventKind::Stopping(_) | EventKind::Aborted(_) | EventKind::Settled(_) => {
                self.line(&Line::Event(event.clone()), true, Backlog::Always);
            }
            EventKind::Started => self.line(&Line::Event(event.clone()), false, Backlog::Always),
            EventKind::EngineStarted { .. }
            | EventKind::TurnStarted { .. }
            | EventKind::TurnEnded { .. }
            | EventKind::MemoryPreparing { .. }
            | EventKind::MemoryTaken { .. }
            | EventKind::MemoryRound { .. }
            | EventKind::Throttled { .. }
            | EventKind::SwitchedToBattery => {
                self.line(&Line::Event(event.clone()), false, Backlog::Routine);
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
            self.line(&Line::Event(progress), false, Backlog::Routine);
        }
        let checkpoint = self.last_values(at);
        self.line(&Line::Checkpoint(checkpoint), true, Backlog::Routine);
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
            let mut header = String::from(SAMPLES_HEADER);
            for column in &columns {
                header.push(',');
                header.push_str(&column.name());
            }
            header.push('\n');
            self.columns = Some(columns);
            // The header is kept like a line that is never dropped: without it no row reads back.
            self.keep(
                Message::Samples {
                    line: header.into_bytes(),
                    flush: true,
                },
                Backlog::Always,
            );
        }
        let row = self.reader.read(sample);
        let seq = self.next_seq();
        let cell = |value: Option<u64>| value.map(|value| value.to_string()).unwrap_or_default();
        let mut line = format!(
            "{},{},{},{seq},{},{},{},{},{}",
            at.saturating_sub(started).as_secs(),
            cell(row.clock.mean),
            u64::try_from(at.as_millis()).unwrap_or(u64::MAX),
            cell(row.clock.highest),
            cell(row.clock.performance),
            cell(row.clock.efficiency),
            cell(row.throttled.map(|throttled| throttled.events)),
            cell(row.throttled.map(|throttled| {
                u64::try_from(throttled.time.as_millis()).unwrap_or(u64::MAX)
            })),
        );
        let sensors = sample.sensors.value();
        for column in self.columns.iter().flatten() {
            line.push(',');
            if let Some(value) = column.value(&channels, sensors) {
                let _infallible = write!(line, "{value}");
            }
        }
        line.push('\n');
        self.samples_written += 1;
        let flush = self.samples_written.is_multiple_of(SAMPLES_PER_FLUSH);
        self.send_sample(line.into_bytes(), flush);
    }

    /// The number the next line taken gets.
    const fn next_seq(&mut self) -> u64 {
        let seq = self.seq;
        self.seq = self.seq.saturating_add(1);
        seq
    }

    fn send_sample(&mut self, line: Vec<u8>, flush: bool) {
        self.flush();
        if self.lossless {
            if self.sender.send(Message::Samples { line, flush }).is_err() {
                self.dropped_samples += 1;
            }
            return;
        }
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
    /// and counted, never a line kept [`Backlog::Always`].
    fn line(&mut self, line: &Line, sync: bool, keep: Backlog) {
        let seq = self.next_seq();
        match serde_json::to_vec(&NumberedRef { seq, line }) {
            Ok(mut bytes) => {
                bytes.push(b'\n');
                let room = match keep {
                    Backlog::Routine => self.routine_kept < KEPT,
                    Backlog::Error => self.errors_kept < ERROR_CAP,
                    Backlog::Always => true,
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

    fn keep(&mut self, message: Message, keep: Backlog) {
        match keep {
            Backlog::Routine => self.routine_kept += 1,
            Backlog::Error => self.errors_kept += 1,
            Backlog::Always => {}
        }
        self.pending.push_back((message, keep));
    }

    /// Hands the kept lines to the writer, as many as it takes now.
    fn flush(&mut self) {
        while let Some((message, keep)) = self.pending.pop_front() {
            let sent = if self.lossless {
                self.sender
                    .send(message)
                    .map_err(|mpsc::SendError(message)| TrySendError::Disconnected(message))
            } else {
                self.sender.try_send(message)
            };
            match sent {
                Ok(()) => match keep {
                    Backlog::Routine => self.routine_kept -= 1,
                    Backlog::Error => self.errors_kept -= 1,
                    Backlog::Always => {}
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
            Backlog::Always,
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
            dropped: Some(Dropped {
                samples: self.dropped_samples,
                lines: self.dropped_lines,
            }),
            cooling: self.cooling.as_ref().and_then(LastStepCooling::result),
        };
        let bytes = serde_json::to_vec_pretty(&result)
            .map_err(|error| SaveError::Failed(error.to_string()))?;
        self.keep(Message::Result(bytes), Backlog::Always);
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

/// A record just made: its directory, its live lock and its writer's lease, both held.
struct Made {
    directory: PathBuf,
    live: File,
    lease: File,
}

/// Makes the record's directory so that it appears whole: under the history's lock, held shared,
/// it is built as `runs/.creating-<name>` (the live lock and the writer's lease taken, then
/// `run.json`, `private.json`, an empty journal and `samples.csv`, all synced), then renamed to
/// `runs/<name>` without replacing anything and `runs` synced. The name is the start
/// (`-2` and on when taken). `before_run` is called with the directory being made, before
/// `run.json` is written. What a failed start leaves is removed by the next [`list`] that finds
/// its live lock free.
fn make_directory(
    runs: &Path,
    info: &RunInfo,
    private: &RunPrivate,
    before_run: impl FnOnce(&Path),
) -> io::Result<Made> {
    fs::create_dir_all(runs)?;
    let _history = history::lock(runs, history::Hold::Shared)?;
    let base = info.started_unix_ms.to_string();
    let mut names = std::iter::once(base.clone()).chain((2_u32..).map(|n| format!("{base}-{n}")));
    let mut next = || names.next().unwrap_or_default();
    let (mut name, staging) = loop {
        let name = next();
        if fs::symlink_metadata(runs.join(&name)).is_ok() {
            continue;
        }
        let staging = runs.join(format!("{}{name}", history::CREATING));
        match fs::create_dir(&staging) {
            Ok(()) => break (name, staging),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    };
    let made = fill(&staging, info, private, before_run);
    let (live, lease) = match made {
        Ok(locks) => locks,
        Err(error) => {
            let _left = fs::remove_dir_all(&staging);
            return Err(error);
        }
    };
    loop {
        match publish(&staging, &runs.join(&name)) {
            Ok(()) => break,
            Err(Errno::EXIST | Errno::NOTEMPTY) => name = next(),
            Err(error) => {
                let _left = fs::remove_dir_all(&staging);
                return Err(error.into());
            }
        }
    }
    let directory = runs.join(name);
    if let Err(error) = sync_dir(runs) {
        withdraw(&directory);
        return Err(error);
    }
    Ok(Made {
        directory,
        live,
        lease,
    })
}

/// Renames the record being made in `staging` to `target` without replacing anything. A file
/// system that takes no flags on a rename (NFS, eCryptfs: `EINVAL`; a kernel without
/// `renameat2`: `ENOSYS`) gets a plain rename, still under the history's lock: a directory is
/// never renamed onto one that holds anything (`ENOTEMPTY` or `EEXIST`), and a record always
/// holds its files, so a name taken meanwhile is still refused.
fn publish(staging: &Path, target: &Path) -> Result<(), Errno> {
    match rustix::fs::renameat_with(
        rustix::fs::CWD,
        staging,
        rustix::fs::CWD,
        target,
        rustix::fs::RenameFlags::NOREPLACE,
    ) {
        Err(Errno::INVAL | Errno::NOSYS) => rustix::fs::rename(staging, target),
        outcome => outcome,
    }
}

/// Takes a record that was published but could not be started out of the history and removes it,
/// while its caller still holds its locks: a start that failed leaves no record to list as
/// interrupted.
fn withdraw(directory: &Path) {
    let (Some(runs), Some(name)) = (directory.parent(), directory.file_name()) else {
        return;
    };
    let deleting = runs.join(format!("{}{}", history::DELETING, name.to_string_lossy()));
    let removed = fs::rename(directory, &deleting).and_then(|()| fs::remove_dir_all(&deleting));
    if let Err(error) = removed {
        tracing::warn!(
            "The record {} of a start that failed could not be removed: {error}",
            directory.display()
        );
    }
}

/// Fills the record being made in `staging`: the live lock and the writer's lease, taken (nobody
/// else can hold them in a directory just made), then the files, synced.
fn fill(
    staging: &Path,
    info: &RunInfo,
    private: &RunPrivate,
    before_run: impl FnOnce(&Path),
) -> io::Result<(File, File)> {
    let live = File::create(staging.join(LIVE))?;
    rustix::fs::flock(&live, FlockOperation::NonBlockingLockExclusive)?;
    let lease = File::create(staging.join(WRITER))?;
    rustix::fs::flock(&lease, FlockOperation::NonBlockingLockExclusive)?;
    before_run(staging);
    let bytes = serde_json::to_vec_pretty(info).map_err(io::Error::other)?;
    let mut run = File::create(staging.join(RUN))?;
    run.write_all(&bytes)?;
    run.sync_all()?;
    private::write(staging, private)?;
    for name in [JOURNAL, SAMPLES] {
        File::create(staging.join(name))?.sync_all()?;
    }
    live.sync_all()?;
    lease.sync_all()?;
    sync_dir(staging)?;
    Ok((live, lease))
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
/// prefix of the journal is (at most [`MAX_READ`] of it, every line checked as
/// [`validate_events`] checks it), replayed and ended as interrupted at its last line when no live
/// run holds the record.
///
/// # Errors
///
/// `run.json` or the journal cannot be read, or `run.json` does not parse.
pub fn load(directory: &Path) -> Result<Loaded, LoadError> {
    let info = read::read_info(directory)?;
    let result = read::read_result(directory)?;
    let journal = read::read_journal(directory, &info, result.as_ref())?;
    let mut state = RunState::new(info.setup.clone());
    let mut last = None;
    let mut last_at: Option<Duration> = None;
    for line in journal.lines {
        let at = match line {
            Line::Event(event) => {
                state.apply(&event);
                event.at
            }
            Line::Checkpoint(checkpoint) => {
                let at = checkpoint.at;
                last = Some(checkpoint);
                at
            }
            Line::Latest(latest) => latest.at,
        };
        last_at = Some(last_at.map_or(at, |last_at| last_at.max(at)));
    }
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
        ignored_lines: journal.ignored_lines,
    })
}

/// Whether a live run holds the record in `directory`: its lock cannot be taken.
#[must_use]
pub fn is_live(directory: &Path) -> bool {
    history::is_held(directory, LIVE)
}
