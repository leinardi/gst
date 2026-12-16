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

//! The desktop notifications' side on the main thread (ui.md, "Notifications"): what sends them
//! as the run goes, and the actions `app.show` and `app.stop-test` of their buttons. Application
//! actions, so that the notification portal can activate them through D-Bus activation, with Cautes
//! started for them when it is not running.

use std::rc::Rc;

use adw::{prelude::*, subclass::prelude::*};
use engine::state::ErrorEntry;
use gtk::{
    gio,
    glib::{self, clone},
};

use super::Application;
use crate::{
    notify::{self, EndPreference, Kind, Notifications, Notifier, Owner, Target},
    run::{End, RunToken, StressRun},
    settings,
    window::VIEWS,
};

/// Whether showing the window withdraws "Cautes Keeps Testing".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Withdraw {
    /// It does: a launch, the tray, a current notification's action.
    KeepsTesting,
    /// It leaves every notification alone: a stale notification's action.
    Nothing,
}

impl Application {
    /// Chooses where notifications go, follows the run for them and adds their actions. Called
    /// once, in `startup`.
    pub(super) fn setup_notifications(&self) {
        let imp = self.imp();
        // The demo runs on a private bus with no notification server, and the checks may have
        // chosen the recording already.
        if self.demo_controls().is_some() {
            self.record_notifications();
        } else if imp.notifications.get().is_none() {
            let notifier: Rc<dyn Notifier> = Rc::new(notify::Desktop::new(self));
            imp.notifications
                .set(Notifications::new(notifier, RunToken::this_process()))
                .ok();
        }
        let show = gio::ActionEntry::builder("show")
            .parameter_type(Some(glib::VariantTy::STRING))
            .activate(|app: &Self, _, target| {
                app.show_from_notification(target.and_then(glib::Variant::str));
            })
            .build();
        let stop_test = gio::ActionEntry::builder("stop-test")
            .parameter_type(Some(glib::VariantTy::STRING))
            .activate(|app: &Self, _, target| {
                app.stop_from_notification(target.and_then(glib::Variant::str));
            })
            .build();
        self.add_action_entries([show, stop_test]);
        let run = self.stress_run();
        run.connect_first_error(clone!(
            #[weak(rename_to = app)]
            self,
            move |run, entry| app.notify_first_error(run, entry)
        ));
        // A phase change (stopping) changes no property.
        run.connect_changed(clone!(
            #[weak(rename_to = app)]
            self,
            move |run| {
                if let (Some(notifications), Some(token)) = (app.notifications(), run.token())
                    && run.busy()
                    && !run.stoppable()
                {
                    notifications.stopping(token);
                }
            }
        ));
    }

    /// Sends the notifications to a recording, not to the desktop: the demo's, and the checks'
    /// before `startup`.
    pub(crate) fn record_notifications(&self) {
        let imp = self.imp();
        if imp.notifications.get().is_some() {
            return;
        }
        let recording = Rc::new(notify::Recording::default());
        imp.recording.set(Rc::clone(&recording)).ok();
        imp.notifications
            .set(Notifications::new(recording, RunToken::this_process()))
            .ok();
    }

    fn notifications(&self) -> Option<&Notifications> {
        self.imp().notifications.get()
    }

    /// The notification of `kind` the demo's recording shows, for the checks.
    #[cfg(test)]
    pub(crate) fn recorded_notification(&self, kind: Kind) -> Option<notify::Recorded> {
        self.imp().recording.get()?.shown(kind)
    }

    /// How many notifications of `kind` the recording was sent, for the checks.
    #[cfg(test)]
    pub(crate) fn recorded_sends(&self, kind: Kind) -> usize {
        self.imp()
            .recording
            .get()
            .map_or(0, |recording| recording.sent(kind))
    }

    /// Whether `key`, a notification's switch in Preferences, is on.
    fn notifies(&self, key: &str) -> bool {
        self.settings().boolean(key)
    }

    /// A run went live: the notifications of the runs before it go, an earlier process's too.
    pub(super) fn withdraw_notifications(&self) {
        if let Some(notifications) = self.notifications() {
            notifications.run_started();
        }
    }

    /// The window hid during a run: "Cautes Keeps Testing", on every hide (rule 54), whatever the
    /// switches say.
    pub(super) fn notify_keeps_testing(&self) {
        let run = self.stress_run();
        let (Some(notifications), Some(token)) = (self.notifications(), run.token()) else {
            return;
        };
        if !run.busy() {
            return;
        }
        // Rule 53: no "Stop Test" for a run that already stops.
        let notification = notify::Notification {
            stop_test: run.stoppable(),
            ..notify::keeps_testing(&run.title())
        };
        notifications.send(
            Kind::KeepsTesting,
            notification,
            Target {
                kind: Kind::KeepsTesting,
                token,
                record: None,
            },
        );
    }

    fn notify_first_error(&self, run: &StressRun, entry: &ErrorEntry) {
        let (Some(notifications), Some(token)) = (self.notifications(), run.token()) else {
            return;
        };
        if !self.notifies(settings::NOTIFY_FIRST_ERROR) {
            return;
        }
        let stops = run.with_outline(|outline| {
            outline
                .request
                .as_ref()
                .is_some_and(|request| request.first_error == engine::supervisor::FirstError::Stop)
        });
        let Some(notification) =
            run.with_state(|state| state.map(|state| notify::first_error(entry, state, stops)))
        else {
            return;
        };
        notifications.send(
            Kind::FirstError,
            notification,
            Target {
                kind: Kind::FirstError,
                token,
                record: None,
            },
        );
    }

    /// The run's session returned: its end, or its safety stop, before any quit that follows.
    pub(super) fn notify_end(&self, run: &StressRun) {
        let (Some(notifications), Some(token)) = (self.notifications(), run.token()) else {
            return;
        };
        let Some(End::Finished {
            directory,
            not_saved,
            ..
        }) = run.end()
        else {
            return;
        };
        let unit = settings::temperature_unit(self.settings());
        let title = run.title();
        let Some((preference, notification)) =
            run.with_state(|state| state.and_then(|state| notify::end(&title, state, unit)))
        else {
            return;
        };
        let key = match preference {
            EndPreference::End => settings::NOTIFY_END,
            EndPreference::SafetyStop => settings::NOTIFY_SAFETY_STOP,
        };
        if !self.notifies(key) {
            return;
        }
        let record = not_saved
            .is_none()
            .then(|| directory.file_name()?.to_str().map(str::to_owned))
            .flatten();
        notifications.send(
            Kind::End,
            notification,
            Target {
                kind: Kind::End,
                token,
                record,
            },
        );
    }

    /// The window was shown: "Cautes Keeps Testing" goes, unless the show came from a stale
    /// notification.
    pub(super) fn withdraw_on_show(&self, withdraw: Withdraw) {
        if withdraw == Withdraw::KeepsTesting
            && let Some(notifications) = self.notifications()
        {
            notifications.withdraw(Kind::KeepsTesting);
        }
    }

    /// The window shown on the Test view's main page, made first when Cautes was started for a
    /// notification's action.
    fn show_test_view(&self, withdraw: Withdraw) -> Option<crate::window::Window> {
        if self.main_window().is_none() {
            // Started for the action: `activate` makes the window.
            self.activate();
        }
        self.show_window(withdraw);
        let window = self.main_window()?;
        window.show_view(VIEWS[0]);
        Some(window)
    }

    /// "Show", or a click on the notification: withdraws it when it is the current one (or an
    /// earlier process's), shows the window on the Test view and, with no run shown, opens the
    /// result of the run it names.
    fn show_from_notification(&self, target: Option<&str>) {
        let target = target.and_then(Target::parse);
        let withdraw = match (&target, self.notifications()) {
            (Some(target), Some(notifications)) => match notifications.owner(target) {
                Owner::Current | Owner::Cold => {
                    notifications.withdraw(target.kind);
                    Withdraw::KeepsTesting
                }
                Owner::Stale => Withdraw::Nothing,
            },
            (None, _) | (_, None) => Withdraw::Nothing,
        };
        let Some(window) = self.show_test_view(withdraw) else {
            return;
        };
        let Some(record) = target.and_then(|target| target.record) else {
            return;
        };
        if !engine::record::is_run_name(&record) {
            tracing::warn!(name = %record, "A notification named a record that is not a run's");
            return;
        }
        // The run the next start shows is already being opened.
        if window.test_view().shows_run() || settings::shown_run(self.settings()) == record {
            return;
        }
        window.open_result(self.paths().runs.join(record), || {});
    }

    /// "Stop Test": as "Show", then the alert "Stop the Test?", only for the current notification
    /// of the live run while it can be stopped. Any other only shows the window.
    fn stop_from_notification(&self, target: Option<&str>) {
        let run = self.stress_run();
        let target = target.and_then(Target::parse).filter(|target| {
            run.stoppable()
                && run.token() == Some(target.token)
                && self
                    .notifications()
                    .is_some_and(|notifications| notifications.owner(target) == Owner::Current)
        });
        let Some(target) = target else {
            self.show_test_view(Withdraw::Nothing);
            return;
        };
        if let Some(notifications) = self.notifications() {
            notifications.withdraw(target.kind);
        }
        if let Some(window) = self.show_test_view(Withdraw::KeepsTesting) {
            window.ask_stop();
        }
    }
}
