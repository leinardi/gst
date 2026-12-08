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

//! `StressTemperatureBar`: the package card's temperature bar (ui.md 1923 to 1930), a small
//! drawn widget that takes a value: a track, and a fill from its start to the fraction it is
//! given, in its CSS colour (the accent, the warning colour near the limit). The mark of the
//! limit at its end is a widget of the card.

use gtk::{glib, prelude::*, subclass::prelude::*};

mod imp {
    use std::cell::Cell;

    use gtk::{gdk, glib, graphene, gsk, prelude::*, subclass::prelude::*};

    #[derive(Debug, Default)]
    pub struct TemperatureBar {
        /// How full, from 0 to 1.
        pub(super) fraction: Cell<f64>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TemperatureBar {
        const NAME: &'static str = "StressTemperatureBar";
        type Type = super::TemperatureBar;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_css_name("temperature-bar");
            klass.set_accessible_role(gtk::AccessibleRole::Presentation);
        }
    }

    impl ObjectImpl for TemperatureBar {}

    impl WidgetImpl for TemperatureBar {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            if orientation == gtk::Orientation::Horizontal {
                (40, 120, -1, -1)
            } else {
                (8, 8, -1, -1)
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            #[expect(
                clippy::cast_precision_loss,
                reason = "a widget's size in pixels, far below the precision of a f32"
            )]
            let (width, height) = (widget.width() as f32, widget.height() as f32);
            if width <= 0.0 || height <= 0.0 {
                return;
            }
            let color = widget.color();
            let track = gdk::RGBA::new(color.red(), color.green(), color.blue(), 0.18);
            let bounds = graphene::Rect::new(0.0, 0.0, width, height);
            let radius = graphene::Size::new(height / 2.0, height / 2.0);
            snapshot.push_rounded_clip(&gsk::RoundedRect::new(
                bounds, radius, radius, radius, radius,
            ));
            snapshot.append_color(&track, &bounds);
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a fraction from 0 to 1 of a width in pixels"
            )]
            let fill = (self.fraction.get().clamp(0.0, 1.0) as f32) * width;
            snapshot.append_color(&color, &graphene::Rect::new(0.0, 0.0, fill, height));
            snapshot.pop();
        }
    }
}

glib::wrapper! {
    pub struct TemperatureBar(ObjectSubclass<imp::TemperatureBar>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for TemperatureBar {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl TemperatureBar {
    /// Fills it to `fraction`, in the warning colour when `warning`.
    pub(crate) fn set_value(&self, fraction: f64, warning: bool) {
        if warning {
            self.add_css_class("warning");
        } else {
            self.remove_css_class("warning");
        }
        if (self.imp().fraction.replace(fraction) - fraction).abs() > f64::EPSILON {
            self.queue_draw();
        }
    }
}
