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

//! `StressInterruptedCard`: the card "The Last Test Did Not Finish" (ui.md 926 to 968).

use adw::subclass::prelude::*;
use gtk::{glib, prelude::*};

use crate::words::interrupted::Card;

mod imp {
    use std::cell::{Cell, RefCell};

    use adw::subclass::prelude::*;
    use gtk::glib;

    use crate::words::interrupted::Card;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/com/leinardi/Cautes/ui/interrupted-card.ui")]
    pub struct InterruptedCard {
        #[template_child]
        pub layout: TemplateChild<gtk::Box>,
        #[template_child]
        pub badge: TemplateChild<gtk::Image>,
        #[template_child]
        pub text: TemplateChild<gtk::Label>,
        #[template_child]
        pub pairs: TemplateChild<gtk::Box>,
        #[template_child]
        pub retest: TemplateChild<gtk::Button>,
        /// What it shows, laid out again when the width class changes.
        pub(crate) card: RefCell<Option<Card>>,
        /// Whether the window is narrow.
        pub narrow: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for InterruptedCard {
        const NAME: &'static str = "StressInterruptedCard";
        type Type = super::InterruptedCard;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for InterruptedCard {}
    impl WidgetImpl for InterruptedCard {}
    impl BinImpl for InterruptedCard {}
}

glib::wrapper! {
    pub struct InterruptedCard(ObjectSubclass<imp::InterruptedCard>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl InterruptedCard {
    /// "Retest Affected Cores…": shown only when a core is affected, with the tooltip that says
    /// why it cannot be used, if it cannot (the Test view disables its action).
    pub(crate) fn set_retest(&self, visible: bool, tooltip: Option<&str>) {
        let button = &self.imp().retest;
        button.set_visible(visible);
        button.set_tooltip_text(tooltip);
    }

    /// Shows `card`: its badge is the verdict's, Failed's when the run had already found an
    /// error (rule 47), Interrupted's otherwise.
    pub(crate) fn set_card(&self, card: Card) {
        let imp = self.imp();
        let (icon, class, other) = if card.failed {
            ("cautes-state-failed-symbolic", "failed", "interrupted")
        } else {
            ("cautes-state-interrupted-symbolic", "interrupted", "failed")
        };
        imp.badge.set_icon_name(Some(icon));
        imp.badge.remove_css_class(other);
        imp.badge.add_css_class(class);
        imp.text.set_label(&card.text);
        imp.card.replace(Some(card));
        self.lay_out();
    }

    /// Lays the card out for a narrow window or a wide one (ui.md 967 to 968).
    pub(crate) fn set_narrow(&self, narrow: bool) {
        self.imp().narrow.set(narrow);
        self.lay_out();
    }

    fn lay_out(&self) {
        let imp = self.imp();
        let narrow = imp.narrow.get();
        imp.layout.set_orientation(if narrow {
            gtk::Orientation::Vertical
        } else {
            gtk::Orientation::Horizontal
        });
        let pairs = &imp.pairs;
        while let Some(child) = pairs.first_child() {
            pairs.remove(&child);
        }
        let card = imp.card.borrow();
        let Some(card) = card.as_ref() else {
            return;
        };
        // Wide, the labels make one column as wide as the widest; narrow, each value goes under
        // its label. Boxes rather than a grid: a grid measures wrapping labels too tall.
        let labels = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        for (label, value) in &card.pairs {
            let label = pair_label(label, true);
            let value = pair_label(value, false);
            let pair = gtk::Box::new(
                if narrow {
                    gtk::Orientation::Vertical
                } else {
                    gtk::Orientation::Horizontal
                },
                if narrow { 2 } else { 18 },
            );
            if !narrow {
                labels.add_widget(&label);
            }
            pair.append(&label);
            pair.append(&value);
            pairs.append(&pair);
        }
    }
}

/// One label of a pair: the name, dimmed, or the value, which takes the rest of the width.
fn pair_label(text: &str, name: bool) -> gtk::Label {
    let label = gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .hexpand(!name)
        .build();
    if name {
        label.add_css_class("dim-label");
    }
    label
}

impl Default for InterruptedCard {
    fn default() -> Self {
        glib::Object::new()
    }
}
