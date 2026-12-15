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

use std::time::Duration;

use engine::state::{AbortReason, Interruption, Place, Verdict};

use super::*;
use crate::demo::Machine;

const fn mins(minutes: u64) -> Duration {
    Duration::from_secs(minutes * 60)
}

fn live(errors: u64, stopping: bool) -> TrayModel {
    model(
        true,
        RunShown::Live {
            title: "All Cores",
            elapsed: mins(20),
            total: Some(mins(60)),
            errors,
            stopping,
        },
        None,
        TemperatureUnit::Celsius,
    )
}

fn finished(verdict: &Verdict) -> TrayModel {
    model(
        false,
        RunShown::Finished {
            title: "Core by Core",
            verdict,
        },
        None,
        TemperatureUnit::Celsius,
    )
}

#[test]
fn a_live_run_tells_its_time_and_errors() {
    let running = live(0, false);
    assert_eq!(running.status, "All Cores: 20 min of 1 h, no errors");
    assert_eq!(running.control, RunControl::Stop);
    assert_eq!(running.icon, TrayIcon::Running);
    let one = live(1, false);
    assert_eq!(one.status, "All Cores: 20 min of 1 h, 1 error");
    assert_eq!(one.icon, TrayIcon::Error);
    assert_eq!(live(3, false).status, "All Cores: 20 min of 1 h, 3 errors");
    let until_stopped = model(
        true,
        RunShown::Live {
            title: "Cooling",
            elapsed: mins(5),
            total: None,
            errors: 0,
            stopping: false,
        },
        None,
        TemperatureUnit::Celsius,
    );
    assert_eq!(until_stopped.status, "Cooling: 5 min, no errors");
}

#[test]
fn a_stopping_run_offers_no_stop() {
    let stopping = live(0, true);
    assert_eq!(stopping.control, RunControl::Stopping);
    assert_eq!(stopping.icon, TrayIcon::Running, "the run is still live");
}

#[test]
fn each_verdict_has_its_own_icon() {
    let interrupted = Verdict::Interrupted(Interruption {
        after: mins(1),
        place: Place {
            step: None,
            turn: None,
        },
    });
    let cases = [
        (Verdict::Passed, TrayIcon::Finished, "passed"),
        (Verdict::Failed, TrayIcon::Error, "failed"),
        (Verdict::Stopped, TrayIcon::Stopped, "stopped"),
        (
            Verdict::Aborted(AbortReason::NothingVerified),
            TrayIcon::Aborted,
            "aborted",
        ),
        (interrupted, TrayIcon::Interrupted, "interrupted"),
    ];
    for (verdict, icon, word) in cases {
        let shown = finished(&verdict);
        assert_eq!(shown.icon, icon, "{verdict:?}");
        assert_eq!(shown.status, format!("Last run: {word}, Core by Core"));
        assert_eq!(shown.control, RunControl::Start);
        assert!(!shown.window_shown);
    }
}

#[test]
fn no_run_is_idle() {
    let idle = model(false, RunShown::None, None, TemperatureUnit::Celsius);
    assert_eq!(idle.status, "No test running");
    assert_eq!(idle.icon, TrayIcon::Idle);
    assert_eq!(idle.control, RunControl::Start);
    assert_eq!(idle.temperature, None);
}

#[test]
fn every_icon_has_its_own_name() {
    let icons = [
        TrayIcon::Idle,
        TrayIcon::Running,
        TrayIcon::Error,
        TrayIcon::Finished,
        TrayIcon::Stopped,
        TrayIcon::Aborted,
        TrayIcon::Interrupted,
    ];
    let mut names: Vec<&str> = icons.iter().map(|icon| icon.state()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), icons.len());
}

#[test]
fn the_starts_are_the_built_in_ones_with_their_default_lengths() {
    let labels: Vec<String> = StartChoice::ALL
        .iter()
        .map(|choice| choice.label())
        .collect();
    assert_eq!(
        labels,
        [
            "Quick Check",
            "All Cores, 1 hour",
            "Core by Core, 1 round",
            "Memory, 4 rounds",
            "Overnight",
            "Undervolt Check"
        ]
    );
    assert_eq!(
        StartChoice::QuickCheck.start(),
        Start::Sequence(Sequence::quick_check())
    );
    assert_eq!(
        StartChoice::Memory.start(),
        Start::Test(Test::default_for(Kind::Memory))
    );
}

#[test]
fn the_hottest_is_the_package_sensor() {
    let settings = SensorSettings::default();
    for (machine, name) in [
        (Machine::Desktop, "Tctl"),
        (Machine::HybridLaptop, "Package id 0"),
        (Machine::OlderLaptop, "Package id 0"),
        (Machine::Workstation, "Tctl"),
    ] {
        let snapshot = machine.snapshot();
        let hottest = hottest(&snapshot.sensors, &settings)
            .unwrap_or_else(|| panic!("{machine:?} has a package temperature"));
        assert_eq!(hottest.name, name, "{machine:?}");
        assert!(hottest.celsius > 0.0, "{machine:?}: {hottest:?}");
    }
    assert_eq!(
        hottest(&Machine::Virtual.snapshot().sensors, &settings),
        None,
        "E has no temperature sensor"
    );
}

#[test]
fn the_temperature_line_names_the_renamed_sensor() {
    let snapshot = Machine::Desktop.snapshot();
    let found = hottest(&snapshot.sensors, &SensorSettings::default()).expect("a package sensor");
    let id = engine::safety::package_sensors(
        &snapshot.sensors,
        &engine::plan::processor_temperatures(&snapshot.sensors),
    )[0]
    .clone();
    let mut settings = SensorSettings::default();
    let target = settings
        .target(&snapshot.sensors, &id, &found.name)
        .expect("a target");
    settings.rename(&target, "CPU");
    let renamed = hottest(&snapshot.sensors, &settings).expect("a package sensor");
    assert_eq!(renamed.name, "CPU");
    let line = model(
        true,
        RunShown::None,
        Some(&Hottest {
            name: "Tctl".to_owned(),
            celsius: 52.34,
        }),
        TemperatureUnit::Celsius,
    )
    .temperature;
    assert_eq!(line.as_deref(), Some("Hottest: Tctl 52.3 °C"));
}

#[test]
fn a_changed_package_temperature_republishes_the_model_and_an_equal_one_does_not() {
    let snapshot = Machine::Desktop.snapshot();
    let samples = crate::demo::feed::IdleSamples::new(&snapshot);
    let settings = SensorSettings::default();
    let mut feed = SensorFeed::new();
    let mut published = Published::default();
    // No run, the window hidden: only the temperature line can change.
    let built = |feed: &SensorFeed| {
        model(
            false,
            RunShown::None,
            hottest_in(feed, &settings).as_ref(),
            TemperatureUnit::Celsius,
        )
    };
    assert!(published.publish(&built(&feed)), "the first model");
    let first = samples.sample(0);
    feed.push(&first);
    let line = built(&feed).temperature;
    assert!(line.is_some(), "A has a package temperature");
    assert!(published.publish(&built(&feed)), "the first reading");
    // The same values a second later.
    let mut again = first.clone();
    again.tick += 1;
    again.at += Duration::from_secs(1);
    feed.push(&again);
    assert!(!published.publish(&built(&feed)), "an equal temperature");
    let changed = (1..600)
        .map(|second| samples.sample(second))
        .find(|sample| {
            let mut probe = SensorFeed::new();
            probe.push(sample);
            hottest_in(&probe, &settings) != hottest_in(&feed, &settings)
        })
        .expect("the demo's temperature changes");
    feed.push(&changed);
    assert!(published.publish(&built(&feed)), "a changed temperature");
    assert_ne!(built(&feed).temperature, line);
    published.forget();
    assert!(
        published.publish(&built(&feed)),
        "a new tray gets the model"
    );
}

#[test]
fn a_package_label_without_a_value_gives_way_to_the_next_as_for_the_safety_stop() {
    let mut snapshot = Machine::Desktop.snapshot();
    // A Ryzen whose Tdie exists but reads nothing, while Tctl reads.
    let machine::Reading::Value(devices) = &mut snapshot.sensors.devices else {
        panic!("A has sensors");
    };
    for device in devices {
        let machine::Reading::Value(channels) = &mut device.channels else {
            continue;
        };
        for channel in channels {
            if channel.label.value().is_some_and(|label| label == "Tccd1") {
                channel.label = machine::Reading::Value("Tdie".to_owned());
                channel.value = machine::Reading::NoValue(machine::Reason::NoValueNow);
            }
        }
    }
    let sensors = &snapshot.sensors;
    let found = hottest(sensors, &SensorSettings::default()).expect("Tctl reads");
    assert_eq!(found.name, "Tctl");
    let package = engine::safety::package_temperature(
        sensors,
        &engine::plan::processor_temperatures(sensors),
    )
    .expect("the safety stop reads one");
    #[expect(
        clippy::cast_precision_loss,
        reason = "a temperature in millidegrees, far below 2^52"
    )]
    let package = package as f64 / 1000.0;
    assert!((found.celsius - package).abs() < f64::EPSILON);
}
