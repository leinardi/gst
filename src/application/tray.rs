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

//! The tray icon's side on the main thread (ui.md, "Tray icon and menu"; architecture.md, "Desktop
//! integration"): starts the tray, publishes its model when it changes, and applies its clicks.
//! Taken over from GX52's `application/background.rs`, with Cautes's model and actions; the tray
//! runs for as long as the application does. The demo starts none: its tray is the model alone,
//! published while its switch "Tray Available" is on, and its clicks are the checks'.

use std::time::Duration;

use adw::{prelude::*, subclass::prelude::*};
use engine::state::Phase;
use gtk::glib::{self, clone};

use super::Application;
use crate::{
    run::{Lifecycle, StressRun},
    settings,
    tray::{
        self, CautesTray, TrayAction, TrayAvailability, TrayGeneration, TrayHandle, TrayMessage,
        WatcherReport,
    },
    tray_model::{self, Hottest, RunShown, TrayModel},
    window::{VIEWS, Window},
};

/// Whether a watcher report brings the window back: the tray host that showed the icon went away
/// while the window is hidden, so nothing would lead back to it. Never while quitting, which would
/// keep the application from ending.
fn recovers_window(report: WatcherReport, window_shown: bool, quitting: bool) -> bool {
    report == WatcherReport::Lost && !window_shown && !quitting
}

/// Whether `action` shows the window, shown (`window_shown`) or not: such a click's activation
/// token goes to the window, every other click's ends its launch.
const fn shows_window(action: TrayAction, window_shown: bool) -> bool {
    match action {
        TrayAction::ToggleWindow => !window_shown,
        TrayAction::Stop | TrayAction::Start(_) => true,
        TrayAction::Quit
        | TrayAction::Registered
        | TrayAction::WatcherOnline
        | TrayAction::WatcherOffline => false,
    }
}

/// The dialogs shown over a window, top first.
trait DialogStack {
    type Dialog: PartialEq;

    /// The dialog on top, if any.
    fn top_dialog(&self) -> Option<Self::Dialog>;

    /// Closes `dialog` without asking it.
    fn force_close(&self, dialog: &Self::Dialog);
}

impl DialogStack for Window {
    type Dialog = adw::Dialog;

    fn top_dialog(&self) -> Option<adw::Dialog> {
        self.visible_dialog()
    }

    fn force_close(&self, dialog: &adw::Dialog) {
        dialog.force_close();
    }
}

/// Closes every dialog of `stack`, top first. A dialog still reported after its close (an
/// animation) ends the loop rather than looping on it.
fn close_dialogs(stack: &impl DialogStack) {
    let mut closed = None;
    while let Some(dialog) = stack.top_dialog() {
        if closed.as_ref() == Some(&dialog) {
            break;
        }
        stack.force_close(&dialog);
        closed = Some(dialog);
    }
}

/// The run as the tray tells it: live from its start until it has a verdict, then the finished run
/// for as long as the Test view of `window` shows it.
fn run_shown<'run>(
    run: &StressRun,
    title: &'run str,
    verdict: Option<&'run engine::state::Verdict>,
    window: Option<&Window>,
) -> RunShown<'run> {
    if let Some(verdict) = verdict {
        let shown = window.is_some_and(|window| window.test_view().run_on_display(run));
        return if shown {
            RunShown::Finished { title, verdict }
        } else {
            RunShown::None
        };
    }
    let phase = match run.lifecycle() {
        Lifecycle::Live | Lifecycle::Ending => {
            run.with_state(|state| state.map(engine::state::RunState::phase))
        }
        Lifecycle::Idle | Lifecycle::Starting | Lifecycle::Ended => None,
    };
    let stopping = match phase {
        Some(Phase::Preparing | Phase::Running) => false,
        Some(Phase::Stopping) => true,
        Some(Phase::Done) | None => return RunShown::None,
    };
    RunShown::Live {
        title,
        elapsed: Duration::from_secs(run.elapsed()),
        total: run.with_outline(crate::run::Outline::expected),
        errors: run.errors(),
        stopping,
    }
}

impl Application {
    /// Starts the tray, outside the demo, and follows the run for it. Called once, in `startup`.
    pub(super) fn setup_tray(&self) {
        let (sender, receiver) = async_channel::unbounded();
        self.imp().tray_actions.set(sender).ok();
        // The application owns the sender, so the loop never ends on its own: it holds the
        // application only while handling a message.
        let app = self.downgrade();
        glib::spawn_future_local(async move {
            while let Ok(message) = receiver.recv().await {
                let Some(app) = app.upgrade() else {
                    break;
                };
                app.on_tray_message(message);
            }
        });
        let run = self.stress_run();
        for property in ["lifecycle", "elapsed", "errors", "title"] {
            run.connect_notify_local(
                Some(property),
                clone!(
                    #[weak(rename_to = app)]
                    self,
                    move |_, _| app.update_tray()
                ),
            );
        }
        // A phase change (stopping) and a verdict change no property.
        run.connect_changed(clone!(
            #[weak(rename_to = app)]
            self,
            move |_| app.update_tray()
        ));
        if self.demo_controls().is_some() {
            return;
        }
        let generation = self.imp().tray.borrow_mut().enable();
        if let Some(generation) = generation {
            self.spawn_tray(generation);
        }
    }

    /// The Show / Hide label follows `window`.
    pub(super) fn follow_window_for_tray(&self, window: &Window) {
        window.connect_visible_notify(clone!(
            #[weak(rename_to = app)]
            self,
            move |_| app.update_tray()
        ));
        self.update_tray();
    }

    /// Stops the tray for the application's shutdown.
    pub(super) fn stop_tray(&self) {
        let handle = self.imp().tray.borrow_mut().disable();
        if let Some(handle) = handle {
            handle.shut_down();
        }
        self.follow_feed_for_tray(false);
    }

    fn spawn_tray(&self, generation: TrayGeneration) {
        let imp = self.imp();
        let Some(actions) = imp.tray_actions.get() else {
            return;
        };
        imp.tray_model.publish(self.tray_model());
        imp.tray_published.borrow_mut().forget();
        let tray = CautesTray::new(generation, imp.tray_model.clone(), actions.clone());
        let actions = actions.clone();
        let sandboxed = imp.sandboxed.get();
        glib::spawn_future_local(clone!(
            #[weak(rename_to = app)]
            self,
            async move {
                let spawned = tray.spawn(sandboxed).await;
                let registered = spawned.is_ok();
                app.on_tray_spawned(generation, spawned);
                if registered {
                    // Through the channel the tray's own reports take, so it comes after the
                    // missing-host report the start may have sent.
                    let message = TrayMessage {
                        generation,
                        action: TrayAction::Registered,
                        activation_token: None,
                    };
                    if let Err(error) = actions.try_send(message) {
                        tracing::debug!("Dropped the tray registration: {error}");
                    }
                }
            }
        ));
    }

    fn on_tray_spawned(
        &self,
        generation: TrayGeneration,
        spawned: Result<TrayHandle, ksni::Error>,
    ) {
        let imp = self.imp();
        match spawned {
            Ok(handle) => {
                let obsolete = imp.tray.borrow_mut().spawned(generation, handle);
                if let Some(obsolete) = obsolete {
                    tracing::debug!("Tray {generation} started after it was turned off");
                    obsolete.shut_down();
                } else {
                    tracing::info!("Tray started");
                    // The model may have changed while it started, with nothing to tell the host.
                    imp.tray_published.borrow_mut().forget();
                    self.update_tray();
                }
            }
            Err(error) => {
                if imp.tray.borrow_mut().spawn_failed(generation) {
                    tracing::warn!("Cannot show the tray icon: {error}");
                    self.tray_availability_changed();
                }
            }
        }
    }

    /// The demo's switch "Tray Available" changed: the desktop shows its tray, with the model of
    /// the moment, or none.
    pub(super) fn demo_tray_changed(&self, available: bool) {
        self.imp().tray_published.borrow_mut().forget();
        self.follow_feed_for_tray(available);
        self.set_tray_available(available);
        self.update_tray();
    }

    /// The tray host's availability changed, or may have: the close decisions, Preferences and
    /// the sensor feed's subscription follow it.
    fn tray_availability_changed(&self) {
        let available = self.imp().tray.borrow().availability() == TrayAvailability::Available;
        self.follow_feed_for_tray(available);
        self.set_tray_available(available);
    }

    /// Follows the sensor feed while `following` (the tray is available): its menu tells the
    /// package temperature of the moment, with or without a run (ui.md 557).
    fn follow_feed_for_tray(&self, following: bool) {
        let imp = self.imp();
        if !following {
            if let (Some(handler), Some(conditions)) = (imp.tray_feed.take(), imp.conditions.get())
            {
                conditions.disconnect(handler);
            }
            return;
        }
        if imp.tray_feed.borrow().is_some() {
            return;
        }
        let Some(conditions) = imp.conditions.get() else {
            return;
        };
        let handler = conditions.connect_local(
            "changed",
            false,
            clone!(
                #[weak(rename_to = app)]
                self,
                #[upgrade_or]
                None,
                move |_| {
                    app.update_tray();
                    None
                }
            ),
        );
        imp.tray_feed.replace(Some(handler));
        self.update_tray();
    }

    /// The package temperature of the latest sample, named with the user's renaming.
    fn hottest(&self) -> Option<Hottest> {
        let feed = self.conditions()?.sensor_feed();
        let settings = self.sensor_settings().unwrap_or_default();
        let feed = feed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        tray_model::hottest_in(&feed, &settings)
    }

    /// What the tray shows now.
    fn tray_model(&self) -> TrayModel {
        let run = self.stress_run();
        let window = self.main_window();
        let title = run.title();
        let verdict = run.with_state(|state| {
            state
                .and_then(engine::state::RunState::outcome)
                .map(|outcome| outcome.verdict.clone())
        });
        tray_model::model(
            window
                .as_ref()
                .is_some_and(gtk::prelude::WidgetExt::is_visible),
            run_shown(run, &title, verdict.as_ref(), window.as_ref()),
            self.hottest().as_ref(),
            settings::temperature_unit(self.settings()),
        )
    }

    /// Shows the current state in the tray, if it changed.
    pub(crate) fn update_tray(&self) {
        let imp = self.imp();
        // Runs on every change of the run: nothing to build while there is no tray. A start
        // publishes the model it starts with; the demo's tray is there while its switch is on.
        let demo_tray = self.demo_controls().is_some() && self.tray_available();
        if imp.tray.borrow().is_off() && !demo_tray {
            return;
        }
        let model = self.tray_model();
        if !imp.tray_published.borrow_mut().publish(&model) {
            return;
        }
        imp.tray_model.publish(model);
        let handle = imp.tray.borrow().handle().cloned();
        if let Some(handle) = handle {
            glib::spawn_future_local(async move { handle.refresh().await });
        }
    }

    /// Shows the window with the activation token of the click that asked for it, so the
    /// compositor ends that click's launch and gives the window the focus. A window that stays
    /// hidden (a quit waits for the run's end) ends the launch itself.
    fn show_window_for_tray(&self, activation_token: Option<&str>) -> Option<Window> {
        let Some(window) = self.main_window() else {
            if let Some(token) = activation_token {
                tray::launch::end(token);
            }
            self.activate();
            return self.main_window();
        };
        if let Some(token) = activation_token {
            window.set_startup_id(token);
        }
        self.show_window(super::Withdraw::KeepsTesting);
        if !window.is_visible()
            && let Some(token) = activation_token
        {
            tray::launch::end(token);
        }
        Some(window)
    }

    fn on_tray_message(&self, message: TrayMessage) {
        let imp = self.imp();
        let TrayMessage {
            generation,
            action,
            activation_token,
        } = message;
        let window = self.main_window();
        let window_shown = window
            .as_ref()
            .is_some_and(gtk::prelude::WidgetExt::is_visible);
        let current = imp.tray.borrow().is_current(generation);
        if (!current || !shows_window(action, window_shown))
            && let Some(token) = &activation_token
        {
            // Every click's launch ends, a dropped one's too: the busy cursor stays otherwise.
            tray::launch::end(token);
        }
        if !current {
            tracing::debug!("Dropped an action of tray {generation}: {action:?}");
            return;
        }
        match action {
            TrayAction::ToggleWindow
            | TrayAction::Stop
            | TrayAction::Start(_)
            | TrayAction::Quit => self.tray_clicked(action, activation_token.as_deref()),
            TrayAction::Registered => {
                imp.tray.borrow_mut().registered(generation);
                self.tray_availability_changed();
            }
            TrayAction::WatcherOnline => {
                imp.tray.borrow_mut().watcher_online(generation);
                tracing::info!("Tray host available");
                self.tray_availability_changed();
            }
            TrayAction::WatcherOffline => {
                let report = imp.tray.borrow_mut().watcher_offline(generation);
                self.tray_availability_changed();
                let quitting = imp.quit_intent.get() != super::QuitIntent::Stay;
                let shown = self.main_window().is_some_and(|window| window.is_visible());
                if recovers_window(report, shown, quitting) {
                    tracing::info!("Tray host gone with the window hidden: showing the window");
                    self.show_window(super::Withdraw::KeepsTesting);
                }
            }
        }
    }

    /// A click in the tray's menu, `activation_token` its launch's.
    fn tray_clicked(&self, action: TrayAction, activation_token: Option<&str>) {
        let window = self.main_window();
        let window_shown = window
            .as_ref()
            .is_some_and(gtk::prelude::WidgetExt::is_visible);
        match action {
            TrayAction::ToggleWindow => match window {
                // "Hide Cautes" does what closing the window does (rule 55), the dialogs closed
                // first: with one open, closing the window would close only that dialog.
                Some(window) if window_shown => {
                    close_dialogs(&window);
                    window.close();
                }
                Some(_) | None => {
                    self.show_window_for_tray(activation_token);
                }
            },
            TrayAction::Stop => {
                if let Some(window) = self.show_window_for_tray(activation_token) {
                    window.ask_stop();
                }
            }
            TrayAction::Start(choice) => {
                if let Some(window) = self.show_window_for_tray(activation_token) {
                    window.show_view(VIEWS[0]);
                    window.test_view().start_from_tray(choice.start());
                }
            }
            TrayAction::Quit => self.activate_action("quit", None),
            // The tray's own reports, which no menu item sends.
            TrayAction::Registered | TrayAction::WatcherOnline | TrayAction::WatcherOffline => {}
        }
    }

    /// The demo's tray as the desktop shows it: its model, or none while "Tray Available" is off.
    #[cfg(test)]
    pub(crate) fn demo_tray(&self) -> Option<TrayModel> {
        (self.demo_controls().is_some() && self.tray_available())
            .then(|| self.imp().tray_model.read())
    }

    /// A click on `action` in the demo's tray menu, as the checks make it: none while the desktop
    /// shows no tray.
    #[cfg(test)]
    pub(crate) fn click_demo_tray(&self, action: TrayAction) {
        if self.demo_tray().is_some() {
            self.tray_clicked(action, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::tray_model::StartChoice;

    #[test]
    fn only_a_lost_host_with_the_window_hidden_brings_the_window_back() {
        assert!(recovers_window(WatcherReport::Lost, false, false));
        assert!(!recovers_window(WatcherReport::Lost, true, false), "shown");
        assert!(
            !recovers_window(WatcherReport::Applied, false, false),
            "there never was a host"
        );
        assert!(!recovers_window(WatcherReport::Obsolete, false, false));
        assert!(
            !recovers_window(WatcherReport::Lost, false, true),
            "quitting: the window would keep the application"
        );
    }

    #[test]
    fn only_clicks_that_show_the_window_hand_it_their_token() {
        assert!(shows_window(TrayAction::ToggleWindow, false), "Show");
        assert!(!shows_window(TrayAction::ToggleWindow, true), "Hide");
        assert!(shows_window(TrayAction::Stop, true));
        assert!(shows_window(
            TrayAction::Start(StartChoice::QuickCheck),
            false
        ));
        assert!(!shows_window(TrayAction::Quit, true));
        assert!(!shows_window(TrayAction::WatcherOffline, false));
    }

    /// Dialogs as numbers, top last; a stuck one stays listed after its close.
    struct FakeDialogs {
        shown: RefCell<Vec<u32>>,
        stuck: Option<u32>,
        closed: RefCell<Vec<u32>>,
    }

    impl FakeDialogs {
        fn new(shown: &[u32], stuck: Option<u32>) -> Self {
            Self {
                shown: RefCell::new(shown.to_vec()),
                stuck,
                closed: RefCell::new(Vec::new()),
            }
        }
    }

    impl DialogStack for FakeDialogs {
        type Dialog = u32;

        fn top_dialog(&self) -> Option<u32> {
            self.shown.borrow().last().copied()
        }

        fn force_close(&self, dialog: &u32) {
            self.closed.borrow_mut().push(*dialog);
            if self.stuck != Some(*dialog) {
                self.shown.borrow_mut().pop();
            }
        }
    }

    #[test]
    fn every_dialog_closes_before_the_window() {
        let dialogs = FakeDialogs::new(&[1, 2], None);
        close_dialogs(&dialogs);
        assert_eq!(*dialogs.closed.borrow(), [2, 1]);
        assert!(dialogs.shown.borrow().is_empty());
        let stuck = FakeDialogs::new(&[1, 2], Some(2));
        close_dialogs(&stuck);
        assert_eq!(*stuck.closed.borrow(), [2], "closed once, no endless loop");
    }
}
