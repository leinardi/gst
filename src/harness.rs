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
    io::{self, Write},
    path::{Path, PathBuf},
    str::FromStr,
    sync::Arc,
    time::Duration,
};

use engine::{
    inventory::{CpuMask, Inventory},
    lock::{self, AcquireError},
    plan, process,
    record::{self, SaveError, Status},
    safety,
    safety::TemperaturePreference,
    session::{self, Ended, Environment, LastStepCooling, Planned, StartError},
    supervisor::{Bounds, EventKind, FirstError},
    test::{ComputationSize, LoadPattern},
    trial::{Outcome as TrialOutcome, Trial, TrialError},
};
use gtk::glib;
use machine::{Root, Snapshot, features::MlucasBuild, sampler::Source, time::SystemClock};

use crate::{
    cli::{
        self,
        printer::{DRAIN, Printer},
        run_args::{Caller, Problem, RunArgs, now_unix_ms},
        status::REFUSED,
    },
    conditions, config,
    demo::{self, Machine, Switch, Switches, controls::switch_property},
    machine_source::{Facts, MachineSource, Sampled},
    start::{self, Prepared, SafetySettings},
};

/// The first argument that selects the harness.
pub const ARGUMENT: &str = "harness";

const USAGE: &str = "usage: gst harness machine
       gst harness run <kind> [options]
       gst harness run --sequence <file> | --built-in <quick-check|overnight> [options]
       gst harness replay <record directory>
       gst harness trial --build <sse2|avx2|avx512|asimd> --cpu <n> --fft <K> --dwell <seconds>
                         [--load-pattern <steady|load-and-idle|rapid>] [--libexec <dir>]
                         [--mislabel <outcome>]

kinds: all-cores, core-by-core, processor-diagnostic, memory, cooling, processor-and-memory
options: --seconds <n> | --minutes <n> | --duration <45m, 2h, 1h30m> | --rounds <n> (on
           processor-and-memory, the worker's) | --until-stopped,
         --cpus <list>, --size <all|small|medium|large>,
         --instruction-set <automatic|sse2|avx2|avx512>,
         --time-on-each-core <seconds, a multiple of 30>, --skip-cores <package:core,...>,
         --order <in-sequence|alternating|random|preferred-first>, --both-threads,
         --memory-gib <GiB in steps of 0.5, as 2 or 2.5>, --threads <n>,
         --patterns <name,...> (own-address, mirror-copy, random, jump, block-sequential,
           moving-inversions, walking-bits, hold; in the order they run),
         --settle-sensor <driver,device,channel>, --maximum-minutes <n>,
         --stop-at-first-error | --continue-at-first-error,
         --temperature-limit <celsius, as 92 or 93.3>, --no-temperature-stop,
         --stop-on-battery | --no-stop-on-battery (the safety settings: by default the stop
           on, no limit of the user's, no stop on battery, an error does not end the run),
         --libexec <dir>, --runs <dir>,
         --sensors <file> (the pins and the derived power; else the Devel profile's
           sensors.toml, as the window reads it)
dry run: --dry-run prints {\"prepared\": {request, warnings}} as one line and starts nothing; it
         samples this machine's load for 10 s first, as the window does; --demo <a|b|c|d|e> with
         --condition <power-saver|on-battery|busy|little-memory> (repeatable) runs it on a demo
         machine with those conditions instead
exit: 0 passed, 2 failed, 3 another verdict, 4 refused here or by another run, 5 record not
      saved, 1 any other error
trial: prints the raw evidence and the supervisor's outcome; --load-pattern runs it as one Core by
       Core turn under that pattern; --mislabel, for the campaign's own test, prints that
       outcome instead; exit 0 when it ran, 4 when the build is missing";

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
        [command, rest @ ..] if command == "run" => HarnessRun::parse(rest)
            .map_err(|problem| match problem {
                Problem::Usage(message) => format!("{message}\n{USAGE}"),
                Problem::Failed(message) => message,
            })
            .and_then(|run_args| run_test(&run_args)),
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

/// A number of an option of `trial`.
fn number<T: FromStr>(option: &str, value: Option<&String>) -> Result<T, String> {
    value
        .and_then(|value| value.parse().ok())
        .ok_or_else(|| format!("{option} takes a number\n{USAGE}"))
}

/// A directory an option of `trial` names.
fn path(option: &str, value: Option<&String>) -> Result<PathBuf, String> {
    value
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| format!("{option} takes a directory\n{USAGE}"))
}

/// A condition of `--condition` by its name: `power-saver`, `on-battery`, `busy`,
/// `little-memory`.
fn condition(value: Option<&String>) -> Result<Switch, Problem> {
    Switch::ALL
        .into_iter()
        .find(|switch| value.is_some_and(|value| value == switch_property(*switch)))
        .ok_or_else(|| {
            Problem::Usage(
                "--condition takes power-saver, on-battery, busy or little-memory".to_owned(),
            )
        })
}

/// The safety settings of the harness's runs before their options: fixed, not the window's
/// Preferences, so that its checks do not depend on the profile. The temperature stop is on
/// without a limit of the user's, a switch to battery does not stop the run, and an error does
/// not end it.
const SAFETY: SafetySettings = SafetySettings {
    temperature: TemperaturePreference {
        enabled: true,
        user_limit: None,
    },
    stop_on_battery: false,
    first_error: FirstError::GoOn,
};

/// The arguments of `run`: the run options of `gst run`, and the dry run of the harness's own.
#[derive(Debug, Default, PartialEq)]
struct HarnessRun {
    args: RunArgs,
    /// `--dry-run`: prints what would start, with its warnings, and starts nothing.
    dry_run: bool,
    /// `--demo`: the dry run on a demo machine, with the conditions of `--condition`.
    demo: Option<Machine>,
    conditions: Vec<Switch>,
}

impl HarnessRun {
    fn parse(args: &[String]) -> Result<Self, Problem> {
        let (mut dry_run, mut demo, mut conditions) = (false, None, Vec::new());
        let parsed = RunArgs::parse_with(args, Caller::Harness, |option, values| {
            match option {
                "--dry-run" => dry_run = true,
                "--demo" => {
                    let letter = values.next().map_or("", String::as_str);
                    demo = Some(Machine::from_letter(letter).ok_or_else(|| {
                        Problem::Usage("--demo takes a, b, c, d or e".to_owned())
                    })?);
                }
                "--condition" => conditions.push(condition(values.next())?),
                _ => return Ok(false),
            }
            Ok(true)
        })?;
        if (demo.is_some() || !conditions.is_empty()) && !dry_run {
            return Err(Problem::Usage(
                "--demo and --condition need --dry-run".to_owned(),
            ));
        }
        Ok(Self {
            args: parsed,
            dry_run,
            demo,
            conditions,
        })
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
                libexec: self.args.libexec_dir(),
                runtime: lock::runtime_dir(),
            }),
        }
    }
}

/// What the dry run of `args` prepares on `source`, whose facts are `facts`, with the conditions
/// `sampled` there: the function behind `--dry-run`.
fn dry_run_prepared(
    args: &RunArgs,
    source: &MachineSource,
    facts: &Facts,
    sampled: &Sampled,
) -> Result<Prepared, String> {
    let input = args.input(SAFETY).map_err(|problem| problem.to_string())?;
    let conditions = source.gather(source.poll(), sampled);
    Ok(start::prepare(&input, facts, &conditions, now_unix_ms()))
}

/// `--dry-run`: prints the start that `args` asks for as one JSON line, after sampling this
/// machine's load for the window's 10 s (none on a demo machine), and starts nothing.
fn dry_run(args: &HarnessRun) -> Result<u8, String> {
    let source = args.source()?;
    let sampled = if args.demo.is_some() {
        Sampled::default()
    } else {
        conditions::sample_for_a_window(&source)
    };
    let prepared = dry_run_prepared(&args.args, &source, &source.facts(), &sampled)?;
    print_line(&prepared.json_line())?;
    Ok(0)
}

/// Runs a test or a sequence, printing each event as a JSON line and the end as a last line,
/// through the printer of `gst run`: standard output that stalls or closes delays neither the stop
/// nor the save.
fn run_test(harness_args: &HarnessRun) -> Result<u8, String> {
    if harness_args.dry_run {
        return dry_run(harness_args);
    }
    let args = &harness_args.args;
    let request = args
        .request(SAFETY)
        .map_err(|problem| problem.to_string())?;
    let libexec = args.libexec_dir();
    let runtime = lock::runtime_dir().ok_or("XDG_RUNTIME_DIR is not set or not a directory")?;
    let snapshot = Snapshot::read(&Root::live("/"));
    let mask = CpuMask::current().map_err(|error| format!("the CPU affinity: {error}"))?;
    let planned = Planned::new(&request, &snapshot, &Inventory::probe(&libexec), &mask);
    let printer = Printer::stdout().map_err(|error| format!("the printer: {error}"))?;
    if let Some(reason) = planned.refused() {
        let line = serde_json::json!({ "refused": reason.to_string() });
        printer.finish(vec![line.to_string()], DRAIN);
        return Ok(REFUSED);
    }
    let environment = Environment {
        guard: libexec.join("gst-engine-guard"),
        runtime,
        runs: args.runs_dir(),
        bounds: Bounds::DEFAULT,
        clock: Arc::new(SystemClock::new()),
        sources: Box::new(|| Source::of(&Root::live("/"))),
        machine: engine::retest::machine_id(std::path::Path::new(engine::retest::MACHINE_ID)),
    };
    let stop = session::stop_on_signals().map_err(|error| format!("the signals: {error}"))?;
    let limit = safety::reported_limit(&snapshot.sensors, &planned.info.safety.temperatures);
    let mut analysis = LastStepCooling::of(&planned, limit);
    let ended = session::run(&planned, &environment, &stop, |event| {
        crate::log::run_event(event);
        if let Some(analysis) = &mut analysis {
            analysis.observe(event);
        }
        // Samples, one a second, are left to the record.
        if !matches!(event.kind, EventKind::Sample(_)) {
            match serde_json::to_string(event) {
                Ok(line) => printer.line(line),
                Err(error) => tracing::warn!("An event could not be written: {error}"),
            }
        }
    });
    crate::log::session_returned(ended.as_ref());
    let ended = match ended {
        Ok(ended) => ended,
        Err(error) => {
            let status = cli::start_status(&error);
            if let StartError::Lock(AcquireError::Refused(refused)) = &error {
                let line = serde_json::json!({ "refused": refused.to_string() });
                printer.finish(vec![line.to_string()], DRAIN);
                return Ok(status);
            }
            printer.finish(Vec::new(), DRAIN);
            return Err(error.to_string());
        }
    };
    let mut last = Vec::new();
    if let Some(result) = analysis.as_ref().and_then(LastStepCooling::result) {
        last.push(serde_json::json!({ "cooling": result }).to_string());
    }
    last.push(end_line(&ended).to_string());
    if let Err(error @ (SaveError::NotWithin(_) | SaveError::Failed(_))) = &ended.saved {
        tracing::error!("{error}");
    }
    let finished = printer.finish(last, DRAIN);
    if !finished.complete {
        tracing::warn!(
            dropped = finished.dropped,
            "Standard output did not take the last lines within {} s",
            DRAIN.as_secs()
        );
    }
    Ok(cli::exit_status(&ended))
}

/// The last line of `run`: the record's directory, the outcome, and why the record was not saved.
fn end_line(ended: &Ended) -> serde_json::Value {
    serde_json::json!({
        "end": {
            "directory": ended.directory,
            "outcome": ended.outcome,
            "not_saved": cli::not_saved(ended),
        }
    })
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
        let mut pattern = LoadPattern::Steady;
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
                "--load-pattern" => {
                    pattern = match args.next().map(String::as_str) {
                        Some("steady") => LoadPattern::Steady,
                        Some("load-and-idle") => LoadPattern::LoadAndIdle,
                        Some("rapid") => LoadPattern::RapidLoadAndIdle,
                        _ => {
                            return Err(format!(
                                "--load-pattern takes steady, load-and-idle or rapid\n{USAGE}"
                            ));
                        }
                    };
                }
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
                pattern,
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
    use std::path::PathBuf;

    use engine::{
        plan::Span,
        sequence::{BuiltIn, Sequence, file as sequence_file},
        state::{Outcome, Verdict},
        supervisor::FirstError,
        test::{
            ComputationSize, CoreOrder, CoreRef, CoreThreads, Kind, Length, MemorySize, Options,
            Rounds, SettleSensor, Test,
        },
    };

    use super::*;
    use crate::{
        cli::{
            exit_status,
            status::{FAILED, NOT_SAVED, OTHER_VERDICT},
        },
        sensor_settings,
        start::{SafetySettings, StartInput},
    };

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
            "--load-pattern",
            "rapid",
            "--mislabel",
            "guard_failed",
        ]))
        .unwrap();
        assert_eq!(
            args.trial,
            Trial {
                build: MlucasBuild::Avx2,
                cpu: 3,
                kilo: 256,
                dwell: Duration::from_secs(20),
                pattern: LoadPattern::RapidLoadAndIdle,
            }
        );
        assert_eq!(args.mislabel, Some(TrialOutcome::GuardFailed));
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
            &[
                "--build",
                "sse2",
                "--cpu",
                "0",
                "--fft",
                "8",
                "--dwell",
                "1",
                "--load-pattern",
                "slow",
            ],
        ] {
            assert!(TrialArgs::parse(&strings(wrong)).is_err(), "{wrong:?}");
        }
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
        let mut parsed =
            HarnessRun::parse(args).unwrap_or_else(|error| panic!("{args:?}: {error}"));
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
        parsed.args.sensors.get_or_insert(file);
        let mut prepared =
            dry_run_prepared(&parsed.args, source, facts, &Sampled::default()).expect("prepared");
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
        let sequence_file = dir.path().join("curve-tuning.toml");
        let tuning = demo::seed::curve_tuning().expect("a valid sequence");
        sequence_file::save(&sequence_file, &tuning).expect("saved");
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
                start::Startable::Sequence(tuning.clone()),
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
            let tuning = demo::seed::curve_tuning().expect("a valid sequence");
            sequence_file::save(&dir.join("curve-tuning.toml"), &tuning).expect("saved");
        }
        let tuning =
            sequence_file::load(&dir.join("curve-tuning.toml")).expect("the sequence loads");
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
                Some(tuning),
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
            RunArgs::parse(&strings(args), Caller::Harness)
                .expect("parsed")
                .request(SAFETY)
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
                    demo::seed::curve_tuning().expect("a valid sequence"),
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
    fn the_dry_run_s_own_options_are_refused_without_it() {
        for wrong in [
            &["all-cores", "--condition", "busy"][..],
            &["all-cores", "--demo", "a"],
            &["all-cores", "--dry-run", "--demo", "z"],
            &["all-cores", "--dry-run", "--condition", "noisy"],
        ] {
            assert!(
                matches!(HarnessRun::parse(&strings(wrong)), Err(Problem::Usage(_))),
                "{wrong:?}"
            );
        }
        let parsed = HarnessRun::parse(&strings(&[
            "all-cores",
            "--dry-run",
            "--demo",
            "b",
            "--condition",
            "busy",
        ]))
        .expect("parsed");
        assert!(parsed.dry_run);
        assert_eq!(parsed.demo, Some(Machine::HybridLaptop));
        assert_eq!(parsed.conditions, vec![Switch::Busy]);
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
