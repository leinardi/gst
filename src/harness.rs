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
//! translated (docs/architecture.md, "The harness").

use std::{
    collections::BTreeSet,
    io::{self, Write},
    path::{Path, PathBuf},
    str::FromStr,
    sync::Arc,
    time::Duration,
};

use engine::{
    inventory::{CpuMask, Inventory},
    lock,
    plan::{self, Span},
    process,
    record::{self, Profile, SaveError, Status},
    safety::{self, TemperaturePreference},
    sequence::{BuiltIn, Sequence, file as sequence_file},
    session::{self, Ended, Environment, LastStepCooling, Planned, Request, SensorChoice},
    state::Verdict,
    supervisor::{Bounds, EventKind, FirstError, RunEvent},
    test::{
        ComputationSize, CoolingMaximum, CoreOrder, CoreRef, CoreThreads, CoreTime, CpuChoice,
        InstructionSet, Kind, Length, MemorySize, Minutes, Options, Pattern, Patterns, Rounds,
        SettleSensor, Test, Threads,
    },
    trial::{Outcome as TrialOutcome, Trial, TrialError},
};
use gtk::glib;
use machine::{
    Root, Snapshot, cpulist::CpuList, features::MlucasBuild, sampler::Source, sensors::SensorId,
    time::SystemClock,
};

use crate::{
    conditions, config,
    demo::{self, Machine, Switch, Switches, controls::switch_property},
    machine_source::{Facts, MachineSource, Sampled},
    paths::Paths,
    sensor_settings,
    start::{self, Prepared, SafetySettings, StartInput},
};

/// The first argument that selects the harness.
pub const ARGUMENT: &str = "harness";

const USAGE: &str = "usage: gst harness machine
       gst harness run <kind> [options]
       gst harness run --sequence <file> | --built-in <quick-check|overnight> [options]
       gst harness replay <record directory>
       gst harness trial --build <sse2|avx2|avx512|asimd> --cpu <n> --fft <K> --dwell <seconds>
                         [--libexec <dir>] [--mislabel <outcome>]

kinds: all-cores, core-by-core, processor-diagnostic, memory, cooling, processor-and-memory
options: --seconds <n> | --minutes <n> | --rounds <n> (on processor-and-memory, the worker's)
           | --until-stopped,
         --cpus <list>, --size <all|small|medium|large>,
         --instruction-set <automatic|sse2|avx2|avx512>,
         --time-on-each-core <seconds, a multiple of 30>, --skip-cores <package:core,...>,
         --order <in-sequence|alternating|random|preferred-first>, --both-threads,
         --memory-gib <GiB in steps of 0.5, as 2 or 2.5>, --threads <n>,
         --patterns <name,...> (own-address, mirror-copy, random, jump, block-sequential,
           moving-inversions, walking-bits, hold; in the order they run),
         --settle-sensor <driver,device,channel>, --maximum-minutes <n>,
         --stop-at-first-error, --temperature-limit <celsius, as 92 or 93.3>,
         --no-temperature-stop, --stop-on-battery, --libexec <dir>, --runs <dir>,
         --sensors <file> (the pins and the derived power; else the Devel profile's
           sensors.toml, as the window reads it)
dry run: --dry-run prints {\"prepared\": {request, warnings}} as one line and starts nothing; it
         samples this machine's load for 10 s first, as the window does; --demo <a|b|c|d|e> with
         --condition <power-saver|on-battery|busy|little-memory> (repeatable) runs it on a demo
         machine with those conditions instead
exit: 0 passed, 2 failed, 3 another verdict, 4 refused here, 5 record not saved, 1 any other error
trial: prints the raw evidence and the supervisor's outcome; --mislabel, for the campaign's own
       test, prints that outcome instead; exit 0 when it ran, 4 when the build is missing";

/// The temperature stop a user may set, in °C (ui.md, "Safety and Errors": "Stop At").
const STOP_AT: std::ops::RangeInclusive<i64> = 50..=110;

/// The exit status of `run` by its end (docs/architecture.md, "The harness").
const FAILED: u8 = 2;
const OTHER_VERDICT: u8 = 3;
const REFUSED: u8 = 4;
const NOT_SAVED: u8 = 5;

/// The harness arguments in the command line `args` (program name first): those after
/// `harness`, when it is the first argument of a development build.
pub fn arguments(args: &[String], devel: bool) -> Option<&[String]> {
    let (first, rest) = args.get(1..)?.split_first()?;
    (devel && first == ARGUMENT).then_some(rest)
}

/// Runs the harness command in `args` (the arguments after `harness`).
pub fn run(args: &[String]) -> glib::ExitCode {
    let result = match args {
        [command] if command == "machine" => print_machine().map(|()| 0),
        [command, directory] if command == "replay" => replay(Path::new(directory)).map(|()| 0),
        [command, rest @ ..] if command == "run" => {
            RunArgs::parse(rest).and_then(|run_args| run_test(&run_args))
        }
        [command, rest @ ..] if command == "trial" => {
            TrialArgs::parse(rest).and_then(|trial_args| run_trial(&trial_args))
        }
        _ => Err(USAGE.to_owned()),
    };
    match result {
        Ok(status) => glib::ExitCode::from(status),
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

/// Writes one JSON value as a line of standard output.
fn print_line(value: &serde_json::Value) -> Result<(), String> {
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "{value}")
        .and_then(|()| stdout.flush())
        .map_err(|err| format!("Unable to write to standard output: {err}"))
}

/// What to run.
#[derive(Debug, Default, PartialEq)]
enum What {
    #[default]
    Nothing,
    Test(Kind),
    /// One of the user's sequences, in its file.
    Sequence(PathBuf),
    /// A built-in sequence.
    BuiltIn(BuiltIn),
}

/// The arguments of `run`.
#[derive(Debug, Default, PartialEq)]
struct RunArgs {
    what: What,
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
    threads: Option<Threads>,
    patterns: Option<Patterns>,
    settle: Option<SettleSensor>,
    maximum: Option<CoolingMaximum>,
    first_error: FirstError,
    temperature: TemperaturePreference,
    stop_on_battery: bool,
    libexec: Option<PathBuf>,
    runs: Option<PathBuf>,
    /// `--sensors`: the sensor settings the run starts with, instead of the profile's.
    sensors: Option<PathBuf>,
    /// `--dry-run`: prints what would start, with its warnings, and starts nothing.
    dry_run: bool,
    /// `--demo`: the dry run on a demo machine, with the conditions of `--condition`.
    demo: Option<Machine>,
    conditions: Vec<Switch>,
}

/// A number of an option.
fn number<T: FromStr>(option: &str, value: Option<&String>) -> Result<T, String> {
    value
        .and_then(|value| value.parse().ok())
        .ok_or_else(|| format!("{option} takes a number\n{USAGE}"))
}

/// A directory an option names.
fn path(option: &str, value: Option<&String>) -> Result<PathBuf, String> {
    value
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| format!("{option} takes a directory\n{USAGE}"))
}

/// A kind by its name: `all-cores` or `all_cores`.
fn kind(name: &str) -> Option<Kind> {
    serde_json::from_value(serde_json::Value::String(name.replace('-', "_"))).ok()
}

/// A value of an option by its name in the engine's serialisation, dashes or underscores.
macro_rules! named {
    ($type:ty, $option:expr, $value:expr, $separator:literal) => {
        $value
            .and_then(|value| {
                serde_json::from_value::<$type>(serde_json::Value::String(
                    value.replace(['-', '_'], $separator),
                ))
                .ok()
            })
            .ok_or_else(|| format!("{} takes a name\n{USAGE}", $option))
    };
}

/// An amount of memory in GiB with at most one decimal, a multiple of 0.5: `2`, `2.5`.
/// A temperature limit in degrees Celsius with at most one decimal, as Preferences stores it
/// (`92`, `93.3`), in thousandths of a degree.
fn celsius_limit(option: &str, value: Option<&String>) -> Result<i64, String> {
    let wrong = || {
        format!(
            "{option} takes {} to {} °C with at most one decimal, the range of Preferences\n{USAGE}",
            STOP_AT.start(),
            STOP_AT.end()
        )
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

fn memory_gib(option: &str, value: Option<&String>) -> Result<MemorySize, String> {
    let wrong = || format!("{option} takes GiB in steps of 0.5, as 2 or 2.5\n{USAGE}");
    let value = value.ok_or_else(wrong)?;
    let (whole, tenth) = value.split_once('.').unwrap_or((value, "0"));
    let whole: u64 = whole.parse().map_err(|_| wrong())?;
    let halves = match tenth {
        "0" => 0,
        "5" => 1,
        _ => return Err(wrong()),
    };
    MemorySize::from_half_gib(whole.saturating_mul(2) + halves).map_err(|error| error.to_string())
}

/// Cores as `<package>:<core>` separated by commas: `0:3,1:3`.
fn cores(option: &str, value: Option<&String>) -> Result<BTreeSet<CoreRef>, String> {
    let wrong =
        || format!("{option} takes cores as <package>:<core>, separated by commas\n{USAGE}");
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
fn patterns(option: &str, value: Option<&String>) -> Result<Patterns, String> {
    let names = value.ok_or_else(|| format!("{option} takes pattern tests\n{USAGE}"))?;
    let patterns = names
        .split(',')
        .map(|name| named!(Pattern, option, Some(name), "-"))
        .collect::<Result<Vec<_>, _>>()?;
    Patterns::new(patterns).map_err(|error| error.to_string())
}

/// A temperature sensor as `<driver>,<device>,<channel>`.
fn sensor(option: &str, value: Option<&String>) -> Result<SettleSensor, String> {
    let wrong = || format!("{option} takes <driver>,<device>,<channel>\n{USAGE}");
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

/// A condition of `--condition` by its name: `power-saver`, `on-battery`, `busy`,
/// `little-memory`.
fn condition(value: Option<&String>) -> Result<Switch, String> {
    Switch::ALL
        .into_iter()
        .find(|switch| value.is_some_and(|value| value == switch_property(*switch)))
        .ok_or_else(|| {
            format!("--condition takes power-saver, on-battery, busy or little-memory\n{USAGE}")
        })
}

impl RunArgs {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut parsed = Self {
            temperature: TemperaturePreference {
                enabled: true,
                user_limit: None,
            },
            ..Self::default()
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let option = arg.as_str();
            match option {
                "--sequence" => {
                    let file = args.next().ok_or_else(|| USAGE.to_owned())?;
                    parsed.set_what(What::Sequence(PathBuf::from(file)))?;
                }
                "--built-in" => {
                    let built_in = named!(BuiltIn, option, args.next(), "_")?;
                    parsed.set_what(What::BuiltIn(built_in))?;
                }
                "--seconds" => parsed.seconds = Some(number(arg, args.next())?),
                "--minutes" => {
                    let minutes = Minutes::new(number(arg, args.next())?)
                        .map_err(|error| error.to_string())?;
                    parsed.length = Some(Length::Minutes(minutes));
                }
                "--rounds" => {
                    let rounds = Rounds::new(number(arg, args.next())?)
                        .map_err(|error| error.to_string())?;
                    parsed.length = Some(Length::Rounds(rounds));
                }
                "--until-stopped" => parsed.length = Some(Length::UntilStopped),
                "--cpus" => parsed.cpus = Some(number(arg, args.next())?),
                "--memory-gib" => parsed.memory = Some(memory_gib(arg, args.next())?),
                _ => parsed.parse_option(option, &mut args)?,
            }
        }
        if parsed.what == What::Nothing {
            return Err(USAGE.to_owned());
        }
        if (parsed.demo.is_some() || !parsed.conditions.is_empty()) && !parsed.dry_run {
            return Err(format!("--demo and --condition need --dry-run\n{USAGE}"));
        }
        Ok(parsed)
    }

    /// The options of the setup page's groups, the safety and the dry run.
    fn parse_option(
        &mut self,
        option: &str,
        args: &mut std::slice::Iter<'_, String>,
    ) -> Result<(), String> {
        match option {
            "--size" => self.size = Some(named!(ComputationSize, option, args.next(), "_")?),
            "--instruction-set" => {
                self.instruction_set = Some(named!(InstructionSet, option, args.next(), "_")?);
            }
            "--time-on-each-core" => {
                self.time_on_each_core = Some(
                    CoreTime::from_secs(number(option, args.next())?)
                        .map_err(|error| error.to_string())?,
                );
            }
            "--skip-cores" => self.skip = Some(cores(option, args.next())?),
            "--order" => self.order = Some(named!(CoreOrder, option, args.next(), "_")?),
            "--both-threads" => self.both_threads = true,
            "--threads" => {
                self.threads = Some(
                    Threads::new(number(option, args.next())?)
                        .map_err(|error| error.to_string())?,
                );
            }
            "--patterns" => self.patterns = Some(patterns(option, args.next())?),
            "--settle-sensor" => self.settle = Some(sensor(option, args.next())?),
            "--maximum-minutes" => {
                self.maximum = Some(
                    CoolingMaximum::new(number(option, args.next())?)
                        .map_err(|error| error.to_string())?,
                );
            }
            "--stop-at-first-error" => self.first_error = FirstError::Stop,
            "--temperature-limit" => {
                self.temperature.user_limit = Some(celsius_limit(option, args.next())?);
            }
            "--no-temperature-stop" => self.temperature.enabled = false,
            "--stop-on-battery" => self.stop_on_battery = true,
            "--libexec" => self.libexec = Some(path(option, args.next())?),
            "--runs" => self.runs = Some(path(option, args.next())?),
            "--sensors" => {
                self.sensors = Some(
                    args.next()
                        .filter(|value| !value.is_empty())
                        .map(PathBuf::from)
                        .ok_or_else(|| {
                            format!(
                                "{option} takes a file
{USAGE}"
                            )
                        })?,
                );
            }
            "--dry-run" => self.dry_run = true,
            "--demo" => {
                let letter = args.next().map_or("", String::as_str);
                self.demo = Some(
                    Machine::from_letter(letter)
                        .ok_or_else(|| format!("--demo takes a, b, c, d or e\n{USAGE}"))?,
                );
            }
            "--condition" => self.conditions.push(condition(args.next())?),
            name => match kind(name) {
                Some(kind) => self.set_what(What::Test(kind))?,
                None => return Err(format!("unknown argument: {name}\n{USAGE}")),
            },
        }
        Ok(())
    }

    fn set_what(&mut self, what: What) -> Result<(), String> {
        if self.what != What::Nothing {
            return Err(format!("one test or one sequence\n{USAGE}"));
        }
        self.what = what;
        Ok(())
    }

    /// The test of `kind` with these options over its defaults.
    fn test(&self, kind: Kind) -> Result<Test, String> {
        let default = Test::default_for(kind);
        let mut options = default.options().clone();
        self.apply_processor(kind, &mut options)?;
        self.apply_memory(kind, &mut options)?;
        self.apply_core_by_core(kind, &mut options)?;
        self.apply_cooling(kind, &mut options)?;
        let test = default
            .with_options(options)
            .map_err(|error| error.to_string())?;
        match (kind, self.length) {
            // Its rounds are the worker's, a span of the run (`RunArgs::span`), and Cooling ends
            // when its temperatures settle.
            (Kind::ProcessorAndMemory, Some(Length::Rounds(_))) | (_, None) => Ok(test),
            (Kind::Cooling, Some(_)) => Err(format!(
                "--minutes, --rounds and --until-stopped do not apply to {kind}: {}",
                "it ends when its temperatures settle, or at --maximum-minutes"
            )),
            // As the row "Run" changes it, so an end given up for "Until stopped" is kept.
            (_, Some(length)) => test.with_length(length).map_err(|error| error.to_string()),
        }
    }

    /// `--cpus`, `--size` and `--instruction-set`.
    fn apply_processor(&self, kind: Kind, options: &mut Options) -> Result<(), String> {
        let not_for = |option: &str| Err(format!("{option} does not apply to {kind}"));
        if let Some(cpus) = &self.cpus {
            let choice = CpuChoice::only(cpus.clone()).map_err(|error| error.to_string())?;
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
                return not_for("--size and --instruction-set");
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
    fn apply_memory(&self, kind: Kind, options: &mut Options) -> Result<(), String> {
        if let Some(size) = self.memory {
            match options {
                Options::Memory(memory) => memory.size = Some(size),
                Options::ProcessorAndMemory { size: memory, .. } => *memory = Some(size),
                Options::AllCores(_)
                | Options::CoreByCore { .. }
                | Options::ProcessorDiagnostic { .. }
                | Options::Cooling { .. } => {
                    return Err(format!("--memory-gib does not apply to {kind}"));
                }
            }
        }
        if self.threads.is_none() && self.patterns.is_none() {
            return Ok(());
        }
        let Options::Memory(memory) = options else {
            return Err(format!("--threads and --patterns do not apply to {kind}"));
        };
        if self.threads.is_some() {
            memory.threads = self.threads;
        }
        if let Some(patterns) = &self.patterns {
            memory.patterns = patterns.clone();
        }
        Ok(())
    }

    /// `--time-on-each-core`, `--skip-cores`, `--order` and `--both-threads`.
    fn apply_core_by_core(&self, kind: Kind, options: &mut Options) -> Result<(), String> {
        let any = self.time_on_each_core.is_some()
            || self.skip.is_some()
            || self.order.is_some()
            || self.both_threads;
        if !any {
            return Ok(());
        }
        let Options::CoreByCore { cores, .. } = options else {
            return Err(format!(
                "--time-on-each-core, --skip-cores, --order and --both-threads do not apply to {kind}"
            ));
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
        Ok(())
    }

    /// `--settle-sensor` and `--maximum-minutes`.
    fn apply_cooling(&self, kind: Kind, options: &mut Options) -> Result<(), String> {
        if self.settle.is_none() && self.maximum.is_none() {
            return Ok(());
        }
        let Options::Cooling { maximum, settle } = options else {
            return Err(format!(
                "--settle-sensor and --maximum-minutes do not apply to {kind}"
            ));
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
    fn input(&self) -> Result<StartInput, String> {
        let safety = SafetySettings {
            temperature: self.temperature,
            stop_on_battery: self.stop_on_battery,
            first_error: self.first_error,
        };
        let input = match &self.what {
            What::Test(kind) => StartInput::test(self.test(*kind)?, safety),
            What::Sequence(path) => {
                let sequence = sequence_file::load(path)
                    .map_err(|error| format!("{}: {error}", path.display()))?;
                StartInput::sequence(sequence, safety)
            }
            What::BuiltIn(BuiltIn::QuickCheck) => {
                StartInput::sequence(Sequence::quick_check(), safety)
            }
            What::BuiltIn(BuiltIn::Overnight) => {
                StartInput::sequence(Sequence::overnight(), safety)
            }
            What::Nothing => return Err(USAGE.to_owned()),
        };
        Ok(input
            .with_span(self.span())
            .with_sensors(self.sensor_choice()?))
    }

    /// The pins and the derived pair the run starts with: those of `--sensors`, else of the
    /// Devel profile's `sensors.toml` as the window reads it, none without a file. A file
    /// `--sensors` names must read; the profile's, like the window's, counts as none when it
    /// does not.
    fn sensor_choice(&self) -> Result<SensorChoice, String> {
        let (path, named) = match &self.sensors {
            Some(path) => (path.clone(), true),
            None => (Paths::resolve(Profile::Development).sensors, false),
        };
        match sensor_settings::load(&sensor_settings::RealDisk, &path) {
            sensor_settings::Loaded::Read(settings) => Ok(settings.choice()),
            sensor_settings::Loaded::Absent if !named => Ok(SensorChoice::default()),
            sensor_settings::Loaded::Absent => Err(format!("{}: no such file", path.display())),
            sensor_settings::Loaded::Kept(error) if named => {
                Err(format!("{}: {error}", path.display()))
            }
            sensor_settings::Loaded::Kept(error) => {
                tracing::warn!("{}: {error}; the run starts without pins", path.display());
                Ok(SensorChoice::default())
            }
        }
    }

    /// The request, started now.
    fn request(&self) -> Result<Request, String> {
        Ok(self.input()?.request(now_unix_ms()))
    }

    /// The machine of the dry run: a demo machine with the conditions of `--condition`, or this
    /// one with the engines of `--libexec`.
    fn source(&self) -> Result<MachineSource, String> {
        match self.demo {
            Some(machine) => {
                let root = demo::load(&demo::recordings_dir().join(machine.recording()))?;
                let switches = Switches::default();
                for switch in &self.conditions {
                    switches.set(*switch, true);
                }
                Ok(MachineSource::demo(root, machine, Arc::new(switches)))
            }
            None => Ok(MachineSource::Live {
                root: Root::live("/"),
                libexec: self.libexec_dir(),
                runtime: lock::runtime_dir(),
            }),
        }
    }

    /// `--libexec`, else `GST_LIBEXEC_DIR`, else where Meson installed the engines.
    fn libexec_dir(&self) -> PathBuf {
        self.libexec
            .clone()
            .unwrap_or_else(|| process::libexec_dir(Path::new(config::LIBEXECDIR)))
    }
}

/// Now, in milliseconds since the Unix epoch.
fn now_unix_ms() -> u64 {
    u64::try_from(glib::real_time() / 1000).unwrap_or_default()
}

/// What the dry run of `args` prepares on `source`, whose facts are `facts`, with the conditions
/// `sampled` there: the function behind `--dry-run`.
fn dry_run_prepared(
    args: &RunArgs,
    source: &MachineSource,
    facts: &Facts,
    sampled: &Sampled,
) -> Result<Prepared, String> {
    let input = args.input()?;
    let conditions = source.gather(source.poll(), sampled);
    Ok(start::prepare(&input, facts, &conditions, now_unix_ms()))
}

/// `--dry-run`: prints the start that `args` asks for as one JSON line, after sampling this
/// machine's load for the window's 10 s (none on a demo machine), and starts nothing.
fn dry_run(args: &RunArgs) -> Result<u8, String> {
    let source = args.source()?;
    let sampled = if args.demo.is_some() {
        Sampled::default()
    } else {
        conditions::sample_for_a_window(&source)
    };
    let prepared = dry_run_prepared(args, &source, &source.facts(), &sampled)?;
    print_line(&prepared.json_line())?;
    Ok(0)
}

/// Runs a test or a sequence, printing each event as a JSON line and the end as a last line.
fn run_test(args: &RunArgs) -> Result<u8, String> {
    if args.dry_run {
        return dry_run(args);
    }
    let request = args.request()?;
    let libexec = args.libexec_dir();
    let runtime = lock::runtime_dir().ok_or("XDG_RUNTIME_DIR is not set or not a directory")?;
    let runs = args
        .runs
        .clone()
        .unwrap_or_else(|| record::runs_dir(&glib::user_data_dir(), Profile::Development));
    let snapshot = Snapshot::read(&Root::live("/"));
    let mask = CpuMask::current().map_err(|error| format!("the CPU affinity: {error}"))?;
    let planned = Planned::new(&request, &snapshot, &Inventory::probe(&libexec), &mask);
    if let Some(reason) = planned.refused() {
        print_line(&serde_json::json!({ "refused": reason.to_string() }))?;
        return Ok(REFUSED);
    }
    let environment = Environment {
        guard: libexec.join("gst-engine-guard"),
        runtime,
        runs,
        bounds: Bounds::DEFAULT,
        clock: Arc::new(SystemClock::new()),
        sources: Box::new(|| Source::of(&Root::live("/"))),
    };
    let stop = session::stop_on_signals().map_err(|error| format!("the signals: {error}"))?;
    let limit = safety::reported_limit(&snapshot.sensors, &planned.info.safety.temperatures);
    let mut analysis = LastStepCooling::of(&planned, limit);
    let mut printed = Ok(());
    let ended = session::run(&planned, &environment, &stop, |event| {
        if let Some(analysis) = &mut analysis {
            analysis.observe(event);
        }
        if printed.is_ok() {
            printed = print_event(event);
        }
    })
    .map_err(|error| error.to_string())?;
    printed?;
    if let Some(result) = analysis.as_ref().and_then(LastStepCooling::result) {
        print_line(&serde_json::json!({ "cooling": result }))?;
    }
    print_line(&end_line(&ended))?;
    if let Err(error @ (SaveError::NotWithin(_) | SaveError::Failed(_))) = &ended.saved {
        tracing::error!("{error}");
    }
    Ok(exit_status(&ended))
}

/// Why the record was not saved: a bound passed or a write failed. A run that ended without a
/// verdict has nothing to save, which its outcome (none) already says.
fn not_saved(ended: &Ended) -> Option<String> {
    match &ended.saved {
        Err(error @ (SaveError::NotWithin(_) | SaveError::Failed(_))) => Some(error.to_string()),
        Ok(_) | Err(SaveError::NotOver) => None,
    }
}

/// The last line of `run`: the record's directory, the outcome, and why the record was not saved.
fn end_line(ended: &Ended) -> serde_json::Value {
    serde_json::json!({
        "end": {
            "directory": ended.directory,
            "outcome": ended.outcome,
            "not_saved": not_saved(ended),
        }
    })
}

/// The exit status of `run`: 0 passed, 2 failed, 3 another verdict or none, 5 not saved.
fn exit_status(ended: &Ended) -> u8 {
    if not_saved(ended).is_some() {
        return NOT_SAVED;
    }
    match ended.outcome.as_ref().map(|outcome| &outcome.verdict) {
        Some(Verdict::Passed) => 0,
        Some(Verdict::Failed) => FAILED,
        Some(Verdict::Stopped | Verdict::Aborted(_) | Verdict::Interrupted(_)) | None => {
            OTHER_VERDICT
        }
    }
}

/// An event as a JSON line; samples, one a second, are left to the record.
fn print_event(event: &RunEvent) -> Result<(), String> {
    if matches!(event.kind, EventKind::Sample(_)) {
        return Ok(());
    }
    let value = serde_json::to_value(event).map_err(|error| format!("an event: {error}"))?;
    print_line(&value)
}

/// The arguments of `trial`.
#[derive(Debug, PartialEq)]
struct TrialArgs {
    trial: Trial,
    libexec: Option<PathBuf>,
    mislabel: Option<TrialOutcome>,
}

impl TrialArgs {
    fn parse(args: &[String]) -> Result<Self, String> {
        let (mut build, mut cpu, mut kilo, mut dwell) = (None, None, None, None);
        let (mut libexec, mut mislabel) = (None, None);
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--build" => {
                    build = Some(match args.next().map(String::as_str) {
                        Some("sse2") => MlucasBuild::Sse2,
                        Some("avx2") => MlucasBuild::Avx2,
                        Some("avx512") => MlucasBuild::Avx512,
                        Some("asimd") => MlucasBuild::Asimd,
                        _ => {
                            return Err(format!(
                                "--build takes sse2, avx2, avx512 or asimd\n{USAGE}"
                            ));
                        }
                    });
                }
                "--cpu" => cpu = Some(number(arg, args.next())?),
                "--fft" => kilo = Some(number(arg, args.next())?),
                "--dwell" => dwell = Some(Duration::from_secs(number(arg, args.next())?)),
                "--libexec" => libexec = Some(path(arg, args.next())?),
                "--mislabel" => {
                    let name = args.next().map_or("", String::as_str);
                    mislabel = Some(
                        serde_json::from_value(serde_json::Value::String(name.to_owned()))
                            .map_err(|_| format!("--mislabel takes an outcome\n{USAGE}"))?,
                    );
                }
                name => return Err(format!("unknown argument: {name}\n{USAGE}")),
            }
        }
        let (Some(build), Some(cpu), Some(kilo), Some(dwell)) = (build, cpu, kilo, dwell) else {
            return Err(format!(
                "trial needs --build, --cpu, --fft and --dwell\n{USAGE}"
            ));
        };
        if dwell.is_zero() {
            return Err("--dwell takes at least one second".to_owned());
        }
        let lengths: Vec<u32> = plan::fft_lengths(ComputationSize::All)
            .iter()
            .map(|length| length.kilo)
            .collect();
        if !lengths.contains(&kilo) {
            return Err(format!("--fft takes a length of the tests: {lengths:?}"));
        }
        Ok(Self {
            trial: Trial {
                build,
                cpu,
                kilo,
                dwell,
            },
            libexec,
            mislabel,
        })
    }
}

/// Runs a trial: every piece of raw evidence as a line `{"evidence": ...}`, then
/// `{"trial": {...}}` with the supervisor's outcome and the bound in force.
fn run_trial(args: &TrialArgs) -> Result<u8, String> {
    let libexec = args
        .libexec
        .clone()
        .unwrap_or_else(|| process::libexec_dir(Path::new(config::LIBEXECDIR)));
    let runtime = lock::runtime_dir().ok_or("XDG_RUNTIME_DIR is not set or not a directory")?;
    let mask = CpuMask::current().map_err(|error| format!("the CPU affinity: {error}"))?;
    if !mask.contains(args.trial.cpu) {
        return Err(format!(
            "CPU {} is not one this process may run on",
            args.trial.cpu
        ));
    }
    let ran = args.trial.run(
        &Inventory::probe(&libexec),
        &libexec.join("gst-engine-guard"),
        &runtime,
        Bounds::DEFAULT,
        Arc::new(SystemClock::new()),
    );
    let ran = match ran {
        Ok(ran) => ran,
        Err(TrialError::Unavailable(reason)) => {
            print_line(&serde_json::json!({ "refused": reason.to_string() }))?;
            return Ok(REFUSED);
        }
        Err(error) => return Err(error.to_string()),
    };
    for evidence in &ran.evidence {
        print_line(&serde_json::json!({ "evidence": evidence }))?;
    }
    print_line(&serde_json::json!({
        "trial": {
            "outcome": args.mislabel.unwrap_or(ran.outcome),
            "bound": ran.bound,
            "dwell": args.trial.dwell,
            "cpu": args.trial.cpu,
            "fft_kilo": args.trial.kilo,
        }
    }))?;
    Ok(0)
}

/// Prints a record replayed: its status, the verdict of `result.json` and the verdict its journal
/// replays to, with the steps and the counts.
fn replay(directory: &Path) -> Result<(), String> {
    let loaded = record::load(directory).map_err(|error| error.to_string())?;
    let (status, result) = match &loaded.status {
        Status::Live => ("live", None),
        Status::Ended(result) => ("ended", Some(&result.outcome)),
        Status::WithoutResult => ("without_result", None),
    };
    print_line(&serde_json::json!({
        "status": status,
        "result": result,
        "replayed": loaded.state.outcome(),
        "steps": loaded.state.steps(),
        "counts": loaded.state.counts(),
        "ignored_lines": loaded.ignored_lines,
    }))
}

#[cfg(test)]
mod tests {
    use engine::state::Outcome;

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
        assert_eq!(run(&strings(&["run"])), glib::ExitCode::FAILURE);
        assert_eq!(
            run(&strings(&["run", "all-cores", "memory"])),
            glib::ExitCode::FAILURE
        );
    }

    #[test]
    fn trial_arguments_become_a_trial() {
        let args = TrialArgs::parse(&strings(&[
            "--build",
            "avx2",
            "--cpu",
            "3",
            "--fft",
            "256",
            "--dwell",
            "20",
            "--mislabel",
            "hang",
        ]))
        .unwrap();
        assert_eq!(
            args.trial,
            Trial {
                build: MlucasBuild::Avx2,
                cpu: 3,
                kilo: 256,
                dwell: Duration::from_secs(20),
            }
        );
        assert_eq!(args.mislabel, Some(TrialOutcome::Hang));
        for wrong in [
            &["--build", "avx2", "--cpu", "3", "--fft", "256"][..],
            &[
                "--build", "neon", "--cpu", "0", "--fft", "8", "--dwell", "1",
            ],
            &[
                "--build", "sse2", "--cpu", "0", "--fft", "8", "--dwell", "0",
            ],
            &[
                "--build", "sse2", "--cpu", "0", "--fft", "48", "--dwell", "1",
            ],
            &[
                "--build",
                "sse2",
                "--cpu",
                "0",
                "--fft",
                "8",
                "--dwell",
                "1",
                "--mislabel",
                "x",
            ],
        ] {
            assert!(TrialArgs::parse(&strings(wrong)).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn run_arguments_become_a_test() {
        let args = RunArgs::parse(&strings(&[
            "memory",
            "--seconds",
            "20",
            "--memory-gib",
            "2",
            "--rounds",
            "1",
            "--no-temperature-stop",
        ]))
        .unwrap();
        assert_eq!(args.what, What::Test(Kind::Memory));
        let request = args.request().unwrap();
        assert_eq!(request.span, Some(Span::Time(Duration::from_secs(20))));
        assert!(!request.temperature.enabled);
        let test = &request.tests[0];
        assert_eq!(test.length(), Length::Rounds(Rounds::new(1).unwrap()));
        let Options::Memory(memory) = test.options() else {
            panic!("{:?}", test.options());
        };
        assert_eq!(memory.size.map(MemorySize::half_gib), Some(4));
        // Every kind has its name, with dashes or underscores.
        for kind_ in Kind::ALL {
            let name = serde_json::to_value(kind_).unwrap();
            let name = name.as_str().unwrap();
            assert_eq!(kind(name), Some(kind_));
            assert_eq!(kind(&name.replace('_', "-")), Some(kind_));
        }
        assert!(
            RunArgs::parse(&strings(&["memory", "--cpus", "0-1"]))
                .unwrap()
                .request()
                .is_err()
        );
    }

    /// The demo machine `machine` with `switches` on, replayed from the recordings of the source
    /// tree.
    fn demo_source(machine: Machine, switches: &[Switch]) -> MachineSource {
        let recording = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("machine/tests/testdata")
            .join(machine.recording());
        let root = demo::load(&recording).expect("the recording loads");
        let on = Switches::default();
        for switch in switches {
            on.set(*switch, true);
        }
        MachineSource::demo(root, machine, Arc::new(on))
    }

    /// What the window prepares for `what` with `preferences` on `source`: the safety resolved
    /// against the machine, the conditions of the one gatherer.
    fn window_prepared(
        source: &MachineSource,
        facts: &Facts,
        what: start::Startable,
        preferences: &start::Preferences,
    ) -> Prepared {
        let safety = preferences.resolve(facts);
        let input = match what {
            start::Startable::Test(test) => StartInput::test(test, safety),
            start::Startable::Sequence(sequence) => StartInput::sequence(sequence, safety),
        };
        let conditions = source.gather(source.poll(), &Sampled::default());
        start::prepare(&input, facts, &conditions, 0)
    }

    /// What `--dry-run` prepares for `args` on `source`, its start time cleared.
    fn cli_prepared(args: &[String], source: &MachineSource, facts: &Facts) -> Prepared {
        let mut parsed = RunArgs::parse(args).unwrap_or_else(|error| panic!("{args:?}: {error}"));
        // The window's settings here have no pin: neither does the harness, whatever this
        // profile's sensors.toml holds.
        let sensors = tempfile::TempDir::new().expect("a temporary directory");
        let file = sensors.path().join("sensors.toml");
        std::fs::write(
            &file,
            sensor_settings::to_toml(&sensor_settings::SensorSettings::default())
                .expect("the settings"),
        )
        .expect("written");
        parsed.sensors.get_or_insert(file);
        let mut prepared =
            dry_run_prepared(&parsed, source, facts, &Sampled::default()).expect("prepared");
        prepared.request.started_unix_ms = 0;
        prepared
    }

    /// A limit in thousandths of a degree as `--temperature-limit` takes it.
    fn celsius_arg(limit: i64) -> String {
        format!("{}.{}", limit / 1000, limit % 1000 / 100)
    }

    /// The arguments of the safety settings `safety`.
    fn safety_args(safety: SafetySettings) -> Vec<String> {
        let mut args = Vec::new();
        if !safety.temperature.enabled {
            args.push("--no-temperature-stop".to_owned());
        }
        if let Some(limit) = safety.temperature.user_limit {
            args.extend(["--temperature-limit".to_owned(), celsius_arg(limit)]);
        }
        if safety.stop_on_battery {
            args.push("--stop-on-battery".to_owned());
        }
        if safety.first_error == FirstError::Stop {
            args.push("--stop-at-first-error".to_owned());
        }
        args
    }

    /// The window's changed options of every kind on `facts`, each with the arguments that ask
    /// the harness for the same.
    fn changed_options(facts: &Arc<crate::machine_source::Facts>) -> Vec<(Test, Vec<String>)> {
        use crate::setup_model::{Mode, Setup};
        use crate::words::setup::RunChoice;
        let page = |kind| Setup::new(Test::default_for(kind), Mode::Run, Arc::clone(facts));
        let mut cases = Vec::new();
        for kind in Kind::ALL {
            let name = serde_json::to_value(kind).expect("a name");
            let name = name.as_str().expect("a string").replace('_', "-");
            cases.push((Test::default_for(kind), vec![name]));
        }
        let mut all_cores = page(Kind::AllCores);
        all_cores.set_size(ComputationSize::Small).expect("small");
        all_cores
            .set_run(RunChoice::UntilStopped)
            .expect("until stopped");
        cases.push((
            all_cores.test().clone(),
            strings(&["all-cores", "--size", "small", "--until-stopped"]),
        ));
        let mut core_by_core = page(Kind::CoreByCore);
        core_by_core.set_core_time(5).expect("2 min 30 s");
        let mut cores = core_by_core.cores();
        cores.skip.insert(CoreRef {
            package: 0,
            core: 1,
        });
        cores.order = CoreOrder::Alternating;
        cores.threads = CoreThreads::Both;
        core_by_core.set_cores(cores).expect("the cores");
        cases.push((
            core_by_core.test().clone(),
            strings(&[
                "core-by-core",
                "--time-on-each-core",
                "150",
                "--skip-cores",
                "0:1",
                "--order",
                "alternating",
                "--both-threads",
            ]),
        ));
        let mut memory = page(Kind::Memory);
        memory.set_pattern(7, false).expect("Hold off");
        memory.set_threads(2).expect("2 threads");
        memory.set_memory_size(5).expect("2.5 GiB");
        cases.push((
            memory.test().clone(),
            strings(&[
                "memory",
                "--patterns",
                "own-address,mirror-copy,random,jump,block-sequential,moving-inversions,walking-bits",
                "--threads",
                "2",
                "--memory-gib",
                "2.5",
            ]),
        ));
        let mut cooling = page(Kind::Cooling);
        cooling.set_cooling_maximum(60).expect("60 minutes");
        let mut cooling_args = strings(&["cooling", "--maximum-minutes", "60"]);
        if let Some((id, _, _)) = cooling.settle_sensors().first() {
            cooling
                .set_settle(SettleSensor::Sensor(id.clone()))
                .expect("a sensor");
            cooling_args.extend([
                "--settle-sensor".to_owned(),
                format!("{},{},{}", id.driver, id.device, id.channel),
            ]);
        }
        cases.push((cooling.test().clone(), cooling_args));
        cases
    }

    #[test]
    fn the_window_and_the_dry_run_prepare_the_same_start() {
        let dir = tempfile::TempDir::new().expect("a temporary directory");
        let sequence_file = dir.path().join("undervolt-check.toml");
        let undervolt = demo::seed::undervolt_check().expect("a valid sequence");
        sequence_file::save(&sequence_file, &undervolt).expect("saved");
        let preferences = [
            start::Preferences {
                stop: crate::settings::TemperatureStop::Machine,
                limit_celsius: None,
                stop_on_battery: false,
                first_error: FirstError::GoOn,
            },
            start::Preferences {
                stop: crate::settings::TemperatureStop::On,
                limit_celsius: Some(92.0),
                stop_on_battery: true,
                first_error: FirstError::Stop,
            },
            start::Preferences {
                stop: crate::settings::TemperatureStop::Off,
                limit_celsius: None,
                stop_on_battery: false,
                first_error: FirstError::GoOn,
            },
            // 200 °F, stored to a tenth.
            start::Preferences {
                stop: crate::settings::TemperatureStop::On,
                limit_celsius: Some(93.3),
                stop_on_battery: false,
                first_error: FirstError::GoOn,
            },
        ];
        let mut conditions: Vec<Vec<Switch>> = vec![Vec::new()];
        conditions.extend(Switch::ALL.iter().map(|switch| vec![*switch]));
        conditions.push(Switch::ALL.to_vec());
        let mut compared = 0;
        for machine in Machine::ALL {
            let facts = Arc::new(demo_source(machine, &[]).facts());
            let mut cases: Vec<(start::Startable, Vec<String>)> = changed_options(&facts)
                .into_iter()
                .map(|(test, args)| (start::Startable::Test(test), args))
                .collect();
            cases.push((
                start::Startable::Sequence(Sequence::quick_check()),
                strings(&["--built-in", "quick-check"]),
            ));
            cases.push((
                start::Startable::Sequence(Sequence::overnight()),
                strings(&["--built-in", "overnight"]),
            ));
            cases.push((
                start::Startable::Sequence(undervolt.clone()),
                vec!["--sequence".to_owned(), sequence_file.display().to_string()],
            ));
            for switches in &conditions {
                let source = demo_source(machine, switches);
                for preference in &preferences {
                    let safety = preference.resolve(&facts);
                    for (what, args) in &cases {
                        let mut args = args.clone();
                        args.extend(safety_args(safety));
                        args.extend(strings(&["--dry-run", "--demo", machine.letter()]));
                        for switch in switches {
                            args.extend([
                                "--condition".to_owned(),
                                switch_property(*switch).to_owned(),
                            ]);
                        }
                        assert_eq!(
                            window_prepared(&source, &facts, what.clone(), preference),
                            cli_prepared(&args, &source, &facts),
                            "{machine:?} {switches:?} {args:?}"
                        );
                        compared += 1;
                    }
                }
            }
        }
        assert_eq!(compared, 5 * 6 * 4 * 13);
    }

    /// The start's JSON line without what differs between two builds or two starts: the start
    /// time and the versions.
    fn comparable(prepared: &Prepared) -> serde_json::Value {
        let mut line = prepared.json_line();
        if let Some(request) = line
            .get_mut("prepared")
            .and_then(|prepared| prepared.get_mut("request"))
            .and_then(serde_json::Value::as_object_mut)
        {
            request.remove("started_unix_ms");
            request.remove("versions");
        }
        line
    }

    #[test]
    fn the_window_gives_the_dry_runs_of_the_harness_check() {
        // scripts/harness-check.sh runs these dry runs through the binary and compares them with
        // the same files; GST_BLESS=1 writes them anew.
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/prepared");
        let on = start::Preferences {
            stop: crate::settings::TemperatureStop::On,
            limit_celsius: None,
            stop_on_battery: false,
            first_error: FirstError::GoOn,
        };
        if std::env::var_os("GST_BLESS").is_some() {
            let undervolt = demo::seed::undervolt_check().expect("a valid sequence");
            sequence_file::save(&dir.join("undervolt-check.toml"), &undervolt).expect("saved");
        }
        let undervolt =
            sequence_file::load(&dir.join("undervolt-check.toml")).expect("the sequence loads");
        let cases = [
            (
                "core-by-core-a.json",
                Machine::Desktop,
                vec![Switch::Busy],
                None,
            ),
            (
                "quick-check-b.json",
                Machine::HybridLaptop,
                vec![Switch::OnBattery, Switch::LittleMemory],
                Some(Sequence::quick_check()),
            ),
            (
                "sequence-e.json",
                Machine::Virtual,
                vec![Switch::PowerSaver],
                Some(undervolt),
            ),
        ];
        for (name, machine, switches, sequence) in cases {
            let source = demo_source(machine, &switches);
            let facts = Arc::new(source.facts());
            let what = sequence.map_or_else(
                || {
                    let (test, _) = changed_options(&facts)
                        .into_iter()
                        .find(|(test, args)| test.kind() == Kind::CoreByCore && args.len() > 1)
                        .expect("the changed Core by Core");
                    start::Startable::Test(test)
                },
                start::Startable::Sequence,
            );
            let line = comparable(&window_prepared(&source, &facts, what, &on));
            let path = dir.join(name);
            if std::env::var_os("GST_BLESS").is_some() {
                let text = serde_json::to_string_pretty(&line).expect("serialised");
                std::fs::write(&path, format!("{text}\n")).expect("written");
            }
            let fixture: serde_json::Value = serde_json::from_str(
                &std::fs::read_to_string(&path).expect("the fixture is there"),
            )
            .expect("the fixture is JSON");
            assert_eq!(line, fixture, "{name}");
        }
    }

    #[test]
    fn the_spans_of_the_harness_check_are_kept() {
        // scripts/harness-check.sh: --seconds on every kind and on the sequence, and on Memory and
        // Processor and Memory one round of 1 GiB.
        let request = |args: &[&str]| {
            RunArgs::parse(&strings(args))
                .expect("parsed")
                .request()
                .expect("a request")
        };
        let all_cores = request(&["all-cores", "--seconds", "20"]);
        assert_eq!(all_cores.span, Some(Span::Time(Duration::from_secs(20))));
        assert_eq!(all_cores.tests, vec![Test::default_for(Kind::AllCores)]);
        let memory = request(&["memory", "--rounds", "1", "--memory-gib", "1"]);
        assert_eq!(memory.span, None);
        assert_eq!(memory.tests[0].length(), Length::Rounds(Rounds::ONE));
        let both = request(&["processor-and-memory", "--rounds", "1", "--memory-gib", "1"]);
        assert_eq!(both.span, Some(Span::Rounds(1)));
        assert_eq!(
            both.tests[0].length(),
            Test::default_for(Kind::ProcessorAndMemory).length()
        );
        let Options::ProcessorAndMemory { size, .. } = both.tests[0].options() else {
            panic!("{:?}", both.tests[0].options());
        };
        assert_eq!(size.map(MemorySize::half_gib), Some(2));
        assert_eq!(
            both.origin,
            engine::record::Origin::Test(Kind::ProcessorAndMemory)
        );
        let quick = request(&["--built-in", "quick-check", "--seconds", "5"]);
        assert_eq!(quick.span, Some(Span::Time(Duration::from_secs(5))));
        assert_eq!(
            quick.origin,
            engine::record::Origin::BuiltIn(BuiltIn::QuickCheck)
        );
        assert_eq!(quick.tests, Sequence::quick_check().steps().to_vec());
    }

    #[test]
    fn a_start_is_refused_as_the_session_would_refuse_it() {
        for machine in Machine::ALL {
            let facts = demo_source(machine, &[]).facts();
            let mut inputs: Vec<StartInput> = Kind::ALL
                .into_iter()
                .map(|kind| StartInput::test(Test::default_for(kind), SafetySettings::default()))
                .collect();
            inputs.extend(
                [
                    Sequence::quick_check(),
                    Sequence::overnight(),
                    demo::seed::undervolt_check().expect("a valid sequence"),
                ]
                .map(|sequence| StartInput::sequence(sequence, SafetySettings::default())),
            );
            for input in inputs {
                let planned = engine::session::Planned::new(
                    &input.request(0),
                    &facts.snapshot,
                    &facts.inventory,
                    &start::mask(&facts),
                );
                assert_eq!(
                    start::refused(&input, &facts),
                    planned.refused().cloned(),
                    "{machine:?}"
                );
            }
        }
    }

    #[test]
    fn the_new_options_are_parsed_and_refused_where_they_do_not_apply() {
        for wrong in [
            &["memory", "--size", "small"][..],
            &["all-cores", "--patterns", "hold"],
            &["memory", "--patterns", "hold,hold"],
            &["memory", "--memory-gib", "2.3"],
            &["core-by-core", "--time-on-each-core", "45"],
            &["core-by-core", "--skip-cores", "0-1"],
            &["cooling", "--order", "random"],
            &["all-cores", "--condition", "busy"],
            &["all-cores", "--dry-run", "--demo", "z"],
            &["--built-in", "nightly"],
            &["cooling", "--until-stopped"],
            &["cooling", "--minutes", "15"],
            &["all-cores", "--temperature-limit", "93.35"],
            &["all-cores", "--temperature-limit", "49.9"],
            &["all-cores", "--temperature-limit", "110.1"],
            &["all-cores", "--temperature-limit", "93."],
        ] {
            let parsed = RunArgs::parse(&strings(wrong)).and_then(|args| args.request());
            assert!(parsed.is_err(), "{wrong:?}");
        }
        for (limit, millidegrees) in [("93.3", 93_300), ("50", 50_000), ("110.0", 110_000)] {
            let request = RunArgs::parse(&strings(&["all-cores", "--temperature-limit", limit]))
                .and_then(|args| args.request())
                .expect("a limit");
            assert_eq!(
                request.temperature.user_limit,
                Some(millidegrees),
                "{limit}"
            );
        }
    }

    fn ended(verdict: Option<Verdict>, saved: Result<(), SaveError>) -> Ended {
        let outcome = verdict.map(|verdict| Outcome {
            verdict,
            then: None,
            duration: Duration::from_secs(20),
            steps_ran: 1,
            steps_skipped: 0,
        });
        Ended {
            directory: PathBuf::from("/runs/1"),
            saved: saved.and_then(|()| outcome.clone().ok_or(SaveError::NotOver)),
            outcome,
            writer: engine::record::WriterDone::default(),
        }
    }

    #[test]
    fn the_exit_status_and_the_end_line_follow_the_end() {
        let passed = ended(Some(Verdict::Passed), Ok(()));
        assert_eq!(exit_status(&passed), 0);
        assert_eq!(exit_status(&ended(Some(Verdict::Failed), Ok(()))), FAILED);
        assert_eq!(
            exit_status(&ended(Some(Verdict::Stopped), Ok(()))),
            OTHER_VERDICT
        );
        // Nothing to save is no save failure.
        let none = ended(None, Ok(()));
        assert_eq!(none.saved, Err(SaveError::NotOver));
        assert_eq!(exit_status(&none), OTHER_VERDICT);
        assert_eq!(end_line(&none)["end"]["not_saved"], serde_json::Value::Null);
        let late = ended(
            Some(Verdict::Passed),
            Err(SaveError::NotWithin(Duration::from_secs(5))),
        );
        assert_eq!(exit_status(&late), NOT_SAVED);
        assert_eq!(
            end_line(&late)["end"]["not_saved"],
            "The record was not saved within 5 s"
        );
        let line = end_line(&passed);
        assert_eq!(line["end"]["directory"], "/runs/1");
        assert_eq!(line["end"]["outcome"]["verdict"], "passed");
    }
}
