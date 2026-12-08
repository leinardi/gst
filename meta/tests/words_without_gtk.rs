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

//! The rule "Words without GTK" (architecture.md): `src/words/` says in words what a run, an export
//! or the command line could also say, so it uses no `gtk`, `adw`, `glib` or `gio` path, nor one of
//! the other crates of the GTK family (GDK, GSK, Pango, Cairo, Graphene), and of
//! the application's own modules only those without GTK (`i18n`, `time` and `words` itself).

use std::fs;
use std::path::Path;
use std::sync::LazyLock;

use meta::repo;
use regex::Regex;

/// The directory the rule covers.
const WORDS: &str = "src/words";

/// A path of a GTK crate, by any of its names, or of an application module outside the rule.
static FORBIDDEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\b(?:(?:gtk4?|adw|libadwaita|glib|gio|gdk4?|gsk4?|gdk_pixbuf|pango|cairo|graphene)\s*::|use\s+(?:gtk4?|adw|libadwaita|glib|gio|gdk4?|gsk4?|gdk_pixbuf|pango|cairo|graphene)\b|crate\s*::\s*(?:\{[^}]*\b(?:application|window|widgets|harness|config)\b|(?:application|window|widgets|harness|config)\b))",
    )
    .unwrap_or_else(|error| panic!("invalid pattern: {error}"))
});

/// The lines of the Rust sources under `directory` that break the rule, as `file:line: text`.
fn violations(directory: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut pending = vec![directory.to_path_buf()];
    while let Some(next) = pending.pop() {
        let entries =
            fs::read_dir(&next).unwrap_or_else(|error| panic!("{}: {error}", next.display()));
        for entry in entries {
            let path = entry
                .unwrap_or_else(|error| panic!("{}: {error}", next.display()))
                .path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let content = fs::read_to_string(&path)
                    .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
                found.extend(content.lines().enumerate().filter_map(|(index, line)| {
                    let code = line.split("//").next().unwrap_or_default();
                    FORBIDDEN
                        .is_match(code)
                        .then(|| format!("{}:{}: {}", path.display(), index + 1, line.trim()))
                }));
            }
        }
    }
    found.sort();
    found
}

#[test]
fn words_use_no_gtk() {
    let words = repo::path(WORDS);
    assert!(
        words.join("mod.rs").is_file(),
        "{WORDS}/mod.rs is missing; the check would pass on nothing"
    );
    let problems = violations(&words);
    assert!(
        problems.is_empty(),
        "GTK in {WORDS}:\n{}",
        problems.join("\n")
    );
}

/// `from` copied into `to`, its subdirectories (`src/words/run/`) too.
fn copy_tree(from: &Path, to: &Path) {
    let entries = fs::read_dir(from).unwrap_or_else(|error| panic!("{}: {error}", from.display()));
    for entry in entries {
        let path = entry
            .unwrap_or_else(|error| panic!("{}: {error}", from.display()))
            .path();
        let Some(name) = path.file_name() else {
            panic!("{} has no file name", path.display());
        };
        let target = to.join(name);
        if path.is_dir() {
            fs::create_dir(&target).unwrap_or_else(|error| panic!("{}: {error}", target.display()));
            copy_tree(&path, &target);
        } else {
            fs::copy(&path, &target)
                .unwrap_or_else(|error| panic!("{}: {error}", target.display()));
        }
    }
}

/// The negative control: the same check fails on a scratch copy of `src/words/` that gains a GTK
/// path.
#[test]
fn a_gtk_path_in_a_scratch_copy_fails() {
    let scratch = tempfile::tempdir().expect("a temporary directory");
    copy_tree(&repo::path(WORDS), scratch.path());
    assert!(
        violations(scratch.path()).is_empty(),
        "the copy already breaks the rule"
    );
    for (name, line) in [
        ("use_gtk.rs", "use gtk::prelude::*;"),
        ("path_glib.rs", "fn f() -> glib::GString { todo!() }"),
        ("adw.rs", "let toast = adw::Toast::new(\"x\");"),
        ("gtk4.rs", "use gtk4 as gtk;"),
        ("pango.rs", "fn f(layout: &pango::Layout) {}"),
        ("window.rs", "use crate::window::Window;"),
        ("braced.rs", "use crate::{i18n, widgets::Card};"),
    ] {
        let file = scratch.path().join(name);
        fs::write(&file, format!("{line}\n")).expect("the file is written");
        assert_eq!(violations(scratch.path()).len(), 1, "{line:?} was accepted");
        fs::remove_file(&file).expect("the file is removed");
    }
}

#[test]
fn the_rule_allows_its_own_modules_and_comments() {
    let scratch = tempfile::tempdir().expect("a temporary directory");
    fs::write(
        scratch.path().join("ok.rs"),
        "use crate::{i18n::gettext_f, words::format};\nuse crate::time;\n// No gtk:: here.\nlet gtkish = 1;\n",
    )
    .expect("the file is written");
    assert_eq!(violations(scratch.path()), Vec::<String>::new());
}
