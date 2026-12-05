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

//! The cooling result: the limit of each machine of spike 3 classified from its recorded series,
//! the settling rule on full-length Cooling recordings taken through the harness, and a recording
//! cut before it settles.

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use engine::cooling::{
    self, Analysis, Classification, CoolingResult, Facts, Limit, Point, Settle, Settled, Settling,
};
use engine::supervisor::{EventKind, RunEvent, StopReason};
use engine::test::SettleSensor;
use machine::clock::{ClockSource, Clocks, CpuClock, Frequency};
use machine::sampler::Sample;
use machine::sensors::{Channel, ChannelKind, SensorDevice, SensorId, Sensors};
use machine::{Reading, Reason};

/// Unwrapping in the helpers as in the tests: a failure is the test's failure.
trait Must<T> {
    fn must(self) -> T;
}

impl<T, E: std::fmt::Debug> Must<T> for Result<T, E> {
    fn must(self) -> T {
        self.unwrap_or_else(|error| panic!("{error:?}"))
    }
}

impl<T> Must<T> for Option<T> {
    fn must(self) -> T {
        self.unwrap_or_else(|| panic!("nothing there"))
    }
}

fn testdata(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/testdata")
        .join(path)
}

/// Each trial of `load` in a series of spike 3: the points of its load phase.
fn trials(file: &str, load: &str) -> Vec<Vec<Point>> {
    let text = fs::read_to_string(testdata(&format!("series/{file}"))).must();
    let mut lines = text.lines();
    let header: Vec<&str> = lines.next().must().split('\t').collect();
    let column = |name: &str| header.iter().position(|column| *column == name).must();
    let (load_column, phase, second, tctl, mhz) = (
        column("load"),
        column("phase"),
        column("second"),
        column("tctl"),
        column("mhz"),
    );
    let mut trials: Vec<Vec<Point>> = Vec::new();
    let mut last = u64::MAX;
    for line in lines {
        let fields: Vec<&str> = line.split('\t').collect();
        if fields[load_column] != load || fields[phase] != "load" {
            last = u64::MAX;
            continue;
        }
        let at: u64 = fields[second].parse().must();
        if last == u64::MAX || at < last {
            trials.push(Vec::new());
        }
        last = at;
        trials.last_mut().must().push(Point {
            at: Duration::from_secs(at),
            temperature: thousandths(fields[tctl]),
            clock_khz: thousandths(fields[mhz]).and_then(|khz| u64::try_from(khz).ok()),
        });
    }
    assert!(!trials.is_empty(), "no trial of {load} in {file}");
    trials
}

/// A decimal field of a series, `84.125`, in thousandths: millidegrees from degrees, kHz from MHz.
fn thousandths(field: &str) -> Option<i64> {
    let (whole, fraction) = field.split_once('.').unwrap_or((field, ""));
    let fraction = format!("{fraction:0<3}");
    Some(whole.parse::<i64>().ok()? * 1000 + fraction.get(..3)?.parse::<i64>().ok()?)
}

fn classified(file: &str, load: &str, facts: Facts) -> Vec<Classification> {
    trials(file, load)
        .iter()
        .map(|points| cooling::classify(points, &facts))
        .collect()
}

/// The highest clocks of the capture snapshots of spike 3, as the mean over the logical CPUs.
const DESKTOP_MAX: u64 = 5_086_181;
/// 8 E-core CPUs at 3.7 GHz, 8 P-core CPUs at 4.8 GHz, 4 at 5.0 GHz.
const LAPTOP_13700H_MAX: u64 = (8 * 3_700_000 + 8 * 4_800_000 + 4 * 5_000_000) / 20;
const LAPTOP_6600U_MAX: u64 = 3_400_000;
const NAS_5655G_MAX: u64 = 4_464_000;
const NAS_E2124G_MAX: u64 = 4_500_000;
/// The `crit` of `coretemp` on the Intel machines; `k10temp` reports none.
const INTEL_LIMIT: i64 = 100_000;

#[test]
fn the_desktop_is_limited_by_temperature_inferred_from_behaviour_alone() {
    let facts = Facts {
        max_khz: Some(DESKTOP_MAX),
        temperature_limit: None,
        throttled: false,
    };
    // The loads of Cooling (Mlucas, Small and Medium) and mprime's.
    for load in [
        "mlucas-avx2-small",
        "mlucas-sse2-small",
        "mlucas-avx2-medium",
        "mprime-avx2-small",
        "mprime-sse-small",
    ] {
        for result in classified("desktop-5950x.tsv", load, facts) {
            assert_eq!(
                (result.limit, result.inferred),
                (Limit::Temperature, true),
                "{load}: {result:?}"
            );
            // The clock fell from its highest while the temperature held.
            let (highest, _) = result.highest.must();
            assert!(result.clock_khz.must() < highest, "{load}: {result:?}");
        }
    }
}

#[test]
fn the_laptops_are_limited_by_power() {
    for (file, loads, max) in [
        (
            "laptop-13700h.tsv",
            &[
                "mlucas-avx2-small",
                "mlucas-sse2-small",
                "mprime-avx2-small",
            ][..],
            LAPTOP_13700H_MAX,
        ),
        (
            "laptop-6600u.tsv",
            &[
                "mlucas-avx2-small",
                "mlucas-sse2-small",
                "mprime-avx2-small",
            ][..],
            LAPTOP_6600U_MAX,
        ),
    ] {
        let facts = Facts {
            max_khz: Some(max),
            temperature_limit: Some(INTEL_LIMIT),
            throttled: false,
        };
        for load in loads {
            for result in classified(file, load, facts) {
                assert_eq!(
                    (result.limit, result.inferred),
                    (Limit::Power, false),
                    "{file} {load}: {result:?}"
                );
            }
        }
    }
}

#[test]
fn the_servers_are_limited_by_clock() {
    for (file, max, limit) in [
        ("nas-5655g.tsv", NAS_5655G_MAX, None),
        ("nas-e2124g.tsv", NAS_E2124G_MAX, Some(INTEL_LIMIT)),
    ] {
        let facts = Facts {
            max_khz: Some(max),
            temperature_limit: limit,
            throttled: false,
        };
        for result in classified(file, "spin", facts) {
            assert_eq!(result.limit, Limit::Clock, "{file}: {result:?}");
        }
    }
}

#[test]
fn a_reported_limit_or_the_throttle_counters_say_temperature_reported() {
    let points: Vec<Point> = (0..120)
        .map(|second| Point {
            at: Duration::from_secs(second),
            temperature: Some(96_000),
            clock_khz: Some(2_000_000),
        })
        .collect();
    let at_limit = Facts {
        max_khz: Some(4_000_000),
        temperature_limit: Some(100_000),
        throttled: false,
    };
    let result = cooling::classify(&points, &at_limit);
    assert_eq!((result.limit, result.inferred), (Limit::Temperature, false));
    // The same series far below a higher limit is power, but the counters decide.
    let far = Facts {
        temperature_limit: Some(110_000),
        ..at_limit
    };
    assert_eq!(cooling::classify(&points, &far).limit, Limit::Power);
    let throttled = Facts {
        throttled: true,
        ..far
    };
    let result = cooling::classify(&points, &throttled);
    assert_eq!((result.limit, result.inferred), (Limit::Temperature, false));
}

fn none<T>() -> Reading<T> {
    Reading::NoValue(Reason::NotSampled)
}

fn processor_id() -> SensorId {
    SensorId {
        driver: "k10temp".to_owned(),
        device: "pci0000:00/0000:00:18.3".to_owned(),
        channel: "temp1".to_owned(),
    }
}

/// A sample of two CPUs whose highest clock is 5 GHz, at `khz`, with the processor at
/// `millidegrees`.
fn sample(tick: u64, millidegrees: i64, khz: u64) -> Sample {
    let id = processor_id();
    let cpu = |id| CpuClock {
        id,
        current: Reading::Value(Frequency {
            khz,
            source: ClockSource::KernelAverage,
        }),
        driver: none(),
        governor: none(),
        min_khz: none(),
        max_khz: Reading::Value(5_000_000),
        base_khz: none(),
    };
    Sample {
        tick,
        at: Duration::from_secs(tick),
        clocks: Reading::Value(Clocks {
            cpus: Reading::Value(vec![cpu(0), cpu(1)]),
        }),
        load: none(),
        sensors: Reading::Value(Sensors {
            devices: Reading::Value(vec![SensorDevice {
                hwmon: "hwmon2".to_owned(),
                driver: Reading::Value(id.driver.clone()),
                device: Reading::Value(id.device.clone()),
                channels: Reading::Value(vec![Channel {
                    id: Some(id),
                    kind: ChannelKind::Temperature,
                    index: 1,
                    label: Reading::Value("Tctl".to_owned()),
                    value: Reading::Value(millidegrees),
                    limits: Vec::new(),
                }]),
            }]),
        }),
        counters: none(),
        pressure: none(),
        power: none(),
    }
}

/// A run that starts 10 s into its clock: 20 s at 4.0 GHz rising from 70 to 90 °C, then
/// 3.6 GHz held at 90 °C for the rest of `seconds`, with `extra` events before the end.
fn events(seconds: u64, extra: Vec<EventKind>) -> Vec<RunEvent> {
    let event = |at: u64, kind| RunEvent {
        generation: 1,
        at: Duration::from_secs(at),
        kind,
    };
    let mut events = vec![event(10, EventKind::Started)];
    for second in 0..seconds {
        let (millidegrees, khz) = if second < 20 {
            (70_000 + i64::try_from(second).must() * 1_000, 4_000_000)
        } else {
            (90_000, 3_600_000)
        };
        events.push(event(
            10 + second,
            EventKind::Sample(Box::new(sample(10 + second, millidegrees, khz))),
        ));
    }
    let end = 10 + seconds;
    events.extend(extra.into_iter().map(|kind| event(end, kind)));
    events.push(event(end, EventKind::Finished));
    events
}

fn analysed(events: &[RunEvent]) -> Option<CoolingResult> {
    let mut analysis = Analysis::new(vec![processor_id()], None, Duration::from_secs(600));
    for event in events {
        analysis.observe(event);
    }
    analysis.result()
}

#[test]
fn the_analysis_of_a_run_gives_its_limit_and_how_it_settled() {
    let settled = Settled {
        sensor: processor_id(),
        after: Duration::from_secs(150),
    };
    let result = analysed(&events(300, vec![EventKind::Settled(settled.clone())])).must();
    assert_eq!(result.settle, Settle::Settled(settled));
    let classification = result.classification;
    assert_eq!(
        (classification.limit, classification.inferred),
        (Limit::Temperature, true)
    );
    assert_eq!(classification.temperature, Some(90_000));
    assert_eq!(classification.clock_khz, Some(3_600_000));
    // The highest clock, from the start of the run.
    assert_eq!(classification.highest, Some((4_000_000, Duration::ZERO)));
}

#[test]
fn a_run_cut_at_its_maximum_did_not_settle_and_a_stopped_run_has_no_result() {
    let result = analysed(&events(300, Vec::new())).must();
    assert_eq!(result.settle, Settle::NotWithin(Duration::from_secs(600)));
    assert_eq!(result.classification.limit, Limit::Temperature);
    assert_eq!(
        analysed(&events(300, vec![EventKind::Stopping(StopReason::User)])),
        None
    );
    // The throttle counters rose in the last half: reported, not inferred.
    let throttled = analysed(&events(
        300,
        vec![EventKind::Throttled {
            duration: Duration::from_secs(3),
        }],
    ))
    .must();
    assert_eq!(
        (
            throttled.classification.limit,
            throttled.classification.inferred
        ),
        (Limit::Temperature, false)
    );
}

/// A Cooling recording taken with the harness: `samples.csv` of its record, each line as the time
/// into the run, the mean clock and the sensors of a sample.
struct Recording {
    lines: Vec<(Duration, Option<u64>, Sensors)>,
}

impl Recording {
    fn load(file: &str) -> Self {
        let text = fs::read_to_string(testdata(&format!("cooling/{file}"))).must();
        let mut lines = text.lines();
        // `driver/device/channel`, a second channel of one identity with `#2` on.
        let columns: Vec<(SensorId, ChannelKind)> = lines
            .next()
            .must()
            .split(',')
            .skip(2)
            .map(|name| {
                let name = name.split_once('#').map_or(name, |(name, _)| name);
                let (driver, rest) = name.split_once('/').must();
                let (device, channel) = rest.rsplit_once('/').must();
                let kind = if channel.starts_with("power") {
                    ChannelKind::Power
                } else {
                    ChannelKind::Temperature
                };
                let id = SensorId {
                    driver: driver.to_owned(),
                    device: device.to_owned(),
                    channel: channel.to_owned(),
                };
                (id, kind)
            })
            .collect();
        let lines = lines
            .map(|line| {
                let fields: Vec<&str> = line.split(',').collect();
                let channels = columns
                    .iter()
                    .zip(&fields[2..])
                    .map(|((id, kind), value)| Channel {
                        id: Some(id.clone()),
                        kind: *kind,
                        index: 1,
                        label: none(),
                        value: value.parse().map_or_else(|_| none(), Reading::Value),
                        limits: Vec::new(),
                    })
                    .collect();
                let sensors = Sensors {
                    devices: Reading::Value(vec![SensorDevice {
                        hwmon: "hwmon0".to_owned(),
                        driver: none(),
                        device: none(),
                        channels: Reading::Value(channels),
                    }]),
                };
                (
                    Duration::from_secs(fields[0].parse().must()),
                    fields[1].parse().ok(),
                    sensors,
                )
            })
            .collect();
        Self { lines }
    }

    /// When the temperatures settle on `sensor`, within the first `until` of the recording.
    fn settle(&self, sensor: SettleSensor, until: Duration) -> Option<Settled> {
        let mut settling = Settling::new(sensor, Duration::ZERO);
        self.lines
            .iter()
            .take_while(|(at, _, _)| *at <= until)
            .find_map(|(at, _, sensors)| settling.observe(*at, sensors))
    }

    /// The points of `package`, the processor's temperature.
    fn points(&self, package: &SensorId) -> Vec<Point> {
        self.lines
            .iter()
            .map(|(at, clock_khz, sensors)| Point {
                at: *at,
                temperature: sensors.by_id().get(package).and_then(|channels| {
                    channels
                        .first()
                        .and_then(|channel| channel.value.value().copied())
                }),
                clock_khz: *clock_khz,
            })
            .collect()
    }
}

fn sensor(driver: &str, device: &str, channel: &str) -> SensorId {
    SensorId {
        driver: driver.to_owned(),
        device: device.to_owned(),
        channel: channel.to_owned(),
    }
}

const FOREVER: Duration = Duration::MAX;

#[test]
fn the_laptop_settles_when_its_slowest_sensor_does_and_is_limited_by_power() {
    let recording = Recording::load("laptop-13700h.csv");
    // Read off the curves: the NVMe drive's composite temperature reaches its last value,
    // 27.9 °C, at minute 14 and holds it; every other sensor is flat by then but for the drive's
    // third sensor, rising 0.06 °C a minute.
    let settled = recording.settle(SettleSensor::Automatic, FOREVER).must();
    let nvme = sensor(
        "nvme",
        "/sys/devices/pci0000:00/0000:00:06.2/0000:02:00.0/nvme/nvme0",
        "temp1",
    );
    assert_eq!(settled.sensor, nvme);
    assert!(
        (Duration::from_mins(14)..=Duration::from_mins(16)).contains(&settled.after),
        "{settled:?}"
    );
    // The package alone flattens within minutes: at 71 to 72 °C from minute 4, read a window
    // late at most.
    let package = sensor("coretemp", "/sys/devices/platform/coretemp.0", "temp1");
    let alone = recording
        .settle(SettleSensor::Sensor(package.clone()), FOREVER)
        .must();
    assert!(
        (Duration::from_mins(4)..=Duration::from_mins(9)).contains(&alone.after),
        "{alone:?}"
    );
    // Cut at 15 minutes, before the slowest sensor is seen to settle: the maximum comes first.
    assert_eq!(
        recording.settle(SettleSensor::Automatic, Duration::from_mins(15)),
        None
    );
    let facts = Facts {
        max_khz: Some(LAPTOP_13700H_MAX),
        temperature_limit: Some(INTEL_LIMIT),
        throttled: false,
    };
    let result = cooling::classify(&recording.points(&package), &facts);
    assert_eq!(
        (result.limit, result.inferred),
        (Limit::Power, false),
        "{result:?}"
    );
}

#[test]
fn the_desktop_settles_on_its_water_loop_and_is_limited_by_temperature_inferred() {
    let recording = Recording::load("desktop-5950x.csv");
    // Read off the curves: the water flat at 35 to 36 °C from minute 24, the regulator at 85 °C
    // from minute 32, the memory modules still rising, by 0.08 °C a minute at the end, and the
    // NVMe drive stepping up a whole degree every nine minutes or so, the last time at minute 38.
    let settled = recording.settle(SettleSensor::Automatic, FOREVER).must();
    assert_eq!(
        settled.sensor,
        sensor(
            "nvme",
            "/sys/devices/pci0000:00/0000:00:01.1/0000:01:00.0/nvme/nvme0",
            "temp1",
        )
    );
    assert!(
        (Duration::from_mins(36)..=Duration::from_mins(42)).contains(&settled.after),
        "{settled:?}"
    );
    // Cut at 40 minutes it reaches its maximum unsettled.
    assert_eq!(
        recording.settle(SettleSensor::Automatic, Duration::from_mins(40)),
        None
    );
    let tctl = sensor("k10temp", "/sys/devices/pci0000:00/0000:00:18.3", "temp1");
    let facts = Facts {
        max_khz: Some(DESKTOP_MAX),
        temperature_limit: None,
        throttled: false,
    };
    let result = cooling::classify(&recording.points(&tctl), &facts);
    assert_eq!(
        (result.limit, result.inferred),
        (Limit::Temperature, true),
        "{result:?}"
    );
}

#[test]
fn an_early_throttle_episode_does_not_decide_the_limit() {
    // An episode in the first turbo seconds, ended 5 s in.
    let mut early = events(300, Vec::new());
    early.insert(
        6,
        RunEvent {
            generation: 1,
            at: Duration::from_secs(15),
            kind: EventKind::Throttled {
                duration: Duration::from_secs(3),
            },
        },
    );
    let result = analysed(&early).must();
    assert_eq!(
        (result.classification.limit, result.classification.inferred),
        (Limit::Temperature, true)
    );
}

#[test]
fn a_base_clock_reported_as_the_highest_does_not_hide_a_temperature_limit() {
    // acpi-cpufreq reports the highest P-state, the 5950X's 3.4 GHz base, as `cpuinfo_max_freq`.
    let facts = Facts {
        max_khz: Some(3_400_000),
        temperature_limit: None,
        throttled: false,
    };
    for result in classified("desktop-5950x.tsv", "mlucas-avx2-small", facts) {
        assert_eq!(
            (result.limit, result.inferred),
            (Limit::Temperature, true),
            "{result:?}"
        );
    }
    let recording = Recording::load("desktop-5950x.csv");
    let tctl = sensor("k10temp", "/sys/devices/pci0000:00/0000:00:18.3", "temp1");
    let result = cooling::classify(&recording.points(&tctl), &facts);
    assert_eq!(
        (result.limit, result.inferred),
        (Limit::Temperature, true),
        "{result:?}"
    );
    // A server below the floor still runs at its highest clock seen.
    for result in classified(
        "nas-5655g.tsv",
        "spin",
        Facts {
            max_khz: Some(3_900_000),
            ..facts
        },
    ) {
        assert_eq!(result.limit, Limit::Clock, "{result:?}");
    }
}
