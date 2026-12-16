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

//! The words of "Retest Affected Cores…" (ui.md, "Result page", "Verdict card" and "Card for an
//! interrupted run"): the tooltip of a retest that cannot be made here, the note of a record
//! matched by its cores' numbers, and the command line's errors.

use engine::retest::Refusal;

use crate::i18n::gettext_f;

/// Why the button "Retest Affected Cores…" is insensitive: its tooltip.
pub(crate) fn refusal(refusal: &Refusal) -> String {
    match refusal {
        Refusal::NothingAffected => gettextrs::gettext("No core of this run needs a retest."),
        Refusal::NoSetup => {
            gettextrs::gettext("This run’s record does not tell which cores the machine had.")
        }
        Refusal::OtherMachine => gettextrs::gettext(
            "This run was recorded on another machine, or Cautes cannot tell this machine apart.",
        ),
        Refusal::OtherProcessor => {
            gettextrs::gettext("This run was recorded on another processor.")
        }
        Refusal::TopologyChanged(core) => gettext_f(
            // Translators: {n} is a core's number.
            "Core {n} is no longer what it was when this run was recorded.",
            &[("n", &core.core.to_string())],
        ),
        Refusal::Ambiguous => gettextrs::gettext("The cores of this run cannot be told apart."),
    }
}

/// The tooltip of "Retest Affected Cores…" on a run whose record is not saved yet.
pub(crate) fn not_saved_yet() -> String {
    gettextrs::gettext("The affected cores can be retested once the run’s record is saved.")
}

/// The note of the setup page of a retest whose record is matched by the numbers of its cores.
pub(crate) fn matched_by_number() -> String {
    gettextrs::gettext(
        "Cores are matched by number: this run was recorded before Cautes could tell machines apart.",
    )
}

/// `cautes run --retest` with another test than Core by Core.
pub(crate) fn only_core_by_core() -> String {
    gettextrs::gettext("--retest retests Core by Core only")
}

/// `--retest` with `--skip-cores`.
pub(crate) fn skip_conflicts() -> String {
    gettextrs::gettext("--retest chooses the cores itself and takes no --skip-cores")
}

/// The run `--retest` names cannot be retested here.
pub(crate) fn refused(id: &str, refusal: &Refusal) -> String {
    gettext_f(
        // Translators: {id} is a run's identifier, {reason} why it cannot be retested.
        "Run {id} cannot be retested here: {reason}",
        &[("id", id), ("reason", &self::refusal(refusal))],
    )
}

#[cfg(test)]
mod tests {
    use engine::test::CoreRef;

    use super::*;

    #[test]
    fn every_refusal_says_why() {
        assert_eq!(
            refusal(&Refusal::TopologyChanged(CoreRef {
                package: 0,
                core: 5
            })),
            "Core 5 is no longer what it was when this run was recorded."
        );
        assert_eq!(
            refused("1796116500000", &Refusal::OtherProcessor),
            "Run 1796116500000 cannot be retested here: This run was recorded on another processor."
        );
    }
}
