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

use engine::{
    safety::{self, Limit, LimitSource, Safety},
    state::{Layout, Phase, RunState},
    test::Kind,
};
use machine::sensors::{ChannelKind, SensorId};

use crate::{
    cpu_map::CoreKind,
    run::{Line, Snapshot},
    run_view_model::map::MapFrame,
    sensor_settings::SensorSettings,
    words::{
        format::TemperatureUnit,
        run::{
            cards::{self as words, MemoryValue, PowerNote},
            temperature,
        },
        setup::device_title,
    },
};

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
        named
    }

    /// The frame of the machine `snapshot` describes, for a run with the safety `safety`.
    pub(crate) fn new(snapshot: &machine::Snapshot, safety: &Safety) -> Self {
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
        // The one rule for the processor's power channel (machine::derived::eligible_power).
        let power = machine::derived::eligible_power(&snapshot.sensors).and_then(|id| {
            channels
                .iter()
                .find(|(_, channel)| channel.id.as_ref() == Some(id))
                .map(|(driver, channel)| (id.clone(), name(channel), device_title(driver)))
        });
        let has_sensors = !channels.is_empty();
        Self {
            package,
            reported: safety::reported_limit(&snapshot.sensors, &safety.temperatures),
            stop: safety.limit,
            power,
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
}

impl Part {
    fn value(label: String, value: String, line: String) -> Self {
        Self {
            label,
            value,
            placeholder: false,
            line,
        }
    }

    fn placeholder(label: String, value: String, line: String) -> Self {
        Self {
            label,
            value,
            placeholder: true,
            line,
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

/// The pinned sensors card, or the note of a machine without sensors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Pinned {
    /// The card: its caption and its hint.
    Card {
        /// "Last 5 minutes", "Whole run · highest value".
        caption: String,
        /// The hint with nothing pinned.
        hint: String,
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
    let Some((id, name, device)) = &frame.power else {
        // The derived power and its button come with M6's dialog.
        return Part::placeholder(
            label,
            words::not_measured(),
            words::power_not_measured(frame.power_note, false),
        );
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
            words::no_value_now(),
            words::power_sensor(name, device, done),
        ),
    }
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
        None => Part::placeholder(
            label(MemoryValue::UnderTest),
            words::not_started(),
            String::new(),
        ),
    };
    let locked = state.locked_bytes().map_or_else(
        || {
            Part::placeholder(
                label(MemoryValue::Locked),
                words::not_started(),
                String::new(),
            )
        },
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
            pattern_part(state, setup, preparing),
            throughput_part(state, preparing),
            errors,
            system_part(state),
        ],
    })
}

/// "Pattern test": the pattern the slowest thread runs and its round, all eight in Processor and
/// Memory, a placeholder while the memory is taken.
fn pattern_part(state: &RunState, setup: &engine::state::StepSetup, preparing: bool) -> Part {
    let label = words::memory_label(MemoryValue::PatternTest);
    if preparing {
        return Part::placeholder(label, words::not_started(), String::new());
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
        (None, _) | (Some(_), None) => {
            Part::placeholder(label, words::not_started(), String::new())
        }
    }
}

/// "Throughput" and what has moved; a placeholder while the memory is taken.
fn throughput_part(state: &RunState, preparing: bool) -> Part {
    let label = words::memory_label(MemoryValue::Throughput);
    match (state.memory(), preparing) {
        (Some(detail), false) => Part::value(
            label,
            words::throughput(detail.rate),
            words::moved(detail.bytes, state.phase() != Phase::Done),
        ),
        (Some(_), true) | (None, _) => {
            Part::placeholder(label, words::not_started(), words::moved(0, true))
        }
    }
}

/// "System memory": what is available, the swap and the pressure the memory worker last told.
fn system_part(state: &RunState) -> Part {
    let label = words::memory_label(MemoryValue::System);
    let Some(detail) = state.memory() else {
        return Part::placeholder(label, words::not_started(), String::new());
    };
    let Some(available) = detail.available_kib else {
        return Part::placeholder(label, words::not_started(), String::new());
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

/// The pinned sensors card, or the note of a machine without sensors.
pub(crate) fn pinned(frame: &CardsFrame, done: bool) -> Pinned {
    if frame.has_sensors {
        Pinned::Card {
            caption: words::pinned_caption(done),
            hint: words::nothing_pinned(),
        }
    } else {
        Pinned::NoSensors(words::no_sensors())
    }
}

#[cfg(test)]
mod tests;
