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

//! A past run's page (ui.md, "Result page"): the run view in its finished form, read back from
//! the run's record ([`crate::run::replay`]), with "Run Again" from what the record kept and the
//! "Result Menu" with "Delete Result".

use std::{path::PathBuf, rc::Rc};

use adw::{prelude::*, subclass::prelude::*};
use engine::record::{self, DeleteError, Deleted};
use gtk::{
    gio,
    glib::{self, clone},
};
use jiff::tz::TimeZone;

use crate::{
    application::Application,
    config,
    retest::Offer,
    run::{Notes, Past},
    run_view_model::{self, FinishedInput},
    settings, time,
    window::Window,
    words::run::{map::Value, result as words},
};

/// What the run view's errors and events sections are told the run is: one past run a page.
const PAGE_RUN: u64 = u64::MAX;

mod imp {
    use std::cell::{Cell, OnceCell, RefCell};

    use adw::subclass::prelude::*;
    use gtk::{gio, glib};

    use crate::{run::Past, widgets::RunView, words::run::map::Value};

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/com/leinardi/Cautes/ui/result-page.ui")]
    pub struct ResultPage {
        #[template_child]
        pub run_view: TemplateChild<RunView>,
        /// The run shown.
        pub(super) past: RefCell<Option<std::rc::Rc<Past>>>,
        /// The local time zone, read off the main thread when the page was opened.
        pub(super) zone: RefCell<Option<jiff::tz::TimeZone>>,
        /// The value the CPU map shows.
        pub(super) chosen: Cell<Value>,
        pub(super) settings: OnceCell<gio::Settings>,
        /// The application, whose sensor settings name the sensors (rule 5).
        pub(super) app: glib::WeakRef<crate::application::Application>,
        /// The handler that draws the page again when the sensor settings change.
        pub(super) names_changed: RefCell<Option<glib::SignalHandlerId>>,
        /// The Test view whose width class the page follows, and its handler.
        pub(super) narrow_source: RefCell<
            Option<(
                glib::WeakRef<crate::widgets::TestView>,
                glib::SignalHandlerId,
            )>,
        >,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ResultPage {
        const NAME: &'static str = "StressResultPage";
        type Type = super::ResultPage;
        type ParentType = adw::NavigationPage;

        fn class_init(klass: &mut Self::Class) {
            <RunView as gtk::prelude::StaticTypeExt>::ensure_type();
            klass.bind_template();
            klass.install_action("result.run-again", None, |page, _, _| page.run_again());
            klass.install_action("result.delete", None, |page, _, _| page.delete());
            klass.install_action("result.share", None, |page, _, _| page.share());
            klass.install_action("result.retest", None, |page, _, _| page.retest());
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for ResultPage {
        fn dispose(&self) {
            use gtk::prelude::ObjectExt as _;
            if let (Some(app), Some(handler)) = (self.app.upgrade(), self.names_changed.take()) {
                app.disconnect(handler);
            }
            if let Some((view, handler)) = self.narrow_source.take()
                && let Some(view) = view.upgrade()
            {
                view.disconnect(handler);
            }
        }
    }
    impl WidgetImpl for ResultPage {}
    impl NavigationPageImpl for ResultPage {}
}

glib::wrapper! {
    pub struct ResultPage(ObjectSubclass<imp::ResultPage>)
        @extends adw::NavigationPage, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl ResultPage {
    /// The page of `past`, dated in `zone`, its sensors named by the sensor settings of `app`;
    /// `retest` is what "Retest Affected Cores…" offers on this machine.
    pub(crate) fn new(past: Past, zone: TimeZone, app: &Application, retest: &Offer) -> Self {
        let page: Self = glib::Object::builder()
            .property("title", &past.info.title)
            .build();
        let imp = page.imp();
        let rerun = past.outline.request.is_some();
        imp.past.replace(Some(Rc::new(past)));
        imp.zone.replace(Some(zone));
        imp.app.set(Some(app));
        imp.names_changed
            .replace(Some(app.connect_sensor_settings_changed(clone!(
                #[weak]
                page,
                move || page.render()
            ))));
        imp.run_view.set_result_actions(
            "result.run-again",
            (!rerun).then(words::no_rerun).as_deref(),
            "result.share",
            "result.retest",
        );
        page.action_set_enabled("result.run-again", rerun);
        imp.run_view
            .set_retest(retest.visible(), retest.tooltip().as_deref());
        page.action_set_enabled("result.retest", matches!(retest, Offer::Ready(_)));
        let settings = imp
            .settings
            .get_or_init(|| gio::Settings::new(config::APP_ID));
        settings.connect_changed(
            Some(settings::TEMPERATURE_UNIT),
            clone!(
                #[weak]
                page,
                move |_, _| page.render()
            ),
        );
        imp.run_view.map().connect_chosen(clone!(
            #[weak]
            page,
            move |_, value| {
                page.imp().chosen.set(value);
                page.render();
            }
        ));
        page.render();
        page
    }

    /// The directory of the record shown.
    pub(crate) fn directory(&self) -> Option<PathBuf> {
        self.imp()
            .past
            .borrow()
            .as_ref()
            .map(|past| past.directory.clone())
    }

    /// Lays the page out as `view` is, narrow below the window's breakpoint (ui.md, "Result
    /// page"), and follows it.
    pub(crate) fn follow_narrow(&self, view: &crate::widgets::TestView) {
        let imp = self.imp();
        imp.run_view.set_narrow(view.property("narrow"));
        let handler = view.connect_notify_local(
            Some("narrow"),
            clone!(
                #[weak(rename_to = page)]
                self,
                move |view, _| page.imp().run_view.set_narrow(view.property("narrow"))
            ),
        );
        if let Some((old, handler)) = imp.narrow_source.replace(Some((view.downgrade(), handler)))
            && let Some(old) = old.upgrade()
        {
            old.disconnect(handler);
        }
    }

    /// The run view (tests).
    #[cfg(test)]
    pub(crate) fn run_view(&self) -> crate::widgets::RunView {
        self.imp().run_view.get()
    }

    fn window(&self) -> Option<Window> {
        self.root().and_downcast::<Window>()
    }

    fn app(&self) -> Option<Application> {
        self.imp().app.upgrade()
    }

    /// Fills the run view from the record, in the temperature unit and with the sensor names the
    /// user has now (rule 5).
    fn render(&self) {
        let imp = self.imp();
        let Some(past) = imp.past.borrow().clone() else {
            return;
        };
        let Some(zone) = imp.zone.borrow().clone() else {
            return;
        };
        let unit = imp
            .settings
            .get()
            .map(settings::temperature_unit)
            .unwrap_or_default();
        let names = self
            .app()
            .and_then(|app| app.sensor_settings())
            .unwrap_or_default();
        let now = time::now().to_zoned_datetime(zone);
        let chosen: Value = imp.chosen.get();
        let shown = run_view_model::finished(&FinishedInput {
            title: &past.info.title,
            state: &past.state,
            outline: &past.outline,
            snapshot: &past.snapshot,
            chosen,
            unit,
            names: &names,
            now: &now,
        });
        let view = &imp.run_view;
        view.set_header(shown.header.as_ref());
        view.set_steps(&shown.pills);
        let note = note(past.notes);
        view.set_verdict(shown.verdict.as_ref().map(|card| (card, note.as_deref())));
        view.set_map(shown.map.as_ref().map(|(frame, map)| (frame, map)));
        view.set_cards(
            shown.package.as_ref(),
            shown.memory.as_ref(),
            shown.pinned.as_ref(),
        );
        view.set_graph(shown.graph);
        view.set_errors(PAGE_RUN, Some(&shown.errors));
        view.set_events(PAGE_RUN, Some(&shown.events));
        view.set_cooling(shown.cooling.as_ref());
        view.set_sections(shown.sections.as_ref());
    }

    /// "Run Again": what the record kept, planned again on the machine as it is now, through the
    /// warnings of any start.
    fn run_again(&self) {
        let request = self
            .imp()
            .past
            .borrow()
            .as_ref()
            .and_then(|past| past.outline.request.clone());
        if let (Some(request), Some(window)) = (request, self.window()) {
            window.test_view().start_again(&request);
        }
    }

    /// "Retest Affected Cores…": the Core by Core setup page of the run's affected cores, made
    /// again from its record on the machine as it is now.
    fn retest(&self) {
        if let (Some(directory), Some(window)) = (self.directory(), self.window()) {
            window.test_view().retest_record(directory);
        }
    }

    /// "Share…" and "Share Result…": the share dialog of the run shown.
    fn share(&self) {
        let imp = self.imp();
        let (Some(past), Some(zone), Some(window)) = (
            imp.past.borrow().clone(),
            imp.zone.borrow().clone(),
            self.window(),
        ) else {
            return;
        };
        window.share_past(past, zone);
    }

    /// "Delete Result": the alert, then the record removed off the main thread, the main page and
    /// the toast "Result deleted" (ui.md, "Deleting a result").
    fn delete(&self) {
        let Some(directory) = self.directory() else {
            return;
        };
        let alert =
            adw::AlertDialog::new(Some(&words::delete_heading()), Some(&words::delete_body()));
        alert.add_responses(&[
            ("cancel", &gettextrs::gettext("Cancel")),
            ("delete", &gettextrs::gettext("Delete")),
        ]);
        alert.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
        alert.set_default_response(Some("cancel"));
        alert.set_close_response("cancel");
        glib::spawn_future_local(clone!(
            #[weak(rename_to = page)]
            self,
            async move {
                if alert.choose_future(Some(&page)).await != "delete" {
                    return;
                }
                let (Some(window), Some(app)) = (page.window(), page.app()) else {
                    return;
                };
                let runs = app.paths().runs.clone();
                let Some(name) = directory
                    .file_name()
                    .and_then(|name| name.to_str())
                    .map(str::to_owned)
                else {
                    return;
                };
                let deleted = gio::spawn_blocking(move || record::delete(&runs, &name)).await;
                match deleted {
                    Ok(Ok(Deleted::Removed | Deleted::Gone)) => {
                        app.reread_history();
                        window.test_view().forget_record(&directory);
                        window.show_main_page();
                        window.toast(&words::deleted());
                    }
                    Ok(Err(DeleteError::Live | DeleteError::Writing)) => {
                        window.toast(&words::still_written());
                    }
                    Ok(Err(error)) => {
                        tracing::error!(%error, "A result could not be deleted");
                        window.toast(&words::not_deleted());
                    }
                    Err(_) => {
                        tracing::error!("Deleting a result panicked");
                        window.toast(&words::not_deleted());
                    }
                }
            }
        ));
    }
}

/// The note under the verdict of a record that does not hold the whole run; none for one that
/// does.
fn note(notes: Notes) -> Option<String> {
    let lines: Vec<String> = [
        notes.partial.then(words::partial_note),
        notes.log_cut.then(words::log_cut_note),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!lines.is_empty()).then(|| lines.join(" "))
}
