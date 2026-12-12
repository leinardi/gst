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

use super::*;
use crate::demo::Machine;

fn kind(machine: Machine) -> StopForm {
    stop_form(&machine.snapshot().sensors)
}

#[test]
fn the_stop_follows_the_machine() {
    assert_eq!(kind(Machine::HybridLaptop), StopForm::Reported(100_000));
    assert_eq!(kind(Machine::OlderLaptop), StopForm::Reported(100_000));
    assert_eq!(kind(Machine::Desktop), StopForm::Sensor);
    assert_eq!(kind(Machine::Workstation), StopForm::Sensor);
    assert_eq!(kind(Machine::Virtual), StopForm::NoSensor);
}

#[test]
fn a_reported_limit_is_on_by_default_and_has_no_spin_row() {
    let view = stop_view(
        StopForm::Reported(100_000),
        TemperatureStop::Machine,
        None,
        TemperatureUnit::Celsius,
    );
    assert_eq!(view.title, "Stop at the Processor’s Limit");
    assert_eq!(view.subtitle, "This processor reports a limit of 100.0 °C.");
    assert!(view.active && view.sensitive);
    assert_eq!(view.spin, None);
    let fahrenheit = stop_view(
        StopForm::Reported(100_000),
        TemperatureStop::Off,
        None,
        TemperatureUnit::Fahrenheit,
    );
    assert_eq!(
        fahrenheit.subtitle,
        "This processor reports a limit of 212.0 °F."
    );
    assert!(!fahrenheit.active);
}

#[test]
fn without_a_reported_limit_the_spin_row_shows_95_in_the_unit() {
    let view = stop_view(
        StopForm::Sensor,
        TemperatureStop::Machine,
        None,
        TemperatureUnit::Celsius,
    );
    assert_eq!(view.title, "Stop Above a Temperature");
    assert_eq!(
        view.subtitle,
        "This processor reports no limit. Without a value, only its own protection applies."
    );
    assert!(!view.active);
    assert_eq!(
        view.spin,
        Some(SpinView {
            title: "Stop At, °C".to_owned(),
            lower: 50.0,
            upper: 110.0,
            value: 95.0,
        })
    );
    let fahrenheit = stop_view(
        StopForm::Sensor,
        TemperatureStop::On,
        Some(90.0),
        TemperatureUnit::Fahrenheit,
    );
    assert!(fahrenheit.active);
    assert_eq!(
        fahrenheit.spin,
        Some(SpinView {
            title: "Stop At, °F".to_owned(),
            lower: 122.0,
            upper: 230.0,
            value: 194.0,
        })
    );
}

#[test]
fn a_value_entered_is_stored_in_celsius() {
    assert!((limit_of(203.0, TemperatureUnit::Fahrenheit) - 95.0).abs() < 1e-9);
    assert!((limit_of(85.0, TemperatureUnit::Celsius) - 85.0).abs() < 1e-9);
    assert!((limit_of(500.0, TemperatureUnit::Fahrenheit) - 110.0).abs() < 1e-9);
    // A stored limit shows the whole degree it came from.
    let stored = limit_of(200.0, TemperatureUnit::Fahrenheit);
    assert!((TemperatureUnit::Fahrenheit.convert(stored).round() - 200.0).abs() < 1e-9);
}

#[test]
fn no_sensor_leaves_the_switch_off_and_insensitive() {
    let view = stop_view(
        StopForm::NoSensor,
        TemperatureStop::On,
        Some(90.0),
        TemperatureUnit::Celsius,
    );
    assert_eq!(view.subtitle, "This machine has no temperature sensor.");
    assert!(!view.active && !view.sensitive);
    assert_eq!(view.spin, None);
}

fn derived_of(machine: Machine, settings: &SensorSettings) -> DerivedView {
    let snapshot = machine.snapshot();
    derived_view(&snapshot.sensors, &snapshot.power, settings)
}

#[test]
fn the_derived_power_row_says_why_on_every_machine() {
    let none = SensorSettings::default();
    assert_eq!(
        derived_of(Machine::Desktop, &none),
        DerivedView {
            subtitle: "Off. Choose a current and a voltage sensor to show their product as power."
                .to_owned(),
            button: Some(DerivedButton::SetUp),
        }
    );
    for machine in [Machine::HybridLaptop, Machine::OlderLaptop] {
        let view = derived_of(machine, &none);
        assert!(
            view.subtitle.starts_with(
                "Not available. The only current and voltage sensors are the battery’s"
            ),
            "{machine:?}: {}",
            view.subtitle
        );
        assert_eq!(view.button, None);
    }
    assert_eq!(
        derived_of(Machine::Workstation, &none).subtitle,
        "Not available. This machine measures power: Processors."
    );
    assert_eq!(
        derived_of(Machine::Virtual, &none),
        DerivedView {
            subtitle: "Not available. This machine has no current or voltage sensor.".to_owned(),
            button: None,
        }
    );
}

#[test]
fn a_derived_pair_names_its_inputs_and_offers_change() {
    let snapshot = Machine::Desktop.snapshot();
    let Offer::Available { currents, voltages } =
        derived::offer(&snapshot.sensors, &snapshot.power)
    else {
        panic!("A offers derived power");
    };
    let mut settings = SensorSettings::default();
    settings.set_derived(derived::Pair {
        current: currents[0].clone(),
        voltage: voltages[0].clone(),
    });
    let view = derived_view(&snapshot.sensors, &snapshot.power, &settings);
    assert!(view.subtitle.starts_with("On: "), "{}", view.subtitle);
    assert!(view.subtitle.contains(" × "), "{}", view.subtitle);
    assert_eq!(view.button, Some(DerivedButton::Change));
}
