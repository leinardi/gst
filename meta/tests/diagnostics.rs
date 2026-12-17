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

//! The in-memory log keeps only the events of one `tracing` target, which only the `diagnostic!`
//! macro of `src/log.rs` may write (docs/architecture.md, "Errors and logging"): its fields are
//! checked to hold no free text when they compile, an event written by hand is not. This test
//! refuses the target's name in any other Rust source, and a module of the application whose path
//! would be the target, since `tracing` names an event without a target after its module.

use meta::{excluded, repo};

/// The target, written so that this file does not hold it.
const TARGET: &str = concat!("cautes::", "diagnostic");

/// The one file that may name it.
const OWNER: &str = "src/log.rs";

/// The modules whose path would be the target.
const MODULES: [&str; 2] = ["src/diagnostic.rs", "src/diagnostic/mod.rs"];

/// The files of `files` that name the target outside [`OWNER`], or would be its module.
fn offenders<'files>(files: impl IntoIterator<Item = (&'files str, &'files str)>) -> Vec<String> {
    files
        .into_iter()
        .filter(|(path, text)| MODULES.contains(path) || (*path != OWNER && text.contains(TARGET)))
        .map(|(path, _)| path.to_owned())
        .collect()
}

/// The Rust sources of the workspace, tracked or new, outside the paths the hooks skip.
fn sources() -> Vec<(String, String)> {
    let skipped = excluded::pattern();
    repo::tracked_or_new(&["*.rs"])
        .into_iter()
        .filter(|path| !skipped.is_match(path) && repo::path(path).exists())
        .map(|path| {
            let text = repo::read(&path);
            (path, text)
        })
        .collect()
}

#[test]
fn only_the_macro_writes_the_diagnostic_target() {
    let sources = sources();
    let owner = sources
        .iter()
        .find(|(path, _)| path == OWNER)
        .unwrap_or_else(|| panic!("{OWNER} is missing: the check is vacuous"));
    assert!(
        owner.1.contains(TARGET),
        "{OWNER} no longer names {TARGET}: update this test with the log"
    );
    let found = offenders(
        sources
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str())),
    );
    assert!(
        found.is_empty(),
        "only the diagnostic! macro of {OWNER} may write {TARGET}:\n{}",
        found.join("\n")
    );
}

/// Negative control: the log's own text is refused anywhere else, and so is the module.
#[test]
fn the_target_elsewhere_is_refused() {
    let log = repo::read(OWNER);
    assert_eq!(offenders([(OWNER, log.as_str())]), [] as [String; 0]);
    assert_eq!(
        offenders([("src/cli/run.rs", log.as_str())]),
        ["src/cli/run.rs"]
    );
    assert_eq!(
        offenders([("src/diagnostic.rs", "//! Nothing.\n")]),
        ["src/diagnostic.rs"]
    );
}
