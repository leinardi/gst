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
use crate::{
    application::Application,
    config,
    cpu_choice::{Choice, Chooser},
    cpu_map::Layout,
    settings,
    widgets::{CpuChooser, TestView},
    window::Window,
};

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
    the_cpu_chooser_follows_its_clicks_on_d(&app, &window);
    the_setup_page_follows_its_rows(&app, &window);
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
    // A click on a response emits it and closes the alert.
    alert.emit_by_name::<()>("response", &[&"delete"]);
    alert.close();
    until(Duration::from_secs(5), "the alert closed", || {
        window.visible_dialog().is_none()
    });
    until(Duration::from_secs(10), "the copy deleted", || {
        target_of(copy).is_none() && !std::path::Path::new(&file).exists()
    });
}

/// Saves the window as `{name}.png` into `GST_CHECK_SHOTS`, when it names a directory: the
/// shots of the hands-on check.
fn shoot(window: &Window, name: &str) {
    let Some(dir) = env::var_os("GST_CHECK_SHOTS") else {
        return;
    };
    if !window.is_mapped() {
        window.present();
        until(Duration::from_secs(10), "the window mapped", || {
            window.is_mapped()
        });
    }
    // Let the window lay out and draw what changed.
    let context = glib::MainContext::default();
    for _ in 0..20 {
        context.iteration(false);
        std::thread::sleep(Duration::from_millis(10));
    }
    let path = std::path::Path::new(&dir).join(format!("{name}.png"));
    super::capture::save_png(window, &path).expect("the shot is saved");
}

/// Opens the dialog for choosing logical CPUs or cores on the window, for `choice` on D.
fn open_chooser(app: &Application, window: &Window, choice: Choice) -> CpuChooser {
    let source = app
        .conditions()
        .and_then(crate::conditions::Conditions::source)
        .expect("the machine shown");
    let facts = source.facts();
    let layout = Layout::new(&facts.snapshot);
    let chooser = Chooser::new(&layout, facts.mask, choice);
    let dialog = CpuChooser::new(layout, chooser);
    if !window.is_mapped() {
        window.present();
        until(Duration::from_secs(10), "the window mapped", || {
            window.is_mapped()
        });
    }
    dialog.present(Some(window));
    until(Duration::from_secs(5), "the dialog", || {
        window.visible_dialog().is_some()
    });
    dialog
}

/// The dialog for choosing logical CPUs or cores on D, the small form (ui.md 1350 to 1410): a
/// click switches a CPU or a whole core at once and says so, the reset undoes every choice, and
/// "Done" closes it.
fn the_cpu_chooser_follows_its_clicks_on_d(app: &Application, window: &Window) {
    app.activate_action("demo-machine", Some(&"d".to_variant()));
    app.activate_action("demo-state", Some(&2_u32.to_variant()));
    until(Duration::from_secs(30), "machine D", || {
        app.conditions()
            .is_some_and(|conditions| conditions.demo_machine() == Some(Machine::Workstation))
            && settled(app, &window.test_view())
    });

    // Closing a dialog then needs no frames of the headless compositor.
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_enable_animations(false);
    }
    let dialog = open_chooser(app, window, Choice::Cpus(engine::test::CpuChoice::All));
    let changes = Rc::new(Cell::new(0_u32));
    dialog.connect_changed({
        let changes = Rc::clone(&changes);
        move |_| changes.set(changes.get() + 1)
    });
    assert_eq!(dialog.title(), "Logical CPUs");
    assert_eq!(
        dialog.status(),
        "Choose which logical CPUs take part. 128 of 128 selected."
    );
    let cell = dialog.cell(64).expect("the cell of CPU 64");
    assert_eq!(
        cell.tooltip_text().as_deref(),
        Some("CPU 64 · Core 0, second thread · Selected")
    );
    assert!(cell.is_active(), "a selected CPU counts as pressed");
    shoot(window, "cpus-all");
    // The keyboard's way: the focused cell activated.
    until(Duration::from_secs(5), "the cell shown", || {
        cell.is_mapped()
    });
    cell.grab_focus();
    assert!(cell.activate(), "the cell activates");
    // A key press releases the button a moment later, as GtkButton's own activation does.
    until(Duration::from_secs(5), "the keyboard's click", || {
        !cell.is_active()
    });
    assert_eq!(
        cell.tooltip_text().as_deref(),
        Some("CPU 64 · Core 0, second thread · Not selected")
    );
    assert_eq!(
        dialog.status(),
        "Choose which logical CPUs take part. 127 of 128 selected."
    );
    assert_eq!(changes.get(), 1);
    assert!(matches!(
        dialog.choice(),
        Some(Choice::Cpus(engine::test::CpuChoice::Only(_)))
    ));
    shoot(window, "cpus-one-off");
    dialog.reset_button().emit_clicked();
    assert_eq!(
        dialog.choice(),
        Some(Choice::Cpus(engine::test::CpuChoice::All))
    );
    assert_eq!(changes.get(), 2);
    dialog.close();
    until(Duration::from_secs(5), "the dialog closed", || {
        window.visible_dialog().is_none()
    });

    skipping_a_core_skips_both_its_threads(app, window);
    shots_of_the_usual_form(app, window);
}

/// "Cores to Skip" on D: a click on a cell skips its whole core.
fn skipping_a_core_skips_both_its_threads(app: &Application, window: &Window) {
    let dialog = open_chooser(app, window, Choice::Skip(std::collections::BTreeSet::new()));
    assert_eq!(dialog.title(), "Cores to Skip");
    assert_eq!(dialog.reset_button().label().as_deref(), Some("Skip None"));
    // CPU 96 is the second thread of core 0 of package 1, whose first thread is CPU 32.
    dialog.cell(96).expect("the cell of CPU 96").emit_clicked();
    let first = dialog.cell(32).expect("the cell of CPU 32");
    assert_eq!(
        first.tooltip_text().as_deref(),
        Some("CPU 32 · Core 0, first thread · Skipped")
    );
    assert!(
        !first.is_active(),
        "no cell counts as pressed when skipping"
    );
    assert_eq!(
        dialog.status(),
        "Click a core to skip it, or to test it again. 1 skipped."
    );
    assert_eq!(
        dialog.choice(),
        Some(Choice::Skip(std::collections::BTreeSet::from([
            engine::test::CoreRef {
                package: 1,
                core: 0
            }
        ])))
    );
    shoot(window, "skip-one");
    adw::StyleManager::default().set_color_scheme(adw::ColorScheme::ForceDark);
    shoot(window, "skip-one-dark");
    adw::StyleManager::default().set_color_scheme(adw::ColorScheme::Default);
    dialog.close();
    until(Duration::from_secs(5), "the dialog closed", || {
        window.visible_dialog().is_none()
    });
}

/// The dialog in the usual form on A, B and E, for the shots of the hands-on check.
fn shots_of_the_usual_form(app: &Application, window: &Window) {
    if env::var_os("GST_CHECK_SHOTS").is_some() {
        for (letter, machine) in [
            ("a", Machine::Desktop),
            ("b", Machine::HybridLaptop),
            ("e", Machine::Virtual),
        ] {
            app.activate_action("demo-machine", Some(&letter.to_variant()));
            until(Duration::from_secs(30), "the machine", || {
                app.conditions()
                    .is_some_and(|conditions| conditions.demo_machine() == Some(machine))
                    && settled(app, &window.test_view())
            });
            let dialog = open_chooser(app, window, Choice::Cpus(engine::test::CpuChoice::All));
            if let Some(cell) = dialog.cell(1) {
                cell.emit_clicked();
            }
            shoot(window, &format!("cpus-{letter}"));
            dialog.close();
            until(Duration::from_secs(5), "the dialog closed", || {
                window.visible_dialog().is_none()
            });
            let dialog = open_chooser(app, window, Choice::Skip(std::collections::BTreeSet::new()));
            if let Some(cell) = dialog.cell(1) {
                cell.emit_clicked();
            }
            shoot(window, &format!("skip-{letter}"));
            app.activate_action("demo-narrow", None);
            shoot(window, &format!("skip-{letter}-narrow"));
            app.activate_action("demo-narrow", None);
            dialog.close();
            until(Duration::from_secs(5), "the dialog closed", || {
                window.visible_dialog().is_none()
            });
        }
    }
}

/// The setup page (ui.md 1132 to 1350): state 3 opens Core by Core on A, a choice of "Run" takes
/// effect at once with its estimate, and state 14 shows the Processor Diagnostic unavailable on E.
fn the_setup_page_follows_its_rows(app: &Application, window: &Window) {
    app.activate_action("demo-machine", Some(&"a".to_variant()));
    app.activate_action("demo-state", Some(&3_u32.to_variant()));
    until(
        Duration::from_secs(30),
        "the setup page of Core by Core",
        || window.setup_page().and_then(|page| page.kind()) == Some(engine::test::Kind::CoreByCore),
    );
    let page = window.setup_page().expect("the setup page");
    assert_eq!(page.title(), "Core by Core");
    only_the_page_asked_for_last_opens(window);
    assert!(page.shows_start());
    let run = page.run_row();
    assert_eq!(run.subtitle().as_deref(), Some("Takes about 48 min."));
    let changes = Rc::new(Cell::new(0_u32));
    page.connect_changed({
        let changes = Rc::clone(&changes);
        move |_| changes.set(changes.get() + 1)
    });
    // "For 1 hour".
    run.set_selected(1);
    assert_eq!(changes.get(), 1);
    assert_eq!(
        page.test().map(|test| test.length()),
        Some(engine::test::Length::Minutes(engine::test::Minutes::HOUR))
    );
    assert_eq!(run.subtitle().as_deref(), Some("Takes about 1 h."));

    app.activate_action("demo-state", Some(&15_u32.to_variant()));
    until(
        Duration::from_secs(30),
        "the unavailable setup page on E",
        || {
            window.setup_page().is_some_and(|page| {
                page.kind() == Some(engine::test::Kind::ProcessorDiagnostic)
                    && page.shows_unavailable()
            })
        },
    );
    let page = window.setup_page().expect("the setup page");
    assert!(
        !page.shows_start(),
        "no Start for a test that cannot run here"
    );
    shoot(window, "setup-unavailable-e");
    app.activate_action("demo-state", Some(&2_u32.to_variant()));
    until(Duration::from_secs(30), "the main page", || {
        window.shows_base()
    });
    tall_shots_of_every_setup_page(app, window);
}

/// Two quick requests open one page, the second; a request whose facts arrive after another view
/// was chosen opens none.
fn only_the_page_asked_for_last_opens(window: &Window) {
    let page = window.setup_page().expect("the setup page of state 3");
    window.show_base();
    let view = window.test_view();
    view.open_test(engine::test::Kind::AllCores);
    view.open_test(engine::test::Kind::Memory);
    until(Duration::from_secs(10), "the second page", || {
        window.setup_page().and_then(|page| page.kind()) == Some(engine::test::Kind::Memory)
    });
    // Long enough for the first request to answer too.
    let context = glib::MainContext::default();
    for _ in 0..50 {
        context.iteration(false);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        window.setup_page().and_then(|page| page.kind()),
        Some(engine::test::Kind::Memory),
        "the first request opened nothing"
    );
    window.show_base();
    view.open_test(engine::test::Kind::Cooling);
    WidgetExt::activate_action(window, "win.show-view", Some(&"sensors".to_variant()))
        .expect("Alt+2");
    for _ in 0..50 {
        context.iteration(false);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(window.setup_page().is_none(), "no page over another view");
    WidgetExt::activate_action(window, "win.show-view", Some(&"test".to_variant())).expect("Alt+1");
    window.push_page(&page);
}

/// Every setup page on A, B and E in a window tall enough for all its rows, for the hands-on
/// check.
fn tall_shots_of_every_setup_page(app: &Application, window: &Window) {
    if env::var_os("GST_CHECK_SHOTS").is_none() {
        return;
    }
    let size = window.default_size();
    window.set_default_size(1000, 2300);
    for (letter, machine) in [
        ("a", Machine::Desktop),
        ("b", Machine::HybridLaptop),
        ("e", Machine::Virtual),
    ] {
        app.activate_action("demo-machine", Some(&letter.to_variant()));
        until(Duration::from_secs(30), "the machine", || {
            app.conditions()
                .is_some_and(|conditions| conditions.demo_machine() == Some(machine))
                && settled(app, &window.test_view())
        });
        for kind in engine::test::Kind::ALL {
            window.test_view().open_test(kind);
            until(Duration::from_secs(10), "the setup page", || {
                window.setup_page().and_then(|page| page.kind()) == Some(kind)
            });
            shoot(window, &format!("setup-{letter}-{kind:?}"));
            window.show_base();
            until(Duration::from_secs(5), "the main page", || {
                window.shows_base()
            });
        }
    }
    window.set_default_size(size.0, size.1);
}
