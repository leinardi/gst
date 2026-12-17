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

//! Translations: `po/POTFILES.in` lists exactly the files with translatable strings, the
//! translatable Rust sources keep each string on one line, and xgettext, with the keywords of
//! `po/meson.build`, extracts every string they pass to a gettext function.
//!
//! A file with translatable strings that is not listed is never extracted, so its strings are never
//! translated; a listed file that does not exist breaks the `cautes-pot` target. The `.pot` is
//! extracted from Rust as C (Meson's `glib` preset), and C keeps the indentation after a `\`
//! line continuation that Rust drops, so such a string's msgid never matches the text the app looks
//! up. The continuation rule covers every Rust source under `src/`, listed or not, so a file that
//! gains its first translatable string is already clean.

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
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
        // A D-Bus service file names the binary and nothing a user reads.
        path.starts_with("data/") && has_extension(path, "in") && !path.ends_with(".service.in")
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
        (
            "data/e.service.in".to_owned(),
            "[D-BUS Service]\nName=@app-id@\n".to_owned(),
        ),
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

/// The keywords `po/meson.build` adds to the `glib` preset, as xgettext arguments.
fn meson_keywords() -> Vec<String> {
    let keyword = regex(r"'(--keyword=[^']+)'");
    keyword
        .captures_iter(&repo::read("po/meson.build"))
        .map(|captures| captures[1].to_owned())
        .collect()
}

/// The keywords of Meson's `glib` preset that the Rust sources use.
const GLIB_PRESET: [&str; 6] = [
    "--from-code=UTF-8",
    "--add-comments",
    "--keyword=_",
    "--keyword=N_",
    "--keyword=C_:1c,2",
    "--keyword=NC_:1c,2",
];

/// The catalogue xgettext extracts from `files` under `root` with `keywords`, the language chosen
/// by extension as for the `cautes-pot` target.
fn extract(root: &Path, files: &[String], keywords: &[String]) -> String {
    let output =
        tempfile::tempdir().unwrap_or_else(|error| panic!("a temporary directory: {error}"));
    let pot = output.path().join("messages.pot");
    let status = Command::new("xgettext")
        .args(GLIB_PRESET)
        .args(keywords)
        .arg("--directory")
        .arg(root)
        .arg("--output")
        .arg(&pot)
        .args(files)
        .stderr(Stdio::null())
        .status()
        .unwrap_or_else(|error| panic!("xgettext does not run (it comes with gettext): {error}"));
    assert!(status.success(), "xgettext failed: {status}");
    fs::read_to_string(&pot).unwrap_or_default()
}

/// A string of a catalogue or a source, its escapes resolved.
fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(character) = chars.next() {
        if character == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(character);
        }
    }
    out
}

/// Every context, message and plural of a catalogue.
fn catalogue_strings(pot: &str) -> HashSet<String> {
    let mut strings = HashSet::new();
    let mut current: Option<String> = None;
    for line in pot.lines() {
        let quoted = ["msgctxt ", "msgid_plural ", "msgid "]
            .iter()
            .find_map(|keyword| line.strip_prefix(keyword));
        if let Some(quoted) = quoted {
            strings.extend(current.take());
            current = Some(unescape(quoted.trim().trim_matches('"')));
        } else if let (Some(text), true) = (current.as_mut(), line.starts_with('"')) {
            text.push_str(&unescape(line.trim().trim_matches('"')));
        } else {
            strings.extend(current.take());
        }
    }
    strings.extend(current);
    strings.remove("");
    strings
}

/// The string literals a Rust source passes to the gettext functions: the context and the message
/// of `pgettext`, the singular and the plural of `ngettext` and `ngettext_f`, the message of the
/// others. A call whose first argument is not a literal gives none, and a call in a comment is
/// skipped.
fn source_strings(content: &str) -> Vec<String> {
    let call = regex(r"\b(gettext|gettext_f|pgettext|ngettext|ngettext_f)\(");
    let literal = regex(r#"^(?:\s|//[^\n]*\n)*"((?:[^"\\]|\\.)*)"\s*,?"#);
    let mut strings = Vec::new();
    for found in call.captures_iter(content) {
        let start = found.get(0).map_or(0, |whole| whole.start());
        let line_start = content[..start]
            .rfind('\n')
            .map_or(0, |newline| newline + 1);
        if content[line_start..start].contains("//") {
            // A comment, which xgettext does not read.
            continue;
        }
        let wanted = match &found[1] {
            "gettext" | "gettext_f" => 1,
            _ => 2,
        };
        let mut rest = &content[found.get(0).map_or(0, |whole| whole.end())..];
        for _ in 0..wanted {
            let Some(captures) = literal.captures(rest) else {
                break;
            };
            strings.push(unescape(&captures[1]));
            rest = &rest[captures.get(0).map_or(0, |whole| whole.end())..];
        }
    }
    strings
}

/// The keywords of `po/meson.build` extract both forms of the placeholder functions, and without
/// them xgettext would not.
#[test]
fn xgettext_extracts_the_placeholder_functions() {
    let sample = tempfile::tempdir().expect("a temporary directory");
    fs::write(
        sample.path().join("sample.rs"),
        "fn sample(count: u64) {\n    gettext_f(\"Sample {name}\", &[(\"name\", \"x\")]);\n    \
         ngettext_f(\"{n} sample\", \"{n} samples\", count, &[]);\n}\n",
    )
    .expect("the sample is written");
    let files = ["sample.rs".to_owned()];
    let keywords = meson_keywords();
    assert!(!keywords.is_empty(), "po/meson.build passes no keyword");
    let strings = catalogue_strings(&extract(sample.path(), &files, &keywords));
    for wanted in ["Sample {name}", "{n} sample", "{n} samples"] {
        assert!(
            strings.contains(wanted),
            "{wanted:?} not extracted: {strings:?}"
        );
    }
    let without = catalogue_strings(&extract(sample.path(), &files, &[]));
    assert!(
        !without.contains("{n} samples"),
        "the sample extracts without the keywords; the check proves nothing"
    );
}

/// Every string literal the listed Rust sources pass to a gettext function reaches the catalogue.
#[test]
fn every_rust_string_reaches_the_catalogue() {
    let rust: Vec<String> = listed(&repo::read(POTFILES))
        .into_iter()
        .filter(|path| has_extension(path, "rs"))
        .collect();
    let catalogue = catalogue_strings(&extract(&repo::root(), &rust, &meson_keywords()));
    let mut checked = 0;
    let mut missing = Vec::new();
    for path in &rust {
        for string in source_strings(&repo::read(path)) {
            checked += 1;
            if !catalogue.contains(&string) {
                missing.push(format!("{path}: {string:?}"));
            }
        }
    }
    assert!(
        checked > 0,
        "no translatable Rust string found; the check would pass on nothing"
    );
    assert!(missing.is_empty(), "not extracted:\n{}", missing.join("\n"));
}

#[test]
fn source_strings_reads_literal_arguments_only() {
    let source = "gettext_f(\n    // Translators: a note.\n    \"A {b}\",\n    &[]);\n\
                  pgettext(\"ctx\", \"Mon\");\nngettext_f(\"{n} x\", \"{n} xs\", 2, &[]);\n\
                  fn gettext_f(msgid: &str) {}\n/// gettext_f(\"In a doc\")\ngettext(\"say \\\"hi\\\"\")";
    assert_eq!(
        source_strings(source),
        ["A {b}", "ctx", "Mon", "{n} x", "{n} xs", "say \"hi\""]
    );
}
