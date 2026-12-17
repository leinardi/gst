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
//! panel per pinned sensor on one time axis over the range chosen, each with its title, its line
//! and the top and bottom of its range, or the note that stands for the line; the time before Cautes
//! was open hatched across the panels; pointing at it shows a vertical line and the readout of
//! that moment. The drawing is one image to assistive technology, with its label.

use gtk::{gdk, glib, graphene, gsk, pango, prelude::*, subclass::prelude::*};

use crate::{
    sensors_view_model::{self as model, PinnedPanel, PinnedTime, ReadoutValue},
    words::{format::TemperatureUnit, sensors as words},
};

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

    use super::{PinnedPanel, PinnedTime, TemperatureUnit};

    #[derive(Debug, Default)]
    pub struct PinnedGraph {
        /// The panels drawn.
        pub(super) panels: RefCell<Vec<PinnedPanel>>,
        /// The range and how much of it is recorded.
        pub(super) time: Cell<PinnedTime>,
        /// A narrow window: fewer labels on the time axis.
        pub(super) narrow: Cell<bool>,
        /// The accessible label set last.
        pub(super) label: RefCell<String>,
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

    /// Draws `panels` over `time`, temperatures in `unit`; `label` is the drawing's accessible
    /// label.
    pub(crate) fn set_panels(
        &self,
        panels: Vec<PinnedPanel>,
        time: PinnedTime,
        unit: TemperatureUnit,
        label: &str,
    ) {
        let imp = self.imp();
        if *imp.label.borrow() != label {
            self.update_property(&[gtk::accessible::Property::Label(label)]);
            imp.label.replace(label.to_owned());
        }
        let resize = imp.panels.borrow().len() != panels.len();
        if *imp.panels.borrow() == panels && imp.unit.get() == unit && imp.time.get() == time {
            return;
        }
        imp.panels.replace(panels);
        imp.unit.set(unit);
        imp.time.set(time);
        if resize {
            self.queue_resize();
        }
        self.queue_draw();
    }

    /// Fewer labels on the time axis in a narrow window.
    pub(crate) fn set_narrow(&self, narrow: bool) {
        if self.imp().narrow.replace(narrow) != narrow {
            self.queue_draw();
        }
    }

    fn point(&self, pointer: Option<(f64, f64)>) {
        self.imp().pointer.set(pointer);
        self.queue_draw();
    }

    /// The seconds the time axis covers and the seconds a point stands for.
    fn seconds(&self) -> (f32, f32) {
        let range = self.imp().time.get().range;
        #[expect(clippy::cast_precision_loss, reason = "at most an hour in seconds")]
        let seconds = (
            range.span().as_secs() as f32,
            range.step().as_secs().max(1) as f32,
        );
        seconds
    }

    /// How many points before now `x` is.
    fn points_at(&self, x: f32) -> usize {
        let (left, right) = self.edges();
        let (span, step) = self.seconds();
        let fraction = ((right - x) / (right - left).max(1.0)).clamp(0.0, 1.0);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a fraction of at most 360 points"
        )]
        let points = (fraction * (span / step - 1.0)).round() as usize;
        points
    }

    /// The position of the time `back` seconds before now.
    fn x_of(&self, back: f32) -> f32 {
        let (left, right) = self.edges();
        let (span, _) = self.seconds();
        right - back / span * (right - left)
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
        let time = imp.time.get();
        // The time before Cautes was open, from the left edge to where the recording starts.
        #[expect(clippy::cast_precision_loss, reason = "at most an hour in seconds")]
        let gap_end = (!time.missing().is_zero())
            .then(|| self.x_of(time.recorded.as_secs() as f32).max(left));
        let mut top = 0.0;
        for (index, panel) in panels.iter().enumerate() {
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
            if let Some(gap_end) = gap_end {
                Self::hatch(
                    snapshot,
                    &graphene::Rect::new(left, frame_top, gap_end - left, PLOT),
                    &faded(&dim, 0.28),
                );
                self.draw_gap(snapshot, gap_end, frame_top, index == 0, &dim);
            }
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
                    self.line(snapshot, panel, scale, frame_top, &accent, imp.unit.get());
                }
            }
            top = frame_bottom + PANEL_GAP;
        }
        // The time axis: a label a step, "now" on the right.
        let step = time.range.tick_minutes(imp.narrow.get());
        let minutes = time.range.span().as_secs() / 60;
        for minute in (0..=minutes).step_by(usize::try_from(step).unwrap_or(1)) {
            #[expect(clippy::cast_precision_loss, reason = "at most 60 minutes")]
            let x = self.x_of(minute as f32 * 60.0);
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

    /// Hatches `rect`: the time before Cautes was open.
    fn hatch(snapshot: &gtk::Snapshot, rect: &graphene::Rect, color: &gdk::RGBA) {
        if rect.width() <= 0.0 {
            return;
        }
        snapshot.push_clip(rect);
        let builder = gsk::PathBuilder::new();
        let mut x = rect.x() - rect.height();
        while x < rect.x() + rect.width() {
            builder.move_to(x, rect.y() + rect.height());
            builder.line_to(x + rect.height(), rect.y());
            x += 7.0;
        }
        snapshot.append_stroke(&builder.to_path(), &gsk::Stroke::new(1.2), color);
        snapshot.pop();
    }

    /// The dashed edge where the recording starts on the panel whose frame starts at
    /// `frame_top`, and on the first panel the label of the time before it, where it fits.
    fn draw_gap(
        &self,
        snapshot: &gtk::Snapshot,
        gap_end: f32,
        frame_top: f32,
        first: bool,
        dim: &gdk::RGBA,
    ) {
        let (left, _) = self.edges();
        let builder = gsk::PathBuilder::new();
        builder.move_to(gap_end, frame_top);
        builder.line_to(gap_end, frame_top + PLOT);
        let stroke = gsk::Stroke::new(1.0);
        stroke.set_dash(&[3.0, 3.0]);
        snapshot.append_stroke(&builder.to_path(), &stroke, &faded(dim, 0.6));
        let width = gap_end - left;
        if !first || width <= 90.0 {
            return;
        }
        let label = self.layout(&words::not_recorded_label(), false);
        label.set_width(pango::units_from_double(f64::from(width - 12.0)));
        label.set_wrap(pango::WrapMode::WordChar);
        label.set_alignment(pango::Alignment::Center);
        let (_, extent) = label.pixel_extents();
        #[expect(clippy::cast_precision_loss, reason = "a text's size in pixels")]
        let (text_width, text_height) = (extent.width() as f32, extent.height() as f32);
        let x = left + 6.0;
        let y = frame_top + (PLOT - text_height) / 2.0;
        let background = self
            .imp()
            .readout_ink
            .borrow()
            .as_ref()
            .map(gtk::prelude::WidgetExt::color);
        if let Some(background) = background {
            snapshot.append_color(
                &background,
                &graphene::Rect::new(
                    left + (width - text_width) / 2.0 - 4.0,
                    y - 2.0,
                    text_width + 8.0,
                    text_height + 4.0,
                ),
            );
        }
        Self::text(snapshot, &label, x, y, dim);
    }

    /// A panel's line: segments between points that both have a value, through their average.
    fn line(
        &self,
        snapshot: &gtk::Snapshot,
        panel: &PinnedPanel,
        scale: &model::AxisScale,
        frame_top: f32,
        color: &gdk::RGBA,
        unit: TemperatureUnit,
    ) {
        let count = panel.values.len();
        let (_, step) = self.seconds();
        let span = (scale.high - scale.low).max(f64::EPSILON);
        let builder = gsk::PathBuilder::new();
        let mut drawing = false;
        for (index, value) in panel.values.iter().enumerate() {
            let Some(value) = value else {
                drawing = false;
                continue;
            };
            #[expect(clippy::cast_precision_loss, reason = "at most 360 points")]
            let back = (count - 1 - index) as f32 * step;
            let x = self.x_of(back);
            let shown = model::shown_value(panel.kind, value.average, unit);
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
        let points = self.points_at(x);
        let (_, step) = self.seconds();
        #[expect(clippy::cast_precision_loss, reason = "at most 360 points")]
        let line_x = self.x_of(points as f32 * step);
        #[expect(
            clippy::cast_precision_loss,
            reason = "a height of a few hundred pixels"
        )]
        let bottom = self.height() as f32 - AXIS_ROW;
        snapshot.append_color(
            &faded(accent, 0.6),
            &graphene::Rect::new(line_x, 0.0, 1.0, bottom),
        );
        let readout = model::readout(&panels, imp.time.get(), points, imp.unit.get());
        // A missing value reads "No value", time Cautes was not open "Not recorded", both dimmed as
        // placeholders.
        let mut markup = glib::markup_escape_text(&readout.title).to_string();
        for (name, value) in &readout.rows {
            markup.push('\n');
            markup.push_str(&glib::markup_escape_text(name));
            markup.push_str("  ");
            let placeholder = match value {
                ReadoutValue::Value(value) => {
                    markup.push_str(&glib::markup_escape_text(value));
                    continue;
                }
                ReadoutValue::NoValue => words::readout_no_value(),
                ReadoutValue::NotRecorded => words::readout_not_recorded(),
            };
            markup.push_str("<span alpha=\"55%\">");
            markup.push_str(&glib::markup_escape_text(&placeholder));
            markup.push_str("</span>");
        }
        if let Some(note) = &readout.note {
            markup.push_str("\n<span alpha=\"70%\">");
            markup.push_str(&glib::markup_escape_text(note));
            markup.push_str("</span>");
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
