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
//! `StressGraphCard`: the graph card of the run view (ui.md 1991 to 2064): the bar with the
//! heading, "Back to Now" and the range switch, the graph and its caption. The switch keeps the
//! range itself (rule 30) and offers only the ranges the run's length allows.

use adw::{prelude::*, subclass::prelude::*};
use gtk::glib;

use super::graph::Graph;
use crate::{
    run_view_model::graph::{self as model, GraphInput, View},
    words::run::graph::{self as words, Range},
};

/// Each range and its toggle's name.
const RANGES: [(Range, &str); 3] = [
    (Range::WholeRun, "whole-run"),
    (Range::LastHour, "last-hour"),
    (Range::FiveMinutes, "five-minutes"),
];

mod imp {
    use std::cell::{Cell, RefCell};

    use adw::subclass::prelude::*;
    use gtk::glib;

    use super::{Graph, Range};

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/com/leinardi/Cautes/ui/graph-card.ui")]
    pub struct GraphCard {
        #[template_child]
        pub card: TemplateChild<gtk::Box>,
        #[template_child]
        pub bar: TemplateChild<gtk::Box>,
        #[template_child]
        pub heading: TemplateChild<gtk::Label>,
        #[template_child]
        pub back_to_now: TemplateChild<gtk::Button>,
        #[template_child]
        pub ranges: TemplateChild<adw::ToggleGroup>,
        #[template_child]
        pub graph: TemplateChild<Graph>,
        #[template_child]
        pub caption: TemplateChild<gtk::Label>,
        /// The ranges the switch offers.
        pub(super) offered: RefCell<Vec<Range>>,
        /// Set while the view changes the switch: its change is not the user's.
        pub(super) updating: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GraphCard {
        const NAME: &'static str = "StressGraphCard";
        type Type = super::GraphCard;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            <Graph as gtk::prelude::StaticTypeExt>::ensure_type();
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for GraphCard {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().setup();
        }
    }
    impl WidgetImpl for GraphCard {}
    impl BinImpl for GraphCard {}
}

glib::wrapper! {
    pub struct GraphCard(ObjectSubclass<imp::GraphCard>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for GraphCard {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl GraphCard {
    /// The texts, the accessible labels and the handlers.
    fn setup(&self) {
        let imp = self.imp();
        imp.heading.set_label(&words::heading());
        imp.back_to_now.set_label(&words::back_to_now());
        imp.card
            .update_property(&[gtk::accessible::Property::Label(&words::card())]);
        imp.ranges
            .update_property(&[gtk::accessible::Property::Label(&words::range_switch())]);
        imp.back_to_now.connect_clicked(glib::clone!(
            #[weak(rename_to = card)]
            self,
            move |_| {
                let graph = &card.imp().graph;
                graph.set_view(View::with_range(graph.view().range));
            }
        ));
        imp.ranges.connect_active_name_notify(glib::clone!(
            #[weak(rename_to = card)]
            self,
            move |group| card.choose(group.active_name().as_deref())
        ));
        imp.graph.connect_view_changed(glib::clone!(
            #[weak(rename_to = card)]
            self,
            move |_| card.update()
        ));
    }

    /// Shows `input`; none hides the card.
    pub(crate) fn set_input(&self, input: Option<GraphInput>) {
        self.set_visible(input.is_some());
        self.imp().graph.set_input(input);
        self.update();
    }

    /// The graph, for the checks.
    #[cfg(test)]
    pub(crate) fn graph(&self) -> &Graph {
        &self.imp().graph
    }

    /// The names of the ranges offered, whether "Back to Now" is shown and the caption, for the
    /// checks.
    #[cfg(test)]
    pub(crate) fn bar(&self) -> (Vec<String>, bool, String) {
        let imp = self.imp();
        let names = (0..imp.ranges.n_toggles())
            .filter_map(|index| Some(imp.ranges.toggle(index)?.name()))
            .map(String::from)
            .collect();
        (
            names,
            imp.back_to_now.is_visible() && imp.ranges.is_visible(),
            imp.caption.label().into(),
        )
    }

    /// Chooses the range named `name` as the user would, for the checks.
    #[cfg(test)]
    pub(crate) fn choose_range(&self, name: &str) {
        self.imp().ranges.set_active_name(Some(name));
    }

    /// Clicks "Back to Now", for the checks.
    #[cfg(test)]
    pub(crate) fn click_back_to_now(&self) {
        self.imp().back_to_now.emit_clicked();
    }

    /// Lower panels, and the title above the switch, in a narrow window.
    pub(crate) fn set_narrow(&self, narrow: bool) {
        let imp = self.imp();
        imp.graph.set_narrow(narrow);
        imp.bar.set_orientation(if narrow {
            gtk::Orientation::Vertical
        } else {
            gtk::Orientation::Horizontal
        });
    }

    /// The user chose the toggle `name`: the range, at the end of the run.
    fn choose(&self, name: Option<&str>) {
        let imp = self.imp();
        if imp.updating.get() {
            return;
        }
        let Some((range, _)) = RANGES.iter().find(|(_, toggle)| Some(*toggle) == name) else {
            return;
        };
        if imp.graph.view().range != *range {
            imp.graph.set_view(View::with_range(*range));
        }
    }

    /// The switch's choices, "Back to Now" and the caption, for the graph's input and view.
    fn update(&self) {
        let imp = self.imp();
        let graph = &imp.graph;
        let (length, live, caption) = {
            let input = graph.input();
            let Some(input) = input.as_ref() else {
                return;
            };
            (
                input.length,
                input.live,
                model::caption(
                    &input.frame,
                    model::strip(&input.frame, graph.view()),
                    &input.marks,
                ),
            )
        };
        let offered = words::ranges(length);
        let view = graph.view();
        imp.updating.set(true);
        if *imp.offered.borrow() != offered {
            imp.ranges.remove_all();
            for (range, name) in RANGES.iter().filter(|(range, _)| offered.contains(range)) {
                imp.ranges.add(
                    adw::Toggle::builder()
                        .name(*name)
                        .label(words::range(*range))
                        .build(),
                );
            }
            imp.offered.replace(offered.clone());
        }
        if let Some((_, name)) = RANGES.iter().find(|(range, _)| *range == view.range) {
            imp.ranges.set_active_name(Some(name));
        }
        imp.updating.set(false);
        imp.ranges.set_visible(offered.len() > 1);
        imp.back_to_now.set_visible(view.back_to_now(live, length));
        if imp.caption.label() != caption {
            imp.caption.set_label(&caption);
        }
    }
}
