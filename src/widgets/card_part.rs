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

//! A labelled value of the run's cards (ui.md 1885 to 1976): a dimmed label with an optional tag,
//! the value or a placeholder that says why there is none, a dimmed line and an optional button,
//! changed only when they change.

use std::cell::RefCell;

use gtk::prelude::*;

use crate::{run_view_model::cards::Part, widgets::BusyButton};

/// The natural width of a value's labels, in characters.
const MAX_WIDTH_CHARS: i32 = 24;

/// The widgets of one value, and what they show.
#[derive(Debug)]
pub(crate) struct PartView {
    root: gtk::Box,
    label: gtk::Label,
    tag: gtk::Label,
    value: gtk::Label,
    line: gtk::Label,
    button: gtk::Button,
    busy: BusyButton,
    shown: RefCell<Option<Part>>,
}

impl PartView {
    /// A value whose value is in the style `value_class`.
    pub(crate) fn new(value_class: &str) -> Self {
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .css_classes(["card-part"])
            .build();
        // A narrow natural width: the cards keep to their column, and wrap.
        let label = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .max_width_chars(MAX_WIDTH_CHARS)
            .css_classes(["caption", "dim-label"])
            .build();
        let tag = gtk::Label::builder()
            .visible(false)
            .valign(gtk::Align::Center)
            .css_classes(["caption", "tag"])
            .build();
        let heading = gtk::Box::builder().spacing(6).build();
        heading.append(&label);
        heading.append(&tag);
        let value = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .max_width_chars(MAX_WIDTH_CHARS)
            .css_classes([value_class, "numeric"])
            .build();
        let line = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .max_width_chars(MAX_WIDTH_CHARS)
            .css_classes(["caption", "dim-label"])
            .build();
        let button = gtk::Button::builder()
            .visible(false)
            .halign(gtk::Align::Start)
            .margin_top(6)
            .css_classes(["pill", "small"])
            .build();
        root.append(&heading);
        root.append(&value);
        root.append(&line);
        root.append(&button);
        // "Set Up Derived Power…" waits for the machine before its dialog opens.
        let busy = BusyButton::new(&button);
        Self {
            root,
            label,
            tag,
            value,
            line,
            button,
            busy,
            shown: RefCell::new(None),
        }
    }

    /// Its root widget.
    pub(crate) const fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Shows `part`; none hides it.
    pub(crate) fn show(&self, part: Option<&Part>) {
        self.root.set_visible(part.is_some());
        let Some(part) = part else {
            return;
        };
        if self.shown.borrow().as_ref() == Some(part) {
            return;
        }
        self.label.set_label(&part.label);
        self.tag.set_label(part.tag.as_deref().unwrap_or_default());
        self.tag.set_visible(part.tag.is_some());
        self.value.set_label(&part.value);
        if part.placeholder {
            self.value.add_css_class("placeholder");
        } else {
            self.value.remove_css_class("placeholder");
        }
        self.line.set_label(&part.line);
        self.line.set_visible(!part.line.is_empty());
        if let Some((label, action)) = &part.button {
            self.busy.set_label(label);
            self.button.set_action_name(Some(action));
            self.button.set_visible(true);
        } else {
            self.button.set_action_name(None);
            self.button.set_visible(false);
        }
        self.shown.replace(Some(part.clone()));
    }
}
