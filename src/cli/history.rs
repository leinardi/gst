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

//! `cautes history`: the History view's table as text, newest first, each run with its identifier
//! (its record's name); `cautes history <id>` prints that run's shared text, the private values only
//! as `--serial-numbers` and `--host-name` allow; `--json` gives the list, or the run's export.
//! It only reads: what "Keep Runs" removes is the window's business.

use std::path::Path;

use engine::{
    inventory::Inventory,
    record::{self, Entry, Privacy},
};
use jiff::ZonedDateTime;

use super::{Command, sensors::pad};
use crate::{
    config,
    history::scan,
    history_model::{self, Row},
    paths::{self, Paths},
    run,
    run_view_model::share::shared,
    sensor_settings::SensorSettings,
    words::{cli as words, format::TemperatureUnit, share},
};

/// The format of the JSON list.
const FORMAT: u32 = 1;

/// The options of `cautes history`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Options {
    /// The run to print: its identifier.
    run: Option<String>,
    privacy: Privacy,
    json: bool,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut options = Options::default();
    for arg in args {
        match arg.as_str() {
            "--serial-numbers" => options.privacy.serial_numbers = true,
            "--host-name" => options.privacy.host_name = true,
            "--json" => options.json = true,
            other if other.starts_with('-') => return Err(words::unknown_argument(other)),
            id => {
                if options.run.is_some() {
                    return Err(words::unknown_argument(id));
                }
                options.run = Some(id.to_owned());
            }
        }
    }
    if options.run.is_none() && options.privacy != Privacy::default() {
        return Err(words::privacy_needs_a_run());
    }
    Ok(options)
}

/// Runs `cautes history` with `args`; its exit status.
pub(crate) fn run(args: &[String]) -> u8 {
    let options = match parse(args) {
        Ok(options) => options,
        Err(message) => return super::usage_error(Command::History, &message),
    };
    let paths = Paths::resolve(paths::profile());
    let listed = scan(&paths.runs).listed;
    let Some(id) = &options.run else {
        return super::print(&if options.json {
            list_json(&listed).to_string()
        } else {
            list_text(&listed, &crate::time::now_local())
        });
    };
    let Some(entry) = listed.iter().find(|entry| entry.name == *id) else {
        let message = if record::list(&paths.runs)
            .iter()
            .any(|entry| entry.name == *id)
        {
            words::run_not_ended(id)
        } else {
            words::no_run(id)
        };
        return super::error(Command::History, &message);
    };
    if options.json {
        return match record::export(&entry.directory, options.privacy) {
            Ok(bytes) => super::print(&String::from_utf8_lossy(&bytes)),
            Err(error) => super::error(Command::History, &error.to_string()),
        };
    }
    match shared_text(
        &entry.directory,
        &Inventory::probe(&paths.libexec),
        super::temperature_unit(),
        &super::sensors::settings_of(&paths.sensors),
        &crate::time::now_local(),
        options.privacy,
    ) {
        Ok(text) => super::print(&text),
        Err(error) => super::error(Command::History, &error),
    }
}

/// The History table of `listed`, newest first, dated against `now`: a header, then a line per
/// run with its date, title, duration, verdict, errors and identifier.
pub(crate) fn list_text(listed: &[Entry], now: &ZonedDateTime) -> String {
    let rows = history_model::rows(listed, now);
    if rows.is_empty() {
        return format!("{}\n", words::no_runs());
    }
    let cells = |row: &Row| -> [String; 6] {
        let id = listed
            .iter()
            .find(|entry| entry.directory == row.directory)
            .map(|entry| entry.name.clone())
            .unwrap_or_default();
        [
            row.date.clone(),
            row.title.clone(),
            row.duration_text.clone(),
            row.verdict_word.clone(),
            row.errors_text.clone(),
            id,
        ]
    };
    let mut table: Vec<[String; 6]> = vec![words::history_columns()];
    table.extend(rows.iter().map(cells));
    let mut widths = [0; 6];
    for line in &table {
        for (width, cell) in widths.iter_mut().zip(line) {
            *width = (*width).max(cell.chars().count());
        }
    }
    let mut text = String::new();
    for line in &table {
        let padded: Vec<String> = line
            .iter()
            .zip(widths)
            .map(|(cell, width)| pad(cell, width))
            .collect();
        text.push_str(padded.join("  ").trim_end());
        text.push('\n');
    }
    text
}

/// The list as JSON: `{"format": 1, "runs": [...]}`, newest first, each run with its identifier,
/// title, start, origin, outcome and error counts.
pub(crate) fn list_json(listed: &[Entry]) -> serde_json::Value {
    let runs: Vec<serde_json::Value> = listed
        .iter()
        .filter(|entry| entry.summary.outcome.is_some())
        .map(|entry| {
            serde_json::json!({
                "id": entry.name,
                "title": entry.info.title,
                "started_unix_ms": entry.info.started_unix_ms,
                "origin": entry.info.origin,
                "outcome": entry.summary.outcome,
                "counts": entry.summary.counts,
            })
        })
        .collect();
    serde_json::json!({ "format": FORMAT, "runs": runs })
}

/// The shared text of the run in `directory`, as the share dialog gives it: in `unit`, its sensors
/// under the user's names of `settings`, dated in the zone of `now`, the private values as
/// `privacy` allows.
pub(crate) fn shared_text(
    directory: &Path,
    inventory: &Inventory,
    unit: TemperatureUnit,
    settings: &SensorSettings,
    now: &ZonedDateTime,
    privacy: Privacy,
) -> Result<String, String> {
    let past = run::replay(directory, inventory).map_err(|error| error.to_string())?;
    Ok(share::text(
        &shared(&past, unit, settings, now),
        privacy,
        config::VERSION,
    ))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use engine::inventory::Engine;
    use jiff::{Timestamp, tz::TimeZone};

    use super::*;
    use crate::demo::{Machine, pins::pins_of, private::private, seed};

    /// The demo's start, as its other tests have it.
    const STARTED: u64 = 1_796_116_500_000;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| (*arg).to_owned()).collect()
    }

    fn now() -> ZonedDateTime {
        Timestamp::from_millisecond(i64::try_from(STARTED).expect("in range"))
            .expect("the demo's start")
            .to_zoned_datetime(TimeZone::get("Europe/Berlin").expect("the zone"))
    }

    #[test]
    fn the_options_and_their_refusals() {
        assert_eq!(parse(&[]), Ok(Options::default()));
        assert_eq!(
            parse(&strings(&[
                "1796116500000",
                "--serial-numbers",
                "--host-name"
            ])),
            Ok(Options {
                run: Some("1796116500000".to_owned()),
                privacy: Privacy {
                    serial_numbers: true,
                    host_name: true
                },
                json: false
            })
        );
        for wrong in [
            &["--serial-numbers"][..],
            &["--host-name", "--json"],
            &["1", "2"],
            &["--all"],
        ] {
            assert!(parse(&strings(wrong)).is_err(), "{wrong:?}");
        }
    }

    /// The seeded history of `machine` with its interrupted run, as the demo writes it.
    fn seeded(machine: Machine, runs: &Path) {
        let snapshot = machine.snapshot();
        let mut history = seed::history(machine, STARTED);
        history.insert(0, seed::interrupted(machine, STARTED));
        seed::write_runs(
            runs,
            machine,
            &snapshot,
            &history,
            &engine::session::SensorChoice {
                pinned: pins_of(machine, &snapshot),
                derived: None,
            },
            &private(machine, &snapshot),
        )
        .expect("the history is written");
    }

    #[test]
    fn the_list_and_a_run_s_text_are_what_the_history_and_the_share_dialog_show() {
        let inventory = Inventory::with(Path::new(config::LIBEXECDIR), Engine::ALL);
        for machine in Machine::ALL {
            let runs = tempfile::TempDir::new().expect("a temporary directory");
            seeded(machine, runs.path());
            let listed = scan(runs.path()).listed;
            assert!(!listed.is_empty(), "{machine:?}");
            let text = list_text(&listed, &now());
            let lines: Vec<&str> = text.lines().collect();
            let rows = history_model::rows(&listed, &now());
            assert_eq!(lines.len(), rows.len() + 1, "{machine:?}: {text}");
            for (line, (row, entry)) in lines[1..].iter().zip(rows.iter().zip(&listed)) {
                assert!(line.starts_with(&row.date), "{line}");
                for cell in [
                    &row.title,
                    &row.duration_text,
                    &row.verdict_word,
                    &row.errors_text,
                ] {
                    assert!(line.contains(cell.as_str()), "{line}: {cell}");
                }
                assert!(line.ends_with(&entry.name), "{line}");
            }
            let json = list_json(&listed);
            assert_eq!(json["format"], 1);
            assert_eq!(json["runs"].as_array().map(Vec::len), Some(rows.len()));
            for (run, entry) in json["runs"].as_array().expect("runs").iter().zip(&listed) {
                assert_eq!(run["id"], entry.name.as_str());
            }
            let machine_id = crate::demo::private::machine_id(machine);
            for entry in &listed {
                for privacy in [
                    Privacy::default(),
                    Privacy {
                        serial_numbers: true,
                        host_name: false,
                    },
                    Privacy {
                        serial_numbers: false,
                        host_name: true,
                    },
                    Privacy {
                        serial_numbers: true,
                        host_name: true,
                    },
                ] {
                    // `cautes history --json <id>` and the shared text never hold the machine's ID,
                    // which the record keeps for a retest.
                    assert_eq!(
                        record::private(&entry.directory).and_then(|kept| kept.machine),
                        Some(machine_id.clone()),
                        "the record keeps the ID"
                    );
                    let exported = record::export(&entry.directory, privacy).expect("exports");
                    assert!(
                        !String::from_utf8_lossy(&exported).contains(&machine_id),
                        "{machine:?} {} {privacy:?}",
                        entry.name
                    );
                    let past = run::replay(&entry.directory, &inventory).expect("reads back");
                    let expected = share::text(
                        &shared(
                            &past,
                            TemperatureUnit::Celsius,
                            &SensorSettings::default(),
                            &now(),
                        ),
                        privacy,
                        config::VERSION,
                    );
                    assert!(!expected.contains(&machine_id), "{machine:?} {privacy:?}");
                    assert_eq!(
                        shared_text(
                            &entry.directory,
                            &inventory,
                            TemperatureUnit::Celsius,
                            &SensorSettings::default(),
                            &now(),
                            privacy
                        ),
                        Ok(expected),
                        "{machine:?} {}",
                        entry.name
                    );
                }
            }
        }
    }

    #[test]
    fn an_empty_history_says_so() {
        assert_eq!(list_text(&[], &now()), format!("{}\n", words::no_runs()));
        assert_eq!(list_json(&[])["runs"], serde_json::json!([]));
    }
}
