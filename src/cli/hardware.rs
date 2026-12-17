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

//! `cautes hardware`: the Hardware view's text, as "Copy as Text" copies it
//! (`hardware_view_model::text`), without the serial numbers unless `--serial-numbers`;
//! `--json` gives the machine's snapshot, which holds no private value.

use engine::inventory::Inventory;
use machine::{Root, Snapshot};

use super::Command;
use crate::{
    config,
    hardware_view_model::{self, Input, Installed, Serials},
    paths::{self, Paths},
    run_view_model::map::MapFrame,
    sensor_settings::SensorSettings,
    words::{cli as words, format::TemperatureUnit},
};

/// The format of the JSON.
const FORMAT: u32 = 1;

/// The options of `cautes hardware`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Options {
    serials: Serials,
    json: bool,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut options = Options::default();
    for arg in args {
        match arg.as_str() {
            "--serial-numbers" => options.serials = Serials::Shown,
            "--json" => options.json = true,
            other => return Err(words::unknown_argument(other)),
        }
    }
    if options.json && options.serials == Serials::Shown {
        return Err(words::serial_numbers_not_in_json());
    }
    Ok(options)
}

/// Runs `cautes hardware` with `args`; its exit status.
pub(crate) fn run(args: &[String]) -> u8 {
    let options = match parse(args) {
        Ok(options) => options,
        Err(message) => return super::usage_error(Command::Hardware, &message),
    };
    let snapshot = Snapshot::read(&Root::live("/"));
    if options.json {
        return super::print(&json(&snapshot).to_string());
    }
    let paths = Paths::resolve(paths::profile());
    let settings = super::sensors::settings_of(&paths.sensors);
    let installed = Installed::of(&Inventory::probe(&paths.libexec));
    super::print(&text(
        &snapshot,
        &settings,
        super::temperature_unit(),
        options.serials,
        installed,
    ))
}

/// The machine of `snapshot` as the Hardware view's "Copy as Text" gives it.
pub(crate) fn text(
    snapshot: &Snapshot,
    settings: &SensorSettings,
    unit: TemperatureUnit,
    serials: Serials,
    installed: Installed,
) -> String {
    let map = MapFrame::new(snapshot);
    let view = hardware_view_model::hardware_view(&Input {
        snapshot,
        map: &map,
        sensors: None,
        settings,
        unit,
        power_saver: false,
        serials,
        version: config::VERSION,
        installed,
    });
    hardware_view_model::text(&view, &map)
}

/// `{"format": 1, "snapshot": …}`.
pub(crate) fn json(snapshot: &Snapshot) -> serde_json::Value {
    serde_json::json!({ "format": FORMAT, "snapshot": snapshot })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::Machine;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| (*arg).to_owned()).collect()
    }

    #[test]
    fn the_options_and_their_refusals() {
        assert_eq!(
            parse(&strings(&["--serial-numbers"])),
            Ok(Options {
                serials: Serials::Shown,
                json: false
            })
        );
        assert!(parse(&strings(&["--json", "--serial-numbers"])).is_err());
        assert!(parse(&strings(&["--serials"])).is_err());
    }

    #[test]
    fn the_text_is_the_view_s_and_the_json_the_snapshot() {
        for machine in Machine::ALL {
            let snapshot = machine.snapshot();
            let map = MapFrame::new(&snapshot);
            for serials in [Serials::Hidden, Serials::Shown] {
                let view = hardware_view_model::hardware_view(&Input {
                    snapshot: &snapshot,
                    map: &map,
                    sensors: None,
                    settings: &SensorSettings::default(),
                    unit: TemperatureUnit::Celsius,
                    power_saver: false,
                    serials,
                    version: config::VERSION,
                    installed: Installed::ALL,
                });
                assert_eq!(
                    text(
                        &snapshot,
                        &SensorSettings::default(),
                        TemperatureUnit::Celsius,
                        serials,
                        Installed::ALL
                    ),
                    hardware_view_model::text(&view, &map),
                    "{machine:?}"
                );
            }
            let json = json(&snapshot);
            assert_eq!(json["format"], 1);
            assert_eq!(
                json["snapshot"],
                serde_json::to_value(&snapshot).expect("the snapshot serialises")
            );
        }
    }
}
