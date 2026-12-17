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
//! the surfaces that offer it, its toasts and `cautes report`'s messages. The report's own files are
//! in English, for whoever reads the issue (`crate::report`).

use gettextrs::gettext;

use crate::i18n::{gettext_f, ngettext_f};

/// The menu item, the buttons and the alert's response that open the dialog.
pub(crate) fn action() -> String {
    gettext("Save Support Report…")
}

/// The dialog's title.
pub(crate) fn heading() -> String {
    gettext("Save Support Report")
}

/// The dialog's first sentence: why the report exists.
pub(crate) fn intro() -> String {
    gettext(
        "When Cautes misbehaves, this report gives the developer the facts about this machine that are hard to collect by hand. It is one file to attach to an issue.",
    )
}

/// The status line under it, before saving: the file's name and where it goes.
pub(crate) fn ready(name: &str) -> String {
    gettext_f(
        "Saved as {name}, in the folder you choose. Attach it to an issue.",
        &[("name", name)],
    )
}

/// The status line while the report is made and written.
pub(crate) fn saving(name: &str) -> String {
    gettext_f("Saving {name}…", &[("name", name)])
}

/// The accessible label of the spinner in "Save…" while saving.
pub(crate) fn saving_label() -> String {
    gettext("Saving the report")
}

/// The group of what every report holds.
pub(crate) fn always_included() -> String {
    gettext("Always Included")
}

/// The group of what the user may add.
pub(crate) fn optional() -> String {
    gettext("Optional")
}

/// The row of Cautes and the system.
pub(crate) fn system_title() -> String {
    gettext("Cautes and This System")
}

/// Its subtitle, this machine's summary: "Cautes 1.0.0 · org.gnome.Platform 50 · x86-64 · Linux
/// 6.17.8 · 3 test engines found". The runtime and the kernel only when known.
pub(crate) fn system_summary(
    version: &str,
    runtime: Option<&str>,
    arch: &str,
    kernel: Option<&str>,
    engines: usize,
) -> String {
    let mut parts = vec![gettext_f("Cautes {version}", &[("version", version)])];
    parts.extend(runtime.map(str::to_owned));
    parts.push(arch.to_owned());
    parts.extend(kernel.map(|kernel| gettext_f("Linux {kernel}", &[("kernel", kernel)])));
    parts.push(if engines == 0 {
        gettext("no test engines found")
    } else {
        ngettext_f(
            "{n} test engine found",
            "{n} test engines found",
            engines as u64,
            &[("n", &engines.to_string())],
        )
    });
    parts.join(" · ")
}

/// The row of the hardware.
pub(crate) fn hardware_title() -> String {
    gettext("Hardware")
}

/// Its subtitle.
pub(crate) fn hardware_subtitle() -> String {
    gettext("As Cautes sees it, without serial numbers")
}

/// The row of the recording.
pub(crate) fn recording_title() -> String {
    gettext("Sensor and Hardware Recording")
}

/// Its subtitle, with this machine's number of sensors when it is known and not zero.
pub(crate) fn recording_subtitle(sensors: usize) -> String {
    if sensors == 0 {
        gettext("The hardware files Cautes reads, so the developer can replay this machine")
    } else {
        ngettext_f(
            "{n} sensor and the hardware files Cautes reads, so the developer can replay this machine",
            "{n} sensors and the hardware files Cautes reads, so the developer can replay this machine",
            sensors as u64,
            &[("n", &sensors.to_string())],
        )
    }
}

/// The row of the log.
pub(crate) fn log_title() -> String {
    gettext("Diagnostic Log")
}

/// Its subtitle.
pub(crate) fn log_subtitle() -> String {
    gettext("What Cautes did since it started, and what went wrong")
}

/// The switch that adds the last runs.
pub(crate) fn include_runs() -> String {
    gettext("Include the Last Five Runs")
}

/// What the switch adds, with the number of runs when there are fewer than five; with none the
/// switch is insensitive.
pub(crate) fn include_runs_subtitle(runs: usize) -> String {
    match runs {
        0 => gettext("No runs yet on this machine."),
        1..=4 => ngettext_f(
            "{n} run so far. Their settings, verdicts, errors and sensor values; never the engines’ raw output.",
            "{n} runs so far. Their settings, verdicts, errors and sensor values; never the engines’ raw output.",
            runs as u64,
            &[("n", &runs.to_string())],
        ),
        _ => gettext(
            "Their settings, verdicts, errors and sensor values; never the engines’ raw output.",
        ),
    }
}

/// The privacy promise under the groups.
pub(crate) fn privacy() -> String {
    gettext(
        "Left out: serial numbers, the host name, and the names you gave to sensors and sequences. Before saving, Cautes checks every file for private values, and saves nothing if it finds one.",
    )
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
    gettext_f("Report saved as {name}", &[("name", name)])
}

/// The toast's button that shows the file in its folder.
pub(crate) fn open_folder() -> String {
    gettext("Open Folder")
}

/// The toast when the report cannot even be asked for: no machine yet, or no file chooser.
pub(crate) fn not_saved() -> String {
    gettext("The support report could not be saved")
}

/// The response that closes an alert of the report.
pub(crate) fn close() -> String {
    gettext("Close")
}

/// The alert when a check found a private value.
pub(crate) fn refused_heading() -> String {
    gettext("Report Not Saved")
}

/// Its body, with what to do next: without the runs when they were included, else the issue
/// without the report.
pub(crate) fn refused_body(runs: bool) -> String {
    if runs {
        gettext(
            "Before saving, Cautes found a private value in one of the report’s files, so it saved nothing. The last runs are the likeliest place: try again without them.",
        )
    } else {
        gettext(
            "Before saving, Cautes found a private value in one of the report’s files, so it saved nothing. Please open the issue without the report and mention that its privacy check refused it.",
        )
    }
}

/// The alert when the report is larger than 20 MiB.
pub(crate) fn too_large_heading() -> String {
    gettext("Report Too Large")
}

/// Its body: the size it would have, "27 MiB", and what to do next.
pub(crate) fn too_large_body(size: &str, runs: bool) -> String {
    if runs {
        gettext_f(
            "The report would be {size}, more than the 20 MiB limit, so Cautes saved nothing. Without the last runs it is much smaller.",
            &[("size", size)],
        )
    } else {
        gettext_f(
            "The report would be {size}, more than the 20 MiB limit, so Cautes saved nothing. Most of it is the sensor recording. Please open the issue without the report and mention its size.",
            &[("size", size)],
        )
    }
}

/// The response that opens the dialog again with the runs left out.
pub(crate) fn without_runs() -> String {
    gettext("Try Without the Runs")
}

/// The alert when the report could not be made or written.
pub(crate) fn not_written_heading() -> String {
    gettext("Could Not Save the Report")
}

/// Its body when the file could not be written in the chosen folder.
pub(crate) fn not_written_body(name: &str, reason: &str) -> String {
    gettext_f(
        "Cautes could not write {name} in the folder you chose: {reason}.",
        &[("name", name), ("reason", reason)],
    )
}

/// Its body when the report itself could not be made.
pub(crate) fn not_made_body() -> String {
    gettext("Cautes could not make the report. Its diagnostic log has the details.")
}

/// The response that asks for another folder.
pub(crate) fn another_folder() -> String {
    gettext("Choose Another Folder…")
}

/// The sentence the alert "Could Not Start the Test" adds after its reason.
pub(crate) fn start_failed_hint() -> String {
    gettext("A support report gives the developer what is needed to find out why.")
}

/// `cautes report`: where it was saved.
pub(crate) fn saved_to(path: &str) -> String {
    gettext_f("Saved the support report as {path}", &[("path", path)])
}

/// `cautes report`: a file of the report held a private value.
pub(crate) fn private_value(file: &str) -> String {
    gettext_f(
        "Nothing was saved: {file} would have held a private value",
        &[("file", file)],
    )
}

/// `cautes report`: the machine's description held an identifier that could not be removed.
pub(crate) fn capture_refused() -> String {
    gettext(
        "Nothing was saved: the machine’s description held an identifier that could not be removed",
    )
}

/// `cautes report`: the machine's description could not be recorded and checked.
pub(crate) fn capture_failed() -> String {
    gettext("Nothing was saved: the machine’s description could not be recorded")
}

/// `cautes report`: the archive is too large.
pub(crate) fn report_too_large() -> String {
    gettext("Nothing was saved: the report is larger than 20 MiB")
}

/// `cautes report`: the archive could not be written.
pub(crate) fn not_written(path: &str, problem: &str) -> String {
    gettext_f(
        "{path} could not be written: {problem}",
        &[("path", path), ("problem", problem)],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summaries_read_as_the_dialog_shows_them() {
        assert_eq!(
            system_summary(
                "1.0.0",
                Some("org.gnome.Platform 50"),
                "x86-64",
                Some("6.17.8"),
                3
            ),
            "Cautes 1.0.0 · org.gnome.Platform 50 · x86-64 · Linux 6.17.8 · 3 test engines found"
        );
        assert_eq!(
            system_summary("1.0.0", None, "aarch64", None, 0),
            "Cautes 1.0.0 · aarch64 · no test engines found"
        );
        assert!(recording_subtitle(48).starts_with("48 sensors and the hardware files"));
        assert!(recording_subtitle(0).starts_with("The hardware files Cautes reads"));
        assert_eq!(include_runs_subtitle(0), "No runs yet on this machine.");
        assert!(include_runs_subtitle(1).starts_with("1 run so far. Their settings"));
        assert!(include_runs_subtitle(7).starts_with("Their settings"));
        assert!(too_large_body("27 MiB", true).starts_with("The report would be 27 MiB,"));
    }
}
