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

//! `StressSensorsView`: the Sensors view (ui.md, "Sensors view"). It reads the machine's facts
//! once a machine off the main thread, and draws its view model again on every sample while it is
//! shown: the groups are built again only when their rows change, and otherwise only their values
//! are set. Renaming, hiding, pinning and the derived power's removal edit the sensor settings
//! through the application, which writes them off the main thread.

use std::sync::{Arc, PoisonError};

use adw::{prelude::*, subclass::prelude::*};
use gtk::{gio, glib, glib::clone};
use machine::Snapshot;

use crate::{
    application::Application,
    conditions::Conditions,
    config,
    machine_source::MachineSource,
    run_view_model::map::MapFrame,
    sensors_view_model::{
        self as model, GroupView, Input, RowKind, RowView, SensorsView as View, Text,
    },
    settings,
    words::sensors as words,
};

/// The machine the view is drawn on: its source, its facts and its map.
#[derive(Clone, Debug)]
struct Machine {
    source: Arc<MachineSource>,
    snapshot: Arc<Snapshot>,
    map: Arc<MapFrame>,
}

/// What decides a group's widgets: when it is the same, only the values are set.
#[derive(Clone, Debug, PartialEq, Eq)]
struct GroupShape {
    key: String,
    title: String,
    caption: String,
    zero: Option<(String, bool)>,
    rows: Vec<RowShape>,
}

/// What decides a row's widgets.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RowShape {
    target: Option<machine::sensors::SensorId>,
    name: String,
    subtitle: String,
    limit: Text,
    pinned: bool,
    hidden: bool,
    renamed: bool,
    tooltip: Option<String>,
}

impl GroupShape {
    fn of(group: &GroupView) -> Self {
        Self {
            key: group.key.clone(),
            title: group.title.clone(),
            caption: group.caption.clone(),
            zero: group
                .zero
                .as_ref()
                .map(|zero| (zero.text.clone(), zero.open)),
            rows: rows_of(group)
                .map(|row| RowShape {
                    target: row.target.as_ref().map(|target| target.id().clone()),
                    name: row.name.clone(),
                    subtitle: row.subtitle.clone(),
                    limit: row.limit.clone(),
                    pinned: row.pinned,
                    hidden: row.hidden,
                    renamed: row.renamed,
                    tooltip: row.tooltip.clone(),
                })
                .collect(),
        }
    }
}

/// A group's rows, its fans at zero while open last.
fn rows_of(group: &GroupView) -> impl Iterator<Item = &RowView> {
    group
        .rows
        .iter()
        .chain(group.zero.iter().flat_map(|zero| zero.rows.iter()))
}

/// The labels of a row whose values change from sample to sample.
#[derive(Clone, Debug)]
struct RowWidgets {
    now: gtk::Label,
    minimum: gtk::Label,
    average: gtk::Label,
    maximum: gtk::Label,
    narrow: gtk::Label,
}

/// The columns that leave in a narrow window, with their headers.
#[derive(Clone, Debug, Default)]
struct WideColumns(Vec<gtk::Widget>);

mod imp {
    use std::{
        cell::{Cell, OnceCell, RefCell},
        collections::BTreeSet,
    };

    use adw::subclass::prelude::*;
    use gtk::{gio, glib, prelude::*};

    use super::{GroupShape, Machine, RowWidgets, WideColumns};
    use crate::{
        application::Application,
        sensors_view_model::{FactRow, RowView, SensorsView as View},
        widgets::{CpuMap, PinnedGraph},
    };

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/com/leinardi/Cautes/ui/sensors-view.ui")]
    pub struct SensorsView {
        #[template_child]
        pub(super) pages: TemplateChild<gtk::Stack>,
        #[template_child]
        pub(super) loading_spinner: TemplateChild<gtk::Spinner>,
        #[template_child]
        pub(super) derived_set_up: TemplateChild<gtk::Button>,
        #[template_child]
        pub(super) empty: TemplateChild<adw::StatusPage>,
        #[template_child]
        pub(super) pinned_card: TemplateChild<gtk::Box>,
        #[template_child]
        pub(super) pinned_graph: TemplateChild<PinnedGraph>,
        #[template_child]
        pub(super) pinned_bar: TemplateChild<gtk::Box>,
        #[template_child]
        pub(super) pinned_ranges: TemplateChild<adw::ToggleGroup>,
        #[template_child]
        pub(super) pinned_caption: TemplateChild<gtk::Label>,
        /// How far back the pinned graph goes: the setting, or the user's choice where the
        /// setting cannot be written.
        pub(super) pinned_range: Cell<crate::words::sensors::PinnedRange>,
        #[template_child]
        pub(super) hint: TemplateChild<gtk::Box>,
        #[template_child]
        pub(super) processor_map: TemplateChild<CpuMap>,
        #[template_child]
        pub(super) facts: TemplateChild<gtk::Box>,
        #[template_child]
        pub(super) derived_separator: TemplateChild<gtk::Separator>,
        #[template_child]
        pub(super) derived_offer: TemplateChild<gtk::Box>,
        #[template_child]
        pub(super) derived_heading: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) derived_caption: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) captions: TemplateChild<gtk::Box>,
        #[template_child]
        pub(super) statistics: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) hidden_caption: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) groups: TemplateChild<gtk::Box>,
        /// "show-hidden": "Show Hidden Sensors", one setting for the whole window, for the
        /// session.
        pub(super) show_hidden: Cell<bool>,
        /// "has-sensors", read-only: the machine has a sensor, so the header buttons are shown.
        pub(super) has_sensors: Cell<bool>,
        /// "narrow": only "Sensor", "Now" and the actions remain as columns.
        pub(super) narrow: Cell<bool>,
        pub(super) app: glib::WeakRef<Application>,
        pub(super) machine: RefCell<Option<Machine>>,
        /// A read of the machine's facts is under way.
        pub(super) reading: Cell<bool>,
        /// The machine shown has been drawn with its sensors once: the view no longer goes back to
        /// its loading page.
        pub(super) ready: Cell<bool>,
        /// "Set Up…" of the derived power, which shows a spinner while its dialog waits.
        pub(super) derived_busy: OnceCell<crate::widgets::BusyButton>,
        /// The groups whose fans at zero are shown, for the session.
        pub(super) open_fans: RefCell<BTreeSet<String>>,
        pub(super) shape: RefCell<Option<Vec<GroupShape>>>,
        pub(super) rows: RefCell<Vec<RowWidgets>>,
        pub(super) wide: RefCell<WideColumns>,
        /// The rows the menus and the pin toggles act on, by the index of their actions.
        pub(super) targets: RefCell<Vec<RowView>>,
        pub(super) facts_shown: RefCell<Vec<FactRow>>,
        /// The handlers on the conditions, which outlive the view.
        pub(super) handlers: RefCell<Vec<(glib::WeakRef<glib::Object>, glib::SignalHandlerId)>>,
        pub(super) settings: OnceCell<gio::Settings>,
        /// The last view drawn, for the checks.
        pub(super) view: RefCell<Option<View>>,
        /// Where the demo's capture scrolled the view last: the target, the frames that found it,
        /// the last of them.
        pub(super) scrolled_to: Cell<Option<(f64, u32, i64)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SensorsView {
        const NAME: &'static str = "StressSensorsView";
        type Type = super::SensorsView;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            CpuMap::ensure_type();
            PinnedGraph::ensure_type();
            klass.bind_template();
            let index = Some(glib::VariantTy::UINT32);
            klass.install_action("sensors.pin", index, |view, _, target| {
                if let Some(index) = target.and_then(glib::Variant::get::<u32>) {
                    view.toggle_pin(index);
                }
            });
            klass.install_action("sensors.rename", index, |view, _, target| {
                if let Some(index) = target.and_then(glib::Variant::get::<u32>) {
                    view.ask_rename(index);
                }
            });
            klass.install_action("sensors.hide", index, |view, _, target| {
                if let Some(index) = target.and_then(glib::Variant::get::<u32>) {
                    view.toggle_hidden(index);
                }
            });
            klass.install_action("sensors.restore-name", index, |view, _, target| {
                if let Some(index) = target.and_then(glib::Variant::get::<u32>) {
                    view.restore_name(index);
                }
            });
            klass.install_action("sensors.remove-derived", None, |view, _, _| {
                view.remove_derived();
            });
            klass.install_action(
                "sensors.toggle-fans",
                Some(glib::VariantTy::STRING),
                |view, _, target| {
                    if let Some(key) = target.and_then(glib::Variant::str) {
                        view.toggle_fans(key);
                    }
                },
            );
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for SensorsView {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: std::sync::LazyLock<Vec<glib::ParamSpec>> =
                std::sync::LazyLock::new(|| {
                    vec![
                        glib::ParamSpecBoolean::builder("show-hidden")
                            .explicit_notify()
                            .build(),
                        glib::ParamSpecBoolean::builder("has-sensors")
                            .read_only()
                            .build(),
                        glib::ParamSpecBoolean::builder("narrow")
                            .explicit_notify()
                            .build(),
                    ]
                });
            PROPERTIES.as_ref()
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            let value = value.get().unwrap_or_default();
            match pspec.name() {
                "show-hidden" => self.obj().set_show_hidden(value),
                "narrow" => self.obj().set_narrow(value),
                _ => {}
            }
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "show-hidden" => self.show_hidden.get().to_value(),
                "has-sensors" => self.has_sensors.get().to_value(),
                "narrow" => self.narrow.get().to_value(),
                _ => glib::Value::from_type(pspec.value_type()),
            }
        }

        fn constructed(&self) {
            self.parent_constructed();
            self.processor_map.set_bare();
        }

        fn dispose(&self) {
            for (object, handler) in self.handlers.take() {
                if let Some(object) = object.upgrade() {
                    object.disconnect(handler);
                }
            }
        }
    }

    impl WidgetImpl for SensorsView {
        fn map(&self) {
            self.parent_map();
            self.obj().refresh();
        }
    }

    impl BinImpl for SensorsView {}
}

glib::wrapper! {
    pub struct SensorsView(ObjectSubclass<imp::SensorsView>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for SensorsView {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl SensorsView {
    /// Turns "Show Hidden Sensors" on or off.
    pub(crate) fn set_show_hidden(&self, show: bool) {
        if self.imp().show_hidden.replace(show) != show {
            self.notify("show-hidden");
            self.refresh();
        }
    }

    /// Whether the machine has a sensor.
    pub(crate) fn has_sensors(&self) -> bool {
        self.imp().has_sensors.get()
    }

    /// Lays the view out for a narrow window, or a wide one.
    pub(crate) fn set_narrow(&self, narrow: bool) {
        if self.imp().narrow.replace(narrow) != narrow {
            self.notify("narrow");
            self.show_narrow();
        }
    }

    /// Follows `app`'s machine, samples and temperature unit.
    pub(crate) fn bind(&self, app: &Application) {
        let imp = self.imp();
        imp.app.set(Some(app));
        imp.empty.set_title(&words::empty_title());
        imp.empty.set_description(Some(&words::empty_description()));
        imp.derived_heading.set_label(&words::power_not_measured());
        imp.derived_caption.set_label(&words::derived_offer());
        crate::widgets::spin_while_animated(&imp.loading_spinner);
        imp.derived_busy
            .set(crate::widgets::BusyButton::new(&imp.derived_set_up))
            .ok();
        if let Some(conditions) = app.conditions() {
            let changed = conditions.connect_local(
                "changed",
                false,
                clone!(
                    #[weak(rename_to = view)]
                    self,
                    #[upgrade_or]
                    None,
                    move |_| {
                        view.refresh();
                        None
                    }
                ),
            );
            // The last view was of another machine.
            let source_changed = conditions.connect_local(
                "source-changed",
                false,
                clone!(
                    #[weak(rename_to = view)]
                    self,
                    #[upgrade_or]
                    None,
                    move |_| {
                        view.imp().view.replace(None);
                        None
                    }
                ),
            );
            let object: &glib::Object = conditions.upcast_ref();
            imp.handlers.borrow_mut().extend([
                (object.downgrade(), changed),
                (object.downgrade(), source_changed),
            ]);
        }
        let settings = gio::Settings::new(config::APP_ID);
        settings.connect_changed(
            Some(settings::TEMPERATURE_UNIT),
            clone!(
                #[weak(rename_to = view)]
                self,
                move |_, _| view.refresh()
            ),
        );
        settings.connect_changed(
            Some(settings::PINNED_SENSORS_RANGE),
            clone!(
                #[weak(rename_to = view)]
                self,
                move |settings, _| view.show_range(settings::pinned_range(settings))
            ),
        );
        self.setup_ranges(settings::pinned_range(&settings));
        imp.settings.set(settings).ok();
        self.refresh();
    }

    /// The switch of the pinned graph's range, on `range`.
    fn setup_ranges(&self, range: crate::words::sensors::PinnedRange) {
        let imp = self.imp();
        imp.pinned_ranges
            .update_property(&[gtk::accessible::Property::Label(
                &crate::words::run::graph::range_switch(),
            )]);
        for each in crate::words::sensors::PinnedRange::ALL {
            imp.pinned_ranges.add(
                adw::Toggle::builder()
                    .name(settings::pinned_range_name(each))
                    .label(words::pinned_range(each))
                    .build(),
            );
        }
        imp.pinned_range.set(range);
        imp.pinned_ranges
            .set_active_name(Some(settings::pinned_range_name(range)));
        imp.pinned_ranges.connect_active_name_notify(clone!(
            #[weak(rename_to = view)]
            self,
            move |group| {
                let Some(range) = group
                    .active_name()
                    .as_deref()
                    .and_then(settings::pinned_range_named)
                else {
                    return;
                };
                view.choose_range(range);
            }
        ));
    }

    /// The user chose `range`: remembered, and shown.
    fn choose_range(&self, range: crate::words::sensors::PinnedRange) {
        let imp = self.imp();
        if imp.pinned_range.get() == range {
            return;
        }
        if let Some(settings) = imp.settings.get()
            && let Err(error) = settings::set_pinned_range(settings, range)
        {
            tracing::warn!("The range of the pinned sensors graph cannot be saved: {error}");
        }
        self.show_range(range);
    }

    /// Shows the pinned graph over `range`.
    fn show_range(&self, range: crate::words::sensors::PinnedRange) {
        let imp = self.imp();
        if imp.pinned_range.replace(range) == range {
            return;
        }
        imp.pinned_ranges
            .set_active_name(Some(settings::pinned_range_name(range)));
        self.refresh();
    }

    /// Chooses the pinned graph's range named `name` as the user would, for the checks.
    #[cfg(test)]
    pub(crate) fn choose_pinned_range(&self, name: &str) {
        self.imp().pinned_ranges.set_active_name(Some(name));
    }

    fn app(&self) -> Option<Application> {
        self.imp().app.upgrade()
    }

    /// The machine shown, once its facts are read; a read is started for a new machine, which the
    /// views share (`MachineReads`).
    fn machine(&self, conditions: &Conditions, source: &Arc<MachineSource>) -> Option<Machine> {
        let imp = self.imp();
        if let Some(machine) = imp.machine.borrow().as_ref()
            && Arc::ptr_eq(&machine.source, source)
        {
            return Some(machine.clone());
        }
        let reads = conditions.reads();
        if let Some(snapshot) = reads.snapshot_read(source) {
            let machine = Machine {
                source: Arc::clone(source),
                map: Arc::new(MapFrame::new(&snapshot)),
                snapshot,
            };
            imp.ready.set(false);
            imp.machine.replace(Some(machine.clone()));
            return Some(machine);
        }
        if imp.reading.replace(true) {
            return None;
        }
        let source = Arc::clone(source);
        glib::spawn_future_local(clone!(
            #[weak(rename_to = view)]
            self,
            async move {
                let read = Arc::clone(&source);
                let read = gio::spawn_blocking(move || {
                    let snapshot = reads.snapshot(&read);
                    let map = MapFrame::new(&snapshot);
                    (snapshot, Arc::new(map))
                })
                .await;
                view.imp().reading.set(false);
                let Ok((snapshot, map)) = read else {
                    tracing::error!("Reading the machine for the Sensors view panicked");
                    return;
                };
                view.imp().ready.set(false);
                view.imp().machine.replace(Some(Machine {
                    source,
                    snapshot,
                    map,
                }));
                view.refresh();
            }
        ));
        None
    }

    /// Draws the view again from the machine, the feed and the settings, while it is shown.
    pub(crate) fn refresh(&self) {
        if !self.is_mapped() {
            return;
        }
        let Some(app) = self.app() else {
            return;
        };
        let Some(conditions) = app.conditions() else {
            return;
        };
        let Some(source) = conditions.source() else {
            return;
        };
        let imp = self.imp();
        let Some(machine) = self.machine(conditions, &source) else {
            imp.pages.set_visible_child_name("loading");
            return;
        };
        // The sensors are drawn once the first sample of them has come, if one is coming: until
        // then the view would say there are none (ui.md, "Loading").
        let sampled = conditions
            .sensor_feed()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .latest()
            .is_some();
        if !imp.ready.get() && !sampled && conditions.samples_expected() {
            imp.pages.set_visible_child_name("loading");
            return;
        }
        imp.ready.set(true);
        imp.pages.set_visible_child_name("content");
        let settings = app.sensor_settings().unwrap_or_default();
        let unit = imp
            .settings
            .get()
            .map(settings::temperature_unit)
            .unwrap_or_default();
        let gathered = conditions.gathered();
        let open_fans = imp.open_fans.borrow().clone();
        let feed = conditions.sensor_feed();
        let view = {
            let feed = feed.lock().unwrap_or_else(PoisonError::into_inner);
            model::sensors_view(&Input {
                snapshot: &machine.snapshot,
                map: &machine.map,
                feed: &feed,
                settings: &settings,
                unit,
                range: imp.pinned_range.get(),
                show_hidden: imp.show_hidden.get(),
                open_fans: &open_fans,
                power_saver: gathered.power_saver,
                power: gathered.power.as_ref(),
            })
        };
        self.show(&view, &machine, unit);
        imp.view.replace(Some(view));
    }

    fn show(&self, view: &View, machine: &Machine, unit: crate::words::format::TemperatureUnit) {
        let imp = self.imp();
        if imp.has_sensors.replace(view.has_sensors) != view.has_sensors {
            self.notify("has-sensors");
        }
        imp.empty.set_visible(!view.has_sensors);
        imp.pinned_card.set_visible(!view.pinned.is_empty());
        imp.pinned_graph.set_panels(
            view.pinned.clone(),
            view.pinned_time,
            unit,
            &view.pinned_label,
        );
        if imp.pinned_caption.label() != view.pinned_caption {
            imp.pinned_caption.set_label(&view.pinned_caption);
        }
        imp.hint.set_visible(view.hint);
        imp.processor_map
            .set_map(Some((&machine.map, &view.processor.map)));
        self.show_facts(&view.processor.facts);
        imp.derived_separator
            .set_visible(view.processor.offer_derived);
        imp.derived_offer.set_visible(view.processor.offer_derived);
        imp.captions.set_visible(view.has_sensors);
        imp.statistics.set_label(&view.statistics);
        imp.hidden_caption
            .set_label(view.hidden.as_deref().unwrap_or_default());
        imp.hidden_caption.set_visible(view.hidden.is_some());
        let shape: Vec<GroupShape> = view.groups.iter().map(GroupShape::of).collect();
        if imp.shape.borrow().as_ref() == Some(&shape) {
            self.update_values(&view.groups);
        } else {
            self.build_groups(&view.groups);
            imp.shape.replace(Some(shape));
        }
    }

    fn show_facts(&self, facts: &[model::FactRow]) {
        let imp = self.imp();
        if imp.facts_shown.borrow().as_slice() == facts {
            return;
        }
        while let Some(child) = imp.facts.first_child() {
            imp.facts.remove(&child);
        }
        for fact in facts {
            let row = gtk::Box::builder()
                .spacing(12)
                .orientation(self.facts_orientation())
                .build();
            row.append(
                &gtk::Label::builder()
                    .label(words::fact_label(fact.fact))
                    .xalign(0.0)
                    .width_request(160)
                    .css_classes(["dim-label"])
                    .build(),
            );
            row.append(&value_label(&fact.value, 0.0, &[]));
            imp.facts.append(&row);
        }
        imp.facts_shown.replace(facts.to_vec());
    }

    fn facts_orientation(&self) -> gtk::Orientation {
        if self.imp().narrow.get() {
            gtk::Orientation::Vertical
        } else {
            gtk::Orientation::Horizontal
        }
    }

    /// The groups and their rows, built again.
    fn build_groups(&self, groups: &[GroupView]) {
        let imp = self.imp();
        while let Some(child) = imp.groups.first_child() {
            imp.groups.remove(&child);
        }
        let mut targets = Vec::new();
        let mut rows = Vec::new();
        let mut wide = WideColumns::default();
        for group in groups {
            imp.groups
                .append(&Self::group_box(group, &mut targets, &mut rows, &mut wide));
        }
        imp.targets.replace(targets);
        imp.rows.replace(rows);
        imp.wide.replace(wide);
        self.show_narrow();
    }

    fn group_box(
        group: &GroupView,
        targets: &mut Vec<RowView>,
        rows: &mut Vec<RowWidgets>,
        wide: &mut WideColumns,
    ) -> gtk::Box {
        let container = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .accessible_role(gtk::AccessibleRole::Group)
            .build();
        container.update_property(&[gtk::accessible::Property::Label(&group.title)]);
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        header.append(
            &gtk::Label::builder()
                .label(&group.title)
                .xalign(0.0)
                .css_classes(["heading"])
                .build(),
        );
        header.append(
            &gtk::Label::builder()
                .label(&group.caption)
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(["caption", "dim-label"])
                .build(),
        );
        container.append(&header);
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list", "sensors-table"])
            .build();
        // One size group a column, so that the columns line up from row to row.
        let columns: Vec<gtk::SizeGroup> = (0..6)
            .map(|_| gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal))
            .collect();
        list.append(&header_row(&columns, wide));
        for row in &group.rows {
            list.append(&Self::row_widget(row, &columns, targets, rows, wide));
        }
        if let Some(zero) = &group.zero {
            list.append(&zero_row(&group.key, &zero.text, zero.open));
            for row in &zero.rows {
                list.append(&Self::row_widget(row, &columns, targets, rows, wide));
            }
        }
        container.append(&list);
        container
    }

    fn row_widget(
        row: &RowView,
        columns: &[gtk::SizeGroup],
        targets: &mut Vec<RowView>,
        rows: &mut Vec<RowWidgets>,
        wide: &mut WideColumns,
    ) -> gtk::ListBoxRow {
        let line = gtk::Box::builder()
            .spacing(12)
            .css_classes(["sensor-row"])
            .build();
        if row.pinned {
            line.add_css_class("pinned");
        }
        if row.hidden {
            line.add_css_class("hidden-sensor");
        }
        let names = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .hexpand(true)
            .valign(gtk::Align::Center)
            .build();
        names.append(
            &gtk::Label::builder()
                .label(&row.name)
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build(),
        );
        names.append(
            &gtk::Label::builder()
                .label(&row.subtitle)
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .css_classes(["caption", "dim-label"])
                .build(),
        );
        let narrow = gtk::Label::builder()
            .label(&row.narrow)
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .visible(false)
            .css_classes(["caption", "dim-label", "numeric"])
            .build();
        names.append(&narrow);
        line.append(&names);
        let now = value_label(&row.now, 1.0, &["numeric"]);
        columns[0].add_widget(&now);
        line.append(&now);
        let statistic = |text: &str, column: &gtk::SizeGroup| {
            let label = gtk::Label::builder()
                .label(text)
                .xalign(1.0)
                .css_classes(["numeric", "dim-label"])
                .build();
            column.add_widget(&label);
            label
        };
        let minimum = statistic(&row.minimum, &columns[1]);
        let average = statistic(&row.average, &columns[2]);
        let maximum = statistic(&row.maximum, &columns[3]);
        let limit = value_label(&row.limit, 1.0, &["numeric", "dim-label"]);
        columns[4].add_widget(&limit);
        for label in [&minimum, &average, &maximum, &limit] {
            line.append(label);
            wide.0.push(label.clone().upcast());
        }
        let actions = actions_box(row, targets);
        columns[5].add_widget(&actions);
        if row.target.is_none()
            && let Some(tooltip) = &row.tooltip
        {
            line.set_tooltip_text(Some(tooltip));
        }
        line.append(&actions);
        rows.push(RowWidgets {
            now,
            minimum,
            average,
            maximum,
            narrow,
        });
        gtk::ListBoxRow::builder()
            .activatable(false)
            .focusable(false)
            .child(&line)
            .build()
    }
}

/// A row's pin toggle and menu, acting on its index among `targets`; none for a row Cautes cannot
/// tell from another.
fn actions_box(row: &RowView, targets: &mut Vec<RowView>) -> gtk::Box {
    let actions = gtk::Box::builder()
        .spacing(2)
        .valign(gtk::Align::Center)
        .build();
    if row.target.is_none() {
        return actions;
    }
    let index = u32::try_from(targets.len()).unwrap_or(u32::MAX);
    targets.push(row.clone());
    // The toggle shows the settings' state: the action changes it, and the rows are built again
    // with the new state.
    let pin = gtk::ToggleButton::builder()
        .icon_name("view-pin-symbolic")
        .active(row.pinned)
        .tooltip_text(words::pin_tooltip(row.pinned))
        .action_name("sensors.pin")
        .action_target(&index.to_variant())
        .css_classes(["flat"])
        .build();
    pin.update_property(&[gtk::accessible::Property::Label(&words::pin_tooltip(
        row.pinned,
    ))]);
    actions.append(&pin);
    let menu = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .tooltip_text(gettextrs::gettext("Sensor Menu"))
        .menu_model(&row_menu(row, index))
        .css_classes(["flat"])
        .build();
    menu.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
        "Sensor Menu",
    ))]);
    actions.append(&menu);
    actions
}

impl SensorsView {
    /// Sets each row's values, the rows unchanged.
    fn update_values(&self, groups: &[GroupView]) {
        let widgets = self.imp().rows.borrow();
        let rows = groups.iter().flat_map(rows_of);
        for (row, widgets) in rows.zip(widgets.iter()) {
            set_value(&widgets.now, &row.now, true);
            widgets.minimum.set_label(&row.minimum);
            widgets.average.set_label(&row.average);
            widgets.maximum.set_label(&row.maximum);
            widgets.narrow.set_label(&row.narrow);
        }
    }

    /// Lays the rows and the facts out for the window's width.
    fn show_narrow(&self) {
        let imp = self.imp();
        let narrow = imp.narrow.get();
        imp.pinned_graph.set_narrow(narrow);
        imp.pinned_bar.set_orientation(if narrow {
            gtk::Orientation::Vertical
        } else {
            gtk::Orientation::Horizontal
        });
        for widget in &imp.wide.borrow().0 {
            widget.set_visible(!narrow);
        }
        for row in imp.rows.borrow().iter() {
            row.narrow.set_visible(narrow);
        }
        let orientation = self.facts_orientation();
        let mut child = imp.facts.first_child();
        while let Some(row) = child {
            if let Some(row) = row.downcast_ref::<gtk::Box>() {
                row.set_orientation(orientation);
            }
            child = row.next_sibling();
        }
    }

    fn target(&self, index: u32) -> Option<RowView> {
        self.imp()
            .targets
            .borrow()
            .get(usize::try_from(index).ok()?)
            .cloned()
    }

    fn edit<R>(
        &self,
        change: impl FnOnce(&mut crate::sensor_settings::SensorSettings) -> R,
    ) -> Option<R> {
        let result = self.app()?.edit_sensor_settings(change);
        self.refresh();
        result
    }

    /// Pins the row's sensor at the end of the list, or unpins it.
    fn toggle_pin(&self, index: u32) {
        let Some(RowView {
            target: Some(target),
            ..
        }) = self.target(index)
        else {
            return;
        };
        self.edit(|settings| {
            if !settings.unpin(target.id()) {
                settings.pin(&target);
            }
        });
    }

    /// Hides the row's sensor with a toast that undoes it, or shows a hidden one.
    fn toggle_hidden(&self, index: u32) {
        let Some(RowView {
            target: Some(target),
            hidden,
            ..
        }) = self.target(index)
        else {
            return;
        };
        if hidden {
            self.edit(|settings| settings.show(&target));
            return;
        }
        let Some(hidden) = self.edit(|settings| settings.hide(&target)) else {
            return;
        };
        let toast = adw::Toast::builder()
            .title(words::hidden_toast(hidden.unpinned()))
            .button_label(gettextrs::gettext("Undo"))
            .build();
        let undo = std::cell::RefCell::new(Some(hidden));
        toast.connect_button_clicked(clone!(
            #[weak(rename_to = view)]
            self,
            move |_| {
                if let Some(hidden) = undo.take() {
                    view.edit(|settings| settings.undo_hide(hidden));
                }
            }
        ));
        self.add_toast(toast);
    }

    fn restore_name(&self, index: u32) {
        if let Some(RowView {
            target: Some(target),
            ..
        }) = self.target(index)
        {
            self.edit(|settings| settings.rename(&target, ""));
        }
    }

    /// The dialog "Rename Sensor".
    fn ask_rename(&self, index: u32) {
        let Some(row) = self.target(index) else {
            return;
        };
        let Some(target) = row.target.clone() else {
            return;
        };
        let dialog = adw::AlertDialog::new(
            Some(&gettextrs::gettext("Rename Sensor")),
            Some(&row.rename_body),
        );
        let entry = gtk::Entry::builder()
            .text(&row.name)
            .activates_default(true)
            .build();
        entry.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
            "Sensor name",
        ))]);
        dialog.set_extra_child(Some(&entry));
        dialog.add_response("cancel", &gettextrs::gettext("Cancel"));
        dialog.add_response("rename", &gettextrs::gettext("Rename"));
        dialog.set_response_appearance("rename", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("rename"));
        dialog.set_close_response("cancel");
        dialog.connect_response(
            None,
            clone!(
                #[weak(rename_to = view)]
                self,
                #[weak]
                entry,
                move |_, response| {
                    if response == "rename" {
                        let name = entry.text();
                        view.edit(|settings| settings.rename(&target, &name));
                    }
                }
            ),
        );
        dialog.present(Some(self));
    }

    /// "Remove": turns the derived power off.
    fn remove_derived(&self) {
        self.edit(crate::sensor_settings::SensorSettings::turn_off_derived);
        self.add_toast(adw::Toast::new(&words::derived_off()));
    }

    /// "Show" or "Hide" of a device's fans at zero.
    fn toggle_fans(&self, key: &str) {
        {
            let mut open = self.imp().open_fans.borrow_mut();
            if !open.remove(key) {
                open.insert(key.to_owned());
            }
        }
        self.refresh();
    }

    /// "Reset Minimum, Average and Maximum".
    pub(crate) fn reset_statistics(&self) {
        if let Some(conditions) = self.app().as_ref().and_then(Application::conditions) {
            conditions.reset_statistics();
        }
        self.add_toast(adw::Toast::new(&words::statistics_reset()));
    }

    fn add_toast(&self, toast: adw::Toast) {
        if let Some(window) = self.root().and_downcast::<crate::window::Window>() {
            window.add_toast(toast);
        }
    }

    /// The last view drawn, for the checks.
    #[cfg(test)]
    pub(crate) fn view(&self) -> Option<View> {
        self.imp().view.borrow().clone()
    }

    /// The index of the first row named `name`: the target of its menu's actions, for the demo.
    pub(crate) fn row_index(&self, name: &str) -> Option<u32> {
        self.row_where(|row| row.name == name)
    }

    /// The index of the derived power's row, while it is set up, for the demo.
    pub(crate) fn derived_row_index(&self) -> Option<u32> {
        self.row_where(|row| row.kind == RowKind::Derived)
    }

    fn row_where(&self, found: impl Fn(&RowView) -> bool) -> Option<u32> {
        let targets = self.imp().targets.borrow();
        let index = targets.iter().position(found)?;
        u32::try_from(index).ok()
    }

    /// Scrolls the view to `target`, for the demo's capture; true once it is there and the last
    /// [`SETTLED_FRAMES`] frames found the same place, as the run view's scroll
    /// (`TestView::scroll_run_view`).
    pub(crate) fn scroll_to(&self, target: ScrollTarget<'_>) -> bool {
        let imp = self.imp();
        let Some(scrolled) = imp
            .groups
            .ancestor(gtk::ScrolledWindow::static_type())
            .and_downcast::<gtk::ScrolledWindow>()
        else {
            return false;
        };
        let policy = if target == ScrollTarget::Top {
            gtk::PolicyType::Automatic
        } else {
            gtk::PolicyType::External
        };
        // Setting the policy queues a new layout even when it is the same.
        if scrolled.policy().1 != policy {
            scrolled.set_vscrollbar_policy(policy);
        }
        let adjustment = scrolled.vadjustment();
        let end = (adjustment.upper() - adjustment.page_size()).max(0.0);
        let row = match target {
            ScrollTarget::Top => return self.settle_scroll(&adjustment, 0.0),
            // A row, or one of the fans at zero while they are shown, below their summary.
            ScrollTarget::Row(name) => self.list_row(|group| {
                group
                    .rows
                    .iter()
                    .position(|row| row.name == name)
                    .map(|index| index + 1)
                    .or_else(|| {
                        let zero = group.zero.as_ref()?;
                        zero.rows
                            .iter()
                            .position(|row| row.name == name)
                            .map(|index| group.rows.len() + 2 + index)
                    })
            }),
            ScrollTarget::DerivedPower => self.list_row(|group| {
                group
                    .rows
                    .iter()
                    .position(|row| row.kind == RowKind::Derived)
                    .map(|index| index + 1)
            }),
            ScrollTarget::FansAtZero => {
                self.list_row(|group| group.zero.as_ref().map(|_| group.rows.len() + 1))
            }
        };
        let Some(row) = row.filter(|row| row.height() > 0) else {
            return false;
        };
        // The content inside the viewport, which scrolls with it: a point on the viewport itself
        // moves as the view scrolls.
        let Some(content) =
            scrolled
                .child()
                .and_then(|child| match child.downcast::<gtk::Viewport>() {
                    Ok(viewport) => viewport.child(),
                    Err(child) => Some(child),
                })
        else {
            return false;
        };
        let Some(point) = row.compute_point(&content, &gtk::graphene::Point::zero()) else {
            return false;
        };
        // The row a third of the way down, with the rows above it for context.
        let target = f64::from(point.y()) - adjustment.page_size() / 3.0;
        self.settle_scroll(&adjustment, target.clamp(0.0, end))
    }

    /// The row of the list of the first group for which `index` gives one: its index in the
    /// group's list, whose first row is the header.
    fn list_row(&self, index: impl Fn(&GroupView) -> Option<usize>) -> Option<gtk::ListBoxRow> {
        let imp = self.imp();
        let (group, row) = imp
            .view
            .borrow()
            .as_ref()?
            .groups
            .iter()
            .enumerate()
            .find_map(|(position, group)| index(group).map(|row| (position, row)))?;
        let mut child = imp.groups.first_child();
        for _ in 0..group {
            child = child.and_then(|child| child.next_sibling());
        }
        child?
            .last_child()
            .and_downcast::<gtk::ListBox>()?
            .row_at_index(i32::try_from(row).ok()?)
    }

    /// Scrolls `adjustment` to `target`; true once it is there and the last [`SETTLED_FRAMES`]
    /// frames found the same target.
    fn settle_scroll(&self, adjustment: &gtk::Adjustment, target: f64) -> bool {
        let frame = self.frame_clock().map_or(0, |clock| clock.frame_counter());
        let scrolled_to = &self.imp().scrolled_to;
        let frames = match scrolled_to.get() {
            Some((last, frames, last_frame)) if (last - target).abs() <= 0.5 => {
                if frame == last_frame {
                    frames
                } else {
                    frames + 1
                }
            }
            Some(_) | None => 1,
        };
        scrolled_to.set(Some((target, frames, frame)));
        self.queue_draw();
        if (adjustment.value() - target).abs() > 0.5 {
            adjustment.set_value(target);
            return false;
        }
        frames >= SETTLED_FRAMES
    }

    /// Whether the view has drawn the machine of `source`, for the demo's capture.
    pub(crate) fn shows(&self, source: &Arc<MachineSource>) -> bool {
        let imp = self.imp();
        imp.view.borrow().is_some()
            && imp
                .machine
                .borrow()
                .as_ref()
                .is_some_and(|machine| Arc::ptr_eq(&machine.source, source))
    }

    /// Shows the fans at zero of every device that has some ("Show"), or of none, for the demo's
    /// capture; whether the view drawn already showed them so. Showing needs a view drawn with
    /// such a device.
    pub(crate) fn show_fans_at_zero(&self, shown: bool) -> bool {
        let imp = self.imp();
        let keys: std::collections::BTreeSet<String> = if shown {
            let view = imp.view.borrow();
            let Some(view) = view.as_ref() else {
                return false;
            };
            let keys: std::collections::BTreeSet<String> = view
                .groups
                .iter()
                .filter(|group| group.zero.is_some())
                .map(|group| group.key.clone())
                .collect();
            if keys.is_empty() {
                return false;
            }
            keys
        } else {
            std::collections::BTreeSet::new()
        };
        if *imp.open_fans.borrow() == keys {
            return true;
        }
        imp.open_fans.replace(keys);
        self.refresh();
        false
    }
}

/// How many frames in a row have to find the view at its scroll target before a shot is taken.
const SETTLED_FRAMES: u32 = 4;

/// Where the demo's capture scrolls the view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScrollTarget<'name> {
    /// Its top.
    Top,
    /// The first row named so.
    Row(&'name str),
    /// The summary of the first device's fans at zero.
    FansAtZero,
    /// The derived power's row, while it is set up.
    DerivedPower,
}

/// A label of `text`, in the placeholder style when it says why there is no value.
fn value_label(text: &Text, xalign: f32, classes: &[&str]) -> gtk::Label {
    let label = gtk::Label::builder().xalign(xalign).build();
    for class in classes {
        label.add_css_class(class);
    }
    set_value(&label, text, classes.contains(&"numeric"));
    label
}

/// Shows `text` in `label`: a placeholder in its own style, a value in the monospace digits of
/// a `numeric` column.
fn set_value(label: &gtk::Label, text: &Text, numeric: bool) {
    label.set_label(&text.label);
    label.set_tooltip_text(text.tooltip.as_deref());
    if text.placeholder {
        label.add_css_class("placeholder");
        label.remove_css_class("numeric");
    } else {
        label.remove_css_class("placeholder");
        if numeric {
            label.add_css_class("numeric");
        }
    }
}

/// The column headers of a table.
fn header_row(columns: &[gtk::SizeGroup], wide: &mut WideColumns) -> gtk::ListBoxRow {
    let line = gtk::Box::builder()
        .spacing(12)
        .css_classes(["sensor-row"])
        .build();
    let header = |text: String, xalign: f32| {
        gtk::Label::builder()
            .label(text)
            .xalign(xalign)
            .css_classes(["caption-heading", "dim-label"])
            .build()
    };
    let sensor = header(gettextrs::gettext("Sensor"), 0.0);
    sensor.set_hexpand(true);
    line.append(&sensor);
    let titles = [
        gettextrs::gettext("Now"),
        gettextrs::gettext("Minimum"),
        gettextrs::gettext("Average"),
        gettextrs::gettext("Maximum"),
        gettextrs::gettext("Limit"),
    ];
    for (index, title) in titles.into_iter().enumerate() {
        let label = header(title, 1.0);
        columns[index].add_widget(&label);
        if index > 0 {
            wide.0.push(label.clone().upcast());
        }
        line.append(&label);
    }
    // The actions' column has no header.
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    columns[5].add_widget(&actions);
    line.append(&actions);
    gtk::ListBoxRow::builder()
        .activatable(false)
        .focusable(false)
        .child(&line)
        .build()
}

/// The row that summarises a device's fans at zero.
fn zero_row(key: &str, text: &str, open: bool) -> gtk::ListBoxRow {
    let line = gtk::Box::builder()
        .spacing(12)
        .css_classes(["sensor-row"])
        .build();
    let texts = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .hexpand(true)
        .build();
    texts.append(
        &gtk::Label::builder()
            .label(text)
            .xalign(0.0)
            .wrap(true)
            .build(),
    );
    texts.append(
        &gtk::Label::builder()
            .label(words::fans_at_zero_caption())
            .xalign(0.0)
            .wrap(true)
            .css_classes(["caption", "dim-label"])
            .build(),
    );
    line.append(&texts);
    line.append(
        &gtk::Button::builder()
            .label(words::fans_button(open))
            .valign(gtk::Align::Center)
            .action_name("sensors.toggle-fans")
            .action_target(&key.to_variant())
            .build(),
    );
    gtk::ListBoxRow::builder()
        .activatable(false)
        .focusable(false)
        .child(&line)
        .build()
}

/// A row's menu: "Rename…" and "Hide" or "Show"; "Restore Name" when renamed; "Remove" for the
/// derived power.
fn row_menu(row: &RowView, index: u32) -> gio::Menu {
    let menu = gio::Menu::new();
    let target = index.to_variant();
    let first = gio::Menu::new();
    first.append_item(&item(
        &gettextrs::gettext("Rename…"),
        "sensors.rename",
        &target,
    ));
    first.append_item(&item(
        &words::hide_item(row.hidden),
        "sensors.hide",
        &target,
    ));
    menu.append_section(None, &first);
    if row.renamed {
        let restore = gio::Menu::new();
        restore.append_item(&item(
            &gettextrs::gettext("Restore Name"),
            "sensors.restore-name",
            &target,
        ));
        menu.append_section(None, &restore);
    }
    if row.kind == RowKind::Derived {
        let derived = gio::Menu::new();
        derived.append(
            Some(&gettextrs::gettext("Change Inputs…")),
            Some("win.derived-power"),
        );
        derived.append(
            Some(&gettextrs::gettext("Remove")),
            Some("sensors.remove-derived"),
        );
        menu.append_section(None, &derived);
    }
    menu
}

fn item(label: &str, action: &str, target: &glib::Variant) -> gio::MenuItem {
    let item = gio::MenuItem::new(Some(label), None);
    item.set_action_and_target_value(Some(action), Some(target));
    item
}
