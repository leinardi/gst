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

//! The words of the support report (ui.md, "Support report"): the dialog that lists its contents,
//! the surfaces that offer it, its toasts and `gst report`'s messages. The report's own files are
//! in English, for whoever reads the issue (`crate::report`).

use gettextrs::gettext;

use crate::i18n::gettext_f;

/// The menu item, the buttons and the alert's response that open the dialog.
pub(crate) fn action() -> String {
    gettext("Save a Support Report…")
}

/// The dialog's heading.
pub(crate) fn heading() -> String {
    gettext("Save a Support Report?")
}

/// The dialog's body: what the report holds and what it leaves out.
pub(crate) fn body() -> String {
    gettext(
        "A support report helps find the cause of a problem: attach it to an issue. It holds GST’s version and the test engines found, the hardware without serial numbers, a recording of the sensors and of the hardware files GST reads, and GST’s diagnostic log. Serial numbers, the host name and the names you gave are left out, and every file is checked for private values before it is saved.",
    )
}

/// The switch that adds the last runs.
pub(crate) fn include_runs() -> String {
    gettext("Include the Last Five Runs")
}

/// What the switch adds.
pub(crate) fn include_runs_subtitle() -> String {
    gettext("Their settings, verdicts, errors and sensor values, without the engines’ output")
}

/// The response that closes the dialog.
pub(crate) fn cancel() -> String {
    gettext("Cancel")
}

/// The response that saves.
pub(crate) fn save() -> String {
    gettext("Save…")
}

/// The file chooser's filter.
pub(crate) fn filter() -> String {
    gettext("Support reports")
}

/// The toast once it is saved.
pub(crate) fn saved(name: &str) -> String {
    gettext_f("Support report saved as {name}", &[("name", name)])
}

/// The toast when writing it failed.
pub(crate) fn not_saved() -> String {
    gettext("The support report could not be saved")
}

/// The toast when a check refused it.
pub(crate) fn refused() -> String {
    gettext("The support report was not saved: it would have held a private value")
}

/// The toast when it is too large.
pub(crate) fn too_large() -> String {
    gettext("The support report was not saved: it is larger than 20 MiB")
}

/// `gst report`: where it was saved.
pub(crate) fn saved_to(path: &str) -> String {
    gettext_f("Saved the support report as {path}", &[("path", path)])
}

/// `gst report`: a file of the report held a private value.
pub(crate) fn private_value(file: &str) -> String {
    gettext_f(
        "Nothing was saved: {file} would have held a private value",
        &[("file", file)],
    )
}

/// `gst report`: the machine's description held an identifier that could not be removed.
pub(crate) fn capture_refused() -> String {
    gettext(
        "Nothing was saved: the machine’s description held an identifier that could not be removed",
    )
}

/// `gst report`: the machine's description could not be recorded and checked.
pub(crate) fn capture_failed() -> String {
    gettext("Nothing was saved: the machine’s description could not be recorded")
}

/// `gst report`: the archive is too large.
pub(crate) fn report_too_large() -> String {
    gettext("Nothing was saved: the report is larger than 20 MiB")
}

/// `gst report`: the archive could not be written.
pub(crate) fn not_written(path: &str, problem: &str) -> String {
    gettext_f(
        "{path} could not be written: {problem}",
        &[("path", path), ("problem", problem)],
    )
}
