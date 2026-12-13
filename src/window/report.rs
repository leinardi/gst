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

//! The support report from the window (ui.md, "Support report"): the alert dialog that lists its
//! contents, with the switch "Include the Last Five Runs", then the file chooser; the report is
//! made off the main thread and saved through the portal.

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
    report::{self, ReportError, Request},
    words::report as words,
};

impl Window {
    /// Opens the dialog of the support report over the window: what it holds, and the switch
    /// "Include the Last Five Runs".
    pub(crate) fn ask_support_report(&self) {
        let alert = adw::AlertDialog::new(Some(&words::heading()), Some(&words::body()));
        let include = adw::SwitchRow::builder()
            .title(words::include_runs())
            .subtitle(words::include_runs_subtitle())
            .build();
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .build();
        list.append(&include);
        alert.set_extra_child(Some(&list));
        alert.add_responses(&[("cancel", &words::cancel()), ("save", &words::save())]);
        alert.set_response_appearance("save", adw::ResponseAppearance::Suggested);
        alert.set_default_response(Some("save"));
        alert.set_close_response("cancel");
        alert.connect_response(
            None,
            clone!(
                #[weak(rename_to = window)]
                self,
                #[weak]
                include,
                move |_, response| {
                    if response == "save" {
                        window.save_support_report(include.is_active());
                    }
                }
            ),
        );
        alert.present(Some(self));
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

    /// Asks where to save the report, makes it off the main thread and writes it there; a toast
    /// tells how it went.
    fn save_support_report(&self, include_runs: bool) {
        let Some((request, live)) = self.report_request(include_runs) else {
            tracing::warn!("No support report: the window has no machine yet");
            self.toast(&words::not_saved());
            return;
        };
        let name = report::file_name(&request.now);
        glib::spawn_future_local(clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let filter = gtk::FileFilter::new();
                filter.set_name(Some(&words::filter()));
                filter.add_mime_type("application/gzip");
                filter.add_suffix("tar.gz");
                let filters = gio::ListStore::new::<gtk::FileFilter>();
                filters.append(&filter);
                let chooser = gtk::FileDialog::builder()
                    .initial_name(name.as_str())
                    .filters(&filters)
                    .modal(true)
                    .build();
                let file = match chooser.save_future(Some(&window)).await {
                    Ok(file) => file,
                    Err(error) => {
                        if !error.matches(gtk::DialogError::Dismissed) {
                            tracing::warn!(%error, "The file chooser failed");
                            window.toast(&words::not_saved());
                        }
                        return;
                    }
                };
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
                        window.toast(&match error {
                            ReportError::Capture(CheckError::Findings(_))
                            | ReportError::PrivateValue(_) => words::refused(),
                            ReportError::TooLarge(_) => words::too_large(),
                            ReportError::Capture(
                                CheckError::NotWritten | CheckError::Replay | CheckError::Json(_),
                            )
                            | ReportError::Io(_) => words::not_saved(),
                        });
                        return;
                    }
                    Err(_) => {
                        tracing::error!("Making the support report panicked");
                        window.toast(&words::not_saved());
                        return;
                    }
                };
                match file
                    .replace_contents_future(
                        report.bytes,
                        None,
                        false,
                        gio::FileCreateFlags::REPLACE_DESTINATION,
                    )
                    .await
                {
                    Ok(_) => {
                        let shown = file
                            .basename()
                            .map_or(name, |base| base.to_string_lossy().into_owned());
                        window.toast(&words::saved(&shown));
                    }
                    Err((_, error)) => {
                        tracing::error!(%error, "The support report could not be written");
                        window.toast(&words::not_saved());
                    }
                }
            }
        ));
    }
}
