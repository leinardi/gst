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

//! The demo mode of Devel builds, `cautes demo [--machine a|b|c|d|e] [--state <n>]`: the real window
//! on one of the five machines of the review (ui.md, "The machines A to E"), replayed from its
//! recording, with a fixed wall time, a seeded history in a temporary directory, settings in memory,
//! and the review controls in a "Demo" section of the primary menu (docs/architecture.md, "The demo
//! mode"). It is a development tool: its menu, like the harness, speaks English only. With
//! `--capture <dir>` it saves the shots of its manifest as PNGs and exits ([`capture`]); with
//! `--store` as well, the store listing's screenshots instead. `--view`, `--result` and `--dialog`
//! open a view other than the Test view, the result page of a seeded run and a dialog over them,
//! once the state is applied ([`pages`]).

pub(crate) mod capture;
pub(crate) mod controls;
pub(crate) mod feed;
pub(crate) mod pages;
pub(crate) mod pins;
pub(crate) mod player;
pub(crate) mod private;
pub(crate) mod script;
pub(crate) mod seed;
pub(crate) mod simulate;

use std::{
    env,
    ffi::OsStr,
    fmt, fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

use engine::record::Profile;
use jiff::{Timestamp, tz::TimeZone};
use machine::{Root, recording::Recording};
use tempfile::TempDir;

use self::capture::manifest::ShotSet;
use crate::{
    config,
    paths::Paths,
    time::{self, TimeSources},
};

/// The first argument that asks for the demo mode.
pub(crate) const ARGUMENT: &str = "demo";

/// The instant every clock of the demo shows: Tuesday 1 December 2026, 10:15 in Berlin, the
/// morning after the newest seeded run of machine A (ui.md, "Seeded runs in the prototype").
const FIXED_TIME: Timestamp = Timestamp::constant(1_796_116_500, 0);

/// The local zone of the demo.
const LOCAL_ZONE: &str = "Europe/Berlin";

/// The local zone, loaded by [`prepare`] before it installs [`local_zone`].
static ZONE: OnceLock<TimeZone> = OnceLock::new();

/// The machines of the review (ui.md, "The machines A to E").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Machine {
    /// A, the enthusiast desktop, the development machine.
    #[default]
    Desktop,
    /// B, the laptop with two kinds of cores.
    HybridLaptop,
    /// C, the small older laptop.
    OlderLaptop,
    /// D, the workstation with two packages.
    Workstation,
    /// E, the virtual machine.
    Virtual,
}

impl Machine {
    /// The five, in the menu's order.
    pub(crate) const ALL: [Self; 5] = [
        Self::Desktop,
        Self::HybridLaptop,
        Self::OlderLaptop,
        Self::Workstation,
        Self::Virtual,
    ];

    /// Its letter on the command line and in the action's target.
    pub(crate) const fn letter(self) -> &'static str {
        match self {
            Self::Desktop => "a",
            Self::HybridLaptop => "b",
            Self::OlderLaptop => "c",
            Self::Workstation => "d",
            Self::Virtual => "e",
        }
    }

    /// The machine of `letter`, in either case.
    pub(crate) fn from_letter(letter: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|machine| machine.letter().eq_ignore_ascii_case(letter))
    }

    /// Its recording, below the directory of the demo's recordings.
    pub(crate) const fn recording(self) -> &'static str {
        match self {
            Self::Desktop => "captures/desktop-5950x",
            Self::HybridLaptop => "captures/laptop-13700h",
            Self::OlderLaptop => "captures/laptop-6600u",
            Self::Workstation => "built/workstation",
            Self::Virtual => "built/virtual-machine",
        }
    }

    /// Its snapshot, read from its recording in the source tree, for unit tests.
    #[cfg(test)]
    pub(crate) fn snapshot(self) -> machine::Snapshot {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("machine/tests/testdata")
            .join(self.recording());
        let recording = Recording::load(&dir).expect("the recording loads");
        machine::Snapshot::read(&recording.into_root())
    }

    /// Its item in the menu (ui.md, "The machines A to E").
    pub(crate) const fn title(self) -> &'static str {
        match self {
            Self::Desktop => "A · Enthusiast desktop (AMD)",
            Self::HybridLaptop => "B · Laptop, two kinds of cores (Intel)",
            Self::OlderLaptop => "C · Small older laptop (Intel)",
            Self::Workstation => "D · Workstation, 2 packages (layout case)",
            Self::Virtual => "E · Virtual machine (empty case)",
        }
    }

    /// Whether it is a laptop: the switch "On Battery" works on B and C only.
    pub(crate) const fn laptop(self) -> bool {
        matches!(self, Self::HybridLaptop | Self::OlderLaptop)
    }
}

/// One of the 19 states of the review control "Show" (ui.md, "The states of the review
/// controls"), numbered from 1 in the list's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct State(u8);

/// The menu items of the states, in order.
const STATE_TITLES: [&str; 19] = [
    "1 · First start, nothing has run",
    "2 · Idle, with a history",
    "3 · Configuring a test",
    "3 · Editing a sequence",
    "4 · Warnings before the start",
    "5 · Preparing (memory test)",
    "6 · Running, no errors",
    "7 · Running, errors found",
    "8 · Stopping",
    "9 · Passed",
    "10 · Failed",
    "11 · Stopped by the user",
    "12 · Aborted by a safety stop",
    "13 · Start after an interrupted run",
    "14 · A test unavailable here",
    "15 · Window closed, with a tray",
    "15 · Window closed, no tray",
    "Cooling test result",
    "Cooling test, not settled in time",
];

/// Which milestone shows a state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Milestone {
    /// The window and the Test view: shown now, by the tasks that build their views.
    M4a,
    /// The run.
    M4b,
    /// The Sensors and Hardware views and the dialogs of the primary menu: the demo's pages
    /// (`View`, `Dialog`).
    M6a,
    /// The History view, the result page of a past run (`PastRun`), the share dialog, the alerts
    /// that delete and clear, and the support report: the demo's pages of M6b.
    M6b,
    /// Background, tray, notifications.
    M7,
    /// Undervolt testing: the setup page a failed run's "Retest Affected Cores…" opens.
    M7_5,
}

impl State {
    /// "1 · First start, nothing has run".
    pub(crate) const FIRST_START: Self = Self(1);
    /// "2 · Idle, with a history": the prototype opens on it.
    pub(crate) const IDLE: Self = Self(2);
    /// "3 · Configuring a test": the setup page of Core by Core.
    pub(crate) const CONFIGURING: Self = Self(3);
    /// "3 · Editing a sequence": the page of the user's "Curve Tuning".
    pub(crate) const EDITING: Self = Self(4);
    /// "5 · Preparing (memory test)".
    pub(crate) const PREPARING: Self = Self(6);
    /// "6 · Running, no errors".
    pub(crate) const RUNNING: Self = Self(7);
    /// "7 · Running, errors found".
    pub(crate) const FAILING: Self = Self(8);
    /// "8 · Stopping".
    pub(crate) const STOPPING: Self = Self(9);
    /// "9 · Passed".
    pub(crate) const PASSED: Self = Self(10);
    /// "10 · Failed".
    pub(crate) const FAILED: Self = Self(11);
    /// "11 · Stopped by the user".
    pub(crate) const STOPPED: Self = Self(12);
    /// "12 · Aborted by a safety stop".
    pub(crate) const ABORTED: Self = Self(13);
    /// "4 · Warnings before the start": the setup page of All Cores with Power Saver on, and on
    /// battery on a laptop or other programs loading a desktop.
    pub(crate) const WARNINGS: Self = Self(5);
    /// "13 · Start after an interrupted run".
    pub(crate) const INTERRUPTED: Self = Self(14);
    /// "14 · A test unavailable here", always on machine E.
    pub(crate) const UNAVAILABLE: Self = Self(15);
    /// "15 · Window closed, with a tray": the window hidden during a run, the tray showing Cautes.
    pub(crate) const WINDOW_CLOSED: Self = Self(16);
    /// "15 · Window closed, no tray": the alert "A Test Is Running" of a desktop with no tray.
    pub(crate) const NO_TRAY: Self = Self(17);
    /// "Cooling test result".
    pub(crate) const COOLING: Self = Self(18);
    /// "Cooling test, not settled in time", always on machine A.
    pub(crate) const NOT_SETTLED: Self = Self(19);

    /// Every state, in the menu's order.
    pub(crate) fn all() -> impl Iterator<Item = Self> {
        (1..=19).map(Self)
    }

    /// The state numbered `number`, 1 to 19.
    pub(crate) fn new(number: u32) -> Option<Self> {
        u8::try_from(number)
            .ok()
            .filter(|number| (1..=19).contains(number))
            .map(Self)
    }

    /// The state numbered `number`, 1 to 19, in a constant (tests).
    #[cfg(test)]
    pub(crate) const fn new_const(number: u8) -> Self {
        assert!(number >= 1 && number <= 19, "a state is numbered 1 to 19");
        Self(number)
    }

    /// Its number, from 1.
    pub(crate) const fn number(self) -> u32 {
        self.0 as u32
    }

    /// Its item in the menu.
    pub(crate) fn title(self) -> &'static str {
        STATE_TITLES[usize::from(self.0 - 1)]
    }

    /// The milestone that shows it.
    pub(crate) const fn milestone(self) -> Milestone {
        match self.0 {
            1..=5 | 14 | 15 => Milestone::M4a,
            16 | 17 => Milestone::M7,
            _ => Milestone::M4b,
        }
    }

    /// The test whose setup page the state shows over the main page, if any.
    pub(crate) const fn setup_kind(self) -> Option<engine::test::Kind> {
        match self {
            Self::CONFIGURING => Some(engine::test::Kind::CoreByCore),
            Self::WARNINGS => Some(engine::test::Kind::AllCores),
            Self::UNAVAILABLE => Some(engine::test::Kind::ProcessorDiagnostic),
            _ => None,
        }
    }

    /// The test whose setup page the state shows over the main page on `machine`: the state's
    /// own, and Cooling for the Cooling result on E, which has no temperature sensor (ui.md 755).
    pub(crate) const fn setup_kind_on(self, machine: Machine) -> Option<engine::test::Kind> {
        if self.0 == Self::COOLING.0 && matches!(machine, Machine::Virtual) {
            return Some(engine::test::Kind::Cooling);
        }
        self.setup_kind()
    }

    /// Whether the setup page the state shows on `machine` says the test cannot run there.
    pub(crate) const fn shows_unavailable(self, machine: Machine) -> bool {
        self.0 == Self::UNAVAILABLE.0
            || (self.0 == Self::COOLING.0 && matches!(machine, Machine::Virtual))
    }

    /// The switches of "Before the Start" the state turns on, on `machine` (ui.md 1183 to 1187).
    pub(crate) fn switches(self, machine: Machine) -> Vec<Switch> {
        if self != Self::WARNINGS {
            return Vec::new();
        }
        let second = if machine.laptop() {
            Switch::OnBattery
        } else {
            Switch::Busy
        };
        vec![Switch::PowerSaver, second]
    }

    /// Whether the state's desktop shows a tray: all but state 17's (ui.md, "Window and Desktop").
    pub(crate) fn tray_available(self) -> bool {
        self != Self::NO_TRAY
    }

    /// Whether the state shows, in its window, a live run that can be stopped: states 6 to 8, over
    /// which the alerts of closing and quitting during a run open.
    pub(crate) fn shows_stoppable_run(self) -> bool {
        matches!(self, Self::PREPARING | Self::RUNNING | Self::FAILING)
    }

    /// Whether the state closes the window once its run can be stopped: states 16 and 17.
    pub(crate) fn closes_window(self) -> bool {
        matches!(self, Self::WINDOW_CLOSED | Self::NO_TRAY)
    }

    /// Whether the state shows the page of the user's "Curve Tuning" over the main page.
    pub(crate) fn shows_sequence(self) -> bool {
        self == Self::EDITING
    }

    /// The machine the state shows: `selected`, or the one the state always uses.
    pub(crate) fn machine(self, selected: Machine) -> Machine {
        match self {
            Self::UNAVAILABLE => Machine::Virtual,
            Self::NOT_SETTLED => Machine::Desktop,
            _ => selected,
        }
    }
}

/// The view of the window a demo page shows (ui.md, "Window and navigation").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum View {
    /// The Test view, where every state shows.
    #[default]
    Test,
    /// The Sensors view.
    Sensors,
    /// The Hardware view.
    Hardware,
    /// The History view.
    History,
}

impl View {
    /// The four, in the view switcher's order.
    pub(crate) const ALL: [Self; 4] = [Self::Test, Self::Sensors, Self::Hardware, Self::History];

    /// Its name on the command line, in a shot's name and as the target of `win.show-view`.
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::Test => "test",
            Self::Sensors => "sensors",
            Self::Hardware => "hardware",
            Self::History => "history",
        }
    }

    /// The view of `id`.
    pub(crate) fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|view| view.id() == id)
    }
}

/// A dialog a demo page shows over its view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Dialog {
    /// "Derived Power", over the Sensors view.
    DerivedPower,
    /// Preferences.
    Preferences,
    /// Keyboard Shortcuts.
    Shortcuts,
    /// About Cautes.
    About,
    /// "Rename Sensor", over the Sensors view.
    RenameSensor,
    /// The share dialog of a result page's run.
    Share,
    /// The alert "Delete This Result?" of a result page.
    DeleteResult,
    /// The alert of "Clear History…", over the History view.
    ClearHistory,
    /// The dialog of the support report, "Save Support Report…" of the primary menu.
    Report,
    /// The alert "A Test Is Running" of a close with the preference "Ask", over a live run.
    CloseRunning,
    /// The alert "Quit and Stop the Test?", over a live run.
    QuitRunning,
}

impl Dialog {
    /// The eleven, in the order of `--dialog`'s usage.
    pub(crate) const ALL: [Self; 11] = [
        Self::DerivedPower,
        Self::Preferences,
        Self::Shortcuts,
        Self::About,
        Self::RenameSensor,
        Self::Share,
        Self::DeleteResult,
        Self::ClearHistory,
        Self::Report,
        Self::CloseRunning,
        Self::QuitRunning,
    ];

    /// Its name on the command line and in a shot's name.
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::DerivedPower => "derived-power",
            Self::Preferences => "preferences",
            Self::Shortcuts => "shortcuts",
            Self::About => "about",
            Self::RenameSensor => "rename-sensor",
            Self::Share => "share",
            Self::DeleteResult => "delete-result",
            Self::ClearHistory => "clear-history",
            Self::Report => "report",
            Self::CloseRunning => "close-running",
            Self::QuitRunning => "quit-running",
        }
    }

    /// The dialog of `id`.
    pub(crate) fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|dialog| dialog.id() == id)
    }

    /// The view it opens over, if it needs one: the Sensors view for the dialogs of its rows, the
    /// History view for "Clear History…". The dialogs of the primary menu open over any view, and
    /// those of a result page over its page.
    pub(crate) const fn view(self) -> Option<View> {
        match self {
            Self::DerivedPower | Self::RenameSensor => Some(View::Sensors),
            Self::ClearHistory => Some(View::History),
            Self::Preferences
            | Self::Shortcuts
            | Self::About
            | Self::Share
            | Self::DeleteResult
            | Self::Report
            | Self::CloseRunning
            | Self::QuitRunning => None,
        }
    }

    /// Whether it opens over a result page: the share dialog and "Delete Result".
    pub(crate) const fn needs_result(self) -> bool {
        matches!(self, Self::Share | Self::DeleteResult)
    }

    /// The milestone that brings it.
    pub(crate) const fn milestone(self) -> Milestone {
        match self {
            Self::DerivedPower
            | Self::Preferences
            | Self::Shortcuts
            | Self::About
            | Self::RenameSensor => Milestone::M6a,
            Self::Share | Self::DeleteResult | Self::ClearHistory | Self::Report => Milestone::M6b,
            Self::CloseRunning | Self::QuitRunning => Milestone::M7,
        }
    }
}

/// A seeded run whose result page the demo opens (`--result`): one of the seeded history (ui.md,
/// "Seeded runs in the prototype"), or the interrupted run of state 13, opened through "Open
/// Result" of its card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum PastRun {
    /// "Core by Core", failed, on A.
    CoreByCore,
    /// "Memory", passed, on every machine.
    Memory,
    /// "Cooling", passed with its limit inferred, on A.
    Cooling,
    /// "Overnight", interrupted, on A.
    Overnight,
    /// "Quick Check", passed, on every machine.
    QuickCheck,
    /// The interrupted run of state 13.
    Interrupted,
}

impl PastRun {
    /// The six, in the order of `--result`'s usage.
    pub(crate) const ALL: [Self; 6] = [
        Self::CoreByCore,
        Self::Memory,
        Self::Cooling,
        Self::Overnight,
        Self::QuickCheck,
        Self::Interrupted,
    ];

    /// Its name on the command line and in a shot's name.
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::CoreByCore => "core-by-core",
            Self::Memory => "memory",
            Self::Cooling => "cooling",
            Self::Overnight => "overnight",
            Self::QuickCheck => "quick-check",
            Self::Interrupted => "interrupted",
        }
    }

    /// The run of `id`.
    pub(crate) fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|run| run.id() == id)
    }

    /// The view its page opens over: the History view, where its row is, or the Test view, whose
    /// card opens the interrupted run.
    pub(crate) const fn view(self) -> View {
        match self {
            Self::Interrupted => View::Test,
            Self::CoreByCore
            | Self::Memory
            | Self::Cooling
            | Self::Overnight
            | Self::QuickCheck => View::History,
        }
    }

    /// The run as `state` seeds it on `machine`, the demo's time being `now_ms`; none when the
    /// state's history does not hold it.
    pub(crate) fn seeded(
        self,
        state: State,
        machine: Machine,
        now_ms: u64,
    ) -> Option<seed::Seeded> {
        if self == Self::Interrupted {
            return (state == State::INTERRUPTED).then(|| seed::interrupted(machine, now_ms));
        }
        if state == State::FIRST_START {
            return None;
        }
        let title = match self {
            Self::CoreByCore => engine::test::Kind::CoreByCore.to_string(),
            Self::Memory => engine::test::Kind::Memory.to_string(),
            Self::Cooling => engine::test::Kind::Cooling.to_string(),
            Self::Overnight => engine::sequence::Sequence::overnight().name().to_owned(),
            Self::QuickCheck | Self::Interrupted => {
                engine::sequence::Sequence::quick_check().name().to_owned()
            }
        };
        seed::history(machine, now_ms)
            .into_iter()
            .find(|run| run.title == title)
    }

    /// Whether `state` seeds it on `machine`.
    pub(crate) fn exists(self, state: State, machine: Machine) -> bool {
        let now_ms = u64::try_from(FIXED_TIME.as_millisecond()).unwrap_or_default();
        self.seeded(state, machine, now_ms).is_some()
    }
}

/// The demo asked for on the command line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Args {
    /// The machine.
    pub(crate) machine: Machine,
    /// The state.
    pub(crate) state: State,
    /// The view shown once the state is applied.
    pub(crate) view: View,
    /// The result page opened over it, if any.
    pub(crate) result: Option<PastRun>,
    /// The dialog opened over them, if any.
    pub(crate) dialog: Option<Dialog>,
}

impl Default for Args {
    /// What the prototype opens on: machine A, "2 · Idle, with a history", on the Test view.
    fn default() -> Self {
        Self {
            machine: Machine::Desktop,
            state: State::IDLE,
            view: View::Test,
            result: None,
            dialog: None,
        }
    }
}

/// The demo's command line.
const USAGE: &str = concat!(
    "cautes demo [--machine a|b|c|d|e] [--state <n>] [--view sensors|hardware|history] ",
    "[--result core-by-core|memory|cooling|overnight|quick-check|interrupted] ",
    "[--dialog derived-power|preferences|shortcuts|about|rename-sensor|share|delete-result|",
    "clear-history|report|close-running|quit-running] ",
    "[--capture <dir> [--never-ready] | --list-shots] [--store]"
);

/// What the demo does with the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Shows it, for a review by hand.
    Window,
    /// Captures the shots of the manifest into `dir` and exits (`--capture <dir>`).
    Capture(Capture),
    /// Prints the file names of the shots of the set, one a line, and exits (`--list-shots`).
    ListShots(ShotSet),
}

/// A capture asked for on the command line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Capture {
    /// Where the shots are saved.
    pub(crate) dir: PathBuf,
    /// Whether a last shot that is never ready is added (`--never-ready`): the capture's own
    /// check that such a shot fails the run, naming it.
    pub(crate) never_ready: bool,
    /// The shots it takes: the review's, or the store listing's (`--store`).
    pub(crate) set: ShotSet,
}

/// The demo the command line asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Request {
    /// The machine and the state it starts on.
    pub(crate) args: Args,
    /// What it does.
    pub(crate) mode: Mode,
}

/// Why the command line asks for no valid demo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ArgsError {
    /// The demo is in development builds only.
    ReleaseBuild,
    /// `--machine` without one of a to e.
    Machine(String),
    /// `--state` without a number from 1 to 19.
    State(String),
    /// `--view` without `sensors`, `hardware` or `history`.
    View(String),
    /// `--dialog` without one of its eleven names.
    Dialog(String),
    /// `--view` with a dialog that opens over another view.
    DialogView(Dialog, View),
    /// `--result` without one of its six names.
    Result(String),
    /// A dialog of a result page without `--result`.
    NoResult(Dialog),
    /// `--result` with a dialog that does not open over a result page.
    OverResult(Dialog),
    /// `--result` with a run the state's history does not hold on the machine.
    NotSeeded(PastRun, State, Machine),
    /// An alert of closing or quitting during a run over a state that shows no such run.
    NoLiveRun(Dialog, State),
    /// `--capture` without a directory.
    CaptureDir,
    /// `--never-ready` without `--capture`.
    NeverReadyAlone,
    /// `--capture` together with `--list-shots`.
    CaptureAndList,
    /// `--store` without `--capture` or `--list-shots`.
    StoreAlone,
    /// An argument the demo does not know.
    Unknown(String),
}

impl fmt::Display for ArgsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReleaseBuild => {
                formatter.write_str("demo is only available in development builds")
            }
            Self::Machine(value) => {
                write!(formatter, "--machine takes a, b, c, d or e, not {value:?}")
            }
            Self::State(value) => write!(formatter, "--state takes 1 to 19, not {value:?}"),
            Self::View(value) => {
                write!(
                    formatter,
                    "--view takes sensors, hardware or history, not {value:?}"
                )
            }
            Self::Dialog(value) => write!(
                formatter,
                concat!(
                    "--dialog takes derived-power, preferences, shortcuts, about, ",
                    "rename-sensor, share, delete-result, clear-history, report, close-running ",
                    "or quit-running, not {value:?}"
                ),
                value = value
            ),
            Self::Result(value) => write!(
                formatter,
                concat!(
                    "--result takes core-by-core, memory, cooling, overnight, quick-check or ",
                    "interrupted, not {value:?}"
                ),
                value = value
            ),
            Self::NoResult(dialog) => {
                write!(formatter, "--dialog {} needs --result", dialog.id())
            }
            Self::OverResult(dialog) => write!(
                formatter,
                "--dialog {} does not open over a result page",
                dialog.id()
            ),
            Self::NotSeeded(run, state, machine) => write!(
                formatter,
                "the history of “{}” on {} holds no run {}",
                state.title(),
                machine.title(),
                run.id()
            ),
            Self::NoLiveRun(dialog, state) => write!(
                formatter,
                "--dialog {} needs a run that can be stopped (--state 6, 7 or 8), not “{}”",
                dialog.id(),
                state.title()
            ),
            Self::DialogView(dialog, view) => write!(
                formatter,
                "--dialog {} opens over the {} view, not the {} view",
                dialog.id(),
                dialog.view().unwrap_or_default().id(),
                view.id()
            ),
            Self::CaptureDir => formatter.write_str("--capture takes a directory"),
            Self::NeverReadyAlone => formatter.write_str("--never-ready needs --capture"),
            Self::CaptureAndList => {
                formatter.write_str("--capture and --list-shots exclude each other")
            }
            Self::StoreAlone => formatter.write_str("--store needs --capture or --list-shots"),
            Self::Unknown(value) => {
                write!(formatter, "unknown argument {value:?}; usage: {USAGE}")
            }
        }
    }
}

/// The demo in the command line `args` (program name first), when `demo` is its first argument;
/// a release build refuses it.
pub(crate) fn arguments(args: &[String], devel: bool) -> Option<Result<Request, ArgsError>> {
    let (first, rest) = args.get(1..)?.split_first()?;
    if first != ARGUMENT {
        return None;
    }
    if !devel {
        return Some(Err(ArgsError::ReleaseBuild));
    }
    Some(parse(rest))
}

fn parse(args: &[String]) -> Result<Request, ArgsError> {
    let mut parsed = Args::default();
    let mut view = None;
    let mut capture: Option<PathBuf> = None;
    let mut never_ready = false;
    let mut list_shots = false;
    let mut set = ShotSet::Review;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--never-ready" => {
                never_ready = true;
                continue;
            }
            "--list-shots" => {
                list_shots = true;
                continue;
            }
            "--store" => {
                set = ShotSet::Store;
                continue;
            }
            _ => {}
        }
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) => (name, Some(value.to_owned())),
            None => (arg.as_str(), None),
        };
        let value = || {
            inline
                .clone()
                .or_else(|| args.clone().next().cloned())
                .unwrap_or_default()
        };
        match name {
            "--machine" => {
                let value = value();
                parsed.machine = Machine::from_letter(&value)
                    .ok_or_else(|| ArgsError::Machine(value.clone()))?;
            }
            "--state" => {
                let value = value();
                parsed.state = value
                    .parse()
                    .ok()
                    .and_then(State::new)
                    .ok_or_else(|| ArgsError::State(value.clone()))?;
            }
            "--view" => {
                let value = value();
                view = Some(
                    View::from_id(&value)
                        .filter(|view| *view != View::Test)
                        .ok_or_else(|| ArgsError::View(value.clone()))?,
                );
            }
            "--dialog" => {
                let value = value();
                parsed.dialog =
                    Some(Dialog::from_id(&value).ok_or_else(|| ArgsError::Dialog(value.clone()))?);
            }
            "--result" => {
                let value = value();
                parsed.result =
                    Some(PastRun::from_id(&value).ok_or_else(|| ArgsError::Result(value.clone()))?);
            }
            "--capture" => {
                let value = value();
                if value.is_empty() || value.starts_with('-') {
                    return Err(ArgsError::CaptureDir);
                }
                capture = Some(PathBuf::from(value));
            }
            _ => return Err(ArgsError::Unknown(arg.clone())),
        }
        if inline.is_none() {
            args.next();
        }
    }
    parsed.view = page_view(parsed, view)?;
    let mode = match (capture, list_shots) {
        (Some(_), true) => return Err(ArgsError::CaptureAndList),
        (Some(dir), false) => Mode::Capture(Capture {
            dir,
            never_ready,
            set,
        }),
        (None, _) if never_ready => return Err(ArgsError::NeverReadyAlone),
        (None, true) => Mode::ListShots(set),
        (None, false) if set == ShotSet::Store => return Err(ArgsError::StoreAlone),
        (None, false) => Mode::Window,
    };
    Ok(Request { args: parsed, mode })
}

/// The view the pages of `args` show, `view` being `--view`'s: a dialog opens over its own view,
/// which `--view` has to be when given, and a result page over its run's; a result page's dialogs
/// need its page, no other dialog opens over one, and the page is of a run the state's history
/// holds on the machine.
fn page_view(args: Args, view: Option<View>) -> Result<View, ArgsError> {
    let needed = args.dialog.and_then(Dialog::view);
    if let (Some(dialog), Some(needed), Some(view)) = (args.dialog, needed, view)
        && needed != view
    {
        return Err(ArgsError::DialogView(dialog, view));
    }
    match (args.dialog, args.result) {
        (Some(dialog), None) if dialog.needs_result() => return Err(ArgsError::NoResult(dialog)),
        (Some(dialog), Some(_)) if !dialog.needs_result() => {
            return Err(ArgsError::OverResult(dialog));
        }
        _ => {}
    }
    if let Some(dialog) = args.dialog
        && dialog.milestone() == Milestone::M7
        && !args.state.shows_stoppable_run()
    {
        return Err(ArgsError::NoLiveRun(dialog, args.state));
    }
    if let Some(run) = args.result {
        let machine = args.state.machine(args.machine);
        if !run.exists(args.state, machine) {
            return Err(ArgsError::NotSeeded(run, args.state, machine));
        }
    }
    Ok(view
        .or(needed)
        .or(args.result.map(PastRun::view))
        .unwrap_or_default())
}

/// Why the demo cannot start.
#[derive(Debug)]
pub(crate) enum PrepareError {
    /// The settings would be written to the user's real backend.
    NotMemoryBackend,
    /// The fixed local zone is not in the time zone database.
    Zone(jiff::Error),
    /// The recordings are not installed (a stable build carries none).
    Recordings(PathBuf),
    /// A directory could not be made.
    Io(PathBuf, io::Error),
    /// Something read the time before the demo could set it.
    TimeAlreadyRead,
    /// The machine's recording does not load.
    Recording(String),
}

impl fmt::Display for PrepareError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotMemoryBackend => formatter.write_str(
                "GSETTINGS_BACKEND must be \"memory\", so the user's settings are never changed",
            ),
            Self::Zone(error) => write!(formatter, "the time zone {LOCAL_ZONE}: {error}"),
            Self::Recordings(dir) => write!(
                formatter,
                "the recordings of the demo machines are not in {}",
                dir.display()
            ),
            Self::Io(path, error) => write!(formatter, "{}: {error}", path.display()),
            Self::TimeAlreadyRead => {
                formatter.write_str("the time was read before the demo could set it")
            }
            Self::Recording(error) => write!(formatter, "the recording {error}"),
        }
    }
}

/// What [`prepare`] made, kept for as long as the application runs: its directories go with it.
#[derive(Debug)]
pub(crate) struct Session {
    root: TempDir,
    recordings: PathBuf,
    args: Args,
    switches: Arc<Switches>,
}

impl Session {
    /// The application's directories, all below the session's temporary root.
    pub(crate) fn paths(&self) -> Paths {
        let root = self.root.path();
        Paths::under(
            &root.join("config"),
            &root.join("data"),
            Some(root.join("runtime")),
            engine::process::libexec_dir(Path::new(config::LIBEXECDIR)),
            Profile::Development,
        )
    }

    /// The demo asked for.
    pub(crate) const fn args(&self) -> Args {
        self.args
    }

    /// The conditions the review controls set.
    pub(crate) fn switches(&self) -> Arc<Switches> {
        Arc::clone(&self.switches)
    }

    /// The directory of `machine`'s recording.
    pub(crate) fn recording(&self, machine: Machine) -> PathBuf {
        self.recordings.join(machine.recording())
    }
}

/// Whether `backend`, the value of `GSETTINGS_BACKEND`, keeps the settings in memory.
fn is_memory_backend(backend: Option<&OsStr>) -> bool {
    backend == Some(OsStr::new("memory"))
}

/// Where the recordings of the five machines are: `CAUTES_DEMO_DIR`, else beside the sources under
/// `meson devenv`, else where Meson installs them for the Devel profile.
pub(crate) fn recordings_dir() -> PathBuf {
    if let Some(dir) = env::var_os("CAUTES_DEMO_DIR").filter(|dir| !dir.is_empty()) {
        return PathBuf::from(dir);
    }
    if env::var_os("MESON_DEVENV").is_some() {
        return Path::new(env!("CARGO_MANIFEST_DIR")).join("machine/tests/testdata");
    }
    Path::new(config::PKGDATADIR).join("demo")
}

/// Prepares the demo of `args`, `backend` being the value of `GSETTINGS_BACKEND`: the fixed time
/// and zone, the temporary root of the application's files. Call it before the application starts.
///
/// # Errors
///
/// [`PrepareError`]: [`PrepareError::NotMemoryBackend`] before anything is changed, or the step
/// that failed.
pub(crate) fn prepare(args: Args, backend: Option<&OsStr>) -> Result<Session, PrepareError> {
    prepare_in(args, backend, &recordings_dir(), time::set)
}

fn prepare_in(
    args: Args,
    backend: Option<&OsStr>,
    recordings: &Path,
    set_time: impl FnOnce(TimeSources) -> Result<(), TimeSources>,
) -> Result<Session, PrepareError> {
    if !is_memory_backend(backend) {
        return Err(PrepareError::NotMemoryBackend);
    }
    if !Machine::ALL
        .iter()
        .all(|machine| recordings.join(machine.recording()).is_dir())
    {
        return Err(PrepareError::Recordings(recordings.to_path_buf()));
    }
    let zone = TimeZone::get(LOCAL_ZONE).map_err(PrepareError::Zone)?;
    let _ = ZONE.set(zone);
    let root = tempfile::Builder::new()
        .prefix("cautes-demo-")
        .tempdir()
        .map_err(|error| PrepareError::Io(env::temp_dir(), error))?;
    for dir in ["config", "data", "runtime"] {
        let path = root.path().join(dir);
        fs::create_dir(&path).map_err(|error| PrepareError::Io(path, error))?;
    }
    set_time(TimeSources {
        now: Box::new(|| FIXED_TIME),
        local_zone,
    })
    .map_err(|_| PrepareError::TimeAlreadyRead)?;
    Ok(Session {
        root,
        recordings: recordings.to_path_buf(),
        args,
        switches: Arc::default(),
    })
}

/// The fixed local zone, which [`prepare`] loads before it installs this function.
fn local_zone() -> TimeZone {
    ZONE.get().cloned().unwrap_or_else(|| {
        tracing::error!("Demo: the local zone was read before it was loaded");
        TimeZone::UTC
    })
}

/// Loads the recording in `dir` as a root to read. It blocks on file I/O.
///
/// # Errors
///
/// When the recording does not load.
pub(crate) fn load(dir: &Path) -> Result<Root, String> {
    Recording::load(dir)
        .map(Recording::into_root)
        .map_err(|error| format!("{}: {error}", dir.display()))
}

/// The four conditions of "Before the Start" (ui.md 848 to 854), read by the demo machine and its
/// conditions; set from the main loop, read from any thread.
#[derive(Debug, Default)]
pub(crate) struct Switches {
    power_saver: AtomicBool,
    on_battery: AtomicBool,
    busy: AtomicBool,
    little_memory: AtomicBool,
}

/// One of the switches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Switch {
    /// "Power Saver Mode".
    PowerSaver,
    /// "On Battery", laptops B and C only.
    OnBattery,
    /// "Other Programs Load the Processor".
    Busy,
    /// "Little Free Memory".
    LittleMemory,
}

impl Switch {
    /// The four, in the menu's order.
    pub(crate) const ALL: [Self; 4] = [
        Self::PowerSaver,
        Self::OnBattery,
        Self::Busy,
        Self::LittleMemory,
    ];

    /// Its item in the menu.
    pub(crate) const fn title(self) -> &'static str {
        match self {
            Self::PowerSaver => "Power Saver Mode",
            Self::OnBattery => "On Battery (Laptops B and C Only)",
            Self::Busy => "Other Programs Load the Processor",
            Self::LittleMemory => "Little Free Memory",
        }
    }
}

impl Switches {
    fn flag(&self, switch: Switch) -> &AtomicBool {
        match switch {
            Switch::PowerSaver => &self.power_saver,
            Switch::OnBattery => &self.on_battery,
            Switch::Busy => &self.busy,
            Switch::LittleMemory => &self.little_memory,
        }
    }

    /// Whether `switch` is on.
    pub(crate) fn get(&self, switch: Switch) -> bool {
        self.flag(switch).load(Ordering::Acquire)
    }

    /// Turns `switch` on or off.
    pub(crate) fn set(&self, switch: Switch, on: bool) {
        self.flag(switch).store(on, Ordering::Release);
    }
}

/// A variant of a state's run that the capture asks for through the action `demo-case`, which
/// the menu does not offer: the state as ui.md describes it, or with more scripted into its run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Case {
    /// The state as it is.
    #[default]
    Plain,
    /// State 8, "Running, errors found", as a Memory run with wrong words of one pattern test
    /// and round: the memory error's row and its bit histogram.
    MemoryErrors,
    /// A with derived power set up, on the VRM current and the second "CPU Core Voltage": its
    /// Sensors view, dialogs and runs.
    DerivedPower,
    /// A with "CPU Fan" hidden and "Show Hidden Sensors" on.
    HiddenFan,
    /// The state, then an installed engine that fails to launch: the alert "Could Not Start the
    /// Test" with its response "Save Support Report…" (ui.md, "Support report").
    StartFailed,
    /// State 10, "Passed", on A as a Core by Core run under the load pattern "Load and Idle": the
    /// pattern among its parameters and the pauses of its cores.
    LoadAndIdle,
}

impl Case {
    /// Every case.
    pub(crate) const ALL: [Self; 6] = [
        Self::Plain,
        Self::MemoryErrors,
        Self::DerivedPower,
        Self::HiddenFan,
        Self::StartFailed,
        Self::LoadAndIdle,
    ];

    /// Its value in the action's target and the shot's scenario.
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::Plain => "",
            Self::MemoryErrors => "memory-error",
            Self::DerivedPower => "derived",
            Self::HiddenFan => "hidden",
            Self::StartFailed => "start-failed",
            Self::LoadAndIdle => "load-and-idle",
        }
    }

    /// Whether it changes the sensor settings: the demo sets them when the case is applied and
    /// sets them back when another case is.
    pub(crate) const fn edits_sensors(self) -> bool {
        matches!(self, Self::DerivedPower | Self::HiddenFan)
    }

    /// The case of `id`.
    pub(crate) fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|case| case.id() == id)
    }
}

#[cfg(test)]
mod check;
#[cfg(test)]
mod tests;
