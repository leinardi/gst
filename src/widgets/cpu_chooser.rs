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

//! `StressCpuChooser`: the dialog for choosing logical CPUs or cores (ui.md 1350 to 1410). One
//! dialog serves both rows, "Logical CPUs" and "Cores to Skip"; every click takes effect at once
//! and emits "changed", and closing it in any way is "Done". The map is built from the GTK-free
//! [`Layout`] and the cells show what the GTK-free [`Chooser`] says.

use std::sync::LazyLock;

use adw::{prelude::*, subclass::prelude::*};
use gtk::glib::{self, clone, subclass::Signal};

use crate::{
    cpu_choice::{CellState, Choice, Chooser},
    cpu_map::{CoreBox, Group, Layout, Package},
    words::cpu_map as words,
};

/// The most core boxes in a row of a group, in the usual and in the small form.
pub(super) const CORES_PER_LINE: u32 = 8;
pub(super) const CORES_PER_LINE_SMALL: u32 = 16;

/// A cell's widgets.
#[derive(Debug)]
struct CellWidgets {
    cpu: u32,
    button: gtk::ToggleButton,
    glyph: gtk::Image,
}

mod imp {
    use std::cell::{OnceCell, RefCell};

    use adw::subclass::prelude::*;
    use gtk::glib;

    use crate::{cpu_choice::Chooser, cpu_map::Layout};

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/com/leinardi/Cautes/ui/cpu-chooser.ui")]
    pub struct CpuChooser {
        #[template_child]
        pub status: TemplateChild<gtk::Label>,
        #[template_child]
        pub map: TemplateChild<gtk::Box>,
        #[template_child]
        pub legend: TemplateChild<gtk::Box>,
        #[template_child]
        pub reset: TemplateChild<gtk::Button>,
        pub(super) layout: OnceCell<Layout>,
        pub(super) chooser: RefCell<Option<Chooser>>,
        pub(super) cells: RefCell<Vec<super::CellWidgets>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for CpuChooser {
        const NAME: &'static str = "StressCpuChooser";
        type Type = super::CpuChooser;
        type ParentType = adw::Dialog;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_instance_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for CpuChooser {
        fn signals() -> &'static [glib::subclass::Signal] {
            &super::SIGNALS
        }
    }

    impl WidgetImpl for CpuChooser {}
    impl AdwDialogImpl for CpuChooser {}
}

/// "changed": the choice changed; [`CpuChooser::choice`] gives it.
static SIGNALS: LazyLock<Vec<Signal>> = LazyLock::new(|| vec![Signal::builder("changed").build()]);

glib::wrapper! {
    pub struct CpuChooser(ObjectSubclass<imp::CpuChooser>)
        @extends adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::ShortcutManager;
}

#[gtk::template_callbacks]
impl CpuChooser {
    /// The dialog for `chooser` on the machine of `layout`.
    pub(crate) fn new(layout: Layout, chooser: Chooser) -> Self {
        let dialog: Self = glib::Object::new();
        let imp = dialog.imp();
        dialog.set_title(&words::title(chooser.choice()));
        imp.reset.set_label(&words::reset(chooser.choice()));
        dialog.build_legend(chooser.choice());
        imp.chooser.replace(Some(chooser));
        dialog.build_map(&layout);
        let _ = imp.layout.set(layout);
        dialog.sync();
        dialog
    }

    /// The choice as it stands.
    pub(crate) fn choice(&self) -> Option<Choice> {
        self.imp()
            .chooser
            .borrow()
            .as_ref()
            .map(|chooser| chooser.choice().clone())
    }

    /// Calls `f` when the choice changes.
    pub(crate) fn connect_changed<F: Fn(&Self) + 'static>(
        &self,
        callback: F,
    ) -> glib::SignalHandlerId {
        self.connect_local("changed", false, move |values| {
            if let Some(dialog) = values.first().and_then(|value| value.get::<Self>().ok()) {
                callback(&dialog);
            }
            None
        })
    }

    /// The status text shown, for the demo's check.
    #[cfg(test)]
    pub(crate) fn status(&self) -> glib::GString {
        self.imp().status.label()
    }

    /// The cell of `cpu`, for the demo's check.
    #[cfg(test)]
    pub(crate) fn cell(&self, cpu: u32) -> Option<gtk::ToggleButton> {
        self.imp()
            .cells
            .borrow()
            .iter()
            .find(|cell| cell.cpu == cpu)
            .map(|cell| cell.button.clone())
    }

    /// The reset button, for the demo's check.
    #[cfg(test)]
    pub(crate) fn reset_button(&self) -> gtk::Button {
        self.imp().reset.get()
    }

    #[template_callback]
    fn on_reset(&self) {
        let changed = self
            .imp()
            .chooser
            .borrow_mut()
            .as_mut()
            .is_some_and(Chooser::reset);
        self.after_change(changed);
    }

    #[template_callback]
    fn on_done(&self) {
        self.close();
    }

    /// A click on the cell of `cpu`.
    fn click(&self, cpu: u32) {
        let changed = self
            .imp()
            .chooser
            .borrow_mut()
            .as_mut()
            .is_some_and(|chooser| chooser.toggle(cpu));
        self.after_change(changed);
    }

    /// Shows the choice, and says that it changed when it did. A refused click is undone on the
    /// cell too, since the toggle button has already switched itself.
    fn after_change(&self, changed: bool) {
        self.sync();
        if changed {
            self.announce(
                &self.imp().status.label(),
                gtk::AccessibleAnnouncementPriority::Medium,
            );
            self.emit_by_name::<()>("changed", &[]);
        }
    }

    /// Shows the chooser's state on every cell and in the status.
    fn sync(&self) {
        let imp = self.imp();
        let chooser = imp.chooser.borrow();
        let (Some(chooser), Some(layout)) = (chooser.as_ref(), imp.layout.get()) else {
            return;
        };
        imp.status.set_label(&words::status(chooser));
        for widgets in imp.cells.borrow().iter() {
            let state = chooser.state(widgets.cpu);
            let Some((core, cell)) = layout.cells().find(|(_, cell)| cell.cpu == widgets.cpu)
            else {
                continue;
            };
            show_state(&widgets.button, &widgets.glyph, state);
            let label = words::cell(core, *cell, state);
            widgets.button.set_tooltip_text(Some(&label));
            widgets
                .button
                .update_property(&[gtk::accessible::Property::Label(&label)]);
        }
    }

    /// The legend: the two states of the mode with their shapes and words.
    fn build_legend(&self, choice: &Choice) {
        let legend = &self.imp().legend;
        for state in words::legend(choice) {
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
            show_state(&shape, &glyph, state);
            item.append(&shape);
            item.append(&gtk::Label::new(Some(&words::state(state))));
            legend.append(&item);
        }
    }

    /// The map: packages, groups, core boxes and cells.
    fn build_map(&self, layout: &Layout) {
        let map = &self.imp().map;
        if layout.small {
            map.add_css_class("small");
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
        container.append(&heading(&words::group_title(group), "heading"));
        container.append(&heading(&words::group_caption(group), "caption"));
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

    /// A core's box: its heading, unless small, and a cell per logical CPU.
    fn core_box(&self, core: &CoreBox, small: bool) -> gtk::Box {
        let container = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(3)
            .css_classes(["cpu-core"])
            .tooltip_text(words::core_tooltip(core))
            .build();
        if !small {
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            line.append(&heading(&words::core(core.core), "cpu-core-heading"));
            if let Some(kind) = core.kind {
                line.append(
                    &gtk::Label::builder()
                        .label(words::kind_badge(kind))
                        .css_classes(["cpu-kind"])
                        .build(),
                );
            }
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
            let content = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            content.append(&glyph);
            if small {
                glyph.set_hexpand(true);
            } else {
                content.append(&gtk::Label::new(Some(&cell.cpu.to_string())));
            }
            let button = gtk::ToggleButton::builder()
                .child(&content)
                .css_classes(["cpu-cell"])
                .hexpand(true)
                .build();
            let cpu = cell.cpu;
            button.connect_clicked(clone!(
                #[weak(rename_to = dialog)]
                self,
                move |_| dialog.click(cpu)
            ));
            cells.append(&button);
            self.imp()
                .cells
                .borrow_mut()
                .push(CellWidgets { cpu, button, glyph });
        }
        container.append(&cells);
        container
    }
}

/// A package's bordered box with its heading.
pub(super) fn package_box(package: &Package) -> gtk::Box {
    let container = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(8)
        .css_classes(["cpu-package"])
        .build();
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    head.append(&heading(&words::package_title(package), "heading"));
    head.append(&heading(&words::package_caption(package), "dim-label"));
    container.append(&head);
    container
}

/// A label in the style `class`; a caption is dimmed too.
pub(super) fn heading(text: &str, class: &str) -> gtk::Label {
    let label = gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .css_classes([class])
        .build();
    if class == "caption" {
        label.add_css_class("dim-label");
    }
    label
}

/// The image that shows a cell's shape.
pub(super) fn glyph() -> gtk::Image {
    gtk::Image::builder()
        .pixel_size(10)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build()
}

/// Shows `state` on a cell or a legend's shape: its style, its glyph, and for a toggle button
/// whether it is pressed (a CPU that takes part: "Selected", or "Tested" in "Cores to Skip") and
/// whether it can be clicked.
fn show_state(cell: &impl IsA<gtk::Widget>, glyph: &gtk::Image, state: CellState) {
    let cell = cell.as_ref();
    for class in ["chosen", "skipped", "unavailable"] {
        cell.remove_css_class(class);
    }
    let (class, icon) = match state {
        CellState::Selected | CellState::Tested => {
            (Some("chosen"), Some("cautes-state-passed-symbolic"))
        }
        CellState::Skipped => (Some("skipped"), Some("cautes-state-skipped-symbolic")),
        CellState::NotSelected => (None, None),
        CellState::Unavailable => (Some("unavailable"), Some("cautes-state-excluded-symbolic")),
    };
    if let Some(class) = class {
        cell.add_css_class(class);
    }
    // A cell with no shape keeps the room of one, so the numbers stay in line.
    glyph.set_icon_name(Some(icon.unwrap_or("cautes-state-passed-symbolic")));
    glyph.set_opacity(if icon.is_some() { 1.0 } else { 0.0 });
    if let Some(button) = cell.downcast_ref::<gtk::ToggleButton>() {
        button.set_active(matches!(state, CellState::Selected | CellState::Tested));
        button.set_sensitive(state != CellState::Unavailable);
    }
}
