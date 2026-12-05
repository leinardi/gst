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
    collections::BTreeMap,
    io::{self, Write},
    path::{Path, PathBuf},
    str::FromStr,
    sync::Arc,
    time::Duration,
};

use engine::{
    cooling::Analysis,
    inventory::{CpuMask, Inventory},
    lock,
    plan::{self, Plan, Span},
    process,
    record::{self, Origin, Profile, SaveError, Status},
    safety::{self, TemperaturePreference},
    sequence::{OnFailure, file as sequence_file},
    session::{self, Ended, Environment, Planned, Request},
    state::Verdict,
    supervisor::{Bounds, EventKind, FirstError, RunEvent},
    test::{ComputationSize, CpuChoice, Kind, Length, MemorySize, Minutes, Options, Rounds, Test},
    trial::{Outcome as TrialOutcome, Trial, TrialError},
};
use gtk::glib;
use machine::{
    Root, Snapshot, cpulist::CpuList, features::MlucasBuild, sampler::Source, time::SystemClock,
};

use crate::config;

/// The first argument that selects the harness.
pub const ARGUMENT: &str = "harness";

const USAGE: &str = "usage: gst harness machine
       gst harness run <kind> [options]
       gst harness run --sequence <file> [options]
       gst harness replay <record directory>
       gst harness trial --build <sse2|avx2|avx512|asimd> --cpu <n> --fft <K> --dwell <seconds>
                         [--libexec <dir>] [--mislabel <outcome>]

kinds: all-cores, core-by-core, processor-diagnostic, memory, cooling, processor-and-memory
options: --seconds <n> | --minutes <n> | --rounds <n> (on processor-and-memory, the worker's),
         --cpus <list>, --memory-gib <n>,
         --stop-at-first-error, --temperature-limit <celsius> | --no-temperature-stop,
         --stop-on-battery, --libexec <dir>, --runs <dir>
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
    Sequence(PathBuf),
}

/// The arguments of `run`.
#[derive(Debug, Default, PartialEq)]
struct RunArgs {
    what: What,
    seconds: Option<u64>,
    length: Option<Length>,
    cpus: Option<CpuList>,
    memory_gib: Option<u64>,
    first_error: FirstError,
    temperature: TemperaturePreference,
    stop_on_battery: bool,
    libexec: Option<PathBuf>,
    runs: Option<PathBuf>,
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
            match arg.as_str() {
                "--sequence" => {
                    let file = args.next().ok_or_else(|| USAGE.to_owned())?;
                    parsed.set_what(What::Sequence(PathBuf::from(file)))?;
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
                "--cpus" => parsed.cpus = Some(number(arg, args.next())?),
                "--memory-gib" => parsed.memory_gib = Some(number(arg, args.next())?),
                "--stop-at-first-error" => parsed.first_error = FirstError::Stop,
                "--temperature-limit" => {
                    let celsius: i64 = number(arg, args.next())?;
                    if !STOP_AT.contains(&celsius) {
                        return Err(format!(
                            "{arg} takes {} to {} °C, the range of Preferences",
                            STOP_AT.start(),
                            STOP_AT.end()
                        ));
                    }
                    parsed.temperature.user_limit = Some(celsius * 1000);
                }
                "--no-temperature-stop" => parsed.temperature.enabled = false,
                "--stop-on-battery" => parsed.stop_on_battery = true,
                "--libexec" => parsed.libexec = Some(path(arg, args.next())?),
                "--runs" => parsed.runs = Some(path(arg, args.next())?),
                name => match kind(name) {
                    Some(kind) => parsed.set_what(What::Test(kind))?,
                    None => return Err(format!("unknown argument: {name}\n{USAGE}")),
                },
            }
        }
        if parsed.what == What::Nothing {
            return Err(USAGE.to_owned());
        }
        Ok(parsed)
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
        if let Some(cpus) = &self.cpus {
            let choice = CpuChoice::only(cpus.clone()).map_err(|error| error.to_string())?;
            match &mut options {
                Options::AllCores(processor) | Options::ProcessorAndMemory { processor, .. } => {
                    processor.cpus = choice;
                }
                Options::ProcessorDiagnostic { cpus } => *cpus = choice,
                Options::CoreByCore { .. } | Options::Memory(_) | Options::Cooling { .. } => {
                    return Err(format!("--cpus does not apply to {kind}"));
                }
            }
        }
        if let Some(gib) = self.memory_gib {
            let size = MemorySize::from_half_gib(gib.saturating_mul(2))
                .map_err(|error| error.to_string())?;
            match &mut options {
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
        let length = match (kind, self.length) {
            // Its rounds are the worker's, a span of the run (`RunArgs::span`).
            (Kind::ProcessorAndMemory, Some(Length::Rounds(_))) | (_, None) => default.length(),
            (_, Some(length)) => length,
        };
        Test::new(length, options).map_err(|error| error.to_string())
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

    /// The request: the test or the sequence's runs, with the safety options.
    fn request(&self) -> Result<Request, String> {
        let (title, tests, on_failure, origin) = match &self.what {
            What::Test(kind) => (
                kind.to_string(),
                vec![self.test(*kind)?],
                OnFailure::GoOn,
                Origin::Test(*kind),
            ),
            What::Sequence(path) => {
                let sequence = sequence_file::load(path)
                    .map_err(|error| format!("{}: {error}", path.display()))?;
                let tests = sequence.runs().cloned().collect();
                (
                    sequence.name().to_owned(),
                    tests,
                    sequence.on_failure(),
                    Origin::Sequence,
                )
            }
            What::Nothing => return Err(USAGE.to_owned()),
        };
        Ok(Request {
            title,
            tests,
            on_failure,
            first_error: self.first_error,
            temperature: self.temperature,
            stop_on_battery: self.stop_on_battery,
            span: self.span(),
            started_unix_ms: u64::try_from(glib::real_time() / 1000).unwrap_or_default(),
            versions: BTreeMap::from([("gst".to_owned(), config::VERSION.to_owned())]),
            origin,
        })
    }
}

/// Runs a test or a sequence, printing each event as a JSON line and the end as a last line.
fn run_test(args: &RunArgs) -> Result<u8, String> {
    let request = args.request()?;
    // --libexec, else GST_LIBEXEC_DIR, else where Meson installed them.
    let libexec = args
        .libexec
        .clone()
        .unwrap_or_else(|| process::libexec_dir(Path::new(config::LIBEXECDIR)));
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
    let mut analysis = cooling_analysis(&planned, &snapshot);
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
    if let Some(result) = analysis.as_ref().and_then(Analysis::result) {
        print_line(&serde_json::json!({ "cooling": result }))?;
    }
    print_line(&end_line(&ended))?;
    if let Err(error @ (SaveError::NotWithin(_) | SaveError::Failed(_))) = &ended.saved {
        tracing::error!("{error}");
    }
    Ok(exit_status(&ended))
}

/// The cooling analysis of a run whose one step is a Cooling test that can run here.
fn cooling_analysis(planned: &Planned, snapshot: &Snapshot) -> Option<Analysis> {
    let [
        Ok(Plan {
            span: Span::Settle { maximum, .. },
            ..
        }),
    ] = planned.plans.as_slice()
    else {
        return None;
    };
    let processor = planned.info.safety.temperatures.clone();
    let limit = safety::reported_limit(&snapshot.sensors, &processor);
    Some(Analysis::new(processor, limit, *maximum))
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
