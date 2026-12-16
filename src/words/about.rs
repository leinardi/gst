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

//! The words of the About dialog (ui.md, "About dialog") that are not in the metainfo.

use crate::{i18n::gettext_f, words::kinds::EngineVersions};

/// The comments under the application's name.
pub(crate) fn comments() -> String {
    gettextrs::gettext(
        "Test whether the processor and the memory work correctly under load, and watch the sensors meanwhile. The processor tests run on Mlucas, with changes by the Cautes project, and on OpenDCDiag.",
    )
}

/// "© 2018–2026 Roberto Leinardi".
pub(crate) fn copyright() -> String {
    gettextrs::gettext("© 2018–2026 Roberto Leinardi")
}

/// The acknowledgement section of the engines.
pub(crate) fn test_engines() -> String {
    gettextrs::gettext("Test Engines")
}

/// "Mlucas 21.0.2, development snapshot 9a4faa9, by Ernst W. Mayer, with changes by the Cautes
/// project".
pub(crate) fn mlucas(versions: &EngineVersions) -> String {
    gettext_f(
        "Mlucas {version}, development snapshot {snapshot}, by Ernst W. Mayer, with changes by the Cautes project",
        &[
            ("version", &versions.mlucas),
            ("snapshot", &versions.mlucas_snapshot),
        ],
    )
}

/// "OpenDCDiag, snapshot bb5eb89, by Intel Corporation and contributors".
pub(crate) fn opendcdiag(versions: &EngineVersions) -> String {
    gettext_f(
        "OpenDCDiag, snapshot {snapshot}, by Intel Corporation and contributors",
        &[("snapshot", &versions.opendcdiag_snapshot)],
    )
}

/// The title of Mlucas's legal section.
pub(crate) fn mlucas_legal() -> String {
    gettextrs::gettext("Mlucas, with changes by the Cautes project")
}

/// The translators' credits, which each translation fills in.
pub(crate) fn translator_credits() -> String {
    // Translators: Replace "translator-credits" with your name/username, and optionally an email
    // or URL.
    gettextrs::gettext("translator-credits")
}
