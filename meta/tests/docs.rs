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
//
// Adapted from swarm-device-access/meta/tests/docs.rs at 4cd31c4, originally Apache-2.0-licensed,
// Copyright (c) 2026 Roberto Leinardi

//! The offline documentation check: every relative link and fragment in the tracked Markdown
//! resolves, and so does every link into the trunk by its absolute URL. The docs-links pre-commit hook runs this file (`cargo test --locked -p meta --test
//! docs`).

use std::fs;

use meta::links::{Checker, slug};
use meta::{excluded, repo};

/// Every relative link and fragment in the tracked Markdown, except in the files outside the hooks
/// (the spikes, the prototype). The list comes from git, which keeps an untracked scratch file
/// out. Links into an excluded file are still checked.
#[test]
fn relative_links_resolve() {
    let excluded = excluded::pattern();
    let files: Vec<String> = repo::tracked(&["*.md"])
        .into_iter()
        .filter(|file| !excluded.is_match(file))
        .collect();
    assert!(
        !files.is_empty(),
        "git ls-files lists no Markdown; the check would pass on nothing"
    );
    let mut checker = Checker::new(&repo::root());
    let mut problems = Vec::new();
    for file in &files {
        let found = checker
            .check_file(file)
            .unwrap_or_else(|error| panic!("read {file}: {error}"));
        problems.extend(found.iter().map(ToString::to_string));
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The exclusion reaches only the files outside the hooks: the record trees are skipped, the
/// documents of the rewrite are not.
#[test]
fn only_files_outside_the_hooks_are_skipped() {
    let excluded = excluded::pattern();
    for file in ["spikes/ram-engine/README.md", "art/prototype/README.md"] {
        assert!(excluded.is_match(file), "{file} is checked, want skipped");
    }
    for file in [
        "README.md",
        "AGENTS.md",
        "CONTRIBUTING.md",
        "RELEASING.md",
        "docs/architecture.md",
        "docs/internal/README.md",
        "docs/internal/research/spikes/07-engine-modules.md",
    ] {
        assert!(!excluded.is_match(file), "{file} is skipped, want checked");
    }
}

/// The negative control: the link check is not blind, on a
/// scratch tree. A missing file, a missing anchor and a link out of the tree are each reported;
/// so are a missing file and a missing anchor behind a URL of the trunk; a link in a code span or
/// a fence and an absolute URL elsewhere are not checked.
#[test]
fn checker_finds_broken_links() {
    let scratch = tempfile::tempdir().expect("scratch directory");
    fs::write(
        scratch.path().join("a.md"),
        [
            "# Title",
            "## 1. Section — `GET /x`",
            "[ok](b.md#heading-two) [ok](#1-section--get-x) [ok](https://example.com/missing)",
            "[broken file](missing.md) [broken anchor](b.md#nope) `[in code](missing-too.md)`",
            "```text",
            "[in a fence](missing-three.md)",
            "```",
            "[outside](../outside.md)",
            "[ok](https://github.com/leinardi/cautes/blob/main/b.md#heading-two)",
            "[gone](https://github.com/leinardi/cautes/tree/main/gone) [elsewhere](https://github.com/leinardi/cautes/blob/v1/gone.md)",
            "[anchor](https://github.com/leinardi/cautes/blob/main/b.md#nope)",
            "![raw](https://raw.githubusercontent.com/leinardi/cautes/main/shot.png)",
        ]
        .join("\n"),
    )
    .expect("write a.md");
    fs::write(scratch.path().join("b.md"), "# Heading Two\n").expect("write b.md");

    let problems: Vec<String> = Checker::new(scratch.path())
        .check_file("a.md")
        .expect("check a.md")
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(
        problems,
        [
            r#"a.md:4: link "missing.md": missing.md does not exist"#,
            r#"a.md:4: link "b.md#nope": b.md has no heading or anchor #nope"#,
            r#"a.md:8: link "../outside.md" leaves the repository"#,
            r#"a.md:10: link "https://github.com/leinardi/cautes/tree/main/gone": gone does not exist"#,
            r#"a.md:11: link "https://github.com/leinardi/cautes/blob/main/b.md#nope": b.md has no heading or anchor #nope"#,
            r#"a.md:12: link "https://raw.githubusercontent.com/leinardi/cautes/main/shot.png": shot.png does not exist"#,
        ]
    );
}

/// The GitHub slug rules the anchors follow.
#[test]
fn slugs_follow_github() {
    for (heading, want) in [
        (
            "Why the Build Happens Before the Tag",
            "why-the-build-happens-before-the-tag",
        ),
        ("Dry-Run Coverage", "dry-run-coverage"),
        (
            "**Bold** and _emphasis_ with snake_case",
            "bold-and-emphasis-with-snake_case",
        ),
        ("[Linked](other.md) heading", "linked-heading"),
        (
            "1. Entrypoint (`cmd/`) — config",
            "1-entrypoint-cmd--config",
        ),
        ("Tags, Moves and `X.Y.Z`", "tags-moves-and-xyz"),
        ("Ünïcode Lëtters Stay", "ünïcode-lëtters-stay"),
        ("1. Test (Home) — `/`", "1-test-home--"),
        ("5. `GET /api/v1/info`", "5-get-apiv1info"),
        ("5.1 Implementation", "51-implementation"),
        (
            "11.2 Path A fallback — HTTP probe",
            "112-path-a-fallback--http-probe",
        ),
        ("5. History Module (`idb`)", "5-history-module-idb"),
        ("2.2 Stateless Server", "22-stateless-server"),
        (
            "6. `compat.networkquality.max_upload_bytes`",
            "6-compatnetworkqualitymax_upload_bytes",
        ),
        ("💡 What is “Cautes”?", "-what-is-cautes"),
    ] {
        assert_eq!(slug(heading), want, "{heading:?}");
    }
}
