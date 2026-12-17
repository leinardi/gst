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

//! What the tray icon shows (ui.md, "Tray icon and menu"), built from the run, the finished run
//! the Test view still shows and the sensor reading. Pure: `crate::application` gathers the input
//! and [`crate::tray`] turns the model into the menu.

use std::time::Duration;

use engine::{
    plan, safety,
    sequence::Sequence,
    state::Verdict,
    test::{Kind, Test},
};
use machine::sensors::{ChannelKind, SensorId, Sensors};

use crate::{
    sensor_feed::SensorFeed,
    sensor_names::Named,
    sensor_settings::SensorSettings,
    words::{format::TemperatureUnit, tray as words},
};

/// The icon's shape (ui.md 518 to 533, rule 52): a mark inside the chip per state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TrayIcon {
    /// No run is shown.
    #[default]
    Idle,
    /// A run is live and has no error.
    Running,
    /// A run is live and has an error, or the finished run shown failed.
    Error,
    /// The finished run shown passed.
    Finished,
    /// The finished run shown was stopped.
    Stopped,
    /// The finished run shown was aborted.
    Aborted,
    /// The finished run shown was interrupted.
    Interrupted,
}

impl TrayIcon {
    /// The state's part of the icon's name: `<app id>-tray-<state>-symbolic`.
    pub(crate) const fn state(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Running => "running",
            Self::Error => "error",
            Self::Finished => "finished",
            Self::Stopped => "stopped",
            Self::Aborted => "aborted",
            Self::Interrupted => "interrupted",
        }
    }

    /// The icon of a finished run's `verdict`: each its own, only a failure the cross.
    const fn of(verdict: &Verdict) -> Self {
        match verdict {
            Verdict::Passed => Self::Finished,
            Verdict::Failed => Self::Error,
            Verdict::Stopped => Self::Stopped,
            Verdict::Aborted(_) => Self::Aborted,
            Verdict::Interrupted(_) => Self::Interrupted,
        }
    }
}

/// The third section of the menu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum RunControl {
    /// "Stop Test": a run is preparing or running.
    Stop,
    /// "Stopping…", disabled (rule 53).
    Stopping,
    /// The submenu "Start".
    #[default]
    Start,
}

/// A start of the submenu "Start", from the built-in definitions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StartChoice {
    /// The Quick Check.
    QuickCheck,
    /// All Cores with its default options: 1 hour.
    AllCores,
    /// Core by Core with its default options: 1 round.
    CoreByCore,
    /// Memory with its default options: 4 rounds.
    Memory,
    /// Overnight.
    Overnight,
    /// Undervolt Check.
    UndervoltCheck,
}

/// What a [`StartChoice`] starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Start {
    /// A built-in sequence.
    Sequence(Sequence),
    /// A test with its default options.
    Test(Test),
}

impl StartChoice {
    /// The submenu's items, in its order.
    pub(crate) const ALL: [Self; 6] = [
        Self::QuickCheck,
        Self::AllCores,
        Self::CoreByCore,
        Self::Memory,
        Self::Overnight,
        Self::UndervoltCheck,
    ];

    /// What it starts.
    pub(crate) fn start(self) -> Start {
        match self {
            Self::QuickCheck => Start::Sequence(Sequence::quick_check()),
            Self::Overnight => Start::Sequence(Sequence::overnight()),
            Self::UndervoltCheck => Start::Sequence(Sequence::undervolt_check()),
            Self::AllCores => Start::Test(Test::default_for(Kind::AllCores)),
            Self::CoreByCore => Start::Test(Test::default_for(Kind::CoreByCore)),
            Self::Memory => Start::Test(Test::default_for(Kind::Memory)),
        }
    }

    /// Its label: "Quick Check", "All Cores, 1 hour".
    pub(crate) fn label(self) -> String {
        match self.start() {
            Start::Sequence(sequence) => words::sequence(&sequence),
            Start::Test(test) => words::test(test.kind(), &test),
        }
    }
}

/// What the tray menu shows, published by the main thread.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TrayModel {
    /// Whether the window is shown, for "Hide Cautes" or "Show Cautes".
    pub(crate) window_shown: bool,
    /// The status line.
    pub(crate) status: String,
    /// The temperature line; none without a processor temperature.
    pub(crate) temperature: Option<String>,
    /// Stop, "Stopping…" or Start.
    pub(crate) control: RunControl,
    /// The icon.
    pub(crate) icon: TrayIcon,
}

/// The run as the tray tells it.
#[derive(Clone, Copy, Debug)]
pub(crate) enum RunShown<'run> {
    /// No run is live and the Test view shows no finished one.
    None,
    /// A run is preparing, running or stopping.
    Live {
        /// Its title.
        title: &'run str,
        /// The time into it.
        elapsed: Duration,
        /// Its whole length, when known.
        total: Option<Duration>,
        /// The errors found so far.
        errors: u64,
        /// Whether it is stopping.
        stopping: bool,
    },
    /// The finished run the Test view still shows.
    Finished {
        /// Its title.
        title: &'run str,
        /// Its verdict.
        verdict: &'run Verdict,
    },
}

/// The processor's package temperature now, with its sensor's name.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Hottest {
    /// The package sensor's name, the user's renaming included.
    pub(crate) name: String,
    /// Its value.
    pub(crate) celsius: f64,
}

/// The model of the window `window_shown` or not, `run` and the package temperature `hottest`
/// in `unit`.
pub(crate) fn model(
    window_shown: bool,
    run: RunShown<'_>,
    hottest: Option<&Hottest>,
    unit: TemperatureUnit,
) -> TrayModel {
    let (status, control, icon) = match run {
        RunShown::None => (words::no_test(), RunControl::Start, TrayIcon::Idle),
        RunShown::Live {
            title,
            elapsed,
            total,
            errors,
            stopping,
        } => (
            words::live(title, elapsed, total, errors),
            if stopping {
                RunControl::Stopping
            } else {
                RunControl::Stop
            },
            if errors > 0 {
                TrayIcon::Error
            } else {
                TrayIcon::Running
            },
        ),
        RunShown::Finished { title, verdict } => (
            words::last_run(verdict, title),
            RunControl::Start,
            TrayIcon::of(verdict),
        ),
    };
    TrayModel {
        window_shown,
        status,
        temperature: hottest.map(|hottest| words::hottest(&hottest.name, hottest.celsius, unit)),
        control,
        icon,
    }
}

/// The hottest of the processor's package sensors in `sensors`, chosen as the safety stop reads
/// the package temperature (`engine::safety::package_temperature`): the first package label with a
/// value, else the hottest of the processor's temperatures. Named as `settings` rename it; none
/// without a processor temperature.
pub(crate) fn hottest(sensors: &Sensors, settings: &SensorSettings) -> Option<Hottest> {
    let processor = plan::processor_temperatures(sensors);
    let by_id = sensors.by_id();
    let hottest_labelled = |label: Option<&str>| {
        processor
            .iter()
            .filter_map(|id| by_id.get_key_value(id))
            .flat_map(|(id, channels)| channels.iter().map(move |channel| (*id, *channel)))
            .filter(|(_, channel)| channel.kind == ChannelKind::Temperature)
            .filter(|(_, channel)| {
                label.is_none_or(|label| {
                    channel
                        .label
                        .value()
                        .is_some_and(|name| name.starts_with(label))
                })
            })
            .filter_map(|(id, channel)| channel.value.value().map(|value| (id, *value)))
            // The first of equal values, as the sensors are listed.
            .fold(
                None,
                |best: Option<(&SensorId, i64)>, (id, value)| match best {
                    Some((_, hottest)) if hottest >= value => best,
                    Some(_) | None => Some((id, value)),
                },
            )
    };
    safety::PACKAGE_LABELS
        .iter()
        .find_map(|label| hottest_labelled(Some(label)))
        .or_else(|| hottest_labelled(None))
        .map(|(id, millidegrees)| Hottest {
            name: Named::of(sensors, id).named(settings).name,
            #[expect(
                clippy::cast_precision_loss,
                reason = "millidegrees are far below 2^52, where f64 stops being exact"
            )]
            celsius: millidegrees as f64 / 1000.0,
        })
}

/// The package temperature of `feed`'s latest sample; none before the first, or without a
/// processor temperature.
pub(crate) fn hottest_in(feed: &SensorFeed, settings: &SensorSettings) -> Option<Hottest> {
    hottest(feed.latest()?.sensors.value()?, settings)
}

/// The model last published to the tray, so that an unchanged one is not sent again: the model is
/// built on every sample and every change of the run, and most change nothing it shows.
#[derive(Debug, Default)]
pub(crate) struct Published(Option<TrayModel>);

impl Published {
    /// Whether `model` differs from the last one published; it is the last one from now on.
    pub(crate) fn publish(&mut self, model: &TrayModel) -> bool {
        if self.0.as_ref() == Some(model) {
            return false;
        }
        self.0 = Some(model.clone());
        true
    }

    /// Forgets the last model: the next one is published whatever it is (a new tray).
    pub(crate) fn forget(&mut self) {
        self.0 = None;
    }
}

#[cfg(test)]
mod tests;
