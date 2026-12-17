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

//! The words of the tray icon's menu (ui.md, "Tray icon and menu").

use std::time::Duration;

use engine::{
    sequence::Sequence,
    state::Verdict,
    test::{Kind, Test},
};

use crate::{
    i18n::{gettext_f, ngettext_f},
    words::{
        format::{self, TemperatureUnit},
        kinds, sequences, test_view,
    },
};

/// The tray item's title, its tooltip: "Cautes".
pub(crate) fn title() -> String {
    gettextrs::gettext("Cautes")
}

/// "Hide Cautes" while the window is shown, "Show Cautes" while it is hidden.
pub(crate) fn toggle(window_shown: bool) -> String {
    if window_shown {
        gettextrs::gettext("Hide Cautes")
    } else {
        gettextrs::gettext("Show Cautes")
    }
}

/// The status line of a live run: "All Cores: 20 min of 1 h, no errors"; " of {total}" only when
/// the run has a known length.
pub(crate) fn live(title: &str, elapsed: Duration, total: Option<Duration>, errors: u64) -> String {
    let time = match total {
        Some(total) => gettext_f(
            // Translators: the time a run has run and its whole length, as in "20 min of 1 h".
            "{elapsed} of {total}",
            &[
                ("elapsed", &format::duration(elapsed)),
                ("total", &format::duration(total)),
            ],
        ),
        None => format::duration(elapsed),
    };
    if errors == 0 {
        gettext_f(
            // Translators: the tray's status line of a live run, as in "All Cores: 20 min of 1 h,
            // no errors".
            "{title}: {time}, no errors",
            &[("title", title), ("time", &time)],
        )
    } else {
        ngettext_f(
            "{title}: {time}, {n} error",
            "{title}: {time}, {n} errors",
            errors,
            &[
                ("title", title),
                ("time", &time),
                ("n", &format::integer(errors)),
            ],
        )
    }
}

/// The status line while a finished run is still shown: "Last run: passed, Core by Core".
pub(crate) fn last_run(verdict: &Verdict, title: &str) -> String {
    gettext_f(
        // Translators: the tray's status line of the finished run the Test view still shows; {verdict}
        // is "passed", "failed", "stopped", "aborted" or "interrupted".
        "Last run: {verdict}, {title}",
        &[
            ("verdict", &test_view::verdict_word(verdict)),
            ("title", title),
        ],
    )
}

/// The status line otherwise.
pub(crate) fn no_test() -> String {
    gettextrs::gettext("No test running")
}

/// The temperature line: "Hottest: Tctl 52.3 °C".
pub(crate) fn hottest(name: &str, celsius: f64, unit: TemperatureUnit) -> String {
    gettext_f(
        // Translators: the tray's temperature line: the processor's package sensor and its value,
        // as in "Hottest: Tctl 52.3 °C".
        "Hottest: {sensor} {value}",
        &[
            ("sensor", name),
            ("value", &format::temperature(celsius, unit)),
        ],
    )
}

/// "Stop Test".
pub(crate) fn stop_test() -> String {
    gettextrs::gettext("Stop Test")
}

/// "Stopping…", disabled.
pub(crate) fn stopping() -> String {
    gettextrs::gettext("Stopping…")
}

/// The submenu "Start".
pub(crate) fn start() -> String {
    gettextrs::gettext("Start")
}

/// A built-in sequence's item: "Quick Check", "Overnight", "Undervolt Check".
pub(crate) fn sequence(sequence: &Sequence) -> String {
    sequences::name(sequence)
}

/// A test's item, with its default length: "All Cores, 1 hour", "Memory, 4 rounds".
pub(crate) fn test(kind: Kind, test: &Test) -> String {
    gettext_f(
        // Translators: a test the tray starts and how long it runs, as in "All Cores, 1 hour".
        "{test}, {length}",
        &[
            ("test", &kinds::title(kind)),
            ("length", &sequences::length(test)),
        ],
    )
}

/// "Quit".
pub(crate) fn quit() -> String {
    gettextrs::gettext("Quit")
}
