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

//! Sequences in words: names, the subtitles of their rows, the summaries of their steps and the
//! total line of the sequence page (ui.md 1084 to 1091, 1419 to 1455).

use std::time::Duration;

use engine::{
    sequence::{BuiltIn, MAX_NAME_CHARS, Sequence, SequenceEstimate},
    test::{Length, LoadPattern, MemorySize, Options, Test},
};

use crate::{
    i18n::{gettext_f, ngettext_f},
    words::{format, kinds},
};

/// The sequence's name: a built-in one's translated, the user's as they wrote it.
pub(crate) fn name(sequence: &Sequence) -> String {
    match sequence.built_in() {
        Some(BuiltIn::QuickCheck) => gettextrs::gettext("Quick Check"),
        Some(BuiltIn::Overnight) => gettextrs::gettext("Overnight"),
        Some(BuiltIn::UndervoltCheck) => gettextrs::gettext("Undervolt Check"),
        None => sequence.name().to_owned(),
    }
}

/// The subtitle of the sequence's row: "Built in · All Cores, Memory · about 12 min" (ui.md 1085
/// to 1091). Unavailable steps keep their titles; `estimate` leaves them out.
pub(crate) fn subtitle(sequence: &Sequence, estimate: &SequenceEstimate) -> String {
    let steps = steps(sequence);
    let length = if runs_nothing(sequence, estimate) {
        gettextrs::gettext("not available on this machine")
    } else {
        match estimate.total {
            Some(total) => format::about(total),
            None => gettextrs::gettext("until stopped"),
        }
    };
    if sequence.built_in().is_some() {
        gettext_f(
            // Translators: the subtitle of a built-in sequence, as in "Built in · All Cores, Memory ·
            // about 12 min".
            "Built in · {steps} · {length}",
            &[("steps", &steps), ("length", &length)],
        )
    } else {
        gettext_f(
            // Translators: the subtitle of a sequence, as in "All Cores, Memory · about 12 min".
            "{steps} · {length}",
            &[("steps", &steps), ("length", &length)],
        )
    }
}

/// The subtitle of a sequence's row while the machine is read, without its length: "Built in · All
/// Cores, Memory" (ui.md, "Loading").
pub(crate) fn subtitle_without_length(sequence: &Sequence) -> String {
    let steps = steps(sequence);
    if sequence.built_in().is_some() {
        gettext_f(
            // Translators: the subtitle of a built-in sequence while the machine is read, as in
            // "Built in · All Cores, Memory".
            "Built in · {steps}",
            &[("steps", &steps)],
        )
    } else {
        steps
    }
}

/// The titles of a sequence's steps, and how often it repeats them: "All Cores, Memory, repeated 2
/// times".
fn steps(sequence: &Sequence) -> String {
    let titles: Vec<String> = sequence
        .steps()
        .iter()
        .map(|step| kinds::title(step.kind()))
        .collect();
    let mut steps = titles.join(&gettextrs::gettext(", "));
    let repeat = u64::from(sequence.repeat().get());
    if repeat > 1 {
        steps = ngettext_f(
            // Translators: the steps of a sequence and how often it runs through them.
            "{steps}, repeated {n} time",
            "{steps}, repeated {n} times",
            repeat,
            &[("steps", &steps), ("n", &repeat.to_string())],
        );
    }
    steps
}

/// Whether no step of the sequence can run here: every step is skipped, so there is no estimate.
fn runs_nothing(sequence: &Sequence, estimate: &SequenceEstimate) -> bool {
    estimate.skipped >= sequence.steps().len()
}

/// The fixed times a step's summary names in minutes: the Quick Check's 10 and the 15 of the row
/// "Run".
const NAMED_MINUTES: [u64; 2] = [10, 15];
/// A name that another sequence already has, numbered (rule 19): "Overnight (2)", the name
/// shortened so that the numbered one stays within [`MAX_NAME_CHARS`].
pub(crate) fn numbered_name(name: &str, number: u32) -> String {
    let numbered = |name: &str| {
        gettext_f(
            // Translators: a sequence's name made unique, as in "Overnight (2)".
            "{name} ({n})",
            &[("name", name), ("n", &number.to_string())],
        )
    };
    let room = MAX_NAME_CHARS.saturating_sub(numbered("").chars().count());
    let shortened: String = name.chars().take(room).collect();
    numbered(shortened.trim_end())
}

/// The name a sequence gets when its name is left empty and it never had one (rule 19).
pub(crate) fn fallback_name() -> String {
    gettextrs::gettext("Sequence")
}

/// The fixed times a step's summary names in hours: the 1 and 8 of the row "Run".
const NAMED_HOURS: [u64; 2] = [1, 8];

/// What a step runs (ui.md 1444 to 1452): "1 round, 3 min per core", "4 rounds, 30.0 GiB".
/// `planned_memory` is the amount the plan gives a memory step that sets none, in bytes.
pub(crate) fn step_summary(test: &Test, planned_memory: Option<u64>) -> String {
    let length = length(test);
    match test.options() {
        Options::CoreByCore { cores, .. } => {
            let summary = gettext_f(
                // Translators: a Core by Core step, as in "1 round, 3 min per core".
                "{length}, {time} per core",
                &[
                    ("length", &length),
                    (
                        "time",
                        &format::duration(cores.time_on_each_core.duration()),
                    ),
                ],
            );
            match cores.load {
                LoadPattern::Steady => summary,
                LoadPattern::LoadAndIdle => gettext_f(
                    // Translators: a Core by Core step under a load pattern, as in "1 round, 2 min
                    // per core, load and idle".
                    "{summary}, load and idle",
                    &[("summary", &summary)],
                ),
                LoadPattern::RapidLoadAndIdle => gettext_f(
                    // Translators: as in "1 round, 2 min per core, rapid load and idle".
                    "{summary}, rapid load and idle",
                    &[("summary", &summary)],
                ),
            }
        }
        Options::Memory(memory) => memory_summary(
            &length,
            memory.size.map(MemorySize::bytes).or(planned_memory),
        ),
        Options::AllCores(_)
        | Options::ProcessorDiagnostic { .. }
        | Options::Cooling { .. }
        | Options::ProcessorAndMemory { .. } => length,
    }
}

/// How long a test runs, the start of its step's summary: "1 hour", "4 rounds", "Until stopped",
/// or a cooling step's whole summary.
pub(crate) fn length(test: &Test) -> String {
    match (test.options(), test.length()) {
        (Options::Cooling { maximum, .. }, _) => gettext_f(
            // Translators: the summary of a cooling step; {maximum} is a number of minutes.
            "Until the temperatures settle, at most {maximum} min",
            &[("maximum", &maximum.get().to_string())],
        ),
        (_, Length::UntilStopped) => gettextrs::gettext("Until stopped"),
        (_, Length::Rounds(rounds)) => {
            let rounds = u64::from(rounds.get());
            ngettext_f(
                "{n} round",
                "{n} rounds",
                rounds,
                &[("n", &rounds.to_string())],
            )
        }
        (_, Length::Minutes(minutes)) => time(u64::from(minutes.get())),
    }
}

/// A step's length with its amount of memory, when known.
fn memory_summary(length: &str, bytes: Option<u64>) -> String {
    match bytes {
        Some(bytes) => gettext_f(
            // Translators: a memory step, as in "4 rounds, 30.0 GiB".
            "{length}, {amount}",
            &[("length", length), ("amount", &format::size(bytes))],
        ),
        None => length.to_owned(),
    }
}

/// A fixed time of a step: "10 minutes", "1 hour", "8 hours", otherwise the duration format.
fn time(minutes: u64) -> String {
    if NAMED_MINUTES.contains(&minutes) {
        return ngettext_f(
            "{n} minute",
            "{n} minutes",
            minutes,
            &[("n", &minutes.to_string())],
        );
    }
    let hours = minutes / 60;
    if minutes.is_multiple_of(60) && NAMED_HOURS.contains(&hours) {
        return ngettext_f("{n} hour", "{n} hours", hours, &[("n", &hours.to_string())]);
    }
    format::duration(Duration::from_secs(minutes * 60))
}

/// The caption under a step of the sequence page: its summary and " · about {estimate}" when it
/// has an end, or "Not available on this machine: skipped" (ui.md 1423 to 1425).
pub(crate) fn step_caption(summary: &str, estimate: Option<Duration>) -> String {
    match estimate {
        Some(estimate) => gettext_f(
            // Translators: a step's summary and its estimate, as in "10 minutes · about 10 min".
            "{summary} · {estimate}",
            &[("summary", summary), ("estimate", &format::about(estimate))],
        ),
        None => summary.to_owned(),
    }
}

/// The caption of a step whose test is unavailable here.
pub(crate) fn step_skipped() -> String {
    gettextrs::gettext("Not available on this machine: skipped")
}

/// The total line of the sequence page (ui.md 1429 to 1435): "About 2 h 04 min in all, 2 times
/// through. One step is skipped on this machine."
pub(crate) fn total(sequence: &Sequence, estimate: &SequenceEstimate) -> String {
    if runs_nothing(sequence, estimate) {
        return gettextrs::gettext("No step of this sequence can run on this machine.");
    }
    let repeat = u64::from(sequence.repeat().get());
    let line = match estimate.total {
        None => gettextrs::gettext("Runs until stopped: the last step has no end."),
        Some(total) if repeat > 1 => ngettext_f(
            "About {estimate} in all, {n} time through.",
            "About {estimate} in all, {n} times through.",
            repeat,
            &[
                ("estimate", &format::estimate(total)),
                ("n", &repeat.to_string()),
            ],
        ),
        Some(total) => gettext_f(
            "About {estimate} in all.",
            &[("estimate", &format::estimate(total))],
        ),
    };
    if estimate.skipped == 0 {
        return line;
    }
    let skipped = estimate.skipped as u64;
    let note = ngettext_f(
        // Translators: {n} is the number of steps; it may be used in every form, also in the
        // singular where the language's first form covers more numbers than 1.
        "One step is skipped on this machine.",
        "{n} steps are skipped on this machine.",
        skipped,
        &[("n", &skipped.to_string())],
    );
    gettext_f(
        // Translators: two sentences of the total line, one after the other.
        "{first} {second}",
        &[("first", &line), ("second", &note)],
    )
}

#[cfg(test)]
mod tests {
    use engine::{
        sequence::{OnFailure, Repeat},
        test::{
            ComputationSize, CoolingMaximum, CoreByCoreOptions, CoreOrder, CoreTime,
            InstructionSet, Kind, Minutes, Processor, Rounds, SettleSensor,
        },
    };

    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    fn secs(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    fn core_by_core(rounds: u64, seconds_on_each_core: u64, order: CoreOrder) -> Test {
        Test::new(
            Length::Rounds(Rounds::new(rounds).expect("valid rounds")),
            Options::CoreByCore {
                size: ComputationSize::default(),
                instruction_set: InstructionSet::default(),
                cores: CoreByCoreOptions {
                    time_on_each_core: CoreTime::from_secs(seconds_on_each_core)
                        .expect("a valid time on each core"),
                    order,
                    ..CoreByCoreOptions::default()
                },
            },
        )
        .expect("a valid test")
    }

    fn minutes(kind: Kind, minutes: u64) -> Test {
        Test::default_for(kind)
            .with_length(Length::Minutes(
                Minutes::new(minutes).expect("valid minutes"),
            ))
            .expect("a valid length")
    }

    /// The prototype's sample sequence (ui.md 1113).
    fn curve_tuning() -> Sequence {
        let all_cores = Test::new(
            Length::Minutes(Minutes::new(15).expect("valid minutes")),
            Options::AllCores(Processor {
                size: ComputationSize::Small,
                ..Processor::default()
            }),
        )
        .expect("a valid test");
        Sequence::new(
            "Curve Tuning",
            vec![
                core_by_core(1, 120, CoreOrder::PreferredFirst),
                all_cores,
                minutes(Kind::ProcessorDiagnostic, 15),
            ],
            Repeat::new(2).expect("a valid repeat"),
            OnFailure::Stop,
        )
        .expect("a valid sequence")
    }

    fn estimate(total: Option<Duration>, skipped: usize) -> SequenceEstimate {
        SequenceEstimate { total, skipped }
    }

    #[test]
    fn numbered_names_stay_within_the_longest_name() {
        assert_eq!(numbered_name("Overnight", 2), "Overnight (2)");
        assert_eq!(fallback_name(), "Sequence");
        let long = "x".repeat(MAX_NAME_CHARS);
        let numbered = numbered_name(&long, 12);
        assert_eq!(numbered.chars().count(), MAX_NAME_CHARS);
        assert!(numbered.ends_with("x (12)"));
    }

    #[test]
    fn built_in_names_are_translated_and_the_users_kept() {
        assert_eq!(name(&Sequence::quick_check()), "Quick Check");
        assert_eq!(name(&Sequence::overnight()), "Overnight");
        assert_eq!(name(&curve_tuning()), "Curve Tuning");
    }

    #[test]
    fn subtitles() {
        // ui.md 1085 to 1091, estimates rounded to whole minutes (rule 3).
        assert_eq!(
            subtitle(
                &Sequence::quick_check(),
                &estimate(Some(secs(12 * 60 + 11)), 0)
            ),
            "Built in · All Cores, Memory · about 12 min"
        );
        assert_eq!(
            subtitle(
                &Sequence::overnight(),
                &estimate(Some(secs(3 * 3600 + 44 * 60)), 0)
            ),
            "Built in · All Cores, Core by Core, Memory, Processor and Memory · about 3 h 44 min"
        );
        assert_eq!(
            subtitle(&curve_tuning(), &estimate(Some(secs(2 * 3600 + 4 * 60)), 0)),
            "Core by Core, All Cores, Processor Diagnostic, repeated 2 times · about 2 h 04 min"
        );
        // On E the unavailable step keeps its title and is left out of the estimate.
        assert_eq!(
            subtitle(&curve_tuning(), &estimate(Some(secs(38 * 60)), 1)),
            "Core by Core, All Cores, Processor Diagnostic, repeated 2 times · about 38 min"
        );
        let endless = Sequence::new(
            "Soak",
            vec![
                Test::default_for(Kind::AllCores)
                    .with_length(Length::UntilStopped)
                    .expect("a valid length"),
            ],
            Repeat::ONCE,
            OnFailure::GoOn,
        )
        .expect("a valid sequence");
        assert_eq!(
            subtitle(&endless, &estimate(None, 0)),
            "All Cores · until stopped"
        );
    }

    #[test]
    fn step_summaries() {
        // ui.md 1444 to 1455.
        let quick = Sequence::quick_check();
        assert_eq!(step_summary(&quick.steps()[0], None), "10 minutes");
        assert_eq!(
            step_summary(&quick.steps()[1], Some(30 * GIB)),
            "1 round, 30.0 GiB"
        );
        let overnight = Sequence::overnight();
        let summaries: Vec<String> = overnight
            .steps()
            .iter()
            .map(|step| step_summary(step, Some(30 * GIB)))
            .collect();
        assert_eq!(
            summaries,
            [
                "1 hour",
                "2 rounds, 3 min per core",
                "4 rounds, 30.0 GiB",
                "1 hour"
            ]
        );
        let tuning = curve_tuning();
        assert_eq!(
            step_summary(&tuning.steps()[0], None),
            "1 round, 2 min per core"
        );
        assert_eq!(step_summary(&tuning.steps()[1], None), "15 minutes");
        assert_eq!(
            step_summary(&core_by_core(1, 150, CoreOrder::InSequence), None),
            "1 round, 2 min 30 s per core"
        );
        let mut patterned = core_by_core(1, 120, CoreOrder::InSequence);
        for (pattern, words) in [
            (
                LoadPattern::LoadAndIdle,
                "1 round, 2 min per core, load and idle",
            ),
            (
                LoadPattern::RapidLoadAndIdle,
                "1 round, 2 min per core, rapid load and idle",
            ),
        ] {
            let Options::CoreByCore {
                size,
                instruction_set,
                cores,
            } = patterned.options().clone()
            else {
                panic!("a Core by Core test");
            };
            patterned = patterned
                .with_options(Options::CoreByCore {
                    size,
                    instruction_set,
                    cores: CoreByCoreOptions {
                        load: pattern,
                        ..cores
                    },
                })
                .expect("valid options");
            assert_eq!(step_summary(&patterned, None), words);
        }
        assert_eq!(step_summary(&minutes(Kind::AllCores, 480), None), "8 hours");
        assert_eq!(step_summary(&minutes(Kind::AllCores, 120), None), "2 h");
        assert_eq!(
            step_summary(&minutes(Kind::AllCores, 95), None),
            "1 h 35 min"
        );
        let endless = Test::default_for(Kind::Memory)
            .with_length(Length::UntilStopped)
            .expect("a valid length");
        assert_eq!(step_summary(&endless, None), "Until stopped");
        let cooling = Test::new(
            Length::UntilStopped,
            Options::Cooling {
                maximum: CoolingMaximum::DEFAULT,
                settle: SettleSensor::Automatic,
            },
        )
        .expect("a valid test");
        assert_eq!(
            step_summary(&cooling, None),
            "Until the temperatures settle, at most 45 min"
        );
        // A memory step without a known amount says only its length.
        assert_eq!(step_summary(&quick.steps()[1], None), "1 round");
    }

    #[test]
    fn step_captions() {
        // ui.md 1423 to 1425 and 1454 to 1455.
        assert_eq!(
            step_caption("10 minutes", Some(secs(600))),
            "10 minutes · about 10 min"
        );
        assert_eq!(
            step_caption("2 rounds, 3 min per core", Some(secs(3600 + 36 * 60))),
            "2 rounds, 3 min per core · about 1 h 36 min"
        );
        assert_eq!(step_caption("Until stopped", None), "Until stopped");
        assert_eq!(step_skipped(), "Not available on this machine: skipped");
    }

    #[test]
    fn a_sequence_with_no_step_available_has_no_estimate() {
        // ui.md 1086 to 1092 and 1429 to 1436: on E, a sequence of the Processor Diagnostic alone.
        let diagnostic = Sequence::new(
            "Diagnostic Only",
            vec![minutes(Kind::ProcessorDiagnostic, 15)],
            Repeat::ONCE,
            OnFailure::GoOn,
        )
        .expect("a valid sequence");
        let nothing = estimate(Some(Duration::ZERO), 1);
        assert_eq!(
            subtitle(&diagnostic, &nothing),
            "Processor Diagnostic · not available on this machine"
        );
        assert_eq!(
            total(&diagnostic, &nothing),
            "No step of this sequence can run on this machine."
        );
    }

    #[test]
    fn total_lines() {
        // ui.md 1429 to 1435.
        let tuning = curve_tuning();
        assert_eq!(
            total(&tuning, &estimate(Some(secs(2 * 3600 + 4 * 60)), 0)),
            "About 2 h 04 min in all, 2 times through."
        );
        assert_eq!(
            total(&tuning, &estimate(Some(secs(38 * 60)), 1)),
            "About 38 min in all, 2 times through. One step is skipped on this machine."
        );
        assert_eq!(
            total(&tuning, &estimate(Some(secs(38 * 60)), 2)),
            "About 38 min in all, 2 times through. 2 steps are skipped on this machine."
        );
        assert_eq!(
            total(
                &Sequence::quick_check(),
                &estimate(Some(secs(12 * 60 + 11)), 0)
            ),
            "About 12 min in all."
        );
        assert_eq!(
            total(&Sequence::quick_check(), &estimate(None, 0)),
            "Runs until stopped: the last step has no end."
        );
    }
}
