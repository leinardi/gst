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

//! The command line for users, in every build (docs/architecture.md, "The command line"): `cautes
//! run`, `cautes sensors`, `cautes hardware`, `cautes history`, `cautes report` and `cautes help`, dispatched by `main`
//! before the harness, the demo and GTK. Its words are translated (`words::cli`); what it prints
//! as JSON is not.

pub(crate) mod hardware;
pub(crate) mod history;
pub(crate) mod printer;
pub(crate) mod report;
pub(crate) mod run;
pub(crate) mod run_args;
pub(crate) mod sensors;

use std::io::{self, Write};

use engine::{
    lock::AcquireError,
    record::SaveError,
    session::{Ended, StartError},
    state::Verdict,
};
use gtk::gio;

use crate::{config, settings, words::cli as words, words::format::TemperatureUnit};

/// The exit statuses of the commands, and of `cautes harness run`.
pub(crate) mod status {
    /// Done, or the run passed.
    pub(crate) const SUCCESS: u8 = 0;
    /// Something went wrong.
    pub(crate) const ERROR: u8 = 1;
    /// The run failed.
    pub(crate) const FAILED: u8 = 2;
    /// The run ended with another verdict (stopped, aborted, interrupted), or with none.
    pub(crate) const OTHER_VERDICT: u8 = 3;
    /// The run was refused: another run holds the lock, or nothing of it can run here.
    pub(crate) const REFUSED: u8 = 4;
    /// The run's record was not saved.
    pub(crate) const NOT_SAVED: u8 = 5;
    /// The command line is wrong (`EX_USAGE`).
    pub(crate) const USAGE: u8 = 64;
}

/// A command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    /// `cautes run`.
    Run,
    /// `cautes sensors`.
    Sensors,
    /// `cautes hardware`.
    Hardware,
    /// `cautes history`.
    History,
    /// `cautes report`.
    Report,
    /// `cautes help`.
    Help,
}

impl Command {
    /// Every command, in the order the usage lists them.
    pub(crate) const ALL: [Self; 6] = [
        Self::Run,
        Self::Sensors,
        Self::Hardware,
        Self::History,
        Self::Report,
        Self::Help,
    ];

    /// Its name on the command line.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Run => "run",
            Self::Sensors => "sensors",
            Self::Hardware => "hardware",
            Self::History => "history",
            Self::Report => "report",
            Self::Help => "help",
        }
    }

    /// The command named `name`.
    fn of(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|command| command.name() == name)
    }
}

/// The command in the command line `args` (program name first), with its arguments: when the
/// first argument names one. Anything else is the window's, or the harness's, or the demo's.
pub(crate) fn arguments(args: &[String]) -> Option<(Command, &[String])> {
    let (first, rest) = args.get(1..)?.split_first()?;
    Command::of(first).map(|command| (command, rest))
}

/// Whether `args` ask for the command's help.
fn asks_help(args: &[String]) -> bool {
    args.iter().any(|arg| arg == "--help" || arg == "-h")
}

/// Runs `command` with `args`; its exit status.
pub(crate) fn run(command: Command, args: &[String]) -> u8 {
    if asks_help(args) && command != Command::Help {
        return print(&words::help(command, config::APP_ID));
    }
    match command {
        Command::Run => run::run(args),
        Command::Sensors => sensors::run(args),
        Command::Hardware => hardware::run(args),
        Command::History => history::run(args),
        Command::Report => report::run(args),
        Command::Help => match args {
            [] => print(&words::usage()),
            [name] => match Command::of(name) {
                Some(command) => print(&words::help(command, config::APP_ID)),
                None => usage_error(Command::Help, &words::unknown_command(name)),
            },
            [_, extra, ..] => usage_error(Command::Help, &words::unknown_argument(extra)),
        },
    }
}

/// Writes `text` to standard output, then a newline unless it ends with one: `SUCCESS`, or
/// `ERROR` when standard output does not take it.
pub(crate) fn print(text: &str) -> u8 {
    let mut stdout = io::stdout().lock();
    let written = stdout
        .write_all(text.as_bytes())
        .and_then(|()| {
            if text.ends_with('\n') {
                Ok(())
            } else {
                stdout.write_all(b"\n")
            }
        })
        .and_then(|()| stdout.flush());
    match written {
        Ok(()) => status::SUCCESS,
        // A reader that left early (`cautes history | head`) wanted no more.
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => status::ERROR,
        Err(error) => {
            tracing::error!("Standard output did not take the text: {error}");
            status::ERROR
        }
    }
}

/// Writes `message` to standard error as `cautes <command>: <message>`.
pub(crate) fn complain(command: Command, message: &str) {
    let line = format!("cautes {}: {message}\n", command.name());
    // Standard error that does not take it has nowhere else to go.
    let _unwritten = io::stderr().write_all(line.as_bytes());
}

/// A usage error of `command`: the message and where its help is, and [`status::USAGE`].
pub(crate) fn usage_error(command: Command, message: &str) -> u8 {
    complain(
        command,
        &format!("{message}\n{}", words::try_help(command.name())),
    );
    status::USAGE
}

/// An error of `command`: the message, and [`status::ERROR`].
pub(crate) fn error(command: Command, message: &str) -> u8 {
    complain(command, message);
    status::ERROR
}

/// The application's settings, where its schema is installed; none in a build run from the tree
/// without it, which then takes the defaults.
pub(crate) fn app_settings() -> Option<gio::Settings> {
    let schema = gio::SettingsSchemaSource::default()?.lookup(config::APP_ID, true)?;
    Some(gio::Settings::new_full(
        &schema,
        None::<&gio::SettingsBackend>,
        None,
    ))
}

/// The temperature unit of Preferences.
pub(crate) fn temperature_unit() -> TemperatureUnit {
    app_settings().map_or_else(Default::default, |settings| {
        settings::temperature_unit(&settings)
    })
}

/// Why the record of `ended` was not saved: a bound passed or a write failed. A run that ended
/// without a verdict has nothing to save, which its outcome (none) already says.
pub(crate) fn not_saved(ended: &Ended) -> Option<String> {
    match &ended.saved {
        Err(error @ (SaveError::NotWithin(_) | SaveError::Failed(_))) => Some(error.to_string()),
        Ok(_) | Err(SaveError::NotOver) => None,
    }
}

/// The exit status of a run that ended: 0 passed, 2 failed, 3 another verdict or none, 5 not
/// saved.
pub(crate) fn exit_status(ended: &Ended) -> u8 {
    if not_saved(ended).is_some() {
        return status::NOT_SAVED;
    }
    match ended.outcome.as_ref().map(|outcome| &outcome.verdict) {
        Some(Verdict::Passed) => status::SUCCESS,
        Some(Verdict::Failed) => status::FAILED,
        Some(Verdict::Stopped | Verdict::Aborted(_) | Verdict::Interrupted(_)) | None => {
            status::OTHER_VERDICT
        }
    }
}

/// The exit status of a run that did not start: refused while another run holds the lock, or
/// when nothing of it can run here; an error otherwise.
pub(crate) const fn start_status(error: &StartError) -> u8 {
    match error {
        StartError::Refused(_) | StartError::Lock(AcquireError::Refused(_)) => status::REFUSED,
        StartError::Lock(AcquireError::Io { .. })
        | StartError::Record(_)
        | StartError::Start(_) => status::ERROR,
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use engine::{lock::Refused, plan::Unavailable};

    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| (*arg).to_owned()).collect()
    }

    #[test]
    fn a_command_is_taken_only_as_the_first_argument() {
        for command in Command::ALL {
            let args = strings(&["cautes", command.name(), "--json"]);
            assert_eq!(arguments(&args), Some((command, &args[2..])));
        }
        for args in [
            &["cautes"][..],
            &["cautes", "harness", "run"],
            &["cautes", "--demo"],
            &["cautes", "--gapplication-service"],
            &["cautes", "Run"],
            &["cautes", "--help"],
        ] {
            assert_eq!(arguments(&strings(args)), None, "{args:?}");
        }
    }

    #[test]
    fn help_and_its_refusals() {
        assert!(asks_help(&strings(&["all-cores", "--help"])));
        assert!(asks_help(&strings(&["-h"])));
        assert!(!asks_help(&strings(&["all-cores"])));
        assert_eq!(run(Command::Help, &strings(&["nothing"])), status::USAGE);
        assert_eq!(
            run(Command::Help, &strings(&["run", "sensors"])),
            status::USAGE
        );
    }

    #[test]
    fn a_refused_start_is_status_4_and_another_failure_1() {
        for refused in [Refused::AlreadyRunning, Refused::PreviousEnding] {
            assert_eq!(
                start_status(&StartError::Lock(AcquireError::Refused(refused))),
                status::REFUSED
            );
        }
        assert_eq!(
            start_status(&StartError::Refused(Unavailable::DiagnosticNotX86)),
            status::REFUSED
        );
        assert_eq!(
            start_status(&StartError::Start(io::Error::other("no room"))),
            status::ERROR
        );
    }
}
