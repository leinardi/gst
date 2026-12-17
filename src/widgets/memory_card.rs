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

//! `StressMemoryCard`: the memory card of the run view (ui.md 1885 to 1911), laid out from
//! `run_view_model::cards::MemoryCard`; each value changes only when its text changes.

use adw::{prelude::*, subclass::prelude::*};
use gtk::glib;

use super::card_part::PartView;
use crate::{run_view_model::cards::MemoryCard as Card, words::run::cards as words};

/// The columns of the values.
const COLUMNS: i32 = 2;

mod imp {
    use std::cell::{OnceCell, RefCell};

    use adw::subclass::prelude::*;
    use gtk::glib;

    use super::PartView;
    use crate::run_view_model::cards::MemoryCard as Card;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/com/leinardi/Cautes/ui/memory-card.ui")]
    pub struct MemoryCard {
        #[template_child]
        pub card: TemplateChild<gtk::Box>,
        #[template_child]
        pub heading: TemplateChild<gtk::Label>,
        #[template_child]
        pub taking: TemplateChild<gtk::Box>,
        #[template_child]
        pub taken: TemplateChild<gtk::Label>,
        #[template_child]
        pub taken_bar: TemplateChild<gtk::ProgressBar>,
        #[template_child]
        pub values: TemplateChild<gtk::Grid>,
        /// The six values.
        pub(super) views: OnceCell<Vec<PartView>>,
        /// The card shown.
        pub(super) shown: RefCell<Option<Card>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MemoryCard {
        const NAME: &'static str = "StressMemoryCard";
        type Type = super::MemoryCard;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for MemoryCard {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().setup();
        }
    }
    impl WidgetImpl for MemoryCard {}
    impl BinImpl for MemoryCard {}
}

glib::wrapper! {
    pub struct MemoryCard(ObjectSubclass<imp::MemoryCard>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for MemoryCard {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl MemoryCard {
    /// The heading, the accessible labels and the six values in two columns.
    fn setup(&self) {
        let imp = self.imp();
        imp.heading.set_label(&words::memory_heading());
        imp.taken_bar
            .update_property(&[gtk::accessible::Property::Label(&words::taken_bar())]);
        let views: Vec<PartView> = (0..6).map(|_| PartView::new("title-4")).collect();
        for (index, view) in (0_i32..).zip(&views) {
            imp.values
                .attach(view.widget(), index % COLUMNS, index / COLUMNS, 1, 1);
        }
        let _ = imp.views.set(views);
    }

    /// Shows `card`; none hides it.
    pub(crate) fn set_card(&self, card: Option<&Card>) {
        let imp = self.imp();
        self.set_visible(card.is_some());
        let Some(card) = card else {
            imp.shown.replace(None);
            return;
        };
        if imp.shown.borrow().as_ref() == Some(card) {
            return;
        }
        imp.taking.set_visible(card.taking.is_some());
        if let Some((taken, fraction)) = &card.taking {
            imp.taken.set_label(taken);
            imp.taken_bar.set_fraction(*fraction);
        }
        if let Some(views) = imp.views.get() {
            for (view, part) in views.iter().zip(&card.values) {
                view.show(Some(part));
            }
        }
        imp.shown.replace(Some(card.clone()));
    }

    /// The card shown, for the checks.
    #[cfg(test)]
    pub(crate) fn card(&self) -> Option<Card> {
        self.imp().shown.borrow().clone()
    }
}
