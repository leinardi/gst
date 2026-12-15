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

//! The shot manifest, without GTK: the states the demo can show by now, each with the machines it
//! applies to and, for a named scenario of a state (the memory-error histogram, a data case), its
//! identifier; and the shots they make: every entry on each of its machines, wide and narrow,
//! light and dark (docs/architecture.md, "The demo mode").

use std::fmt;

use crate::demo::{Case, Dialog, Machine, Milestone, PastRun, State, View, controls::Style};

/// The scenario of the graph's shots: the run view scrolled to its graph card.
pub(crate) const GRAPH: &str = "graph";

/// The scenario of the errors' shots: the run view scrolled to its errors, the first one open.
pub(crate) const ERRORS: &str = "errors";

/// The scenario of the memory error's shots: state 8 as a Memory run with wrong words scripted
/// into it (`Case::MemoryErrors`), its row open and the view at its end, where the bit histogram
/// is.
pub(crate) const MEMORY_ERROR: &str = Case::MemoryErrors.id();

/// The scenario of a finished run's sections: the run view scrolled to its end, "Hardware and
/// Versions" whole, "Parameters" and "Sensors During the Run" above it.
pub(crate) const RESULT: &str = "result";

/// The scenario of the inferred limit: the Cooling result on A, which reports no temperature
/// limit, scrolled to its card with the note "Inferred from behaviour".
pub(crate) const INFERRED: &str = "inferred";

/// The scenario of A with derived power set up (`Case::DerivedPower`): its Sensors view, the
/// Derived Power dialog with "Turn Off", the Rename dialog of the derived sensor, and its runs.
pub(crate) const DERIVED: &str = Case::DerivedPower.id();

/// The scenario of A with "CPU Fan" hidden and "Show Hidden Sensors" on (`Case::HiddenFan`): the
/// Sensors view at the fans at zero, shown, among which "CPU Fan" reads 0 RPM, dimmed.
pub(crate) const HIDDEN: &str = Case::HiddenFan.id();

/// The scenario of A's Sensors view with its fans at zero shown ("Show").
pub(crate) const FANS: &str = "fans";

/// The scenario of Preferences on its Data page.
pub(crate) const DATA: &str = "data";

/// The scenario of the alert "Could Not Start the Test" over state 2 (`Case::StartFailed`): an
/// installed engine that failed to launch, and the response "Save Support Report…".
pub(crate) const START_FAILED: &str = Case::StartFailed.id();

/// The scenario of the share dialog with both its switches on: the serial numbers and the host
/// name in its text.
pub(crate) const PRIVATE: &str = "private";

/// The scenario of the About dialog on its page "Troubleshooting".
pub(crate) const TROUBLESHOOTING: &str = "troubleshooting";

/// The scenario of the Core by Core setup page "Retest Affected Cores…" opens from A's failed Core
/// by Core, every core but the failed one skipped (M7.5).
pub(crate) const RETEST: &str = "retest";

/// The scenario of state 10 on A as a Core by Core run under the load pattern "Load and Idle"
/// (`Case::LoadAndIdle`), at its end, where its parameters name the pattern (M7.5).
pub(crate) const LOAD_AND_IDLE: &str = Case::LoadAndIdle.id();

/// The scenario of Preferences on a desktop with no tray ("Tray Available" off).
pub(crate) const NO_TRAY: &str = "no-tray";

/// The scenario of Preferences with background running denied ("Background Running Allowed"
/// off).
pub(crate) const DENIED: &str = "background-denied";

/// One state of the manifest and the machines it is captured on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    /// The state.
    pub(crate) state: State,
    /// The machines, in the order they are captured.
    pub(crate) machines: &'static [Machine],
    /// A named scenario of the state, apart from the state and the machine: none for the state as
    /// it is.
    pub(crate) scenario: Option<&'static str>,
    /// The view shown: the Test view for the states themselves.
    pub(crate) view: View,
    /// The result page open over the view, if any.
    pub(crate) result: Option<PastRun>,
    /// The dialog open over the view or the result page, if any.
    pub(crate) dialog: Option<Dialog>,
}

/// The manifest: each task of M4a and M4b adds the states it builds (docs/internal/roadmap.md). The Test
/// view (task 7) shows the first start, the idle view with a history, and the start after an
/// interrupted run, on each machine; the setup page (task 9) shows Core by Core on each machine
/// and, on E only, the Processor Diagnostic it cannot run; the sequence page (task 10) shows
/// "Curve Tuning" on each machine; the warnings (task 11) show All Cores on each machine with
/// Power Saver on and the laptops on battery or the others loaded. The run view (M4b, task 5)
/// shows the run states, 5 to 12, on each machine; its cards (task 7) add the data cases "value
/// missing" on E and "limit unknown" on A and D, as named scenarios of state 7 (`State::RUNNING`); the
/// graph (task 8) adds the run view scrolled to its graph in states 7, 8 and 10 on each machine and
/// in state 19 on A; the errors and events (task 9) add the run view scrolled to its errors, the
/// first one open, in states 8 and 11 on each machine, and state 8 on A as a memory run with its
/// wrong words and their bit histogram; the finished run's sections and the Cooling result (task
/// 10) add the run view scrolled to its end, where its sections are, in states 10 and 13 on each
/// machine, state 18 on A to D at its top and at its end, its cooling card on A scrolled into view
/// with its inferred limit, and state 19 on A at its top and at its end. The demo's pages of M6a
/// (task 8) show, over state 2, the other views and the dialogs, each where it exists (`in_table`),
/// and A's runs in states 7 and 10 with derived power. M6b (task 7) adds the History view on every
/// machine, and on A in state 1, empty; the result pages of A's Core by Core, Overnight and
/// Cooling, D's Memory and E's Quick Check; state 13's run opened through "Open Result" on every
/// machine; the share dialog of A's Core by Core with its switches off and on, and of E's Quick
/// Check; the alerts "Delete This Result?" and of "Clear History…", About's "Troubleshooting" and
/// the dialog of the support report on A (`in_table`). M7 (task 4) adds state 17 on every machine,
/// "Quit and Stop the Test?" over state 7 on A, and Preferences on A with no tray and with
/// background running denied; state 16 hides the window, so it has no shot. M7.5 (task 2) adds the
/// Core by Core setup page that "Retest Affected Cores…" opens from A's failed Core by Core; task 4
/// adds state 10 on A as a Core by Core run under "Load and Idle", at its end.
pub(crate) const MANIFEST: &[Entry] = &[
    Entry {
        state: State::FIRST_START,
        machines: &Machine::ALL,
        scenario: None,
        view: View::Test,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::IDLE,
        machines: &Machine::ALL,
        scenario: None,
        view: View::Test,
        dialog: None,
        result: None,
    },
    // The support report (M6b, task 6): the alert of an engine that could not start, on A.
    Entry {
        state: State::IDLE,
        machines: &[Machine::Desktop],
        scenario: Some(START_FAILED),
        view: View::Test,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::CONFIGURING,
        machines: &Machine::ALL,
        scenario: None,
        view: View::Test,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::EDITING,
        machines: &Machine::ALL,
        scenario: None,
        view: View::Test,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::WARNINGS,
        machines: &Machine::ALL,
        scenario: None,
        view: View::Test,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::PREPARING,
        machines: &Machine::ALL,
        scenario: None,
        view: View::Test,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::RUNNING,
        machines: &Machine::ALL,
        scenario: None,
        view: View::Test,
        dialog: None,
        result: None,
    },
    // The data cases of a run (task 7): a value missing, where E has no sensor and no clock; a
    // limit unknown, where A and D report none and none is set.
    Entry {
        state: State::RUNNING,
        machines: &[Machine::Virtual],
        scenario: Some("value-missing"),
        view: View::Test,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::RUNNING,
        machines: &[Machine::Desktop, Machine::Workstation],
        scenario: Some("limit-unknown"),
        view: View::Test,
        dialog: None,
        result: None,
    },
    // The graph (task 8), scrolled into view: running, running with errors, passed, and the
    // Cooling run that did not settle (always on A).
    Entry {
        state: State::RUNNING,
        machines: &Machine::ALL,
        scenario: Some(GRAPH),
        view: View::Test,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::FAILING,
        machines: &Machine::ALL,
        scenario: None,
        view: View::Test,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::FAILING,
        machines: &Machine::ALL,
        scenario: Some(GRAPH),
        view: View::Test,
        dialog: None,
        result: None,
    },
    // The errors and the events (task 9), scrolled into view with the first error open: running
    // with errors, and failed.
    Entry {
        state: State::FAILING,
        machines: &Machine::ALL,
        scenario: Some(ERRORS),
        view: View::Test,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::STOPPING,
        machines: &Machine::ALL,
        scenario: None,
        view: View::Test,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::PASSED,
        machines: &Machine::ALL,
        scenario: None,
        view: View::Test,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::PASSED,
        machines: &Machine::ALL,
        scenario: Some(GRAPH),
        view: View::Test,
        dialog: None,
        result: None,
    },
    // The sections of a finished run (task 10), scrolled into view.
    Entry {
        state: State::PASSED,
        machines: &Machine::ALL,
        scenario: Some(RESULT),
        view: View::Test,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::FAILED,
        machines: &Machine::ALL,
        scenario: None,
        view: View::Test,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::FAILED,
        machines: &Machine::ALL,
        scenario: Some(ERRORS),
        view: View::Test,
        dialog: None,
        result: None,
    },
    // State 10 on A as a Core by Core run under "Load and Idle", at its end (M7.5).
    Entry {
        state: State::PASSED,
        machines: &[Machine::Desktop],
        scenario: Some(LOAD_AND_IDLE),
        view: View::Test,
        dialog: None,
        result: None,
    },
    // The memory error's row and its bit histogram (task 9), on A.
    Entry {
        state: State::FAILING,
        machines: &[Machine::Desktop],
        scenario: Some(MEMORY_ERROR),
        view: View::Test,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::STOPPED,
        machines: &Machine::ALL,
        scenario: None,
        view: View::Test,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::ABORTED,
        machines: &Machine::ALL,
        scenario: None,
        view: View::Test,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::ABORTED,
        machines: &Machine::ALL,
        scenario: Some(RESULT),
        view: View::Test,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::INTERRUPTED,
        machines: &Machine::ALL,
        scenario: None,
        view: View::Test,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::UNAVAILABLE,
        machines: &[Machine::Virtual],
        scenario: None,
        view: View::Test,
        dialog: None,
        result: None,
    },
    // M7 (task 4): the alert "A Test Is Running" of a desktop with no tray, on A to E.
    Entry {
        state: State::NO_TRAY,
        machines: &Machine::ALL,
        scenario: None,
        view: View::Test,
        dialog: None,
        result: None,
    },
    // "Quit and Stop the Test?" over a running test, on A.
    Entry {
        state: State::RUNNING,
        machines: &[Machine::Desktop],
        scenario: None,
        view: View::Test,
        dialog: Some(Dialog::QuitRunning),
        result: None,
    },
    // Preferences' subtitles of "Closing the Window During a Test" on A: with no tray, and with
    // background running denied (the default's is Preferences' own shot).
    Entry {
        state: State::IDLE,
        machines: &[Machine::Desktop],
        scenario: Some(NO_TRAY),
        view: View::Test,
        dialog: Some(Dialog::Preferences),
        result: None,
    },
    Entry {
        state: State::IDLE,
        machines: &[Machine::Desktop],
        scenario: Some(DENIED),
        view: View::Test,
        dialog: Some(Dialog::Preferences),
        result: None,
    },
    // The Cooling result (task 10): on A to D, where the test exists, at the top and with its
    // sections; on A its card with the inferred limit.
    Entry {
        state: State::COOLING,
        machines: &[
            Machine::Desktop,
            Machine::HybridLaptop,
            Machine::OlderLaptop,
            Machine::Workstation,
        ],
        scenario: None,
        view: View::Test,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::COOLING,
        machines: &[
            Machine::Desktop,
            Machine::HybridLaptop,
            Machine::OlderLaptop,
            Machine::Workstation,
        ],
        scenario: Some(RESULT),
        view: View::Test,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::COOLING,
        machines: &[Machine::Desktop],
        scenario: Some(INFERRED),
        view: View::Test,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::NOT_SETTLED,
        machines: &[Machine::Desktop],
        scenario: None,
        view: View::Test,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::NOT_SETTLED,
        machines: &[Machine::Desktop],
        scenario: Some(GRAPH),
        view: View::Test,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::NOT_SETTLED,
        machines: &[Machine::Desktop],
        scenario: Some(RESULT),
        view: View::Test,
        dialog: None,
        result: None,
    },
    // The demo's pages (M6a, task 8): the Sensors and Hardware views on every machine, A's
    // Sensors view with a sensor hidden and with its fans at zero shown; the Derived Power and
    // Rename dialogs on A, without and with derived power; Preferences on every machine, both
    // pages; Keyboard Shortcuts and About on A; A's runs with derived power.
    Entry {
        state: State::IDLE,
        machines: &Machine::ALL,
        scenario: None,
        view: View::Sensors,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::IDLE,
        machines: &[Machine::Desktop],
        scenario: Some(HIDDEN),
        view: View::Sensors,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::IDLE,
        machines: &[Machine::Desktop],
        scenario: Some(FANS),
        view: View::Sensors,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::IDLE,
        machines: &Machine::ALL,
        scenario: None,
        view: View::Hardware,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::IDLE,
        machines: &[Machine::Desktop],
        scenario: None,
        view: View::Sensors,
        dialog: Some(Dialog::DerivedPower),
        result: None,
    },
    Entry {
        state: State::IDLE,
        machines: &[Machine::Desktop],
        scenario: None,
        view: View::Sensors,
        dialog: Some(Dialog::RenameSensor),
        result: None,
    },
    Entry {
        state: State::IDLE,
        machines: &[Machine::Desktop],
        scenario: Some(DERIVED),
        view: View::Sensors,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::IDLE,
        machines: &[Machine::Desktop],
        scenario: Some(DERIVED),
        view: View::Sensors,
        dialog: Some(Dialog::DerivedPower),
        result: None,
    },
    Entry {
        state: State::IDLE,
        machines: &[Machine::Desktop],
        scenario: Some(DERIVED),
        view: View::Sensors,
        dialog: Some(Dialog::RenameSensor),
        result: None,
    },
    Entry {
        state: State::IDLE,
        machines: &Machine::ALL,
        scenario: None,
        view: View::Test,
        dialog: Some(Dialog::Preferences),
        result: None,
    },
    Entry {
        state: State::IDLE,
        machines: &Machine::ALL,
        scenario: Some(DATA),
        view: View::Test,
        dialog: Some(Dialog::Preferences),
        result: None,
    },
    Entry {
        state: State::IDLE,
        machines: &[Machine::Desktop],
        scenario: None,
        view: View::Test,
        dialog: Some(Dialog::Shortcuts),
        result: None,
    },
    Entry {
        state: State::IDLE,
        machines: &[Machine::Desktop],
        scenario: None,
        view: View::Test,
        dialog: Some(Dialog::About),
        result: None,
    },
    Entry {
        state: State::RUNNING,
        machines: &[Machine::Desktop],
        scenario: Some(DERIVED),
        view: View::Test,
        dialog: None,
        result: None,
    },
    Entry {
        state: State::PASSED,
        machines: &[Machine::Desktop],
        scenario: Some(DERIVED),
        view: View::Test,
        dialog: None,
        result: None,
    },
    // M6b (task 7): the History view on every machine, and empty on A in state 1.
    Entry {
        state: State::IDLE,
        machines: &Machine::ALL,
        scenario: None,
        view: View::History,
        result: None,
        dialog: None,
    },
    Entry {
        state: State::FIRST_START,
        machines: &[Machine::Desktop],
        scenario: None,
        view: View::History,
        result: None,
        dialog: None,
    },
    // The result pages: A's failed, interrupted and Cooling runs, D's Memory with its power
    // measured, E's Quick Check without sensors; state 13's run through "Open Result".
    Entry {
        state: State::IDLE,
        machines: &[Machine::Desktop],
        scenario: None,
        view: View::History,
        result: Some(PastRun::CoreByCore),
        dialog: None,
    },
    Entry {
        state: State::IDLE,
        machines: &[Machine::Desktop],
        scenario: None,
        view: View::History,
        result: Some(PastRun::Overnight),
        dialog: None,
    },
    Entry {
        state: State::IDLE,
        machines: &[Machine::Desktop],
        scenario: None,
        view: View::History,
        result: Some(PastRun::Cooling),
        dialog: None,
    },
    Entry {
        state: State::IDLE,
        machines: &[Machine::Workstation],
        scenario: None,
        view: View::History,
        result: Some(PastRun::Memory),
        dialog: None,
    },
    Entry {
        state: State::IDLE,
        machines: &[Machine::Virtual],
        scenario: None,
        view: View::History,
        result: Some(PastRun::QuickCheck),
        dialog: None,
    },
    Entry {
        state: State::INTERRUPTED,
        machines: &Machine::ALL,
        scenario: None,
        view: View::Test,
        result: Some(PastRun::Interrupted),
        dialog: None,
    },
    // "Retest Affected Cores…" of A's failed Core by Core: its setup page (M7.5).
    Entry {
        state: State::IDLE,
        machines: &[Machine::Desktop],
        scenario: Some(RETEST),
        view: View::History,
        result: Some(PastRun::CoreByCore),
        dialog: None,
    },
    // The share dialog of A's Core by Core, its switches off and on, and of E's Quick Check;
    // "Delete This Result?" and "Clear History…" on A.
    Entry {
        state: State::IDLE,
        machines: &[Machine::Desktop],
        scenario: None,
        view: View::History,
        result: Some(PastRun::CoreByCore),
        dialog: Some(Dialog::Share),
    },
    Entry {
        state: State::IDLE,
        machines: &[Machine::Desktop],
        scenario: Some(PRIVATE),
        view: View::History,
        result: Some(PastRun::CoreByCore),
        dialog: Some(Dialog::Share),
    },
    Entry {
        state: State::IDLE,
        machines: &[Machine::Virtual],
        scenario: None,
        view: View::History,
        result: Some(PastRun::QuickCheck),
        dialog: Some(Dialog::Share),
    },
    Entry {
        state: State::IDLE,
        machines: &[Machine::Desktop],
        scenario: None,
        view: View::History,
        result: Some(PastRun::CoreByCore),
        dialog: Some(Dialog::DeleteResult),
    },
    Entry {
        state: State::IDLE,
        machines: &[Machine::Desktop],
        scenario: None,
        view: View::History,
        result: None,
        dialog: Some(Dialog::ClearHistory),
    },
    // About's "Troubleshooting" and the dialog of the support report, on A.
    Entry {
        state: State::IDLE,
        machines: &[Machine::Desktop],
        scenario: Some(TROUBLESHOOTING),
        view: View::Test,
        result: None,
        dialog: Some(Dialog::About),
    },
    Entry {
        state: State::IDLE,
        machines: &[Machine::Desktop],
        scenario: None,
        view: View::Test,
        result: None,
        dialog: Some(Dialog::Report),
    },
];

/// Which shots a capture takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ShotSet {
    /// The review's: every shot of [`MANIFEST`].
    #[default]
    Review,
    /// The store listing's: [`STORE`], the screenshots the metainfo names (`--store`).
    Store,
}

/// One screenshot of the store listing: a state of the manifest on one of its machines, in the
/// listing's window and light, saved under the name the metainfo gives its image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StoreShot {
    /// The PNG's name without the extension, as `data/screenshots/<name>.png` in the metainfo.
    pub(crate) name: &'static str,
    /// The state.
    pub(crate) state: State,
    /// The named scenario of the state, if any.
    pub(crate) scenario: Option<&'static str>,
    /// The machine.
    pub(crate) machine: Machine,
}

impl StoreShot {
    /// The shot it is: the listing's window, light, as Flathub's listing shows it.
    pub(crate) const fn shot(self) -> Shot {
        Shot {
            state: self.state,
            scenario: self.scenario,
            view: View::Test,
            dialog: None,
            result: None,
            machine: self.machine,
            width: Width::Listing,
            look: Look::Light,
        }
    }
}

/// The store listing's screenshots, in the metainfo's order (docs/internal/release.md,
/// "Screenshots"): the Test view; a run with errors found; a passed run at its graph; the map of
/// the workstation's 128 logical CPUs; a test's setup page.
pub(crate) const STORE: &[StoreShot] = &[
    StoreShot {
        name: "test",
        state: State::IDLE,
        scenario: None,
        machine: Machine::Desktop,
    },
    StoreShot {
        name: "errors",
        state: State::FAILING,
        scenario: None,
        machine: Machine::Desktop,
    },
    StoreShot {
        name: "passed",
        state: State::PASSED,
        scenario: Some(GRAPH),
        machine: Machine::Desktop,
    },
    StoreShot {
        name: "cpu-map",
        state: State::RUNNING,
        scenario: None,
        machine: Machine::Workstation,
    },
    StoreShot {
        name: "setup",
        state: State::CONFIGURING,
        scenario: None,
        machine: Machine::HybridLaptop,
    },
];

/// The window's width class in a shot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Width {
    /// The prototype's window, 1220 × 856.
    Wide,
    /// Below the narrow breakpoint, 400 × 820 (ui.md 226).
    Narrow,
    /// The store listing's window, 1000 × 700: the largest Flathub's quality guidelines accept for
    /// a screenshot, as GX52's.
    Listing,
}

impl Width {
    /// Both, in the order they are captured.
    pub(crate) const ALL: [Self; 2] = [Self::Wide, Self::Narrow];

    /// The window's size, in application pixels.
    pub(crate) const fn size(self) -> (i32, i32) {
        match self {
            Self::Wide => (1220, 856),
            Self::Narrow => (400, 820),
            Self::Listing => (1000, 700),
        }
    }

    /// Its part of a file name.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Wide => "wide",
            Self::Narrow => "narrow",
            Self::Listing => "listing",
        }
    }

    /// Whether the review control "Narrow Window" is on.
    pub(crate) const fn narrow(self) -> bool {
        matches!(self, Self::Narrow)
    }
}

/// The style of a shot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    /// Light.
    Light,
    /// Dark.
    Dark,
}

impl Look {
    /// Both, in the order they are captured.
    pub(crate) const ALL: [Self; 2] = [Self::Light, Self::Dark];

    /// Its part of a file name.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    /// The review control's style that shows it.
    pub(crate) const fn style(self) -> Style {
        match self {
            Self::Light => Style::Light,
            Self::Dark => Style::Dark,
        }
    }

    /// Whether libadwaita draws it dark.
    pub(crate) const fn dark(self) -> bool {
        matches!(self, Self::Dark)
    }
}

/// One shot: a state on a machine, at a width, in a style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shot {
    /// The state.
    pub(crate) state: State,
    /// The named scenario of the state, if any.
    pub(crate) scenario: Option<&'static str>,
    /// The view shown.
    pub(crate) view: View,
    /// The result page open over it, if any.
    pub(crate) result: Option<PastRun>,
    /// The dialog open over them, if any.
    pub(crate) dialog: Option<Dialog>,
    /// The machine.
    pub(crate) machine: Machine,
    /// The width.
    pub(crate) width: Width,
    /// The style.
    pub(crate) look: Look,
}

impl Shot {
    /// The case of the state's run it shows: the one its scenario names, else the state as it is.
    pub(crate) fn case(self) -> Case {
        self.scenario.and_then(Case::from_id).unwrap_or_default()
    }

    /// Whether it shows a demo page: a view other than the Test view, a result page or a dialog.
    pub(crate) fn page(self) -> bool {
        self.view != View::Test || self.result.is_some() || self.dialog.is_some()
    }

    /// The milestone that shows it: M7 for the alerts of closing and quitting during a run; M6b for
    /// the History view, a result page, a dialog of M6b and About's "Troubleshooting"; M6a for the
    /// other demo pages; else its state's.
    pub(crate) fn milestone(self) -> Milestone {
        if matches!(self.scenario, Some(RETEST | LOAD_AND_IDLE)) {
            return Milestone::M7_5;
        }
        if self.dialog.map(Dialog::milestone) == Some(Milestone::M7) {
            return Milestone::M7;
        }
        let m6b = self.view == View::History
            || self.result.is_some()
            || self.dialog.map(Dialog::milestone) == Some(Milestone::M6b)
            || self.scenario == Some(TROUBLESHOOTING);
        if m6b {
            Milestone::M6b
        } else if self.page() {
            Milestone::M6a
        } else {
            self.state.milestone()
        }
    }

    /// Its PNG's name without the extension: `<state>-<machine>-<width>-<style>`, with the view
    /// other than the Test view, the result page, the dialog and the named scenario after the
    /// state, in that order (`02-sensors-rename-sensor-derived-a-wide-light`,
    /// `02-history-result-core-by-core-share-private-a-wide-light`), the state's number in the
    /// review control's list on two digits.
    pub(crate) fn name(self) -> String {
        let view = if self.view == View::Test {
            String::new()
        } else {
            format!("-{}", self.view.id())
        };
        let result = self
            .result
            .map(|run| format!("-result-{}", run.id()))
            .unwrap_or_default();
        let dialog = self
            .dialog
            .map(|dialog| format!("-{}", dialog.id()))
            .unwrap_or_default();
        let scenario = self
            .scenario
            .map(|scenario| format!("-{scenario}"))
            .unwrap_or_default();
        format!(
            "{:02}{view}{result}{dialog}{scenario}-{}-{}-{}",
            self.state.number(),
            self.machine.letter(),
            self.width.name(),
            self.look.name()
        )
    }
}

/// Why a manifest cannot be captured.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ManifestError {
    /// The state never shows on the machine: it always moves to another one.
    Excluded(State, Machine),
    /// The state hides the window, so there is nothing to capture: state 16.
    WindowHidden(State),
    /// The state, or one of its machines, is listed twice under the same scenario.
    Twice(State, Machine, Option<&'static str>),
    /// The view, result page, dialog and scenario are not a combination of the tables of M6a's
    /// task 8 and M6b's task 7 on the machine in that state: the dialog does not exist there, or
    /// shows nothing new.
    NotInTable(Page, Machine),
}

/// The page of an entry on a machine, as [`ManifestError::NotInTable`] names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Page {
    /// The state.
    pub(crate) state: State,
    /// The view.
    pub(crate) view: View,
    /// The result page.
    pub(crate) result: Option<PastRun>,
    /// The dialog.
    pub(crate) dialog: Option<Dialog>,
    /// The named scenario.
    pub(crate) scenario: Option<&'static str>,
}

impl fmt::Display for ManifestError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Excluded(state, machine) => write!(
                formatter,
                "“{}” is never shown on {}: it shows {}",
                state.title(),
                machine.title(),
                state.machine(*machine).title()
            ),
            Self::WindowHidden(state) => {
                write!(
                    formatter,
                    "“{}” hides the window: there is nothing to capture",
                    state.title()
                )
            }
            Self::NotInTable(page, machine) => write!(
                formatter,
                "the {} view{}{}{} in “{}” on {} is not in the demo's table",
                page.view.id(),
                page.result
                    .map(|run| format!(" with the result {}", run.id()))
                    .unwrap_or_default(),
                page.dialog
                    .map(|dialog| format!(" with the dialog {}", dialog.id()))
                    .unwrap_or_default(),
                page.scenario
                    .map(|scenario| format!(" ({scenario})"))
                    .unwrap_or_default(),
                page.state.title(),
                machine.title()
            ),
            Self::Twice(state, machine, scenario) => write!(
                formatter,
                "“{}”{} on {} is listed twice",
                state.title(),
                scenario
                    .map(|scenario| format!(" ({scenario})"))
                    .unwrap_or_default(),
                machine.title()
            ),
        }
    }
}

/// The shots of `manifest`, in the order they are taken: by state, then machine, width and
/// style, so that a state is applied once per machine.
///
/// # Errors
///
/// [`ManifestError`] for an entry whose state never shows on one of its machines, hides the
/// window (state 16), shows a page outside the demo's tables (`in_table`), or comes twice under the
/// same view, result page, dialog and scenario.
pub(crate) fn shots(manifest: &[Entry]) -> Result<Vec<Shot>, ManifestError> {
    let mut shots = Vec::new();
    let mut seen = Vec::new();
    for entry in manifest {
        if entry.state == State::WINDOW_CLOSED {
            return Err(ManifestError::WindowHidden(entry.state));
        }
        for &machine in entry.machines {
            if entry.state.machine(machine) != machine {
                return Err(ManifestError::Excluded(entry.state, machine));
            }
            if !in_table(entry, machine) {
                return Err(ManifestError::NotInTable(
                    Page {
                        state: entry.state,
                        view: entry.view,
                        dialog: entry.dialog,
                        result: entry.result,
                        scenario: entry.scenario,
                    },
                    machine,
                ));
            }
            let key = (
                entry.state,
                machine,
                entry.scenario,
                entry.view,
                entry.result,
                entry.dialog,
            );
            if seen.contains(&key) {
                return Err(ManifestError::Twice(entry.state, machine, entry.scenario));
            }
            seen.push(key);
            for width in Width::ALL {
                for look in Look::ALL {
                    shots.push(Shot {
                        state: entry.state,
                        scenario: entry.scenario,
                        view: entry.view,
                        dialog: entry.dialog,
                        result: entry.result,
                        machine,
                        width,
                        look,
                    });
                }
            }
        }
    }
    Ok(shots)
}

/// Whether `entry` shows on `machine` a combination of the demo's tables: M6a's task 8 and M6b's
/// task 7 (docs/internal/roadmap.md). M6a: the Sensors and Hardware views on every machine, and on
/// A the Sensors view with a hidden sensor shown and with its fans at zero shown; the Derived Power
/// and Rename dialogs on A only, the one machine that offers derived power, without and with it set
/// up; Preferences on every machine, on either page; Keyboard Shortcuts and About on A, being the
/// same everywhere; and A's runs in states 7 and 10 with derived power. M6b: the History view on
/// every machine, and on A in state 1, empty; "Clear History…", About's "Troubleshooting" and the
/// support report on A; and the result pages of `result_in_table`. M7: Preferences on A with no
/// tray and with background running denied, and "Quit and Stop the Test?" over state 7 on A ("A
/// Test Is Running" is state 17's). The pages show over state 2, but for the History view's empty
/// state, state 13's result and the quit's alert. The Test view's own scenarios are the states'
/// and are not checked here.
fn in_table(entry: &Entry, machine: Machine) -> bool {
    let on_a = machine == Machine::Desktop;
    if let Some(run) = entry.result {
        return result_in_table(entry, run, machine);
    }
    match entry.dialog {
        Some(Dialog::QuitRunning) => {
            return on_a
                && entry.state == State::RUNNING
                && entry.view == View::Test
                && entry.scenario.is_none();
        }
        Some(Dialog::CloseRunning) => return false,
        _ => {}
    }
    if entry.view == View::Test && entry.dialog.is_none() {
        return match entry.scenario {
            Some(DERIVED) => on_a && matches!(entry.state, State::RUNNING | State::PASSED),
            Some(HIDDEN | FANS | DATA | PRIVATE | TROUBLESHOOTING | NO_TRAY | DENIED) => false,
            _ => true,
        };
    }
    if entry.view == View::History && entry.dialog.is_none() {
        return entry.scenario.is_none()
            && (entry.state == State::IDLE || (entry.state == State::FIRST_START && on_a));
    }
    // A page: over state 2, on every machine or on A only.
    let everywhere = match (entry.view, entry.dialog, entry.scenario) {
        (View::Sensors | View::Hardware, None, None)
        | (View::Test, Some(Dialog::Preferences), None | Some(DATA)) => true,
        (View::Sensors, None, Some(HIDDEN | FANS | DERIVED))
        | (
            View::Sensors,
            Some(Dialog::DerivedPower | Dialog::RenameSensor),
            None | Some(DERIVED),
        )
        | (View::Test, Some(Dialog::Preferences), Some(NO_TRAY | DENIED))
        | (View::Test, Some(Dialog::Shortcuts | Dialog::Report), None)
        | (View::Test, Some(Dialog::About), None | Some(TROUBLESHOOTING))
        | (View::History, Some(Dialog::ClearHistory), None) => false,
        _ => return false,
    };
    entry.state == State::IDLE && (everywhere || on_a)
}

/// Whether `entry`, which opens the result page of `run`, is in M6b's table on `machine`: the
/// pages of A's Core by Core (failed), Overnight (interrupted) and Cooling (its limit inferred), of
/// D's Memory (its power measured) and E's Quick Check (no sensors), over the History view of
/// state 2; state 13's run on every machine, opened through "Open Result" over the Test view; the
/// share dialog of A's Core by Core with its switches off and on, and of E's Quick Check; and
/// "Delete This Result?" on A.
fn result_in_table(entry: &Entry, run: PastRun, machine: Machine) -> bool {
    let page = match (entry.state, entry.view, run) {
        (State::INTERRUPTED, View::Test, PastRun::Interrupted) => true,
        (State::IDLE, View::History, run) => matches!(
            (run, machine),
            (
                PastRun::CoreByCore | PastRun::Overnight | PastRun::Cooling,
                Machine::Desktop
            ) | (PastRun::Memory, Machine::Workstation)
                | (PastRun::QuickCheck, Machine::Virtual)
        ),
        _ => false,
    };
    let core_by_core_on_a = run == PastRun::CoreByCore && machine == Machine::Desktop;
    page && match (entry.dialog, entry.scenario) {
        (None, None) => true,
        (Some(Dialog::Share), None) => {
            core_by_core_on_a || (run == PastRun::QuickCheck && machine == Machine::Virtual)
        }
        (Some(Dialog::Share), Some(PRIVATE))
        | (Some(Dialog::DeleteResult), None)
        | (None, Some(RETEST)) => core_by_core_on_a,
        _ => false,
    }
}

#[cfg(test)]
mod tests;
