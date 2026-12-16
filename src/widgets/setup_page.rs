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

//! `StressSetupPage`: the setup page of a test (ui.md 1132 to 1350), pushed over the main page.
//! It shows a GTK-free [`Setup`] and writes every edit through it, so the page never holds an
//! option the engine would refuse; after each edit it shows the model again, the estimate
//! included, and emits "changed" (the sequence page stores a step's test then). The
//! group "Safety and Errors" reads and writes the application's preferences.

use std::sync::LazyLock;

use adw::{prelude::*, subclass::prelude::*};
use engine::{
    safety::Warning,
    test::{ComputationSize, CoreThreads, InstructionSet, Kind, LoadPattern, SettleSensor, Test},
};
use gtk::{
    gio,
    glib::{self, clone, subclass::Signal},
};

use crate::{
    config,
    cpu_choice::{Choice, Chooser},
    cpu_map::Layout,
    settings::{self, TemperatureStop},
    setup_model::{Group, Mode, Row, Setup, Spin, SpinRange},
    start::{self, SafetySettings, StartInput},
    test_view_model::test_icon,
    widgets::CpuChooser,
    words::{
        cpu_map::cpus_subtitle,
        format::TemperatureUnit,
        kinds,
        setup::{self as words, RunChoice, StopForm},
        warnings as warning_words,
    },
};

/// The choices of "Computation Size", in the row's order.
const SIZES: [ComputationSize; 4] = [
    ComputationSize::All,
    ComputationSize::Small,
    ComputationSize::Medium,
    ComputationSize::Large,
];
/// The icon of a warning's row (ui.md 1175 to 1181).
const fn warning_icon(warning: &Warning) -> &'static str {
    match warning {
        Warning::PowerSaver => "power-profile-power-saver-symbolic",
        Warning::OnBattery => "battery-level-70-symbolic",
        Warning::Busy { .. } => "utilities-terminal-symbolic",
        Warning::LittleMemory { .. } => "dialog-warning-symbolic",
        Warning::AlreadyRunning => "media-playback-start-symbolic",
    }
}

mod imp {
    use std::cell::{Cell, OnceCell, RefCell};

    use adw::subclass::prelude::*;
    use gtk::{gio, glib};

    use crate::setup_model::Setup;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/com/leinardi/Cautes/ui/setup-page.ui")]
    pub struct SetupPage {
        #[template_child]
        pub start: TemplateChild<gtk::Button>,
        #[template_child]
        pub stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub unavailable: TemplateChild<adw::StatusPage>,
        #[template_child]
        pub icon: TemplateChild<gtk::Image>,
        #[template_child]
        pub description: TemplateChild<gtk::Label>,
        #[template_child]
        pub engine: TemplateChild<gtk::Label>,
        #[template_child]
        pub before: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub duration: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub run: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub rounds: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub minutes: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub cooling: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub maximum: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub settle: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub processor: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub size: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub instruction_set: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub cpus: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub core_by_core: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub core_time: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub order: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub both_threads: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub load_pattern: TemplateChild<adw::ComboRow>,
        #[template_child]
        pub skip: TemplateChild<adw::ActionRow>,
        #[template_child]
        pub memory: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub memory_size: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub threads: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub patterns: TemplateChild<adw::ExpanderRow>,
        #[template_child]
        pub safety: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        pub stop: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub stop_at: TemplateChild<adw::SpinRow>,
        #[template_child]
        pub stop_on_battery: TemplateChild<adw::SwitchRow>,
        #[template_child]
        pub first_error: TemplateChild<adw::ComboRow>,
        pub(super) setup: RefCell<Option<Setup>>,
        /// True while the page writes the model into its rows: their signals are not edits then.
        pub(super) syncing: Cell<bool>,
        pub(super) pattern_rows: RefCell<Vec<super::PatternRow>>,
        pub(super) settings: OnceCell<gio::Settings>,
        /// The rows of "Before You Start" shown.
        pub(super) warning_rows: RefCell<Vec<(adw::ActionRow, gtk::Image)>>,
        /// The conditions last read, which the group "Before You Start" shows.
        pub(super) conditions: RefCell<Option<engine::safety::Conditions>>,
        /// The handler of the conditions' changes.
        pub(super) conditions_handler: RefCell<
            Option<(
                glib::WeakRef<crate::conditions::Conditions>,
                glib::SignalHandlerId,
            )>,
        >,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SetupPage {
        const NAME: &'static str = "StressSetupPage";
        type Type = super::SetupPage;
        type ParentType = adw::NavigationPage;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.install_action("setup.start", None, |page, _, _| page.start());
            klass.install_action("setup.choose-cpus", None, |page, _, _| {
                page.choose(false);
            });
            klass.install_action("setup.choose-skip", None, |page, _, _| page.choose(true));
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for SetupPage {
        fn signals() -> &'static [glib::subclass::Signal] {
            &super::SIGNALS
        }

        fn constructed(&self) {
            self.parent_constructed();
            let page = self.obj();
            page.connect_rows();
            // A change in Preferences shows here at once (rule 16); the page's own writes come
            // back as no change.
            gtk::gio::prelude::SettingsExt::connect_changed(
                page.settings(),
                None,
                glib::clone!(
                    #[weak]
                    page,
                    move |_, _| {
                        let imp = page.imp();
                        if imp.syncing.replace(true) {
                            return;
                        }
                        page.sync_safety();
                        imp.syncing.set(false);
                    }
                ),
            );
        }

        fn dispose(&self) {
            if let Some((conditions, handler)) = self.conditions_handler.take()
                && let Some(conditions) = conditions.upgrade()
            {
                glib::prelude::ObjectExt::disconnect(&conditions, handler);
            }
        }
    }

    impl WidgetImpl for SetupPage {}
    impl NavigationPageImpl for SetupPage {}
}

/// "changed": an option changed; [`SetupPage::test`] gives the test.
static SIGNALS: LazyLock<Vec<Signal>> = LazyLock::new(|| vec![Signal::builder("changed").build()]);

glib::wrapper! {
    pub struct SetupPage(ObjectSubclass<imp::SetupPage>)
        @extends adw::NavigationPage, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl SetupPage {
    /// The page of `setup`.
    pub(crate) fn new(setup: Setup) -> Self {
        let page: Self = glib::Object::new();
        let imp = page.imp();
        let kind = setup.kind();
        page.set_title(&kinds::title(kind));
        imp.icon.set_icon_name(Some(test_icon(kind)));
        imp.description.set_label(&kinds::description(kind));
        imp.engine.set_label(&kinds::engine_line(
            kind,
            &kinds::built_versions(config::VERSION),
        ));
        imp.setup.replace(Some(setup));
        page.fill_choices();
        page.sync();
        page
    }

    /// The test with the options shown.
    pub(crate) fn test(&self) -> Option<Test> {
        self.imp()
            .setup
            .borrow()
            .as_ref()
            .map(|setup| setup.test().clone())
    }

    /// The kind of test shown, for the capture's readiness.
    pub(crate) fn kind(&self) -> Option<Kind> {
        self.imp().setup.borrow().as_ref().map(Setup::kind)
    }

    /// The temperature stop's switch and its spin row, for the demo's check.
    #[cfg(test)]
    pub(crate) fn stop_rows(&self) -> (adw::SwitchRow, adw::SpinRow) {
        let imp = self.imp();
        (imp.stop.get(), imp.stop_at.get())
    }

    /// The row "Run", for the demo's check.
    #[cfg(test)]
    pub(crate) fn run_row(&self) -> adw::ComboRow {
        self.imp().run.get()
    }

    /// Whether "Start" shows, for the demo's check.
    #[cfg(test)]
    pub(crate) fn shows_start(&self) -> bool {
        self.imp().start.get_visible()
    }

    /// Shows the warnings of `conditions` in "Before You Start", now and whenever they change.
    pub(crate) fn follow(&self, conditions: &crate::conditions::Conditions) {
        let handler = conditions.connect_local(
            "changed",
            false,
            clone!(
                #[weak(rename_to = page)]
                self,
                #[upgrade_or]
                None,
                move |values| {
                    if let Some(conditions) = values
                        .first()
                        .and_then(|value| value.get::<crate::conditions::Conditions>().ok())
                    {
                        page.show_conditions(conditions.gathered());
                    }
                    None
                }
            ),
        );
        if let Some((old, handler)) = self
            .imp()
            .conditions_handler
            .replace(Some((conditions.downgrade(), handler)))
            && let Some(old) = old.upgrade()
        {
            old.disconnect(handler);
        }
        self.show_conditions(conditions.gathered());
    }

    /// The titles of the warnings shown, for the demo's check and the capture's readiness.
    pub(crate) fn warning_titles(&self) -> Vec<String> {
        self.imp()
            .warning_rows
            .borrow()
            .iter()
            .filter(|_| self.imp().before.is_visible())
            .map(|(row, _)| row.title().to_string())
            .collect()
    }

    /// Whether the page is a retest's ("Retest Affected Cores…"), for the demo's shots.
    pub(crate) fn retests(&self) -> bool {
        self.imp()
            .setup
            .borrow()
            .as_ref()
            .is_some_and(|setup| setup.targets().is_some())
    }

    /// The subtitle of "Cores to Skip", for the demo's check.
    #[cfg(test)]
    pub(crate) fn skip_subtitle(&self) -> String {
        self.imp()
            .skip
            .subtitle()
            .map(|subtitle| subtitle.to_string())
            .unwrap_or_default()
    }

    /// Whether "Start" can be pressed, for the demo's check.
    #[cfg(test)]
    pub(crate) fn can_start(&self) -> bool {
        self.imp().start.is_sensitive()
    }

    /// "Start": the Test view starts the test with the options shown, unless a run began meanwhile.
    fn start(&self) {
        let Some(test) = self.test() else {
            return;
        };
        let targets = self
            .imp()
            .setup
            .borrow()
            .as_ref()
            .and_then(|setup| setup.targets().map(|targets| targets.cores.clone()));
        if let Some(window) = self.root().and_downcast::<crate::window::Window>() {
            match targets {
                Some(targets) => window.test_view().start_retest(test, targets),
                None => window.test_view().start_test(test),
            }
        }
    }

    /// Keeps `conditions` and shows them.
    fn show_conditions(&self, conditions: engine::safety::Conditions) {
        self.imp().conditions.replace(Some(conditions));
        self.sync_warnings();
    }

    /// The group "Before You Start" (ui.md 1169 to 1183): a row a warning, only in a run's page,
    /// and "Start" disabled while a test runs (rule 20).
    fn sync_warnings(&self) {
        let imp = self.imp();
        let warnings = {
            let setup = imp.setup.borrow();
            let conditions = imp.conditions.borrow();
            match (setup.as_ref(), conditions.as_ref()) {
                (Some(setup), Some(conditions)) if setup.mode() == Mode::Run => {
                    let input = StartInput::test(setup.test().clone(), SafetySettings::default());
                    start::warnings(&input, setup.facts(), conditions)
                }
                _ => Vec::new(),
            }
        };
        let running = warnings.contains(&Warning::AlreadyRunning);
        // The action, not only the button: Start stays out of reach of a test that cannot run
        // here (its button hidden) and while a test runs.
        let runs_here = imp
            .setup
            .borrow()
            .as_ref()
            .is_some_and(|setup| setup.mode() == Mode::Run && setup.unavailable().is_none());
        self.action_set_enabled("setup.start", runs_here && !running);
        imp.before
            .set_description(Some(&warning_words::before_description(running)));
        // The rows are updated in place, so that a poll that changes nothing redraws nothing.
        let mut rows = imp.warning_rows.take();
        for (row, _) in rows.drain(warnings.len().min(rows.len())..) {
            imp.before.remove(&row);
        }
        for (index, warning) in warnings.iter().enumerate() {
            let words = warning_words::warning(warning);
            if rows.get(index).is_none() {
                let row = adw::ActionRow::builder().use_markup(false).build();
                let icon = gtk::Image::builder()
                    .accessible_role(gtk::AccessibleRole::Presentation)
                    .build();
                row.add_prefix(&icon);
                imp.before.add(&row);
                rows.push((row, icon));
            }
            let Some((row, icon)) = rows.get(index) else {
                continue;
            };
            if row.title() != words.title {
                row.set_title(&words.title);
            }
            if row.subtitle().as_deref() != Some(words.subtitle.as_str()) {
                row.set_subtitle(&words.subtitle);
            }
            if icon.icon_name().as_deref() != Some(warning_icon(warning)) {
                icon.set_icon_name(Some(warning_icon(warning)));
            }
        }
        imp.before.set_visible(!rows.is_empty());
        imp.warning_rows.replace(rows);
    }

    /// Whether the page shows only that the test cannot run here.
    pub(crate) fn shows_unavailable(&self) -> bool {
        self.imp().stack.visible_child_name().as_deref() == Some("unavailable")
    }

    /// Calls `callback` when an option changes.
    pub(crate) fn connect_changed<F: Fn(&Self) + 'static>(
        &self,
        callback: F,
    ) -> glib::SignalHandlerId {
        self.connect_local("changed", false, move |values| {
            if let Some(page) = values.first().and_then(|value| value.get::<Self>().ok()) {
                callback(&page);
            }
            None
        })
    }

    fn settings(&self) -> &gio::Settings {
        self.imp()
            .settings
            .get_or_init(|| gio::Settings::new(config::APP_ID))
    }

    fn unit(&self) -> TemperatureUnit {
        settings::temperature_unit(self.settings())
    }

    /// Runs `edit` on the model, then shows it and says that it changed. An edit the engine
    /// refuses changes nothing and is logged: the rows' ranges are the engine's, so it is a bug.
    fn edit<T>(&self, edit: impl FnOnce(&mut Setup) -> Result<T, engine::test::OptionError>) {
        if self.imp().syncing.get() {
            return;
        }
        let shown = |setup: &Setup| (setup.test().clone(), setup.patterns().to_vec());
        let (before, after) = {
            let mut setup = self.imp().setup.borrow_mut();
            let Some(setup) = setup.as_mut() else {
                return;
            };
            let before = shown(setup);
            if let Err(error) = edit(setup) {
                tracing::error!("The setup page made an option the engine refuses: {error}");
            }
            (before, shown(setup))
        };
        self.sync();
        if before != after {
            self.emit_by_name::<()>("changed", &[]);
        }
    }

    /// Fills the combo rows whose choices depend on the test and the machine.
    fn fill_choices(&self) {
        let imp = self.imp();
        let setup = imp.setup.borrow();
        let Some(setup) = setup.as_ref() else {
            return;
        };
        let strings = |items: Vec<String>| {
            let refs: Vec<&str> = items.iter().map(String::as_str).collect();
            gtk::StringList::new(&refs)
        };
        imp.syncing.set(true);
        imp.run.set_model(Some(&strings(
            setup
                .run_choices()
                .into_iter()
                .map(words::run_choice)
                .collect(),
        )));
        imp.size.set_model(Some(&strings(
            SIZES.into_iter().map(words::computation_size).collect(),
        )));
        let automatic = setup.automatic_set();
        imp.instruction_set.set_model(Some(&strings(
            setup
                .instruction_sets()
                .into_iter()
                .map(|set| words::instruction_set_choice(set, automatic))
                .collect(),
        )));
        imp.instruction_set
            .set_subtitle(&words::instruction_set_subtitle(&setup.missing_sets()));
        imp.order.set_model(Some(&strings(
            setup.orders().into_iter().map(words::order).collect(),
        )));
        imp.load_pattern.set_model(Some(&strings(
            LoadPattern::ALL
                .into_iter()
                .map(words::load_pattern)
                .collect(),
        )));
        let ranks = setup.ranks();
        imp.order
            .set_subtitle(&words::order_subtitle(ranks.as_ref(), |core| {
                setup.performance(core)
            }));
        let mut settle = vec![gettextrs::gettext("Automatic: the slowest sensor")];
        // The user's names (rule 5): the Sensors view is not shown while this page is.
        let names = gio::Application::default()
            .and_downcast::<crate::application::Application>()
            .and_then(|app| app.sensor_settings())
            .unwrap_or_default();
        settle.extend(setup.settle_sensors().iter().map(|(id, name, driver)| {
            words::sensor_choice(names.name(id).unwrap_or(name), &words::device_title(driver))
        }));
        imp.settle.set_model(Some(&strings(settle)));
        for (row, spin) in [
            (&*imp.rounds, Spin::Rounds),
            (&*imp.minutes, Spin::Minutes),
            (&*imp.maximum, Spin::CoolingMaximum),
            (&*imp.core_time, Spin::CoreTime),
        ] {
            set_range(row, setup.spin_range(spin));
        }
        if let Some((total, free)) = setup.memory_info() {
            imp.memory_size
                .set_subtitle(&words::memory_subtitle(free, total));
        }
        imp.syncing.set(false);
    }

    /// Shows the model: which groups and rows show, their values and the estimate.
    fn sync(&self) {
        let imp = self.imp();
        imp.syncing.set(true);
        {
            let setup = imp.setup.borrow();
            if let Some(setup) = setup.as_ref() {
                self.sync_setup(setup);
            }
        }
        self.sync_patterns();
        self.sync_safety();
        self.sync_warnings();
        imp.syncing.set(false);
    }

    fn sync_setup(&self, setup: &Setup) {
        let imp = self.imp();
        let unavailable = setup.unavailable().filter(|reason| {
            // A choice of CPUs that leaves nothing here is the row's to show, not the page's.
            *reason != engine::plan::Unavailable::NoCpus
        });
        imp.start
            .set_visible(setup.mode() == Mode::Run && unavailable.is_none());
        if let Some(reason) = &unavailable {
            imp.unavailable
                .set_description(Some(&kinds::unavailable(reason)));
            imp.stack.set_visible_child_name("unavailable");
            return;
        }
        imp.stack.set_visible_child_name("options");
        imp.duration.set_visible(setup.shows(Group::Duration));
        imp.cooling.set_visible(setup.shows(Group::CoolingDuration));
        imp.processor.set_visible(setup.shows(Group::Processor));
        imp.core_by_core.set_visible(setup.shows(Group::CoreByCore));
        imp.memory.set_visible(setup.shows(Group::Memory));
        imp.safety.set_visible(setup.shows(Group::Safety));

        self.sync_duration(setup);
        self.sync_processor(setup);
        self.sync_cores_and_memory(setup);
    }

    /// The groups "Duration", in both forms.
    fn sync_duration(&self, setup: &Setup) {
        let imp = self.imp();
        let choice = setup.run_choice();
        if let Some(index) = setup
            .run_choices()
            .iter()
            .position(|other| *other == choice)
        {
            imp.run
                .set_selected(u32::try_from(index).unwrap_or_default());
        }
        let not_last = setup.mode() == (Mode::Step { last: false });
        imp.run
            .set_subtitle(&words::run_subtitle(choice, setup.estimate(), not_last));
        imp.rounds.set_visible(choice == RunChoice::Rounds);
        if let Some(rounds) = setup.rounds() {
            imp.rounds.set_value(f64::from(rounds));
        }
        imp.minutes.set_visible(choice == RunChoice::Custom);
        if let Some(minutes) = setup.minutes() {
            imp.minutes.set_value(f64::from(minutes));
        }
        imp.maximum.set_value(f64::from(setup.cooling_maximum()));
        let settle = match setup.settle() {
            SettleSensor::Automatic => 0,
            SettleSensor::Sensor(id) => setup
                .settle_sensors()
                .iter()
                .position(|(other, _, _)| *other == id)
                .map_or(0, |index| index + 1),
        };
        imp.settle
            .set_selected(u32::try_from(settle).unwrap_or_default());
    }

    /// The group "Processor".
    fn sync_processor(&self, setup: &Setup) {
        let imp = self.imp();
        imp.size.set_visible(setup.shows_row(Row::Mlucas));
        imp.instruction_set
            .set_visible(setup.shows_row(Row::Mlucas));
        if let Some(index) = SIZES.iter().position(|size| *size == setup.size()) {
            imp.size
                .set_selected(u32::try_from(index).unwrap_or_default());
        }
        let set = setup.instruction_set();
        let index = setup
            .instruction_sets()
            .iter()
            .position(|other| *other == set)
            .unwrap_or_default();
        imp.instruction_set
            .set_selected(u32::try_from(index).unwrap_or_default());
        imp.cpus.set_visible(setup.shows_row(Row::LogicalCpus));
        if setup.shows_row(Row::LogicalCpus) {
            let chooser = Self::chooser(setup, Choice::Cpus(setup.cpus()));
            imp.cpus.set_subtitle(&cpus_subtitle(&chooser));
        }
    }

    /// The groups "Core by Core" and "Memory", and the battery stop.
    fn sync_cores_and_memory(&self, setup: &Setup) {
        let imp = self.imp();
        let cores = setup.cores();
        #[expect(
            clippy::cast_precision_loss,
            reason = "at most 1800 seconds, exact in an f64"
        )]
        imp.core_time
            .set_value(cores.time_on_each_core.secs() as f64 / 60.0);
        if let Some(index) = setup
            .orders()
            .iter()
            .position(|order| *order == cores.order)
        {
            imp.order
                .set_selected(u32::try_from(index).unwrap_or_default());
        }
        imp.both_threads
            .set_visible(setup.shows_row(Row::LoadBothThreads));
        imp.both_threads
            .set_active(cores.threads == CoreThreads::Both);
        if let Some(index) = LoadPattern::ALL
            .iter()
            .position(|pattern| *pattern == cores.load)
        {
            imp.load_pattern
                .set_selected(u32::try_from(index).unwrap_or_default());
        }
        imp.load_pattern
            .set_subtitle(&words::load_pattern_subtitle(cores.load));
        imp.skip
            .set_subtitle(&words::skip_subtitle(&cores.skip, setup.packages()));
        // A retest of a record from before Cautes kept the machine's ID says how its cores were found.
        let note = setup
            .targets()
            .filter(|targets| targets.by_number)
            .map(|_| crate::words::retest::matched_by_number());
        imp.core_by_core.set_description(note.as_deref());

        set_range(&imp.memory_size, setup.spin_range(Spin::MemorySize));
        set_range(&imp.threads, setup.spin_range(Spin::Threads));
        #[expect(
            clippy::cast_precision_loss,
            reason = "half GiB of a machine's memory are far below the precision of an f64"
        )]
        imp.memory_size.set_value(setup.memory_size() as f64 / 2.0);
        imp.threads.set_visible(setup.shows_row(Row::MemoryWorker));
        imp.patterns.set_visible(setup.shows_row(Row::MemoryWorker));
        imp.threads.set_value(f64::from(setup.threads()));
        imp.stop_on_battery
            .set_visible(setup.shows_row(Row::StopOnBattery));
    }

    /// The rows of the pattern tests, updated in place so that the control a key press reached
    /// keeps the focus; built once, on the first call.
    fn sync_patterns(&self) {
        let imp = self.imp();
        let patterns: Vec<_> = imp
            .setup
            .borrow()
            .as_ref()
            .map(|setup| setup.patterns().to_vec())
            .unwrap_or_default();
        if imp.pattern_rows.borrow().len() != patterns.len() {
            self.build_pattern_rows(patterns.len());
        }
        let on = patterns.iter().filter(|(_, on)| *on).count();
        let standard = patterns.iter().all(|(_, on)| *on)
            && patterns
                .iter()
                .map(|(pattern, _)| *pattern)
                .eq(engine::test::Pattern::STANDARD);
        imp.patterns
            .set_subtitle(&words::patterns_subtitle(on, standard));
        let last = patterns.len().saturating_sub(1);
        for (index, (widgets, (pattern, checked))) in imp
            .pattern_rows
            .borrow()
            .iter()
            .zip(patterns.iter().copied())
            .enumerate()
        {
            let position = u32::try_from(index + 1).unwrap_or(u32::MAX);
            widgets.row.set_title(&words::pattern(pattern));
            widgets
                .row
                .set_subtitle(&words::pattern_subtitle(pattern, position));
            let run = words::run_pattern(pattern);
            widgets.check.set_active(checked);
            widgets.check.set_tooltip_text(Some(&run));
            widgets
                .check
                .update_property(&[gtk::accessible::Property::Label(&run)]);
            widgets.up.set_sensitive(index > 0);
            widgets.down.set_sensitive(index < last);
        }
    }

    /// Builds `count` rows for the pattern tests, each with its check and its two buttons.
    fn build_pattern_rows(&self, count: usize) {
        let imp = self.imp();
        for widgets in imp.pattern_rows.take() {
            imp.patterns.remove(&widgets.row);
        }
        let mut rows = Vec::new();
        for index in 0..count {
            let row = adw::ActionRow::new();
            let check = gtk::CheckButton::builder()
                .valign(gtk::Align::Center)
                .build();
            check.connect_toggled(clone!(
                #[weak(rename_to = page)]
                self,
                move |check| {
                    let on = check.is_active();
                    page.edit(|setup| setup.set_pattern(index, on));
                }
            ));
            row.add_prefix(&check);
            row.set_activatable_widget(Some(&check));
            let button = |icon: &str, tooltip: String| {
                let button = gtk::Button::builder()
                    .icon_name(icon)
                    .tooltip_text(&tooltip)
                    .valign(gtk::Align::Center)
                    .css_classes(["flat"])
                    .build();
                button.update_property(&[gtk::accessible::Property::Label(&tooltip)]);
                row.add_suffix(&button);
                button
            };
            let up = button("go-up-symbolic", gettextrs::gettext("Move Up"));
            let down = button("go-down-symbolic", gettextrs::gettext("Move Down"));
            for (button, up) in [(&up, true), (&down, false)] {
                button.connect_clicked(clone!(
                    #[weak(rename_to = page)]
                    self,
                    move |_| page.move_pattern(index, up)
                ));
            }
            imp.patterns.add_row(&row);
            rows.push(PatternRow {
                row,
                check,
                up,
                down,
            });
        }
        imp.pattern_rows.replace(rows);
    }

    /// Moves the pattern test at `index` up or down, and keeps the focus on the button that
    /// moved it, now on the row it moved to (or on its other button where this one ends).
    fn move_pattern(&self, index: usize, up: bool) {
        self.edit(|setup| setup.move_pattern(index, up));
        let moved = if up {
            index.checked_sub(1)
        } else {
            Some(index + 1)
        };
        let imp = self.imp();
        let rows = imp.pattern_rows.borrow();
        if let Some(widgets) = moved.and_then(|moved| rows.get(moved)) {
            let (same, other) = if up {
                (&widgets.up, &widgets.down)
            } else {
                (&widgets.down, &widgets.up)
            };
            if same.is_sensitive() {
                same.grab_focus();
            } else {
                other.grab_focus();
            }
        }
    }

    /// The group "Safety and Errors", from the preferences.
    fn sync_safety(&self) {
        let imp = self.imp();
        let Some(form) = imp.setup.borrow().as_ref().map(Setup::stop_form) else {
            return;
        };
        let settings = self.settings();
        let unit = self.unit();
        imp.stop.set_title(&words::stop_title(form));
        imp.stop.set_subtitle(&words::stop_subtitle(form, unit));
        let reported = match form {
            StopForm::Reported(limit) => Some(limit),
            StopForm::Sensor | StopForm::NoSensor => None,
        };
        let enabled =
            form != StopForm::NoSensor && settings::temperature_stop(settings).enabled(reported);
        imp.stop.set_sensitive(form != StopForm::NoSensor);
        imp.stop.set_active(enabled);
        imp.stop_at.set_visible(form == StopForm::Sensor && enabled);
        imp.stop_at.set_title(&words::stop_at(unit));
        let adjustment = imp.stop_at.adjustment();
        adjustment.set_lower(unit.convert(settings::LIMIT_MIN).round());
        adjustment.set_upper(unit.convert(settings::LIMIT_MAX).round());
        let limit = settings::temperature_limit(settings)
            .unwrap_or(crate::preferences_model::DEFAULT_LIMIT);
        imp.stop_at.set_value(unit.convert(limit).round());
        imp.stop_on_battery
            .set_active(settings::stop_on_battery(settings));
        imp.first_error
            .set_selected(match settings::first_error(settings) {
                engine::supervisor::FirstError::GoOn => 0,
                engine::supervisor::FirstError::Stop => 1,
            });
    }

    /// Connects each row to its edit.
    fn connect_rows(&self) {
        let imp = self.imp();
        imp.run.connect_selected_notify(clone!(
            #[weak(rename_to = page)]
            self,
            move |row| {
                let index = row.selected() as usize;
                page.edit(|setup| match setup.run_choices().get(index).copied() {
                    Some(choice) => setup.set_run(choice),
                    None => Ok(()),
                });
            }
        ));
        imp.rounds.connect_value_notify(clone!(
            #[weak(rename_to = page)]
            self,
            move |row| page.edit(|setup| setup.set_rounds(spin(row)))
        ));
        imp.minutes.connect_value_notify(clone!(
            #[weak(rename_to = page)]
            self,
            move |row| page.edit(|setup| setup.set_minutes(spin(row)))
        ));
        imp.maximum.connect_value_notify(clone!(
            #[weak(rename_to = page)]
            self,
            move |row| {
                // The engine takes steps of 5 minutes.
                let minutes = spin(row) / 5 * 5;
                page.edit(|setup| setup.set_cooling_maximum(minutes));
            }
        ));
        imp.settle.connect_selected_notify(clone!(
            #[weak(rename_to = page)]
            self,
            move |row| {
                let index = row.selected() as usize;
                page.edit(|setup| {
                    let settle = match index.checked_sub(1) {
                        None => SettleSensor::Automatic,
                        Some(sensor) => setup
                            .settle_sensors()
                            .get(sensor)
                            .map_or(SettleSensor::Automatic, |(id, _, _)| {
                                SettleSensor::Sensor(id.clone())
                            }),
                    };
                    setup.set_settle(settle)
                });
            }
        ));
        self.connect_processor();
        self.connect_memory();
        self.connect_safety();
    }

    /// The rows of "Processor" and "Core by Core".
    fn connect_processor(&self) {
        let imp = self.imp();
        imp.size.connect_selected_notify(clone!(
            #[weak(rename_to = page)]
            self,
            move |row| {
                let size = SIZES
                    .get(row.selected() as usize)
                    .copied()
                    .unwrap_or_default();
                page.edit(|setup| setup.set_size(size));
            }
        ));
        imp.instruction_set.connect_selected_notify(clone!(
            #[weak(rename_to = page)]
            self,
            move |row| {
                let index = row.selected() as usize;
                page.edit(|setup| {
                    let set = setup
                        .instruction_sets()
                        .get(index)
                        .copied()
                        .unwrap_or(InstructionSet::Automatic);
                    setup.set_instruction_set(set)
                });
            }
        ));
        imp.core_time.connect_value_notify(clone!(
            #[weak(rename_to = page)]
            self,
            move |row| {
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "the row's range is 0.5 to 30 minutes in steps of 0.5"
                )]
                let half_minutes = (row.value() * 2.0).round() as u64;
                page.edit(|setup| setup.set_core_time(half_minutes));
            }
        ));
        imp.order.connect_selected_notify(clone!(
            #[weak(rename_to = page)]
            self,
            move |row| {
                let index = row.selected() as usize;
                page.edit(|setup| {
                    let Some(order) = setup.orders().get(index).copied() else {
                        return Ok(());
                    };
                    let cores = setup.cores();
                    setup.set_cores(engine::test::CoreByCoreOptions { order, ..cores })
                });
            }
        ));
        imp.both_threads.connect_active_notify(clone!(
            #[weak(rename_to = page)]
            self,
            move |row| {
                let threads = if row.is_active() {
                    CoreThreads::Both
                } else {
                    CoreThreads::One
                };
                page.edit(|setup| {
                    let cores = setup.cores();
                    setup.set_cores(engine::test::CoreByCoreOptions { threads, ..cores })
                });
            }
        ));
        imp.load_pattern.connect_selected_notify(clone!(
            #[weak(rename_to = page)]
            self,
            move |row| {
                let Some(load) = LoadPattern::ALL.get(row.selected() as usize).copied() else {
                    return;
                };
                page.edit(|setup| {
                    let cores = setup.cores();
                    setup.set_cores(engine::test::CoreByCoreOptions { load, ..cores })
                });
            }
        ));
    }

    /// The rows of "Memory".
    fn connect_memory(&self) {
        let imp = self.imp();
        imp.memory_size.connect_value_notify(clone!(
            #[weak(rename_to = page)]
            self,
            move |row| {
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "the row's range is 1 GiB to the machine's free memory, in halves"
                )]
                let halves = (row.value() * 2.0).round() as u64;
                page.edit(|setup| setup.set_memory_size(halves));
            }
        ));
        imp.threads.connect_value_notify(clone!(
            #[weak(rename_to = page)]
            self,
            move |row| page.edit(|setup| setup.set_threads(spin(row)))
        ));
    }

    /// The rows of "Safety and Errors" write the preferences.
    fn connect_safety(&self) {
        let imp = self.imp();
        imp.stop.connect_active_notify(clone!(
            #[weak(rename_to = page)]
            self,
            move |row| {
                if page.imp().syncing.get() {
                    return;
                }
                let stop = if row.is_active() {
                    TemperatureStop::On
                } else {
                    TemperatureStop::Off
                };
                if let Err(error) = settings::set_temperature_stop(page.settings(), stop) {
                    tracing::error!("The temperature stop could not be stored: {error}");
                }
                page.sync();
            }
        ));
        imp.stop_at.connect_value_notify(clone!(
            #[weak(rename_to = page)]
            self,
            move |row| {
                if page.imp().syncing.get() {
                    return;
                }
                let celsius = page.unit().to_celsius(row.value());
                if let Err(error) = settings::set_temperature_limit(page.settings(), celsius) {
                    tracing::error!("The stop temperature could not be stored: {error}");
                }
            }
        ));
        imp.stop_on_battery.connect_active_notify(clone!(
            #[weak(rename_to = page)]
            self,
            move |row| {
                if page.imp().syncing.get() {
                    return;
                }
                if let Err(error) = page
                    .settings()
                    .set_boolean(settings::STOP_ON_BATTERY, row.is_active())
                {
                    tracing::error!("The stop on battery could not be stored: {error}");
                }
            }
        ));
        imp.first_error.connect_selected_notify(clone!(
            #[weak(rename_to = page)]
            self,
            move |row| {
                if page.imp().syncing.get() {
                    return;
                }
                let first_error = if row.selected() == 1 {
                    engine::supervisor::FirstError::Stop
                } else {
                    engine::supervisor::FirstError::GoOn
                };
                if let Err(error) = settings::set_first_error(page.settings(), first_error) {
                    tracing::error!("What to do at an error could not be stored: {error}");
                }
            }
        ));
    }

    /// The chooser of `choice` on this machine.
    fn chooser(setup: &Setup, choice: Choice) -> Chooser {
        let layout = Layout::new(&setup.facts().snapshot);
        Chooser::new(&layout, setup.facts().mask.clone(), choice)
    }

    /// Opens the dialog for choosing logical CPUs (`skip` false) or the cores to skip.
    fn choose(&self, skip: bool) {
        let (layout, chooser) = {
            let setup = self.imp().setup.borrow();
            let Some(setup) = setup.as_ref() else {
                return;
            };
            let choice = if skip {
                Choice::Skip(setup.cores().skip)
            } else {
                Choice::Cpus(setup.cpus())
            };
            (
                Layout::new(&setup.facts().snapshot),
                Self::chooser(setup, choice),
            )
        };
        if chooser.replaced() {
            self.store_choice(chooser.choice().clone());
        }
        let dialog = CpuChooser::new(layout, chooser);
        dialog.connect_changed(clone!(
            #[weak(rename_to = page)]
            self,
            move |dialog| {
                if let Some(choice) = dialog.choice() {
                    page.store_choice(choice);
                }
            }
        ));
        dialog.present(Some(self));
    }

    /// Stores what the dialog chose.
    fn store_choice(&self, choice: Choice) {
        match choice {
            Choice::Cpus(cpus) => self.edit(|setup| setup.set_cpus(cpus)),
            Choice::Skip(skip) => self.edit(|setup| {
                let cores = setup.cores();
                setup.set_cores(engine::test::CoreByCoreOptions { skip, ..cores })
            }),
        }
    }
}

/// The widgets of a pattern test's row.
#[derive(Debug)]
struct PatternRow {
    row: adw::ActionRow,
    check: gtk::CheckButton,
    up: gtk::Button,
    down: gtk::Button,
}

/// Gives a spin row the values of `range`.
fn set_range(row: &adw::SpinRow, range: SpinRange) {
    let adjustment = row.adjustment();
    adjustment.set_lower(range.lower);
    adjustment.set_upper(range.upper);
    adjustment.set_step_increment(range.step);
}

/// A spin row's value as a whole number.
fn spin(row: &adw::SpinRow) -> u64 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the rows' ranges are small whole numbers above zero"
    )]
    let value = row.value().round().max(0.0) as u64;
    value
}
