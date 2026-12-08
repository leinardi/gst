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

//! The verdict card (ui.md 1688 to 1742), the safety stops (2280 to 2298) and the other reasons a
//! run is aborted, and what the window says when a run cannot start or its record is not saved.

use std::time::Duration;

use engine::{
    safety::LimitSource,
    state::{AbortReason, Outcome, Then, Verdict},
    supervisor::{Abort, ErrorKind, SafetyStop, StopReason},
};
use jiff::{Timestamp, ZonedDateTime};

use super::{
    Glyph, Tone,
    header::{Tally, capitalised, failure_parts},
};
use crate::{
    i18n::{gettext_f, ngettext_f},
    words::{
        format::{self, DateCase, TemperatureUnit},
        interrupted::{self, Place},
    },
};

/// The verdict's badge: its glyph and colour.
pub(crate) fn look(verdict: &Verdict) -> (Glyph, Tone) {
    match verdict {
        Verdict::Passed => (Glyph::Check, Tone::Success),
        Verdict::Failed => (Glyph::Cross, Tone::Error),
        Verdict::Stopped => (Glyph::Square, Tone::Neutral),
        Verdict::Aborted(_) => (Glyph::Exclamation, Tone::Warning),
        Verdict::Interrupted(_) => (Glyph::BrokenLine, Tone::Warning),
    }
}

/// The verdict's title: "Passed", "Aborted: Temperature Limit".
pub(crate) fn title(verdict: &Verdict) -> String {
    match verdict {
        Verdict::Passed => gettextrs::gettext("Passed"),
        Verdict::Failed => gettextrs::gettext("Failed"),
        Verdict::Stopped => gettextrs::gettext("Stopped"),
        Verdict::Aborted(reason) => gettext_f(
            // Translators: an aborted run, as in "Aborted: Temperature Limit".
            "Aborted: {reason}",
            &[("reason", &short_reason(*reason))],
        ),
        Verdict::Interrupted(_) => gettextrs::gettext("Interrupted"),
    }
}

/// The short reason of an abort, in the verdict's title and the notification (ui.md 2288 to
/// 2298; the engine's reasons and "Nothing Verified" settled in M4b).
pub(crate) fn short_reason(reason: AbortReason) -> String {
    match reason {
        AbortReason::Safety(stop) => safety_reason(stop),
        AbortReason::Engine(Abort::NotStarted) => gettextrs::gettext("Engine Not Started"),
        AbortReason::Engine(Abort::GuardFailed) => gettextrs::gettext("Supervisor Failed"),
        AbortReason::Engine(Abort::ShortOfMemory) => gettextrs::gettext("Short of Memory"),
        AbortReason::Engine(Abort::WorkerEnd) => gettextrs::gettext("Worker Did Not Exit"),
        AbortReason::NothingVerified => gettextrs::gettext("Nothing Verified"),
    }
}

/// The short reason of a safety stop: "Temperature Limit".
pub(crate) fn safety_reason(stop: SafetyStop) -> String {
    match stop {
        SafetyStop::Temperature { .. } => gettextrs::gettext("Temperature Limit"),
        SafetyStop::Battery => gettextrs::gettext("Switched to Battery"),
        SafetyStop::ShortOfMemory => gettextrs::gettext("Short of Memory"),
    }
}

/// The short reason of a safety stop in lower case, inside the event "Safety stop: …".
pub(crate) fn safety_reason_lower(stop: SafetyStop) -> String {
    match stop {
        SafetyStop::Temperature { .. } => gettextrs::gettext("temperature limit"),
        SafetyStop::Battery => gettextrs::gettext("switched to battery"),
        SafetyStop::ShortOfMemory => gettextrs::gettext("short of memory"),
    }
}

/// The sentence of an abort; `at` is when it happened, into the run (the battery's sentence names
/// it). A temperature is stored as a number and shown in `unit` (rule 4).
pub(crate) fn reason_sentence(reason: AbortReason, at: Duration, unit: TemperatureUnit) -> String {
    match reason {
        AbortReason::Safety(stop) => safety_sentence(stop, at, unit),
        AbortReason::Engine(Abort::NotStarted) => {
            gettextrs::gettext("The engine could not be started.")
        }
        AbortReason::Engine(Abort::GuardFailed) => {
            gettextrs::gettext("The engine’s supervisor process failed.")
        }
        AbortReason::Engine(Abort::ShortOfMemory) => gettextrs::gettext(
            "The memory test gave its memory back: the system ran short of memory.",
        ),
        AbortReason::Engine(Abort::WorkerEnd) => {
            gettextrs::gettext("The memory worker reported its end but did not exit.")
        }
        AbortReason::NothingVerified => gettextrs::gettext(
            "The test ran to its end, but its engine verified no result, so it proves nothing.",
        ),
    }
}

/// The sentence of a safety stop (ui.md 2287 to 2298).
pub(crate) fn safety_sentence(stop: SafetyStop, at: Duration, unit: TemperatureUnit) -> String {
    match stop {
        SafetyStop::Temperature { reached, limit } => {
            let reached = super::temperature(reached, unit);
            match limit.source {
                LimitSource::Reported => gettext_f(
                    // Translators: {temperature} is like "90.1 °C".
                    "The processor reached {temperature}, its own reported limit.",
                    &[("temperature", &reached)],
                ),
                LimitSource::User => gettext_f(
                    // Translators: {temperature} is like "90.1 °C".
                    "The processor reached {temperature}, the limit set in Preferences.",
                    &[("temperature", &reached)],
                ),
            }
        }
        SafetyStop::Battery => gettext_f(
            // Translators: {duration} is like "23 min".
            "The laptop switched to battery {duration} into the run.",
            &[("duration", &format::duration(at))],
        ),
        SafetyStop::ShortOfMemory => gettextrs::gettext(
            "The system ran short of memory during the memory test: it started swapping.",
        ),
    }
}

/// What the verdict's sentence needs beside the outcome.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Facts<'facts> {
    /// The errors.
    pub(crate) tally: Tally,
    /// Each core with a processor error, by number, and the first kind seen on it, in order.
    pub(crate) cores: &'facts [(u32, ErrorKind)],
    /// Where an interrupted run was, when its record tells.
    pub(crate) place: Option<&'facts Place>,
    /// The unit of temperatures.
    pub(crate) unit: TemperatureUnit,
}

/// The verdict's sentence (ui.md 1699 to 1729).
pub(crate) fn sentence(outcome: &Outcome, facts: &Facts<'_>) -> String {
    match &outcome.verdict {
        Verdict::Passed => passed(outcome),
        Verdict::Failed => {
            let mut sentence = failed(facts);
            if let Some(then) = &outcome.then {
                sentence.push_str(&then_sentence(then, outcome.duration, facts));
            }
            sentence
        }
        Verdict::Stopped => gettext_f(
            // Translators: {duration} is like "12 min".
            "Stopped after {duration}, no errors so far.",
            &[("duration", &format::duration(outcome.duration))],
        ),
        Verdict::Aborted(reason) => reason_sentence(*reason, outcome.duration, facts.unit),
        Verdict::Interrupted(interruption) => froze(interruption.after, facts.place),
    }
}

/// "No errors in {duration}[ over {n} step(s)].[ {skipped}]".
fn passed(outcome: &Outcome) -> String {
    let duration = format::duration(outcome.duration);
    let mut sentence = if outcome.steps_ran + outcome.steps_skipped > 1 {
        let ran = outcome.steps_ran as u64;
        ngettext_f(
            "No errors in {duration} over {n} step.",
            "No errors in {duration} over {n} steps.",
            ran,
            &[("duration", &duration), ("n", &ran.to_string())],
        )
    } else {
        gettext_f("No errors in {duration}.", &[("duration", &duration)])
    };
    if outcome.steps_skipped > 0 {
        let skipped = outcome.steps_skipped as u64;
        sentence.push(' ');
        sentence.push_str(&ngettext_f(
            "{n} step was skipped: not available on this machine.",
            "{n} steps were skipped: not available on this machine.",
            skipped,
            &[("n", &skipped.to_string())],
        ));
    }
    sentence
}

/// The fail sentence: "2 errors on 2 cores: core 3 (wrong result), core 5 (worker crashed)."
fn failed(facts: &Facts<'_>) -> String {
    let processor = (facts.tally.processor > 0).then(|| {
        let cores: Vec<String> = facts
            .cores
            .iter()
            .map(|(core, kind)| {
                gettext_f(
                    // Translators: a core and the first kind of error on it, as in "core 3
                    // (wrong result)".
                    "core {n} ({kind})",
                    &[("n", &core.to_string()), ("kind", &error_kind(*kind))],
                )
            })
            .collect();
        let errors = ngettext_f(
            "{n} error",
            "{n} errors",
            facts.tally.processor,
            &[("n", &format::integer(facts.tally.processor))],
        );
        let on = ngettext_f(
            "{errors} on {k} core",
            "{errors} on {k} cores",
            facts.tally.cores,
            &[
                ("errors", &errors),
                ("k", &format::integer(facts.tally.cores)),
            ],
        );
        gettext_f(
            // Translators: the errors and the cores they were on, as in "2 errors on 2 cores: core
            // 3 (wrong result), core 5 (worker crashed)".
            "{errors}: {cores}",
            &[
                ("errors", &on),
                (
                    "cores",
                    &cores.join(&gettextrs::pgettext("joins parts", ", ")),
                ),
            ],
        )
    });
    capitalised(&gettext_f(
        // Translators: the parts of a failed verdict, ending a sentence.
        "{parts}.",
        &[("parts", &failure_parts(facts.tally, processor))],
    ))
}

/// The kind of a processor error as the verdict and the errors name it: "wrong result".
pub(crate) fn error_kind(kind: ErrorKind) -> String {
    match kind {
        ErrorKind::WrongResult => gettextrs::gettext("wrong result"),
        ErrorKind::Crash => gettextrs::gettext("worker crashed"),
        ErrorKind::Hang => gettextrs::gettext("worker hung"),
        ErrorKind::DiagnosticFailure => gettextrs::gettext("diagnostic test failed"),
        ErrorKind::Memory => gettextrs::gettext("memory error"),
        ErrorKind::ReportedByKernel => gettextrs::gettext("reported by the kernel"),
    }
}

/// What followed the first error, appended to the fail sentence; `ended` is when the run ended.
fn then_sentence(then: &Then, ended: Duration, facts: &Facts<'_>) -> String {
    let first_error = |after| {
        gettext_f(
            " The run stopped at the first error, after {duration}.",
            &[("duration", &format::duration(after))],
        )
    };
    match then {
        Then::Stopped { by, after } => match by {
            StopReason::User => gettext_f(
                " Then stopped by you after {duration}.",
                &[("duration", &format::duration(*after))],
            ),
            StopReason::WindowClosed => gettext_f(
                " Then stopped after {duration}: the window was closed.",
                &[("duration", &format::duration(*after))],
            ),
            StopReason::Quit => gettext_f(
                " Then stopped after {duration}: GST was quit.",
                &[("duration", &format::duration(*after))],
            ),
            StopReason::Safety(stop) => aborted(&safety_sentence(*stop, *after, facts.unit)),
            StopReason::FirstError => first_error(*after),
        },
        Then::Aborted(reason) => aborted(&reason_sentence(*reason, ended, facts.unit)),
        Then::FirstError { after } => first_error(*after),
        Then::Interrupted(interruption) => gettext_f(
            // Translators: {sentence} is the sentence of an interrupted run, starting in lower
            // case.
            " Then interrupted: {sentence}",
            &[(
                "sentence",
                &uncapitalised(&froze(interruption.after, facts.place)),
            )],
        ),
    }
}

/// " Then aborted: {reason sentence}".
fn aborted(sentence: &str) -> String {
    gettext_f(" Then aborted: {sentence}", &[("sentence", sentence)])
}

/// "The machine froze or restarted {duration} into the run[, during {where}]."
fn froze(after: Duration, place: Option<&Place>) -> String {
    let duration = format::duration(after);
    match place {
        None => gettext_f(
            "The machine froze or restarted {duration} into the run.",
            &[("duration", &duration)],
        ),
        Some(place) => gettext_f(
            // Translators: {place} is where the run was, as in "Core by Core (step 2 of 4), Core
            // 7 (CPUs 7 and 23) in round 2, 2 min 40 s into its turn".
            "The machine froze or restarted {duration} into the run, during {place}.",
            &[
                ("duration", &duration),
                ("place", &interrupted::running_value(place)),
            ],
        ),
    }
}

/// `text` with its first letter in lower case.
fn uncapitalised(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(chars).collect()
    })
}

/// The dimmed note under the sentence (ui.md 1699 to 1705).
pub(crate) fn note(verdict: &Verdict, memory_errors: bool) -> String {
    match verdict {
        Verdict::Passed => gettextrs::gettext(
            "No test can prove that a machine is stable. This one found no error in the time it ran.",
        ),
        Verdict::Failed if memory_errors => {
            gettextrs::gettext("The memory test cannot tell which module holds a failing address.")
        }
        Verdict::Failed => gettextrs::gettext(
            "A run that has found an error is failed, whatever happens after it.",
        ),
        Verdict::Stopped => gettextrs::gettext("Not a pass: the test did not complete."),
        Verdict::Aborted(AbortReason::Safety(_)) => {
            gettextrs::gettext("Not a hardware fault: the test stopped to protect the machine.")
        }
        Verdict::Aborted(AbortReason::Engine(_)) => {
            gettextrs::gettext("Not a hardware fault: the test could not go on.")
        }
        Verdict::Aborted(AbortReason::NothingVerified) => {
            gettextrs::gettext("Not a pass: the engine verified no result.")
        }
        Verdict::Interrupted(_) => {
            gettextrs::gettext("For someone tuning a processor, a freeze is a result too.")
        }
    }
}

/// The detail of a sequence in the caption, counting skipped steps: "4 steps", "1 step".
pub(crate) fn steps_detail(steps: usize) -> String {
    let steps = steps as u64;
    ngettext_f("{n} step", "{n} steps", steps, &[("n", &steps.to_string())])
}

/// The caption (ui.md 1694 to 1697): "Overnight · 4 steps · Today 22:53 · ran 2 h 11 min". The
/// detail is [`steps_detail`] for a sequence, else the summary of the test.
pub(crate) fn caption(
    title: &str,
    detail: &str,
    started: Timestamp,
    now: &ZonedDateTime,
    ran: Duration,
) -> String {
    gettext_f(
        // Translators: a finished run, as in "All Cores · 1 hour · Today 22:01 · ran 1 h".
        "{title} · {detail} · {start} · ran {duration}",
        &[
            ("title", title),
            ("detail", detail),
            ("start", &format::date(started, now, DateCase::Alone)),
            ("duration", &format::duration(ran)),
        ],
    )
}

/// The verdict card's line when the record was not saved within its bound: "The record was not
/// saved within 5 s" (M3's wording: it may still be published).
pub(crate) fn not_saved_within(bound: Duration) -> String {
    gettext_f(
        "The record was not saved within {bound}",
        &[("bound", &format::duration(bound))],
    )
}

/// The verdict card's line when the record could not be saved.
pub(crate) fn not_saved(reason: &str) -> String {
    gettext_f(
        "The record could not be saved: {reason}",
        &[("reason", reason)],
    )
}

/// The reason of a record not saved because the run was not over, which is a bug: shown as a
/// record that could not be saved.
pub(crate) fn not_over() -> String {
    gettextrs::gettext("the run was not over")
}

/// The toast when another run holds the lock while its engines are still ending.
pub(crate) fn still_ending() -> String {
    gettextrs::gettext("The previous test is still ending")
}

/// The heading of the alert when a run could not be started.
pub(crate) fn start_failed_heading() -> String {
    gettextrs::gettext("The test could not be started")
}

/// The body of that alert: the reason, and for a step of a sequence which step.
pub(crate) fn start_failed_body(step: Option<(usize, usize, &str)>, reason: &str) -> String {
    match step {
        None => reason.to_owned(),
        Some((step, steps, title)) => gettext_f(
            // Translators: a step that could not start, as in "Step 2 of 4, Core by Core, could
            // not be started: …".
            "Step {i} of {n}, {title}, could not be started: {reason}",
            &[
                ("i", &step.to_string()),
                ("n", &steps.to_string()),
                ("title", title),
                ("reason", reason),
            ],
        ),
    }
}

/// The body of that alert when the run's thread ended without returning, a bug: the log says
/// more.
pub(crate) fn run_lost() -> String {
    gettextrs::gettext("The test ended unexpectedly. The log has the details.")
}

/// The reason a run cannot start without a runtime directory, where its lock lives.
pub(crate) fn no_runtime_dir() -> String {
    gettextrs::gettext("The runtime directory (XDG_RUNTIME_DIR) is not set.")
}

/// The response that closes that alert.
pub(crate) fn start_failed_close() -> String {
    gettextrs::gettext("Close")
}

#[cfg(test)]
mod tests {
    use engine::{
        safety::Limit,
        state::{Interruption, Place as EnginePlace},
    };

    use super::*;
    use crate::words::interrupted::Within;

    const MIN: u64 = 60;

    fn outcome(
        verdict: Verdict,
        then: Option<Then>,
        secs: u64,
        ran: usize,
        skipped: usize,
    ) -> Outcome {
        Outcome {
            verdict,
            then,
            duration: Duration::from_secs(secs),
            steps_ran: ran,
            steps_skipped: skipped,
        }
    }

    fn facts<'facts>(
        tally: Tally,
        cores: &'facts [(u32, ErrorKind)],
        place: Option<&'facts Place>,
    ) -> Facts<'facts> {
        Facts {
            tally,
            cores,
            place,
            unit: TemperatureUnit::Celsius,
        }
    }

    fn tally(processor: u64, cores: u64, memory: u64, kernel: u64) -> Tally {
        Tally {
            processor,
            cores,
            memory,
            kernel,
        }
    }

    fn interruption(secs: u64) -> Interruption {
        Interruption {
            after: Duration::from_secs(secs),
            place: EnginePlace {
                step: None,
                turn: None,
            },
        }
    }

    const TEMPERATURE: SafetyStop = SafetyStop::Temperature {
        reached: 90_100,
        limit: Limit {
            millidegrees: 90_000,
            source: LimitSource::User,
        },
    };

    #[test]
    fn titles_and_badges() {
        // ui.md 1699 to 1705.
        let verdicts = [
            (Verdict::Passed, "Passed", (Glyph::Check, Tone::Success)),
            (Verdict::Failed, "Failed", (Glyph::Cross, Tone::Error)),
            (Verdict::Stopped, "Stopped", (Glyph::Square, Tone::Neutral)),
            (
                Verdict::Aborted(AbortReason::Safety(TEMPERATURE)),
                "Aborted: Temperature Limit",
                (Glyph::Exclamation, Tone::Warning),
            ),
            (
                Verdict::Interrupted(interruption(60)),
                "Interrupted",
                (Glyph::BrokenLine, Tone::Warning),
            ),
        ];
        for (verdict, words, badge) in verdicts {
            assert_eq!(title(&verdict), words);
            assert_eq!(look(&verdict), badge);
        }
    }

    #[test]
    fn every_reason_has_its_short_reason_and_sentence() {
        // ui.md 2287 to 2298; the engine's reasons and "Nothing Verified" settled in M4b.
        let at = Duration::from_secs(23 * MIN);
        let reasons = [
            (
                AbortReason::Safety(TEMPERATURE),
                "Temperature Limit",
                "The processor reached 90.1 °C, the limit set in Preferences.",
            ),
            (
                AbortReason::Safety(SafetyStop::Battery),
                "Switched to Battery",
                "The laptop switched to battery 23 min into the run.",
            ),
            (
                AbortReason::Safety(SafetyStop::ShortOfMemory),
                "Short of Memory",
                "The system ran short of memory during the memory test: it started swapping.",
            ),
            (
                AbortReason::Engine(Abort::NotStarted),
                "Engine Not Started",
                "The engine could not be started.",
            ),
            (
                AbortReason::Engine(Abort::GuardFailed),
                "Supervisor Failed",
                "The engine’s supervisor process failed.",
            ),
            (
                AbortReason::Engine(Abort::ShortOfMemory),
                "Short of Memory",
                "The memory test gave its memory back: the system ran short of memory.",
            ),
            (
                AbortReason::Engine(Abort::WorkerEnd),
                "Worker Did Not Exit",
                "The memory worker reported its end but did not exit.",
            ),
            (
                AbortReason::NothingVerified,
                "Nothing Verified",
                "The test ran to its end, but its engine verified no result, so it proves nothing.",
            ),
        ];
        for (reason, short, sentence) in reasons {
            assert_eq!(short_reason(reason), short);
            assert_eq!(
                reason_sentence(reason, at, TemperatureUnit::Celsius),
                sentence
            );
        }
        let reported = SafetyStop::Temperature {
            reached: 100_000,
            limit: Limit {
                millidegrees: 100_000,
                source: LimitSource::Reported,
            },
        };
        assert_eq!(
            safety_sentence(reported, at, TemperatureUnit::Fahrenheit),
            "The processor reached 212.0 °F, its own reported limit."
        );
        assert_eq!(safety_reason(SafetyStop::Battery), "Switched to Battery");
        assert_eq!(safety_reason_lower(TEMPERATURE), "temperature limit");
    }

    #[test]
    fn passed_stopped_aborted_and_interrupted_sentences() {
        // ui.md 1701 to 1705, 1720 to 1729.
        let none = facts(Tally::default(), &[], None);
        assert_eq!(
            sentence(&outcome(Verdict::Passed, None, 60 * MIN, 1, 0), &none),
            "No errors in 1 h."
        );
        assert_eq!(
            sentence(&outcome(Verdict::Passed, None, 38 * MIN, 4, 2), &none),
            "No errors in 38 min over 4 steps. 2 steps were skipped: not available on this machine."
        );
        assert_eq!(
            sentence(&outcome(Verdict::Passed, None, 38 * MIN, 1, 1), &none),
            "No errors in 38 min over 1 step. 1 step was skipped: not available on this machine."
        );
        assert_eq!(
            sentence(&outcome(Verdict::Stopped, None, 12 * MIN, 1, 0), &none),
            "Stopped after 12 min, no errors so far."
        );
        let battery = Verdict::Aborted(AbortReason::Safety(SafetyStop::Battery));
        assert_eq!(
            sentence(&outcome(battery, None, 23 * MIN, 1, 0), &none),
            "The laptop switched to battery 23 min into the run."
        );
        let frozen = Verdict::Interrupted(interruption(131 * MIN));
        assert_eq!(
            sentence(&outcome(frozen.clone(), None, 131 * MIN, 2, 0), &none),
            "The machine froze or restarted 2 h 11 min into the run."
        );
        let place = Place {
            title: "Core by Core".to_owned(),
            step: Some((2, 4)),
            within: Within::Turn {
                core: 7,
                cpus: vec![7, 23],
                round: Some(2),
                into_turn: Duration::from_secs(2 * MIN + 40),
            },
        };
        assert_eq!(
            sentence(
                &outcome(frozen, None, 131 * MIN, 2, 0),
                &facts(Tally::default(), &[], Some(&place))
            ),
            "The machine froze or restarted 2 h 11 min into the run, during Core by Core (step 2 of 4), Core 7 (CPUs 7 and 23) in round 2, 2 min 40 s into its turn."
        );
    }

    #[test]
    fn failed_sentences() {
        // ui.md 1707 to 1718.
        let two = [(3, ErrorKind::WrongResult), (5, ErrorKind::Crash)];
        let failed = |then, tally, cores: &[(u32, ErrorKind)]| {
            sentence(
                &outcome(Verdict::Failed, then, 60 * MIN, 1, 0),
                &facts(tally, cores, None),
            )
        };
        assert_eq!(
            failed(None, tally(2, 2, 0, 0), &two),
            "2 errors on 2 cores: core 3 (wrong result), core 5 (worker crashed)."
        );
        assert_eq!(
            failed(None, tally(1, 1, 0, 1), &[(6, ErrorKind::WrongResult)]),
            "1 error on 1 core: core 6 (wrong result); 1 reported by the kernel."
        );
        assert_eq!(failed(None, tally(0, 0, 3, 0), &[]), "3 memory errors.");
        let one = [(3, ErrorKind::WrongResult)];
        let first = Then::FirstError {
            after: Duration::from_secs(41 * MIN + 12),
        };
        assert_eq!(
            failed(Some(first), tally(1, 1, 0, 0), &one),
            "1 error on 1 core: core 3 (wrong result). The run stopped at the first error, after 41 min 12 s."
        );
        let after = Duration::from_secs(50 * MIN);
        let thens = [
            (StopReason::User, " Then stopped by you after 50 min."),
            (
                StopReason::WindowClosed,
                " Then stopped after 50 min: the window was closed.",
            ),
            (
                StopReason::Quit,
                " Then stopped after 50 min: GST was quit.",
            ),
            (
                StopReason::FirstError,
                " The run stopped at the first error, after 50 min.",
            ),
            (
                StopReason::Safety(SafetyStop::Battery),
                " Then aborted: The laptop switched to battery 50 min into the run.",
            ),
        ];
        for (by, tail) in thens {
            assert_eq!(
                failed(Some(Then::Stopped { by, after }), tally(1, 1, 0, 0), &one),
                format!("1 error on 1 core: core 3 (wrong result).{tail}")
            );
        }
        assert_eq!(
            failed(
                Some(Then::Aborted(AbortReason::Safety(TEMPERATURE))),
                tally(1, 1, 0, 0),
                &one
            ),
            "1 error on 1 core: core 3 (wrong result). Then aborted: The processor reached 90.1 °C, the limit set in Preferences."
        );
        assert_eq!(
            failed(
                Some(Then::Interrupted(interruption(131 * MIN))),
                tally(1, 1, 0, 0),
                &one
            ),
            "1 error on 1 core: core 3 (wrong result). Then interrupted: the machine froze or restarted 2 h 11 min into the run."
        );
        let kinds: Vec<String> = [
            ErrorKind::WrongResult,
            ErrorKind::Crash,
            ErrorKind::Hang,
            ErrorKind::DiagnosticFailure,
            ErrorKind::Memory,
            ErrorKind::ReportedByKernel,
        ]
        .into_iter()
        .map(error_kind)
        .collect();
        assert_eq!(
            kinds,
            [
                "wrong result",
                "worker crashed",
                "worker hung",
                "diagnostic test failed",
                "memory error",
                "reported by the kernel",
            ]
        );
    }

    #[test]
    fn notes() {
        // ui.md 1701 to 1705; the engine's and "Nothing Verified" settled in M4b.
        assert_eq!(
            note(&Verdict::Passed, false),
            "No test can prove that a machine is stable. This one found no error in the time it ran."
        );
        assert_eq!(
            note(&Verdict::Failed, true),
            "The memory test cannot tell which module holds a failing address."
        );
        assert_eq!(
            note(&Verdict::Failed, false),
            "A run that has found an error is failed, whatever happens after it."
        );
        assert_eq!(
            note(&Verdict::Stopped, false),
            "Not a pass: the test did not complete."
        );
        assert_eq!(
            note(
                &Verdict::Aborted(AbortReason::Safety(SafetyStop::Battery)),
                false
            ),
            "Not a hardware fault: the test stopped to protect the machine."
        );
        assert_eq!(
            note(
                &Verdict::Aborted(AbortReason::Engine(Abort::GuardFailed)),
                false
            ),
            "Not a hardware fault: the test could not go on."
        );
        assert_eq!(
            note(&Verdict::Aborted(AbortReason::NothingVerified), false),
            "Not a pass: the engine verified no result."
        );
        assert_eq!(
            note(&Verdict::Interrupted(interruption(1)), false),
            "For someone tuning a processor, a freeze is a result too."
        );
    }

    #[test]
    fn caption_and_ends() {
        // ui.md 1694 to 1697; the save and start wordings settled in M4b.
        let now: ZonedDateTime = "2025-11-20T23:30[Europe/Berlin]"
            .parse()
            .expect("a valid date");
        let started: ZonedDateTime = "2025-11-20T22:53[Europe/Berlin]"
            .parse()
            .expect("a valid date");
        assert_eq!(
            caption(
                "Overnight",
                &steps_detail(4),
                started.timestamp(),
                &now,
                Duration::from_secs(131 * MIN)
            ),
            "Overnight · 4 steps · Today 22:53 · ran 2 h 11 min"
        );
        assert_eq!(steps_detail(1), "1 step");
        let earlier: ZonedDateTime = "2025-11-18T22:53[Europe/Berlin]"
            .parse()
            .expect("a valid date");
        assert_eq!(
            caption(
                "All Cores",
                "1 hour",
                earlier.timestamp(),
                &now,
                Duration::from_secs(60 * MIN)
            ),
            "All Cores · 1 hour · Tue 18 Nov 22:53 · ran 1 h"
        );
        assert_eq!(
            not_saved_within(Duration::from_secs(5)),
            "The record was not saved within 5 s"
        );
        assert_eq!(
            not_saved("No space left on device"),
            "The record could not be saved: No space left on device"
        );
        assert_eq!(still_ending(), "The previous test is still ending");
        assert_eq!(start_failed_heading(), "The test could not be started");
        assert_eq!(
            start_failed_body(None, "Permission denied"),
            "Permission denied"
        );
        assert_eq!(
            start_failed_body(Some((2, 4, "Core by Core")), "Permission denied"),
            "Step 2 of 4, Core by Core, could not be started: Permission denied"
        );
        assert_eq!(start_failed_close(), "Close");
    }
}
