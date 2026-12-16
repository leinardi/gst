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

//! `StressTestView`: the Test view while no run is on display (ui.md 905 to 1114). What it shows
//! is built off the main thread (`test_view_model`) from the machine's facts, the history and the
//! sequences, under a ticket, so an older answer never replaces a newer one; the view lays it out
//! and carries out the actions of its cards and rows.

mod actions;
mod run;

pub(crate) use run::ScrollTo;
mod starting;

use std::sync::Arc;

use adw::{prelude::*, subclass::prelude::*};
use gtk::{
    gio,
    glib::{self, clone},
};

use crate::{
    application::Application,
    config, history_index,
    machine_reads::MachineReads,
    machine_source::MachineSource,
    sequences, settings, test_view_model,
    test_view_model::{Model, NoEngines, SequenceRow, TestRow},
    time,
};

mod imp {
    use std::{
        cell::{Cell, OnceCell, RefCell},
        sync::Arc,
    };

    use adw::subclass::prelude::*;
    use gtk::{gio, glib, prelude::*};

    use crate::{
        application::Application,
        conditions::Conditions,
        machine_source::MachineSource,
        test_view_model::{Loads, Model},
        widgets::{InterruptedCard, QuickCheckCard, RunView},
    };

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/com/leinardi/Cautes/ui/test-view.ui")]
    pub struct TestView {
        #[template_child]
        pub pages: TemplateChild<gtk::Stack>,
        #[template_child]
        pub run_view: TemplateChild<RunView>,
        /// Where a shot last scrolled the run view, how many frames in a row found it there, and
        /// the last of them.
        pub(super) scrolled_to: Cell<Option<(f64, u32, i64)>>,
        /// What the errors and the events shown were made from, so that they are made again
        /// only when it changes.
        pub(super) lists_key: Cell<Option<super::run::ListsKey>>,
        #[template_child]
        pub content: TemplateChild<gtk::Box>,
        #[template_child]
        pub interrupted_card: TemplateChild<InterruptedCard>,
        #[template_child]
        pub no_engines: TemplateChild<adw::StatusPage>,
        #[template_child]
        pub engines_group: TemplateChild<adw::PreferencesGroup>,
        /// The rows of the engines on the page "No Test Engines Installed".
        pub(crate) engine_rows: RefCell<Vec<adw::ActionRow>>,
        #[template_child]
        pub quick_check_card: TemplateChild<QuickCheckCard>,
        #[template_child]
        pub tests_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub sequences_group: TemplateChild<adw::PreferencesGroup>,
        /// The application, once bound.
        pub(crate) app: glib::WeakRef<Application>,
        /// The rows built for the last model, removed before the next one's.
        pub(crate) rows: RefCell<Vec<(adw::PreferencesGroup, adw::ActionRow)>>,
        /// The model shown, and the machine it was built for.
        pub(crate) shown: RefCell<Option<(Model, Arc<MachineSource>)>>,
        /// The loads asked for: only the last one's answer is shown.
        pub(crate) loads: Loads,
        /// The setup pages asked for: only the last is opened.
        pub(crate) opening: Loads,
        /// The handler of the machine's changes, on the application's conditions.
        pub(crate) source_handler:
            RefCell<Option<(glib::WeakRef<Conditions>, glib::SignalHandlerId)>>,
        /// The handler on the history, whose last runs and interrupted card the view shows.
        pub(crate) history_handler: RefCell<
            Option<(
                glib::WeakRef<crate::history::History>,
                glib::SignalHandlerId,
            )>,
        >,
        /// The handler on the application's sensor settings, whose names the run view shows.
        pub(crate) names_handler: RefCell<
            Option<(
                glib::WeakRef<crate::application::Application>,
                glib::SignalHandlerId,
            )>,
        >,
        /// Whether the window is narrow.
        pub(crate) narrow: Cell<bool>,
        /// The settings whose temperature unit the view follows.
        pub(crate) settings: OnceCell<gio::Settings>,
        /// Whether a start is being prepared or waits in its alert: another is ignored meanwhile.
        pub(crate) starting: Cell<bool>,
        /// The handlers on the application's run.
        pub(crate) run_handlers: RefCell<
            Option<(
                glib::WeakRef<crate::run::StressRun>,
                Vec<glib::SignalHandlerId>,
            )>,
        >,
        /// The number of the run "Done" dismissed.
        pub(crate) dismissed: Cell<u64>,
        /// The verdict card made, for a run's number, a temperature unit and the day it was made.
        pub(crate) verdict:
            RefCell<Option<(super::run::VerdictKey, crate::run_view_model::VerdictCard)>>,
        /// The local time zone, read off the main thread once, which dates the verdict.
        pub(crate) zone: RefCell<Option<jiff::tz::TimeZone>>,
        /// The value the CPU map's switch shows, kept from one run to the next.
        pub(crate) map_value: Cell<crate::words::run::map::Value>,
        /// The run's graph frame with the user's names (rule 5): made again when the run's frame
        /// or the names change.
        pub(crate) named_graph: RefCell<Option<super::run::NamedGraph>>,
        /// The last start prepared, for the checks.
        #[cfg(test)]
        pub(crate) last_prepared: RefCell<Option<crate::start::Prepared>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TestView {
        const NAME: &'static str = "StressTestView";
        type Type = super::TestView;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            InterruptedCard::ensure_type();
            QuickCheckCard::ensure_type();
            RunView::ensure_type();
            klass.bind_template();
            super::actions::install(klass);
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for TestView {
        fn dispose(&self) {
            if let Some((conditions, handler)) = self.source_handler.take()
                && let Some(conditions) = conditions.upgrade()
            {
                conditions.disconnect(handler);
            }
            if let Some((app, handler)) = self.names_handler.take()
                && let Some(app) = app.upgrade()
            {
                app.disconnect(handler);
            }
            if let Some((history, handler)) = self.history_handler.take()
                && let Some(history) = history.upgrade()
            {
                history.disconnect(handler);
            }
            if let Some((run, handlers)) = self.run_handlers.take()
                && let Some(run) = run.upgrade()
            {
                for handler in handlers {
                    run.disconnect(handler);
                }
            }
        }

        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: std::sync::LazyLock<Vec<glib::ParamSpec>> =
                std::sync::LazyLock::new(|| {
                    vec![glib::ParamSpecBoolean::builder("narrow").build()]
                });
            PROPERTIES.as_ref()
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            if pspec.name() == "narrow" {
                self.obj().set_narrow(value.get().unwrap_or_default());
            }
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "narrow" => self.narrow.get().to_value(),
                _ => glib::Value::from_type(pspec.value_type()),
            }
        }
    }

    impl WidgetImpl for TestView {}
    impl BinImpl for TestView {}
}

/// Where a setup page may open from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Opening {
    /// Only while the Test view's main page is shown: a test chosen there.
    FromMain,
    /// From any page, after returning to the Test view's main page: a retest asked for on a
    /// result.
    OverAnyPage,
}

glib::wrapper! {
    pub struct TestView(ObjectSubclass<imp::TestView>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for TestView {
    fn default() -> Self {
        glib::Object::new()
    }
}

/// The margin around the view's column and the gap between its parts, wide and narrow (ui.md 610).
const SPACING: (i32, i32) = (24, 12);

impl TestView {
    /// Shows the machine, the history and the sequences of `app`, now and whenever its machine or
    /// the temperature unit changes.
    pub(crate) fn bind(&self, app: &Application) {
        self.imp().app.set(Some(app));
        if let Some(conditions) = app.conditions() {
            let handler = conditions.connect_local(
                "source-changed",
                false,
                clone!(
                    #[weak(rename_to = view)]
                    self,
                    #[upgrade_or]
                    None,
                    move |_| {
                        view.refresh();
                        None
                    }
                ),
            );
            self.imp()
                .source_handler
                .replace(Some((conditions.downgrade(), handler)));
        }
        // A rename shows at once in the run view and the interrupted card (rule 5).
        let names = app.connect_sensor_settings_changed(clone!(
            #[weak(rename_to = view)]
            self,
            move || view.refresh()
        ));
        self.imp()
            .names_handler
            .replace(Some((app.downgrade(), names)));
        // The history read again (a run ended and saved, a result deleted, the history cleared).
        if let Some(history) = app.history() {
            let handler = history.connect_changed(clone!(
                #[weak(rename_to = view)]
                self,
                move || view.refresh()
            ));
            self.imp()
                .history_handler
                .replace(Some((history.downgrade(), handler)));
        }
        let settings = gio::Settings::new(config::APP_ID);
        // Every preference applies at once (rule 16): the unit, the stops, the first error. The
        // other keys (the window's size, the dismissed run) change nothing the view shows.
        settings.connect_changed(
            None,
            clone!(
                #[weak(rename_to = view)]
                self,
                move |_, key| {
                    if settings::PREFERENCES.contains(&key) {
                        view.refresh();
                    }
                }
            ),
        );
        // Kept with the view, so its handler lives as long as the view does.
        self.imp().settings.set(settings).ok();
        self.follow_run(app);
        self.refresh();
    }

    pub(crate) fn app(&self) -> Option<Application> {
        self.imp().app.upgrade()
    }

    /// The machine's reads, shared by the views.
    pub(crate) fn reads(&self) -> Option<Arc<MachineReads>> {
        self.app()
            .and_then(|app| app.conditions().map(crate::conditions::Conditions::reads))
    }

    /// "Check Again" on the page "No Test Engines Installed": the engines are looked for again.
    pub(crate) fn check_engines(&self) {
        if let Some(reads) = self.reads() {
            reads.forget_engines();
        }
        self.refresh();
    }

    /// The machine shown.
    fn source(&self) -> Option<Arc<MachineSource>> {
        self.app().and_then(|app| {
            app.conditions()
                .and_then(crate::conditions::Conditions::source)
        })
    }

    /// Opens the setup page of `kind` with its default options, once the facts of the machine
    /// are read off the main thread. Only the page asked for last opens, and only while the
    /// Test view's main page is still shown and the machine has not changed meanwhile.
    pub(crate) fn open_test(&self, kind: engine::test::Kind) {
        self.open_test_with(Opening::FromMain, move |facts| {
            crate::setup_model::Setup::new(
                engine::test::Test::default_for(kind),
                crate::setup_model::Mode::Run,
                facts,
            )
        });
    }

    /// "Retest Affected Cores…" of the run whose record is in `directory` (ui.md, "Result
    /// page"): the record and this machine's facts read off the main thread, then the Core by
    /// Core setup page with every other core skipped, over the Test view's main page; the toast
    /// with the reason when the retest cannot be made here. The page is the confirmation: its
    /// "Start" goes through the warnings of any start.
    pub(crate) fn retest_record(&self, directory: std::path::PathBuf) {
        let (Some(source), Some(reads)) = (self.source(), self.reads()) else {
            return;
        };
        glib::spawn_future_local(clone!(
            #[weak(rename_to = view)]
            self,
            async move {
                let read = gio::spawn_blocking(move || {
                    let facts = reads.facts(&source);
                    let loaded = engine::record::load(&directory).ok()?;
                    let private = engine::record::private(&directory);
                    Some(crate::retest::Offer::of(
                        &loaded.info,
                        &loaded.state,
                        private.as_ref(),
                        &facts,
                    ))
                })
                .await;
                match read {
                    Ok(Some(crate::retest::Offer::Ready(retest))) => {
                        view.open_test_with(Opening::OverAnyPage, move |facts| {
                            crate::setup_model::Setup::retest(&retest, facts)
                        });
                    }
                    Ok(Some(crate::retest::Offer::Refused(refusal))) => {
                        view.toast(&crate::words::retest::refusal(&refusal));
                    }
                    Ok(Some(crate::retest::Offer::Hidden)) => {
                        tracing::warn!("Retest: the run has no affected core");
                    }
                    Ok(None) => view.toast(&crate::words::run::result::not_read()),
                    Err(_) => tracing::error!("Reading a run for its retest panicked"),
                }
            }
        ));
    }

    /// Opens the setup page `make` makes from the facts of the machine, read off the main thread,
    /// under the rules of [`Self::open_test`]; `opening` says whether it may first return to the
    /// Test view's main page from another page.
    fn open_test_with(
        &self,
        opening: Opening,
        make: impl FnOnce(Arc<crate::machine_source::Facts>) -> crate::setup_model::Setup + 'static,
    ) {
        let Some(source) = self.source() else {
            return;
        };
        let Some(reads) = self.reads() else {
            return;
        };
        let ticket = self.imp().opening.ask();
        glib::spawn_future_local(clone!(
            #[weak(rename_to = view)]
            self,
            async move {
                let wanted = Arc::clone(&source);
                let Ok(facts) = gio::spawn_blocking(move || reads.facts(&wanted)).await else {
                    tracing::error!("Reading the machine for a setup page panicked");
                    return;
                };
                if !view.imp().opening.answer(ticket)
                    || !view
                        .source()
                        .is_some_and(|current| Arc::ptr_eq(&current, &source))
                {
                    return;
                }
                let Some(window) = view.root().and_downcast::<crate::window::Window>() else {
                    return;
                };
                match opening {
                    Opening::FromMain if !window.shows_base() => return,
                    Opening::FromMain => {}
                    Opening::OverAnyPage => window.show_base(),
                }
                let page = crate::widgets::SetupPage::new(make(facts));
                if let Some(conditions) = view.app().as_ref().and_then(Application::conditions) {
                    page.follow(conditions);
                }
                window.push_page(&page);
            }
        ));
    }

    /// Opens the page of the sequence of the menu target `target`, once the facts of the machine
    /// and the sequences are read off the main thread, under the same rules as [`Self::open_test`].
    /// A sequence that is gone by then is not opened, and the view reads the sequences again.
    pub(crate) fn open_sequence(&self, target: &str) {
        let Some(id) = test_view_model::SequenceId::from_target(target) else {
            return;
        };
        let (Some(source), Some(app)) = (self.source(), self.app()) else {
            return;
        };
        let directory = app.paths().sequences.clone();
        let Some(reads) = self.reads() else {
            return;
        };
        let ticket = self.imp().opening.ask();
        glib::spawn_future_local(clone!(
            #[weak(rename_to = view)]
            self,
            async move {
                let wanted = Arc::clone(&source);
                let read = gio::spawn_blocking(move || {
                    let facts = reads.facts(&wanted);
                    let stored = sequences::load_all(&directory);
                    crate::sequence_model::Editor::open(&id, &stored, facts)
                })
                .await;
                let Ok(editor) = read else {
                    tracing::error!("Reading a sequence for its page panicked");
                    return;
                };
                if !view.imp().opening.answer(ticket)
                    || !view
                        .source()
                        .is_some_and(|current| Arc::ptr_eq(&current, &source))
                {
                    return;
                }
                let Some(editor) = editor else {
                    tracing::warn!("The sequence to open is gone");
                    view.refresh();
                    return;
                };
                let Some(window) = view.root().and_downcast::<crate::window::Window>() else {
                    return;
                };
                if window.shows_base() {
                    window.push_page(&crate::widgets::SequencePage::new(editor));
                }
            }
        ));
    }

    /// Reads the sequences again once the queue has written what it was sent.
    pub(crate) fn refresh_after_writes(&self) {
        glib::spawn_future_local(clone!(
            #[weak(rename_to = view)]
            self,
            async move {
                view.until_written().await;
                view.refresh();
            }
        ));
    }

    /// Reads the machine, the history and the sequences again, off the main thread, and shows
    /// them when they come: only the last load asked for is shown. While the machine and its
    /// engines are read the first time, the rows are shown first, waiting with a spinner (ui.md,
    /// "Loading").
    pub(crate) fn refresh(&self) {
        let imp = self.imp();
        let Some(app) = self.app() else {
            return;
        };
        // The verdict is made again in the temperature unit chosen.
        self.update_run();
        let Some(conditions) = app.conditions() else {
            return;
        };
        let Some(source) = conditions.source() else {
            return;
        };
        // The history is read once at start, after retention (rule 48); until then the view
        // waits, and shows when it is read.
        let Some(history) = app.history().filter(|history| history.is_loaded()) else {
            return;
        };
        let entries = history.listed();
        let reads = conditions.reads();
        let paths = app.paths();
        let directory = paths.sequences.clone();
        let settings = gio::Settings::new(config::APP_ID);
        let dismissed = settings::dismissed_interrupted_run(&settings).to_string();
        let unit = settings::temperature_unit(&settings);
        let now = time::now_local();
        let names = app.sensor_settings().unwrap_or_default();
        let ticket = imp.loads.ask();
        glib::spawn_future_local(clone!(
            #[weak(rename_to = view)]
            self,
            async move {
                // With the facts read already, the model is made in one go.
                let read_source = Arc::clone(&source);
                let read = gio::spawn_blocking(move || {
                    let history = history_index::index(&entries, &dismissed);
                    let user = sequences::load_all(&directory);
                    match reads.facts_read(&read_source) {
                        Some(facts) => Ok(test_view_model::build(
                            &facts, &history, &user, &now, unit, &names,
                        )),
                        None => Err(Box::new((reads, history, user, now, names))),
                    }
                })
                .await;
                let model = match read {
                    Ok(Ok(model)) => Ok(model),
                    Ok(Err(waiting)) => {
                        let (reads, history, user, now, names) = *waiting;
                        if !view.imp().loads.is_last(ticket) {
                            return;
                        }
                        view.show(&test_view_model::checking(
                            &history, &user, &now, unit, &names,
                        ));
                        let read_source = Arc::clone(&source);
                        gio::spawn_blocking(move || {
                            let facts = reads.facts(&read_source);
                            test_view_model::build(&facts, &history, &user, &now, unit, &names)
                        })
                        .await
                    }
                    Err(panic) => Err(panic),
                };
                let imp = view.imp();
                if !imp.loads.answer(ticket) {
                    return;
                }
                if let Ok(model) = model {
                    view.show(&model);
                    imp.shown.replace(Some((model, source)));
                } else {
                    tracing::error!("Reading what the Test view shows panicked");
                }
            }
        ));
    }

    /// Whether the view shows the last load asked for, read from `source`: the capture's
    /// readiness.
    pub(crate) fn shows(&self, source: &Arc<MachineSource>) -> bool {
        let imp = self.imp();
        let history_read = self
            .app()
            .and_then(|app| {
                app.history()
                    .map(|history| history.is_loaded() && !history.is_reading())
            })
            .unwrap_or(false);
        history_read
            && imp.loads.settled()
            && imp
                .shown
                .borrow()
                .as_ref()
                .is_some_and(|(_, shown)| Arc::ptr_eq(shown, source))
    }

    /// Whether the card for an interrupted run is shown.
    pub(crate) fn shows_interrupted(&self) -> bool {
        self.imp().interrupted_card.get_visible()
    }

    /// The last start prepared, taken, for the checks.
    #[cfg(test)]
    pub(crate) fn take_prepared(&self) -> Option<crate::start::Prepared> {
        self.imp().last_prepared.take()
    }

    /// The quick-check card's title.
    pub(crate) fn quick_check_title(&self) -> glib::GString {
        self.imp().quick_check_card.title()
    }

    /// The names and the menu targets of the sequences shown, for the demo's check.
    #[cfg(test)]
    pub(crate) fn sequence_targets(&self) -> Vec<(String, String)> {
        self.imp()
            .shown
            .borrow()
            .as_ref()
            .map(|(model, _)| {
                model
                    .sequences
                    .iter()
                    .map(|row| (row.name.clone(), row.id.to_target()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The row of the sequence shown with `id`.
    pub(crate) fn sequence_row(&self, target: &str) -> Option<SequenceRow> {
        let id = test_view_model::SequenceId::from_target(target)?;
        self.imp()
            .shown
            .borrow()
            .as_ref()?
            .0
            .sequences
            .iter()
            .find(|row| row.id == id)
            .cloned()
    }

    fn set_narrow(&self, narrow: bool) {
        let imp = self.imp();
        if imp.narrow.replace(narrow) == narrow {
            return;
        }
        let (margin, gap) = if narrow {
            (SPACING.1, SPACING.1 + 6)
        } else {
            (SPACING.0, SPACING.0)
        };
        imp.content.set_spacing(gap);
        imp.content.set_margin_start(margin);
        imp.content.set_margin_end(margin);
        imp.content.set_margin_top(margin);
        imp.interrupted_card.set_narrow(narrow);
        imp.run_view.set_narrow(narrow);
        imp.run_view.set_margin_start(margin);
        imp.run_view.set_margin_end(margin);
        imp.run_view.set_margin_top(margin);
        imp.quick_check_card.set_narrow(narrow);
        self.notify("narrow");
    }

    /// Shows the page "No Test Engines Installed" in place of the quick check and the tests, or
    /// hides it for `None`.
    fn show_no_engines(&self, page: Option<&NoEngines>) {
        let imp = self.imp();
        imp.no_engines.set_visible(page.is_some());
        imp.quick_check_card.set_visible(page.is_none());
        imp.tests_group.set_visible(page.is_none());
        imp.sequences_group.set_visible(page.is_none());
        for row in imp.engine_rows.take() {
            imp.engines_group.remove(&row);
        }
        let Some(page) = page else {
            return;
        };
        imp.no_engines.set_description(Some(&page.description));
        let rows: Vec<adw::ActionRow> = page
            .engines
            .iter()
            .map(|(title, subtitle)| {
                let row = adw::ActionRow::builder()
                    .title(title)
                    .subtitle(subtitle)
                    .use_markup(false)
                    .build();
                row.add_prefix(&decoration(UNAVAILABLE_ICON));
                row
            })
            .collect();
        for row in &rows {
            imp.engines_group.add(row);
        }
        imp.engine_rows.replace(rows);
    }

    /// Lays `model` out.
    fn show(&self, model: &Model) {
        let imp = self.imp();
        match &model.interrupted {
            Some(card) => {
                imp.interrupted_card.set_card(card.card.clone());
                imp.interrupted_card
                    .set_retest(card.retest.visible(), card.retest.tooltip().as_deref());
                self.action_set_enabled(
                    "test.retest-interrupted",
                    matches!(card.retest, crate::retest::Offer::Ready(_)),
                );
                imp.interrupted_card.set_visible(true);
            }
            None => imp.interrupted_card.set_visible(false),
        }
        imp.quick_check_card.set_model(&model.quick_check);
        self.action_set_enabled("test.start-quick-check", model.quick_check.startable);
        self.show_no_engines(model.no_engines.as_ref());
        for (group, row) in imp.rows.take() {
            group.remove(&row);
        }
        let mut rows = Vec::new();
        for test in &model.tests {
            rows.push((imp.tests_group.get(), test_row(test)));
        }
        for sequence in &model.sequences {
            rows.push((imp.sequences_group.get(), sequence_row(sequence)));
        }
        for (group, row) in &rows {
            group.add(row);
        }
        imp.rows.replace(rows);
    }
}

/// An activatable row that opens a page: a title, a subtitle, an icon before, an arrow after.
fn page_row(title: &str, subtitle: &str, icon: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(title)
        .subtitle(subtitle)
        .use_markup(false)
        .activatable(true)
        .build();
    row.add_prefix(&decoration(icon));
    row
}

/// `row` while the machine is read: a spinner in place of its arrow, and it opens nothing (ui.md,
/// "Loading").
fn waiting(row: adw::ActionRow) -> adw::ActionRow {
    row.set_activatable(false);
    let spinner = gtk::Spinner::builder().valign(gtk::Align::Center).build();
    spinner.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
        "Checking this machine",
    ))]);
    crate::widgets::spin_while_animated(&spinner);
    row.add_suffix(&spinner);
    row
}

/// The icon of a test or an engine that cannot run here.
const UNAVAILABLE_ICON: &str = "action-unavailable-symbolic";

/// An icon that only decorates: the row's title and subtitle say what it means, so assistive
/// technology skips it (ui.md, "Principles").
fn decoration(icon: &str) -> gtk::Image {
    gtk::Image::builder()
        .icon_name(icon)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build()
}

/// The row of a test (ui.md 1004 to 1016): it opens the test's setup page, also when the test
/// cannot run here.
fn test_row(test: &TestRow) -> adw::ActionRow {
    let row = page_row(&test.title, &test.subtitle, test.icon);
    if test.checking {
        return waiting(row);
    }
    row.add_suffix(&decoration("go-next-symbolic"));
    let index = test_view_model::kind_index(test.kind);
    row.set_action_name(Some("test.open-test"));
    row.set_action_target_value(Some(&index.to_variant()));
    row
}

/// The row of a sequence (ui.md 1090 to 1108), with its menu.
fn sequence_row(sequence: &SequenceRow) -> adw::ActionRow {
    let row = page_row(&sequence.name, &sequence.subtitle, sequence.icon);
    if sequence.checking {
        return waiting(row);
    }
    let target = sequence.id.to_target();
    let menu = actions::sequence_menu(&target, sequence.built_in());
    let button = gtk::MenuButton::builder()
        .icon_name("view-more-symbolic")
        .tooltip_text(gettextrs::gettext("Sequence Menu"))
        .menu_model(&menu)
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    row.add_suffix(&button);
    row.add_suffix(&decoration("go-next-symbolic"));
    row.set_action_name(Some("test.open-sequence"));
    row.set_action_target_value(Some(&target.to_variant()));
    row
}
