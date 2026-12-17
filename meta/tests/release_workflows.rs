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

//! The release workflows hold together (docs/internal/release.md): the bump and the merge agree on the
//! version command and the allowed files, which are the four files of the version and the paths
//! that start the publish run; every reusable workflow of gh-reusable-workflows is pinned to one
//! commit and given no base branch, so it works on the default branch, main, the trunk; the publish
//! jobs run in their order, each only after the one before; the dry run gates and checks the bumped
//! tree; the gate runs the engine self-test and proves it passed; the Flathub check builds its
//! payload from a clean directory on both architectures, and its diff against Flathub's master is
//! skipped only while build-aux/flathub/first-submission is committed (its script is run here,
//! against a stub git); the release attaches the two bundles and the payload; no release workflow
//! reaches a secret or an environment, as the Flathub pull request is opened on the Flathub side;
//! the stable check installs what Flathub publishes on stable; and the dispatch inputs are the ones
//! the maintainer's commands and docs/internal/release.md use. Every rule has a negative control.
//!
//! Adapted from GX52's `meta/tests/release_workflows.rs` at 3ff21b7 (same author and licence).

use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use std::sync::LazyLock;

use meta::repo;
use regex::Regex;
use serde_yaml_ng::{Mapping, Value};

const RELEASE: &str = ".github/workflows/release.yaml";
const PUBLISH: &str = ".github/workflows/release-publish.yaml";
const GATE: &str = ".github/workflows/release-gate.yaml";
const FLATHUB: &str = ".github/workflows/flathub-check.yaml";
const STABLE_CHECK: &str = ".github/workflows/stable-check.yaml";
const TRUNK: &str = "main";
const VERSION_FILES: [&str; 4] = [
    "Cargo.toml",
    "Cargo.lock",
    "meson.build",
    "data/com.leinardi.Cautes.metainfo.xml.in.in",
];
const REUSABLE: &str = "leinardi/gh-reusable-workflows/.github/workflows/";

static PINNED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_./-]+@[0-9a-f]{40}$")
        .unwrap_or_else(|error| panic!("invalid pattern: {error}"))
});

/// The four release workflows and the stable check, parsed.
#[derive(Clone)]
struct Workflows {
    release: Value,
    publish: Value,
    gate: Value,
    flathub: Value,
    stable: Value,
}

fn parse(name: &str, content: &str) -> Value {
    serde_yaml_ng::from_str(content).unwrap_or_else(|error| panic!("parse {name}: {error}"))
}

fn workflows() -> Workflows {
    Workflows {
        release: parse(RELEASE, &repo::read(RELEASE)),
        publish: parse(PUBLISH, &repo::read(PUBLISH)),
        gate: parse(GATE, &repo::read(GATE)),
        flathub: parse(FLATHUB, &repo::read(FLATHUB)),
        stable: parse(STABLE_CHECK, &repo::read(STABLE_CHECK)),
    }
}

fn job<'doc>(workflow: &'doc Value, name: &str) -> &'doc Value {
    &workflow["jobs"][name]
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn words(value: &Value) -> BTreeSet<String> {
    text(value).split_whitespace().map(str::to_owned).collect()
}

fn needs(job: &Value) -> BTreeSet<String> {
    match &job["needs"] {
        Value::String(need) => BTreeSet::from([need.clone()]),
        Value::Sequence(needs) => needs
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::Mapping(_) | Value::Tagged(_) => {
            BTreeSet::new()
        }
    }
}

fn jobs(workflow: &Value) -> Vec<(String, &Value)> {
    workflow["jobs"]
        .as_mapping()
        .into_iter()
        .flatten()
        .filter_map(|(name, job)| Some((name.as_str()?.to_owned(), job)))
        .collect()
}

/// The version command, the allowed files and the publish paths agree, and name the four files.
fn version_problems(workflows: &Workflows) -> Vec<String> {
    let mut problems = Vec::new();
    let bump = &job(&workflows.release, "bump")["with"];
    let decide = &job(&workflows.publish, "decide")["with"];
    let want: BTreeSet<String> = VERSION_FILES
        .iter()
        .map(|file| (*file).to_owned())
        .collect();
    for (name, files) in [
        (
            "release.yaml bump allowed_files",
            words(&bump["allowed_files"]),
        ),
        (
            "release-publish.yaml decide allowed_files",
            words(&decide["allowed_files"]),
        ),
    ] {
        if files != want {
            problems.push(format!("{name} is {files:?}, not the four version files"));
        }
    }
    let paths: BTreeSet<String> = workflows.publish["on"]["push"]["paths"]
        .as_sequence()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    if paths != want {
        problems.push(format!(
            "release-publish.yaml runs on {paths:?}, not the four version files"
        ));
    }
    let branches = &workflows.publish["on"]["push"]["branches"];
    if branches.as_sequence().map(Vec::len) != Some(1) || text(&branches[0]) != TRUNK {
        problems.push(format!(
            "release-publish.yaml runs on pushes to {branches:?}, not {TRUNK}"
        ));
    }
    for (name, command) in [
        ("bump", &bump["version_command"]),
        ("decide", &decide["version_command"]),
    ] {
        if text(command) != "make -s release-version" {
            problems.push(format!("{name}'s version_command is {command:?}"));
        }
    }
    if !text(&bump["bump_command"]).starts_with("make release-bump VERSION=\"$RELEASE_VERSION\"") {
        problems.push(format!("bump_command is {:?}", bump["bump_command"]));
    }
    problems
}

/// Every reusable workflow of gh-reusable-workflows is pinned to one commit and given no
/// `base_branch`: they use the default branch when none is given, which is main, the trunk, and a
/// `base_branch` left over would bump, gate or tag another branch. Every action is pinned to a full
/// SHA.
fn pin_problems(workflows: &Workflows) -> Vec<String> {
    let mut problems = Vec::new();
    let mut commits = BTreeSet::new();
    for (file, workflow) in [
        (RELEASE, &workflows.release),
        (PUBLISH, &workflows.publish),
        (GATE, &workflows.gate),
        (FLATHUB, &workflows.flathub),
    ] {
        for (name, job) in jobs(workflow) {
            let called = text(&job["uses"]);
            if let Some(rest) = called.strip_prefix(REUSABLE) {
                commits.insert(rest.split('@').nth(1).unwrap_or_default().to_owned());
                if !job["with"]["base_branch"].is_null() {
                    problems.push(format!(
                        "{file} {name}: base_branch is {:?}: the default branch, {TRUNK}, is the trunk",
                        job["with"]["base_branch"]
                    ));
                }
            }
            if !called.is_empty() && !called.starts_with("./") && !PINNED.is_match(called) {
                problems.push(format!(
                    "{file} {name}: {called} is not pinned to a full SHA"
                ));
            }
            for step in job["steps"].as_sequence().into_iter().flatten() {
                let action = text(&step["uses"]);
                if !action.is_empty() && !PINNED.is_match(action) {
                    problems.push(format!(
                        "{file} {name}: {action} is not pinned to a full SHA"
                    ));
                }
            }
            if job["uses"].is_null() && job["timeout-minutes"].is_null() {
                problems.push(format!("{file} {name}: no timeout-minutes"));
            }
            if job["permissions"].is_null() {
                problems.push(format!("{file} {name}: no permissions"));
            }
        }
    }
    if commits.len() != 1 || commits.iter().any(|commit| commit.len() != 40) {
        problems.push(format!(
            "gh-reusable-workflows is called at {commits:?}, not one full SHA"
        ));
    }
    problems
}

/// A job's `needs` and `if`, for the order checks.
fn order(workflow: &Value, name: &str, want_needs: &[&str], want_if: &[&str]) -> Vec<String> {
    let job = job(workflow, name);
    let mut problems = Vec::new();
    if job.is_null() {
        return vec![format!("no {name} job")];
    }
    let have = needs(job);
    for need in want_needs {
        if !have.contains(*need) {
            problems.push(format!("{name} does not need {need}"));
        }
    }
    let condition = text(&job["if"]);
    for part in want_if {
        if !condition.contains(part) {
            problems.push(format!("{name}'s if ({condition:?}) lacks {part:?}"));
        }
    }
    problems
}

/// The publish run decides, then gates and checks the Flathub files, then merges the assets and
/// tags in that order; the dispatch checks the policy first, and its dry run gates and checks the
/// bumped tree.
fn order_problems(workflows: &Workflows) -> Vec<String> {
    let released = "needs.decide.outputs.release == 'true'";
    let publish = &workflows.publish;
    let release = &workflows.release;
    let mut problems = [
        order(publish, "gate", &["decide"], &[released]),
        order(publish, "flathub", &["decide"], &[released]),
        order(publish, "assets", &["gate", "flathub"], &[released]),
        order(publish, "publish", &["decide", "assets"], &[released]),
        order(release, "bump", &["policy"], &[]),
        order(release, "gate", &["bump"], &["inputs.dry_run"]),
        order(release, "flathub", &["bump"], &["inputs.dry_run"]),
    ]
    .concat();
    if !needs(job(release, "policy")).is_empty() {
        problems.push("release.yaml's policy job needs another job: it must run first".to_owned());
    }
    if text(&job(publish, "gate")["uses"]) != "./.github/workflows/release-gate.yaml"
        || text(&job(release, "gate")["uses"]) != "./.github/workflows/release-gate.yaml"
    {
        problems.push("the publish run and the dry run do not share release-gate.yaml".to_owned());
    }
    for name in ["gate", "flathub"] {
        if text(&job(release, name)["with"]["patch_artifact"]) != "version-bump-pr-patch" {
            problems.push(format!(
                "release.yaml's {name} does not build the bump's patch"
            ));
        }
    }
    for (name, workflow, tag) in [
        (
            "release-publish.yaml",
            publish,
            "${{ needs.decide.outputs.tag }}",
        ),
        ("release.yaml", release, "${{ needs.bump.outputs.tag }}"),
    ] {
        let flathub = job(workflow, "flathub");
        if text(&flathub["uses"]) != "./.github/workflows/flathub-check.yaml"
            || text(&flathub["with"]["tag"]) != tag
        {
            problems.push(format!(
                "{name}'s flathub job does not check the Flathub files of the release's tag"
            ));
        }
    }
    problems.extend(asset_problems(publish, &workflows.flathub));
    let given: Vec<&str> = job(publish, "flathub")["with"]
        .as_mapping()
        .into_iter()
        .flatten()
        .filter_map(|(key, _)| key.as_str())
        .collect();
    if given != ["tag"] {
        problems.push(format!(
            "release-publish.yaml's Flathub check takes {given:?}: the merge commit, as it is, \
             takes only the tag"
        ));
    }
    if text(&job(publish, "publish")["with"]["prerelease"])
        != "${{ startsWith(needs.decide.outputs.tag, 'v0.') }}"
    {
        problems.push("a 0.x release is not marked as a pre-release".to_owned());
    }
    problems
}

/// The three files the release attaches.
const ASSETS: [&str; 3] = [
    "flathub-payload.tar",
    "cautes-aarch64.flatpak",
    "cautes-x86_64.flatpak",
];

/// The release attaches the bundles and the Flathub payload: the merged artifact the publish job
/// names takes the per-architecture bundles and flathub-check's `flathub-files`, which holds the
/// payload, and the merged list is checked before the tag.
fn asset_problems(publish: &Value, flathub: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    let upload = job(flathub, "prepare")["steps"]
        .as_sequence()
        .into_iter()
        .flatten()
        .find(|step| text(&step["uses"]).starts_with("actions/upload-artifact@"));
    let uploads_payload = upload.is_some_and(|step| {
        text(&step["with"]["name"]) == "flathub-files"
            && text(&step["with"]["path"]) == "${{ env.FILES }}/flathub-payload.tar"
            && text(&step["with"]["if-no-files-found"]) == "error"
    });
    if !uploads_payload {
        problems.push(
            "flathub-check.yaml does not upload the Flathub payload as flathub-files".to_owned(),
        );
    }
    let checked = runs(job(publish, "assets"));
    if !ASSETS.iter().all(|asset| checked.contains(asset)) {
        problems.push("release-publish.yaml does not check the three release assets".to_owned());
    }
    let merge = job(publish, "assets")["steps"]
        .as_sequence()
        .into_iter()
        .flatten()
        .find(|step| text(&step["uses"]).starts_with("actions/upload-artifact/merge@"));
    let Some(merge) = merge else {
        return vec!["release-publish.yaml's assets job merges no artifact".to_owned()];
    };
    let name = text(&merge["with"]["name"]);
    if text(&job(publish, "publish")["with"]["artifact_name"]) != name || name.is_empty() {
        problems.push("the release does not attach the merged assets".to_owned());
    }
    if text(&merge["with"]["pattern"]) != "{cautes-bundle-*,flathub-files}" {
        problems.push(format!(
            "the release assets are {:?}, not the bundles and the Flathub payload",
            merge["with"]["pattern"]
        ));
    }
    problems
}

/// No release workflow reaches a secret or an environment, and the Flathub check writes nothing
/// outside its run: the Flathub pull request is opened with the maintainer's own login
/// (docs/internal/release.md, "The Flathub pull requests"). The check is a called workflow only, so
/// nothing dispatches it on its own.
fn token_problems(workflows: &Workflows) -> Vec<String> {
    let mut problems = Vec::new();
    for (file, workflow) in [
        (RELEASE, &workflows.release),
        (PUBLISH, &workflows.publish),
        (GATE, &workflows.gate),
        (FLATHUB, &workflows.flathub),
    ] {
        for (name, job) in jobs(workflow) {
            let rendered = serde_yaml_ng::to_string(job).unwrap_or_default();
            if rendered.contains("secrets.") || rendered.contains("secrets: inherit") {
                problems.push(format!("{file} {name}: it reaches a secret"));
            }
            if !job["environment"].is_null() {
                problems.push(format!("{file} {name}: it runs in an environment"));
            }
        }
    }
    for (name, job) in jobs(&workflows.flathub) {
        if job["permissions"] != parse("permissions", "contents: read") {
            problems.push(format!(
                "flathub-check.yaml {name}: its permissions are not contents: read"
            ));
        }
        let script = runs(job);
        if ["git push", "gh pr", "gh api"]
            .iter()
            .any(|write| script.contains(write))
        {
            problems.push(format!(
                "flathub-check.yaml {name}: it pushes or opens something"
            ));
        }
        let lints = job["steps"]
            .as_sequence()
            .into_iter()
            .flatten()
            .any(|step| {
                let run = text(&step["run"]);
                run.contains("flatpak-builder-lint manifest")
                    && !run.contains("|| true")
                    && step["continue-on-error"].is_null()
            });
        if name == "prepare" && !lints {
            problems.push("flathub-check.yaml does not lint the Flathub manifest".to_owned());
        }
    }
    let on = &workflows.flathub["on"];
    if on.as_mapping().map(Mapping::len) != Some(1) || on["workflow_call"].is_null() {
        problems.push("flathub-check.yaml runs on more than workflow_call".to_owned());
    }
    problems
}

/// One dispatch input: name, type, required, default (`~` for none), options.
type DispatchInput = (
    &'static str,
    &'static str,
    bool,
    &'static str,
    &'static [&'static str],
);

/// ci.yaml, which version-bump-pr dispatches on the bump branch.
const CI: &str = ".github/workflows/ci.yaml";

/// The dispatch inputs of each workflow dispatched with inputs: release.yaml for a release or a dry
/// run (`make release`, `make release-dry-run`), ci.yaml for the bump pull request's CI
/// (version-bump-pr), stable-check.yaml for the install of what Flathub publishes on stable.
const DISPATCH_INPUTS: &[(&str, &[DispatchInput])] = &[
    (
        RELEASE,
        &[
            ("version", "string", false, "", &[]),
            ("dry_run", "boolean", false, "true", &[]),
        ],
    ),
    (CI, &[("radix-sweep", "boolean", false, "false", &[])]),
    (STABLE_CHECK, &[("version", "string", true, "~", &[])]),
];

fn scalar(value: &Value) -> String {
    match value {
        Value::Null => "~".to_owned(),
        Value::Bool(flag) => flag.to_string(),
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Sequence(_) | Value::Mapping(_) | Value::Tagged(_) => "?".to_owned(),
    }
}

fn input_problems(workflows: &Workflows) -> Vec<String> {
    let mut problems = Vec::new();
    let ci = parse(CI, &repo::read(CI));
    for (file, want) in DISPATCH_INPUTS {
        let workflow = match *file {
            RELEASE => &workflows.release,
            CI => &ci,
            STABLE_CHECK => &workflows.stable,
            other => panic!("no dispatch inputs are checked for {other}"),
        };
        let inputs = &workflow["on"]["workflow_dispatch"]["inputs"];
        let names: Vec<&str> = inputs
            .as_mapping()
            .into_iter()
            .flatten()
            .filter_map(|(name, _)| name.as_str())
            .collect();
        let want_names: Vec<&str> = want.iter().map(|(name, ..)| *name).collect();
        if names != want_names {
            problems.push(format!(
                "{file}: the dispatch inputs are {names:?}, not {want_names:?}"
            ));
        }
        for (name, kind, required, default, options) in *want {
            let input = &inputs[*name];
            let have_options: Vec<String> = input["options"]
                .as_sequence()
                .into_iter()
                .flatten()
                .map(scalar)
                .collect();
            if scalar(&input["type"]) != *kind
                || input["required"].as_bool().unwrap_or(false) != *required
                || scalar(&input["default"]) != *default
                || have_options != options.to_vec()
            {
                problems.push(format!("{file}: the input {name} is not as documented"));
            }
        }
    }
    problems
}

/// The runs of a job's steps, joined.
fn runs(job: &Value) -> String {
    job["steps"]
        .as_sequence()
        .into_iter()
        .flatten()
        .filter_map(|step| step["run"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// A real run comes from the trunk only (release.yaml; the publish run is pushed there); the gate
/// builds the copy with the tests on and lints both the manifest and the repository.
fn guard_problems(workflows: &Workflows) -> Vec<String> {
    let mut problems = Vec::new();
    let policy = runs(job(&workflows.release, "policy"));
    if !policy.contains("[ \"$DRY_RUN\" != \"true\" ] && [ \"$REF\" != \"refs/heads/main\" ]") {
        problems.push("release.yaml's policy job lets a real run off the trunk".to_owned());
    }
    let build = job(&workflows.gate, "build");
    let gate_runs = runs(build);
    for (part, what) in [
        (
            r#". + {"run-tests": true, "config-opts": ((."config-opts" // []) + ["-Dengine_selftest=true", "-Dcargo_tests=false"])}"#,
            "turn the app module's tests and the engine self-test on, and cargo test off",
        ),
        (
            r#"["--env=CAUTES_ENGINE_SELFTEST_STRICT=1"]"#,
            "make the engine self-test strict",
        ),
        (
            r#"select(.name == "cautes:engine-selftest")] | length == 1 and .[0].result == "OK""#,
            "check that the engine self-test ran and passed",
        ),
    ] {
        if !gate_runs.contains(part) {
            problems.push(format!("the gate does not {what}"));
        }
    }
    let builds_copy = build["steps"]
        .as_sequence()
        .into_iter()
        .flatten()
        .any(|step| {
            text(&step["uses"]).starts_with("flatpak/flatpak-github-actions/flatpak-builder@")
                && text(&step["with"]["manifest-path"]) == "build-aux/com.leinardi.Cautes.gate.json"
                && step["with"]["run-tests"] == Value::Bool(true)
                && step["with"]["keep-build-dirs"] == Value::Bool(true)
                && step["with"]["cache"] == Value::Bool(false)
        });
    if !builds_copy {
        problems.push(
            "the gate does not build the copy with the tests on, uncached, its build directories kept"
                .to_owned(),
        );
    }
    if !gate_runs.contains("TRUNK_URL")
        || !build["steps"]
            .as_sequence()
            .into_iter()
            .flatten()
            .any(|step| {
                text(&step["if"]) == "github.ref != 'refs/heads/main'"
                    && text(&step["env"]["TRUNK_URL"])
                        == "https://raw.githubusercontent.com/leinardi/cautes/main/"
            })
    {
        problems
            .push("the gate does not point the screenshots at the commit off the trunk".to_owned());
    }
    for lint in [
        "flatpak-builder-lint manifest build-aux/com.leinardi.Cautes.json",
        "flatpak-builder-lint repo repo",
    ] {
        if !gate_runs.contains(lint) {
            problems.push(format!("the gate does not run `{lint}`"));
        }
    }
    problems.extend(clean_build_problems(&workflows.flathub));
    problems
}

/// The Flathub check builds the payload on both architectures, after the payload is written, from
/// a clean directory with no checkout of Cautes, through a test copy whose app source has no tag and
/// is checked to be the only difference.
fn clean_build_problems(flathub: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    let build = job(flathub, "build");
    if !needs(build).contains("prepare") {
        problems.push("the Flathub check builds before it writes the payload".to_owned());
    }
    let arches: BTreeSet<&str> = build["strategy"]["matrix"]["include"]
        .as_sequence()
        .into_iter()
        .flatten()
        .filter_map(|entry| entry["arch"].as_str())
        .collect();
    if arches != BTreeSet::from(["aarch64", "x86_64"]) {
        problems.push(format!(
            "the Flathub check builds on {arches:?}, not x86_64 and aarch64"
        ));
    }
    let steps = build["steps"].as_sequence().cloned().unwrap_or_default();
    if steps
        .iter()
        .any(|step| text(&step["uses"]).starts_with("actions/checkout@"))
    {
        problems.push("the Flathub check's build has a checkout of Cautes".to_owned());
    }
    let script = runs(build);
    for (part, what) in [
        (
            "tar --extract --file=_flatpak/flathub-files/flathub-payload.tar",
            "unpack the payload",
        ),
        (
            r#"(.[0] | has(\"tag\") | not)"#,
            "check that the test copy's app source has no tag",
        ),
        (
            r#"cmp -s <(jq -S "$strip" "$clean/$APP_ID.json") <(jq -S "$strip" "$clean/$APP_ID.test.json")"#,
            "check that the test copy differs only in the app source",
        ),
        (r#""$APP_ID.test.json""#, "build the test copy"),
    ] {
        if !script.contains(part) {
            problems.push(format!("the Flathub check does not {what}"));
        }
    }
    let clean = steps.iter().any(|step| {
        text(&step["working-directory"]) == "_flatpak/flathub-clean"
            && text(&step["run"]).contains("flatpak-builder ")
    });
    if !clean {
        problems.push("the Flathub check does not build in the clean directory".to_owned());
    }
    problems
}

fn all_problems(workflows: &Workflows) -> Vec<String> {
    [
        version_problems(workflows),
        pin_problems(workflows),
        order_problems(workflows),
        token_problems(workflows),
        input_problems(workflows),
        guard_problems(workflows),
        stable_problems(&workflows.stable),
        diff_step_problems(&workflows.flathub),
    ]
    .concat()
}

#[test]
fn the_release_workflows_hold_together() {
    let problems = all_problems(&workflows());
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Replaces the value at `path` (the workflow's short name, then its keys) with `value`.
fn set(workflows: &mut Workflows, path: &[&str], value: Value) {
    let (file, keys) = path
        .split_first()
        .unwrap_or_else(|| panic!("an empty path"));
    let mut target = match *file {
        "release" => &mut workflows.release,
        "publish" => &mut workflows.publish,
        "gate" => &mut workflows.gate,
        "flathub" => &mut workflows.flathub,
        "stable" => &mut workflows.stable,
        other => panic!("no workflow {other}"),
    };
    for key in keys {
        target = &mut target[*key];
    }
    *target = value;
}

/// A path in the workflows, and the value that breaks a rule when put there.
type Break = (&'static str, Vec<&'static str>, Value);

/// Breaks of the consistency rules: values, names and pins.
fn value_breaks() -> Vec<Break> {
    let other_commit = format!("{REUSABLE}release-on-merge.yaml@{}", "1".repeat(40));
    vec![
        (
            "allowed_files drift",
            vec!["publish", "jobs", "decide", "with", "allowed_files"],
            "Cargo.toml".into(),
        ),
        (
            "version_command drift",
            vec!["release", "jobs", "bump", "with", "version_command"],
            "cat VERSION".into(),
        ),
        (
            "a publish path missing",
            vec!["publish", "on", "push", "paths"],
            Value::Sequence(vec!["Cargo.toml".into()]),
        ),
        (
            "the bump on the old trunk",
            vec!["release", "jobs", "bump", "with", "base_branch"],
            "rust-rewrite".into(),
        ),
        (
            "the decision on another branch",
            vec!["publish", "jobs", "decide", "with", "base_branch"],
            "rust-rewrite".into(),
        ),
        (
            "the tag on another branch",
            vec!["publish", "jobs", "publish", "with", "base_branch"],
            "master".into(),
        ),
        (
            "the publish run on the old trunk",
            vec!["publish", "on", "push", "branches"],
            parse("branches", "[rust-rewrite]"),
        ),
        (
            "another reusable commit",
            vec!["publish", "jobs", "decide", "uses"],
            other_commit.into(),
        ),
        (
            "an action on a tag",
            vec!["gate", "jobs", "bundles", "steps"],
            parse("step", "- uses: actions/upload-artifact/merge@v7"),
        ),
        (
            "the tag before the gate",
            vec!["publish", "jobs", "publish", "needs"],
            "decide".into(),
        ),
        (
            "the dry run gates the unbumped tree",
            vec!["release", "jobs", "gate", "with"],
            Value::Null,
        ),
        (
            "a real run by default",
            vec![
                "release",
                "on",
                "workflow_dispatch",
                "inputs",
                "dry_run",
                "default",
            ],
            false.into(),
        ),
        (
            "no pre-release for 0.x",
            vec!["publish", "jobs", "publish", "with", "prerelease"],
            false.into(),
        ),
        (
            "no timeout",
            vec!["gate", "jobs", "build", "timeout-minutes"],
            Value::Null,
        ),
    ]
}

/// flathub-check's prepare steps, each passed through `change`.
fn prepare_steps(change: &dyn Fn(&mut Value)) -> Value {
    let mut steps = job(&workflows().flathub, "prepare")["steps"].clone();
    for step in steps.as_sequence_mut().into_iter().flatten() {
        change(step);
    }
    steps
}

/// Breaks of the Flathub file rules: the release without the Flathub files, or a Flathub check
/// that skips its lint.
fn flathub_breaks() -> Vec<Break> {
    vec![
        (
            "the tag before the Flathub check",
            vec!["publish", "jobs", "assets", "needs"],
            parse("needs", "[decide, gate]"),
        ),
        (
            "the bundles only",
            vec!["publish", "jobs", "publish", "with", "artifact_name"],
            "cautes-bundles".into(),
        ),
        (
            "the Flathub files left out",
            vec!["publish", "jobs", "assets", "steps"],
            parse(
                "steps",
                "- uses: actions/upload-artifact/merge@cf430e030ddbb5b0abf93d22962f4752f3646cd9\n  \
                 with: {name: release-assets, pattern: cautes-bundle-*}",
            ),
        ),
        (
            "the Flathub check of another tag",
            vec!["release", "jobs", "flathub", "with", "tag"],
            "v0.0.0".into(),
        ),
        (
            "the Flathub payload renamed",
            vec!["flathub", "jobs", "prepare", "steps"],
            prepare_steps(&|step| {
                if text(&step["name"]) == "Upload the Flathub payload" {
                    step["with"]["name"] = "flathub".into();
                }
            }),
        ),
        (
            "the manifest uploaded instead of the payload",
            vec!["flathub", "jobs", "prepare", "steps"],
            prepare_steps(&|step| {
                if text(&step["name"]) == "Upload the Flathub payload" {
                    step["with"]["path"] = "${{ env.PAYLOAD }}/${{ env.APP_ID }}.json".into();
                }
            }),
        ),
        (
            "a lint that cannot fail",
            vec!["flathub", "jobs", "prepare", "steps"],
            prepare_steps(&|step| {
                if text(&step["name"]) == "Lint the Flathub manifest" {
                    step["continue-on-error"] = true.into();
                }
            }),
        ),
        (
            "a lint that ignores its status",
            vec!["flathub", "jobs", "prepare", "steps"],
            prepare_steps(&|step| {
                if text(&step["name"]) == "Lint the Flathub manifest" {
                    let run = format!("{} || true", text(&step["run"]));
                    step["run"] = run.into();
                }
            }),
        ),
        (
            "the asset list unchecked",
            vec!["publish", "jobs", "assets", "steps"],
            Value::Sequence(
                job(&workflows().publish, "assets")["steps"]
                    .as_sequence()
                    .into_iter()
                    .flatten()
                    .filter(|step| text(&step["name"]) != "Check the release assets")
                    .cloned()
                    .collect(),
            ),
        ),
        (
            "the bump's patch on the publish run",
            vec!["publish", "jobs", "flathub", "with", "patch_artifact"],
            "version-bump-pr-patch".into(),
        ),
    ]
}

/// Breaks of the no-token rules (a secret, an environment or write access anywhere, and a
/// dispatchable Flathub check), and a Flathub check with no lint step at all.
fn token_breaks() -> Vec<Break> {
    vec![
        (
            "a token in the Flathub check",
            vec!["flathub", "jobs", "prepare", "env"],
            parse("env", "T: ${{ secrets.FLATHUB_TOKEN }}"),
        ),
        (
            "an environment on the publish",
            vec!["publish", "jobs", "assets", "environment"],
            "release".into(),
        ),
        (
            "inherited secrets",
            vec!["publish", "jobs", "flathub", "secrets"],
            "inherit".into(),
        ),
        (
            "write access in the Flathub check",
            vec!["flathub", "jobs", "prepare", "permissions"],
            parse("permissions", "contents: write"),
        ),
        (
            "a dispatchable Flathub check",
            vec!["flathub", "on", "workflow_dispatch"],
            Value::Mapping(Mapping::new()),
        ),
        (
            "no lint of the Flathub manifest",
            vec!["flathub", "jobs", "prepare", "steps"],
            Value::Sequence(Vec::new()),
        ),
    ]
}

/// Breaks of the guards: a real run off the trunk, the gate without its tests or linters.
fn guard_breaks() -> Vec<Break> {
    let gate_steps = |drop: &str| {
        let steps = job(&workflows().gate, "build")["steps"].clone();
        Value::Sequence(
            steps
                .as_sequence()
                .into_iter()
                .flatten()
                .filter(|step| !text(&step["name"]).starts_with(drop))
                .cloned()
                .collect(),
        )
    };
    let without_first_step = |name: &str| {
        let workflows = workflows();
        let steps = job(&workflows.release, name)["steps"]
            .as_sequence()
            .cloned()
            .unwrap_or_default();
        Value::Sequence(steps.into_iter().skip(1).collect())
    };
    vec![
        (
            "a real release off the trunk",
            vec!["release", "jobs", "policy", "steps"],
            without_first_step("policy"),
        ),
        (
            "the gate without its tests",
            vec!["gate", "jobs", "build", "steps"],
            gate_steps("Write the gate manifest"),
        ),
        (
            "the gate without the linters",
            vec!["gate", "jobs", "build", "steps"],
            gate_steps("Lint the manifest"),
        ),
        (
            "the screenshots on the trunk in a dry run",
            vec!["gate", "jobs", "build", "steps"],
            gate_steps("Point the screenshots"),
        ),
        (
            "the gate without the self-test check",
            vec!["gate", "jobs", "build", "steps"],
            gate_steps("Check that the engine self-test"),
        ),
        (
            "the gate from the cache",
            vec!["gate", "jobs", "build", "steps"],
            gate_build_with("cache", &true.into()),
        ),
        (
            "the gate without its build directories",
            vec!["gate", "jobs", "build", "steps"],
            gate_build_with("keep-build-dirs", &false.into()),
        ),
        (
            "the Flathub check built on x86_64 only",
            vec!["flathub", "jobs", "build", "strategy", "matrix", "include"],
            parse("include", "[{arch: x86_64, runner: ubuntu-26.04}]"),
        ),
        (
            "the Flathub check built from a checkout",
            vec!["flathub", "jobs", "build", "steps"],
            {
                let mut steps = job(&workflows().flathub, "build")["steps"].clone();
                if let Some(steps) = steps.as_sequence_mut() {
                    steps.insert(
                        0,
                        parse(
                            "step",
                            "uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1",
                        ),
                    );
                }
                steps
            },
        ),
        (
            "the Flathub check built before the payload",
            vec!["flathub", "jobs", "build", "needs"],
            Value::Null,
        ),
        (
            "the Flathub check built outside the clean directory",
            vec!["flathub", "jobs", "build", "steps"],
            {
                let mut steps = job(&workflows().flathub, "build")["steps"].clone();
                for step in steps.as_sequence_mut().into_iter().flatten() {
                    if !step["working-directory"].is_null() {
                        step["working-directory"] = ".".into();
                    }
                }
                steps
            },
        ),
    ]
}

/// The gate's build steps with `key` of the flatpak-builder action set to `value`.
fn gate_build_with(key: &str, value: &Value) -> Value {
    let mut steps = job(&workflows().gate, "build")["steps"].clone();
    for step in steps.as_sequence_mut().into_iter().flatten() {
        if text(&step["uses"]).starts_with("flatpak/flatpak-github-actions/flatpak-builder@") {
            step["with"][key] = value.clone();
        }
    }
    steps
}

/// The steps of `job` in `workflow`, each passed through `change`.
fn steps_with(workflow: &Value, job_name: &str, change: &dyn Fn(&mut Value)) -> Value {
    let mut steps = job(workflow, job_name)["steps"].clone();
    for step in steps.as_sequence_mut().into_iter().flatten() {
        change(step);
    }
    steps
}

/// `run` with `from` replaced by `to`; panics when `from` is not there, so a break whose anchor
/// went away is noticed instead of breaking nothing.
fn replaced(run: &str, from: &str, to: &str) -> String {
    assert!(
        run.contains(from),
        "the break's anchor {from:?} is not in:\n{run}"
    );
    run.replace(from, to)
}

/// Breaks of the trunk: the guards and the screenshot mirror on the old trunk.
fn trunk_breaks() -> Vec<Break> {
    let workflows = workflows();
    vec![
        (
            "a real release from the old trunk",
            vec!["release", "jobs", "policy", "steps"],
            steps_with(&workflows.release, "policy", &|step| {
                if let Some(run) = step["run"].as_str()
                    && run.contains("refs/heads/")
                {
                    step["run"] =
                        replaced(run, "refs/heads/main", "refs/heads/rust-rewrite").into();
                }
            }),
        ),
        (
            "the screenshots mirrored on the trunk",
            vec!["gate", "jobs", "build", "steps"],
            steps_with(&workflows.gate, "build", &|step| {
                if text(&step["name"]).starts_with("Point the screenshots") {
                    step["if"] = "github.ref != 'refs/heads/rust-rewrite'".into();
                }
            }),
        ),
        (
            "the screenshots looked for on the old trunk",
            vec!["gate", "jobs", "build", "steps"],
            steps_with(&workflows.gate, "build", &|step| {
                if text(&step["name"]).starts_with("Point the screenshots") {
                    step["env"]["TRUNK_URL"] =
                        "https://raw.githubusercontent.com/leinardi/cautes/rust-rewrite/".into();
                }
            }),
        ),
    ]
}

/// The stable check installs what Flathub publishes on stable, at the version it is given.
fn stable_problems(stable: &Value) -> Vec<String> {
    let installs = jobs(stable).iter().any(|(_, job)| {
        job["steps"]
            .as_sequence()
            .into_iter()
            .flatten()
            .any(|step| {
                text(&step["run"]) == r#"scripts/smoke-test.sh --stable "$VERSION""#
                    && text(&step["env"]["VERSION"]) == "${{ inputs.version }}"
            })
    });
    if installs {
        Vec::new()
    } else {
        vec![
            "stable-check.yaml does not run scripts/smoke-test.sh --stable with the version given"
                .to_owned(),
        ]
    }
}

/// Breaks of the stable check: the old beta install, or a version that may be left out.
fn stable_breaks() -> Vec<Break> {
    let workflows = workflows();
    vec![
        (
            "the beta installed instead of stable",
            vec!["stable", "jobs", "install", "steps"],
            steps_with(&workflows.stable, "install", &|step| {
                if let Some(run) = step["run"].as_str() {
                    step["run"] = replaced(run, "--stable", "--beta").into();
                }
            }),
        ),
        (
            "an optional version",
            vec![
                "stable",
                "on",
                "workflow_dispatch",
                "inputs",
                "version",
                "required",
            ],
            false.into(),
        ),
    ]
}

/// The name of flathub-check's diff step.
const DIFF_STEP: &str = "Diff against the Flathub branch";
/// The marker the diff step and scripts/flathub-release.sh look for, relative to the checkout.
const FIRST_SUBMISSION: &str = "build-aux/flathub/first-submission";

/// Stands in for git on PATH: logs its arguments; a clone fails as on a repository that does not
/// exist.
const STUB_GIT: &str = r#"#!/usr/bin/env bash
echo "git $*" >>"${STUB_LOG:?}"
if [[ "$1" == clone ]]; then
	echo "fatal: repository '${*: -2:1}' not found" >&2
	exit 128
fi
"#;

/// What a run of the diff step did.
struct DiffRun {
    success: bool,
    /// The stub git's calls, one `git ARGS` line each.
    git: Vec<String>,
    summary: String,
    output: String,
}

/// Runs the diff step's script with bash as the runner would, in a temporary checkout that has the
/// first-submission marker or not, for `tag`: the workflow's and the step's env (the tag input
/// replaced by `tag`), a step summary file and the stub git first on PATH. None when the step is
/// missing.
fn run_diff_step(flathub: &Value, tag: &str, marker: bool) -> Option<DiffRun> {
    let step = job(flathub, "prepare")["steps"]
        .as_sequence()
        .into_iter()
        .flatten()
        .find(|step| text(&step["name"]) == DIFF_STEP)?;
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("temporary dir: {error}"));
    let path = |relative: &str| dir.path().join(relative);
    let work = path("work");
    fs::create_dir_all(path("bin")).unwrap_or_else(|error| panic!("bin: {error}"));
    fs::create_dir_all(&work).unwrap_or_else(|error| panic!("work: {error}"));
    if marker {
        let file = work.join(FIRST_SUBMISSION);
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent).unwrap_or_else(|error| panic!("{error}"));
        }
        fs::write(&file, repo::read(FIRST_SUBMISSION))
            .unwrap_or_else(|error| panic!("{}: {error}", file.display()));
    }
    let git = path("bin/git");
    fs::write(&git, STUB_GIT).unwrap_or_else(|error| panic!("write the stub git: {error}"));
    fs::set_permissions(&git, fs::Permissions::from_mode(0o755))
        .unwrap_or_else(|error| panic!("make the stub git executable: {error}"));
    let script = path("step.sh");
    fs::write(&script, text(&step["run"])).unwrap_or_else(|error| panic!("step.sh: {error}"));

    let mut command = Command::new("bash");
    command
        .args(["--noprofile", "--norc", "-e"])
        .arg(&script)
        .current_dir(&work);
    for env in [&flathub["env"], &step["env"]] {
        for (key, value) in env.as_mapping().into_iter().flatten() {
            let (Some(key), Some(value)) = (key.as_str(), value.as_str()) else {
                continue;
            };
            command.env(key, value.replace("${{ inputs.tag }}", tag));
        }
    }
    let log = path("git.log");
    let summary = path("summary.md");
    command
        .env("STUB_LOG", &log)
        .env("GITHUB_STEP_SUMMARY", &summary)
        .env(
            "PATH",
            format!(
                "{}:{}",
                path("bin").display(),
                std::env::var("PATH").unwrap_or_default()
            ),
        );
    let output = command
        .output()
        .unwrap_or_else(|error| panic!("bash: {error}"));
    Some(DiffRun {
        success: output.status.success(),
        git: fs::read_to_string(&log)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect(),
        summary: fs::read_to_string(&summary).unwrap_or_default(),
        output: format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ),
    })
}

/// While build-aux/flathub/first-submission is committed, the diff step skips the diff without a
/// look at Flathub, for 1.0.0 and for a 1.0.1 made while Flathub reviews the submission, and says
/// so in the summary. Without it the step clones Flathub's master, and a repository it cannot
/// reach fails it.
fn diff_step_problems(flathub: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    for tag in ["v1.0.0", "v1.0.1"] {
        let Some(run) = run_diff_step(flathub, tag, true) else {
            return vec![format!("flathub-check.yaml has no step {DIFF_STEP:?}")];
        };
        if !run.success || !run.git.is_empty() {
            problems.push(format!(
                "the diff step, {tag} with the first-submission marker: exit {}, git {:?}, want \
                 exit 0 and no git:\n{}",
                if run.success { "0" } else { "non-zero" },
                run.git,
                run.output
            ));
        }
        if !run.summary.contains("First submission") {
            problems.push(format!(
                "the diff step, {tag} with the first-submission marker: the summary does not say \
                 the diff was skipped:\n{}",
                run.summary
            ));
        }
    }
    let Some(run) = run_diff_step(flathub, "v1.1.0", false) else {
        return problems;
    };
    if run.success {
        problems.push(format!(
            "the diff step, v1.1.0 without the marker: an unreachable Flathub repository passed:\n{}",
            run.output
        ));
    }
    let clones_master = run.git.iter().any(|call| {
        call.starts_with("git clone ")
            && call.contains("--branch master ")
            && call.contains("https://github.com/flathub/com.leinardi.Cautes.git")
    });
    if !clones_master {
        problems.push(format!(
            "the diff step, v1.1.0 without the marker: it does not clone Flathub's master: {:?}",
            run.git
        ));
    }
    problems
}

/// Breaks of the diff step: the marker ignored or looked for elsewhere, the diff skipped always, an
/// unreachable repository let through, another branch diffed.
fn diff_breaks() -> Vec<Break> {
    let flathub = workflows().flathub;
    let diff_step = |change: &dyn Fn(&mut Value)| {
        steps_with(&flathub, "prepare", &|step| {
            if text(&step["name"]) == DIFF_STEP {
                change(step);
            }
        })
    };
    let run_replaced = |from: &'static str, to: &'static str| {
        diff_step(&move |step: &mut Value| {
            let run = replaced(text(&step["run"]), from, to);
            step["run"] = run.into();
        })
    };
    let path = vec!["flathub", "jobs", "prepare", "steps"];
    vec![
        (
            "the diff not skipped for the first submission",
            path.clone(),
            run_replaced(r#"if [ -f "$MARKER" ]; then"#, "if false; then"),
        ),
        (
            "the diff always skipped",
            path.clone(),
            run_replaced(r#"if [ -f "$MARKER" ]; then"#, "if true; then"),
        ),
        (
            "the marker looked for elsewhere",
            path.clone(),
            diff_step(&|step| {
                step["env"]["MARKER"] = "build-aux/flathub/first-pr".into();
            }),
        ),
        (
            "an unreachable repository let through",
            path.clone(),
            run_replaced(
                r#"git clone --quiet --depth 1 --branch "$branch" "$url" "$BRANCH_DIR""#,
                r#"git clone --quiet --depth 1 --branch "$branch" "$url" "$BRANCH_DIR" || exit 0"#,
            ),
        ),
        (
            "the diff against beta",
            path.clone(),
            run_replaced("branch=master", "branch=beta"),
        ),
        (
            "no diff step",
            path,
            Value::Sequence(
                job(&flathub, "prepare")["steps"]
                    .as_sequence()
                    .into_iter()
                    .flatten()
                    .filter(|step| text(&step["name"]) != DIFF_STEP)
                    .cloned()
                    .collect(),
            ),
        ),
    ]
}

/// The diff step, run against a stub git: with the marker it exits 0 without a look at Flathub
/// (v1.0.0, and a review-driven v1.0.1); without it an unreachable repository fails it (v1.1.0).
#[test]
fn the_flathub_diff_is_skipped_only_for_the_first_submission() {
    let problems = diff_step_problems(&workflows().flathub);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Each mutation breaks one rule, and the checks see it.
#[test]
fn the_checks_catch_each_break() {
    let good = workflows();
    for (name, path, value) in value_breaks()
        .into_iter()
        .chain(flathub_breaks())
        .chain(token_breaks())
        .chain(guard_breaks())
        .chain(trunk_breaks())
        .chain(stable_breaks())
        .chain(diff_breaks())
    {
        let mut broken = good.clone();
        set(&mut broken, &path, value);
        assert!(!all_problems(&broken).is_empty(), "{name}: not caught");
    }
}

/// Every screenshot of the metainfo is under the trunk URL the gate rewrites off the trunk, so a
/// dry run of a branch mirrors that branch's screenshots.
#[test]
fn the_screenshots_follow_the_trunk_url() {
    let metainfo = repo::read("data/com.leinardi.Cautes.metainfo.xml.in.in");
    let images: Vec<&str> = metainfo
        .lines()
        .filter_map(|line| {
            line.trim()
                .strip_prefix("<image>")?
                .strip_suffix("</image>")
        })
        .collect();
    assert!(!images.is_empty(), "the metainfo lists no screenshots");
    let trunk = "https://raw.githubusercontent.com/leinardi/cautes/main/data/screenshots/";
    for image in images {
        assert!(image.starts_with(trunk), "{image} is not under {trunk}");
    }
}
