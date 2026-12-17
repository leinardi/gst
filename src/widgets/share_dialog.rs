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

//! `StressShareDialog`: the share dialog (ui.md, "Share dialog"). It shows a past run's shared
//! text, which changes at once with the two privacy switches, the same settings as Preferences'
//! "Sharing Results" (rule 51); "Copy Text" copies it, "Save as JSON…" saves the run record in one
//! file through the file chooser portal (rule 50), with the same switches.

use std::rc::Rc;

use adw::{prelude::*, subclass::prelude::*};
use engine::record::{self, Privacy};
use gtk::{
    gio,
    glib::{self, clone},
};
use jiff::tz::TimeZone;

use crate::{
    application::Application, config, run::Past, run_view_model::share::shared, settings,
    window::Window, words::share as words,
};

mod imp {
    use std::cell::{OnceCell, RefCell};

    use adw::subclass::prelude::*;
    use gtk::{gio, glib};

    use crate::{application::Application, run::Past, window::Window, words::share::Shared};

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/com/leinardi/Cautes/ui/share-dialog.ui")]
    pub struct ShareDialog {
        #[template_child]
        pub(super) paragraph: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) preview: TemplateChild<gtk::TextView>,
        #[template_child]
        pub(super) include_serial_numbers: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub(super) include_host_name: TemplateChild<adw::SwitchRow>,
        /// The run shared.
        pub(super) past: RefCell<Option<std::rc::Rc<Past>>>,
        /// The local time zone its start is dated in.
        pub(super) zone: RefCell<Option<jiff::tz::TimeZone>>,
        /// The run as the text tells it, in the unit and with the names of the moment.
        pub(super) shared: RefCell<Option<Shared>>,
        pub(super) settings: OnceCell<gio::Settings>,
        /// The application, whose sensor settings name the sensors (rule 5).
        pub(super) app: glib::WeakRef<Application>,
        /// The window its toasts go to.
        pub(super) window: glib::WeakRef<Window>,
        /// The handler that makes the text again when the sensor settings change.
        pub(super) names_changed: RefCell<Option<glib::SignalHandlerId>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ShareDialog {
        const NAME: &'static str = "StressShareDialog";
        type Type = super::ShareDialog;
        type ParentType = adw::Dialog;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_instance_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for ShareDialog {
        fn dispose(&self) {
            use gtk::prelude::ObjectExt as _;
            if let (Some(app), Some(handler)) = (self.app.upgrade(), self.names_changed.take()) {
                app.disconnect(handler);
            }
        }
    }
    impl WidgetImpl for ShareDialog {}
    impl AdwDialogImpl for ShareDialog {}
}

glib::wrapper! {
    pub struct ShareDialog(ObjectSubclass<imp::ShareDialog>)
        @extends adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

#[gtk::template_callbacks]
impl ShareDialog {
    /// The dialog of `past`, dated in `zone`, its sensors named by the sensor settings of `app`,
    /// its toasts on `window`.
    pub(crate) fn new(past: Rc<Past>, zone: TimeZone, app: &Application, window: &Window) -> Self {
        let dialog: Self = glib::Object::builder()
            .property("title", words::dialog_title(&past.info.title))
            .build();
        let imp = dialog.imp();
        imp.paragraph.set_label(&words::paragraph());
        let host = past
            .private
            .as_ref()
            .and_then(|private| private.host_name.clone())
            .unwrap_or_else(words::no_host_name);
        imp.include_host_name.set_subtitle(&host);
        imp.past.replace(Some(past));
        imp.zone.replace(Some(zone));
        imp.app.set(Some(app));
        imp.window.set(Some(window));
        imp.names_changed
            .replace(Some(app.connect_sensor_settings_changed(clone!(
                #[weak]
                dialog,
                move || dialog.reshare()
            ))));
        let settings = imp
            .settings
            .get_or_init(|| gio::Settings::new(config::APP_ID));
        for (key, row) in [
            (
                settings::INCLUDE_SERIAL_NUMBERS,
                &*imp.include_serial_numbers,
            ),
            (settings::INCLUDE_HOST_NAME, &*imp.include_host_name),
        ] {
            settings.bind(key, row, "active").build();
            settings.connect_changed(
                Some(key),
                clone!(
                    #[weak]
                    dialog,
                    move |_, _| dialog.render()
                ),
            );
        }
        settings.connect_changed(
            Some(settings::TEMPERATURE_UNIT),
            clone!(
                #[weak]
                dialog,
                move |_, _| dialog.reshare()
            ),
        );
        dialog.reshare();
        dialog
    }

    /// What the two switches allow.
    fn privacy(&self) -> Privacy {
        let imp = self.imp();
        Privacy {
            serial_numbers: imp.include_serial_numbers.is_active(),
            host_name: imp.include_host_name.is_active(),
        }
    }

    /// Makes the run's text again, in the unit and with the sensor names of now (rule 5).
    fn reshare(&self) {
        let imp = self.imp();
        let (Some(past), Some(zone)) = (imp.past.borrow().clone(), imp.zone.borrow().clone())
        else {
            return;
        };
        let unit = imp
            .settings
            .get()
            .map_or_else(Default::default, settings::temperature_unit);
        let names = imp
            .app
            .upgrade()
            .and_then(|app| app.sensor_settings())
            .unwrap_or_default();
        let now = crate::time::now().to_zoned_datetime(zone);
        imp.shared.replace(Some(shared(&past, unit, &names, &now)));
        self.render();
    }

    /// The text, as the switches allow it now.
    pub(crate) fn text(&self) -> String {
        self.imp()
            .shared
            .borrow()
            .as_ref()
            .map_or_else(Default::default, |run| {
                words::text(run, self.privacy(), config::VERSION)
            })
    }

    /// Shows the text in the preview.
    fn render(&self) {
        self.imp().preview.buffer().set_text(&self.text());
    }

    /// "Copy Text": the text to the clipboard, and the toast; the dialog stays open.
    #[template_callback]
    fn copy_text(&self) {
        self.clipboard().set_text(&self.text());
        if let Some(window) = self.imp().window.upgrade() {
            window.toast(&words::copied());
        }
    }

    /// "Save as JSON…": the dialog closes, the file chooser asks where, the record is exported
    /// off the main thread and written there, and the toast names the file.
    #[template_callback]
    fn save_json(&self) {
        let imp = self.imp();
        let (Some(past), Some(zone), Some(window)) = (
            imp.past.borrow().clone(),
            imp.zone.borrow().clone(),
            imp.window.upgrade(),
        ) else {
            return;
        };
        let privacy = self.privacy();
        let directory = past.directory.clone();
        let name = words::file_name(past.outline.started_unix_ms, &zone);
        self.close();
        glib::spawn_future_local(async move {
            let filter = gtk::FileFilter::new();
            filter.set_name(Some(&words::json_filter()));
            filter.add_mime_type("application/json");
            filter.add_suffix("json");
            let filters = gio::ListStore::new::<gtk::FileFilter>();
            filters.append(&filter);
            let chooser = gtk::FileDialog::builder()
                .initial_name(name.as_str())
                .filters(&filters)
                .modal(true)
                .build();
            let file = match chooser.save_future(Some(&window)).await {
                Ok(file) => file,
                Err(error) => {
                    if !error.matches(gtk::DialogError::Dismissed) {
                        tracing::warn!(%error, "The file chooser failed");
                        window.toast(&words::not_saved());
                    }
                    return;
                }
            };
            let exported = gio::spawn_blocking(move || record::export(&directory, privacy)).await;
            let bytes = match exported {
                Ok(Ok(bytes)) => bytes,
                Ok(Err(error)) => {
                    tracing::error!(%error, "A result could not be exported");
                    window.toast(&words::not_saved());
                    return;
                }
                Err(_) => {
                    tracing::error!("Exporting a result panicked");
                    window.toast(&words::not_saved());
                    return;
                }
            };
            match file
                .replace_contents_future(
                    bytes,
                    None,
                    false,
                    gio::FileCreateFlags::REPLACE_DESTINATION,
                )
                .await
            {
                Ok(_) => {
                    let shown = file
                        .basename()
                        .map_or(name, |base| base.to_string_lossy().into_owned());
                    window.toast(&words::saved(&shown));
                }
                Err((_, error)) => {
                    tracing::error!(%error, "A result could not be saved");
                    window.toast(&words::not_saved());
                }
            }
        });
    }

    /// The two switch rows (the demo's capture and the tests).
    pub(crate) fn switches(&self) -> [adw::SwitchRow; 2] {
        let imp = self.imp();
        [
            imp.include_serial_numbers.get(),
            imp.include_host_name.get(),
        ]
    }

    /// What the preview shows (the demo's capture and the tests).
    pub(crate) fn preview(&self) -> String {
        let buffer = self.imp().preview.buffer();
        buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), false)
            .to_string()
    }

    /// "Copy Text" (tests).
    #[cfg(test)]
    pub(crate) fn copy(&self) {
        self.copy_text();
    }
}
