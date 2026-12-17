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

//! The words of the desktop notifications (ui.md, "Notifications"), built on the verdict's and the
//! errors' words.

use engine::state::AbortReason;

use crate::{
    i18n::{gettext_f, ngettext_f},
    words::{format, run::verdict},
};

/// "Cautes Keeps Testing".
pub(crate) fn keeps_testing_title() -> String {
    gettextrs::gettext("Cautes Keeps Testing")
}

/// The body of "Cautes Keeps Testing".
pub(crate) fn keeps_testing_body(title: &str) -> String {
    gettext_f(
        // Translators: the notification sent when the window hides during a run; {title} is the
        // run's, as in "All Cores".
        "{title} goes on in the background. The Cautes icon in the top bar shows the window or stops the test.",
        &[("title", title)],
    )
}

/// The first error's title for an error of a CPU: "Error Found on Core 3".
pub(crate) fn error_found_on_core(core: u32) -> String {
    gettext_f(
        // Translators: the notification of a run's first error; {core} is the core's number.
        "Error Found on Core {core}",
        &[("core", &core.to_string())],
    )
}

/// The first error's title for a memory error or one reported by the kernel.
pub(crate) fn error_found() -> String {
    gettextrs::gettext("Error Found")
}

/// What the run does after its first error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AfterError {
    /// It stops: "Stop at the first error".
    Stops,
    /// It goes on, after an error of a CPU.
    Processor,
    /// It goes on, after a memory error.
    Memory,
    /// It goes on, after an error the kernel reported.
    Kernel,
}

/// The first error's body: "CPU 19 (core 3): wrong result. The test continues, to find every
/// failing core."
pub(crate) fn first_error_body(short: &str, after: AfterError) -> String {
    let after = match after {
        AfterError::Stops => gettextrs::gettext("The test stops."),
        AfterError::Processor => {
            gettextrs::gettext("The test continues, to find every failing core.")
        }
        AfterError::Memory => gettextrs::gettext("The test goes on, to count every error."),
        AfterError::Kernel => gettextrs::gettext("The test continues."),
    };
    gettext_f(
        // Translators: the body of a run's first error: the error's short text, then what the run
        // does, as in "CPU 19 (core 3): wrong result. The test continues."
        "{error}. {after}",
        &[("error", short), ("after", &after)],
    )
}

/// "Test Passed".
pub(crate) fn passed() -> String {
    gettextrs::gettext("Test Passed")
}

/// "Test Stopped".
pub(crate) fn stopped() -> String {
    gettextrs::gettext("Test Stopped")
}

/// "Test Failed: 1 Error", "Test Failed: 3 Errors".
pub(crate) fn failed(errors: u64) -> String {
    ngettext_f(
        "Test Failed: {n} Error",
        "Test Failed: {n} Errors",
        errors,
        &[("n", &format::integer(errors))],
    )
}

/// "Test Aborted: Temperature Limit".
pub(crate) fn aborted(reason: AbortReason) -> String {
    gettext_f(
        // Translators: the notification of an aborted run, as in "Test Aborted: Temperature
        // Limit".
        "Test Aborted: {reason}",
        &[("reason", &verdict::short_reason(reason))],
    )
}

/// The body of the end of a run: "Core by Core. No errors in 48 min."
pub(crate) fn end_body(title: &str, sentence: &str) -> String {
    gettext_f(
        // Translators: the body of the notification at the end of a run: the run's title, then
        // the verdict's sentence.
        "{title}. {sentence}",
        &[("title", title), ("sentence", sentence)],
    )
}

/// The button "Show".
pub(crate) fn show() -> String {
    gettextrs::gettext("Show")
}

/// The button "Stop Test".
pub(crate) fn stop_test() -> String {
    gettextrs::gettext("Stop Test")
}
