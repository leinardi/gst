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

//! `StressHardwareView`: the Hardware view (ui.md, "Hardware view"). It reads the machine's facts
//! once a machine off the main thread and draws its view model while it is shown: the rows are
//! built again only when their labels change, and otherwise only their values are set, so that an
//! open expander stays open while a module's temperature changes. It also makes the text "Copy as
//! Text" copies, for the window's action, whichever view is shown.

use std::{
    collections::BTreeSet,
    sync::{Arc, PoisonError},
};

use adw::{prelude::*, subclass::prelude::*};
use gtk::{gio, glib, glib::clone};
use machine::Snapshot;

use crate::{
    application::Application,
    conditions::Conditions,
    config,
    hardware_view_model::{
        self as model, Declared, HardwareView as View, Input, Row, Serials, Slots, Tile,
    },
    machine_source::MachineSource,
    run_view_model::map::MapFrame,
    settings,
    widgets::result_sections::property_row,
    words::hardware::{self as words, Heading},
};

/// The machine the view is drawn on: its source, its facts and its map.
#[derive(Clone, Debug)]
struct Machine {
    source: Arc<MachineSource>,
    snapshot: Arc<Snapshot>,
    map: Arc<MapFrame>,
    /// The engines installed, for the row "Versions".
    installed: model::Installed,
}

/// The view with every value left out: when it is the same, only the values are set.
fn shape(view: &View) -> View {
    let mut shape = view.clone();
    let blank = |rows: &mut Vec<Row>| {
        for row in rows {
            row.value.text.clear();
            row.value.placeholder = false;
        }
    };
    blank(&mut shape.processor);
    blank(&mut shape.memory);
    blank(&mut shape.machine);
    if let Some((_, rows)) = &mut shape.instruction_sets.mitigations {
        blank(rows);
    }
    if let Slots::Described { modules, .. } = &mut shape.slots {
        for module in modules {
            blank(&mut module.rows);
            if let Declared::Rows(rows) = &mut module.declared {
                blank(rows);
            }
        }
    }
    shape
}

/// Every row of `view` whose value is set in place, in the order they are built.
fn value_rows(view: &View) -> Vec<&Row> {
    let mut rows: Vec<&Row> = view.processor.iter().collect();
    if let Some((_, mitigations)) = &view.instruction_sets.mitigations {
        rows.extend(mitigations);
    }
    rows.extend(&view.memory);
    if let Slots::Described { modules, .. } = &view.slots {
        for module in modules {
            rows.extend(&module.rows);
            if let Declared::Rows(declared) = &module.declared {
                rows.extend(declared);
            }
        }
    }
    rows.extend(&view.machine);
    rows
}

mod imp {
    use std::cell::{Cell, OnceCell, RefCell};

    use adw::subclass::prelude::*;
    use gtk::{gio, glib, prelude::*};

    use super::Machine;
    use crate::{
        application::Application, hardware_view_model::HardwareView as View, widgets::CpuMap,
    };

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/com/leinardi/Cautes/ui/hardware-view.ui")]
    pub struct HardwareView {
        #[template_child]
        pub(super) processor: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub(super) structure_card: TemplateChild<gtk::Box>,
        #[template_child]
        pub(super) structure_heading: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) structure_caption: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) structure_map: TemplateChild<CpuMap>,
        #[template_child]
        pub(super) instruction_sets: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub(super) memory: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub(super) slots_card: TemplateChild<gtk::Box>,
        #[template_child]
        pub(super) slots_heading: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) slots_caption: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) slot_tiles: TemplateChild<gtk::FlowBox>,
        #[template_child]
        pub(super) no_slots: TemplateChild<gtk::Box>,
        #[template_child]
        pub(super) no_slots_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) modules: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub(super) show_serials: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub(super) pages: TemplateChild<gtk::Stack>,
        #[template_child]
        pub(super) loading_spinner: TemplateChild<gtk::Spinner>,
        #[template_child]
        pub(super) machine: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub(super) copy: TemplateChild<gtk::Button>,
        /// "narrow": the structure's boxes are narrower.
        pub(super) narrow: Cell<bool>,
        pub(super) app: glib::WeakRef<Application>,
        pub(super) machine_read: RefCell<Option<Machine>>,
        /// A read of the machine's facts is under way.
        pub(super) reading: Cell<bool>,
        /// "loading", read-only: the view is shown and waits for the machine's facts.
        pub(super) loading: Cell<bool>,
        /// The widgets added to the groups, removed when the view is built again.
        pub(super) added: RefCell<Vec<(adw::PreferencesGroup, gtk::Widget)>>,
        /// The rows whose values are set in place, in the order of `value_rows`.
        pub(super) value_rows: RefCell<Vec<adw::ActionRow>>,
        /// The view without its values, as last built.
        pub(super) shape: RefCell<Option<View>>,
        /// The handlers on the conditions, which outlive the view.
        pub(super) handlers: RefCell<Vec<(glib::WeakRef<glib::Object>, glib::SignalHandlerId)>>,
        pub(super) settings: OnceCell<gio::Settings>,
        /// The last view drawn, for the checks.
        pub(super) view: RefCell<Option<View>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for HardwareView {
        const NAME: &'static str = "StressHardwareView";
        type Type = super::HardwareView;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            CpuMap::ensure_type();
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for HardwareView {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: std::sync::LazyLock<Vec<glib::ParamSpec>> =
                std::sync::LazyLock::new(|| {
                    vec![
                        glib::ParamSpecBoolean::builder("narrow")
                            .explicit_notify()
                            .build(),
                        glib::ParamSpecBoolean::builder("loading")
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
                "loading" => self.loading.get().to_value(),
                _ => glib::Value::from_type(pspec.value_type()),
            }
        }

        fn constructed(&self) {
            self.parent_constructed();
            self.structure_map.set_bare();
            crate::widgets::spin_while_animated(&self.loading_spinner);
            self.obj().set_words();
            // The switch is off at every start and never saved (ui.md, "Group \"Modules\"").
            self.show_serials.connect_active_notify(glib::clone!(
                #[weak(rename_to = view)]
                self.obj(),
                move |_| view.refresh()
            ));
        }

        fn dispose(&self) {
            for (object, handler) in self.handlers.take() {
                if let Some(object) = object.upgrade() {
                    object.disconnect(handler);
                }
            }
        }
    }

    impl WidgetImpl for HardwareView {
        fn map(&self) {
            self.parent_map();
            self.obj().refresh();
        }
    }

    impl BinImpl for HardwareView {}
}

glib::wrapper! {
    pub struct HardwareView(ObjectSubclass<imp::HardwareView>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for HardwareView {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl HardwareView {
    /// Lays the structure out for a narrow window, or a wide one.
    pub(crate) fn set_narrow(&self, narrow: bool) {
        if self.imp().narrow.replace(narrow) != narrow {
            self.imp().structure_map.set_narrow(narrow);
            self.notify("narrow");
        }
    }

    /// Whether the view is shown and waits for the machine's facts: "Copy as Text" waits too.
    pub(crate) fn is_loading(&self) -> bool {
        self.imp().loading.get()
    }

    fn set_loading(&self, loading: bool) {
        if self.imp().loading.replace(loading) != loading {
            self.notify("loading");
        }
    }

    /// The titles, captions and labels that do not change.
    fn set_words(&self) {
        let imp = self.imp();
        imp.processor.set_title(&words::heading(Heading::Processor));
        let (heading, caption, accessible) = words::structure();
        imp.structure_heading.set_label(&heading);
        imp.structure_caption.set_label(&caption);
        imp.structure_card
            .update_property(&[gtk::accessible::Property::Label(&accessible)]);
        imp.instruction_sets
            .set_title(&words::heading(Heading::InstructionSets));
        imp.instruction_sets
            .set_description(Some(&words::instruction_sets_description()));
        imp.memory.set_title(&words::heading(Heading::Memory));
        let (heading, accessible) = words::slots();
        imp.slots_heading.set_label(&heading);
        imp.slots_card
            .update_property(&[gtk::accessible::Property::Label(&accessible)]);
        imp.modules.set_title(&words::heading(Heading::Modules));
        imp.modules
            .set_description(Some(&words::modules_description()));
        imp.show_serials.set_title(&words::show_serials());
        imp.machine.set_title(&words::heading(Heading::Machine));
        imp.copy.set_label(&words::copy_as_text());
    }

    /// Follows `app`'s machine, samples and temperature unit.
    pub(crate) fn bind(&self, app: &Application) {
        let imp = self.imp();
        imp.app.set(Some(app));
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
            let object: &glib::Object = conditions.upcast_ref();
            imp.handlers
                .borrow_mut()
                .push((object.downgrade(), changed));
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
        imp.settings.set(settings).ok();
        self.refresh();
    }

    fn app(&self) -> Option<Application> {
        self.imp().app.upgrade()
    }

    /// Whether the serial numbers are shown.
    fn serials(&self) -> Serials {
        if self.imp().show_serials.is_active() {
            Serials::Shown
        } else {
            Serials::Hidden
        }
    }

    /// The machine of `source`, if its facts were read.
    fn cached(&self, source: &Arc<MachineSource>) -> Option<Machine> {
        self.imp()
            .machine_read
            .borrow()
            .as_ref()
            .filter(|machine| Arc::ptr_eq(&machine.source, source))
            .cloned()
    }

    /// The machine of `source` from `snapshot` and `facts`, read already.
    fn machine_of(
        source: Arc<MachineSource>,
        snapshot: Arc<Snapshot>,
        facts: &crate::machine_source::Facts,
    ) -> Machine {
        Machine {
            source,
            map: Arc::new(MapFrame::new(&snapshot)),
            snapshot,
            installed: model::Installed::of(&facts.inventory),
        }
    }

    /// Reads the facts of `source` off the main thread, through the reads the views share.
    async fn read(conditions: &Conditions, source: Arc<MachineSource>) -> Option<Machine> {
        let reads = conditions.reads();
        let read = gio::spawn_blocking(move || {
            let snapshot = reads.snapshot(&source);
            let facts = reads.facts(&source);
            Self::machine_of(source, snapshot, &facts)
        })
        .await;
        read.inspect_err(|_| tracing::error!("Reading the machine for the Hardware view panicked"))
            .ok()
    }

    /// The machine shown, once its facts are read; a read is started for a new machine.
    fn machine(&self, conditions: &Conditions, source: &Arc<MachineSource>) -> Option<Machine> {
        if let Some(machine) = self.cached(source) {
            return Some(machine);
        }
        let reads = conditions.reads();
        if let (Some(snapshot), Some(facts)) =
            (reads.snapshot_read(source), reads.facts_read(source))
        {
            let machine = Self::machine_of(Arc::clone(source), snapshot, &facts);
            self.imp().machine_read.replace(Some(machine.clone()));
            return Some(machine);
        }
        if self.imp().reading.replace(true) {
            return None;
        }
        let source = Arc::clone(source);
        glib::spawn_future_local(clone!(
            #[weak(rename_to = view)]
            self,
            #[weak]
            conditions,
            async move {
                let machine = Self::read(&conditions, source).await;
                view.imp().reading.set(false);
                view.set_loading(false);
                if let Some(machine) = machine {
                    view.imp().machine_read.replace(Some(machine));
                    view.refresh();
                }
            }
        ));
        None
    }

    /// The text "Copy as Text" copies, of the machine shown now, with the serial numbers only
    /// while this view shows them; none without a machine.
    pub(crate) async fn text(&self) -> Option<String> {
        let app = self.app()?;
        let conditions = app.conditions()?;
        let source = conditions.source()?;
        let machine = match self.cached(&source) {
            Some(machine) => machine,
            None => Self::read(conditions, source).await?,
        };
        let view = self.view_of(&machine)?;
        Some(model::text(&view, &machine.map))
    }

    /// The view of `machine` from the last sample and the settings; none without the application's
    /// conditions.
    fn view_of(&self, machine: &Machine) -> Option<View> {
        let app = self.app()?;
        let conditions = app.conditions()?;
        let settings = app.sensor_settings().unwrap_or_default();
        let unit = self
            .imp()
            .settings
            .get()
            .map(settings::temperature_unit)
            .unwrap_or_default();
        let gathered = conditions.gathered();
        let feed = conditions.sensor_feed();
        let feed = feed.lock().unwrap_or_else(PoisonError::into_inner);
        let sensors = feed.latest().and_then(|sample| sample.sensors.value());
        Some(model::hardware_view(&Input {
            snapshot: &machine.snapshot,
            map: &machine.map,
            sensors,
            settings: &settings,
            unit,
            power_saver: gathered.power_saver,
            serials: self.serials(),
            version: config::VERSION,
            installed: machine.installed,
        }))
    }

    /// Draws the view again from the machine, the last sample and the settings, while it is
    /// shown.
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
            self.set_loading(true);
            return;
        };
        imp.pages.set_visible_child_name("content");
        self.set_loading(false);
        let Some(view) = self.view_of(&machine) else {
            return;
        };
        let shape = shape(&view);
        if imp.shape.borrow().as_ref() == Some(&shape) {
            self.update_values(&view);
        } else {
            self.build(&view, &machine);
            imp.shape.replace(Some(shape));
        }
        imp.view.replace(Some(view));
    }

    /// Sets the values of the rows built for a view of the same shape.
    fn update_values(&self, view: &View) {
        let widgets = self.imp().value_rows.borrow();
        for (widget, row) in widgets.iter().zip(value_rows(view)) {
            set_value(widget, row);
        }
    }

    /// Builds every row again.
    fn build(&self, view: &View, machine: &Machine) {
        let imp = self.imp();
        // The modules open now stay open.
        let open: BTreeSet<String> = imp
            .added
            .borrow()
            .iter()
            .filter_map(|(_, widget)| widget.downcast_ref::<adw::ExpanderRow>())
            .filter(|row| row.is_expanded())
            .map(|row| row.title().to_string())
            .collect();
        for (group, widget) in imp.added.take() {
            group.remove(&widget);
        }
        let mut added: Vec<(adw::PreferencesGroup, gtk::Widget)> = Vec::new();
        let mut add = |group: &adw::PreferencesGroup, widget: gtk::Widget| {
            group.add(&widget);
            added.push((group.clone(), widget));
        };
        for row in &view.processor {
            add(&imp.processor, value_row(row).upcast());
        }
        imp.structure_map
            .set_map(Some((&machine.map, &view.structure)));
        self.build_instruction_sets(&view.instruction_sets, &mut add);
        for row in &view.memory {
            add(&imp.memory, value_row(row).upcast());
        }
        self.build_slots(&view.slots, &open, &mut add);
        for row in &view.machine {
            add(&imp.machine, value_row(row).upcast());
        }
        imp.added.replace(added);
        // The rows whose values change, found again in the order of `value_rows`.
        let rows = self.find_value_rows(view);
        imp.value_rows.replace(rows);
    }

    /// The group "Instruction Sets": the four sets, every feature and the mitigations.
    fn build_instruction_sets(
        &self,
        sets: &model::InstructionSets,
        add: &mut impl FnMut(&adw::PreferencesGroup, gtk::Widget),
    ) {
        let imp = self.imp();
        for set in &sets.sets {
            let row = adw::ActionRow::builder()
                .title(set.name)
                .use_markup(false)
                .subtitle(words::instruction_set(set.available))
                .activatable(false)
                .build();
            let icon = if set.available {
                "object-select-symbolic"
            } else {
                "action-unavailable-symbolic"
            };
            row.add_prefix(
                &gtk::Image::builder()
                    .icon_name(icon)
                    .accessible_role(gtk::AccessibleRole::Presentation)
                    .build(),
            );
            add(&imp.instruction_sets, row.upcast());
        }
        let all = adw::ExpanderRow::builder()
            .title(&sets.all_title)
            .use_markup(false)
            .build();
        all.add_row(
            &gtk::Label::builder()
                .label(&sets.all)
                .wrap(true)
                .wrap_mode(gtk::pango::WrapMode::WordChar)
                .xalign(0.0)
                .selectable(true)
                .margin_top(12)
                .margin_bottom(12)
                .margin_start(12)
                .margin_end(12)
                .css_classes(["monospace"])
                .build(),
        );
        add(&imp.instruction_sets, all.upcast());
        if let Some((subtitle, rows)) = &sets.mitigations {
            let mitigations = adw::ExpanderRow::builder()
                .title(words::mitigations())
                .use_markup(false)
                .subtitle(subtitle)
                .build();
            for row in rows {
                mitigations.add_row(&value_row(row));
            }
            add(&imp.instruction_sets, mitigations.upcast());
        }
    }

    /// The card "Slots" and the group "Modules", or the note that replaces them; the modules in
    /// `open` stay open.
    fn build_slots(
        &self,
        slots: &Slots,
        open: &BTreeSet<String>,
        add: &mut impl FnMut(&adw::PreferencesGroup, gtk::Widget),
    ) {
        let imp = self.imp();
        while let Some(child) = imp.slot_tiles.first_child() {
            imp.slot_tiles.remove(&child);
        }
        match slots {
            Slots::Described {
                caption,
                tiles,
                modules,
            } => {
                imp.slots_card.set_visible(true);
                imp.modules.set_visible(true);
                imp.no_slots.set_visible(false);
                imp.slots_caption.set_label(caption);
                let many = tiles.len() > 8;
                if many {
                    imp.slot_tiles.add_css_class("many");
                } else {
                    imp.slot_tiles.remove_css_class("many");
                }
                for tile in tiles {
                    imp.slot_tiles.append(&slot_child(tile));
                }
                for module in modules {
                    let expander = adw::ExpanderRow::builder()
                        .title(&module.title)
                        .use_markup(false)
                        .subtitle(&module.subtitle)
                        .expanded(open.contains(&module.title))
                        .build();
                    expander.add_prefix(
                        &gtk::Image::builder()
                            .icon_name("cautes-memory-symbolic")
                            .accessible_role(gtk::AccessibleRole::Presentation)
                            .build(),
                    );
                    for row in &module.rows {
                        expander.add_row(&value_row(row));
                    }
                    match &module.declared {
                        Declared::Rows(rows) => {
                            for row in rows {
                                expander.add_row(&value_row(row));
                            }
                        }
                        Declared::NotExposed(title, subtitle) => {
                            let row = adw::ActionRow::builder()
                                .title(title)
                                .use_markup(false)
                                .subtitle(subtitle)
                                .activatable(false)
                                .build();
                            row.add_prefix(
                                &gtk::Image::builder()
                                    .icon_name("dialog-information-symbolic")
                                    .accessible_role(gtk::AccessibleRole::Presentation)
                                    .build(),
                            );
                            expander.add_row(&row);
                        }
                    }
                    add(&imp.modules, expander.upcast());
                }
            }
            Slots::None(note) => {
                imp.slots_card.set_visible(false);
                imp.modules.set_visible(false);
                imp.no_slots.set_visible(true);
                imp.no_slots_label.set_label(note);
            }
        }
    }

    /// The property rows built for `view`, in the order of `value_rows`.
    fn find_value_rows(&self, view: &View) -> Vec<adw::ActionRow> {
        let mut found = Vec::new();
        let mut collect = |widget: &gtk::Widget| {
            collect_property_rows(widget, &mut found);
        };
        let imp = self.imp();
        for group in [&*imp.processor, &*imp.instruction_sets, &*imp.memory] {
            collect(group.upcast_ref());
        }
        if matches!(view.slots, Slots::Described { .. }) {
            collect(imp.modules.upcast_ref());
        }
        collect(imp.machine.upcast_ref());
        found
    }

    /// Whether the view has drawn the machine of `source`, for the demo's capture.
    pub(crate) fn shows(&self, source: &Arc<MachineSource>) -> bool {
        self.imp().view.borrow().is_some() && self.cached(source).is_some()
    }

    /// The last view drawn.
    #[cfg(test)]
    pub(crate) fn view(&self) -> Option<View> {
        self.imp().view.borrow().clone()
    }

    /// Turns "Show Serial Numbers" on or off, as a click would.
    #[cfg(test)]
    pub(crate) fn set_serials_shown(&self, shown: bool) {
        self.imp().show_serials.set_active(shown);
    }
}

/// The property rows below `widget`, depth first.
fn collect_property_rows(widget: &gtk::Widget, found: &mut Vec<adw::ActionRow>) {
    if let Some(row) = widget.downcast_ref::<adw::ActionRow>()
        && row.has_css_class("property")
    {
        found.push(row.clone());
        return;
    }
    let mut child = widget.first_child();
    while let Some(widget) = child {
        collect_property_rows(&widget, found);
        child = widget.next_sibling();
    }
}

/// A property row of `row`.
fn value_row(row: &Row) -> adw::ActionRow {
    let widget = property_row(&row.label, &row.value.text, row.value.placeholder);
    // Every value can be selected and copied, also those the copied text leaves out.
    widget.set_subtitle_selectable(true);
    widget
}

/// Sets the value of a property row.
fn set_value(widget: &adw::ActionRow, row: &Row) {
    if widget.subtitle().as_deref() != Some(row.value.text.as_str()) {
        widget.set_subtitle(&row.value.text);
    }
    if row.value.placeholder {
        widget.add_css_class("placeholder-value");
    } else {
        widget.remove_css_class("placeholder-value");
    }
}

/// A slot's tile in the flow box, read-only: neither focused nor activated by a click, since the
/// tile only shows the slot (its module is the expander row of the same title below).
fn slot_child(tile: &Tile) -> gtk::FlowBoxChild {
    gtk::FlowBoxChild::builder()
        .child(&tile_widget(tile))
        .focusable(false)
        .css_classes(["slot-child"])
        .build()
}

/// A slot's tile: the size, the type, the contacts and the short name.
fn tile_widget(tile: &Tile) -> gtk::Widget {
    let filled = tile.size.is_some();
    let tile_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(4)
        .tooltip_text(&tile.tooltip)
        .css_classes(["slot-tile", if filled { "filled" } else { "empty" }])
        .build();
    tile_box.update_property(&[gtk::accessible::Property::Label(&tile.tooltip)]);
    let size = tile.size.clone().unwrap_or_else(words::empty_slot);
    tile_box.append(
        &gtk::Label::builder()
            .label(size)
            .css_classes(["heading"])
            .build(),
    );
    tile_box.append(
        &gtk::Label::builder()
            .label(&tile.kind)
            .css_classes(["caption"])
            .build(),
    );
    tile_box.append(
        &gtk::Box::builder()
            .css_classes(["slot-contacts"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build(),
    );
    tile_box.append(
        &gtk::Label::builder()
            .label(&tile.name)
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .css_classes(["caption", "slot-name"])
            .build(),
    );
    tile_box.upcast()
}
