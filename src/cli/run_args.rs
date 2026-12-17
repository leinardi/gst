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

//! The run options of `cautes run` and `cautes harness run`, one parser for both (docs/architecture.md,
//! "The command line"): the Test view's options, the safety settings and where the run's files go.
//! The harness alone takes `--built-in`, `--seconds`, `--libexec`, `--runs` and `--sensors`
//! ([`Caller::Harness`]), and adds `--dry-run`, `--demo` and `--condition` of its own through
//! [`RunArgs::parse_with`].

use std::{
    collections::BTreeSet,
    fmt,
    path::{Path, PathBuf},
    str::FromStr,
    time::Duration,
};

use engine::{
    plan::Span,
    process, record, retest,
    safety::TemperaturePreference,
    sequence::{BuiltIn, file as sequence_file},
    session::{Request, SensorChoice},
    supervisor::FirstError,
    test::{
        ComputationSize, CoolingMaximum, CoreOrder, CoreRef, CoreThreads, CoreTime, CpuChoice,
        InstructionSet, Kind, Length, LoadPattern, MemorySize, Minutes, Options, Pattern, Patterns,
        Rounds, SettleSensor, Test, Threads,
    },
};
use gtk::glib;
use machine::{cpulist::CpuList, sensors::SensorId};

use crate::{
    config, paths, sensor_settings, sequences,
    start::{SafetySettings, StartInput},
    words::{cli as words, retest as retest_words},
};

/// The temperature stop a user may set, in °C (ui.md, "Safety and Errors": "Stop At").
const STOP_AT: std::ops::RangeInclusive<i64> = 50..=110;

/// Why the options do not make a run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Problem {
    /// The command line is wrong: an option unknown, missing its value, or not for the test.
    Usage(String),
    /// A file it names does not read, or names nothing.
    Failed(String),
}

impl fmt::Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(message) | Self::Failed(message) => formatter.write_str(message),
        }
    }
}

/// What to run.
#[derive(Debug, Default, PartialEq)]
pub(crate) enum What {
    #[default]
    Nothing,
    Test(Kind),
    /// One of the user's sequences: its file, or for `cautes run` its name until
    /// [`RunArgs::resolve_sequence`].
    Sequence(PathBuf),
    /// A built-in sequence.
    BuiltIn(BuiltIn),
}

/// Who parses the run options: `cautes run`, or the harness, which takes options of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Caller {
    /// `cautes run`.
    User,
    /// `cautes harness run`.
    Harness,
}

/// The run options.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct RunArgs {
    pub(crate) what: What,
    seconds: Option<u64>,
    length: Option<Length>,
    cpus: Option<CpuList>,
    memory: Option<MemorySize>,
    size: Option<ComputationSize>,
    instruction_set: Option<InstructionSet>,
    time_on_each_core: Option<CoreTime>,
    skip: Option<BTreeSet<CoreRef>>,
    order: Option<CoreOrder>,
    both_threads: bool,
    load: Option<LoadPattern>,
    threads: Option<Threads>,
    patterns: Option<Patterns>,
    settle: Option<SettleSensor>,
    maximum: Option<CoolingMaximum>,
    /// The safety settings the command line sets; the rest come from the caller's base
    /// (`RunArgs::input`).
    first_error: Option<FirstError>,
    temperature_stop: Option<bool>,
    user_limit: Option<i64>,
    stop_on_battery: Option<bool>,
    /// `--retest`: the run whose affected cores Core by Core tests again.
    retest: Option<String>,
    /// The test a retest starts from ([`RunArgs::resolve_retest`]), the options of the command
    /// line applied over it.
    base: Option<Test>,
    /// The harness's: the engines' directory, the records' directory and the sensor settings,
    /// instead of the profile's.
    pub(crate) libexec: Option<PathBuf>,
    pub(crate) runs: Option<PathBuf>,
    /// `--sensors`: the sensor settings the run starts with, instead of the profile's.
    pub(crate) sensors: Option<PathBuf>,
}

/// The value of `option`, or the usage error `wrong` gives.
fn value(value: Option<&String>, wrong: impl FnOnce() -> String) -> Result<&str, Problem> {
    value
        .map(String::as_str)
        .ok_or_else(|| Problem::Usage(wrong()))
}

/// An engine's refusal of a value, as a usage error.
fn refused(option: &str, error: &impl fmt::Display) -> Problem {
    Problem::Usage(words::option_refused(option, &error.to_string()))
}

/// A number of an option.
fn number<T: FromStr>(option: &str, value: Option<&String>) -> Result<T, Problem> {
    value
        .and_then(|value| value.parse().ok())
        .ok_or_else(|| Problem::Usage(words::takes_number(option)))
}

/// A directory or a file an option names.
fn path(
    option: &str,
    value: Option<&String>,
    wrong: fn(&str) -> String,
) -> Result<PathBuf, Problem> {
    value
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| Problem::Usage(wrong(option)))
}

/// A kind by its name: `all-cores` or `all_cores`.
pub(crate) fn kind(name: &str) -> Option<Kind> {
    serde_json::from_value(serde_json::Value::String(name.replace('-', "_"))).ok()
}

/// A value of an option by its name in the engine's serialisation, dashes or underscores.
fn named<T: serde::de::DeserializeOwned>(
    option: &str,
    value: Option<&String>,
    separator: &str,
) -> Result<T, Problem> {
    value
        .and_then(|value| {
            serde_json::from_value::<T>(serde_json::Value::String(
                value.replace(['-', '_'], separator),
            ))
            .ok()
        })
        .ok_or_else(|| Problem::Usage(words::takes_name(option)))
}

/// A load pattern by its name on the command line: `steady`, `load-and-idle` or `rapid`.
pub(crate) fn load_pattern(name: &str) -> Option<LoadPattern> {
    match name {
        "steady" => Some(LoadPattern::Steady),
        "load-and-idle" => Some(LoadPattern::LoadAndIdle),
        "rapid" => Some(LoadPattern::RapidLoadAndIdle),
        _ => None,
    }
}

/// A temperature limit in degrees Celsius with at most one decimal, as Preferences stores it
/// (`92`, `93.3`), in thousandths of a degree.
fn celsius_limit(option: &str, value: Option<&String>) -> Result<i64, Problem> {
    let wrong = || {
        Problem::Usage(words::takes_celsius(
            option,
            *STOP_AT.start(),
            *STOP_AT.end(),
        ))
    };
    let value = value.ok_or_else(wrong)?;
    let (whole, tenth) = value.split_once('.').unwrap_or((value, "0"));
    let whole: i64 = whole.parse().map_err(|_| wrong())?;
    let tenth: i64 = match tenth.as_bytes() {
        [digit @ b'0'..=b'9'] => i64::from(digit - b'0'),
        _ => return Err(wrong()),
    };
    let tenths = whole.saturating_mul(10).saturating_add(tenth);
    if !(STOP_AT.start() * 10..=STOP_AT.end() * 10).contains(&tenths) {
        return Err(wrong());
    }
    Ok(tenths * 100)
}

/// An amount of memory in GiB with at most one decimal, a multiple of 0.5: `2`, `2.5`.
fn memory_gib(option: &str, value: Option<&String>) -> Result<MemorySize, Problem> {
    let wrong = || Problem::Usage(words::takes_gib(option));
    let value = value.ok_or_else(wrong)?;
    let (whole, tenth) = value.split_once('.').unwrap_or((value, "0"));
    let whole: u64 = whole.parse().map_err(|_| wrong())?;
    let halves = match tenth {
        "0" => 0,
        "5" => 1,
        _ => return Err(wrong()),
    };
    MemorySize::from_half_gib(whole.saturating_mul(2) + halves)
        .map_err(|error| refused(option, &error))
}

/// A time in whole minutes, as `45`, `45m`, `2h` or `1h30m`: the Test view's "Run" for a time.
fn duration(option: &str, value: Option<&String>) -> Result<Minutes, Problem> {
    let wrong = || Problem::Usage(words::takes_duration(option));
    let value = value.ok_or_else(wrong)?;
    let minutes = if let Ok(minutes) = value.parse::<u64>() {
        minutes
    } else {
        let (hours, rest) = match value.split_once('h') {
            Some((hours, rest)) => (hours.parse::<u64>().map_err(|_| wrong())?, rest),
            None => (0, value.as_str()),
        };
        let minutes = match rest {
            "" => 0,
            rest => rest
                .strip_suffix('m')
                .and_then(|minutes| minutes.parse::<u64>().ok())
                .ok_or_else(wrong)?,
        };
        hours.saturating_mul(60).saturating_add(minutes)
    };
    Minutes::new(minutes).map_err(|error| refused(option, &error))
}

/// Cores as `<package>:<core>` separated by commas: `0:3,1:3`.
fn cores(option: &str, value: Option<&String>) -> Result<BTreeSet<CoreRef>, Problem> {
    let wrong = || Problem::Usage(words::takes_cores(option));
    value
        .ok_or_else(wrong)?
        .split(',')
        .filter(|core| !core.is_empty())
        .map(|core| {
            let (package, core) = core.split_once(':').ok_or_else(wrong)?;
            Ok(CoreRef {
                package: package.parse().map_err(|_| wrong())?,
                core: core.parse().map_err(|_| wrong())?,
            })
        })
        .collect()
}

/// Pattern tests by name, in order, separated by commas.
fn patterns(option: &str, value: Option<&String>) -> Result<Patterns, Problem> {
    let names = value.ok_or_else(|| Problem::Usage(words::takes_patterns(option)))?;
    let patterns = names
        .split(',')
        .map(|name| named::<Pattern>(option, Some(&name.to_owned()), "-"))
        .collect::<Result<Vec<_>, _>>()?;
    Patterns::new(patterns).map_err(|error| refused(option, &error))
}

/// A temperature sensor as `<driver>,<device>,<channel>`.
fn sensor(option: &str, value: Option<&String>) -> Result<SettleSensor, Problem> {
    let wrong = || Problem::Usage(words::takes_sensor(option));
    let value = value.ok_or_else(wrong)?;
    match value.splitn(3, ',').collect::<Vec<_>>()[..] {
        [driver, device, channel] if !channel.is_empty() => Ok(SettleSensor::Sensor(SensorId {
            driver: driver.to_owned(),
            device: device.to_owned(),
            channel: channel.to_owned(),
        })),
        _ => Err(wrong()),
    }
}

impl RunArgs {
    /// The options in `args`.
    ///
    /// # Errors
    ///
    /// [`Problem::Usage`] for an unknown option, a value an option does not take, two tests or
    /// none.
    #[cfg(test)]
    pub(crate) fn parse(args: &[String], caller: Caller) -> Result<Self, Problem> {
        Self::parse_with(args, caller, |_, _| Ok(false))
    }

    /// The options in `args`, an option this parser does not know first offered to `extra`,
    /// which takes it (and its value from the iterator) by answering true.
    ///
    /// # Errors
    ///
    /// [`Problem::Usage`] for an unknown option, a value an option does not take, two tests or
    /// none, and what `extra` refuses.
    pub(crate) fn parse_with(
        args: &[String],
        caller: Caller,
        mut extra: impl FnMut(&str, &mut std::slice::Iter<'_, String>) -> Result<bool, Problem>,
    ) -> Result<Self, Problem> {
        let mut parsed = Self::default();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let option = arg.as_str();
            match option {
                "--sequence" => {
                    let file = value(args.next(), || words::takes_sequence(option))?;
                    parsed.set_what(What::Sequence(PathBuf::from(file)))?;
                }
                "--minutes" => {
                    let minutes = Minutes::new(number(option, args.next())?)
                        .map_err(|error| refused(option, &error))?;
                    parsed.length = Some(Length::Minutes(minutes));
                }
                "--duration" => {
                    parsed.length = Some(Length::Minutes(duration(option, args.next())?));
                }
                "--rounds" => {
                    let rounds = Rounds::new(number(option, args.next())?)
                        .map_err(|error| refused(option, &error))?;
                    parsed.length = Some(Length::Rounds(rounds));
                }
                "--until-stopped" => parsed.length = Some(Length::UntilStopped),
                // Only `cautes run` resolves a retest against the records of the window.
                "--retest" if caller == Caller::User => {
                    let id = value(args.next(), || words::takes_run(option))?;
                    parsed.retest = Some(id.to_owned());
                }
                "--cpus" => parsed.cpus = Some(number(option, args.next())?),
                "--memory-gib" => parsed.memory = Some(memory_gib(option, args.next())?),
                _ => {
                    if parsed.parse_option(option, &mut args)?
                        || (caller == Caller::Harness
                            && parsed.parse_harness_option(option, &mut args)?)
                    {
                        continue;
                    }
                    if let Some(kind) = kind(option) {
                        parsed.set_what(What::Test(kind))?;
                    } else if !extra(option, &mut args)? {
                        return Err(Problem::Usage(words::unknown_argument(option)));
                    }
                }
            }
        }
        if parsed.what == What::Nothing {
            return Err(Problem::Usage(words::nothing_to_run()));
        }
        if parsed.retest.is_some() {
            if parsed.what != What::Test(Kind::CoreByCore) {
                return Err(Problem::Usage(retest_words::only_core_by_core()));
            }
            if parsed.skip.is_some() {
                return Err(Problem::Usage(retest_words::skip_conflicts()));
            }
        }
        Ok(parsed)
    }

    /// The options of the setup page's groups, the safety and the files; whether `option` is
    /// one of them.
    fn parse_option(
        &mut self,
        option: &str,
        args: &mut std::slice::Iter<'_, String>,
    ) -> Result<bool, Problem> {
        match option {
            "--size" => self.size = Some(named(option, args.next(), "_")?),
            "--instruction-set" => self.instruction_set = Some(named(option, args.next(), "_")?),
            "--time-on-each-core" => {
                self.time_on_each_core = Some(
                    CoreTime::from_secs(number(option, args.next())?)
                        .map_err(|error| refused(option, &error))?,
                );
            }
            "--skip-cores" => self.skip = Some(cores(option, args.next())?),
            "--order" => self.order = Some(named(option, args.next(), "_")?),
            "--both-threads" => self.both_threads = true,
            "--load-pattern" => {
                self.load = Some(
                    args.next()
                        .and_then(|name| load_pattern(name))
                        .ok_or_else(|| Problem::Usage(words::takes_name(option)))?,
                );
            }
            "--threads" => {
                self.threads = Some(
                    Threads::new(number(option, args.next())?)
                        .map_err(|error| refused(option, &error))?,
                );
            }
            "--patterns" => self.patterns = Some(patterns(option, args.next())?),
            "--settle-sensor" => self.settle = Some(sensor(option, args.next())?),
            "--maximum-minutes" => {
                self.maximum = Some(
                    CoolingMaximum::new(number(option, args.next())?)
                        .map_err(|error| refused(option, &error))?,
                );
            }
            "--stop-at-first-error" => self.first_error = Some(FirstError::Stop),
            "--continue-at-first-error" => self.first_error = Some(FirstError::GoOn),
            "--temperature-limit" => {
                // A limit turns the stop on, unless --no-temperature-stop turns it off.
                self.user_limit = Some(celsius_limit(option, args.next())?);
                self.temperature_stop.get_or_insert(true);
            }
            "--no-temperature-stop" => self.temperature_stop = Some(false),
            "--stop-on-battery" => self.stop_on_battery = Some(true),
            "--no-stop-on-battery" => self.stop_on_battery = Some(false),
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// The options only the harness takes: a built-in sequence by its slug, a span for every
    /// step, and the directories and the sensor file of its checks. `cautes run` takes none of them:
    /// it starts only the engines installed with Cautes, keeps its records where the window reads
    /// them and runs every step for its own length. Whether `option` is one of them.
    fn parse_harness_option(
        &mut self,
        option: &str,
        args: &mut std::slice::Iter<'_, String>,
    ) -> Result<bool, Problem> {
        match option {
            "--built-in" => {
                let built_in = named(option, args.next(), "_")?;
                self.set_what(What::BuiltIn(built_in))?;
            }
            "--seconds" => self.seconds = Some(number(option, args.next())?),
            "--libexec" => self.libexec = Some(path(option, args.next(), words::takes_directory)?),
            "--runs" => self.runs = Some(path(option, args.next(), words::takes_directory)?),
            "--sensors" => self.sensors = Some(path(option, args.next(), words::takes_file)?),
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn set_what(&mut self, what: What) -> Result<(), Problem> {
        if self.what != What::Nothing {
            return Err(Problem::Usage(words::one_test_or_sequence()));
        }
        self.what = what;
        Ok(())
    }

    /// For `cautes run`: `--sequence` names a sequence, the built-in ones by their name or slug
    /// and the user's in `directory` by their name, else a sequence file.
    ///
    /// # Errors
    ///
    /// [`Problem::Failed`] when no sequence has the name, or two of the user's do.
    pub(crate) fn resolve_sequence(&mut self, directory: &Path) -> Result<(), Problem> {
        let What::Sequence(name) = &self.what else {
            return Ok(());
        };
        let name = name.to_string_lossy().into_owned();
        let same = |other: &str| other.to_lowercase() == name.to_lowercase();
        let slug: Option<BuiltIn> = named("--sequence", Some(&name), "_").ok();
        let built_in = sequences::built_ins().into_iter().find_map(|sequence| {
            let built_in = sequence.built_in()?;
            (same(sequence.name()) || slug == Some(built_in)).then_some(built_in)
        });
        if let Some(built_in) = built_in {
            self.what = What::BuiltIn(built_in);
            return Ok(());
        }
        let stored: Vec<sequences::Stored> = sequences::load_all(directory)
            .into_iter()
            .filter(|stored| same(stored.sequence.name()))
            .collect();
        match &stored[..] {
            [one] => {
                self.what = What::Sequence(one.file.clone());
                Ok(())
            }
            [] if Path::new(&name).is_file() => Ok(()),
            [] => Err(Problem::Failed(words::no_sequence(&name))),
            [_, _, ..] => Err(Problem::Failed(words::two_sequences(&name))),
        }
    }

    /// For `--retest <id>`: the retest of the run `id` among the records in `runs`, on the machine
    /// of `snapshot` whose ID is `machine`, with every core but the run's affected ones skipped,
    /// as the window's "Retest Affected Cores…" makes it (`engine::retest`); the options of the
    /// command line then apply over it.
    ///
    /// # Errors
    ///
    /// [`Problem::Failed`] when no ended run has the identifier, or it cannot be retested here.
    pub(crate) fn resolve_retest(
        &mut self,
        runs: &Path,
        snapshot: &machine::Snapshot,
        machine: Option<&str>,
        mask: &engine::inventory::CpuMask,
    ) -> Result<(), Problem> {
        let Some(id) = self.retest.clone() else {
            return Ok(());
        };
        let Some(entry) = record::list(runs)
            .into_iter()
            .find(|entry| entry.name == id)
        else {
            return Err(Problem::Failed(words::no_run(&id)));
        };
        if record::is_live(&entry.directory) {
            return Err(Problem::Failed(words::run_not_ended(&id)));
        }
        let loaded = record::load(&entry.directory).map_err(|error| {
            Problem::Failed(words::file_problem(
                &entry.directory.display().to_string(),
                &error.to_string(),
            ))
        })?;
        let private = record::private(&entry.directory);
        let here = retest::Here { snapshot, machine };
        let refused = |refusal| Problem::Failed(retest_words::refused(&id, &refusal));
        let ready = retest::prepare(
            &loaded.info,
            &loaded.state,
            private
                .as_ref()
                .and_then(|private| private.machine.as_deref()),
            &here,
        )
        .map_err(refused)?;
        let test = retest::with_skip(&ready.test, &ready.targets, &snapshot.topology, mask)
            .map_err(refused)?;
        self.base = Some(test);
        Ok(())
    }

    /// Whether `--retest` was given.
    pub(crate) const fn retests(&self) -> bool {
        self.retest.is_some()
    }

    /// The test of `kind` with these options over its defaults, or over the retest's test.
    pub(crate) fn test(&self, kind: Kind) -> Result<Test, Problem> {
        let default = self
            .base
            .clone()
            .filter(|base| base.kind() == kind)
            .unwrap_or_else(|| Test::default_for(kind));
        let mut options = default.options().clone();
        self.apply_processor(kind, &mut options)?;
        self.apply_memory(kind, &mut options)?;
        self.apply_core_by_core(kind, &mut options)?;
        self.apply_cooling(kind, &mut options)?;
        let test = default
            .with_options(options)
            .map_err(|error| Problem::Usage(error.to_string()))?;
        match (kind, self.length) {
            // Its rounds are the worker's, a span of the run (`RunArgs::span`), and Cooling ends
            // when its temperatures settle.
            (Kind::ProcessorAndMemory, Some(Length::Rounds(_))) | (_, None) => Ok(test),
            (Kind::Cooling, Some(_)) => Err(Problem::Usage(words::length_not_for_cooling(
                &kind.to_string(),
            ))),
            // As the row "Run" changes it, so an end given up for "Until stopped" is kept.
            (_, Some(length)) => test
                .with_length(length)
                .map_err(|error| Problem::Usage(error.to_string())),
        }
    }

    /// `--cpus`, `--size` and `--instruction-set`.
    fn apply_processor(&self, kind: Kind, options: &mut Options) -> Result<(), Problem> {
        let not_for = |option: &str| Err(Problem::Usage(words::not_for(option, &kind.to_string())));
        if let Some(cpus) = &self.cpus {
            let choice =
                CpuChoice::only(cpus.clone()).map_err(|error| refused("--cpus", &error))?;
            match options {
                Options::AllCores(processor) | Options::ProcessorAndMemory { processor, .. } => {
                    processor.cpus = choice;
                }
                Options::ProcessorDiagnostic { cpus } => *cpus = choice,
                Options::CoreByCore { .. } | Options::Memory(_) | Options::Cooling { .. } => {
                    return not_for("--cpus");
                }
            }
        }
        if self.size.is_none() && self.instruction_set.is_none() {
            return Ok(());
        }
        let (size, instruction_set) = match options {
            Options::AllCores(processor) | Options::ProcessorAndMemory { processor, .. } => {
                (&mut processor.size, &mut processor.instruction_set)
            }
            Options::CoreByCore {
                size,
                instruction_set,
                ..
            } => (size, instruction_set),
            Options::ProcessorDiagnostic { .. } | Options::Memory(_) | Options::Cooling { .. } => {
                return not_for("--size, --instruction-set");
            }
        };
        if let Some(chosen) = self.size {
            *size = chosen;
        }
        if let Some(chosen) = self.instruction_set {
            *instruction_set = chosen;
        }
        Ok(())
    }

    /// `--memory-gib`, `--threads` and `--patterns`.
    fn apply_memory(&self, kind: Kind, options: &mut Options) -> Result<(), Problem> {
        let not_for = |option: &str| Problem::Usage(words::not_for(option, &kind.to_string()));
        if let Some(size) = self.memory {
            match options {
                Options::Memory(memory) => memory.size = Some(size),
                Options::ProcessorAndMemory { size: memory, .. } => *memory = Some(size),
                Options::AllCores(_)
                | Options::CoreByCore { .. }
                | Options::ProcessorDiagnostic { .. }
                | Options::Cooling { .. } => return Err(not_for("--memory-gib")),
            }
        }
        if self.threads.is_none() && self.patterns.is_none() {
            return Ok(());
        }
        let Options::Memory(memory) = options else {
            return Err(not_for("--threads, --patterns"));
        };
        if self.threads.is_some() {
            memory.threads = self.threads;
        }
        if let Some(patterns) = &self.patterns {
            memory.patterns = patterns.clone();
        }
        Ok(())
    }

    /// `--time-on-each-core`, `--skip-cores`, `--order`, `--both-threads` and `--load-pattern`.
    fn apply_core_by_core(&self, kind: Kind, options: &mut Options) -> Result<(), Problem> {
        let any = self.time_on_each_core.is_some()
            || self.skip.is_some()
            || self.order.is_some()
            || self.both_threads
            || self.load.is_some();
        if !any {
            return Ok(());
        }
        let Options::CoreByCore { cores, .. } = options else {
            return Err(Problem::Usage(words::not_for(
                "--time-on-each-core, --skip-cores, --order, --both-threads, --load-pattern",
                &kind.to_string(),
            )));
        };
        if let Some(time) = self.time_on_each_core {
            cores.time_on_each_core = time;
        }
        if let Some(skip) = &self.skip {
            cores.skip.clone_from(skip);
        }
        if let Some(order) = self.order {
            cores.order = order;
        }
        if self.both_threads {
            cores.threads = CoreThreads::Both;
        }
        if let Some(load) = self.load {
            cores.load = load;
        }
        Ok(())
    }

    /// `--settle-sensor` and `--maximum-minutes`.
    fn apply_cooling(&self, kind: Kind, options: &mut Options) -> Result<(), Problem> {
        if self.settle.is_none() && self.maximum.is_none() {
            return Ok(());
        }
        let Options::Cooling { maximum, settle } = options else {
            return Err(Problem::Usage(words::not_for(
                "--settle-sensor, --maximum-minutes",
                &kind.to_string(),
            )));
        };
        if let Some(chosen) = self.maximum {
            *maximum = chosen;
        }
        if let Some(chosen) = &self.settle {
            settle.clone_from(chosen);
        }
        Ok(())
    }

    /// What every step runs for instead of its own length: `--seconds`, or `--rounds` on Processor
    /// and Memory, whose memory worker then ends the test after that many rounds (its own options
    /// have no rounds).
    fn span(&self) -> Option<Span> {
        if let Some(seconds) = self.seconds {
            return Some(Span::Time(Duration::from_secs(seconds)));
        }
        match (&self.what, self.length) {
            (What::Test(Kind::ProcessorAndMemory), Some(Length::Rounds(rounds))) => {
                Some(Span::Rounds(rounds.get()))
            }
            _ => None,
        }
    }

    /// The start: the test or the sequence, with the safety options and the span.
    pub(crate) fn input(&self, base: SafetySettings) -> Result<StartInput, Problem> {
        let safety = self.safety(base);
        let input = match &self.what {
            What::Test(kind) => StartInput::test(self.test(*kind)?, safety),
            What::Sequence(path) => {
                let sequence = sequence_file::load(path).map_err(|error| {
                    Problem::Failed(words::file_problem(
                        &path.display().to_string(),
                        &error.to_string(),
                    ))
                })?;
                StartInput::sequence(sequence, safety)
            }
            What::BuiltIn(built_in) => StartInput::sequence(built_in.sequence(), safety),
            What::Nothing => return Err(Problem::Usage(words::nothing_to_run())),
        };
        Ok(input
            .with_span(self.span())
            .with_sensors(self.sensor_choice()?))
    }

    /// The pins and the derived pair the run starts with: those of `--sensors`, else of the
    /// profile's `sensors.toml` as the window reads it, none without a file. A file `--sensors`
    /// names must read; the profile's, like the window's, counts as none when it does not.
    fn sensor_choice(&self) -> Result<SensorChoice, Problem> {
        let (path, named) = match &self.sensors {
            Some(path) => (path.clone(), true),
            None => (paths::Paths::resolve(paths::profile()).sensors, false),
        };
        let failed =
            |error: &str| Problem::Failed(words::file_problem(&path.display().to_string(), error));
        match sensor_settings::load(&sensor_settings::RealDisk, &path) {
            sensor_settings::Loaded::Read(settings) => Ok(settings.choice()),
            sensor_settings::Loaded::Absent if !named => Ok(SensorChoice::default()),
            sensor_settings::Loaded::Absent => Err(failed(&words::no_such_file())),
            sensor_settings::Loaded::Kept(error) if named => Err(failed(&error.to_string())),
            sensor_settings::Loaded::Kept(error) => {
                tracing::warn!("{}: {error}; the run starts without pins", path.display());
                Ok(SensorChoice::default())
            }
        }
    }

    /// The safety settings of `base`, with what the command line sets instead.
    pub(crate) fn safety(&self, base: SafetySettings) -> SafetySettings {
        SafetySettings {
            temperature: TemperaturePreference {
                enabled: self.temperature_stop.unwrap_or(base.temperature.enabled),
                user_limit: self.user_limit.or(base.temperature.user_limit),
            },
            stop_on_battery: self.stop_on_battery.unwrap_or(base.stop_on_battery),
            first_error: self.first_error.unwrap_or(base.first_error),
        }
    }

    /// The request, started now, its safety settings those of `base` where the command line sets
    /// none.
    pub(crate) fn request(&self, base: SafetySettings) -> Result<Request, Problem> {
        Ok(self.input(base)?.request(now_unix_ms()))
    }

    /// `--libexec`, else `CAUTES_LIBEXEC_DIR`, else where Meson installed the engines.
    pub(crate) fn libexec_dir(&self) -> PathBuf {
        self.libexec
            .clone()
            .unwrap_or_else(|| process::libexec_dir(Path::new(config::LIBEXECDIR)))
    }

    /// `--runs`, else the profile's records.
    pub(crate) fn runs_dir(&self) -> PathBuf {
        self.runs
            .clone()
            .unwrap_or_else(|| paths::Paths::resolve(paths::profile()).runs)
    }
}

/// Now, in milliseconds since the Unix epoch.
pub(crate) fn now_unix_ms() -> u64 {
    u64::try_from(glib::real_time() / 1000).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| (*arg).to_owned()).collect()
    }

    /// The harness's safety settings: what a test sees when the command line sets none.
    fn base() -> SafetySettings {
        SafetySettings {
            temperature: TemperaturePreference {
                enabled: true,
                user_limit: None,
            },
            stop_on_battery: false,
            first_error: FirstError::GoOn,
        }
    }

    fn parsed(args: &[&str]) -> Result<Request, Problem> {
        RunArgs::parse(&strings(args), Caller::Harness).and_then(|args| args.request(base()))
    }

    #[test]
    fn run_arguments_become_a_test() {
        let args = RunArgs::parse(
            &strings(&[
                "memory",
                "--seconds",
                "20",
                "--memory-gib",
                "2",
                "--rounds",
                "1",
                "--no-temperature-stop",
            ]),
            Caller::Harness,
        )
        .expect("parsed");
        assert_eq!(args.what, What::Test(Kind::Memory));
        let request = args.request(base()).expect("a request");
        assert_eq!(request.span, Some(Span::Time(Duration::from_secs(20))));
        assert!(!request.temperature.enabled);
        let test = &request.tests[0];
        assert_eq!(test.length(), Length::Rounds(Rounds::new(1).expect("one")));
        let Options::Memory(memory) = test.options() else {
            panic!("{:?}", test.options());
        };
        assert_eq!(memory.size.map(MemorySize::half_gib), Some(4));
        // Every kind has its name, with dashes or underscores.
        for kind_ in Kind::ALL {
            let name = serde_json::to_value(kind_).expect("a name");
            let name = name.as_str().expect("a string");
            assert_eq!(kind(name), Some(kind_));
            assert_eq!(kind(&name.replace('_', "-")), Some(kind_));
        }
        assert!(parsed(&["memory", "--cpus", "0-1"]).is_err());
    }

    #[test]
    fn a_load_pattern_is_named_on_the_command_line() {
        for (name, pattern) in [
            ("steady", LoadPattern::Steady),
            ("load-and-idle", LoadPattern::LoadAndIdle),
            ("rapid", LoadPattern::RapidLoadAndIdle),
        ] {
            let request =
                parsed(&["core-by-core", "--both-threads", "--load-pattern", name]).expect(name);
            let Options::CoreByCore { cores, .. } = request.tests[0].options() else {
                panic!("{:?}", request.tests[0].options());
            };
            assert_eq!(cores.load, pattern, "{name}");
            assert_eq!(cores.threads, CoreThreads::Both, "{name}");
        }
    }

    #[test]
    fn a_duration_is_the_test_view_s_time() {
        for (given, minutes) in [("45", 45), ("45m", 45), ("2h", 120), ("1h30m", 90)] {
            let request = parsed(&["all-cores", "--duration", given]).expect("a request");
            assert_eq!(
                request.tests[0].length(),
                Length::Minutes(Minutes::new(minutes).expect("in range")),
                "{given}"
            );
        }
        for wrong in ["", "m", "2x", "1h30", "0", "49h", "-5m"] {
            assert!(
                matches!(
                    parsed(&["all-cores", "--duration", wrong]),
                    Err(Problem::Usage(_))
                ),
                "{wrong}"
            );
        }
    }

    #[test]
    fn the_options_are_refused_where_they_do_not_apply() {
        for wrong in [
            &[][..],
            &["--json"],
            &["nope"],
            &["all-cores", "memory"],
            &["all-cores", "--sequence", "x"],
            &["all-cores", "--seconds"],
            &["all-cores", "--seconds", "x"],
            &["all-cores", "--runs", ""],
            &["all-cores", "--sensors"],
            &["memory", "--size", "small"],
            &["all-cores", "--patterns", "hold"],
            &["memory", "--patterns", "hold,hold"],
            &["memory", "--patterns", "nope"],
            &["memory", "--memory-gib", "2.3"],
            &["core-by-core", "--time-on-each-core", "45"],
            &["core-by-core", "--skip-cores", "0-1"],
            &["cooling", "--order", "random"],
            &["cooling", "--settle-sensor", "k10temp,pci-00c3"],
            &["all-cores", "--maximum-minutes", "10"],
            &["all-cores", "--both-threads"],
            &["all-cores", "--load-pattern", "rapid"],
            &["core-by-core", "--load-pattern", "fast"],
            &["core-by-core", "--load-pattern"],
            &["--built-in", "nightly"],
            &["cooling", "--until-stopped"],
            &["cooling", "--minutes", "15"],
            &["all-cores", "--temperature-limit", "93.35"],
            &["all-cores", "--temperature-limit", "49.9"],
            &["all-cores", "--temperature-limit", "110.1"],
            &["all-cores", "--temperature-limit", "93."],
        ] {
            assert!(
                matches!(parsed(wrong), Err(Problem::Usage(_))),
                "{wrong:?}: {:?}",
                parsed(wrong)
            );
        }
        for (limit, millidegrees) in [("93.3", 93_300), ("50", 50_000), ("110.0", 110_000)] {
            let request = parsed(&["all-cores", "--temperature-limit", limit]).expect("a limit");
            assert_eq!(
                request.temperature.user_limit,
                Some(millidegrees),
                "{limit}"
            );
        }
    }

    #[test]
    fn the_harness_options_are_the_harness_s() {
        for harness in [
            &["all-cores", "--libexec", "/opt/engines"][..],
            &["all-cores", "--seconds", "20"],
            &["all-cores", "--runs", "/tmp/runs"],
            &["all-cores", "--sensors", "/tmp/sensors.toml"],
            &["--built-in", "quick_check"],
        ] {
            assert!(
                RunArgs::parse(&strings(harness), Caller::Harness).is_ok(),
                "{harness:?}"
            );
            assert!(
                matches!(
                    RunArgs::parse(&strings(harness), Caller::User),
                    Err(Problem::Usage(_))
                ),
                "{harness:?}"
            );
        }
    }

    #[test]
    fn the_command_line_overrides_only_what_it_sets() {
        let stored = SafetySettings {
            temperature: TemperaturePreference {
                enabled: true,
                user_limit: Some(85_000),
            },
            stop_on_battery: true,
            first_error: FirstError::Stop,
        };
        let safety = |args: &[&str]| {
            RunArgs::parse(&strings(args), Caller::User)
                .expect("parsed")
                .safety(stored)
        };
        assert_eq!(safety(&["all-cores"]), stored);
        let overridden = safety(&[
            "all-cores",
            "--no-stop-on-battery",
            "--continue-at-first-error",
            "--temperature-limit",
            "90",
        ]);
        assert!(!overridden.stop_on_battery);
        assert_eq!(overridden.first_error, FirstError::GoOn);
        assert_eq!(overridden.temperature.user_limit, Some(90_000));
        let off = safety(&["all-cores", "--no-temperature-stop"]);
        assert!(!off.temperature.enabled);
        assert_eq!(off.temperature.user_limit, Some(85_000));
        for args in [
            &[
                "all-cores",
                "--no-temperature-stop",
                "--temperature-limit",
                "90",
            ][..],
            &[
                "all-cores",
                "--temperature-limit",
                "90",
                "--no-temperature-stop",
            ],
        ] {
            let off = safety(args);
            assert!(!off.temperature.enabled, "{args:?}");
            assert_eq!(off.temperature.user_limit, Some(90_000), "{args:?}");
        }
    }

    #[test]
    fn an_option_of_the_caller_is_offered_to_it() {
        let mut json = false;
        let args = RunArgs::parse_with(
            &strings(&["all-cores", "--json"]),
            Caller::User,
            |option, _| {
                json = option == "--json";
                Ok(json)
            },
        )
        .expect("parsed");
        assert!(json);
        assert_eq!(args.what, What::Test(Kind::AllCores));
        // The parser's own options and the tests come first: the caller cannot take one of them.
        let args = RunArgs::parse_with(
            &strings(&["--size", "small", "all-cores"]),
            Caller::User,
            |_, _| Ok(true),
        )
        .expect("parsed");
        assert_eq!(args.size, Some(ComputationSize::Small));
    }

    #[test]
    fn a_sequence_is_found_by_its_name() {
        let directory = tempfile::TempDir::new().expect("a temporary directory");
        let tuning = crate::demo::seed::curve_tuning().expect("a valid sequence");
        let file = directory.path().join("a.toml");
        sequence_file::save(&file, &tuning).expect("saved");
        let resolved = |name: &str| {
            let mut args =
                RunArgs::parse(&strings(&["--sequence", name]), Caller::User).expect("parsed");
            args.resolve_sequence(directory.path()).map(|()| args.what)
        };
        assert_eq!(
            resolved(&tuning.name().to_uppercase()),
            Ok(What::Sequence(file.clone()))
        );
        assert_eq!(
            resolved("Quick Check"),
            Ok(What::BuiltIn(BuiltIn::QuickCheck))
        );
        assert_eq!(resolved("overnight"), Ok(What::BuiltIn(BuiltIn::Overnight)));
        assert_eq!(
            resolved("Undervolt Check"),
            Ok(What::BuiltIn(BuiltIn::UndervoltCheck))
        );
        assert_eq!(
            resolved("undervolt-check"),
            Ok(What::BuiltIn(BuiltIn::UndervoltCheck))
        );
        assert_eq!(
            resolved(&file.display().to_string()),
            Ok(What::Sequence(file.clone()))
        );
        assert!(matches!(resolved("nothing"), Err(Problem::Failed(_))));
        sequence_file::save(&directory.path().join("b.toml"), &tuning).expect("saved");
        assert!(matches!(resolved(tuning.name()), Err(Problem::Failed(_))));
    }
}
