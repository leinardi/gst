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

//! The window, the tray and the notifications on the demo's desktop (ui.md, "Closing the window
//! and quitting", "Tray icon and menu", "Notifications"; the review controls' "Window and
//! Desktop"): a close with each preference on each desktop, states 16 and 17, the tray's clicks,
//! "Stop Test" from the tray and from a notification, Quit while the window is hidden,
//! Preferences' subtitle following the switches, "Stopping…" and a freeze while hidden.

use std::{env, time::Duration};

use adw::prelude::*;
use gtk::gio;

use super::{super::Args, Machine, State, at, until};
use crate::{
    application::Application,
    background::{AskBody, ClosePreference, Subtitle},
    notify::Kind,
    run::Lifecycle,
    settings,
    tray::TrayAction,
    tray_model::{RunControl, TrayIcon, TrayModel},
    widgets::PreferencesDialog,
    window::Window,
    words,
};

/// Answers `alert` with `response`, as a click would.
fn answer(alert: &adw::AlertDialog, response: &str) {
    alert.emit_by_name::<()>("response", &[&response]);
    alert.force_close();
}

/// The demo's tray, which the desktop shows.
fn tray(app: &Application) -> TrayModel {
    app.demo_tray().expect("the desktop shows the tray")
}

/// Whether "Close the Window" can be chosen.
fn close_enabled(app: &Application) -> bool {
    app.lookup_action("demo-close-window")
        .is_some_and(|action| action.is_enabled())
}

/// Applies state `number` on A and waits until its run plays.
fn apply(app: &Application, number: u32) {
    app.activate_action("demo-state", Some(&number.to_variant()));
    until(Duration::from_secs(30), &format!("state {number}"), || {
        at(app, Machine::Desktop, number)
    });
}

/// Closes the window during a run and returns the alert "A Test Is Running" it opens.
fn close_asks(app: &Application, window: &Window, what: &str) -> adw::AlertDialog {
    app.activate_action("demo-close-window", None);
    until(Duration::from_secs(10), what, || {
        window.close_alert().is_some()
    });
    window.close_alert().expect("A Test Is Running")
}

/// The responses of `alert` among "A Test Is Running"'s.
fn responses(alert: &adw::AlertDialog) -> Vec<&'static str> {
    ["keep", "background", "stop"]
        .into_iter()
        .filter(|id| alert.has_response(id))
        .collect()
}

#[test]
#[ignore = "needs a display, the schema and the resources of _build: scripts/demo-check.sh runs it"]
fn the_window_the_tray_and_the_notifications_follow_the_desktop() {
    let resources =
        env::var_os("CAUTES_TEST_RESOURCES").expect("CAUTES_TEST_RESOURCES names the bundle");
    gio::resources_register(&gio::Resource::load(resources).expect("the bundle loads"));
    let args = Args {
        machine: Machine::Desktop,
        state: State::IDLE,
        ..Args::default()
    };
    let session = super::super::prepare(args, env::var_os("GSETTINGS_BACKEND").as_deref())
        .expect("the demo is prepared");
    let root = super::super::load(&session.recording(Machine::Desktop)).expect("A loads");
    let app = Application::demo(session, root, None);
    app.register(None::<&gio::Cancellable>)
        .expect("the application registers");
    let window = Window::new(&app);
    window.present();
    until(Duration::from_secs(30), "state 2 on A", || {
        app.demo_applied() == Some((Machine::Desktop, State::IDLE))
    });

    preferences_follow_the_desktop(&app, &window);
    an_idle_close_hides_into_the_tray(&app, &window);
    state_16_keeps_testing_in_the_background(&app, &window);
    the_tray_hides_shows_and_stops(&app, &window);
    a_notification_stops_the_test(&app, &window);
    quit_while_hidden_asks(&app, &window);
    a_close_follows_the_preference_and_the_desktop(&app, &window);
    a_freeze_while_hidden_shows_the_window(&app, &window);
    state_17_asks_with_no_tray(&app, &window);
    the_preference_stop_ends_the_run_and_quits(&app, &window);
}

/// Preferences' subtitle of "Closing the Window During a Test" follows the desktop's switches
/// while it is open.
fn preferences_follow_the_desktop(app: &Application, window: &Window) {
    let controls = app.demo_controls().expect("the controls").clone();
    app.activate_action("preferences", None);
    let preferences = || {
        window
            .visible_dialog()
            .and_downcast::<PreferencesDialog>()
            .expect("Preferences")
    };
    until(Duration::from_secs(10), "Preferences", || {
        window
            .visible_dialog()
            .is_some_and(|dialog| dialog.is::<PreferencesDialog>())
    });
    let subtitle = |expected: Subtitle| words::background::subtitle(expected);
    assert_eq!(
        preferences().close_subtitle(),
        subtitle(Subtitle::Reachable)
    );
    controls.set_tray_available(false);
    assert_eq!(preferences().close_subtitle(), subtitle(Subtitle::NoTray));
    controls.set_background_allowed(false);
    assert_eq!(
        preferences().close_subtitle(),
        subtitle(Subtitle::NoTray),
        "with neither, the tray is named"
    );
    controls.set_tray_available(true);
    assert_eq!(
        preferences().close_subtitle(),
        subtitle(Subtitle::NotAllowed)
    );
    controls.set_background_allowed(true);
    assert_eq!(
        preferences().close_subtitle(),
        subtitle(Subtitle::Reachable)
    );
    window.close_dialog();
}

/// With no run, "Close the Window" hides it into the tray, whose "Show Cautes" brings it back.
fn an_idle_close_hides_into_the_tray(app: &Application, window: &Window) {
    assert!(close_enabled(app));
    app.activate_action("demo-close-window", None);
    until(Duration::from_secs(10), "the window hidden", || {
        !window.is_visible()
    });
    assert!(!close_enabled(app), "nothing to close while hidden");
    let model = tray(app);
    assert!(!model.window_shown);
    assert_eq!(model.control, RunControl::Start);
    assert_eq!(model.status, words::tray::no_test());
    app.click_demo_tray(TrayAction::ToggleWindow);
    until(Duration::from_secs(10), "the window shown", || {
        window.is_visible()
    });
    assert!(tray(app).window_shown);
    assert!(close_enabled(app));
}

/// State 16: All Cores at 20 min, the window hidden, "Cautes Keeps Testing" with "Stop Test", and the
/// tray's "Show Cautes", running icon and status (ui.md, state 16).
fn state_16_keeps_testing_in_the_background(app: &Application, window: &Window) {
    apply(app, State::WINDOW_CLOSED.number());
    until(Duration::from_secs(30), "the window hidden", || {
        !window.is_visible()
    });
    let keeps = app
        .recorded_notification(Kind::KeepsTesting)
        .expect("Cautes Keeps Testing");
    assert_eq!(keeps.notification.title, "Cautes Keeps Testing");
    assert_eq!(
        keeps.notification.body,
        "All Cores goes on in the background. The Cautes icon in the top bar shows the window or stops the test."
    );
    assert!(keeps.notification.stop_test, "with “Stop Test”");
    let model = tray(app);
    assert!(!model.window_shown);
    assert_eq!(words::tray::toggle(model.window_shown), "Show Cautes");
    assert_eq!(model.icon, TrayIcon::Running);
    assert_eq!(model.control, RunControl::Stop);
    assert!(
        model.status.starts_with("All Cores: 20 min")
            && model.status.ends_with(" of 1 h, no errors"),
        "{}",
        model.status
    );
    assert!(model.temperature.is_some(), "A has a package temperature");
    assert!(!close_enabled(app));
}

/// The tray's "Show Cautes" withdraws "Cautes Keeps Testing", "Hide Cautes" hides again and sends it again,
/// and its "Stop Test" shows the window with "Stop the Test?".
fn the_tray_hides_shows_and_stops(app: &Application, window: &Window) {
    app.click_demo_tray(TrayAction::ToggleWindow);
    until(Duration::from_secs(10), "the window shown", || {
        window.is_visible()
    });
    assert!(app.recorded_notification(Kind::KeepsTesting).is_none());
    assert_eq!(words::tray::toggle(tray(app).window_shown), "Hide Cautes");
    let sent = app.recorded_sends(Kind::KeepsTesting);
    app.click_demo_tray(TrayAction::ToggleWindow);
    until(Duration::from_secs(10), "the window hidden", || {
        !window.is_visible()
    });
    assert_eq!(app.recorded_sends(Kind::KeepsTesting), sent + 1);
    app.click_demo_tray(TrayAction::Stop);
    until(Duration::from_secs(10), "the window shown", || {
        window.is_visible()
    });
    until(Duration::from_secs(10), "Stop the Test? asked", || {
        window.stop_alert().is_some()
    });
    until(Duration::from_secs(10), "Stop the Test? shown", || {
        window.dialog_open()
    });
    answer(&window.stop_alert().expect("Stop the Test?"), "keep");
    until(Duration::from_secs(10), "the alert closed", || {
        !window.dialog_open()
    });
    assert_eq!(app.stress_run().lifecycle(), Lifecycle::Live, "kept");
}

/// "Stop Test" of "Cautes Keeps Testing" shows the window and asks; the run then stops, and the tray
/// says "Stopping…" until it ended.
fn a_notification_stops_the_test(app: &Application, window: &Window) {
    app.activate_action("demo-close-window", None);
    until(Duration::from_secs(10), "the window hidden", || {
        !window.is_visible()
    });
    let target = app
        .recorded_notification(Kind::KeepsTesting)
        .expect("Cautes Keeps Testing")
        .target;
    app.activate_action("stop-test", Some(&target.to_string().to_variant()));
    until(
        Duration::from_secs(10),
        "the window shown for Stop Test",
        || window.is_visible(),
    );
    until(Duration::from_secs(10), "Stop Test's alert asked", || {
        window.stop_alert().is_some()
    });
    until(Duration::from_secs(10), "Stop Test's alert shown", || {
        window.dialog_open()
    });
    assert!(app.recorded_notification(Kind::KeepsTesting).is_none());
    answer(&window.stop_alert().expect("Stop the Test?"), "stop");
    until(Duration::from_secs(10), "Stopping…", || {
        tray(app).control == RunControl::Stopping
    });
    until(Duration::from_secs(60), "the stopped run", || {
        matches!(
            app.stress_run().lifecycle(),
            Lifecycle::Ended | Lifecycle::Idle
        )
    });
    until(Duration::from_secs(10), "Start again", || {
        tray(app).control == RunControl::Start
    });
}

/// Quit while the window is hidden during a run shows it with "Quit and Stop the Test?".
fn quit_while_hidden_asks(app: &Application, window: &Window) {
    apply(app, State::WINDOW_CLOSED.number());
    until(Duration::from_secs(30), "the window hidden", || {
        !window.is_visible()
    });
    app.click_demo_tray(TrayAction::Quit);
    until(Duration::from_secs(10), "Quit and Stop the Test?", || {
        window.is_visible() && window.quit_alert().is_some() && window.dialog_open()
    });
    answer(&window.quit_alert().expect("the alert"), "cancel");
    until(Duration::from_secs(10), "the alert closed", || {
        !window.dialog_open()
    });
    assert!(window.is_visible());
    assert_eq!(app.stress_run().lifecycle(), Lifecycle::Live, "cancelled");
}

/// A close during the run with "Ask", "Keep testing in the background" without a tray and without
/// the right, each answered "Keep Window Open"; "Keep Testing in the Background" then hides.
fn a_close_follows_the_preference_and_the_desktop(app: &Application, window: &Window) {
    let controls = app.demo_controls().expect("the controls").clone();
    let set = |preference| {
        settings::set_close_preference(app.settings(), preference).expect("the preference");
    };
    let body = |alert: &adw::AlertDialog| alert.body().to_string();
    set(ClosePreference::Ask);
    let alert = close_asks(app, window, "the alert of Ask");
    assert_eq!(
        body(&alert),
        words::background::running_body(AskBody::Choose)
    );
    assert_eq!(responses(&alert), ["keep", "background", "stop"]);
    answer(&alert, "keep");
    assert!(window.is_visible());

    set(ClosePreference::KeepTesting);
    controls.set_tray_available(false);
    let alert = close_asks(app, window, "the alert of no tray");
    assert_eq!(
        body(&alert),
        words::background::running_body(AskBody::NoTray)
    );
    assert_eq!(responses(&alert), ["keep", "stop"]);
    answer(&alert, "keep");

    controls.set_tray_available(true);
    controls.set_background_allowed(false);
    let alert = close_asks(app, window, "the alert of no right");
    assert_eq!(
        body(&alert),
        words::background::running_body(AskBody::NotAllowed)
    );
    assert_eq!(responses(&alert), ["keep", "stop"]);
    answer(&alert, "keep");
    controls.set_background_allowed(true);

    set(ClosePreference::Ask);
    let alert = close_asks(app, window, "the alert of Ask again");
    answer(&alert, "background");
    until(Duration::from_secs(10), "the window hidden", || {
        !window.is_visible()
    });
    assert!(app.recorded_notification(Kind::KeepsTesting).is_some());
    app.click_demo_tray(TrayAction::ToggleWindow);
    until(Duration::from_secs(10), "the window shown", || {
        window.is_visible()
    });
    set(ClosePreference::KeepTesting);
}

/// "Freeze the Machine" while the window is hidden: the window is shown with the card of the run
/// that did not finish, and no notification is left.
fn a_freeze_while_hidden_shows_the_window(app: &Application, window: &Window) {
    app.activate_action("demo-close-window", None);
    until(Duration::from_secs(10), "the window hidden", || {
        !window.is_visible()
    });
    assert!(app.recorded_notification(Kind::KeepsTesting).is_some());
    app.activate_action("demo-simulate", Some(&"freeze".to_variant()));
    until(
        Duration::from_secs(30),
        "the card of the frozen run",
        || window.is_visible() && window.test_view().shows_interrupted(),
    );
    assert!(
        Kind::ALL
            .iter()
            .all(|kind| app.recorded_notification(*kind).is_none())
    );
}

/// State 17: the desktop has no tray, so the close asks with "A Test Is Running" and its two
/// responses, and no tray shows.
fn state_17_asks_with_no_tray(app: &Application, window: &Window) {
    app.activate_action("demo-state", Some(&State::NO_TRAY.number().to_variant()));
    until(Duration::from_secs(30), "state 17's alert", || {
        at(app, Machine::Desktop, State::NO_TRAY.number()) && window.close_alert().is_some()
    });
    let alert = window.close_alert().expect("A Test Is Running");
    assert_eq!(
        alert.heading().as_deref(),
        Some(words::background::running_heading().as_str())
    );
    assert_eq!(
        alert.body().as_str(),
        "This desktop has no tray, so the test can’t go on without its window."
    );
    assert_eq!(responses(&alert), ["keep", "stop"]);
    assert!(app.demo_tray().is_none(), "no tray icon");
    assert!(window.is_visible());
    answer(&alert, "keep");
}

/// The preference "Stop the test": a close stops the run as "the window was closed" and Cautes quits
/// once it has ended.
fn the_preference_stop_ends_the_run_and_quits(app: &Application, window: &Window) {
    apply(app, State::RUNNING.number());
    until(Duration::from_secs(30), "a run that can be stopped", || {
        app.stress_run().stoppable()
    });
    settings::set_close_preference(app.settings(), ClosePreference::Stop).expect("the preference");
    app.activate_action("demo-close-window", None);
    until(
        Duration::from_secs(60),
        "the run stopped and the window closed",
        || {
            matches!(
                app.stress_run().lifecycle(),
                Lifecycle::Ended | Lifecycle::Idle
            ) && app.main_window().is_none()
        },
    );
    assert!(!window.is_visible());
}
