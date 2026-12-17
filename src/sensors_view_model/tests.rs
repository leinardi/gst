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

use std::collections::BTreeSet;

use machine::sensors::SensorId;

use super::*;
use crate::demo::{Machine, feed as demo_feed};

/// What a test changes in the view's input.
#[derive(Default)]
struct Options {
    show_hidden: bool,
    open_fans: BTreeSet<String>,
    power_saver: bool,
    on_battery: bool,
    range: PinnedRange,
}

/// The view of a demo machine, its feed filled with the demo's history.
fn view_with(machine: Machine, settings: &SensorSettings, options: &Options) -> SensorsView {
    let snapshot = machine.snapshot();
    let samples = demo_feed::IdleSamples::new(&snapshot);
    let mut feed = SensorFeed::new();
    feed.set_pair(settings.derived());
    demo_feed::fill(&mut feed, &samples);
    let map = MapFrame::new(&snapshot);
    // The demo's supplies, as the window reads them from the review controls.
    let power = crate::machine_source::demo_power(machine, options.on_battery);
    sensors_view(&Input {
        snapshot: &snapshot,
        map: &map,
        feed: &feed,
        settings,
        unit: TemperatureUnit::Celsius,
        range: options.range,
        show_hidden: options.show_hidden,
        open_fans: &options.open_fans,
        power_saver: options.power_saver,
        power: power.as_ref(),
    })
}

fn view_of(machine: Machine) -> SensorsView {
    view_with(machine, &SensorSettings::default(), &Options::default())
}

fn group<'view>(view: &'view SensorsView, title: &str) -> &'view GroupView {
    view.groups
        .iter()
        .find(|group| group.title == title)
        .unwrap_or_else(|| panic!("no group {title}"))
}

fn row<'view>(view: &'view SensorsView, name: &str) -> &'view RowView {
    view.groups
        .iter()
        .flat_map(rows)
        .find(|row| row.name == name)
        .unwrap_or_else(|| panic!("no row {name}"))
}

fn rows(group: &GroupView) -> impl Iterator<Item = &RowView> {
    group
        .rows
        .iter()
        .chain(group.zero.iter().flat_map(|zero| zero.rows.iter()))
}

/// The sensor of `machine` named `name`, as the settings act on it.
fn target(machine: Machine, name: &str) -> Target {
    let snapshot = machine.snapshot();
    let channel = snapshot
        .sensors
        .devices
        .value()
        .into_iter()
        .flatten()
        .flat_map(|device| device.channels.value().into_iter().flatten())
        .find(|channel| channel.driver_name() == name)
        .unwrap_or_else(|| panic!("no channel {name}"))
        .clone();
    let id: SensorId = channel.id.expect("an identity");
    SensorSettings::default()
        .target(&snapshot.sensors, &id, name)
        .expect("a target")
}

fn facts(view: &SensorsView) -> Vec<(Fact, String, bool)> {
    view.processor
        .facts
        .iter()
        .map(|fact| (fact.fact, fact.value.label.clone(), fact.value.placeholder))
        .collect()
}

#[test]
fn a_shows_its_devices_with_their_captions() {
    let view = view_of(Machine::Desktop);
    assert!(view.has_sensors);
    assert!(view.hint, "nothing is pinned");
    assert_eq!(
        view.pinned,
        [] as [crate::sensors_view_model::PinnedPanel; 0]
    );
    assert!(view.processor.offer_derived, "A has no power sensor");
    assert_eq!(
        view.statistics,
        "Minimum, average and maximum since Cautes started, 12 min 05 s ago."
    );
    assert!(view.hidden.is_none());
    let processor = group(&view, "Processor");
    assert_eq!(processor.caption, "k10temp-pci-00c3 · 3 values");
    let names: Vec<&str> = processor.rows.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(names, ["Tctl", "Tccd1", "Tccd2"]);
    assert_eq!(row(&view, "Tctl").limit.label, "None");
    assert!(row(&view, "Tctl").limit.placeholder);
    // One group for the four memory modules, each told apart by its address.
    let memory = group(&view, "Memory modules");
    assert_eq!(memory.caption, "jc42 · 4 devices · 4 values");
    assert_eq!(
        memory.rows[0].subtitle,
        "temp1 · jc42-i2c-0-18 · no label from the driver · limit 0.0 °C discarded"
    );
    assert_eq!(memory.rows[0].limit.label, "Discarded");
    assert_eq!(
        memory.rows[0].limit.tooltip.as_deref(),
        Some("The sensor reports 0.0 °C: discarded as implausible")
    );
    // A sensor present without a value.
    let wifi = &group(&view, "Wi-Fi").rows[0];
    assert_eq!(wifi.now.label, "No value right now");
    assert!(wifi.now.placeholder);
    assert_eq!(
        wifi.now.tooltip.as_deref(),
        Some("The sensor is present but reports nothing right now")
    );
    assert!(wifi.minimum.is_empty() && wifi.maximum.is_empty());
    // The NVMe drive's limit, and the narrow line.
    let composite = row(&view, "Composite");
    assert_eq!(composite.limit.label, "84.8 °C");
    assert_eq!(
        composite.limit.tooltip.as_deref(),
        Some("Reported by the sensor")
    );
    assert!(composite.narrow.starts_with("Min "), "{}", composite.narrow);
    assert!(
        composite.narrow.ends_with(" · limit 84.8 °C"),
        "{}",
        composite.narrow
    );
    // The two motherboard devices are numbered; the fans at zero are summarised, closed.
    let board = view
        .groups
        .iter()
        .find(|group| group.caption.starts_with("asus_wmi_sensors-virtual-0"))
        .expect("the board's group");
    assert_eq!(board.caption, "asus_wmi_sensors-virtual-0 · 32 values");
    let zero = board.zero.as_ref().expect("fans at zero");
    assert_eq!(zero.text, "6 fan inputs read 0 RPM");
    assert!(!zero.open && zero.rows.is_empty());
    assert_eq!(
        facts(&view),
        [
            (Fact::FrequencyDriver, "amd-pstate-epp".to_owned(), false),
            (Fact::MachineChecks, "0 since boot".to_owned(), false),
            (
                Fact::MemoryErrors,
                "Not reported by this machine".to_owned(),
                true
            ),
        ]
    );
    assert_eq!(
        view.processor.map.note.as_deref(),
        Some("Clock of every logical CPU in GHz.")
    );
}

#[test]
fn the_fans_at_zero_open_as_rows() {
    let view = view_of(Machine::Desktop);
    let key = view
        .groups
        .iter()
        .find(|group| group.zero.is_some())
        .expect("fans at zero")
        .key
        .clone();
    let options = Options {
        open_fans: BTreeSet::from([key.clone()]),
        ..Options::default()
    };
    let view = view_with(Machine::Desktop, &SensorSettings::default(), &options);
    let zero = view
        .groups
        .iter()
        .find(|group| group.key == key)
        .and_then(|group| group.zero.as_ref())
        .expect("fans at zero");
    assert!(zero.open);
    assert_eq!(zero.rows.len(), 6);
    assert!(zero.rows.iter().all(|row| row.now.label == "0 RPM"));
    assert!(
        zero.rows
            .iter()
            .all(|row| row.narrow == "Min 0 RPM · max 0 RPM")
    );
}

#[test]
fn b_shows_its_battery_and_its_core_temperatures() {
    let view = view_with(
        Machine::HybridLaptop,
        &SensorSettings::default(),
        &Options {
            power_saver: true,
            ..Options::default()
        },
    );
    assert!(
        !view.processor.offer_derived,
        "a battery's currents are no candidate"
    );
    let facts = facts(&view);
    assert_eq!(facts[0].1, "intel_pstate");
    assert_eq!(
        (facts[1].0, facts[1].1.as_str()),
        (Fact::PowerMode, "Power Saver")
    );
    assert_eq!(facts[2].0, Fact::Battery);
    assert_eq!(
        facts[3],
        (
            Fact::Throttling,
            "0 events since boot, package and every core".to_owned(),
            false
        )
    );
    assert_eq!(
        view.processor.map.note.as_deref(),
        Some("Clock of every logical CPU in GHz, temperature per core.")
    );
    let core = view.processor.map.cores.values().next().expect("a core");
    assert!(core.temperature.is_some());
    assert!(
        core.tooltip.starts_with("Core 0, performance core, "),
        "{}",
        core.tooltip
    );
    assert_eq!(group(&view, "Battery").caption, "BAT0-acpi-0 · 2 values");
    assert_eq!(
        group(&view, "ACPI thermal zone").caption,
        "acpitz-acpi-0 · 2 values"
    );
}

#[test]
fn d_numbers_its_processors_and_measures_its_power() {
    let view = view_of(Machine::Workstation);
    assert!(!view.processor.offer_derived, "D has a power sensor");
    assert_eq!(
        group(&view, "Processor 0").caption,
        "k10temp-pci-00c3 · 1 value"
    );
    assert_eq!(
        group(&view, "Processor 1").caption,
        "k10temp-pci-00cb · 1 value"
    );
    assert_eq!(
        group(&view, "Power meter").caption,
        "acpi_power_meter-acpi-0 · 1 value"
    );
    assert_eq!(
        group(&view, "Motherboard").caption,
        "nct6779-isa-0290 · 5 values"
    );
    // The small form of the map: the clock in the cell's tooltip.
    let (_, cell) = view.processor.map.cells.iter().next().expect("a cell");
    assert_eq!(cell.value, "");
    assert!(cell.tooltip.ends_with(" GHz"), "{}", cell.tooltip);
}

#[test]
fn e_has_no_sensors() {
    let view = view_of(Machine::Virtual);
    assert!(!view.has_sensors);
    assert!(view.groups.is_empty() && view.pinned.is_empty());
    assert!(!view.hint);
    assert!(view.hidden.is_none());
    assert_eq!(
        facts(&view),
        [
            (
                Fact::FrequencyDriver,
                "Not exposed in this virtual machine".to_owned(),
                true
            ),
            (
                Fact::MachineChecks,
                "Not counted on this machine".to_owned(),
                true
            ),
            (
                Fact::MemoryErrors,
                "Not reported by this machine".to_owned(),
                true
            ),
        ]
    );
    assert_eq!(
        view.processor.map.note.as_deref(),
        Some("This machine exposes no clock information.")
    );
}

#[test]
fn pins_hidden_sensors_and_names_follow_the_settings() {
    let water = target(Machine::Desktop, "Water In");
    let vrm = target(Machine::Desktop, "CPU VRM Temperature");
    let mut settings = SensorSettings::default();
    settings.pin(&water);
    settings.pin(&vrm);
    settings.rename(&vrm, "VRM");
    let view = view_with(Machine::Desktop, &settings, &Options::default());
    let titles: Vec<&str> = view
        .pinned
        .iter()
        .map(|panel| panel.title.as_str())
        .collect();
    assert_eq!(titles, ["Water In · Motherboard 1", "VRM · Motherboard 1"]);
    assert!(!view.hint);
    assert!(row(&view, "Water In").pinned);
    let renamed = row(&view, "VRM");
    assert!(renamed.renamed);
    assert_eq!(
        renamed.subtitle,
        "Renamed from “CPU VRM Temperature” · temp6"
    );
    assert!(
        renamed
            .rename_body
            .starts_with("The driver calls it “CPU VRM Temperature” (temp6 of motherboard 1)."),
        "{}",
        renamed.rename_body
    );

    // Hiding unpins and hides the row; the caption counts it.
    let _hidden = settings.hide(&water);
    let view = view_with(Machine::Desktop, &settings, &Options::default());
    assert_eq!(
        view.hidden.as_deref(),
        Some("1 sensor is hidden. Show it with the button in the header bar.")
    );
    assert_eq!(view.pinned.len(), 1);
    assert!(
        view.groups
            .iter()
            .flat_map(rows)
            .all(|row| row.name != "Water In")
    );
    // Shown, it is dimmed, and the caption goes.
    let view = view_with(
        Machine::Desktop,
        &settings,
        &Options {
            show_hidden: true,
            ..Options::default()
        },
    );
    assert!(view.hidden.is_none());
    assert!(row(&view, "Water In").hidden);
}

#[test]
fn the_derived_power_comes_first_while_set_up() {
    let current = target(Machine::Desktop, "CPU VRM Output Current");
    let voltage = target(Machine::Desktop, "CPU Core Voltage");
    let mut settings = SensorSettings::default();
    settings.set_derived(machine::derived::Pair {
        current: current.id().clone(),
        voltage: voltage.id().clone(),
    });
    let view = view_with(Machine::Desktop, &settings, &Options::default());
    assert!(!view.processor.offer_derived, "set up already");
    let derived = &view.groups[0];
    assert_eq!(
        (derived.title.as_str(), derived.caption.as_str()),
        ("Derived", "Set up by you · 1 value")
    );
    let row = &derived.rows[0];
    assert_eq!(row.name, "Derived power");
    // ui.md 2966 to 2968: the inputs named as the dialog names them.
    assert_eq!(
        row.subtitle,
        "CPU VRM Output Current (curr1) × CPU Core Voltage (in0)"
    );
    assert_eq!(
        row.rename_body,
        "Derived from CPU VRM Output Current (curr1) × CPU Core Voltage (in0). The new name is used everywhere in Cautes. Leave it empty to restore “Derived power”."
    );
    assert!(row.kind == RowKind::Derived && row.target.is_some());
    assert!(row.now.label.ends_with(" W"), "{}", row.now.label);
    assert_eq!(row.limit.label, "None");
}

#[test]
fn chips_are_named_as_libsensors_names_them() {
    let cases = [
        (
            "k10temp",
            Some("/sys/devices/pci0000:00/0000:00:18.3"),
            "k10temp-pci-00c3",
        ),
        (
            "nvme",
            Some("/sys/devices/pci0000:00/0000:00:01.1/0000:01:00.0/nvme/nvme0"),
            "nvme-pci-0100",
        ),
        (
            "jc42",
            Some("/sys/devices/pci0000:00/0000:00:14.0/i2c-0/0-0018"),
            "jc42-i2c-0-18",
        ),
        (
            "coretemp",
            Some("/sys/devices/platform/coretemp.0"),
            "coretemp-isa-0000",
        ),
        (
            "nct6779",
            Some("/sys/devices/platform/nct6775.656"),
            "nct6779-isa-0290",
        ),
        (
            "BAT0",
            Some("/sys/devices/LNXSYSTM:00/LNXSYBUS:00/PNP0C0A:00/power_supply/BAT0"),
            "BAT0-acpi-0",
        ),
        (
            "acpitz",
            Some("/sys/devices/virtual/thermal/thermal_zone0"),
            "acpitz-acpi-0",
        ),
        (
            "iwlwifi_1",
            Some("/sys/devices/virtual/thermal/thermal_zone2"),
            "iwlwifi_1-virtual-0",
        ),
        ("asus_wmi_sensors", None, "asus_wmi_sensors-virtual-0"),
    ];
    for (driver, device, name) in cases {
        assert_eq!(chip_name(driver, device), name, "{driver} {device:?}");
    }
}

#[test]
fn the_pinned_axes_round_to_their_steps() {
    let scale = axis_scale(ChannelKind::Temperature, &[36.8, 37.2]).expect("a scale");
    assert_eq!(
        (scale.low_label.as_str(), scale.high_label.as_str()),
        ("35°", "40°")
    );
    let scale = axis_scale(ChannelKind::Fan, &[382.0, 2737.0]).expect("a scale");
    assert_eq!(
        (scale.low_label.as_str(), scale.high_label.as_str()),
        ("0 RPM", "2,800 RPM")
    );
    let scale = axis_scale(ChannelKind::Voltage, &[1.392, 1.398]).expect("a scale");
    assert_eq!(
        (scale.low_label.as_str(), scale.high_label.as_str()),
        ("1.35 V", "1.45 V")
    );
    let scale = axis_scale(ChannelKind::Current, &[8.9]).expect("a scale");
    assert_eq!(
        (scale.low_label.as_str(), scale.high_label.as_str()),
        ("0 A", "20 A")
    );
    let scale = axis_scale(ChannelKind::Power, &[118.0, 452.0]).expect("a scale");
    assert_eq!(
        (scale.low_label.as_str(), scale.high_label.as_str()),
        ("0 W", "460 W")
    );
    assert!(axis_scale(ChannelKind::Power, &[]).is_none());
}

#[test]
fn the_readout_names_each_line() {
    let panels = vec![
        PinnedPanel {
            title: "Water In · Motherboard".to_owned(),
            name: "Water In".to_owned(),
            kind: ChannelKind::Temperature,
            values: vec![Some(Span::of(36_800)), None, Some(Span::of(37_200))],
            scale: axis_scale(ChannelKind::Temperature, &[36.8, 37.2]),
            note: None,
        },
        PinnedPanel {
            title: "Wi-Fi".to_owned(),
            name: "temp1".to_owned(),
            kind: ChannelKind::Temperature,
            values: vec![None],
            scale: None,
            note: Some("No value in this time".to_owned()),
        },
    ];
    let time = PinnedTime {
        range: PinnedRange::FiveMinutes,
        recorded: Duration::from_secs(3),
    };
    let now = readout(&panels, time, 0, TemperatureUnit::Celsius);
    assert_eq!(now.title, "Now");
    assert_eq!(
        now.rows,
        [(
            "Water In".to_owned(),
            ReadoutValue::Value("37.2 °C".to_owned())
        )]
    );
    assert_eq!(now.note, None);
    let before = readout(&panels, time, 1, TemperatureUnit::Celsius);
    assert_eq!(before.title, "1 s ago");
    assert_eq!(before.rows[0].1, ReadoutValue::NoValue);
    // Before Cautes started, nothing was recorded.
    let unrecorded = readout(&panels, time, 3, TemperatureUnit::Celsius);
    assert_eq!(unrecorded.rows[0].1, ReadoutValue::NotRecorded);
    assert_eq!(unrecorded.note.as_deref(), Some("Cautes was not open"));
}

#[test]
fn the_readout_of_ten_seconds_gives_the_lowest_and_highest() {
    let panels = vec![PinnedPanel {
        title: "Water In · Motherboard".to_owned(),
        name: "Water In".to_owned(),
        kind: ChannelKind::Temperature,
        values: vec![
            Some(Span {
                low: 36_800,
                average: 36_950,
                high: 37_100,
            }),
            Some(Span::of(37_000)),
        ],
        scale: axis_scale(ChannelKind::Temperature, &[36.95, 37.0]),
        note: None,
    }];
    let time = PinnedTime {
        range: PinnedRange::OneHour,
        recorded: Duration::from_secs(15),
    };
    let readout = readout(&panels, time, 1, TemperatureUnit::Celsius);
    assert_eq!(readout.title, "About 10 s ago");
    assert_eq!(
        readout.rows[0].1,
        ReadoutValue::Value("36.8 °C to 37.1 °C".to_owned())
    );
    assert_eq!(
        readout.note.as_deref(),
        Some("Lowest to highest in these 10 s")
    );
}

#[test]
fn the_longer_ranges_show_spans_and_what_is_not_recorded() {
    // The demo has recorded 12 min 06 s: 72 spans of ten seconds and one being filled.
    let mut settings = SensorSettings::default();
    settings.pin(&target(Machine::Desktop, "Water In"));
    let options = Options {
        range: PinnedRange::ThirtyMinutes,
        ..Options::default()
    };
    let view = view_with(Machine::Desktop, &settings, &options);
    assert_eq!(view.pinned[0].values.len(), 73);
    assert_eq!(view.pinned_time.missing(), Duration::from_secs(1074));
    assert_eq!(
        view.pinned_caption,
        "The last 30 minutes. Cautes has been open for 12 min 06 s, so the first 17 min 54 s is not recorded: Cautes keeps history only while it is open. Each point is the average of 10 s; the readout gives the lowest and highest. Pinned sensors also appear in the live view of a test."
    );
    assert_eq!(
        view.pinned_label,
        "Pinned sensors over the last 30 minutes, recorded for the last 12 min 06 s"
    );
    let view = view_with(Machine::Desktop, &settings, &Options::default());
    assert_eq!(view.pinned[0].values.len(), 300);
    assert!(view.pinned_time.missing().is_zero());
    assert_eq!(
        view.pinned_caption,
        "The last 5 minutes. Pinned sensors also appear in the live view of a test."
    );
}

/// The facts of `machine`'s Processor card, as label and value.
fn fact_texts(machine: Machine, options: &Options) -> Vec<(Fact, String)> {
    facts(&view_with(machine, &SensorSettings::default(), options))
        .into_iter()
        .map(|(fact, text, _)| (fact, text))
        .collect()
}

#[test]
fn each_machine_has_ui_md_s_processor_card() {
    let owned = |facts: &[(Fact, &str)]| -> Vec<(Fact, String)> {
        facts
            .iter()
            .map(|(fact, text)| (*fact, (*text).to_owned()))
            .collect()
    };
    let plain = Options::default();
    assert_eq!(
        fact_texts(Machine::Desktop, &plain),
        owned(&[
            (Fact::FrequencyDriver, "amd-pstate-epp"),
            (Fact::MachineChecks, "0 since boot"),
            (Fact::MemoryErrors, "Not reported by this machine"),
        ])
    );
    assert_eq!(
        fact_texts(Machine::HybridLaptop, &plain),
        owned(&[
            (Fact::FrequencyDriver, "intel_pstate"),
            (Fact::Battery, "Charging, 84 % · on mains power"),
            (
                Fact::Throttling,
                "0 events since boot, package and every core"
            ),
            (Fact::MachineChecks, "0 since boot"),
            (Fact::MemoryErrors, "0 since boot"),
        ])
    );
    assert_eq!(
        fact_texts(Machine::OlderLaptop, &plain),
        owned(&[
            (Fact::FrequencyDriver, "intel_pstate"),
            (Fact::Battery, "Not charging, 80 % · on mains power"),
            (
                Fact::Throttling,
                "0 events since boot, package and every core"
            ),
            (Fact::MachineChecks, "0 since boot"),
            (Fact::MemoryErrors, "Not reported by this machine"),
        ])
    );
    assert_eq!(
        fact_texts(Machine::Workstation, &plain),
        owned(&[
            (Fact::FrequencyDriver, "acpi-cpufreq"),
            (Fact::MachineChecks, "Not counted on this machine"),
            (Fact::MemoryErrors, "0 since boot"),
        ])
    );
    // On battery, and with the power saver on.
    let battery = Options {
        on_battery: true,
        power_saver: true,
        ..Options::default()
    };
    let hybrid = fact_texts(Machine::HybridLaptop, &battery);
    assert_eq!(hybrid[1], (Fact::PowerMode, "Power Saver".to_owned()));
    assert_eq!(hybrid[2], (Fact::Battery, "Discharging, 71 %".to_owned()));
    let older = fact_texts(Machine::OlderLaptop, &battery);
    assert_eq!(older[2], (Fact::Battery, "Discharging, 78 %".to_owned()));
}

#[test]
fn c_shows_its_laptop_s_sensors() {
    let view = view_of(Machine::OlderLaptop);
    assert!(
        !view.processor.offer_derived,
        "a battery's currents are no candidate"
    );
    assert_eq!(
        group(&view, "Processor").caption,
        "coretemp-isa-0000 · 3 values"
    );
    let laptop = group(&view, "Laptop");
    assert_eq!(laptop.caption, "dell_smm-isa-0000 · 5 values");
    assert_eq!(
        laptop.zero.as_ref().map(|zero| zero.text.as_str()),
        Some("1 fan input reads 0 RPM")
    );
    assert_eq!(group(&view, "Battery").caption, "BAT0-acpi-0 · 2 values");
    assert_eq!(
        group(&view, "ACPI thermal zone").caption,
        "acpitz-acpi-0 · 1 value"
    );
    let core = view.processor.map.cores.values().next().expect("a core");
    assert!(core.temperature.is_some(), "a temperature per core");
}

#[test]
fn a_row_without_statistics_shows_only_its_value_now() {
    // A row Cautes cannot tell from another has no statistics of its own (rule 41).
    let snapshot = Machine::Desktop.snapshot();
    let samples = demo_feed::IdleSamples::new(&snapshot);
    let mut feed = SensorFeed::new();
    demo_feed::fill(&mut feed, &samples);
    let map = MapFrame::new(&snapshot);
    let settings = SensorSettings::default();
    let open_fans = BTreeSet::new();
    let input = Input {
        snapshot: &snapshot,
        map: &map,
        feed: &feed,
        settings: &settings,
        unit: TemperatureUnit::Celsius,
        range: PinnedRange::FiveMinutes,
        show_hidden: false,
        open_fans: &open_fans,
        power_saver: false,
        power: None,
    };
    let (now, minimum, average, maximum, narrow) = values(
        &input,
        None,
        ChannelKind::Temperature,
        Some(41_000),
        Some("105.0 °C"),
    );
    assert_eq!(now.label, "41.0 °C");
    assert!(minimum.is_empty() && average.is_empty() && maximum.is_empty());
    assert_eq!(narrow, "Limit 105.0 °C");
}
