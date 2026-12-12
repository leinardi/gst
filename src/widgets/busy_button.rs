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

//! A button whose action waits for data before it opens its dialog: while it waits, a spinner
//! stands in place of the label and the button keeps its size (ui.md, "Loading"). With reduced
//! motion the label stays and the button is insensitive while it waits. Only the buttons of
//! "win.derived-power" wait so far, on the machine read for the Derived Power dialog.

use std::{cell::RefCell, rc::Rc};

use gtk::{
    gio,
    glib::{self, clone},
    prelude::*,
};

use crate::{application::Application, conditions::Conditions};

/// The action whose buttons show the wait.
const ACTION: &str = "win.derived-power";

/// The handler on the application's conditions while the button is mapped.
type Handler = Rc<RefCell<Option<(glib::WeakRef<Conditions>, glib::SignalHandlerId)>>>;

/// The parts of a button that shows a spinner while its action waits.
#[derive(Debug)]
pub(crate) struct BusyButton {
    button: gtk::Button,
    label: gtk::Label,
}

impl BusyButton {
    /// Makes `button` show a spinner in place of its label while its action waits. Its label is
    /// set with [`Self::set_label`] from now on.
    pub(crate) fn new(button: &gtk::Button) -> Self {
        let label = gtk::Label::builder()
            .label(button.label().unwrap_or_default())
            .use_underline(button.uses_underline())
            .build();
        let spinner = gtk::Spinner::builder()
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        let stack = gtk::Stack::builder()
            .hhomogeneous(true)
            .vhomogeneous(true)
            .transition_type(gtk::StackTransitionType::None)
            .build();
        stack.add_named(&label, Some("label"));
        stack.add_named(&spinner, Some("spinner"));
        button.set_child(Some(&stack));
        let handler: Handler = Rc::default();
        let sync = clone!(
            #[weak]
            button,
            #[weak]
            stack,
            #[weak]
            spinner,
            move |pending: bool| {
                let waits = pending && button.action_name().as_deref() == Some(ACTION);
                let animations = gtk::Settings::default()
                    .is_some_and(|settings| settings.is_gtk_enable_animations());
                let spinning = waits && animations;
                spinner.set_spinning(spinning);
                stack.set_visible_child_name(if spinning { "spinner" } else { "label" });
                button.set_sensitive(!waits || animations);
            }
        );
        button.connect_map(clone!(
            #[strong]
            handler,
            #[strong]
            sync,
            move |_| {
                let Some(conditions) = gio::Application::default()
                    .and_downcast::<Application>()
                    .and_then(|app| app.conditions().cloned())
                else {
                    return;
                };
                let on_change = sync.clone();
                let id = conditions.connect_notify_local(
                    Some("derived-power-pending"),
                    move |conditions, _| {
                        on_change(conditions.derived_power_pending());
                    },
                );
                sync(conditions.derived_power_pending());
                if let Some((old, id)) = handler.replace(Some((conditions.downgrade(), id)))
                    && let Some(old) = old.upgrade()
                {
                    old.disconnect(id);
                }
            }
        ));
        button.connect_unmap(move |_| {
            if let Some((conditions, id)) = handler.take()
                && let Some(conditions) = conditions.upgrade()
            {
                conditions.disconnect(id);
            }
            sync(false);
        });
        Self {
            button: button.clone(),
            label,
        }
    }

    /// Sets the button's label, which is also its accessible name.
    pub(crate) fn set_label(&self, text: &str) {
        self.label.set_label(text);
        self.button
            .update_property(&[gtk::accessible::Property::Label(text)]);
    }
}

/// Makes `spinner` turn while it is shown and animations are on. With reduced motion, and in the
/// demo's capture, it is hidden and the text next to it tells the state alone (ui.md, "Loading").
pub(crate) fn spin_while_animated(spinner: &gtk::Spinner) {
    let sync = |spinner: &gtk::Spinner| {
        let animations =
            gtk::Settings::default().is_some_and(|settings| settings.is_gtk_enable_animations());
        spinner.set_spinning(animations);
        spinner.set_opacity(if animations { 1.0 } else { 0.0 });
    };
    sync(spinner);
    spinner.connect_map(sync);
    spinner.connect_unmap(|spinner| spinner.set_spinning(false));
}
