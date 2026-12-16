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

//! The words of the command line (docs/architecture.md, "The command line"): the usage and each
//! command's help, the refusals of the options, and what `cautes run`, `cautes sensors` and `cautes
//! history` print around the words of the views.

use gettextrs::gettext;

use crate::{
    cli::Command,
    i18n::{gettext_f, ngettext_f},
};

/// The widest option the descriptions of a help are aligned after.
const OPTION_COLUMN: usize = 30;

/// The width a help's paragraphs are wrapped at.
const HELP_WIDTH: usize = 80;

/// `text` in lines of at most [`HELP_WIDTH`] characters, broken between words.
fn wrapped(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > HELP_WIDTH {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    lines.push(line);
    lines
}

/// A help text: the synopsis, what the command does, its options and a last paragraph, laid out
/// with the options' descriptions aligned.
fn help_text(
    synopsis: &[&str],
    about: &str,
    heading: &str,
    options: &[(&str, String)],
    last: Option<&str>,
) -> String {
    let usage = gettext("Usage:");
    let indent = " ".repeat(usage.chars().count());
    let mut lines: Vec<String> = synopsis
        .iter()
        .enumerate()
        .map(|(index, line)| {
            let lead = if index == 0 {
                usage.as_str()
            } else {
                indent.as_str()
            };
            format!("{lead} {line}")
        })
        .collect();
    lines.push(String::new());
    lines.extend(wrapped(about));
    lines.push(String::new());
    lines.push(heading.to_owned());
    // The longest options take a line of their own, so the descriptions stay in a narrow column.
    let width = options
        .iter()
        .map(|(option, _)| option.chars().count())
        .filter(|width| *width <= OPTION_COLUMN)
        .max()
        .unwrap_or(0);
    for (option, description) in options {
        let count = option.chars().count();
        if count > width {
            lines.push(format!("  {option}"));
            lines.push(format!("  {}   {description}", " ".repeat(width)));
        } else {
            lines.push(format!(
                "  {option}{}   {description}",
                " ".repeat(width - count)
            ));
        }
    }
    if let Some(last) = last {
        lines.push(String::new());
        lines.extend(wrapped(last));
    }
    lines.join("\n")
}

/// `cautes help`: the commands.
pub(crate) fn usage() -> String {
    help_text(
        &["cautes [COMMAND] [OPTIONS]"],
        &gettext("Without a command, Cautes opens its window."),
        &gettext("Commands:"),
        &[
            ("run", gettext("Run a test or a sequence in the terminal")),
            ("sensors", gettext("Show the sensors and their values")),
            (
                "hardware",
                gettext("Show the hardware, as the Hardware view copies it"),
            ),
            (
                "history",
                gettext("List the past runs, or show one as its shared text"),
            ),
            (
                "report",
                gettext("Save a support report, to attach to an issue"),
            ),
            ("help", gettext("Show this help, or the help of a command")),
        ],
        Some(&gettext(
            "“cautes COMMAND --help” shows the options of a command.",
        )),
    )
}

/// `cautes run --help`, under the heading `options`.
fn run_help(options: &str) -> String {
    help_text(
        &[
            "cautes run TEST [OPTIONS]",
            "cautes run --sequence NAME [OPTIONS]",
        ],
        &gettext(
            "Runs a test or a sequence as the window does, with the window’s sensor settings and safety preferences, and keeps it in the history. The safety options below override a preference for this run only. Ctrl+C stops it, as the Stop button does. It is refused while another run is active.",
        ),
        options,
        &[
            (
                "TEST",
                "all-cores, core-by-core, processor-diagnostic, memory,".to_owned(),
            ),
            ("", "cooling, processor-and-memory".to_owned()),
            (
                "--sequence NAME",
                gettext(
                    "A sequence of yours, Quick Check, Overnight or Undervolt Check, or a sequence file",
                ),
            ),
            ("--duration TIME", gettext("How long, as 45m, 2h or 1h30m")),
            ("--minutes N", gettext("How long, in minutes")),
            ("--rounds N", gettext("How many rounds")),
            ("--until-stopped", gettext("Until Ctrl+C")),
            ("--cpus LIST", gettext("The CPUs, as 0-3,8")),
            (
                "--size all|small|medium|large",
                gettext("The computation size"),
            ),
            (
                "--instruction-set automatic|sse2|avx2|avx512",
                gettext("The instruction set"),
            ),
            (
                "--time-on-each-core SECONDS",
                gettext("Core by Core’s time on each core"),
            ),
            (
                "--skip-cores PACKAGE:CORE,…",
                gettext("The cores Core by Core skips"),
            ),
            (
                "--retest RUN",
                gettext("Core by Core on the affected cores of a run cautes history lists"),
            ),
            (
                "--order in-sequence|alternating|random|preferred-first",
                gettext("The order of the cores"),
            ),
            ("--both-threads", gettext("Both threads of each core")),
            (
                "--load-pattern steady|load-and-idle|rapid",
                gettext("Pauses in the load of Core by Core"),
            ),
            (
                "--memory-gib GIB",
                gettext("The memory to test, in steps of 0.5 GiB"),
            ),
            ("--threads N", gettext("The memory test’s threads")),
            (
                "--patterns NAME,…",
                gettext("The memory test’s pattern tests, in order"),
            ),
            (
                "--settle-sensor DRIVER,DEVICE,CHANNEL",
                gettext("The sensor Cooling waits on"),
            ),
            ("--maximum-minutes N", gettext("Cooling’s longest time")),
            ("--stop-at-first-error", gettext("Stop at the first error")),
            (
                "--continue-at-first-error",
                gettext("Continue after an error"),
            ),
            (
                "--stop-on-battery",
                gettext("Stop when switched to battery"),
            ),
            ("--no-stop-on-battery", gettext("Continue on battery")),
            (
                "--temperature-limit CELSIUS",
                gettext("Stop at this temperature"),
            ),
            ("--no-temperature-stop", gettext("No temperature stop")),
            ("--json", gettext("JSON lines instead of text")),
        ],
        Some(&gettext(
            "Exit status: 0 passed, 1 error, 2 failed, 3 another verdict, 4 refused, 5 not saved, 64 usage error.",
        )),
    )
}

/// `cautes COMMAND --help`; `app_id` names the Flatpak data folder where a report goes by default.
pub(crate) fn help(command: Command, app_id: &str) -> String {
    let options = gettext("Options:");
    match command {
        Command::Run => run_help(&options),
        Command::Sensors => help_text(
            &["cautes sensors [--all] [--watch] [--json]"],
            &gettext("Shows the sensors as the Sensors view does, with your names for them."),
            &options,
            &[
                ("--all", gettext("Show the hidden sensors too")),
                (
                    "--watch",
                    gettext(
                        "Read them again every second, with their minimum, average and maximum",
                    ),
                ),
                ("--json", gettext("JSON instead of text")),
            ],
            None,
        ),
        Command::Hardware => help_text(
            &["cautes hardware [--serial-numbers] [--json]"],
            &gettext("Shows the hardware as the Hardware view copies it."),
            &options,
            &[
                (
                    "--serial-numbers",
                    gettext("Include the serial numbers of the memory modules"),
                ),
                (
                    "--json",
                    gettext("The machine’s description as JSON, without serial numbers"),
                ),
            ],
            None,
        ),
        Command::History => help_text(
            &[
                "cautes history [--json]",
                "cautes history ID [--serial-numbers] [--host-name] [--json]",
            ],
            &gettext(
                "Lists the past runs, newest first, each with its identifier, or shows one run as the text the Share dialog copies.",
            ),
            &options,
            &[
                (
                    "--serial-numbers",
                    gettext("Include the serial numbers of the memory modules tested"),
                ),
                ("--host-name", gettext("Include the host name")),
                ("--json", gettext("The list, or the run’s record, as JSON")),
            ],
            None,
        ),
        Command::Report => help_text(
            &["cautes report [-o FILE] [--runs]"],
            &gettext(
                "Saves a support report to attach to an issue: Cautes’s version and the test engines found, the hardware without serial numbers, a recording of the sensors and of the hardware files Cautes reads, and Cautes’s diagnostic log. Serial numbers, the host name and the names you gave are left out, and every file is checked for private values before it is saved.",
            ),
            &options,
            &[
                ("-o, --output FILE", gettext("Where to save it")),
                ("--runs", gettext("Include the last five runs")),
            ],
            Some(&gettext_f(
                // Translators: the last paragraph of "cautes report --help"; {folder} is a path such
                // as "~/.var/app/com.leinardi.Cautes/data".
                "Without -o, the report is saved as cautes-report-DATE.tar.gz in the current folder, or in {folder} when Cautes runs as a Flatpak.",
                &[("folder", &format!("~/.var/app/{app_id}/data"))],
            )),
        ),
        Command::Help => usage(),
    }
}

/// Where a command's help is, after a usage error.
pub(crate) fn try_help(command: &str) -> String {
    gettext_f(
        // Translators: after a mistake on the command line; {command} is "run", "sensors"…
        "Try “cautes {command} --help”.",
        &[("command", command)],
    )
}

/// A command Cautes does not have.
pub(crate) fn unknown_command(name: &str) -> String {
    gettext_f("There is no command “{name}”", &[("name", name)])
}

/// An argument the command does not take.
pub(crate) fn unknown_argument(argument: &str) -> String {
    gettext_f("Unknown argument “{argument}”", &[("argument", argument)])
}

/// An option without the number it takes.
pub(crate) fn takes_number(option: &str) -> String {
    gettext_f("{option} takes a number", &[("option", option)])
}

/// An option without the directory it takes.
pub(crate) fn takes_directory(option: &str) -> String {
    gettext_f("{option} takes a directory", &[("option", option)])
}

/// An option without the file it takes.
pub(crate) fn takes_file(option: &str) -> String {
    gettext_f("{option} takes a file", &[("option", option)])
}

/// An option without one of the names it takes.
pub(crate) fn takes_name(option: &str) -> String {
    gettext_f(
        "{option} takes one of the names its help lists",
        &[("option", option)],
    )
}

/// `--retest` without a run's identifier.
pub(crate) fn takes_run(option: &str) -> String {
    gettext_f(
        "{option} takes the identifier of a run, as cautes history lists it",
        &[("option", option)],
    )
}

/// `--sequence` without a name.
pub(crate) fn takes_sequence(option: &str) -> String {
    gettext_f(
        "{option} takes the name of a sequence, or its file",
        &[("option", option)],
    )
}

/// `--temperature-limit` outside the range of Preferences.
pub(crate) fn takes_celsius(option: &str, low: i64, high: i64) -> String {
    gettext_f(
        "{option} takes {low} to {high} °C with at most one decimal",
        &[
            ("option", option),
            ("low", &low.to_string()),
            ("high", &high.to_string()),
        ],
    )
}

/// `--memory-gib` with a size it does not take.
pub(crate) fn takes_gib(option: &str) -> String {
    gettext_f(
        "{option} takes GiB in steps of 0.5, as 2 or 2.5",
        &[("option", option)],
    )
}

/// `--duration` with a time it does not take.
pub(crate) fn takes_duration(option: &str) -> String {
    gettext_f(
        "{option} takes whole minutes, as 45m, 2h or 1h30m",
        &[("option", option)],
    )
}

/// `--skip-cores` with cores it does not take.
pub(crate) fn takes_cores(option: &str) -> String {
    gettext_f(
        "{option} takes cores as PACKAGE:CORE, separated by commas",
        &[("option", option)],
    )
}

/// `--patterns` without its tests.
pub(crate) fn takes_patterns(option: &str) -> String {
    gettext_f(
        "{option} takes pattern tests, separated by commas",
        &[("option", option)],
    )
}

/// `--settle-sensor` without its sensor.
pub(crate) fn takes_sensor(option: &str) -> String {
    gettext_f(
        "{option} takes DRIVER,DEVICE,CHANNEL",
        &[("option", option)],
    )
}

/// A value the test refuses, with the test's reason.
pub(crate) fn option_refused(option: &str, reason: &str) -> String {
    gettext_f(
        "{option}: {reason}",
        &[("option", option), ("reason", reason)],
    )
}

/// Two tests, or a test and a sequence.
pub(crate) fn one_test_or_sequence() -> String {
    gettext("Give one test or one sequence")
}

/// Neither a test nor a sequence.
pub(crate) fn nothing_to_run() -> String {
    gettext("Give a test or a sequence to run")
}

/// A length on Cooling.
pub(crate) fn length_not_for_cooling(kind: &str) -> String {
    gettext_f(
        "--duration, --minutes, --rounds and --until-stopped do not apply to {kind}: it ends when its temperatures settle, or at --maximum-minutes",
        &[("kind", kind)],
    )
}

/// Options of another test.
pub(crate) fn not_for(options: &str, kind: &str) -> String {
    gettext_f(
        "{options} do not apply to {kind}",
        &[("options", options), ("kind", kind)],
    )
}

/// A file that does not read.
pub(crate) fn file_problem(path: &str, problem: &str) -> String {
    gettext_f("{path}: {problem}", &[("path", path), ("problem", problem)])
}

/// A file that is not there.
pub(crate) fn no_such_file() -> String {
    gettext("there is no such file")
}

/// `--sequence` with a name no sequence has.
pub(crate) fn no_sequence(name: &str) -> String {
    gettext_f("There is no sequence named “{name}”", &[("name", name)])
}

/// `--sequence` with a name two sequences have.
pub(crate) fn two_sequences(name: &str) -> String {
    gettext_f(
        "More than one sequence is named “{name}”: give its file instead",
        &[("name", name)],
    )
}

/// A line of the run's progress: its time in the run and what happened.
pub(crate) fn progress_line(time: &str, text: &str) -> String {
    gettext_f("{time}  {text}", &[("time", time), ("text", text)])
}

/// The end of a run with a verdict.
pub(crate) fn run_ended(verdict: &str, duration: &str) -> String {
    gettext_f(
        // Translators: the last lines of "cautes run", as in "Stopped after 12 s".
        "{verdict} after {duration}",
        &[("verdict", verdict), ("duration", duration)],
    )
}

/// The end of a run without one: a step after the first could not start.
pub(crate) fn run_without_verdict() -> String {
    gettext("The run ended without a verdict")
}

/// Where the run is kept.
pub(crate) fn run_saved(id: &str) -> String {
    gettext_f(
        "Kept in the history as {id}: “cautes history {id}” shows it",
        &[("id", id)],
    )
}

/// Progress lines standard output did not take in time.
pub(crate) fn lines_dropped(count: u64) -> String {
    ngettext_f(
        "{n} line of progress was not printed: the output did not take it in time",
        "{n} lines of progress were not printed: the output did not take them in time",
        count,
        &[("n", &count.to_string())],
    )
}

/// A group of the sensors: its title and its caption.
pub(crate) fn group_heading(title: &str, caption: &str) -> String {
    gettext_f(
        "{title} ({caption})",
        &[("title", title), ("caption", caption)],
    )
}

/// A sensor's statistics.
pub(crate) fn statistics(minimum: &str, average: &str, maximum: &str) -> String {
    gettext_f(
        // Translators: a sensor's statistics in "cautes sensors --watch".
        "min {minimum}  avg {average}  max {maximum}",
        &[
            ("minimum", minimum),
            ("average", average),
            ("maximum", maximum),
        ],
    )
}

/// A hidden sensor, shown with `--all`.
pub(crate) fn hidden_mark() -> String {
    gettext("(hidden)")
}

/// `--serial-numbers` with `--json`.
pub(crate) fn serial_numbers_not_in_json() -> String {
    gettext("--serial-numbers does not apply to --json: the machine’s description holds none")
}

/// `--serial-numbers` or `--host-name` without a run.
pub(crate) fn privacy_needs_a_run() -> String {
    gettext("--serial-numbers and --host-name apply to one run: give its identifier")
}

/// An identifier no run of the history has.
pub(crate) fn no_run(id: &str) -> String {
    gettext_f("There is no run “{id}” in the history", &[("id", id)])
}

/// A run still going on, or still being saved.
pub(crate) fn run_not_ended(id: &str) -> String {
    gettext_f(
        "The run “{id}” has not ended yet, or is still being saved",
        &[("id", id)],
    )
}

/// An empty history.
pub(crate) fn no_runs() -> String {
    gettext("No runs yet")
}

/// The columns of `cautes history`.
pub(crate) fn history_columns() -> [String; 6] {
    [
        gettext("Date"),
        gettext("Test or Sequence"),
        gettext("Duration"),
        gettext("Verdict"),
        gettext("Errors"),
        gettext("Identifier"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_has_its_help() {
        for command in Command::ALL {
            let help = help(command, "com.leinardi.Cautes");
            assert!(help.starts_with("Usage: cautes"), "{command:?}");
            assert!(help.contains(command.name()), "{command:?}");
        }
        assert_eq!(try_help("run"), "Try “cautes run --help”.");
        assert_eq!(
            lines_dropped(2),
            "2 lines of progress were not printed: the output did not take them in time"
        );
    }
}
