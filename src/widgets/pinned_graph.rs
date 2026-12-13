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

//! `StressPinnedGraph`: the graph of the pinned sensors card (ui.md, "Pinned sensors card"): a
//! panel per pinned sensor on one time axis over the last five minutes, each with its title, its
//! line and the top and bottom of its range, or the note that stands for the line; pointing at it
//! shows a vertical line and the readout of that moment. The drawing is one image to assistive
//! technology, with its label.

use gtk::{gdk, glib, graphene, gsk, pango, prelude::*, subclass::prelude::*};

use crate::{
    sensors_view_model::{self as model, PinnedPanel},
    words::{format::TemperatureUnit, sensors as words},
};

/// The seconds the time axis covers.
const SPAN: f32 = 300.0;
/// The width of the value labels on the left.
const GUTTER: f32 = 72.0;
/// The margin on the right.
const RIGHT: f32 = 8.0;
/// A panel's title row.
const TITLE_ROW: f32 = 20.0;
/// A panel's plot.
const PLOT: f32 = 64.0;
/// The gap below a panel.
const PANEL_GAP: f32 = 10.0;
/// The time axis.
const AXIS_ROW: f32 = 18.0;

mod imp {
    use std::cell::{Cell, RefCell};

    use gtk::{glib, prelude::*, subclass::prelude::*};

    use super::{PinnedPanel, TemperatureUnit};

    #[derive(Debug, Default)]
    pub struct PinnedGraph {
        /// The panels drawn.
        pub(super) panels: RefCell<Vec<PinnedPanel>>,
        /// The unit of temperatures, for the readout.
        pub(super) unit: Cell<TemperatureUnit>,
        /// The pointer, for the readout.
        pub(super) pointer: Cell<Option<(f64, f64)>>,
        /// The hidden child whose colour is the readout's background, as in the run's graph.
        pub(super) readout_ink: RefCell<Option<gtk::Widget>>,
        /// Its handler on the style manager, which outlives it.
        pub(super) accent_handler: RefCell<Option<glib::SignalHandlerId>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PinnedGraph {
        const NAME: &'static str = "StressPinnedGraph";
        type Type = super::PinnedGraph;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_css_name("graph");
            klass.set_accessible_role(gtk::AccessibleRole::Img);
        }
    }

    impl ObjectImpl for PinnedGraph {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().setup();
        }

        fn dispose(&self) {
            if let Some(ink) = self.readout_ink.take() {
                ink.unparent();
            }
            if let Some(handler) = self.accent_handler.take() {
                adw::StyleManager::default().disconnect(handler);
            }
        }
    }

    impl WidgetImpl for PinnedGraph {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            if orientation == gtk::Orientation::Horizontal {
                (240, 640, -1, -1)
            } else {
                let height = super::height(self.panels.borrow().len());
                (height, height, -1, -1)
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            self.obj().draw(snapshot);
        }
    }
}

glib::wrapper! {
    pub struct PinnedGraph(ObjectSubclass<imp::PinnedGraph>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for PinnedGraph {
    fn default() -> Self {
        glib::Object::new()
    }
}

/// The height of `panels` panels and the axis.
fn height(panels: usize) -> i32 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        reason = "a few panels of some tens of pixels"
    )]
    let height = (panels as f32 * (TITLE_ROW + PLOT + PANEL_GAP) + AXIS_ROW).ceil() as i32;
    height
}

/// A pixel position from a pointer's.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a pointer's position in a widget of a few thousand pixels"
)]
const fn pixel(value: f64) -> f32 {
    value as f32
}

/// A colour with `alpha` times its alpha.
fn faded(color: &gdk::RGBA, alpha: f32) -> gdk::RGBA {
    gdk::RGBA::new(
        color.red(),
        color.green(),
        color.blue(),
        color.alpha() * alpha,
    )
}

impl PinnedGraph {
    fn setup(&self) {
        self.update_property(&[gtk::accessible::Property::Label(&words::pinned_drawing())]);
        let motion = gtk::EventControllerMotion::new();
        motion.connect_motion(glib::clone!(
            #[weak(rename_to = graph)]
            self,
            move |_, x, y| graph.point(Some((x, y)))
        ));
        motion.connect_leave(glib::clone!(
            #[weak(rename_to = graph)]
            self,
            move |_| graph.point(None)
        ));
        self.add_controller(motion);
        let ink: gtk::Widget = gtk::Box::builder()
            .css_classes(["graph-readout"])
            .build()
            .upcast();
        ink.set_parent(self);
        ink.set_child_visible(false);
        self.imp().readout_ink.replace(Some(ink));
        // The accent colour can change while the graph is shown.
        let handler = adw::StyleManager::default().connect_accent_color_notify(glib::clone!(
            #[weak(rename_to = graph)]
            self,
            move |_| graph.queue_draw()
        ));
        self.imp().accent_handler.replace(Some(handler));
    }

    /// Draws `panels`, temperatures in `unit`.
    pub(crate) fn set_panels(&self, panels: Vec<PinnedPanel>, unit: TemperatureUnit) {
        let imp = self.imp();
        let resize = imp.panels.borrow().len() != panels.len();
        if *imp.panels.borrow() == panels && imp.unit.get() == unit {
            return;
        }
        imp.panels.replace(panels);
        imp.unit.set(unit);
        if resize {
            self.queue_resize();
        }
        self.queue_draw();
    }

    fn point(&self, pointer: Option<(f64, f64)>) {
        self.imp().pointer.set(pointer);
        self.queue_draw();
    }

    /// How many seconds before now `x` is.
    fn back_at(&self, x: f32) -> usize {
        let (left, right) = self.edges();
        let fraction = ((right - x) / (right - left).max(1.0)).clamp(0.0, 1.0);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a fraction of five minutes, in whole seconds"
        )]
        let back = (fraction * (SPAN - 1.0)).round() as usize;
        back
    }

    fn edges(&self) -> (f32, f32) {
        #[expect(
            clippy::cast_precision_loss,
            reason = "a width of a few thousand pixels"
        )]
        let width = self.width() as f32;
        (GUTTER, (width - RIGHT).max(GUTTER + 1.0))
    }

    /// A layout of `text`, bold for a panel's title, else small, as the run's graph sets them.
    fn layout(&self, text: &str, bold: bool) -> pango::Layout {
        let layout = self.create_pango_layout(Some(text));
        let attributes = pango::AttrList::new();
        if bold {
            attributes.insert(pango::AttrInt::new_weight(pango::Weight::Bold));
        } else {
            attributes.insert(pango::AttrFloat::new_scale(0.8));
        }
        layout.set_attributes(Some(&attributes));
        layout
    }

    fn text(snapshot: &gtk::Snapshot, layout: &pango::Layout, x: f32, y: f32, color: &gdk::RGBA) {
        snapshot.save();
        snapshot.translate(&graphene::Point::new(x, y));
        snapshot.append_layout(layout, color);
        snapshot.restore();
    }

    fn draw(&self, snapshot: &gtk::Snapshot) {
        let imp = self.imp();
        let panels = imp.panels.borrow();
        let ink = self.color();
        let dim = faded(&ink, 0.55);
        let grid = faded(&ink, 0.15);
        let accent = adw::StyleManager::default().accent_color_rgba();
        let (left, right) = self.edges();
        let width = right - left;
        let mut top = 0.0;
        for panel in panels.iter() {
            // The title, cut with "…" when too long.
            let title = self.layout(&panel.title, true);
            title.set_width(pango::units_from_double(f64::from(right)));
            title.set_ellipsize(pango::EllipsizeMode::End);
            Self::text(snapshot, &title, 0.0, top, &ink);
            let frame_top = top + TITLE_ROW;
            let frame_bottom = frame_top + PLOT;
            // The frame on its four sides, as the graph of a run draws it.
            snapshot.append_border(
                &gsk::RoundedRect::from_rect(
                    graphene::Rect::new(left, frame_top, width, PLOT + 1.0),
                    0.0,
                ),
                &[1.0; 4],
                &[grid; 4],
            );
            match (&panel.note, &panel.scale) {
                (Some(_), _) | (None, None) => {
                    let note = self.layout(note_or_empty(panel.note.as_deref()), false);
                    let (_, extent) = note.pixel_extents();
                    #[expect(clippy::cast_precision_loss, reason = "a text's width in pixels")]
                    let note_width = extent.width() as f32;
                    Self::text(
                        snapshot,
                        &note,
                        left + (width - note_width).max(0.0) / 2.0,
                        frame_top + PLOT / 2.0 - 8.0,
                        &dim,
                    );
                }
                (None, Some(scale)) => {
                    let high = self.layout(&scale.high_label, false);
                    Self::text(snapshot, &high, 0.0, frame_top, &dim);
                    let low = self.layout(&scale.low_label, false);
                    Self::text(snapshot, &low, 0.0, frame_bottom - 14.0, &dim);
                    Self::line(
                        snapshot,
                        panel,
                        scale,
                        (left, right, frame_top),
                        &accent,
                        imp.unit.get(),
                    );
                }
            }
            top = frame_bottom + PANEL_GAP;
        }
        // The time axis: a label a minute, "now" on the right.
        for minute in 0..=5_u64 {
            #[expect(clippy::cast_precision_loss, reason = "a minute from 0 to 5")]
            let x = right - (minute as f32 * 60.0) / SPAN * width;
            let label = self.layout(&words::axis_label(minute), false);
            let (_, extent) = label.pixel_extents();
            #[expect(clippy::cast_precision_loss, reason = "a text's width in pixels")]
            let label_width = extent.width() as f32;
            let x = (x - label_width / 2.0).clamp(left - label_width / 2.0, right - label_width);
            Self::text(snapshot, &label, x, top, &dim);
        }
        drop(panels);
        if let Some((x, _)) = imp.pointer.get() {
            self.draw_readout(snapshot, pixel(x), (&ink, &dim, &accent));
        }
    }

    /// A panel's line: segments between seconds that both have a value.
    fn line(
        snapshot: &gtk::Snapshot,
        panel: &PinnedPanel,
        scale: &model::AxisScale,
        (left, right, frame_top): (f32, f32, f32),
        color: &gdk::RGBA,
        unit: TemperatureUnit,
    ) {
        let count = panel.values.len();
        let span = (scale.high - scale.low).max(f64::EPSILON);
        let builder = gsk::PathBuilder::new();
        let mut drawing = false;
        for (index, value) in panel.values.iter().enumerate() {
            let Some(value) = value else {
                drawing = false;
                continue;
            };
            #[expect(clippy::cast_precision_loss, reason = "at most 300 seconds")]
            let back = (count - 1 - index) as f32;
            let x = right - back / SPAN * (right - left);
            let shown = model::shown_value(panel.kind, *value, unit);
            #[expect(clippy::cast_possible_truncation, reason = "a fraction of a panel")]
            let fraction = ((shown - scale.low) / span).clamp(0.0, 1.0) as f32;
            let y = frame_top + PLOT * (1.0 - fraction);
            if drawing {
                builder.line_to(x, y);
            } else {
                builder.move_to(x, y);
                drawing = true;
            }
        }
        let stroke = gsk::Stroke::new(1.5);
        snapshot.append_stroke(&builder.to_path(), &stroke, color);
    }

    /// The vertical line at `x` and the readout beside it.
    fn draw_readout(
        &self,
        snapshot: &gtk::Snapshot,
        x: f32,
        (ink, dim, accent): (&gdk::RGBA, &gdk::RGBA, &gdk::RGBA),
    ) {
        let imp = self.imp();
        let panels = imp.panels.borrow();
        if panels.is_empty() {
            return;
        }
        let (left, right) = self.edges();
        if x < left || x > right {
            return;
        }
        let back = self.back_at(x);
        #[expect(clippy::cast_precision_loss, reason = "at most 300 seconds")]
        let line_x = right - back as f32 / SPAN * (right - left);
        #[expect(
            clippy::cast_precision_loss,
            reason = "a height of a few hundred pixels"
        )]
        let bottom = self.height() as f32 - AXIS_ROW;
        snapshot.append_color(
            &faded(accent, 0.6),
            &graphene::Rect::new(line_x, 0.0, 1.0, bottom),
        );
        let (title, rows) = model::readout(&panels, back, imp.unit.get());
        // A missing value reads "No value", dimmed as a placeholder.
        let mut markup = glib::markup_escape_text(&title).to_string();
        for (name, value) in &rows {
            markup.push('\n');
            markup.push_str(&glib::markup_escape_text(name));
            markup.push_str("  ");
            if let Some(value) = value {
                markup.push_str(&glib::markup_escape_text(value));
            } else {
                markup.push_str("<span alpha=\"55%\">");
                markup.push_str(&glib::markup_escape_text(&words::readout_no_value()));
                markup.push_str("</span>");
            }
        }
        let layout = self.layout("", false);
        layout.set_markup(&markup);
        let (_, extent) = layout.pixel_extents();
        #[expect(clippy::cast_precision_loss, reason = "a text's size in pixels")]
        let (width, height) = (extent.width() as f32 + 12.0, extent.height() as f32 + 8.0);
        let box_x = if line_x + 8.0 + width <= right {
            line_x + 8.0
        } else {
            (line_x - 8.0 - width).max(0.0)
        };
        let background = imp
            .readout_ink
            .borrow()
            .as_ref()
            .map_or_else(|| faded(ink, 0.0), gtk::prelude::WidgetExt::color);
        let rect = graphene::Rect::new(box_x, 4.0, width, height);
        snapshot.append_color(&background, &rect);
        snapshot.append_border(
            &gsk::RoundedRect::from_rect(rect, 0.0),
            &[1.0; 4],
            &[
                faded(dim, 0.6),
                faded(dim, 0.6),
                faded(dim, 0.6),
                faded(dim, 0.6),
            ],
        );
        Self::text(snapshot, &layout, box_x + 6.0, 8.0, ink);
    }
}

/// The note of a panel without a scale.
fn note_or_empty(note: Option<&str>) -> &str {
    note.unwrap_or_default()
}
