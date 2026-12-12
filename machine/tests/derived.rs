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

//! Derived power on the recordings of the demo's machines and on hand-built trees: what is
//! offered, the one rule for the processor's power channel, and the product of a pair.

// The whole crate is test code: its helpers may unwrap, as the tests do.
#![cfg(test)]

use std::path::Path;

use machine::{
    Reading, Reason, Root, Snapshot,
    derived::{self, Offer, Pair},
    power::Power,
    recording::Recording,
    sensors::{SensorId, Sensors},
    test_util::Tree,
};

fn replayed(path: &str) -> Snapshot {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/testdata")
        .join(path);
    Snapshot::read(&Recording::load(&dir).unwrap().into_root())
}

fn offer_of(path: &str) -> Offer {
    let snapshot = replayed(path);
    derived::offer(&snapshot.sensors, &snapshot.power)
}

#[test]
fn the_demo_machines_have_the_offers_of_ui_md() {
    let Offer::Available { currents, voltages } = offer_of("captures/desktop-5950x") else {
        panic!("A can set derived power up");
    };
    assert_eq!(
        (currents.len(), voltages.len()),
        (1, 14),
        "A: 1 current, 14 voltages"
    );
    assert_eq!(offer_of("captures/laptop-13700h"), Offer::BatteryOnly, "B");
    assert_eq!(offer_of("captures/laptop-6600u"), Offer::BatteryOnly, "C");
    let workstation = replayed("built/workstation");
    let Offer::Measured(id) = derived::offer(&workstation.sensors, &workstation.power) else {
        panic!("D measures its power");
    };
    let Reading::Value(devices) = &workstation.sensors.devices else {
        panic!("D has sensors");
    };
    let label = devices
        .iter()
        .filter_map(|device| device.channels.value())
        .flatten()
        .find(|channel| channel.id.as_ref() == Some(&id))
        .and_then(|channel| channel.label.value().cloned());
    assert_eq!(label.as_deref(), Some("Processors"), "D");
    assert_eq!(offer_of("built/virtual-machine"), Offer::NoInputs, "E");
}

const BOARD: &str = "/sys/devices/platform/nct6775.656/hwmon/hwmon2";
const GPU: &str = "/sys/devices/pci0000:00/0000:00:03.1/0000:0b:00.0/hwmon/hwmon3";
const BATTERY: &str = "/sys/devices/LNXSYSTM:00/LNXSYBUS:00/PNP0C0A:00/power_supply/BAT0";

fn hwmon(tree: &Tree, dir: &str, number: u32, driver: &str, files: &[(&str, &str)]) {
    tree.file(&format!("{dir}/name"), format!("{driver}\n"));
    for (name, value) in files {
        tree.file(&format!("{dir}/{name}"), format!("{value}\n"));
    }
    tree.link(
        &format!("/sys/class/hwmon/hwmon{number}"),
        &format!("../..{}", &dir[4..]),
    );
}

fn board(tree: &Tree) {
    hwmon(
        tree,
        BOARD,
        2,
        "nct6798",
        &[
            ("curr1_input", "9000"),
            ("in0_input", "1200"),
            ("in1_input", "3300"),
        ],
    );
    tree.link(&format!("{BOARD}/device"), "../..");
}

fn gpu(tree: &Tree) {
    hwmon(tree, GPU, 3, "amdgpu", &[("power1_average", "45000000")]);
    tree.link(&format!("{GPU}/device"), "../..");
}

/// A laptop's battery: a supply of type Battery with its hwmon device below it, as ACPI does.
fn battery(tree: &Tree) {
    tree.file(&format!("{BATTERY}/type"), "Battery\n")
        .file(&format!("{BATTERY}/status"), "Discharging\n")
        .file(&format!("{BATTERY}/capacity"), "71\n")
        .link(
            "/sys/class/power_supply/BAT0",
            "../../devices/LNXSYSTM:00/LNXSYBUS:00/PNP0C0A:00/power_supply/BAT0",
        );
    hwmon(
        tree,
        &format!("{BATTERY}/hwmon4"),
        4,
        "BAT0",
        &[("curr1_input", "2000"), ("in0_input", "11800")],
    );
}

fn read(tree: &Tree) -> (Sensors, Power) {
    let root = Root::live(tree.path());
    (Sensors::read(&root), Power::read(&root))
}

fn board_id(channel: &str) -> SensorId {
    SensorId {
        driver: "nct6798".to_owned(),
        device: "/sys/devices/platform/nct6775.656".to_owned(),
        channel: channel.to_owned(),
    }
}

#[test]
fn a_graphics_card_s_power_alone_leaves_the_setup_offered() {
    let tree = Tree::new();
    board(&tree);
    gpu(&tree);
    let (sensors, power) = read(&tree);
    assert_eq!(derived::eligible_power(&sensors), None);
    assert_eq!(
        derived::offer(&sensors, &power),
        Offer::Available {
            currents: vec![board_id("curr1")],
            voltages: vec![board_id("in0"), board_id("in1")],
        }
    );
}

#[test]
fn a_graphics_card_beside_a_processor_power_sensor_measures_the_processor_s() {
    let tree = Tree::new();
    gpu(&tree);
    let cpu = "/sys/devices/platform/zenpower.0/hwmon/hwmon5";
    hwmon(&tree, cpu, 5, "zenpower", &[("power1_input", "88000000")]);
    tree.link(&format!("{cpu}/device"), "../..");
    let (sensors, power) = read(&tree);
    let Offer::Measured(id) = derived::offer(&sensors, &power) else {
        panic!("measured");
    };
    assert_eq!(id.driver, "zenpower");
}

#[test]
fn the_battery_s_inputs_are_left_out_and_the_board_s_stay() {
    let tree = Tree::new();
    battery(&tree);
    let (sensors, power) = read(&tree);
    assert_eq!(derived::offer(&sensors, &power), Offer::BatteryOnly);
    let supply = power.supplies.value().unwrap().first().unwrap().clone();
    assert_eq!(supply.capacity, Reading::Value(71));
    assert_eq!(supply.path.value().map(String::as_str), Some(BATTERY));

    board(&tree);
    let (sensors, power) = read(&tree);
    assert_eq!(
        derived::offer(&sensors, &power),
        Offer::Available {
            currents: vec![board_id("curr1")],
            voltages: vec![board_id("in0"), board_id("in1")],
        }
    );
}

/// A USB-C charger's supply with its hwmon device below it, as `ucsi_source_psy` registers it.
fn charger(tree: &Tree) {
    let supply = "/sys/devices/platform/USBC000:00/power_supply/ucsi-source-psy-USBC000:001";
    tree.file(&format!("{supply}/type"), "USB\n").link(
        "/sys/class/power_supply/ucsi-source-psy-USBC000:001",
        "../../devices/platform/USBC000:00/power_supply/ucsi-source-psy-USBC000:001",
    );
    hwmon(
        tree,
        &format!("{supply}/hwmon8"),
        8,
        "ucsi_source_psy_USBC000:001",
        &[("curr1_input", "3000"), ("in0_input", "20000")],
    );
}

#[test]
fn a_charger_s_inputs_are_no_candidates() {
    let tree = Tree::new();
    charger(&tree);
    let (sensors, power) = read(&tree);
    assert_eq!(
        derived::offer(&sensors, &power),
        Offer::NoInputs,
        "a desktop without a battery"
    );
    board(&tree);
    let (sensors, power) = read(&tree);
    assert_eq!(
        derived::offer(&sensors, &power),
        Offer::Available {
            currents: vec![board_id("curr1")],
            voltages: vec![board_id("in0"), board_id("in1")],
        }
    );
}

#[test]
fn a_device_s_battery_is_not_the_machine_s() {
    let tree = Tree::new();
    let mouse = "/sys/devices/pci0000:00/0000:00:14.0/usb1/1-2/power_supply/hidpp_battery_0";
    tree.file(&format!("{mouse}/type"), "Battery\n")
        .file(&format!("{mouse}/scope"), "Device\n")
        .link(
            "/sys/class/power_supply/hidpp_battery_0",
            "../../devices/pci0000:00/0000:00:14.0/usb1/1-2/power_supply/hidpp_battery_0",
        );
    let (sensors, power) = read(&tree);
    assert_eq!(derived::offer(&sensors, &power), Offer::NoInputs);
}

/// Two hwmon devices of one driver under one parent: their identities are ambiguous.
fn dual(tree: &Tree, files: &[(&str, &str)]) {
    for number in [6, 7] {
        let dir = format!("/sys/devices/platform/dual.0/hwmon/hwmon{number}");
        hwmon(tree, &dir, number, "dual", files);
        tree.link(&format!("{dir}/device"), "../..");
    }
}

#[test]
fn ambiguous_identities_are_no_candidates_and_no_measured_power() {
    let tree = Tree::new();
    dual(
        &tree,
        &[
            ("curr1_input", "1000"),
            ("in0_input", "1000"),
            ("power1_input", "5000000"),
        ],
    );
    let (sensors, power) = read(&tree);
    assert_eq!(derived::eligible_power(&sensors), None);
    assert_eq!(derived::offer(&sensors, &power), Offer::NoInputs);
}

#[test]
fn the_value_is_the_product_and_none_without_both_inputs() {
    let tree = Tree::new();
    board(&tree);
    let (sensors, _) = read(&tree);
    let pair = Pair {
        current: board_id("curr1"),
        voltage: board_id("in0"),
    };
    // 9 A × 1.2 V = 10.8 W.
    assert_eq!(derived::value(&sensors, &pair), Reading::Value(10_800_000));
    let missing = Pair {
        current: board_id("curr9"),
        voltage: board_id("in0"),
    };
    assert_eq!(
        derived::value(&sensors, &missing),
        Reading::NoValue(Reason::NoSuchFile)
    );

    // A saved input that has become ambiguous gives no value, never one picked by hwmonN.
    let tree = Tree::new();
    dual(&tree, &[("curr1_input", "1000"), ("in0_input", "1000")]);
    let (sensors, _) = read(&tree);
    let id = |channel: &str| SensorId {
        driver: "dual".to_owned(),
        device: "/sys/devices/platform/dual.0".to_owned(),
        channel: channel.to_owned(),
    };
    let pair = Pair {
        current: id("curr1"),
        voltage: id("in0"),
    };
    assert_eq!(
        derived::value(&sensors, &pair),
        Reading::NoValue(Reason::Ambiguous)
    );
}
