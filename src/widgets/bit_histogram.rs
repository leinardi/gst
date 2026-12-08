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

//! `StressBitHistogram`: how often each of the 64 bit positions of a memory error's words was
//! wrong (ui.md 2121 to 2130), one drawn widget: bit 63 on the left, bit 0 on the right, a low
//! neutral stub for a position never wrong and a bar in the error colour, its height by its count,
//! with "{n}×" above and "bit {b}" below, for a wrong one; "Bit 63" and "Bit 0" under the ends.
//! Each bar has its tooltip; to assistive technology it is one image with the list of the wrong
//! bits as its label.

use gtk::{gdk, glib, graphene, pango, prelude::*, subclass::prelude::*};

use crate::{run_view_model::errors::Histogram, words::run::errors as words};

/// The colours it takes from its style, each from a hidden child with this class.
const INKS: [&str; 2] = ["histogram-error", "histogram-stub"];

/// The bit positions.
const BITS: u32 = 64;
/// The row of the counts above the bars.
const COUNT_ROW: f32 = 16.0;
/// The tallest bar.
const BAR: f32 = 48.0;
/// A position never wrong.
const STUB: f32 = 3.0;
/// The row of the wrong bits' names under the bars.
const BIT_ROW: f32 = 16.0;
/// The row of the ends' names.
const END_ROW: f32 = 16.0;
/// The gap between two bars.
const GAP: f32 = 2.0;

mod imp {
    use std::cell::RefCell;

    use gtk::{glib, prelude::*, subclass::prelude::*};

    use crate::run_view_model::errors::Histogram;

    #[derive(Debug, Default)]
    pub struct BitHistogram {
        /// What it draws.
        pub(super) histogram: RefCell<Option<Histogram>>,
        /// The hidden children whose colours it draws with.
        pub(super) inks: RefCell<Vec<gtk::Widget>>,
        /// Its handlers on the style manager, which outlives it.
        pub(super) style_handlers: RefCell<Vec<glib::SignalHandlerId>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for BitHistogram {
        const NAME: &'static str = "StressBitHistogram";
        type Type = super::BitHistogram;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_css_name("bit-histogram");
            klass.set_accessible_role(gtk::AccessibleRole::Img);
        }
    }

    impl ObjectImpl for BitHistogram {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().setup();
        }

        fn dispose(&self) {
            for ink in self.inks.take() {
                ink.unparent();
            }
            let style = adw::StyleManager::default();
            for handler in self.style_handlers.take() {
                style.disconnect(handler);
            }
        }
    }

    impl WidgetImpl for BitHistogram {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            if orientation == gtk::Orientation::Horizontal {
                (192, 448, -1, -1)
            } else {
                let height = super::HEIGHT;
                (height, height, -1, -1)
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            self.obj().draw(snapshot);
        }
    }
}

glib::wrapper! {
    pub struct BitHistogram(ObjectSubclass<imp::BitHistogram>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for BitHistogram {
    fn default() -> Self {
        glib::Object::new()
    }
}

/// Its height.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the sum of a few small constant rows"
)]
const HEIGHT: i32 = (COUNT_ROW + BAR + BIT_ROW + END_ROW) as i32;

impl BitHistogram {
    /// The inks, the tooltips and the style's handlers.
    fn setup(&self) {
        let inks: Vec<gtk::Widget> = INKS
            .iter()
            .map(|class| {
                let ink: gtk::Widget = gtk::Box::builder().css_classes([*class]).build().upcast();
                ink.set_parent(self);
                ink.set_child_visible(false);
                ink
            })
            .collect();
        self.imp().inks.replace(inks);
        // Dark style and high contrast change colours its own style does not.
        let style = adw::StyleManager::default();
        let handlers = ["dark", "high-contrast"]
            .into_iter()
            .map(|property| {
                style.connect_notify_local(
                    Some(property),
                    glib::clone!(
                        #[weak(rename_to = histogram)]
                        self,
                        move |_, _| histogram.queue_draw()
                    ),
                )
            })
            .collect();
        self.imp().style_handlers.replace(handlers);
        self.set_has_tooltip(true);
        self.connect_query_tooltip(|histogram, x, _, _, tooltip| {
            let Some((bit, count)) = histogram.bar_at(f64::from(x)) else {
                return false;
            };
            tooltip.set_text(Some(&words::bar_tooltip(bit, count)));
            true
        });
    }

    /// Draws `histogram`; the same again draws nothing again.
    pub(crate) fn set_histogram(&self, histogram: &Histogram) {
        let imp = self.imp();
        if imp.histogram.borrow().as_ref() == Some(histogram) {
            return;
        }
        self.update_property(&[gtk::accessible::Property::Label(&histogram.label)]);
        imp.histogram.replace(Some(histogram.clone()));
        self.queue_draw();
    }

    /// The width of one bar's slot.
    fn slot(&self) -> f32 {
        #[expect(
            clippy::cast_precision_loss,
            reason = "a widget's width of a few thousand pixels"
        )]
        let width = self.width() as f32;
        width / 64.0
    }

    /// The bit under `x` and how often it was wrong.
    fn bar_at(&self, x: f64) -> Option<(u32, u64)> {
        let slot = f64::from(self.slot());
        if slot <= 0.0 || x < 0.0 {
            return None;
        }
        let index = (x / slot).floor();
        if index >= f64::from(BITS) {
            return None;
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "an index from 0 to 63, checked above"
        )]
        let bit = BITS - 1 - index as u32;
        let count = self.count(bit)?;
        Some((bit, count))
    }

    /// How often `bit` was wrong.
    fn count(&self, bit: u32) -> Option<u64> {
        let histogram = self.imp().histogram.borrow();
        let index = usize::try_from(bit).ok()?;
        histogram.as_ref()?.counts.get(index).copied()
    }

    /// A small text laid out.
    fn text(&self, text: &str) -> (pango::Layout, f32, f32) {
        let layout = self.create_pango_layout(Some(text));
        let attributes = pango::AttrList::new();
        attributes.insert(pango::AttrFloat::new_scale(0.75));
        attributes.insert(pango::AttrFontFeatures::new("tnum"));
        layout.set_attributes(Some(&attributes));
        let (width, height) = layout.pixel_size();
        #[expect(
            clippy::cast_precision_loss,
            reason = "a text's size of a few dozen pixels"
        )]
        (layout, width as f32, height as f32)
    }

    /// Draws `layout` centred on `x`, its top at `y`, within the width, unless it overlaps
    /// the text before it, which ends at `*after`.
    fn put(
        snapshot: &gtk::Snapshot,
        text: (pango::Layout, f32, f32),
        x: f32,
        y: f32,
        bounds: (f32, &mut f32),
        color: &gdk::RGBA,
    ) {
        let (layout, width, _) = text;
        let (right, after) = bounds;
        let left = (x - width / 2.0).clamp(0.0, (right - width).max(0.0));
        if left < *after {
            return;
        }
        *after = left + width + GAP * 2.0;
        snapshot.save();
        snapshot.translate(&graphene::Point::new(left, y));
        snapshot.append_layout(&layout, color);
        snapshot.restore();
    }

    /// Draws the bars, their counts and names, the base line and the ends' names.
    fn draw(&self, snapshot: &gtk::Snapshot) {
        let counts = match self.imp().histogram.borrow().as_ref() {
            Some(histogram) => histogram.counts,
            None => return,
        };
        let inks = self.imp().inks.borrow();
        let ink = |index: usize| {
            inks.get(index)
                .map_or_else(|| self.color(), WidgetExt::color)
        };
        let (error, stub, text) = (ink(0), ink(1), self.color());
        let slot = self.slot();
        #[expect(
            clippy::cast_precision_loss,
            reason = "a widget's width of a few thousand pixels"
        )]
        let right = self.width() as f32;
        let highest = counts.iter().copied().max().unwrap_or(0).max(1);
        let base = COUNT_ROW + BAR;
        let (mut counts_after, mut bits_after) = (f32::MIN, f32::MIN);
        for (index, bit) in (0..BITS).rev().enumerate() {
            let count = usize::try_from(bit)
                .ok()
                .and_then(|bit| counts.get(bit))
                .copied()
                .unwrap_or(0);
            #[expect(clippy::cast_precision_loss, reason = "an index from 0 to 63")]
            let left = index as f32 * slot + GAP / 2.0;
            let width = (slot - GAP).max(1.0);
            let centre = left + width / 2.0;
            if count == 0 {
                snapshot.append_color(&stub, &graphene::Rect::new(left, base - STUB, width, STUB));
                continue;
            }
            #[expect(
                clippy::cast_precision_loss,
                reason = "a ratio of counts, drawn in pixels"
            )]
            let height = (BAR * count as f32 / highest as f32).max(STUB * 2.0);
            snapshot.append_color(
                &error,
                &graphene::Rect::new(left, base - height, width, height),
            );
            Self::put(
                snapshot,
                self.text(&words::bar_count(count)),
                centre,
                base - height - COUNT_ROW + 2.0,
                (right, &mut counts_after),
                &text,
            );
            Self::put(
                snapshot,
                self.text(&words::bar_bit(bit)),
                centre,
                base + 2.0,
                (right, &mut bits_after),
                &text,
            );
        }
        snapshot.append_color(&stub, &graphene::Rect::new(0.0, base, right, 1.0));
        // The ends' names, under the wrong bits' names: at the left and right edges.
        let [left_end, right_end] = words::histogram_ends();
        let ends = base + BIT_ROW;
        let mut ends_after = f32::MIN;
        Self::put(
            snapshot,
            self.text(&left_end),
            0.0,
            ends,
            (right, &mut ends_after),
            &text,
        );
        Self::put(
            snapshot,
            self.text(&right_end),
            right,
            ends,
            (right, &mut ends_after),
            &text,
        );
    }
}
