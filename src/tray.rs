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

//! The tray icon (ui.md, "Tray icon and menu"), a `StatusNotifierItem` served by `ksni` on its own
//! executor thread, as GX52 serves it.
//!
//! The tray item lives on `ksni`'s thread, so it holds only plain data: the [`TrayModel`] the
//! main thread last published and a channel end. Every click goes back to the main thread as a
//! [`TrayMessage`] tagged with the tray's generation, where the application applies it.

pub(crate) mod launch;
mod lifecycle;

use std::{
    fmt,
    sync::{Arc, Mutex, PoisonError},
};

use ksni::menu::{MenuItem, StandardItem, SubMenu};

pub(crate) use self::lifecycle::{TrayAvailability, TrayGeneration, TrayLifecycle, WatcherReport};
use crate::{
    config,
    tray_model::{RunControl, StartChoice, TrayModel},
    words::tray as words,
};

/// A click in the tray, or a report about its host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrayAction {
    /// "Show Cautes" / "Hide Cautes", or a click on the icon where the host sends one.
    ToggleWindow,
    /// "Stop Test".
    Stop,
    /// A start of the submenu "Start".
    Start(StartChoice),
    /// "Quit".
    Quit,
    /// The start returned: the tray is registered, unless a missing host was reported first.
    /// Sent after the start on the same channel, so it always follows that report.
    Registered,
    /// A tray host showed up.
    WatcherOnline,
    /// The tray host went away, or there is none.
    WatcherOffline,
}

/// A [`TrayAction`] of the tray started as `generation`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TrayMessage {
    /// The tray it comes from; the application ignores every tray but the current one.
    pub(crate) generation: TrayGeneration,
    /// What happened.
    pub(crate) action: TrayAction,
    /// The XDG activation token the host gave with a click. GNOME's `AppIndicator` extension
    /// starts a launch (the busy cursor) for every click and hands its token over first; the
    /// launch lasts until the token is used, so every click's token has to be.
    pub(crate) activation_token: Option<String>,
}

/// The model the main thread publishes and the tray reads when the host asks for the menu.
///
/// A slot rather than a value moved in by each update, so updates in flight can never apply out
/// of order: the tray always reads the latest one.
#[derive(Clone, Debug, Default)]
pub(crate) struct ModelSlot(Arc<Mutex<TrayModel>>);

impl ModelSlot {
    /// Publishes `model`; the next update of the tray shows it.
    pub(crate) fn publish(&self, model: TrayModel) {
        // The model is replaced whole, so a lock poisoned by a panic still holds a whole one.
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = model;
    }

    /// The model last published.
    pub(crate) fn read(&self) -> TrayModel {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// A running tray, to update and shut down.
#[derive(Clone)]
pub(crate) struct TrayHandle(ksni::Handle<CautesTray>);

impl fmt::Debug for TrayHandle {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TrayHandle")
            .field("closed", &self.0.is_closed())
            .finish()
    }
}

impl TrayHandle {
    /// Has the host read the tray again, so it shows the model last published.
    pub(crate) async fn refresh(&self) {
        self.0.update(|_| ()).await;
    }

    /// Stops the tray; returns at once, the service ends on its own thread.
    pub(crate) fn shut_down(&self) {
        drop(self.0.shutdown());
    }
}

/// The tray item served by `ksni`.
#[derive(Debug)]
pub(crate) struct CautesTray {
    generation: TrayGeneration,
    model: ModelSlot,
    actions: async_channel::Sender<TrayMessage>,
}

impl CautesTray {
    /// The tray item of the start `generation`, showing `model` and sending its clicks to
    /// `actions`.
    pub(crate) const fn new(
        generation: TrayGeneration,
        model: ModelSlot,
        actions: async_channel::Sender<TrayMessage>,
    ) -> Self {
        Self {
            generation,
            model,
            actions,
        }
    }

    /// Serves the tray item until it is shut down. In the sandbox, without the right to own a
    /// well-known bus name, it registers under its unique name; a missing tray host is reported
    /// through [`TrayAction::WatcherOffline`], not as an error.
    ///
    /// # Errors
    ///
    /// When the session bus cannot be reached.
    pub(crate) async fn spawn(self, sandboxed: bool) -> Result<TrayHandle, ksni::Error> {
        use ksni::TrayMethods as _;
        self.disable_dbus_name(sandboxed)
            .assume_sni_available(true)
            .spawn()
            .await
            .map(TrayHandle)
    }

    fn send(&self, action: TrayAction) {
        let message = TrayMessage {
            generation: self.generation,
            action,
            // Only set inside a click's callback, which is where this runs for a click.
            activation_token: ksni::current_xdg_activation_token(),
        };
        // Unbounded: never blocks ksni's thread. It only fails once the application is gone.
        if let Err(error) = self.actions.try_send(message) {
            tracing::debug!("Dropped a tray action: {error}");
        }
    }
}

impl ksni::Tray for CautesTray {
    fn id(&self) -> String {
        config::APP_ID.to_owned()
    }

    fn title(&self) -> String {
        words::title()
    }

    fn icon_name(&self) -> String {
        icon_name(&self.model.read())
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: words::title(),
            ..Default::default()
        }
    }

    fn category(&self) -> ksni::Category {
        ksni::Category::ApplicationStatus
    }

    // KDE Plasma sends this on a click, GNOME's AppIndicator extension on a double click.
    fn activate(&mut self, _x: i32, _y: i32) {
        self.send(TrayAction::ToggleWindow);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        menu(&self.model.read())
    }

    fn watcher_online(&self) {
        self.send(TrayAction::WatcherOnline);
    }

    fn watcher_offline(&self, reason: ksni::OfflineReason) -> bool {
        tracing::info!("No tray host: {reason:?}");
        self.send(TrayAction::WatcherOffline);
        // Keeps the service, so the icon comes back with the host.
        true
    }
}

/// The icon of `model`: `<app id>-tray-<state>-symbolic`, installed under the application's ID
/// so that Flatpak exports it to the host, where the tray host looks it up.
fn icon_name(model: &TrayModel) -> String {
    format!("{}-tray-{}-symbolic", config::APP_ID, model.icon.state())
}

/// `text` as a menu label shows it: the menu protocol (dbusmenu) takes `_` for the access key
/// mark, so a run or a sensor named `A_B` would show as `AB`.
fn literal_label(text: &str) -> String {
    text.replace('_', "__")
}

/// A menu item that sends `action`.
fn action_item(label: String, action: TrayAction) -> MenuItem<CautesTray> {
    StandardItem {
        label,
        activate: Box::new(move |tray: &mut CautesTray| tray.send(action)),
        ..Default::default()
    }
    .into()
}

/// A line that cannot be clicked.
fn disabled_item(label: String) -> MenuItem<CautesTray> {
    StandardItem {
        label,
        enabled: false,
        ..Default::default()
    }
    .into()
}

/// The menu of ui.md, "Tray icon and menu", in four sections.
fn menu(model: &TrayModel) -> Vec<MenuItem<CautesTray>> {
    let mut items = vec![
        action_item(words::toggle(model.window_shown), TrayAction::ToggleWindow),
        MenuItem::Separator,
        disabled_item(literal_label(&model.status)),
    ];
    if let Some(temperature) = &model.temperature {
        items.push(disabled_item(literal_label(temperature)));
    }
    items.push(MenuItem::Separator);
    items.push(match model.control {
        RunControl::Stop => action_item(words::stop_test(), TrayAction::Stop),
        RunControl::Stopping => disabled_item(words::stopping()),
        RunControl::Start => SubMenu {
            label: words::start(),
            submenu: StartChoice::ALL
                .iter()
                .map(|choice| action_item(choice.label(), TrayAction::Start(*choice)))
                .collect(),
            ..Default::default()
        }
        .into(),
    });
    items.extend([
        MenuItem::Separator,
        action_item(words::quit(), TrayAction::Quit),
    ]);
    items
}

#[cfg(test)]
mod tests;
