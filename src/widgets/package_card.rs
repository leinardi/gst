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

//! `StressPackageCard`: the package card of the run view (ui.md 1913 to 1976), laid out from
//! `run_view_model::cards::PackageCard`; each part changes only when its text changes.

use adw::{prelude::*, subclass::prelude::*};
use gtk::glib;

use super::card_part::PartView;
use crate::run_view_model::cards::PackageCard as Card;

mod imp {
    use std::cell::{OnceCell, RefCell};

    use adw::subclass::prelude::*;
    use gtk::{glib, prelude::BoxExt};

    use super::PartView;
    use crate::{run_view_model::cards::PackageCard as Card, widgets::TemperatureBar};

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/com/leinardi/Cautes/ui/package-card.ui")]
    pub struct PackageCard {
        #[template_child]
        pub card: TemplateChild<gtk::Box>,
        #[template_child]
        pub heading: TemplateChild<gtk::Label>,
        #[template_child]
        pub temperature: TemplateChild<gtk::Box>,
        #[template_child]
        pub scale: TemplateChild<gtk::Box>,
        #[template_child]
        pub bar: TemplateChild<TemperatureBar>,
        #[template_child]
        pub scale_low: TemplateChild<gtk::Label>,
        #[template_child]
        pub scale_high: TemplateChild<gtk::Label>,
        #[template_child]
        pub sentence: TemplateChild<gtk::Label>,
        #[template_child]
        pub parts: TemplateChild<gtk::Box>,
        /// The temperature, the clock, the peak, the power and the throttling.
        pub(super) views: OnceCell<[PartView; 5]>,
        /// The card shown.
        pub(super) shown: RefCell<Option<Card>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PackageCard {
        const NAME: &'static str = "StressPackageCard";
        type Type = super::PackageCard;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            <TemperatureBar as gtk::prelude::StaticTypeExt>::ensure_type();
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for PackageCard {
        fn constructed(&self) {
            self.parent_constructed();
            let views = [
                PartView::new("title-2"),
                PartView::new("title-4"),
                PartView::new("title-4"),
                PartView::new("title-4"),
                PartView::new("title-4"),
            ];
            // The temperature's value goes above its bar; the others follow in order.
            self.temperature.prepend(views[0].widget());
            for view in &views[1..] {
                self.parts.append(view.widget());
            }
            let _ = self.views.set(views);
        }
    }
    impl WidgetImpl for PackageCard {}
    impl BinImpl for PackageCard {}
}

glib::wrapper! {
    pub struct PackageCard(ObjectSubclass<imp::PackageCard>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for PackageCard {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl PackageCard {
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
        imp.heading.set_label(&card.heading);
        imp.card
            .update_property(&[gtk::accessible::Property::Label(&card.heading)]);
        let Some(views) = imp.views.get() else {
            return;
        };
        views[0].show(Some(&card.temperature));
        imp.scale.set_visible(card.bar.is_some());
        if let Some(bar) = &card.bar {
            imp.bar.set_value(bar.fraction, bar.warning);
            imp.scale_low.set_label(&bar.low);
            imp.scale_high.set_label(&bar.high);
        }
        imp.sentence
            .set_label(card.sentence.as_deref().unwrap_or_default());
        imp.sentence.set_visible(card.sentence.is_some());
        views[1].show(Some(&card.clock));
        views[2].show(card.peak.as_ref());
        views[3].show(Some(&card.power));
        views[4].show(card.throttling.as_ref());
        imp.shown.replace(Some(card.clone()));
    }

    /// The card shown, for the checks.
    #[cfg(test)]
    pub(crate) fn card(&self) -> Option<Card> {
        self.imp().shown.borrow().clone()
    }
}
