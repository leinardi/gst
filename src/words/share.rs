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

//! The shared text of a run (ui.md, "Share dialog" and "Text format") and the words of the share
//! dialog. [`text`] lays out a [`Shared`] run, which `run_view_model::share` makes from what the
//! result page shows, so the page and the text cannot disagree.

use std::time::Duration;

use engine::{cooling::Limit, driver::ramtest::Reread, record::Privacy};

use crate::i18n::{gettext_f, ngettext_f};

/// The indentation of a block's lines.
const INDENT: &str = "  ";
/// The indentation of a serial number's line and of a memory error's details.
const DEEP: &str = "    ";
/// The width a memory error's detail label is padded to.
const LABEL_WIDTH: usize = 15;
/// The spaces between the longest sensor name and its values.
const SENSOR_GAP: usize = 2;

/// What an error tells under its title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Details {
    /// One line: "Size 256K, AVX2. 73.6 °C, 4.75 GHz."
    Line(String),
    /// Labelled lines, the label padded: a memory error's address, words and bits.
    Labelled(Vec<(String, String)>),
    /// Nothing more: an error the kernel counted.
    None,
}

/// One error of the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SharedError {
    /// Its title, without the full stop.
    pub(crate) title: String,
    /// What it tells under it.
    pub(crate) details: Details,
}

/// The machine of the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SharedMachine {
    /// "AMD Ryzen 9 5950X 16-Core Processor (1 package, 16 cores, 32 threads)".
    pub(crate) processor: String,
    /// The memory summary.
    pub(crate) memory: String,
    /// Each filled slot's line: "`DIMM_A1` serial E1A4C3F2"; shown only with the serial numbers.
    pub(crate) serials: Vec<String>,
    /// "ROG CROSSHAIR VII HERO, firmware American Megatrends Inc., 4603, 2021-09-14".
    pub(crate) board: String,
    /// "Arch Linux, kernel 6.17.8-arch1-1".
    pub(crate) system: String,
    /// "Cautes 1.0.0 · Mlucas … · OpenDCDiag … · Cautes memory engine 1.0.0".
    pub(crate) versions: String,
}

/// A row of the sensors: its name and its device, and its three values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SharedSensor {
    /// "Tctl".
    pub(crate) name: String,
    /// Its device: "Processor 1", added to the name where two rows share it.
    pub(crate) device: String,
    /// "51.9 °C".
    pub(crate) minimum: String,
    /// The average.
    pub(crate) average: String,
    /// The highest.
    pub(crate) maximum: String,
}

/// A run, as the text tells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Shared {
    /// The run's title.
    pub(crate) title: String,
    /// The verdict's title: "Failed", "Aborted: Temperature Limit".
    pub(crate) verdict: String,
    /// The verdict's sentence.
    pub(crate) sentence: String,
    /// The start, absolute: "Mon 30 Nov 2026, 19:49".
    pub(crate) started: String,
    /// How long it ran.
    pub(crate) ran: Duration,
    /// The host name the record kept; shown only with "Include the Host Name".
    pub(crate) host_name: Option<String>,
    /// A line per step: "Core by Core: 2 rounds, …", "1. All Cores: 10 minutes, …".
    pub(crate) steps: Vec<String>,
    /// The errors, in the order they were found.
    pub(crate) errors: Vec<SharedError>,
    /// The cooling result's line, of a completed Cooling test.
    pub(crate) cooling: Option<String>,
    /// The machine, when its description reads back.
    pub(crate) machine: Option<SharedMachine>,
    /// "Sensors during the run".
    pub(crate) sensors: Vec<SharedSensor>,
}

/// The text of `run`, its private values as far as `privacy` allows (ui.md, "Text format"): lines
/// that end with a newline, blocks separated by an empty line, no trailing newline.
pub(crate) fn text(run: &Shared, privacy: Privacy, version: &str) -> String {
    let mut blocks: Vec<Vec<String>> = Vec::new();
    let host = run.host_name.as_deref().filter(|_| privacy.host_name);
    // A run without a verdict (none reaches the text) leaves out its sentence rather than an empty
    // line inside the block.
    blocks.push(
        [
            Some(first_line(version, &run.title, &run.verdict)),
            (!run.sentence.is_empty()).then(|| run.sentence.clone()),
            Some(when(&run.started, run.ran, host)),
        ]
        .into_iter()
        .flatten()
        .collect(),
    );
    if !run.steps.is_empty() {
        blocks.push(block(test_heading(), run.steps.iter().cloned()));
    }
    if !run.errors.is_empty() {
        let mut lines = vec![errors_heading()];
        for error in &run.errors {
            lines.push(format!("{INDENT}{}", full_stop(&error.title)));
            match &error.details {
                Details::Line(line) => lines.push(format!("{INDENT}{line}")),
                Details::Labelled(rows) => {
                    lines.extend(rows.iter().map(|(label, value)| {
                        format!("{DEEP}{}{value}", padded(label, LABEL_WIDTH))
                    }));
                }
                Details::None => {}
            }
        }
        blocks.push(lines);
    }
    if let Some(cooling) = &run.cooling {
        blocks.push(block(cooling_heading(), [cooling.clone()]));
    }
    if let Some(machine) = &run.machine {
        let mut lines = vec![
            machine_heading(),
            format!("{INDENT}{}", machine.processor),
            format!("{INDENT}{}", machine.memory),
        ];
        if privacy.serial_numbers {
            lines.extend(machine.serials.iter().map(|line| format!("{DEEP}{line}")));
        }
        lines.extend(
            [&machine.board, &machine.system, &machine.versions]
                .into_iter()
                .map(|line| format!("{INDENT}{line}")),
        );
        blocks.push(lines);
    }
    if !run.sensors.is_empty() {
        let names = sensor_names(&run.sensors);
        let width = names
            .iter()
            .map(|name| name.chars().count())
            .max()
            .unwrap_or_default()
            + SENSOR_GAP;
        blocks.push(block(
            sensors_heading(),
            run.sensors.iter().zip(&names).map(|(sensor, name)| {
                format!(
                    "{}{}",
                    padded(name, width),
                    sensor_values(&sensor.minimum, &sensor.average, &sensor.maximum)
                )
            }),
        ));
    }
    blocks
        .iter()
        .map(|lines| lines.join("\n"))
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// A block: its heading, then its lines indented.
fn block(heading: String, lines: impl IntoIterator<Item = String>) -> Vec<String> {
    std::iter::once(heading)
        .chain(lines.into_iter().map(|line| format!("{INDENT}{line}")))
        .collect()
}

/// `text` padded with spaces to `width` characters; never cut.
fn padded(text: &str, width: usize) -> String {
    let count = text.chars().count();
    format!("{text}{}", " ".repeat(width.saturating_sub(count)))
}

/// The sensors' names, each with its device where another row has the same name: "Tctl
/// (Processor 1)".
fn sensor_names(sensors: &[SharedSensor]) -> Vec<String> {
    sensors
        .iter()
        .map(|sensor| {
            let shared = sensors
                .iter()
                .filter(|other| other.name == sensor.name)
                .count()
                > 1;
            if shared && !sensor.device.is_empty() {
                gettext_f(
                    // Translators: a sensor whose name another sensor of the shared text has, with
                    // its device: "Tctl (Processor 1)".
                    "{name} ({device})",
                    &[("name", &sensor.name), ("device", &sensor.device)],
                )
            } else {
                sensor.name.clone()
            }
        })
        .collect()
}

/// `line` with a full stop at its end, unless it has one.
fn full_stop(line: &str) -> String {
    if line.ends_with('.') {
        line.to_owned()
    } else {
        gettext_f("{line}.", &[("line", line)])
    }
}

/// The first line: "Cautes 1.0.0 · Core by Core: FAILED".
pub(crate) fn first_line(version: &str, title: &str, verdict: &str) -> String {
    gettext_f(
        // Translators: the first line of a shared result; {verdict} is in upper case.
        "Cautes {version} · {title}: {verdict}",
        &[
            ("version", version),
            ("title", title),
            ("verdict", &verdict.to_uppercase()),
        ],
    )
}

/// The third line: "Mon 30 Nov 2026, 19:49, ran 1 h 36 min", with " on threadripper" when the
/// host name is shared.
pub(crate) fn when(started: &str, ran: Duration, host: Option<&str>) -> String {
    let duration = super::format::duration(ran);
    match host {
        Some(host) => gettext_f(
            "{started}, ran {duration} on {host}",
            &[
                ("started", started),
                ("duration", &duration),
                ("host", host),
            ],
        ),
        None => gettext_f(
            "{started}, ran {duration}",
            &[("started", started), ("duration", &duration)],
        ),
    }
}

/// The heading of the steps.
pub(crate) fn test_heading() -> String {
    gettextrs::gettext("Test")
}

/// A step's line: "Core by Core: 2 rounds, 3 min per core, …", numbered in a run of several steps
/// ("1. All Cores: 10 minutes, …"); the title alone when nothing was kept of its parameters.
pub(crate) fn step_line(number: Option<usize>, title: &str, parameters: &str) -> String {
    let step = if parameters.is_empty() {
        title.to_owned()
    } else {
        gettext_f(
            "{title}: {parameters}",
            &[("title", title), ("parameters", parameters)],
        )
    };
    match number {
        Some(number) => gettext_f(
            // Translators: a step of a sequence in the shared text: "1. All Cores: 10 minutes".
            "{n}. {step}",
            &[("n", &number.to_string()), ("step", &step)],
        ),
        None => step,
    }
}

/// A step's line for a step that was skipped: "2. Processor Diagnostic: 1 hour (skipped: not
/// available on this machine)".
pub(crate) fn skipped_step(line: &str) -> String {
    gettext_f(
        // Translators: a step of the shared text that was skipped.
        "{step} (skipped: not available on this machine)",
        &[("step", line)],
    )
}

/// The heading of the errors.
pub(crate) fn errors_heading() -> String {
    gettextrs::gettext("Errors")
}

/// The labels of a memory error's details: "Address", "Expected", "Read", "Bits differ", "Second
/// read".
pub(crate) fn memory_labels() -> [String; 5] {
    [
        gettextrs::gettext("Address"),
        gettextrs::gettext("Expected"),
        gettextrs::gettext("Read"),
        gettextrs::gettext("Bits differ"),
        gettextrs::gettext("Second read"),
    ]
}

/// What the second read found, in the shared text.
pub(crate) fn second_read(reread: Reread) -> String {
    match reread {
        Reread::Correct => gettextrs::gettext("correct"),
        Reread::Same => gettextrs::gettext("wrong again"),
        Reread::Other => gettextrs::gettext("wrong again, with another value"),
    }
}

/// The heading of the cooling result.
pub(crate) fn cooling_heading() -> String {
    gettextrs::gettext("Cooling")
}

/// The cooling result's line: "Limited by temperature (inferred). Sustained 3.70 GHz, highest
/// 4.05 GHz, 12 s into the run.", with " Did not settle within 20 min." when it did not.
pub(crate) fn cooling_line(
    limit: Limit,
    inferred: bool,
    sustained: Option<&str>,
    highest: Option<&str>,
    not_settled: Option<Duration>,
) -> String {
    let limit = match limit {
        Limit::Temperature => gettextrs::gettext("temperature"),
        Limit::Power => gettextrs::gettext("power"),
        Limit::Clock => gettextrs::gettext("clock"),
    };
    let mut line = if inferred {
        gettext_f("Limited by {limit} (inferred).", &[("limit", &limit)])
    } else {
        gettext_f("Limited by {limit}.", &[("limit", &limit)])
    };
    let clocks = match (sustained, highest) {
        (Some(sustained), Some(highest)) => Some(gettext_f(
            "Sustained {sustained}, highest {highest}.",
            &[("sustained", sustained), ("highest", highest)],
        )),
        (Some(sustained), None) => Some(gettext_f(
            "Sustained {sustained}.",
            &[("sustained", sustained)],
        )),
        (None, Some(highest)) => Some(gettext_f("Highest {highest}.", &[("highest", highest)])),
        (None, None) => None,
    };
    for part in clocks.into_iter().chain(not_settled.map(|maximum| {
        gettext_f(
            "Did not settle within {n} min.",
            &[("n", &maximum.as_secs().div_ceil(60).to_string())],
        )
    })) {
        line = gettext_f("{line} {part}", &[("line", &line), ("part", &part)]);
    }
    line
}

/// The heading of the machine.
pub(crate) fn machine_heading() -> String {
    gettextrs::gettext("Machine")
}

/// The processor's line: "AMD Ryzen 9 5950X 16-Core Processor (1 package, 16 cores, 32 threads)".
pub(crate) fn processor_line(name: &str, packages: usize, cores: usize, threads: usize) -> String {
    let count = |singular: &str, plural: &str, n: usize| {
        ngettext_f(singular, plural, n as u64, &[("n", &n.to_string())])
    };
    gettext_f(
        "{name} ({packages}, {cores}, {threads})",
        &[
            ("name", name),
            ("packages", &count("{n} package", "{n} packages", packages)),
            ("cores", &count("{n} core", "{n} cores", cores)),
            ("threads", &count("{n} thread", "{n} threads", threads)),
        ],
    )
}

/// A filled slot's line: "`DIMM_A1` serial E1A4C3F2".
pub(crate) fn serial_line(slot: &str, serial: &str) -> String {
    gettext_f(
        "{slot} serial {serial}",
        &[("slot", slot), ("serial", serial)],
    )
}

/// A slot the firmware does not name, by its position among the filled ones: "Slot 2".
pub(crate) fn unnamed_slot(position: usize) -> String {
    gettext_f("Slot {n}", &[("n", &position.to_string())])
}

/// The board's line: "`ASUSTeK` COMPUTER INC. ROG CROSSHAIR VII HERO, firmware American Megatrends
/// Inc., 4603, 2021-09-14"; `firmware` holds what the firmware gives of its vendor, version and
/// date.
pub(crate) fn board_line(board: Option<&str>, firmware: &[String]) -> String {
    let firmware = (!firmware.is_empty()).then(|| {
        gettext_f(
            "firmware {firmware}",
            &[(
                "firmware",
                &firmware.join(&gettextrs::pgettext("joins parts of the firmware", ", ")),
            )],
        )
    });
    match (board, firmware) {
        (Some(board), Some(firmware)) => gettext_f(
            "{board}, {firmware}",
            &[("board", board), ("firmware", &firmware)],
        ),
        (Some(board), None) => board.to_owned(),
        (None, Some(firmware)) => firmware,
        (None, None) => super::run::result::unknown(),
    }
}

/// The heading of the sensors.
pub(crate) fn sensors_heading() -> String {
    gettextrs::gettext("Sensors during the run (min / avg / max)")
}

/// A sensor's values: "51.9 °C / 72.0 °C / 73.8 °C".
pub(crate) fn sensor_values(minimum: &str, average: &str, maximum: &str) -> String {
    gettext_f(
        "{minimum} / {average} / {maximum}",
        &[
            ("minimum", minimum),
            ("average", average),
            ("maximum", maximum),
        ],
    )
}

/// The share dialog's title: "Share “Core by Core”".
pub(crate) fn dialog_title(title: &str) -> String {
    gettext_f("Share “{title}”", &[("title", title)])
}

/// The paragraph at the top of the share dialog.
pub(crate) fn paragraph() -> String {
    gettextrs::gettext(
        "Text that reads well when pasted into a forum or a support request. No serial numbers and no host name unless you add them.",
    )
}

/// The subtitle of "Include the Host Name" for a run that kept none.
pub(crate) fn no_host_name() -> String {
    gettextrs::gettext("Not recorded for this run")
}

/// The toast after "Copy Text".
pub(crate) fn copied() -> String {
    gettextrs::gettext("Result copied as text")
}

/// The toast after "Save as JSON…": "Saved as cautes-result-2026-11-30.json".
pub(crate) fn saved(file: &str) -> String {
    gettext_f("Saved as {file}", &[("file", file)])
}

/// The name of the file chooser's filter.
pub(crate) fn json_filter() -> String {
    gettextrs::gettext("JSON files")
}

/// The toast when the JSON file could not be written.
pub(crate) fn not_saved() -> String {
    gettextrs::gettext("The result could not be saved.")
}

/// The name "Save as JSON…" suggests, with the run's local start date in `zone`, like every other
/// date (settled in M6b): "cautes-result-2026-11-30.json".
pub(crate) fn file_name(started_unix_ms: u64, zone: &jiff::tz::TimeZone) -> String {
    let date = i64::try_from(started_unix_ms)
        .ok()
        .and_then(|millis| jiff::Timestamp::from_millisecond(millis).ok())
        .unwrap_or(jiff::Timestamp::UNIX_EPOCH)
        .to_zoned_datetime(zone.clone())
        .date();
    format!("cautes-result-{date}.json")
}

/// The tooltip of "Share…" on the Test view's verdict card while the run's record is not saved.
pub(crate) fn not_saved_yet() -> String {
    gettextrs::gettext("The result can be shared once its record is saved.")
}

#[cfg(test)]
mod tests;
