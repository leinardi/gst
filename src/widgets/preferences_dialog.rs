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

// Based on GX52's src/widgets/preferences_dialog.rs at 3ff21b7, same author and licence.

//! `StressPreferencesDialog`: the Preferences dialog (ui.md, "Preferences dialog"). Every row
//! writes its key at once (rule 16) and follows the key when it changes elsewhere. The temperature
//! stop and the "Derived Power" row follow the machine, read off the main thread, and the derived
//! power follows the sensor settings.

use std::sync::Arc;

use adw::{prelude::*, subclass::prelude::*};
use engine::supervisor::FirstError;
use gtk::{gio, glib, glib::clone};
use machine::Snapshot;

use crate::{
    application::Application,
    config,
    preferences_model::{self as model, DerivedButton},
    settings::{self, TemperatureStop},
    words::{background as background_words, format::TemperatureUnit, preferences as words},
};

/// The machine the dialog shows: its facts.
#[derive(Clone, Debug)]
struct Machine {
    snapshot: Arc<Snapshot>,
}

mod imp {
    use std::cell::{Cell, OnceCell, RefCell};

    use adw::subclass::prelude::*;
    use gtk::{gio, glib, prelude::*};

    use super::Machine;
    use crate::application::Application;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/com/leinardi/Cautes/ui/preferences-dialog.ui")]
    pub struct PreferencesDialog {
        #[template_child]
        pub(super) temperature_unit: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub(super) checking: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub(super) checking_spinner: TemplateChild<gtk::Spinner>,
        #[template_child]
        pub(super) temperature_stop: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub(super) temperature_limit: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub(super) stop_on_battery: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub(super) when_error_found: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub(super) close_during_test: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub(super) derived_power: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub(super) derived_spinner: TemplateChild<gtk::Spinner>,
        #[template_child]
        pub(super) derived_button: TemplateChild<gtk::Button>,
        /// The derived power's button, which shows a spinner while its dialog waits.
        pub(super) derived_busy: OnceCell<crate::widgets::BusyButton>,
        #[template_child]
        pub(super) reset_sensors: TemplateChild<adw::ButtonRow>,
        #[template_child]
        pub(super) keep_runs: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub(super) clear_history: TemplateChild<adw::ButtonRow>,
        #[template_child]
        pub(super) include_serial_numbers: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub(super) include_host_name: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub(super) notify_end: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub(super) notify_first_error: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub(super) notify_safety_stop: TemplateChild<adw::SwitchRow>,
        pub(super) settings: OnceCell<gio::Settings>,
        pub(super) app: glib::WeakRef<Application>,
        pub(super) machine: RefCell<Option<Machine>>,
        /// The rows are being set from the settings: their signals write nothing.
        pub(super) updating: Cell<bool>,
        /// The handlers on the application and the conditions, which outlive the dialog.
        pub(super) handlers: RefCell<Vec<(glib::WeakRef<glib::Object>, glib::SignalHandlerId)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PreferencesDialog {
        const NAME: &'static str = "StressPreferencesDialog";
        type Type = super::PreferencesDialog;
        type ParentType = adw::PreferencesDialog;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for PreferencesDialog {
        fn dispose(&self) {
            for (object, handler) in self.handlers.take() {
                if let Some(object) = object.upgrade() {
                    object.disconnect(handler);
                }
            }
        }
    }

    impl WidgetImpl for PreferencesDialog {}
    impl AdwDialogImpl for PreferencesDialog {}
    impl PreferencesDialogImpl for PreferencesDialog {}
}

glib::wrapper! {
    pub struct PreferencesDialog(ObjectSubclass<imp::PreferencesDialog>)
        @extends adw::PreferencesDialog, adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::ShortcutManager;
}

impl PreferencesDialog {
    /// The dialog of `app`, its rows bound to the application's settings.
    pub(crate) fn new(app: &Application) -> Self {
        let settings = &gio::Settings::new(config::APP_ID);
        let dialog: Self = glib::Object::new();
        let imp = dialog.imp();
        imp.app.set(Some(app));
        imp.settings.set(settings.clone()).ok();
        dialog.connect_rows();
        dialog.connect_data_rows();
        crate::widgets::spin_while_animated(&imp.checking_spinner);
        crate::widgets::spin_while_animated(&imp.derived_spinner);
        imp.derived_busy
            .set(crate::widgets::BusyButton::new(&imp.derived_button))
            .ok();
        settings.connect_changed(
            None,
            clone!(
                #[weak]
                dialog,
                move |_, _| dialog.show_settings()
            ),
        );
        let changed = app.connect_sensor_settings_changed(clone!(
            #[weak]
            dialog,
            move || dialog.show_machine()
        ));
        let object: &glib::Object = app.upcast_ref();
        imp.handlers
            .borrow_mut()
            .push((object.downgrade(), changed));
        let desktop_changed = app.connect_desktop_changed(clone!(
            #[weak]
            dialog,
            move || dialog.show_desktop()
        ));
        imp.handlers
            .borrow_mut()
            .push((object.downgrade(), desktop_changed));
        if let Some(conditions) = app.conditions() {
            let source_changed = conditions.connect_local(
                "source-changed",
                false,
                clone!(
                    #[weak]
                    dialog,
                    #[upgrade_or]
                    None,
                    move |_| {
                        dialog.read_machine();
                        None
                    }
                ),
            );
            let object: &glib::Object = conditions.upcast_ref();
            imp.handlers
                .borrow_mut()
                .push((object.downgrade(), source_changed));
        }
        dialog.show_settings();
        dialog.read_machine();
        dialog
    }

    fn settings(&self) -> Option<&gio::Settings> {
        self.imp().settings.get()
    }

    fn unit(&self) -> TemperatureUnit {
        self.settings()
            .map(settings::temperature_unit)
            .unwrap_or_default()
    }

    /// Writes each row's key when the user changes it.
    fn connect_rows(&self) {
        let imp = self.imp();
        imp.temperature_unit.connect_selected_notify(clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                let unit = if row.selected() == 1 {
                    TemperatureUnit::Fahrenheit
                } else {
                    TemperatureUnit::Celsius
                };
                dialog.write(|settings| settings::set_temperature_unit(settings, unit));
            }
        ));
        imp.temperature_stop.connect_active_notify(clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                let stop = if row.is_active() {
                    TemperatureStop::On
                } else {
                    TemperatureStop::Off
                };
                dialog.write(|settings| settings::set_temperature_stop(settings, stop));
            }
        ));
        imp.temperature_limit.connect_value_notify(clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                let limit = model::limit_of(row.value(), dialog.unit());
                // Changing the limit turns the stop on (ui.md, "Group \"Safety Stops\"").
                dialog.write(|settings| {
                    settings::set_temperature_limit(settings, limit)?;
                    settings::set_temperature_stop(settings, TemperatureStop::On)
                });
            }
        ));
        imp.stop_on_battery.connect_active_notify(clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                let active = row.is_active();
                dialog.write(|settings| settings.set_boolean(settings::STOP_ON_BATTERY, active));
            }
        ));
        imp.when_error_found.connect_selected_notify(clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                let first_error = if row.selected() == 1 {
                    FirstError::Stop
                } else {
                    FirstError::GoOn
                };
                dialog.write(|settings| settings::set_first_error(settings, first_error));
            }
        ));
        imp.close_during_test.connect_selected_notify(clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                let choices = settings::close_choices();
                let preference = usize::try_from(row.selected())
                    .ok()
                    .and_then(|index| choices.get(index).copied())
                    .unwrap_or_default();
                dialog.write(|settings| settings::set_close_preference(settings, preference));
            }
        ));
        imp.reset_sensors.connect_activated(clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| dialog.reset_sensors()
        ));
    }

    /// Writes "Keep Runs" and binds the switches of "Sharing Results"; "Clear History…" closes the
    /// dialog and asks in the window.
    fn connect_data_rows(&self) {
        let imp = self.imp();
        imp.keep_runs.connect_selected_notify(clone!(
            #[weak(rename_to = dialog)]
            self,
            move |row| {
                let choices = settings::keep_choices();
                let keep = usize::try_from(row.selected())
                    .ok()
                    .and_then(|index| choices.get(index).copied())
                    .unwrap_or_default();
                dialog.write(|settings| settings::set_keep_runs(settings, keep));
            }
        ));
        // "Clear History…" closes Preferences and asks in the window (ui.md, "Page \"Data\"").
        imp.clear_history.connect_activated(clone!(
            #[weak(rename_to = dialog)]
            self,
            move |_| {
                let window = dialog
                    .imp()
                    .app
                    .upgrade()
                    .and_then(|app| app.active_window())
                    .and_downcast::<crate::window::Window>();
                dialog.close();
                if let Some(window) = window {
                    window.clear_history();
                }
            }
        ));
        // The settings of the share dialog too (rule 51).
        if let Some(settings) = self.settings() {
            settings
                .bind(
                    settings::INCLUDE_SERIAL_NUMBERS,
                    &*imp.include_serial_numbers,
                    "active",
                )
                .build();
            settings
                .bind(
                    settings::INCLUDE_HOST_NAME,
                    &*imp.include_host_name,
                    "active",
                )
                .build();
            for (key, row) in [
                (settings::NOTIFY_END, &*imp.notify_end),
                (settings::NOTIFY_FIRST_ERROR, &*imp.notify_first_error),
                (settings::NOTIFY_SAFETY_STOP, &*imp.notify_safety_stop),
            ] {
                settings.bind(key, row, "active").build();
            }
        }
    }

    /// Writes a key, unless the rows are being set from the settings.
    fn write(&self, change: impl FnOnce(&gio::Settings) -> Result<(), glib::BoolError>) {
        if self.imp().updating.get() {
            return;
        }
        let Some(settings) = self.settings() else {
            return;
        };
        if let Err(error) = change(settings) {
            tracing::warn!("Cannot write a preference: {error}");
        }
    }

    /// Sets the rows from the settings, and the temperature stop from the machine too.
    fn show_settings(&self) {
        let Some(settings) = self.settings() else {
            return;
        };
        let imp = self.imp();
        imp.updating.set(true);
        imp.temperature_unit
            .set_selected(match settings::temperature_unit(settings) {
                TemperatureUnit::Celsius => 0,
                TemperatureUnit::Fahrenheit => 1,
            });
        imp.stop_on_battery
            .set_active(settings::stop_on_battery(settings));
        imp.when_error_found
            .set_selected(match settings::first_error(settings) {
                FirstError::GoOn => 0,
                FirstError::Stop => 1,
            });
        let keep = settings::keep_runs(settings);
        let index = settings::keep_choices()
            .iter()
            .position(|choice| *choice == keep)
            .and_then(|index| u32::try_from(index).ok())
            .unwrap_or(0);
        imp.keep_runs.set_selected(index);
        let preference = settings::close_preference(settings);
        let index = settings::close_choices()
            .iter()
            .position(|choice| *choice == preference)
            .and_then(|index| u32::try_from(index).ok())
            .unwrap_or(0);
        imp.close_during_test.set_selected(index);
        imp.updating.set(false);
        self.show_desktop();
        self.show_machine();
    }

    /// Reads the machine shown now off the main thread the first time, then shows its rows;
    /// meanwhile the row "Checking This Machine" stands where the temperature stop will be (ui.md,
    /// "Loading").
    fn read_machine(&self) {
        let Some(conditions) = self
            .imp()
            .app
            .upgrade()
            .and_then(|app| app.conditions().cloned())
        else {
            return;
        };
        let Some(source) = conditions.source() else {
            return;
        };
        let reads = conditions.reads();
        if let Some(snapshot) = reads.snapshot_read(&source) {
            self.imp().machine.replace(Some(Machine { snapshot }));
            self.show_machine();
            return;
        }
        self.imp().machine.replace(None);
        self.show_machine();
        glib::spawn_future_local(clone!(
            #[weak(rename_to = dialog)]
            self,
            async move {
                let Ok(snapshot) = gio::spawn_blocking(move || reads.snapshot(&source)).await
                else {
                    tracing::error!("Reading the machine for Preferences panicked");
                    return;
                };
                dialog.imp().machine.replace(Some(Machine { snapshot }));
                dialog.show_machine();
            }
        ));
    }

    /// Sets the temperature stop and the "Derived Power" row from the machine and the settings.
    fn show_machine(&self) {
        let imp = self.imp();
        let machine = imp.machine.borrow().clone();
        imp.checking.set_visible(machine.is_none());
        imp.derived_spinner.set_visible(machine.is_none());
        let Some(machine) = machine else {
            imp.temperature_stop.set_visible(false);
            imp.temperature_limit.set_visible(false);
            imp.derived_power.set_subtitle("");
            imp.derived_button.set_visible(false);
            return;
        };
        let Some(settings) = self.settings() else {
            return;
        };
        let unit = settings::temperature_unit(settings);
        let stop = model::stop_view(
            model::stop_form(&machine.snapshot.sensors),
            settings::temperature_stop(settings),
            settings::temperature_limit(settings),
            unit,
        );
        imp.updating.set(true);
        imp.temperature_stop.set_title(&stop.title);
        imp.temperature_stop.set_subtitle(&stop.subtitle);
        imp.temperature_stop.set_active(stop.active);
        imp.temperature_stop.set_sensitive(stop.sensitive);
        imp.temperature_stop.set_visible(true);
        imp.temperature_limit.set_visible(stop.spin.is_some());
        if let Some(spin) = &stop.spin {
            let row = &imp.temperature_limit;
            row.set_title(&spin.title);
            row.adjustment().set_lower(spin.lower);
            row.adjustment().set_upper(spin.upper);
            if (row.value() - spin.value).abs() > f64::EPSILON {
                row.set_value(spin.value);
            }
        }
        imp.updating.set(false);
        let sensor_settings = imp
            .app
            .upgrade()
            .and_then(|app| app.sensor_settings())
            .unwrap_or_default();
        let derived = model::derived_view(
            &machine.snapshot.sensors,
            &machine.snapshot.power,
            &sensor_settings,
        );
        imp.derived_power.set_subtitle(&derived.subtitle);
        imp.derived_button.set_visible(derived.button.is_some());
        if let Some(busy) = imp.derived_busy.get() {
            busy.set_label(&match derived.button {
                Some(DerivedButton::Change) => words::change(),
                Some(DerivedButton::SetUp) | None => words::set_up(),
            });
        }
    }

    /// The subtitle of "Closing the Window During a Test" shown, for the demo's shots and checks.
    pub(crate) fn close_subtitle(&self) -> String {
        self.imp()
            .close_during_test
            .subtitle()
            .map(String::from)
            .unwrap_or_default()
    }

    /// The subtitle of "Closing the Window During a Test", from the desktop (ui.md 4174 to 4178).
    fn show_desktop(&self) {
        let Some(app) = self.imp().app.upgrade() else {
            return;
        };
        let subtitle = background_words::subtitle(crate::background::subtitle(app.desktop()));
        self.imp().close_during_test.set_subtitle(&subtitle);
    }

    /// "Reset Names, Hidden Sensors and Pins": at once, with its toast.
    fn reset_sensors(&self) {
        let Some(app) = self.imp().app.upgrade() else {
            return;
        };
        if app.reset_sensor_settings() {
            self.add_toast(adw::Toast::new(&words::sensors_reset()));
        }
    }

    /// Whether the machine is read and shown, for the demo's check and capture.
    pub(crate) fn shows_machine(&self) -> bool {
        self.imp().machine.borrow().is_some()
    }

    /// "Keep Runs" and "Clear History…", for the demo's check.
    #[cfg(test)]
    pub(crate) fn history_rows(&self) -> (adw::ComboRow, adw::ButtonRow) {
        let imp = self.imp();
        (imp.keep_runs.get(), imp.clear_history.get())
    }

    /// The rows the demo's check reads and changes: the unit, the temperature stop, its limit and
    /// the "Derived Power" row.
    #[cfg(test)]
    pub(crate) fn rows(&self) -> (adw::ComboRow, adw::SwitchRow, adw::SpinRow, adw::ActionRow) {
        let imp = self.imp();
        (
            imp.temperature_unit.get(),
            imp.temperature_stop.get(),
            imp.temperature_limit.get(),
            imp.derived_power.get(),
        )
    }
}
