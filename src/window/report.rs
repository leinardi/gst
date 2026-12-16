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

//! The support report from the window (ui.md, "Support report"): the dialog "Save Support Report"
//! that lists what the report holds, with this machine's summaries and the switch "Include the
//! Last Five Runs", then the file chooser; the report is made off the main thread and saved
//! through the portal, and the dialog shows it is saving until a toast or an alert tells how it
//! went.

use std::{cell::Cell, rc::Rc};

use adw::prelude::*;
use gtk::{
    gio,
    glib::{self, clone},
};
use machine::capture::CheckError;

use super::Window;
use crate::{
    application::Application,
    log,
    report::{self, ReportError, Request, summary},
    words::report as words,
};

/// One MiB, for the size an alert names.
const MIB: usize = 1024 * 1024;

/// The parts of an open dialog that saving changes. The dialog's handlers hold it, so it holds the
/// widgets weakly: a closed dialog is freed.
struct Open {
    dialog: glib::WeakRef<adw::Dialog>,
    save: glib::WeakRef<gtk::Button>,
    status: glib::WeakRef<gtk::Label>,
    include: glib::WeakRef<adw::SwitchRow>,
    /// The file's name, `cautes-report-<date>.tar.gz`.
    name: String,
    /// Whether the report is being made or written.
    saving: Cell<bool>,
    /// Cancelled when the dialog closes: a report made meanwhile is not written, and a write under
    /// way stops, leaving no file.
    cancellable: gio::Cancellable,
}

impl Open {
    /// Whether the dialog was closed.
    fn closed(&self) -> bool {
        self.cancellable.is_cancelled()
    }

    /// Closes the dialog, if it is still there.
    fn close(&self) {
        if let Some(dialog) = self.dialog.upgrade() {
            dialog.close();
        }
    }

    /// Whether the switch includes the last runs.
    fn include_runs(&self) -> bool {
        self.include
            .upgrade()
            .is_some_and(|include| include.is_active())
    }
}

/// How saving ended, when it did not end saved.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Failure {
    /// A check found a private value.
    Refused,
    /// The archive is this many bytes, over the limit.
    TooLarge(usize),
    /// The report could not be made; the log says why.
    NotMade,
    /// The chosen file could not be written: why, in GLib's words.
    NotWritten(String),
}

impl Failure {
    /// The failure of a report that was not made.
    fn of(error: &ReportError) -> Self {
        match error {
            ReportError::Capture(CheckError::Findings(_)) | ReportError::PrivateValue(_) => {
                Self::Refused
            }
            ReportError::TooLarge(bytes) => Self::TooLarge(*bytes),
            ReportError::Capture(
                CheckError::NotWritten | CheckError::Replay | CheckError::Json(_),
            )
            | ReportError::Io(_) => Self::NotMade,
        }
    }
}

/// What the alert of a failure offers besides "Close".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Retry {
    /// "Try Without the Runs": the dialog again, the runs left out.
    WithoutRuns,
    /// "Choose Another Folder…": the dialog again as it was, and the file chooser at once.
    AnotherFolder,
}

impl Retry {
    /// The retry of `failure`, if any: without the runs when they were included and could be the
    /// cause, another folder when the file could not be written.
    const fn of(failure: &Failure, include_runs: bool) -> Option<Self> {
        match failure {
            Failure::NotWritten(_) => Some(Self::AnotherFolder),
            Failure::Refused | Failure::TooLarge(_) if include_runs => Some(Self::WithoutRuns),
            Failure::Refused | Failure::TooLarge(_) | Failure::NotMade => None,
        }
    }
}

impl Window {
    /// Opens the dialog of the support report over the window, the runs left out.
    pub(crate) fn ask_support_report(&self) {
        self.present_support_report(false, false);
    }

    /// Opens the dialog with the switch of the runs at `include_runs`, and with `save_now` goes on
    /// to the file chooser at once, as "Choose Another Folder…" does.
    fn present_support_report(&self, include_runs: bool, save_now: bool) {
        let Some(app) = self.application().and_downcast::<Application>() else {
            return;
        };
        let name = report::file_name(&crate::time::now_local());
        let runs = app.history().map_or(0, |history| history.listed().len());
        let sensors = sensor_count(&app);

        let cancel = gtk::Button::with_label(&words::cancel());
        let save = gtk::Button::builder()
            .label(words::save())
            .css_classes(["suggested-action"])
            .build();
        let header = adw::HeaderBar::builder()
            .show_start_title_buttons(false)
            .show_end_title_buttons(false)
            .build();
        header.pack_start(&cancel);
        header.pack_end(&save);

        let (page, status, system, include) = report_page(&name, runs, sensors, include_runs);
        let view = adw::ToolbarView::new();
        view.add_top_bar(&header);
        view.set_content(Some(&page));
        let dialog = adw::Dialog::builder()
            .title(words::heading())
            .content_width(560)
            .content_height(680)
            .child(&view)
            .default_widget(&save)
            .build();

        let open = Rc::new(Open {
            dialog: dialog.downgrade(),
            save: save.downgrade(),
            status: status.downgrade(),
            include: include.downgrade(),
            name,
            saving: Cell::new(false),
            cancellable: gio::Cancellable::new(),
        });
        cancel.connect_clicked(clone!(
            #[weak]
            dialog,
            move |_| {
                dialog.close();
            }
        ));
        dialog.connect_closed(clone!(
            #[strong]
            open,
            move |_| open.cancellable.cancel()
        ));
        save.connect_clicked(clone!(
            #[weak(rename_to = window)]
            self,
            #[strong]
            open,
            move |_| window.save_support_report(&open)
        ));
        dialog.present(Some(self));
        self.read_system_summary(&system);
        if save_now {
            self.save_support_report(&open);
        }
    }

    /// Fills the subtitle of "Cautes and This System" with this machine's summary, read off the main
    /// thread.
    fn read_system_summary(&self, row: &adw::ActionRow) {
        let Some(app) = self.application().and_downcast::<Application>() else {
            return;
        };
        let Some(source) = app
            .conditions()
            .and_then(crate::conditions::Conditions::source)
        else {
            return;
        };
        let root = source.root().clone();
        let libexec = app.paths().libexec.clone();
        glib::spawn_future_local(clone!(
            #[weak]
            row,
            async move {
                let read = gio::spawn_blocking(move || summary::Facts::read(&root, &libexec)).await;
                if let Ok(facts) = read {
                    row.set_subtitle(&summary_of(&facts));
                } else {
                    tracing::error!("Reading the report's summary panicked");
                }
            }
        ));
    }

    /// The request of a report of the machine the window shows, this one or the demo's, and
    /// whether it is this one: then the host name is a private value, read with the report.
    fn report_request(&self, include_runs: bool) -> Option<(Request, bool)> {
        let app = self.application().and_downcast::<Application>()?;
        let source = app
            .conditions()
            .and_then(crate::conditions::Conditions::source)?;
        let paths = app.paths();
        let live = matches!(*source, crate::machine_source::MachineSource::Live { .. });
        let request = Request {
            root: source.root().clone(),
            libexec: paths.libexec.clone(),
            runs: include_runs.then(|| paths.runs.clone()),
            host_name: None,
            home: Some(glib::home_dir()),
            now: crate::time::now_local(),
            ring: log::ring(),
        };
        Some((request, live))
    }

    /// Asks where to save the report, then shows the dialog saving while the report is made off
    /// the main thread and written there; a toast or an alert tells how it went. A dialog closed
    /// meanwhile writes nothing.
    fn save_support_report(&self, open: &Rc<Open>) {
        if open.saving.get() {
            return;
        }
        let include_runs = open.include_runs();
        let Some((request, live)) = self.report_request(include_runs) else {
            tracing::warn!("No support report: the window has no machine yet");
            open.close();
            self.toast(&words::not_saved());
            return;
        };
        glib::spawn_future_local(clone!(
            #[weak(rename_to = window)]
            self,
            #[strong]
            open,
            async move {
                let filter = gtk::FileFilter::new();
                filter.set_name(Some(&words::filter()));
                filter.add_mime_type("application/gzip");
                filter.add_suffix("tar.gz");
                let filters = gio::ListStore::new::<gtk::FileFilter>();
                filters.append(&filter);
                let chooser = gtk::FileDialog::builder()
                    .initial_name(open.name.as_str())
                    .filters(&filters)
                    .modal(true)
                    .build();
                let file = match chooser.save_future(Some(&window)).await {
                    Ok(file) => file,
                    Err(error) => {
                        if !error.matches(gtk::DialogError::Dismissed) {
                            tracing::warn!(%error, "The file chooser failed");
                            open.close();
                            window.toast(&words::not_saved());
                        }
                        return;
                    }
                };
                if open.closed() {
                    return;
                }
                show_saving(&open, true);
                let ended = make_and_write(&file, request, live, &open).await;
                if open.closed() {
                    return;
                }
                show_saving(&open, false);
                open.close();
                match ended {
                    Ok(()) => {
                        let shown = file.basename().map_or_else(
                            || open.name.clone(),
                            |base| base.to_string_lossy().into_owned(),
                        );
                        window.toast_saved(&shown, &file);
                    }
                    Err(failure) => window.alert_report_failed(&failure, include_runs, &open.name),
                }
            }
        ));
    }

    /// The toast of a saved report, with "Open Folder", which shows `file` in its folder.
    fn toast_saved(&self, name: &str, file: &gio::File) {
        let toast = adw::Toast::builder()
            .title(words::saved(name))
            .use_markup(false)
            .button_label(words::open_folder())
            .build();
        toast.connect_button_clicked(clone!(
            #[weak(rename_to = window)]
            self,
            #[strong]
            file,
            move |_| {
                gtk::FileLauncher::new(Some(&file)).open_containing_folder(
                    Some(&window),
                    gio::Cancellable::NONE,
                    |result| {
                        if let Err(error) = result {
                            tracing::warn!(%error, "The report's folder could not be opened");
                        }
                    },
                );
            }
        ));
        self.add_toast(toast);
    }

    /// The alert of a report that was not saved, with what can be done next: without the runs
    /// when they were included, or in another folder when the file could not be written.
    fn alert_report_failed(&self, failure: &Failure, include_runs: bool, name: &str) {
        let (heading, body) = match failure {
            Failure::Refused => (words::refused_heading(), words::refused_body(include_runs)),
            Failure::TooLarge(bytes) => (
                words::too_large_heading(),
                words::too_large_body(&format!("{} MiB", bytes.div_ceil(MIB)), include_runs),
            ),
            Failure::NotMade => (words::not_written_heading(), words::not_made_body()),
            Failure::NotWritten(reason) => (
                words::not_written_heading(),
                words::not_written_body(name, reason),
            ),
        };
        let alert = adw::AlertDialog::new(Some(&heading), Some(&body));
        alert.add_response("close", &words::close());
        let retry = Retry::of(failure, include_runs);
        if let Some(retry) = retry {
            let label = match retry {
                Retry::WithoutRuns => words::without_runs(),
                Retry::AnotherFolder => words::another_folder(),
            };
            alert.add_response("again", &label);
            alert.set_response_appearance("again", adw::ResponseAppearance::Suggested);
            alert.set_default_response(Some("again"));
        } else {
            alert.set_default_response(Some("close"));
        }
        alert.set_close_response("close");
        alert.connect_response(
            None,
            clone!(
                #[weak(rename_to = window)]
                self,
                move |_, response| {
                    match (response, retry) {
                        ("again", Some(Retry::WithoutRuns)) => {
                            window.present_support_report(false, false);
                        }
                        ("again", Some(Retry::AnotherFolder)) => {
                            window.present_support_report(include_runs, true);
                        }
                        _ => {}
                    }
                }
            ),
        );
        alert.present(Some(self));
    }
}

/// The dialog's page: the intro and its status line, "Always Included" with this machine's
/// summaries, "Optional" with the switch of the runs, and the privacy promise. Returns the page,
/// the status line, the row of the system, filled in once read, and the switch.
fn report_page(
    name: &str,
    runs: usize,
    sensors: usize,
    include_runs: bool,
) -> (
    adw::PreferencesPage,
    gtk::Label,
    adw::ActionRow,
    adw::SwitchRow,
) {
    let status = gtk::Label::builder()
        .label(words::ready(name))
        .wrap(true)
        .xalign(0.0)
        .accessible_role(gtk::AccessibleRole::Status)
        .css_classes(["caption", "dim-label"])
        .build();
    let text = gtk::Box::new(gtk::Orientation::Vertical, 6);
    text.append(
        &gtk::Label::builder()
            .label(words::intro())
            .wrap(true)
            .xalign(0.0)
            .build(),
    );
    text.append(&status);
    let top = adw::PreferencesGroup::new();
    top.add(&text);

    let system = row(
        &words::system_title(),
        &words::system_summary(
            crate::config::VERSION,
            None,
            std::env::consts::ARCH,
            None,
            0,
        ),
        "computer-symbolic",
    );
    let always = adw::PreferencesGroup::builder()
        .title(words::always_included())
        .build();
    always.add(&system);
    always.add(&row(
        &words::hardware_title(),
        &words::hardware_subtitle(),
        "cautes-cpu-symbolic",
    ));
    always.add(&row(
        &words::recording_title(),
        &words::recording_subtitle(sensors),
        "media-record-symbolic",
    ));
    always.add(&row(
        &words::log_title(),
        &words::log_subtitle(),
        "utilities-terminal-symbolic",
    ));

    let include = adw::SwitchRow::builder()
        .title(words::include_runs())
        .subtitle(words::include_runs_subtitle(runs))
        .active(include_runs && runs > 0)
        .sensitive(runs > 0)
        .build();
    let optional = adw::PreferencesGroup::builder()
        .title(words::optional())
        .build();
    optional.add(&include);

    let note = gtk::Box::builder().spacing(12).build();
    note.append(
        &gtk::Image::builder()
            .icon_name("channel-secure-symbolic")
            .valign(gtk::Align::Start)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .css_classes(["dim-label"])
            .build(),
    );
    note.append(
        &gtk::Label::builder()
            .label(words::privacy())
            .wrap(true)
            .xalign(0.0)
            .hexpand(true)
            .css_classes(["dim-label"])
            .build(),
    );
    let privacy = adw::PreferencesGroup::new();
    privacy.add(&note);

    let page = adw::PreferencesPage::new();
    for group in [&top, &always, &optional, &privacy] {
        page.add(group);
    }
    (page, status, system, include)
}

/// The number of sensor channels of the machine the window shows, once read; zero before.
fn sensor_count(app: &Application) -> usize {
    app.conditions()
        .and_then(|conditions| {
            let source = conditions.source()?;
            conditions.reads().snapshot_read(&source)
        })
        .map_or(0, |snapshot| {
            snapshot.sensors.devices.value().map_or(0, |devices| {
                devices
                    .iter()
                    .filter_map(|device| device.channels.value())
                    .map(Vec::len)
                    .sum()
            })
        })
}

/// An action row of the dialog's list, with its icon.
fn row(title: &str, subtitle: &str, icon: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(title)
        .subtitle(subtitle)
        .use_markup(false)
        .build();
    row.add_prefix(
        &gtk::Image::builder()
            .icon_name(icon)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build(),
    );
    row
}

/// The summary of "Cautes and This System" from the facts of the report's README.
fn summary_of(facts: &summary::Facts) -> String {
    // "org.gnome.Platform/x86_64/50" reads "org.gnome.Platform 50".
    let runtime = facts
        .flatpak
        .as_ref()
        .and_then(|flatpak| flatpak.runtime.as_deref())
        .map(|runtime| {
            let mut parts = runtime.split('/');
            let name = parts.next().unwrap_or(runtime);
            parts
                .next_back()
                .map_or_else(|| name.to_owned(), |branch| format!("{name} {branch}"))
        });
    let kernel = facts
        .kernel
        .as_deref()
        .map(|kernel| kernel.split('-').next().unwrap_or(kernel));
    words::system_summary(
        &facts.version,
        runtime.as_deref(),
        &facts.arch.replace('_', "-"),
        kernel,
        summary::engine_kinds(&facts.engines),
    )
}

/// Shows the dialog saving, or not: a spinner in place of "Save…", at its size, the status line
/// that says so, and the switch insensitive.
fn show_saving(open: &Open, saving: bool) {
    open.saving.set(saving);
    if let Some(save) = open.save.upgrade() {
        if saving {
            save.set_width_request(save.width());
            let spinner = adw::Spinner::new();
            spinner.update_property(&[gtk::accessible::Property::Label(&words::saving_label())]);
            save.set_child(Some(&spinner));
        } else {
            save.set_label(&words::save());
            save.set_width_request(-1);
        }
        save.set_sensitive(!saving);
    }
    if let Some(status) = open.status.upgrade() {
        status.set_label(&if saving {
            words::saving(&open.name)
        } else {
            words::ready(&open.name)
        });
    }
    if let Some(include) = open.include.upgrade() {
        include.set_sensitive(!saving);
    }
}

/// Makes the report off the main thread, then writes it to `file`. Closing the dialog meanwhile
/// cancels both: a report made is not written, and a write under way stops without leaving a
/// file. A cancelled save ends `Ok`; the caller sees the dialog closed.
async fn make_and_write(
    file: &gio::File,
    request: Request,
    live: bool,
    open: &Open,
) -> Result<(), Failure> {
    // The host name is read off the main thread, with the rest of the report.
    let built = gio::spawn_blocking(move || {
        let mut request = request;
        if live {
            request.host_name = report::host_name();
        }
        report::build(&request)
    })
    .await;
    let report = match built {
        Ok(Ok(report)) => report,
        Ok(Err(error)) => {
            tracing::error!(%error, "The support report was not made");
            return Err(Failure::of(&error));
        }
        Err(_) => {
            tracing::error!("Making the support report panicked");
            return Err(Failure::NotMade);
        }
    };
    if open.closed() {
        return Ok(());
    }
    let (sender, receiver) = async_channel::bounded(1);
    file.replace_contents_async(
        report.bytes,
        None,
        false,
        gio::FileCreateFlags::REPLACE_DESTINATION,
        Some(&open.cancellable),
        move |result| {
            let _closed = sender.try_send(result.map(|_| ()).map_err(|(_, error)| error));
        },
    );
    match receiver.recv().await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) if error.matches(gio::IOErrorEnum::Cancelled) => Ok(()),
        Ok(Err(error)) => {
            tracing::error!(%error, "The support report could not be written");
            Err(Failure::NotWritten(error.message().to_owned()))
        }
        Err(_) => {
            tracing::error!("Writing the support report ended without a result");
            Err(Failure::NotWritten(words::not_saved()))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;

    #[test]
    fn each_failure_offers_its_retry() {
        assert_eq!(
            Failure::of(&ReportError::PrivateValue("log.txt".to_owned())),
            Failure::Refused
        );
        assert_eq!(
            Failure::of(&ReportError::TooLarge(28 * MIB)),
            Failure::TooLarge(28 * MIB)
        );
        assert_eq!(
            Failure::of(&ReportError::Io(io::Error::other("no room"))),
            Failure::NotMade
        );
        assert_eq!(Retry::of(&Failure::Refused, true), Some(Retry::WithoutRuns));
        assert_eq!(Retry::of(&Failure::Refused, false), None);
        assert_eq!(
            Retry::of(&Failure::TooLarge(1), true),
            Some(Retry::WithoutRuns)
        );
        assert_eq!(Retry::of(&Failure::NotMade, true), None);
        assert_eq!(
            Retry::of(&Failure::NotWritten("no space".to_owned()), false),
            Some(Retry::AnotherFolder)
        );
    }
}
