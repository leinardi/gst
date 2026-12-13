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

//! The memory card, the package card and the pinned sensors card as plain data (ui.md 1885 to
//! 1989), from the run's state, its samples and the machine it runs on, without a display.

use std::collections::BTreeMap;

use std::time::Duration;

use engine::{
    record::{PowerSource, RunSensors, Why},
    safety::{self, Limit, LimitSource, Safety},
    state::{Layout, Phase, RunState},
    test::Kind,
};
use machine::{
    derived,
    sensors::{ChannelKind, SensorId},
};

use crate::{
    cpu_map::CoreKind,
    run::{Line, Snapshot},
    run_view_model::{graph, map::MapFrame},
    sensor_names::{self, Named},
    sensor_settings::SensorSettings,
    sensors_view_model::format_value,
    words::{
        format::TemperatureUnit,
        run::{
            cards::{self as words, MemoryValue, PowerNote},
            temperature,
        },
        sensors::derived_power,
        setup::device_title,
    },
};

/// How many columns a sparkline of the pinned sensors card has.
pub(crate) const SPARK_COLUMNS: usize = 60;

/// The time a live sparkline shows.
const SPARK_LIVE: Duration = Duration::from_mins(5);

/// What the cards of a run are drawn on, made once a run with its outline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CardsFrame {
    /// The processor's package temperatures (the channels of the preferred label: "Package id",
    /// "Tdie", "Tctl"; else every channel of the processor) and their names.
    pub(crate) package: Vec<(SensorId, String)>,
    /// The limit the processor reports.
    pub(crate) reported: Option<i64>,
    /// The stop temperature in force for the run.
    pub(crate) stop: Option<Limit>,
    /// A real power sensor: its identity, its name and its device's title.
    pub(crate) power: Option<(SensorId, String, String)>,
    /// The derived power the run measures.
    pub(crate) derived: Option<DerivedFrame>,
    /// Whether derived power could have been set up for the run and was not.
    pub(crate) derivable: bool,
    /// The run's pinned sensors, in the order they were pinned.
    pub(crate) pinned: Vec<PinnedFrame>,
    /// What the machine says of its power where no sensor measures it.
    pub(crate) power_note: PowerNote,
    /// Whether the processor counts its throttling (B, C).
    pub(crate) counts_throttling: bool,
    /// Whether the machine has any sensor.
    pub(crate) has_sensors: bool,
    /// The memory free when the run started, in bytes.
    pub(crate) free_bytes: Option<u64>,
}

impl CardsFrame {
    /// The frame with the user's names for its sensors (rule 5): the package's and the power
    /// sensor's. A name is the user's at the time the card is drawn, so a rename shows at once.
    pub(crate) fn named(&self, settings: &SensorSettings) -> Self {
        let mut named = self.clone();
        for (id, name) in &mut named.package {
            if let Some(user) = settings.name(id) {
                user.clone_into(name);
            }
        }
        if let Some((id, name, _)) = &mut named.power
            && let Some(user) = settings.name(id)
        {
            user.clone_into(name);
        }
        if let Some(derived) = &mut named.derived {
            derived.current = derived.current.named(settings);
            derived.voltage = derived.voltage.named(settings);
            derived.name = settings.name(&derived::sensor_id()).map(str::to_owned);
        }
        let inputs = named.derived.as_ref().map(DerivedFrame::inputs);
        for pinned in &mut named.pinned {
            if pinned.line == Line::Derived {
                pinned.name = named
                    .derived
                    .as_ref()
                    .and_then(|derived| derived.name.clone())
                    .unwrap_or_else(derived_power);
                pinned.device = inputs.clone().unwrap_or_default();
            } else if let Some(user) = settings.name(&pinned.id) {
                user.clone_into(&mut pinned.name);
            }
        }
        named
    }

    /// The frame of the machine `snapshot` describes, for a run with the safety `safety` and the
    /// sensors `sensors` (rule 4).
    pub(crate) fn new(snapshot: &machine::Snapshot, safety: &Safety, sensors: &RunSensors) -> Self {
        let channels: Vec<(String, &machine::sensors::Channel)> = snapshot
            .sensors
            .devices
            .value()
            .into_iter()
            .flatten()
            .flat_map(|device| {
                let driver = device.driver.value().cloned().unwrap_or_default();
                device
                    .channels
                    .value()
                    .into_iter()
                    .flatten()
                    .map(move |channel| (driver.clone(), channel))
            })
            .collect();
        let name = |channel: &machine::sensors::Channel| {
            channel.label.value().cloned().unwrap_or_else(|| {
                let prefix = match channel.kind {
                    ChannelKind::Temperature => "temp",
                    ChannelKind::Fan => "fan",
                    ChannelKind::Voltage => "in",
                    ChannelKind::Current => "curr",
                    ChannelKind::Power => "power",
                };
                format!("{prefix}{}", channel.index)
            })
        };
        let processor: Vec<(SensorId, String, Option<String>)> = channels
            .iter()
            .filter(|(_, channel)| channel.kind == ChannelKind::Temperature)
            .filter_map(|(_, channel)| {
                let id = channel.id.as_ref()?;
                safety
                    .temperatures
                    .contains(id)
                    .then(|| (id.clone(), name(channel), channel.label.value().cloned()))
            })
            .collect();
        let preferred = safety::PACKAGE_LABELS.iter().find_map(|wanted| {
            let found: Vec<(SensorId, String)> = processor
                .iter()
                .filter(|(_, _, label)| {
                    label
                        .as_deref()
                        .is_some_and(|label| label.starts_with(wanted))
                })
                .map(|(id, name, _)| (id.clone(), name.clone()))
                .collect();
            (!found.is_empty()).then_some(found)
        });
        let package = preferred.unwrap_or_else(|| {
            processor
                .iter()
                .map(|(id, name, _)| (id.clone(), name.clone()))
                .collect()
        });
        // The run's power source, decided at its start (machine::derived::eligible_power).
        let power = match &sensors.power {
            PowerSource::Measured(id) => channels
                .iter()
                .find(|(_, channel)| channel.id.as_ref() == Some(id))
                .map(|(driver, channel)| (id.clone(), name(channel), device_title(driver))),
            PowerSource::Derived(_) | PowerSource::NotMeasured(_) => None,
        };
        let derived = match &sensors.power {
            PowerSource::Derived(pair) => Some(DerivedFrame {
                current: Named::of(&snapshot.sensors, &pair.current),
                voltage: Named::of(&snapshot.sensors, &pair.voltage),
                name: None,
            }),
            PowerSource::Measured(_) | PowerSource::NotMeasured(_) => None,
        };
        let pinned = pinned_frames(&snapshot.sensors, &sensors.pinned, derived.as_ref());
        let has_sensors = !channels.is_empty();
        Self {
            package,
            reported: safety::reported_limit(&snapshot.sensors, &safety.temperatures),
            stop: safety.limit,
            power,
            derived,
            derivable: sensors.power == PowerSource::NotMeasured(Why::Derivable),
            pinned,
            power_note: power_note(&snapshot.power, has_sensors),
            counts_throttling: snapshot
                .counters
                .throttle
                .value()
                .is_some_and(|throttle| throttle.values().any(|core| core.value().is_some())),
            has_sensors,
            free_bytes: snapshot
                .memory
                .info
                .value()
                .and_then(|info| info.available_bytes),
        }
    }

    /// The limit the temperature bar runs to: the user's stop when it is the one in force, else
    /// the limit the processor reports, else a stop in force; none without either.
    fn bar_limit(&self) -> Option<Limit> {
        match (self.stop, self.reported) {
            (
                Some(
                    stop @ Limit {
                        source: LimitSource::User,
                        ..
                    },
                ),
                _,
            ) => Some(stop),
            (_, Some(millidegrees)) => Some(Limit {
                millidegrees,
                source: LimitSource::Reported,
            }),
            (stop, None) => stop,
        }
    }
}

/// The derived power of a run: its inputs, as the snapshot and the user name them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DerivedFrame {
    /// The current input.
    pub(crate) current: Named,
    /// The voltage input.
    pub(crate) voltage: Named,
    /// The user's name for the derived power, if any.
    pub(crate) name: Option<String>,
}

impl DerivedFrame {
    /// "CPU VRM Output Current (curr1) × CPU Core Voltage (in0)".
    pub(crate) fn inputs(&self) -> String {
        sensor_names::pair_text(&self.current, &self.voltage)
    }

    /// Its name: the user's, else "Derived power".
    pub(crate) fn name(&self) -> String {
        self.name.clone().unwrap_or_else(derived_power)
    }
}

/// A pinned sensor of a run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PinnedFrame {
    /// Its identity.
    pub(crate) id: SensorId,
    /// The series that follows it.
    pub(crate) line: Line,
    /// Its kind.
    pub(crate) kind: ChannelKind,
    /// Its name.
    pub(crate) name: String,
    /// Its device's title; for the derived power, its inputs.
    pub(crate) device: String,
}

/// The run's pinned sensors `pinned` on a machine whose sensors are `sensors`; the derived
/// power only with `derived`.
fn pinned_frames(
    sensors: &machine::sensors::Sensors,
    pinned: &[SensorId],
    derived: Option<&DerivedFrame>,
) -> Vec<PinnedFrame> {
    let derived_id = derived::sensor_id();
    pinned
        .iter()
        .filter_map(|id| {
            if *id == derived_id {
                let derived = derived?;
                return Some(PinnedFrame {
                    id: id.clone(),
                    line: Line::Derived,
                    kind: ChannelKind::Power,
                    name: derived.name(),
                    device: derived.inputs(),
                });
            }
            let named = Named::of(sensors, id);
            let kind = named.kind?;
            Some(PinnedFrame {
                id: id.clone(),
                line: Line::Sensor(kind, id.clone()),
                kind,
                name: named.name,
                device: named.device,
            })
        })
        .collect()
}

/// What a machine says of its power: a laptop (a system battery) tells the limits of its
/// processor package, the short one first when it has two; a machine without sensors says so.
fn power_note(power: &machine::power::Power, has_sensors: bool) -> PowerNote {
    if !has_sensors {
        return PowerNote::NoSensors;
    }
    if safety::on_battery(power).is_none() {
        return PowerNote::NoSensor;
    }
    let package = power.zones.value().into_iter().flatten().find(|zone| {
        zone.name
            .value()
            .is_some_and(|name| name.starts_with("package"))
            && zone.enabled.value().copied() != Some(false)
    });
    let limit = |wanted: &str| {
        package
            .and_then(|zone| zone.constraints.value())
            .into_iter()
            .flatten()
            .find(|constraint| constraint.name.value().is_some_and(|name| name == wanted))
            .and_then(|constraint| constraint.limit_uw.value().copied())
            .and_then(|limit| i64::try_from(limit).ok())
    };
    match (limit("short_term"), limit("long_term")) {
        (Some(short), Some(long)) if short != long => PowerNote::Limits(short, long),
        (Some(limit), _) | (None, Some(limit)) => PowerNote::Limit(limit),
        (None, None) => PowerNote::NoSensor,
    }
}

/// A labelled value of a card: a label, a value or a placeholder, and a dimmed line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Part {
    /// The dimmed label.
    pub(crate) label: String,
    /// The value, or the placeholder that says why there is none.
    pub(crate) value: String,
    /// Whether the value is a placeholder.
    pub(crate) placeholder: bool,
    /// The dimmed line under it; empty: none.
    pub(crate) line: String,
    /// A tag beside the label: "Derived".
    pub(crate) tag: Option<String>,
    /// A button under the line: its label and the action it activates.
    pub(crate) button: Option<(String, &'static str)>,
}

/// The action that opens the Derived Power dialog.
pub(crate) const DERIVED_POWER_ACTION: &str = "win.derived-power";

impl Part {
    const fn value(label: String, value: String, line: String) -> Self {
        Self {
            label,
            value,
            placeholder: false,
            line,
            tag: None,
            button: None,
        }
    }

    const fn placeholder(label: String, value: String, line: String) -> Self {
        Self {
            label,
            value,
            placeholder: true,
            line,
            tag: None,
            button: None,
        }
    }

    /// The same with `tag` beside its label.
    fn with_tag(self, tag: String) -> Self {
        Self {
            tag: Some(tag),
            ..self
        }
    }

    /// The same with a button `label` that activates `action`.
    fn with_button(self, label: String, action: &'static str) -> Self {
        Self {
            button: Some((label, action)),
            ..self
        }
    }
}

/// The temperature bar: how full, whether near the limit, and its scale.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Bar {
    /// From 0 to 1, from 20 °C to the limit.
    pub(crate) fraction: f64,
    /// Within 5 °C of the limit while live.
    pub(crate) warning: bool,
    /// "20°".
    pub(crate) low: String,
    /// "Limit 100°", "Stop at 95°".
    pub(crate) high: String,
}

/// The package card.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PackageCard {
    /// "Package", "Package During the Run".
    pub(crate) heading: String,
    /// The temperature, its caption under the large value.
    pub(crate) temperature: Part,
    /// The bar, to a real limit.
    pub(crate) bar: Option<Bar>,
    /// The limit sentence; none without a temperature sensor.
    pub(crate) sentence: Option<String>,
    /// The clock.
    pub(crate) clock: Part,
    /// "Clock against its peak", where it is shown.
    pub(crate) peak: Option<Part>,
    /// The power.
    pub(crate) power: Part,
    /// The throttling, where the processor counts it.
    pub(crate) throttling: Option<Part>,
}

/// The memory card.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MemoryCard {
    /// "Taken 15.0 GiB of 30.0 GiB" and how full, while the memory is taken.
    pub(crate) taking: Option<(String, f64)>,
    /// The six values, in order.
    pub(crate) values: Vec<Part>,
}

/// A row of the pinned sensors card.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PinnedRow {
    /// The sensor's name.
    pub(crate) name: String,
    /// Its device's title; for the derived power, its inputs.
    pub(crate) device: String,
    /// Its value now, or its highest in a result; or "No value right now".
    pub(crate) value: String,
    /// Whether the value is a placeholder.
    pub(crate) placeholder: bool,
    /// Its sparkline: per column, the lowest and the highest value scaled from 0 (the lowest
    /// shown) to 1 (the highest), none where there is no value.
    pub(crate) spark: Vec<Option<(f64, f64)>>,
}

/// The pinned sensors card, or the note of a machine without sensors.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Pinned {
    /// The card: its caption, its hint and its rows.
    Card {
        /// "Last 5 minutes", "Whole run · highest value".
        caption: String,
        /// The hint with nothing pinned.
        hint: String,
        /// A row per pinned sensor, in the order they were pinned.
        rows: Vec<PinnedRow>,
    },
    /// The note.
    NoSensors(String),
}

/// What the cards show of the run.
pub(crate) struct CardsInput<'input> {
    /// The run's state.
    pub(crate) state: &'input RunState,
    /// The latest reduced samples.
    pub(crate) snapshot: &'input Snapshot,
    /// The size each step tests, in bytes, for the steps that test memory.
    pub(crate) memory_bytes: Option<u64>,
    /// The unit of temperatures.
    pub(crate) unit: TemperatureUnit,
}

/// The package card of the run.
pub(crate) fn package_card(
    frame: &CardsFrame,
    map: &MapFrame,
    input: &CardsInput<'_>,
) -> PackageCard {
    let state = input.state;
    let done = state.phase() == Phase::Done;
    PackageCard {
        heading: words::package_heading(done),
        temperature: temperature_part(frame, input, done),
        bar: bar(frame, input, done),
        sentence: (!frame.package.is_empty())
            .then(|| words::limit_sentence(frame.reported, frame.stop, input.unit)),
        clock: clock_part(map, input.snapshot, done),
        peak: peak_part(frame, map, input, done),
        power: power_part(frame, input.snapshot, done),
        throttling: frame.counts_throttling.then(|| {
            let throttled = input.snapshot.throttled.unwrap_or_default();
            let (value, line) = words::throttling(throttled.events, throttled.time);
            Part::value(words::throttling_label(), value, line)
        }),
    }
}

/// The package temperature now, or its highest and its average on a finished run, with the
/// name of the sensor that tells it.
fn package_reading(
    frame: &CardsFrame,
    snapshot: &Snapshot,
    done: bool,
) -> Option<(i64, i64, String)> {
    frame
        .package
        .iter()
        .filter_map(|(id, name)| {
            let line = Line::Sensor(ChannelKind::Temperature, id.clone());
            if done {
                let statistic = snapshot.statistics.get(&line)?;
                Some((statistic.max, statistic.average(), name.clone()))
            } else {
                let now = *snapshot.latest.get(&line)?;
                Some((now, now, name.clone()))
            }
        })
        .max_by_key(|(value, _, _)| *value)
}

fn temperature_part(frame: &CardsFrame, input: &CardsInput<'_>, done: bool) -> Part {
    let label = words::temperature_label();
    if frame.package.is_empty() {
        return Part::placeholder(label, words::not_measured(), words::no_temperature_sensor());
    }
    match package_reading(frame, input.snapshot, done) {
        Some((value, average, name)) => Part::value(
            label,
            temperature(value, input.unit),
            if done {
                words::temperature_highest(&name, average, input.unit)
            } else {
                words::temperature_now(&name)
            },
        ),
        None => Part::placeholder(label, words::not_measured(), String::new()),
    }
}

fn bar(frame: &CardsFrame, input: &CardsInput<'_>, done: bool) -> Option<Bar> {
    if frame.package.is_empty() {
        return None;
    }
    let limit = frame.bar_limit()?;
    let value =
        package_reading(frame, input.snapshot, done).map_or(words::SCALE_LOW, |reading| reading.0);
    #[expect(
        clippy::cast_precision_loss,
        reason = "temperatures in millidegrees, far below the precision of a f64"
    )]
    let fraction =
        (value - words::SCALE_LOW) as f64 / (limit.millidegrees - words::SCALE_LOW).max(1) as f64;
    Some(Bar {
        fraction: fraction.clamp(0.0, 1.0),
        warning: !done && value >= limit.millidegrees - 5000,
        low: words::scale_low(input.unit),
        high: words::scale_high(limit, input.unit),
    })
}

/// The mean clock now, of the performance and of the efficiency cores on a processor with both.
fn kinds_now(map: &MapFrame, snapshot: &Snapshot) -> Option<(u64, u64)> {
    let mut sums: BTreeMap<bool, (u64, u64)> = BTreeMap::new();
    for (core, cell) in map.layout.cells() {
        let efficiency = match core.kind {
            Some(CoreKind::Efficiency) => true,
            Some(CoreKind::Performance) => false,
            None => return None,
        };
        if let Some(khz) = snapshot.cpus.get(&cell.cpu).and_then(|cpu| cpu.clock_khz) {
            let sum = sums.entry(efficiency).or_default();
            sum.0 += khz;
            sum.1 += 1;
        }
    }
    let mean = |efficiency| {
        sums.get(&efficiency)
            .and_then(|(sum, count)| sum.checked_div(*count))
    };
    Some((mean(false)?, mean(true)?))
}

fn clock_part(map: &MapFrame, snapshot: &Snapshot, done: bool) -> Part {
    let label = words::clock_label();
    let statistic = snapshot.statistics.get(&Line::MeanClock);
    let (true, Some(statistic)) = (map.has_clock, statistic) else {
        return Part::placeholder(label, words::not_known(), words::no_clock_information());
    };
    let highest = u64::try_from(statistic.max).unwrap_or(0);
    if done {
        let mean = u64::try_from(statistic.average()).unwrap_or(0);
        return Part::value(
            label,
            words::clock_value(mean, None),
            words::clock_line(false, highest, true),
        );
    }
    let now = snapshot
        .latest
        .get(&Line::MeanClock)
        .and_then(|mean| u64::try_from(*mean).ok())
        .unwrap_or(0);
    match kinds_now(map, snapshot) {
        Some((performance, efficiency)) => Part::value(
            label,
            words::clock_value(performance, Some(efficiency)),
            words::clock_line(true, highest, false),
        ),
        None => Part::value(
            label,
            words::clock_value(now, None),
            words::clock_line(false, highest, false),
        ),
    }
}

/// "Clock against its peak" (rule 29): on a machine that counts no throttling and tells clocks,
/// while the current step loads every core at once and has started.
fn peak_part(
    frame: &CardsFrame,
    map: &MapFrame,
    input: &CardsInput<'_>,
    done: bool,
) -> Option<Part> {
    let state = input.state;
    if frame.counts_throttling || !map.has_clock {
        return None;
    }
    let step = state
        .step()
        .or_else(|| state.steps().len().checked_sub(1))?;
    let kind = state.setup().steps.get(step)?.kind;
    let loads = matches!(
        kind,
        Kind::AllCores | Kind::Cooling | Kind::ProcessorAndMemory
    );
    if !loads || state.phase() == Phase::Preparing {
        return None;
    }
    let peak = u64::try_from(input.snapshot.statistics.get(&Line::MeanClock)?.max).ok()?;
    let clock = if done {
        u64::try_from(input.snapshot.step_clock?.average()).ok()?
    } else {
        u64::try_from(*input.snapshot.latest.get(&Line::MeanClock)?).ok()?
    };
    Some(Part::value(
        words::peak_label(),
        words::peak_value(clock, peak),
        words::peak_line(clock, peak, done),
    ))
}

fn power_part(frame: &CardsFrame, snapshot: &Snapshot, done: bool) -> Part {
    let label = words::power_label();
    if let Some(derived) = &frame.derived {
        return derived_part(derived, snapshot, done);
    }
    let Some((id, name, device)) = &frame.power else {
        let part = Part::placeholder(
            label,
            words::not_measured(),
            words::power_not_measured(frame.power_note, frame.derivable),
        );
        return if frame.derivable {
            part.with_button(words::set_up_derived(), DERIVED_POWER_ACTION)
        } else {
            part
        };
    };
    let line = Line::Sensor(ChannelKind::Power, id.clone());
    let value = if done {
        snapshot
            .statistics
            .get(&line)
            .map(crate::run::Statistic::average)
    } else {
        snapshot.latest.get(&line).copied()
    };
    match value {
        Some(microwatts) => Part::value(
            label,
            words::watts(microwatts),
            words::power_sensor(name, device, done),
        ),
        None => Part::placeholder(
            label,
            words::no_value(done),
            words::power_sensor(name, device, done),
        ),
    }
}

/// "Power" with the derived power: now while live, the average when done; "No value right now"
/// while an input has none, "Not recorded for this run" when done without a value.
fn derived_part(derived: &DerivedFrame, snapshot: &Snapshot, done: bool) -> Part {
    let label = words::power_label();
    let value = if done {
        snapshot
            .statistics
            .get(&Line::Derived)
            .map(crate::run::Statistic::average)
    } else {
        snapshot.latest.get(&Line::Derived).copied()
    };
    let inputs = words::derived_inputs(
        derived.name.as_deref(),
        &derived.current.input_text(),
        &derived.voltage.input_text(),
    );
    let line = words::derived_line(&inputs, done);
    let part = match value {
        Some(microwatts) => Part::value(label, words::watts(microwatts), line),
        None => Part::placeholder(label, words::no_value(done), line),
    };
    part.with_tag(words::derived_tag())
        .with_button(words::change_derived(), DERIVED_POWER_ACTION)
}

/// The memory card, when the current step tests memory.
pub(crate) fn memory_card(frame: &CardsFrame, input: &CardsInput<'_>) -> Option<MemoryCard> {
    let state = input.state;
    let step = state
        .step()
        .or_else(|| state.steps().len().checked_sub(1))?;
    let setup = state.setup().steps.get(step)?;
    if !matches!(setup.kind, Kind::Memory | Kind::ProcessorAndMemory) {
        return None;
    }
    let preparing = state.phase() == Phase::Preparing;
    // A finished run's record that told none of a value has it as not recorded, not as waiting.
    let missing = || {
        if state.phase() == Phase::Done {
            words::not_recorded()
        } else {
            words::not_started()
        }
    };
    let label = words::memory_label;
    let under_test = match input.memory_bytes {
        Some(size) => Part::value(
            label(MemoryValue::UnderTest),
            crate::words::format::size(size),
            frame
                .free_bytes
                .map(words::free_when_started)
                .unwrap_or_default(),
        ),
        None => Part::placeholder(label(MemoryValue::UnderTest), missing(), String::new()),
    };
    let locked = state.locked_bytes().map_or_else(
        || Part::placeholder(label(MemoryValue::Locked), missing(), String::new()),
        |locked| {
            Part::value(
                label(MemoryValue::Locked),
                crate::words::format::size(locked),
                words::locked_line(),
            )
        },
    );
    let memory_errors = state.counts().memory;
    let errors = Part::value(
        label(MemoryValue::Errors),
        words::errors(memory_errors),
        if memory_errors > 0 {
            words::see_below()
        } else {
            String::new()
        },
    );
    Some(MemoryCard {
        taking: preparing
            .then(|| state.preparing())
            .flatten()
            .map(|(taken, size)| {
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "a share of memory taken, shown as a bar"
                )]
                let fraction = taken as f64 / size.max(1) as f64;
                (words::taken(taken, size), fraction.clamp(0.0, 1.0))
            }),
        values: vec![
            under_test,
            locked,
            pattern_part(state, setup, preparing, &missing()),
            throughput_part(state, preparing, &missing()),
            errors,
            system_part(state, &missing()),
        ],
    })
}

/// "Pattern test": the pattern the slowest thread runs and its round, all eight in Processor and
/// Memory, a placeholder (`missing`) while the memory is taken or when the record told none.
fn pattern_part(
    state: &RunState,
    setup: &engine::state::StepSetup,
    preparing: bool,
    missing: &str,
) -> Part {
    let label = words::memory_label(MemoryValue::PatternTest);
    if preparing {
        return Part::placeholder(label, missing.to_owned(), String::new());
    }
    if setup.kind == Kind::ProcessorAndMemory {
        return Part::value(label, words::all_eight(), String::new());
    }
    let (patterns, rounds) = match &setup.layout {
        Some(Layout::Memory {
            patterns, rounds, ..
        }) => (patterns.as_slice(), *rounds),
        Some(Layout::Selected { .. } | Layout::CoreByCore { .. }) | None => (&[][..], None),
    };
    let detail = state.memory();
    let test = detail.as_ref().and_then(|detail| detail.test);
    let position = test.and_then(|test| patterns.iter().position(|pattern| *pattern == test));
    let round = detail.as_ref().and_then(|detail| detail.round);
    match (test, position) {
        (Some(test), Some(position)) => Part::value(
            label,
            words::pattern_test(position + 1, patterns.len(), test),
            round
                .map(|round| words::round(round + 1, rounds))
                .unwrap_or_default(),
        ),
        (None, _) | (Some(_), None) => Part::placeholder(label, missing.to_owned(), String::new()),
    }
}

/// "Throughput" and what has moved; a placeholder (`missing`) while the memory is taken, with
/// nothing moved yet, or when the record told none, without a line.
fn throughput_part(state: &RunState, preparing: bool, missing: &str) -> Part {
    let label = words::memory_label(MemoryValue::Throughput);
    match (state.memory(), preparing) {
        (Some(detail), false) => Part::value(
            label,
            words::throughput(detail.rate),
            words::moved(detail.bytes, state.phase() != Phase::Done),
        ),
        (Some(_), true) | (None, _) => Part::placeholder(
            label,
            missing.to_owned(),
            if state.phase() == Phase::Done {
                String::new()
            } else {
                words::moved(0, true)
            },
        ),
    }
}

/// "System memory": what is available, the swap and the pressure the memory worker last told.
fn system_part(state: &RunState, missing: &str) -> Part {
    let label = words::memory_label(MemoryValue::System);
    let Some(detail) = state.memory() else {
        return Part::placeholder(label, missing.to_owned(), String::new());
    };
    let Some(available) = detail.available_kib else {
        return Part::placeholder(label, missing.to_owned(), String::new());
    };
    Part::value(
        label,
        words::available(available),
        words::swap(
            detail.swap_used_kib.unwrap_or(0),
            detail.swap_total_kib.unwrap_or(0),
            detail.pressure.unwrap_or(0.0),
        ),
    )
}

/// The pinned sensors card, or the note of a machine without sensors: a row per pinned sensor
/// with its value now and the last five minutes while live, its highest and the whole run when
/// `done`.
pub(crate) fn pinned(frame: &CardsFrame, input: &CardsInput<'_>, done: bool) -> Pinned {
    if !frame.has_sensors {
        return Pinned::NoSensors(words::no_sensors());
    }
    let snapshot = input.snapshot;
    let rows = frame
        .pinned
        .iter()
        .map(|pinned| {
            let value = if done {
                snapshot
                    .statistics
                    .get(&pinned.line)
                    .map(|statistic| statistic.max)
            } else {
                snapshot.latest.get(&pinned.line).copied()
            };
            let (value, placeholder) = match value {
                Some(value) => (format_value(pinned.kind, value, input.unit), false),
                None => (words::no_value(done), true),
            };
            PinnedRow {
                name: pinned.name.clone(),
                device: pinned.device.clone(),
                value,
                placeholder,
                spark: spark(snapshot, &pinned.line, done),
            }
        })
        .collect();
    Pinned::Card {
        caption: words::pinned_caption(done),
        hint: words::nothing_pinned(),
        rows,
    }
}

/// The sparkline of `line`: the last five minutes while live, the whole run when `done`, each
/// column scaled between the lowest and the highest value shown.
fn spark(snapshot: &Snapshot, line: &Line, done: bool) -> Vec<Option<(f64, f64)>> {
    let Some(series) = snapshot.lines.get(line) else {
        return Vec::new();
    };
    let to = snapshot.elapsed.max(Duration::from_secs(1));
    let from = if done {
        Duration::ZERO
    } else {
        to.saturating_sub(SPARK_LIVE)
    };
    let columns = graph::reduce(series, from, to, SPARK_COLUMNS);
    let lowest = columns.iter().flatten().map(|(min, _)| *min).min();
    let highest = columns.iter().flatten().map(|(_, max)| *max).max();
    let (Some(lowest), Some(highest)) = (lowest, highest) else {
        return Vec::new();
    };
    #[expect(
        clippy::cast_precision_loss,
        reason = "a sensor's values, far below 2^52, scaled for a drawing"
    )]
    let scaled = |value: i64| {
        if highest == lowest {
            0.5
        } else {
            (value - lowest) as f64 / (highest - lowest) as f64
        }
    };
    columns
        .into_iter()
        .map(|column| column.map(|(min, max)| (scaled(min), scaled(max))))
        .collect()
}

#[cfg(test)]
mod tests;
