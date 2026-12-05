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

//! The conditions that may spoil a result, in words (ui.md, "Warnings before a start").

use engine::safety::Warning;

use crate::{i18n::gettext_f, words::format};

/// A warning's title and the sentence under it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WarningWords {
    /// "Power Saver mode is on".
    pub(crate) title: String,
    /// What it does to the result and what to do.
    pub(crate) subtitle: String,
}

/// The words of `warning` (ui.md 1159 to 1163).
pub(crate) fn warning(warning: &Warning) -> WarningWords {
    match warning {
        Warning::PowerSaver => WarningWords {
            title: gettextrs::gettext("Power Saver mode is on"),
            subtitle: gettextrs::gettext(
                "Clocks are held down, so the load is lighter than usual. Switch to Balanced or Performance in the system menu.",
            ),
        },
        Warning::OnBattery => WarningWords {
            title: gettextrs::gettext("The laptop runs on battery"),
            subtitle: gettextrs::gettext(
                "Laptops limit power on battery, so the result is not a fair one. Plug it in to test at full power.",
            ),
        },
        Warning::Busy { share } => WarningWords {
            title: gettextrs::gettext("Something else is using the processor"),
            subtitle: gettext_f(
                // xgettext:no-c-format
                // Translators: {share} is a whole number of percent, as in "38 %".
                "{share} % of the processor is busy with other programs. The test and they will slow each other down.",
                &[("share", &percent(*share))],
            ),
        },
        Warning::LittleMemory { free, total } => WarningWords {
            title: gettextrs::gettext("Little memory is free"),
            subtitle: gettext_f(
                // Translators: {free} and {total} are sizes, as in "3.1 GiB" and "64.0 GiB".
                "Only {free} of {total} is free, so the memory test can cover only a small part of the memory.",
                &[
                    ("free", &format::size(*free)),
                    ("total", &format::size(*total)),
                ],
            ),
        },
        Warning::AlreadyRunning => WarningWords {
            title: gettextrs::gettext("A test is already running"),
            subtitle: gettextrs::gettext(
                "Only one test or sequence runs at a time. Stop it first.",
            ),
        },
    }
}

/// A share from 0 to 1 as whole percent, in the language's digits.
fn percent(share: f64) -> String {
    format::decimal((share * 100.0).clamp(0.0, 100.0), 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * 1024 * 1024;

    #[test]
    fn every_warning() {
        // ui.md 1159 to 1163; the busy sentence names no programs (ui.md 1161, settled in M4a).
        let cases = [
            (
                Warning::PowerSaver,
                "Power Saver mode is on",
                "Clocks are held down, so the load is lighter than usual. Switch to Balanced or Performance in the system menu.",
            ),
            (
                Warning::OnBattery,
                "The laptop runs on battery",
                "Laptops limit power on battery, so the result is not a fair one. Plug it in to test at full power.",
            ),
            (
                Warning::Busy { share: 0.38 },
                "Something else is using the processor",
                "38 % of the processor is busy with other programs. The test and they will slow each other down.",
            ),
            (
                Warning::LittleMemory {
                    free: 31 * GIB / 10,
                    total: 64 * GIB,
                },
                "Little memory is free",
                "Only 3.1 GiB of 64.0 GiB is free, so the memory test can cover only a small part of the memory.",
            ),
            (
                Warning::LittleMemory {
                    free: 29 * GIB / 10,
                    total: 4 * GIB,
                },
                "Little memory is free",
                "Only 2.9 GiB of 4.0 GiB is free, so the memory test can cover only a small part of the memory.",
            ),
            (
                Warning::AlreadyRunning,
                "A test is already running",
                "Only one test or sequence runs at a time. Stop it first.",
            ),
        ];
        for (warning_case, title, subtitle) in cases {
            let words = warning(&warning_case);
            assert_eq!(words.title, title);
            assert_eq!(words.subtitle, subtitle);
        }
    }

    #[test]
    fn the_share_is_whole_percent() {
        assert_eq!(percent(0.256), "26");
        assert_eq!(percent(1.2), "100");
    }
}
