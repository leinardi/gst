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
use crate::{application::Application, config, settings, widgets::TestView, window::Window};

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

    the_test_view_dismisses_duplicates_and_deletes(&app, &window);
    window.destroy();
}

/// Whether the Test view shows what it read last of the machine shown.
fn settled(app: &Application, view: &TestView) -> bool {
    app.conditions()
        .and_then(crate::conditions::Conditions::source)
        .is_some_and(|source| view.shows(&source))
}

/// The Test view's own actions on A after an interrupted run (ui.md 961 to 963, 1104 to 1113):
/// "Dismiss" removes the card for good, "Duplicate" saves a copy as the user's own, and "Delete"
/// removes it after its alert.
fn the_test_view_dismisses_duplicates_and_deletes(app: &Application, window: &Window) {
    let view = window.test_view();
    app.activate_action("demo-machine", Some(&"a".to_variant()));
    app.activate_action("demo-state", Some(&14_u32.to_variant()));
    until(
        Duration::from_secs(30),
        "the card of A's interrupted run",
        || settled(app, &view) && view.shows_interrupted(),
    );

    WidgetExt::activate_action(&view, "test.dismiss-interrupted", None).expect("Dismiss");
    until(Duration::from_secs(10), "the card dismissed", || {
        settled(app, &view) && !view.shows_interrupted()
    });
    let settings = gio::Settings::new(config::APP_ID);
    assert!(!settings::dismissed_interrupted_run(&settings).is_empty());
    view.refresh();
    until(Duration::from_secs(10), "the view read again", || {
        settled(app, &view)
    });
    assert!(!view.shows_interrupted(), "a dismissed card stays away");

    // A user's sequence whose name would be markup: it reaches the rows and the toast as text.
    let original = "Tom & Jerry <b>";
    let copy = "Tom & Jerry <b> (Copy)";
    let target_of = |name: &str| {
        view.sequence_targets()
            .into_iter()
            .find(|(shown, _)| shown == name)
            .map(|(_, target)| target)
    };
    let sequence = engine::sequence::Sequence::new(
        original,
        engine::sequence::Sequence::quick_check().steps().to_vec(),
        engine::sequence::Repeat::ONCE,
        engine::sequence::OnFailure::GoOn,
    )
    .expect("a valid sequence");
    app.sequences()
        .expect("the queue")
        .save(crate::sequences::new_file(&app.paths().sequences), sequence);
    until(Duration::from_secs(10), "the user's sequence", || {
        // A new load only once the last one is shown: each load replaces the one before.
        if target_of(original).is_none() && settled(app, &view) {
            view.refresh();
        }
        target_of(original).is_some()
    });
    WidgetExt::activate_action(
        &view,
        "test.duplicate-sequence",
        Some(&target_of(original).expect("its row").to_variant()),
    )
    .expect("Duplicate");
    until(Duration::from_secs(10), "the copy and its toast", || {
        target_of(copy).is_some() && window.last_toast().is_some()
    });
    let toast = window.last_toast().expect("the toast");
    assert_eq!(
        toast.title().as_deref(),
        Some("Duplicated as “Tom & Jerry <b> (Copy)”")
    );
    assert!(!toast.uses_markup(), "the name is never read as markup");
    let target = target_of(copy).expect("the copy's row");
    let file = target
        .strip_prefix("file:")
        .expect("the user's own")
        .to_owned();
    assert!(std::path::Path::new(&file).is_file(), "the copy is saved");

    WidgetExt::activate_action(&view, "test.delete-sequence", Some(&target.to_variant()))
        .expect("Delete");
    until(Duration::from_secs(5), "the alert", || {
        window.visible_dialog().is_some()
    });
    let alert = window
        .visible_dialog()
        .and_downcast::<adw::AlertDialog>()
        .expect("the alert \"Delete a sequence\"");
    assert_eq!(
        alert.heading().as_deref(),
        Some("Delete “Tom & Jerry <b> (Copy)”?")
    );
    alert.emit_by_name::<()>("response", &[&"delete"]);
    until(Duration::from_secs(10), "the copy deleted", || {
        target_of(copy).is_none() && !std::path::Path::new(&file).exists()
    });
}
