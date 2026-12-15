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

//! The alerts of closing the window and quitting during a run (ui.md, "Alert dialog" and "Closing
//! the window and quitting"): "A Test Is Running", which the close attempts open and update in
//! place, and "Quit and Stop the Test?". The window hides rather than closes, keeping what it shows.

use adw::{prelude::*, subclass::prelude::*};
use engine::session::StopRequest;
use gtk::glib::{self, clone};

use super::Window;
use crate::{
    application::Application,
    background::{AskBody, AttemptId, Response},
    words::background as words,
};

/// The ids of the responses of "A Test Is Running", in their order.
const KEEP: &str = "keep";
const BACKGROUND: &str = "background";
const STOP: &str = "stop";

impl Window {
    /// Hides the window, its state saved: the run goes on, and what the window shows stays.
    pub(crate) fn hide_to_background(&self) {
        if let Err(error) = self.save_window_state() {
            tracing::warn!("Failed to save the window state: {error}");
        }
        self.set_visible(false);
    }

    /// Opens "A Test Is Running" for `attempt` with `body`, and "Keep Testing in the Background"
    /// when `offer_background`; the alert open for the same attempt is updated in place.
    pub(crate) fn show_close_alert(
        &self,
        attempt: AttemptId,
        body: AskBody,
        offer_background: bool,
    ) {
        let imp = self.imp();
        let open = imp.close_alert.borrow().clone();
        let alert = match open {
            Some((open_attempt, alert)) if open_attempt == attempt => alert,
            open => {
                if let Some((_, old)) = open {
                    imp.close_alert.replace(None);
                    old.force_close();
                }
                let alert = adw::AlertDialog::new(Some(&words::running_heading()), None);
                imp.close_alert.replace(Some((attempt, alert.clone())));
                alert.connect_response(
                    None,
                    clone!(
                        #[weak(rename_to = window)]
                        self,
                        move |_, response| window.close_alert_answered(attempt, response)
                    ),
                );
                if !self.is_visible() {
                    self.present();
                }
                alert.present(Some(self));
                alert
            }
        };
        alert.set_body(&words::running_body(body));
        for id in [KEEP, BACKGROUND, STOP] {
            if alert.has_response(id) {
                alert.remove_response(id);
            }
        }
        alert.add_response(KEEP, &words::keep_window_open());
        if offer_background {
            alert.add_response(BACKGROUND, &words::keep_testing());
            alert.set_response_appearance(BACKGROUND, adw::ResponseAppearance::Suggested);
        }
        alert.add_response(STOP, &words::stop_and_close());
        alert.set_response_appearance(STOP, adw::ResponseAppearance::Destructive);
        alert.set_default_response(Some(KEEP));
        alert.set_close_response(KEEP);
    }

    /// Closes "A Test Is Running" without answering it.
    pub(crate) fn close_close_alert(&self) {
        let open = self.imp().close_alert.take();
        if let Some((_, alert)) = open {
            alert.force_close();
        }
    }

    /// The alert of `attempt` was answered with `response`.
    fn close_alert_answered(&self, attempt: AttemptId, response: &str) {
        let imp = self.imp();
        let current = imp
            .close_alert
            .borrow()
            .as_ref()
            .is_some_and(|(open, _)| *open == attempt);
        if !current {
            // Closed by the application: the attempt is over already.
            return;
        }
        imp.close_alert.replace(None);
        let response = match response {
            BACKGROUND => Response::KeepTesting,
            STOP => Response::StopAndClose,
            _ => Response::KeepWindowOpen,
        };
        if let Some(app) = self.application().and_downcast::<Application>() {
            app.close_response(attempt, response);
        }
    }

    /// "Quit and Stop the Test?": "Stop and Quit" stops the run as a quit and quits once it ended.
    pub(crate) fn ask_quit(&self) {
        let imp = self.imp();
        // Open already; one closed without an answer (the demo's next shot) is asked again.
        if self
            .quit_alert()
            .is_some_and(|open| self.visible_dialog().as_ref() == Some(open.upcast_ref()))
        {
            return;
        }
        let alert = adw::AlertDialog::new(Some(&words::quit_heading()), Some(&words::quit_body()));
        alert.add_responses(&[
            ("cancel", &words::cancel()),
            (STOP, &words::stop_and_quit()),
        ]);
        alert.set_response_appearance(STOP, adw::ResponseAppearance::Destructive);
        alert.set_default_response(Some("cancel"));
        alert.set_close_response("cancel");
        imp.quit_alert.replace(Some(alert.clone()));
        glib::spawn_future_local(clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let response = alert.clone().choose_future(Some(&window)).await;
                if window.quit_alert().as_ref() == Some(&alert) {
                    window.imp().quit_alert.replace(None);
                }
                if response == STOP
                    && let Some(app) = window.application().and_downcast::<Application>()
                {
                    app.stop_and_quit(StopRequest::Quit);
                }
            }
        ));
    }

    /// "A Test Is Running" while it is open: its body and its responses, for the demo's shots and
    /// the checks.
    pub(crate) fn close_alert(&self) -> Option<adw::AlertDialog> {
        self.imp()
            .close_alert
            .borrow()
            .as_ref()
            .map(|(_, alert)| alert.clone())
    }

    /// "Quit and Stop the Test?" while it is open.
    pub(crate) fn quit_alert(&self) -> Option<adw::AlertDialog> {
        self.imp().quit_alert.borrow().clone()
    }
}
