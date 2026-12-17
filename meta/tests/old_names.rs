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

//! The rename to Cautes is total (docs/architecture.md, "Names"): no tracked file names the old
//! application ID, resource path, repository, environment variables or command, but where the old
//! name is the subject: the metainfo's `provides` and `replaces`, the "Names" table, the steps of
//! the submission and the end-of-life rebase, and the records (the spikes, the prototype, the
//! research).

use std::fs;

use meta::{excluded, repo};
use regex::Regex;
use serde_yaml_ng::Value;

/// The old names, as they would appear in a file that missed the rename. The repository
/// `gitlab.com/leinardi/gst`, which keeps the `0.7.x` tags the rebase rebuilds from, is not one.
const OLD: &str = concat!(
    r"com\.leinardi\.gst\b",
    r"|com\\\.leinardi\\\.gst\b",
    r"|/com/leinardi/gst\b",
    r"|(?:github|githubusercontent)\.com/leinardi/gst\b",
    r"|(?:^|[^./\w])leinardi/gst\b",
    r"|\bGST_[A-Z]",
    r"|\bgst (?:run|sensors|hardware|history|report|demo|harness)\b",
    r"|--command=gst\b",
    r"|\bbin/gst\b",
);

/// Trees that are a record of the old name, never rewritten.
const RECORD_TREES: &[&str] = &["spikes/", "art/prototype/", "docs/internal/research/"];

/// Where the old name may appear because it is what the text is about.
enum Allowed {
    /// A Markdown section, from its heading to the next heading of the same or a higher level.
    Section(&'static str, &'static str),
    /// The lines of a file that contain this text.
    Line(&'static str, &'static str),
}

const ALLOWED: &[Allowed] = &[
    Allowed::Section("AGENTS.md", "## What this is"),
    Allowed::Section("docs/architecture.md", "## Names"),
    Allowed::Section("docs/getting-started.md", "## Coming from GST"),
    Allowed::Section("docs/internal/release.md", "## The submission of 1.0.0"),
    Allowed::Section("docs/internal/roadmap.md", "## M8: `1.0.0`"),
    Allowed::Section("RELEASING.md", "## `1.0.0`, the first release (once)"),
    Allowed::Line(
        "data/com.leinardi.Cautes.metainfo.xml.in.in",
        "<id>com.leinardi.gst</id>",
    ),
    Allowed::Line(
        "data/com.leinardi.Cautes.metainfo.xml.in.in",
        "GST, com.leinardi.gst until 1.0.0",
    ),
    Allowed::Line("meta/tests/old_names.rs", ""),
];

/// The 1-based lines of `text` that `heading` opens, up to the next heading of its level or
/// higher; empty when the heading is missing.
fn section_lines(text: &str, heading: &str) -> Vec<usize> {
    let level = heading
        .chars()
        .take_while(|&character| character == '#')
        .count();
    let mut inside = false;
    let mut lines = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let hashes = line
            .chars()
            .take_while(|&character| character == '#')
            .count();
        let is_heading = hashes > 0 && line[hashes..].starts_with(' ');
        if is_heading && hashes <= level {
            inside = line == heading;
        }
        if inside {
            lines.push(index + 1);
        }
    }
    lines
}

/// The lines of `text` (a file at `path`) that name an old name outside what `allowed` lets
/// through, as `path:line: text`.
fn problems(path: &str, text: &str, allowed: &[Allowed]) -> Vec<String> {
    let old = Regex::new(OLD).unwrap_or_else(|error| panic!("OLD: {error}"));
    let mut sections = Vec::new();
    let mut substrings = Vec::new();
    for rule in allowed {
        match *rule {
            Allowed::Section(file, heading) if file == path => {
                let lines = section_lines(text, heading);
                assert!(!lines.is_empty(), "{path}: no section {heading:?}");
                sections.extend(lines);
            }
            Allowed::Line(file, substring) if file == path => substrings.push(substring),
            Allowed::Section(..) | Allowed::Line(..) => {}
        }
    }
    text.lines()
        .enumerate()
        .filter(|&(index, line)| {
            old.is_match(line)
                && !sections.contains(&(index + 1))
                && !substrings.iter().any(|substring| line.contains(substring))
        })
        .map(|(index, line)| format!("{path}:{}: {}", index + 1, line.trim()))
        .collect()
}

#[test]
fn no_old_name_is_left() {
    let files: Vec<String> = repo::tracked(&[])
        .into_iter()
        .filter(|file| !RECORD_TREES.iter().any(|tree| file.starts_with(tree)))
        .collect();
    assert!(
        files.len() > 100,
        "git ls-files lists {} files",
        files.len()
    );
    let mut found = Vec::new();
    for file in &files {
        // Images and other binary files are not text a rename reaches.
        let Ok(text) = fs::read_to_string(repo::path(file)) else {
            continue;
        };
        found.extend(problems(file, &text, ALLOWED));
    }
    assert!(found.is_empty(), "old names left:\n{}", found.join("\n"));
}

/// The negative control: every old name is caught outside an allowed place, and only there.
#[test]
fn the_check_catches_each_old_name_and_lets_the_allowed_ones_through() {
    let text = "\
# Title
com.leinardi.gst.Devel
files: '^build-aux/com\\.leinardi\\.gst\\.json$'
resource:///com/leinardi/gst/ui/window.ui
https://github.com/leinardi/gst/issues
https://raw.githubusercontent.com/leinardi/gst/main/x.png and `leinardi/gst`
GST_DEMO_DIR=x
gst run quick-check
flatpak run --command=gst com.leinardi.Cautes
/app/bin/gst
https://gitlab.com/leinardi/gst/-/tags/0.7.7
art/prototype/gst.css and a gst-like word
## Names
the old ID com.leinardi.gst
### Detail
still com.leinardi.gst
## Next
com.leinardi.gst again
";
    let allowed = [Allowed::Section("x.md", "## Names")];
    let lines: Vec<String> = problems("x.md", text, &allowed)
        .iter()
        .map(|problem| problem.split(':').nth(1).unwrap().to_owned())
        .collect();
    assert_eq!(lines, ["2", "3", "4", "5", "6", "7", "8", "9", "10", "18"]);
    let by_line = [Allowed::Line("x.md", "--command=gst")];
    assert_eq!(problems("x.md", "--command=gst x\n", &by_line).len(), 0);
}
/// The IDs are case-sensitive, and so are the file patterns that name them: the hook that lints the
/// manifests must still reach both after the rename gave them a capital letter.
#[test]
fn the_manifest_lint_hook_reaches_both_manifests() {
    let config: Value = serde_yaml_ng::from_str(&repo::read(excluded::PRE_COMMIT_CONFIG))
        .unwrap_or_else(|error| panic!("{}: {error}", excluded::PRE_COMMIT_CONFIG));
    let hooks = config["repos"]
        .as_sequence()
        .into_iter()
        .flatten()
        .filter_map(|entry| entry["hooks"].as_sequence())
        .flatten();
    let patterns: Vec<&str> = hooks
        .filter(|hook| hook["id"].as_str() == Some("flatpak-builder-lint"))
        .filter_map(|hook| hook["files"].as_str())
        .collect();
    assert_eq!(
        patterns.len(),
        1,
        "one flatpak-builder-lint hook with a files pattern"
    );
    let files = Regex::new(patterns[0]).unwrap_or_else(|error| panic!("files: {error}"));
    for manifest in [
        "build-aux/com.leinardi.Cautes.json",
        "build-aux/com.leinardi.Cautes.Devel.json",
    ] {
        assert!(repo::path(manifest).is_file(), "{manifest} is missing");
        assert!(files.is_match(manifest), "the hook skips {manifest}");
    }
}
