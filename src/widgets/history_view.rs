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

//! `StressHistoryView`: the History view (ui.md, "History view"). It lists the history the
//! application reads ([`crate::history::History`]) in a `GtkColumnView`, sorted by its headers or by
//! the sort menu of the window's header bar, which share one order ([`model::Sort`]): equal keys
//! keep the history's order, newest first. Activating a run opens its result page.

use std::{cell::Cell, rc::Rc};

use adw::{prelude::*, subclass::prelude::*};
use gtk::{
    gio,
    glib::{self, clone},
};

use crate::{
    application::Application,
    config,
    history_model::{self as model, Column, Direction, Row, Sort},
    settings, time,
    widgets::run_view::{icon, set_tone},
    window::Window,
};

mod imp {
    use std::cell::{Cell, OnceCell, RefCell};

    use adw::subclass::prelude::*;
    use gtk::{gio, glib, prelude::*};

    use crate::{application::Application, history_model::Sort};

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/com/leinardi/Cautes/ui/history-view.ui")]
    pub struct HistoryView {
        #[template_child]
        pub(super) pages: TemplateChild<gtk::Stack>,
        #[template_child]
        pub(super) caption: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) runs: TemplateChild<gtk::ColumnView>,
        #[template_child]
        pub(super) date_column: TemplateChild<gtk::ColumnViewColumn>,
        #[template_child]
        pub(super) title_column: TemplateChild<gtk::ColumnViewColumn>,
        #[template_child]
        pub(super) duration_column: TemplateChild<gtk::ColumnViewColumn>,
        #[template_child]
        pub(super) verdict_column: TemplateChild<gtk::ColumnViewColumn>,
        #[template_child]
        pub(super) errors_column: TemplateChild<gtk::ColumnViewColumn>,
        #[template_child]
        pub(super) sort_menu: TemplateChild<gio::MenuModel>,
        /// "narrow": two columns, the date, duration and errors under the title.
        pub(super) narrow: std::rc::Rc<Cell<bool>>,
        /// The order of the table, shared with its sorter.
        pub(super) sort: std::rc::Rc<Cell<Sort>>,
        /// "empty", read-only: no run is shown, the history holding none or not read yet.
        pub(super) empty: Cell<bool>,
        /// "ascending", read-only: the table sorts in ascending order.
        pub(super) ascending: Cell<bool>,
        pub(super) store: OnceCell<gio::ListStore>,
        pub(super) sorter: OnceCell<gtk::CustomSorter>,
        pub(super) actions: OnceCell<gio::SimpleActionGroup>,
        pub(super) settings: OnceCell<gio::Settings>,
        pub(super) app: glib::WeakRef<Application>,
        /// The handler on the history, disconnected with the view.
        pub(super) history_handler: RefCell<
            Option<(
                glib::WeakRef<crate::history::History>,
                glib::SignalHandlerId,
            )>,
        >,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for HistoryView {
        const NAME: &'static str = "StressHistoryView";
        type Type = super::HistoryView;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for HistoryView {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: std::sync::LazyLock<Vec<glib::ParamSpec>> =
                std::sync::LazyLock::new(|| {
                    vec![
                        glib::ParamSpecBoolean::builder("narrow")
                            .explicit_notify()
                            .build(),
                        glib::ParamSpecBoolean::builder("empty").read_only().build(),
                        glib::ParamSpecBoolean::builder("ascending")
                            .read_only()
                            .build(),
                    ]
                });
            PROPERTIES.as_ref()
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            if pspec.name() == "narrow" {
                self.obj().set_narrow(value.get().unwrap_or_default());
            }
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "narrow" => self.narrow.get().to_value(),
                "empty" => self.empty.get().to_value(),
                "ascending" => self.ascending.get().to_value(),
                _ => glib::Value::from_type(pspec.value_type()),
            }
        }

        fn constructed(&self) {
            self.parent_constructed();
            self.obj().build();
        }

        fn dispose(&self) {
            if let Some((history, handler)) = self.history_handler.take()
                && let Some(history) = history.upgrade()
            {
                history.disconnect(handler);
            }
        }
    }

    impl WidgetImpl for HistoryView {
        fn map(&self) {
            self.parent_map();
            // "Today" and "Yesterday" follow the day the view is shown on.
            self.obj().reload();
        }
    }

    impl BinImpl for HistoryView {}
}

glib::wrapper! {
    pub struct HistoryView(ObjectSubclass<imp::HistoryView>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for HistoryView {
    fn default() -> Self {
        glib::Object::new()
    }
}

/// The row an item of the table holds.
fn row_of(item: &glib::Object) -> Option<std::cell::Ref<'_, Row>> {
    item.downcast_ref::<glib::BoxedAnyObject>()
        .map(glib::BoxedAnyObject::borrow::<Row>)
}

/// The sort type of a direction.
const fn sort_type(direction: Direction) -> gtk::SortType {
    match direction {
        Direction::Ascending => gtk::SortType::Ascending,
        Direction::Descending => gtk::SortType::Descending,
    }
}

/// A label of a cell: start- or end-aligned, in tabular numerals when it shows numbers.
fn cell_label(xalign: f32, numeric: bool) -> gtk::Label {
    let label = gtk::Label::builder()
        .xalign(xalign)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .build();
    if numeric {
        label.add_css_class("numeric");
    }
    label
}

/// The factory of a column whose cell is one label, filled from the row by `text`.
fn label_factory(
    xalign: f32,
    numeric: bool,
    text: fn(&Row) -> String,
) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(move |_, item| {
        if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
            item.set_child(Some(&cell_label(xalign, numeric)));
        }
    });
    factory.connect_bind(move |_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let (Some(label), Some(object)) = (item.child().and_downcast::<gtk::Label>(), item.item())
        else {
            return;
        };
        if let Some(row) = row_of(&object) {
            label.set_label(&text(&row));
        }
    });
    factory
}

/// The factory of "Test or Sequence": the title, and under it the caption, or in a narrow window
/// the date, duration and errors.
fn title_factory(narrow: &Rc<Cell<bool>>) -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let column = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .margin_top(6)
            .margin_bottom(6)
            .build();
        column.append(&cell_label(0.0, false));
        for classes in [
            &["caption", "dim-label"][..],
            &["caption", "dim-label", "numeric"][..],
        ] {
            let label = cell_label(0.0, false);
            for class in classes {
                label.add_css_class(class);
            }
            column.append(&label);
        }
        item.set_child(Some(&column));
    });
    let narrow = Rc::clone(narrow);
    factory.connect_bind(move |_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let (Some(column), Some(object)) = (item.child(), item.item()) else {
            return;
        };
        let Some(row) = row_of(&object) else {
            return;
        };
        let labels: Vec<gtk::Label> =
            std::iter::successors(column.first_child(), gtk::Widget::next_sibling)
                .filter_map(|child| child.downcast::<gtk::Label>().ok())
                .collect();
        let [title, caption, line] = labels.as_slice() else {
            return;
        };
        let narrow = narrow.get();
        title.set_label(&row.title);
        caption.set_label(&row.caption);
        caption.set_visible(!narrow && !row.caption.is_empty());
        line.set_label(&row.narrow);
        line.set_visible(narrow);
    });
    factory
}

/// The factory of "Verdict": the verdict pill with its plain word.
fn verdict_factory() -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let pill = gtk::Box::builder()
            .spacing(6)
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Center)
            .css_classes(["state-pill"])
            .build();
        pill.append(&gtk::Image::new());
        pill.append(&gtk::Label::new(None));
        item.set_child(Some(&pill));
    });
    factory.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let (Some(pill), Some(object)) = (item.child(), item.item()) else {
            return;
        };
        let Some(row) = row_of(&object) else {
            return;
        };
        let (glyph, tone) = row.look;
        set_tone(&pill, tone);
        if let Some(image) = pill.first_child().and_downcast::<gtk::Image>() {
            image.set_icon_name(Some(icon(glyph)));
        }
        if let Some(label) = pill.last_child().and_downcast::<gtk::Label>() {
            label.set_label(&row.verdict_word);
        }
    });
    factory
}

/// Every widget below `widget`, depth first.
fn descendants(widget: &gtk::Widget) -> Vec<gtk::Widget> {
    let mut found = Vec::new();
    let mut child = widget.first_child();
    while let Some(current) = child {
        found.push(current.clone());
        found.extend(descendants(&current));
        child = current.next_sibling();
    }
    found
}

impl HistoryView {
    /// Lays the table out for a narrow window, or a wide one.
    pub(crate) fn set_narrow(&self, narrow: bool) {
        let imp = self.imp();
        if imp.narrow.replace(narrow) == narrow {
            return;
        }
        for column in [
            &*imp.date_column,
            &*imp.duration_column,
            &*imp.errors_column,
        ] {
            column.set_visible(!narrow);
        }
        // Bound again, so each title shows its caption or its line.
        if let Some(store) = imp.store.get() {
            let items: Vec<glib::Object> = (0..store.n_items())
                .filter_map(|index| store.item(index))
                .collect();
            store.splice(0, store.n_items(), &items);
        }
        self.notify("narrow");
    }

    /// Whether no run is shown: the history holds none, or is not read yet.
    pub(crate) fn is_empty(&self) -> bool {
        self.imp().empty.get()
    }

    /// Whether the table sorts in ascending order.
    pub(crate) fn is_ascending(&self) -> bool {
        self.imp().ascending.get()
    }

    /// The sort menu of the window's header bar.
    pub(crate) fn sort_menu(&self) -> gio::MenuModel {
        self.imp().sort_menu.get()
    }

    /// The actions of the sort menu: `sort-column` and `sort-direction`, for the group
    /// "history".
    pub(crate) fn actions(&self) -> gio::SimpleActionGroup {
        self.imp()
            .actions
            .get_or_init(|| self.build_actions())
            .clone()
    }

    /// The order of the table.
    pub(crate) fn sort(&self) -> Sort {
        self.imp().sort.get()
    }

    /// The runs as the table shows them, in its order (the demo's capture and checks).
    pub(crate) fn shown(&self) -> Vec<Row> {
        let Some(model) = self.imp().runs.model() else {
            return Vec::new();
        };
        (0..model.n_items())
            .filter_map(|index| model.item(index))
            .filter_map(|item| row_of(&item).map(|row| row.clone()))
            .collect()
    }

    /// The columns shown (the checks).
    #[cfg(test)]
    pub(crate) fn visible_columns(&self) -> Vec<Column> {
        Column::ALL
            .into_iter()
            .filter(|column| self.column_widget(*column).is_visible())
            .collect()
    }

    /// The caption above the table (the checks).
    #[cfg(test)]
    pub(crate) fn caption(&self) -> String {
        self.imp().caption.label().to_string()
    }

    /// Activates the header of `column`, as a click does (the checks).
    #[cfg(test)]
    pub(crate) fn click_header(&self, column: Column) {
        let imp = self.imp();
        let Some(sorter) = imp.runs.sorter().and_downcast::<gtk::ColumnViewSorter>() else {
            return;
        };
        let column = self.column_widget(column);
        let current = sorter.primary_sort_column();
        let order = if current.as_ref() == Some(&column) {
            if sorter.primary_sort_order() == gtk::SortType::Ascending {
                gtk::SortType::Descending
            } else {
                gtk::SortType::Ascending
            }
        } else {
            gtk::SortType::Ascending
        };
        imp.runs.sort_by_column(Some(&column), order);
    }

    /// Activates the run at `position` of the table (the checks).
    #[cfg(test)]
    pub(crate) fn activate_run(&self, position: u32) {
        self.imp().runs.emit_by_name::<()>("activate", &[&position]);
    }

    /// Lists the application's history, and follows it and "Keep Runs".
    pub(crate) fn bind(&self, app: &Application) {
        let imp = self.imp();
        imp.app.set(Some(app));
        if let Some(history) = app.history() {
            let handler = history.connect_changed(clone!(
                #[weak(rename_to = view)]
                self,
                move || view.reload()
            ));
            imp.history_handler
                .replace(Some((history.downgrade(), handler)));
        }
        let settings = gio::Settings::new(config::APP_ID);
        settings.connect_changed(
            Some(settings::KEEP_RUNS),
            clone!(
                #[weak(rename_to = view)]
                self,
                move |_, _| view.reload()
            ),
        );
        imp.settings.set(settings).ok();
        self.reload();
    }

    /// The table, its columns, its sorter and its actions.
    fn build(&self) {
        let imp = self.imp();
        // Nothing to sort until the history is read.
        imp.empty.set(true);
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let order = Rc::clone(&imp.sort);
        let sorter = gtk::CustomSorter::new(move |one, other| match (row_of(one), row_of(other)) {
            (Some(one), Some(other)) => order.get().compare(&one, &other).into(),
            _ => gtk::Ordering::Equal,
        });
        let in_order = gtk::SortListModel::new(Some(store.clone()), Some(sorter.clone()));
        imp.runs
            .set_model(Some(&gtk::NoSelection::new(Some(in_order))));
        imp.store.set(store).ok();
        imp.sorter.set(sorter).ok();
        imp.date_column
            .set_factory(Some(&label_factory(0.0, true, |row| row.date.clone())));
        imp.title_column
            .set_factory(Some(&title_factory(&imp.narrow)));
        imp.duration_column
            .set_factory(Some(&label_factory(0.0, true, |row| {
                row.duration_text.clone()
            })));
        imp.verdict_column.set_factory(Some(&verdict_factory()));
        imp.errors_column
            .set_factory(Some(&label_factory(1.0, true, |row| {
                row.errors_text.clone()
            })));
        // The headers sort: each column has a sorter so its header is a button; the table's own
        // sorter applies the order they choose.
        for column in Column::ALL {
            self.column_widget(column)
                .set_sorter(Some(&gtk::CustomSorter::new(|_, _| gtk::Ordering::Equal)));
        }
        // Each row is read as "<title>, <date>, <verdict word>".
        let rows = gtk::SignalListItemFactory::new();
        rows.connect_bind(|_, item| {
            let Some(row) = item.downcast_ref::<gtk::ColumnViewRow>() else {
                return;
            };
            if let Some(label) = row
                .item()
                .as_ref()
                .and_then(row_of)
                .map(|run| run.label.clone())
            {
                row.set_accessible_label(&label);
            }
        });
        imp.runs.set_row_factory(Some(&rows));
        if let Some(sorter) = imp.runs.sorter().and_downcast::<gtk::ColumnViewSorter>() {
            sorter.connect_changed(clone!(
                #[weak(rename_to = view)]
                self,
                move |_, _| view.follow_headers()
            ));
        }
        imp.runs.connect_activate(clone!(
            #[weak(rename_to = view)]
            self,
            move |runs, position| {
                let directory = runs
                    .model()
                    .and_then(|model| model.item(position))
                    .and_then(|item| row_of(&item).map(|row| row.directory.clone()));
                if let (Some(directory), Some(window)) =
                    (directory, view.root().and_downcast::<Window>())
                {
                    window.open_result(directory, || ());
                }
            }
        ));
        let sort = Sort::default();
        imp.runs.sort_by_column(
            Some(&self.column_widget(sort.column)),
            sort_type(sort.direction),
        );
    }

    fn build_actions(&self) -> gio::SimpleActionGroup {
        let sort = self.sort();
        let column = gio::SimpleAction::new_stateful(
            "sort-column",
            Some(glib::VariantTy::STRING),
            &sort.column.name().to_variant(),
        );
        column.connect_activate(clone!(
            #[weak(rename_to = view)]
            self,
            move |_, target| {
                if let Some(column) = target
                    .and_then(glib::Variant::str)
                    .and_then(Column::of_name)
                {
                    view.apply(view.sort().menu_column(column));
                }
            }
        ));
        let direction = gio::SimpleAction::new_stateful(
            "sort-direction",
            Some(glib::VariantTy::STRING),
            &sort.direction.name().to_variant(),
        );
        direction.connect_activate(clone!(
            #[weak(rename_to = view)]
            self,
            move |_, target| {
                if let Some(direction) = target
                    .and_then(glib::Variant::str)
                    .and_then(Direction::of_name)
                {
                    view.apply(view.sort().menu_direction(direction));
                }
            }
        ));
        let group = gio::SimpleActionGroup::new();
        group.add_action(&column);
        group.add_action(&direction);
        group
    }

    /// Sorts the table as the menu chose: through its headers, which then follow.
    fn apply(&self, sort: Sort) {
        self.imp().runs.sort_by_column(
            Some(&self.column_widget(sort.column)),
            sort_type(sort.direction),
        );
        self.set_sort(sort);
    }

    /// The headers changed the order: a header that starts Date starts it newest first.
    fn follow_headers(&self) {
        let imp = self.imp();
        let Some(sorter) = imp.runs.sorter().and_downcast::<gtk::ColumnViewSorter>() else {
            return;
        };
        let Some(primary) = sorter.primary_sort_column() else {
            return;
        };
        let Some(column) = Column::ALL
            .into_iter()
            .find(|column| self.column_widget(*column) == primary)
        else {
            return;
        };
        let direction = if sorter.primary_sort_order() == gtk::SortType::Descending {
            Direction::Descending
        } else {
            Direction::Ascending
        };
        let previous = self.sort();
        if column != previous.column && direction != column.first_direction() {
            imp.runs
                .sort_by_column(Some(&primary), sort_type(column.first_direction()));
            return;
        }
        self.set_sort(Sort { column, direction });
    }

    /// Applies `sort` to the table, the menu's actions, the button's icon and the headers.
    fn set_sort(&self, sort: Sort) {
        let imp = self.imp();
        let changed = imp.sort.replace(sort) != sort;
        if changed && let Some(sorter) = imp.sorter.get() {
            sorter.changed(gtk::SorterChange::Different);
        }
        if let Some(actions) = imp.actions.get() {
            for (name, state) in [
                ("sort-column", sort.column.name()),
                ("sort-direction", sort.direction.name()),
            ] {
                if let Some(action) = actions.lookup_action(name) {
                    action.change_state(&state.to_variant());
                }
            }
        }
        let ascending = sort.direction == Direction::Ascending;
        if imp.ascending.replace(ascending) != ascending {
            self.notify("ascending");
        }
        self.mark_headers();
    }

    /// Exposes the sort to assistive technology on each header (ascending, descending or none),
    /// which GTK's headers do not, and aligns "Errors" with its values.
    fn mark_headers(&self) {
        let imp = self.imp();
        let sort = self.sort();
        for header in descendants(imp.runs.upcast_ref())
            .into_iter()
            .filter(|widget| widget.accessible_role() == gtk::AccessibleRole::ColumnHeader)
        {
            let Some(label) = descendants(&header)
                .into_iter()
                .find_map(|widget| widget.downcast::<gtk::Label>().ok())
            else {
                continue;
            };
            let Some(column) = Column::ALL.into_iter().find(|column| {
                self.column_widget(*column).title().as_deref() == Some(label.label().as_str())
            }) else {
                continue;
            };
            let state = if column == sort.column {
                match sort.direction {
                    Direction::Ascending => gtk::AccessibleSort::Ascending,
                    Direction::Descending => gtk::AccessibleSort::Descending,
                }
            } else {
                gtk::AccessibleSort::None
            };
            header.update_property(&[gtk::accessible::Property::Sort(state)]);
            if column == Column::Errors
                && let Some(parent) = label.parent()
            {
                parent.set_halign(gtk::Align::End);
                label.set_xalign(1.0);
            }
        }
    }

    fn column_widget(&self, column: Column) -> gtk::ColumnViewColumn {
        let imp = self.imp();
        match column {
            Column::Date => imp.date_column.get(),
            Column::Title => imp.title_column.get(),
            Column::Duration => imp.duration_column.get(),
            Column::Verdict => imp.verdict_column.get(),
            Column::Errors => imp.errors_column.get(),
        }
    }

    /// Lists the history again, with the caption of "Keep Runs".
    fn reload(&self) {
        let imp = self.imp();
        let Some(app) = imp.app.upgrade() else {
            return;
        };
        let Some(history) = app.history().filter(|history| history.is_loaded()) else {
            return;
        };
        let rows = model::rows(&history.listed(), &time::now_local());
        let keep = imp
            .settings
            .get()
            .map(settings::keep_runs)
            .unwrap_or_default();
        imp.caption.set_label(&model::caption_of(rows.len(), keep));
        let empty = rows.is_empty();
        if let Some(store) = imp.store.get() {
            let items: Vec<glib::BoxedAnyObject> =
                rows.into_iter().map(glib::BoxedAnyObject::new).collect();
            store.splice(0, store.n_items(), &items);
        }
        imp.pages
            .set_visible_child_name(if empty { "empty" } else { "list" });
        if imp.empty.replace(empty) != empty {
            self.notify("empty");
        }
        self.mark_headers();
    }
}
