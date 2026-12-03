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

//! Sensors of hand-built trees: identities that survive renumbered `hwmonN` directories,
//! implausible limits kept as discarded, power only from sensors.

// The whole crate is test code: its helpers may unwrap, as the tests do.
#![cfg(test)]

use std::{collections::BTreeMap, path::Path, path::PathBuf};

use machine::{
    Failure, Reading, Reason, Root,
    sensors::{ChannelKind, Discard, LimitKind, SensorDevice, SensorId, Sensors},
    test_util::Tree,
};

fn base(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/trees")
        .join(name)
}

fn devices(sensors: &Sensors) -> &[SensorDevice] {
    match &sensors.devices {
        Reading::Value(devices) => devices,
        Reading::NoValue(reason) => panic!("no devices: {reason}"),
    }
}

fn device<'sensors>(sensors: &'sensors Sensors, driver: &str) -> &'sensors SensorDevice {
    devices(sensors)
        .iter()
        .find(|device| device.driver == Reading::Value(driver.to_owned()))
        .unwrap_or_else(|| panic!("no {driver}"))
}

/// Two devices whose `hwmonN` numbers are `first` and `second`.
fn numbered(first: u32, second: u32) -> Tree {
    let tree = Tree::new();
    for (number, device, driver, value) in [
        (
            first,
            "/sys/devices/pci0000:00/0000:00:18.3",
            "k10temp",
            "45000",
        ),
        (
            second,
            "/sys/devices/pci0000:00/0000:00:01.1/0000:01:00.0/nvme/nvme0",
            "nvme",
            "38000",
        ),
    ] {
        let dir = format!("{device}/hwmon/hwmon{number}");
        tree.file(&format!("{dir}/name"), format!("{driver}\n"))
            .file(&format!("{dir}/temp1_input"), format!("{value}\n"))
            .link(&format!("{dir}/device"), "../..")
            .link(
                &format!("/sys/class/hwmon/hwmon{number}"),
                &format!("../..{}", &dir[4..]),
            );
    }
    tree
}

#[test]
fn the_identity_survives_renumbered_hwmon_directories() {
    let before = Sensors::read(&Root::live(numbered(0, 1).path()));
    let after = Sensors::read(&Root::live(numbered(7, 2).path()));
    let values = |sensors: &Sensors| -> BTreeMap<SensorId, Vec<Reading<i64>>> {
        sensors
            .by_id()
            .into_iter()
            .map(|(id, channels)| {
                (
                    id.clone(),
                    channels.iter().map(|channel| channel.value).collect(),
                )
            })
            .collect()
    };
    assert_eq!(values(&before), values(&after));
    let ids: Vec<String> = values(&before)
        .keys()
        .map(|id| format!("{} {} {}", id.driver, id.device, id.channel))
        .collect();
    assert_eq!(
        ids,
        [
            "k10temp /sys/devices/pci0000:00/0000:00:18.3 temp1",
            "nvme /sys/devices/pci0000:00/0000:00:01.1/0000:01:00.0/nvme/nvme0 temp1",
        ]
    );
    let hwmons: Vec<&str> = devices(&after)
        .iter()
        .map(|device| device.hwmon.as_str())
        .collect();
    assert_eq!(hwmons, ["hwmon2", "hwmon7"], "by number, not by name");
}

#[test]
fn an_implausible_limit_is_kept_as_discarded() {
    let sensors = Sensors::read(&Root::live(base("amd-two-ccx")));
    let board = device(&sensors, "asus_wmi_sensors");
    let motherboard = channels(board)
        .iter()
        .find(|channel| channel.label == Reading::Value("Motherboard Temperature".to_owned()))
        .unwrap();
    assert_eq!(motherboard.limits.len(), 1);
    assert_eq!(motherboard.limits[0].kind, LimitKind::Max);
    assert_eq!(motherboard.limits[0].value, Reading::Value(255_000));
    assert_eq!(motherboard.limits[0].discarded, Some(Discard::Implausible));

    let nvme = &channels(device(&sensors, "nvme"))[0];
    let limits: Vec<(LimitKind, Reading<i64>, Option<Discard>)> = nvme
        .limits
        .iter()
        .map(|limit| (limit.kind, limit.value, limit.discarded))
        .collect();
    assert_eq!(
        limits,
        [
            (
                LimitKind::Min,
                Reading::Value(-273_150),
                Some(Discard::Implausible)
            ),
            (LimitKind::Max, Reading::Value(84_850), None),
            (LimitKind::Critical, Reading::Value(84_850), None),
        ]
    );
}

#[test]
fn the_desktop_sensors() {
    let sensors = Sensors::read(&Root::live(base("amd-two-ccx")));
    let k10temp = device(&sensors, "k10temp");
    assert_eq!(
        k10temp.device,
        Reading::Value("/sys/devices/pci0000:00/0000:00:18.3".to_owned())
    );
    let labels: Vec<Reading<String>> = channels(k10temp)
        .iter()
        .map(|channel| channel.label.clone())
        .collect();
    assert_eq!(
        labels,
        ["Tctl", "Tccd1", "Tccd2"].map(|label| Reading::Value(label.to_owned()))
    );
    let board = device(&sensors, "asus_wmi_sensors");
    assert_eq!(
        board.device,
        Reading::Value("/sys/devices/platform/PNP0C14:00/wmi_bus/wmi_bus-PNP0C14:00/466747A0-70EC-11DE-8A39-0800200C9A66".to_owned())
    );
    let kinds: Vec<ChannelKind> = channels(board).iter().map(|channel| channel.kind).collect();
    assert_eq!(
        kinds,
        [
            ChannelKind::Temperature,
            ChannelKind::Temperature,
            ChannelKind::Fan,
            ChannelKind::Fan,
            ChannelKind::Voltage,
            ChannelKind::Voltage,
            ChannelKind::Current
        ]
    );
    assert!(
        !devices(&sensors)
            .iter()
            .flat_map(channels)
            .any(|channel| channel.kind == ChannelKind::Power),
        "no power sensor on the desktop"
    );
    assert_eq!(
        channels(device(&sensors, "jc42"))[0].label,
        Reading::NoValue(Reason::NoSuchFile)
    );
}

#[test]
fn a_sensor_without_a_value_now() {
    let failures = BTreeMap::from([(
        "/sys/devices/pci0000:00/0000:00:02.1/0000:05:00.0/hwmon/hwmon4/temp1_input".to_owned(),
        Failure::NoValueNow,
    )]);
    let sensors = Sensors::read(&Root::live_with_failures(base("amd-two-ccx"), failures));
    assert_eq!(
        channels(device(&sensors, "iwlwifi_1"))[0].value,
        Reading::NoValue(Reason::NoValueNow)
    );
}

#[test]
fn power_comes_only_from_power_channels() {
    let ryzen = Sensors::read(&Root::live(base("nas-ryzen")));
    let amdgpu = device(&ryzen, "amdgpu");
    let power = channels(amdgpu)
        .iter()
        .find(|channel| channel.kind == ChannelKind::Power)
        .unwrap();
    assert_eq!(power.label, Reading::Value("PPT".to_owned()));
    assert_eq!(
        power.value,
        Reading::Value(11_700_000),
        "power1_average where there is no power1_input"
    );
    let laptop = Sensors::read(&Root::live(base("intel-hybrid")));
    let battery = device(&laptop, "BAT0");
    assert!(
        channels(battery)
            .iter()
            .all(|channel| channel.kind != ChannelKind::Power),
        "no product of current and voltage"
    );
}

#[test]
fn intel_limits_and_a_device_without_a_link() {
    let laptop = Sensors::read(&Root::live(base("intel-hybrid")));
    let coretemp = device(&laptop, "coretemp");
    let package = &channels(coretemp)[0];
    assert_eq!(package.label, Reading::Value("Package id 0".to_owned()));
    assert!(
        package
            .limits
            .iter()
            .all(|limit| limit.discarded.is_none() && limit.value == Reading::Value(100_000))
    );
    let indexes: Vec<u32> = channels(coretemp)
        .iter()
        .map(|channel| channel.index)
        .collect();
    assert_eq!(indexes, [1, 2, 10]);
    let acpitz = device(&laptop, "acpitz");
    assert_eq!(
        acpitz.device,
        Reading::Value("/sys/devices/virtual/thermal/thermal_zone0".to_owned())
    );

    let xeon = Sensors::read(&Root::live(base("nas-xeon")));
    let drive = &channels(device(&xeon, "drivetemp"))[0];
    assert!(
        drive.limits.iter().all(|limit| limit.discarded.is_none()),
        "{:?}",
        drive.limits
    );
    assert_eq!(drive.limits.len(), 4);
}

#[test]
fn an_implausible_value_is_no_value() {
    let tree = Tree::new();
    tree.file(
        "/sys/devices/platform/it87.2608/hwmon/hwmon0/name",
        "it8688\n",
    )
    .file(
        "/sys/devices/platform/it87.2608/hwmon/hwmon0/temp1_input",
        "-128000\n",
    )
    .file(
        "/sys/devices/platform/it87.2608/hwmon/hwmon0/fan1_input",
        "65535\n",
    )
    .link(
        "/sys/class/hwmon/hwmon0",
        "../../devices/platform/it87.2608/hwmon/hwmon0",
    );
    let sensors = Sensors::read(&Root::live(tree.path()));
    let found = channels(&devices(&sensors)[0]);
    assert!(
        found
            .iter()
            .all(|channel| channel.value == Reading::NoValue(Reason::Implausible)),
        "{found:?}"
    );
}

/// The channels of a device that must have them.
fn channels(device: &SensorDevice) -> &[machine::sensors::Channel] {
    match &device.channels {
        Reading::Value(channels) => channels,
        Reading::NoValue(reason) => panic!("no channels: {reason}"),
    }
}

#[test]
fn a_limit_reached_still_counts() {
    let tree = Tree::new();
    let dir = "/sys/devices/pci0000:00/0000:00:01.1/0000:01:00.0/nvme/nvme0/hwmon/hwmon1";
    tree.file(&format!("{dir}/name"), "nvme\n")
        .file(&format!("{dir}/temp1_input"), "85000\n")
        .file(&format!("{dir}/temp1_max"), "84850\n")
        .file(&format!("{dir}/temp1_crit"), "84850\n")
        .file(&format!("{dir}/fan1_input"), "0\n")
        .file(&format!("{dir}/fan1_min"), "300\n")
        .link(
            "/sys/class/hwmon/hwmon1",
            "../../devices/pci0000:00/0000:00:01.1/0000:01:00.0/nvme/nvme0/hwmon/hwmon1",
        );
    let sensors = Sensors::read(&Root::live(tree.path()));
    let limits: Vec<Option<Discard>> = channels(&devices(&sensors)[0])
        .iter()
        .flat_map(|channel| &channel.limits)
        .map(|limit| limit.discarded)
        .collect();
    assert_eq!(
        limits,
        [None, None, None],
        "a value past its limit is the alarm, not a reason to drop the limit"
    );
}

#[test]
fn two_hwmon_devices_of_one_device_are_kept_apart() {
    let tree = Tree::new();
    for number in [3, 4] {
        let dir = format!("/sys/devices/platform/dual.0/hwmon/hwmon{number}");
        tree.file(&format!("{dir}/name"), "dual\n")
            .file(&format!("{dir}/temp1_input"), format!("{number}0000\n"))
            .link(&format!("{dir}/device"), "../..")
            .link(
                &format!("/sys/class/hwmon/hwmon{number}"),
                &format!("../..{}", &dir[4..]),
            );
    }
    let sensors = Sensors::read(&Root::live(tree.path()));
    let by_id = sensors.by_id();
    assert_eq!(by_id.len(), 1);
    let values: Vec<Reading<i64>> = by_id
        .values()
        .flatten()
        .map(|channel| channel.value)
        .collect();
    assert_eq!(values, [Reading::Value(30_000), Reading::Value(40_000)]);
}

#[test]
fn a_negative_shunt_voltage_is_a_value() {
    let tree = Tree::new();
    tree.file(
        "/sys/devices/platform/ina3221.0/hwmon/hwmon0/name",
        "ina3221\n",
    )
    .file(
        "/sys/devices/platform/ina3221.0/hwmon/hwmon0/in4_input",
        "-12\n",
    )
    .link(
        "/sys/class/hwmon/hwmon0",
        "../../devices/platform/ina3221.0/hwmon/hwmon0",
    );
    let sensors = Sensors::read(&Root::live(tree.path()));
    assert_eq!(
        channels(&devices(&sensors)[0])[0].value,
        Reading::Value(-12)
    );
}
