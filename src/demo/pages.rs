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

//! The demo's pages on the window: the view selected and the dialog opened over it, as a reviewer
//! opens them, for `gst demo --view` and `--dialog` and for the capture's shots of M6a
//! (docs/architecture.md, "The demo mode").

use adw::prelude::*;
use gtk::glib;

use super::{Case, Dialog, View};
use crate::{
    application::Application,
    widgets::{DerivedPowerDialog, PreferencesDialog},
    window::Window,
};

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

/// Opens `dialog` over `window` of `app` as a reviewer would, `case` choosing the sensor of
/// "Rename Sensor": the derived power's with derived power set up, else "Water In". False while it
/// cannot open yet: the Rename dialog waits for the Sensors view's row. The Derived Power dialog
/// opens once the machine is read, and only where the setup is offered.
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
    }
}

/// How often `open` tries to open its dialog, and how many times.
const OPEN_INTERVAL: std::time::Duration = std::time::Duration::from_millis(100);
const OPEN_TRIES: u32 = 100;

/// Shows `view` in `window` and opens `dialog` over it, trying again while it cannot open yet:
/// the pages of `--view` and `--dialog`, once the first state is applied.
pub(crate) fn open(app: &Application, window: &Window, view: View, dialog: Option<Dialog>) {
    show_view(window, view);
    let Some(dialog) = dialog else {
        return;
    };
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
                if open_dialog(&app, &window, dialog, Case::Plain) {
                    return glib::ControlFlow::Break;
                }
                tries.set(tries.get() + 1);
                if tries.get() >= OPEN_TRIES {
                    tracing::warn!(
                        "Demo: the dialog {} could not be opened on this machine",
                        dialog.id()
                    );
                    return glib::ControlFlow::Break;
                }
                glib::ControlFlow::Continue
            }
        ),
    );
}
