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

//! `StressDerivedPowerDialog`: the Derived Power dialog (ui.md, "The dialog"). It opens only where
//! the setup is offered, with the candidates of that moment; its items and "Derived power now"
//! follow the sensor feed once a second. "Use This Pair" and "Turn Off" edit the sensor settings
//! and close it with their toast; closing it any other way changes nothing.

use std::sync::{Arc, Mutex, PoisonError};

use adw::{prelude::*, subclass::prelude::*};
use gtk::{gio, glib, glib::clone};
use machine::{
    derived::Pair,
    sensors::{SensorId, Sensors},
};

use crate::{
    application::Application, conditions::Conditions, derived_power_model as model,
    sensor_feed::SensorFeed, sensor_settings::SensorSettings, window::Window,
    words::sensors as words,
};

/// An item of the dialog's lists: its text, which changes with its value.
mod choice {
    // The derive of glib::Properties names its generated values with one letter.
    #[expect(
        clippy::min_ident_chars,
        reason = "glib::Properties generates single-letter bindings that no attribute here can rename"
    )]
    mod imp {
        use std::cell::RefCell;

        use gtk::{glib, glib::prelude::*, subclass::prelude::*};

        #[derive(Debug, Default, glib::Properties)]
        #[properties(wrapper_type = super::Choice)]
        pub struct Choice {
            /// "CPU Core Voltage (in0) · 1.387 V".
            #[property(get, set)]
            label: RefCell<String>,
        }

        #[glib::object_subclass]
        impl ObjectSubclass for Choice {
            const NAME: &'static str = "StressDerivedChoice";
            type Type = super::Choice;
        }

        #[glib::derived_properties]
        impl ObjectImpl for Choice {}
    }

    gtk::glib::wrapper! {
        pub struct Choice(ObjectSubclass<imp::Choice>);
    }

    impl Choice {
        /// An item reading `label`.
        pub(crate) fn new(label: &str) -> Self {
            gtk::glib::Object::builder()
                .property("label", label)
                .build()
        }
    }
}

use choice::Choice;

/// What the dialog was opened with.
#[derive(Debug)]
struct State {
    /// The sensors when it opened: the inputs' names.
    names: Sensors,
    /// The candidates, in the machine's order.
    currents: Vec<SensorId>,
    voltages: Vec<SensorId>,
    /// The items of each list.
    current_items: gio::ListStore,
    voltage_items: gio::ListStore,
    /// The user's names.
    settings: SensorSettings,
    /// The values, once a second.
    feed: Arc<Mutex<SensorFeed>>,
}

mod imp {
    use std::cell::RefCell;

    use adw::subclass::prelude::*;
    use gtk::{glib, glib::prelude::*};

    use crate::{conditions::Conditions, window::Window};

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/com/leinardi/Cautes/ui/derived-power-dialog.ui")]
    pub struct DerivedPowerDialog {
        #[template_child]
        pub(super) current: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub(super) voltage: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub(super) now: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub(super) turn_off: TemplateChild<gtk::Button>,
        /// What it was opened with.
        pub(super) state: RefCell<Option<super::State>>,
        /// The window its toasts go to.
        pub(super) window: glib::WeakRef<Window>,
        /// The handler that follows the sensors, on the conditions it follows.
        pub(super) changed: RefCell<Option<(glib::WeakRef<Conditions>, glib::SignalHandlerId)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for DerivedPowerDialog {
        const NAME: &'static str = "StressDerivedPowerDialog";
        type Type = super::DerivedPowerDialog;
        type ParentType = adw::Dialog;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_instance_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for DerivedPowerDialog {
        fn dispose(&self) {
            if let Some((conditions, handler)) = self.changed.take()
                && let Some(conditions) = conditions.upgrade()
            {
                conditions.disconnect(handler);
            }
        }
    }
    impl WidgetImpl for DerivedPowerDialog {}
    impl AdwDialogImpl for DerivedPowerDialog {
        fn closed(&self) {
            // Closed: it no longer follows the sensors.
            if let Some((conditions, handler)) = self.changed.take()
                && let Some(conditions) = conditions.upgrade()
            {
                conditions.disconnect(handler);
            }
            self.parent_closed();
        }
    }
}

glib::wrapper! {
    pub struct DerivedPowerDialog(ObjectSubclass<imp::DerivedPowerDialog>)
        @extends adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::ShortcutManager;
}

#[gtk::template_callbacks]
impl DerivedPowerDialog {
    /// A dialog over `window` for the candidates `currents` and `voltages` of a machine whose
    /// sensors are `names`, with the user's `settings`, following `conditions`.
    pub(crate) fn new(
        window: &Window,
        conditions: &Conditions,
        names: Sensors,
        candidates: (Vec<SensorId>, Vec<SensorId>),
        settings: SensorSettings,
    ) -> Self {
        let dialog: Self = glib::Object::new();
        let imp = dialog.imp();
        imp.window.set(Some(window));
        let (currents, voltages) = candidates;
        let items = |ids: &[SensorId]| {
            let store = gio::ListStore::new::<Choice>();
            for _ in ids {
                store.append(&Choice::new(""));
            }
            store
        };
        let current_items = items(&currents);
        let voltage_items = items(&voltages);
        for (row, store) in [
            (&*imp.current, &current_items),
            (&*imp.voltage, &voltage_items),
        ] {
            row.set_factory(Some(&factory()));
            row.set_expression(Some(gtk::PropertyExpression::new(
                Choice::static_type(),
                gtk::Expression::NONE,
                "label",
            )));
            row.set_model(Some(store));
        }
        let saved = settings.derived();
        imp.current.set_selected(position(model::preselected(
            saved.map(|pair| &pair.current),
            &currents,
        )));
        imp.voltage.set_selected(position(model::preselected(
            saved.map(|pair| &pair.voltage),
            &voltages,
        )));
        imp.turn_off.set_visible(saved.is_some());
        imp.state.replace(Some(State {
            names,
            currents,
            voltages,
            current_items,
            voltage_items,
            settings,
            feed: conditions.sensor_feed(),
        }));
        for row in [&*imp.current, &*imp.voltage] {
            row.connect_selected_notify(clone!(
                #[weak]
                dialog,
                move |_| dialog.refresh()
            ));
        }
        let changed = conditions.connect_local(
            "changed",
            false,
            clone!(
                #[weak]
                dialog,
                #[upgrade_or]
                None,
                move |_| {
                    dialog.refresh();
                    None
                }
            ),
        );
        imp.changed.replace(Some((conditions.downgrade(), changed)));
        dialog.refresh();
        dialog
    }

    /// The pair chosen.
    fn pair(&self) -> Option<Pair> {
        let imp = self.imp();
        let state = imp.state.borrow();
        let state = state.as_ref()?;
        let current = state.currents.get(index(imp.current.selected())?)?;
        let voltage = state.voltages.get(index(imp.voltage.selected())?)?;
        Some(Pair {
            current: current.clone(),
            voltage: voltage.clone(),
        })
    }

    /// Writes the items and "Derived power now" with the values of the feed's latest sample.
    fn refresh(&self) {
        let pair = self.pair();
        let imp = self.imp();
        let state = imp.state.borrow();
        let Some(state) = state.as_ref() else {
            return;
        };
        let values: Option<Sensors> = state
            .feed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .latest()
            .and_then(|sample| sample.sensors.value().cloned());
        for (ids, store) in [
            (&state.currents, &state.current_items),
            (&state.voltages, &state.voltage_items),
        ] {
            for (position, id) in ids.iter().enumerate() {
                let label = model::item(&state.names, values.as_ref(), &state.settings, id);
                if let Some(choice) = u32::try_from(position)
                    .ok()
                    .and_then(|position| store.item(position))
                    .and_downcast::<Choice>()
                    && choice.label() != label
                {
                    choice.set_label(label);
                }
            }
        }
        let now = pair.map_or_else(words::no_value_dash, |pair| {
            model::now(values.as_ref(), &pair)
        });
        imp.now.set_subtitle(&now);
    }

    /// "Use This Pair": saves it, closes the dialog and says so.
    #[template_callback]
    fn use_pair(&self) {
        let Some(pair) = self.pair() else {
            return;
        };
        self.finish(
            move |settings| settings.set_derived(pair),
            &words::derived_set_up(),
        );
    }

    /// "Turn Off": removes the setup, closes the dialog and says so.
    #[template_callback]
    fn turn_off(&self) {
        self.finish(SensorSettings::turn_off_derived, &words::derived_off());
    }

    /// Edits the sensor settings with `change`, closes the dialog and shows `toast`.
    fn finish(&self, change: impl FnOnce(&mut SensorSettings), toast: &str) {
        let window = self.imp().window.upgrade();
        let app = window
            .as_ref()
            .and_then(gtk::prelude::GtkWindowExt::application)
            .and_downcast::<Application>();
        if let Some(app) = app {
            app.edit_sensor_settings(change);
        }
        self.close();
        if let Some(window) = window {
            window.add_toast(adw::Toast::new(toast));
        }
    }

    /// The item chosen in the list of currents and of voltages, for the checks.
    #[cfg(test)]
    pub(crate) fn choose(&self, current: u32, voltage: u32) {
        self.imp().current.set_selected(current);
        self.imp().voltage.set_selected(voltage);
    }

    /// "Derived power now" as shown, for the checks and the demo's capture.
    pub(crate) fn now_text(&self) -> String {
        self.imp()
            .now
            .subtitle()
            .map(|text| text.to_string())
            .unwrap_or_default()
    }

    /// Whether "Turn Off" is shown, for the checks and the demo's capture.
    pub(crate) fn offers_turn_off(&self) -> bool {
        self.imp().turn_off.is_visible()
    }

    /// Presses "Use This Pair" or "Turn Off", for the checks.
    #[cfg(test)]
    pub(crate) fn press(&self, use_pair: bool) {
        if use_pair {
            self.use_pair();
        } else {
            self.turn_off();
        }
    }
}

/// The factory of both lists: a label that follows its item's text.
fn factory() -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let label = gtk::Label::builder()
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        item.set_child(Some(&label));
        item.property_expression("item")
            .chain_property::<Choice>("label")
            .bind(&label, "label", gtk::Widget::NONE);
    });
    factory
}

/// A list position from an index.
fn position(index: usize) -> u32 {
    u32::try_from(index).unwrap_or(0)
}

/// An index from a list position; none for no selection.
fn index(position: u32) -> Option<usize> {
    (position != gtk::INVALID_LIST_POSITION)
        .then(|| usize::try_from(position).ok())
        .flatten()
}
