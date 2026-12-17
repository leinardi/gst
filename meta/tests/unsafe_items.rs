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

//! `unsafe_code` is denied for the whole workspace, and only `ramtest` lifts it, item by item, with
//! `#[expect(unsafe_code, reason = "...")]` (docs/architecture.md, "Workspace"). This test finds every
//! attribute that names `unsafe_code` in the Rust sources outside `ramtest/`, whatever its level
//! (`allow`, `expect`, `warn`, inside `cfg_attr` or not), and fails on the first one.
//!
//! The check is a function of the sources, so it also runs on sources built to break it: a
//! scratch copy of a real exception of `ramtest` placed in `engine` is refused.

use meta::{excluded, repo};

/// The only member whose sources may lift `unsafe_code`.
const ALLOWED: &str = "ramtest/";

/// The one item outside [`ALLOWED`] that may: the application's `set_locale`, which sets the
/// locale of the commands before any thread starts (docs/architecture.md, "Workspace"), with
/// `expect`, on that function and nothing else.
const ALLOWED_ITEM: (&str, &str) = ("src/main.rs", "fn set_locale()");

/// Every attribute of `text` (outer or inner) outside comments and literals, with the 1-based
/// line it starts on, its text with the contents of its string literals left out, and the index
/// just past it.
fn attributes(text: &str) -> Vec<(usize, String, usize)> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        match (bytes[index], bytes.get(index + 1), bytes.get(index + 2)) {
            (b'/', Some(b'/'), _) => {
                index = text[index..]
                    .find('\n')
                    .map_or(bytes.len(), |end| index + end);
            }
            (b'/', Some(b'*'), _) => {
                index = text[index + 2..]
                    .find("*/")
                    .map_or(bytes.len(), |end| index + 2 + end + 2);
            }
            (b'"', _, _) => index = skip_string(bytes, index),
            (b'r', Some(b'"' | b'#'), _) if starts_raw_string(bytes, index) => {
                index = skip_raw_string(text, index);
            }
            (b'\'', Some(b'\\'), _) => {
                // An escaped character: its closing quote comes after the escaped one.
                index = text[index + 3..]
                    .find('\'')
                    .map_or(bytes.len(), |end| index + 3 + end + 1);
            }
            (b'\'', _, Some(b'\'')) => index += 3,
            (b'#', Some(b'['), _) | (b'#', Some(b'!'), Some(b'[')) => {
                let start = index;
                let mut kept = String::new();
                let mut depth = 0_usize;
                while index < bytes.len() {
                    match bytes[index] {
                        b'"' => {
                            index = skip_string(bytes, index);
                            kept.push_str("\"\"");
                            continue;
                        }
                        b'[' => depth += 1,
                        b']' => depth = depth.saturating_sub(1),
                        _ => {}
                    }
                    let closed = bytes[index] == b']' && depth == 0;
                    kept.push(char::from(bytes[index]));
                    index += 1;
                    if closed {
                        break;
                    }
                }
                found.push((text[..start].matches('\n').count() + 1, kept, index));
            }
            _ => index += 1,
        }
    }
    found
}

/// Whether the `r` at `index` opens a raw string (`r"`, `r#"`, `br"`...), not ends an identifier.
fn starts_raw_string(bytes: &[u8], index: usize) -> bool {
    let identifier = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    let before = index.checked_sub(1).map(|at| bytes[at]);
    let prefix_ok = match before {
        None => true,
        Some(b'b' | b'c') => index.checked_sub(2).is_none_or(|at| !identifier(bytes[at])),
        Some(byte) => !identifier(byte),
    };
    let hashes = bytes[index + 1..]
        .iter()
        .take_while(|byte| **byte == b'#')
        .count();
    prefix_ok && bytes.get(index + 1 + hashes) == Some(&b'"')
}

/// The index just past the raw string that opens at `start` (its `r`).
fn skip_raw_string(text: &str, start: usize) -> usize {
    let hashes = text[start + 1..]
        .bytes()
        .take_while(|byte| *byte == b'#')
        .count();
    let body = start + 1 + hashes + 1;
    let closing = format!("\"{}", "#".repeat(hashes));
    text[body..]
        .find(&closing)
        .map_or(text.len(), |end| body + end + closing.len())
}

/// The index just past the string literal that opens at `start`.
fn skip_string(bytes: &[u8], start: usize) -> usize {
    let mut index = start + 1;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' => index += 2,
            b'"' => return index + 1,
            _ => index += 1,
        }
    }
    index
}

/// The attributes outside [`ALLOWED`] that change the level of `unsafe_code`, as `path:line`.
fn exceptions<'files>(files: impl IntoIterator<Item = (&'files str, &'files str)>) -> Vec<String> {
    let mut found = Vec::new();
    for (path, text) in files {
        if path.starts_with(ALLOWED) {
            continue;
        }
        for (line, attribute, end) in attributes(text) {
            let levels = ["allow(", "expect(", "warn("]
                .iter()
                .any(|level| attribute.contains(level));
            if levels
                && attribute.contains("unsafe_code")
                && !allowed_item(path, &attribute, &text[end..])
            {
                found.push(format!("{path}:{line}"));
            }
        }
    }
    found
}

/// Whether the attribute `attribute` of `path`, followed by `rest`, is [`ALLOWED_ITEM`]'s: an
/// outer `#[expect(unsafe_code, ...)]`, not inside `cfg_attr`, directly on the function.
fn allowed_item(path: &str, attribute: &str, rest: &str) -> bool {
    let (allowed_path, item) = ALLOWED_ITEM;
    path == allowed_path
        && attribute.starts_with("#[expect(")
        && !attribute.contains("cfg_attr")
        && rest.trim_start().starts_with(item)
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
fn only_ramtest_lifts_unsafe_code() {
    let sources = sources();
    let found = exceptions(
        sources
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str())),
    );
    assert!(
        found.is_empty(),
        "unsafe_code is lifted outside {ALLOWED} (docs/architecture.md, \"Workspace\"):\n{}",
        found.join("\n")
    );
}

/// Negative control: a real exception of `ramtest`, copied into `engine`, is refused there and
/// accepted where it came from.
#[test]
fn an_exception_outside_ramtest_is_refused() {
    let sources = sources();
    let (origin, text) = sources
        .iter()
        .find(|(path, text)| {
            path.starts_with(ALLOWED) && text.contains("expect(\n") && text.contains("unsafe_code")
        })
        .or_else(|| {
            sources
                .iter()
                .find(|(path, text)| path.starts_with(ALLOWED) && text.contains("unsafe_code"))
        })
        .unwrap_or_else(|| {
            panic!("{ALLOWED} has no unsafe_code exception to copy: the control is vacuous")
        });
    assert_eq!(
        exceptions([(origin.as_str(), text.as_str())]),
        [] as [String; 0]
    );
    let copied = exceptions([("engine/src/scratch.rs", text.as_str())]);
    assert!(
        !copied.is_empty(),
        "a copy of {origin} in engine/ was not refused"
    );

    let inner = "//! A crate.\n#![allow(unsafe_code)]\n";
    assert_eq!(
        exceptions([("machine/src/lib.rs", inner)]),
        ["machine/src/lib.rs:2"]
    );
    let conditional =
        "#[cfg_attr(test, expect(\n    unsafe_code,\n    reason = \"]\"\n))]\nfn f() {}\n";
    assert_eq!(
        exceptions([("src/main.rs", conditional)]),
        ["src/main.rs:1"]
    );
    let raw =
        "const S: &str = r#\"one \" quote\"#;\n#[expect(unsafe_code, reason = \"x\")]\nfn f() {}\n";
    assert_eq!(
        exceptions([("engine/src/raw.rs", raw)]),
        ["engine/src/raw.rs:2"]
    );
    let unrelated =
        "#[expect(clippy::cast_possible_truncation, reason = \"unsafe_code is not lifted\")]\n";
    assert_eq!(exceptions([("src/x.rs", unrelated)]), Vec::<String>::new());
}

/// The application's one exception is allowed there, on that function, with `expect`, and
/// nowhere else.
#[test]
fn only_set_locale_lifts_unsafe_code_in_the_application() {
    let main = repo::read(ALLOWED_ITEM.0);
    assert!(
        main.contains(ALLOWED_ITEM.1),
        "{} has no {}: the exception is vacuous",
        ALLOWED_ITEM.0,
        ALLOWED_ITEM.1
    );
    let item = "#[expect(\n    unsafe_code,\n    reason = \"x\"\n)]\nfn set_locale() {}\n";
    assert_eq!(exceptions([("src/main.rs", item)]), [] as [String; 0]);
    assert_eq!(exceptions([("src/cli/mod.rs", item)]), ["src/cli/mod.rs:1"]);
    let other = "#[expect(unsafe_code, reason = \"x\")]\nfn set_locale_too() {}\n";
    assert_eq!(exceptions([("src/main.rs", other)]), ["src/main.rs:1"]);
    let allow = "#[allow(unsafe_code)]\nfn set_locale() {}\n";
    assert_eq!(exceptions([("src/main.rs", allow)]), ["src/main.rs:1"]);
    let inner = "#![expect(unsafe_code, reason = \"x\")]\nfn set_locale() {}\n";
    assert_eq!(exceptions([("src/main.rs", inner)]), ["src/main.rs:1"]);
}
