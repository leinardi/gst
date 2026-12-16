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

//! `StressRunView`: the run view in the Test view (ui.md 1562 to 1793): the run header card while
//! the run lives, the verdict card once it is done, and the steps strip. It lays out what
//! `run_view_model` made, and changes a widget only when its text or value changes.

use adw::{prelude::*, subclass::prelude::*};
use gtk::glib;

use crate::{
    run_view_model::{
        Action, Header, StepPill, VerdictCard,
        cards::{MemoryCard, PackageCard, Pinned},
        errors::Errors,
        events::Events,
        map::{MapFrame, MapView},
        result::{CoolingCard, Sections},
    },
    widgets::CpuMap,
    words::run::{Glyph, Tone, cards},
};

mod imp {
    use std::cell::{Cell, RefCell};

    use adw::subclass::prelude::*;
    use gtk::glib;

    use crate::run_view_model::{Header, StepPill, VerdictCard};

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/com/leinardi/Cautes/ui/run-view.ui")]
    pub struct RunView {
        #[template_child]
        pub header_card: TemplateChild<gtk::Box>,
        #[template_child]
        pub title: TemplateChild<gtk::Label>,
        #[template_child]
        pub pill: TemplateChild<gtk::Box>,
        #[template_child]
        pub pill_glyph: TemplateChild<gtk::Image>,
        #[template_child]
        pub pill_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub caption: TemplateChild<gtk::Label>,
        #[template_child]
        pub status: TemplateChild<gtk::Label>,
        #[template_child]
        pub elapsed: TemplateChild<gtk::Label>,
        #[template_child]
        pub remaining: TemplateChild<gtk::Label>,
        #[template_child]
        pub progress: TemplateChild<gtk::ProgressBar>,
        #[template_child]
        pub stop_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub stopping_spinner: TemplateChild<gtk::Spinner>,
        #[template_child]
        pub stopping_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub verdict_card: TemplateChild<gtk::Box>,
        #[template_child]
        pub badge: TemplateChild<gtk::Image>,
        #[template_child]
        pub verdict_caption: TemplateChild<gtk::Label>,
        #[template_child]
        pub verdict_title: TemplateChild<gtk::Label>,
        #[template_child]
        pub sentence: TemplateChild<gtk::Label>,
        #[template_child]
        pub note: TemplateChild<gtk::Label>,
        #[template_child]
        pub saved: TemplateChild<gtk::Label>,
        #[template_child]
        pub done_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub run_again_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub report_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub share_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub retest_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub steps: TemplateChild<adw::WrapBox>,
        #[template_child]
        pub cooling_card: TemplateChild<crate::widgets::CoolingCard>,
        #[template_child]
        pub columns: TemplateChild<gtk::Grid>,
        #[template_child]
        pub graph_card: TemplateChild<crate::widgets::GraphCard>,
        #[template_child]
        pub lower_columns: TemplateChild<gtk::Grid>,
        #[template_child]
        pub errors_section: TemplateChild<crate::widgets::ErrorsSection>,
        #[template_child]
        pub events_section: TemplateChild<crate::widgets::EventsSection>,
        #[template_child]
        pub result_sections: TemplateChild<crate::widgets::ResultSections>,
        #[template_child]
        pub left_column: TemplateChild<gtk::Box>,
        #[template_child]
        pub map: TemplateChild<crate::widgets::CpuMap>,
        #[template_child]
        pub memory_card: TemplateChild<crate::widgets::MemoryCard>,
        #[template_child]
        pub right_column: TemplateChild<gtk::Box>,
        #[template_child]
        pub package_card: TemplateChild<crate::widgets::PackageCard>,
        #[template_child]
        pub pinned_card: TemplateChild<gtk::Box>,
        #[template_child]
        pub pinned_heading: TemplateChild<gtk::Label>,
        #[template_child]
        pub pinned_caption: TemplateChild<gtk::Label>,
        #[template_child]
        pub pinned_rows: TemplateChild<crate::widgets::PinnedRows>,
        #[template_child]
        pub pinned_hint: TemplateChild<gtk::Label>,
        #[template_child]
        pub no_sensors: TemplateChild<gtk::Box>,
        #[template_child]
        pub no_sensors_note: TemplateChild<gtk::Label>,
        /// The header shown, if any.
        pub(crate) header: RefCell<Option<Header>>,
        /// The verdict shown, if any, and the line of a record not saved.
        pub(crate) verdict: RefCell<Option<(VerdictCard, Option<String>)>>,
        /// The pills of the steps strip shown.
        pub(crate) pills: RefCell<Vec<StepPill>>,
        /// Whether the window is narrow.
        pub(crate) narrow: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for RunView {
        const NAME: &'static str = "StressRunView";
        type Type = super::RunView;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            <crate::widgets::CpuMap as gtk::prelude::StaticTypeExt>::ensure_type();
            <crate::widgets::MemoryCard as gtk::prelude::StaticTypeExt>::ensure_type();
            <crate::widgets::PackageCard as gtk::prelude::StaticTypeExt>::ensure_type();
            <crate::widgets::PinnedRows as gtk::prelude::StaticTypeExt>::ensure_type();
            <crate::widgets::GraphCard as gtk::prelude::StaticTypeExt>::ensure_type();
            <crate::widgets::ErrorsSection as gtk::prelude::StaticTypeExt>::ensure_type();
            <crate::widgets::EventsSection as gtk::prelude::StaticTypeExt>::ensure_type();
            <crate::widgets::CoolingCard as gtk::prelude::StaticTypeExt>::ensure_type();
            <crate::widgets::ResultSections as gtk::prelude::StaticTypeExt>::ensure_type();
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for RunView {
        fn constructed(&self) {
            self.parent_constructed();
            // The spinner follows the animations setting, also while the run stops.
            if let Some(settings) = gtk::Settings::default() {
                let view = self.obj().downgrade();
                settings.connect_gtk_enable_animations_notify(move |_| {
                    if let Some(view) = view.upgrade() {
                        view.sync_spinner();
                    }
                });
            }
        }
    }
    impl WidgetImpl for RunView {}
    impl BinImpl for RunView {}
}

glib::wrapper! {
    pub struct RunView(ObjectSubclass<imp::RunView>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for RunView {
    fn default() -> Self {
        glib::Object::new()
    }
}

/// The width of the right column beside the CPU map, as the prototype's.
const RIGHT_COLUMN: i32 = 340;

/// The style classes of the tones, one at a time on a widget.
const TONES: [&str; 5] = [
    "tone-neutral",
    "tone-accent",
    "tone-success",
    "tone-warning",
    "tone-error",
];

impl RunView {
    /// Shows `header` while the run lives; none hides the card.
    pub(crate) fn set_header(&self, header: Option<&Header>) {
        let imp = self.imp();
        // A new view shows its card until it is told there is none.
        if imp.header.borrow().as_ref() == header
            && imp.header_card.is_visible() == header.is_some()
        {
            return;
        }
        imp.header_card.set_visible(header.is_some());
        if let Some(header) = header {
            imp.title.set_label(&header.title);
            let (word, glyph, tone) = &header.pill;
            imp.pill_label.set_label(word);
            imp.pill_glyph.set_icon_name(Some(icon(*glyph)));
            set_tone(imp.pill.upcast_ref(), *tone);
            imp.caption.set_label(&header.caption);
            imp.caption.set_visible(!header.caption.is_empty());
            imp.status.set_label(&header.sentence);
            imp.elapsed.set_label(&header.elapsed);
            imp.remaining.set_label(&header.remaining);
            imp.progress.set_visible(header.fraction.is_some());
            imp.progress
                .set_fraction(header.fraction.unwrap_or_default());
            let stopping = header.action == Action::Stopping;
            imp.stop_button.set_visible(!stopping);
            imp.stopping_button.set_visible(stopping);
        }
        imp.header.replace(header.cloned());
        self.sync_spinner();
    }

    /// Shows the spinner while the run stops and animations are on. Without animations (reduced
    /// motion, the demo's capture) it is left out rather than shown still: the disabled
    /// "Stopping…" beside it tells the same.
    fn sync_spinner(&self) {
        let imp = self.imp();
        let stopping = imp
            .header
            .borrow()
            .as_ref()
            .is_some_and(|header| header.action == Action::Stopping);
        let animations =
            gtk::Settings::default().is_some_and(|settings| settings.is_gtk_enable_animations());
        let spinner = &imp.stopping_spinner;
        spinner.set_spinning(stopping && animations);
        spinner.set_visible(stopping && animations);
    }

    /// Shows `verdict` once the run is done, with the line of a record that was not saved; none
    /// hides the card.
    pub(crate) fn set_verdict(&self, verdict: Option<(&VerdictCard, Option<&str>)>) {
        let imp = self.imp();
        let next = verdict.map(|(card, saved)| (card.clone(), saved.map(str::to_owned)));
        if *imp.verdict.borrow() == next {
            return;
        }
        imp.verdict_card.set_visible(next.is_some());
        if let Some((card, saved)) = &next {
            let (glyph, tone) = card.badge;
            imp.badge.set_icon_name(Some(icon(glyph)));
            set_tone(imp.badge.upcast_ref(), tone);
            imp.verdict_caption.set_label(&card.caption);
            imp.verdict_title.set_label(&card.title);
            imp.sentence.set_label(&card.sentence);
            imp.note.set_label(&card.note);
            imp.saved.set_label(saved.as_deref().unwrap_or_default());
            imp.saved.set_visible(saved.is_some());
            imp.report_button.set_visible(card.report);
        }
        imp.verdict.replace(next);
    }

    /// Makes the verdict card a past run's (ui.md, "Result page"): no "Done", "Run Again" through
    /// `run_again`, with `tooltip` (for a run that cannot be run again), and "Share…" through
    /// `share`.
    pub(crate) fn set_result_actions(
        &self,
        run_again: &str,
        tooltip: Option<&str>,
        share: &str,
        retest: &str,
    ) {
        let imp = self.imp();
        imp.done_button.set_visible(false);
        imp.run_again_button.set_action_name(Some(run_again));
        imp.run_again_button.set_tooltip_text(tooltip);
        imp.share_button.set_action_name(Some(share));
        imp.retest_button.set_action_name(Some(retest));
    }

    /// "Retest Affected Cores…": shown only when the run has affected cores, with the tooltip
    /// that says why it cannot be used, if it cannot (its action's owner disables it).
    pub(crate) fn set_retest(&self, visible: bool, tooltip: Option<&str>) {
        let button = &self.imp().retest_button;
        button.set_visible(visible);
        button.set_tooltip_text(tooltip);
    }

    /// "Retest Affected Cores…" of the verdict card (tests and the demo's check).
    #[cfg(test)]
    pub(crate) fn retest_button(&self) -> gtk::Button {
        self.imp().retest_button.get()
    }

    /// The tooltip of "Share…": why it cannot be used yet, or none.
    pub(crate) fn set_share_tooltip(&self, tooltip: Option<&str>) {
        self.imp().share_button.set_tooltip_text(tooltip);
    }

    /// "Share…" of the verdict card (tests).
    #[cfg(test)]
    pub(crate) fn share_button(&self) -> gtk::Button {
        self.imp().share_button.get()
    }

    /// Shows the steps strip's `pills`; none hides it.
    pub(crate) fn set_steps(&self, pills: &[StepPill]) {
        let imp = self.imp();
        if imp.pills.borrow().as_slice() == pills {
            return;
        }
        let steps = &imp.steps;
        while let Some(child) = steps.first_child() {
            steps.remove(&child);
        }
        for pill in pills {
            steps.append(&step_pill(pill));
        }
        steps.set_visible(!pills.is_empty());
        imp.pills.replace(pills.to_vec());
    }

    /// Lays the cards out for a narrow window or a wide one (ui.md 1592 to 1599).
    pub(crate) fn set_narrow(&self, narrow: bool) {
        let imp = self.imp();
        if imp.narrow.replace(narrow) == narrow {
            return;
        }
        let orientation = if narrow {
            gtk::Orientation::Vertical
        } else {
            gtk::Orientation::Horizontal
        };
        imp.header_card.set_orientation(orientation);
        // In a narrow window the right column goes under the left one.
        let (column, row) = if narrow { (0, 1) } else { (1, 0) };
        imp.columns.remove(&*imp.right_column);
        imp.columns.attach(&*imp.right_column, column, row, 1, 1);
        imp.right_column
            .set_width_request(if narrow { -1 } else { RIGHT_COLUMN });
        imp.lower_columns.remove(&*imp.events_section);
        imp.lower_columns
            .attach(&*imp.events_section, column, row, 1, 1);
        imp.events_section
            .set_width_request(if narrow { -1 } else { RIGHT_COLUMN });
        imp.map.set_narrow(narrow);
        imp.graph_card.set_narrow(narrow);
        imp.cooling_card.set_narrow(narrow);
        imp.result_sections.set_narrow(narrow);
        imp.verdict_card.set_orientation(orientation);
        imp.badge.set_halign(if narrow {
            gtk::Align::Start
        } else {
            gtk::Align::Center
        });
    }

    /// Shows the CPU map card's `view` on the map of `frame`; none hides the card.
    pub(crate) fn set_map(&self, map: Option<(&std::sync::Arc<MapFrame>, &MapView)>) {
        self.imp().map.set_map(map);
    }

    /// Shows the package card, the memory card and the pinned sensors card or the note without
    /// sensors; none hides each.
    pub(crate) fn set_cards(
        &self,
        package: Option<&PackageCard>,
        memory: Option<&MemoryCard>,
        pinned: Option<&Pinned>,
    ) {
        let imp = self.imp();
        imp.package_card.set_card(package);
        imp.memory_card.set_card(memory);
        let (card, note) = match pinned {
            Some(Pinned::Card {
                caption,
                hint,
                rows,
            }) => {
                imp.pinned_heading.set_label(&cards::pinned_heading());
                imp.pinned_caption.set_label(caption);
                imp.pinned_hint.set_label(hint);
                imp.pinned_hint.set_visible(rows.is_empty());
                imp.pinned_rows.set_rows(rows);
                (true, false)
            }
            Some(Pinned::NoSensors(note)) => {
                imp.no_sensors_note.set_label(note);
                (false, true)
            }
            None => (false, false),
        };
        imp.pinned_card.set_visible(card);
        imp.no_sensors.set_visible(note);
    }

    /// Shows the graph's `input`; none hides the card.
    pub(crate) fn set_graph(&self, input: Option<crate::run_view_model::graph::GraphInput>) {
        self.imp().graph_card.set_input(input);
    }

    /// The graph card.
    pub(crate) fn graph_card(&self) -> crate::widgets::GraphCard {
        self.imp().graph_card.get()
    }

    /// Shows the errors of run number `run`; none hides the section.
    pub(crate) fn set_errors(&self, run: u64, errors: Option<&Errors>) {
        self.imp().errors_section.set_errors(run, errors);
    }

    /// Shows the lines of run number `run`; none hides the section.
    pub(crate) fn set_events(&self, run: u64, events: Option<&Events>) {
        self.imp().events_section.set_events(run, events);
    }

    /// Shows the cooling result card; none hides it.
    pub(crate) fn set_cooling(&self, card: Option<&CoolingCard>) {
        self.imp().cooling_card.set_card(card);
    }

    /// Shows the sections of a finished run; none hides them.
    pub(crate) fn set_sections(&self, sections: Option<&Sections>) {
        self.imp().result_sections.set_sections(sections);
    }

    /// The sections of a finished run.
    pub(crate) fn result_sections(&self) -> crate::widgets::ResultSections {
        self.imp().result_sections.get()
    }

    /// The cooling result card.
    pub(crate) fn cooling_card(&self) -> crate::widgets::CoolingCard {
        self.imp().cooling_card.get()
    }

    /// The errors section.
    pub(crate) fn errors_section(&self) -> crate::widgets::ErrorsSection {
        self.imp().errors_section.get()
    }

    /// The events section, for the checks.
    #[cfg(test)]
    pub(crate) fn events_section(&self) -> crate::widgets::EventsSection {
        self.imp().events_section.get()
    }

    /// The package card, for the checks.
    #[cfg(test)]
    pub(crate) fn package_card(&self) -> crate::widgets::PackageCard {
        self.imp().package_card.get()
    }

    /// The pinned sensors card's names and values, for the checks.
    #[cfg(test)]
    pub(crate) fn pinned_values(&self) -> Vec<(String, String)> {
        self.imp().pinned_rows.values()
    }

    /// The memory card, for the checks.
    #[cfg(test)]
    pub(crate) fn memory_card(&self) -> crate::widgets::MemoryCard {
        self.imp().memory_card.get()
    }

    /// The CPU map card.
    pub(crate) fn map(&self) -> CpuMap {
        self.imp().map.get()
    }

    /// Whether the header card and the verdict card are shown.
    pub(crate) fn shown(&self) -> (bool, bool) {
        let imp = self.imp();
        (
            imp.header.borrow().is_some(),
            imp.verdict.borrow().is_some(),
        )
    }

    /// The verdict shown, for the checks.
    #[cfg(test)]
    pub(crate) fn verdict(&self) -> Option<VerdictCard> {
        self.imp()
            .verdict
            .borrow()
            .as_ref()
            .map(|(card, _)| card.clone())
    }

    /// The header shown, for the checks.
    #[cfg(test)]
    pub(crate) fn header(&self) -> Option<Header> {
        self.imp().header.borrow().clone()
    }

    /// Whether the header card shows, for the checks.
    #[cfg(test)]
    pub(crate) fn header_card_shown(&self) -> bool {
        self.imp().header_card.is_visible()
    }

    /// Whether the cards are laid out narrow, for the checks.
    #[cfg(test)]
    pub(crate) fn is_narrow(&self) -> bool {
        self.imp().narrow.get()
    }
}

/// One pill of the steps strip: its glyph and its bold label, the step's summary as tooltip.
fn step_pill(pill: &StepPill) -> gtk::Box {
    let glyph = gtk::Image::builder()
        .icon_name(icon(pill.look.glyph))
        .pixel_size(12)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    let label = gtk::Label::builder()
        .label(&pill.label)
        .wrap(true)
        .xalign(0.0)
        .css_classes(["step-label"])
        .build();
    let step = gtk::Box::builder()
        .spacing(6)
        .tooltip_text(&pill.tooltip)
        .css_classes(["step-pill"])
        .build();
    set_tone(step.upcast_ref(), pill.look.tone);
    if pill.look.current {
        step.add_css_class("current");
    }
    if pill.skipped {
        step.add_css_class("skipped");
    }
    step.append(&glyph);
    step.append(&label);
    step
}

/// Gives `widget` the style class of `tone`, and no other tone's.
pub(crate) fn set_tone(widget: &gtk::Widget, tone: Tone) {
    let class = match tone {
        Tone::Neutral => TONES[0],
        Tone::Accent => TONES[1],
        Tone::Success => TONES[2],
        Tone::Warning => TONES[3],
        Tone::Error => TONES[4],
    };
    for other in TONES {
        if other != class {
            widget.remove_css_class(other);
        }
    }
    widget.add_css_class(class);
}

/// The icon of a glyph.
pub(crate) const fn icon(glyph: Glyph) -> &'static str {
    match glyph {
        Glyph::Clock => "cautes-state-clock-symbolic",
        Glyph::Ring => "cautes-state-waiting-symbolic",
        Glyph::Triangle => "cautes-state-running-symbolic",
        Glyph::Check => "cautes-state-passed-symbolic",
        Glyph::Cross => "cautes-state-failed-symbolic",
        Glyph::Dash => "cautes-state-skipped-symbolic",
        Glyph::Square => "cautes-state-stopped-symbolic",
        Glyph::Exclamation => "cautes-state-aborted-symbolic",
        Glyph::BrokenLine => "cautes-state-interrupted-symbolic",
        Glyph::Information => "cautes-state-info-symbolic",
        Glyph::Throttle => "cautes-state-throttled-symbolic",
    }
}
