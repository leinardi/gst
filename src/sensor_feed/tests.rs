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

use machine::{
    Reading, Reason, Root,
    derived::{self, Pair},
    sampler::Sample,
    sensors::{SensorId, Sensors},
    statistics::RING,
    test_util::Tree,
};

use super::*;

const BOARD: &str = "/sys/devices/platform/nct6775.656/hwmon/hwmon2";

fn id(channel: &str) -> SensorId {
    SensorId {
        driver: "nct6798".to_owned(),
        device: "/sys/devices/platform/nct6775.656".to_owned(),
        channel: channel.to_owned(),
    }
}

/// The machine at one second: the board with "Water In" at `water` m°C (none: the channel gone),
/// a current of `current` mA and two voltages, 1200 and 12000 mV.
fn machine(water: Option<i64>, current: i64) -> Sensors {
    let tree = Tree::new();
    tree.file(&format!("{BOARD}/name"), "nct6798\n")
        .file(&format!("{BOARD}/curr1_input"), format!("{current}\n"))
        .file(&format!("{BOARD}/in0_input"), "1200\n")
        .file(&format!("{BOARD}/in1_input"), "12000\n")
        .link(&format!("{BOARD}/device"), "../..")
        .link(
            "/sys/class/hwmon/hwmon2",
            "../../devices/platform/nct6775.656/hwmon/hwmon2",
        );
    if let Some(water) = water {
        tree.file(&format!("{BOARD}/temp7_input"), format!("{water}\n"));
    }
    Sensors::read(&Root::live(tree.path()))
}

fn none<T>() -> Reading<T> {
    Reading::NoValue(Reason::NotSampled)
}

/// The sample at `second` on the fake clock.
fn sample(second: u64, sensors: &Sensors) -> Sample {
    Sample {
        tick: second,
        at: Duration::from_secs(second),
        clocks: none(),
        load: none(),
        sensors: Reading::Value(sensors.clone()),
        counters: none(),
        pressure: none(),
        power: none(),
    }
}

fn pair(voltage: &str) -> Pair {
    Pair {
        current: id("curr1"),
        voltage: id(voltage),
    }
}

#[test]
fn the_statistics_cover_the_session_and_a_reset_starts_them_again() {
    let mut feed = SensorFeed::new();
    assert_eq!(feed.since(), None);
    for (second, water) in [(5, 30_000), (6, 40_000), (7, 50_000)] {
        feed.push(&sample(second, &machine(Some(water), 9000)));
    }
    let summary = feed.summary(&id("temp7")).expect("a summary");
    assert_eq!(
        (summary.min, summary.average(), summary.max),
        (30_000, 40_000, 50_000)
    );
    assert_eq!(feed.since(), Some(Since::Started(Duration::from_secs(5))));
    assert_eq!(feed.elapsed(), Duration::from_secs(2));
    assert_eq!(feed.current(&id("temp7")), Some(50_000));

    feed.reset();
    assert_eq!(feed.summary(&id("temp7")), None);
    assert_eq!(feed.since(), Some(Since::Reset(Duration::from_secs(7))));
    assert_eq!(feed.series(&id("temp7")).len(), 3, "the ring stays");
    feed.push(&sample(8, &machine(Some(35_000), 9000)));
    let summary = feed.summary(&id("temp7")).expect("a summary");
    assert_eq!((summary.min, summary.max), (35_000, 35_000));
    assert_eq!(feed.elapsed(), Duration::from_secs(1));
}

#[test]
fn the_derived_power_is_the_product_of_the_active_pair() {
    let mut feed = SensorFeed::new();
    feed.set_pair(Some(&pair("in0")));
    feed.push(&sample(1, &machine(None, 9000)));
    feed.push(&sample(2, &machine(None, 10_000)));
    let derived = derived::sensor_id();
    assert_eq!(feed.current(&derived), Some(12_000_000));
    let summary = feed.summary(&derived).expect("a summary");
    assert_eq!((summary.min, summary.max), (10_800_000, 12_000_000));
    assert_eq!(feed.series(&derived), [Some(10_800_000), Some(12_000_000)]);
}

#[test]
fn a_sensor_that_disappears_and_comes_back_has_a_gap() {
    let mut feed = SensorFeed::new();
    feed.push(&sample(1, &machine(Some(30_000), 9000)));
    feed.push(&sample(2, &machine(None, 9000)));
    assert_eq!(feed.current(&id("temp7")), None);
    feed.push(&sample(3, &machine(Some(32_000), 9000)));
    assert_eq!(
        feed.series(&id("temp7")),
        [Some(30_000), None, Some(32_000)]
    );
    let summary = feed.summary(&id("temp7")).expect("a summary");
    assert_eq!((summary.count, summary.max), (2, 32_000));
}

#[test]
fn each_pair_keeps_its_own_values_and_the_physical_sensors_run_on() {
    let mut feed = SensorFeed::new();
    let derived = derived::sensor_id();
    let mut second = 0;
    let mut push = |feed: &mut SensorFeed| {
        second += 1;
        feed.push(&sample(second, &machine(Some(30_000), 9000)));
    };
    // Pair A: 9 A × 1.2 V.
    feed.set_pair(Some(&pair("in0")));
    push(&mut feed);
    push(&mut feed);
    feed.set_pair(Some(&pair("in0")));
    assert_eq!(
        feed.series(&derived).len(),
        2,
        "the same pair keeps its values"
    );
    // Pair B: 9 A × 12 V. A 12 V input's maximum never shows under pair A, nor A's under B.
    feed.set_pair(Some(&pair("in1")));
    assert_eq!(feed.summary(&derived), None);
    assert_eq!(feed.series(&derived), [] as [std::option::Option<i64>; 0]);
    push(&mut feed);
    assert_eq!(feed.series(&derived), [Some(108_000_000)]);
    assert_eq!(
        feed.summary(&derived).map(|summary| summary.min),
        Some(108_000_000)
    );
    // Off, then A again: it starts fresh.
    feed.set_pair(None);
    assert_eq!(feed.summary(&derived), None);
    assert_eq!(feed.current(&derived), None);
    push(&mut feed);
    feed.set_pair(Some(&pair("in0")));
    assert_eq!(feed.series(&derived), [] as [std::option::Option<i64>; 0]);
    push(&mut feed);
    assert_eq!(feed.series(&derived), [Some(10_800_000)]);
    // The physical sensors saw every sample.
    assert_eq!(
        feed.summary(&id("temp7")).map(|summary| summary.count),
        Some(5)
    );
    assert_eq!(feed.series(&id("temp7")).len(), 5);
}

#[test]
fn a_sensor_pinned_after_the_ring_filled_has_five_minutes_at_once() {
    let mut feed = SensorFeed::new();
    let sensors = machine(Some(30_000), 9000);
    for second in 0..400 {
        feed.push(&sample(second, &sensors));
    }
    let series = feed.series(&id("in1"));
    assert_eq!(series.len(), RING);
    assert!(series.iter().all(|value| *value == Some(12_000)));
}

#[test]
fn spans_of_ten_seconds_keep_the_lowest_average_and_highest_for_an_hour() {
    let mut feed = SensorFeed::new();
    // 25 seconds: two closed spans and one being filled; the water gone in the second.
    for second in 0..25 {
        let water = (!(10..20).contains(&second))
            .then_some(30_000 + i64::try_from(second).unwrap_or_default() * 100);
        feed.push(&sample(second, &machine(water, 9000)));
    }
    assert_eq!(feed.recorded(), Duration::from_secs(25));
    let spans = feed.spans(&id("temp7"));
    assert_eq!(
        spans,
        [
            Some(Span {
                low: 30_000,
                average: 30_450,
                high: 30_900,
            }),
            None,
            Some(Span {
                low: 32_000,
                average: 32_200,
                high: 32_400,
            }),
        ]
    );
    // The derived power keeps its own spans from the moment its pair is set up.
    feed.set_pair(Some(&pair("in1")));
    for second in 25..30 {
        feed.push(&sample(second, &machine(Some(30_000), 9000)));
    }
    assert_eq!(
        feed.spans(&id("temp7")).len(),
        3,
        "the third span is closed"
    );
    assert_eq!(
        feed.spans(&derived::sensor_id()),
        [Some(Span::of(108_000_000))]
    );
    // An hour at most.
    let sensors = machine(Some(30_000), 9000);
    for second in 30..4000 {
        feed.push(&sample(second, &sensors));
    }
    assert_eq!(feed.spans(&id("in1")).len(), 360);
}
