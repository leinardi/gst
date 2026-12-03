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
// Adapted from swarm-device-access/meta/tests/toolchain.rs at 4cd31c4, originally
// Apache-2.0-licensed, Copyright (c) 2026 Roberto Leinardi

//! The repository's tooling pins: one exact Rust release across rust-toolchain.toml and the
//! workspace's `rust-version` (the CI toolchain steps join with the workflows, M0 task 5); the
//! whole-tree hooks running once; and no meta-test that skips on a missing tool. `vacuous_flags.rs`
//! checks the rest of the gates.
//!
//! The Rust release is the one of the `org.freedesktop.Sdk.Extension.rust-stable` extension the
//! Flatpak builds use (docs/architecture.md): Cargo refuses a `rust-version` newer than its
//! `rustc`. Every rule has its negative control.

use std::sync::LazyLock;

use meta::repo;
use regex::Regex;
use serde_yaml_ng::Value;

const PRE_COMMIT_CONFIG: &str = ".pre-commit-config.yaml";

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|error| panic!("invalid pattern {pattern}: {error}"))
}

/// rust-toolchain.toml's channel, which must name one exact release.
static RUST_CHANNEL: LazyLock<Regex> = LazyLock::new(|| regex(r#"(?m)^channel = "([^"]*)"$"#));
/// The workspace's rust-version in the root Cargo.toml.
static RUST_VERSION: LazyLock<Regex> = LazyLock::new(|| regex(r#"(?m)^rust-version = "([^"]*)"$"#));
/// A Rust release with its patch: 1.98.1, never 1.98 or stable.
static EXACT_RUST: LazyLock<Regex> = LazyLock::new(|| regex(r"^\d+\.\d+\.\d+$"));

/// One exact Rust release, patch included, is shared by rust-toolchain.toml's channel and the
/// workspace's rust-version, so the toolchain a developer and a hook build with is one compiler.
/// The CI toolchain steps join the rule with the workflows (M0 task 5).
#[test]
fn rust_pins_name_one_release() {
    let problems = rust_pin_problems(
        &repo::read("rust-toolchain.toml"),
        &repo::read("Cargo.toml"),
    );
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// What is wrong with the two pins: the channel is not an exact release, the manifest sets no
/// rust-version, or the two differ.
fn rust_pin_problems(toolchain: &str, manifest: &str) -> Vec<String> {
    let Some(want) = RUST_CHANNEL
        .captures(toolchain)
        .map(|captures| captures[1].to_owned())
        .filter(|channel| EXACT_RUST.is_match(channel))
    else {
        return vec![
            "rust-toolchain.toml does not name an exact release (channel = \"X.Y.Z\")".to_owned(),
        ];
    };
    match RUST_VERSION.captures(manifest) {
        Some(version) if version[1] == want => Vec::new(),
        Some(version) => vec![format!(
            "Cargo.toml's rust-version is {:?}, but rust-toolchain.toml says {want}",
            &version[1]
        )],
        None => vec!["the root Cargo.toml sets no rust-version".to_owned()],
    }
}

/// The negative control of the pins: a channel, a release without its patch, a rust-version that
/// differs and a manifest without one are each refused.
#[test]
fn rust_pin_rules() {
    let toolchain = |channel: &str| format!("[toolchain]\nchannel = \"{channel}\"\n");
    let manifest = |version: &str| format!("[workspace.package]\nrust-version = \"{version}\"\n");
    assert_eq!(
        rust_pin_problems(&toolchain("1.98.0"), &manifest("1.98.0")),
        Vec::<String>::new()
    );
    for (name, channel, rust_version) in [
        ("a channel", toolchain("stable"), manifest("1.98.0")),
        (
            "a release without its patch",
            toolchain("1.98"),
            manifest("1.98"),
        ),
        (
            "another rust-version",
            toolchain("1.98.0"),
            manifest("1.98.1"),
        ),
        (
            "no rust-version",
            toolchain("1.98.0"),
            "[workspace]\n".to_owned(),
        ),
    ] {
        assert_eq!(
            rust_pin_problems(&channel, &rust_version).len(),
            1,
            "{name} was accepted"
        );
    }
}

/// The readings the Rust line rests on: a channel or a release without its patch is not an
/// exact release.
#[test]
fn rust_line_reading() {
    let channel = RUST_CHANNEL
        .captures("[toolchain]\nchannel = \"1.98.1\"\n")
        .map(|captures| captures[1].to_owned());
    assert_eq!(channel.as_deref(), Some("1.98.1"));
    let version = RUST_VERSION
        .captures("[workspace.package]\nrust-version = \"1.98\"\n")
        .map(|captures| captures[1].to_owned());
    assert_eq!(version.as_deref(), Some("1.98"));
    for inexact in ["stable", "1.98", "nightly-2026-10-01", "1.98.1-x86_64"] {
        assert!(
            !EXACT_RUST.is_match(inexact),
            "{inexact:?} was accepted as an exact release"
        );
    }
}

/// The hooks of .pre-commit-config.yaml by id, as written; an id with aliases (the actionlint,
/// shellcheck and yamllint variants) appears more than once.
fn pre_commit_hooks(content: &str) -> Vec<(String, Value)> {
    let config: Value = serde_yaml_ng::from_str(content)
        .unwrap_or_else(|error| panic!("parse {PRE_COMMIT_CONFIG}: {error}"));
    let repos = config
        .get("repos")
        .and_then(Value::as_sequence)
        .unwrap_or_else(|| panic!("{PRE_COMMIT_CONFIG} has no repos list"));
    repos
        .iter()
        .filter_map(|entry| entry.get("hooks").and_then(Value::as_sequence))
        .flatten()
        .map(|hook| {
            let id = hook.get("id").and_then(Value::as_str).unwrap_or_default();
            (id.to_owned(), hook.clone())
        })
        .collect()
}

/// The hooks that read the whole tree rather than the files pre-commit passes, so each one runs
/// on every commit and must not run twice per commit.
const ALWAYS_RUN_HOOKS: [&str; 2] = ["check-license-headers", "docs-links"];

/// What is wrong with the whole-tree hooks of a pre-commit configuration.
fn always_run_problems(content: &str) -> Vec<String> {
    let hooks = pre_commit_hooks(content);
    let mut problems = Vec::new();
    for id in ALWAYS_RUN_HOOKS {
        let found: Vec<&Value> = hooks
            .iter()
            .filter(|(hook_id, _)| hook_id == id)
            .map(|(_, hook)| hook)
            .collect();
        let [hook] = found.as_slice() else {
            problems.push(format!(
                "hook {id} appears {} times, want once",
                found.len()
            ));
            continue;
        };
        if hook.get("always_run").and_then(Value::as_bool) != Some(true) {
            problems.push(format!("hook {id} does not set always_run: true"));
        }
        if hook.get("pass_filenames").and_then(Value::as_bool) != Some(false) {
            problems.push(format!("hook {id} does not set pass_filenames: false"));
        }
        let stages: Option<Vec<&str>> = hook
            .get("stages")
            .and_then(Value::as_sequence)
            .map(|stages| stages.iter().filter_map(Value::as_str).collect());
        if stages.as_deref() != Some(["pre-commit"].as_slice()) {
            problems.push(format!(
                "hook {id} runs at stages {stages:?}, want exactly [pre-commit]"
            ));
        }
    }
    problems
}

/// A whole-tree hook takes no file list and always runs, because a commit that only deletes a
/// file passes no file to it; and it is pinned to the pre-commit stage, because `always_run`
/// makes a hook eligible at every installed stage, commit-msg included.
#[test]
fn always_run_hooks_run_once() {
    let problems = always_run_problems(&repo::read(PRE_COMMIT_CONFIG));
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The negative control: a whole-tree hook that is missing, doubled, passed file names, not
/// always run, or eligible at another stage is refused.
#[test]
fn always_run_rules() {
    let hook = |id: &str, settings: &str| {
        format!("      - id: {id}\n        entry: x\n        language: system\n{settings}")
    };
    let good = "        pass_filenames: false\n        always_run: true\n        stages: \
                [pre-commit]\n";
    let config = |docs_links: &str| {
        format!(
            "repos:\n  - repo: local\n    hooks:\n{}{docs_links}",
            hook("check-license-headers", good),
        )
    };
    assert_eq!(
        always_run_problems(&config(&hook("docs-links", good))),
        Vec::<String>::new()
    );
    for (name, docs_links) in [
        ("a missing hook", String::new()),
        (
            "a doubled hook",
            format!("{}{}", hook("docs-links", good), hook("docs-links", good)),
        ),
        (
            "file names passed",
            hook(
                "docs-links",
                &good.replace("pass_filenames: false", "pass_filenames: true"),
            ),
        ),
        (
            "not always run",
            hook(
                "docs-links",
                &good.replace("always_run: true", "always_run: false"),
            ),
        ),
        (
            "every stage",
            hook(
                "docs-links",
                &good.replace("stages: [pre-commit]", "stages: [pre-commit, commit-msg]"),
            ),
        ),
    ] {
        assert!(
            !always_run_problems(&config(&docs_links)).is_empty(),
            "{name} was accepted"
        );
    }
}

/// A tool looked up on `PATH`.
static TOOL_LOOKUP: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"\bsplit_paths\(|\bvar_os\(\s*\x22PATH\x22|Command::new\(\s*\x22which\x22")
});

/// No meta-test may skip on a missing tool: none looks a tool up on `PATH`, since a skip on a
/// missing tool is a pass CI cannot turn into a failure. A test that needs an external tool fails
/// without it.
#[test]
fn no_meta_test_skips_on_a_missing_tool() {
    let sources = repo::files_under("meta", &[".rs"]);
    assert!(
        sources.iter().any(|path| path == "meta/tests/toolchain.rs"),
        "the walk did not reach meta/tests: {sources:?}"
    );
    for path in &sources {
        assert!(
            !TOOL_LOOKUP.is_match(&repo::read(path)),
            "{path} looks a tool up on PATH; a meta-test needing a tool \
             must fail without it"
        );
    }

    // The negative control. The samples are split so this file does not match its own check.
    for sample in [
        concat!("let found = env::split", "_paths(&paths);"),
        concat!("std::env::var", "_os(\x22PATH\x22)"),
        concat!("Command::new(\x22wh", "ich\x22)"),
    ] {
        assert!(
            TOOL_LOOKUP.is_match(sample),
            "{sample:?} was not recognised"
        );
    }
}
