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

use adw::{prelude::*, subclass::prelude::*};
use gtk::{
    gio,
    glib::{self, clone},
};

use crate::{
    conditions::Conditions,
    config,
    paths::Paths,
    sequences::Queue,
    window::{self, Window},
};

mod imp {
    use std::{
        cell::{OnceCell, RefCell},
        sync::Arc,
    };

    use adw::subclass::prelude::*;
    use gtk::{gio, glib, prelude::*};

    use crate::{
        conditions::Conditions, config, machine_source::MachineSource, paths::Paths,
        sequences::Queue, window::Window,
    };

    #[derive(Debug, Default)]
    pub struct Application {
        /// Where the application keeps its files, set once by [`super::Application::new`].
        pub(super) paths: OnceCell<Paths>,
        /// The conditions of the warnings, sampled for as long as the application runs.
        pub(super) conditions: OnceCell<Conditions>,
        /// The queue that saves and deletes the user's sequences.
        pub(super) sequences: OnceCell<Queue>,
        /// Held while the queue has work, so the application does not end before it is written.
        pub(super) hold: RefCell<Option<gio::ApplicationHoldGuard>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Application {
        const NAME: &'static str = "StressApplication";
        type Type = super::Application;
        type ParentType = adw::Application;
    }

    impl ObjectImpl for Application {}

    impl ApplicationImpl for Application {
        // Runs once per process: register actions and accelerators here.
        fn startup(&self) {
            // Chain up first: it initializes GTK and libadwaita (styles, icons, shortcuts).
            self.parent_startup();
            gtk::Window::set_default_icon_name(config::APP_ID);
            let app = self.obj();
            app.setup_actions();
            let source = Arc::new(MachineSource::live(app.paths()));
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
        }

        fn shutdown(&self) {
            if let Some(conditions) = self.conditions.get() {
                // The forwarding thread ends with the sampler; nothing waits for it.
                drop(conditions.stop());
            }
            self.parent_shutdown();
        }

        // Runs on every launch, including a second launch of the single instance: present the
        // existing window instead of opening a new one.
        fn activate(&self) {
            self.parent_activate();
            let app = self.obj();
            let window = app
                .active_window()
                .unwrap_or_else(|| Window::new(&app).upcast());
            window.present();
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

    /// The conditions of the warnings; `None` before `startup`.
    pub(crate) fn conditions(&self) -> Option<&Conditions> {
        self.imp().conditions.get()
    }

    /// The queue of the sequences, holding the application up until it has written what was sent.
    #[expect(
        dead_code,
        reason = "the Test view saves and deletes sequences from M4a's task 7 on"
    )]
    pub(crate) fn sequences(&self) -> Option<&Queue> {
        let queue = self.imp().sequences.get()?;
        self.hold_while_writing(queue);
        Some(queue)
    }

    /// Holds the application until `queue` is idle, looking again every tenth of a second.
    fn hold_while_writing(&self, queue: &Queue) {
        let imp = self.imp();
        if imp.hold.borrow().is_some() {
            return;
        }
        imp.hold.replace(Some(self.hold()));
        let queue = queue.clone();
        glib::timeout_add_local(
            std::time::Duration::from_millis(100),
            clone!(
                #[weak(rename_to = app)]
                self,
                #[upgrade_or]
                glib::ControlFlow::Break,
                move || {
                    if queue.outstanding() > 0 {
                        return glib::ControlFlow::Continue;
                    }
                    app.imp().hold.take();
                    glib::ControlFlow::Break
                }
            ),
        );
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

    fn setup_actions(&self) {
        let quit = gio::ActionEntry::builder("quit")
            .activate(|app: &Self, _, _| {
                // Rule 7: no shortcut acts while a dialog is open.
                let dialog_open = app
                    .windows()
                    .iter()
                    .filter_map(|window| window.downcast_ref::<Window>())
                    .any(Window::dialog_open);
                if dialog_open {
                    return;
                }
                // Close the windows instead of calling quit(): quit() skips close-request, so
                // windows could not save their state. The application exits by itself once its
                // last window is gone.
                for window in app.windows() {
                    window.close();
                }
            })
            .build();
        self.add_action_entries([quit]);

        self.set_accels_for_action("app.quit", &["<Control>q"]);
        self.set_accels_for_action("win.close", &["<Control>w"]);
        for (index, view) in window::VIEWS.iter().enumerate() {
            let accel = format!("<Alt>{}", index + 1);
            self.set_accels_for_action(&format!("win.show-view::{view}"), &[accel.as_str()]);
        }
    }
}
