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

//! The review controls of the demo: a `GObject` whose properties are the machine, the state, the
//! simulation's speed, the four "Before the Start" switches, the two of "Window and Desktop", the
//! narrow window and the style, each
//! changed by a property action of the same name in the primary menu's "Demo" section (ui.md, "The
//! states of the review controls"). The application reacts to their changes; what the controls
//! inject into the running test and the safety stops are the application's action
//! `demo-simulate`, whose items are here too.

use std::sync::Arc;

use gtk::{
    gio,
    glib::{self, prelude::*},
    subclass::prelude::*,
};

use super::{Args, Case, Machine, State, Switch, Switches, simulate::Simulated};

/// The speeds of the simulation (ui.md, "Simulation": "1×", "10×", "60×", "600×").
pub(crate) const SPEEDS: [u32; 4] = [1, 10, 60, 600];

/// The style of the demo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Style {
    /// The system's.
    Follow,
    /// Light.
    Light,
    /// Dark.
    Dark,
}

impl Style {
    /// The three, in the menu's order.
    pub(crate) const ALL: [Self; 3] = [Self::Follow, Self::Light, Self::Dark];

    /// Its value in the action's target.
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::Follow => "follow",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    /// The style of `id`; the system's for anything else.
    pub(crate) fn from_id(id: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|style| style.id() == id)
            .unwrap_or(Self::Follow)
    }

    /// Its item in the menu.
    pub(crate) const fn title(self) -> &'static str {
        match self {
            Self::Follow => "Follow System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }

    /// The colour scheme it asks libadwaita for.
    pub(crate) const fn color_scheme(self) -> adw::ColorScheme {
        match self {
            Self::Follow => adw::ColorScheme::Default,
            Self::Light => adw::ColorScheme::ForceLight,
            Self::Dark => adw::ColorScheme::ForceDark,
        }
    }
}

/// The property, and the action, of `switch`.
pub(crate) const fn switch_property(switch: Switch) -> &'static str {
    match switch {
        Switch::PowerSaver => "power-saver",
        Switch::OnBattery => "on-battery",
        Switch::Busy => "busy",
        Switch::LittleMemory => "little-memory",
    }
}

/// The properties of the review controls, in the menu's order; each has the action
/// `demo-<property>`.
pub(crate) const PROPERTIES: [&str; 12] = [
    "machine",
    "state",
    "case",
    "speed",
    "power-saver",
    "on-battery",
    "busy",
    "little-memory",
    "tray-available",
    "background-allowed",
    "narrow",
    "style",
];

// The derive of glib::Properties names its generated values with one letter.
#[expect(
    clippy::min_ident_chars,
    reason = "glib::Properties generates single-letter bindings that no attribute here can rename"
)]
mod imp {
    use std::{
        cell::{Cell, OnceCell, RefCell},
        sync::Arc,
    };

    use gtk::{glib, glib::prelude::*, subclass::prelude::*};

    use super::super::{Switch, Switches};

    #[derive(Debug, glib::Properties)]
    #[properties(wrapper_type = super::Demo)]
    pub struct Demo {
        /// The machine's letter.
        #[property(get, set)]
        pub(super) machine: RefCell<String>,
        /// The state's number, 1 to 19.
        #[property(get, set, minimum = 1, maximum = 19, default = 2)]
        pub(super) state: Cell<u32>,
        /// The case of the state's run: the id of a `Case`, empty for the state as it is.
        #[property(get, set)]
        pub(super) case: RefCell<String>,
        /// How many times faster than real time the simulated time runs.
        #[property(get, set, minimum = 1, maximum = 600, default = 1)]
        pub(super) speed: Cell<u32>,
        #[property(name = "power-saver", get, set)]
        pub(super) power_saver: Cell<bool>,
        #[property(name = "on-battery", get, set)]
        pub(super) on_battery: Cell<bool>,
        #[property(get, set)]
        pub(super) busy: Cell<bool>,
        #[property(name = "little-memory", get, set)]
        pub(super) little_memory: Cell<bool>,
        /// "Tray Available": off, the desktop shows no tray (GNOME without an extension).
        #[property(name = "tray-available", get, set, default = true)]
        pub(super) tray_available: Cell<bool>,
        /// "Background Running Allowed": off, the user denied it.
        #[property(name = "background-allowed", get, set, default = true)]
        pub(super) background_allowed: Cell<bool>,
        #[property(get, set)]
        pub(super) narrow: Cell<bool>,
        /// `follow`, `light` or `dark`.
        #[property(get, set)]
        pub(super) style: RefCell<String>,
        /// What the switches read, shared with the demo machine.
        pub(super) switches: OnceCell<Arc<Switches>>,
    }

    impl Default for Demo {
        fn default() -> Self {
            Self {
                machine: RefCell::new("a".to_owned()),
                state: Cell::new(2),
                case: RefCell::default(),
                speed: Cell::new(1),
                power_saver: Cell::default(),
                on_battery: Cell::default(),
                busy: Cell::default(),
                little_memory: Cell::default(),
                tray_available: Cell::new(true),
                background_allowed: Cell::new(true),
                narrow: Cell::default(),
                style: RefCell::new("follow".to_owned()),
                switches: OnceCell::new(),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Demo {
        const NAME: &'static str = "StressDemo";
        type Type = super::Demo;
    }

    #[glib::derived_properties]
    impl ObjectImpl for Demo {
        fn signals() -> &'static [glib::subclass::Signal] {
            static SIGNALS: std::sync::LazyLock<Vec<glib::subclass::Signal>> =
                std::sync::LazyLock::new(|| {
                    vec![glib::subclass::Signal::builder("applied").build()]
                });
            SIGNALS.as_ref()
        }

        fn constructed(&self) {
            self.parent_constructed();
            // The switches are read off the main thread: keep their atomic copy up to date.
            for switch in Switch::ALL {
                self.obj().connect_notify_local(
                    Some(super::switch_property(switch)),
                    move |demo, _| {
                        let on = demo.property::<bool>(super::switch_property(switch));
                        if let Some(switches) = demo.imp().switches.get() {
                            switches.set(switch, on);
                        }
                    },
                );
            }
        }
    }
}

glib::wrapper! {
    /// The review controls of the demo.
    pub struct Demo(ObjectSubclass<imp::Demo>);
}

impl Demo {
    /// The controls of the demo `args`, writing the switches into `switches`.
    pub(crate) fn new(args: Args, switches: Arc<Switches>) -> Self {
        let demo: Self = glib::Object::builder()
            .property("machine", args.machine.letter())
            .property("state", args.state.number())
            .build();
        demo.imp().switches.set(switches).ok();
        demo
    }

    /// The machine selected.
    pub(crate) fn machine_value(&self) -> Machine {
        Machine::from_letter(&self.machine()).unwrap_or_default()
    }

    /// The state selected.
    pub(crate) fn state_value(&self) -> State {
        State::new(self.state()).unwrap_or(State::IDLE)
    }

    /// The case of the state's run selected.
    pub(crate) fn case_value(&self) -> Case {
        Case::from_id(&self.case()).unwrap_or_default()
    }

    /// The style selected.
    pub(crate) fn style_value(&self) -> Style {
        Style::from_id(&self.style())
    }

    /// Turns the four switches off, as applying a state does.
    pub(crate) fn clear_switches(&self) {
        for switch in Switch::ALL {
            self.set_property(switch_property(switch), false);
        }
    }

    /// Turns `switch` on, as a state that shows warnings does.
    pub(crate) fn turn_on(&self, switch: Switch) {
        self.set_property(switch_property(switch), true);
    }

    /// The actions of the review controls, `demo-<property>`, for the application.
    pub(crate) fn actions(&self) -> Vec<gio::PropertyAction> {
        PROPERTIES
            .iter()
            .map(|property| gio::PropertyAction::new(&format!("demo-{property}"), self, property))
            .collect()
    }

    /// The "Demo" section of the primary menu.
    pub(crate) fn menu() -> gio::Menu {
        let radio = |label: &str, action: &str, target: glib::Variant| {
            let item = gio::MenuItem::new(Some(label), None);
            item.set_action_and_target_value(Some(action), Some(&target));
            item
        };
        let machines = gio::Menu::new();
        for machine in Machine::ALL {
            machines.append_item(&radio(
                machine.title(),
                "app.demo-machine",
                machine.letter().to_variant(),
            ));
        }
        let states = gio::Menu::new();
        for state in State::all() {
            states.append_item(&radio(
                state.title(),
                "app.demo-state",
                state.number().to_variant(),
            ));
        }
        let speeds = gio::Menu::new();
        for speed in SPEEDS {
            speeds.append_item(&radio(
                &format!("{speed}×"),
                "app.demo-speed",
                speed.to_variant(),
            ));
        }
        let simulated = |items: &[Simulated]| {
            let menu = gio::Menu::new();
            for item in items {
                menu.append_item(&radio(
                    item.title(),
                    "app.demo-simulate",
                    item.id().to_variant(),
                ));
            }
            menu
        };
        let conditions = gio::Menu::new();
        for switch in Switch::ALL {
            conditions.append(
                Some(switch.title()),
                Some(&format!("app.demo-{}", switch_property(switch))),
            );
        }
        let desktop = gio::Menu::new();
        desktop.append(Some("Close the Window"), Some("app.demo-close-window"));
        desktop.append(Some("Tray Available"), Some("app.demo-tray-available"));
        desktop.append(
            Some("Background Running Allowed"),
            Some("app.demo-background-allowed"),
        );
        let styles = gio::Menu::new();
        for style in Style::ALL {
            styles.append_item(&radio(
                style.title(),
                "app.demo-style",
                style.id().to_variant(),
            ));
        }
        let demo = gio::Menu::new();
        demo.append_submenu(Some("Machine"), &machines);
        demo.append_submenu(Some("Show"), &states);
        demo.append_submenu(Some("Simulation Speed"), &speeds);
        demo.append_submenu(
            Some("Inject Into the Running Test"),
            &simulated(&Simulated::INJECTIONS),
        );
        demo.append_submenu(
            Some("Safety Stops and Failures"),
            &simulated(&Simulated::STOPS),
        );
        demo.append_submenu(Some("Before the Start"), &conditions);
        demo.append_submenu(Some("Window and Desktop"), &desktop);
        demo.append(Some("Narrow Window"), Some("app.demo-narrow"));
        demo.append_submenu(Some("Style"), &styles);
        demo
    }
}

#[cfg(test)]
mod tests {
    use gtk::gio::prelude::*;

    use super::*;

    fn demo() -> (Demo, Arc<Switches>, gio::SimpleActionGroup) {
        let switches = Arc::new(Switches::default());
        let demo = Demo::new(Args::default(), Arc::clone(&switches));
        let group = gio::SimpleActionGroup::new();
        for action in demo.actions() {
            group.add_action(&action);
        }
        (demo, switches, group)
    }

    #[test]
    fn each_action_changes_what_it_names() {
        let (demo, switches, group) = demo();
        assert_eq!(demo.machine_value(), Machine::Desktop);
        assert_eq!(demo.state_value(), State::IDLE);

        group.activate_action("demo-machine", Some(&"d".to_variant()));
        assert_eq!(demo.machine_value(), Machine::Workstation);
        group.activate_action("demo-state", Some(&14_u32.to_variant()));
        assert_eq!(demo.state_value(), State::INTERRUPTED);
        assert_eq!(demo.case_value(), Case::Plain);
        group.activate_action("demo-case", Some(&"memory-error".to_variant()));
        assert_eq!(demo.case_value(), Case::MemoryErrors);

        for switch in Switch::ALL {
            let action = format!("demo-{}", switch_property(switch));
            assert!(!switches.get(switch));
            group.activate_action(&action, None);
            assert!(demo.property::<bool>(switch_property(switch)), "{switch:?}");
            assert!(switches.get(switch), "{switch:?} reaches the machine");
        }
        demo.clear_switches();
        assert!(Switch::ALL.iter().all(|switch| !switches.get(*switch)));

        // The desktop's switches start on, and each action turns its own off.
        assert!(demo.tray_available() && demo.background_allowed());
        group.activate_action("demo-tray-available", None);
        assert!(!demo.tray_available() && demo.background_allowed());
        group.activate_action("demo-background-allowed", None);
        assert!(!demo.background_allowed());

        group.activate_action("demo-speed", Some(&600_u32.to_variant()));
        assert_eq!(demo.speed(), 600);
        group.activate_action("demo-narrow", None);
        assert!(demo.narrow());
        group.activate_action("demo-style", Some(&"dark".to_variant()));
        assert_eq!(demo.style_value(), Style::Dark);
        assert_eq!(
            demo.style_value().color_scheme(),
            adw::ColorScheme::ForceDark
        );
    }

    #[test]
    fn the_menu_has_an_item_for_every_control() {
        let menu = Demo::menu();
        // Machine, Show, Simulation Speed, Inject, Safety Stops, Before the Start, Window and
        // Desktop, Narrow Window, Style.
        assert_eq!(menu.n_items(), 9);
        let submenu = |index: i32| {
            menu.item_link(index, gio::MENU_LINK_SUBMENU)
                .expect("a submenu")
        };
        assert_eq!(submenu(0).n_items(), 5);
        assert_eq!(submenu(1).n_items(), 19);
        assert_eq!(submenu(2).n_items(), 4);
        assert_eq!(submenu(3).n_items(), 7);
        assert_eq!(submenu(4).n_items(), 4);
        assert_eq!(submenu(5).n_items(), 4);
        assert_eq!(submenu(6).n_items(), 3);
        assert_eq!(submenu(8).n_items(), 3);
    }
}
