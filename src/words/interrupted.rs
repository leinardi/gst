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

use jiff::{Timestamp, ZonedDateTime};

use crate::{i18n::gettext_f, words::format};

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
        "The machine froze or restarted while “{title}” was running. GST found its log when it started again.",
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_and_text() {
        // ui.md 929 to 934.
        assert_eq!(title(), "The Last Test Did Not Finish");
        assert_eq!(
            text("Core by Core", Found::Nothing),
            "The machine froze or restarted while “Core by Core” was running. GST found its log when it started again. For someone tuning a processor, that is a result too."
        );
        assert_eq!(
            text("All Cores", Found::AnError),
            "The machine froze or restarted while “All Cores” was running. GST found its log when it started again. It had already found an error, so the run is failed."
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
