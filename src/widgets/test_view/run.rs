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

//! The run on display in the Test view (ui.md 1566 to 1572): from the moment a run goes live until
//! "Done" the view shows the run view instead of the chooser, filled from the application's run
//! whenever it changes.

use std::{sync::Arc, time::Duration};

use adw::{prelude::*, subclass::prelude::*};
use engine::state::Phase;
use gtk::{
    gio,
    glib::{self, clone},
};

use super::TestView;
use crate::{
    application::Application,
    run::{End, Lifecycle, StressRun},
    run_view_model::{self, cards, graph, map, result},
    settings, time,
    words::{
        format::TemperatureUnit,
        run::map::{self as map_words, Value},
    },
};

/// What a verdict card was made for: the run's number, the temperature unit and the day.
pub(super) type VerdictKey = (u64, TemperatureUnit, jiff::civil::Date);

/// What the errors and the events were made from: the run's number, the errors kept, whether the
/// run is done, the temperature unit, and the lines of the log kept and dropped.
pub(crate) type ListsKey = (u64, usize, bool, TemperatureUnit, usize, u64);

/// How many frames in a row must find a shot's scroll target where it was before it counts as
/// settled.
const SETTLED_FRAMES: u32 = 4;

/// Where a shot scrolls the run view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScrollTo {
    /// Its top.
    Top,
    /// Its graph card.
    Graph,
    /// Its errors section.
    Errors,
    /// Its cooling result card.
    Cooling,
    /// Its end.
    End,
}

/// A run's graph frame with the user's names, and what it was made from.
#[derive(Debug)]
pub(crate) struct NamedGraph {
    /// The run's own frame, held so that a new run's frame cannot take its address.
    made_for: Arc<graph::GraphFrame>,
    /// The user's names it was made with.
    names: crate::sensor_settings::SensorSettings,
    /// The frame with the names.
    frame: Arc<graph::GraphFrame>,
}

impl TestView {
    /// The graph frame of the run of `outline` with the user's `names` (rule 5), made again only
    /// when the run's frame or the names change, so the graph draws again only then.
    fn named_graph(
        &self,
        outline: &crate::run::Outline,
        names: &crate::sensor_settings::SensorSettings,
    ) -> Option<Arc<graph::GraphFrame>> {
        let (frame, cards, map) = (
            outline.graph.as_ref()?,
            outline.cards.as_ref()?,
            outline.map.as_ref()?,
        );
        let mut cached = self.imp().named_graph.borrow_mut();
        if let Some(shown) = cached.as_ref()
            && Arc::ptr_eq(&shown.made_for, frame)
            && shown.names == *names
        {
            return Some(Arc::clone(&shown.frame));
        }
        let made = Arc::new(graph::GraphFrame::new(&cards.named(names), map));
        cached.replace(NamedGraph {
            made_for: Arc::clone(frame),
            names: names.clone(),
            frame: Arc::clone(&made),
        });
        Some(made)
    }

    /// Follows the application's run.
    pub(super) fn follow_run(&self, app: &Application) {
        let run = app.stress_run();
        let changed = run.connect_changed(clone!(
            #[weak(rename_to = view)]
            self,
            move |_| view.update_run()
        ));
        let lifecycle = run.connect_lifecycle_notify(clone!(
            #[weak(rename_to = view)]
            self,
            move |_| view.update_run()
        ));
        let ended = run.connect_ended(clone!(
            #[weak(rename_to = view)]
            self,
            move |_| view.update_run()
        ));
        self.imp()
            .run_handlers
            .replace(Some((run.downgrade(), vec![changed, lifecycle, ended])));
        self.imp().run_view.map().connect_chosen(clone!(
            #[weak(rename_to = view)]
            self,
            move |_, value| view.choose_map_value(value)
        ));
        // The local time zone may read a file: read off the main thread, once.
        glib::spawn_future_local(clone!(
            #[weak(rename_to = view)]
            self,
            async move {
                let zone = gio::spawn_blocking(time::local_zone)
                    .await
                    .unwrap_or_else(|_| {
                        tracing::error!("Reading the local time zone panicked; dating in UTC");
                        jiff::tz::TimeZone::UTC
                    });
                view.imp().zone.replace(Some(zone));
                view.update_run();
            }
        ));
        self.update_run();
    }

    /// Whether the run is on display: live, or done with a verdict, and not dismissed.
    pub(crate) fn run_on_display(&self, run: &StressRun) -> bool {
        run.number() != self.imp().dismissed.get()
            && match run.lifecycle() {
                Lifecycle::Live | Lifecycle::Ending => true,
                Lifecycle::Ended => {
                    run.with_state(|state| state.is_some_and(|state| state.outcome().is_some()))
                }
                Lifecycle::Idle | Lifecycle::Starting => false,
            }
    }

    /// Shows the run, or the chooser when no run is on display.
    pub(crate) fn update_run(&self) {
        let Some(app) = self.app() else {
            return;
        };
        let run = app.stress_run();
        let imp = self.imp();
        if !self.run_on_display(run) {
            self.show_page("chooser");
            // Nothing of this run stays for the next.
            imp.run_view.set_header(None);
            imp.run_view.set_verdict(None);
            self.update_result(run, false);
            return;
        }
        let title = run.title();
        let snapshot = Duration::from_secs(run.elapsed());
        let (header, pills, done) = run.with_outline(|outline| {
            run.with_state(|state| {
                state.map_or((None, Vec::new(), false), |state| {
                    let elapsed = run_view_model::elapsed(state, snapshot);
                    (
                        run_view_model::header(&title, state, outline, elapsed),
                        run_view_model::step_pills(state, outline),
                        state.phase() == Phase::Done,
                    )
                })
            })
        });
        imp.run_view.set_header(header.as_ref());
        imp.run_view.set_steps(&pills);
        self.update_map(run);
        if done {
            self.update_verdict(run);
        } else {
            imp.run_view.set_verdict(None);
        }
        self.update_result(run, done);
        self.show_page("run");
    }

    /// Shows the verdict of `run`, made again for a new run, a new temperature unit or a new day. Its caption
    /// dates the run in the local time zone, which the view reads off the main thread once
    /// (`follow_run`): until then no verdict is shown.
    fn update_verdict(&self, run: &StressRun) {
        let imp = self.imp();
        let number = run.number();
        let unit = imp
            .settings
            .get()
            .map(settings::temperature_unit)
            .unwrap_or_default();
        let saved = match run.end() {
            Some(End::Finished { not_saved, .. }) => not_saved,
            Some(End::Refused(_) | End::Failed(_) | End::Lost | End::Frozen { .. }) | None => None,
        };
        let Some(zone) = imp.zone.borrow().clone() else {
            imp.run_view.set_verdict(None);
            return;
        };
        // Made again on another day too, so that "Today" stays true when the view is updated.
        let now = time::now().to_zoned_datetime(zone);
        let key = (number, unit, now.date());
        let made = imp
            .verdict
            .borrow()
            .as_ref()
            .filter(|(made_for, _)| *made_for == key)
            .map(|(_, card)| card.clone());
        let card = made.or_else(|| {
            let card = run.with_outline(|outline| {
                run.with_state(|state| {
                    run_view_model::verdict_card(&run.title(), state?, outline, unit, &now)
                })
            })?;
            imp.verdict.replace(Some((key, card.clone())));
            Some(card)
        });
        imp.run_view
            .set_verdict(card.as_ref().map(|card| (card, saved.as_deref())));
        // "Share…" reads the run's saved record: until it is saved, there is nothing to share.
        let shareable = matches!(
            run.end(),
            Some(End::Finished {
                not_saved: None,
                ..
            })
        );
        self.action_set_enabled("test.share", shareable);
        imp.run_view.set_share_tooltip(
            (!shareable)
                .then(crate::words::share::not_saved_yet)
                .as_deref(),
        );
        // "Retest Affected Cores…" reads the saved record too; it shows only when a core is
        // affected.
        let affected =
            run.with_state(|state| state.is_some_and(|state| !state.affected_cores().is_empty()));
        self.action_set_enabled("test.retest", shareable);
        imp.run_view.set_retest(
            affected,
            (!shareable)
                .then(crate::words::retest::not_saved_yet)
                .as_deref(),
        );
    }

    /// Shows the CPU map of `run`, on the machine it runs on; a run that no request made has none.
    fn update_map(&self, run: &StressRun) {
        let imp = self.imp();
        let unit = imp
            .settings
            .get()
            .map(settings::temperature_unit)
            .unwrap_or_default();
        let chosen = imp.map_value.get();
        let map = run.with_outline(|outline| {
            let frame = outline.map.as_ref()?;
            run.with_state(|state| {
                let state = state?;
                let ranks = state
                    .step()
                    .and_then(|step| outline.steps.get(step))
                    .and_then(|step| step.ranks.as_ref());
                let view = run.with_snapshot(|snapshot| {
                    map::map_view(
                        frame,
                        &map::MapInput {
                            state,
                            snapshot,
                            ranks,
                            chosen,
                            unit,
                        },
                    )
                });
                Some((Arc::clone(frame), view))
            })
        });
        imp.run_view
            .set_map(map.as_ref().map(|(frame, view)| (frame, view)));
        // The user's names, as they are now (rule 5).
        let names = self
            .app()
            .and_then(|app| app.sensor_settings())
            .unwrap_or_default();
        let (package, memory, pinned) = run.with_outline(|outline| {
            let (Some(frame), Some(map)) = (outline.cards.as_ref(), outline.map.as_ref()) else {
                return (None, None, None);
            };
            let frame = &frame.named(&names);
            run.with_state(|state| {
                let Some(state) = state else {
                    return (None, None, None);
                };
                let memory_bytes = state
                    .step()
                    .or_else(|| state.steps().len().checked_sub(1))
                    .and_then(|step| outline.steps.get(step))
                    .and_then(|step| step.memory_bytes);
                run.with_snapshot(|snapshot| {
                    let input = cards::CardsInput {
                        state,
                        snapshot,
                        memory_bytes,
                        unit,
                    };
                    (
                        Some(cards::package_card(frame, map, &input)),
                        cards::memory_card(frame, &input),
                        Some(cards::pinned(frame, &input, state.phase() == Phase::Done)),
                    )
                })
            })
        });
        imp.run_view
            .set_cards(package.as_ref(), memory.as_ref(), pinned.as_ref());
        let graph = run.with_outline(|outline| {
            let frame = self.named_graph(outline, &names)?;
            run.with_state(|state| {
                let state = state?;
                Some(
                    run.with_snapshot(|snapshot| graph::graph_input(&frame, state, snapshot, unit)),
                )
            })
        });
        imp.run_view.set_graph(graph);
        self.update_lists(run, unit);
    }

    /// Shows the cooling result card and the sections of `run` once it is done (`done`); hides them
    /// otherwise.
    fn update_result(&self, run: &StressRun, done: bool) {
        let imp = self.imp();
        if !done {
            imp.run_view.set_cooling(None);
            imp.run_view.set_sections(None);
            return;
        }
        let unit = imp
            .settings
            .get()
            .map(settings::temperature_unit)
            .unwrap_or_default();
        // The user's names, as they are now (rule 5).
        let names = self
            .app()
            .and_then(|app| app.sensor_settings())
            .unwrap_or_default();
        let (cooling, sections) = run.with_outline(|outline| {
            let (Some(frame), Some(cards)) = (outline.result.as_ref(), outline.cards.as_ref())
            else {
                return (None, None);
            };
            let (frame, cards) = (&frame.named(&names), &cards.named(&names));
            run.with_snapshot(|snapshot| {
                (
                    result::cooling_card(&result::CoolingInput {
                        frame,
                        cards,
                        snapshot,
                        unit,
                    }),
                    Some(result::sections(frame, Some(cards), snapshot, unit)),
                )
            })
        });
        imp.run_view.set_cooling(cooling.as_ref());
        imp.run_view.set_sections(sections.as_ref());
    }

    /// Shows the errors and the events of `run`, made again only when they can have changed.
    fn update_lists(&self, run: &StressRun, unit: TemperatureUnit) {
        let imp = self.imp();
        let number = run.number();
        let key = run.with_state(|state| {
            state.map(|state| {
                let (log, dropped) = state.log();
                (
                    number,
                    state.errors().0.len(),
                    state.phase() == Phase::Done,
                    unit,
                    log.count(),
                    dropped,
                )
            })
        });
        if key.is_some() && imp.lists_key.get() == key {
            return;
        }
        imp.lists_key.set(key);
        let title = run.title();
        let lists = run.with_outline(|outline| {
            run.with_state(|state| {
                let state = state?;
                let errors = run_view_model::errors::errors(&run_view_model::errors::ErrorsInput {
                    state,
                    outline,
                    unit,
                });
                Some((
                    errors,
                    run_view_model::events::events(state, outline, &title),
                ))
            })
        });
        let (errors, events) = lists.unzip();
        imp.run_view.set_errors(number, errors.as_ref());
        imp.run_view.set_events(number, events.as_ref());
    }

    /// The user chose `value` in the CPU map's switch: "Temperature" only on a processor with a
    /// temperature per core; elsewhere the switch goes back, with a toast.
    fn choose_map_value(&self, value: Value) {
        let Some(app) = self.app() else {
            return;
        };
        let per_core = app.stress_run().with_outline(|outline| {
            outline
                .map
                .as_ref()
                .is_some_and(|frame| frame.has_core_temperatures())
        });
        if value == Value::Temperature && !per_core {
            self.toast(&map_words::no_temperature_per_core());
        } else {
            self.imp().map_value.set(value);
        }
        self.update_map(app.stress_run());
    }

    /// "Done": the run leaves the view, the chooser comes back; the result stays in the history.
    pub(crate) fn dismiss_run(&self) {
        if let Some(app) = self.app() {
            self.imp().dismissed.set(app.stress_run().number());
            // Nor does it come back at the next start (rule 56).
            app.forget_shown_run(None);
        }
        self.update_run();
        // The tray tells the finished run no more.
        if let Some(app) = self.app() {
            app.update_tray();
        }
    }

    /// The record in `directory` was deleted: the run it holds is no longer shown, and the history
    /// is read again.
    pub(crate) fn forget_record(&self, directory: &std::path::Path) {
        self.forget_records(&[directory.to_path_buf()]);
    }

    /// The records in `directories` were deleted ("Delete Result", "Clear History"): the finished
    /// run shown is no longer shown when its record is one of them (rule 49).
    pub(crate) fn forget_records(&self, directories: &[std::path::PathBuf]) {
        let Some(app) = self.app() else {
            return;
        };
        let names: Vec<&str> = directories
            .iter()
            .filter_map(|directory| directory.file_name().and_then(|name| name.to_str()))
            .collect();
        app.forget_shown_run(Some(&names));
        let shown = matches!(
            app.stress_run().end(),
            Some(End::Finished { directory: shown, .. }) if directories.contains(&shown)
        );
        if shown {
            self.dismiss_run();
        }
        self.refresh();
    }

    /// "Retest Affected Cores…" of the finished run shown, read back from its record.
    pub(crate) fn retest_run(&self) {
        if let Some(directory) = self.saved_record() {
            self.retest_record(directory);
        }
    }

    /// The record of the finished run shown, once it is saved.
    fn saved_record(&self) -> Option<std::path::PathBuf> {
        self.app().and_then(|app| match app.stress_run().end() {
            Some(End::Finished {
                directory,
                not_saved: None,
                ..
            }) => Some(directory),
            Some(
                End::Finished { .. }
                | End::Refused(_)
                | End::Failed(_)
                | End::Lost
                | End::Frozen { .. },
            )
            | None => None,
        })
    }

    /// "Share…": the share dialog of the finished run shown, read back from its record.
    pub(crate) fn share_run(&self) {
        let directory = self.saved_record();
        if let (Some(directory), Some(window)) = (
            directory,
            self.root().and_downcast::<crate::window::Window>(),
        ) {
            window.share_record(directory);
        }
    }

    /// "Run Again": the run's test or sequence again.
    pub(crate) fn run_again(&self) {
        let request = self.app().and_then(|app| {
            app.stress_run()
                .with_outline(|outline| outline.request.clone())
        });
        if let Some(request) = request {
            self.start_again(&request);
        }
    }

    /// Scrolls the run view to `to`, for a shot; true once it is there and stayed there over the
    /// last calls, so that the layout has settled. The scrollbar is left out of a shot scrolled down:
    /// its indicator fades on a timer of its own, whatever the animations setting.
    pub(crate) fn scroll_run_view(&self, to: ScrollTo) -> bool {
        let run_view = &self.imp().run_view;
        let Some(scrolled) = run_view
            .ancestor(gtk::ScrolledWindow::static_type())
            .and_downcast::<gtk::ScrolledWindow>()
        else {
            return false;
        };
        let policy = if to == ScrollTo::Top {
            gtk::PolicyType::Automatic
        } else {
            gtk::PolicyType::External
        };
        // Setting the policy queues a new layout even when it is the same, and a widget waiting
        // for its layout draws nothing: a shot polled just before its capture must not.
        if scrolled.policy().1 != policy {
            scrolled.set_vscrollbar_policy(policy);
        }
        let adjustment = scrolled.vadjustment();
        let end = (adjustment.upper() - adjustment.page_size()).max(0.0);
        let card: gtk::Widget = match to {
            ScrollTo::Top => return self.settle_scroll(&adjustment, 0.0),
            ScrollTo::End => return self.settle_scroll(&adjustment, end),
            ScrollTo::Graph => run_view.graph_card().upcast(),
            ScrollTo::Errors => run_view.errors_section().upcast(),
            ScrollTo::Cooling => run_view.cooling_card().upcast(),
        };
        let Some(content) = run_view.parent() else {
            return false;
        };
        if !card.is_visible() || card.height() == 0 {
            return false;
        }
        let Some(point) = card.compute_point(&content, &gtk::graphene::Point::zero()) else {
            return false;
        };
        self.settle_scroll(&adjustment, (f64::from(point.y()) - 24.0).clamp(0.0, end))
    }

    /// Scrolls `adjustment` to `target`; true once it is there and the last [`SETTLED_FRAMES`]
    /// frames found the same target. A call between two frames sees the layout of the last one,
    /// which a change of the window's width may not have finished: it counts only when a new
    /// frame came, and asks for one.
    fn settle_scroll(&self, adjustment: &gtk::Adjustment, target: f64) -> bool {
        let frame = self.frame_clock().map_or(0, |clock| clock.frame_counter());
        let scrolled_to = &self.imp().scrolled_to;
        let frames = match scrolled_to.get() {
            Some((last, frames, last_frame)) if (last - target).abs() <= 0.5 => {
                if frame == last_frame {
                    frames
                } else {
                    frames + 1
                }
            }
            Some(_) | None => 1,
        };
        scrolled_to.set(Some((target, frames, frame)));
        self.queue_draw();
        if (adjustment.value() - target).abs() > 0.5 {
            adjustment.set_value(target);
            return false;
        }
        frames >= SETTLED_FRAMES
    }

    /// Whether the run view is shown.
    pub(crate) fn shows_run(&self) -> bool {
        self.imp().pages.visible_child_name().as_deref() == Some("run")
    }

    /// Whether the run view shows the run completely: its header while it lives, its verdict once
    /// it is done, its CPU map (the capture's readiness).
    pub(crate) fn shows_run_completely(&self) -> bool {
        let Some(app) = self.app() else {
            return false;
        };
        let run = app.stress_run();
        let done = run.with_state(|state| state.is_some_and(|state| state.phase() == Phase::Done));
        let mapped = run.with_outline(|outline| outline.map.is_some());
        let (header, verdict) = self.imp().run_view.shown();
        self.shows_run()
            && header != done
            && verdict == done
            && self.imp().run_view.map().shown() == mapped
    }

    /// Shows the page named `name`, the chooser or the run, unless it is shown: a page shown again
    /// redraws nothing.
    fn show_page(&self, name: &str) {
        let pages = &self.imp().pages;
        let shown = pages.visible_child_name();
        if shown.as_deref() == Some(name) {
            return;
        }
        pages.set_visible_child_name(name);
        // The chooser comes back: what it shows is read again, the run's record in the history
        // with it. While the run is shown nothing changes behind it.
        if shown.is_some() && name == "chooser" {
            self.refresh();
        }
    }

    /// The run view, for the checks and the captures.
    pub(crate) fn run_view(&self) -> crate::widgets::RunView {
        self.imp().run_view.get()
    }
}
