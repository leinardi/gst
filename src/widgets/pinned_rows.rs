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

//! `StressPinnedRows`: the rows of the "Pinned Sensors" card of a run (ui.md 2013 to 2024): per
//! pinned sensor its name, its device's title, a sparkline in the accent colour and its value, or
//! "No value right now" in the placeholder style. Rows are made again only when their sensors
//! change; otherwise only their values and sparklines are.

use std::{cell::RefCell, rc::Rc};

use adw::{prelude::*, subclass::prelude::*};
use gtk::glib;

use crate::run_view_model::cards::PinnedRow;

/// What a sparkline draws: per column, its lowest and highest value scaled from 0 to 1.
type Columns = Rc<RefCell<Vec<Option<(f64, f64)>>>>;

/// A sparkline's size, in pixels.
const SPARK_WIDTH: i32 = 72;
const SPARK_HEIGHT: i32 = 24;

/// The widgets of one row.
#[derive(Debug)]
struct RowView {
    root: gtk::Box,
    value: gtk::Label,
    spark: gtk::DrawingArea,
    /// What the sparkline draws.
    columns: Columns,
}

impl RowView {
    /// A row of the sensor `name` on `device`.
    fn new(name: &str, device: &str) -> Self {
        let root = gtk::Box::builder()
            .spacing(12)
            .css_classes(["pinned-row"])
            .build();
        let names = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .hexpand(true)
            .build();
        names.append(
            &gtk::Label::builder()
                .label(name)
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build(),
        );
        names.append(
            &gtk::Label::builder()
                .label(device)
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(["caption", "dim-label"])
                .build(),
        );
        let columns: Columns = Rc::default();
        let spark = gtk::DrawingArea::builder()
            .content_width(SPARK_WIDTH)
            .content_height(SPARK_HEIGHT)
            .valign(gtk::Align::Center)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .css_classes(["accent"])
            .build();
        let drawn = Rc::clone(&columns);
        spark.set_draw_func(move |area, context, width, height| {
            draw(area, context, (width, height), &drawn.borrow());
        });
        let value = gtk::Label::builder()
            .xalign(1.0)
            .css_classes(["numeric"])
            .build();
        root.append(&names);
        root.append(&spark);
        root.append(&value);
        Self {
            root,
            value,
            spark,
            columns,
        }
    }

    /// Shows the value and the sparkline of `row`.
    fn show(&self, row: &PinnedRow) {
        self.value.set_label(&row.value);
        if row.placeholder {
            self.value.add_css_class("placeholder");
        } else {
            self.value.remove_css_class("placeholder");
        }
        if *self.columns.borrow() != row.spark {
            self.columns.replace(row.spark.clone());
            self.spark.queue_draw();
        }
    }
}

/// Draws `columns` on `area`, `size` large: a thin line through each column's middle, and its
/// range where it has one; a column without a value breaks the line.
fn draw(
    area: &gtk::DrawingArea,
    context: &gtk::cairo::Context,
    size: (i32, i32),
    columns: &[Option<(f64, f64)>],
) {
    if columns.is_empty() {
        return;
    }
    let color = area.color();
    context.set_source_rgba(
        f64::from(color.red()),
        f64::from(color.green()),
        f64::from(color.blue()),
        f64::from(color.alpha()),
    );
    context.set_line_width(1.5);
    let (width, height) = (f64::from(size.0), f64::from(size.1));
    #[expect(
        clippy::cast_precision_loss,
        reason = "a few dozen columns, exactly representable"
    )]
    let step = width / (columns.len().max(2) - 1) as f64;
    let y = |value: f64| (height - 2.0).mul_add(-value, height - 1.0);
    let mut joined = false;
    for (index, column) in columns.iter().enumerate() {
        #[expect(
            clippy::cast_precision_loss,
            reason = "a few dozen columns, exactly representable"
        )]
        let x = index as f64 * step;
        let Some((low, high)) = column else {
            joined = false;
            continue;
        };
        let middle = y(f64::midpoint(*low, *high));
        if joined {
            context.line_to(x, middle);
        } else {
            context.move_to(x, middle);
        }
        joined = true;
        if high > low {
            context.move_to(x, y(*low));
            context.line_to(x, y(*high));
            context.move_to(x, middle);
        }
    }
    if let Err(error) = context.stroke() {
        tracing::debug!("A sparkline could not be drawn: {error}");
    }
}

mod imp {
    use std::cell::RefCell;

    use adw::{prelude::*, subclass::prelude::*};
    use gtk::glib;

    #[derive(Debug, Default)]
    pub struct PinnedRows {
        /// The rows' box.
        pub(super) list: RefCell<Option<gtk::Box>>,
        /// The rows shown, with the name and the device each was made for.
        pub(super) rows: RefCell<Vec<(String, String, super::RowView)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PinnedRows {
        const NAME: &'static str = "StressPinnedRows";
        type Type = super::PinnedRows;
        type ParentType = adw::Bin;
    }

    impl ObjectImpl for PinnedRows {
        fn constructed(&self) {
            self.parent_constructed();
            let list = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(10)
                .build();
            self.obj().set_child(Some(&list));
            self.list.replace(Some(list));
        }
    }
    impl WidgetImpl for PinnedRows {}
    impl BinImpl for PinnedRows {}
}

glib::wrapper! {
    pub struct PinnedRows(ObjectSubclass<imp::PinnedRows>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for PinnedRows {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl PinnedRows {
    /// Shows `rows`; none hides the list.
    pub(crate) fn set_rows(&self, rows: &[PinnedRow]) {
        let imp = self.imp();
        self.set_visible(!rows.is_empty());
        let Some(list) = imp.list.borrow().clone() else {
            return;
        };
        let same = {
            let shown = imp.rows.borrow();
            shown.len() == rows.len()
                && shown
                    .iter()
                    .zip(rows)
                    .all(|((name, device, _), row)| *name == row.name && *device == row.device)
        };
        if !same {
            for (_, _, view) in imp.rows.take() {
                list.remove(&view.root);
            }
            let made: Vec<(String, String, RowView)> = rows
                .iter()
                .map(|row| {
                    let view = RowView::new(&row.name, &row.device);
                    list.append(&view.root);
                    (row.name.clone(), row.device.clone(), view)
                })
                .collect();
            imp.rows.replace(made);
        }
        for ((_, _, view), row) in imp.rows.borrow().iter().zip(rows) {
            view.show(row);
        }
    }

    /// The values shown, for the checks.
    #[cfg(test)]
    pub(crate) fn values(&self) -> Vec<(String, String)> {
        self.imp()
            .rows
            .borrow()
            .iter()
            .map(|(name, _, view)| (name.clone(), view.value.label().to_string()))
            .collect()
    }
}
