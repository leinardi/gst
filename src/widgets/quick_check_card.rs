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

//! `StressQuickCheckCard`: the one-click start of the Quick Check (ui.md 973 to 997).

use adw::subclass::prelude::*;
use gtk::{glib, prelude::*};

use crate::test_view_model::QuickCheckCard as Model;

mod imp {
    use adw::subclass::prelude::*;
    use gtk::glib;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/com/leinardi/Cautes/ui/quick-check-card.ui")]
    pub struct QuickCheckCard {
        #[template_child]
        pub layout: TemplateChild<gtk::Box>,
        #[template_child]
        pub title: TemplateChild<gtk::Label>,
        #[template_child]
        pub text: TemplateChild<gtk::Label>,
        #[template_child]
        pub caption: TemplateChild<gtk::Label>,
        #[template_child]
        pub start: TemplateChild<gtk::Button>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for QuickCheckCard {
        const NAME: &'static str = "StressQuickCheckCard";
        type Type = super::QuickCheckCard;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for QuickCheckCard {}
    impl WidgetImpl for QuickCheckCard {}
    impl BinImpl for QuickCheckCard {}
}

glib::wrapper! {
    pub struct QuickCheckCard(ObjectSubclass<imp::QuickCheckCard>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl QuickCheckCard {
    /// Shows `model`.
    pub(crate) fn set_model(&self, model: &Model) {
        let imp = self.imp();
        imp.title.set_label(&model.title);
        imp.text.set_label(&model.text);
        imp.caption
            .set_label(model.caption.as_deref().unwrap_or_default());
        imp.caption.set_visible(model.caption.is_some());
    }

    /// The title shown, for the capture's readiness.
    pub(crate) fn title(&self) -> glib::GString {
        self.imp().title.label()
    }

    /// Stacks the card's parts in a narrow window, the text centred and the button full width
    /// (ui.md 992 to 993).
    pub(crate) fn set_narrow(&self, narrow: bool) {
        let imp = self.imp();
        imp.layout.set_orientation(if narrow {
            gtk::Orientation::Vertical
        } else {
            gtk::Orientation::Horizontal
        });
        let (xalign, justify) = if narrow {
            (0.5, gtk::Justification::Center)
        } else {
            (0.0, gtk::Justification::Left)
        };
        for label in [&*imp.title, &*imp.text, &*imp.caption] {
            label.set_xalign(xalign);
            label.set_justify(justify);
        }
        imp.start.set_hexpand(narrow);
        imp.start.set_halign(if narrow {
            gtk::Align::Fill
        } else {
            gtk::Align::End
        });
    }
}

impl Default for QuickCheckCard {
    fn default() -> Self {
        glib::Object::new()
    }
}
