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
//! `StressCoolingCard`: the cooling result card (ui.md 2215 to 2278) of a finished run whose last
//! step, a Cooling test, completed. It lays out what `run_view_model::result` made, and makes its
//! limits and rows again only when they change.

use adw::{prelude::*, subclass::prelude::*};
use gtk::glib;

use super::result_sections::property_row;
use crate::{run_view_model::result::CoolingCard as Card, words::run::cooling as words};

mod imp {
    use std::cell::{Cell, RefCell};

    use adw::subclass::prelude::*;
    use gtk::glib;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/com/leinardi/Cautes/ui/cooling-card.ui")]
    pub struct CoolingCard {
        #[template_child]
        pub heading: TemplateChild<gtk::Label>,
        #[template_child]
        pub caption: TemplateChild<gtk::Label>,
        #[template_child]
        pub limits: TemplateChild<gtk::Box>,
        #[template_child]
        pub paragraph: TemplateChild<gtk::Label>,
        #[template_child]
        pub not_settled: TemplateChild<gtk::Box>,
        #[template_child]
        pub not_settled_note: TemplateChild<gtk::Label>,
        #[template_child]
        pub inferred: TemplateChild<gtk::Box>,
        #[template_child]
        pub inferred_note: TemplateChild<gtk::Label>,
        #[template_child]
        pub rows: TemplateChild<gtk::ListBox>,
        /// The card shown, if any.
        pub(super) card: RefCell<Option<crate::run_view_model::result::CoolingCard>>,
        /// Whether the window is narrow.
        pub(super) narrow: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for CoolingCard {
        const NAME: &'static str = "StressCoolingCard";
        type Type = super::CoolingCard;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for CoolingCard {
        fn constructed(&self) {
            self.parent_constructed();
            let [heading, caption] = super::words::heading();
            self.heading.set_label(&heading);
            self.caption.set_label(&caption);
        }
    }
    impl WidgetImpl for CoolingCard {}
    impl BinImpl for CoolingCard {}
}

glib::wrapper! {
    pub struct CoolingCard(ObjectSubclass<imp::CoolingCard>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for CoolingCard {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl CoolingCard {
    /// Shows `card`; none hides the card.
    pub(crate) fn set_card(&self, card: Option<&Card>) {
        let imp = self.imp();
        if imp.card.borrow().as_ref() == card {
            return;
        }
        self.set_visible(card.is_some());
        if let Some(card) = card {
            self.fill(card);
        }
        imp.card.replace(card.cloned());
    }

    /// The card shown, for the checks.
    #[cfg(test)]
    pub(crate) fn card(&self) -> Option<Card> {
        self.imp().card.borrow().clone()
    }

    /// Stacks the three limits in a narrow window.
    pub(crate) fn set_narrow(&self, narrow: bool) {
        let imp = self.imp();
        if imp.narrow.replace(narrow) == narrow {
            return;
        }
        imp.limits.set_orientation(if narrow {
            gtk::Orientation::Vertical
        } else {
            gtk::Orientation::Horizontal
        });
    }

    /// Makes the limits and the rows of `card`.
    fn fill(&self, card: &Card) {
        let imp = self.imp();
        while let Some(child) = imp.limits.first_child() {
            imp.limits.remove(&child);
        }
        for limit in words::LIMITS {
            imp.limits.append(&limit_card(
                limit,
                (limit == card.limit).then_some(&card.tag),
            ));
        }
        imp.paragraph
            .set_label(card.paragraph.as_deref().unwrap_or_default());
        imp.paragraph.set_visible(card.paragraph.is_some());
        imp.not_settled_note
            .set_label(card.not_settled.as_deref().unwrap_or_default());
        imp.not_settled.set_visible(card.not_settled.is_some());
        imp.inferred_note
            .set_label(card.inferred.as_deref().unwrap_or_default());
        imp.inferred.set_visible(card.inferred.is_some());
        imp.rows.remove_all();
        for row in &card.rows {
            imp.rows
                .append(&property_row(&row.title, &row.value, row.placeholder));
        }
    }
}

/// The card of `limit`: a check before its title and the tag `tag` where it applies.
fn limit_card(limit: engine::cooling::Limit, tag: Option<&String>) -> gtk::Box {
    let [title, text] = words::limit(limit);
    let card = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .css_classes(["limit-card"])
        .build();
    let heading = gtk::Box::builder().spacing(6).build();
    if tag.is_some() {
        card.add_css_class("applies");
        heading.append(
            &gtk::Image::builder()
                .icon_name("cautes-state-passed-symbolic")
                .accessible_role(gtk::AccessibleRole::Presentation)
                .css_classes(["accent"])
                .build(),
        );
    }
    heading.append(
        &gtk::Label::builder()
            .label(&title)
            .xalign(0.0)
            .wrap(true)
            .css_classes(["heading"])
            .build(),
    );
    card.append(&heading);
    if let Some(tag) = tag {
        card.append(
            &gtk::Label::builder()
                .label(tag)
                .xalign(0.0)
                .wrap(true)
                .css_classes(["limit-tag"])
                .build(),
        );
    }
    card.append(
        &gtk::Label::builder()
            .label(&text)
            .xalign(0.0)
            .wrap(true)
            .vexpand(true)
            .valign(gtk::Align::Start)
            .css_classes(["dim-label"])
            .build(),
    );
    card
}
