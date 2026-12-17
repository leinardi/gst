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
// Adapted from gtk-rs-skills/skills/gtk-rs-new-app/assets/template/src/application.rs at 16b5462ea6e4,
// originally MIT-licensed, Copyright (c) 2026 Roberto Leinardi

//! `StressApplication`: the single-instance application object and its actions.

mod background;
mod demo_runs;
mod notify;
mod tray;

pub(crate) use background::QuitIntent;
pub(crate) use notify::Withdraw;

use adw::{prelude::*, subclass::prelude::*};
use gtk::{
    gio,
    glib::{self, clone},
};

use std::{
    cell::Cell,
    sync::{Arc, Mutex, atomic::AtomicU64},
};

use crate::{
    conditions::{Conditions, Tickets},
    config,
    demo::{
        self, Capture, Case, Machine, State,
        capture::{self, manifest::Width},
        controls::Demo,
        seed,
    },
    machine_source::MachineSource,
    paths::Paths,
    run::{End, StressRun},
    sensor_settings::{SensorSettings, Store},
    sequences::Queue,
    window::{self, Window},
    words::{about as about_words, run::verdict as verdict_words},
};

/// The version of a build the release workflow has not versioned yet.
const UNRELEASED_VERSION: &str = "0.0.0";

/// The issue tracker, About's "Support Questions" too (ui.md, "Support report").
const ISSUES: &str = "https://github.com/leinardi/cautes/issues";

/// The demo mode, when the application runs in it.
#[derive(Debug)]
pub(crate) struct DemoMode {
    /// What `demo::prepare` made: the temporary root lives as long as the application.
    session: demo::Session,
    /// The review controls.
    controls: Demo,
    /// The recording of the first machine, until `startup` takes it.
    root: std::cell::RefCell<Option<machine::Root>>,
    /// The tickets of the reseeding, so that only the last state chosen is applied.
    tickets: Tickets,
    /// The ticket of the last state chosen, read by the reseeding jobs: one that is no longer the
    /// last stops before it touches the files.
    latest: Arc<AtomicU64>,
    /// Held by a reseeding job for as long as it writes, so that jobs run one at a time.
    reseeding: Arc<Mutex<()>>,
    /// The machine and the state applied last; `None` while one is being applied.
    applied: Cell<Option<(Machine, State)>>,
    /// The case of the state applied last.
    applied_case: Cell<Case>,
    /// The capture asked for, if any.
    capture: Option<Capture>,
    /// The scripted run that plays, once it started.
    playing: std::cell::RefCell<Option<demo::player::Playing>>,
    /// Set while the demo itself turns "On Battery" on, so that it is not taken as a switch.
    switching_battery: Cell<bool>,
    /// The writers of the runs let go, waited for by the next reseeding under its lock before it
    /// removes the history's directory.
    writers: Arc<Mutex<Vec<engine::record::WriterDone>>>,
    /// Whether the capture has started: it starts once, with the first window.
    capture_started: Cell<bool>,
    /// Whether the capture failed, so that the process exits with 1.
    capture_failed: Cell<bool>,
    /// What the sensor cases set on A, read with the sensor settings.
    sensor_cases: std::cell::RefCell<Option<demo::pins::SensorCases>>,
    /// The case whose sensor settings are in place: `Case::Plain` when the demo set none.
    sensor_case: Cell<Case>,
    /// Whether the page of `--view` and `--dialog` was opened: once, on the first state.
    page_opened: Cell<bool>,
}

mod imp {
    use std::{
        cell::{OnceCell, RefCell},
        sync::Arc,
    };

    use adw::subclass::prelude::*;
    use gtk::{gio, glib, prelude::*};

    use crate::{
        conditions::Conditions, config, paths::Paths, sensor_settings::Store, sequences::Queue,
        window::Window,
    };

    #[derive(Debug, Default)]
    pub struct Application {
        /// Where the application keeps its files, set once by [`super::Application::new`].
        pub(super) paths: OnceCell<Paths>,
        /// The conditions of the warnings, sampled for as long as the application runs.
        pub(super) conditions: OnceCell<Conditions>,
        /// The queue that saves and deletes the user's sequences.
        pub(super) sequences: OnceCell<Queue>,
        /// The sensor settings, once read off the main thread.
        pub(super) sensor_settings: RefCell<Option<Store>>,
        /// The history the window lists, read once at start.
        pub(super) history: OnceCell<crate::history::History>,
        /// Held while the queue or the sensor settings' writer has work, so the application does
        /// not end before it is written.
        pub(super) hold: RefCell<Option<gio::ApplicationHoldGuard>>,
        /// The demo mode of Devel builds; set once by [`super::Application::demo`].
        pub(super) demo: OnceCell<super::DemoMode>,
        /// The run: the one place a run lives.
        pub(super) run: crate::run::StressRun,
        /// Held from a run's start until its session returned.
        pub(super) run_hold: RefCell<Option<gio::ApplicationHoldGuard>>,
        /// Held while the window is hidden with no run, so Cautes stays in the tray.
        pub(super) background_hold: RefCell<Option<gio::ApplicationHoldGuard>>,
        /// Whether, and when, the application quits.
        pub(super) quit_intent: std::cell::Cell<super::QuitIntent>,
        /// The close attempts.
        pub(super) closer: RefCell<crate::background::Attempts>,
        /// The Background portal's request of the current close attempt.
        pub(super) asking: RefCell<super::background::Asking>,
        /// Whether Cautes runs in a Flatpak sandbox, read once at start.
        pub(super) sandboxed: std::cell::Cell<bool>,
        /// Whether a tray shows Cautes's icon.
        pub(super) tray_available: std::cell::Cell<bool>,
        /// The tray, from `startup` on, outside the demo.
        pub(super) tray: RefCell<crate::tray::TrayLifecycle<crate::tray::TrayHandle>>,
        /// Where every tray sends its clicks, from `startup`.
        pub(super) tray_actions: OnceCell<async_channel::Sender<crate::tray::TrayMessage>>,
        /// What the tray reads its menu from.
        pub(super) tray_model: crate::tray::ModelSlot,
        /// The model last published to the tray, so an unchanged one is not sent again.
        pub(super) tray_published: RefCell<crate::tray_model::Published>,
        /// The desktop notifications, from `startup`.
        pub(super) notifications: OnceCell<crate::notify::Notifications>,
        /// The demo's notifications, recorded.
        pub(super) recording: OnceCell<std::rc::Rc<crate::notify::Recording>>,
        /// The conditions' handler that updates the tray on every sample, while a tray host shows
        /// it.
        pub(super) tray_feed: RefCell<Option<glib::SignalHandlerId>>,
        /// The portal, connected once on first use.
        pub(super) portal: crate::portal::Connector,
        /// Suspend and idle inhibited while a run lives.
        pub(super) inhibition: OnceCell<crate::inhibit::Inhibition>,
        /// The application's settings.
        pub(super) settings: OnceCell<gio::Settings>,
        /// The Preferences dialog while it is open, so the action shows it instead of a second.
        pub(super) preferences: glib::WeakRef<crate::widgets::PreferencesDialog>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Application {
        const NAME: &'static str = "StressApplication";
        type Type = super::Application;
        type ParentType = adw::Application;
    }

    impl ObjectImpl for Application {
        fn signals() -> &'static [glib::subclass::Signal] {
            static SIGNALS: std::sync::LazyLock<Vec<glib::subclass::Signal>> =
                std::sync::LazyLock::new(|| {
                    vec![
                        glib::subclass::Signal::builder("sensor-settings-changed").build(),
                        // The tray or the background right changed (Application::desktop).
                        glib::subclass::Signal::builder("desktop-changed").build(),
                    ]
                });
            SIGNALS.as_ref()
        }
    }

    impl ApplicationImpl for Application {
        // Runs once per process: register actions and accelerators here.
        fn startup(&self) {
            // Chain up first: it initializes GTK and libadwaita (styles, icons, shortcuts).
            self.parent_startup();
            gtk::Window::set_default_icon_name(config::APP_ID);
            let app = self.obj();
            app.setup_actions();
            app.setup_background();
            app.setup_notifications();
            app.setup_run();
            let source = Arc::new(app.first_machine());
            let conditions = Conditions::new(source);
            conditions.start();
            self.conditions.set(conditions).ok();
            match Queue::start() {
                Ok(queue) => {
                    self.sequences.set(queue).ok();
                }
                Err(error) => {
                    tracing::error!("The queue of the sequences could not start: {error}");
                }
            }
            app.load_sensor_settings();
            app.setup_demo();
            // After the demo seeded its records: retention, then the list (rule 48).
            let history = crate::history::History::new(app.paths().runs.clone());
            history.start(crate::settings::keep_runs(&gio::Settings::new(
                config::APP_ID,
            )));
            self.history.set(history).ok();
            if app.capture().is_some() {
                if let Some(conditions) = self.conditions.get() {
                    conditions.freeze_demo_feed();
                }
                crate::demo::capture::pin_look();
            }
            app.setup_tray();
            // Every window, the checks' too, is followed by the tray's Show / Hide and the demo's
            // "Close the Window".
            app.connect_window_added(|app, window| {
                if let Some(window) = window.downcast_ref::<Window>() {
                    app.follow_window_for_tray(window);
                    app.follow_window_for_demo(window);
                }
            });
        }

        fn shutdown(&self) {
            self.obj().stop_tray();
            if let Some(conditions) = self.conditions.get() {
                // The forwarding thread ends with the sampler; nothing waits for it.
                drop(conditions.stop());
            }
            // The last edit of the sensor settings is written before the process ends.
            if let Some(store) = self.sensor_settings.take() {
                store.finish();
            }
            self.parent_shutdown();
        }

        // Runs on every launch, including a second launch of the single instance: present the
        // existing window instead of opening a new one.
        fn activate(&self) {
            self.parent_activate();
            let app = self.obj();
            if let Some(window) = app.main_window() {
                // A launch shows the window again, hidden or not.
                app.show_window(super::Withdraw::KeepsTesting);
                app.start_capture(window.upcast_ref());
                return;
            }
            let window = Window::new(&app);
            window.present();
            app.open_shown_run(&window);
            app.start_capture(window.upcast_ref());
        }
    }

    impl GtkApplicationImpl for Application {}
    impl AdwApplicationImpl for Application {}
}

glib::wrapper! {
    pub struct Application(ObjectSubclass<imp::Application>)
        @extends adw::Application, gtk::Application, gio::Application,
        @implements gio::ActionGroup, gio::ActionMap;
}

impl Application {
    /// The application, keeping its files in `paths`.
    pub(crate) fn new(paths: Paths) -> Self {
        let app: Self = glib::Object::builder()
            .property("application-id", config::APP_ID)
            // Without this, a .Devel app id would make libadwaita look for its resources under
            // the wrong path.
            .property("resource-base-path", config::RESOURCE_BASE_PATH)
            .build();
        if app.imp().paths.set(paths).is_err() {
            tracing::error!("The application's paths were already set");
        }
        app
    }

    /// The application in the demo mode of `session`, its first machine replayed from `root`,
    /// taking the shots of `capture` if one is asked for. It does not take the single instance's
    /// name, so a running Devel instance is untouched.
    pub(crate) fn demo(
        session: demo::Session,
        root: machine::Root,
        capture: Option<Capture>,
    ) -> Self {
        let app: Self = glib::Object::builder()
            .property("application-id", config::APP_ID)
            .property("resource-base-path", config::RESOURCE_BASE_PATH)
            .property("flags", gio::ApplicationFlags::NON_UNIQUE)
            .build();
        let imp = app.imp();
        imp.paths.set(session.paths()).ok();
        let controls = Demo::new(session.args(), session.switches());
        imp.demo
            .set(DemoMode {
                session,
                controls,
                root: std::cell::RefCell::new(Some(root)),
                tickets: Tickets::default(),
                latest: Arc::default(),
                reseeding: Arc::default(),
                applied: Cell::new(None),
                applied_case: Cell::new(Case::Plain),
                capture,
                playing: std::cell::RefCell::new(None),
                switching_battery: Cell::new(false),
                writers: Arc::default(),
                capture_started: Cell::new(false),
                capture_failed: Cell::new(false),
                sensor_cases: std::cell::RefCell::new(None),
                sensor_case: Cell::new(Case::Plain),
                page_opened: Cell::new(false),
            })
            .ok();
        app
    }

    /// The review controls, in the demo mode.
    pub(crate) fn demo_controls(&self) -> Option<&Demo> {
        self.imp().demo.get().map(|demo| &demo.controls)
    }

    /// The machine and the state the demo applied last; `None` while one is being applied, and
    /// outside the demo mode.
    pub(crate) fn demo_applied(&self) -> Option<(Machine, State)> {
        self.imp().demo.get().and_then(|demo| demo.applied.get())
    }

    /// The case of the state the demo applied last; `None` while one is being applied, and
    /// outside the demo mode.
    pub(crate) fn demo_case(&self) -> Option<Case> {
        let demo = self.imp().demo.get()?;
        demo.applied.get().map(|_| demo.applied_case.get())
    }

    /// The capture asked for, in the demo mode.
    fn capture(&self) -> Option<&Capture> {
        self.imp().demo.get().and_then(|demo| demo.capture.as_ref())
    }

    /// Starts the capture in `window`, once, if one is asked for.
    fn start_capture(&self, window: &gtk::Window) {
        let Some(demo) = self.imp().demo.get() else {
            return;
        };
        let (Some(capture), Some(window)) = (&demo.capture, window.downcast_ref::<Window>()) else {
            return;
        };
        if !demo.capture_started.replace(true) {
            capture::start(self, window, capture);
        }
    }

    /// Ends the capture with a failure: the application quits and the process exits with 1.
    pub(crate) fn fail_capture(&self, message: &str) {
        tracing::error!("Capture: {message}");
        if let Some(demo) = self.imp().demo.get() {
            demo.capture_failed.set(true);
        }
        self.quit();
    }

    /// The process's exit code after the application ran to `code`: a failure after a failed
    /// capture.
    pub(crate) fn exit_code(&self, code: glib::ExitCode) -> glib::ExitCode {
        let failed = self
            .imp()
            .demo
            .get()
            .is_some_and(|demo| demo.capture_failed.get());
        if failed {
            glib::ExitCode::FAILURE
        } else {
            code
        }
    }

    /// The machine the application starts on: this one, or the demo's first.
    fn first_machine(&self) -> MachineSource {
        if let Some(demo) = self.imp().demo.get()
            && let Some(root) = demo.root.take()
        {
            let args = demo.session.args();
            return MachineSource::demo(
                root,
                args.state.machine(args.machine),
                demo.session.switches(),
            );
        }
        MachineSource::live(self.paths())
    }

    /// Installs the review controls' actions and applies the first state.
    fn setup_demo(&self) {
        let Some(demo) = self.imp().demo.get() else {
            return;
        };
        for action in demo.controls.actions() {
            self.add_action(&action);
        }
        let controls = &demo.controls;
        for property in ["machine", "state", "case"] {
            controls.connect_notify_local(
                Some(property),
                clone!(
                    #[weak(rename_to = app)]
                    self,
                    move |_, _| app.apply_demo_state()
                ),
            );
        }
        for switch in demo::Switch::ALL {
            controls.connect_notify_local(
                Some(demo::controls::switch_property(switch)),
                clone!(
                    #[weak(rename_to = app)]
                    self,
                    move |_, _| {
                        if let Some(conditions) = app.conditions() {
                            conditions.switches_changed();
                        }
                        if switch == demo::Switch::OnBattery {
                            app.demo_on_battery_changed();
                        }
                    }
                ),
            );
        }
        self.setup_demo_desktop(controls);
        controls.connect_notify_local(
            Some("speed"),
            clone!(
                #[weak(rename_to = app)]
                self,
                move |_, _| app.demo_speed_changed()
            ),
        );
        let simulate = gio::ActionEntry::builder("demo-simulate")
            .parameter_type(Some(glib::VariantTy::STRING))
            .activate(|app: &Self, _, parameter| {
                let simulated = parameter
                    .and_then(glib::Variant::str)
                    .and_then(demo::simulate::Simulated::from_id);
                if let Some(simulated) = simulated {
                    app.simulate(simulated);
                }
            })
            .build();
        self.add_action_entries([simulate]);
        controls.connect_notify_local(
            Some("narrow"),
            clone!(
                #[weak(rename_to = app)]
                self,
                move |controls, _| {
                    let width = if controls.narrow() {
                        Width::Narrow
                    } else {
                        Width::Wide
                    };
                    let (width, height) = width.size();
                    for window in app.windows() {
                        window.unmaximize();
                        window.set_default_size(width, height);
                    }
                }
            ),
        );
        controls.connect_notify_local(Some("style"), |controls, _| {
            adw::StyleManager::default().set_color_scheme(controls.style_value().color_scheme());
        });
        let sequences = self.paths().sequences.clone();
        glib::spawn_future_local(async move {
            match gio::spawn_blocking(move || seed::write_sequences(&sequences)).await {
                Ok(Ok(_)) => {}
                Ok(Err(error)) => {
                    tracing::error!("Demo: the sequences could not be written: {error}");
                }
                Err(_) => tracing::error!("Demo: writing the sequences panicked"),
            }
        });
        self.apply_demo_state();
    }

    /// The conditions of the warnings; `None` before `startup`.
    pub(crate) fn conditions(&self) -> Option<&Conditions> {
        self.imp().conditions.get()
    }

    /// The queue of the sequences, holding the application up until it has written what was sent.
    pub(crate) fn sequences(&self) -> Option<&Queue> {
        let queue = self.imp().sequences.get()?;
        self.hold_while_writing();
        Some(queue)
    }

    /// Reads the sensor settings off the main thread; until then there are none to show or edit.
    fn load_sensor_settings(&self) {
        let path = self.paths().sensors.clone();
        // The demo's machines start with their default pins, read from their recordings; a real
        // machine starts with none.
        let recordings: Vec<(Machine, std::path::PathBuf)> = self
            .imp()
            .demo
            .get()
            .map(|demo| {
                Machine::ALL
                    .into_iter()
                    .map(|machine| (machine, demo.session.recording(machine)))
                    .collect()
            })
            .unwrap_or_default();
        glib::spawn_future_local(clone!(
            #[weak(rename_to = app)]
            self,
            async move {
                let open = move || {
                    let mut pins = Vec::new();
                    let mut cases = None;
                    for (machine, dir) in &recordings {
                        let Some(root) = demo::load(dir)
                            .inspect_err(|error| tracing::warn!("Demo: {error}"))
                            .ok()
                        else {
                            continue;
                        };
                        let snapshot = machine::Snapshot::read(&root);
                        pins.extend(demo::pins::pins_of(*machine, &snapshot));
                        cases = cases.or_else(|| demo::pins::cases_of(*machine, &snapshot));
                    }
                    (Store::open(path, pins), cases)
                };
                if let Ok((store, cases)) = gio::spawn_blocking(open).await {
                    if let Some(conditions) = app.conditions() {
                        conditions.set_derived_pair(store.settings().derived());
                    }
                    app.imp().sensor_settings.replace(Some(store));
                    app.emit_by_name::<()>("sensor-settings-changed", &[]);
                    if let Some(demo) = app.imp().demo.get() {
                        demo.sensor_cases.replace(cases);
                        app.apply_demo_sensors(demo.controls.case_value());
                    }
                } else {
                    tracing::error!("Reading the sensor settings panicked");
                }
            }
        ));
    }

    /// The history the window lists.
    pub(crate) fn history(&self) -> Option<&crate::history::History> {
        self.imp().history.get()
    }

    /// Reads the history again now (records written or deleted here), rather than when the watch
    /// of `runs/` settles.
    pub(crate) fn reread_history(&self) {
        if let Some(history) = self.history() {
            history.rescan();
        }
    }

    /// The sensor settings of the session, once read.
    pub(crate) fn sensor_settings(&self) -> Option<SensorSettings> {
        self.imp()
            .sensor_settings
            .borrow()
            .as_ref()
            .map(|store| store.settings().clone())
    }

    /// Edits the sensor settings with `change` and saves them, holding the application until
    /// they are written; `None` before they are read.
    pub(crate) fn edit_sensor_settings<R>(
        &self,
        change: impl FnOnce(&mut SensorSettings) -> R,
    ) -> Option<R> {
        let (result, pair) = {
            let mut store = self.imp().sensor_settings.borrow_mut();
            let store = store.as_mut()?;
            let result = store.edit(change);
            (result, store.settings().derived().cloned())
        };
        // The derived power's statistics follow its pair.
        if let Some(conditions) = self.conditions() {
            conditions.set_derived_pair(pair.as_ref());
        }
        self.hold_while_writing();
        self.emit_by_name::<()>("sensor-settings-changed", &[]);
        Some(result)
    }

    /// Calls `changed` after each edit of the sensor settings, and once they are read.
    pub(crate) fn connect_sensor_settings_changed<F: Fn() + 'static>(
        &self,
        changed: F,
    ) -> glib::SignalHandlerId {
        self.connect_local("sensor-settings-changed", false, move |_| {
            changed();
            None
        })
    }

    /// The writes sent to the sequences' queue and the sensor settings' writer and not yet done.
    fn outstanding_writes(&self) -> usize {
        let imp = self.imp();
        let sequences = imp.sequences.get().map_or(0, Queue::outstanding);
        let sensors = imp
            .sensor_settings
            .borrow()
            .as_ref()
            .map_or(0, Store::outstanding);
        sequences + sensors
    }

    /// Holds the application until every write is done, looking again every tenth of a second.
    fn hold_while_writing(&self) {
        let imp = self.imp();
        if imp.hold.borrow().is_some() {
            return;
        }
        imp.hold.replace(Some(self.hold()));
        glib::timeout_add_local(
            std::time::Duration::from_millis(100),
            clone!(
                #[weak(rename_to = app)]
                self,
                #[upgrade_or]
                glib::ControlFlow::Break,
                move || {
                    if app.outstanding_writes() > 0 {
                        return glib::ControlFlow::Continue;
                    }
                    app.imp().hold.take();
                    glib::ControlFlow::Break
                }
            ),
        );
    }

    /// Whether a window shows a dialog: no shortcut acts then (rule 7).
    pub(crate) fn dialog_open(&self) -> bool {
        self.windows()
            .iter()
            .filter_map(|window| window.downcast_ref::<Window>())
            .any(Window::dialog_open)
    }

    /// Opens Preferences over the active window, or shows it again while it is open.
    fn show_preferences(&self) {
        let imp = self.imp();
        let dialog = imp.preferences.upgrade().unwrap_or_else(|| {
            let dialog = crate::widgets::PreferencesDialog::new(self);
            imp.preferences.set(Some(&dialog));
            dialog
        });
        dialog.present(self.active_window().as_ref());
    }

    /// The Preferences dialog while it is open, for the demo's check.
    #[cfg(test)]
    pub(crate) fn preferences(&self) -> Option<crate::widgets::PreferencesDialog> {
        self.imp().preferences.upgrade()
    }

    /// Opens the Keyboard Shortcuts dialog over the active window.
    fn show_shortcuts(&self) {
        let builder = gtk::Builder::from_resource(&format!(
            "{}/shortcuts-dialog.ui",
            config::RESOURCE_BASE_PATH
        ));
        let Some(dialog) = builder.object::<adw::ShortcutsDialog>("shortcuts_dialog") else {
            tracing::error!("The resources hold no shortcuts dialog");
            return;
        };
        dialog.present(self.active_window().as_ref());
    }

    /// Opens the About dialog over the active window: what the metainfo says, the engines and
    /// their licences.
    fn show_about(&self) {
        // The metainfo's <release> entries hold the plain version; a Devel build appends a suffix
        // that from_appdata() would not find, and an unreleased build has no entry at all.
        let release = config::VERSION.split('-').next().unwrap_or(config::VERSION);
        let release_notes = (release != UNRELEASED_VERSION).then_some(release);
        let dialog = adw::AboutDialog::from_appdata(
            &format!("{}/metainfo.xml", config::RESOURCE_BASE_PATH),
            release_notes,
        );
        dialog.set_application_icon(config::APP_ID);
        dialog.set_version(config::VERSION);
        dialog.set_comments(&about_words::comments());
        dialog.set_developers(&["Roberto Leinardi https://github.com/leinardi"]);
        dialog.set_copyright(&about_words::copyright());
        let versions = crate::words::kinds::built_versions(config::VERSION);
        let mlucas = format!(
            "{} https://github.com/primesearch/Mlucas",
            about_words::mlucas(&versions)
        );
        let opendcdiag = format!(
            "{} https://github.com/opendcdiag/opendcdiag",
            about_words::opendcdiag(&versions)
        );
        dialog.add_acknowledgement_section(
            Some(&about_words::test_engines()),
            &[mlucas.as_str(), opendcdiag.as_str()],
        );
        dialog.add_legal_section(
            &about_words::mlucas_legal(),
            Some("© Ernst W. Mayer"),
            gtk::License::Gpl20,
            None,
        );
        dialog.add_legal_section(
            "OpenDCDiag",
            Some("© Intel Corporation"),
            gtk::License::Apache20,
            None,
        );
        dialog.set_translator_credits(&about_words::translator_credits());
        // Troubleshooting (ui.md, "Support report"): questions go to the issue tracker too, and
        // the debugging information is the summary at the top of a support report's README,
        // read off the main thread.
        dialog.set_support_url(ISSUES);
        dialog.set_debug_info_filename("cautes-debug-info.txt");
        let libexec = self.paths().libexec.clone();
        glib::spawn_future_local(clone!(
            #[weak]
            dialog,
            async move {
                let read =
                    gio::spawn_blocking(move || crate::report::summary_of_this_machine(&libexec));
                if let Ok(summary) = read.await {
                    dialog.set_debug_info(&summary);
                } else {
                    tracing::error!("Reading the debugging information panicked");
                }
            }
        ));
        dialog.present(self.active_window().as_ref());
    }

    /// "Reset Names, Hidden Sensors and Pins": the initial pins again, no name and nothing
    /// hidden; false before the sensor settings are read.
    pub(crate) fn reset_sensor_settings(&self) -> bool {
        let initial = self
            .imp()
            .sensor_settings
            .borrow()
            .as_ref()
            .map(|store| store.initial_pins().to_vec());
        let Some(initial) = initial else {
            return false;
        };
        self.edit_sensor_settings(|settings| settings.reset(&initial))
            .is_some()
    }

    /// Where the application keeps its files.
    pub(crate) fn paths(&self) -> &Paths {
        // new() sets them; were they missing, the session's are the only ones there could be,
        // and the error says that they were taken from the environment after all.
        self.imp().paths.get_or_init(|| {
            tracing::error!("The application has no paths; reading the session's");
            Paths::resolve(crate::paths::profile())
        })
    }

    /// The application's run.
    pub(crate) fn stress_run(&self) -> &StressRun {
        &self.imp().run
    }

    /// Holds the application while the run is busy, tells the conditions about it at once (rule
    /// 20: no start while the application's own run lives, not only from the next lock poll), and
    /// acts on its end.
    fn setup_run(&self) {
        self.stress_run().connect_lifecycle_notify(clone!(
            #[weak(rename_to = app)]
            self,
            move |run| {
                let busy = run.busy();
                let imp = app.imp();
                if busy {
                    if imp.run_hold.borrow().is_none() {
                        imp.run_hold.replace(Some(app.hold()));
                    }
                } else {
                    imp.run_hold.take();
                }
                app.follow_run_for_background(run);
                if let Some(conditions) = app.conditions() {
                    conditions.set_own_run(busy);
                }
            }
        ));
        self.stress_run().connect_ended(clone!(
            #[weak(rename_to = app)]
            self,
            move |run| app.run_ended(run)
        ));
    }

    /// The run's session returned (or the run was refused): the quit that waited for it, or what
    /// the window says (architecture.md, "A run").
    fn run_ended(&self, run: &StressRun) {
        // Before the quit that may follow: "Stop and Quit" notifies too.
        self.notify_end(run);
        if self.run_ended_for_background(run) {
            return;
        }
        let Some(window) = self.main_window() else {
            return;
        };
        match run.end() {
            Some(End::Refused(text)) => window.toast(&text),
            Some(End::Failed(body)) => window.alert_start_failed(&body),
            Some(End::Lost) => window.alert_start_failed(&verdict_words::run_lost()),
            Some(End::Finished { .. } | End::Frozen { .. }) | None => {}
        }
        // The run view, when it shows the run, reads the history again once it is dismissed.
        if !window.test_view().shows_run() {
            window.test_view().refresh();
        }
    }

    fn setup_actions(&self) {
        let quit = gio::ActionEntry::builder("quit")
            .activate(|app: &Self, _, _| app.quit_requested())
            .build();
        let preferences = gio::ActionEntry::builder("preferences")
            .activate(|app: &Self, _, _| {
                // Rule 7: no shortcut acts while a dialog is open.
                if !app.dialog_open() {
                    app.show_preferences();
                }
            })
            .build();
        // Replaces the action libadwaita adds for shortcuts-dialog.ui, which would open the
        // dialog over another one.
        let shortcuts = gio::ActionEntry::builder("shortcuts")
            .activate(|app: &Self, _, _| {
                if !app.dialog_open() {
                    app.show_shortcuts();
                }
            })
            .build();
        let about = gio::ActionEntry::builder("about")
            .activate(|app: &Self, _, _| {
                if !app.dialog_open() {
                    app.show_about();
                }
            })
            .build();
        self.add_action_entries([quit, preferences, shortcuts, about]);

        self.set_accels_for_action("app.quit", &["<Control>q"]);
        self.set_accels_for_action("app.preferences", &["<Control>comma"]);
        self.set_accels_for_action("app.shortcuts", &["<Control>question"]);
        self.set_accels_for_action("win.close", &["<Control>w"]);
        self.set_accels_for_action("win.start-quick-check", &["<Control>Return"]);
        self.set_accels_for_action("win.stop-test", &["<Control>period"]);
        self.set_accels_for_action("win.copy-hardware", &["<Shift><Control>c"]);
        for (index, view) in window::VIEWS.iter().enumerate() {
            let accel = format!("<Alt>{}", index + 1);
            self.set_accels_for_action(&format!("win.show-view::{view}"), &[accel.as_str()]);
        }
    }
}
