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

//! The actions of the Test view, `test.*`: its cards' buttons, its rows and the sequence menu.

use adw::prelude::*;
use engine::{
    sequence::{OnFailure, Repeat, Sequence},
    test::{Kind, Length, Minutes, Test},
};
use gtk::{
    gio,
    glib::{self, clone},
    subclass::prelude::*,
};

use super::TestView;
use crate::{
    config, sequences, settings, test_view_model::kind_at, window::Window,
    words::test_view as words,
};

/// The action of "Delete" for a built-in sequence: never enabled (ui.md 1108).
const DELETE_BUILT_IN: &str = "test.delete-built-in";

/// Installs the view's actions on its class.
pub(super) fn install(klass: &mut <super::imp::TestView as ObjectSubclass>::Class) {
    klass.install_action("test.dismiss-interrupted", None, |view, _, _| {
        view.dismiss_interrupted();
    });
    klass.install_action("test.open-interrupted", None, |view, _, _| {
        view.open_interrupted();
    });
    klass.install_action("test.dismiss-run", None, |view, _, _| view.dismiss_run());
    klass.install_action("test.run-again", None, |view, _, _| view.run_again());
    klass.install_action("test.share", None, |view, _, _| view.share_run());
    klass.install_action("test.retest", None, |view, _, _| view.retest_run());
    klass.install_action("test.retest-interrupted", None, |view, _, _| {
        view.retest_interrupted();
    });
    klass.install_action("test.start-quick-check", None, |view, _, _| {
        view.start_sequence(Sequence::quick_check());
    });
    klass.install_action(
        "test.open-test",
        Some(glib::VariantTy::UINT32),
        |view, _, target| {
            if let Some(kind) = target.and_then(glib::Variant::get::<u32>).and_then(kind_at) {
                view.open_test(kind);
            }
        },
    );
    klass.install_action(
        "test.open-sequence",
        Some(glib::VariantTy::STRING),
        |view, _, target| {
            if let Some(target) = target.and_then(glib::Variant::str) {
                view.open_sequence(target);
            }
        },
    );
    klass.install_action(
        "test.start-sequence",
        Some(glib::VariantTy::STRING),
        |view, _, target| {
            if let Some(row) = target
                .and_then(glib::Variant::str)
                .and_then(|target| view.sequence_row(target))
            {
                view.start_sequence(row.sequence);
            }
        },
    );
    klass.install_action("test.new-sequence", None, |view, _, _| view.new_sequence());
    klass.install_action("test.check-engines", None, |view, _, _| {
        view.check_engines();
    });
    klass.install_action(
        "test.duplicate-sequence",
        Some(glib::VariantTy::STRING),
        |view, _, target| {
            if let Some(target) = target.and_then(glib::Variant::str) {
                view.duplicate_sequence(target);
            }
        },
    );
    klass.install_action(
        "test.delete-sequence",
        Some(glib::VariantTy::STRING),
        |view, _, target| {
            if let Some(target) = target.and_then(glib::Variant::str) {
                view.delete_sequence(target);
            }
        },
    );
    klass.install_action(DELETE_BUILT_IN, Some(glib::VariantTy::STRING), |_, _, _| {});
}

/// The menu of a sequence's row (ui.md 1104 to 1108).
pub(super) fn sequence_menu(target: &str, built_in: bool) -> gio::Menu {
    let item = |label: String, action: &str| {
        let item = gio::MenuItem::new(Some(&label), None);
        item.set_action_and_target_value(Some(action), Some(&target.to_variant()));
        item
    };
    let start = gio::Menu::new();
    start.append_item(&item(gettextrs::gettext("Start"), "test.start-sequence"));
    let others = gio::Menu::new();
    let open = if built_in {
        gettextrs::gettext("View")
    } else {
        gettextrs::gettext("Edit")
    };
    others.append_item(&item(open, "test.open-sequence"));
    others.append_item(&item(
        gettextrs::gettext("Duplicate"),
        "test.duplicate-sequence",
    ));
    let delete = if built_in {
        DELETE_BUILT_IN
    } else {
        "test.delete-sequence"
    };
    others.append_item(&item(gettextrs::gettext("Delete"), delete));
    let menu = gio::Menu::new();
    menu.append_section(None, &start);
    menu.append_section(None, &others);
    menu
}

impl TestView {
    /// The window the view is in.
    fn window(&self) -> Option<Window> {
        self.root().and_downcast::<Window>()
    }

    /// "Open Result" of the card for an interrupted run: its page, then the card dismissed once the
    /// page is shown (rule 46); a record that cannot be read keeps its card.
    fn open_interrupted(&self) {
        let name = self
            .imp()
            .shown
            .borrow()
            .as_ref()
            .and_then(|(model, _)| model.interrupted.as_ref())
            .map(|card| card.name.clone());
        let (Some(name), Some(app), Some(window)) = (name, self.app(), self.window()) else {
            return;
        };
        window.open_result(
            app.paths().runs.join(name),
            clone!(
                #[weak(rename_to = view)]
                self,
                move || view.dismiss_interrupted()
            ),
        );
    }

    /// "Retest Affected Cores…" of the card for an interrupted run: the Core by Core setup page of
    /// its affected cores, made again from its record.
    fn retest_interrupted(&self) {
        let name = self
            .imp()
            .shown
            .borrow()
            .as_ref()
            .and_then(|(model, _)| model.interrupted.as_ref())
            .map(|card| card.name.clone());
        if let (Some(name), Some(app)) = (name, self.app()) {
            self.retest_record(app.paths().runs.join(name));
        }
    }

    /// "Dismiss": remembers the run, so its card does not come back (rule 46).
    fn dismiss_interrupted(&self) {
        let shown = self.imp().shown.borrow();
        let Some(card) = shown
            .as_ref()
            .and_then(|(model, _)| model.interrupted.as_ref())
        else {
            return;
        };
        let settings = gio::Settings::new(config::APP_ID);
        if let Err(error) = settings::dismiss_interrupted_run(&settings, &card.name) {
            tracing::error!("The dismissed run could not be stored: {error}");
        }
        drop(shown);
        self.imp().interrupted_card.set_visible(false);
        self.refresh();
    }

    /// "New Sequence": "New Sequence" with All Cores for 15 minutes, once, going on at a failed
    /// step (ui.md 1110 to 1111).
    fn new_sequence(&self) {
        let step =
            Test::default_for(Kind::AllCores).with_length(Length::Minutes(Minutes::QUARTER_HOUR));
        let sequence = step.map_err(|error| error.to_string()).and_then(|step| {
            Sequence::new(
                &words::new_sequence_name(),
                vec![step],
                Repeat::ONCE,
                OnFailure::GoOn,
            )
            .map_err(|error| error.to_string())
        });
        match sequence {
            Ok(sequence) => self.save_new(sequence, None),
            Err(error) => {
                tracing::error!("The new sequence could not be made: {error}");
                self.toast(&words::not_saved());
            }
        }
    }

    /// "Duplicate" of a sequence's row.
    fn duplicate_sequence(&self, target: &str) {
        if let Some(row) = self.sequence_row(target) {
            self.duplicate(&row.name, &row.sequence);
        }
    }

    /// "Duplicate": a copy of `original`, shown as `name`, as the user's own, named
    /// "{name} (Copy)"; once the copy is written, its page and its toast (ui.md 1114 to 1117).
    pub(crate) fn duplicate(&self, name: &str, original: &Sequence) {
        let name = words::copy_name(name);
        match Sequence::new(
            &name,
            original.steps().to_vec(),
            original.repeat(),
            original.on_failure(),
        ) {
            Ok(copy) => self.save_new(copy, Some(words::duplicated(&name))),
            Err(error) => {
                tracing::error!("The sequence could not be duplicated: {error}");
                self.toast(&words::not_saved());
            }
        }
    }

    /// Shows a toast over the window.
    pub(super) fn toast(&self, text: &str) {
        if let Some(window) = self.window() {
            window.toast(text);
        }
    }

    /// Saves `sequence` into a new file of the user's; once the queue has written it, shows it,
    /// opens its page (when the Test view is still shown) and shows `written` as a toast, or a
    /// toast saying it could not be saved.
    fn save_new(&self, sequence: Sequence, written: Option<String>) {
        let Some(app) = self.app() else {
            return;
        };
        let Some(queue) = app.sequences() else {
            return;
        };
        let file = sequences::new_file(&app.paths().sequences);
        let target = crate::test_view_model::SequenceId::File(file.clone()).to_target();
        // The page the request came from: the new sequence's page replaces only that one.
        let from = self.window().and_then(|window| window.visible_page());
        queue.save(file.clone(), sequence);
        glib::spawn_future_local(clone!(
            #[weak(rename_to = view)]
            self,
            async move {
                view.until_written().await;
                let saved = gio::spawn_blocking(move || file.is_file())
                    .await
                    .unwrap_or_default();
                view.refresh();
                if !saved {
                    view.toast(&words::not_saved());
                    return;
                }
                if let Some(window) = view.window()
                    && window.shows_test_view()
                    && window.visible_page() == from
                {
                    window.show_base();
                    view.open_sequence(&target);
                }
                if let Some(written) = written {
                    view.toast(&written);
                }
            }
        ));
    }

    /// Waits until the queue of the sequences has written what it was sent.
    pub(super) async fn until_written(&self) {
        loop {
            let busy = self
                .app()
                .and_then(|app| app.sequences().map(sequences::Queue::outstanding))
                .is_some_and(|outstanding| outstanding > 0);
            if !busy {
                return;
            }
            glib::timeout_future(std::time::Duration::from_millis(100)).await;
        }
    }

    /// "Delete" of a sequence's row.
    fn delete_sequence(&self, target: &str) {
        let Some(row) = self.sequence_row(target) else {
            return;
        };
        if let crate::test_view_model::SequenceId::File(file) = row.id {
            self.confirm_delete(file, &row.name);
        }
    }

    /// The alert "Delete a sequence" for the sequence `name` in `file`; after "Delete", the
    /// file removed, the main page and the toast "Sequence deleted" (ui.md 1472 to 1476).
    pub(crate) fn confirm_delete(&self, file: std::path::PathBuf, name: &str) {
        let alert = adw::AlertDialog::new(
            Some(&words::delete_heading(name)),
            Some(&words::delete_body()),
        );
        alert.add_responses(&[
            ("cancel", &gettextrs::gettext("Cancel")),
            ("delete", &gettextrs::gettext("Delete")),
        ]);
        alert.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
        alert.set_default_response(Some("cancel"));
        alert.set_close_response("cancel");
        glib::spawn_future_local(clone!(
            #[weak(rename_to = view)]
            self,
            async move {
                let response = alert.choose_future(Some(&view)).await;
                if response != "delete" {
                    return;
                }
                let Some(app) = view.app() else {
                    return;
                };
                let Some(queue) = app.sequences() else {
                    return;
                };
                // Its pages save nothing from now on, even when left before the answer.
                let window = view.window();
                let pages = window
                    .as_ref()
                    .map(|window| window.forget_sequence(&file))
                    .unwrap_or_default();
                let failed = match queue.delete(file.clone()).recv().await {
                    Ok(Ok(())) => {
                        view.refresh();
                        if let Some(window) = &window {
                            window.show_base();
                        }
                        view.toast(&words::deleted());
                        return;
                    }
                    Ok(Err(error)) => error,
                    Err(_) => "the queue of the sequences has stopped".to_owned(),
                };
                tracing::error!("The sequence could not be deleted: {failed}");
                if let Some(window) = &window {
                    for page in &pages {
                        page.remember(window);
                    }
                }
                view.toast(&words::not_deleted());
            }
        ));
    }
}
