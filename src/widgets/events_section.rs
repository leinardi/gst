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

//! `StressEventsSection`: the lines of a run (ui.md 2132 to 2168) in a list view, newest first:
//! the eight newest, or with "Show All {n} Events" up to 400, then "Show Fewer". A new run goes
//! back to the eight newest.

use adw::{prelude::*, subclass::prelude::*};
use gtk::{gio, glib};

use super::run_view::{icon, set_tone};
use crate::{
    run_view_model::events::{EventRow, Events, FEW, MOST},
    words::run::events as words,
};

mod imp {
    use std::cell::{Cell, OnceCell, RefCell};

    use adw::subclass::prelude::*;
    use gtk::{gio, glib};

    use crate::run_view_model::events::Events;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/com/leinardi/Cautes/ui/events-section.ui")]
    pub struct EventsSection {
        #[template_child]
        pub heading: TemplateChild<gtk::Label>,
        #[template_child]
        pub list: TemplateChild<gtk::ListView>,
        #[template_child]
        pub more: TemplateChild<gtk::Button>,
        /// The rows the list shows.
        pub(super) store: OnceCell<gio::ListStore>,
        /// The run whose lines are shown.
        pub(super) run: Cell<Option<u64>>,
        /// Its lines.
        pub(super) events: RefCell<Events>,
        /// Whether all of them are shown, up to 400.
        pub(super) all: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for EventsSection {
        const NAME: &'static str = "StressEventsSection";
        type Type = super::EventsSection;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_instance_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for EventsSection {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().setup();
        }
    }
    impl WidgetImpl for EventsSection {}
    impl BinImpl for EventsSection {}
}

glib::wrapper! {
    pub struct EventsSection(ObjectSubclass<imp::EventsSection>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for EventsSection {
    fn default() -> Self {
        glib::Object::new()
    }
}

#[gtk::template_callbacks]
impl EventsSection {
    /// The heading, the list's model and its rows: time, glyph and text.
    fn setup(&self) {
        let imp = self.imp();
        imp.heading.set_label(&words::heading());
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        imp.list
            .set_model(Some(&gtk::NoSelection::new(Some(store.clone()))));
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(|_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let time = gtk::Label::builder()
                .xalign(0.0)
                .valign(gtk::Align::Start)
                .css_classes(["monospace", "dim-label"])
                .build();
            let glyph = gtk::Image::builder()
                .valign(gtk::Align::Start)
                .accessible_role(gtk::AccessibleRole::Presentation)
                .build();
            let text = gtk::Label::builder()
                .xalign(0.0)
                .wrap(true)
                .wrap_mode(gtk::pango::WrapMode::WordChar)
                .hexpand(true)
                .build();
            let line = gtk::Box::builder()
                .spacing(10)
                .margin_top(6)
                .margin_bottom(6)
                .margin_start(12)
                .margin_end(12)
                .build();
            line.append(&time);
            line.append(&glyph);
            line.append(&text);
            item.set_child(Some(&line));
            item.set_activatable(false);
            item.set_focusable(false);
        });
        factory.connect_bind(|_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let (Some(object), Some(line)) = (
                item.item().and_downcast::<glib::BoxedAnyObject>(),
                item.child(),
            ) else {
                return;
            };
            let row = object.borrow::<EventRow>();
            let mut parts = std::iter::successors(line.first_child(), WidgetExt::next_sibling);
            let (Some(time), Some(glyph), Some(text)) = (
                parts.next().and_downcast::<gtk::Label>(),
                parts.next().and_downcast::<gtk::Image>(),
                parts.next().and_downcast::<gtk::Label>(),
            ) else {
                return;
            };
            time.set_label(&row.time);
            glyph.set_icon_name(Some(icon(row.glyph)));
            set_tone(glyph.upcast_ref(), row.tone);
            text.set_label(&row.text);
        });
        imp.list.set_factory(Some(&factory));
        let _ = imp.store.set(store);
    }

    /// Shows the lines of run number `run`; none hides the section. A new run shows the eight
    /// newest.
    pub(crate) fn set_events(&self, run: u64, events: Option<&Events>) {
        let imp = self.imp();
        self.set_visible(events.is_some());
        if imp.run.replace(Some(run)) != Some(run) {
            imp.all.set(false);
        }
        let Some(events) = events else {
            return;
        };
        if *imp.events.borrow() == *events {
            return;
        }
        imp.events.replace(events.clone());
        self.show();
    }

    /// The lines shown and the button's label when it is shown, for the checks.
    #[cfg(test)]
    pub(crate) fn shown(&self) -> (u32, Option<String>) {
        let imp = self.imp();
        let lines = imp
            .store
            .get()
            .map_or(0, gio::prelude::ListModelExt::n_items);
        let button = imp
            .more
            .is_visible()
            .then(|| imp.more.label().map_or_else(Default::default, String::from));
        (lines, button)
    }

    /// Clicks the button, for the checks.
    #[cfg(test)]
    pub(crate) fn click_more(&self) {
        self.imp().more.emit_clicked();
    }

    /// "Show All {n} Events" or "Show Fewer".
    #[template_callback]
    fn toggle(&self) {
        let imp = self.imp();
        imp.all.set(!imp.all.get());
        self.show();
    }

    /// Fills the list with the lines the choice shows, and labels the button.
    fn show(&self) {
        let imp = self.imp();
        let Some(store) = imp.store.get() else {
            return;
        };
        let events = imp.events.borrow();
        let count = if imp.all.get() { MOST } else { FEW };
        let rows: Vec<glib::BoxedAnyObject> = events
            .rows
            .iter()
            .take(count)
            .cloned()
            .map(glib::BoxedAnyObject::new)
            .collect();
        store.splice(0, store.n_items(), &rows);
        let more = events.total > FEW;
        imp.more.set_visible(more);
        if more {
            imp.more.set_label(&if imp.all.get() {
                words::show_fewer()
            } else {
                words::show_all(events.total.min(MOST))
            });
        }
    }
}
