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
    io::Write,
    rc::Rc,
    time::{Duration, Instant},
};

use adw::prelude::*;
use gtk::{gio, glib};

use engine::{
    session::StopRequest,
    state::{Phase, Verdict},
};

use super::{Args, Machine, State, capture::manifest::Width};
use crate::{
    application::Application,
    config,
    cpu_choice::{Choice, Chooser},
    cpu_map::Layout,
    run::{End, Lifecycle},
    settings,
    widgets::{CpuChooser, TestView},
    window::Window,
};

mod desktop;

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
    let resources =
        env::var_os("CAUTES_TEST_RESOURCES").expect("CAUTES_TEST_RESOURCES names the bundle");
    gio::resources_register(&gio::Resource::load(resources).expect("the bundle loads"));
    let args = Args {
        machine: Machine::Desktop,
        state: State::IDLE,
        ..Args::default()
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
    assert_eq!(
        engine::record::list(&app.paths().runs).len(),
        2,
        "E's history alone"
    );

    // State: "1 · First start" leaves no history.
    app.activate_action("demo-state", Some(&1_u32.to_variant()));
    until(Duration::from_secs(30), "the first start", || {
        engine::record::list(&app.paths().runs).is_empty()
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
    a_result_opens_runs_again_and_is_deleted(&app, &window);
    a_failed_result_retests_its_cores(&app, &window);
    the_cpu_chooser_follows_its_clicks_on_d(&app, &window);
    the_setup_page_follows_its_rows(&app, &window);
    the_sequence_page_follows_its_edits(&app, &window);
    the_sensors_view_pins_hides_renames_and_resets(&app, &window);
    the_hardware_view_copies_its_text(&app, &window);
    the_shortcuts_act_and_none_while_a_dialog_is_open(&app, &window);
    a_start_that_failed_offers_the_support_report(&app, &window);
    the_pages_of_m6b_open_as_a_reviewer_opens_them(&app, &window);
    preferences_apply_at_once(&app, &window);
    window.destroy();
}

/// The scenario `start-failed` on A: the alert "Could Not Start the Test" offers "Save Support
/// Report…", which opens the dialog "Save Support Report" with its contents and the switch
/// "Include the Last Five Runs" off; the primary menu offers it too.
fn a_start_that_failed_offers_the_support_report(app: &Application, window: &Window) {
    window.close_dialog();
    app.activate_action("demo-machine", Some(&"a".to_variant()));
    app.activate_action("demo-state", Some(&State::IDLE.number().to_variant()));
    app.activate_action("demo-case", Some(&"start-failed".to_variant()));
    let alert_of = |heading: String| {
        move || {
            window
                .visible_dialog()
                .and_downcast::<adw::AlertDialog>()
                .filter(|alert| alert.heading().as_deref() == Some(heading.as_str()))
        }
    };
    let failed = alert_of(crate::words::run::verdict::start_failed_heading());
    until(
        Duration::from_secs(30),
        "the alert of a start that failed",
        || failed().is_some(),
    );
    let alert = failed().expect("the alert");
    assert!(alert.has_response("report") && alert.has_response("close"));
    alert.emit_by_name::<()>("response", &[&"report"]);
    let report = || {
        window
            .visible_dialog()
            .filter(|_| super::pages::shows_dialog(window, super::Dialog::Report))
    };
    until(
        Duration::from_secs(10),
        "the dialog of the support report",
        || report().is_some(),
    );
    let dialog = report().expect("the report's dialog");
    let switch = super::pages::descendant::<adw::SwitchRow>(dialog.upcast_ref())
        .expect("the switch of the last runs");
    assert_eq!(switch.title(), crate::words::report::include_runs());
    assert!(
        !switch.is_active(),
        "the runs are left out unless the user includes them"
    );
    // A response emitted by hand does not close its dialog, as a click does.
    dialog.close();
    alert.close();
    until(Duration::from_secs(10), "the dialogs closed", || {
        !window.dialog_open()
    });
    // The primary menu offers it too.
    let menu = window.primary_menu();
    let offered = (0..menu.n_items()).any(|section| {
        menu.item_link(section, gio::MENU_LINK_SECTION)
            .is_some_and(|items| {
                (0..items.n_items()).any(|item| {
                    items
                        .item_attribute_value(item, "action", Some(glib::VariantTy::STRING))
                        .and_then(|action| action.get::<String>())
                        .as_deref()
                        == Some("win.save-support-report")
                })
            })
    });
    assert!(offered, "the primary menu has “Save Support Report…”");
    WidgetExt::activate_action(window, "win.save-support-report", None).expect("the action");
    until(Duration::from_secs(10), "the dialog from the menu", || {
        report().is_some()
    });
    window.close_dialog();
    app.activate_action("demo-case", Some(&"".to_variant()));
}

/// The demo's pages of M6b on A, as `--result` and `--dialog` open them: a seeded run's page
/// from the history with its share dialog and "Delete This Result?", "Clear History…" over the
/// History view, About on its page "Troubleshooting", and state 13's run through "Open Result".
fn the_pages_of_m6b_open_as_a_reviewer_opens_them(app: &Application, window: &Window) {
    use super::{Dialog, PastRun, View, pages};
    window.close_dialog();
    app.activate_action("demo-machine", Some(&"a".to_variant()));
    app.activate_action("demo-state", Some(&State::IDLE.number().to_variant()));
    until(Duration::from_secs(30), "state 2 on A", || {
        app.demo_applied() == Some((Machine::Desktop, State::IDLE))
    });
    let open = |view, result, dialog| {
        pages::open(
            app,
            window,
            Args {
                machine: Machine::Desktop,
                state: app.demo_applied().map_or(State::IDLE, |(_, state)| state),
                view,
                result,
                dialog,
            },
        );
    };
    let shown = |dialog| move || pages::shows_dialog(window, dialog);
    for dialog in [Dialog::Share, Dialog::DeleteResult] {
        open(View::History, Some(PastRun::CoreByCore), Some(dialog));
        until(
            Duration::from_secs(10),
            "the dialog over Core by Core",
            shown(dialog),
        );
        let page = window.result_page().expect("the result page");
        assert_eq!(page.title(), "Core by Core");
        assert!(window.shows_view(View::History.id()));
        window.close_dialog();
    }
    a_result_page_hides_its_header_and_follows_the_narrow_window(app, window);
    open(View::History, None, Some(Dialog::ClearHistory));
    until(
        Duration::from_secs(10),
        "the alert of \"Clear History…\"",
        shown(Dialog::ClearHistory),
    );
    assert!(window.result_page().is_none(), "the view's main page");
    window.close_dialog();
    open(View::Test, None, Some(Dialog::About));
    until(Duration::from_secs(10), "About", shown(Dialog::About));
    let about = window
        .visible_dialog()
        .and_downcast::<adw::AboutDialog>()
        .expect("About");
    until(Duration::from_secs(10), "About's Troubleshooting", || {
        pages::show_troubleshooting(&about)
    });
    window.close_dialog();
    // State 13: "Open Result" of the card opens the interrupted run.
    app.activate_action(
        "demo-state",
        Some(&State::INTERRUPTED.number().to_variant()),
    );
    until(Duration::from_secs(30), "state 13 on A", || {
        app.demo_applied() == Some((Machine::Desktop, State::INTERRUPTED))
            && window.test_view().shows_interrupted()
    });
    open(View::Test, Some(PastRun::Interrupted), None);
    until(
        Duration::from_secs(10),
        "the interrupted run's page",
        || window.result_page().is_some(),
    );
    assert!(!window.test_view().shows_interrupted(), "the card went");
    window.show_main_page();
    app.activate_action("demo-state", Some(&State::IDLE.number().to_variant()));
}

/// A past run's page opened through `Window::open_result`: no header card (it has no live run),
/// its run view narrow while the Test view is, and following the Test view's `narrow` after.
fn a_result_page_hides_its_header_and_follows_the_narrow_window(
    app: &Application,
    window: &Window,
) {
    window.show_main_page();
    let view = window.test_view();
    view.set_property("narrow", true);
    let directory = super::pages::result_directory(
        app,
        super::PastRun::CoreByCore,
        State::IDLE,
        Machine::Desktop,
    )
    .expect("the seeded Core by Core");
    window.open_result(directory, || {});
    until(Duration::from_secs(10), "the result page", || {
        window.result_page().is_some()
    });
    let run_view = window.result_page().expect("the result page").run_view();
    assert!(
        !run_view.header_card_shown(),
        "a past run has no header card"
    );
    assert!(run_view.is_narrow(), "narrow as the Test view is");
    view.set_property("narrow", false);
    assert!(!run_view.is_narrow(), "wide again with the Test view");
    view.set_property("narrow", true);
    assert!(run_view.is_narrow(), "narrow again with the Test view");
    view.set_property("narrow", false);
    window.show_main_page();
}

/// Every shortcut of ui.md's table on its action; with a dialog open none acts but Ctrl+. (rule
/// 7); Preferences, Keyboard Shortcuts and About open from their actions.
fn the_shortcuts_act_and_none_while_a_dialog_is_open(app: &Application, window: &Window) {
    for (action, accel) in [
        ("win.start-quick-check", "<Control>Return"),
        ("win.stop-test", "<Control>period"),
        ("win.show-view::test", "<Alt>1"),
        ("win.show-view::sensors", "<Alt>2"),
        ("win.show-view::hardware", "<Alt>3"),
        ("win.show-view::history", "<Alt>4"),
        ("win.copy-hardware", "<Shift><Control>c"),
        ("app.preferences", "<Control>comma"),
        ("app.shortcuts", "<Control>question"),
        ("win.close", "<Control>w"),
        ("app.quit", "<Control>q"),
    ] {
        let accels = app.accels_for_action(action);
        assert!(
            accels.iter().any(|shown| shown == accel),
            "{action}: {accels:?}"
        );
    }
    WidgetExt::activate_action(window, "win.show-view", Some(&"sensors".to_variant()))
        .expect("the view is shown");
    for (dialog, action) in [
        ("preferences", "app.preferences"),
        ("shortcuts", "app.shortcuts"),
        ("about", "app.about"),
    ] {
        app.activate_action(&action[4..], None);
        until(Duration::from_secs(10), dialog, || window.dialog_open());
        let shown = window.visible_dialog().expect("a dialog");
        if dialog == "preferences" {
            assert!(app.preferences().is_some());
        }
        let toast = window.last_toast();
        // None of them acts while the dialog is open.
        for (action, target) in [
            ("show-view", Some("hardware".to_variant())),
            ("copy-hardware", None),
            ("start-quick-check", None),
            ("close", None),
        ] {
            WidgetExt::activate_action(window, &format!("win.{action}"), target.as_ref())
                .expect("the action");
        }
        for action in ["preferences", "shortcuts", "about", "quit"] {
            app.activate_action(action, None);
        }
        // Half a second of the main loop, for anything the actions would have started.
        let start = glib::monotonic_time();
        until(Duration::from_secs(5), "the actions to settle", || {
            glib::monotonic_time() - start > 500_000
        });
        assert_eq!(window.visible_dialog().as_ref(), Some(&shown), "{dialog}");
        assert!(window.is_visible(), "{dialog}: the window stays");
        assert_eq!(window.last_toast(), toast, "{dialog}: nothing copied");
        assert!(!app.stress_run().busy(), "{dialog}: no quick check");
        assert!(!window.shows_view("hardware"), "{dialog}: the view stays");
        shown.close();
        until(Duration::from_secs(10), "the dialog closes", || {
            !window.dialog_open()
        });
    }
    // Alt+3 shows the Hardware view once no dialog is open.
    WidgetExt::activate_action(window, "win.show-view", Some(&"hardware".to_variant()))
        .expect("the view is shown");
    assert!(window.shows_view("hardware"));
}

/// Preferences over the setup page of Core by Core on A: the limit set in the spin row turns the
/// stop on, and the page shows it at once, in the unit chosen (rule 16).
fn preferences_apply_at_once(app: &Application, window: &Window) {
    app.activate_action("demo-machine", Some(&"a".to_variant()));
    app.activate_action("demo-state", Some(&3_u32.to_variant()));
    until(
        Duration::from_secs(30),
        "the setup page of Core by Core",
        || window.setup_page().and_then(|page| page.kind()) == Some(engine::test::Kind::CoreByCore),
    );
    let (page_stop, page_stop_at) = window.setup_page().expect("the setup page").stop_rows();
    assert!(!page_stop.is_active());
    app.activate_action("preferences", None);
    let dialog = app.preferences().expect("Preferences");
    until(
        Duration::from_secs(10),
        "the machine in Preferences",
        || dialog.shows_machine(),
    );
    let (unit, stop, limit, derived) = dialog.rows();
    assert_eq!(stop.title(), "Stop Above a Temperature");
    assert!(!stop.is_active());
    assert!(limit.is_visible(), "shown while the stop is off");
    assert!((limit.value() - 95.0).abs() < f64::EPSILON);
    assert_eq!(
        derived.subtitle().as_deref(),
        Some("Off. Choose a current and a voltage sensor to show their product as power.")
    );
    limit.set_value(90.0);
    assert!(stop.is_active(), "a limit turns the stop on");
    until(
        Duration::from_secs(10),
        "the setup page with the limit",
        || {
            page_stop.is_active()
                && page_stop_at.is_visible()
                && (page_stop_at.value() - 90.0).abs() < f64::EPSILON
        },
    );
    unit.set_selected(1);
    until(
        Duration::from_secs(10),
        "the setup page in Fahrenheit",
        || {
            page_stop_at.title() == "Stop At, °F"
                && (page_stop_at.value() - 194.0).abs() < f64::EPSILON
        },
    );
    assert_eq!(limit.title(), "Stop At, °F");
    assert!((limit.value() - 194.0).abs() < f64::EPSILON);
    // Back as they were, for the checks after this one.
    let settings = gio::Settings::new(crate::config::APP_ID);
    for key in [
        crate::settings::TEMPERATURE_UNIT,
        crate::settings::TEMPERATURE_LIMIT,
        crate::settings::TEMPERATURE_STOP,
    ] {
        settings.reset(key);
    }
    until(Duration::from_secs(10), "the setup page as before", || {
        !page_stop.is_active() && page_stop_at.title() == "Stop At, °C"
    });
    assert!(!stop.is_active() && unit.selected() == 0);
    dialog.close();
    until(Duration::from_secs(10), "Preferences closes", || {
        !window.dialog_open()
    });
}

/// What the clipboard of `window` holds as text, once read.
fn clipboard_text(window: &Window) -> String {
    let read = std::rc::Rc::new(std::cell::RefCell::new(None));
    let clipboard = window.clipboard();
    glib::spawn_future_local(glib::clone!(
        #[strong]
        read,
        async move {
            let text = clipboard.read_text_future().await;
            read.replace(Some(
                text.ok()
                    .flatten()
                    .map_or_else(Default::default, String::from),
            ));
        }
    ));
    until(Duration::from_secs(10), "the clipboard", || {
        read.borrow().is_some()
    });
    read.take().unwrap_or_default()
}

/// The Hardware view on B (ui.md, "Hardware view"): its header button, its rows, and "Copy as
/// Text" from the button and from the menu's action, with the serial numbers only while shown.
fn the_hardware_view_copies_its_text(app: &Application, window: &Window) {
    app.activate_action("demo-machine", Some(&"b".to_variant()));
    until(Duration::from_secs(30), "the machine", || {
        app.conditions()
            .is_some_and(|conditions| conditions.demo_machine() == Some(Machine::HybridLaptop))
            && app.demo_applied().is_some()
    });
    let (view, button) = window.hardware_view();
    assert!(
        !button.is_visible(),
        "the copy button only on the Hardware view"
    );
    WidgetExt::activate_action(window, "win.show-view", Some(&"hardware".to_variant()))
        .expect("the view is shown");
    assert!(button.is_visible());
    until(Duration::from_secs(30), "the Hardware view of B", || {
        view.view().is_some_and(|shown| {
            shown
                .processor
                .iter()
                .any(|row| row.value.text == "13th Gen Intel(R) Core(TM) i7-13700H")
        })
    });
    let copy = |serials: bool| {
        view.set_serials_shown(serials);
        let before = window.last_toast();
        WidgetExt::activate_action(window, "win.copy-hardware", None).expect("the action");
        until(Duration::from_secs(10), "the toast", || {
            let toast = window.last_toast();
            toast != before
                && toast.is_some_and(|toast| {
                    toast.title().as_deref() == Some("Hardware information copied")
                })
        });
        clipboard_text(window)
    };
    let hidden = copy(false);
    assert!(hidden.starts_with("Processor\n  Name: 13th Gen Intel(R) Core(TM) i7-13700H\n"));
    assert!(hidden.contains("    Serial number: Hidden\n"), "{hidden}");
    let shown = copy(true);
    assert!(!shown.contains("Serial number: Hidden"), "{shown}");
    assert!(shown.contains("    Serial number: "), "{shown}");
    view.set_serials_shown(false);
}

/// The Sensors view of `window` once it shows the machine read now, with its last view.
fn sensors_view_of(
    app: &Application,
    window: &Window,
    machine: Machine,
) -> crate::sensors_view_model::SensorsView {
    let view = window.sensors_view();
    // Applying the demo's machine shows the Test view's main page: the Sensors view again.
    until(Duration::from_secs(30), "the machine", || {
        app.conditions()
            .is_some_and(|conditions| conditions.demo_machine() == Some(machine))
            && app.demo_applied().is_some()
    });
    WidgetExt::activate_action(window, "win.show-view", Some(&"sensors".to_variant()))
        .expect("the view is shown");
    until(
        Duration::from_secs(30),
        "the Sensors view of the machine",
        || {
            app.conditions()
                .is_some_and(|conditions| conditions.demo_machine() == Some(machine))
                && view.view().is_some_and(|shown| {
                    shown.has_sensors == (machine != Machine::Virtual)
                        && (machine == Machine::Virtual || !shown.groups.is_empty())
                })
        },
    );
    view.view().expect("a view")
}

/// The range of the pinned graph (ui.md, "Pinned sensors card"): 30 minutes of the demo's 12 min
/// 06 s show what is not recorded, and "5 Minutes" again shows it all.
fn the_pinned_range_switch(view: &crate::widgets::SensorsView, window: &Window) {
    use crate::words::sensors::PinnedRange;
    view.choose_pinned_range("30-minutes");
    until(Duration::from_secs(10), "the range of 30 minutes", || {
        view.view()
            .is_some_and(|shown| shown.pinned_time.range == PinnedRange::ThirtyMinutes)
    });
    let shown = view.view().expect("a view");
    assert!(
        !shown.pinned_time.missing().is_zero(),
        "the demo recorded 12 minutes"
    );
    assert!(
        shown
            .pinned_caption
            .starts_with("The last 30 minutes. Cautes has been open for"),
        "{}",
        shown.pinned_caption
    );
    // The longer caption lays the card out again: let a frame or two draw before the shot.
    let context = glib::MainContext::default();
    for _ in 0..50 {
        context.iteration(false);
        std::thread::sleep(Duration::from_millis(10));
    }
    shoot(window, "sensors-a-30-minutes");
    view.choose_pinned_range("5-minutes");
    until(Duration::from_secs(10), "the range of 5 minutes", || {
        view.view()
            .is_some_and(|shown| shown.pinned_time.range == PinnedRange::FiveMinutes)
    });
}

/// The Sensors view on A (ui.md, "Sensors view"): the default pins, pinning, hiding with Undo,
/// renaming and restoring, the fans at zero, the hidden sensors shown, and the reset; then the
/// machines without derived power and without sensors.
fn the_sensors_view_pins_hides_renames_and_resets(app: &Application, window: &Window) {
    app.activate_action("demo-machine", Some(&"a".to_variant()));
    app.activate_action("demo-state", Some(&1_u32.to_variant()));
    window.present();
    WidgetExt::activate_action(window, "win.show-view", Some(&"sensors".to_variant()))
        .expect("the view is shown");
    let view = window.sensors_view();
    let shown = sensors_view_of(app, window, Machine::Desktop);
    let titles = |shown: &crate::sensors_view_model::SensorsView| -> Vec<String> {
        shown
            .pinned
            .iter()
            .map(|panel| panel.title.clone())
            .collect()
    };
    // The default pins of A.
    until(Duration::from_secs(10), "the default pins", || {
        view.view().is_some_and(|shown| shown.pinned.len() == 2)
    });
    let shown = view.view().unwrap_or(shown);
    assert!(
        titles(&shown)[0].starts_with("Water In · Motherboard"),
        "{:?}",
        titles(&shown)
    );
    assert!(!shown.hint);
    assert!(shown.processor.offer_derived, "A offers derived power");
    shoot(window, "sensors-a");
    // The groups, for the hands-on check.
    let scrolled = view
        .child()
        .and_downcast::<gtk::Stack>()
        .and_then(|pages| pages.child_by_name("content"))
        .and_downcast::<gtk::ScrolledWindow>()
        .expect("the view scrolls");
    scrolled.vadjustment().set_value(1250.0);
    shoot(window, "sensors-a-groups");
    scrolled.vadjustment().set_value(2350.0);
    shoot(window, "sensors-a-board");
    scrolled.vadjustment().set_value(0.0);

    // Pinning adds at the end; the toggle again removes it.
    let index = |name: &str| {
        view.row_index(name)
            .unwrap_or_else(|| panic!("a row {name}"))
    };
    view.activate_action("sensors.pin", Some(&index("Tctl").to_variant()))
        .expect("pinned");
    let shown = view.view().expect("a view");
    assert_eq!(shown.pinned.len(), 3);
    assert!(titles(&shown)[2].starts_with("Tctl · Processor"));
    view.activate_action("sensors.pin", Some(&index("Tctl").to_variant()))
        .expect("unpinned");
    assert_eq!(view.view().expect("a view").pinned.len(), 2);
    the_pinned_range_switch(&view, window);

    hiding_and_renaming_on_a(window);
    the_derived_power_dialog_sets_up_and_turns_off(app, window);

    // The fans at zero, shown and hidden again.
    let zero = |shown: &crate::sensors_view_model::SensorsView| {
        shown
            .groups
            .iter()
            .find_map(|group| group.zero.clone().map(|zero| (group.key.clone(), zero)))
            .expect("fans at zero")
    };
    let (key, closed) = zero(&view.view().expect("a view"));
    assert!(!closed.open && closed.rows.is_empty());
    view.activate_action("sensors.toggle-fans", Some(&key.to_variant()))
        .expect("shown");
    let (_, open) = zero(&view.view().expect("a view"));
    assert!(open.open && !open.rows.is_empty());
    view.activate_action("sensors.toggle-fans", Some(&key.to_variant()))
        .expect("hidden");

    // The reset, once the demo's history is in the feed.
    let feed = app.conditions().expect("the conditions").sensor_feed();
    until(Duration::from_secs(30), "the demo's history", || {
        feed.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .latest()
            .is_some()
    });
    WidgetExt::activate_action(window, "win.reset-statistics", None).expect("reset");
    assert_eq!(
        window.last_toast().expect("a toast").title().as_deref(),
        Some("Statistics reset")
    );
    until(
        Duration::from_secs(10),
        "the caption after the reset",
        || {
            view.view()
                .is_some_and(|shown| shown.statistics.contains("since you reset them"))
        },
    );

    the_sensors_view_of_the_other_machines(app, window);
}

/// The Derived Power dialog on A (ui.md, "The dialog"): opened without a setup it has no "Turn
/// Off"; "Use This Pair" sets the pair up, the derived group comes first and the dialog opens again
/// with "Turn Off", which turns it off.
fn the_derived_power_dialog_sets_up_and_turns_off(app: &Application, window: &Window) {
    let view = window.sensors_view();
    let dialog = || {
        WidgetExt::activate_action(window, "win.derived-power", None).expect("the action");
        until(Duration::from_secs(10), "the Derived Power dialog", || {
            window
                .visible_dialog()
                .and_downcast::<crate::widgets::DerivedPowerDialog>()
                .is_some()
        });
        window
            .visible_dialog()
            .and_downcast::<crate::widgets::DerivedPowerDialog>()
            .expect("the dialog")
    };
    let open = dialog();
    assert!(!open.offers_turn_off());
    until(Duration::from_secs(10), "derived power now", || {
        open.now_text().contains(" W  =  ")
    });
    shoot(window, "derived-power-dialog");
    // The second "CPU Core Voltage", in11.
    open.choose(0, 11);
    open.press(true);
    assert_eq!(
        window.last_toast().expect("a toast").title().as_deref(),
        Some("Derived power set up")
    );
    assert!(window.visible_dialog().is_none(), "the dialog closes");
    assert!(
        app.sensor_settings().is_some_and(|settings| settings
            .derived()
            .is_some_and(|pair| pair.voltage.channel == "in11")),
        "{:?}",
        app.sensor_settings()
    );
    until(Duration::from_secs(10), "the derived group", || {
        view.view().is_some_and(|shown| {
            !shown.processor.offer_derived
                && shown
                    .groups
                    .first()
                    .is_some_and(|group| group.key == "derived")
        })
    });
    let open = dialog();
    assert!(open.offers_turn_off());
    open.press(false);
    assert_eq!(
        window.last_toast().expect("a toast").title().as_deref(),
        Some("Derived power turned off")
    );
    assert!(
        app.sensor_settings()
            .is_some_and(|settings| settings.derived().is_none())
    );
}

/// Hiding with Undo, the hidden sensors shown, renaming and restoring the name, on A.
fn hiding_and_renaming_on_a(window: &Window) {
    let view = window.sensors_view();
    let index = |name: &str| {
        view.row_index(name)
            .unwrap_or_else(|| panic!("a row {name}"))
    };
    let titles = |shown: &crate::sensors_view_model::SensorsView| -> Vec<String> {
        shown
            .pinned
            .iter()
            .map(|panel| panel.title.clone())
            .collect()
    };
    // Hiding a pinned sensor unpins it; Undo shows it again and pins it at the end.
    view.activate_action("sensors.hide", Some(&index("Water In").to_variant()))
        .expect("hidden");
    let toast = window.last_toast().expect("a toast");
    assert_eq!(toast.title().as_deref(), Some("Sensor hidden and unpinned"));
    let shown = view.view().expect("a view");
    assert_eq!(
        shown.hidden.as_deref(),
        Some("1 sensor is hidden. Show it with the button in the header bar.")
    );
    assert_eq!(shown.pinned.len(), 1);
    assert!(view.row_index("Water In").is_none(), "the row is gone");
    toast.emit_by_name::<()>("button-clicked", &[]);
    let shown = view.view().expect("a view");
    assert!(shown.hidden.is_none());
    assert!(
        titles(&shown)[1].starts_with("Water In"),
        "{:?}",
        titles(&shown)
    );

    // Shown hidden sensors are dimmed, and their menu shows them again without a toast.
    view.activate_action("sensors.hide", Some(&index("Water Out").to_variant()))
        .expect("hidden");
    view.set_show_hidden(true);
    let shown = view.view().expect("a view");
    assert!(
        shown.hidden.is_none(),
        "no caption while hidden sensors are shown"
    );
    let row = shown
        .groups
        .iter()
        .flat_map(|group| &group.rows)
        .find(|row| row.name == "Water Out")
        .expect("the hidden row, shown");
    assert!(row.hidden);
    view.activate_action("sensors.hide", Some(&index("Water Out").to_variant()))
        .expect("shown");
    view.set_show_hidden(false);
    assert!(view.view().expect("a view").hidden.is_none());

    // Renaming, then restoring the name.
    view.activate_action("sensors.rename", Some(&index("Water In").to_variant()))
        .expect("the dialog");
    until(Duration::from_secs(10), "the rename dialog", || {
        window.visible_dialog().is_some()
    });
    let dialog = window
        .visible_dialog()
        .and_downcast::<adw::AlertDialog>()
        .expect("the rename dialog");
    let entry = dialog
        .extra_child()
        .and_downcast::<gtk::Entry>()
        .expect("the name's entry");
    assert_eq!(entry.text().as_str(), "Water In");
    entry.set_text("  Loop  ");
    // A click on a response emits it and closes the alert.
    dialog.emit_by_name::<()>("response", &[&"rename"]);
    dialog.close();
    until(Duration::from_secs(10), "the dialog to close", || {
        window.visible_dialog().is_none()
    });
    let row = view
        .view()
        .expect("a view")
        .groups
        .iter()
        .flat_map(|group| group.rows.clone())
        .find(|row| row.name == "Loop")
        .expect("the renamed row");
    assert!(
        row.subtitle.starts_with("Renamed from “Water In”"),
        "{}",
        row.subtitle
    );
    view.activate_action("sensors.restore-name", Some(&index("Loop").to_variant()))
        .expect("restored");
    assert!(view.row_index("Water In").is_some());
}

/// The Sensors view where derived power is not offered: D measures its power, E has no sensors
/// (the empty state), B's currents are its battery's.
fn the_sensors_view_of_the_other_machines(app: &Application, window: &Window) {
    app.activate_action("demo-machine", Some(&"d".to_variant()));
    let shown = sensors_view_of(app, window, Machine::Workstation);
    assert!(
        !shown.processor.offer_derived,
        "{:?}",
        shown
            .groups
            .iter()
            .map(|group| &group.title)
            .collect::<Vec<_>>()
    );
    assert!(shown.hint, "D has no default pin");
    shoot(window, "sensors-d");
    app.activate_action("demo-machine", Some(&"e".to_variant()));
    let shown = sensors_view_of(app, window, Machine::Virtual);
    assert!(shown.groups.is_empty() && shown.pinned.is_empty() && !shown.hint);
    shoot(window, "sensors-e");
    app.activate_action("demo-machine", Some(&"b".to_variant()));
    sensors_view_of(app, window, Machine::HybridLaptop);
    shoot(window, "sensors-b");
    WidgetExt::activate_action(window, "win.show-view", Some(&"test".to_variant()))
        .expect("the Test view");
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

/// Saves the window as `{name}.png` into `CAUTES_CHECK_SHOTS`, when it names a directory: the
/// shots of the hands-on check.
fn shoot(window: &Window, name: &str) {
    let Some(dir) = env::var_os("CAUTES_CHECK_SHOTS") else {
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
        "a skipped CPU does not count as pressed"
    );
    let tested = dialog.cell(33).expect("the cell of CPU 33");
    assert_eq!(
        tested.tooltip_text().as_deref(),
        Some("CPU 33 · Core 1, first thread · Tested")
    );
    assert!(tested.is_active(), "a tested CPU counts as pressed");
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
    if env::var_os("CAUTES_CHECK_SHOTS").is_some() {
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

    // "4 · Warnings before the start": All Cores, Power Saver on and A loaded.
    app.activate_action("demo-state", Some(&5_u32.to_variant()));
    until(Duration::from_secs(30), "the warnings on A", || {
        window.setup_page().is_some_and(|page| {
            page.kind() == Some(engine::test::Kind::AllCores) && !page.warning_titles().is_empty()
        })
    });
    let page = window.setup_page().expect("the setup page");
    assert_eq!(
        page.warning_titles(),
        [
            "Power Saver mode is on",
            "Something else is using the processor"
        ]
    );
    assert!(page.can_start(), "the warnings do not stop a start");
    // A start in the demo never runs this host's engines: it plays a script of the test.
    WidgetExt::activate_action(&page, "setup.start", None).expect("Start");
    let view = window.test_view();
    let prepared = std::cell::RefCell::new(None);
    until(Duration::from_secs(20), "the start prepared", || {
        prepared.replace(view.take_prepared());
        prepared.borrow().is_some()
    });
    until(Duration::from_secs(20), "the scripted run", || {
        app.stress_run().lifecycle() == crate::run::Lifecycle::Live
    });
    assert_eq!(app.stress_run().title(), "All Cores");
    assert!(app.demo_playing().is_some(), "a demo start ran a session");
    assert!(
        window.shows_base(),
        "a start shows the run on the Test view's main page, the setup page popped"
    );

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
    assert!(!page.can_start(), "nor its action");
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
    if env::var_os("CAUTES_CHECK_SHOTS").is_none() {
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

/// Waits until the sequence page on top is the one named `name`.
fn sequence_page(window: &Window, name: &str) -> crate::widgets::SequencePage {
    until(Duration::from_secs(10), "the sequence page", || {
        window
            .sequence_page()
            .is_some_and(|page| page.title() == name)
    });
    window.sequence_page().expect("the sequence page")
}

/// The titles of the steps of `page`.
fn step_titles(page: &crate::widgets::SequencePage) -> Vec<String> {
    page.step_texts()
        .into_iter()
        .map(|(title, _)| title)
        .collect()
}

/// The sequence page (ui.md 1436 to 1520): state 4 shows "Curve Tuning" with its skipped step
/// on E; on A a new sequence is edited through "Add Step", the step menu, a drop, a step's options
/// and its name, which is settled when the page is left; a built-in sequence is read-only; and
/// "Delete Sequence" returns to the main page.
fn the_sequence_page_follows_its_edits(app: &Application, window: &Window) {
    app.activate_action("demo-machine", Some(&"e".to_variant()));
    app.activate_action("demo-state", Some(&4_u32.to_variant()));
    until(Duration::from_secs(30), "Curve Tuning on E", || {
        app.conditions()
            .is_some_and(|conditions| conditions.demo_machine() == Some(Machine::Virtual))
            && window
                .sequence_page()
                .is_some_and(|page| page.title() == "Curve Tuning")
    });
    let page = window.sequence_page().expect("the sequence page");
    assert!(page.editable());
    assert!(page.can_start());
    assert!(
        page.total()
            .ends_with(" in all, 2 times through. One step is skipped on this machine."),
        "{}",
        page.total()
    );
    assert_eq!(
        page.step_texts()[2],
        (
            "Processor Diagnostic".to_owned(),
            "Not available on this machine: skipped".to_owned()
        )
    );
    shoot(window, "sequence-e");
    // The Processor Diagnostic alone runs nothing on E: no Start.
    until(Duration::from_secs(10), "the Diagnostic alone", || {
        let titles = step_titles(&page);
        match titles
            .iter()
            .position(|title| title != "Processor Diagnostic")
        {
            Some(other) => {
                assert!(page.step_action(other, "remove"), "{titles:?}");
                false
            }
            None => true,
        }
    });
    assert!(
        !page.can_start(),
        "no Start for a sequence that runs nothing here"
    );
    let file = a_new_sequence_is_edited(app, window);
    a_built_in_sequence_is_read_only_and_a_page_deletes(window, &file);
}

/// On A, "New Sequence" opens its page, which edits the steps and settles the name when left.
fn a_new_sequence_is_edited(app: &Application, window: &Window) -> std::path::PathBuf {
    app.activate_action("demo-machine", Some(&"a".to_variant()));
    app.activate_action("demo-state", Some(&2_u32.to_variant()));
    let view = window.test_view();
    until(Duration::from_secs(30), "the main page on A", || {
        app.conditions()
            .is_some_and(|conditions| conditions.demo_machine() == Some(Machine::Desktop))
            && window.shows_base()
            && settled(app, &view)
    });
    WidgetExt::activate_action(&view, "test.new-sequence", None).expect("New Sequence");
    let page = sequence_page(window, "New Sequence");
    let file = page.file().expect("the user's own");
    assert_eq!(step_titles(&page), ["All Cores"]);
    let add = |kind| {
        let index = crate::test_view_model::kind_index(kind);
        WidgetExt::activate_action(&page, &format!("add.kind-{index}"), None).expect("Add Step");
    };
    add(engine::test::Kind::Memory);
    add(engine::test::Kind::Cooling);
    assert_eq!(step_titles(&page), ["All Cores", "Memory", "Cooling"]);

    // The keyboard's way: "Move Up" in the step's menu, the focus following the step.
    assert!(page.step_action(1, "move-up"));
    until(Duration::from_secs(5), "the step moved up", || {
        step_titles(&page) == ["Memory", "All Cores", "Cooling"]
    });
    let menu = page.step_menu(0).expect("the menu of the first step");
    assert!(
        gtk::prelude::RootExt::focus(window).is_some_and(|focus| focus.is_ancestor(&menu)),
        "the focus follows the step"
    );
    // A drop of the last step in front of the first.
    page.drop_for_check(2, 0);
    assert_eq!(step_titles(&page), ["Cooling", "Memory", "All Cores"]);
    assert!(page.step_action(0, "remove"));
    until(Duration::from_secs(5), "the step removed", || {
        step_titles(&page) == ["Memory", "All Cores"]
    });
    shoot(window, "sequence-a-edited");

    // A step's options: changes are stored at once, and the page is not left meanwhile.
    let caption = page.step_texts()[1].1.clone();
    assert!(page.step_action(1, "options"));
    until(Duration::from_secs(5), "the step's setup page", || {
        window.setup_page().and_then(|step| step.kind()) == Some(engine::test::Kind::AllCores)
    });
    let step = window.setup_page().expect("the step's page");
    assert!(!step.shows_start(), "no Start in step mode");
    let run = step.run_row();
    let count = run.model().map_or(1, |model| model.n_items());
    run.set_selected((run.selected() + 1) % count);
    window.pop_page();
    let page = sequence_page(window, "New Sequence");
    assert_ne!(page.step_texts()[1].1, caption, "the step took its options");

    // A name another sequence has is numbered when the page is left (rule 19).
    page.name_row().set_text("Quick Check");
    assert_eq!(page.title(), "Quick Check", "the title follows the name");
    window.show_base();
    until(
        Duration::from_secs(10),
        "the name settled and saved",
        || {
            if settled(app, &view)
                && !view
                    .sequence_targets()
                    .iter()
                    .any(|(name, _)| name == "Quick Check (2)")
            {
                view.refresh();
            }
            engine::sequence::file::load(&file).is_ok_and(|sequence| {
                sequence.name() == "Quick Check (2)" && sequence.steps().len() == 2
            }) && view
                .sequence_targets()
                .iter()
                .any(|(name, _)| name == "Quick Check (2)")
        },
    );

    file
}

/// A built-in sequence is read-only, and "Delete Sequence" removes the user's `file` and returns to
/// the main page.
fn a_built_in_sequence_is_read_only_and_a_page_deletes(window: &Window, file: &std::path::Path) {
    let view = window.test_view();
    // A built-in sequence is shown, never edited.
    view.open_sequence("built-in:overnight");
    let built_in = sequence_page(window, "Overnight");
    assert!(!built_in.editable());
    assert!(built_in.step_menu(0).is_none());
    assert_eq!(built_in.step_texts().len(), 4);
    shoot(window, "sequence-built-in");
    window.show_base();
    // The third built-in, M7.5's: three steps, the first under "Load and Idle".
    until(Duration::from_secs(5), "the main page", || {
        window.shows_base()
    });
    view.open_sequence("built-in:undervolt-check");
    let undervolt = sequence_page(window, "Undervolt Check");
    assert!(!undervolt.editable());
    let steps = undervolt.step_texts();
    assert_eq!(steps.len(), 3);
    assert!(steps[0].1.contains("per core, load and idle"), "{steps:?}");
    window.show_base();

    // "Delete Sequence" from the page.
    let target = crate::test_view_model::SequenceId::File(file.to_path_buf()).to_target();
    until(Duration::from_secs(5), "the main page", || {
        window.shows_base()
    });
    view.open_sequence(&target);
    let page = sequence_page(window, "Quick Check (2)");
    WidgetExt::activate_action(&page, "sequence.delete", None).expect("Delete Sequence");
    until(Duration::from_secs(5), "the alert", || {
        window.visible_dialog().is_some()
    });
    let alert = window
        .visible_dialog()
        .and_downcast::<adw::AlertDialog>()
        .expect("the alert \"Delete a sequence\"");
    alert.emit_by_name::<()>("response", &[&"delete"]);
    alert.close();
    until(Duration::from_secs(10), "the sequence deleted", || {
        window.shows_base()
            && !file.exists()
            && window
                .last_toast()
                .is_some_and(|toast| toast.title().as_deref() == Some("Sequence deleted"))
    });
    // Nothing writes the deleted sequence back, also after the queue's delay.
    let context = glib::MainContext::default();
    for _ in 0..80 {
        context.iteration(false);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!file.exists(), "the deleted sequence stays deleted");
}

/// Iterates the default context for `time`.
#[expect(
    clippy::disallowed_methods,
    reason = "a test's own wait, not the code's time"
)]
fn pass(time: Duration) {
    let context = glib::MainContext::default();
    let deadline = Instant::now() + time;
    while Instant::now() < deadline {
        context.iteration(false);
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A record of `info` started at `started_unix_ms`, titled `title`, written into `runs` by a
/// recorder the application does not know of, as `cautes run` in another process would: live until
/// `finish` is called on what this returns.
fn foreign_record(
    runs: &std::path::Path,
    info: &engine::record::RunInfo,
    title: &str,
    started_unix_ms: u64,
) -> engine::record::Recorder {
    let info = engine::record::RunInfo {
        title: title.to_owned(),
        started_unix_ms,
        ..info.clone()
    };
    let mut recorder =
        engine::record::Recorder::create(runs, &info, &engine::record::RunPrivate::default())
            .expect("the record is created");
    recorder.record(&engine::supervisor::RunEvent {
        generation: 1,
        at: Duration::ZERO,
        kind: engine::supervisor::EventKind::Started,
    });
    recorder
}

/// Ends the run of `recorder` as stopped by the user, and saves it.
fn end_foreign(mut recorder: engine::record::Recorder) {
    for (second, kind) in [
        (
            5,
            engine::supervisor::EventKind::Stopping(engine::supervisor::StopReason::User),
        ),
        (6, engine::supervisor::EventKind::Finished),
    ] {
        recorder.record(&engine::supervisor::RunEvent {
            generation: 1,
            at: Duration::from_secs(second),
            kind,
        });
    }
    recorder
        .finish(engine::record::SAVE_BOUND)
        .saved
        .expect("the result is saved");
}

/// The titles the History view shows, in its order.
fn titles(view: &crate::widgets::HistoryView) -> Vec<String> {
    view.shown().into_iter().map(|row| row.title).collect()
}

/// Whether `values` are in order, ascending or descending.
fn ordered<T: PartialOrd>(values: &[T], ascending: bool) -> bool {
    values.windows(2).all(|pair| {
        if ascending {
            pair[0] <= pair[1]
        } else {
            pair[0] >= pair[1]
        }
    })
}

#[test]
#[ignore = "needs a display, the schema and the resources of _build: scripts/demo-check.sh runs it"]
fn the_history_lists_sorts_follows_and_clears() {
    use crate::history_model::{Column, Sort};
    let resources =
        env::var_os("CAUTES_TEST_RESOURCES").expect("CAUTES_TEST_RESOURCES names the bundle");
    gio::resources_register(&gio::Resource::load(resources).expect("the bundle loads"));
    let args = Args {
        machine: Machine::Desktop,
        state: State::IDLE,
        ..Args::default()
    };
    let session = super::prepare(args, env::var_os("GSETTINGS_BACKEND").as_deref())
        .expect("the demo is prepared");
    let root = super::load(&session.recording(Machine::Desktop)).expect("A loads");
    let app = Application::demo(session, root, None);
    app.register(None::<&gio::Cancellable>)
        .expect("the application registers");
    let window = Window::new(&app);
    window.present();
    window.show_view("history");
    let (view, sort_button) = window.history_view();
    // A's five seeded runs, newest first (ui.md, "Seeded runs in the prototype").
    until(Duration::from_secs(30), "A's history", || {
        app.demo_applied() == Some((Machine::Desktop, State::IDLE)) && view.shown().len() == 5
    });
    assert!(sort_button.is_visible() && sort_button.is_sensitive());
    assert_eq!(view.sort(), Sort::default());
    let started: Vec<u64> = view.shown().iter().map(|row| row.started_unix_ms).collect();
    assert!(ordered(&started, false), "{started:?}");
    assert_eq!(view.caption(), "5 runs on this machine, kept forever.");
    the_history_sorts(&window, &view, &sort_button);
    // The narrow layout: the run and its verdict, the rest under the title.
    view.set_narrow(true);
    assert_eq!(view.visible_columns(), [Column::Title, Column::Verdict]);
    view.set_narrow(false);
    assert_eq!(view.visible_columns(), Column::ALL);
    // "Keep Runs" changes the caption.
    let settings = gio::Settings::new(crate::config::APP_ID);
    crate::settings::set_keep_runs(&settings, engine::record::Keep::Year).expect("writable");
    until(Duration::from_secs(5), "the caption of a year", || {
        view.caption() == "5 runs on this machine, kept for a year."
    });
    crate::settings::set_keep_runs(&settings, engine::record::Keep::Forever).expect("writable");
    the_history_follows_its_records(&app, &window, &view);
    the_history_clears(&app, &window, &view, &sort_button);
    window.destroy();
}

/// The History view's headers and sort menu: each key both ways (ui.md, "Sorting").
fn the_history_sorts(
    window: &Window,
    view: &crate::widgets::HistoryView,
    sort_button: &gtk::MenuButton,
) {
    use crate::history_model::{Column, Direction, Sort};
    // The headers: another column starts ascending, the sorted one reverses, Date starts newest
    // first.
    view.click_header(Column::Title);
    assert_eq!(
        view.sort(),
        Sort {
            column: Column::Title,
            direction: Direction::Ascending
        }
    );
    assert!(ordered(&titles(view), true), "{:?}", titles(view));
    assert_eq!(
        sort_button.icon_name().as_deref(),
        Some("view-sort-ascending-symbolic")
    );
    view.click_header(Column::Title);
    assert!(ordered(&titles(view), false), "{:?}", titles(view));
    view.click_header(Column::Duration);
    let durations: Vec<Duration> = view.shown().iter().map(|row| row.duration).collect();
    assert!(ordered(&durations, true), "{durations:?}");
    view.click_header(Column::Verdict);
    let words: Vec<String> = view
        .shown()
        .into_iter()
        .map(|row| row.verdict_word)
        .collect();
    assert_eq!(words.first().map(String::as_str), Some("Passed"));
    assert_eq!(words.last().map(String::as_str), Some("Failed"));
    view.click_header(Column::Errors);
    let errors: Vec<u64> = view.shown().iter().map(|row| row.errors).collect();
    assert!(ordered(&errors, true), "{errors:?}");
    view.click_header(Column::Date);
    assert_eq!(view.sort(), Sort::default());
    assert_eq!(
        sort_button.icon_name().as_deref(),
        Some("view-sort-descending-symbolic")
    );
    // The menu: a column keeps the direction of the sorted one only when it is that column.
    WidgetExt::activate_action(window, "history.sort-column", Some(&"errors".to_variant()))
        .expect("Errors");
    assert_eq!(
        view.sort(),
        Sort {
            column: Column::Errors,
            direction: Direction::Ascending
        }
    );
    WidgetExt::activate_action(
        window,
        "history.sort-direction",
        Some(&"descending".to_variant()),
    )
    .expect("Descending");
    let errors: Vec<u64> = view.shown().iter().map(|row| row.errors).collect();
    assert!(ordered(&errors, false), "{errors:?}");
    WidgetExt::activate_action(window, "history.sort-column", Some(&"date".to_variant()))
        .expect("Date");
    assert_eq!(view.sort(), Sort::default());
}

/// A record written into `runs/` while the window is open appears; one still live does not, until
/// it ends in the other process; activating a run opens its page.
fn the_history_follows_its_records(
    app: &Application,
    window: &Window,
    view: &crate::widgets::HistoryView,
) {
    // A record written into runs/ while the window is open appears; one still live does not,
    // until it ends in the other process.
    let runs = app.paths().runs.clone();
    let (_, seeded) = records(app).into_iter().next().expect("a seeded record");
    let now = u64::try_from(crate::time::now().as_millisecond()).expect("after 1970");
    end_foreign(foreign_record(
        &runs,
        &seeded.info,
        "Written Elsewhere",
        now,
    ));
    until(
        Duration::from_secs(10),
        "the record written elsewhere",
        || titles(view).contains(&"Written Elsewhere".to_owned()),
    );
    let live = foreign_record(&runs, &seeded.info, "Running Elsewhere", now + 1_000);
    pass(Duration::from_secs(2));
    assert!(
        !titles(view).contains(&"Running Elsewhere".to_owned()),
        "a live run is not listed"
    );
    end_foreign(live);
    until(
        Duration::from_secs(15),
        "the run that ended elsewhere",
        || {
            view.shown()
                .iter()
                .any(|row| row.title == "Running Elsewhere" && row.verdict_word == "Stopped")
        },
    );
    // Activating a run opens its page.
    view.activate_run(0);
    until(Duration::from_secs(10), "the result page", || {
        window.result_page().is_some()
    });
    window.show_main_page();
}

/// "Clear History…" in Preferences: the alert, then the empty state and the toast.
fn the_history_clears(
    app: &Application,
    window: &Window,
    view: &crate::widgets::HistoryView,
    sort_button: &gtk::MenuButton,
) {
    // A finished run in the Test view whose writer still holds its lease: "Clear History" keeps
    // it, the Test view still shows it, and the toast says so (rule 49).
    app.activate_action("demo-state", Some(&State::PASSED.number().to_variant()));
    let run = app.stress_run().clone();
    until(Duration::from_secs(60), "the run of state 9 ended", || {
        app.demo_applied() == Some((Machine::Desktop, State::PASSED))
            && run.lifecycle() == Lifecycle::Ended
            && window.test_view().shows_run_completely()
    });
    let Some(crate::run::End::Finished { directory, .. }) = run.end() else {
        panic!("the run's record");
    };
    let lease = std::fs::File::open(directory.join("writer.lock")).expect("the writer's lease");
    lease
        .lock()
        .expect("the lease taken, as a writer still saving holds it");
    window.clear_history();
    until(Duration::from_secs(5), "the alert", || {
        window.visible_dialog().is_some()
    });
    let alert = window
        .visible_dialog()
        .and_downcast::<adw::AlertDialog>()
        .expect("the alert \"Clear the History?\"");
    alert.emit_by_name::<()>("response", &[&"clear"]);
    alert.close();
    until(
        Duration::from_secs(10),
        "the history cleared but the run kept",
        || {
            window
                .last_toast()
                .and_then(|toast| toast.title())
                .is_some_and(|title| title == "History cleared, except a run still being saved")
        },
    );
    assert!(directory.exists(), "the record kept");
    assert!(
        window.test_view().shows_run_completely(),
        "the Test view still shows the run"
    );
    drop(lease);
    window.show_view("history");
    until(
        Duration::from_secs(15),
        "the kept run listed once saved",
        || view.shown().len() == 1,
    );
    // "Clear History…" in Preferences: the alert, then the empty state and the toast.
    app.activate_action("preferences", None);
    let preferences = app.preferences().expect("Preferences");
    let (_, clear) = preferences.history_rows();
    clear.emit_by_name::<()>("activated", &[]);
    until(Duration::from_secs(5), "the alert", || {
        window.visible_dialog().is_some()
    });
    let alert = window
        .visible_dialog()
        .and_downcast::<adw::AlertDialog>()
        .expect("the alert \"Clear the History?\"");
    assert_eq!(alert.heading().as_deref(), Some("Clear the History?"));
    alert.emit_by_name::<()>("response", &[&"clear"]);
    alert.close();
    until(Duration::from_secs(10), "the history cleared", || {
        view.is_empty()
            && !sort_button.is_sensitive()
            && window
                .last_toast()
                .and_then(|toast| toast.title())
                .is_some_and(|title| title == "History cleared")
    });
}

#[test]
#[ignore = "needs a display, the schema and the resources of _build: scripts/demo-check.sh runs it"]
fn a_first_launch_without_runs_lists_a_run_that_ends_elsewhere() {
    let resources =
        env::var_os("CAUTES_TEST_RESOURCES").expect("CAUTES_TEST_RESOURCES names the bundle");
    gio::resources_register(&gio::Resource::load(resources).expect("the bundle loads"));
    let args = Args {
        machine: Machine::Desktop,
        state: State::FIRST_START,
        ..Args::default()
    };
    let session = super::prepare(args, env::var_os("GSETTINGS_BACKEND").as_deref())
        .expect("the demo is prepared");
    let runs = session.paths().runs;
    match std::fs::remove_dir_all(&runs) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => panic!("{}: {error}", runs.display()),
    }
    let root = super::load(&session.recording(Machine::Desktop)).expect("A loads");
    let app = Application::demo(session, root, None);
    app.register(None::<&gio::Cancellable>)
        .expect("the application registers");
    let window = Window::new(&app);
    window.present();
    window.show_view("history");
    let (view, sort_button) = window.history_view();
    until(Duration::from_secs(30), "the empty history", || {
        app.demo_applied() == Some((Machine::Desktop, State::FIRST_START))
            && app
                .history()
                .is_some_and(|history| history.is_loaded() && !history.is_reading())
            && view.is_empty()
    });
    assert!(runs.is_dir(), "runs/ made at start");
    assert!(!sort_button.is_sensitive());
    let info: engine::record::RunInfo = serde_json::from_str(
        &std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("engine/tests/testdata/records/m3-harness/run.json"),
        )
        .expect("the M3 record"),
    )
    .expect("its run.json");
    let now = u64::try_from(crate::time::now().as_millisecond()).expect("after 1970");
    let live = foreign_record(&runs, &info, "Running Elsewhere", now);
    pass(Duration::from_secs(2));
    assert!(view.is_empty(), "a live run is not listed");
    end_foreign(live);
    until(
        Duration::from_secs(15),
        "the run that ended elsewhere",
        || {
            view.shown()
                .iter()
                .any(|row| row.title == "Running Elsewhere" && row.verdict_word == "Stopped")
        },
    );
    assert!(sort_button.is_sensitive());
    window.destroy();
}

/// The records in the demo's history, loaded: each must load.
fn records(app: &Application) -> Vec<(std::path::PathBuf, engine::record::Loaded)> {
    std::fs::read_dir(&app.paths().runs)
        .expect("the runs")
        .map(|entry| entry.expect("an entry"))
        .filter(|entry| engine::record::is_run_name(&entry.file_name().to_string_lossy()))
        .map(|entry| {
            let directory = entry.path();
            let loaded = engine::record::load(&directory)
                .unwrap_or_else(|error| panic!("{}: {error}", directory.display()));
            (directory, loaded)
        })
        .collect()
}

#[test]
#[ignore = "needs a display, the schema and the resources of _build: scripts/demo-check.sh runs it"]
fn the_cpu_map_follows_the_run_and_draws_in_time() {
    let resources =
        env::var_os("CAUTES_TEST_RESOURCES").expect("CAUTES_TEST_RESOURCES names the bundle");
    gio::resources_register(&gio::Resource::load(resources).expect("the bundle loads"));
    let args = Args {
        machine: Machine::Workstation,
        state: State::new(7).expect("state 6"),
        ..Args::default()
    };
    let session = super::prepare(args, env::var_os("GSETTINGS_BACKEND").as_deref())
        .expect("the demo is prepared");
    let root = super::load(&session.recording(Machine::Workstation)).expect("D loads");
    let app = Application::demo(session, root, None);
    app.register(None::<&gio::Cancellable>)
        .expect("the application registers");
    let window = Window::new(&app);
    window.present();
    let run = app.stress_run().clone();
    let view = window.test_view();
    let map = view.run_view().map();
    until(Duration::from_secs(30), "the map of state 6 on D", || {
        at(&app, Machine::Workstation, 7)
            && run.lifecycle() == Lifecycle::Live
            && view.shows_run_completely()
            && window.is_mapped()
    });
    // D has clocks and no temperature per core: four choices, "Temperature" refused with a toast.
    let switch = map.switch();
    assert_eq!(switch.n_toggles(), 4);
    assert_eq!(switch.active_name().as_deref(), Some("clock"));
    switch.set_active_name(Some("temperature"));
    assert_eq!(switch.active_name().as_deref(), Some("clock"));
    let toast = window.last_toast().and_then(|toast| toast.title());
    assert_eq!(
        toast.as_deref(),
        Some("No temperature per core on this processor")
    );
    // A cell tells its CPU, core, thread and state; the small form shows only its shape.
    let cell = map.cell(64).expect("CPU 64");
    let tooltip = cell.tooltip_text().unwrap_or_default();
    assert!(
        tooltip.starts_with("CPU 64 · Core 0, second thread · Running"),
        "{tooltip}"
    );
    shoot(&window, "map-d-running");
    // D's package card: no limit reported or set, its power meter; no memory card in All Cores.
    let package = view
        .run_view()
        .package_card()
        .card()
        .expect("the package card");
    assert_eq!(
        package.sentence.as_deref(),
        Some("This processor reports no limit, and none is set: only its own protection applies.")
    );
    assert_eq!(package.bar, None);
    assert_eq!(package.power.line, "Processors · Power meter");
    assert!(view.run_view().memory_card().card().is_none());

    // How long the map takes: an update of every cell on D, then a map of 512 CPUs built and
    // updated, each until the frame after it is painted.
    measure(&window, "every cell of D (128 CPUs) updated", &|| {
        switch.set_active_name(Some("load"));
    });
    measure(&window, "every cell of D (128 CPUs) updated again", &|| {
        switch.set_active_name(Some("clock"));
    });
    // The run stops first: its updates would put D's map back between the measurements.
    run.stop(StopRequest::User);
    until(Duration::from_secs(30), "the run's verdict", || {
        run.lifecycle() == Lifecycle::Ended && view.shows_run_completely()
    });
    let frame = std::sync::Arc::new(crate::run_view_model::map::MapFrame::synthetic(2, 128));
    let (clock, load) = (
        all_cores_view(&frame, crate::words::run::map::Value::Clock),
        all_cores_view(&frame, crate::words::run::map::Value::Load),
    );
    measure(&window, "a map of 512 CPUs built", &|| {
        map.set_map(Some((&frame, &clock)));
    });
    measure(&window, "every cell of 512 CPUs updated", &|| {
        map.set_map(Some((&frame, &load)));
    });
    shoot(&window, "map-512");
    window.destroy();
}

#[test]
#[ignore = "needs a display, the schema and the resources of _build: scripts/demo-check.sh runs it"]
fn the_graph_follows_its_view_and_draws_in_time() {
    let resources =
        env::var_os("CAUTES_TEST_RESOURCES").expect("CAUTES_TEST_RESOURCES names the bundle");
    gio::resources_register(&gio::Resource::load(resources).expect("the bundle loads"));
    let args = Args {
        machine: Machine::Desktop,
        state: State::new(7).expect("state 7, “6 · Running”"),
        ..Args::default()
    };
    let session = super::prepare(args, env::var_os("GSETTINGS_BACKEND").as_deref())
        .expect("the demo is prepared");
    let root = super::load(&session.recording(Machine::Desktop)).expect("A loads");
    let app = Application::demo(session, root, None);
    app.register(None::<&gio::Cancellable>)
        .expect("the application registers");
    let window = Window::new(&app);
    window.present();
    let run = app.stress_run().clone();
    let view = window.test_view();
    let card = view.run_view().graph_card();
    let graph = card.graph().clone();
    until(
        Duration::from_secs(30),
        "the graph of state 7, “6 · Running”, on A",
        || {
            at(&app, Machine::Desktop, 7)
                && app.demo_run_at_moment()
                && run.lifecycle() == Lifecycle::Live
                && view.shows_run_completely()
                && graph.input().is_some()
                && window.is_mapped()
        },
    );
    until(
        Duration::from_secs(10),
        "the run view scrolled to its graph",
        || view.scroll_run_view(crate::widgets::ScrollTo::Graph),
    );
    // 28 min in: the whole run and the last 5 minutes, no strip, the run's turns, no mark.
    let (names, back, caption) = card.bar();
    assert_eq!(names, ["whole-run", "five-minutes"]);
    assert!(!back);
    assert_eq!(caption, "Point at the graph for the values at a moment.");
    let bands = graph.input().as_ref().map_or(0, |input| input.bands.len());
    assert!(bands >= 10, "a band for each turn so far: {bands}");
    // 5 minutes: the strip, then a click on it moves the view back and brings "Back to Now".
    card.choose_range("five-minutes");
    let (_, back, caption) = card.bar();
    assert!(!back);
    assert!(
        caption.starts_with("The strip above shows the whole run"),
        "{caption}"
    );
    graph.click_strip(0.2);
    assert!(graph.view().end.is_some(), "the view moved back");
    assert!(card.bar().1, "Back to Now is shown");
    graph.point_at(Some(0.5));
    assert!(graph.reads_out());
    shoot(&window, "graph-a-moved-back");
    card.click_back_to_now();
    assert_eq!(graph.view().end, None);
    assert!(!card.bar().1, "Back to Now is gone");
    graph.point_at(None);
    // Once the run is done "Back to Now" never shows, and the strip and the readout still work.
    run.stop(StopRequest::User);
    until(Duration::from_secs(30), "the run's verdict", || {
        run.lifecycle() == Lifecycle::Ended
            && view.shows_run_completely()
            && graph.input().as_ref().is_some_and(|input| !input.live)
    });
    graph.click_strip(0.3);
    assert!(graph.view().end.is_some());
    assert!(!card.bar().1, "no Back to Now on a finished run");
    graph.point_at(Some(0.7));
    assert!(graph.reads_out());
    shoot(&window, "graph-a-done");
    graph.point_at(None);
    // The history lists the run once its writer let go of the record, and the Test view follows.
    let history = app.history().expect("the history");
    until(Duration::from_secs(15), "the run in the history", || {
        !history.is_reading()
            && matches!(
                run.end(),
                Some(crate::run::End::Finished { directory, .. })
                    if history.listed().iter().any(|entry| entry.directory == directory)
            )
    });
    // Nothing changes: no frame is drawn.
    pass(Duration::from_millis(500));
    let paints = Rc::new(Cell::new(0_u32));
    let clock = window.frame_clock().expect("the window's frame clock");
    let counting = clock.connect_after_paint({
        let paints = paints.clone();
        move |_| paints.set(paints.get() + 1)
    });
    pass(Duration::from_secs(2));
    clock.disconnect(counting);
    assert_eq!(paints.get(), 0, "frames drawn while nothing changed");
    measure_eight_hours(&window, &card, &graph);
    window.destroy();
}

#[test]
#[ignore = "needs a display, the schema and the resources of _build: scripts/demo-check.sh runs it"]
fn the_cooling_result_and_the_sections_of_a_finished_run() {
    let resources =
        env::var_os("CAUTES_TEST_RESOURCES").expect("CAUTES_TEST_RESOURCES names the bundle");
    gio::resources_register(&gio::Resource::load(resources).expect("the bundle loads"));
    let args = Args {
        machine: Machine::Desktop,
        state: State::COOLING,
        ..Args::default()
    };
    let session = super::prepare(args, env::var_os("GSETTINGS_BACKEND").as_deref())
        .expect("the demo is prepared");
    let root = super::load(&session.recording(Machine::Desktop)).expect("A loads");
    let app = Application::demo(session, root, None);
    app.register(None::<&gio::Cancellable>)
        .expect("the application registers");
    let window = Window::new(&app);
    window.present();
    let run = app.stress_run().clone();
    let view = window.test_view();
    let run_view = view.run_view();
    let (card, sections) = (run_view.cooling_card(), run_view.result_sections());
    // The Cooling test on A settles, the run passes: its card and its sections under the verdict.
    until(Duration::from_secs(60), "the Cooling result on A", || {
        app.demo_applied() == Some((Machine::Desktop, State::COOLING))
            && app.demo_run_at_moment()
            && run.with_state(|state| state.is_some_and(|state| state.phase() == Phase::Done))
            && view.shows_run_completely()
            && window.is_mapped()
    });
    let shown = card.card().expect("the Cooling result shows its card");
    assert_eq!(shown.limit, engine::cooling::Limit::Temperature);
    assert_eq!(shown.tag, "This machine · inferred");
    assert!(shown.inferred.is_some() && shown.not_settled.is_none());
    assert!(sections.is_visible());
    assert!(
        sections.statistics_rows() >= 2,
        "the package sensor and the mean clock at least"
    );
    // In a narrow window the limits stack and the table keeps "Sensor" and "Maximum".
    run_view.set_narrow(true);
    assert!(!sections.shows_all_columns());
    run_view.set_narrow(false);
    assert!(sections.shows_all_columns());
    until(
        Duration::from_secs(10),
        "the run view scrolled to the cooling card",
        || view.scroll_run_view(crate::widgets::ScrollTo::Cooling),
    );
    pass(Duration::from_millis(300));
    shoot(&window, "cooling-a");
    the_share_dialog_previews_follows_its_switches_and_copies(&window);
    // "Done": the run leaves the view, and its card and sections with it.
    view.dismiss_run();
    assert!(!card.is_visible() && !sections.is_visible());
    window.destroy();
}

#[test]
#[ignore = "needs a display, the schema and the resources of _build: scripts/demo-check.sh runs it"]
fn the_errors_and_events_of_a_memory_run() {
    let resources =
        env::var_os("CAUTES_TEST_RESOURCES").expect("CAUTES_TEST_RESOURCES names the bundle");
    gio::resources_register(&gio::Resource::load(resources).expect("the bundle loads"));
    let args = Args {
        machine: Machine::Desktop,
        state: State::new(6).expect("state 6, “5 · Preparing”"),
        ..Args::default()
    };
    let session = super::prepare(args, env::var_os("GSETTINGS_BACKEND").as_deref())
        .expect("the demo is prepared");
    let root = super::load(&session.recording(Machine::Desktop)).expect("A loads");
    let app = Application::demo(session, root, None);
    app.register(None::<&gio::Cancellable>)
        .expect("the application registers");
    let window = Window::new(&app);
    window.present();
    let run = app.stress_run().clone();
    let view = window.test_view();
    let run_view = view.run_view();
    let (errors, events) = (run_view.errors_section(), run_view.events_section());
    // The memory test of state 6 on A runs once its memory is taken: no error so far.
    until(
        Duration::from_secs(30),
        "the memory test of state 6 on A",
        || {
            at(&app, Machine::Desktop, 6)
                && run.lifecycle() == Lifecycle::Live
                && run.with_state(|state| {
                    state.is_some_and(|state| {
                        state.memory().is_some_and(|memory| memory.test.is_some())
                    })
                })
                && view.shows_run_completely()
                && window.is_mapped()
        },
    );
    assert!(errors.is_visible() && errors.expanders().is_empty());
    // Eight wrong words, injected: one row for their pattern test and round, its histogram, and
    // more lines than the eight newest.
    for count in 1..=8 {
        app.activate_action("demo-simulate", Some(&"memory-error".to_variant()));
        until(Duration::from_secs(10), "the injected memory error", || {
            run.errors() == count
        });
    }
    until(Duration::from_secs(10), "the errors' row", || {
        errors
            .expanders()
            .first()
            .is_some_and(|row| row.title().starts_with("Memory: "))
    });
    let rows = errors.expanders();
    assert!(
        rows.iter().all(|row| !row.is_expanded()),
        "the rows are closed at first"
    );
    let first = &rows[0];
    first.set_expanded(true);
    // The row opens before the view scrolls to it, so that the scroll's end takes it in.
    pass(Duration::from_millis(500));
    until(
        Duration::from_secs(10),
        "the run view scrolled to its end, the histogram in view",
        || view.scroll_run_view(crate::widgets::ScrollTo::End),
    );
    until(
        Duration::from_secs(10),
        "the open memory error's histogram",
        || errors.shows_histogram(0),
    );
    // Another word of the same pattern test and round: the open row is updated in place.
    let open = first.clone();
    app.activate_action("demo-simulate", Some(&"memory-error".to_variant()));
    until(Duration::from_secs(10), "the row of nine words", || {
        open.title().starts_with("Memory: 9 errors")
    });
    let rows = errors.expanders();
    assert_eq!(rows.len(), 1);
    assert!(
        rows[0] == open && open.is_expanded(),
        "the same row, still open"
    );
    the_events_show_the_newest_or_all(&run, &events);
    pass(Duration::from_millis(300));
    shoot(&window, "memory-error-a");
    // All the lines shown, then a new run: its rows start closed and its events at the eight
    // newest.
    events.click_more();
    run.stop(StopRequest::User);
    until(Duration::from_secs(30), "the run's verdict", || {
        run.lifecycle() == Lifecycle::Ended && view.shows_run_completely()
    });
    assert!(
        open.is_expanded(),
        "the row stays open while its run is shown"
    );
    let number = run.number();
    view.run_again();
    until(Duration::from_secs(30), "the new run", || {
        run.number() > number && run.lifecycle() == Lifecycle::Live && view.shows_run_completely()
    });
    assert!(errors.expanders().is_empty(), "a new run has its own rows");
    let (lines, button) = events.shown();
    assert!(lines <= 8, "the eight newest lines at most: {lines}");
    assert_ne!(button.as_deref(), Some("Show Fewer"));
    window.destroy();
}

/// `events` of `run` show the eight newest lines and "Show All {n} Events", then all of them and
/// "Show Fewer", then the eight newest again.
fn the_events_show_the_newest_or_all(
    run: &crate::run::StressRun,
    events: &crate::widgets::EventsSection,
) {
    let (lines, button) = events.shown();
    assert_eq!(lines, 8, "the eight newest lines");
    let total = run.with_state(|state| state.map_or(0, |state| state.log().0.count()));
    assert_eq!(button, Some(format!("Show All {total} Events")));
    events.click_more();
    assert_eq!(
        events.shown(),
        (
            u32::try_from(total).unwrap_or(u32::MAX),
            Some("Show Fewer".to_owned())
        )
    );
    events.click_more();
    assert_eq!(events.shown().0, 8);
}

/// How long an 8-hour run on A's 32 CPUs, with 4,800 phases, takes to draw in `card`, in each
/// range and with the readout.
fn measure_eight_hours(
    window: &Window,
    card: &crate::widgets::GraphCard,
    graph: &crate::widgets::graph::Graph,
) {
    let mut long = graph.input().clone().expect("the graph's input");
    long.length = Duration::from_hours(8);
    long.samples += 1;
    for (line, series) in &mut long.lines {
        let base = series.whole().first().map_or(50_000, |bucket| bucket.max);
        let mut eight = crate::run::Series::with_recent();
        for second in 0..8 * 3600_u64 {
            let wave = i64::try_from(second % 600).unwrap_or(0) * 10;
            eight.push(Duration::from_secs(second), base + wave);
        }
        *series = eight;
        let _ = line;
    }
    // A memory round every 6 s: 4,800 bands, as a long run of short rounds or turns has.
    long.bands = std::sync::Arc::new(
        (0..4800_u64)
            .map(|round| crate::run::Band {
                start: Duration::from_secs(round * 6),
                end: Some(Duration::from_secs(round * 6 + 6)),
                label: crate::run::BandLabel::Round(round + 1),
            })
            .collect(),
    );
    measure(window, "an 8-hour graph drawn, the whole run", &|| {
        card.set_input(Some(long.clone()));
    });
    measure(window, "an 8-hour graph drawn, the last hour", &|| {
        card.choose_range("last-hour");
    });
    measure(window, "an 8-hour graph drawn, the last 5 minutes", &|| {
        card.choose_range("five-minutes");
    });
    measure(
        window,
        "an 8-hour graph drawn, the whole run again",
        &|| {
            card.choose_range("whole-run");
        },
    );
    measure(window, "an 8-hour graph's readout moved", &|| {
        graph.point_at(Some(0.4));
    });
    shoot(window, "graph-8-hours");
}

/// Prints how long `change` takes, and how long the window's next frame works from its layout
/// to its paint: the change and that frame are what one update costs, the wait for the frame
/// left out.
fn measure(window: &Window, what: &str, change: &dyn Fn()) {
    let laid_out = Rc::new(Cell::new(None));
    let painted = Rc::new(Cell::new(None));
    let clock = window.frame_clock().expect("the window's frame clock");
    let layout = clock.connect_layout({
        let laid_out = laid_out.clone();
        move |_| {
            if laid_out.get().is_none() {
                laid_out.set(Some(glib::monotonic_time()));
            }
        }
    });
    // A frame that only draws, as the graph's readout, has no layout: it starts at its paint.
    let painting = clock.connect_paint({
        let laid_out = laid_out.clone();
        move |_| {
            if laid_out.get().is_none() {
                laid_out.set(Some(glib::monotonic_time()));
            }
        }
    });
    let paint = clock.connect_after_paint({
        let (laid_out, painted) = (laid_out.clone(), painted.clone());
        move |_| {
            if laid_out.get().is_some() && painted.get().is_none() {
                painted.set(Some(glib::monotonic_time()));
            }
        }
    });
    let started = glib::monotonic_time();
    change();
    let changed = glib::monotonic_time();
    window.queue_draw();
    until(Duration::from_secs(10), "the frame painted", || {
        painted.get().is_some()
    });
    clock.disconnect(layout);
    clock.disconnect(painting);
    clock.disconnect(paint);
    let span = |from: i64, to: i64| Duration::from_micros(u64::try_from(to - from).unwrap_or(0));
    let (laid_out, painted) = (
        laid_out.get().unwrap_or(changed),
        painted.get().unwrap_or(changed),
    );
    let line = format!(
        "demo-check: {what}: {:.1?} to change, {:.1?} for its frame from layout to paint",
        span(started, changed),
        span(laid_out, painted)
    );
    // The measurements go to the output of scripts/demo-check.sh.
    let _ = writeln!(std::io::stderr(), "{line}");
}

/// The map of `frame` in an All Cores run that has just started, showing `chosen`.
fn all_cores_view(
    frame: &crate::run_view_model::map::MapFrame,
    chosen: crate::words::run::map::Value,
) -> crate::run_view_model::map::MapView {
    let cpus: Vec<u32> = frame.layout.cells().map(|(_, cell)| cell.cpu).collect();
    let cores = frame
        .layout
        .cells()
        .map(|(core, cell)| (cell.cpu, core.core))
        .collect();
    let mut state = engine::state::RunState::new(engine::state::Setup {
        steps: vec![engine::state::StepSetup {
            kind: engine::test::Kind::AllCores,
            layout: Some(engine::state::Layout::Selected {
                cpus: cpus.iter().copied().collect(),
            }),
        }],
        on_failure: engine::sequence::OnFailure::GoOn,
        cpus,
        cores,
    });
    state.apply(&engine::supervisor::RunEvent {
        generation: 1,
        at: Duration::ZERO,
        kind: engine::supervisor::EventKind::Started,
    });
    crate::run_view_model::map::map_view(
        frame,
        &crate::run_view_model::map::MapInput {
            state: &state,
            snapshot: &crate::run::Snapshot::default(),
            ranks: None,
            chosen,
            unit: crate::words::format::TemperatureUnit::Celsius,
        },
    )
}

/// The history of `machine` and the run that plays, every record whole, the one of the run alone
/// live.
fn one_run_live(app: &Application, machine: Machine) {
    let records = records(app);
    let live = records
        .iter()
        .filter(|(_, loaded)| loaded.status == engine::record::Status::Live)
        .count();
    assert_eq!(live, 1, "one run live: {records:?}");
    assert_eq!(
        records.len(),
        super::seed::history(machine, 1_796_116_500_000).len() + 1,
        "{machine:?}'s history and the run"
    );
}

#[test]
#[ignore = "needs a display, the schema and the resources of _build: scripts/demo-check.sh runs it"]
fn the_scripted_runs_play_take_injections_stop_and_switch() {
    let resources =
        env::var_os("CAUTES_TEST_RESOURCES").expect("CAUTES_TEST_RESOURCES names the bundle");
    gio::resources_register(&gio::Resource::load(resources).expect("the bundle loads"));
    let args = Args {
        machine: Machine::Desktop,
        state: State::new(7).expect("state 6"),
        ..Args::default()
    };
    let session = super::prepare(args, env::var_os("GSETTINGS_BACKEND").as_deref())
        .expect("the demo is prepared");
    let root = super::load(&session.recording(Machine::Desktop)).expect("A loads");
    let app = Application::demo(session, root, None);
    app.register(None::<&gio::Cancellable>)
        .expect("the application registers");
    let window = Window::new(&app);

    a_run_plays_takes_an_injection_speeds_up_and_stops(&app, &window);
    quick_switches_leave_one_run_and_whole_records(&app);
    the_reseed_waits_for_a_slow_writer(&app);
    a_freeze_shows_the_card_of_the_run(&app, &window);
    window.destroy();
}

/// State 6 on A plays live, takes an injection, refuses another, runs faster and stops; its record replays the verdict.
fn a_run_plays_takes_an_injection_speeds_up_and_stops(app: &Application, window: &Window) {
    let run = app.stress_run().clone();
    let at = |machine, number| at(app, machine, number);
    // "6 · Running, no errors" on A goes on live from 28 min 15 s.
    until(Duration::from_secs(30), "state 6 on A", || {
        at(Machine::Desktop, 7)
            && run.lifecycle() == Lifecycle::Live
            && run.elapsed() >= 28 * 60 + 15
    });
    // The run view shows its header; another view shows the banner.
    let view = window.test_view();
    until(Duration::from_secs(10), "the run's header", || {
        view.shows_run()
            && view
                .run_view()
                .header()
                .is_some_and(|header| header.pill.0 == "Running")
    });
    the_run_view_shows_a_s_pins(window);
    gtk::prelude::WidgetExt::activate_action(
        window,
        "win.show-view",
        Some(&"sensors".to_variant()),
    )
    .expect("the action");
    let banner = window.banner().expect("the banner");
    assert!(
        banner.starts_with("Core by Core is running, ") && banner.ends_with(", no errors so far"),
        "{banner}"
    );
    assert!(!window.test_needs_attention());
    // An injection, the Test page marked; one the run refuses.
    app.activate_action("demo-simulate", Some(&"wrong-result".to_variant()));
    until(Duration::from_secs(10), "the injected error", || {
        run.errors() == 1 && window.test_needs_attention()
    });
    gtk::prelude::WidgetExt::activate_action(window, "win.show-view", Some(&"test".to_variant()))
        .expect("the action");
    assert!(window.banner().is_none() && !window.test_needs_attention());
    // Ctrl+. opens "Stop the Test?"; "Keep Testing" keeps it running.
    gtk::prelude::WidgetExt::activate_action(window, "win.stop-test", None).expect("the action");
    until(Duration::from_secs(5), "the alert", || window.dialog_open());
    window.close_dialog();
    pass(Duration::from_millis(300));
    assert_eq!(run.lifecycle(), Lifecycle::Live);
    app.activate_action("demo-simulate", Some(&"memory-error".to_variant()));
    let toast = window.last_toast().and_then(|toast| toast.title());
    assert_eq!(
        toast.as_deref(),
        Some("Memory errors need a running memory test.")
    );
    // The speed: a minute a second.
    let before = run.elapsed();
    app.activate_action("demo-speed", Some(&60_u32.to_variant()));
    until(Duration::from_secs(10), "the faster clock", || {
        run.elapsed() >= before + 60
    });
    // The stop: failed, then stopped; the record replays it. An alert left open closes once the
    // run can no longer be stopped.
    gtk::prelude::WidgetExt::activate_action(window, "win.stop-test", None).expect("the action");
    until(Duration::from_secs(5), "the alert", || window.dialog_open());
    run.stop(StopRequest::User);
    until(
        Duration::from_secs(5),
        "the alert closed by the stop",
        || !window.dialog_open(),
    );
    until(Duration::from_secs(20), "the end", || {
        run.lifecycle() == Lifecycle::Ended
    });
    let Some(End::Finished {
        directory,
        outcome: Some(outcome),
        not_saved: None,
    }) = run.end()
    else {
        panic!("{:?}", run.end());
    };
    assert_eq!(outcome.verdict, Verdict::Failed);
    assert!(matches!(
        outcome.then,
        Some(engine::state::Then::Stopped { .. })
    ));
    let loaded = engine::record::load(&directory).expect("the record loads");
    assert_eq!(loaded.state.outcome(), Some(outcome.as_ref()));
    // The verdict card, then "Done" brings the chooser back.
    until(Duration::from_secs(10), "the verdict card", || {
        view.run_view()
            .verdict()
            .is_some_and(|card| card.title == "Failed")
            && view.run_view().header().is_none()
    });
    view.activate_action("test.dismiss-run", None)
        .expect("the action");
    assert!(!view.shows_run());
    app.activate_action("demo-speed", Some(&1_u32.to_variant()));
}

/// A's pins in the pinned sensors card of its run, and the setup of derived power on its package
/// card.
fn the_run_view_shows_a_s_pins(window: &Window) {
    let view = window.test_view();
    until(Duration::from_secs(10), "the pinned sensors", || {
        let names: Vec<String> = view
            .run_view()
            .pinned_values()
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        names == ["Water In", "CPU VRM Temperature"]
    });
    let power = view
        .run_view()
        .package_card()
        .card()
        .expect("the package card")
        .power;
    assert_eq!(
        power.button.map(|(label, _)| label).as_deref(),
        Some("Set Up Derived Power…")
    );
    shoot(window, "run-a-pinned");
    if let Some(scrolled) = view
        .run_view()
        .ancestor(gtk::ScrolledWindow::static_type())
        .and_downcast::<gtk::ScrolledWindow>()
    {
        scrolled.vadjustment().set_value(500.0);
        shoot(window, "run-a-pinned-card");
        scrolled.vadjustment().set_value(0.0);
    }
}

/// A, B, C, A within a second, during a run and during its stop and save: one run live, every record whole.
fn quick_switches_leave_one_run_and_whole_records(app: &Application) {
    let run = app.stress_run().clone();
    let at = |machine, number| at(app, machine, number);
    // A, B, C, A within a second during the play: A's run again, alone, every record whole.
    app.activate_action("demo-state", Some(&8_u32.to_variant()));
    until(Duration::from_secs(30), "state 7 on A", || {
        at(Machine::Desktop, 8) && run.lifecycle() == Lifecycle::Live
    });
    for letter in ["b", "c", "a"] {
        app.activate_action("demo-machine", Some(&letter.to_variant()));
        pass(Duration::from_millis(150));
    }
    until(Duration::from_secs(30), "state 7 on A again", || {
        at(Machine::Desktop, 8) && run.lifecycle() == Lifecycle::Live
    });
    one_run_live(app, Machine::Desktop);

    // The same while a run stops and saves: "8 · Stopping" ends 8 s after its moment.
    app.activate_action("demo-state", Some(&9_u32.to_variant()));
    until(Duration::from_secs(30), "state 8 on A", || {
        at(Machine::Desktop, 9) && run.lifecycle() == Lifecycle::Ending
    });
    app.activate_action("demo-speed", Some(&10_u32.to_variant()));
    pass(Duration::from_millis(700));
    for letter in ["b", "c", "a"] {
        app.activate_action("demo-machine", Some(&letter.to_variant()));
        pass(Duration::from_millis(150));
    }
    until(Duration::from_secs(30), "state 8 on A again", || {
        at(Machine::Desktop, 9) && run.lifecycle() == Lifecycle::Ending
    });
    one_run_live(app, Machine::Desktop);
    app.activate_action("demo-speed", Some(&1_u32.to_variant()));
}

/// A writer slower than the save bound, and quick switches after it: the reseed that applies waits
/// for it whichever switch took it, and nothing of the old record comes back.
fn the_reseed_waits_for_a_slow_writer(app: &Application) {
    let run = app.stress_run().clone();
    let at = |machine, number| at(app, machine, number);
    // A writer slower than the save bound: the reseed waits for it, and nothing of the old
    // record comes back.
    super::player::SLOW_WRITER.store(true, std::sync::atomic::Ordering::Release);
    app.activate_action("demo-state", Some(&10_u32.to_variant()));
    until(Duration::from_secs(30), "state 9 on A", || {
        at(Machine::Desktop, 10)
    });
    until(
        Duration::from_secs(20),
        "the end, not saved in time",
        || run.lifecycle() == Lifecycle::Ended,
    );
    super::player::SLOW_WRITER.store(false, std::sync::atomic::Ordering::Release);
    let Some(End::Finished {
        directory,
        not_saved: Some(_),
        ..
    }) = run.end()
    else {
        panic!("{:?}", run.end());
    };
    assert!(
        !directory.join(engine::record::RESULT).exists(),
        "the writer is still busy"
    );
    // Three choices in quick succession: the first takes the writer, the last reseeds.
    for machine in ["c", "d", "b"] {
        app.activate_action("demo-machine", Some(&machine.to_variant()));
        pass(Duration::from_millis(150));
    }
    until(Duration::from_secs(30), "state 9 on B", || {
        at(Machine::HybridLaptop, 10)
    });
    assert!(!directory.exists(), "the old record is gone");
    pass(Duration::from_secs(3));
    assert!(!directory.exists(), "nothing of the old record came back");
    let names: Vec<_> = records(app)
        .into_iter()
        .map(|(directory, _)| directory)
        .collect();
    assert!(!names.contains(&directory));
}

/// The freeze: the run goes, and the chooser shows the card of the run that did not finish.
fn a_freeze_shows_the_card_of_the_run(app: &Application, window: &Window) {
    let run = app.stress_run().clone();
    let at = |machine, number| at(app, machine, number);
    // The freeze: the chooser's card for the run that did not finish.
    app.activate_action("demo-state", Some(&7_u32.to_variant()));
    until(Duration::from_secs(30), "state 6 on B", || {
        at(Machine::HybridLaptop, 7) && run.lifecycle() == Lifecycle::Live
    });
    app.activate_action("demo-simulate", Some(&"freeze".to_variant()));
    until(Duration::from_secs(10), "the freeze", || {
        run.lifecycle() == Lifecycle::Idle
            && window
                .last_toast()
                .and_then(|toast| toast.title())
                .is_some_and(|title| title == super::simulate::FROZEN)
    });
    // The history reads the record again once its writer let go of it (rule 46: the card).
    until(
        Duration::from_secs(10),
        "the card of the interrupted run",
        || window.test_view().shows_interrupted(),
    );
    // "Open Result": the run's page, interrupted, and the card dismissed (rule 46).
    WidgetExt::activate_action(&window.test_view(), "test.open-interrupted", None)
        .expect("Open Result");
    until(
        Duration::from_secs(10),
        "the interrupted run's page",
        || window.result_page().is_some(),
    );
    let page = window.result_page().expect("the page");
    let verdict = page.run_view().verdict().expect("the verdict");
    assert_eq!(verdict.title, "Interrupted");
    assert!(!window.test_view().shows_interrupted());
    window.show_main_page();
}

/// A failed past run's page offers "Retest Affected Cores…", which opens the Core by Core setup
/// page with every other core skipped, a retest's page (M7.5).
fn a_failed_result_retests_its_cores(app: &Application, window: &Window) {
    app.activate_action("demo-state", Some(&State::IDLE.number().to_variant()));
    until(Duration::from_secs(10), "state 2", || {
        app.demo_applied()
            .is_some_and(|(_, state)| state == State::IDLE)
    });
    let (directory, loaded) = records(app)
        .into_iter()
        .find(|(_, loaded)| {
            matches!(loaded.status, engine::record::Status::Ended(_))
                && !loaded.state.affected_cores().is_empty()
        })
        .expect("a seeded result with an affected core");
    let affected = loaded.state.affected_cores().clone();
    window.open_result(directory, || ());
    until(Duration::from_secs(10), "the result page", || {
        window.result_page().is_some()
    });
    let page = window.result_page().expect("the page");
    let button = page.run_view().retest_button();
    assert!(button.is_visible(), "the run has affected cores");
    assert!(button.is_sensitive(), "the run is this machine's");
    WidgetExt::activate_action(&page, "result.retest", None).expect("Retest Affected Cores…");
    until(Duration::from_secs(10), "the retest's setup page", || {
        window.setup_page().is_some_and(|page| page.retests())
    });
    let setup = window.setup_page().expect("the setup page");
    assert_eq!(setup.kind(), Some(engine::test::Kind::CoreByCore));
    assert!(
        window.shows_test_view(),
        "the page opens over the Test view"
    );
    let machine: machine::Snapshot =
        serde_json::from_value(loaded.info.snapshot.clone()).expect("the record's machine");
    let cores = machine.topology.cores();
    let skipped: std::collections::BTreeSet<engine::test::CoreRef> = cores
        .iter()
        .map(|core| engine::test::CoreRef {
            package: core.package,
            core: core.id,
        })
        .filter(|core| !affected.contains(core))
        .collect();
    let packages: std::collections::BTreeSet<u32> = cores.iter().map(|core| core.package).collect();
    assert!(!skipped.is_empty());
    assert_eq!(
        setup.skip_subtitle(),
        crate::words::setup::skip_subtitle(&skipped, packages.len())
    );
    window.show_main_page();
}

/// A past run's page: opened, "Run Again" through the warnings and cancelled, then deleted.
fn a_result_opens_runs_again_and_is_deleted(app: &Application, window: &Window) {
    // State 4 · Warnings: Power Saver is on, so a start asks first.
    app.activate_action("demo-state", Some(&State::WARNINGS.number().to_variant()));
    until(Duration::from_secs(10), "state 4", || {
        app.demo_applied()
            .is_some_and(|(_, state)| state == State::WARNINGS)
    });
    let (directory, loaded) = records(app)
        .into_iter()
        .find(|(_, loaded)| matches!(loaded.status, engine::record::Status::Ended(_)))
        .expect("a seeded result");
    // A sensor renamed before the page opens has its new name from the first drawing (rule 5),
    // and the page follows when the rename is undone.
    let machine: machine::Snapshot =
        serde_json::from_value(loaded.info.snapshot.clone()).expect("the record's machine");
    let pinned = loaded.info.sensors().pinned[0].clone();
    let renamed = "Renamed in the check";
    let rename = |name: &str| {
        app.edit_sensor_settings(|settings| {
            let target = settings
                .target(&machine.sensors, &pinned, "")
                .expect("the pinned sensor");
            settings.rename(&target, name);
        })
        .expect("the sensor settings are read");
    };
    let first_pinned = |page: &crate::widgets::ResultPage| {
        page.run_view()
            .pinned_values()
            .first()
            .map(|(name, _)| name.clone())
    };
    rename(renamed);
    window.open_result(directory.clone(), || ());
    until(Duration::from_secs(10), "the result page", || {
        window.result_page().is_some()
    });
    let page = window.result_page().expect("the page");
    assert_eq!(page.title(), loaded.info.title);
    assert!(page.run_view().verdict().is_some());
    assert_eq!(
        first_pinned(&page).as_deref(),
        Some(renamed),
        "{:?}",
        page.run_view().pinned_values()
    );
    rename("");
    assert_ne!(first_pinned(&page).as_deref(), Some(renamed));
    // "Share Result…" opens the share dialog of the run.
    WidgetExt::activate_action(&page, "result.share", None).expect("Share Result…");
    until(Duration::from_secs(5), "the share dialog", || {
        window
            .visible_dialog()
            .and_downcast::<crate::widgets::ShareDialog>()
            .is_some()
    });
    let dialog = window
        .visible_dialog()
        .and_downcast::<crate::widgets::ShareDialog>()
        .expect("the share dialog");
    assert_eq!(dialog.title(), format!("Share “{}”", loaded.info.title));
    assert!(dialog.preview().starts_with("Cautes "));
    dialog.close();
    until(Duration::from_secs(5), "the dialog closed", || {
        window.visible_dialog().is_none()
    });
    WidgetExt::activate_action(&page, "result.run-again", None).expect("Run Again");
    until(Duration::from_secs(10), "the warnings", || {
        window.dialog_open()
    });
    window.close_dialog();
    pass(Duration::from_millis(300));
    assert_eq!(app.stress_run().lifecycle(), Lifecycle::Idle);
    WidgetExt::activate_action(&page, "result.delete", None).expect("Delete Result");
    until(Duration::from_secs(5), "the alert", || {
        window.visible_dialog().is_some()
    });
    let alert = window
        .visible_dialog()
        .and_downcast::<adw::AlertDialog>()
        .expect("the alert \"Delete a result\"");
    assert_eq!(alert.heading().as_deref(), Some("Delete This Result?"));
    alert.emit_by_name::<()>("response", &[&"delete"]);
    alert.close();
    until(Duration::from_secs(10), "the result deleted", || {
        !directory.exists()
            && window.result_page().is_none()
            && window
                .last_toast()
                .and_then(|toast| toast.title())
                .is_some_and(|title| title == "Result deleted")
    });
}

/// "Share…" of the Test view's verdict card (ui.md, "Share dialog"): the dialog of the run, its
/// preview changing at once with a switch that is also Preferences', and "Copy Text".
fn the_share_dialog_previews_follows_its_switches_and_copies(window: &Window) {
    let view = window.test_view();
    let button = view.run_view().share_button();
    assert!(
        button.is_sensitive(),
        "the record is saved: it can be shared"
    );
    WidgetExt::activate_action(&view, "test.share", None).expect("Share…");
    until(Duration::from_secs(10), "the share dialog", || {
        window
            .visible_dialog()
            .and_downcast::<crate::widgets::ShareDialog>()
            .is_some()
    });
    let dialog = window
        .visible_dialog()
        .and_downcast::<crate::widgets::ShareDialog>()
        .expect("the share dialog");
    assert_eq!(dialog.title(), "Share “Cooling”");
    let preview = dialog.preview();
    assert_eq!(preview, dialog.text());
    assert!(preview.starts_with("Cautes "), "{preview}");
    assert!(
        preview.contains("\n\nCooling\n  Limited by temperature (inferred)."),
        "{preview}"
    );
    assert!(!preview.contains("threadripper") && !preview.contains(" serial "));
    let settings = gio::Settings::new(crate::config::APP_ID);
    let [serials, host] = dialog.switches();
    host.set_active(true);
    assert!(
        settings.boolean(crate::settings::INCLUDE_HOST_NAME),
        "the setting of Preferences"
    );
    assert!(
        dialog.preview().contains(" on threadripper\n"),
        "{}",
        dialog.preview()
    );
    serials.set_active(true);
    assert!(dialog.preview().contains("    DIMM_A1 serial E1A4C3F2\n"));
    serials.set_active(false);
    host.set_active(false);
    assert_eq!(dialog.preview(), preview);
    dialog.copy();
    until(Duration::from_secs(5), "the toast", || {
        window
            .last_toast()
            .and_then(|toast| toast.title())
            .is_some_and(|title| title == "Result copied as text")
    });
    assert_eq!(clipboard_text(window), preview);
    dialog.close();
    until(Duration::from_secs(5), "the dialog closed", || {
        window.visible_dialog().is_none()
    });
}

/// Whether the demo applied state `number` on `machine` and its run plays.
fn at(app: &Application, machine: Machine, number: u32) -> bool {
    app.demo_applied() == Some((machine, State::new(number).expect("a state")))
        && app.demo_playing().is_some()
}
