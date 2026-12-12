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
//! The starts of the Test view (ui.md, "Warnings before a start", rule 20): a setup page's
//! "Start" at once, every other start through the alert "Start with warnings" when a warning
//! applies. Each reads the machine's facts, the free memory and the lock again off the main thread;
//! a run that began meanwhile, or the application's own run, refuses the start with a toast. A start
//! that goes ahead is the application's run ([`crate::run::StressRun`]).

use adw::prelude::*;
use engine::{
    record::Origin,
    sequence::{BuiltIn, Repeat, Sequence},
    session::Request,
    test::Test,
};
use gtk::{
    gio,
    glib::{self, clone},
    subclass::prelude::*,
};

use super::TestView;
use crate::{
    config, settings,
    start::{self, Prepared, StartInput},
    time,
    words::{sequences as sequence_words, warnings as words},
};

/// What a start runs, and whether it asks first.
enum Start {
    /// A setup page's "Start": the page shows its warnings itself, so nothing asks.
    Test(Test),
    /// Any other start: the alert asks when a warning applies.
    Sequence(Sequence),
}

impl Start {
    /// What `request` started: its test, its built-in sequence, or a sequence of the user's
    /// rebuilt from its steps, the repeats folded back into "Repeat".
    fn again(request: &Request) -> Option<Self> {
        match request.origin {
            Origin::Test(_) => request.tests.first().cloned().map(Self::Test),
            Origin::BuiltIn(BuiltIn::QuickCheck) => Some(Self::Sequence(Sequence::quick_check())),
            Origin::BuiltIn(BuiltIn::Overnight) => Some(Self::Sequence(Sequence::overnight())),
            Origin::Sequence => {
                let (steps, repeat) = folded(&request.tests);
                Sequence::new(
                    &request.title,
                    steps.to_vec(),
                    Repeat::new(repeat).ok()?,
                    request.on_failure,
                )
                .ok()
                .map(Self::Sequence)
            }
        }
    }
}

/// `tests` as the steps of a sequence repeated: the shortest run of steps that, repeated, makes
/// them all, and how many times.
fn folded(tests: &[Test]) -> (&[Test], u64) {
    let count = tests.len();
    (1..=count)
        .filter(|length| count.is_multiple_of(*length))
        .find(|length| {
            tests
                .chunks(*length)
                .all(|chunk| chunk == &tests[..*length])
        })
        .map_or((tests, 1), |length| {
            (&tests[..length], (count / length) as u64)
        })
}

impl TestView {
    /// "Start" of a setup page: at once, unless a run began meanwhile.
    pub(crate) fn start_test(&self, test: Test) {
        self.begin(Start::Test(test), false);
    }

    /// Starts `sequence`: the quick-check card, Ctrl+Return, a sequence's menu and its page.
    pub(crate) fn start_sequence(&self, sequence: Sequence) {
        self.begin(Start::Sequence(sequence), true);
    }

    /// "Run Again" of the verdict card: `request`'s test or sequence again, through the same
    /// warnings as any start (ui.md 1745 to 1749).
    pub(crate) fn start_again(&self, request: &Request) {
        if let Some(start) = Start::again(request) {
            self.begin(start, true);
        } else {
            tracing::error!("Run Again: “{}” cannot be made again", request.title);
        }
    }

    /// Prepares `start` off the main thread, then starts it, or first asks when `asks` and a
    /// warning applies. A start asked for while another is prepared or waits in its alert is
    /// ignored, and one prepared for a machine the view no longer shows is dropped.
    fn begin(&self, start: Start, asks: bool) {
        let (Some(source), Some(app)) = (self.source(), self.app()) else {
            return;
        };
        // The application's own run refuses a start at once (rule 20).
        if app.stress_run().busy() {
            self.toast(&words::already_running());
            return;
        }
        if self.imp().starting.replace(true) {
            return;
        }
        let asked_on = std::sync::Arc::clone(&source);
        let sampled = app
            .conditions()
            .map(crate::conditions::Conditions::sampled)
            .unwrap_or_default();
        let preferences = settings::preferences(&gio::Settings::new(config::APP_ID));
        // The pins and the derived pair the run starts with; a pair set up later applies to the
        // next run.
        let sensors = app
            .sensor_settings()
            .map(|settings| settings.choice())
            .unwrap_or_default();
        let started_unix_ms = u64::try_from(time::now().as_millisecond()).unwrap_or_default();
        let Some(reads) = self.reads() else {
            self.imp().starting.set(false);
            return;
        };
        glib::spawn_future_local(clone!(
            #[weak(rename_to = view)]
            self,
            async move {
                let prepared = gio::spawn_blocking(move || {
                    let facts = reads.facts(&source);
                    let conditions = source.gather(source.poll(), &sampled);
                    let safety = preferences.resolve(&facts);
                    let input = match start {
                        Start::Test(test) => StartInput::test(test, safety),
                        Start::Sequence(sequence) => StartInput::sequence(sequence, safety),
                    }
                    .with_sensors(sensors);
                    start::prepare(&input, &facts, &conditions, started_unix_ms)
                })
                .await;
                let Ok(prepared) = prepared else {
                    tracing::error!("Preparing a start panicked");
                    view.imp().starting.set(false);
                    return;
                };
                if !view
                    .source()
                    .is_some_and(|source| std::sync::Arc::ptr_eq(&source, &asked_on))
                {
                    view.imp().starting.set(false);
                    return;
                }
                #[cfg(test)]
                view.imp().last_prepared.replace(Some(prepared.clone()));
                if asks && !prepared.warnings.is_empty() {
                    view.confirm_start(prepared);
                    return;
                }
                view.imp().starting.set(false);
                if prepared.already_running() {
                    view.toast(&words::already_running());
                } else {
                    view.started(&prepared);
                }
            }
        ));
    }

    /// The alert "Start with warnings" (ui.md 345 and 1185 to 1193): "Start Anyway" reads the
    /// lock again off the main thread, and a run that began meanwhile refuses the start.
    fn confirm_start(&self, prepared: Prepared) {
        let running = prepared.already_running();
        let quick_check =
            prepared.request.origin == engine::record::Origin::BuiltIn(BuiltIn::QuickCheck);
        let name = match prepared.request.origin {
            engine::record::Origin::BuiltIn(BuiltIn::QuickCheck) => {
                sequence_words::name(&Sequence::quick_check())
            }
            engine::record::Origin::BuiltIn(BuiltIn::Overnight) => {
                sequence_words::name(&Sequence::overnight())
            }
            engine::record::Origin::Sequence | engine::record::Origin::Test(_) => {
                prepared.request.title.clone()
            }
        };
        let alert = adw::AlertDialog::new(
            Some(&words::start_heading(quick_check, &name)),
            Some(&words::start_body(running)),
        );
        let list = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(6)
            .build();
        for warning in &prepared.warnings {
            let title = words::warning(warning).title;
            list.append(
                &gtk::Label::builder()
                    .label(format!("• {title}"))
                    .xalign(0.0)
                    .wrap(true)
                    .build(),
            );
        }
        alert.set_extra_child(Some(&list));
        alert.add_responses(&[
            ("cancel", &gettextrs::gettext("Cancel")),
            ("start", &gettextrs::gettext("Start Anyway")),
        ]);
        alert.set_response_appearance("start", adw::ResponseAppearance::Suggested);
        alert.set_response_enabled("start", !running);
        alert.set_default_response(Some(if running { "cancel" } else { "start" }));
        alert.set_close_response("cancel");
        let Some(source) = self.source() else {
            self.imp().starting.set(false);
            return;
        };
        glib::spawn_future_local(clone!(
            #[weak(rename_to = view)]
            self,
            async move {
                if alert.choose_future(Some(&view)).await != "start" {
                    view.imp().starting.set(false);
                    return;
                }
                let running = gio::spawn_blocking(move || source.poll().running)
                    .await
                    .unwrap_or(true);
                view.imp().starting.set(false);
                let own = view.app().is_some_and(|app| app.stress_run().busy());
                if running || own {
                    view.toast(&words::already_running());
                } else {
                    view.started(&prepared);
                }
            }
        ));
    }
}

impl TestView {
    /// A start that goes ahead: the application's run starts it, or refuses it with the toast
    /// when it began meanwhile.
    fn started(&self, prepared: &Prepared) {
        tracing::debug!("Start: {}", prepared.json_line());
        let (Some(source), Some(app)) = (self.source(), self.app()) else {
            return;
        };
        // The demo's machines are recordings: a start there never runs the engines of this host,
        // but plays a script of the test on the machine (src/demo/script.rs).
        let started = if app.demo_controls().is_some() {
            app.start_demo_request(prepared.request.clone(), source)
        } else {
            app.stress_run()
                .start(prepared.request.clone(), source, app.paths().clone())
        };
        if !started {
            self.toast(&words::already_running());
        }
    }
}
