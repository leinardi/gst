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

//! The run header card (ui.md 1629 to 1686), the banner of the other views while a run is live
//! (288 to 304) and the alert "Stop the Test?" (341, 352 to 354, 1681 to 1686).

use std::time::Duration;

use engine::{state::Phase, test::Kind};

use super::{Glyph, Tone};
use crate::{
    i18n::{gettext_f, ngettext_f},
    words::format,
};

/// How long the Cooling test loads the processor before it says it waits for the temperatures
/// (ui.md 1617 to 1618).
pub(crate) const COOLING_LOADING: Duration = Duration::from_secs(20);

/// The errors found so far, as the sentences count them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tally {
    /// Processor errors.
    pub(crate) processor: u64,
    /// The cores they were found on.
    pub(crate) cores: u64,
    /// Memory errors.
    pub(crate) memory: u64,
    /// Errors the kernel counted.
    pub(crate) kernel: u64,
}

impl Tally {
    /// Whether any error was found.
    pub(crate) fn any(self) -> bool {
        self.processor + self.memory + self.kernel > 0
    }

    /// The parts of the sentences, joined by `separator`: "1 error on 1 core, 3 memory errors".
    fn parts(self, processor: Option<String>) -> Vec<String> {
        let mut parts = Vec::new();
        if let Some(processor) = processor {
            parts.push(processor);
        }
        if self.memory > 0 {
            parts.push(ngettext_f(
                "{n} memory error",
                "{n} memory errors",
                self.memory,
                &[("n", &format::integer(self.memory))],
            ));
        }
        if self.kernel > 0 {
            parts.push(ngettext_f(
                "{n} reported by the kernel",
                "{n} reported by the kernel",
                self.kernel,
                &[("n", &format::integer(self.kernel))],
            ));
        }
        parts
    }

    /// "{n} error(s) on {k} core(s)", when there is a processor error.
    fn on_cores(self) -> Option<String> {
        (self.processor > 0).then(|| {
            let errors = ngettext_f(
                "{n} error",
                "{n} errors",
                self.processor,
                &[("n", &format::integer(self.processor))],
            );
            ngettext_f(
                // Translators: {errors} is "1 error" or "3 errors".
                "{errors} on {k} core",
                "{errors} on {k} cores",
                self.cores,
                &[("errors", &errors), ("k", &format::integer(self.cores))],
            )
        })
    }
}

/// What the header says under the title, first match wins (ui.md 1638 to 1649).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Status {
    /// A memory step takes its memory: its size and what it has taken, in bytes.
    Preparing {
        /// The memory under test.
        size: u64,
        /// Taken so far.
        taken: u64,
    },
    /// Every engine is being stopped.
    Stopping,
    /// At least one error: the run is failed and goes on.
    Failing {
        /// The errors.
        tally: Tally,
        /// The test of the current step.
        kind: Kind,
    },
    /// The Cooling test: how long it has run.
    Cooling {
        /// The time into the run.
        elapsed: Duration,
    },
    /// Any other running test.
    Running,
}

impl Status {
    /// The status of a live run; none once it is done. `memory` is the size and the amount taken
    /// of a step that takes its memory.
    pub(crate) fn of(
        phase: Phase,
        tally: Tally,
        kind: Kind,
        elapsed: Duration,
        memory: (u64, u64),
    ) -> Option<Self> {
        match phase {
            Phase::Done => None,
            Phase::Preparing => Some(Self::Preparing {
                size: memory.0,
                taken: memory.1,
            }),
            Phase::Stopping => Some(Self::Stopping),
            Phase::Running if tally.any() => Some(Self::Failing { tally, kind }),
            Phase::Running => Some(match kind {
                Kind::Cooling => Self::Cooling { elapsed },
                Kind::AllCores
                | Kind::CoreByCore
                | Kind::ProcessorDiagnostic
                | Kind::Memory
                | Kind::ProcessorAndMemory => Self::Running,
            }),
        }
    }

    /// The pill's word.
    pub(crate) fn pill(&self) -> String {
        match self {
            Self::Preparing { .. } => gettextrs::gettext("Preparing"),
            Self::Stopping => gettextrs::gettext("Stopping"),
            Self::Failing { .. } => gettextrs::gettext("Failed · Still Testing"),
            Self::Cooling { .. } | Self::Running => gettextrs::gettext("Running"),
        }
    }

    /// The pill's glyph and colour.
    pub(crate) fn look(&self) -> (Glyph, Tone) {
        match self {
            Self::Preparing { .. } => (Glyph::Clock, Tone::Neutral),
            Self::Stopping => (Glyph::Square, Tone::Neutral),
            Self::Failing { .. } => (Glyph::Cross, Tone::Error),
            Self::Cooling { .. } | Self::Running => (Glyph::Triangle, Tone::Accent),
        }
    }

    /// The status sentence under the caption.
    pub(crate) fn sentence(&self) -> String {
        match self {
            Self::Preparing { size, taken } => gettext_f(
                // Translators: {size} and {taken} are sizes, as in "30.0 GiB".
                "Taking {size} of memory from the system, in steps: {taken} so far.",
                &[
                    ("size", &format::size(*size)),
                    ("taken", &format::size(*taken)),
                ],
            ),
            Self::Stopping => gettextrs::gettext(
                "Stopping the workers and returning the memory. This takes a few seconds.",
            ),
            Self::Failing { tally, kind } => goes_on(*tally, *kind),
            Self::Cooling { elapsed } if *elapsed < COOLING_LOADING => {
                gettextrs::gettext("Loading every logical CPU.")
            }
            Self::Cooling { .. } => gettextrs::gettext(
                "Waiting for the temperatures to settle. The slowest sensor is still rising. No errors so far.",
            ),
            Self::Running => no_errors(),
        }
    }
}

/// "No errors so far."
pub(crate) fn no_errors() -> String {
    gettextrs::gettext("No errors so far.")
}

/// The "goes on" sentence of a run that has found an error and goes on (ui.md 1670 to 1677):
/// "1 error on 1 core. The run is failed; the test goes on to find every failing core."
pub(crate) fn goes_on(tally: Tally, kind: Kind) -> String {
    let parts = tally
        .parts(tally.on_cores())
        .join(&gettextrs::pgettext("joins parts", ", "));
    let tail = match kind {
        Kind::Memory => gettextrs::gettext(
            "the test goes on through its pattern tests and rounds, to count every error.",
        ),
        Kind::ProcessorAndMemory => gettextrs::gettext(
            "the test goes on, to find every failing core and every memory error.",
        ),
        Kind::AllCores | Kind::CoreByCore | Kind::ProcessorDiagnostic | Kind::Cooling => {
            gettextrs::gettext("the test goes on to find every failing core.")
        }
    };
    capitalised(&gettext_f(
        // Translators: {parts} counts the errors, as in "1 error on 1 core, 3 memory errors";
        // {tail} says what the test does now.
        "{parts}. The run is failed; {tail}",
        &[("parts", &parts), ("tail", &tail)],
    ))
}

/// The fail parts joined with "; " for the verdict (ui.md 1707 to 1709), the processor part given.
pub(super) fn failure_parts(tally: Tally, processor: Option<String>) -> String {
    tally
        .parts(processor)
        .join(&gettextrs::pgettext("joins parts of a verdict", "; "))
}

/// `text` with its first letter in upper case.
pub(super) fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// "{elapsed} elapsed", on the left of the progress line (ui.md 1650).
pub(crate) fn elapsed(elapsed: Duration) -> String {
    gettext_f(
        // Translators: the time a run has run, as in "47 min 10 s elapsed".
        "{elapsed} elapsed",
        &[("elapsed", &format::duration(elapsed))],
    )
}

/// Where a run is, at the start of the right part of the progress line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Position {
    /// A Core by Core turn: "Core 9 · 10 of 16 cores[ · round 2 of 3]".
    Turn {
        /// The core's number.
        core: u32,
        /// Which turn of its round, from 1.
        turn: u64,
        /// The turns of a round.
        turns: u64,
        /// The round, from 1, and the rounds, with more than one round.
        round: Option<(u64, u64)>,
    },
    /// A memory round, from 1, and the rounds when the test runs a number of them.
    Round {
        /// The round.
        round: u64,
        /// The rounds.
        of: Option<u64>,
    },
}

/// How the rest of the run is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Remaining {
    /// The length is known: this much is left.
    Left(Duration),
    /// The run goes on until stopped: no progress bar.
    UntilStopped,
    /// The Cooling test: it ends when settled, at most this many minutes, with the bar filled
    /// against that maximum (settled in M4b: ui.md 1658 to 1659).
    Cooling {
        /// The maximum time, in minutes.
        maximum: u64,
    },
}

/// The right part of the progress line (ui.md 1653 to 1659): "Core 9 · 10 of 16 cores · 19 min 45
/// s left", "Round 2 of 4 · 4 min 28 s left", "55 min left", "Runs until stopped".
pub(crate) fn remaining(position: Option<Position>, remaining: Remaining) -> String {
    let rest = match remaining {
        Remaining::Left(left) => gettext_f(
            // Translators: the time a run still has, as in "55 min left".
            "{left} left",
            &[("left", &format::duration(left))],
        ),
        Remaining::UntilStopped => gettextrs::gettext("Runs until stopped"),
        Remaining::Cooling { maximum } => gettext_f(
            // Translators: {maximum} is a number of minutes.
            "Ends when settled, at most {maximum} min",
            &[("maximum", &maximum.to_string())],
        ),
    };
    match position {
        None => rest,
        Some(position) => gettext_f(
            // Translators: where a run is and what is left, as in "Round 2 of 4 · 4 min 28 s left".
            "{position} · {rest}",
            &[("position", &self::position(position)), ("rest", &rest)],
        ),
    }
}

/// A position in words: "Core 9 · 10 of 16 cores · round 2 of 3", "Round 2 of 4", "Round 3".
fn position(position: Position) -> String {
    match position {
        Position::Turn {
            core,
            turn,
            turns,
            round,
        } => {
            let at = ngettext_f(
                // Translators: a Core by Core turn, as in "Core 9 · 10 of 16 cores".
                "Core {core} · {k} of {n} core",
                "Core {core} · {k} of {n} cores",
                turns,
                &[
                    ("core", &core.to_string()),
                    ("k", &turn.to_string()),
                    ("n", &turns.to_string()),
                ],
            );
            match round {
                None => at,
                Some((round, rounds)) => gettext_f(
                    // Translators: a turn and its round, as in "Core 9 · 10 of 16 cores · round 2
                    // of 3".
                    "{turn} · round {r} of {rounds}",
                    &[
                        ("turn", &at),
                        ("r", &round.to_string()),
                        ("rounds", &rounds.to_string()),
                    ],
                ),
            }
        }
        Position::Round { round, of: None } => gettext_f("Round {r}", &[("r", &round.to_string())]),
        Position::Round {
            round,
            of: Some(rounds),
        } => gettext_f(
            "Round {r} of {rounds}",
            &[("r", &round.to_string()), ("rounds", &rounds.to_string())],
        ),
    }
}

/// The caption of a sequence's run header: "Step 2 of 4: Core by Core" (ui.md 1636).
pub(crate) fn step_caption(step: usize, steps: usize, title: &str) -> String {
    gettext_f(
        "Step {i} of {n}: {title}",
        &[
            ("i", &step.to_string()),
            ("n", &steps.to_string()),
            ("title", title),
        ],
    )
}

/// The banner's title on the other views (ui.md 294 to 297): "All Cores is running, 47 min 10 s:
/// 2 errors found", "… , no errors so far".
pub(crate) fn banner(title: &str, elapsed: Duration, errors: u64) -> String {
    let running = gettext_f(
        // Translators: the banner of a live run, as in "All Cores is running, 47 min 10 s".
        "{title} is running, {elapsed}",
        &[("title", title), ("elapsed", &format::duration(elapsed))],
    );
    if errors == 0 {
        gettext_f("{running}, no errors so far", &[("running", &running)])
    } else {
        ngettext_f(
            "{running}: {n} error found",
            "{running}: {n} errors found",
            errors,
            &[("running", &running), ("n", &format::integer(errors))],
        )
    }
}

/// The banner's button.
pub(crate) fn banner_show() -> String {
    gettextrs::gettext("Show")
}

/// The words of the alert "Stop the Test?" (ui.md 341, 1681 to 1683).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StopAlert {
    /// The heading.
    pub(crate) heading: String,
    /// The body.
    pub(crate) body: String,
    /// The default and close response.
    pub(crate) keep: String,
    /// The destructive response.
    pub(crate) stop: String,
}

/// The alert "Stop the Test?".
pub(crate) fn stop_alert() -> StopAlert {
    StopAlert {
        heading: gettextrs::gettext("Stop the Test?"),
        body: gettextrs::gettext(
            "The run ends as stopped, which is not a pass, even without errors. Stopping takes a few seconds.",
        ),
        keep: gettextrs::gettext("Keep Testing"),
        stop: gettextrs::gettext("Stop"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: u64 = 60;

    fn tally(processor: u64, cores: u64, memory: u64, kernel: u64) -> Tally {
        Tally {
            processor,
            cores,
            memory,
            kernel,
        }
    }

    #[test]
    fn pill_and_sentence_first_match_wins() {
        // ui.md 1638 to 1649.
        let at = Duration::from_secs(5);
        let none = Tally::default();
        let gib = 1024 * 1024 * 1024;
        let preparing = Status::of(
            Phase::Preparing,
            tally(1, 1, 0, 0),
            Kind::Memory,
            at,
            (30 * gib, 15 * gib),
        )
        .expect("live");
        assert_eq!(preparing.pill(), "Preparing");
        assert_eq!(preparing.look(), (Glyph::Clock, Tone::Neutral));
        assert_eq!(
            preparing.sentence(),
            "Taking 30.0 GiB of memory from the system, in steps: 15.0 GiB so far."
        );
        let stopping = Status::of(
            Phase::Stopping,
            tally(1, 1, 0, 0),
            Kind::AllCores,
            at,
            (0, 0),
        )
        .expect("live");
        assert_eq!(stopping.pill(), "Stopping");
        assert_eq!(stopping.look(), (Glyph::Square, Tone::Neutral));
        assert_eq!(
            stopping.sentence(),
            "Stopping the workers and returning the memory. This takes a few seconds."
        );
        let failing =
            Status::of(Phase::Running, tally(1, 1, 0, 0), Kind::Cooling, at, (0, 0)).expect("live");
        assert_eq!(failing.pill(), "Failed · Still Testing");
        assert_eq!(failing.look(), (Glyph::Cross, Tone::Error));
        let cooling = |secs| {
            Status::of(
                Phase::Running,
                none,
                Kind::Cooling,
                Duration::from_secs(secs),
                (0, 0),
            )
            .expect("live")
        };
        assert_eq!(cooling(19).pill(), "Running");
        assert_eq!(cooling(19).sentence(), "Loading every logical CPU.");
        assert_eq!(
            cooling(20).sentence(),
            "Waiting for the temperatures to settle. The slowest sensor is still rising. No errors so far."
        );
        let running = Status::of(Phase::Running, none, Kind::CoreByCore, at, (0, 0)).expect("live");
        assert_eq!(running.pill(), "Running");
        assert_eq!(running.look(), (Glyph::Triangle, Tone::Accent));
        assert_eq!(running.sentence(), "No errors so far.");
        assert_eq!(
            Status::of(Phase::Done, none, Kind::AllCores, at, (0, 0)),
            None
        );
    }

    #[test]
    fn the_goes_on_sentence() {
        // ui.md 1670 to 1677.
        assert_eq!(
            goes_on(tally(1, 1, 0, 0), Kind::AllCores),
            "1 error on 1 core. The run is failed; the test goes on to find every failing core."
        );
        assert_eq!(
            goes_on(tally(1, 1, 3, 1), Kind::ProcessorAndMemory),
            "1 error on 1 core, 3 memory errors, 1 reported by the kernel. The run is failed; the test goes on, to find every failing core and every memory error."
        );
        assert_eq!(
            goes_on(tally(0, 0, 3, 0), Kind::Memory),
            "3 memory errors. The run is failed; the test goes on through its pattern tests and rounds, to count every error."
        );
        assert_eq!(
            goes_on(tally(2, 2, 0, 0), Kind::CoreByCore),
            "2 errors on 2 cores. The run is failed; the test goes on to find every failing core."
        );
    }

    #[test]
    fn the_progress_line() {
        // ui.md 1650 to 1659.
        assert_eq!(
            elapsed(Duration::from_secs(47 * MIN + 10)),
            "47 min 10 s elapsed"
        );
        let turn = Position::Turn {
            core: 9,
            turn: 10,
            turns: 16,
            round: None,
        };
        assert_eq!(
            remaining(
                Some(turn),
                Remaining::Left(Duration::from_secs(19 * MIN + 45))
            ),
            "Core 9 · 10 of 16 cores · 19 min 45 s left"
        );
        let in_round = Position::Turn {
            core: 9,
            turn: 10,
            turns: 16,
            round: Some((2, 3)),
        };
        assert_eq!(
            remaining(Some(in_round), Remaining::UntilStopped),
            "Core 9 · 10 of 16 cores · round 2 of 3 · Runs until stopped"
        );
        let round = Position::Round {
            round: 2,
            of: Some(4),
        };
        assert_eq!(
            remaining(
                Some(round),
                Remaining::Left(Duration::from_secs(4 * MIN + 28))
            ),
            "Round 2 of 4 · 4 min 28 s left"
        );
        let open = Position::Round { round: 3, of: None };
        assert_eq!(
            remaining(Some(open), Remaining::UntilStopped),
            "Round 3 · Runs until stopped"
        );
        assert_eq!(
            remaining(None, Remaining::Left(Duration::from_secs(55 * MIN))),
            "55 min left"
        );
        assert_eq!(
            remaining(None, Remaining::UntilStopped),
            "Runs until stopped"
        );
        assert_eq!(
            remaining(None, Remaining::Cooling { maximum: 20 }),
            "Ends when settled, at most 20 min"
        );
        assert_eq!(
            step_caption(2, 4, "Core by Core"),
            "Step 2 of 4: Core by Core"
        );
    }

    #[test]
    fn the_banner_and_the_stop_alert() {
        // ui.md 294 to 303, 341.
        let at = Duration::from_secs(47 * MIN + 10);
        assert_eq!(
            banner("All Cores", at, 2),
            "All Cores is running, 47 min 10 s: 2 errors found"
        );
        assert_eq!(
            banner("All Cores", at, 1),
            "All Cores is running, 47 min 10 s: 1 error found"
        );
        assert_eq!(
            banner("Overnight", Duration::from_secs(47), 0),
            "Overnight is running, 47 s, no errors so far"
        );
        assert_eq!(banner_show(), "Show");
        let alert = stop_alert();
        assert_eq!(alert.heading, "Stop the Test?");
        assert_eq!(
            alert.body,
            "The run ends as stopped, which is not a pass, even without errors. Stopping takes a few seconds."
        );
        assert_eq!(
            (alert.keep.as_str(), alert.stop.as_str()),
            ("Keep Testing", "Stop")
        );
    }
}
