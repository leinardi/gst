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

//! The demo's review controls on the real application and window, which need a display, the
//! compiled schema and the resource bundle: `scripts/demo-check.sh` (`make demo-check`) runs this
//! on a private headless weston; plain `cargo test` leaves it out.

use std::{
    cell::Cell,
    env,
    rc::Rc,
    time::{Duration, Instant},
};

use adw::prelude::*;
use gtk::{gio, glib};

use super::{Args, Machine, State, capture::manifest::Width};
use crate::{application::Application, window::Window};

/// Iterates the default context until `done`, failing after `within`.
#[expect(
    clippy::disallowed_methods,
    reason = "a test's own deadline, not the code's time"
)]
fn until(within: Duration, what: &str, done: impl Fn() -> bool) {
    let context = glib::MainContext::default();
    let deadline = Instant::now() + within;
    while !done() {
        assert!(Instant::now() < deadline, "{what} not within {within:?}");
        context.iteration(false);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
#[ignore = "needs a display, the schema and the resources of _build: scripts/demo-check.sh runs it"]
fn the_demo_actions_change_the_menu_the_window_the_style_and_the_machine() {
    let resources = env::var_os("GST_TEST_RESOURCES").expect("GST_TEST_RESOURCES names the bundle");
    gio::resources_register(&gio::Resource::load(resources).expect("the bundle loads"));
    let args = Args {
        machine: Machine::Desktop,
        state: State::IDLE,
    };
    let session = super::prepare(args, env::var_os("GSETTINGS_BACKEND").as_deref())
        .expect("the demo is prepared");
    let root = super::load(&session.recording(Machine::Desktop)).expect("A loads");
    let app = Application::demo(session, root, None);
    // Registering runs startup: GTK, the conditions, the actions and the first state.
    app.register(None::<&gio::Cancellable>)
        .expect("the application registers");
    let window = Window::new(&app);

    // The "Demo" section leads the primary menu.
    let menu = window.primary_menu();
    let label = menu
        .item_attribute_value(0, "label", Some(glib::VariantTy::STRING))
        .and_then(|label| label.get::<String>());
    assert_eq!(label.as_deref(), Some("Demo"));

    let controls = app.demo_controls().expect("the demo's controls").clone();
    let applied = Rc::new(Cell::new(0_u32));
    controls.connect_local("applied", false, {
        let applied = Rc::clone(&applied);
        move |_| {
            applied.set(applied.get() + 1);
            None
        }
    });
    let conditions = app.conditions().expect("the conditions").clone();
    until(Duration::from_secs(30), "the first state", || {
        conditions.demo_machine() == Some(Machine::Desktop) && applied.get() >= 1
    });

    // Machine: a quick second choice wins over the first.
    let before = applied.get();
    app.activate_action("demo-machine", Some(&"d".to_variant()));
    app.activate_action("demo-machine", Some(&"e".to_variant()));
    until(Duration::from_secs(30), "machine E", || {
        applied.get() > before && conditions.demo_machine() == Some(Machine::Virtual)
    });
    let runs: Vec<_> = std::fs::read_dir(&app.paths().runs)
        .expect("the runs")
        .collect();
    assert_eq!(runs.len(), 2, "E's history alone");

    // State: "1 · First start" leaves no history.
    app.activate_action("demo-state", Some(&1_u32.to_variant()));
    until(Duration::from_secs(30), "the first start", || {
        std::fs::read_dir(&app.paths().runs).is_ok_and(|mut runs| runs.next().is_none())
    });

    // Narrow window, and back.
    app.activate_action("demo-narrow", None);
    assert_eq!(window.default_size(), Width::Narrow.size());
    app.activate_action("demo-narrow", None);
    assert_eq!(window.default_size(), Width::Wide.size());

    // Style.
    app.activate_action("demo-style", Some(&"dark".to_variant()));
    assert_eq!(
        adw::StyleManager::default().color_scheme(),
        adw::ColorScheme::ForceDark
    );
    app.activate_action("demo-style", Some(&"follow".to_variant()));
    assert_eq!(
        adw::StyleManager::default().color_scheme(),
        adw::ColorScheme::Default
    );
    window.destroy();
}
