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

//! The steps strip of a sequence's run (ui.md 1744 to 1765).

use engine::state::{StepState, Verdict};

use super::{Glyph, Tone};
use crate::i18n::gettext_f;

/// How a step's pill looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Look {
    /// Its glyph.
    pub(crate) glyph: Glyph,
    /// The glyph's colour.
    pub(crate) tone: Tone,
    /// The accent outline of the current step of a live run, kept also when it has an error.
    pub(crate) current: bool,
}

/// How a step looks, first match wins: skipped, an error during the step, the current step of a
/// live run, the step a stop, a safety stop, a freeze or "Stop at the first error" ended the run
/// in, a step that ended, a step still waiting. `error` tells whether an error was found during
/// the step (for the step the run ended in, also at its very end).
pub(crate) fn look(state: &StepState, error: bool, current: bool, live: bool) -> Look {
    let current = current && live;
    let (glyph, tone) = match state {
        StepState::Skipped => (Glyph::Dash, Tone::Neutral),
        StepState::Running | StepState::Waiting | StepState::Ended(_) if error => {
            (Glyph::Cross, Tone::Error)
        }
        StepState::Running | StepState::Waiting | StepState::Ended(_) if current => {
            (Glyph::Triangle, Tone::Accent)
        }
        StepState::Running => (Glyph::Triangle, Tone::Accent),
        StepState::Waiting => (Glyph::Ring, Tone::Neutral),
        StepState::Ended(verdict) => match verdict {
            Verdict::Passed => (Glyph::Check, Tone::Success),
            Verdict::Failed => (Glyph::Cross, Tone::Warning),
            Verdict::Stopped => (Glyph::Square, Tone::Warning),
            Verdict::Aborted(_) => (Glyph::Exclamation, Tone::Warning),
            Verdict::Interrupted(_) => (Glyph::BrokenLine, Tone::Warning),
        },
    };
    Look {
        glyph,
        tone,
        current,
    }
}

/// A step's label: "2 · Core by Core"; `step` counts from 1.
pub(crate) fn label(step: usize, title: &str) -> String {
    gettext_f(
        // Translators: a step of a sequence, as in "2 · Core by Core".
        "{i} · {title}",
        &[("i", &step.to_string()), ("title", title)],
    )
}

/// A skipped step's label: "3 · Processor Diagnostic · Skipped".
pub(crate) fn skipped_label(step: usize, title: &str) -> String {
    gettext_f(
        "{i} · {title} · Skipped",
        &[("i", &step.to_string()), ("title", title)],
    )
}

/// A skipped step's tooltip; the others have the step's summary.
pub(crate) fn skipped_tooltip() -> String {
    gettextrs::gettext("Skipped: not available on this machine")
}

#[cfg(test)]
mod tests {
    use engine::{state::AbortReason, supervisor::SafetyStop};

    use super::*;

    #[test]
    fn labels() {
        // ui.md 1747 to 1754.
        assert_eq!(label(2, "Core by Core"), "2 · Core by Core");
        assert_eq!(
            skipped_label(3, "Processor Diagnostic"),
            "3 · Processor Diagnostic · Skipped"
        );
        assert_eq!(skipped_tooltip(), "Skipped: not available on this machine");
    }

    #[test]
    fn the_first_match_wins() {
        // ui.md 1749 to 1764.
        let glyph = |state: &StepState, error, current, live| {
            let look = look(state, error, current, live);
            (look.glyph, look.tone, look.current)
        };
        assert_eq!(
            glyph(&StepState::Skipped, true, true, true),
            (Glyph::Dash, Tone::Neutral, true)
        );
        assert_eq!(
            glyph(&StepState::Running, true, true, true),
            (Glyph::Cross, Tone::Error, true)
        );
        assert_eq!(
            glyph(&StepState::Running, false, true, true),
            (Glyph::Triangle, Tone::Accent, true)
        );
        assert_eq!(
            glyph(&StepState::Ended(Verdict::Stopped), false, true, false),
            (Glyph::Square, Tone::Warning, false)
        );
        let aborted = Verdict::Aborted(AbortReason::Safety(SafetyStop::Battery));
        assert_eq!(
            glyph(&StepState::Ended(aborted), false, true, false),
            (Glyph::Exclamation, Tone::Warning, false)
        );
        assert_eq!(
            glyph(&StepState::Ended(Verdict::Passed), false, false, true),
            (Glyph::Check, Tone::Success, false)
        );
        assert_eq!(
            glyph(&StepState::Waiting, false, false, true),
            (Glyph::Ring, Tone::Neutral, false)
        );
    }
}
