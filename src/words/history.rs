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

//! The words of the History view (ui.md, "History view") and of "Clear History" (rule 49).

use engine::{record::Keep, state::Verdict};

use crate::i18n::{gettext_f, ngettext_f};

/// How long the runs are kept, inside the caption: "forever", "for a year".
pub(crate) fn period(keep: Keep) -> String {
    match keep {
        Keep::Forever => gettextrs::pgettext("runs kept", "forever"),
        Keep::Year => gettextrs::pgettext("runs kept", "for a year"),
        Keep::ThreeMonths => gettextrs::pgettext("runs kept", "for 3 months"),
        Keep::Month => gettextrs::pgettext("runs kept", "for a month"),
    }
}

/// The caption above the table: "5 runs on this machine, kept forever."
pub(crate) fn caption(runs: usize, keep: Keep) -> String {
    let count = u64::try_from(runs).unwrap_or(u64::MAX);
    ngettext_f(
        // Translators: the caption of the History view; {period} is "forever", "for a year"…
        "{n} run on this machine, kept {period}.",
        "{n} runs on this machine, kept {period}.",
        count,
        &[("n", &count.to_string()), ("period", &period(keep))],
    )
}

/// A sequence's caption in the table: "4 steps".
pub(crate) fn steps(steps: usize) -> String {
    let count = u64::try_from(steps).unwrap_or(u64::MAX);
    ngettext_f(
        // Translators: the caption of a sequence in the History view.
        "{n} step",
        "{n} steps",
        count,
        &[("n", &count.to_string())],
    )
}

/// The verdict's plain word in the table: an aborted run reads "Aborted", without its reason.
pub(crate) fn verdict(verdict: &Verdict) -> String {
    match verdict {
        Verdict::Passed => gettextrs::gettext("Passed"),
        Verdict::Failed => gettextrs::gettext("Failed"),
        Verdict::Stopped => gettextrs::gettext("Stopped"),
        Verdict::Aborted(_) => gettextrs::gettext("Aborted"),
        Verdict::Interrupted(_) => gettextrs::gettext("Interrupted"),
    }
}

/// The column "Errors": the number, or "None".
pub(crate) fn errors(errors: u64) -> String {
    if errors == 0 {
        gettextrs::pgettext("no errors in a run", "None")
    } else {
        errors.to_string()
    }
}

/// A row's accessible label: "Core by Core, Mon 30 Nov 19:49, Failed".
pub(crate) fn row_label(title: &str, date: &str, verdict: &str) -> String {
    gettext_f(
        // Translators: a run of the History view as a screen reader reads it.
        "{title}, {date}, {verdict}",
        &[("title", title), ("date", date), ("verdict", verdict)],
    )
}

/// The line under a run's title in a narrow window: "Mon 30 Nov 19:49 · 1 h 36 min · 1 error".
pub(crate) fn narrow_line(date: &str, duration: &str, errors: u64) -> String {
    let errors = if errors == 0 {
        gettextrs::gettext("no errors")
    } else {
        ngettext_f(
            "{n} error",
            "{n} errors",
            errors,
            &[("n", &errors.to_string())],
        )
    };
    gettext_f(
        // Translators: a run in a narrow History view: its date, how long it ran, its errors.
        "{date} · {duration} · {errors}",
        &[("date", date), ("duration", duration), ("errors", &errors)],
    )
}

/// The heading of the alert of "Clear History…".
pub(crate) fn clear_heading() -> String {
    gettextrs::gettext("Clear the History?")
}

/// The body of the alert of "Clear History…".
pub(crate) fn clear_body() -> String {
    gettextrs::gettext(
        "Every result on this machine is deleted, with its errors, graphs and events.",
    )
}

/// The destructive response of the alert.
pub(crate) fn clear_response() -> String {
    gettextrs::gettext("Clear History")
}

/// The toast once the history is cleared; `kept` runs were still being saved and stay.
pub(crate) fn cleared(kept: usize) -> String {
    if kept == 0 {
        return gettextrs::gettext("History cleared");
    }
    let count = u64::try_from(kept).unwrap_or(u64::MAX);
    ngettext_f(
        "History cleared, except a run still being saved",
        "History cleared, except {n} runs still being saved",
        count,
        &[("n", &count.to_string())],
    )
}

/// The toast when some runs were deleted and others could not be.
pub(crate) fn partly_cleared() -> String {
    gettextrs::gettext("Part of the history could not be cleared")
}

/// The toast when the history could not be cleared at all.
pub(crate) fn not_cleared() -> String {
    gettextrs::gettext("The history could not be cleared")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_caption_names_each_period() {
        assert_eq!(
            caption(5, Keep::Forever),
            "5 runs on this machine, kept forever."
        );
        assert_eq!(
            caption(1, Keep::Year),
            "1 run on this machine, kept for a year."
        );
        assert_eq!(
            caption(2, Keep::ThreeMonths),
            "2 runs on this machine, kept for 3 months."
        );
        assert_eq!(
            caption(0, Keep::Month),
            "0 runs on this machine, kept for a month."
        );
    }

    #[test]
    fn the_narrow_line_counts_the_errors() {
        assert_eq!(
            narrow_line("Mon 30 Nov 19:49", "1 h 36 min", 1),
            "Mon 30 Nov 19:49 · 1 h 36 min · 1 error"
        );
        assert_eq!(
            narrow_line("Today 08:15", "7 min 48 s", 0),
            "Today 08:15 · 7 min 48 s · no errors"
        );
        assert_eq!(
            narrow_line("Today 08:15", "1 h", 3),
            "Today 08:15 · 1 h · 3 errors"
        );
    }

    #[test]
    fn the_toast_says_what_was_kept() {
        assert_eq!(cleared(0), "History cleared");
        assert_eq!(
            cleared(1),
            "History cleared, except a run still being saved"
        );
        assert_eq!(
            cleared(2),
            "History cleared, except 2 runs still being saved"
        );
    }
}
