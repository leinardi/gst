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

//! `StressErrorsSection`: the errors of a run (ui.md 2066 to 2130). Without errors, a card with a
//! sentence; with errors, a boxed list per error, oldest first, with one row that opens into its
//! properties and, for a memory error, the bit histogram. All are closed at first; a row that
//! changes keeps whether it is open; a new run closes them all.

use adw::{prelude::*, subclass::prelude::*};
use gtk::glib;

use super::{
    BitHistogram,
    run_view::{icon, set_tone},
};
use crate::{
    run_view_model::errors::{ErrorRow, Errors, Value},
    words::run::{Glyph, Tone, errors as words},
};

mod imp {
    use std::cell::{Cell, RefCell};

    use adw::subclass::prelude::*;
    use gtk::glib;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/com/leinardi/Cautes/ui/errors-section.ui")]
    pub struct ErrorsSection {
        #[template_child]
        pub heading: TemplateChild<gtk::Label>,
        #[template_child]
        pub empty: TemplateChild<gtk::Box>,
        #[template_child]
        pub no_errors: TemplateChild<gtk::Label>,
        #[template_child]
        pub rows: TemplateChild<gtk::Box>,
        /// The run whose errors are shown.
        pub(super) run: Cell<Option<u64>>,
        /// Each row shown.
        pub(super) shown: RefCell<Vec<super::Shown>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ErrorsSection {
        const NAME: &'static str = "StressErrorsSection";
        type Type = super::ErrorsSection;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for ErrorsSection {
        fn constructed(&self) {
            self.parent_constructed();
            self.heading
                .set_label(&crate::words::run::errors::heading());
        }
    }
    impl WidgetImpl for ErrorsSection {}
    impl BinImpl for ErrorsSection {}
}

glib::wrapper! {
    pub struct ErrorsSection(ObjectSubclass<imp::ErrorsSection>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for ErrorsSection {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl ErrorsSection {
    /// Shows the errors of run number `run`; none hides the section. A row that changes (a memory
    /// row that grows) is updated in place, open or closed as it was.
    pub(crate) fn set_errors(&self, run: u64, errors: Option<&Errors>) {
        let imp = self.imp();
        self.set_visible(errors.is_some());
        if imp.run.replace(Some(run)) != Some(run) {
            self.clear();
        }
        let Some(errors) = errors else {
            return;
        };
        let rows = match errors {
            Errors::None(sentence) => {
                imp.no_errors.set_label(sentence);
                self.clear();
                &[][..]
            }
            Errors::Rows(rows) => rows.as_slice(),
        };
        imp.empty.set_visible(rows.is_empty());
        imp.rows.set_visible(!rows.is_empty());
        let mut shown = imp.shown.take();
        for (index, row) in rows.iter().enumerate() {
            if let Some(was) = shown.get_mut(index) {
                was.update(row);
            } else {
                let new = Shown::new(row);
                imp.rows.append(&new.list);
                shown.push(new);
            }
        }
        for gone in shown.drain(rows.len()..) {
            imp.rows.remove(&gone.list);
        }
        imp.shown.replace(shown);
    }

    /// Removes every row.
    fn clear(&self) {
        let imp = self.imp();
        for gone in imp.shown.take() {
            imp.rows.remove(&gone.list);
        }
    }

    /// Whether the row at `index` is open and its histogram drawn, for the checks.
    #[cfg(test)]
    pub(crate) fn shows_histogram(&self, index: usize) -> bool {
        self.imp().shown.borrow().get(index).is_some_and(|shown| {
            shown.expander.is_expanded()
                && shown
                    .histogram
                    .as_ref()
                    .is_some_and(|(_, drawing)| drawing.is_mapped())
        })
    }

    /// The expanders shown, for the demo's checks and shots.
    pub(crate) fn expanders(&self) -> Vec<adw::ExpanderRow> {
        self.imp()
            .shown
            .borrow()
            .iter()
            .map(|shown| shown.expander.clone())
            .collect()
    }
}

/// One error on screen: its boxed list, its expander, its property rows and, for a memory error,
/// the row of its histogram.
#[derive(Debug)]
pub(super) struct Shown {
    /// What it shows.
    row: ErrorRow,
    list: gtk::ListBox,
    expander: adw::ExpanderRow,
    /// Each property's row and its value.
    properties: Vec<(adw::ActionRow, gtk::Label)>,
    /// The histogram's row and drawing.
    histogram: Option<(gtk::ListBoxRow, BitHistogram)>,
}

impl Shown {
    /// The widgets of `row`, closed.
    fn new(row: &ErrorRow) -> Self {
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .build();
        let expander = adw::ExpanderRow::builder()
            .title(&row.title)
            .subtitle(&row.subtitle)
            .use_markup(false)
            .build();
        let glyph = gtk::Image::from_icon_name(icon(Glyph::Cross));
        glyph.set_accessible_role(gtk::AccessibleRole::Presentation);
        set_tone(glyph.upcast_ref(), Tone::Error);
        expander.add_prefix(&glyph);
        list.append(&expander);
        let mut shown = Self {
            row: row.clone(),
            list,
            expander,
            properties: Vec::new(),
            histogram: None,
        };
        shown.fill(row);
        shown
    }

    /// Shows `row` on the same widgets: the title, the subtitle, the values and the histogram
    /// change; the rows are made again only when their number changes.
    fn update(&mut self, row: &ErrorRow) {
        if self.row == *row {
            return;
        }
        self.expander.set_title(&row.title);
        self.expander.set_subtitle(&row.subtitle);
        if self.properties.len() == row.properties.len() {
            for ((action, label), property) in self.properties.iter().zip(&row.properties) {
                action.set_title(&property.title);
                set_value(label, &property.value);
            }
            match (&self.histogram, &row.histogram) {
                (Some((_, drawing)), Some(histogram)) => drawing.set_histogram(histogram),
                (None, None) => {}
                (Some(_), None) | (None, Some(_)) => self.fill(row),
            }
        } else {
            self.fill(row);
        }
        self.row = row.clone();
    }

    /// Makes the property rows and the histogram's row of `row` again.
    fn fill(&mut self, row: &ErrorRow) {
        for (action, _) in self.properties.drain(..) {
            self.expander.remove(&action);
        }
        if let Some((holder, _)) = self.histogram.take() {
            self.expander.remove(&holder);
        }
        for property in &row.properties {
            let label = gtk::Label::builder()
                .xalign(1.0)
                .wrap(true)
                .wrap_mode(gtk::pango::WrapMode::WordChar)
                .natural_wrap_mode(gtk::NaturalWrapMode::None)
                .justify(gtk::Justification::Right)
                .build();
            set_value(&label, &property.value);
            let action = adw::ActionRow::builder()
                .title(&property.title)
                .use_markup(false)
                .activatable(false)
                .build();
            action.add_suffix(&label);
            self.expander.add_row(&action);
            self.properties.push((action, label));
        }
        if let Some(histogram) = &row.histogram {
            let card = gtk::Box::builder()
                .orientation(gtk::Orientation::Vertical)
                .spacing(8)
                .margin_top(12)
                .margin_bottom(12)
                .margin_start(12)
                .margin_end(12)
                .build();
            let heading = gtk::Label::builder()
                .label(words::histogram_heading())
                .xalign(0.0)
                .wrap(true)
                .css_classes(["caption-heading"])
                .build();
            let drawing = BitHistogram::default();
            drawing.set_histogram(histogram);
            card.append(&heading);
            card.append(&drawing);
            let holder = gtk::ListBoxRow::builder()
                .activatable(false)
                .selectable(false)
                .child(&card)
                .build();
            self.expander.add_row(&holder);
            self.histogram = Some((holder, drawing));
        }
    }
}

/// Shows `value` in `label`: a placeholder dimmed, of normal weight.
fn set_value(label: &gtk::Label, value: &Value) {
    let (text, placeholder) = match value {
        Value::Text(text) => (text, false),
        Value::Placeholder(text) => (text, true),
    };
    label.set_label(text);
    if placeholder {
        label.remove_css_class("numeric");
        label.add_css_class("placeholder");
    } else {
        label.remove_css_class("placeholder");
        label.add_css_class("numeric");
    }
}
