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

//! `cautes sensors`: the Sensors view's groups and rows (`sensors_view_model`), with the user's
//! names, the hidden sensors left out unless `--all`; `--watch` reads them again once a second,
//! with the minimum, average and maximum since it started; `--json` gives the same as JSON.

use std::{
    collections::BTreeSet,
    io::{self, IsTerminal as _, Write as _},
    path::Path,
    sync::{Arc, mpsc::RecvTimeoutError},
    time::Duration,
};

use machine::{
    Root, Snapshot,
    sampler::{Sampler, Source, SourceKind},
    sensors::{ChannelKind, SensorId, Sensors},
    time::SystemClock,
};

use super::{Command, status};
use crate::{
    paths::{self, Paths},
    run_view_model::map::MapFrame,
    sensor_feed::SensorFeed,
    sensor_settings::{self, Loaded, SensorSettings},
    sensors_view_model::{
        GroupView, Input, RowKind, RowView, SensorsView, current_sensors, sensors_view,
    },
    words::{cli as words, format::TemperatureUnit, sensors as sensor_words},
};

/// The format of the JSON.
const FORMAT: u32 = 1;

/// How often `--watch` looks at Ctrl+C between two samples.
const STOP_POLL: Duration = Duration::from_millis(200);

/// Clears a terminal and puts the cursor at its top.
const CLEAR_SCREEN: &str = "\x1b[H\x1b[2J";

/// The options of `cautes sensors`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Options {
    all: bool,
    watch: bool,
    json: bool,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut options = Options::default();
    for arg in args {
        match arg.as_str() {
            "--all" => options.all = true,
            "--watch" => options.watch = true,
            "--json" => options.json = true,
            other => return Err(words::unknown_argument(other)),
        }
    }
    Ok(options)
}

/// Runs `cautes sensors` with `args`; its exit status.
pub(crate) fn run(args: &[String]) -> u8 {
    let options = match parse(args) {
        Ok(options) => options,
        Err(message) => return super::usage_error(Command::Sensors, &message),
    };
    let paths = Paths::resolve(paths::profile());
    let settings = settings_of(&paths.sensors);
    let unit = super::temperature_unit();
    let root = Root::live("/");
    let snapshot = Snapshot::read(&root);
    let map = MapFrame::new(&snapshot);
    let mut feed = SensorFeed::new();
    feed.set_pair(settings.derived());
    let shown = |feed: &SensorFeed| {
        let view = view_of(&snapshot, &map, feed, &settings, unit, options.all);
        if options.json {
            json(&view, current_sensors(&snapshot, feed), feed).to_string()
        } else {
            text(&view, feed.since().is_some())
        }
    };
    if !options.watch {
        return super::print(&shown(&feed));
    }
    let stop = match engine::session::stop_on_signals() {
        Ok(stop) => stop,
        Err(error) => return super::error(Command::Sensors, &error.to_string()),
    };
    let sources: Vec<Source> = Source::of(&root)
        .into_iter()
        .filter(|source| source.kind() == SourceKind::Sensors)
        .collect();
    let (sampler, received) = match Sampler::start(sources, Arc::new(SystemClock::new())) {
        Ok(started) => started,
        Err(error) => return super::error(Command::Sensors, &error.to_string()),
    };
    let in_place = !options.json && io::stdout().is_terminal();
    let mut code = status::SUCCESS;
    while stop.requested().is_none() {
        match received.recv_timeout(STOP_POLL) {
            Ok(sample) => {
                feed.push(&sample);
                let mut block = shown(&feed);
                if in_place {
                    block.insert_str(0, CLEAR_SCREEN);
                } else if !options.json {
                    block.push('\n');
                }
                if !block.ends_with('\n') {
                    block.push('\n');
                }
                let mut stdout = io::stdout().lock();
                if stdout
                    .write_all(block.as_bytes())
                    .and_then(|()| stdout.flush())
                    .is_err()
                {
                    code = status::ERROR;
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                code = status::ERROR;
                break;
            }
        }
    }
    let _stopped = sampler.stop(Duration::from_secs(1));
    code
}

/// The sensor settings in `path`, as the window reads them: none without the file, or with one
/// Cautes does not read.
pub(crate) fn settings_of(path: &Path) -> SensorSettings {
    match sensor_settings::load(&sensor_settings::RealDisk, path) {
        Loaded::Read(settings) => settings,
        Loaded::Absent => SensorSettings::default(),
        Loaded::Kept(error) => {
            tracing::warn!(
                "{}: {error}; the sensors keep their own names",
                path.display()
            );
            SensorSettings::default()
        }
    }
}

/// The Sensors view's model of `snapshot` and `feed`, the fans at zero shown with `--all`.
pub(crate) fn view_of(
    snapshot: &Snapshot,
    map: &MapFrame,
    feed: &SensorFeed,
    settings: &SensorSettings,
    unit: TemperatureUnit,
    all: bool,
) -> SensorsView {
    let input = |open_fans: &BTreeSet<String>| {
        sensors_view(&Input {
            snapshot,
            map,
            feed,
            settings,
            unit,
            // The command line shows no graph.
            range: crate::words::sensors::PinnedRange::default(),
            show_hidden: all,
            open_fans,
            power_saver: false,
            power: None,
        })
    };
    let view = input(&BTreeSet::new());
    if !all {
        return view;
    }
    let open: BTreeSet<String> = view
        .groups
        .iter()
        .filter(|group| group.zero.is_some())
        .map(|group| group.key.clone())
        .collect();
    if open.is_empty() { view } else { input(&open) }
}

/// The rows of a group: its own, then its fans at zero while they are shown.
fn rows(group: &GroupView) -> impl Iterator<Item = &RowView> {
    group
        .rows
        .iter()
        .chain(group.zero.iter().flat_map(|zero| zero.rows.iter()))
}

/// `view` as text: each group under its title and caption, a row per sensor with its value
/// now, and with `statistics` its minimum, average and maximum.
pub(crate) fn text(view: &SensorsView, statistics: bool) -> String {
    if !view.has_sensors {
        return format!(
            "{}\n{}\n",
            sensor_words::empty_title(),
            sensor_words::empty_description()
        );
    }
    let width = view
        .groups
        .iter()
        .flat_map(rows)
        .map(|row| row.name.chars().count())
        .max()
        .unwrap_or(0);
    let value_width = view
        .groups
        .iter()
        .flat_map(rows)
        .map(|row| row.now.label.chars().count())
        .max()
        .unwrap_or(0);
    let mut lines = Vec::new();
    if statistics {
        lines.push(view.statistics.clone());
        lines.push(String::new());
    }
    for group in &view.groups {
        lines.push(words::group_heading(&group.title, &group.caption));
        for row in &group.rows {
            lines.push(row_line(row, width, value_width, statistics));
        }
        if let Some(zero) = &group.zero {
            if zero.open {
                lines.extend(
                    zero.rows
                        .iter()
                        .map(|row| row_line(row, width, value_width, statistics)),
                );
            } else {
                lines.push(format!("  {}", zero.text));
            }
        }
        lines.push(String::new());
    }
    if let Some(hidden) = &view.hidden {
        lines.push(hidden.clone());
    } else {
        lines.pop();
    }
    let mut text = lines.join("\n");
    text.push('\n');
    text
}

/// One row: its name, its value now, its statistics, and whether it is hidden.
fn row_line(row: &RowView, width: usize, value_width: usize, statistics: bool) -> String {
    let mut line = format!(
        "  {}  {}",
        pad(&row.name, width),
        pad(&row.now.label, value_width)
    );
    if statistics && !row.minimum.is_empty() {
        line.push_str("  ");
        line.push_str(&words::statistics(&row.minimum, &row.average, &row.maximum));
    }
    if row.hidden {
        line.push_str("  ");
        line.push_str(&words::hidden_mark());
    }
    line.trim_end().to_owned()
}

/// `text` followed by spaces up to `width` characters.
pub(crate) fn pad(text: &str, width: usize) -> String {
    let count = text.chars().count();
    format!("{text}{}", " ".repeat(width.saturating_sub(count)))
}

/// The channel of `id` among `sensors`, where its identity names one.
fn channel_of<'sensors>(
    sensors: &'sensors Sensors,
    id: &SensorId,
) -> Option<&'sensors machine::sensors::Channel> {
    let mut found = sensors
        .devices
        .value()
        .into_iter()
        .flatten()
        .flat_map(|device| device.channels.value().into_iter().flatten())
        .filter(|channel| channel.id.as_ref() == Some(id));
    let first = found.next();
    found.next().is_none().then_some(first).flatten()
}

/// `view` as JSON: `{"format": 1, "groups": [...]}`, each row with its sensor, its kind, its raw
/// value now (millidegrees, RPM, millivolts, milliamperes, microwatts as the kernel gives them) and
/// its statistics in the same unit, and the words the text shows.
pub(crate) fn json(view: &SensorsView, sensors: &Sensors, feed: &SensorFeed) -> serde_json::Value {
    let row_json = |row: &RowView| {
        let id = row.target.as_ref().map(sensor_settings::Target::id);
        let channel = id.and_then(|id| channel_of(sensors, id));
        let kind = match row.kind {
            RowKind::Derived => Some(ChannelKind::Power),
            RowKind::Channel => channel.map(|channel| channel.kind),
        };
        let value = id.and_then(|id| {
            feed.current(id)
                .or_else(|| channel.and_then(|channel| channel.value.value().copied()))
        });
        let summary = id.and_then(|id| feed.summary(id));
        serde_json::json!({
            "name": row.name,
            "sensor": id,
            "kind": kind,
            "value": value,
            "minimum": summary.map(|summary| summary.min),
            "average": summary.map(|summary| summary.average()),
            "maximum": summary.map(|summary| summary.max),
            "hidden": row.hidden,
            "text": {
                "now": row.now.label,
                "minimum": row.minimum,
                "average": row.average,
                "maximum": row.maximum,
            },
        })
    };
    let groups: Vec<serde_json::Value> = view
        .groups
        .iter()
        .map(|group| {
            serde_json::json!({
                "title": group.title,
                "caption": group.caption,
                "rows": rows(group).map(row_json).collect::<Vec<_>>(),
            })
        })
        .collect();
    serde_json::json!({ "format": FORMAT, "groups": groups })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::{Machine, feed as demo_feed};

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| (*arg).to_owned()).collect()
    }

    #[test]
    fn the_options_and_their_refusals() {
        assert_eq!(
            parse(&strings(&["--all", "--watch", "--json"])),
            Ok(Options {
                all: true,
                watch: true,
                json: true
            })
        );
        assert_eq!(parse(&[]), Ok(Options::default()));
        assert!(parse(&strings(&["--every"])).is_err());
        assert!(parse(&strings(&["all"])).is_err());
    }

    /// A sensor of `machine` with an identity that names one channel, by its driver's name.
    fn a_sensor(snapshot: &Snapshot) -> Option<(SensorId, String)> {
        snapshot
            .sensors
            .devices
            .value()
            .into_iter()
            .flatten()
            .flat_map(|device| device.channels.value().into_iter().flatten())
            .filter_map(|channel| Some((channel.id.clone()?, channel.driver_name())))
            .find(|(id, _)| channel_of(&snapshot.sensors, id).is_some())
    }

    #[test]
    fn the_text_and_the_json_hold_what_the_view_model_gives_the_view() {
        for machine in Machine::ALL {
            let snapshot = machine.snapshot();
            let map = MapFrame::new(&snapshot);
            let mut named = SensorSettings::default();
            let mut hidden = SensorSettings::default();
            if let Some((id, original)) = a_sensor(&snapshot) {
                let target = named
                    .target(&snapshot.sensors, &id, &original)
                    .expect("a target");
                named.rename(&target, "Renamed by the user");
                hidden = named.clone();
                let _undo = hidden.hide(&target);
            }
            let mut feed = SensorFeed::new();
            demo_feed::fill(&mut feed, &demo_feed::IdleSamples::new(&snapshot));
            // The user's name is shown, unless the sensor is hidden and --all is off.
            for (settings, all, name_shown) in [
                (&named, false, true),
                (&hidden, false, false),
                (&hidden, true, true),
            ] {
                let view = view_of(
                    &snapshot,
                    &map,
                    &feed,
                    settings,
                    TemperatureUnit::Celsius,
                    all,
                );
                let shown = text(&view, true);
                let json = json(&view, current_sensors(&snapshot, &feed), &feed);
                let mut lines = shown.lines();
                let mut json_rows = json["groups"]
                    .as_array()
                    .expect("groups")
                    .iter()
                    .flat_map(|group| group["rows"].as_array().expect("rows").iter());
                for group in &view.groups {
                    let heading = words::group_heading(&group.title, &group.caption);
                    assert!(
                        lines.by_ref().any(|line| line == heading),
                        "{machine:?}: no heading {heading}"
                    );
                    for row in rows(group) {
                        let line = lines.next().expect("a line for the row");
                        let rest = line
                            .strip_prefix("  ")
                            .and_then(|line| line.strip_prefix(row.name.as_str()))
                            .unwrap_or_else(|| panic!("{machine:?}: {line:?} is not {}", row.name));
                        assert!(rest.contains(&row.now.label), "{line}");
                        assert!(rest.contains(&row.maximum), "{line}");
                        assert_eq!(rest.contains(&words::hidden_mark()), row.hidden, "{line}");
                        let json_row = json_rows.next().expect("a row of the JSON");
                        assert_eq!(json_row["name"], row.name.as_str());
                        assert_eq!(json_row["text"]["now"], row.now.label.as_str());
                        assert_eq!(json_row["hidden"], row.hidden);
                    }
                }
                assert!(json_rows.next().is_none());
                if a_sensor(&snapshot).is_some() {
                    assert_eq!(
                        shown.contains("Renamed by the user"),
                        name_shown,
                        "{machine:?} {all}"
                    );
                }
            }
        }
    }
}
