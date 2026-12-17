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
//
// Adapted from gtk-rs-skills/skills/gtk-rs-new-app/assets/template/src/window.rs at 16b5462ea6e4,
// originally MIT-licensed, Copyright (c) 2026 Roberto Leinardi

//! `StressWindow`: the main window (ui.md, "The window as a whole"): a navigation view whose root
//! page holds the four views, which keeps its size in `GSettings`.

use adw::{prelude::*, subclass::prelude::*};
use gtk::{gio, glib, glib::clone};

use crate::{
    application::Application, config, widgets::TestView, words::run::verdict as verdict_words,
};

mod close;
mod report;
mod run;

/// The views, by the names of their pages, in the order of the switcher and of Alt+1 to Alt+4.
pub(crate) const VIEWS: [&str; 4] = ["test", "sensors", "hardware", "history"];

mod imp {
    use std::cell::OnceCell;

    use adw::subclass::prelude::*;
    use gtk::{gio, glib, prelude::*};

    use crate::{
        config,
        widgets::{HardwareView, SensorsView, TestView},
    };

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/com/leinardi/Cautes/ui/window.ui")]
    pub struct Window {
        #[template_child]
        pub navigation_view: TemplateChild<adw::NavigationView>,
        #[template_child]
        pub stack: TemplateChild<adw::ViewStack>,
        #[template_child]
        pub view_title: TemplateChild<adw::WindowTitle>,
        #[template_child]
        pub primary_menu: TemplateChild<gio::Menu>,
        #[template_child]
        pub toast_overlay: TemplateChild<adw::ToastOverlay>,
        #[template_child]
        pub test_view: TemplateChild<TestView>,
        #[template_child]
        pub banner: TemplateChild<adw::Banner>,
        #[template_child]
        pub sensors_view: TemplateChild<SensorsView>,
        #[template_child]
        pub reset_statistics: TemplateChild<gtk::Button>,
        #[template_child]
        pub show_hidden: TemplateChild<gtk::ToggleButton>,
        #[template_child]
        pub hardware_view: TemplateChild<HardwareView>,
        #[template_child]
        pub history_view: TemplateChild<crate::widgets::HistoryView>,
        #[template_child]
        pub sort_button: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub copy_hardware: TemplateChild<gtk::Button>,
        /// The handlers on the application's run.
        pub run_handlers: std::cell::RefCell<
            Option<(
                glib::WeakRef<crate::run::StressRun>,
                Vec<glib::SignalHandlerId>,
            )>,
        >,
        /// The alert "Stop the Test?", while it is open.
        pub stop_alert: std::cell::RefCell<Option<adw::AlertDialog>>,
        pub settings: OnceCell<gio::Settings>,
        /// The alert "A Test Is Running" while it is open, with the close attempt it answers for.
        pub(crate) close_alert:
            std::cell::RefCell<Option<(crate::background::AttemptId, adw::AlertDialog)>>,
        /// The alert "Quit and Stop the Test?" while it is open.
        pub(crate) quit_alert: std::cell::RefCell<Option<adw::AlertDialog>>,
        /// The last toast shown, for the demo's check.
        #[cfg(test)]
        pub last_toast: std::cell::RefCell<Option<adw::Toast>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Window {
        const NAME: &'static str = "StressWindow";
        type Type = super::Window;
        type ParentType = adw::ApplicationWindow;

        fn class_init(klass: &mut Self::Class) {
            TestView::ensure_type();
            SensorsView::ensure_type();
            HardwareView::ensure_type();
            crate::widgets::HistoryView::ensure_type();
            klass.bind_template();
            klass.install_action("win.copy-hardware", None, |window, _, _| {
                // Rule 7: no shortcut acts while a dialog is open.
                if !window.dialog_open() {
                    window.copy_hardware();
                }
            });
            klass.install_action("win.reset-statistics", None, |window, _, _| {
                window.imp().sensors_view.reset_statistics();
            });
            klass.install_action("win.derived-power", None, |window, _, _| {
                window.open_derived_power();
            });
            klass.install_action("win.save-support-report", None, |window, _, _| {
                window.ask_support_report();
            });
            klass.install_action(
                "win.show-view",
                Some(glib::VariantTy::STRING),
                |window, _, view| {
                    if let Some(view) = view.and_then(glib::Variant::str) {
                        window.show_view(view);
                    }
                },
            );
            klass.install_action("win.start-quick-check", None, |window, _, _| {
                // Rule 7: no shortcut acts while a dialog is open.
                if !window.dialog_open() {
                    window
                        .test_view()
                        .start_sequence(engine::sequence::Sequence::quick_check());
                }
            });
            // Rule 7: Ctrl+. also acts while a dialog is open.
            klass.install_action("win.stop-test", None, |window, _, _| window.ask_stop());
            klass.install_action("win.close", None, |window, _, _| {
                // Rule 7: no shortcut acts while a dialog is open.
                if !window.dialog_open() {
                    window.close();
                }
            });
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for Window {
        fn dispose(&self) {
            if let Some((run, handlers)) = self.run_handlers.take()
                && let Some(run) = run.upgrade()
            {
                for handler in handlers {
                    run.disconnect(handler);
                }
            }
        }

        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            if config::is_devel() {
                obj.add_css_class("devel");
            }
            obj.load_window_state();
            // The narrow header bar shows the selected view's title.
            let view_title = self.view_title.get();
            self.stack.connect_visible_child_notify(move |stack| {
                let title = stack
                    .visible_child()
                    .and_then(|child| stack.page(&child).title());
                view_title.set_title(title.as_deref().unwrap_or_default());
            });
            self.stack.set_visible_child_name(super::VIEWS[0]);
            self.stack.notify("visible-child");
            obj.follow_sensors_view();
            // The conditions of the warnings are read again while a start is reachable: the Test
            // view, or a page pushed over it.
            let window = obj.downgrade();
            self.stack.connect_visible_child_name_notify(move |stack| {
                if let Some(window) = window.upgrade() {
                    window.update_conditions();
                    // The history may have changed while another view was shown.
                    if stack.visible_child_name().as_deref() == Some(super::VIEWS[0]) {
                        window.imp().test_view.refresh();
                    }
                }
            });
            // A sequence page left for anything but a step's options settles its name (rule 19).
            let window = obj.downgrade();
            self.navigation_view.connect_popped(move |_, page| {
                if let Some(page) = page.downcast_ref::<crate::widgets::SequencePage>()
                    && let Some(window) = window.upgrade()
                {
                    page.leave(&window);
                }
            });
            let window = obj.downgrade();
            self.navigation_view.connect_visible_page_notify(move |_| {
                if let Some(window) = window.upgrade() {
                    window.update_conditions();
                }
            });
        }
    }

    impl WidgetImpl for Window {
        fn map(&self) {
            self.parent_map();
            self.obj().update_conditions();
            // The launch smoke test waits for this line (RUST_LOG=cautes=debug).
            tracing::debug!("window mapped");
        }

        fn unmap(&self) {
            self.parent_unmap();
            self.obj().update_conditions();
        }
    }

    impl WindowImpl for Window {
        fn close_request(&self) -> glib::Propagation {
            let obj = self.obj();
            // Closing the window and quitting (ui.md): the application decides whether the
            // window hides, asks, or closes for good.
            let app = obj
                .application()
                .and_downcast::<crate::application::Application>();
            if let Some(app) = app
                && app.close_window() == glib::Propagation::Stop
            {
                return glib::Propagation::Stop;
            }
            // Closing the window leaves a sequence page too: its name is settled (rule 19).
            for page in self
                .navigation_view
                .navigation_stack()
                .iter::<glib::Object>()
                .flatten()
            {
                if let Some(page) = page.downcast_ref::<crate::widgets::SequencePage>() {
                    page.leave(&obj);
                }
            }
            if let Err(err) = self.obj().save_window_state() {
                tracing::warn!("Failed to save the window state: {err}");
            }
            self.parent_close_request()
        }
    }

    impl ApplicationWindowImpl for Window {}
    impl AdwApplicationWindowImpl for Window {}
}

glib::wrapper! {
    pub struct Window(ObjectSubclass<imp::Window>)
        @extends adw::ApplicationWindow, gtk::ApplicationWindow, gtk::Window, gtk::Widget,
        @implements gio::ActionGroup, gio::ActionMap, gtk::Accessible, gtk::Buildable,
                    gtk::ConstraintTarget, gtk::Native, gtk::Root, gtk::ShortcutManager;
}

impl Window {
    pub fn new(app: &Application) -> Self {
        let window: Self = glib::Object::builder().property("application", app).build();
        window.imp().test_view.bind(app);
        window.imp().sensors_view.bind(app);
        window.imp().hardware_view.bind(app);
        window.imp().history_view.bind(app);
        window.follow_history_view();
        window.follow_run(app);
        // The demo mode's review controls lead the primary menu. Here and not in constructed():
        // GtkWindow:application is set only after construction.
        if app.demo_controls().is_some() {
            window
                .imp()
                .primary_menu
                .prepend_section(Some("Demo"), &crate::demo::controls::Demo::menu());
        }
        window
    }

    /// The primary menu, for the demo's check.
    #[cfg(test)]
    pub(crate) fn primary_menu(&self) -> gio::Menu {
        self.imp().primary_menu.get()
    }

    /// The Test view.
    pub(crate) fn test_view(&self) -> TestView {
        self.imp().test_view.get()
    }

    /// Pushes `page` over the main page.
    pub(crate) fn push_page(&self, page: &impl IsA<adw::NavigationPage>) {
        self.imp().navigation_view.push(page);
    }

    /// Returns to the main page, in the view it shows.
    pub(crate) fn show_main_page(&self) {
        self.imp().navigation_view.pop_to_tag("main");
    }

    /// Opens the page of the past run whose record is in `directory`: read back off the main
    /// thread, then pushed, and `opened` called; the toast "The result could not be read." when it
    /// cannot be.
    pub(crate) fn open_result(
        &self,
        directory: std::path::PathBuf,
        opened: impl FnOnce() + 'static,
    ) {
        self.read_result(directory, opened, |window| {
            window.toast(&crate::words::run::result::not_read());
        });
    }

    /// Opens the page of the past run whose record is in `directory`, as [`Self::open_result`]
    /// does; `failed` is called, and nothing shown, when it cannot be read.
    pub(crate) fn open_result_or(
        &self,
        directory: std::path::PathBuf,
        failed: impl FnOnce() + 'static,
    ) {
        self.read_result(directory, || {}, move |_| failed());
    }

    /// Reads the past run in `directory` off the main thread, then pushes its page and calls
    /// `opened`, or calls `failed`.
    fn read_result(
        &self,
        directory: std::path::PathBuf,
        opened: impl FnOnce() + 'static,
        failed: impl FnOnce(&Self) + 'static,
    ) {
        let Some(app) = self
            .application()
            .and_downcast::<crate::application::Application>()
        else {
            return;
        };
        let libexec = app.paths().libexec.clone();
        // The machine shown, which "Retest Affected Cores…" compares with the run's.
        let machine = app
            .conditions()
            .and_then(|conditions| Some((conditions.reads(), conditions.source()?)));
        glib::spawn_future_local(clone!(
            #[weak(rename_to = window)]
            self,
            #[weak]
            app,
            async move {
                let read = gio::spawn_blocking(move || {
                    let inventory = engine::inventory::Inventory::probe(&libexec);
                    let past = crate::run::replay(&directory, &inventory);
                    let retest = match (&past, machine) {
                        (Ok(past), Some((reads, source))) => crate::retest::Offer::of(
                            &past.info,
                            &past.state,
                            past.private.as_ref(),
                            &reads.facts(&source),
                        ),
                        _ => crate::retest::Offer::Hidden,
                    };
                    (past, crate::time::local_zone(), retest)
                })
                .await;
                match read {
                    Ok((Ok(past), zone, retest)) => {
                        let page = crate::widgets::ResultPage::new(past, zone, &app, &retest);
                        page.follow_narrow(&window.test_view());
                        window.push_page(&page);
                        opened();
                    }
                    Ok((Err(error), _, _)) => {
                        tracing::warn!(%error, "A past run could not be read");
                        failed(&window);
                    }
                    Err(_) => {
                        tracing::error!("Reading a past run panicked");
                        failed(&window);
                    }
                }
            }
        ));
    }

    /// Opens the share dialog of `past`, dated in `zone`.
    pub(crate) fn share_past(&self, past: std::rc::Rc<crate::run::Past>, zone: jiff::tz::TimeZone) {
        let Some(app) = self
            .application()
            .and_downcast::<crate::application::Application>()
        else {
            return;
        };
        crate::widgets::ShareDialog::new(past, zone, &app, self).present(Some(self));
    }

    /// Opens the share dialog of the run whose record is in `directory`: read back off the main
    /// thread first; the toast "The result could not be read." when it cannot be.
    pub(crate) fn share_record(&self, directory: std::path::PathBuf) {
        let Some(app) = self
            .application()
            .and_downcast::<crate::application::Application>()
        else {
            return;
        };
        let libexec = app.paths().libexec.clone();
        glib::spawn_future_local(clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let read = gio::spawn_blocking(move || {
                    let inventory = engine::inventory::Inventory::probe(&libexec);
                    (
                        crate::run::replay(&directory, &inventory),
                        crate::time::local_zone(),
                    )
                })
                .await;
                match read {
                    Ok((Ok(past), zone)) => window.share_past(std::rc::Rc::new(past), zone),
                    Ok((Err(error), _)) => {
                        tracing::warn!(%error, "A past run could not be read to be shared");
                        window.toast(&crate::words::run::result::not_read());
                    }
                    Err(_) => {
                        tracing::error!("Reading a past run to share it panicked");
                        window.toast(&crate::words::run::result::not_read());
                    }
                }
            }
        ));
    }

    /// The result page on top, if one is.
    pub(crate) fn result_page(&self) -> Option<crate::widgets::ResultPage> {
        self.imp()
            .navigation_view
            .visible_page()
            .and_downcast::<crate::widgets::ResultPage>()
    }

    /// The setup page on top, if one is.
    pub(crate) fn setup_page(&self) -> Option<crate::widgets::SetupPage> {
        self.imp()
            .navigation_view
            .visible_page()
            .and_downcast::<crate::widgets::SetupPage>()
    }

    /// Returns from the page on top to the one below, as its back button does.
    #[cfg(test)]
    pub(crate) fn pop_page(&self) {
        self.imp().navigation_view.pop();
    }

    /// The sequence page on top, if one is.
    pub(crate) fn sequence_page(&self) -> Option<crate::widgets::SequencePage> {
        self.imp()
            .navigation_view
            .visible_page()
            .and_downcast::<crate::widgets::SequencePage>()
    }

    /// The pages of the sequence in `file`.
    fn sequence_pages(&self, file: &std::path::Path) -> Vec<crate::widgets::SequencePage> {
        let pages = self.imp().navigation_view.navigation_stack();
        pages
            .iter::<glib::Object>()
            .flatten()
            .filter_map(|page| page.downcast::<crate::widgets::SequencePage>().ok())
            .filter(|page| page.file().as_deref() == Some(file))
            .collect()
    }

    /// Tells the pages of the sequence in `file` that it is being deleted, so they save nothing
    /// more; they are returned, to be told should the deletion fail, also once left.
    pub(crate) fn forget_sequence(
        &self,
        file: &std::path::Path,
    ) -> Vec<crate::widgets::SequencePage> {
        let pages = self.sequence_pages(file);
        for page in &pages {
            page.forget();
        }
        pages
    }

    /// The page on top.
    pub(crate) fn visible_page(&self) -> Option<adw::NavigationPage> {
        self.imp().navigation_view.visible_page()
    }

    /// Shows a toast saying `text` over the window, as plain text: a sequence's name comes from a
    /// file and is never read as markup.
    pub(crate) fn toast(&self, text: &str) {
        let toast = adw::Toast::builder().title(text).use_markup(false).build();
        #[cfg(test)]
        self.imp().last_toast.replace(Some(toast.clone()));
        self.imp().toast_overlay.add_toast(toast);
    }

    /// Opens the Derived Power dialog on the machine as it is now; nothing where the setup is not
    /// offered (ui.md, "The dialog"). The machine is read off the main thread, the first time only;
    /// meanwhile the buttons that open the dialog show a spinner, and another click is ignored
    /// (ui.md, "Loading").
    pub(crate) fn open_derived_power(&self) {
        let Some(app) = self.application().and_downcast::<Application>() else {
            return;
        };
        let Some(conditions) = app.conditions().cloned() else {
            return;
        };
        let Some(source) = conditions.source() else {
            return;
        };
        if conditions.derived_power_pending() {
            return;
        }
        let reads = conditions.reads();
        let read = reads.snapshot_read(&source);
        conditions.set_derived_power_pending(read.is_none());
        glib::spawn_future_local(clone!(
            #[weak(rename_to = window)]
            self,
            #[weak]
            conditions,
            async move {
                let snapshot = match read {
                    Some(snapshot) => Ok(snapshot),
                    None => gio::spawn_blocking(move || reads.snapshot(&source)).await,
                };
                conditions.set_derived_power_pending(false);
                let Ok(snapshot) = snapshot else {
                    tracing::error!("Reading the machine for the Derived Power dialog panicked");
                    return;
                };
                let machine::derived::Offer::Available { currents, voltages } =
                    machine::derived::offer(&snapshot.sensors, &snapshot.power)
                else {
                    return;
                };
                let Some(settings) = window
                    .application()
                    .and_downcast::<Application>()
                    .and_then(|app| app.sensor_settings())
                else {
                    return;
                };
                let dialog = crate::widgets::DerivedPowerDialog::new(
                    &window,
                    &conditions,
                    snapshot.sensors.clone(),
                    (currents, voltages),
                    settings,
                );
                dialog.present(Some(&window));
            }
        ));
    }

    /// Shows `toast` over the window: a toast with a button, as "Undo" of a hidden sensor.
    pub(crate) fn add_toast(&self, toast: adw::Toast) {
        #[cfg(test)]
        self.imp().last_toast.replace(Some(toast.clone()));
        self.imp().toast_overlay.add_toast(toast);
    }

    /// The Sensors view.
    pub(crate) fn sensors_view(&self) -> crate::widgets::SensorsView {
        self.imp().sensors_view.get()
    }

    /// The Hardware view and its header button, for the demo.
    pub(crate) fn hardware_view(&self) -> (crate::widgets::HardwareView, gtk::Button) {
        let imp = self.imp();
        (imp.hardware_view.get(), imp.copy_hardware.get())
    }

    /// Shows the History view's sort menu on that view, insensitive while the history is empty,
    /// with the icon of its direction (ui.md, "Sorting").
    fn follow_history_view(&self) {
        let imp = self.imp();
        let view = imp.history_view.get();
        self.insert_action_group("history", Some(&view.actions()));
        imp.sort_button.set_menu_model(Some(&view.sort_menu()));
        let update = clone!(
            #[weak(rename_to = window)]
            self,
            move || {
                let imp = window.imp();
                let view = &imp.history_view;
                imp.sort_button
                    .set_visible(imp.stack.visible_child_name().as_deref() == Some(VIEWS[3]));
                imp.sort_button.set_sensitive(!view.is_empty());
                imp.sort_button.set_icon_name(if view.is_ascending() {
                    "view-sort-ascending-symbolic"
                } else {
                    "view-sort-descending-symbolic"
                });
            }
        );
        let on_view = update.clone();
        imp.stack
            .connect_visible_child_name_notify(move |_| on_view());
        let on_empty = update.clone();
        view.connect_notify_local(Some("empty"), move |_, _| on_empty());
        let on_direction = update.clone();
        view.connect_notify_local(Some("ascending"), move |_, _| on_direction());
        update();
    }

    /// "Clear History…": the alert, then every record deleted off the main thread, the Test view
    /// cleared of a finished run whose record went (rule 49), the main page and the toast; a run
    /// still being saved is kept, and the toast says so (ui.md, "Page \"Data\"").
    pub(crate) fn clear_history(&self) {
        use crate::words::history as words;
        let alert =
            adw::AlertDialog::new(Some(&words::clear_heading()), Some(&words::clear_body()));
        alert.add_responses(&[
            ("cancel", &gettextrs::gettext("Cancel")),
            ("clear", &words::clear_response()),
        ]);
        alert.set_response_appearance("clear", adw::ResponseAppearance::Destructive);
        alert.set_default_response(Some("cancel"));
        alert.set_close_response("cancel");
        glib::spawn_future_local(clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                if alert.choose_future(Some(&window)).await != "clear" {
                    return;
                }
                let Some(app) = window.application().and_downcast::<Application>() else {
                    return;
                };
                let runs = app.paths().runs.clone();
                let Ok(cleared) = gio::spawn_blocking(move || crate::history::clear(&runs)).await
                else {
                    tracing::error!("Clearing the history panicked");
                    window.toast(&words::not_cleared());
                    return;
                };
                app.reread_history();
                window.imp().test_view.forget_records(&cleared.removed);
                window.show_main_page();
                let toast = match (cleared.removed.is_empty(), cleared.failed) {
                    (_, 0) => words::cleared(cleared.kept),
                    (true, _) => words::not_cleared(),
                    (false, _) => words::partly_cleared(),
                };
                window.toast(&toast);
            }
        ));
    }

    /// The History view and its sort menu (the demo's capture and checks).
    pub(crate) fn history_view(&self) -> (crate::widgets::HistoryView, gtk::MenuButton) {
        let imp = self.imp();
        (imp.history_view.get(), imp.sort_button.get())
    }

    /// Shows the Sensors view's header buttons on that view of a machine with sensors, and
    /// follows "Show Hidden Sensors" in the toggle's icon and tooltip.
    fn follow_sensors_view(&self) {
        let imp = self.imp();
        let update = clone!(
            #[weak(rename_to = window)]
            self,
            move || {
                let imp = window.imp();
                let shown = imp.stack.visible_child_name().as_deref() == Some(VIEWS[1])
                    && imp.sensors_view.has_sensors();
                imp.reset_statistics.set_visible(shown);
                imp.show_hidden.set_visible(shown);
                imp.copy_hardware
                    .set_visible(imp.stack.visible_child_name().as_deref() == Some(VIEWS[2]));
            }
        );
        let on_view = update.clone();
        imp.stack
            .connect_visible_child_name_notify(move |_| on_view());
        imp.sensors_view
            .connect_notify_local(Some("has-sensors"), move |_, _| update());
        // "Copy as Text" waits while the Hardware view waits for the machine (ui.md, "Loading").
        imp.hardware_view.connect_notify_local(
            Some("loading"),
            clone!(
                #[weak(rename_to = window)]
                self,
                move |view, _| window.action_set_enabled("win.copy-hardware", !view.is_loading())
            ),
        );
        imp.show_hidden.connect_active_notify(|toggle| {
            let (icon, tooltip) = if toggle.is_active() {
                (
                    "view-reveal-symbolic",
                    gettextrs::gettext("Hide Hidden Sensors"),
                )
            } else {
                (
                    "view-conceal-symbolic",
                    gettextrs::gettext("Show Hidden Sensors"),
                )
            };
            toggle.set_icon_name(icon);
            toggle.set_tooltip_text(Some(&tooltip));
            toggle.update_property(&[gtk::accessible::Property::Label(&tooltip)]);
        });
    }

    /// Copies the hardware text to the clipboard and says so (ui.md, "Copy as Text").
    fn copy_hardware(&self) {
        glib::spawn_future_local(clone!(
            #[weak(rename_to = window)]
            self,
            async move {
                let Some(text) = window.imp().hardware_view.text().await else {
                    tracing::warn!("No hardware text to copy: the machine could not be read");
                    return;
                };
                window.clipboard().set_text(&text);
                window.toast(&crate::words::hardware::copied());
            }
        ));
    }

    /// The alert "Could Not Start the Test" with `body` and the support report's hint (ui.md,
    /// "When a run cannot start, or its record is not saved").
    pub(crate) fn alert_start_failed(&self, body: &str) {
        let body = format!("{body}\n\n{}", crate::words::report::start_failed_hint());
        let alert =
            adw::AlertDialog::new(Some(&verdict_words::start_failed_heading()), Some(&body));
        alert.add_response("close", &verdict_words::start_failed_close());
        alert.add_response("report", &crate::words::report::action());
        alert.set_response_appearance("report", adw::ResponseAppearance::Suggested);
        alert.set_default_response(Some("report"));
        alert.set_close_response("close");
        alert.connect_response(
            None,
            clone!(
                #[weak(rename_to = window)]
                self,
                move |_, response| {
                    if response == "report" {
                        window.ask_support_report();
                    }
                }
            ),
        );
        alert.present(Some(self));
    }

    /// The last toast shown, for the demo's check.
    #[cfg(test)]
    pub(crate) fn last_toast(&self) -> Option<adw::Toast> {
        self.imp().last_toast.borrow().clone()
    }

    /// Reads the conditions of the warnings again every second while a start is reachable, and the
    /// clocks and counters while the Sensors view is shown.
    fn update_conditions(&self) {
        let imp = self.imp();
        let view = imp.stack.visible_child_name();
        let pushed = imp.navigation_view.navigation_stack().n_items() > 1;
        let reachable = view.as_deref() == Some(VIEWS[0]) || pushed;
        let sensors_shown = view.as_deref() == Some(VIEWS[1]) && !pushed;
        let conditions = self
            .application()
            .and_downcast::<Application>()
            .and_then(|app| app.conditions().cloned());
        if let Some(conditions) = conditions {
            conditions.set_active(reachable && self.is_mapped());
            conditions.set_sensors_shown(sensors_shown && self.is_mapped());
        }
    }

    /// Closes the dialog open over the window, if any, as if it was dismissed.
    pub(crate) fn close_dialog(&self) {
        if let Some(dialog) = self.visible_dialog() {
            dialog.force_close();
        }
    }

    /// Whether a dialog is open over the window: shortcuts do nothing then (rule 7).
    pub(crate) fn dialog_open(&self) -> bool {
        self.visible_dialog().is_some()
    }

    /// Whether the window shows the base of the demo's states: the Test view's main page.
    pub(crate) fn shows_base(&self) -> bool {
        let imp = self.imp();
        imp.stack.visible_child_name().as_deref() == Some(VIEWS[0])
            && imp.navigation_view.navigation_stack().n_items() == 1
    }

    /// Whether `view` is the view selected, for the demo.
    pub(crate) fn shows_view(&self, view: &str) -> bool {
        self.imp().stack.visible_child_name().as_deref() == Some(view)
    }

    /// Turns "Show Hidden Sensors" on or off, as a click would, for the demo.
    pub(crate) fn set_show_hidden(&self, shown: bool) {
        self.imp().show_hidden.set_active(shown);
    }

    /// Whether the Test view is the view selected, whatever page is pushed over it.
    pub(crate) fn shows_test_view(&self) -> bool {
        self.imp().stack.visible_child_name().as_deref() == Some(VIEWS[0])
    }

    /// Shows the Test view's main page, whatever view and pages were shown: where a run that
    /// starts shows, and the base of the demo's states.
    pub(crate) fn show_base(&self) {
        let imp = self.imp();
        imp.stack.set_visible_child_name(VIEWS[0]);
        imp.navigation_view.pop_to_tag("main");
    }

    /// Selects the view named `view` and returns to the main page (Alt+1 to Alt+4).
    pub(crate) fn show_view(&self, view: &str) {
        if self.dialog_open() || !VIEWS.contains(&view) {
            return;
        }
        let imp = self.imp();
        imp.stack.set_visible_child_name(view);
        imp.navigation_view.pop_to_tag("main");
    }

    fn settings(&self) -> &gio::Settings {
        self.imp()
            .settings
            .get_or_init(|| gio::Settings::new(config::APP_ID))
    }

    fn load_window_state(&self) {
        let settings = self.settings();
        self.set_default_size(settings.int("window-width"), settings.int("window-height"));
        if settings.boolean("is-maximized") {
            self.maximize();
        }
    }

    fn save_window_state(&self) -> Result<(), glib::BoolError> {
        let settings = self.settings();
        let (width, height) = self.default_size();
        settings.set_int("window-width", width)?;
        settings.set_int("window-height", height)?;
        settings.set_boolean("is-maximized", self.is_maximized())?;
        Ok(())
    }
}
