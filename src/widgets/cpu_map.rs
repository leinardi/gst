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

//! `StressCpuMap`: the CPU map card of the run view (ui.md 1794 to 1909). The map is built once
//! a machine, a widget per package, group, core and logical CPU like the CPU chooser's, and each
//! update changes only the cells, the core headers and the parts whose text or state changed.

use std::{collections::BTreeMap, sync::Arc, sync::LazyLock};

use adw::{prelude::*, subclass::prelude::*};
use engine::{state::CpuState, test::CoreRef};
use gtk::glib::{self, clone, subclass::Signal};

use super::cpu_chooser::{CORES_PER_LINE, CORES_PER_LINE_SMALL, glyph, heading, package_box};
use crate::{
    cpu_map::{CoreBox, Group, Layout, RankMark},
    run_view_model::map::{CellView, CoreView, MapFrame, MapView},
    words::{
        cpu_map as chooser_words,
        run::map::{self as words, Value},
    },
};

/// The widgets of a cell, and what they show.
#[derive(Debug)]
struct CellWidgets {
    cell: gtk::Box,
    glyph: gtk::Image,
    value: gtk::Label,
    shown: Option<CellView>,
}

/// The widgets of a core's header, and what they show.
#[derive(Debug)]
struct CoreWidgets {
    container: gtk::Box,
    mark: gtk::Label,
    rank: gtk::Label,
    temperature: gtk::Label,
    shown: Option<CoreView>,
}

mod imp {
    use std::{
        cell::{Cell, RefCell},
        collections::BTreeMap,
        sync::Arc,
    };

    use adw::subclass::prelude::*;
    use engine::{state::CpuState, test::CoreRef};
    use gtk::glib;

    use super::{CellWidgets, CoreWidgets};
    use crate::run_view_model::map::{MapFrame, MapView};

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/com/leinardi/Cautes/ui/cpu-map.ui")]
    pub struct CpuMap {
        #[template_child]
        pub card: TemplateChild<gtk::Box>,
        #[template_child]
        pub header: TemplateChild<gtk::Box>,
        #[template_child]
        pub heading: TemplateChild<gtk::Label>,
        #[template_child]
        pub caption: TemplateChild<gtk::Label>,
        #[template_child]
        pub switch: TemplateChild<adw::ToggleGroup>,
        #[template_child]
        pub map: TemplateChild<gtk::Box>,
        #[template_child]
        pub legend: TemplateChild<adw::WrapBox>,
        #[template_child]
        pub note: TemplateChild<gtk::Label>,
        /// The machine the map is built for.
        pub(super) frame: RefCell<Option<Arc<MapFrame>>>,
        /// The cells, by logical CPU.
        pub(super) cells: RefCell<BTreeMap<u32, CellWidgets>>,
        /// The core headers, by core.
        pub(super) cores: RefCell<BTreeMap<CoreRef, CoreWidgets>>,
        /// The states the legend shows.
        pub(super) legend_shown: RefCell<Vec<CpuState>>,
        /// The view shown, without its cells and cores.
        pub(super) shown: RefCell<Option<MapView>>,
        /// Whether the switch is being set by the view, not chosen by the user.
        pub(super) syncing: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for CpuMap {
        const NAME: &'static str = "StressCpuMap";
        type Type = super::CpuMap;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for CpuMap {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().setup_switch();
        }

        fn signals() -> &'static [glib::subclass::Signal] {
            &super::SIGNALS
        }
    }
    impl WidgetImpl for CpuMap {}
    impl BinImpl for CpuMap {}
}

/// "chosen": the user chose a value in the switch, by its name.
static SIGNALS: LazyLock<Vec<Signal>> = LazyLock::new(|| {
    vec![
        Signal::builder("chosen")
            .param_types([String::static_type()])
            .build(),
    ]
});

glib::wrapper! {
    pub struct CpuMap(ObjectSubclass<imp::CpuMap>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for CpuMap {
    fn default() -> Self {
        glib::Object::new()
    }
}

/// The name of a value in the switch.
const fn value_name(value: Value) -> &'static str {
    match value {
        Value::Clock => "clock",
        Value::Temperature => "temperature",
        Value::SelfTests => "self-tests",
        Value::Load => "load",
    }
}

/// The value of a name in the switch.
fn named_value(name: &str) -> Option<Value> {
    [
        Value::Clock,
        Value::Temperature,
        Value::SelfTests,
        Value::Load,
    ]
    .into_iter()
    .find(|value| value_name(*value) == name)
}

impl CpuMap {
    /// Tells the user's choices in the switch.
    fn setup_switch(&self) {
        self.imp().switch.connect_active_name_notify(clone!(
            #[weak(rename_to = map)]
            self,
            move |switch| {
                if map.imp().syncing.get() {
                    return;
                }
                if let Some(name) = switch.active_name() {
                    map.emit_by_name::<()>("chosen", &[&name.to_string()]);
                }
            }
        ));
    }

    /// Calls `chosen` with the value the user chose in the switch.
    pub(crate) fn connect_chosen<F: Fn(&Self, Value) + 'static>(
        &self,
        chosen: F,
    ) -> glib::SignalHandlerId {
        self.connect_closure(
            "chosen",
            false,
            glib::closure_local!(move |map: &Self, name: String| {
                if let Some(value) = named_value(&name) {
                    chosen(map, value);
                }
            }),
        )
    }

    /// Shows `view` on the map of `frame`, built again only for another machine; none hides the
    /// card.
    pub(crate) fn set_map(&self, map: Option<(&Arc<MapFrame>, &MapView)>) {
        let Some((frame, view)) = map else {
            self.set_visible(false);
            return;
        };
        let started = glib::monotonic_time();
        let built = self.set_frame(frame);
        let updated = self.set_view(view);
        if built || updated > 0 {
            tracing::debug!(
                built,
                cells = updated,
                micros = glib::monotonic_time() - started,
                "CPU map updated"
            );
        }
        self.set_visible(true);
    }

    /// Builds the map of `frame` unless it is built; whether it was.
    fn set_frame(&self, frame: &Arc<MapFrame>) -> bool {
        let imp = self.imp();
        if imp
            .frame
            .borrow()
            .as_ref()
            .is_some_and(|shown| Arc::ptr_eq(shown, frame) || **shown == **frame)
        {
            return false;
        }
        imp.frame.replace(Some(Arc::clone(frame)));
        imp.shown.replace(None);
        imp.legend_shown.borrow_mut().clear();
        while let Some(child) = imp.map.first_child() {
            imp.map.remove(&child);
        }
        while let Some(child) = imp.legend.first_child() {
            imp.legend.remove(&child);
        }
        imp.cells.borrow_mut().clear();
        imp.cores.borrow_mut().clear();
        self.build_switch(frame);
        self.build_map(&frame.layout);
        true
    }

    /// The switch's choices: "Clock" only where the machine tells clocks.
    fn build_switch(&self, frame: &MapFrame) {
        let imp = self.imp();
        imp.syncing.set(true);
        imp.switch.remove_all();
        for value in frame.choices() {
            imp.switch.add(
                adw::Toggle::builder()
                    .name(value_name(value))
                    .label(words::value(value))
                    .build(),
            );
        }
        imp.syncing.set(false);
    }

    /// Shows `view`; the number of cells changed.
    fn set_view(&self, view: &MapView) -> usize {
        let imp = self.imp();
        // The switch follows the view also after a choice the view refused.
        let shown_name = view.switch.map(value_name);
        imp.switch.set_visible(view.switch.is_some());
        if let Some(name) = shown_name
            && imp.switch.active_name().as_deref() != Some(name)
        {
            imp.syncing.set(true);
            imp.switch.set_active_name(Some(name));
            imp.syncing.set(false);
        }
        let changed = self.show_cells(&view.cells);
        self.show_cores(&view.cores);
        self.show_legend(&view.legend);
        let parts = MapView {
            cells: BTreeMap::new(),
            cores: BTreeMap::new(),
            ..view.clone()
        };
        if imp.shown.borrow().as_ref() != Some(&parts) {
            imp.heading.set_label(&view.heading);
            imp.card
                .update_property(&[gtk::accessible::Property::Label(&view.heading)]);
            imp.caption.set_label(&view.caption);
            imp.note.set_label(view.note.as_deref().unwrap_or_default());
            imp.note.set_visible(view.note.is_some());
            imp.shown.replace(Some(parts));
        }
        changed
    }

    /// Shows each cell's state, value and tooltip where they changed; the number changed.
    fn show_cells(&self, cells: &BTreeMap<u32, CellView>) -> usize {
        let mut widgets = self.imp().cells.borrow_mut();
        let mut changed = 0;
        for (cpu, view) in cells {
            let Some(widgets) = widgets.get_mut(cpu) else {
                continue;
            };
            let shown = widgets.shown.as_ref();
            if shown == Some(view) {
                continue;
            }
            changed += 1;
            if shown.is_none_or(|shown| shown.state != view.state) {
                show_state(widgets.cell.upcast_ref(), &widgets.glyph, view.state);
            }
            if shown.is_none_or(|shown| shown.value != view.value) {
                widgets.value.set_label(&view.value);
            }
            if shown.is_none_or(|shown| shown.tooltip != view.tooltip) {
                widgets.cell.set_tooltip_text(Some(&view.tooltip));
                widgets
                    .cell
                    .update_property(&[gtk::accessible::Property::Label(&view.tooltip)]);
            }
            widgets.shown = Some(view.clone());
        }
        changed
    }

    /// Shows each core's rank, temperature and tooltip where they changed.
    fn show_cores(&self, cores: &BTreeMap<CoreRef, CoreView>) {
        let mut widgets = self.imp().cores.borrow_mut();
        for (core, view) in cores {
            let Some(widgets) = widgets.get_mut(core) else {
                continue;
            };
            if widgets.shown.as_ref() == Some(view) {
                continue;
            }
            widgets
                .rank
                .set_label(view.rank.as_deref().unwrap_or_default());
            widgets.rank.set_visible(view.rank.is_some());
            show_mark(&widgets.mark, view.mark.filter(|_| view.rank.is_some()));
            widgets
                .temperature
                .set_label(view.temperature.as_deref().unwrap_or_default());
            widgets.temperature.set_visible(view.temperature.is_some());
            widgets.container.set_tooltip_text(Some(&view.tooltip));
            widgets.shown = Some(view.clone());
        }
    }

    /// The legend: a small cell and the word of every state shown; none hides it.
    fn show_legend(&self, states: &[CpuState]) {
        let imp = self.imp();
        if imp.legend_shown.borrow().as_slice() == states {
            return;
        }
        let legend = &imp.legend;
        while let Some(child) = legend.first_child() {
            legend.remove(&child);
        }
        for state in states {
            let Some(word) = words::state(*state) else {
                continue;
            };
            let item = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            let shape = gtk::Box::builder()
                .accessible_role(gtk::AccessibleRole::Presentation)
                .width_request(22)
                .height_request(14)
                .hexpand(false)
                .valign(gtk::Align::Center)
                .css_classes(["cpu-cell"])
                .build();
            let glyph = glyph();
            glyph.set_hexpand(true);
            shape.append(&glyph);
            show_state(shape.upcast_ref(), &glyph, *state);
            item.append(&shape);
            item.append(&gtk::Label::new(Some(&word)));
            legend.append(&item);
        }
        legend.set_visible(!states.is_empty());
        imp.legend_shown.replace(states.to_vec());
    }

    /// The map: packages, groups, core boxes and cells.
    fn build_map(&self, layout: &Layout) {
        let map = &self.imp().map;
        if layout.small {
            map.add_css_class("small");
        } else {
            map.remove_css_class("small");
        }
        let headed = layout.packages.len() > 1;
        for package in &layout.packages {
            let container = if headed {
                let container = package_box(package);
                map.append(&container);
                container
            } else {
                map.get()
            };
            for group in &package.groups {
                container.append(&self.group_box(group, layout.small));
            }
        }
    }

    /// A group of cores with its title and caption.
    fn group_box(&self, group: &Group, small: bool) -> gtk::Box {
        let container = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .css_classes(["cpu-group"])
            .build();
        container.append(&heading(&chooser_words::group_title(group), "heading"));
        container.append(&heading(&chooser_words::group_caption(group), "caption"));
        let cores = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .homogeneous(true)
            .column_spacing(6)
            .row_spacing(6)
            .min_children_per_line(2)
            .max_children_per_line(if small {
                CORES_PER_LINE_SMALL
            } else {
                CORES_PER_LINE
            })
            .build();
        for core in &group.cores {
            let child = gtk::FlowBoxChild::builder()
                .focusable(false)
                .child(&self.core_box(core, small))
                .build();
            cores.append(&child);
        }
        container.append(&cores);
        container
    }

    /// A core's box: its header, unless small, and a cell per logical CPU.
    fn core_box(&self, core: &CoreBox, small: bool) -> gtk::Box {
        let container = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(3)
            .css_classes(["cpu-core"])
            .build();
        if core.cells.len() > 1 {
            container.add_css_class("two-threads");
        }
        let mark = gtk::Label::builder()
            .visible(false)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .css_classes(["cpu-rank-mark"])
            .build();
        let rank = gtk::Label::builder()
            .visible(false)
            .css_classes(["cpu-rank", "numeric"])
            .build();
        let temperature = gtk::Label::builder()
            .visible(false)
            .hexpand(true)
            .xalign(1.0)
            .css_classes(["cpu-core-heading", "numeric"])
            .build();
        if !small {
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            let name = heading(&chooser_words::core(core.core), "cpu-core-heading");
            name.add_css_class("cpu-core-name");
            line.append(&name);
            if let Some(kind) = core.kind {
                line.append(
                    &gtk::Label::builder()
                        .label(chooser_words::kind_badge(kind))
                        .css_classes(["cpu-kind"])
                        .build(),
                );
            }
            let ranked = gtk::Box::new(gtk::Orientation::Horizontal, 2);
            ranked.append(&mark);
            ranked.append(&rank);
            line.append(&ranked);
            line.append(&temperature);
            container.append(&line);
        }
        let cells = gtk::Box::builder()
            .orientation(if small {
                gtk::Orientation::Horizontal
            } else {
                gtk::Orientation::Vertical
            })
            .spacing(2)
            .homogeneous(small)
            .build();
        for cell in &core.cells {
            let glyph = glyph();
            let content = gtk::Box::builder()
                .spacing(4)
                .accessible_role(gtk::AccessibleRole::Img)
                .css_classes(["cpu-cell"])
                .hexpand(true)
                .build();
            content.append(&glyph);
            let value = gtk::Label::builder()
                .hexpand(true)
                .xalign(1.0)
                .css_classes(["numeric"])
                .build();
            if small {
                glyph.set_hexpand(true);
            } else {
                content.append(
                    &gtk::Label::builder()
                        .label(cell.cpu.to_string())
                        .css_classes(["dim-label", "numeric"])
                        .build(),
                );
                content.append(&value);
            }
            cells.append(&content);
            self.imp().cells.borrow_mut().insert(
                cell.cpu,
                CellWidgets {
                    cell: content,
                    glyph,
                    value,
                    shown: None,
                },
            );
        }
        container.append(&cells);
        self.imp().cores.borrow_mut().insert(
            core.core,
            CoreWidgets {
                container: container.clone(),
                mark,
                rank,
                temperature,
                shown: None,
            },
        );
        container
    }

    /// Draws the map inside another card, as the Sensors view's Processor card does: no card of
    /// its own and no header.
    pub(crate) fn set_bare(&self) {
        let imp = self.imp();
        imp.card.remove_css_class("card");
        imp.card.remove_css_class("map-card");
        imp.header.set_visible(false);
    }

    /// Lays the header out for a narrow window: the title above the switch.
    pub(crate) fn set_narrow(&self, narrow: bool) {
        let imp = self.imp();
        imp.header.set_orientation(if narrow {
            gtk::Orientation::Vertical
        } else {
            gtk::Orientation::Horizontal
        });
        // Beside the heading the switch keeps its words; in a narrow window it may shrink.
        imp.switch.set_can_shrink(narrow);
        imp.switch.set_halign(if narrow {
            gtk::Align::Start
        } else {
            gtk::Align::Fill
        });
        if narrow {
            imp.map.add_css_class("narrow");
        } else {
            imp.map.remove_css_class("narrow");
        }
    }

    /// Whether the map of a machine is built and shown.
    pub(crate) fn shown(&self) -> bool {
        self.is_visible() && self.imp().shown.borrow().is_some()
    }

    /// The cell of `cpu`, for the checks.
    #[cfg(test)]
    pub(crate) fn cell(&self, cpu: u32) -> Option<gtk::Box> {
        self.imp()
            .cells
            .borrow()
            .get(&cpu)
            .map(|widgets| widgets.cell.clone())
    }

    /// The switch, for the checks.
    #[cfg(test)]
    pub(crate) fn switch(&self) -> adw::ToggleGroup {
        self.imp().switch.get()
    }
}

/// The style classes of the states, one at a time on a cell.
const STATES: [&str; 8] = [
    "waiting", "running", "passed", "failed", "skipped", "excluded", "plain", "idle",
];

/// Shows a core's rank mark, "★" in the accent colour or "●" dimmed, or hides it.
fn show_mark(label: &gtk::Label, mark: Option<RankMark>) {
    label.set_visible(mark.is_some());
    label.set_label(mark.map_or_else(Default::default, words::rank_glyph));
    for (class, of) in [("best", RankMark::Best), ("second", RankMark::Second)] {
        if mark == Some(of) {
            label.add_css_class(class);
        } else {
            label.remove_css_class(class);
        }
    }
}

/// Shows `state` on a cell or a legend's shape: its style and its glyph (ui.md 1838 to 1849).
fn show_state(cell: &gtk::Widget, glyph: &gtk::Image, state: CpuState) {
    let (class, icon) = match state {
        CpuState::NotYetTested | CpuState::NotSelected => (None, None),
        CpuState::Waiting => (Some("waiting"), Some("cautes-state-waiting-symbolic")),
        CpuState::Running => (Some("running"), Some("cautes-state-running-symbolic")),
        CpuState::Passed => (Some("passed"), Some("cautes-state-passed-symbolic")),
        CpuState::Failed => (Some("failed"), Some("cautes-state-failed-symbolic")),
        CpuState::Skipped => (Some("skipped"), Some("cautes-state-skipped-symbolic")),
        CpuState::NotPartOfTest => (Some("excluded"), Some("cautes-state-excluded-symbolic")),
        CpuState::NoErrorsBeforeStop => (Some("plain"), None),
        CpuState::Idle => (Some("idle"), None),
    };
    for other in STATES {
        if Some(other) != class {
            cell.remove_css_class(other);
        }
    }
    if let Some(class) = class {
        cell.add_css_class(class);
    }
    // A cell with no shape keeps the room of one, so the numbers stay in line.
    glyph.set_icon_name(Some(icon.unwrap_or("cautes-state-passed-symbolic")));
    glyph.set_opacity(if icon.is_some() { 1.0 } else { 0.0 });
}
