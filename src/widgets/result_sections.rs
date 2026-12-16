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
//! `StressResultSections`: the sections only a finished run shows (ui.md 2170 to 2213): "Sensors
//! During the Run" in a column view, its minimum and average in a dimmed line under the sensor in
//! a narrow window, then the groups "Parameters" and "Hardware and Versions" of property rows.

use std::{cell::Cell, rc::Rc};

use adw::{prelude::*, subclass::prelude::*};
use gtk::{gio, glib};

use crate::{
    run_view_model::result::{Sections, StatisticRow},
    words::run::result as words,
};

mod imp {
    use std::{
        cell::{OnceCell, RefCell},
        rc::Rc,
    };

    use adw::subclass::prelude::*;
    use gtk::{gio, glib};

    use crate::run_view_model::result::Sections;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/com/leinardi/Cautes/ui/result-sections.ui")]
    pub struct ResultSections {
        #[template_child]
        pub statistics: TemplateChild<gtk::Box>,
        #[template_child]
        pub statistics_heading: TemplateChild<gtk::Label>,
        #[template_child]
        pub table: TemplateChild<gtk::ColumnView>,
        #[template_child]
        pub parameters: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub hardware: TemplateChild<adw::PreferencesGroup>,
        /// The statistics' rows.
        pub(super) store: OnceCell<gio::ListStore>,
        /// The columns "Minimum" and "Average", out of the table in a narrow window.
        pub(super) hidden: OnceCell<[gtk::ColumnViewColumn; 2]>,
        /// Whether the window is narrow, which the rows read when they are bound.
        pub(super) narrow: Rc<std::cell::Cell<bool>>,
        /// The rows of the two groups.
        pub(super) rows: RefCell<Vec<(adw::PreferencesGroup, adw::ActionRow)>>,
        /// The sections shown, if any.
        pub(super) sections: RefCell<Option<Sections>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ResultSections {
        const NAME: &'static str = "StressResultSections";
        type Type = super::ResultSections;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for ResultSections {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().setup();
        }
    }
    impl WidgetImpl for ResultSections {}
    impl BinImpl for ResultSections {}
}

glib::wrapper! {
    pub struct ResultSections(ObjectSubclass<imp::ResultSections>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for ResultSections {
    fn default() -> Self {
        glib::Object::new()
    }
}

/// Which part of a statistics row a column shows.
#[derive(Clone, Copy)]
enum Part {
    Sensor,
    Minimum,
    Average,
    Maximum,
}

impl ResultSections {
    /// The headings, the columns and their model.
    fn setup(&self) {
        let imp = self.imp();
        imp.statistics_heading
            .set_label(&words::statistics_heading());
        imp.parameters.set_title(&words::parameters_heading());
        imp.hardware.set_title(&words::hardware_heading());
        imp.hardware
            .set_description(Some(&words::hardware_description()));
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        imp.table
            .set_model(Some(&gtk::NoSelection::new(Some(store.clone()))));
        let [sensor, minimum, average, maximum] = words::columns();
        let columns: Vec<gtk::ColumnViewColumn> = [
            (sensor, Part::Sensor),
            (minimum, Part::Minimum),
            (average, Part::Average),
            (maximum, Part::Maximum),
        ]
        .into_iter()
        .map(|(title, part)| {
            let column = gtk::ColumnViewColumn::new(Some(&title), Some(factory(part, &imp.narrow)));
            column.set_expand(matches!(part, Part::Sensor));
            imp.table.append_column(&column);
            column
        })
        .collect();
        if let [_, minimum, average, _] = columns.as_slice() {
            let _ = imp.hidden.set([minimum.clone(), average.clone()]);
        }
        let _ = imp.store.set(store);
    }

    /// Shows `sections`; none hides them.
    pub(crate) fn set_sections(&self, sections: Option<&Sections>) {
        let imp = self.imp();
        if imp.sections.borrow().as_ref() == sections {
            return;
        }
        self.set_visible(sections.is_some());
        if let Some(sections) = sections {
            self.fill(sections);
        }
        imp.sections.replace(sections.cloned());
    }

    /// Shows the table in two columns in a narrow window, the minimum and the average under the
    /// sensor.
    pub(crate) fn set_narrow(&self, narrow: bool) {
        let imp = self.imp();
        if imp.narrow.replace(narrow) == narrow {
            return;
        }
        // Taken out of the table rather than hidden: a hidden column's cells are still measured,
        // at a width of 0.
        if let Some(hidden) = imp.hidden.get() {
            for (position, column) in (1..).zip(hidden) {
                if narrow {
                    imp.table.remove_column(column);
                } else {
                    imp.table.insert_column(position, column);
                }
            }
        }
        // Bound again, so each row shows its line or hides it.
        if let Some(store) = imp.store.get() {
            let items: Vec<glib::Object> = (0..store.n_items())
                .filter_map(|index| store.item(index))
                .collect();
            store.splice(0, store.n_items(), &items);
        }
    }

    /// Fills the table and the two groups.
    fn fill(&self, sections: &Sections) {
        let imp = self.imp();
        imp.statistics.set_visible(sections.statistics.is_some());
        if let Some(store) = imp.store.get() {
            let rows: Vec<glib::BoxedAnyObject> = sections
                .statistics
                .iter()
                .flatten()
                .cloned()
                .map(glib::BoxedAnyObject::new)
                .collect();
            store.splice(0, store.n_items(), &rows);
        }
        for (group, row) in imp.rows.take() {
            group.remove(&row);
        }
        let mut rows = Vec::new();
        for (group, pairs) in [
            (&*imp.parameters, &sections.parameters),
            (&*imp.hardware, &sections.hardware),
        ] {
            for (title, value) in pairs {
                let row = property_row(title, value, false);
                group.add(&row);
                rows.push((group.clone(), row));
            }
        }
        imp.rows.replace(rows);
        // A past run whose machine does not read back has no hardware rows.
        imp.hardware.set_visible(!sections.hardware.is_empty());
    }

    /// Whether the table shows its four columns, for the checks.
    #[cfg(test)]
    pub(crate) fn shows_all_columns(&self) -> bool {
        self.imp().table.columns().n_items() == 4
    }

    /// How many rows the statistics show, for the checks.
    #[cfg(test)]
    pub(crate) fn statistics_rows(&self) -> u32 {
        self.imp()
            .store
            .get()
            .map_or(0, gio::prelude::ListModelExt::n_items)
    }
}

/// The factory of a column showing `cell`; the sensor's cell adds the dimmed line of a narrow
/// window.
fn factory(cell: Part, narrow: &Rc<Cell<bool>>) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(move |_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let child: gtk::Widget = match cell {
            Part::Sensor => {
                let column = gtk::Box::builder()
                    .orientation(gtk::Orientation::Vertical)
                    .spacing(2)
                    .margin_top(6)
                    .margin_bottom(6)
                    .build();
                for classes in [
                    &[][..],
                    &["caption", "dim-label"][..],
                    &["caption", "dim-label", "numeric"][..],
                ] {
                    column.append(
                        &gtk::Label::builder()
                            .xalign(0.0)
                            .wrap(true)
                            .wrap_mode(gtk::pango::WrapMode::WordChar)
                            .css_classes(classes.to_vec())
                            .build(),
                    );
                }
                column.upcast()
            }
            Part::Minimum | Part::Average | Part::Maximum => gtk::Label::builder()
                .xalign(1.0)
                .css_classes(["monospace"])
                .build()
                .upcast(),
        };
        item.set_child(Some(&child));
        item.set_activatable(false);
        item.set_focusable(false);
    });
    let narrow = Rc::clone(narrow);
    factory.connect_bind(move |_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let (Some(object), Some(child)) = (
            item.item().and_downcast::<glib::BoxedAnyObject>(),
            item.child(),
        ) else {
            return;
        };
        let row = object.borrow::<StatisticRow>();
        let value = match cell {
            Part::Sensor => {
                let mut labels =
                    std::iter::successors(child.first_child(), WidgetExt::next_sibling)
                        .filter_map(|label| label.downcast::<gtk::Label>().ok());
                let (Some(name), Some(device), Some(line)) =
                    (labels.next(), labels.next(), labels.next())
                else {
                    return;
                };
                name.set_label(&row.name);
                device.set_label(&row.device);
                line.set_label(&words::narrow_line(&row.minimum, &row.average));
                line.set_visible(narrow.get());
                return;
            }
            Part::Minimum => &row.minimum,
            Part::Average => &row.average,
            Part::Maximum => &row.maximum,
        };
        if let Some(label) = child.downcast_ref::<gtk::Label>() {
            label.set_label(value);
        }
    });
    factory
}

/// A property row: its title small and dimmed, its value under it; a placeholder value dimmed.
pub(crate) fn property_row(title: &str, value: &str, placeholder: bool) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(title)
        .subtitle(value)
        .use_markup(false)
        .activatable(false)
        .css_classes(["property"])
        .build();
    if placeholder {
        row.add_css_class("placeholder-value");
    }
    row
}
