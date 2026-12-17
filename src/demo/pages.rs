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

//! The demo's pages on the window: the view selected, the result page of a seeded run and the
//! dialog opened over them, as a reviewer opens them, for `cautes demo --view`, `--result` and
//! `--dialog` and for the capture's shots of M6a, M6b and M7 (docs/architecture.md, "The demo
//! mode").

use std::path::PathBuf;

use adw::prelude::*;
use gtk::glib;

use super::{Args, Case, Dialog, Machine, PastRun, State, View};
use crate::{
    application::Application,
    background::ClosePreference,
    settings,
    widgets::{DerivedPowerDialog, PreferencesDialog, ShareDialog},
    window::Window,
    words,
};

/// The tag of the About dialog's page "Troubleshooting" (libadwaita's `AdwAboutDialog`).
const TROUBLESHOOTING_PAGE: &str = "troubleshooting";

/// The name of Preferences' first page.
pub(crate) const GENERAL_PAGE: &str = "general";

/// The name of Preferences' Data page.
pub(crate) const DATA_PAGE: &str = "data";

/// The sensor "Rename Sensor" is opened on without derived power: A's "Water In".
const RENAMED: &str = "Water In";

/// Selects `view`, closing any dialog first: no view changes while one is open (rule 7).
pub(crate) fn show_view(window: &Window, view: View) {
    window.close_dialog();
    if WidgetExt::activate_action(window, "win.show-view", Some(&view.id().to_variant())).is_err() {
        tracing::error!("Demo: the window has no action win.show-view");
    }
}

/// The record of `run` as `state` seeded it on `machine`, once the history of `app` lists it.
pub(crate) fn result_directory(
    app: &Application,
    run: PastRun,
    state: State,
    machine: Machine,
) -> Option<PathBuf> {
    let now_ms = u64::try_from(crate::time::now().as_millisecond()).ok()?;
    let seeded = run.seeded(state, machine, now_ms)?;
    app.history()?
        .listed()
        .iter()
        .find(|entry| {
            entry.info.title == seeded.title && entry.info.started_unix_ms == seeded.started_unix_ms
        })
        .map(|entry| entry.directory.clone())
}

/// Whether `window` shows the result page of the record in `directory`.
pub(crate) fn shows_result(window: &Window, directory: &std::path::Path) -> bool {
    window
        .result_page()
        .is_some_and(|page| page.directory().as_deref() == Some(directory))
}

/// Opens the result page of `run`, whose record is in `directory`, as a reviewer would: the
/// interrupted run through "Open Result" of its card while the card shows, once the Test view
/// shows what it read last of the machine, any other as its row in the History view opens it.
/// False while it cannot be asked for yet.
pub(crate) fn open_result(
    app: &Application,
    window: &Window,
    run: PastRun,
    directory: PathBuf,
) -> bool {
    let view = window.test_view();
    if run == PastRun::Interrupted {
        let settled = app
            .conditions()
            .and_then(crate::conditions::Conditions::source)
            .is_some_and(|source| view.shows(&source));
        if !settled {
            return false;
        }
        if view.shows_interrupted() {
            if WidgetExt::activate_action(&view, "test.open-interrupted", None).is_err() {
                tracing::error!("Demo: the Test view has no action test.open-interrupted");
            }
            return true;
        }
    }
    window.open_result(directory, || ());
    true
}

/// Shows the About dialog `about` on its page "Troubleshooting", as its row does; whether it
/// shows it.
pub(crate) fn show_troubleshooting(about: &adw::AboutDialog) -> bool {
    let Some(navigation) = descendant::<adw::NavigationView>(about.upcast_ref()) else {
        return false;
    };
    let shown = |navigation: &adw::NavigationView| {
        navigation
            .visible_page()
            .and_then(|page| page.tag())
            .as_deref()
            == Some(TROUBLESHOOTING_PAGE)
    };
    if !shown(&navigation) {
        navigation.push_by_tag(TROUBLESHOOTING_PAGE);
    }
    shown(&navigation)
}

/// The first widget of type `T` in `widget`'s tree, `widget` first.
pub(crate) fn descendant<T: IsA<gtk::Widget>>(widget: &gtk::Widget) -> Option<T> {
    if let Some(found) = widget.downcast_ref::<T>() {
        return Some(found.clone());
    }
    let mut child = widget.first_child();
    while let Some(current) = child {
        if let Some(found) = descendant::<T>(&current) {
            return Some(found);
        }
        child = current.next_sibling();
    }
    None
}

/// The heading of the alert `dialog` is, for the alerts of M6b.
fn alert_heading(dialog: Dialog) -> Option<String> {
    match dialog {
        Dialog::DeleteResult => Some(words::run::result::delete_heading()),
        Dialog::ClearHistory => Some(words::history::clear_heading()),
        Dialog::CloseRunning => Some(words::background::running_heading()),
        Dialog::QuitRunning => Some(words::background::quit_heading()),
        Dialog::Report
        | Dialog::DerivedPower
        | Dialog::Preferences
        | Dialog::Shortcuts
        | Dialog::About
        | Dialog::RenameSensor
        | Dialog::Share => None,
    }
}

/// Opens `dialog` over `window` of `app` as a reviewer would, `case` choosing the sensor of
/// "Rename Sensor": the derived power's with derived power set up, else "Water In". False while it
/// cannot open yet: the Rename dialog waits for the Sensors view's row, the dialogs of a result
/// page for its page, the alerts of closing and quitting during a run for a run that can be
/// stopped. The Derived Power dialog opens once the machine is read, and only where the setup is
/// offered. "A Test Is Running" is a close with the preference "Ask", which the next state resets.
pub(crate) fn open_dialog(app: &Application, window: &Window, dialog: Dialog, case: Case) -> bool {
    match dialog {
        Dialog::DerivedPower => {
            window.open_derived_power();
            true
        }
        Dialog::Preferences => {
            app.activate_action("preferences", None);
            true
        }
        Dialog::Shortcuts => {
            app.activate_action("shortcuts", None);
            true
        }
        Dialog::About => {
            app.activate_action("about", None);
            true
        }
        Dialog::RenameSensor => {
            let view = window.sensors_view();
            let row = if case == Case::DerivedPower {
                view.derived_row_index()
            } else {
                view.row_index(RENAMED)
            };
            row.is_some_and(|row| {
                view.activate_action("sensors.rename", Some(&row.to_variant()))
                    .is_ok()
            })
        }
        Dialog::Share | Dialog::DeleteResult => {
            let action = if dialog == Dialog::Share {
                "result.share"
            } else {
                "result.delete"
            };
            window
                .result_page()
                .is_some_and(|page| WidgetExt::activate_action(&page, action, None).is_ok())
        }
        Dialog::ClearHistory => {
            window.clear_history();
            true
        }
        Dialog::Report => {
            window.ask_support_report();
            true
        }
        Dialog::CloseRunning => {
            if !app.stress_run().stoppable() {
                return false;
            }
            if let Err(error) = settings::set_close_preference(app.settings(), ClosePreference::Ask)
            {
                tracing::error!("Demo: the close preference could not be set: {error}");
            }
            window.close();
            true
        }
        Dialog::QuitRunning => {
            if !app.stress_run().stoppable() {
                return false;
            }
            app.quit_requested();
            true
        }
    }
}

/// Whether `window` shows `dialog`.
pub(crate) fn shows_dialog(window: &Window, dialog: Dialog) -> bool {
    let Some(shown) = window.visible_dialog() else {
        return false;
    };
    match dialog {
        Dialog::DerivedPower => shown.is::<DerivedPowerDialog>(),
        Dialog::Preferences => shown.is::<PreferencesDialog>(),
        Dialog::Shortcuts => shown.is::<adw::ShortcutsDialog>(),
        Dialog::About => shown.is::<adw::AboutDialog>(),
        Dialog::RenameSensor => shown
            .downcast_ref::<adw::AlertDialog>()
            .is_some_and(|alert| {
                alert
                    .extra_child()
                    .is_some_and(|child| child.is::<gtk::Entry>())
            }),
        Dialog::Share => shown.is::<ShareDialog>(),
        Dialog::Report => {
            !shown.is::<adw::AlertDialog>() && shown.title() == words::report::heading()
        }
        Dialog::DeleteResult
        | Dialog::ClearHistory
        | Dialog::CloseRunning
        | Dialog::QuitRunning => shown
            .downcast_ref::<adw::AlertDialog>()
            .is_some_and(|alert| alert.heading().map(String::from) == alert_heading(dialog)),
    }
}

/// How often `open` tries to open its dialog, and how many times.
const OPEN_INTERVAL: std::time::Duration = std::time::Duration::from_millis(100);
const OPEN_TRIES: u32 = 100;

/// Shows the view of `args` in `window`, opens its result page and its dialog over them, trying
/// again while they cannot open yet: the pages of `--view`, `--result` and `--dialog`, once
/// the first state is applied.
pub(crate) fn open(app: &Application, window: &Window, args: Args) {
    show_view(window, args.view);
    if args.result.is_none() && args.dialog.is_none() {
        return;
    }
    let machine = args.state.machine(args.machine);
    let opening = std::cell::Cell::new(false);
    let tries = std::cell::Cell::new(0);
    glib::timeout_add_local(
        OPEN_INTERVAL,
        glib::clone!(
            #[weak]
            app,
            #[weak]
            window,
            #[upgrade_or]
            glib::ControlFlow::Break,
            move || {
                let result_shown = args.result.is_none_or(|run| {
                    let Some(directory) = result_directory(&app, run, args.state, machine) else {
                        return false;
                    };
                    if shows_result(&window, &directory) {
                        return true;
                    }
                    if !opening.get() {
                        opening.set(open_result(&app, &window, run, directory));
                    }
                    false
                });
                let opened = result_shown
                    && args
                        .dialog
                        .is_none_or(|dialog| open_dialog(&app, &window, dialog, Case::Plain));
                if opened {
                    return glib::ControlFlow::Break;
                }
                tries.set(tries.get() + 1);
                if tries.get() >= OPEN_TRIES {
                    tracing::warn!(
                        "Demo: the page or the dialog asked for could not be opened here"
                    );
                    return glib::ControlFlow::Break;
                }
                glib::ControlFlow::Continue
            }
        ),
    );
}
