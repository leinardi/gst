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

//! Version 1 of the sequence file: TOML, one file per sequence of the user's own in
//! `$XDG_CONFIG_HOME/gst/sequences/` (architecture.md, "Persistence", has the schema).
//!
//! A file is read with a size cap; an unknown key is rejected with its path, and so is a key that
//! does not apply to the step's test. A step stores only what differs from its test's defaults.
//! A file that does not load is the caller's to keep and report: nothing here rewrites it. Writes
//! replace the file atomically.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read as _, Write as _},
    path::Path,
    process,
    sync::atomic::{AtomicU64, Ordering},
};

use machine::{
    cpulist::{CpuList, ParseCpuListError},
    sensors::SensorId,
};

use super::{OnFailure, Repeat, Sequence, SequenceError};
use crate::test::{
    ComputationSize, CoolingMaximum, CoreByCoreOptions, CoreOrder, CoreRef, CoreThreads, CoreTime,
    CpuChoice, InstructionSet, Kind, Length, MemoryOptions, MemorySize, Minutes, OptionError,
    Options, Pattern, Patterns, Processor, Rounds, SettleSensor, Test, Threads,
};

/// The version of the format this build reads and writes.
pub const FORMAT: i64 = 1;

/// The largest file read: a sequence of [`super::MAX_STEPS`] steps with every option takes about
/// 40 KiB.
pub const MAX_BYTES: u64 = 64 * 1024;

const MIB_PER_HALF_GIB: u64 = 512;

/// Why a sequence file did not load.
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    /// It could not be read.
    #[error("cannot read the file: {0}")]
    Io(#[from] io::Error),
    /// It is larger than [`MAX_BYTES`].
    #[error("the file is larger than {MAX_BYTES} bytes")]
    TooLarge,
    /// It is not UTF-8 text.
    #[error("the file is not text")]
    NotText,
    /// It is not TOML.
    #[error("the file is not valid TOML: {0}")]
    Syntax(String),
    /// It has no `format` number.
    #[error("the file has no format number")]
    NoFormat,
    /// It was written by a newer GST.
    #[error("the file has format {0}, newer than this version of GST reads")]
    Future(i64),
    /// Its format number is not one GST ever wrote.
    #[error("the file has format {0}, which no version of GST writes")]
    UnknownFormat(i64),
    /// A key is unknown, has the wrong type or does not apply.
    #[error("{path}: {message}")]
    Field {
        /// Where, as `step[1].rounds`.
        path: String,
        /// What is wrong.
        message: String,
    },
}

impl ReadError {
    fn field(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Field {
            path: path.into(),
            message: message.into(),
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SequenceFile {
    format: i64,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repeat: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    when_a_step_fails: Option<OnFailure>,
    #[serde(default)]
    step: Vec<StepFile>,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct StepFile {
    test: Option<Kind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    minutes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rounds: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    until_stopped: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    computation_size: Option<ComputationSize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    instruction_set: Option<InstructionSet>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cpus: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    time_on_each_core_seconds: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    order: Option<CoreOrder>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    threads_per_core: Option<CoreThreads>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    skip_cores: Option<Vec<CoreRef>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    memory_mib: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    memory_threads: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    patterns: Option<Vec<Pattern>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    maximum_minutes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    settle_sensor: Option<SensorFile>,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SensorFile {
    driver: String,
    device: String,
    channel: String,
}

/// Which keys of a step apply to which kinds.
fn applies(key: &str, kind: Kind) -> bool {
    match key {
        "minutes" | "until_stopped" => kind != Kind::Cooling,
        "rounds" => kind.has_rounds(),
        "computation_size" | "instruction_set" => matches!(
            kind,
            Kind::AllCores | Kind::CoreByCore | Kind::ProcessorAndMemory
        ),
        "cpus" => matches!(
            kind,
            Kind::AllCores | Kind::ProcessorDiagnostic | Kind::ProcessorAndMemory
        ),
        "time_on_each_core_seconds" | "order" | "threads_per_core" | "skip_cores" => {
            kind == Kind::CoreByCore
        }
        "memory_mib" => matches!(kind, Kind::Memory | Kind::ProcessorAndMemory),
        "memory_threads" | "patterns" => kind == Kind::Memory,
        "maximum_minutes" | "settle_sensor" => kind == Kind::Cooling,
        _ => false,
    }
}

impl StepFile {
    /// The keys set in this step, by name.
    fn keys(&self) -> Vec<&'static str> {
        [
            ("minutes", self.minutes.is_some()),
            ("rounds", self.rounds.is_some()),
            ("until_stopped", self.until_stopped.is_some()),
            ("computation_size", self.computation_size.is_some()),
            ("instruction_set", self.instruction_set.is_some()),
            ("cpus", self.cpus.is_some()),
            (
                "time_on_each_core_seconds",
                self.time_on_each_core_seconds.is_some(),
            ),
            ("order", self.order.is_some()),
            ("threads_per_core", self.threads_per_core.is_some()),
            ("skip_cores", self.skip_cores.is_some()),
            ("memory_mib", self.memory_mib.is_some()),
            ("memory_threads", self.memory_threads.is_some()),
            ("patterns", self.patterns.is_some()),
            ("maximum_minutes", self.maximum_minutes.is_some()),
            ("settle_sensor", self.settle_sensor.is_some()),
        ]
        .into_iter()
        .filter_map(|(key, set)| set.then_some(key))
        .collect()
    }

    /// The step's length, and for a step that runs until stopped the rounds or time it keeps
    /// (rule 17).
    fn length(&self, kind: Kind, at: &str) -> Result<(Length, Option<Length>), ReadError> {
        let minutes = self
            .minutes
            .map(|minutes| Minutes::new(minutes).map_err(invalid(at, "minutes")))
            .transpose()?
            .map(Length::Minutes);
        let rounds = self
            .rounds
            .map(|rounds| Rounds::new(rounds).map_err(invalid(at, "rounds")))
            .transpose()?
            .map(Length::Rounds);
        Ok(match (minutes, rounds, self.until_stopped) {
            (None, None, None) => (Test::default_for(kind).length(), None),
            (Some(length), None, None) | (None, Some(length), None) => (length, None),
            (None, None, Some(true)) => (Length::UntilStopped, None),
            // Until stopped, with what it keeps: rounds for the kinds that have them, else a time.
            (Some(kept), None, Some(true)) if !kind.has_rounds() => {
                (Length::UntilStopped, Some(kept))
            }
            (None, Some(kept), Some(true)) => (Length::UntilStopped, Some(kept)),
            (None, None, Some(false)) => {
                return Err(ReadError::field(
                    format!("{at}.until_stopped"),
                    "only true is meaningful; leave it out instead",
                ));
            }
            (Some(_), Some(_), _) | (Some(_), None, Some(_)) | (None, Some(_), Some(false)) => {
                return Err(ReadError::field(
                    at,
                    "one of minutes and rounds; with until_stopped, the one its test keeps",
                ));
            }
        })
    }

    fn cpu_choice(&self, at: &str) -> Result<CpuChoice, ReadError> {
        let Some(text) = &self.cpus else {
            return Ok(CpuChoice::All);
        };
        let list: CpuList = text.parse().map_err(|error: ParseCpuListError| {
            ReadError::field(format!("{at}.cpus"), error.to_string())
        })?;
        CpuChoice::only(list).map_err(invalid(at, "cpus"))
    }

    fn memory_size(&self, at: &str) -> Result<Option<MemorySize>, ReadError> {
        let Some(mib) = self.memory_mib else {
            return Ok(None);
        };
        if !mib.is_multiple_of(MIB_PER_HALF_GIB) {
            return Err(ReadError::field(
                format!("{at}.memory_mib"),
                "must be a multiple of 512",
            ));
        }
        MemorySize::from_half_gib(mib / MIB_PER_HALF_GIB)
            .map(Some)
            .map_err(invalid(at, "memory_mib"))
    }

    fn to_test(&self, at: &str) -> Result<Test, ReadError> {
        let kind = self
            .test
            .ok_or_else(|| ReadError::field(format!("{at}.test"), "missing"))?;
        for key in self.keys() {
            if !applies(key, kind) {
                return Err(ReadError::field(
                    format!("{at}.{key}"),
                    format!("does not apply to {kind}"),
                ));
            }
        }
        let option = |key: &'static str| invalid(at, key);
        let (length, kept) = self.length(kind, at)?;
        let defaults = Options::default_for(kind);
        let cpus = self.cpu_choice(at)?;
        let memory_size = self.memory_size(at)?;
        let processor = |defaults: Processor| Processor {
            size: self.computation_size.unwrap_or(defaults.size),
            instruction_set: self.instruction_set.unwrap_or(defaults.instruction_set),
            cpus: cpus.clone(),
        };
        let options = match defaults {
            Options::AllCores(defaults) => Options::AllCores(processor(defaults)),
            Options::CoreByCore {
                size,
                instruction_set,
                cores,
            } => Options::CoreByCore {
                size: self.computation_size.unwrap_or(size),
                instruction_set: self.instruction_set.unwrap_or(instruction_set),
                cores: CoreByCoreOptions {
                    time_on_each_core: self
                        .time_on_each_core_seconds
                        .map(CoreTime::from_secs)
                        .transpose()
                        .map_err(option("time_on_each_core_seconds"))?
                        .unwrap_or(cores.time_on_each_core),
                    order: self.order.unwrap_or(cores.order),
                    threads: self.threads_per_core.unwrap_or(cores.threads),
                    skip: self
                        .skip_cores
                        .clone()
                        .map_or(cores.skip, |skip| skip.into_iter().collect()),
                },
            },
            Options::ProcessorDiagnostic { .. } => Options::ProcessorDiagnostic { cpus },
            Options::Memory(defaults) => Options::Memory(MemoryOptions {
                size: memory_size,
                threads: self
                    .memory_threads
                    .map(Threads::new)
                    .transpose()
                    .map_err(option("memory_threads"))?,
                patterns: self
                    .patterns
                    .clone()
                    .map(Patterns::new)
                    .transpose()
                    .map_err(option("patterns"))?
                    .unwrap_or(defaults.patterns),
            }),
            Options::Cooling { maximum, settle } => Options::Cooling {
                maximum: self
                    .maximum_minutes
                    .map(CoolingMaximum::new)
                    .transpose()
                    .map_err(option("maximum_minutes"))?
                    .unwrap_or(maximum),
                settle: self.settle_sensor.as_ref().map_or(settle, |sensor| {
                    SettleSensor::Sensor(SensorId {
                        driver: sensor.driver.clone(),
                        device: sensor.device.clone(),
                        channel: sensor.channel.clone(),
                    })
                }),
            },
            Options::ProcessorAndMemory {
                processor: defaults,
                ..
            } => Options::ProcessorAndMemory {
                processor: processor(defaults),
                size: memory_size,
            },
        };
        let test = match kept {
            Some(kept) => Test::new(kept, options).and_then(|test| test.with_length(length)),
            None => Test::new(length, options),
        };
        test.map_err(|error| ReadError::field(at, error.to_string()))
    }

    /// The step of `test` with what differs from the defaults of its kind.
    fn from_test(test: &Test) -> Self {
        let kind = test.kind();
        let mut step = Self {
            test: Some(kind),
            ..Self::default()
        };
        if kind != Kind::Cooling && test.length() != Test::default_for(kind).length() {
            if test.length() == Length::UntilStopped {
                step.until_stopped = Some(true);
            }
            match test.kept().unwrap_or(test.length()) {
                Length::Minutes(minutes) => step.minutes = Some(u64::from(minutes.get())),
                Length::Rounds(rounds) => step.rounds = Some(u64::from(rounds.get())),
                Length::UntilStopped => {}
            }
        }
        let cpus = |choice: &CpuChoice| match choice {
            CpuChoice::All => None,
            CpuChoice::Only(list) => Some(list.to_string()),
        };
        let mib = |size: Option<MemorySize>| {
            size.map(|size| u64::from(size.half_gib()) * MIB_PER_HALF_GIB)
        };
        match (test.options(), Options::default_for(kind)) {
            (Options::AllCores(processor), Options::AllCores(defaults))
            | (
                Options::ProcessorAndMemory { processor, .. },
                Options::ProcessorAndMemory {
                    processor: defaults,
                    ..
                },
            ) => {
                step.computation_size = differs(processor.size, defaults.size);
                step.instruction_set = differs(processor.instruction_set, defaults.instruction_set);
                step.cpus = cpus(&processor.cpus);
            }
            (
                Options::CoreByCore {
                    size,
                    instruction_set,
                    cores,
                },
                Options::CoreByCore {
                    size: default_size,
                    instruction_set: default_set,
                    cores: defaults,
                },
            ) => {
                step.computation_size = differs(*size, default_size);
                step.instruction_set = differs(*instruction_set, default_set);
                step.time_on_each_core_seconds = differs(
                    cores.time_on_each_core.secs(),
                    defaults.time_on_each_core.secs(),
                );
                step.order = differs(cores.order, defaults.order);
                step.threads_per_core = differs(cores.threads, defaults.threads);
                step.skip_cores =
                    (!cores.skip.is_empty()).then(|| cores.skip.iter().copied().collect());
            }
            (Options::ProcessorDiagnostic { cpus: choice }, _) => step.cpus = cpus(choice),
            (Options::Memory(memory), _) => {
                step.memory_mib = mib(memory.size);
                step.memory_threads = memory.threads.map(|threads| u64::from(threads.get()));
                step.patterns =
                    (!memory.patterns.is_standard()).then(|| memory.patterns.as_slice().to_vec());
            }
            (Options::Cooling { maximum, settle }, _) => {
                step.maximum_minutes = differs(
                    u64::from(maximum.get()),
                    u64::from(CoolingMaximum::DEFAULT.get()),
                );
                step.settle_sensor = match settle {
                    SettleSensor::Automatic => None,
                    SettleSensor::Sensor(id) => Some(SensorFile {
                        driver: id.driver.clone(),
                        device: id.device.clone(),
                        channel: id.channel.clone(),
                    }),
                };
            }
            (
                Options::AllCores(_)
                | Options::ProcessorAndMemory { .. }
                | Options::CoreByCore { .. },
                _,
            ) => {}
        }
        if let Options::ProcessorAndMemory { size, .. } = test.options() {
            step.memory_mib = mib(*size);
        }
        step
    }
}

/// The error of an option of the step at `at`.
fn invalid(at: &str, key: &'static str) -> impl Fn(OptionError) -> ReadError {
    move |error| ReadError::field(format!("{at}.{key}"), error.to_string())
}

/// `value` when it is not `default`.
fn differs<T: PartialEq + Copy>(value: T, default: T) -> Option<T> {
    (value != default).then_some(value)
}

/// The sequence in `text`, the contents of a sequence file.
///
/// # Errors
///
/// [`ReadError`] for text that is not TOML, a missing, newer or unknown format, and an unknown,
/// mistyped or inapplicable key, with its path; and for a sequence [`Sequence::new`] refuses.
pub fn from_toml(text: &str) -> Result<Sequence, ReadError> {
    let table: toml::Table =
        toml::from_str(text).map_err(|error| ReadError::Syntax(error.to_string()))?;
    match table.get("format") {
        None => return Err(ReadError::NoFormat),
        Some(toml::Value::Integer(FORMAT)) => {}
        Some(toml::Value::Integer(format)) if *format > FORMAT => {
            return Err(ReadError::Future(*format));
        }
        Some(toml::Value::Integer(format)) => return Err(ReadError::UnknownFormat(*format)),
        Some(_) => return Err(ReadError::field("format", "must be a whole number")),
    }
    let file: SequenceFile = serde_path_to_error::deserialize(toml::Value::Table(table))
        .map_err(|error| ReadError::field(error.path().to_string(), error.inner().to_string()))?;
    let steps = file
        .step
        .iter()
        .enumerate()
        .map(|(index, step)| step.to_test(&format!("step[{index}]")))
        .collect::<Result<Vec<_>, _>>()?;
    let repeat = file
        .repeat
        .map(Repeat::new)
        .transpose()
        .map_err(|error| ReadError::field("repeat", error.to_string()))?
        .unwrap_or(Repeat::ONCE);
    Sequence::new(
        &file.name,
        steps,
        repeat,
        file.when_a_step_fails.unwrap_or_default(),
    )
    .map_err(|error| {
        let path = match error {
            SequenceError::EmptyName | SequenceError::LongName => "name",
            SequenceError::NoSteps
            | SequenceError::TooManySteps(_)
            | SequenceError::UntilStoppedNotLast(_)
            | SequenceError::NoSuchStep(_) => "step",
            SequenceError::Repeat(_) => "repeat",
        };
        ReadError::field(path, error.to_string())
    })
}

/// A sequence that could not be written as TOML.
#[derive(Debug, thiserror::Error)]
#[error("cannot write the sequence as TOML: {0}")]
pub struct WriteError(String);

/// The contents of the file for `sequence`.
///
/// # Errors
///
/// [`WriteError`] when the serializer refuses it; every field is a string, a number, an enum or
/// a table of them, so this is not expected.
pub fn to_toml(sequence: &Sequence) -> Result<String, WriteError> {
    let file = SequenceFile {
        format: FORMAT,
        name: sequence.name().to_owned(),
        repeat: (sequence.repeat() != Repeat::ONCE).then(|| u64::from(sequence.repeat().get())),
        when_a_step_fails: (sequence.on_failure() != OnFailure::GoOn)
            .then_some(sequence.on_failure()),
        step: sequence.steps().iter().map(StepFile::from_test).collect(),
    };
    toml::to_string(&file).map_err(|error| WriteError(error.to_string()))
}

/// Reads the sequence file at `path`, at most [`MAX_BYTES`].
///
/// # Errors
///
/// [`ReadError`], as [`from_toml`], and for a file that cannot be read, is too large or is not
/// text.
pub fn load(path: &Path) -> Result<Sequence, ReadError> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(ReadError::TooLarge);
    }
    let text = String::from_utf8(bytes).map_err(|_| ReadError::NotText)?;
    from_toml(&text)
}

/// Writes `sequence` to `path` by atomic replace: a temporary file of its own in the same
/// directory, synced, renamed over `path`, and the directory synced.
///
/// # Errors
///
/// The I/O error of any step. Before the rename `path` is unchanged and the temporary file is
/// removed; when only the sync of the directory fails, `path` already holds the new contents,
/// which a crash before the next sync of the directory can still lose.
pub fn save(path: &Path, sequence: &Sequence) -> io::Result<()> {
    /// Tells apart the temporary files of saves in this process.
    static SAVES: AtomicU64 = AtomicU64::new(0);
    let contents = to_toml(sequence).map_err(io::Error::other)?;
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    let temporary = dir.join(format!(
        ".{}.{}.{}.tmp",
        name.to_string_lossy(),
        process::id(),
        SAVES.fetch_add(1, Ordering::Relaxed)
    ));
    let replaced = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        fs::rename(&temporary, path)
    })();
    if let Err(error) = replaced {
        // Best effort: the temporary file is never read.
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    File::open(dir)?.sync_all()
}
