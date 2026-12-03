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

//! Translations: `po/POTFILES.in` lists exactly the files with translatable strings, and the
//! translatable Rust sources keep each string on one line.
//!
//! A file with translatable strings that is not listed is never extracted, so its strings are never
//! translated; a listed file that does not exist breaks the `gst-pot` target. The `.pot` is
//! extracted from Rust as C (Meson's `glib` preset), and C keeps the indentation after a `\`
//! line continuation that Rust drops, so such a string's msgid never matches the text the app looks
//! up. The continuation rule covers every Rust source under `src/`, listed or not, so a file that
//! gains its first translatable string is already clean.

use std::path::Path;
use std::sync::LazyLock;

use meta::repo;
use regex::Regex;

const POTFILES: &str = "po/POTFILES.in";

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|error| panic!("invalid pattern {pattern}: {error}"))
}

/// A translatable string in Blueprint: `_("...")` or `C_("context", "...")`.
static BLUEPRINT_STRING: LazyLock<Regex> = LazyLock::new(|| regex(r#"\b(C_|_)\(\s*""#));
/// A gettext call in Rust.
static RUST_STRING: LazyLock<Regex> =
    LazyLock::new(|| regex(r"\b(gettext|pgettext|ngettext|npgettext|gettext_f|ngettext_f)\s*\("));

/// The files `POTFILES.in` lists, comments and blank lines left out.
fn listed(potfiles: &str) -> Vec<String> {
    potfiles
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

/// Whether a source file holds a translatable string. The desktop file, the schema and the
/// metainfo templates always do: their names, summaries and descriptions are merged per language.
fn translatable(path: &str, content: &str) -> bool {
    if has_extension(path, "blp") {
        BLUEPRINT_STRING.is_match(content)
    } else if has_extension(path, "rs") {
        RUST_STRING.is_match(content)
    } else {
        path.starts_with("data/") && has_extension(path, "in")
    }
}

/// Whether the file name at `path` ends in the extension `extension`, as written.
fn has_extension(path: &str, extension: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|found| found == extension)
}

/// What is wrong with `POTFILES.in` given the candidate sources and their contents: a file with
/// strings that is not listed, a listed file that is not a candidate, and a list out of order.
fn potfiles_problems(potfiles: &str, sources: &[(String, String)]) -> Vec<String> {
    let listed = listed(potfiles);
    let mut problems: Vec<String> = sources
        .iter()
        .filter(|(path, content)| translatable(path, content) && !listed.contains(path))
        .map(|(path, _)| format!("{path} has translatable strings but is not in {POTFILES}"))
        .collect();
    problems.extend(
        listed
            .iter()
            .filter(|path| !sources.iter().any(|(source, _)| source == *path))
            .map(|path| format!("{POTFILES} lists {path}, which is not a translatable source")),
    );
    let mut sorted = listed.clone();
    sorted.sort();
    if sorted != listed {
        problems.push(format!("{POTFILES} is not sorted"));
    }
    problems
}

/// The candidate sources of the repository: the Rust sources of the application, the Blueprint
/// templates and the data templates, with their contents.
fn candidate_sources() -> Vec<(String, String)> {
    let mut paths = repo::files_under("src", &[".rs"]);
    paths.extend(repo::files_under("data", &[".blp", ".in"]));
    paths
        .into_iter()
        .map(|path| {
            let content = repo::read(&path);
            (path, content)
        })
        .collect()
}

#[test]
fn potfiles_lists_exactly_the_translatable_sources() {
    let sources = candidate_sources();
    assert!(
        sources
            .iter()
            .any(|(path, content)| has_extension(path, "blp") && translatable(path, content)),
        "no Blueprint file with a translatable string found; the check would pass on nothing"
    );
    let problems = potfiles_problems(&repo::read(POTFILES), &sources);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The negative control: an unlisted file with strings, a listed file that does not exist and an
/// unsorted list are each refused; a file without strings need not be listed.
#[test]
fn potfiles_rules() {
    let sources = vec![
        (
            "data/a.desktop.in.in".to_owned(),
            "[Desktop Entry]\n".to_owned(),
        ),
        (
            "data/resources/ui/b.blp".to_owned(),
            "title: _(\"B\");\n".to_owned(),
        ),
        ("src/c.rs".to_owned(), "gettext(\"C\")\n".to_owned()),
        ("src/d.rs".to_owned(), "fn main() {}\n".to_owned()),
    ];
    let complete = "# sorted\ndata/a.desktop.in.in\ndata/resources/ui/b.blp\nsrc/c.rs\n";
    assert_eq!(potfiles_problems(complete, &sources), Vec::<String>::new());
    for (name, potfiles) in [
        (
            "a Rust file missing",
            "data/a.desktop.in.in\ndata/resources/ui/b.blp\n",
        ),
        (
            "a Blueprint file missing",
            "data/a.desktop.in.in\nsrc/c.rs\n",
        ),
        (
            "a data template missing",
            "data/resources/ui/b.blp\nsrc/c.rs\n",
        ),
        (
            "a file that does not exist",
            "data/a.desktop.in.in\ndata/resources/ui/b.blp\nsrc/c.rs\nsrc/gone.rs\n",
        ),
        (
            "unsorted",
            "src/c.rs\ndata/a.desktop.in.in\ndata/resources/ui/b.blp\n",
        ),
    ] {
        assert_eq!(
            potfiles_problems(potfiles, &sources).len(),
            1,
            "{name} was accepted"
        );
    }
}

/// Whether `line` ends in a string continuation: one `\` at the end, not an escaped `\\`.
fn continues(line: &str) -> bool {
    let trailing = line.len() - line.trim_end_matches('\\').len();
    trailing % 2 == 1
}

#[test]
fn rust_sources_have_no_string_continuations() {
    let sources = repo::files_under("src", &[".rs"]);
    assert!(
        !sources.is_empty(),
        "no Rust source under src/; the check would pass on nothing"
    );
    let problems: Vec<String> = sources
        .iter()
        .flat_map(|file| {
            repo::read(file)
                .lines()
                .enumerate()
                .filter(|(_, line)| continues(line.trim_end()))
                .map(|(index, _)| format!("{file}:{}", index + 1))
                .collect::<Vec<_>>()
        })
        .collect();
    assert!(
        problems.is_empty(),
        "string continued with `\\`, which xgettext extracts with its indentation; keep it on one \
         line:\n{}",
        problems.join("\n")
    );
}

#[test]
fn only_an_unescaped_trailing_backslash_continues() {
    assert!(continues(r#"    "it may \"#));
    assert!(!continues(r#"    "C:\\"#));
    assert!(!continues(r#"    "no continuation","#));
}
