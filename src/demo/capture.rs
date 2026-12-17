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
// The driver and save_png are taken over from GX52's src/screenshots/capture.rs (same author and
// licence) at 3ff21b7.

//! The capture of the demo (`cautes demo --capture <dir>`): the GTK side of the [`Driver`]. It takes
//! the shots of the [manifest](manifest::MANIFEST) in order: sets each up through the review
//! controls' actions, polls its readiness by named conditions, which always include the machine
//! and the state the shot names, waits for frames and saves the window as
//! `<dir>/<state>-<machine>-<width>-<style>.png`. When the last is saved the application quits;
//! when a shot is never ready it fails, naming the shot and the condition, and the process exits
//! with 1 (docs/architecture.md, "The demo mode"). With `--store` it takes the store listing's
//! screenshots instead ([`manifest::STORE`]), each under its own name and without the stripes of
//! a Devel build's header bar.

mod driver;
pub(crate) mod manifest;

use std::{
    cell::{Cell, RefCell},
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use adw::prelude::*;
use gtk::{gdk, glib, graphene, gsk};

use self::{
    driver::{Action, Driver, Input, ShotPlan},
    manifest::{MANIFEST, ManifestError, STORE, Shot, ShotSet, StoreShot},
};
use super::{Capture, Case, Dialog, Milestone, PastRun, State, View, pages, seed};
use crate::{
    application::Application,
    background::{AskBody, Subtitle},
    widgets::{DerivedPowerDialog, PreferencesDialog, ScrollTarget, ScrollTo, ShareDialog},
    window::Window,
    words::{background as background_words, test_view as words},
};

/// The sensor A's shot of a hidden sensor shows: the one `Case::HiddenFan` hides.
const HIDDEN_SENSOR: &str = "CPU Fan";

/// How long a shot may take to become ready.
const SHOT_TIMEOUT: Duration = Duration::from_secs(20);

/// How long the shot of `--never-ready` is polled before it fails.
const NEVER_READY_TIMEOUT: Duration = Duration::from_secs(2);

/// How long the whole run may take, a shot.
const DEADLINE_PER_SHOT: Duration = Duration::from_secs(10);

/// The shortest deadline of a run.
const MIN_DEADLINE: Duration = Duration::from_secs(60);

/// How often a shot is polled, and a frame wait reported idle.
const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// The name of the shot `--never-ready` adds.
const NEVER_READY: &str = "never-ready";

/// The condition of the shot `--never-ready` adds.
const NEVER_READY_CONDITION: &str = "the condition of --never-ready, which never holds";

/// Whether a condition of a shot holds; the error names the first one that does not.
type Readiness = Result<(), &'static str>;

/// What the shot set up last asked the window for, once each: its result page and its dialog.
#[derive(Debug, Default)]
struct Requested {
    /// The result page.
    result: Cell<bool>,
    /// The dialog, or the alert of the scenario `start-failed`.
    dialog: Cell<bool>,
}

impl Requested {
    /// Nothing asked for yet: a shot was set up.
    fn reset(&self) {
        self.result.set(false);
        self.dialog.set(false);
    }
}

/// One shot of the run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Planned {
    /// A shot of the manifest.
    Shot(Shot),
    /// A screenshot of the store listing.
    Store(StoreShot),
    /// The last shot `--never-ready` adds, whose readiness never holds.
    NeverReady,
}

impl Planned {
    /// Its PNG's name without the extension.
    fn name(self) -> String {
        match self {
            Self::Shot(shot) => shot.name(),
            Self::Store(store) => store.name.to_owned(),
            Self::NeverReady => NEVER_READY.to_owned(),
        }
    }

    /// The shot it sets up, if any.
    const fn shot(self) -> Option<Shot> {
        match self {
            Self::Shot(shot) => Some(shot),
            Self::Store(store) => Some(store.shot()),
            Self::NeverReady => None,
        }
    }

    /// How long it may take to become ready.
    const fn timeout(self) -> Duration {
        match self {
            Self::Shot(_) | Self::Store(_) => SHOT_TIMEOUT,
            Self::NeverReady => NEVER_READY_TIMEOUT,
        }
    }
}

/// The shots of a run of `set`, in order: the manifest's or the store listing's, then the one of
/// `--never-ready`.
fn planned(set: ShotSet, never_ready: bool) -> Result<Vec<Planned>, ManifestError> {
    let mut planned: Vec<Planned> = match set {
        ShotSet::Review => manifest::shots(MANIFEST)?
            .into_iter()
            .map(Planned::Shot)
            .collect(),
        ShotSet::Store => STORE.iter().copied().map(Planned::Store).collect(),
    };
    if never_ready {
        planned.push(Planned::NeverReady);
    }
    Ok(planned)
}

/// The file names of the shots of `set`, one a line, for `--list-shots`.
///
/// # Errors
///
/// [`ManifestError`] when the manifest is not valid.
pub(crate) fn list(set: ShotSet) -> Result<String, ManifestError> {
    let mut list = String::new();
    for shot in planned(set, false)? {
        list.push_str(&shot.name());
        list.push_str(".png\n");
    }
    Ok(list)
}

/// Pins every look the host could change but the style, which each shot chooses: animations,
/// fonts and their rendering. Call it in `startup`, after GTK is initialized; the values are set at
/// application priority, over the desktop's.
pub(crate) fn pin_look() {
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_enable_animations(false);
        settings.set_gtk_font_name(Some("Adwaita Sans 11"));
        settings.set_gtk_xft_antialias(1);
        settings.set_gtk_xft_hinting(1);
        settings.set_gtk_xft_hintstyle(Some("hintslight"));
        settings.set_gtk_xft_rgba(Some("none"));
        settings.set_gtk_xft_dpi(96 * 1024);
        settings.set_gtk_hint_font_metrics(true);
        // A text cursor drawn in a shot is drawn the same every time.
        settings.set_gtk_cursor_blink(false);
    }
}

/// `Ok` when `condition` holds, else `name`.
fn check(condition: bool, name: &'static str) -> Readiness {
    if condition { Ok(()) } else { Err(name) }
}

/// Brings the window to `shot` through the review controls' actions, as a reviewer would.
fn set_up(shot: Shot, app: &Application, window: &Window) {
    let Some(controls) = app.demo_controls() else {
        return;
    };
    // The dialog of the shot before is closed, and its fans at zero shown only by the shot that
    // asks: the session keeps both. State 17's alert stays for its other widths and styles: only
    // its state's close opens it.
    if shot.state != State::NO_TRAY || window.close_alert().is_none() {
        app.call_off_close();
        window.close_dialog();
    }
    if !shows_fans_at_zero(shot) {
        window.sensors_view().show_fans_at_zero(false);
    }
    // The share dialog's switches, which are Preferences' too, are on for its shot of them only.
    let private = shot.scenario == Some(manifest::PRIVATE);
    let settings = gtk::gio::Settings::new(crate::config::APP_ID);
    for key in [
        crate::settings::INCLUDE_SERIAL_NUMBERS,
        crate::settings::INCLUDE_HOST_NAME,
    ] {
        if settings.boolean(key) != private && settings.set_boolean(key, private).is_err() {
            tracing::error!("Capture: the setting {key} could not be set");
        }
    }
    // The window goes back to its base when a state is applied: the state first, then the rest.
    if controls.machine_value() != shot.machine {
        app.activate_action("demo-machine", Some(&shot.machine.letter().to_variant()));
    }
    let case = shot.case();
    if controls.case_value() != case {
        app.activate_action("demo-case", Some(&case.id().to_variant()));
    }
    if controls.state_value() != shot.state {
        app.activate_action("demo-state", Some(&shot.state.number().to_variant()));
    }
    // The desktop's switches, after the state that sets them: Preferences' subtitles, state 17.
    let tray = shot.state.tray_available() && shot.scenario != Some(manifest::NO_TRAY);
    let background = shot.scenario != Some(manifest::DENIED);
    if controls.tray_available() != tray {
        controls.set_tray_available(tray);
    }
    if controls.background_allowed() != background {
        controls.set_background_allowed(background);
    }
    app.activate_action("demo-style", Some(&shot.look.style().id().to_variant()));
    if controls.narrow() != shot.width.narrow() {
        app.activate_action("demo-narrow", None);
    }
    let (width, height) = shot.width.size();
    window.unmaximize();
    window.set_default_size(width, height);
    // A page's view; a state's shot on the Test view, which applying its state shows unless the
    // state was already applied. A result page the shot before opened stays.
    let result_shown = shot.result.is_some_and(|run| {
        pages::result_directory(app, run, shot.state, shot.machine)
            .is_some_and(|directory| pages::shows_result(window, &directory))
    });
    if (shot.page() || !window.shows_test_view()) && !result_shown {
        pages::show_view(window, shot.view);
    }
}

/// Whether `shot` shows the fans at zero ("Show"): the shot of them, and the shot of the hidden
/// sensor, A's "CPU Fan", which reads 0 RPM.
fn shows_fans_at_zero(shot: Shot) -> bool {
    matches!(shot.scenario, Some(manifest::FANS | manifest::HIDDEN))
}

/// Where the run view of `shot` scrolls to, its first error opened for the errors' shots.
fn scroll_target(shot: Shot, window: &Window) -> ScrollTo {
    match shot.scenario {
        Some(manifest::GRAPH) => ScrollTo::Graph,
        Some(manifest::INFERRED) => ScrollTo::Cooling,
        Some(scenario @ (manifest::ERRORS | manifest::MEMORY_ERROR)) => {
            // The first error open, as a reviewer would open it; a memory error's histogram,
            // under its rows, at the end of the view.
            if let Some(first) = window
                .test_view()
                .run_view()
                .errors_section()
                .expanders()
                .first()
            {
                first.set_expanded(true);
            }
            if scenario == manifest::MEMORY_ERROR {
                ScrollTo::End
            } else {
                ScrollTo::Errors
            }
        }
        // The sections at the end of a finished run: the hardware whole, the statistics above it.
        Some(manifest::RESULT | manifest::LOAD_AND_IDLE) => ScrollTo::End,
        Some(_) | None => ScrollTo::Top,
    }
}

/// Whether `window` shows the alert of the scenario `start-failed`, with its response "Save a
/// Support Report…". Applying the case shows it; a shot after the first, whose set-up closed it,
/// asks for it again, once.
fn start_failed_ready(app: &Application, window: &Window, requested: &Requested) -> Readiness {
    let heading = crate::words::run::verdict::start_failed_heading();
    let shown = window
        .visible_dialog()
        .and_downcast::<adw::AlertDialog>()
        .is_some_and(|alert| {
            alert.heading().as_deref() == Some(heading.as_str()) && alert.has_response("report")
        });
    if !shown && !window.dialog_open() && !requested.dialog.replace(true) {
        app.demo_start_failed();
    }
    check(
        shown,
        "the alert of a start that failed is shown, with its support report",
    )
}

/// Whether `window` shows `shot` completely. Every shot checks first that the demo shows its
/// machine and state, so that none can pass on another; the conditions of the state follow.
fn ready(shot: Shot, app: &Application, window: &Window, requested: &Requested) -> Readiness {
    check(
        app.demo_applied() == Some((shot.machine, shot.state)),
        "the demo has applied the shot's machine and state",
    )?;
    check(
        app.demo_case() == Some(shot.case()),
        "the demo has applied the shot's case",
    )?;
    check(
        app.demo_sensors_applied(),
        "the sensor settings are those of the shot's case",
    )?;
    check(
        app.conditions()
            .and_then(crate::conditions::Conditions::demo_machine)
            == Some(shot.machine),
        "the conditions read the shot's machine",
    )?;
    // A window whose content is not yet mapped and laid out at the window's size draws its
    // background alone.
    let (width, height) = shot.width.size();
    check(
        window.is_mapped()
            && window.content().is_some_and(|content| {
                content.is_mapped() && content.width() == width && content.height() == height
            }),
        "the window's content is mapped and laid out at the shot's size",
    )?;
    check(
        window.width() == width && window.height() == height,
        "the window has the shot's size",
    )?;
    check(
        adw::StyleManager::default().is_dark() == shot.look.dark(),
        "the window has the shot's style",
    )?;
    match shot.milestone() {
        Milestone::M6a | Milestone::M6b => return page_ready(shot, app, window, requested),
        Milestone::M7_5 if shot.page() => return page_ready(shot, app, window, requested),
        Milestone::M7 => return desktop_ready(shot, app, window, requested),
        Milestone::M4a | Milestone::M4b | Milestone::M7_5 => {}
    }
    if shot.case() == Case::StartFailed {
        return start_failed_ready(app, window, requested);
    }
    check(!window.dialog_open(), "no dialog is open")?;
    if shot.state.milestone() == Milestone::M4b && shot.state.setup_kind_on(shot.machine).is_none()
    {
        return run_view_ready(shot, app, window);
    }
    match shot.state.setup_kind_on(shot.machine) {
        None if shot.state.shows_sequence() => {
            let page = window.sequence_page();
            check(
                page.as_ref()
                    .is_some_and(|page| page.title() == "Curve Tuning" && !page.total().is_empty()),
                "the page of Curve Tuning is shown",
            )?;
            // A page pushed takes the focus into its name, but not every time by the shot's
            // frames: the shot shows it with the focus, the same every time.
            if let Some(name) = page.map(|page| page.name_row().upcast::<gtk::Widget>()) {
                let focused = gtk::prelude::GtkWindowExt::focus(window)
                    .is_some_and(|focus| focus == name || focus.is_ancestor(&name));
                if !focused {
                    name.grab_focus();
                    return Err("the name of the sequence has the focus");
                }
            }
        }
        None => check(window.shows_base(), "the Test view's main page is shown")?,
        Some(kind) => {
            let page = window.setup_page();
            check(
                page.as_ref().and_then(crate::widgets::SetupPage::kind) == Some(kind),
                "the state's setup page is shown",
            )?;
            check(
                page.as_ref().is_some_and(|page| {
                    page.shows_unavailable() == shot.state.shows_unavailable(shot.machine)
                }),
                "the setup page shows the options, or that the test cannot run here",
            )?;
            check(
                page.is_some_and(|page| {
                    page.warning_titles().len() == shot.state.switches(shot.machine).len()
                }),
                "the setup page shows the warnings of the state's conditions",
            )?;
        }
    }
    let view = window.test_view();
    let source = app
        .conditions()
        .and_then(crate::conditions::Conditions::source);
    check(
        source.is_some_and(|source| view.shows(&source)),
        "the Test view shows what it read last of the shot's machine",
    )?;
    state_ready(shot.state, &view)
}

/// The conditions of a shot of M7 over a run: the run at its moment, and the alert of state 17,
/// which the state opens by closing the window, or the dialog the shot opens.
fn desktop_ready(
    shot: Shot,
    app: &Application,
    window: &Window,
    requested: &Requested,
) -> Readiness {
    run_view_ready(shot, app, window)?;
    if shot.dialog.is_some() {
        return dialog_ready(shot, app, window, requested);
    }
    let alert = window.close_alert();
    check(
        alert.as_ref().is_some_and(|alert| {
            window.visible_dialog().as_ref() == Some(alert.upcast_ref())
                && alert.body() == background_words::running_body(AskBody::NoTray)
                && alert.has_response("keep")
                && alert.has_response("stop")
                && !alert.has_response("background")
        }),
        "the alert “A Test Is Running” of a desktop with no tray is shown, with two responses",
    )
}

/// The conditions of a demo page: the shot's view drawn for its machine as the shot asks, then its
/// result page and its dialog, each opened once (`requested`) and polled until it shows what the
/// shot asks.
fn page_ready(shot: Shot, app: &Application, window: &Window, requested: &Requested) -> Readiness {
    if shot.scenario == Some(manifest::RETEST) {
        return retest_ready(shot, app, window, requested);
    }
    let Some(source) = app
        .conditions()
        .and_then(crate::conditions::Conditions::source)
    else {
        return Err("the conditions read the shot's machine");
    };
    check(
        window.shows_view(shot.view.id()),
        "the window shows the shot's view",
    )?;
    match shot.view {
        View::Sensors => {
            let view = window.sensors_view();
            check(
                view.shows(&source),
                "the Sensors view shows the shot's machine",
            )?;
            check(
                view.show_fans_at_zero(shows_fans_at_zero(shot)),
                "the Sensors view shows its fans at zero as the shot asks",
            )?;
            check(
                view.property::<bool>("show-hidden") == (shot.case() == Case::HiddenFan),
                "\"Show Hidden Sensors\" is on for the shot of the hidden sensor only",
            )?;
            // The hidden sensor, the fans at zero and the derived power are below the first
            // screen; a dialog shows over the view's top.
            let target = match (shot.dialog, shot.scenario) {
                (None, Some(manifest::HIDDEN)) => ScrollTarget::Row(HIDDEN_SENSOR),
                (None, Some(manifest::FANS)) => ScrollTarget::FansAtZero,
                (None, Some(manifest::DERIVED)) => ScrollTarget::DerivedPower,
                _ => ScrollTarget::Top,
            };
            check(
                view.scroll_to(target),
                "the Sensors view is scrolled to its top or to the row the shot shows",
            )?;
        }
        View::Hardware => check(
            window.hardware_view().0.shows(&source),
            "the Hardware view shows the shot's machine",
        )?,
        View::History => history_ready(shot, app, window)?,
        View::Test if shot.result.is_none() => {
            check(window.shows_base(), "the Test view's main page is shown")?;
        }
        View::Test => {}
    }
    if let Some(run) = shot.result {
        result_ready(shot, run, app, window, requested)?;
    }
    dialog_ready(shot, app, window, requested)
}

/// The conditions of the shot of a retest's setup page: the shot's result page opened, then its
/// "Retest Affected Cores…" activated once (`requested`), until the Core by Core page of the
/// retest shows over the Test view.
fn retest_ready(
    shot: Shot,
    app: &Application,
    window: &Window,
    requested: &Requested,
) -> Readiness {
    if window
        .setup_page()
        .is_some_and(|page| page.retests() && page.is_mapped())
    {
        return check(!window.dialog_open(), "no dialog is open");
    }
    let Some(run) = shot.result else {
        return Err("the shot names its run");
    };
    if !requested.dialog.get() {
        if !window.shows_view(shot.view.id()) {
            pages::show_view(window, shot.view);
            return Err("the window shows the shot's view");
        }
        result_ready(shot, run, app, window, requested)?;
        let activated = window.result_page().is_some_and(|page| {
            gtk::prelude::WidgetExt::activate_action(&page, "result.retest", None).is_ok()
        });
        requested.dialog.set(activated);
    }
    Err("the setup page of the retest is shown")
}

/// The conditions of a page's dialog: none open when the shot asks for none, else the shot's,
/// opened once (`requested`) and showing what the shot asks.
fn dialog_ready(
    shot: Shot,
    app: &Application,
    window: &Window,
    requested: &Requested,
) -> Readiness {
    let Some(dialog) = shot.dialog else {
        return check(!window.dialog_open(), "no dialog is open");
    };
    if !requested.dialog.get() {
        requested
            .dialog
            .set(pages::open_dialog(app, window, dialog, shot.case()));
        return Err("the shot's dialog is open");
    }
    check(
        pages::shows_dialog(window, dialog),
        "the shot's dialog is open",
    )?;
    let shown = window.visible_dialog();
    match dialog {
        Dialog::DerivedPower => check(
            shown
                .and_downcast::<DerivedPowerDialog>()
                .is_some_and(|open| {
                    open.now_text().contains(" W ")
                        && open.offers_turn_off() == (shot.case() == Case::DerivedPower)
                }),
            "the Derived Power dialog shows the power now, and \"Turn Off\" when it is set up",
        ),
        Dialog::Preferences => {
            let Some(preferences) = shown.and_downcast::<PreferencesDialog>() else {
                return Err("the shot's dialog is open");
            };
            let page = if shot.scenario == Some(manifest::DATA) {
                pages::DATA_PAGE
            } else {
                pages::GENERAL_PAGE
            };
            if preferences.visible_page_name().as_deref() != Some(page) {
                preferences.set_visible_page_name(page);
                return Err("Preferences shows the shot's page");
            }
            let subtitle = match shot.scenario {
                Some(manifest::NO_TRAY) => Subtitle::NoTray,
                Some(manifest::DENIED) => Subtitle::NotAllowed,
                _ => Subtitle::Reachable,
            };
            check(
                preferences.close_subtitle() == background_words::subtitle(subtitle),
                "Preferences tells what closing the window does on the shot's desktop",
            )?;
            check(
                preferences.shows_machine(),
                "Preferences shows what it read of the machine",
            )
        }
        Dialog::About if shot.scenario == Some(manifest::TROUBLESHOOTING) => check(
            shown
                .and_downcast::<adw::AboutDialog>()
                .is_some_and(|about| pages::show_troubleshooting(&about)),
            "About shows its page \"Troubleshooting\"",
        ),
        Dialog::Share => {
            let private = shot.scenario == Some(manifest::PRIVATE);
            check(
                shown.and_downcast::<ShareDialog>().is_some_and(|share| {
                    share
                        .switches()
                        .iter()
                        .all(|switch| switch.is_active() == private)
                        && !share.preview().is_empty()
                        && share.preview() == share.text()
                }),
                "the share dialog shows its text, its switches as the shot asks",
            )
        }
        Dialog::Shortcuts
        | Dialog::About
        | Dialog::RenameSensor
        | Dialog::DeleteResult
        | Dialog::ClearHistory
        | Dialog::Report
        | Dialog::CloseRunning
        | Dialog::QuitRunning => Ok(()),
    }
}

/// The History view's conditions: the history read and listed whole, the seeded runs of the shot's
/// state on its machine, newest first; none in state 1.
fn history_ready(shot: Shot, app: &Application, window: &Window) -> Readiness {
    let Some(history) = app.history() else {
        return Err("the history is read");
    };
    check(
        history.is_loaded() && !history.is_reading(),
        "the history is read",
    )?;
    let now_ms = u64::try_from(crate::time::now().as_millisecond()).unwrap_or_default();
    let seeded: Vec<String> = if shot.state == State::FIRST_START {
        Vec::new()
    } else {
        seed::history(shot.machine, now_ms)
            .into_iter()
            .map(|run| run.title)
            .collect()
    };
    let (view, _) = window.history_view();
    let shown: Vec<String> = view.shown().into_iter().map(|row| row.title).collect();
    check(
        shown == seeded && view.is_empty() == seeded.is_empty(),
        "the History view lists the seeded runs of the shot's machine",
    )
}

/// The conditions of a shot's result page: the record of `run` listed, its page opened once
/// (`requested`) and shown on top, mapped.
fn result_ready(
    shot: Shot,
    run: PastRun,
    app: &Application,
    window: &Window,
    requested: &Requested,
) -> Readiness {
    let Some(directory) = pages::result_directory(app, run, shot.state, shot.machine) else {
        return Err("the history lists the shot's run");
    };
    if !pages::shows_result(window, &directory) {
        if window.result_page().is_some() {
            // Another run's page, left by the shot before.
            window.show_main_page();
        } else if !requested.result.get() {
            requested
                .result
                .set(pages::open_result(app, window, run, directory));
        }
        return Err("the result page of the shot's run is shown");
    }
    check(
        window.result_page().is_some_and(|page| page.is_mapped()),
        "the result page of the shot's run is shown",
    )
}

/// The run view's conditions of a shot of a run's state: the run at the state's moment, shown
/// completely and scrolled as the shot asks.
fn run_view_ready(shot: Shot, app: &Application, window: &Window) -> Readiness {
    // The view of a run shows it at the state's moment (the run view's own conditions come
    // with it).
    check(
        app.demo_run_at_moment(),
        "the state's run stands at its moment",
    )?;
    let source = app
        .conditions()
        .and_then(crate::conditions::Conditions::source);
    check(
        source.is_some_and(|source| window.test_view().shows(&source)),
        "the Test view shows what it read last of the shot's machine",
    )?;
    check(
        window.test_view().shows_run_completely(),
        "the run view shows the run's header while it lives, its verdict once it is done",
    )?;
    if matches!(
        shot.scenario,
        Some(manifest::RESULT | manifest::LOAD_AND_IDLE)
    ) {
        check(
            window.test_view().run_view().result_sections().is_visible(),
            "the finished run shows its sections",
        )?;
    }
    if matches!(shot.state, State::COOLING | State::NOT_SETTLED) {
        check(
            window.test_view().run_view().cooling_card().is_visible(),
            "the Cooling result shows its card",
        )?;
    }
    let to = scroll_target(shot, window);
    if matches!(
        shot.scenario,
        Some(manifest::ERRORS | manifest::MEMORY_ERROR)
    ) {
        check(
            window
                .test_view()
                .run_view()
                .errors_section()
                .expanders()
                .first()
                .is_some_and(adw::prelude::ExpanderRowExt::is_expanded),
            "the first error is open",
        )?;
    }
    check(
        window.test_view().scroll_run_view(to),
        "the run view is scrolled to its top, a card, a section or its end, as the shot asks",
    )
}

/// The conditions of `state` itself, on the Test view.
fn state_ready(state: State, view: &crate::widgets::TestView) -> Readiness {
    let first_start = view.quick_check_title() == words::quick_check_title(true);
    match state {
        State::FIRST_START => {
            check(
                first_start,
                "the quick-check card has its first-start wording",
            )?;
            check(!view.shows_interrupted(), "no card for an interrupted run")
        }
        State::INTERRUPTED => {
            check(!first_start, "the quick-check card has its usual wording")?;
            check(
                view.shows_interrupted(),
                "the card for an interrupted run is shown",
            )
        }
        _ => {
            check(!first_start, "the quick-check card has its usual wording")?;
            check(!view.shows_interrupted(), "no card for an interrupted run")
        }
    }
}

/// What the run waits for next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Waiting {
    /// The timer polls shot `index`.
    Poll(usize),
    /// A frame-clock tick, or the timer.
    Frame,
    /// Nothing: the run is over.
    Finished,
}

/// The running capture.
struct Runner {
    shots: Vec<Planned>,
    dir: PathBuf,
    driver: RefCell<Driver>,
    waiting: Cell<Waiting>,
    /// What the shot set up last asked for.
    requested: Requested,
    /// When the run started, in GLib's monotonic microseconds.
    started: i64,
    app: glib::WeakRef<Application>,
    window: glib::WeakRef<Window>,
}

/// Starts the capture of `capture` in `window` of `app`: when it ends, the application quits.
pub(crate) fn start(app: &Application, window: &Window, capture: &Capture) {
    let shots = match planned(capture.set, capture.never_ready) {
        Ok(shots) => shots,
        Err(error) => {
            app.fail_capture(&format!("the manifest is not valid: {error}"));
            return;
        }
    };
    // The store listing shows Cautes as it is installed from Flathub: no Devel stripes.
    if capture.set == ShotSet::Store {
        window.remove_css_class("devel");
    }
    if let Err(error) = fs::create_dir_all(&capture.dir) {
        app.fail_capture(&format!("{}: {error}", capture.dir.display()));
        return;
    }
    let plans = shots
        .iter()
        .map(|shot| ShotPlan {
            name: shot.name(),
            timeout: shot.timeout(),
        })
        .collect();
    let count = u32::try_from(shots.len()).unwrap_or(u32::MAX);
    let deadline = (DEADLINE_PER_SHOT * count).max(MIN_DEADLINE);
    let runner = Rc::new(Runner {
        shots,
        dir: capture.dir.clone(),
        driver: RefCell::new(Driver::new(plans, deadline)),
        waiting: Cell::new(Waiting::Finished),
        requested: Requested::default(),
        started: glib::monotonic_time(),
        app: app.downgrade(),
        window: window.downgrade(),
    });
    runner.feed(Input::Start);

    let timer = Rc::clone(&runner);
    glib::timeout_add_local(POLL_INTERVAL, move || timer.on_timer());
    window.add_tick_callback(move |_, _| runner.on_frame());
}

impl Runner {
    /// The time since the run started.
    fn elapsed(&self) -> Duration {
        let micros = glib::monotonic_time().saturating_sub(self.started);
        Duration::from_micros(u64::try_from(micros).unwrap_or_default())
    }

    /// Polls the shot, or reports a frame wait idle.
    fn on_timer(&self) -> glib::ControlFlow {
        match self.waiting.get() {
            Waiting::Poll(index) => return self.poll(index),
            Waiting::Frame => self.feed(Input::Idle),
            Waiting::Finished => return glib::ControlFlow::Break,
        }
        glib::ControlFlow::Continue
    }

    /// Counts a frame the run waits for.
    fn on_frame(&self) -> glib::ControlFlow {
        match self.waiting.get() {
            Waiting::Frame => self.feed(Input::Frame),
            Waiting::Poll(_) => {}
            Waiting::Finished => return glib::ControlFlow::Break,
        }
        glib::ControlFlow::Continue
    }

    /// Polls shot `index` and passes the answer on.
    fn poll(&self, index: usize) -> glib::ControlFlow {
        let (Some(app), Some(window)) = (self.app.upgrade(), self.window.upgrade()) else {
            return glib::ControlFlow::Break;
        };
        let readiness = match self.shots[index].shot() {
            Some(shot) => ready(shot, &app, &window, &self.requested),
            None => Err(NEVER_READY_CONDITION),
        };
        self.feed(Input::Polled(readiness));
        glib::ControlFlow::Continue
    }

    /// Passes `input` to the driver and carries its actions out.
    fn feed(&self, input: Input) {
        let (Some(app), Some(window)) = (self.app.upgrade(), self.window.upgrade()) else {
            self.waiting.set(Waiting::Finished);
            return;
        };
        let mut input = input;
        loop {
            let action = self.driver.borrow_mut().step(input, self.elapsed());
            match action {
                Action::SetUp(index) => {
                    let shot = self.shots[index];
                    tracing::info!("Capture: setting up {}", shot.name());
                    self.requested.reset();
                    if let Some(shot) = shot.shot() {
                        set_up(shot, &app, &window);
                    }
                    self.waiting.set(Waiting::Poll(index));
                }
                Action::Poll(index) => self.waiting.set(Waiting::Poll(index)),
                Action::WaitFrame => self.waiting.set(Waiting::Frame),
                Action::Capture(index) => {
                    let name = self.shots[index].name();
                    match capture(&window, &self.dir, &name) {
                        Ok(Captured::Saved) => {
                            input = Input::Captured;
                            continue;
                        }
                        Ok(Captured::Blank) => {
                            tracing::info!("Capture: {name} drew nothing yet, polled again");
                            input = Input::Polled(Err(BLANK_CONDITION));
                            continue;
                        }
                        Err(message) => {
                            self.waiting.set(Waiting::Finished);
                            app.fail_capture(&message);
                        }
                    }
                }
                Action::Done => {
                    self.waiting.set(Waiting::Finished);
                    tracing::info!("Capture: done");
                    app.quit();
                }
                Action::Fail { shot, condition } => {
                    self.waiting.set(Waiting::Finished);
                    app.fail_capture(&format!(
                        "shot {shot} was never ready: not met: {condition}"
                    ));
                }
            }
            break;
        }
    }
}

/// The condition of a capture that drew nothing.
const BLANK_CONDITION: &str = "the window drew its content";

/// What a capture did.
enum Captured {
    /// The shot is saved.
    Saved,
    /// The window drew its background alone, as it can in the first frames after the start: the
    /// shot is not saved.
    Blank,
}

/// Saves `window` as `<dir>/<name>.png`, unless it drew nothing yet.
fn capture(window: &Window, dir: &Path, name: &str) -> Result<Captured, String> {
    let scale = window.scale_factor();
    if scale != 1 {
        return Err(format!(
            "shot {name}: the window's scale factor is {scale}, not 1"
        ));
    }
    let texture = render(window).map_err(|error| format!("shot {name}: {error}"))?;
    if is_blank(&texture) {
        return Ok(Captured::Blank);
    }
    let path = dir.join(format!("{name}.png"));
    save(&texture, &path).map_err(|error| format!("shot {name}: {error}"))?;
    tracing::info!("Capture: saved {}", path.display());
    Ok(Captured::Saved)
}

/// Whether the window inside `texture`, its rounded corners left out, is one colour: it drew its
/// background and nothing on it.
fn is_blank(texture: &gdk::Texture) -> bool {
    let (Ok(width), Ok(height)) = (
        usize::try_from(texture.width()),
        usize::try_from(texture.height()),
    ) else {
        return false;
    };
    let stride = width * 4;
    let mut pixels = vec![0; stride * height];
    texture.download(&mut pixels, stride);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the margin and the radius are small positive constants"
    )]
    let inset = (SHADOW_MARGIN + CORNER_RADIUS) as usize;
    if width <= 2 * inset || height <= 2 * inset {
        return false;
    }
    let first = pixels[inset * stride + inset * 4..]
        .as_chunks::<4>()
        .0
        .first()
        .copied();
    (inset..height - inset).all(|row| {
        pixels[row * stride + inset * 4..row * stride + (width - inset) * 4]
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| Some(*pixel) == first)
    })
}

/// The window's corner radius, libadwaita's `--window-radius`: the headless compositor shows the
/// window tiled, with square corners, so the shot rounds them itself.
const CORNER_RADIUS: f32 = 15.0;

/// The transparent border around the window that holds its shadow.
const SHADOW_MARGIN: f32 = 32.0;

/// libadwaita's `window.csd` box-shadow, outermost first: (opacity, spread, blur radius).
const SHADOW: [(f32, f32, f32); 3] = [(0.15, 5.0, 14.0), (0.10, 2.0, 5.0), (0.05, 1.0, 0.0)];

/// Renders `window` as it is now, with rounded corners and libadwaita's window shadow on a
/// transparent margin, with the window's own renderer, and saves it to `path`: the demo check's
/// shots.
#[cfg(test)]
pub(super) fn save_png(window: &Window, path: &Path) -> Result<(), String> {
    save(&render(window)?, path)
}

/// Saves `texture` to `path` as a PNG.
fn save(texture: &gdk::Texture, path: &Path) -> Result<(), String> {
    texture
        .save_to_png(path)
        .map_err(|error| format!("cannot save {}: {error}", path.display()))
}

/// Renders `window` as it is now, with rounded corners and libadwaita's window shadow on a
/// transparent margin, with the window's own renderer.
fn render(window: &Window) -> Result<gdk::Texture, String> {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a window is a few thousand pixels at most, exact in an f32"
    )]
    let (width, height) = (window.width() as f32, window.height() as f32);
    let margin = SHADOW_MARGIN;
    let frame = gsk::RoundedRect::from_rect(
        graphene::Rect::new(margin, margin, width, height),
        CORNER_RADIUS,
    );
    let snapshot = gtk::Snapshot::new();
    for &(opacity, spread, blur) in &SHADOW {
        snapshot.append_outset_shadow(
            &frame,
            &gdk::RGBA::new(0.0, 0.0, 0.0, opacity),
            0.0,
            0.0,
            spread,
            blur,
        );
    }
    snapshot.push_rounded_clip(&frame);
    snapshot.save();
    snapshot.translate(&graphene::Point::new(margin, margin));
    gtk::WidgetPaintable::new(Some(window)).snapshot(
        &snapshot,
        f64::from(width),
        f64::from(height),
    );
    snapshot.restore();
    snapshot.pop();
    let node = snapshot
        .to_node()
        .ok_or_else(|| "the window drew nothing".to_owned())?;
    let renderer = window
        .renderer()
        .ok_or_else(|| "the window has no renderer".to_owned())?;
    let viewport = graphene::Rect::new(0.0, 0.0, width + 2.0 * margin, height + 2.0 * margin);
    Ok(renderer.render_texture(node, Some(&viewport)))
}

#[cfg(test)]
mod tests;
