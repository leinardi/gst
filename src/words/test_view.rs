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

//! The Test view in words: the quick-check card, the rows of the group "Tests", and what the
//! sequence menu says (ui.md 973 to 1114).

use std::time::Duration;

use engine::{plan::Unavailable, sequence::MAX_NAME_CHARS, state::Verdict, test::Kind};
use jiff::{Timestamp, ZonedDateTime};

use crate::{
    i18n::gettext_f,
    words::{format, kinds},
};

/// A verdict's word in lower case, inside a caption: "passed", "failed", "stopped", "aborted",
/// "interrupted".
pub(crate) fn verdict_word(verdict: &Verdict) -> String {
    match verdict {
        Verdict::Passed => gettextrs::pgettext("verdict in a sentence", "passed"),
        Verdict::Failed => gettextrs::pgettext("verdict in a sentence", "failed"),
        Verdict::Stopped => gettextrs::pgettext("verdict in a sentence", "stopped"),
        Verdict::Aborted(_) => gettextrs::pgettext("verdict in a sentence", "aborted"),
        Verdict::Interrupted(_) => gettextrs::pgettext("verdict in a sentence", "interrupted"),
    }
}

/// The quick-check card's title: the first-start wording until anything has run.
pub(crate) fn quick_check_title(first_start: bool) -> String {
    if first_start {
        gettextrs::gettext("Is Anything Broken in This Machine?")
    } else {
        gettextrs::gettext("Check This Machine")
    }
}

/// The quick-check card's text (ui.md 982 to 986); `estimate` is the Quick Check's on this
/// machine, none when it cannot run here.
pub(crate) fn quick_check_text(first_start: bool, estimate: Option<Duration>) -> String {
    let mut text = gettextrs::gettext(
        "The quick check runs every core for 10 minutes, then one round of the memory test.",
    );
    if let Some(estimate) = estimate {
        text = gettext_f(
            // Translators: the quick check's sentence, then how long it takes, as in "… About 12
            // min, then a plain answer."
            "{text} About {estimate}, then a plain answer.",
            &[("text", &text), ("estimate", &format::estimate(estimate))],
        );
    }
    if first_start {
        text = gettext_f(
            // Translators: the first-start sentence before the quick check's text.
            "GST loads the processor and the memory and checks every result: a wrong answer, a crash or a hang is an error. {text}",
            &[("text", &text)],
        );
    }
    text
}

/// The caption of the last Quick Check: "Last quick check: passed, Wed 18 Nov 22:51".
pub(crate) fn last_quick_check(
    verdict: &Verdict,
    started: Timestamp,
    now: &ZonedDateTime,
) -> String {
    gettext_f(
        // Translators: {verdict} is "passed", "failed"…; {date} is "Wed 18 Nov 22:51" or "today
        // 14:05".
        "Last quick check: {verdict}, {date}",
        &[
            ("verdict", &verdict_word(verdict)),
            (
                "date",
                &format::date(started, now, format::DateCase::InSentence),
            ),
        ],
    )
}

/// The last run of a test on its own, for its row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LastRun<'run> {
    /// How it ended.
    pub(crate) verdict: &'run Verdict,
    /// When it started.
    pub(crate) started: Timestamp,
}

/// The subtitle of a test's row (ui.md 1012 to 1016): the summary, then " Last run: failed, Mon
/// 30 Nov 19:51." when the history has a run of the test on its own; when the test cannot run
/// here, "Not available on this machine. {reason}" instead.
pub(crate) fn test_subtitle(
    kind: Kind,
    unavailable: Option<&Unavailable>,
    last: Option<LastRun<'_>>,
    now: &ZonedDateTime,
) -> String {
    if let Some(reason) = unavailable {
        return not_available(reason);
    }
    let summary = kinds::summary(kind);
    match last {
        Some(last) => gettext_f(
            // Translators: a test's summary, then its last run, as in "… Last run: failed, Mon 30
            // Nov 19:51."
            "{summary} Last run: {verdict}, {date}.",
            &[
                ("summary", &summary),
                ("verdict", &verdict_word(last.verdict)),
                (
                    "date",
                    &format::date(last.started, now, format::DateCase::InSentence),
                ),
            ],
        ),
        None => summary,
    }
}

/// "Not available on this machine. {reason}": the subtitle of a test that cannot run here, and the
/// quick-check card's caption when none of its steps can.
pub(crate) fn not_available(reason: &Unavailable) -> String {
    gettext_f(
        // Translators: the subtitle of a test that cannot run; {reason} is a sentence.
        "Not available on this machine. {reason}",
        &[("reason", &kinds::unavailable(reason))],
    )
}

/// The quick-check card's caption when it skips steps this machine cannot run: "The quick check
/// skips Memory. The GST memory engine is not installed.", with the reason of the first.
pub(crate) fn quick_check_skips(titles: &[String], reason: &Unavailable) -> String {
    gettext_f(
        // Translators: {tests} are test titles joined by " and "; {reason} is a sentence.
        "The quick check skips {tests}. {reason}",
        &[
            ("tests", &titles.join(&gettextrs::gettext(" and "))),
            ("reason", &kinds::unavailable(reason)),
        ],
    )
}

/// The quick-check card's caption while the machine and its engines are read (ui.md, "Loading").
pub(crate) fn checking_caption() -> String {
    gettextrs::gettext("Checking this machine and its test engines…")
}

/// The description of the page "No Test Engines Installed"; {directory} is where GST looked.
pub(crate) fn no_engines_description(directory: &str) -> String {
    gettext_f(
        // Translators: {directory} is a folder, as in "/app/libexec".
        "GST runs its tests with separate engine programs, and none of them was found in {directory}. The GST Flatpak from Flathub includes them all. Sensors and Hardware work without them.",
        &[("directory", directory)],
    )
}

/// The subtitle of an engine on the page "No Test Engines Installed": "Not installed · runs All
/// Cores, Core by Core, Cooling, Processor and Memory".
pub(crate) fn engine_runs(titles: &[String]) -> String {
    gettext_f(
        // Translators: the subtitle of a missing test engine; {tests} are test titles joined by
        // ", ".
        "Not installed · runs {tests}",
        &[("tests", &titles.join(&gettextrs::gettext(", ")))],
    )
}

/// The name of a sequence's copy: "Overnight (Copy)", the original's name shortened so that the
/// copy's stays within [`MAX_NAME_CHARS`].
pub(crate) fn copy_name(name: &str) -> String {
    let copy = |name: &str| {
        gettext_f(
            // Translators: the name of a duplicated sequence, as in "Overnight (Copy)".
            "{name} (Copy)",
            &[("name", name)],
        )
    };
    let room = MAX_NAME_CHARS.saturating_sub(copy("").chars().count());
    let shortened: String = name.chars().take(room).collect();
    copy(shortened.trim_end())
}

/// The toast when a sequence could not be saved.
pub(crate) fn not_saved() -> String {
    gettextrs::gettext("The sequence could not be saved.")
}

/// The toast after a sequence is deleted.
pub(crate) fn deleted() -> String {
    gettextrs::gettext("Sequence deleted")
}

/// The toast when a sequence could not be deleted.
pub(crate) fn not_deleted() -> String {
    gettextrs::gettext("The sequence could not be deleted.")
}

/// The toast after a duplication: "Duplicated as “Overnight (Copy)”".
pub(crate) fn duplicated(name: &str) -> String {
    gettext_f(
        // Translators: a toast; {name} is the copy's name.
        "Duplicated as “{name}”",
        &[("name", name)],
    )
}

/// The heading of the alert "Delete a sequence": "Delete “Undervolt Check”?".
pub(crate) fn delete_heading(name: &str) -> String {
    gettext_f(
        // Translators: the heading of the alert that deletes a sequence.
        "Delete “{name}”?",
        &[("name", name)],
    )
}

/// The body of the alert "Delete a sequence".
pub(crate) fn delete_body() -> String {
    gettextrs::gettext("The sequence is removed. Results of runs that used it stay in the history.")
}

/// The name of a new sequence.
pub(crate) fn new_sequence_name() -> String {
    gettextrs::gettext("New Sequence")
}

#[cfg(test)]
mod tests {
    use engine::{inventory::Engine, state::Interruption};

    use super::*;

    fn now() -> ZonedDateTime {
        // Tuesday 1 December 2026, 10:15 in Berlin, the demo's time.
        "2026-12-01T10:15[Europe/Berlin]"
            .parse()
            .expect("a valid date")
    }

    fn at(local: &str) -> Timestamp {
        format!("{local}[Europe/Berlin]")
            .parse::<ZonedDateTime>()
            .expect("a valid date")
            .timestamp()
    }

    #[test]
    fn the_quick_check_card_at_the_first_start_and_after() {
        // ui.md 979 to 986.
        assert_eq!(
            quick_check_title(true),
            "Is Anything Broken in This Machine?"
        );
        assert_eq!(quick_check_title(false), "Check This Machine");
        let estimate = Some(Duration::from_secs(12 * 60 + 11));
        assert_eq!(
            quick_check_text(false, estimate),
            "The quick check runs every core for 10 minutes, then one round of the memory test. About 12 min, then a plain answer."
        );
        assert_eq!(
            quick_check_text(true, estimate),
            "GST loads the processor and the memory and checks every result: a wrong answer, a crash or a hang is an error. The quick check runs every core for 10 minutes, then one round of the memory test. About 12 min, then a plain answer."
        );
        assert_eq!(
            quick_check_text(false, None),
            "The quick check runs every core for 10 minutes, then one round of the memory test."
        );
    }

    #[test]
    fn the_last_quick_check_names_its_verdict_and_date() {
        // ui.md 987 to 989.
        assert_eq!(
            last_quick_check(&Verdict::Passed, at("2026-11-18T22:51"), &now()),
            "Last quick check: passed, Wed 18 Nov 22:51"
        );
        assert_eq!(
            last_quick_check(&Verdict::Stopped, at("2026-12-01T08:02"), &now()),
            "Last quick check: stopped, today 08:02"
        );
    }

    #[test]
    fn a_test_row_says_its_summary_and_its_last_run() {
        // ui.md 1012 to 1015.
        assert_eq!(
            test_subtitle(Kind::AllCores, None, None, &now()),
            "Every logical CPU at once: the most load and heat. A result per logical CPU."
        );
        assert_eq!(
            test_subtitle(
                Kind::CoreByCore,
                None,
                Some(LastRun {
                    verdict: &Verdict::Failed,
                    started: at("2026-11-30T19:51"),
                }),
                &now()
            ),
            "One core at a time, at its highest clock and voltage, where many undervolts fail. Last run: failed, yesterday 19:51."
        );
        let interrupted = Verdict::Interrupted(Interruption {
            after: Duration::from_secs(60),
            place: engine::state::Place {
                step: None,
                turn: None,
            },
        });
        assert_eq!(
            test_subtitle(
                Kind::Memory,
                None,
                Some(LastRun {
                    verdict: &interrupted,
                    started: at("2026-11-25T13:51"),
                }),
                &now()
            ),
            "Writes patterns over most of the free memory and reads them back, in rounds. Last run: interrupted, Wed 25 Nov 13:51."
        );
    }

    #[test]
    fn an_unavailable_test_row_says_why_instead() {
        // ui.md 1016, 1061 to 1064.
        assert_eq!(
            test_subtitle(
                Kind::Cooling,
                Some(&Unavailable::NoTemperatureSensor),
                Some(LastRun {
                    verdict: &Verdict::Passed,
                    started: at("2026-11-30T19:51"),
                }),
                &now()
            ),
            "Not available on this machine. Needs a processor temperature sensor, and this machine has none."
        );
        assert_eq!(
            test_subtitle(
                Kind::Memory,
                Some(&Unavailable::EngineMissing(Engine::Ramtest)),
                None,
                &now()
            ),
            "Not available on this machine. The GST memory engine is not installed."
        );
    }

    #[test]
    fn every_verdict_has_its_word() {
        assert_eq!(verdict_word(&Verdict::Passed), "passed");
        assert_eq!(verdict_word(&Verdict::Failed), "failed");
        assert_eq!(verdict_word(&Verdict::Stopped), "stopped");
    }

    #[test]
    fn the_sequence_menu_s_words() {
        // ui.md 343, 559, 1110 to 1113.
        assert_eq!(copy_name("Overnight"), "Overnight (Copy)");
        let long = "x".repeat(MAX_NAME_CHARS);
        let copy = copy_name(&long);
        assert_eq!(copy.chars().count(), MAX_NAME_CHARS);
        assert!(copy.ends_with("x (Copy)"));
        assert_eq!(not_saved(), "The sequence could not be saved.");
        assert_eq!(not_deleted(), "The sequence could not be deleted.");
        assert_eq!(
            duplicated("Overnight (Copy)"),
            "Duplicated as “Overnight (Copy)”"
        );
        assert_eq!(
            delete_heading("Undervolt Check"),
            "Delete “Undervolt Check”?"
        );
        assert_eq!(
            delete_body(),
            "The sequence is removed. Results of runs that used it stay in the history."
        );
        assert_eq!(new_sequence_name(), "New Sequence");
    }
}
