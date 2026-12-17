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

//! The Derived Power dialog on the demo's machine A, the one that offers it.

use machine::derived::Offer;

use super::*;
use crate::demo::Machine;

/// A's candidates.
fn candidates() -> (Sensors, Vec<SensorId>, Vec<SensorId>) {
    let snapshot = Machine::Desktop.snapshot();
    let Offer::Available { currents, voltages } =
        derived::offer(&snapshot.sensors, &snapshot.power)
    else {
        panic!("A offers derived power");
    };
    (snapshot.sensors, currents, voltages)
}

#[test]
fn the_items_name_each_input_with_its_value() {
    // ui.md 2930 to 2937: on A one current and 14 voltages, in0 to in13 in the device's order,
    // two of them "CPU Core Voltage" told apart by their input names.
    let (sensors, currents, voltages) = candidates();
    let settings = SensorSettings::default();
    assert_eq!((currents.len(), voltages.len()), (1, 14));
    let current = item(&sensors, Some(&sensors), &settings, &currents[0]);
    assert!(
        current.starts_with("CPU VRM Output Current (curr1) · ") && current.ends_with(" A"),
        "{current}"
    );
    let items: Vec<String> = voltages
        .iter()
        .map(|id| item(&sensors, Some(&sensors), &settings, id))
        .collect();
    assert!(
        items[0].starts_with("CPU Core Voltage (in0) · "),
        "{items:?}"
    );
    assert!(items[0].ends_with(" V"), "{items:?}");
    assert!(
        items[11].starts_with("CPU Core Voltage (in11) · "),
        "{items:?}"
    );
    // Without a value, the phrase that says so (rule 41).
    assert_eq!(
        item(&sensors, None, &settings, &voltages[0]),
        "CPU Core Voltage (in0) · No value right now"
    );
}

#[test]
fn a_saved_input_is_preselected_while_it_is_a_candidate() {
    let (_, currents, voltages) = candidates();
    assert_eq!(preselected(None, &voltages), 0);
    assert_eq!(preselected(Some(&voltages[11]), &voltages), 11);
    // A saved input that no longer exists: the first candidate of its kind.
    assert_eq!(preselected(Some(&currents[0]), &voltages), 0);
}

#[test]
fn derived_power_now_is_the_product_or_a_dash() {
    let (sensors, currents, voltages) = candidates();
    let pair = Pair {
        current: currents[0].clone(),
        voltage: voltages[0].clone(),
    };
    let now = now(Some(&sensors), &pair);
    let (power, product) = now.split_once("  =  ").expect("the equals sign, spaced");
    assert!(power.ends_with(" W"), "{now}");
    assert!(
        product.contains(" A × ") && product.ends_with(" V"),
        "{now}"
    );
    assert_eq!(super::now(None, &pair), "No value right now");
    let missing = Pair {
        current: currents[0].clone(),
        voltage: SensorId {
            driver: "nct6775".to_owned(),
            device: "gone".to_owned(),
            channel: "in0".to_owned(),
        },
    };
    assert_eq!(super::now(Some(&sensors), &missing), "No value right now");
}
