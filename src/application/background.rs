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

//! Closing the window, quitting, holding and inhibiting (ui.md, "Closing the window and quitting";
//! architecture.md, "Desktop integration"). The window hides rather than being destroyed, so it
//! keeps the Test view, the sensor feed and an open result while hidden. The close attempts of
//! [`crate::background`] decide; this module turns their effects into the window, the alerts and
//! the Background portal's requests.

use std::{path::Path, rc::Rc, time::Duration};

use adw::{prelude::*, subclass::prelude::*};
use engine::session::StopRequest;
use gtk::{
    gio,
    glib::{self, clone},
};

use super::{Application, Withdraw};
use crate::{
    background::{self, AttemptId, Background, Desktop, Effect, Response, Situation},
    config,
    inhibit::{self, Inhibition, Inhibitor},
    portal,
    run::{End, Lifecycle, RunToken, StressRun},
    settings,
    window::Window,
    words::background as words,
};

/// How long a close during a run waits for the desktop's reply before it asks: GNOME's silent
/// grant takes milliseconds.
const PATIENCE: Duration = Duration::from_secs(2);
/// The longest a background request holds the application: its deadline, and time to close it.
const REQUEST_HOLD: Duration = Duration::from_secs(portal::BACKGROUND_DEADLINE.as_secs() + 10);

/// Whether the application quits, and when.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum QuitIntent {
    /// It stays.
    #[default]
    Stay,
    /// It quits once the run has ended: "Stop Test and Close", "Stop and Quit", "Stop the test".
    AfterEnd,
    /// It is quitting: a window closed now closes for good.
    Now,
}

/// The Background portal's request of the current close attempt.
#[derive(Debug, Default)]
pub(crate) struct Asking {
    /// The attempt that asked.
    attempt: Option<AttemptId>,
    /// Its request, once sent.
    request: Option<portal::Request>,
    /// Withdrawn before it was sent: it is not sent.
    withdrawn: bool,
    /// The last request sent, which the next waits for.
    last: Option<portal::Request>,
}

/// The background right a portal's answer gives; none for a request Cautes withdrew, which answered
/// nothing, not even for the cached state.
const fn reply_of(answer: portal::Answer) -> Option<Background> {
    match answer {
        portal::Answer::Granted => Some(Background::Allowed),
        portal::Answer::Refused => Some(Background::Denied),
        portal::Answer::Failed => Some(Background::Failed),
        portal::Answer::Unsupported => Some(Background::Unsupported),
        portal::Answer::Withdrawn => None,
    }
}

impl Application {
    /// Reads whether Cautes is sandboxed and sets up the inhibition. Called once, in `startup`.
    pub(super) fn setup_background(&self) {
        let imp = self.imp();
        imp.sandboxed.set(Path::new("/.flatpak-info").exists());
        // The demo's runs are scripts on a private bus: nothing is inhibited.
        let inhibitor: Rc<dyn Inhibitor> = if self.demo_controls().is_some() {
            Rc::new(inhibit::Nothing)
        } else {
            // The one connection to the portal, shared with the close attempts.
            Rc::new(inhibit::Session::new(imp.portal.clone()))
        };
        imp.inhibition.set(Inhibition::new(inhibitor)).ok();
    }

    /// The application's settings.
    pub(crate) fn settings(&self) -> &gio::Settings {
        self.imp()
            .settings
            .get_or_init(|| gio::Settings::new(config::APP_ID))
    }

    /// The run's inhibition follows its lifecycle: from `Starting` to `Ended`, or to a refused
    /// start. A run that goes live forgets the run the next start was to show (rule 56); a refused
    /// start leaves it.
    pub(super) fn follow_run_for_background(&self, run: &StressRun) {
        let Some(inhibition) = self.imp().inhibition.get() else {
            return;
        };
        match run.lifecycle() {
            Lifecycle::Starting => {
                if let Some(token) = run.token() {
                    inhibition.run_starting(token, &words::inhibit_reason());
                }
            }
            Lifecycle::Live => {
                self.forget_shown_run(None);
                self.withdraw_notifications();
            }
            Lifecycle::Idle | Lifecycle::Ended => inhibition.run_over(),
            Lifecycle::Ending => {}
        }
    }

    /// What is known of the background right before a close attempt asks: an unsandboxed Cautes is
    /// never watched, so it needs no right; the demo asks nothing, its switch "Background Running
    /// Allowed" answers.
    fn known_background(&self) -> Background {
        if let Some(controls) = self.demo_controls() {
            if controls.background_allowed() {
                Background::Allowed
            } else {
                Background::Denied
            }
        } else if self.imp().sandboxed.get() {
            Background::Unasked
        } else {
            Background::Unsupported
        }
    }

    /// What the desktop offers now: whether a tray shows Cautes's icon, and the last reply about the
    /// background right (Preferences' subtitle).
    pub(crate) fn desktop(&self) -> Desktop {
        let cached = self.imp().closer.borrow().cached();
        Desktop {
            tray: self.tray_available(),
            background: if cached == Background::Unasked {
                self.known_background()
            } else {
                cached
            },
        }
    }

    /// Whether a tray shows Cautes's icon: its item is registered.
    pub(crate) fn tray_available(&self) -> bool {
        self.imp().tray_available.get()
    }

    /// The tray became available, or not.
    pub(crate) fn set_tray_available(&self, available: bool) {
        if self.imp().tray_available.replace(available) != available {
            self.emit_by_name::<()>("desktop-changed", &[]);
        }
    }

    /// Tells that [`Self::desktop`] may have changed: the demo's switches.
    pub(super) fn desktop_changed(&self) {
        self.emit_by_name::<()>("desktop-changed", &[]);
    }

    /// Calls `changed` whenever [`Self::desktop`] may have changed.
    pub(crate) fn connect_desktop_changed<F: Fn() + 'static>(
        &self,
        changed: F,
    ) -> glib::SignalHandlerId {
        self.connect_local("desktop-changed", false, move |_| {
            changed();
            None
        })
    }

    /// The live run's token, if a run is live.
    fn live_token(&self) -> Option<RunToken> {
        let run = self.stress_run();
        if run.busy() { run.token() } else { None }
    }

    /// The moment of a close attempt.
    fn situation(&self) -> Situation {
        Situation {
            preference: settings::close_preference(self.settings()),
            tray: self.tray_available(),
            run: self.live_token(),
        }
    }

    /// The main window, shown or hidden.
    pub(crate) fn main_window(&self) -> Option<Window> {
        self.windows()
            .into_iter()
            .find_map(|window| window.downcast::<Window>().ok())
    }

    /// The window is being closed (its close button, Ctrl+W, "Hide Cautes"): `Proceed` closes it for
    /// good and Cautes quits, `Stop` keeps it, to hide it or to ask.
    pub(crate) fn close_window(&self) -> glib::Propagation {
        let imp = self.imp();
        if imp.quit_intent.get() == QuitIntent::Now {
            return glib::Propagation::Proceed;
        }
        let situation = self.situation();
        let known = self.known_background();
        let effects = imp.closer.borrow_mut().close(situation, known);
        if effects.contains(&Effect::Quit) {
            // Decided at once: this window's close is the quit.
            imp.quit_intent.set(QuitIntent::Now);
            imp.background_hold.take();
            self.apply(effects.into_iter().filter(|effect| *effect != Effect::Quit));
            return glib::Propagation::Proceed;
        }
        self.apply(effects);
        glib::Propagation::Stop
    }

    /// Does what the close attempts decided.
    fn apply(&self, effects: impl IntoIterator<Item = Effect>) {
        for effect in effects {
            match effect {
                Effect::Request(attempt) => self.ask_background(attempt),
                Effect::Withdraw(attempt) => self.withdraw_background(attempt),
                Effect::Patience(attempt) => {
                    glib::timeout_add_local_once(
                        PATIENCE,
                        clone!(
                            #[weak(rename_to = app)]
                            self,
                            move || app.patience_over(attempt)
                        ),
                    );
                }
                Effect::Hide => {
                    self.hide_window();
                    self.notify_keeps_testing();
                }
                Effect::HideIdle => {
                    self.hide_window();
                    let imp = self.imp();
                    if imp.background_hold.borrow().is_none() {
                        imp.background_hold.replace(Some(self.hold()));
                    }
                }
                Effect::Quit => self.quit_now(),
                Effect::StopAndQuit => self.stop_and_quit(StopRequest::WindowClosed),
                Effect::ShowAlert {
                    attempt,
                    body,
                    offer_background,
                } => {
                    if let Some(window) = self.main_window() {
                        window.show_close_alert(attempt, body, offer_background);
                    }
                }
                Effect::CloseAlert => {
                    if let Some(window) = self.main_window() {
                        window.close_close_alert();
                    }
                }
            }
        }
    }

    /// Calls the close attempt off, its alert closed unanswered: the demo's states and shots.
    pub(crate) fn call_off_close(&self) {
        let effects = self.imp().closer.borrow_mut().cancel();
        self.apply(effects);
    }

    /// Hides the window, its state saved; the run, if any, goes on.
    fn hide_window(&self) {
        if let Some(window) = self.main_window() {
            window.hide_to_background();
        }
    }

    /// The user chose `response` in the alert "A Test Is Running" of `attempt`.
    pub(crate) fn close_response(&self, attempt: AttemptId, response: Response) {
        let situation = self.situation();
        let effects = self
            .imp()
            .closer
            .borrow_mut()
            .respond(attempt, response, situation);
        self.apply(effects);
    }

    fn patience_over(&self, attempt: AttemptId) {
        let situation = self.situation();
        let effects = self
            .imp()
            .closer
            .borrow_mut()
            .patience_over(attempt, situation);
        self.apply(effects);
    }

    /// The reply to the request of `attempt`.
    fn background_replied(&self, attempt: AttemptId, background: Background) {
        let situation = self.situation();
        let (effects, changed) = {
            let mut closer = self.imp().closer.borrow_mut();
            let before = closer.cached();
            let effects = closer.reply(attempt, background, situation);
            (effects, closer.cached() != before)
        };
        if changed {
            self.emit_by_name::<()>("desktop-changed", &[]);
        }
        self.apply(effects);
    }

    /// Sends the request of `attempt` once the request before it is over; while it is open, it
    /// holds the application, for its deadline at most.
    fn ask_background(&self, attempt: AttemptId) {
        let after = {
            let mut asking = self.imp().asking.borrow_mut();
            asking.attempt = Some(attempt);
            asking.request = None;
            asking.withdrawn = false;
            asking.last.clone()
        };
        glib::spawn_future_local(clone!(
            #[weak(rename_to = app)]
            self,
            async move {
                let Some(connected) = app.imp().portal.portal().await else {
                    app.background_replied(attempt, Background::Failed);
                    return;
                };
                let request = {
                    let mut asking = app.imp().asking.borrow_mut();
                    if asking.attempt != Some(attempt) || asking.withdrawn {
                        return;
                    }
                    let request = connected.request_background(
                        &words::background_reason(),
                        portal::BACKGROUND_DEADLINE,
                        after.as_ref(),
                    );
                    asking.request = Some(request.clone());
                    asking.last = Some(request.clone());
                    request
                };
                let hold = app.hold();
                if let Some(reply) = reply_of(request.answer().await) {
                    app.background_replied(attempt, reply);
                }
                futures_lite::future::or(request.finished(), async {
                    glib::timeout_future(REQUEST_HOLD).await;
                })
                .await;
                drop(hold);
            }
        ));
    }

    /// Withdraws the request of `attempt`: closed if it is open, not sent if it is not yet.
    fn withdraw_background(&self, attempt: AttemptId) {
        let mut asking = self.imp().asking.borrow_mut();
        if asking.attempt != Some(attempt) {
            return;
        }
        asking.withdrawn = true;
        if let Some(request) = &asking.request {
            request.cancel();
        }
    }

    /// Quit (the primary menu, Ctrl+Q, the tray): at once with no live run; otherwise the window
    /// shown and "Quit and Stop the Test?". Rule 7: not while the shown window has a dialog open.
    pub(crate) fn quit_requested(&self) {
        let window = self.main_window();
        if window
            .as_ref()
            .is_some_and(|window| window.is_visible() && window.dialog_open())
        {
            return;
        }
        let run = if self.live_token().is_some() {
            background::Run::Live
        } else {
            background::Run::Idle
        };
        match background::quit(run) {
            background::Quit::Now => self.quit_now(),
            background::Quit::AskStopAndQuit => {
                self.show_window(Withdraw::KeepsTesting);
                if let Some(window) = self.main_window() {
                    window.ask_quit();
                }
            }
        }
    }

    /// Quits: every window closes for good, saving its state, and the application ends once the
    /// holds are gone.
    pub(crate) fn quit_now(&self) {
        let imp = self.imp();
        imp.quit_intent.set(QuitIntent::Now);
        let effects = imp.closer.borrow_mut().cancel();
        self.apply(effects);
        imp.background_hold.take();
        // Closed rather than quit(): quit() skips close-request, so windows could not save their
        // state.
        for window in self.windows() {
            window.close();
        }
    }

    /// Stops the run as `request` and quits once it has ended, the window hidden meanwhile.
    pub(crate) fn stop_and_quit(&self, request: StopRequest) {
        let imp = self.imp();
        let effects = imp.closer.borrow_mut().cancel();
        self.apply(effects);
        if !self.stress_run().busy() {
            self.quit_now();
            return;
        }
        imp.quit_intent.set(QuitIntent::AfterEnd);
        self.stress_run().stop(request);
        self.hide_window();
    }

    /// Stays after a quit, so that the checks can launch again in the same process.
    #[cfg(test)]
    pub(crate) fn stay(&self) {
        self.imp().quit_intent.set(QuitIntent::Stay);
    }

    /// Shows the window again (the tray, a notification, a launch): the close attempt is called
    /// off, the window no longer needs the background hold, and "Cautes Keeps Testing" goes unless
    /// `withdraw` says the show came from a stale notification.
    pub(crate) fn show_window(&self, withdraw: Withdraw) {
        let imp = self.imp();
        let effects = imp.closer.borrow_mut().cancel();
        self.apply(effects);
        imp.background_hold.take();
        if imp.quit_intent.get() == QuitIntent::AfterEnd {
            // The run is being stopped to quit: the window stays hidden.
            return;
        }
        if let Some(window) = self.main_window() {
            window.present();
            self.withdraw_on_show(withdraw);
        }
    }

    /// The run ended: its close attempt is called off; a quit that waited for it remembers the
    /// run for the next start and quits. True when the application quits.
    pub(super) fn run_ended_for_background(&self, run: &StressRun) -> bool {
        if let Some(token) = run.token() {
            let effects = self.imp().closer.borrow_mut().run_ended(token);
            self.apply(effects);
        }
        if self.imp().quit_intent.get() != QuitIntent::AfterEnd {
            return false;
        }
        self.remember_shown_run(run.end().as_ref());
        self.quit_now();
        true
    }

    /// Rule 56: a run stopped to quit, whose record was saved, is the run the next start shows.
    /// Any other end leaves the key as it is.
    fn remember_shown_run(&self, end: Option<&End>) {
        let Some(End::Finished {
            directory,
            not_saved: None,
            ..
        }) = end
        else {
            return;
        };
        let Some(name) = directory.file_name().and_then(|name| name.to_str()) else {
            return;
        };
        if let Err(error) = settings::set_shown_run(self.settings(), name) {
            tracing::warn!(%error, "The run to show at the next start could not be stored");
        }
    }

    /// Forgets the run the next start was to show: always, or only when it is one of `names`
    /// (records deleted).
    pub(crate) fn forget_shown_run(&self, names: Option<&[&str]>) {
        let settings = self.settings();
        let shown = settings::shown_run(settings);
        if shown.is_empty() || names.is_some_and(|names| !names.contains(&shown.as_str())) {
            return;
        }
        if let Err(error) = settings::set_shown_run(settings, "") {
            tracing::warn!(%error, "The run to show at the next start could not be forgotten");
        }
    }

    /// Opens the result of the run the last quit remembered (rule 56), once, in `window`. A name
    /// that is not a run's, or a record that cannot be read, is forgotten and logged once.
    pub(super) fn open_shown_run(&self, window: &Window) {
        let shown = settings::shown_run(self.settings());
        if shown.is_empty() {
            return;
        }
        if !engine::record::is_run_name(&shown) {
            tracing::warn!(name = %shown, "The run to show is not a run's name; forgotten");
            self.forget_shown_run(None);
            return;
        }
        window.open_result_or(
            self.paths().runs.join(shown.as_str()),
            clone!(
                #[weak(rename_to = app)]
                self,
                move || {
                    tracing::warn!("The run to show could not be read; forgotten");
                    app.forget_shown_run(None);
                }
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{background::Attempts, run::RunToken};

    #[test]
    fn a_withdrawal_leaves_the_cached_reply_alone() {
        let mut attempts = Attempts::default();
        let now = Situation {
            preference: background::ClosePreference::KeepTesting,
            tray: true,
            run: Some(RunToken::for_tests(1)),
        };
        let effects = attempts.close(now, Background::Unasked);
        let Some(Effect::Request(first)) = effects.first().copied() else {
            panic!("a request: {effects:?}");
        };
        attempts.reply(first, Background::Denied, now);
        // The next close is called off before its reply: the portal answers Withdrawn.
        let effects = attempts.close(now, Background::Unasked);
        assert_eq!(attempts.cancel().len(), 1, "{effects:?}");
        assert_eq!(reply_of(portal::Answer::Withdrawn), None);
        assert_eq!(attempts.cached(), Background::Denied, "the subtitle stays");
        assert_eq!(reply_of(portal::Answer::Granted), Some(Background::Allowed));
    }
}
