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
//! `StressGraph`: the graph over time (ui.md 2012 to 2064), one drawn widget that takes a value:
//! its panels on one time axis, each line reduced to the pixel columns shown, the limit line, the
//! phases, the marks, the time axis, the overview strip and the readout under the pointer. It keeps
//! the view (the range and where it is) and draws again only when its input, its view, the
//! pointer, its size or its style change. The drawing is one image to assistive technology, with
//! its label; the readout is part of it.

use std::time::Duration;

use gtk::{gdk, glib, graphene, gsk, pango, prelude::*, subclass::prelude::*};

use crate::{
    run_view_model::graph::{self as model, GraphInput, MarkKind, Panel, Stroke, View},
    words::run::graph as words,
};

/// The colours the graph takes from its style, each from a hidden child with this class.
const INKS: [&str; 5] = [
    "graph-accent",
    "graph-second",
    "graph-error",
    "graph-warning",
    "graph-readout",
];

/// The width of the scale labels on the left.
const GUTTER: f32 = 44.0;
/// The margin on the right, for the limit line's label to end in.
const RIGHT: f32 = 6.0;
/// The row of the marks' dots.
const MARK_ROW: f32 = 12.0;
/// The row of the phases' labels.
const BAND_ROW: f32 = 16.0;
/// A panel's title row.
const TITLE_ROW: f32 = 20.0;
/// The gap below a panel.
const PANEL_GAP: f32 = 10.0;
/// The time axis.
const AXIS_ROW: f32 = 18.0;
/// The overview strip, with its gap below.
const STRIP: f32 = 30.0;
/// The gap below the strip.
const STRIP_GAP: f32 = 12.0;
/// The panels' heights, temperature, clock and power: wide, then narrow (ui.md 1594).
const HEIGHTS: [[f32; 3]; 2] = [[140.0, 100.0, 80.0], [100.0, 72.0, 64.0]];
/// The least height of a panel that holds a note in place of lines, "This machine has no
/// temperature sensor": room for two lines of text, not for a scale; a note that wraps further
/// makes it higher.
const NOTE_HEIGHT: f32 = 44.0;
/// The narrowest band whose label is laid out.
const BAND_LABEL: f32 = 18.0;
/// How near a mark the pointer brings its tooltip.
const MARK_REACH: f64 = 5.0;

/// Where the parts of the graph are, for a width.
#[derive(Clone, Debug, Default)]
struct Geometry {
    /// The plot's left and right edges.
    left: f32,
    right: f32,
    /// The strip's top, when drawn.
    strip: Option<f32>,
    /// The centre of the marks' row.
    marks: f32,
    /// The top of the phases' labels.
    bands: f32,
    /// Each panel's title top, frame top and frame bottom.
    panels: Vec<(f32, f32, f32)>,
    /// The time axis's top.
    axis: f32,
    /// The whole height.
    height: f32,
}

impl Geometry {
    /// The time at `x`, in the window `from` to `to`.
    fn time_at(&self, x: f32, from: Duration, to: Duration) -> Duration {
        let fraction = ((x - self.left) / (self.right - self.left).max(1.0)).clamp(0.0, 1.0);
        from + to.saturating_sub(from).mul_f32(fraction)
    }

    /// The x of `at`, in the window `from` to `to`.
    fn x_of(&self, at: Duration, from: Duration, to: Duration) -> f32 {
        let span = to.saturating_sub(from).as_secs_f32().max(0.001);
        let into = at.saturating_sub(from).as_secs_f32();
        self.left + (into / span).min(1.0) * (self.right - self.left)
    }

    /// The panels' top and bottom.
    fn plot_rows(&self) -> (f32, f32) {
        let bottom = self.panels.last().map_or(self.bands, |panel| panel.2);
        (self.bands, bottom)
    }
}

mod imp {
    use std::{
        cell::{Cell, RefCell},
        sync::LazyLock,
    };

    use glib::subclass::Signal;
    use gtk::{glib, prelude::*, subclass::prelude::*};

    use super::{GraphInput, View};

    #[derive(Debug, Default)]
    pub struct Graph {
        /// What it draws.
        pub(super) input: RefCell<Option<GraphInput>>,
        /// The view.
        pub(super) view: Cell<View>,
        /// Whether the window is narrow: lower panels.
        pub(super) narrow: Cell<bool>,
        /// The pointer over the panels, for the readout.
        pub(super) pointer: Cell<Option<(f64, f64)>>,
        /// The hidden children whose colours it draws with.
        pub(super) inks: RefCell<Vec<gtk::Widget>>,
        /// Its handlers on the style manager, which outlives it.
        pub(super) style_handlers: RefCell<Vec<glib::SignalHandlerId>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Graph {
        const NAME: &'static str = "StressGraph";
        type Type = super::Graph;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_css_name("graph");
            klass.set_accessible_role(gtk::AccessibleRole::Img);
        }
    }

    impl ObjectImpl for Graph {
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

        fn signals() -> &'static [Signal] {
            static SIGNALS: LazyLock<Vec<Signal>> =
                LazyLock::new(|| vec![Signal::builder("view-changed").build()]);
            SIGNALS.as_ref()
        }
    }

    impl WidgetImpl for Graph {
        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            if orientation == gtk::Orientation::Horizontal {
                (240, 640, -1, -1)
            } else {
                let width = if for_size > 0 { for_size } else { 640 };
                let height = self.obj().geometry(width).height;
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "a height of a few hundred pixels"
                )]
                let height = height.ceil() as i32;
                (height, height, -1, -1)
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            self.obj().draw(snapshot);
        }
    }
}

glib::wrapper! {
    pub struct Graph(ObjectSubclass<imp::Graph>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for Graph {
    fn default() -> Self {
        glib::Object::new()
    }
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

/// A pixel position from a pointer's.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a pointer's position in a widget of a few thousand pixels"
)]
const fn pixel(value: f64) -> f32 {
    value as f32
}

/// The colours of one drawing.
struct Inks {
    text: gdk::RGBA,
    accent: gdk::RGBA,
    second: gdk::RGBA,
    error: gdk::RGBA,
    warning: gdk::RGBA,
    readout: gdk::RGBA,
}

/// How a text is set.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Type {
    /// A panel's title: bold.
    Title,
    /// A small label.
    Small,
    /// The readout's text.
    Body,
}

impl Graph {
    /// The inks, the accessible label and the pointer's controllers.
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
        self.update_property(&[gtk::accessible::Property::Label(&words::drawing())]);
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
        let click = gtk::GestureClick::new();
        click.connect_pressed(glib::clone!(
            #[weak(rename_to = graph)]
            self,
            move |_, _, x, y| graph.click(x, y)
        ));
        self.add_controller(click);
        // The accent colour, dark style and high contrast change colours its own style does not.
        let style = adw::StyleManager::default();
        let handlers = ["accent-color", "dark", "high-contrast"]
            .into_iter()
            .map(|property| {
                style.connect_notify_local(
                    Some(property),
                    glib::clone!(
                        #[weak(rename_to = graph)]
                        self,
                        move |_, _| graph.queue_draw()
                    ),
                )
            })
            .collect();
        self.imp().style_handlers.replace(handlers);
        self.set_has_tooltip(true);
        self.connect_query_tooltip(|graph, x, y, _, tooltip| graph.tooltip(x, y, tooltip));
    }

    /// Draws `input`; none draws nothing. The same input again draws nothing again; a new run's
    /// resets the view.
    pub(crate) fn set_input(&self, input: Option<GraphInput>) {
        let imp = self.imp();
        let (key, frame) = {
            let shown = imp.input.borrow();
            (
                shown.as_ref().map(GraphInput::key),
                shown
                    .as_ref()
                    .map(|shown| std::sync::Arc::as_ptr(&shown.frame)),
            )
        };
        if key == input.as_ref().map(GraphInput::key) {
            return;
        }
        let new_run = input
            .as_ref()
            .is_some_and(|input| frame != Some(std::sync::Arc::as_ptr(&input.frame)));
        imp.input.replace(input);
        if new_run {
            imp.view.set(View::default());
            self.view_changed();
        }
        self.queue_draw();
    }

    /// What it draws.
    pub(crate) fn input(&self) -> std::cell::Ref<'_, Option<GraphInput>> {
        self.imp().input.borrow()
    }

    /// The view.
    pub(crate) fn view(&self) -> View {
        self.imp().view.get()
    }

    /// Sets the view.
    pub(crate) fn set_view(&self, view: View) {
        if self.imp().view.replace(view) != view {
            self.view_changed();
        }
    }

    /// Clicks the strip at `fraction` of its width, for the checks.
    #[cfg(test)]
    pub(crate) fn click_strip(&self, fraction: f64) {
        let geometry = self.geometry(self.width());
        let Some(top) = geometry.strip else {
            return;
        };
        let x = f64::from(geometry.left) + fraction * f64::from(geometry.right - geometry.left);
        self.click(x, f64::from(top + STRIP / 2.0));
    }

    /// Points at `fraction` of the plot's width, over the first panel, for the checks; none leaves.
    #[cfg(test)]
    pub(crate) fn point_at(&self, fraction: Option<f64>) {
        let geometry = self.geometry(self.width());
        let point = fraction.map(|fraction| {
            let x = f64::from(geometry.left) + fraction * f64::from(geometry.right - geometry.left);
            let y = geometry
                .panels
                .first()
                .map_or(0.0, |panel| f64::from(panel.1) + 10.0);
            (x, y)
        });
        self.point(point);
    }

    /// Whether the readout is drawn, for the checks.
    #[cfg(test)]
    pub(crate) fn reads_out(&self) -> bool {
        self.imp().pointer.get().is_some()
    }

    /// Lower panels in a narrow window.
    pub(crate) fn set_narrow(&self, narrow: bool) {
        if self.imp().narrow.replace(narrow) != narrow {
            self.queue_resize();
        }
    }

    /// Calls `callback` when the view changes.
    pub(crate) fn connect_view_changed<F: Fn(&Self) + 'static>(
        &self,
        callback: F,
    ) -> glib::SignalHandlerId {
        self.connect_closure(
            "view-changed",
            false,
            glib::closure_local!(move |graph: &Self| callback(graph)),
        )
    }

    /// The view changed: the strip may come or go.
    fn view_changed(&self) {
        self.queue_resize();
        self.queue_draw();
        self.emit_by_name::<()>("view-changed", &[]);
    }

    /// The length of the run and the window shown.
    fn window(&self) -> Option<(Duration, Duration, Duration)> {
        let input = self.imp().input.borrow();
        let length = input.as_ref()?.length;
        let (from, to) = self.view().window(length);
        Some((length, from, to))
    }

    /// Where the parts are, at `width`.
    fn geometry(&self, width: i32) -> Geometry {
        let imp = self.imp();
        let input = imp.input.borrow();
        #[expect(
            clippy::cast_precision_loss,
            reason = "a width of a few thousand pixels"
        )]
        let width = width as f32;
        let mut geometry = Geometry {
            left: GUTTER,
            right: (width - RIGHT).max(GUTTER + 1.0),
            ..Geometry::default()
        };
        let mut y = 0.0;
        let strip = input
            .as_ref()
            .is_some_and(|input| model::strip(&input.frame, self.view()));
        if strip {
            geometry.strip = Some(y);
            y += STRIP + STRIP_GAP;
        }
        geometry.marks = y + MARK_ROW / 2.0;
        y += MARK_ROW;
        geometry.bands = y;
        y += BAND_ROW;
        let heights = HEIGHTS[usize::from(imp.narrow.get())];
        let notes: Vec<Option<String>> = input.as_ref().map_or_else(Vec::new, |input| {
            input
                .frame
                .panels
                .iter()
                .map(|panel| panel.note.clone())
                .collect()
        });
        // A note wraps as `draw_panel` lays it out, so its panel grows with a longer translation
        // or a narrow window.
        let note_width = geometry.right - geometry.left - 12.0;
        for (index, note) in notes.into_iter().enumerate() {
            let height = note.map_or_else(
                || heights.get(index).copied().unwrap_or(heights[2]),
                |note| {
                    let (_, text) = Self::size(&self.text(&note, Type::Body, Some(note_width)));
                    NOTE_HEIGHT.max(text + 16.0)
                },
            );
            let title = y;
            y += TITLE_ROW;
            geometry.panels.push((title, y, y + height));
            y += height + PANEL_GAP;
        }
        geometry.axis = y;
        geometry.height = y + AXIS_ROW;
        geometry
    }

    /// The pointer moved to `point`, or left.
    fn point(&self, point: Option<(f64, f64)>) {
        let point = point.filter(|(x, y)| {
            let geometry = self.geometry(self.width());
            let (top, bottom) = geometry.plot_rows();
            (f64::from(geometry.left)..=f64::from(geometry.right)).contains(x)
                && (f64::from(top)..=f64::from(bottom)).contains(y)
        });
        if self.imp().pointer.replace(point) != point {
            self.queue_draw();
        }
    }

    /// A click on the strip centres the view on that moment.
    fn click(&self, x: f64, y: f64) {
        let geometry = self.geometry(self.width());
        let Some(top) = geometry.strip else {
            return;
        };
        if !(f64::from(top)..=f64::from(top + STRIP)).contains(&y) {
            return;
        }
        let Some((length, _, _)) = self.window() else {
            return;
        };
        let at = geometry.time_at(pixel(x), Duration::ZERO, length);
        self.set_view(self.view().centred(at, length));
    }

    /// The tooltip of the mark at `x`, `y`.
    fn tooltip(&self, x: i32, y: i32, tooltip: &gtk::Tooltip) -> bool {
        let geometry = self.geometry(self.width());
        if (f64::from(y) - f64::from(geometry.marks)).abs() > MARK_REACH + 2.0 {
            return false;
        }
        let Some((_, from, to)) = self.window() else {
            return false;
        };
        let input = self.imp().input.borrow();
        let Some(input) = input.as_ref() else {
            return false;
        };
        let mark = input
            .marks
            .iter()
            .filter(|mark| (from..=to).contains(&mark.at))
            .find(|mark| {
                (f64::from(geometry.x_of(mark.at, from, to)) - f64::from(x)).abs() <= MARK_REACH
            });
        mark.is_some_and(|mark| {
            tooltip.set_text(Some(&mark.tooltip));
            true
        })
    }

    /// The colours of the style.
    fn inks(&self) -> Inks {
        let inks = self.imp().inks.borrow();
        let color = |index: usize| {
            inks.get(index)
                .map_or_else(|| self.color(), WidgetExt::color)
        };
        Inks {
            text: self.color(),
            accent: color(0),
            second: color(1),
            error: color(2),
            warning: color(3),
            readout: color(4),
        }
    }

    /// A text laid out as `kind`, cut to `width` with "…" when given.
    fn text(&self, text: &str, kind: Type, width: Option<f32>) -> pango::Layout {
        let layout = self.create_pango_layout(Some(text));
        let attributes = pango::AttrList::new();
        match kind {
            Type::Title => attributes.insert(pango::AttrInt::new_weight(pango::Weight::Bold)),
            Type::Small => attributes.insert(pango::AttrFloat::new_scale(0.8)),
            Type::Body => attributes.insert(pango::AttrFloat::new_scale(0.9)),
        }
        layout.set_attributes(Some(&attributes));
        if let Some(width) = width {
            layout.set_width(pango::units_from_double(f64::from(width)));
            layout.set_ellipsize(pango::EllipsizeMode::End);
        }
        layout
    }

    /// Draws `layout` at `x`, `y`.
    fn put(snapshot: &gtk::Snapshot, layout: &pango::Layout, x: f32, y: f32, color: &gdk::RGBA) {
        snapshot.save();
        snapshot.translate(&graphene::Point::new(x, y));
        snapshot.append_layout(layout, color);
        snapshot.restore();
    }

    /// A layout's size in pixels.
    fn size(layout: &pango::Layout) -> (f32, f32) {
        let (width, height) = layout.pixel_size();
        #[expect(
            clippy::cast_precision_loss,
            reason = "a text's size of a few hundred pixels"
        )]
        (width as f32, height as f32)
    }

    /// A line from `from` to `to`.
    fn line(
        snapshot: &gtk::Snapshot,
        from: (f32, f32),
        to: (f32, f32),
        stroke: &gsk::Stroke,
        color: &gdk::RGBA,
    ) {
        let builder = gsk::PathBuilder::new();
        builder.move_to(from.0, from.1);
        builder.line_to(to.0, to.1);
        snapshot.append_stroke(&builder.to_path(), stroke, color);
    }

    /// Draws the whole graph.
    fn draw(&self, snapshot: &gtk::Snapshot) {
        let Some((length, from, to)) = self.window() else {
            return;
        };
        let geometry = self.geometry(self.width());
        let inks = self.inks();
        let input = self.imp().input.borrow();
        let Some(input) = input.as_ref() else {
            return;
        };
        if let Some(top) = geometry.strip {
            self.draw_strip(snapshot, input, &geometry, top, (length, from, to), &inks);
        }
        self.draw_bands(snapshot, input, &geometry, (from, to), &inks);
        for (panel, rows) in input.frame.panels.iter().zip(&geometry.panels) {
            self.draw_panel(snapshot, input, panel, &geometry, *rows, (from, to), &inks);
        }
        Self::draw_marks(snapshot, input, &geometry, (from, to), &inks);
        self.draw_axis(snapshot, &geometry, (length, from, to), &inks);
        if let Some(pointer) = self.imp().pointer.get() {
            self.draw_readout(snapshot, input, &geometry, pointer, (from, to), &inks);
        }
    }

    /// The overview strip: the package temperature of the whole run and the time shown.
    fn draw_strip(
        &self,
        snapshot: &gtk::Snapshot,
        input: &GraphInput,
        geometry: &Geometry,
        top: f32,
        (length, from, to): (Duration, Duration, Duration),
        inks: &Inks,
    ) {
        let label = self.text(&words::strip(), Type::Small, Some(GUTTER - 6.0));
        let (_, height) = Self::size(&label);
        Self::put(
            snapshot,
            &label,
            0.0,
            top + (STRIP - height) / 2.0,
            &faded(&inks.text, 0.6),
        );
        let frame = graphene::Rect::new(geometry.left, top, geometry.right - geometry.left, STRIP);
        snapshot.append_color(&faded(&inks.text, 0.04), &frame);
        if let Some(series) = input
            .frame
            .package
            .as_ref()
            .and_then(|line| input.lines.get(line))
        {
            let columns = Self::columns(geometry);
            let reduced = model::reduce(series, Duration::ZERO, length, columns);
            let values = reduced.iter().flatten();
            let low = values.clone().map(|column| column.0).min();
            let high = values.map(|column| column.1).max();
            if let (Some(low), Some(high)) = (low, high) {
                let (line, envelope) = Self::paths(
                    &reduced,
                    geometry.left,
                    (top + 3.0, top + STRIP - 3.0),
                    (low, high.max(low + 1)),
                    model::join_within(length, columns),
                );
                if let Some(envelope) = envelope {
                    snapshot.append_fill(
                        &envelope,
                        gsk::FillRule::Winding,
                        &faded(&inks.accent, 0.3),
                    );
                }
                snapshot.append_stroke(&line, &gsk::Stroke::new(1.0), &faded(&inks.accent, 0.8));
            }
        }
        let start = geometry.x_of(from, Duration::ZERO, length);
        let end = geometry.x_of(to, Duration::ZERO, length);
        let window = graphene::Rect::new(start, top, (end - start).max(2.0), STRIP);
        snapshot.append_color(&faded(&inks.accent, 0.18), &window);
        snapshot.append_border(
            &gsk::RoundedRect::from_rect(window, 0.0),
            &[1.0; 4],
            &[inks.accent; 4],
        );
    }

    /// The number of pixel columns of the plot.
    fn columns(geometry: &Geometry) -> usize {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a plot of a few thousand pixels"
        )]
        let columns = (geometry.right - geometry.left).max(1.0) as usize;
        columns
    }

    /// The paths of `reduced` from `left`, between the rows `top` and `bottom` for the values
    /// `low` to `high`, joined across gaps of at most `join` columns: the line, through the middle
    /// of each column's lowest and highest value, and the envelope, the area between them, where a
    /// column holds more than one value. A filled envelope costs less than a line drawn up and
    /// down each column.
    fn paths(
        reduced: &[model::Column],
        left: f32,
        (top, bottom): (f32, f32),
        (low, high): (i64, i64),
        join: usize,
    ) -> (gsk::Path, Option<gsk::Path>) {
        #[expect(
            clippy::cast_precision_loss,
            reason = "sensor values of a few million, far within a f32's range for a pixel"
        )]
        let y = |value: i64| {
            let fraction = (value - low) as f32 / (high - low).max(1) as f32;
            bottom - fraction.clamp(0.0, 1.0) * (bottom - top)
        };
        // The runs of joined columns: each column's x, the y of its lowest and of its highest value.
        let mut runs: Vec<Vec<(f32, f32, f32)>> = Vec::new();
        let mut last: Option<usize> = None;
        for (index, column) in reduced.iter().enumerate() {
            let Some((min, max)) = column else {
                continue;
            };
            #[expect(
                clippy::cast_precision_loss,
                reason = "a column of a plot of a few thousand pixels"
            )]
            let x = left + index as f32 + 0.5;
            let point = (x, y(*min), y(*max));
            match runs.last_mut() {
                Some(run) if last.is_some_and(|last| index - last <= join) => run.push(point),
                Some(_) | None => runs.push(vec![point]),
            }
            last = Some(index);
        }
        let line = gsk::PathBuilder::new();
        let envelope = gsk::PathBuilder::new();
        let mut spread = false;
        for run in &runs {
            for (index, (x, min, max)) in run.iter().enumerate() {
                let middle = (min + max) / 2.0;
                if index == 0 {
                    line.move_to(*x, middle);
                } else {
                    line.line_to(*x, middle);
                }
            }
            if run.iter().any(|(_, min, max)| (min - max).abs() >= 1.0) {
                spread = true;
                for (index, (x, _, max)) in run.iter().enumerate() {
                    if index == 0 {
                        envelope.move_to(*x - 0.5, *max);
                    } else {
                        envelope.line_to(*x, *max);
                    }
                }
                for (x, min, _) in run.iter().rev() {
                    envelope.line_to(*x, *min);
                }
                envelope.close();
            }
        }
        (line.to_path(), spread.then(|| envelope.to_path()))
    }

    /// The phases: alternating bands across the panels, labelled at the top where the label fits.
    /// Only the bands in the time shown are looked at; one narrower than a pixel is not shaded, and
    /// a label is made only for a band wide enough to hold one.
    fn draw_bands(
        &self,
        snapshot: &gtk::Snapshot,
        input: &GraphInput,
        geometry: &Geometry,
        (from, to): (Duration, Duration),
        inks: &Inks,
    ) {
        let (top, bottom) = geometry.plot_rows();
        let end_of = |band: &model::Band| band.end.unwrap_or(input.length).max(band.start);
        let first = input.bands.partition_point(|band| end_of(band) < from);
        for (index, band) in input.bands.iter().enumerate().skip(first) {
            if band.start > to {
                break;
            }
            let left = geometry.x_of(band.start.max(from), from, to);
            let right = geometry.x_of(end_of(band).min(to), from, to);
            let width = right - left;
            if width < 1.0 {
                continue;
            }
            if index % 2 == 1 {
                snapshot.append_color(
                    &faded(&inks.text, 0.05),
                    &graphene::Rect::new(left, top, width, bottom - top),
                );
            }
            if width < BAND_LABEL {
                continue;
            }
            let label = model::band_label(band.label, &input.titles);
            let layout = self.text(&label, Type::Small, None);
            if Self::size(&layout).0 + 6.0 <= width {
                Self::put(snapshot, &layout, left + 3.0, top, &faded(&inks.text, 0.6));
            }
        }
    }

    /// A panel: its title, frame, scale, lines or note, and the limit line.
    #[expect(
        clippy::too_many_arguments,
        reason = "the parts of one drawing, passed down rather than kept in a struct for each call"
    )]
    fn draw_panel(
        &self,
        snapshot: &gtk::Snapshot,
        input: &GraphInput,
        panel: &Panel,
        geometry: &Geometry,
        (title_top, top, bottom): (f32, f32, f32),
        (from, to): (Duration, Duration),
        inks: &Inks,
    ) {
        let width = geometry.right - geometry.left;
        let title = self.text(&panel.title, Type::Title, Some(geometry.right));
        Self::put(snapshot, &title, 0.0, title_top, &inks.text);
        let frame = graphene::Rect::new(geometry.left, top, width, bottom - top);
        snapshot.append_border(
            &gsk::RoundedRect::from_rect(frame, 0.0),
            &[1.0; 4],
            &[faded(&inks.text, 0.15); 4],
        );
        let note = |text: &str| {
            let layout = self.text(text, Type::Body, Some(width - 12.0));
            let (_, height) = Self::size(&layout);
            Self::put(
                snapshot,
                &layout,
                geometry.left + 8.0,
                top + (bottom - top - height) / 2.0,
                &faded(&inks.text, 0.6),
            );
        };
        if let Some(text) = &panel.note {
            note(text);
            return;
        }
        let columns = Self::columns(geometry);
        let reduced: Vec<(Stroke, Vec<model::Column>)> = panel
            .lines
            .iter()
            .map(|line| {
                let reduced = input.lines.get(&line.line).map_or_else(
                    || vec![None; columns],
                    |series| model::reduce(series, from, to, columns),
                );
                (line.stroke, reduced)
            })
            .collect();
        let values = reduced
            .iter()
            .flat_map(|(_, reduced)| reduced.iter().flatten());
        let (Some(lowest), Some(highest)) = (
            values.clone().map(|column| column.0).min(),
            values.map(|column| column.1).max(),
        ) else {
            // A pinned sensor without a value says so; any other panel, that the time shown has
            // none.
            let silent = panel.pinned
                && panel
                    .lines
                    .iter()
                    .all(|line| input.silent.contains(&line.line));
            note(&if silent {
                words::no_sensor_value()
            } else {
                words::no_value_in_time()
            });
            return;
        };
        let limit = panel.limited.then_some(input.frame.limit).flatten();
        let scale = model::scale(
            panel.quantity,
            lowest,
            highest,
            limit.map(|limit| limit.millidegrees),
            input.unit,
        );
        self.draw_scale(snapshot, &scale, (top, bottom), inks);
        snapshot.push_clip(&frame);
        let join = model::join_within(to.saturating_sub(from), columns);
        for (stroke, reduced) in &reduced {
            let (path, envelope) = Self::paths(
                reduced,
                geometry.left,
                (top + 1.0, bottom - 1.0),
                (scale.low, scale.high),
                join,
            );
            let (line, color) = match stroke {
                Stroke::First => (gsk::Stroke::new(1.5), inks.accent),
                Stroke::Second => (gsk::Stroke::new(1.5), inks.second),
                Stroke::Dashed => {
                    let line = gsk::Stroke::new(1.2);
                    line.set_dash(&[4.0, 3.0]);
                    (line, inks.accent)
                }
            };
            if let Some(envelope) = envelope {
                snapshot.append_fill(&envelope, gsk::FillRule::Winding, &faded(&color, 0.35));
            }
            snapshot.append_stroke(&path, &line, &color);
        }
        snapshot.pop();
        if let Some(limit) = limit.filter(|limit| model::limit_drawn(limit.millidegrees, highest)) {
            self.draw_limit(
                snapshot,
                limit,
                &scale,
                geometry,
                (top, bottom),
                input,
                inks,
            );
        }
    }

    /// A panel's highest and lowest scale value, at the left of its frame from `top` to `bottom`.
    fn draw_scale(
        &self,
        snapshot: &gtk::Snapshot,
        scale: &model::Scale,
        (top, bottom): (f32, f32),
        inks: &Inks,
    ) {
        let dim = faded(&inks.text, 0.6);
        let high = self.text(&scale.high_label, Type::Small, None);
        let low = self.text(&scale.low_label, Type::Small, None);
        let (high_width, _) = Self::size(&high);
        let (low_width, low_height) = Self::size(&low);
        Self::put(snapshot, &high, GUTTER - 6.0 - high_width, top, &dim);
        Self::put(
            snapshot,
            &low,
            GUTTER - 6.0 - low_width,
            bottom - low_height,
            &dim,
        );
    }

    /// The limit line in the temperature panel from `top` to `bottom`, labelled at its right end.
    #[expect(
        clippy::too_many_arguments,
        reason = "the parts of one drawing, passed down rather than kept in a struct for each call"
    )]
    fn draw_limit(
        &self,
        snapshot: &gtk::Snapshot,
        limit: engine::safety::Limit,
        scale: &model::Scale,
        geometry: &Geometry,
        (top, bottom): (f32, f32),
        input: &GraphInput,
        inks: &Inks,
    ) {
        {
            #[expect(
                clippy::cast_precision_loss,
                reason = "temperatures in millidegrees, far within a f32's range for a pixel"
            )]
            let fraction =
                (limit.millidegrees - scale.low) as f32 / (scale.high - scale.low).max(1) as f32;
            let y = bottom - fraction.clamp(0.0, 1.0) * (bottom - top);
            let line = gsk::Stroke::new(1.2);
            line.set_dash(&[6.0, 4.0]);
            Self::line(
                snapshot,
                (geometry.left, y),
                (geometry.right, y),
                &line,
                &inks.error,
            );
            let label = self.text(&words::limit_line(limit, input.unit), Type::Small, None);
            let (width, height) = Self::size(&label);
            Self::put(
                snapshot,
                &label,
                geometry.right - width - 4.0,
                (y - height - 1.0).max(top),
                &inks.error,
            );
        }
    }

    /// The marks: a dot at the top and a line down through the panels.
    fn draw_marks(
        snapshot: &gtk::Snapshot,
        input: &GraphInput,
        geometry: &Geometry,
        (from, to): (Duration, Duration),
        inks: &Inks,
    ) {
        let (_, bottom) = geometry.plot_rows();
        for mark in input
            .marks
            .iter()
            .filter(|mark| (from..=to).contains(&mark.at))
        {
            let color = match mark.kind {
                MarkKind::Error => inks.error,
                MarkKind::Throttling => inks.warning,
            };
            let x = geometry.x_of(mark.at, from, to);
            Self::line(
                snapshot,
                (x, geometry.marks),
                (x, bottom),
                &gsk::Stroke::new(1.0),
                &faded(&color, 0.6),
            );
            let dot = gsk::PathBuilder::new();
            dot.add_circle(&graphene::Point::new(x, geometry.marks), 3.5);
            snapshot.append_fill(&dot.to_path(), gsk::FillRule::Winding, &color);
        }
    }

    /// The time axis.
    fn draw_axis(
        &self,
        snapshot: &gtk::Snapshot,
        geometry: &Geometry,
        (length, from, to): (Duration, Duration, Duration),
        inks: &Inks,
    ) {
        let width = geometry.right - geometry.left;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a count of labels of a plot of a few thousand pixels"
        )]
        let labels = ((width / 80.0) as u64).clamp(2, model::AXIS_LABELS);
        let dim = faded(&inks.text, 0.6);
        for tick in model::ticks(from, to, labels) {
            let x = geometry.x_of(tick, from, to);
            let label = self.text(&words::axis(tick, length), Type::Small, None);
            let (label_width, _) = Self::size(&label);
            let x = (x - label_width / 2.0).clamp(geometry.left, geometry.right - label_width);
            Self::put(snapshot, &label, x, geometry.axis + 2.0, &dim);
        }
    }

    /// The readout at the pointer: a vertical line and a box of values beside it.
    fn draw_readout(
        &self,
        snapshot: &gtk::Snapshot,
        input: &GraphInput,
        geometry: &Geometry,
        (x, y): (f64, f64),
        (from, to): (Duration, Duration),
        inks: &Inks,
    ) {
        let (top, bottom) = geometry.plot_rows();
        let x = pixel(x);
        let at = geometry.time_at(x, from, to);
        Self::line(
            snapshot,
            (x, top),
            (x, bottom),
            &gsk::Stroke::new(1.0),
            &faded(&inks.text, 0.45),
        );
        let (title, rows) = model::readout(&input.frame, &input.lines, at, input.unit);
        let title = self.text(&title, Type::Title, None);
        let rows: Vec<(pango::Layout, pango::Layout, bool)> = rows
            .iter()
            .map(|row| {
                let value = row.value.clone().unwrap_or_else(words::no_value);
                (
                    self.text(&row.name, Type::Body, None),
                    self.text(&value, Type::Body, None),
                    row.value.is_none(),
                )
            })
            .collect();
        let (title_width, title_height) = Self::size(&title);
        let names = rows
            .iter()
            .map(|row| Self::size(&row.0).0)
            .fold(0.0, f32::max);
        let values = rows
            .iter()
            .map(|row| Self::size(&row.1).0)
            .fold(0.0, f32::max);
        let line_height = rows.first().map_or(16.0, |row| Self::size(&row.0).1);
        let pad = 8.0;
        let box_width = title_width.max(names + 16.0 + values) + 2.0 * pad;
        #[expect(clippy::cast_precision_loss, reason = "a handful of rows")]
        let box_height = title_height + rows.len() as f32 * line_height + 2.0 * pad + 2.0;
        let left_of = x > geometry.left + 0.6 * (geometry.right - geometry.left);
        let box_x = if left_of {
            x - 10.0 - box_width
        } else {
            x + 10.0
        };
        let box_y = (pixel(y) - box_height / 2.0).clamp(top, (bottom - box_height).max(top));
        let rect = graphene::Rect::new(box_x, box_y, box_width, box_height);
        let rounded = gsk::RoundedRect::from_rect(rect, 6.0);
        snapshot.push_rounded_clip(&rounded);
        snapshot.append_color(&inks.readout, &rect);
        snapshot.pop();
        snapshot.append_border(&rounded, &[1.0; 4], &[faded(&inks.text, 0.15); 4]);
        Self::put(snapshot, &title, box_x + pad, box_y + pad, &inks.text);
        let mut row_y = box_y + pad + title_height + 2.0;
        for (name, value, missing) in &rows {
            Self::put(snapshot, name, box_x + pad, row_y, &faded(&inks.text, 0.7));
            let color = if *missing {
                faded(&inks.text, 0.5)
            } else {
                inks.text
            };
            Self::put(
                snapshot,
                value,
                box_x + box_width - pad - Self::size(value).0,
                row_y,
                &color,
            );
            row_y += line_height;
        }
    }
}
