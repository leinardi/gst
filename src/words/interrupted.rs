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

//! The card for an interrupted run in words (ui.md 920 to 965).

use std::time::Duration;

use engine::{
    record::Loaded,
    state::{Interruption, Then, Verdict},
};
use jiff::{Timestamp, ZonedDateTime};
use serde_json::Value;

use crate::{
    i18n::gettext_f,
    sensor_settings::SensorSettings,
    words::{format, format::TemperatureUnit, kinds, run::cards::sensor_value},
};

/// The card's title.
pub(crate) fn title() -> String {
    gettextrs::gettext("The Last Test Did Not Finish")
}

/// What the run had found before the log ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Found {
    /// No error: the run is interrupted.
    Nothing,
    /// An error: the run is failed.
    AnError,
}

/// The card's text (ui.md 930 to 934).
pub(crate) fn text(run_title: &str, found: Found) -> String {
    let what = gettext_f(
        // Translators: {title} is the title of the test or the name of the sequence.
        "The machine froze or restarted while “{title}” was running. Cautes found its log when it started again.",
        &[("title", run_title)],
    );
    let meaning = match found {
        Found::Nothing => {
            gettextrs::gettext("For someone tuning a processor, that is a result too.")
        }
        Found::AnError => {
            gettextrs::gettext("It had already found an error, so the run is failed.")
        }
    };
    gettext_f(
        // Translators: two sentences of the card, one after the other.
        "{first} {second}",
        &[("first", &what), ("second", &meaning)],
    )
}

/// The label of the pair that names the run.
pub(crate) fn test_label() -> String {
    gettextrs::gettext("Test")
}

/// The value of the pair "Test": "Core by Core, started Today 14:05".
pub(crate) fn test_value(run_title: &str, started: Timestamp, now: &ZonedDateTime) -> String {
    gettext_f(
        // Translators: the run's title and when it started, as in "All Cores, started Today 14:05".
        "{title}, started {date}",
        &[
            ("title", run_title),
            ("date", &format::date(started, now, format::DateCase::Alone)),
        ],
    )
}

/// The label of the pair that says when the log ended.
pub(crate) fn log_ended_label() -> String {
    gettextrs::gettext("When the log ended")
}

/// The value of the pair "When the log ended": "17 min 40 s into the run".
pub(crate) fn log_ended_value(after: Duration) -> String {
    gettext_f(
        "{duration} into the run",
        &[("duration", &format::duration(after))],
    )
}

/// The label of the pair that says where the run was.
pub(crate) fn running_label() -> String {
    gettextrs::gettext("Running")
}

/// Where an interrupted run was, as its record tells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    /// The test's title.
    pub(crate) title: String,
    /// The step, from 1, and the steps, in a run of more than one step.
    pub(crate) step: Option<(usize, usize)>,
    /// What the step was doing.
    pub(crate) within: Within,
}

/// What a step was doing when its run was cut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Within {
    /// Nothing more to say: a test without turns or rounds.
    Nothing,
    /// A Core by Core turn.
    Turn {
        /// The core's number.
        core: u32,
        /// Its logical CPUs under test.
        cpus: Vec<u32>,
        /// The round, from 1, when the step is set to more than one.
        round: Option<u64>,
        /// The time into the turn.
        into_turn: Duration,
    },
    /// A memory round, from 1.
    MemoryRound(u64),
}

/// The value of the pair "Running" (ui.md 938 to 944): "Core by Core (step 2 of 4), Core 7 (CPUs 7
/// and 23) in round 2, 2 min 40 s into its turn".
pub(crate) fn running_value(place: &Place) -> String {
    let mut value = match place.step {
        Some((step, steps)) => gettext_f(
            // Translators: a step of a sequence, as in "Core by Core (step 2 of 4)".
            "{title} (step {step} of {steps})",
            &[
                ("title", &place.title),
                ("step", &step.to_string()),
                ("steps", &steps.to_string()),
            ],
        ),
        None => place.title.clone(),
    };
    match &place.within {
        Within::Nothing => {}
        Within::Turn {
            core,
            cpus,
            round,
            into_turn,
        } => {
            value = gettext_f(
                // Translators: the core of a Core by Core turn, as in "Core by Core, Core 7 (CPUs 7
                // and 23)".
                "{place}, {core} ({cpus})",
                &[
                    ("place", &value),
                    ("core", &format::cores(&[*core])),
                    ("cpus", &format::cpus(cpus)),
                ],
            );
            if let Some(round) = round {
                value = gettext_f(
                    // Translators: the round of a turn, as in "Core 7 (CPU 7) in round 2".
                    "{place} in round {round}",
                    &[("place", &value), ("round", &round.to_string())],
                );
            }
            value = gettext_f(
                // Translators: how far into its turn a core was, as in "…, 2 min 40 s into its turn".
                "{place}, {duration} into its turn",
                &[
                    ("place", &value),
                    ("duration", &format::duration(*into_turn)),
                ],
            );
        }
        Within::MemoryRound(round) => {
            value = gettext_f(
                // Translators: the round of a memory test, as in "Memory, round 2".
                "{place}, round {round}",
                &[("place", &value), ("round", &round.to_string())],
            );
        }
    }
    value
}

/// The label of a last value: "Last Tctl" (ui.md 946 to 953).
pub(crate) fn last_label(name: &str) -> String {
    gettext_f(
        // Translators: the last value of a sensor before the log ended, as in "Last Tctl".
        "Last {name}",
        &[("name", name)],
    )
}

/// The name of one core's clock: "Core 5 clock".
pub(crate) fn core_clock(core: u32) -> String {
    gettext_f(
        // Translators: {core} is "Core 5".
        "{core} clock",
        &[("core", &format::cores(&[core]))],
    )
}

/// The name of the mean of the cores' clocks.
pub(crate) fn mean_clock() -> String {
    gettextrs::gettext("Mean clock")
}

/// A clock in GHz with two decimals: "4.68 GHz".
pub(crate) fn clock(khz: u64) -> String {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a clock is shown to 10 MHz, far coarser than the precision lost"
    )]
    let ghz = khz as f64 / 1_000_000.0;
    gettext_f("{value} GHz", &[("value", &format::decimal(ghz, 2))])
}

/// A voltage with three decimals: "1.333 V".
pub(crate) fn voltage(millivolts: i64) -> String {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a voltage is shown to the millivolt, far coarser than the precision lost"
    )]
    let volts = millivolts as f64 / 1000.0;
    gettext_f("{value} V", &[("value", &format::decimal(volts, 3))])
}

/// The card of an interrupted run in words: its text and its pairs of label and value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Card {
    /// The text under the title.
    pub(crate) text: String,
    /// The pairs, in order; a value the record lacks leaves its pair out.
    pub(crate) pairs: Vec<(String, String)>,
    /// Whether the run had already found an error, so its badge is Failed's (rule 47).
    pub(crate) failed: bool,
}

/// The card of the interrupted run `loaded`, its dates relative to `now` and its temperatures in
/// `unit` (ui.md 926 to 970). The pairs are those the record holds: the test, when the log ended,
/// where the run was, and the last package temperature, clock and core voltage of its checkpoint,
/// named as the machine named the sensors in the record's snapshot, then its pinned sensors, by
/// the user's `names` where they renamed them.
pub(crate) fn card(
    loaded: &Loaded,
    now: &ZonedDateTime,
    unit: TemperatureUnit,
    names: &SensorSettings,
) -> Card {
    let info = &loaded.info;
    let (interruption, found) = match loaded
        .state
        .outcome()
        .map(|outcome| (&outcome.verdict, &outcome.then))
    {
        Some((Verdict::Interrupted(interruption), _)) => (Some(interruption), Found::Nothing),
        Some((Verdict::Failed, Some(Then::Interrupted(interruption)))) => {
            (Some(interruption), Found::AnError)
        }
        Some((Verdict::Failed, _)) => (None, Found::AnError),
        _ => (None, Found::Nothing),
    };
    let started =
        Timestamp::from_millisecond(i64::try_from(info.started_unix_ms).unwrap_or(i64::MAX))
            .unwrap_or(Timestamp::UNIX_EPOCH);
    let mut pairs = vec![(test_label(), test_value(&info.title, started, now))];
    if let Some(after) = interruption
        .map(|interruption| interruption.after)
        .or(loaded.last_at)
    {
        pairs.push((log_ended_label(), log_ended_value(after)));
    }
    let place = interruption.and_then(|interruption| place(loaded, interruption));
    if let Some(place) = &place {
        pairs.push((running_label(), running_value(place)));
    }
    if let Some(checkpoint) = &loaded.last {
        if let Some(temperature) = checkpoint.temperature {
            #[expect(
                clippy::cast_precision_loss,
                reason = "a temperature in millidegrees is far inside f64's exact integers"
            )]
            let celsius = temperature as f64 / 1000.0;
            let name = temperature_name(loaded).unwrap_or_else(package_temperature);
            pairs.push((last_label(&name), format::temperature(celsius, unit)));
        }
        if let Some(khz) = checkpoint.clock_khz {
            let name = match place.as_ref().map(|place| &place.within) {
                Some(Within::Turn { core, .. }) => core_clock(*core),
                _ => mean_clock(),
            };
            pairs.push((last_label(&name), clock(khz)));
        }
        if let Some(millivolts) = checkpoint.core_voltage {
            let name = core_voltage_name(&info.snapshot).unwrap_or_else(core_voltage);
            pairs.push((last_label(&name), voltage(millivolts)));
        }
        for (id, value) in &checkpoint.pinned {
            let channel = channel_of(&info.snapshot, id);
            let Some(kind) = channel.and_then(channel_kind) else {
                continue;
            };
            let name = names
                .name(id)
                .map(str::to_owned)
                .or_else(|| channel.and_then(channel_name))
                .unwrap_or_else(|| id.channel.clone());
            pairs.push((last_label(&name), sensor_value(kind, *value, unit)));
        }
    }
    Card {
        text: text(&info.title, found),
        pairs,
        failed: matches!(found, Found::AnError),
    }
}

/// Where the run was, from the record's setup and the place of its interruption.
fn place(loaded: &Loaded, interruption: &Interruption) -> Option<Place> {
    place_in(&loaded.info.setup, interruption)
}

/// Where a run of `setup` was when `interruption` cut it: the verdict of a run that froze tells
/// it too.
pub(crate) fn place_in(setup: &engine::state::Setup, interruption: &Interruption) -> Option<Place> {
    let steps = &setup.steps;
    let step = interruption.place.step.unwrap_or(0);
    let title = kinds::title(steps.get(step)?.kind);
    let within = match &interruption.place.turn {
        Some(turn) => Within::Turn {
            core: turn.core.core,
            cpus: turn.cpus.clone(),
            // The record does not keep how many rounds the step was set to: a round after the
            // first says there was more than one.
            round: (turn.round > 0).then_some(turn.round + 1),
            into_turn: turn.into_turn,
        },
        None => Within::Nothing,
    };
    Some(Place {
        title,
        step: (steps.len() > 1).then_some((step + 1, steps.len())),
        within,
    })
}

/// The name of the package temperature when no sensor names it.
fn package_temperature() -> String {
    gettextrs::gettext("package temperature")
}

/// The name of the core voltage when no sensor names it.
fn core_voltage() -> String {
    gettextrs::gettext("core voltage")
}

/// The value of a reading in a snapshot's JSON (`{"value": …}`).
fn reading(value: &Value) -> Option<&Value> {
    value.get("value")
}

/// Every hwmon channel of a snapshot's JSON.
fn channels(snapshot: &Value) -> impl Iterator<Item = &Value> {
    snapshot
        .get("sensors")
        .and_then(|sensors| sensors.get("devices"))
        .and_then(reading)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|device| device.get("channels").and_then(reading)?.as_array())
        .flatten()
}

/// A channel's label, or its file name ("temp1") when it has none.
fn channel_name(channel: &Value) -> Option<String> {
    channel
        .get("label")
        .and_then(reading)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| {
            let id = channel.get("id")?;
            id.get("channel")?.as_str().map(str::to_owned)
        })
}

/// The name of the run's package temperature sensor: the first the record watched.
fn temperature_name(loaded: &Loaded) -> Option<String> {
    let watched = loaded.info.safety.temperatures.first()?;
    channel_of(&loaded.info.snapshot, watched).and_then(channel_name)
}

/// The first channel of a snapshot's JSON that `id` names.
fn channel_of<'snapshot>(
    snapshot: &'snapshot Value,
    id: &machine::sensors::SensorId,
) -> Option<&'snapshot Value> {
    channels(snapshot).find(|channel| {
        channel.get("id").is_some_and(|found| {
            found.get("driver").and_then(Value::as_str) == Some(id.driver.as_str())
                && found.get("device").and_then(Value::as_str) == Some(id.device.as_str())
                && found.get("channel").and_then(Value::as_str) == Some(id.channel.as_str())
        })
    })
}

/// A channel's kind in a snapshot's JSON.
fn channel_kind(channel: &Value) -> Option<machine::sensors::ChannelKind> {
    use machine::sensors::ChannelKind;
    match channel.get("kind")?.as_str()? {
        "temperature" => Some(ChannelKind::Temperature),
        "fan" => Some(ChannelKind::Fan),
        "voltage" => Some(ChannelKind::Voltage),
        "current" => Some(ChannelKind::Current),
        "power" => Some(ChannelKind::Power),
        _ => None,
    }
}

/// The name of the first voltage sensor labelled "Core", the one the checkpoint reads.
fn core_voltage_name(snapshot: &Value) -> Option<String> {
    channels(snapshot)
        .filter(|channel| channel.get("kind").and_then(Value::as_str) == Some("voltage"))
        .filter_map(|channel| {
            channel
                .get("label")
                .and_then(reading)
                .and_then(Value::as_str)
        })
        .find(|label| label.contains("Core"))
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_and_text() {
        // ui.md 929 to 934.
        assert_eq!(title(), "The Last Test Did Not Finish");
        assert_eq!(
            text("Core by Core", Found::Nothing),
            "The machine froze or restarted while “Core by Core” was running. Cautes found its log when it started again. For someone tuning a processor, that is a result too."
        );
        assert_eq!(
            text("All Cores", Found::AnError),
            "The machine froze or restarted while “All Cores” was running. Cautes found its log when it started again. It had already found an error, so the run is failed."
        );
    }

    #[test]
    fn pairs() {
        // ui.md 935 to 953.
        assert_eq!(test_label(), "Test");
        assert_eq!(log_ended_label(), "When the log ended");
        assert_eq!(running_label(), "Running");
        let now: ZonedDateTime = "2025-12-03T15:00[Europe/Berlin]"
            .parse()
            .expect("a valid date");
        let started: ZonedDateTime = "2025-12-03T14:05[Europe/Berlin]"
            .parse()
            .expect("a valid date");
        assert_eq!(
            test_value("Core by Core", started.timestamp(), &now),
            "Core by Core, started Today 14:05"
        );
        assert_eq!(
            log_ended_value(Duration::from_secs(17 * 60 + 40)),
            "17 min 40 s into the run"
        );
        assert_eq!(
            log_ended_value(Duration::from_secs(30 * 60 + 30)),
            "30 min 30 s into the run"
        );
        assert_eq!(last_label("Tctl"), "Last Tctl");
        assert_eq!(last_label(&core_clock(5)), "Last Core 5 clock");
        assert_eq!(last_label(&mean_clock()), "Last Mean clock");
        assert_eq!(clock(4_680_000), "4.68 GHz");
        assert_eq!(voltage(1333), "1.333 V");
    }

    #[test]
    fn where_the_run_was() {
        // ui.md 938 to 944.
        let turn = |core, cpus: &[u32], round| Within::Turn {
            core,
            cpus: cpus.to_vec(),
            round,
            into_turn: Duration::from_secs(160),
        };
        let place = |step, within| Place {
            title: "Core by Core".to_owned(),
            step,
            within,
        };
        assert_eq!(
            running_value(&place(Some((2, 4)), turn(7, &[7, 23], Some(2)))),
            "Core by Core (step 2 of 4), Core 7 (CPUs 7 and 23) in round 2, 2 min 40 s into its turn"
        );
        assert_eq!(
            running_value(&place(None, turn(5, &[5, 21], None))),
            "Core by Core, Core 5 (CPUs 5 and 21), 2 min 40 s into its turn"
        );
        assert_eq!(
            running_value(&place(None, turn(4, &[4], None))),
            "Core by Core, Core 4 (CPU 4), 2 min 40 s into its turn"
        );
        let memory = Place {
            title: "Memory".to_owned(),
            step: None,
            within: Within::MemoryRound(2),
        };
        assert_eq!(running_value(&memory), "Memory, round 2");
        let all_cores = Place {
            title: "All Cores".to_owned(),
            step: None,
            within: Within::Nothing,
        };
        assert_eq!(running_value(&all_cores), "All Cores");
    }
}
