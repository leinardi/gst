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

//! The events section (ui.md 2132 to 2168): each line's text, glyph and colour, and its buttons.

use engine::{
    state::{LogKind, Verdict},
    supervisor::{SafetyStop, StopReason},
};

use super::{
    Glyph, Tone,
    verdict::{self, safety_reason_lower},
};
use crate::{
    i18n::{gettext_f, ngettext_f},
    words::{format, test_view::verdict_word},
};

/// The section's heading.
pub(crate) fn heading() -> String {
    gettextrs::gettext("Events")
}

/// How many lines the section shows before "Show All {n} Events".
pub(crate) const NEWEST: usize = 8;

/// The button that shows every line kept: "Show All 23 Events".
pub(crate) fn show_all(count: usize) -> String {
    let count = count as u64;
    ngettext_f(
        "Show All {n} Event",
        "Show All {n} Events",
        count,
        &[("n", &format::integer(count))],
    )
}

/// The button that goes back to the newest lines.
pub(crate) fn show_fewer() -> String {
    gettextrs::gettext("Show Fewer")
}

/// What a line needs beside its kind.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Context<'run> {
    /// The run's title.
    pub(crate) title: &'run str,
    /// The title of each step's test, in order.
    pub(crate) steps: &'run [String],
    /// The rounds of the step the line belongs to, when it runs a number of them: "in round {r}"
    /// and "of {R}" appear only with more than one.
    pub(crate) rounds: Option<u64>,
    /// The short text of an error line, from [`super::errors`].
    pub(crate) error: &'run str,
}

/// A line's text (ui.md 2140 to 2155; the battery note and the first error's stop settled in
/// M4b).
pub(crate) fn text(kind: &LogKind, context: &Context<'_>) -> String {
    let several = context.rounds.filter(|rounds| *rounds > 1);
    match kind {
        LogKind::Started => gettext_f("Started {title}", &[("title", context.title)]),
        LogKind::TurnEnded {
            core,
            round,
            failed,
        } => {
            let core = core.core.to_string();
            let round = (round + 1).to_string();
            match (several.is_some(), failed) {
                (false, false) => {
                    gettext_f("Core {n} finished its turn: no errors", &[("n", &core)])
                }
                (false, true) => {
                    gettext_f("Core {n} finished its turn: error found", &[("n", &core)])
                }
                (true, false) => gettext_f(
                    "Core {n} finished its turn in round {r}: no errors",
                    &[("n", &core), ("r", &round)],
                ),
                (true, true) => gettext_f(
                    "Core {n} finished its turn in round {r}: error found",
                    &[("n", &core), ("r", &round)],
                ),
            }
        }
        LogKind::MemoryRound { first, last } if first == last => match several {
            Some(rounds) => gettext_f(
                "Memory round {r} of {rounds} finished",
                &[("r", &first.to_string()), ("rounds", &rounds.to_string())],
            ),
            None => gettext_f("Memory round {r} finished", &[("r", &first.to_string())]),
        },
        LogKind::MemoryRound { first, last } => gettext_f(
            "Memory rounds {a} to {b} finished",
            &[("a", &first.to_string()), ("b", &last.to_string())],
        ),
        LogKind::MemoryTaken {
            bytes,
            locked_bytes,
        } => gettext_f(
            // Translators: as in "Took 30.0 GiB of memory; 0.2 GiB of it could be locked in place".
            "Took {size} of memory; {locked} of it could be locked in place",
            &[
                ("size", &format::size(*bytes)),
                ("locked", &format::size(*locked_bytes)),
            ],
        ),
        LogKind::StepFinished { step } => gettext_f(
            "Step {i} finished: {title}",
            &[
                ("i", &(step + 1).to_string()),
                ("title", step_title(context, *step)),
            ],
        ),
        LogKind::StepSkipped { step } => gettext_f(
            "Step {i} skipped: {title} is not available on this machine",
            &[
                ("i", &(step + 1).to_string()),
                ("title", step_title(context, *step)),
            ],
        ),
        LogKind::Error(_) => context.error.to_owned(),
        LogKind::Throttled { duration } => super::graph::throttled(*duration),
        LogKind::Stop(reason) => stop(*reason),
        LogKind::SwitchedToBattery => {
            gettextrs::gettext("Switched to battery; the safety stop is off, so the test goes on")
        }
        LogKind::Ended(verdict) => gettext_f(
            // Translators: {verdict} is "passed", "failed", "stopped", "aborted" or "interrupted".
            "Ended: {verdict}",
            &[("verdict", &verdict_word(verdict))],
        ),
    }
}

/// A step's title, or nothing for a step the run does not have.
fn step_title<'run>(context: &Context<'run>, step: usize) -> &'run str {
    context.steps.get(step).map_or("", String::as_str)
}

/// The line of a stop: "Stop requested by you", "Safety stop: temperature limit".
pub(crate) fn stop(reason: StopReason) -> String {
    match reason {
        StopReason::User => gettextrs::gettext("Stop requested by you"),
        StopReason::WindowClosed => gettextrs::gettext("Stopped: the window was closed"),
        StopReason::Quit => gettextrs::gettext("Stopped: GST was quit"),
        StopReason::Safety(stop) => safety(stop),
        StopReason::FirstError => gettextrs::gettext("Stopped at the first error"),
    }
}

/// "Safety stop: {reason in lower case}".
fn safety(stop: SafetyStop) -> String {
    gettext_f(
        "Safety stop: {reason}",
        &[("reason", &safety_reason_lower(stop))],
    )
}

/// A line's glyph and colour.
pub(crate) fn look(kind: &LogKind) -> (Glyph, Tone) {
    match kind {
        LogKind::Started => (Glyph::Triangle, Tone::Neutral),
        LogKind::TurnEnded { failed: false, .. } | LogKind::MemoryRound { .. } => {
            (Glyph::Check, Tone::Success)
        }
        LogKind::TurnEnded { failed: true, .. } | LogKind::Error(_) => (Glyph::Cross, Tone::Error),
        LogKind::MemoryTaken { .. } => (Glyph::Information, Tone::Neutral),
        LogKind::StepFinished { .. } => (Glyph::Check, Tone::Neutral),
        LogKind::StepSkipped { .. } => (Glyph::Dash, Tone::Neutral),
        LogKind::Throttled { .. } => (Glyph::Throttle, Tone::Warning),
        LogKind::Stop(StopReason::Safety(_)) => (Glyph::Exclamation, Tone::Warning),
        LogKind::Stop(
            StopReason::User | StopReason::WindowClosed | StopReason::Quit | StopReason::FirstError,
        ) => (Glyph::Square, Tone::Warning),
        LogKind::SwitchedToBattery => (Glyph::Information, Tone::Warning),
        LogKind::Ended(verdict) => {
            let (glyph, _) = verdict::look(verdict);
            let tone = match verdict {
                Verdict::Passed => Tone::Success,
                Verdict::Failed => Tone::Error,
                Verdict::Stopped | Verdict::Aborted(_) | Verdict::Interrupted(_) => Tone::Warning,
            };
            (glyph, tone)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use engine::{
        safety::{Limit, LimitSource},
        state::{AbortReason, ErrorEntry, Interruption, Place},
        supervisor::{ErrorDetail, ErrorKind, RunError, Unit},
        test::CoreRef,
    };

    use super::*;

    fn context(rounds: Option<u64>) -> Context<'static> {
        static STEPS: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| {
            vec![
                "All Cores".to_owned(),
                "Core by Core".to_owned(),
                "Processor Diagnostic".to_owned(),
            ]
        });
        Context {
            title: "Undervolt Check",
            steps: &STEPS,
            rounds,
            error: "CPU 19 (core 3): wrong result",
        }
    }

    #[test]
    fn every_line() {
        // ui.md 2140 to 2167.
        let one = context(Some(1));
        let core = CoreRef {
            package: 0,
            core: 8,
        };
        let turn = |round, failed| LogKind::TurnEnded {
            core,
            round,
            failed,
        };
        assert_eq!(text(&LogKind::Started, &one), "Started Undervolt Check");
        assert_eq!(
            text(&turn(0, false), &one),
            "Core 8 finished its turn: no errors"
        );
        assert_eq!(
            text(&turn(0, true), &one),
            "Core 8 finished its turn: error found"
        );
        let two = context(Some(2));
        assert_eq!(
            text(&turn(1, false), &two),
            "Core 8 finished its turn in round 2: no errors"
        );
        assert_eq!(
            text(&turn(1, true), &two),
            "Core 8 finished its turn in round 2: error found"
        );
        let gib = 1024 * 1024 * 1024;
        assert_eq!(
            text(
                &LogKind::MemoryTaken {
                    bytes: 30 * gib,
                    locked_bytes: gib / 5
                },
                &one
            ),
            "Took 30.0 GiB of memory; 0.2 GiB of it could be locked in place"
        );
        let round = |first, last| LogKind::MemoryRound { first, last };
        assert_eq!(
            text(&round(1, 1), &context(Some(4))),
            "Memory round 1 of 4 finished"
        );
        assert_eq!(text(&round(1, 1), &one), "Memory round 1 finished");
        assert_eq!(
            text(&round(3, 3), &context(None)),
            "Memory round 3 finished"
        );
        assert_eq!(text(&round(2, 5), &one), "Memory rounds 2 to 5 finished");
        assert_eq!(
            text(&LogKind::StepFinished { step: 1 }, &one),
            "Step 2 finished: Core by Core"
        );
        assert_eq!(
            text(&LogKind::StepSkipped { step: 2 }, &one),
            "Step 3 skipped: Processor Diagnostic is not available on this machine"
        );
        assert_eq!(
            text(
                &LogKind::Throttled {
                    duration: Duration::from_secs(14)
                },
                &one
            ),
            "The processor throttled for 14 s"
        );
    }

    #[test]
    fn stops_and_ends() {
        // ui.md 2151 to 2155; the battery note and the first error's stop settled in M4b.
        let one = context(Some(1));
        let stops = [
            (StopReason::User, "Stop requested by you"),
            (StopReason::WindowClosed, "Stopped: the window was closed"),
            (StopReason::Quit, "Stopped: GST was quit"),
            (StopReason::FirstError, "Stopped at the first error"),
            (
                StopReason::Safety(SafetyStop::Temperature {
                    reached: 90_100,
                    limit: Limit {
                        millidegrees: 90_000,
                        source: LimitSource::User,
                    },
                }),
                "Safety stop: temperature limit",
            ),
            (
                StopReason::Safety(SafetyStop::Battery),
                "Safety stop: switched to battery",
            ),
            (
                StopReason::Safety(SafetyStop::ShortOfMemory),
                "Safety stop: short of memory",
            ),
        ];
        for (reason, line) in stops {
            assert_eq!(text(&LogKind::Stop(reason), &one), line);
        }
        assert_eq!(
            text(&LogKind::SwitchedToBattery, &one),
            "Switched to battery; the safety stop is off, so the test goes on"
        );
        let interrupted = Verdict::Interrupted(Interruption {
            after: Duration::from_secs(60),
            place: Place {
                step: None,
                turn: None,
            },
        });
        let ends = [
            (
                Verdict::Passed,
                "Ended: passed",
                (Glyph::Check, Tone::Success),
            ),
            (
                Verdict::Failed,
                "Ended: failed",
                (Glyph::Cross, Tone::Error),
            ),
            (
                Verdict::Stopped,
                "Ended: stopped",
                (Glyph::Square, Tone::Warning),
            ),
            (
                Verdict::Aborted(AbortReason::NothingVerified),
                "Ended: aborted",
                (Glyph::Exclamation, Tone::Warning),
            ),
            (
                interrupted,
                "Ended: interrupted",
                (Glyph::BrokenLine, Tone::Warning),
            ),
        ];
        for (verdict, line, mark) in ends {
            let ended = LogKind::Ended(verdict);
            assert_eq!(text(&ended, &one), line);
            assert_eq!(look(&ended), mark);
        }
    }

    #[test]
    fn errors_and_their_marks() {
        // ui.md 2149 to 2150.
        let one = context(None);
        let entry = ErrorEntry {
            error: RunError {
                kind: ErrorKind::WrongResult,
                unit: Unit::Cpu(19),
                detail: ErrorDetail::None,
                output: None,
                temperature: None,
                clock_khz: None,
            },
            at: Duration::from_secs(60),
            into_step: Duration::from_secs(60),
            step: 0,
            cpus: vec![19],
            temperature: None,
            clock_khz: None,
            fft_kilo: None,
        };
        let error = LogKind::Error(Box::new(entry));
        assert_eq!(text(&error, &one), "CPU 19 (core 3): wrong result");
        assert_eq!(look(&error), (Glyph::Cross, Tone::Error));
        let marks = [
            (LogKind::Started, (Glyph::Triangle, Tone::Neutral)),
            (
                LogKind::MemoryTaken {
                    bytes: 1,
                    locked_bytes: 0,
                },
                (Glyph::Information, Tone::Neutral),
            ),
            (
                LogKind::StepFinished { step: 0 },
                (Glyph::Check, Tone::Neutral),
            ),
            (
                LogKind::StepSkipped { step: 0 },
                (Glyph::Dash, Tone::Neutral),
            ),
            (
                LogKind::Throttled {
                    duration: Duration::from_secs(14),
                },
                (Glyph::Throttle, Tone::Warning),
            ),
            (
                LogKind::Stop(StopReason::User),
                (Glyph::Square, Tone::Warning),
            ),
            (
                LogKind::Stop(StopReason::Safety(SafetyStop::Battery)),
                (Glyph::Exclamation, Tone::Warning),
            ),
            (
                LogKind::SwitchedToBattery,
                (Glyph::Information, Tone::Warning),
            ),
            (
                LogKind::MemoryRound { first: 1, last: 1 },
                (Glyph::Check, Tone::Success),
            ),
        ];
        for (kind, mark) in marks {
            assert_eq!(look(&kind), mark);
        }
    }

    #[test]
    fn buttons() {
        // ui.md 2134 to 2136.
        assert_eq!(heading(), "Events");
        assert_eq!(NEWEST, 8);
        assert_eq!(show_all(23), "Show All 23 Events");
        assert_eq!(show_fewer(), "Show Fewer");
    }
}
