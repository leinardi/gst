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

//! The Sensors view, without GTK (ui.md, "Sensors view"): from the machine, the sensor feed and
//! the sensor settings, the pinned card's panels, the Processor card, the captions and a group of
//! rows per device. The widget only lays them out.

use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

use engine::{state::CpuState, test::CoreRef};
use machine::{
    Reading, Snapshot,
    counters::Counters,
    derived::{self, Offer},
    power::Power,
    sensors::{Channel, ChannelKind, LimitKind, Resolution, SensorDevice, SensorId, Sensors},
};

use crate::{
    cpu_map::Thread,
    run_view_model::map::{CellView, CoreView, MapFrame, MapView},
    sensor_feed::{SensorFeed, Since, Span},
    sensor_names::{self, Named},
    sensor_settings::{Refused, SensorSettings, Target},
    words::{
        format::TemperatureUnit,
        run::{self as run_words, cards, map as map_words},
        sensors::{self as words, BatteryState, Fact, PinnedRange},
        setup::{MEMORY_DRIVERS, device_title},
    },
};

#[cfg(test)]
mod tests;

/// What the view is made from.
pub(crate) struct Input<'input> {
    /// The machine's facts.
    pub(crate) snapshot: &'input Snapshot,
    /// The map's frame, built once a machine.
    pub(crate) map: &'input MapFrame,
    /// The sensors' statistics and recent values.
    pub(crate) feed: &'input SensorFeed,
    /// Names, hidden sensors, pins and the derived pair.
    pub(crate) settings: &'input SensorSettings,
    /// The unit of temperatures.
    pub(crate) unit: TemperatureUnit,
    /// How far back the pinned graph goes.
    pub(crate) range: PinnedRange,
    /// "Show Hidden Sensors" is on.
    pub(crate) show_hidden: bool,
    /// The groups whose fans at zero are shown.
    pub(crate) open_fans: &'input BTreeSet<String>,
    /// The power saver is on.
    pub(crate) power_saver: bool,
    /// The power supplies now, for the battery row.
    pub(crate) power: Option<&'input Power>,
}

/// A text that may say why a value cannot be read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Text {
    /// The text.
    pub(crate) label: String,
    /// Drawn in the placeholder style.
    pub(crate) placeholder: bool,
    /// Its tooltip.
    pub(crate) tooltip: Option<String>,
}

impl Text {
    fn value(label: String, tooltip: Option<String>) -> Self {
        Self {
            label,
            placeholder: false,
            tooltip,
        }
    }

    fn placeholder(label: String, tooltip: Option<String>) -> Self {
        Self {
            label,
            placeholder: true,
            tooltip,
        }
    }
}

/// A row of a device's table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RowView {
    /// The sensor the row acts on; none for a row Cautes cannot tell from another.
    pub(crate) target: Option<Target>,
    /// The user's name, else the driver's label, else the input name.
    pub(crate) name: String,
    /// "Renamed from “Water In” · temp7".
    pub(crate) subtitle: String,
    /// The value now.
    pub(crate) now: Text,
    /// The statistics; empty without a value.
    pub(crate) minimum: String,
    pub(crate) average: String,
    pub(crate) maximum: String,
    /// The limit.
    pub(crate) limit: Text,
    /// The third line of a narrow window.
    pub(crate) narrow: String,
    /// Pinned: the toggle is active and the row tinted.
    pub(crate) pinned: bool,
    /// Hidden, shown because "Show Hidden Sensors" is on: dimmed.
    pub(crate) hidden: bool,
    /// Renamed: the menu offers "Restore Name".
    pub(crate) renamed: bool,
    /// A channel's row, or the derived power's, whose menu offers "Remove".
    pub(crate) kind: RowKind,
    /// The row's tooltip, for a row Cautes cannot tell from another.
    pub(crate) tooltip: Option<String>,
    /// The rename dialog's body.
    pub(crate) rename_body: String,
}

/// What a row stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowKind {
    /// A channel of a device.
    Channel,
    /// The derived power.
    Derived,
}

/// The fans of a device that read zero, summarised in one row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ZeroFans {
    /// "6 fan inputs read 0 RPM".
    pub(crate) text: String,
    /// Shown below as ordinary rows.
    pub(crate) open: bool,
    /// Their rows, while open.
    pub(crate) rows: Vec<RowView>,
}

/// A group of sensors: one device, or the memory modules of one driver, or the derived power.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GroupView {
    /// What keeps the group's choice of fans at zero.
    pub(crate) key: String,
    /// The device's title.
    pub(crate) title: String,
    /// "k10temp-pci-00c3 · 3 values".
    pub(crate) caption: String,
    /// Its visible rows.
    pub(crate) rows: Vec<RowView>,
    /// Its fans at zero, when one is visible.
    pub(crate) zero: Option<ZeroFans>,
}

/// A fact of the Processor card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FactRow {
    /// Which.
    pub(crate) fact: Fact,
    /// Its value.
    pub(crate) value: Text,
}

/// The Processor card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProcessorView {
    /// The map's cells and core boxes, and its note.
    pub(crate) map: MapView,
    /// The facts, in order.
    pub(crate) facts: Vec<FactRow>,
    /// The row that offers derived power is shown.
    pub(crate) offer_derived: bool,
}

/// A panel of the pinned card.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PinnedPanel {
    /// "Water In · Motherboard", or "Derived power".
    pub(crate) title: String,
    /// The sensor's name, for the readout.
    pub(crate) name: String,
    /// What it measures.
    pub(crate) kind: ChannelKind,
    /// The points of the range, oldest first, one a step of the range; the last is now. A point of
    /// a second has one value; one of ten seconds their lowest, average and highest.
    pub(crate) values: Vec<Option<Span>>,
    /// The value axis; none with a note.
    pub(crate) scale: Option<AxisScale>,
    /// The note that stands for the line.
    pub(crate) note: Option<String>,
}

/// The time of the pinned graph: its range and how much of it Cautes recorded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PinnedTime {
    /// The range shown.
    pub(crate) range: PinnedRange,
    /// How long Cautes has recorded.
    pub(crate) recorded: Duration,
}

impl PinnedTime {
    /// The part of the range before Cautes was open.
    pub(crate) fn missing(self) -> Duration {
        self.range.span().saturating_sub(self.recorded)
    }
}

/// A pinned panel's value axis, in the unit shown.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AxisScale {
    /// The bottom and the top.
    pub(crate) low: f64,
    pub(crate) high: f64,
    /// Their labels: "35°", "40°".
    pub(crate) low_label: String,
    pub(crate) high_label: String,
}

/// The whole view.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SensorsView {
    /// The machine has a sensor: the header buttons, the captions and the groups are shown, the
    /// empty state is not.
    pub(crate) has_sensors: bool,
    /// The pinned card's panels; none hides the card.
    pub(crate) pinned: Vec<PinnedPanel>,
    /// The pinned graph's time.
    pub(crate) pinned_time: PinnedTime,
    /// The caption under the pinned graph.
    pub(crate) pinned_caption: String,
    /// The accessible label of the pinned graph.
    pub(crate) pinned_label: String,
    /// The hint about pinning is shown.
    pub(crate) hint: bool,
    /// The Processor card.
    pub(crate) processor: ProcessorView,
    /// The statistics caption.
    pub(crate) statistics: String,
    /// The hidden caption, while hidden sensors are not shown.
    pub(crate) hidden: Option<String>,
    /// The groups, in the order the system lists the devices.
    pub(crate) groups: Vec<GroupView>,
}

/// The sensors as read last: the feed's last sample, else the machine's facts.
pub(crate) fn current_sensors<'input>(
    snapshot: &'input Snapshot,
    feed: &'input SensorFeed,
) -> &'input Sensors {
    match feed.latest().map(|sample| &sample.sensors) {
        Some(Reading::Value(sensors)) => sensors,
        Some(Reading::NoValue(_)) | None => &snapshot.sensors,
    }
}

/// The view of `input`.
pub(crate) fn sensors_view(input: &Input<'_>) -> SensorsView {
    let sensors = current_sensors(input.snapshot, input.feed);
    let devices = sensors.devices.value().map_or(&[][..], Vec::as_slice);
    let has_sensors = devices.iter().any(|device| {
        device
            .channels
            .value()
            .is_some_and(|channels| !channels.is_empty())
    });
    let mut names = Names::default();
    let mut groups = Vec::new();
    if let Some(derived) = derived_group(input, sensors, &mut names) {
        groups.push(derived);
    }
    groups.extend(device_groups(input, sensors, devices, &mut names));
    let pinned = pinned_panels(input, sensors, &names);
    let since = input.feed.since();
    let pinned_time = PinnedTime {
        range: input.range,
        recorded: input.feed.recorded(),
    };
    let hidden = (!input.show_hidden && names.hidden > 0).then(|| words::hidden(names.hidden));
    SensorsView {
        has_sensors,
        hint: has_sensors && pinned.is_empty(),
        pinned,
        pinned_time,
        pinned_caption: words::pinned_caption(pinned_time.range, pinned_time.recorded),
        pinned_label: words::pinned_drawing(pinned_time.range, pinned_time.recorded),
        processor: processor_view(input, sensors),
        statistics: words::statistics(matches!(since, Some(Since::Reset(_))), input.feed.elapsed()),
        hidden: hidden.filter(|_| has_sensors),
        groups: if has_sensors { groups } else { Vec::new() },
    }
}

/// What the groups tell the pinned card: each sensor's name and device title, and the hidden
/// count.
#[derive(Default)]
struct Names {
    sensors: BTreeMap<SensorId, (String, String, ChannelKind)>,
    hidden: u64,
}

/// The group of the derived power, while it is set up and shown.
fn derived_group(input: &Input<'_>, sensors: &Sensors, names: &mut Names) -> Option<GroupView> {
    let pair = input.settings.derived()?;
    let id = derived::sensor_id();
    let original = words::derived_power();
    let name = input
        .settings
        .name(&id)
        .map_or_else(|| original.clone(), str::to_owned);
    let hidden = input.settings.is_hidden(&id);
    names.sensors.insert(
        id.clone(),
        (name.clone(), String::new(), ChannelKind::Power),
    );
    if hidden {
        names.hidden += 1;
        if !input.show_hidden {
            return None;
        }
    }
    let target = input.settings.target(sensors, &id, &original).ok();
    let renamed = input.settings.name(&id).is_some();
    let mut subtitle = Vec::new();
    if renamed {
        subtitle.push(words::renamed_from(&original));
    }
    let current = Named::of(sensors, &pair.current).named(input.settings);
    let voltage = Named::of(sensors, &pair.voltage).named(input.settings);
    subtitle.push(sensor_names::pair_text(&current, &voltage));
    let (now, minimum, average, maximum, narrow) = values(
        input,
        Some(&id),
        ChannelKind::Power,
        input.feed.current(&id),
        None,
    );
    Some(GroupView {
        key: "derived".to_owned(),
        title: words::derived_group(),
        caption: words::derived_caption(),
        rows: vec![RowView {
            pinned: target.is_some() && input.settings.is_pinned(&id),
            target,
            name,
            subtitle: words::joined(&subtitle),
            now,
            minimum,
            average,
            maximum,
            limit: Text::placeholder(words::no_limit(), Some(words::no_limit_tooltip())),
            narrow,
            hidden,
            renamed,
            kind: RowKind::Derived,
            tooltip: None,
            rename_body: words::rename_derived_body(&current.input_text(), &voltage.input_text()),
        }],
        zero: None,
    })
}

/// A device and what the view calls it.
struct Device<'input> {
    hwmon: &'input SensorDevice,
    driver: String,
    chip: String,
}

/// The groups of the devices, in the order the system lists them.
fn device_groups(
    input: &Input<'_>,
    sensors: &Sensors,
    devices: &[SensorDevice],
    names: &mut Names,
) -> Vec<GroupView> {
    // The memory modules of one driver are one group; other devices of one title are numbered.
    let mut order: Vec<(String, String, Vec<Device<'_>>)> = Vec::new();
    for device in devices {
        let driver = device
            .driver
            .value()
            .cloned()
            .unwrap_or_else(|| device.hwmon.clone());
        let chip = chip_name(&driver, device.device.value().map(String::as_str));
        let title = device_title(&driver);
        let key = if MEMORY_DRIVERS.contains(&driver.as_str()) {
            format!("memory:{driver}")
        } else {
            format!(
                "{driver}@{}",
                device.device.value().map_or(&device.hwmon, |path| path)
            )
        };
        let entry = Device {
            hwmon: device,
            driver,
            chip,
        };
        match order.iter_mut().find(|(other, _, _)| *other == key) {
            Some((_, _, members)) => members.push(entry),
            None => order.push((key, title, vec![entry])),
        }
    }
    let mut numbers: BTreeMap<String, u32> = BTreeMap::new();
    for (_, title, _) in &order {
        *numbers.entry(title.clone()).or_default() += 1;
    }
    let mut seen: BTreeMap<String, u32> = BTreeMap::new();
    order
        .into_iter()
        .filter_map(|(key, title, members)| {
            let title = if numbers.get(&title).copied().unwrap_or(0) > 1 {
                let number = seen.entry(title.clone()).or_default();
                let numbered = words::numbered_device(&title, *number);
                *number += 1;
                numbered
            } else {
                title
            };
            group(input, sensors, key, title, &members, names)
        })
        .collect()
}

/// A device's group, or none when it has no visible sensor.
fn group(
    input: &Input<'_>,
    sensors: &Sensors,
    key: String,
    title: String,
    members: &[Device<'_>],
    names: &mut Names,
) -> Option<GroupView> {
    let several = members.len() > 1;
    let mut rows = Vec::new();
    let mut zero = Vec::new();
    let mut values_count = 0_u64;
    for member in members {
        for channel in member.hwmon.channels.value().into_iter().flatten() {
            values_count += 1;
            let address = several.then_some(member.chip.as_str());
            let Some(row) = row(input, sensors, channel, &title, address, names) else {
                continue;
            };
            if channel.kind == ChannelKind::Fan && channel.value.value() == Some(&0) {
                zero.push(row);
            } else {
                rows.push(row);
            }
        }
    }
    let caption = match members {
        [one] => words::group_caption(&one.chip, values_count),
        [first, ..] => words::devices_caption(&first.driver, members.len() as u64, values_count),
        [] => return None,
    };
    let zero = (!zero.is_empty()).then(|| {
        let open = input.open_fans.contains(&key);
        ZeroFans {
            text: words::fans_at_zero(zero.len() as u64),
            open,
            rows: if open { zero } else { Vec::new() },
        }
    });
    if rows.is_empty() && zero.is_none() {
        return None;
    }
    Some(GroupView {
        key,
        title,
        caption: caption.clone(),
        rows,
        zero,
    })
}

/// A channel's row; none for a hidden sensor while hidden sensors are not shown.
fn row(
    input: &Input<'_>,
    sensors: &Sensors,
    channel: &Channel,
    device: &str,
    address: Option<&str>,
    names: &mut Names,
) -> Option<RowView> {
    let original = channel.driver_name();
    let target = channel
        .id
        .as_ref()
        .map(|id| input.settings.target(sensors, id, &original));
    let ambiguous = matches!(target, Some(Err(Refused::Ambiguous)));
    let target = target.and_then(Result::ok);
    let id = target.as_ref().map(Target::id);
    let user_name = id.and_then(|id| input.settings.name(id));
    let name = user_name.map_or_else(|| original.clone(), str::to_owned);
    let hidden = id.is_some_and(|id| input.settings.is_hidden(id));
    if let Some(id) = id {
        names
            .sensors
            .insert(id.clone(), (name.clone(), device.to_owned(), channel.kind));
    }
    if hidden {
        names.hidden += 1;
        if !input.show_hidden {
            return None;
        }
    }
    let input_name = channel.input_name();
    let limit = upper_limit(channel);
    let mut subtitle = Vec::new();
    if user_name.is_some() {
        subtitle.push(words::renamed_from(&original));
    }
    subtitle.push(input_name.clone());
    if let Some(address) = address {
        subtitle.push(address.to_owned());
    }
    if user_name.is_none() && channel.label.value().is_none() {
        subtitle.push(words::no_label());
    }
    let limit_text = match limit {
        Limit::None => Text::placeholder(words::no_limit(), Some(words::no_limit_tooltip())),
        Limit::Reported(value) => Text::value(
            format_value(channel.kind, value, input.unit),
            Some(words::limit_tooltip()),
        ),
        Limit::Discarded(raw) => {
            let raw = format_value(channel.kind, raw, input.unit);
            subtitle.push(words::limit_discarded(&raw));
            Text::placeholder(words::discarded(), Some(words::discarded_tooltip(&raw)))
        }
    };
    let reported = match limit {
        Limit::Reported(value) => Some(format_value(channel.kind, value, input.unit)),
        Limit::None | Limit::Discarded(_) => None,
    };
    let (now, minimum, average, maximum, narrow) = values(
        input,
        id,
        channel.kind,
        channel.value.value().copied(),
        reported.as_deref(),
    );
    Some(RowView {
        pinned: id.is_some_and(|id| input.settings.is_pinned(id)),
        rename_body: words::rename_body(&original, &input_name, device),
        target,
        name,
        subtitle: words::joined(&subtitle),
        now,
        minimum,
        average,
        maximum,
        limit: limit_text,
        narrow,
        hidden,
        renamed: user_name.is_some(),
        kind: RowKind::Channel,
        tooltip: ambiguous.then(words::ambiguous),
    })
}

/// The value now, the statistics and the narrow line of a sensor whose value now is `now`; a
/// sensor Cautes cannot tell from another has no statistics of its own, only its value now.
fn values(
    input: &Input<'_>,
    id: Option<&SensorId>,
    kind: ChannelKind,
    now: Option<i64>,
    limit: Option<&str>,
) -> (Text, String, String, String, String) {
    let Some(now) = now else {
        return (
            Text::placeholder(words::no_value_now(), Some(words::no_value_tooltip())),
            String::new(),
            String::new(),
            String::new(),
            words::narrow_line(None, limit),
        );
    };
    let format = |value| format_value(kind, value, input.unit);
    let now = Text::value(format(now), None);
    // Statistics only from the feed's summary: a row without one (a sensor Cautes cannot tell from
    // another, or before the first sample) leaves them empty rather than repeat the value now.
    let Some(summary) = id.and_then(|id| input.feed.summary(id)) else {
        return (
            now,
            String::new(),
            String::new(),
            String::new(),
            words::narrow_line(None, limit),
        );
    };
    let (minimum, average, maximum) = (
        format(summary.min),
        format(summary.average()),
        format(summary.max),
    );
    let narrow = words::narrow_line(Some((&minimum, &maximum)), limit);
    (now, minimum, average, maximum, narrow)
}

/// A value of `kind` as the view writes it: "52.0 °C", "1,248 RPM", "1.387 V", "8.9 A",
/// "12.3 W".
pub(crate) fn format_value(kind: ChannelKind, value: i64, unit: TemperatureUnit) -> String {
    cards::sensor_value(kind, value, unit)
}

/// The limit a sensor reports: its critical one, else its maximum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Limit {
    None,
    Reported(i64),
    Discarded(i64),
}

fn upper_limit(channel: &Channel) -> Limit {
    let find = |kind| channel.limits.iter().find(|limit| limit.kind == kind);
    let Some(limit) = find(LimitKind::Critical).or_else(|| find(LimitKind::Max)) else {
        return Limit::None;
    };
    match (limit.value.value(), limit.discarded) {
        (Some(value), Some(_)) => Limit::Discarded(*value),
        (Some(value), None) => Limit::Reported(*value),
        (None, _) => Limit::None,
    }
}

/// The name libsensors gives a chip: "k10temp-pci-00c3", "jc42-i2c-0-18", "coretemp-isa-0000",
/// "BAT0-acpi-0", "iwlwifi_1-virtual-0", from its driver and its device's path.
pub(crate) fn chip_name(driver: &str, device: Option<&str>) -> String {
    // The ACPI thermal zone is named for ACPI, whatever its device's path.
    let bus = if driver == "acpitz" {
        "acpi-0".to_owned()
    } else {
        device.map_or_else(|| "virtual-0".to_owned(), bus_of)
    };
    format!("{driver}-{bus}")
}

/// The bus part of a chip's name, from the nearest component of `path` that names one.
fn bus_of(path: &str) -> String {
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    for (index, part) in parts.iter().enumerate().rev() {
        if let Some(bus) = pci(part) {
            return bus;
        }
        if let Some(bus) = i2c(part) {
            return bus;
        }
        // Devices of the WMI bus, which libsensors does not know, count as virtual.
        if *part == "virtual" || *part == "wmi_bus" {
            return "virtual-0".to_owned();
        }
        if acpi(part) {
            return "acpi-0".to_owned();
        }
        if part.starts_with("mdio_bus") {
            return "mdio-0".to_owned();
        }
        if index > 0 && parts[index - 1] == "platform" {
            let address = part
                .rsplit_once('.')
                .and_then(|(_, number)| number.parse::<u32>().ok())
                .unwrap_or(0);
            return format!("isa-{address:04x}");
        }
    }
    "virtual-0".to_owned()
}

/// "pci-00c3" from "0000:00:18.3".
fn pci(part: &str) -> Option<String> {
    let (_, rest) = part.split_once(':')?;
    let (bus, rest) = rest.split_once(':')?;
    let (slot, function) = rest.split_once('.')?;
    let bus = u32::from_str_radix(bus, 16).ok()?;
    let slot = u32::from_str_radix(slot, 16).ok()?;
    let function = function.parse::<u32>().ok()?;
    (part.len() == 12).then(|| format!("pci-{bus:02x}{:02x}", (slot << 3) | function))
}

/// "i2c-0-18" from "0-0018".
fn i2c(part: &str) -> Option<String> {
    let (bus, address) = part.split_once('-')?;
    let bus = bus.parse::<u32>().ok()?;
    let address = (address.len() == 4)
        .then(|| u32::from_str_radix(address, 16).ok())
        .flatten()?;
    Some(format!("i2c-{bus}-{address:x}"))
}

/// Whether `part` is an ACPI device: "PNP0C0A:00", "LNXTHERM:00", "ACPI000D:00".
fn acpi(part: &str) -> bool {
    part.split_once(':').is_some_and(|(id, instance)| {
        (4..=8).contains(&id.len())
            && id
                .chars()
                .all(|character| character.is_ascii_uppercase() || character.is_ascii_digit())
            && instance.len() == 2
            && instance
                .chars()
                .all(|character| character.is_ascii_hexdigit())
    })
}

/// The pinned card's panels, in the order of the pins.
fn pinned_panels(input: &Input<'_>, sensors: &Sensors, names: &Names) -> Vec<PinnedPanel> {
    input
        .settings
        .pinned(sensors)
        .into_iter()
        .filter_map(|id| {
            let (name, device, kind) = names.sensors.get(id)?;
            let title = if device.is_empty() {
                name.clone()
            } else {
                words::panel_title(name, device)
            };
            let values: Vec<Option<Span>> = if input.range.step() > Duration::from_secs(1) {
                input.feed.spans(id)
            } else {
                input
                    .feed
                    .series(id)
                    .into_iter()
                    .map(|value| value.map(Span::of))
                    .collect()
            };
            let shown: Vec<f64> = values
                .iter()
                .flatten()
                .map(|span| shown_value(*kind, span.average, input.unit))
                .collect();
            let note = if shown.is_empty() {
                Some(words::panel_no_value())
            } else if values.last().copied().flatten().is_none() {
                Some(words::panel_no_value_now())
            } else {
                None
            };
            let scale = note.is_none().then(|| axis_scale(*kind, &shown)).flatten();
            Some(PinnedPanel {
                title,
                name: name.clone(),
                kind: *kind,
                values,
                scale,
                note,
            })
        })
        .collect()
}

/// A value in the unit a pinned panel shows: degrees in the unit, RPM, volts, amperes, watts.
pub(crate) fn shown_value(kind: ChannelKind, value: i64, unit: TemperatureUnit) -> f64 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a sensor's value, far below 2^52"
    )]
    let value = value as f64;
    match kind {
        ChannelKind::Temperature => unit.convert(value / 1000.0),
        ChannelKind::Fan => value,
        ChannelKind::Voltage | ChannelKind::Current => value / 1000.0,
        ChannelKind::Power => value / 1_000_000.0,
    }
}

/// The value axis of a panel of `kind` whose values are `shown` (ui.md, "Pinned sensors card"):
/// the top rounded up to a step after a margin of three tenths of it; the bottom of temperatures
/// and voltages rounded down the same way, of the others zero.
pub(crate) fn axis_scale(kind: ChannelKind, shown: &[f64]) -> Option<AxisScale> {
    let highest = shown.iter().copied().reduce(f64::max)?;
    let lowest = shown.iter().copied().reduce(f64::min)?;
    let step = match kind {
        ChannelKind::Temperature => 5.0,
        ChannelKind::Fan => 100.0,
        ChannelKind::Voltage => 0.05,
        ChannelKind::Current | ChannelKind::Power => 20.0,
    };
    let margin = step * 0.3;
    // A tolerance, so that 1.35 V with its margin is not taken one step up by a rounding error.
    let high = ((highest + margin) / step - 1e-9).ceil() * step;
    let low = match kind {
        ChannelKind::Temperature | ChannelKind::Voltage => {
            ((lowest - margin) / step + 1e-9).floor() * step
        }
        ChannelKind::Fan | ChannelKind::Current | ChannelKind::Power => 0.0,
    };
    let high = if high <= low { low + step } else { high };
    let label = |value: f64| match kind {
        ChannelKind::Temperature => words::axis_temperature(value),
        ChannelKind::Fan => words::axis_rpm(value),
        ChannelKind::Voltage => words::axis_volts(value),
        ChannelKind::Current => words::axis_amperes(value),
        ChannelKind::Power => words::axis_watts(value),
    };
    Some(AxisScale {
        low,
        high,
        low_label: label(low),
        high_label: label(high),
    })
}

/// The value of a readout's row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ReadoutValue {
    /// "37.1 °C", or "36.8 °C to 37.1 °C" for a point of ten seconds.
    Value(String),
    /// The sensor gave no value then.
    NoValue,
    /// Cautes was not open then.
    NotRecorded,
}

/// The readout at a point of the pinned graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Readout {
    /// "Now", "12 min 05 s ago", "About 2 min ago".
    pub(crate) title: String,
    /// A row per panel that draws a line: the sensor's name and its value then.
    pub(crate) rows: Vec<(String, ReadoutValue)>,
    /// "Cautes was not open", or "Lowest to highest in these 10 s".
    pub(crate) note: Option<String>,
}

/// The readout `points` points before now on a graph of `time`.
pub(crate) fn readout(
    panels: &[PinnedPanel],
    time: PinnedTime,
    points: usize,
    unit: TemperatureUnit,
) -> Readout {
    let step = time.range.step();
    let spanned = step > Duration::from_secs(1);
    let back = step.saturating_mul(u32::try_from(points).unwrap_or(u32::MAX));
    let unrecorded = back >= time.recorded;
    let format = |kind: ChannelKind, value: i64| match kind {
        ChannelKind::Temperature => run_words::temperature(value, unit),
        ChannelKind::Fan => words::axis_rpm(shown_value(kind, value, unit)),
        ChannelKind::Voltage => words::axis_volts(shown_value(kind, value, unit)),
        ChannelKind::Current => words::axis_amperes(shown_value(kind, value, unit)),
        ChannelKind::Power => words::axis_watts(shown_value(kind, value, unit)),
    };
    let rows = panels
        .iter()
        .filter(|panel| panel.note.is_none())
        .map(|panel| {
            if unrecorded {
                return (panel.name.clone(), ReadoutValue::NotRecorded);
            }
            let span = panel
                .values
                .len()
                .checked_sub(points + 1)
                .and_then(|index| panel.values.get(index).copied().flatten());
            let value = span.map_or(ReadoutValue::NoValue, |span| {
                ReadoutValue::Value(if span.low == span.high {
                    format(panel.kind, span.low)
                } else {
                    words::readout_range(
                        &format(panel.kind, span.low),
                        &format(panel.kind, span.high),
                    )
                })
            });
            (panel.name.clone(), value)
        })
        .collect();
    let note = if unrecorded {
        Some(words::readout_not_open())
    } else {
        spanned.then(words::readout_span)
    };
    Readout {
        title: words::readout_title(back, spanned),
        rows,
        note,
    }
}

/// The Processor card.
fn processor_view(input: &Input<'_>, sensors: &Sensors) -> ProcessorView {
    let snapshot = input.snapshot;
    let latest = input.feed.latest();
    let counters = match latest.map(|sample| &sample.counters) {
        Some(Reading::Value(counters)) => counters,
        Some(Reading::NoValue(_)) | None => &snapshot.counters,
    };
    let offer_derived = input.settings.derived().is_none()
        && matches!(
            derived::offer(sensors, &snapshot.power),
            Offer::Available { .. }
        );
    ProcessorView {
        map: map_view(input, sensors),
        facts: facts(input, counters),
        offer_derived,
    }
}

/// The map: every cell plain, with its clock; the core boxes with their temperature where the
/// processor has one per core.
fn map_view(input: &Input<'_>, sensors: &Sensors) -> MapView {
    let frame = input.map;
    let layout = &frame.layout;
    let clocks: BTreeMap<u32, u64> = match input.feed.latest().map(|sample| &sample.clocks) {
        Some(Reading::Value(clocks)) => Some(clocks),
        Some(Reading::NoValue(_)) | None => Some(&input.snapshot.clocks),
    }
    .and_then(|clocks| clocks.cpus.value())
    .map_or_else(Default::default, |cpus| {
        cpus.iter()
            .filter_map(|cpu| Some((cpu.id, cpu.current.value()?.khz)))
            .collect()
    });
    let two_kinds = !frame.efficiency().is_empty();
    let cells = layout
        .cells()
        .map(|(core, cell)| {
            let clock = clocks
                .get(&cell.cpu)
                .filter(|_| frame.has_clock)
                .map(|khz| map_words::clock_value(*khz));
            let tooltip = words::cell_tooltip(
                cell.cpu,
                core.core.core,
                cell.thread,
                clock.as_deref().filter(|_| layout.small),
            );
            let value = if layout.small {
                String::new()
            } else {
                clock.unwrap_or_default()
            };
            (
                cell.cpu,
                CellView {
                    state: CpuState::Idle,
                    value,
                    tooltip,
                },
            )
        })
        .collect();
    let cores = layout
        .cores()
        .map(|core| {
            let reading =
                frame
                    .core_temperatures
                    .get(&core.core)
                    .and_then(|id| match sensors.resolve(id) {
                        Resolution::Unique(channel) => channel.value.value().copied(),
                        Resolution::Ambiguous | Resolution::Missing => None,
                    });
            let long = reading.map(|value| run_words::temperature(value, input.unit));
            (
                core.core,
                CoreView {
                    temperature: reading
                        .map(|value| run_words::temperature_short(value, input.unit)),
                    rank: None,
                    mark: None,
                    tooltip: map_words::core_tooltip(
                        core.core.core,
                        core.kind.filter(|_| two_kinds),
                        long.as_deref(),
                        None,
                    ),
                },
            )
        })
        .collect::<BTreeMap<CoreRef, CoreView>>();
    MapView {
        heading: String::new(),
        caption: String::new(),
        switch: None,
        cells,
        cores,
        legend: Vec::new(),
        note: Some(words::map_note(
            frame.has_clock,
            frame.has_core_temperatures(),
        )),
    }
}

/// The facts of the Processor card, in order.
fn facts(input: &Input<'_>, counters: &Counters) -> Vec<FactRow> {
    let snapshot = input.snapshot;
    let mut facts = Vec::new();
    let driver = snapshot
        .clocks
        .cpus
        .value()
        .and_then(|cpus| cpus.iter().find_map(|cpu| cpu.driver.value().cloned()));
    facts.push(FactRow {
        fact: Fact::FrequencyDriver,
        value: driver.map_or_else(
            || Text::placeholder(words::not_exposed(), None),
            |driver| Text::value(driver, None),
        ),
    });
    if input.power_saver {
        facts.push(FactRow {
            fact: Fact::PowerMode,
            value: Text::value(words::power_saver(), None),
        });
    }
    if let Some(battery) = battery(input.power.unwrap_or(&snapshot.power)) {
        facts.push(FactRow {
            fact: Fact::Battery,
            value: Text::value(battery, None),
        });
    }
    if let Some(events) = throttle_events(input.map, counters) {
        facts.push(FactRow {
            fact: Fact::Throttling,
            value: Text::value(words::throttling(events), None),
        });
    }
    facts.push(FactRow {
        fact: Fact::MachineChecks,
        value: counters.interrupts.machine_check.value().map_or_else(
            || Text::placeholder(words::machine_checks_not_counted(), None),
            |count| Text::value(words::since_boot(*count), None),
        ),
    });
    let memory_errors = counters
        .edac
        .value()
        .filter(|controllers| !controllers.is_empty())
        .map(|controllers| {
            controllers
                .iter()
                .map(|controller| {
                    controller.corrected.value().copied().unwrap_or(0)
                        + controller.uncorrected.value().copied().unwrap_or(0)
                })
                .sum::<u64>()
        });
    facts.push(FactRow {
        fact: Fact::MemoryErrors,
        value: memory_errors.map_or_else(
            || Text::placeholder(words::memory_errors_not_reported(), None),
            |count| Text::value(words::since_boot(count), None),
        ),
    });
    facts
}

/// The battery row of a laptop; none without a system battery.
fn battery(power: &Power) -> Option<String> {
    let supplies = power.supplies.value()?;
    let battery = supplies.iter().find(|supply| supply.is_system_battery())?;
    let mains = supplies.iter().any(|supply| {
        supply.kind.value().map(String::as_str) == Some("Mains")
            && supply.online.value() == Some(&true)
    });
    let state = match battery.status.value().map(String::as_str) {
        Some("Charging") => BatteryState::Charging,
        Some("Discharging") => BatteryState::Discharging,
        Some("Not charging") => BatteryState::NotCharging,
        Some("Full") => BatteryState::Full,
        Some(_) | None => BatteryState::Unknown,
    };
    Some(words::battery(
        state,
        battery.capacity.value().copied(),
        mains,
    ))
}

/// The throttle events since boot, package and every core, where the processor counts them: the
/// package's count once, and each core's once (its first logical CPU).
fn throttle_events(frame: &MapFrame, counters: &Counters) -> Option<u64> {
    let throttle = counters.throttle.value()?;
    if !throttle.values().any(|cpu| cpu.value().is_some()) {
        return None;
    }
    let firsts: BTreeSet<u32> = frame
        .layout
        .cells()
        .filter(|(_, cell)| cell.thread != Some(Thread::Second))
        .map(|(_, cell)| cell.cpu)
        .collect();
    let cores: u64 = throttle
        .iter()
        .filter(|(cpu, _)| firsts.contains(cpu))
        .filter_map(|(_, counts)| counts.value())
        .map(|counts| counts.core_count)
        .sum();
    // Each package's count, read on every logical CPU of it, once.
    let packages: u64 = frame
        .layout
        .packages
        .iter()
        .map(|package| {
            package
                .groups
                .iter()
                .flat_map(|group| &group.cores)
                .flat_map(|core| &core.cells)
                .filter_map(|cell| {
                    throttle
                        .get(&cell.cpu)?
                        .value()?
                        .package_count
                        .value()
                        .copied()
                })
                .max()
                .unwrap_or(0)
        })
        .sum();
    Some(cores + packages)
}
