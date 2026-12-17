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

//! `cautes run`: a test or a sequence from the command line, with the Test view's options
//! (`run_args`), the window's `sensors.toml` and records, so the run appears in History and in
//! "Last run". The progress goes through the printer: a line per event that matters, and on a
//! terminal a status line once a second with the banner's words; with `--json`, JSON lines.
//! Ctrl+C is the Stop button.

use std::{io::IsTerminal as _, path::Path, sync::Arc};

use engine::{
    inventory::{CpuMask, Inventory},
    lock, retest,
    session::{self, Ended, Environment, LastStepCooling, Planned, Request, StartError},
    state::{Layout, LogEntry, LogKind, RunState},
    supervisor::{Bounds, EventKind, RunEvent},
};
use gtk::gio;
use machine::{Root, Snapshot, sampler::Source, sensors::Sensors, time::SystemClock};

use super::{
    Command,
    printer::{DRAIN, Printer},
    run_args::{Caller, Problem, RunArgs},
    status,
};
use crate::{
    paths::{self, Paths},
    run::{End, Outline, end_of},
    run_view_model::errors,
    settings,
    start::SafetySettings,
    words::{
        cli as words, format, history as history_words,
        run::{
            clock_time,
            events::{self as event_words, Context},
            header, verdict,
        },
    },
};

/// The format of the JSON lines.
const FORMAT: u32 = 1;

/// The safety settings a run starts with before its options: the window's Preferences in
/// `settings`, the schema's defaults without it, resolved on a machine whose sensors are `sensors`
/// as the window resolves them.
fn safety(settings: Option<&gio::Settings>, sensors: &Sensors) -> SafetySettings {
    settings
        .map_or(settings::DEFAULT_PREFERENCES, settings::preferences)
        .resolve_on(sensors)
}

/// How the progress is printed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Output {
    /// Lines of text, with a status line when standard output is a terminal.
    Text {
        /// Standard output is a terminal.
        terminal: bool,
    },
    /// JSON lines.
    Json,
}

/// Runs `cautes run` with `args`; its exit status.
pub(crate) fn run(args: &[String]) -> u8 {
    let mut json = false;
    let parsed = RunArgs::parse_with(args, Caller::User, |option, _| {
        json |= option == "--json";
        Ok(option == "--json")
    });
    let paths = Paths::resolve(paths::profile());
    let snapshot = Snapshot::read(&Root::live("/"));
    let base = safety(super::app_settings().as_ref(), &snapshot.sensors);
    let machine = retest::machine_id(Path::new(retest::MACHINE_ID));
    let request = parsed.and_then(|mut parsed| {
        parsed.resolve_sequence(&paths.sequences)?;
        if parsed.retests() {
            // The affinity as the run will use it; all CPUs when it cannot be read, so the run
            // itself finds out.
            let mask = CpuMask::current().unwrap_or_else(|_| {
                CpuMask::new(snapshot.topology.cpus.iter().map(|cpu| cpu.id).collect())
            });
            parsed.resolve_retest(&paths.runs, &snapshot, machine.as_deref(), &mask)?;
        }
        parsed.request(base).map(|request| (parsed, request))
    });
    let (parsed, request) = match request {
        Ok(parsed) => parsed,
        Err(Problem::Usage(message)) => return super::usage_error(Command::Run, &message),
        Err(Problem::Failed(message)) => return super::error(Command::Run, &message),
    };
    let output = if json {
        Output::Json
    } else {
        Output::Text {
            terminal: std::io::stdout().is_terminal(),
        }
    };
    let Some(runtime) = lock::runtime_dir() else {
        return super::error(Command::Run, &verdict::no_runtime_dir());
    };
    let libexec = parsed.libexec_dir();
    let mask = match CpuMask::current() {
        Ok(mask) => mask,
        Err(error) => return super::error(Command::Run, &error.to_string()),
    };
    let planned = Planned::new(&request, &snapshot, &Inventory::probe(&libexec), &mask);
    let printer = match Printer::stdout() {
        Ok(printer) => printer,
        Err(error) => return super::error(Command::Run, &error.to_string()),
    };
    let environment = Environment {
        guard: libexec.join("cautes-engine-guard"),
        runtime,
        runs: parsed.runs_dir(),
        bounds: Bounds::DEFAULT,
        clock: Arc::new(SystemClock::new()),
        sources: Box::new(|| Source::of(&Root::live("/"))),
        machine,
    };
    let stop = match session::stop_on_signals() {
        Ok(stop) => stop,
        Err(error) => return super::error(Command::Run, &error.to_string()),
    };
    // Ctrl+C read as a key: under `flatpak run` a SIGINT from the terminal would end the
    // sandbox's wrapper too, and the shell would take the terminal back before the run stopped.
    let keys = match stop.on_terminal_keys(std::io::stdin()) {
        Ok(keys) => keys,
        Err(error) => return super::error(Command::Run, &error.to_string()),
    };
    let mut progress = Progress::new(&request, &planned, &snapshot, output);
    let mut analysis = LastStepCooling::of(&planned, planned.reported_limit);
    let returned = session::run(&planned, &environment, &stop, |event| {
        crate::log::run_event(event);
        if let Some(analysis) = &mut analysis {
            analysis.observe(event);
        }
        progress.event(event, &printer);
    });
    drop(keys);
    // The window's words for the end, and the log's diagnostics.
    let end = end_of(returned.as_ref(), None);
    let (last, code) = last_lines(&returned, end, analysis.as_ref(), output, printer.dropped());
    let finished = printer.finish(last, DRAIN);
    if !finished.complete {
        tracing::warn!(
            dropped = finished.dropped,
            "Standard output did not take the last lines within {} s",
            DRAIN.as_secs()
        );
    }
    code
}

/// The last lines of a run that returned `returned`, which the window tells as `end`, and the exit
/// status.
fn last_lines(
    returned: &Result<Ended, StartError>,
    end: End,
    analysis: Option<&LastStepCooling>,
    output: Output,
    dropped: u64,
) -> (Vec<String>, u8) {
    let not_saved = match &end {
        End::Finished { not_saved, .. } => not_saved.clone(),
        End::Refused(_) | End::Failed(_) | End::Lost | End::Frozen { .. } => None,
    };
    match (returned, end) {
        (Ok(ended), _) => {
            let cooling = analysis.and_then(LastStepCooling::result);
            (
                end_lines(ended, cooling.as_ref(), output, dropped, not_saved),
                super::exit_status(ended),
            )
        }
        (Err(error), End::Refused(text) | End::Failed(text)) => {
            let code = super::start_status(error);
            let line = match output {
                Output::Json if code == status::REFUSED => {
                    serde_json::json!({ "format": FORMAT, "refused": error.to_string() })
                        .to_string()
                }
                Output::Json => {
                    serde_json::json!({ "format": FORMAT, "error": error.to_string() }).to_string()
                }
                Output::Text { .. } => text,
            };
            (vec![line], code)
        }
        (Err(error), End::Finished { .. } | End::Lost | End::Frozen { .. }) => {
            (vec![error.to_string()], status::ERROR)
        }
    }
}

/// The last lines of a run that ended: its cooling result with `--json`, then its end; `not_saved`
/// is the window's line for a record not saved.
fn end_lines(
    ended: &Ended,
    cooling: Option<&engine::cooling::CoolingResult>,
    output: Output,
    dropped: u64,
    not_saved: Option<String>,
) -> Vec<String> {
    let id = ended
        .directory
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    match output {
        Output::Json => {
            let mut lines = Vec::new();
            if let Some(cooling) = cooling {
                lines.push(serde_json::json!({ "format": FORMAT, "cooling": cooling }).to_string());
            }
            lines.push(
                serde_json::json!({
                    "format": FORMAT,
                    "end": {
                        "id": id,
                        "directory": ended.directory,
                        "outcome": ended.outcome,
                        "not_saved": super::not_saved(ended),
                        "dropped_lines": dropped,
                    }
                })
                .to_string(),
            );
            lines
        }
        Output::Text { .. } => {
            let mut lines = vec![match &ended.outcome {
                Some(outcome) => words::run_ended(
                    &history_words::verdict(&outcome.verdict),
                    &format::duration(outcome.duration),
                ),
                None => words::run_without_verdict(),
            }];
            match not_saved {
                Some(not_saved) => lines.push(not_saved),
                None if ended.outcome.is_some() => lines.push(words::run_saved(&id)),
                None => {}
            }
            if dropped > 0 {
                lines.push(words::lines_dropped(dropped));
            }
            lines
        }
    }
}

/// What the progress has printed of a run.
struct Progress {
    output: Output,
    /// The run's state, as the window's reducer keeps it.
    state: RunState,
    title: String,
    /// Each step's title.
    steps: Vec<String>,
    /// The log's lines handled so far, those it dropped included.
    seen: u64,
    /// The step of the next line.
    step: usize,
}

impl Progress {
    fn new(request: &Request, planned: &Planned, snapshot: &Snapshot, output: Output) -> Self {
        let outline = Outline::new(request, planned, snapshot);
        Self {
            output,
            state: RunState::new(planned.info.setup.clone()),
            title: request.title.clone(),
            steps: outline
                .steps
                .iter()
                .map(|step| step.title.clone())
                .collect(),
            seen: 0,
            step: 0,
        }
    }

    /// Hands `event` on as lines: it only queues them, and never waits for standard output.
    fn event(&mut self, event: &RunEvent, printer: &Printer) {
        let terminal = match self.output {
            Output::Json => {
                if !matches!(event.kind, EventKind::Sample(_)) {
                    match serde_json::to_string(&serde_json::json!({
                        "format": FORMAT,
                        "event": event,
                    })) {
                        Ok(line) => printer.line(line),
                        Err(error) => tracing::warn!("An event could not be written: {error}"),
                    }
                }
                return;
            }
            Output::Text { terminal } => terminal,
        };
        self.state.apply(event);
        if matches!(event.kind, EventKind::Sample(_)) {
            if terminal {
                let counts = self.state.counts();
                let errors = counts
                    .processor
                    .saturating_add(counts.memory)
                    .saturating_add(counts.kernel);
                printer.status(header::banner(&self.title, event.at, errors));
            }
            return;
        }
        for line in self.new_lines() {
            printer.line(line);
        }
    }

    /// The lines of the log added since the last call, those that matter: the steps, the errors,
    /// the stops and the end.
    fn new_lines(&mut self) -> Vec<String> {
        let (log, dropped) = self.state.log();
        let kept: Vec<&LogEntry> = log.collect();
        let total = dropped.saturating_add(kept.len() as u64);
        let new = usize::try_from(total.saturating_sub(self.seen)).unwrap_or(usize::MAX);
        self.seen = total;
        let mut lines = Vec::new();
        for entry in &kept[kept.len().saturating_sub(new)..] {
            let step = self.step;
            if let LogKind::StepFinished { step: done } | LogKind::StepSkipped { step: done } =
                entry.kind
            {
                self.step = done + 1;
            }
            if !matters(&entry.kind) {
                continue;
            }
            let error = if let LogKind::Error(error) = &entry.kind {
                errors::short(error, &self.state)
            } else {
                String::new()
            };
            let context = Context {
                title: &self.title,
                steps: &self.steps,
                rounds: rounds(&self.state, step),
                error: &error,
            };
            lines.push(words::progress_line(
                &clock_time(entry.at),
                &event_words::text(&entry.kind, &context),
            ));
        }
        lines
    }
}

/// Whether a line of the log is printed: a step, an error, a stop or the end, not the progress of
/// a turn or a round.
const fn matters(kind: &LogKind) -> bool {
    match kind {
        LogKind::Started
        | LogKind::StepFinished { .. }
        | LogKind::StepSkipped { .. }
        | LogKind::Error(_)
        | LogKind::Stop(_)
        | LogKind::SwitchedToBattery
        | LogKind::Ended(_) => true,
        LogKind::TurnEnded { .. }
        | LogKind::MemoryRound { .. }
        | LogKind::MemoryTaken { .. }
        | LogKind::Throttled { .. } => false,
    }
}

/// The rounds step `step` runs, when it runs a number of them.
fn rounds(state: &RunState, step: usize) -> Option<u64> {
    match state
        .setup()
        .steps
        .get(step)
        .and_then(|step| step.layout.as_ref())
    {
        Some(Layout::CoreByCore { rounds, .. } | Layout::Memory { rounds, .. }) => *rounds,
        Some(Layout::Selected { .. }) | None => None,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use engine::{
        record::WriterDone,
        state::{Outcome, Verdict},
    };

    use super::*;

    #[test]
    fn a_stored_preference_reaches_the_request() {
        use engine::{safety::TemperaturePreference, supervisor::FirstError};
        use gtk::prelude::SettingsExt as _;

        let (_dir, stored) = crate::settings::tests::test_settings();
        settings::set_temperature_stop(&stored, settings::TemperatureStop::On).expect("writable");
        settings::set_temperature_limit(&stored, 85.0).expect("writable");
        stored
            .set_boolean("stop-on-battery", false)
            .expect("writable");
        settings::set_first_error(&stored, FirstError::Stop).expect("writable");
        let sensors = crate::demo::Machine::from_letter("a")
            .expect("machine A")
            .snapshot()
            .sensors;
        let request = |settings: Option<&gio::Settings>, args: &[&str]| {
            let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
            RunArgs::parse(&args, Caller::User)
                .expect("parsed")
                .request(safety(settings, &sensors))
                .expect("a request")
        };
        let from_preferences = request(Some(&stored), &["all-cores"]);
        assert_eq!(
            from_preferences.temperature,
            TemperaturePreference {
                enabled: true,
                user_limit: Some(85_000),
            }
        );
        assert!(!from_preferences.stop_on_battery);
        assert_eq!(from_preferences.first_error, FirstError::Stop);
        // A flag overrides only its own preference.
        let overridden = request(Some(&stored), &["all-cores", "--stop-on-battery"]);
        assert!(overridden.stop_on_battery);
        assert_eq!(overridden.first_error, FirstError::Stop);
        // Without the schema, its defaults.
        let defaults = request(None, &["all-cores"]);
        assert!(defaults.stop_on_battery);
        assert_eq!(defaults.first_error, FirstError::GoOn);
        assert_eq!(defaults.temperature.user_limit, None);
    }

    #[test]
    fn the_end_tells_the_verdict_and_the_record() {
        let ended = Ended {
            directory: std::path::PathBuf::from("/runs/1796116500000"),
            outcome: Some(Outcome {
                verdict: Verdict::Stopped,
                then: None,
                duration: Duration::from_secs(12),
                steps_ran: 1,
                steps_skipped: 0,
            }),
            saved: Err(engine::record::SaveError::NotOver),
            writer: WriterDone::default(),
        };
        let json = end_lines(&ended, None, Output::Json, 3, None);
        let line: serde_json::Value = serde_json::from_str(&json[0]).expect("JSON");
        assert_eq!(line["format"], 1);
        assert_eq!(line["end"]["id"], "1796116500000");
        assert_eq!(line["end"]["outcome"]["verdict"], "stopped");
        assert_eq!(line["end"]["dropped_lines"], 3);
        let text = end_lines(&ended, None, Output::Text { terminal: false }, 0, None);
        assert!(text[0].starts_with("Stopped"), "{text:?}");
    }

    #[test]
    fn only_the_lines_that_matter_are_printed() {
        assert!(matters(&LogKind::Started));
        assert!(!matters(&LogKind::MemoryRound { first: 1, last: 1 }));
    }
}
