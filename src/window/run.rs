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

//! What the window shows of a live run outside the Test view (ui.md 282 to 298): the banner on the
//! other views, the needs-attention mark on the Test page, and the alert "Stop the Test?" of the
//! header's "Stop" and of Ctrl+. (ui.md 1685 to 1692, rule 7).

use std::time::Duration;

use adw::{prelude::*, subclass::prelude::*};
use engine::{session::StopRequest, state::Phase};
use gtk::glib::{self, clone};

use super::{VIEWS, Window};
use crate::{
    application::Application,
    run::{Lifecycle, StressRun},
    words::run::header,
};

/// Where a run is, as the window's parts need it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Live {
    /// No run lives.
    No,
    /// Preparing or running: it can be stopped.
    Stoppable,
    /// Stopping.
    Stopping,
}

/// How `run` lives.
fn live(run: &StressRun) -> Live {
    match run.lifecycle() {
        Lifecycle::Live | Lifecycle::Ending => {
            match run.with_state(|state| state.map(engine::state::RunState::phase)) {
                Some(Phase::Preparing | Phase::Running) => Live::Stoppable,
                Some(Phase::Stopping) => Live::Stopping,
                Some(Phase::Done) | None => Live::No,
            }
        }
        Lifecycle::Idle | Lifecycle::Starting | Lifecycle::Ended => Live::No,
    }
}

impl Window {
    /// Follows the application's run: the banner, the mark and the stop action.
    pub(super) fn follow_run(&self, app: &Application) {
        let run = app.stress_run();
        let mut handlers = Vec::new();
        for property in ["lifecycle", "elapsed", "errors", "title"] {
            handlers.push(run.connect_notify_local(
                Some(property),
                clone!(
                    #[weak(rename_to = window)]
                    self,
                    move |_, _| window.update_run_parts()
                ),
            ));
        }
        // A phase change (stopping) changes no property.
        handlers.push(run.connect_changed(clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.update_run_parts()
        )));
        self.imp()
            .run_handlers
            .replace(Some((run.downgrade(), handlers)));
        self.imp().stack.connect_visible_child_name_notify(clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.update_run_parts()
        ));
        self.imp().banner.connect_button_clicked(clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.show_view(VIEWS[0])
        ));
        self.update_run_parts();
    }

    /// The application's run.
    fn stress_run(&self) -> Option<StressRun> {
        self.application()
            .and_downcast::<Application>()
            .map(|app| app.stress_run().clone())
    }

    /// The banner, the needs-attention mark and the stop action, from the run.
    fn update_run_parts(&self) {
        let Some(run) = self.stress_run() else {
            return;
        };
        let imp = self.imp();
        let live = live(&run);
        let elsewhere = !self.shows_test_view();
        let banner = &imp.banner;
        let reveal = live != Live::No && elsewhere;
        if reveal {
            let title = header::banner(
                &run.title(),
                Duration::from_secs(run.elapsed()),
                run.errors(),
            );
            if banner.title() != title {
                banner.set_title(&title);
            }
            let show = header::banner_show();
            if banner.button_label().as_deref() != Some(show.as_str()) {
                banner.set_button_label(Some(&show));
            }
        }
        if banner.is_revealed() != reveal {
            banner.set_revealed(reveal);
        }
        let test_page = imp.stack.page(&imp.test_view.get());
        let attention = live != Live::No && run.errors() > 0 && elsewhere;
        if test_page.needs_attention() != attention {
            test_page.set_needs_attention(attention);
        }
        self.action_set_enabled("win.stop-test", live == Live::Stoppable);
        // A run that stops or ends by itself closes the alert: "Stop" would do nothing.
        if live != Live::Stoppable {
            let alert = imp.stop_alert.borrow().clone();
            if let Some(alert) = alert {
                alert.force_close();
            }
        }
    }

    /// The alert "Stop the Test?", while the run can be stopped; also over another dialog
    /// (rule 7). "Stop" asks the run to stop as the user's stop.
    pub(crate) fn ask_stop(&self) {
        let Some(run) = self.stress_run() else {
            return;
        };
        if live(&run) != Live::Stoppable {
            return;
        }
        // Open already; one closed without an answer ("Hide Cautes" closes every dialog) is asked
        // again.
        let open = self.imp().stop_alert.borrow().clone();
        if open.is_some_and(|open| self.visible_dialog().as_ref() == Some(open.upcast_ref())) {
            return;
        }
        let words = header::stop_alert();
        let alert = adw::AlertDialog::new(Some(&words.heading), Some(&words.body));
        alert.add_responses(&[("keep", words.keep.as_str()), ("stop", words.stop.as_str())]);
        alert.set_response_appearance("stop", adw::ResponseAppearance::Destructive);
        alert.set_default_response(Some("keep"));
        alert.set_close_response("keep");
        let number = run.number();
        self.imp().stop_alert.replace(Some(alert.clone()));
        glib::spawn_future_local(clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let response = alert.clone().choose_future(Some(&window)).await;
                if window.imp().stop_alert.borrow().as_ref() == Some(&alert) {
                    window.imp().stop_alert.replace(None);
                }
                if response == "stop" && run.number() == number && live(&run) == Live::Stoppable {
                    run.stop(StopRequest::User);
                }
            }
        ));
    }

    /// "Stop the Test?" while it is open, for the checks.
    #[cfg(test)]
    pub(crate) fn stop_alert(&self) -> Option<adw::AlertDialog> {
        self.imp().stop_alert.borrow().clone()
    }

    /// Whether the banner is shown, for the checks.
    #[cfg(test)]
    pub(crate) fn banner(&self) -> Option<glib::GString> {
        let banner = &self.imp().banner;
        banner.is_revealed().then(|| banner.title())
    }

    /// Whether the Test page carries the needs-attention mark, for the checks.
    #[cfg(test)]
    pub(crate) fn test_needs_attention(&self) -> bool {
        let imp = self.imp();
        imp.stack.page(&imp.test_view.get()).needs_attention()
    }
}
