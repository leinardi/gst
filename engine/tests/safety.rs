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

//! Safety stops and the warnings before a start: the limit in force by its three paths, each stop
//! at the right sample of a constructed series, none on the recordings of spike 3, the reported
//! limit on the captures, the battery, and the warnings with their thresholds.

use std::fs;
use std::path::Path;
use std::time::Duration;

use engine::plan;
use engine::safety::{
    Action, Conditions, Limit, LimitSource, Safety, TemperaturePreference, Warning, Watch,
    limit_in_force, little_memory, on_battery, package_temperature, reported_limit, warnings,
};
use engine::supervisor::SafetyStop;
use machine::load::CpuTimes;
use machine::memory::MemInfo;
use machine::power::{Power, PowerSupply};
use machine::recording::Recording;
use machine::sampler::Sample;
use machine::sensors::{Channel, ChannelKind, SensorDevice, SensorId, Sensors};
use machine::{Reading, Reason, Snapshot};

fn none<T>() -> Reading<T> {
    Reading::NoValue(Reason::NotSampled)
}

fn processor() -> SensorId {
    SensorId {
        driver: "coretemp".to_owned(),
        device: "platform/coretemp.0".to_owned(),
        channel: "temp1".to_owned(),
    }
}

fn sample(millidegrees: Option<i64>, power: Option<Power>) -> Sample {
    let id = processor();
    Sample {
        tick: 0,
        at: Duration::ZERO,
        clocks: none(),
        load: none(),
        sensors: millidegrees.map_or_else(none, |millidegrees| {
            Reading::Value(Sensors {
                devices: Reading::Value(vec![SensorDevice {
                    hwmon: "hwmon3".to_owned(),
                    driver: Reading::Value(id.driver.clone()),
                    device: Reading::Value(id.device.clone()),
                    channels: Reading::Value(vec![Channel {
                        id: Some(id),
                        kind: ChannelKind::Temperature,
                        index: 1,
                        label: none(),
                        value: Reading::Value(millidegrees),
                        limits: Vec::new(),
                    }]),
                }]),
            })
        }),
        counters: none(),
        pressure: none(),
        power: power.map_or_else(none, Reading::Value),
    }
}

fn safety(limit: Option<Limit>, stop_on_battery: bool) -> Safety {
    Safety {
        limit,
        stop_on_battery,
        temperatures: vec![processor()],
    }
}

/// The index of the first sample that asks for something, and what.
fn first_action(safety: &Safety, samples: &[Sample]) -> Option<(usize, Action)> {
    let mut watch = Watch::new();
    samples
        .iter()
        .enumerate()
        .find_map(|(index, sample)| watch.check(safety, sample).map(|action| (index, action)))
}

fn temperatures(degrees: &[f64]) -> Vec<Sample> {
    degrees
        .iter()
        .map(|degrees| {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "test temperatures of a few hundred degrees at most"
            )]
            let millidegrees = (degrees * 1000.0).round() as i64;
            sample(Some(millidegrees), None)
        })
        .collect()
}

fn preference(enabled: bool, user_limit: Option<i64>) -> TemperaturePreference {
    TemperaturePreference {
        enabled,
        user_limit,
    }
}

#[test]
fn the_limit_in_force_takes_three_paths() {
    // Off: no stop at any temperature.
    assert_eq!(
        limit_in_force(preference(false, Some(80_000)), Some(100_000)),
        None
    );
    let off = safety(limit_in_force(preference(false, None), Some(100_000)), true);
    assert_eq!(
        first_action(&off, &temperatures(&[90.0, 120.0, 150.0])),
        None
    );

    // A user value of 80 °C on a processor reporting 100 °C stops at 80 °C.
    let user = limit_in_force(preference(true, Some(80_000)), Some(100_000));
    assert_eq!(
        user,
        Some(Limit {
            millidegrees: 80_000,
            source: LimitSource::User
        })
    );
    let series = temperatures(&[70.0, 79.9, 80.0, 85.0]);
    assert_eq!(
        first_action(&safety(user, true), &series),
        Some((
            2,
            Action::Stop(SafetyStop::Temperature {
                reached: 80_000,
                limit: user.unwrap()
            })
        ))
    );

    // No user value: the reported limit.
    let reported = limit_in_force(preference(true, None), Some(100_000));
    let series = temperatures(&[80.0, 99.9, 100.0]);
    assert_eq!(
        first_action(&safety(reported, true), &series).map(|(index, _)| index),
        Some(2)
    );
    // Neither: nothing to stop at.
    assert_eq!(limit_in_force(preference(true, None), None), None);
}

#[test]
fn the_package_temperature_is_the_package_channel() {
    let channel = |index: u32, label: &str, millidegrees: i64| Channel {
        id: Some(processor()),
        kind: ChannelKind::Temperature,
        index,
        label: Reading::Value(label.to_owned()),
        value: Reading::Value(millidegrees),
        limits: Vec::new(),
    };
    let sensors = |channels| Sensors {
        devices: Reading::Value(vec![SensorDevice {
            hwmon: "hwmon3".to_owned(),
            driver: Reading::Value("coretemp".to_owned()),
            device: Reading::Value("platform/coretemp.0".to_owned()),
            channels: Reading::Value(channels),
        }]),
    };
    // A core hotter than the package does not stop the run: the package does.
    let intel = sensors(vec![
        channel(1, "Package id 0", 88_000),
        channel(2, "Core 0", 93_000),
    ]);
    assert_eq!(package_temperature(&intel, &[processor()]), Some(88_000));
    let amd = sensors(vec![
        channel(1, "Tctl", 75_000),
        channel(3, "Tccd1", 80_000),
    ]);
    assert_eq!(package_temperature(&amd, &[processor()]), Some(75_000));
    let unlabelled = sensors(vec![
        channel(1, "temp1", 60_000),
        channel(2, "temp2", 62_000),
    ]);
    assert_eq!(
        package_temperature(&unlabelled, &[processor()]),
        Some(62_000)
    );
}

#[test]
fn a_sample_without_a_temperature_stops_nothing() {
    let limit = limit_in_force(preference(true, Some(50_000)), None);
    let samples = [sample(None, None), sample(Some(49_999), None)];
    assert_eq!(first_action(&safety(limit, true), &samples), None);
}

/// A recording of spike 3 as samples of its processor temperature.
fn recording(name: &str) -> Vec<Sample> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/testdata/series")
        .join(name);
    let text = fs::read_to_string(&path).unwrap_or_else(|error| panic!("{name}: {error}"));
    let mut lines = text.lines();
    let header: Vec<&str> = lines.next().unwrap_or_default().split('\t').collect();
    let column = header
        .iter()
        .position(|name| *name == "tctl")
        .unwrap_or_else(|| panic!("{name}: no tctl column"));
    lines
        .map(|line| {
            let degrees: f64 = line
                .split('\t')
                .nth(column)
                .and_then(|field| field.parse().ok())
                .unwrap_or_else(|| panic!("{name}: {line}"));
            temperatures(&[degrees]).remove(0)
        })
        .collect()
}

#[test]
fn a_stop_fires_at_the_first_sample_of_a_recording_at_the_limit() {
    for (name, limit) in [("desktop-5950x.tsv", 90_000), ("laptop-6600u.tsv", 93_000)] {
        let samples = recording(name);
        let user = limit_in_force(preference(true, Some(limit)), None);
        let mut watch = Watch::new();
        let fired = samples.iter().enumerate().find_map(|(index, sample)| {
            watch
                .check(&safety(user, true), sample)
                .map(|action| (index, action))
        });
        let Some((index, Action::Stop(SafetyStop::Temperature { reached, .. }))) = fired else {
            panic!("{name}: {fired:?}");
        };
        let temperature = |sample: &Sample| {
            sample
                .sensors
                .value()
                .and_then(|sensors| package_temperature(sensors, &[processor()]))
        };
        assert!(reached >= limit, "{name}");
        assert_eq!(temperature(&samples[index]), Some(reached), "{name}");
        assert!(
            samples[..index]
                .iter()
                .all(|sample| temperature(sample).is_some_and(|value| value < limit)),
            "{name}"
        );
    }
}

#[test]
fn no_stop_fires_on_the_recordings_of_spike_3() {
    let names = [
        "desktop-5950x.tsv",
        "laptop-13700h.tsv",
        "laptop-6600u.tsv",
        "nas-5655g.tsv",
        "nas-e2124g.tsv",
    ];
    // The reported limit of the Intel machines, and the default of "Stop At" elsewhere.
    let limits = [
        limit_in_force(preference(true, None), Some(100_000)),
        limit_in_force(preference(true, Some(95_000)), None),
    ];
    for name in names {
        let samples = recording(name);
        assert!(samples.len() > 90, "{name}");
        for limit in limits {
            assert_eq!(first_action(&safety(limit, true), &samples), None, "{name}");
        }
    }
}

fn capture(name: &str) -> Snapshot {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../machine/tests/testdata/captures")
        .join(name);
    Snapshot::read(
        &Recording::load(&dir)
            .unwrap_or_else(|error| panic!("{name}: {error}"))
            .into_root(),
    )
}

#[test]
fn the_reported_limit_is_the_crit_of_the_processor_sensors() {
    for (name, expected) in [
        ("laptop-6600u", Some(100_000)),
        ("laptop-13700h", Some(100_000)),
        // _max is 80 °C there, _crit 100 °C: crit wins.
        ("nas-e2124g", Some(100_000)),
        // k10temp reports no limit.
        ("desktop-5950x", None),
        ("nas-5655g", None),
    ] {
        let snapshot = capture(name);
        let processor = plan::processor_temperatures(&snapshot.sensors);
        assert_eq!(
            reported_limit(&snapshot.sensors, &processor),
            expected,
            "{name}"
        );
    }
}

fn supply(name: &str, kind: &str, online: Option<bool>, status: Option<&str>) -> PowerSupply {
    PowerSupply {
        name: name.to_owned(),
        kind: Reading::Value(kind.to_owned()),
        scope: none(),
        online: online.map_or_else(none, Reading::Value),
        status: status.map_or_else(none, |status| Reading::Value(status.to_owned())),
        current_ua: none(),
        voltage_uv: none(),
        power_uw: none(),
        capacity: none(),
        path: none(),
    }
}

fn power(supplies: Vec<PowerSupply>) -> Power {
    Power {
        supplies: Reading::Value(supplies),
        zones: none(),
    }
}

fn laptop(mains: bool) -> Power {
    power(vec![
        supply("AC", "Mains", Some(mains), None),
        supply(
            "BAT0",
            "Battery",
            None,
            Some(if mains { "Charging" } else { "Discharging" }),
        ),
    ])
}

#[test]
fn a_laptop_is_on_battery_when_no_mains_supply_is_online() {
    assert_eq!(on_battery(&laptop(true)), Some(false));
    assert_eq!(on_battery(&laptop(false)), Some(true));
    // No mains supply listed: the battery's status.
    let battery = |status| power(vec![supply("BAT0", "Battery", None, Some(status))]);
    assert_eq!(on_battery(&battery("Discharging")), Some(true));
    assert_eq!(on_battery(&battery("Full")), Some(false));
    // A desktop, and a mouse's battery: not a laptop.
    assert_eq!(
        on_battery(&power(vec![supply("AC", "Mains", Some(true), None)])),
        None
    );
    // An unreadable `online` is unknown, never "offline": the battery's status decides, or nothing.
    let unreadable = |status| {
        power(vec![
            supply("AC", "Mains", None, None),
            supply("BAT0", "Battery", None, status),
        ])
    };
    assert_eq!(on_battery(&unreadable(Some("Charging"))), Some(false));
    assert_eq!(on_battery(&unreadable(None)), None);
    let mut mouse = supply("hidpp_battery_0", "Battery", None, Some("Discharging"));
    mouse.scope = Reading::Value("Device".to_owned());
    assert_eq!(on_battery(&power(vec![mouse])), None);
}

#[test]
fn a_switch_to_battery_stops_or_is_an_event() {
    let samples = [
        sample(Some(60_000), Some(laptop(true))),
        sample(Some(60_000), None),
        sample(Some(60_000), Some(laptop(true))),
        sample(Some(60_000), Some(laptop(false))),
        sample(Some(60_000), Some(laptop(false))),
    ];
    assert_eq!(
        first_action(&safety(None, true), &samples),
        Some((3, Action::Stop(SafetyStop::Battery)))
    );
    let mut watch = Watch::new();
    let actions: Vec<Option<Action>> = samples
        .iter()
        .map(|sample| watch.check(&safety(None, false), sample))
        .collect();
    assert_eq!(
        actions,
        [None, None, None, Some(Action::SwitchedToBattery), None]
    );
    // A failed read of `online` in the middle of a run is no switch.
    let flaky = [
        sample(Some(60_000), Some(laptop(true))),
        sample(
            Some(60_000),
            Some(power(vec![
                supply("AC", "Mains", None, None),
                supply("BAT0", "Battery", None, None),
            ])),
        ),
        sample(Some(60_000), Some(laptop(true))),
    ];
    assert_eq!(first_action(&safety(None, true), &flaky), None);
    let unreadable = Conditions {
        power: Some(power(vec![
            supply("AC", "Mains", None, None),
            supply("BAT0", "Battery", None, None),
        ])),
        ..Conditions::default()
    };
    assert_eq!(warnings(&unreadable), []);
    // A run that starts on battery has not switched: the warning before the start said so.
    let on_battery_from_start = [
        sample(Some(60_000), Some(laptop(false))),
        sample(Some(60_000), Some(laptop(false))),
    ];
    assert_eq!(
        first_action(&safety(None, true), &on_battery_from_start),
        None
    );
}

fn mem_info(total_gib: u64, available_gib: u64) -> MemInfo {
    MemInfo {
        total_bytes: total_gib << 30,
        available_bytes: Some(available_gib << 30),
        swap_total_bytes: None,
        swap_free_bytes: None,
    }
}

fn times(busy: u64, idle: u64) -> CpuTimes {
    CpuTimes {
        user: busy,
        nice: 0,
        system: 0,
        idle,
        iowait: 0,
        irq: 0,
        softirq: 0,
        steal: 0,
    }
}

#[test]
fn the_warnings_come_in_order_with_their_thresholds() {
    let all = Conditions {
        power_saver: true,
        power: Some(laptop(false)),
        load: Some((times(0, 0), times(300, 700))),
        memory: Some(mem_info(64, 3)),
        tests_memory: true,
        running: false,
    };
    let found = warnings(&all);
    assert_eq!(found.len(), 4);
    assert_eq!(found[0], Warning::PowerSaver);
    assert_eq!(found[1], Warning::OnBattery);
    assert!(
        matches!(found[2], Warning::Busy { share } if (share - 0.3).abs() < 1e-9),
        "{found:?}"
    );
    assert_eq!(
        found[3],
        Warning::LittleMemory {
            free: 3 << 30,
            total: 64 << 30
        }
    );

    // While a run holds the lock, the load and the free memory are its own: only the power and
    // the run itself warn.
    let during_a_run = Conditions {
        running: true,
        ..all
    };
    assert_eq!(
        warnings(&during_a_run),
        [
            Warning::PowerSaver,
            Warning::OnBattery,
            Warning::AlreadyRunning
        ]
    );

    // A quarter of the processor busy is not yet busy; little memory only for a memory test.
    let calm = Conditions {
        power: Some(laptop(true)),
        load: Some((times(0, 0), times(250, 750))),
        memory: Some(mem_info(64, 3)),
        ..Conditions::default()
    };
    assert_eq!(warnings(&calm), []);
}

#[test]
fn little_memory_is_a_default_size_below_a_quarter_of_all() {
    // 64 GiB: the default is what is available less 6.4 GiB.
    assert!(little_memory(&mem_info(64, 20)));
    assert!(!little_memory(&mem_info(64, 23)));
    let unknown = MemInfo {
        available_bytes: None,
        ..mem_info(64, 0)
    };
    assert!(!little_memory(&unknown));
    let conditions = Conditions {
        memory: Some(unknown),
        tests_memory: true,
        ..Conditions::default()
    };
    assert_eq!(warnings(&conditions), []);
}
