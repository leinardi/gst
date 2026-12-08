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

//! The words of a run (ui.md, "The run and its result"): the run header, the verdict, the steps
//! strip, the CPU map, the cards, the graph, the errors, the events, the result-only sections, the
//! cooling result and the safety stops, with the banner of the other views and the alert "Stop the
//! Test?". Each function names the ui.md lines it says; the tests hold each string to its line.
//!
//! The glyphs and tones here are what a mark means, not how it is drawn: the widgets map them to
//! their shapes and style classes.

pub(crate) mod cards;
pub(crate) mod cooling;
pub(crate) mod errors;
pub(crate) mod events;
pub(crate) mod graph;
pub(crate) mod header;
pub(crate) mod map;
pub(crate) mod result;
pub(crate) mod steps;
pub(crate) mod verdict;

use std::time::Duration;

use crate::{i18n::gettext_f, words::format};

/// The shape of a state mark: the pill, the verdict badge, a step, an event (ui.md 612 to 622).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Glyph {
    /// Waiting, or a clock while preparing.
    Clock,
    /// A ring: waiting.
    Ring,
    /// A filled triangle: running, started.
    Triangle,
    /// A check: passed, finished.
    Check,
    /// A cross: failed, an error.
    Cross,
    /// A dash: skipped.
    Dash,
    /// A filled square: stopped, stopping.
    Square,
    /// An exclamation mark: aborted, a safety stop.
    Exclamation,
    /// A broken line: interrupted.
    BrokenLine,
    /// An information mark.
    Information,
    /// Three shortening lines: throttling.
    Throttle,
}

/// The colour a mark takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tone {
    /// No colour of its own.
    Neutral,
    /// The accent colour.
    Accent,
    /// The success colour.
    Success,
    /// The warning colour.
    Warning,
    /// The error colour.
    Error,
}

/// A time into the run as the event log and the graph write it: "H:MM:SS", "0:41:12".
pub(crate) fn clock_time(at: Duration) -> String {
    let secs = at.as_secs();
    format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

/// A clock in GHz with two decimals and no unit, as a cell or a mean shows it: "4.31".
pub(crate) fn ghz(khz: u64) -> String {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a clock is shown to 10 MHz, far coarser than the precision lost"
    )]
    let ghz = khz as f64 / 1_000_000.0;
    format::decimal(ghz, 2)
}

/// A temperature in millidegrees Celsius, in the unit with one decimal: "90.3 °C".
pub(crate) fn temperature(millidegrees: i64, unit: format::TemperatureUnit) -> String {
    format::temperature(celsius(millidegrees), unit)
}

/// A temperature in millidegrees Celsius, in the unit in whole degrees: "100 °C".
pub(crate) fn temperature_whole(millidegrees: i64, unit: format::TemperatureUnit) -> String {
    format::temperature_whole(celsius(millidegrees), unit)
}

/// The short form of a temperature: a rounded number and "°", "63°" (ui.md 1601 to 1602).
pub(crate) fn temperature_short(millidegrees: i64, unit: format::TemperatureUnit) -> String {
    gettext_f(
        // Translators: a temperature in its short form, as in "63°".
        "{value}°",
        &[(
            "value",
            &format::decimal(unit.convert(celsius(millidegrees)), 0),
        )],
    )
}

/// Millidegrees in degrees Celsius.
fn celsius(millidegrees: i64) -> f64 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a temperature is shown to a tenth of a degree, far coarser than the loss"
    )]
    let degrees = millidegrees as f64 / 1000.0;
    degrees
}
