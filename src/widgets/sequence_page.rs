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
//! `StressSequencePage`: the page of a sequence (ui.md 1436 to 1520), pushed over the main page.
//! It shows a GTK-free [`Editor`]: a built-in sequence read-only, one of the user's edited in
//! place. Every edit goes through the model, is saved at once through the queue of the sequences
//! and shown again; the name is settled (rule 19) when the window pops the page.

use adw::{prelude::*, subclass::prelude::*};
use engine::{
    sequence::{MAX_NAME_CHARS, OnFailure, Repeat},
    test::Kind,
};
use gtk::{
    gdk, gio,
    glib::{self, clone},
};

use crate::{
    application::Application,
    sequence_model::{EditError, Editor, Step},
    test_view_model::test_icon,
    widgets::SetupPage,
    window::Window,
};

/// What an item of a step's menu does to the step at its index.
type StepAction = fn(&SequencePage, usize);

/// The choices of "When a Step Fails", in the row's order.
const ON_FAILURE: [OnFailure; 2] = [OnFailure::Stop, OnFailure::GoOn];

mod imp {
    use std::cell::{Cell, RefCell};

    use adw::subclass::prelude::*;
    use gtk::glib;

    use crate::sequence_model::Editor;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/com/leinardi/Cautes/ui/sequence-page.ui")]
    pub struct SequencePage {
        #[template_child]
        pub start: TemplateChild<gtk::Button>,
        #[template_child]
        pub built_in_card: TemplateChild<gtk::Box>,
        #[template_child]
        pub name_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub name: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub add_step: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub steps: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub total: TemplateChild<gtk::Label>,
        #[template_child]
        pub repeat: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub on_failure: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub delete_group: TemplateChild<adw::PreferencesGroup>,
        pub(super) editor: RefCell<Option<Editor>>,
        /// True while the page writes the model into its rows: their signals are not edits then.
        pub(super) syncing: Cell<bool>,
        /// The step rows shown, with their menu buttons.
        pub(super) rows: RefCell<Vec<(adw::ActionRow, Option<gtk::MenuButton>)>>,
        /// The sequence was deleted: nothing is saved any more.
        pub(super) deleted: Cell<bool>,
        /// A save was held back while the deletion was pending: made should it fail.
        pub(super) held_back: Cell<bool>,
        /// The actions of "Add Step", one a test in the order of `Kind::ALL`.
        pub(super) add_actions: RefCell<Vec<gtk::gio::SimpleAction>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SequencePage {
        const NAME: &'static str = "StressSequencePage";
        type Type = super::SequencePage;
        type ParentType = adw::NavigationPage;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.install_action("sequence.start", None, |page, _, _| page.start());
            klass.install_action("sequence.duplicate", None, |page, _, _| page.duplicate());
            klass.install_action("sequence.delete", None, |page, _, _| page.delete());
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for SequencePage {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().connect_rows();
        }
    }

    impl WidgetImpl for SequencePage {}
    impl NavigationPageImpl for SequencePage {}
}

glib::wrapper! {
    pub struct SequencePage(ObjectSubclass<imp::SequencePage>)
        @extends adw::NavigationPage, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl SequencePage {
    /// The page of `editor`.
    pub(crate) fn new(editor: Editor) -> Self {
        let page: Self = glib::Object::new();
        let imp = page.imp();
        let adjustment = imp.repeat.adjustment();
        adjustment.set_lower(f64::from(Repeat::ONCE.get()));
        adjustment.set_upper(f64::from(Repeat::MAX.get()));
        if let Some(text) = imp.name.delegate().and_downcast::<gtk::Text>() {
            text.set_max_length(i32::try_from(MAX_NAME_CHARS).unwrap_or(i32::MAX));
        }
        page.add_step_menu(&editor);
        imp.editor.replace(Some(editor));
        page.sync();
        page
    }

    /// The user's file of the sequence shown; `None` for a built-in one.
    pub(crate) fn file(&self) -> Option<std::path::PathBuf> {
        self.imp()
            .editor
            .borrow()
            .as_ref()
            .and_then(|editor| editor.file().map(std::path::Path::to_path_buf))
    }

    /// The sequence is being deleted: the page saves nothing more, also when it is left.
    pub(crate) fn forget(&self) {
        self.imp().deleted.set(true);
    }

    /// The deletion failed: the page saves its edits again, and through `window` now the edits
    /// it held back meanwhile, such as a name settled when it was left.
    pub(crate) fn remember(&self, window: &Window) {
        self.imp().deleted.set(false);
        if self.imp().held_back.take() {
            self.save_through(window);
            window.test_view().refresh_after_writes();
        }
    }

    /// The page was popped from `window` (for anything but a step's options): the name is settled
    /// (rule 19) and saved, and the Test view reads the sequences again once the queue has
    /// written them. The page is no longer in the window then, so the window is given.
    pub(crate) fn leave(&self, window: &Window) {
        let changed = self
            .imp()
            .editor
            .borrow_mut()
            .as_mut()
            .is_some_and(Editor::settle_name);
        if changed {
            self.save_through(window);
            self.sync();
        }
        window.test_view().refresh_after_writes();
    }

    /// The step texts shown, for the demo's check: each row's title and subtitle.
    #[cfg(test)]
    pub(crate) fn step_texts(&self) -> Vec<(String, String)> {
        self.imp()
            .rows
            .borrow()
            .iter()
            .map(|(row, _)| {
                (
                    row.title().to_string(),
                    row.subtitle().unwrap_or_default().to_string(),
                )
            })
            .collect()
    }

    /// The total line, for the demo's check and the capture's readiness.
    pub(crate) fn total(&self) -> glib::GString {
        self.imp().total.label()
    }

    /// The row "Name", for the demo's check and the capture's readiness.
    pub(crate) fn name_row(&self) -> adw::EntryRow {
        self.imp().name.get()
    }

    /// Whether "Start" can be pressed, for the demo's check.
    #[cfg(test)]
    pub(crate) fn can_start(&self) -> bool {
        self.imp().start.is_sensitive()
    }

    /// Whether the page edits the sequence, for the demo's check.
    #[cfg(test)]
    pub(crate) fn editable(&self) -> bool {
        self.imp().name_group.is_visible()
    }

    /// Activates `action` (`options`, `move-up`, `move-down`, `remove`) of the menu of step
    /// `index`, as its menu does, for the demo's check.
    #[cfg(test)]
    pub(crate) fn step_action(&self, index: usize, action: &str) -> bool {
        self.imp().rows.borrow().get(index).is_some_and(|(row, _)| {
            WidgetExt::activate_action(row, &format!("step.{action}"), None).is_ok()
        })
    }

    /// Drops step `from` in front of the step at `before`, as a drag ends, for the demo's check.
    #[cfg(test)]
    pub(crate) fn drop_for_check(&self, from: usize, before: usize) {
        self.drop_step(from, before);
    }

    /// The menu button of step `index`, for the demo's check of the focus.
    #[cfg(test)]
    pub(crate) fn step_menu(&self, index: usize) -> Option<gtk::MenuButton> {
        self.imp()
            .rows
            .borrow()
            .get(index)
            .and_then(|(_, menu)| menu.clone())
    }

    fn window(&self) -> Option<Window> {
        self.root().and_downcast::<Window>()
    }

    /// Saves the sequence through the queue of the window's application.
    fn save(&self) {
        if let Some(window) = self.window() {
            self.save_through(&window);
        }
    }

    /// Saves the sequence through the queue of `window`'s application, unless it is built in or
    /// was deleted.
    fn save_through(&self, window: &Window) {
        if self.imp().deleted.get() {
            self.imp().held_back.set(true);
            return;
        }
        let Some((file, sequence)) = self.imp().editor.borrow().as_ref().and_then(|editor| {
            editor
                .file()
                .map(|file| (file.to_path_buf(), editor.sequence().clone()))
        }) else {
            return;
        };
        let app = window.application().and_downcast::<Application>();
        if let Some(queue) = app.as_ref().and_then(Application::sequences) {
            queue.save(file, sequence);
        }
    }

    /// Runs `edit` on the model, then saves and shows it. Returns what the edit returned, or
    /// `None` when it changed nothing; an edit the model refuses is logged: the page offers only
    /// what it allows, so it is a bug.
    fn edit<T>(&self, edit: impl FnOnce(&mut Editor) -> Result<T, EditError>) -> Option<T> {
        if self.imp().syncing.get() {
            return None;
        }
        let result = {
            let mut editor = self.imp().editor.borrow_mut();
            let editor = editor.as_mut()?;
            edit(editor)
        };
        match result {
            Ok(value) => {
                self.save();
                self.sync();
                Some(value)
            }
            Err(error) => {
                tracing::error!("The sequence page made an edit the sequence refuses: {error}");
                None
            }
        }
    }

    /// The menu "Add Step": the six tests, those unavailable here disabled.
    fn add_step_menu(&self, editor: &Editor) {
        let group = gio::SimpleActionGroup::new();
        let menu = gio::Menu::new();
        let mut actions = Vec::new();
        for (index, kind) in Kind::ALL.into_iter().enumerate() {
            let name = format!("kind-{index}");
            let action = gio::SimpleAction::new(&name, None);
            action.set_enabled(editor.can_add(kind));
            action.connect_activate(clone!(
                #[weak(rename_to = page)]
                self,
                move |_, _| {
                    page.edit(|editor| editor.add(kind));
                }
            ));
            group.add_action(&action);
            actions.push(action);
            menu.append(
                Some(&crate::words::kinds::title(kind)),
                Some(&format!("add.{name}")),
            );
        }
        self.insert_action_group("add", Some(&group));
        self.imp().add_actions.replace(actions);
        self.imp().add_step.set_menu_model(Some(&menu));
    }

    /// Shows the model.
    fn sync(&self) {
        let imp = self.imp();
        imp.syncing.set(true);
        let shown = imp.editor.borrow().as_ref().map(|editor| {
            let editable = editor.editable();
            self.set_title(&editor.title());
            self.action_set_enabled("sequence.start", editor.runs_anything());
            imp.built_in_card.set_visible(!editable);
            imp.name_group.set_visible(editable);
            imp.add_step.set_visible(editable);
            imp.delete_group.set_visible(editable);
            if imp.name.text() != editor.typed_name() {
                imp.name.set_text(editor.typed_name());
            }
            imp.total.set_label(&editor.total());
            for (action, kind) in imp.add_actions.borrow().iter().zip(Kind::ALL) {
                action.set_enabled(editor.can_add(kind));
            }
            let sequence = editor.sequence();
            imp.repeat.set_value(f64::from(sequence.repeat().get()));
            imp.repeat.set_sensitive(editable);
            let failure = ON_FAILURE
                .iter()
                .position(|other| *other == sequence.on_failure())
                .unwrap_or_default();
            imp.on_failure
                .set_selected(u32::try_from(failure).unwrap_or_default());
            imp.on_failure.set_sensitive(editable);
            (editor.steps(), editable)
        });
        if let Some((steps, editable)) = shown {
            self.build_rows(&steps, editable);
        }
        imp.syncing.set(false);
    }

    /// Builds the rows of `steps` anew.
    fn build_rows(&self, steps: &[Step], editable: bool) {
        let imp = self.imp();
        imp.steps.remove_all();
        let rows: Vec<_> = steps
            .iter()
            .enumerate()
            .map(|(index, step)| self.step_row(index, step, steps.len(), editable))
            .collect();
        for (row, _) in &rows {
            imp.steps.append(row);
        }
        imp.rows.replace(rows);
    }

    /// The row of step `index` of `count`: for the user's own, with its handle, its menu and
    /// its drag and drop.
    fn step_row(
        &self,
        index: usize,
        step: &Step,
        count: usize,
        editable: bool,
    ) -> (adw::ActionRow, Option<gtk::MenuButton>) {
        let row = adw::ActionRow::builder()
            .title(&step.title)
            .subtitle(&step.caption)
            .use_markup(false)
            .build();
        // Each prefix goes before the ones added earlier: the handle ends up first.
        row.add_prefix(
            &gtk::Image::builder()
                .icon_name(test_icon(step.kind))
                .accessible_role(gtk::AccessibleRole::Presentation)
                .build(),
        );
        let number = gtk::Label::builder()
            .label((index + 1).to_string())
            .valign(gtk::Align::Center)
            .css_classes(["step-number"])
            .build();
        row.add_prefix(&number);
        if editable {
            let handle = gtk::Image::builder()
                .icon_name("list-drag-handle-symbolic")
                .tooltip_text(gettextrs::gettext("Drag to reorder"))
                .accessible_role(gtk::AccessibleRole::Presentation)
                .css_classes(["dimmed"])
                .build();
            row.add_prefix(&handle);
        }
        if !editable {
            return (row, None);
        }
        let menu = self.step_menu_button(&row, index, count);
        row.add_suffix(&menu);
        self.drag_and_drop(&row, index);
        (row, Some(menu))
    }

    /// The step's menu (ui.md 1426 to 1428): its actions live on the row, each enabled where it
    /// applies.
    fn step_menu_button(
        &self,
        row: &adw::ActionRow,
        index: usize,
        count: usize,
    ) -> gtk::MenuButton {
        let group = gio::SimpleActionGroup::new();
        let actions: [(&str, bool, StepAction); 4] = [
            ("options", true, Self::open_step),
            ("move-up", index > 0, Self::move_up),
            ("move-down", index + 1 < count, Self::move_down),
            ("remove", count > 1, Self::remove),
        ];
        for (name, enabled, act) in actions {
            let action = gio::SimpleAction::new(name, None);
            action.set_enabled(enabled);
            action.connect_activate(clone!(
                #[weak(rename_to = page)]
                self,
                move |_, _| {
                    // After the menu's signal: the edit rebuilds the row the menu belongs to.
                    glib::idle_add_local_once(clone!(
                        #[weak]
                        page,
                        move || act(&page, index)
                    ));
                }
            ));
            group.add_action(&action);
        }
        row.insert_action_group("step", Some(&group));
        let options = gio::Menu::new();
        options.append(Some(&gettextrs::gettext("Options…")), Some("step.options"));
        let moves = gio::Menu::new();
        moves.append(Some(&gettextrs::gettext("Move Up")), Some("step.move-up"));
        moves.append(
            Some(&gettextrs::gettext("Move Down")),
            Some("step.move-down"),
        );
        let remove = gio::Menu::new();
        remove.append(Some(&gettextrs::gettext("Remove")), Some("step.remove"));
        let menu = gio::Menu::new();
        menu.append_section(None, &options);
        menu.append_section(None, &moves);
        menu.append_section(None, &remove);
        gtk::MenuButton::builder()
            .icon_name("view-more-symbolic")
            .tooltip_text(gettextrs::gettext("Step Menu"))
            .menu_model(&menu)
            .valign(gtk::Align::Center)
            .css_classes(["flat"])
            .build()
    }

    /// Dragging the whole row, and dropping a row on it: above it in its upper half, below it in
    /// its lower half, with a line in the accent colour where it lands (ui.md 1466 to 1470).
    fn drag_and_drop(&self, row: &adw::ActionRow, index: usize) {
        let source = gtk::DragSource::builder()
            .actions(gdk::DragAction::MOVE)
            .content(&gdk::ContentProvider::for_value(
                &u32::try_from(index).unwrap_or(u32::MAX).to_value(),
            ))
            .build();
        source.connect_drag_begin(clone!(
            #[weak]
            row,
            move |source, _| {
                source.set_icon(Some(&gtk::WidgetPaintable::new(Some(&row))), 0, 0);
                row.add_css_class("dragging");
            }
        ));
        source.connect_drag_end(clone!(
            #[weak]
            row,
            move |_, _, _| row.remove_css_class("dragging")
        ));
        row.add_controller(source);

        let target = gtk::DropTarget::new(u32::static_type(), gdk::DragAction::MOVE);
        target.connect_motion(clone!(
            #[weak]
            row,
            #[upgrade_or]
            gdk::DragAction::empty(),
            move |_, _, y| {
                let upper = upper_half(&row, y);
                mark(&row, Some(upper));
                gdk::DragAction::MOVE
            }
        ));
        target.connect_leave(clone!(
            #[weak]
            row,
            move |_| mark(&row, None)
        ));
        target.connect_drop(clone!(
            #[weak(rename_to = page)]
            self,
            #[weak]
            row,
            #[upgrade_or]
            false,
            move |_, value, _, y| {
                let Ok(from) = value.get::<u32>() else {
                    return false;
                };
                let before = if upper_half(&row, y) {
                    index
                } else {
                    index + 1
                };
                mark(&row, None);
                // After the drop's signal: the move rebuilds the row that took it.
                glib::idle_add_local_once(clone!(
                    #[weak]
                    page,
                    move || page.drop_step(from as usize, before)
                ));
                true
            }
        ));
        row.add_controller(target);
    }

    /// Moves step `from` in front of the step at `before` and keeps the focus on its menu.
    fn drop_step(&self, from: usize, before: usize) {
        if let Some(to) = self.edit(|editor| editor.drop_step(from, before)) {
            self.focus_menu(to);
        }
    }

    fn move_up(&self, index: usize) {
        if let Some(to) = index.checked_sub(1)
            && self.edit(|editor| editor.move_step(index, to)).is_some()
        {
            self.focus_menu(to);
        }
    }

    fn move_down(&self, index: usize) {
        if self
            .edit(|editor| editor.move_step(index, index + 1))
            .is_some()
        {
            self.focus_menu(index + 1);
        }
    }

    fn remove(&self, index: usize) {
        if self.edit(|editor| editor.remove(index)).is_some() {
            let count = self.imp().rows.borrow().len();
            self.focus_menu(index.min(count.saturating_sub(1)));
        }
    }

    /// Moves the keyboard's focus to the menu of step `index`, where the step now is.
    fn focus_menu(&self, index: usize) {
        if let Some((_, Some(menu))) = self.imp().rows.borrow().get(index) {
            menu.grab_focus();
        }
    }

    /// "Options…": the setup page of step `index` in step mode, whose changes are stored in the
    /// step at once (rule 16).
    fn open_step(&self, index: usize) {
        let Some(setup) = self
            .imp()
            .editor
            .borrow()
            .as_ref()
            .and_then(|editor| editor.step_setup(index))
        else {
            return;
        };
        let step = SetupPage::new(setup);
        step.connect_changed(clone!(
            #[weak(rename_to = page)]
            self,
            move |step| {
                if let Some(test) = step.test() {
                    page.edit(|editor| editor.replace(index, test));
                }
            }
        ));
        if let Some(window) = self.window() {
            window.push_page(&step);
        }
    }

    /// "Start": the Test view starts the sequence, through the alert when a warning applies.
    fn start(&self) {
        let Some(sequence) = self
            .imp()
            .editor
            .borrow()
            .as_ref()
            .map(|editor| editor.sequence().clone())
        else {
            return;
        };
        if let Some(window) = self.window() {
            window.test_view().start_sequence(sequence);
        }
    }

    /// "Duplicate" of a built-in sequence: the Test view saves the copy and opens its page.
    fn duplicate(&self) {
        let Some((name, sequence)) = self
            .imp()
            .editor
            .borrow()
            .as_ref()
            .map(|editor| (editor.title(), editor.sequence().clone()))
        else {
            return;
        };
        if let Some(window) = self.window() {
            window.test_view().duplicate(&name, &sequence);
        }
    }

    /// "Delete Sequence": the Test view's alert, then the main page.
    fn delete(&self) {
        let Some(file) = self.file() else {
            return;
        };
        if let Some(window) = self.window() {
            window.test_view().confirm_delete(file, &self.title());
        }
    }

    /// Connects the rows of the page to their edits.
    fn connect_rows(&self) {
        let imp = self.imp();
        imp.name.connect_changed(clone!(
            #[weak(rename_to = page)]
            self,
            move |row| page.edit_name(&row.text())
        ));
        imp.repeat.connect_value_notify(clone!(
            #[weak(rename_to = page)]
            self,
            move |row| {
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "the row's range is 1 to 50"
                )]
                let times = row.value().round() as u64;
                page.edit(|editor| editor.set_repeat(times));
            }
        ));
        imp.on_failure.connect_selected_notify(clone!(
            #[weak(rename_to = page)]
            self,
            move |row| {
                if let Some(on_failure) = ON_FAILURE.get(row.selected() as usize).copied() {
                    page.edit(|editor| editor.set_on_failure(on_failure));
                }
            }
        ));
    }

    /// The row "Name" changed: the title follows, and a name is saved at once.
    fn edit_name(&self, typed: &str) {
        if self.imp().syncing.get() {
            return;
        }
        let changed = self
            .imp()
            .editor
            .borrow_mut()
            .as_mut()
            .is_some_and(|editor| editor.set_name(typed));
        if changed {
            if let Some(title) = self.imp().editor.borrow().as_ref().map(Editor::title) {
                self.set_title(&title);
            }
            self.save();
        }
    }
}

/// Whether `y` is in the upper half of `row`.
fn upper_half(row: &adw::ActionRow, y: f64) -> bool {
    y < f64::from(row.height()) / 2.0
}

/// Shows the line of a drop above `row`, below it, or none.
fn mark(row: &adw::ActionRow, upper: Option<bool>) {
    row.remove_css_class("drop-above");
    row.remove_css_class("drop-below");
    match upper {
        Some(true) => row.add_css_class("drop-above"),
        Some(false) => row.add_css_class("drop-below"),
        None => {}
    }
}
