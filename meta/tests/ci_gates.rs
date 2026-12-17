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
// Adapted from swarm-device-access/meta/tests/ci_gates.rs at 4cd31c4, originally
// Apache-2.0-licensed, Copyright (c) 2026 Roberto Leinardi

//! Every CI gate is required: each job of ci.yaml that is a gate rather than an annotation is
//! needed by `ci-result`, the one required check, and `pre-commit-all` skips only the hooks that
//! needed jobs run instead. The cargo-test hook is split between two jobs, and together they test
//! every workspace member.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use meta::repo;
use regex::Regex;
use serde_yaml_ng::Value;

const CI_WORKFLOW: &str = ".github/workflows/ci.yaml";
const RESULT_JOB: &str = "ci-result";
const PRE_COMMIT_JOB: &str = "pre-commit-all";
const SDK_JOB: &str = "sdk-checks";
const META_JOB: &str = "meta";
const FLATPAK_JOB: &str = "flatpak";
const FLATPAK_BUILDER_ACTION: &str = "flatpak/flatpak-github-actions/flatpak-builder";
const MESON_TESTS: &str = "src/meson.build";

/// The `test('cargo-test', ...)` call of src/meson.build, up to its closing parenthesis.
static MESON_CARGO_TEST: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?s)\btest\(\s*'cargo-test',(.*?)\n[ \t]*\)")
        .unwrap_or_else(|error| panic!("invalid pattern: {error}"))
});
/// A `'-p', '<package>'` pair of a Meson argument list.
static MESON_PACKAGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"'(?:-p|--package)',\s*'([^']+)'")
        .unwrap_or_else(|error| panic!("invalid pattern: {error}"))
});

/// For each hook `pre-commit-all` may skip, the ci.yaml jobs that run it instead. A skip is only
/// safe when every one of those jobs exists and `ci-result` needs it.
///
/// cargo-test runs `cargo test --workspace` locally, but CI cannot run it in one place: cautes needs
/// GTK 4 and libadwaita, which only the GNOME SDK has, so it is tested with engine, machine and
/// ramtest by the meson test of the flatpak job (src/meson.build's cargo-test); the meta-tests read the git checkout,
/// which a Flatpak build lacks, so they run in the meta job on the bare runner.
/// `cargo_test_jobs_cover_the_workspace` checks that the packages the two test are, together,
/// every workspace member.
const SKIPPED_HOOK_RUNNERS: &[(&str, &[&str])] = &[
    ("cargo-clippy", &[SDK_JOB]),
    ("cargo-test", &[FLATPAK_JOB, META_JOB]),
    ("cargo-deny", &["deny"]),
    ("blueprint-format", &[SDK_JOB]),
    ("meson-format", &[SDK_JOB]),
    ("flatpak-builder-lint", &["flatpak"]),
];

/// For each hook `pre-commit-all` skips, the job that runs it instead and what that job must run:
/// a fragment of one of its `run` lines, or the action one of its steps uses. Each is the hook's
/// own command (.pre-commit-config.yaml), so a job that drops the line no longer stands in for
/// the hook. cargo-test is split between two jobs and checked by
/// `cargo_test_jobs_cover_the_workspace` instead.
const SKIPPED_HOOK_COMMANDS: &[(&str, &str, &str)] = &[
    (
        "cargo-clippy",
        SDK_JOB,
        "cargo clippy --workspace --all-targets --all-features --locked -- -D warnings",
    ),
    ("cargo-deny", "deny", "EmbarkStudios/cargo-deny-action"),
    ("blueprint-format", SDK_JOB, "blueprint-compiler format "),
    ("meson-format", SDK_JOB, "meson format --check-diff "),
    (
        "flatpak-builder-lint",
        FLATPAK_JOB,
        "make flatpak-lint-manifest",
    ),
];

/// The condition of a job that runs only when the workflow is started by hand, to make something
/// (the aarch64 capture of the machine crate) rather than to judge a change: it never runs on a
/// pull request or a push, so `ci-result` does not need it. Only this exact condition counts.
const DISPATCH_ONLY: &str = "github.event_name == 'workflow_dispatch'";

/// The jobs that only post review comments on a pull request; `ci-result` does not need them,
/// because `pre-commit-all` runs the same hooks on every file.
const ANNOTATE_ONLY_JOBS: [&str; 5] = [
    "actionlint",
    "pre-commit-hooks",
    "markdownlint",
    "shellcheck",
    "yamllint",
];

/// One job of the workflow: the jobs it needs, the `SKIP` value of each of its steps, the shell
/// its steps run, and whether a flatpak-builder step runs the manifest's tests.
#[derive(Debug, Default)]
struct Job {
    needs: Vec<String>,
    /// Its `if`, when it is a string.
    condition: Option<String>,
    skips: Vec<String>,
    runs: Vec<String>,
    /// The actions the steps use, without their `@ref`.
    uses: Vec<String>,
    runs_flatpak_tests: bool,
}

/// The part of ci.yaml these checks read, by job name.
fn parse_ci(content: &str) -> BTreeMap<String, Job> {
    let document: Value = serde_yaml_ng::from_str(content)
        .unwrap_or_else(|error| panic!("parse the CI workflow: {error}"));
    let Some(jobs) = document.get("jobs").and_then(Value::as_mapping) else {
        return BTreeMap::new();
    };
    jobs.iter()
        .filter_map(|(name, job)| {
            let needs = match job.get("needs") {
                Some(Value::String(need)) => vec![need.clone()],
                Some(Value::Sequence(needs)) => needs
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect(),
                Some(
                    Value::Null
                    | Value::Bool(_)
                    | Value::Number(_)
                    | Value::Mapping(_)
                    | Value::Tagged(_),
                )
                | None => Vec::new(),
            };
            let steps: &[Value] = job
                .get("steps")
                .and_then(Value::as_sequence)
                .map_or(&[], Vec::as_slice);
            let skips = steps
                .iter()
                .filter_map(|step| step.get("env")?.get("SKIP")?.as_str())
                .map(str::to_owned)
                .collect();
            let runs = steps
                .iter()
                .filter_map(|step| step.get("run")?.as_str())
                .map(str::to_owned)
                .collect();
            let uses = steps
                .iter()
                .filter_map(|step| step.get("uses")?.as_str()?.split('@').next())
                .map(str::to_owned)
                .collect();
            let runs_flatpak_tests = steps.iter().any(|step| {
                let action = step.get("uses").and_then(Value::as_str).unwrap_or_default();
                let run_tests = step.get("with").and_then(|with| with.get("run-tests"));
                action.split('@').next() == Some(FLATPAK_BUILDER_ACTION)
                    && matches!(run_tests, Some(Value::Bool(true)))
            });
            let condition = job.get("if").and_then(Value::as_str).map(str::to_owned);
            Some((
                name.as_str()?.to_owned(),
                Job {
                    needs,
                    condition,
                    skips,
                    runs,
                    uses,
                    runs_flatpak_tests,
                },
            ))
        })
        .collect()
}

/// Every gate job `ci-result` does not need: every job but the annotations and the dispatch-only
/// ones.
fn ci_result_problems(jobs: &BTreeMap<String, Job>) -> Vec<String> {
    let Some(result) = jobs.get(RESULT_JOB) else {
        return vec![format!("the CI workflow has no {RESULT_JOB} job")];
    };
    jobs.iter()
        .filter(|(name, job)| {
            *name != RESULT_JOB
                && !ANNOTATE_ONLY_JOBS.contains(&name.as_str())
                && job.condition.as_deref() != Some(DISPATCH_ONLY)
        })
        .map(|(name, _)| name)
        .filter(|name| !result.needs.contains(name))
        .map(|name| format!("{RESULT_JOB} does not need the {name} job"))
        .collect()
}

/// Every hook `pre-commit-all` skips that is not a hook of `hooks` (the pre-commit
/// configuration), or is not run by jobs `ci-result` needs.
fn skip_problems(jobs: &BTreeMap<String, Job>, hooks: &str) -> Vec<String> {
    let Some(job) = jobs.get(PRE_COMMIT_JOB) else {
        return vec![format!("the CI workflow has no {PRE_COMMIT_JOB} job")];
    };
    let needed: &[String] = jobs
        .get(RESULT_JOB)
        .map_or(&[], |result| result.needs.as_slice());
    let mut problems = Vec::new();
    for hook in job.skips.iter().flat_map(|skip| skip.split(',')) {
        let hook = hook.trim();
        if hook.is_empty() {
            continue;
        }
        if !hooks.contains(&format!("- id: {hook}\n")) {
            problems.push(format!("{PRE_COMMIT_JOB} skips {hook}, which is no hook"));
            continue;
        }
        let Some((_, runners)) = SKIPPED_HOOK_RUNNERS
            .iter()
            .find(|(skipped, _)| *skipped == hook)
        else {
            problems.push(format!(
                "{PRE_COMMIT_JOB} skips {hook}, which no dedicated job is recorded to run"
            ));
            continue;
        };
        for runner in *runners {
            if !jobs.contains_key(*runner) {
                problems.push(format!(
                    "{PRE_COMMIT_JOB} skips {hook}, to be run by the {runner} job, which does \
                     not exist"
                ));
            } else if !needed.iter().any(|need| need == runner) {
                problems.push(format!(
                    "{PRE_COMMIT_JOB} skips {hook}, run by the {runner} job, which {RESULT_JOB} \
                     does not need"
                ));
            }
        }
    }
    problems
}

/// Every skipped hook whose job does not run the hook's command (`SKIPPED_HOOK_COMMANDS`).
fn command_problems(jobs: &BTreeMap<String, Job>) -> Vec<String> {
    let skipped: Vec<&str> = jobs
        .get(PRE_COMMIT_JOB)
        .map_or_else(Default::default, |job| {
            job.skips
                .iter()
                .flat_map(|skip| skip.split(','))
                .map(str::trim)
                .collect()
        });
    SKIPPED_HOOK_COMMANDS
        .iter()
        .filter(|(hook, _, _)| skipped.contains(hook))
        .filter(|(_, runner, command)| {
            !jobs.get(*runner).is_some_and(|job| {
                job.uses.iter().any(|action| action == command)
                    || job
                        .runs
                        .iter()
                        .flat_map(|run| run.lines())
                        .any(|line| line.contains(command))
            })
        })
        .map(|(hook, runner, command)| {
            format!("{PRE_COMMIT_JOB} skips {hook}, but the {runner} job does not run {command:?}")
        })
        .collect()
}

/// The packages the `cargo test` commands of `job` name with `-p`.
fn tested_packages(job: &Job) -> BTreeSet<String> {
    let mut packages = BTreeSet::new();
    for line in job.runs.iter().flat_map(|run| run.lines()) {
        let words: Vec<&str> = line.split_whitespace().collect();
        if !words.windows(2).any(|pair| pair == ["cargo", "test"]) {
            continue;
        }
        for pair in words.windows(2) {
            if pair[0] == "-p" || pair[0] == "--package" {
                packages.insert(pair[1].to_owned());
            }
        }
    }
    packages
}

/// The packages the cargo-test of src/meson.build (`meson_tests`) names with `-p`.
fn meson_tested_packages(meson_tests: &str) -> BTreeSet<String> {
    MESON_CARGO_TEST
        .captures(meson_tests)
        .and_then(|captures| captures.get(1))
        .map_or_else(Default::default, |arguments| {
            MESON_PACKAGE
                .captures_iter(arguments.as_str())
                .map(|captures| captures[1].to_owned())
                .collect()
        })
}

/// What is wrong with the split of cargo-test between the flatpak job's meson test, whose
/// cargo-test is in `meson_tests`, and the meta job: together they must test exactly `members`.
fn cargo_test_split_problems(
    jobs: &BTreeMap<String, Job>,
    meson_tests: &str,
    members: &BTreeSet<String>,
) -> Vec<String> {
    let mut tested = BTreeSet::new();
    let mut problems = Vec::new();
    match jobs.get(FLATPAK_JOB) {
        Some(job) if job.runs_flatpak_tests => {
            let packages = meson_tested_packages(meson_tests);
            if packages.is_empty() {
                problems.push(format!(
                    "{MESON_TESTS} has no cargo-test naming its packages with -p"
                ));
            }
            tested.extend(packages);
        }
        Some(_) => problems.push(format!(
            "the {FLATPAK_JOB} job has no {FLATPAK_BUILDER_ACTION} step with run-tests: true"
        )),
        None => problems.push(format!("the CI workflow has no {FLATPAK_JOB} job")),
    }
    match jobs.get(META_JOB) {
        Some(job) => {
            let packages = tested_packages(job);
            if packages.is_empty() {
                problems.push(format!(
                    "the {META_JOB} job runs no cargo test -p <package>"
                ));
            }
            tested.extend(packages);
        }
        None => problems.push(format!("the CI workflow has no {META_JOB} job")),
    }
    for missing in members.difference(&tested) {
        problems.push(format!(
            "no CI job runs the tests of the workspace member {missing}"
        ));
    }
    for unknown in tested.difference(members) {
        problems.push(format!("CI tests {unknown}, which is no workspace member"));
    }
    problems
}

/// The package names of the workspace members.
fn workspace_packages() -> BTreeSet<String> {
    let parse = |relative: &str| -> toml::Table {
        repo::read(relative)
            .parse()
            .unwrap_or_else(|error| panic!("parse {relative}: {error}"))
    };
    let root = parse("Cargo.toml");
    let members = root
        .get("workspace")
        .and_then(|workspace| workspace.get("members"))
        .and_then(toml::Value::as_array)
        .unwrap_or_else(|| panic!("the root Cargo.toml lists no workspace members"));
    members
        .iter()
        .map(|member| {
            let member = member
                .as_str()
                .unwrap_or_else(|| panic!("member {member} is not a path"));
            let manifest = parse(&format!("{member}/Cargo.toml"));
            manifest
                .get("package")
                .and_then(|package| package.get("name"))
                .and_then(toml::Value::as_str)
                .unwrap_or_else(|| panic!("{member}/Cargo.toml names no package"))
                .to_owned()
        })
        .collect()
}

/// Every job of ci.yaml that is a gate rather than an annotation is needed by `ci-result`, so a
/// new gate cannot fail without failing the pull request.
#[test]
fn ci_gates_are_required() {
    let problems = ci_result_problems(&parse_ci(&repo::read(CI_WORKFLOW)));
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// `pre-commit-all` runs every hook on every file except the ones in its `SKIP` list, and each of
/// those must be run by jobs `ci-result` needs.
#[test]
fn pre_commit_all_skips_only_hooks_run_elsewhere() {
    let jobs = parse_ci(&repo::read(CI_WORKFLOW));
    assert!(
        jobs.get(PRE_COMMIT_JOB)
            .is_some_and(|job| !job.skips.is_empty()),
        "{PRE_COMMIT_JOB} skips nothing; the check would pass on nothing"
    );
    let problems = skip_problems(&jobs, &repo::read(".pre-commit-config.yaml"));
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Each job that stands in for a skipped hook runs that hook's command, so dropping the command
/// from the job cannot leave the hook unrun.
#[test]
fn skipped_hooks_run_their_commands() {
    let jobs = parse_ci(&repo::read(CI_WORKFLOW));
    let problems = command_problems(&jobs);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    let skipped = jobs
        .get(PRE_COMMIT_JOB)
        .map_or_else(Default::default, |job| job.skips.join(","));
    for hook in skipped
        .split(',')
        .map(str::trim)
        .filter(|hook| *hook != "cargo-test")
    {
        assert!(
            SKIPPED_HOOK_COMMANDS
                .iter()
                .any(|(skipped, _, _)| *skipped == hook),
            "{PRE_COMMIT_JOB} skips {hook}, whose command is not recorded"
        );
    }
}

/// The negative control of the commands: each command removed from the workflow is a problem
/// naming its hook.
#[test]
fn skipped_hook_command_rules() {
    let workflow = repo::read(CI_WORKFLOW);
    for (hook, _, command) in SKIPPED_HOOK_COMMANDS {
        let broken = workflow.replace(command, "echo dropped");
        assert_ne!(broken, workflow, "the workflow has no {command:?}");
        let problems = command_problems(&parse_ci(&broken));
        assert!(
            problems.len() == 1 && problems[0].contains(hook),
            "{hook}: {problems:#?}"
        );
    }
}

/// The two jobs that share the cargo-test hook test every workspace member between them, so a new
/// member cannot fall out of CI.
#[test]
fn cargo_test_jobs_cover_the_workspace() {
    let members = workspace_packages();
    assert!(
        members.len() >= 3,
        "the workspace members were not read: {members:?}"
    );
    let problems = cargo_test_split_problems(
        &parse_ci(&repo::read(CI_WORKFLOW)),
        &repo::read(MESON_TESTS),
        &members,
    );
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The negative control of the three checks above.
#[test]
fn ci_structure_rules() {
    let jobs = parse_ci(
        "jobs:
  pre-commit-all:
    steps:
      - env:
          SKIP: cargo-test,cargo-clippy,unknown-hook,meson-format
  sdk-checks:
    steps:
      - run: cargo clippy --workspace -- -D warnings
  flatpak:
    steps:
      - uses: flatpak/flatpak-github-actions/flatpak-builder@0123456789abcdef0123456789abcdef01234567
        with:
          run-tests: true
  meta:
    steps:
      - run: cargo test --locked -p meta
  test:
    steps: []
  markdownlint:
    steps: []
  capture:
    if: github.event_name == 'workflow_dispatch'
    steps: []
  sneaky:
    if: github.event_name == 'workflow_dispatch' || true
    steps: []
  ci-result:
    needs: [pre-commit-all, sdk-checks, flatpak, test]
",
    );
    let hooks = "      - id: cargo-test\n      - id: cargo-clippy\n      - id: meson-format\n";

    // meta and sneaky are gates ci-result does not need; markdownlint only annotates, and capture
    // runs only when started by hand.
    let problems = ci_result_problems(&jobs);
    assert!(
        problems.len() == 2 && problems[0].contains("meta") && problems[1].contains("sneaky"),
        "want two problems naming meta and sneaky, got {problems:?}"
    );

    // cargo-test is run by flatpak and by meta, which ci-result does not need; cargo-clippy and
    // meson-format by sdk-checks, which it does; unknown-hook is not a hook at all.
    let problems = skip_problems(&jobs, hooks);
    assert_eq!(problems.len(), 2, "{problems:#?}");
    assert!(
        problems[0].contains("cargo-test") && problems[0].contains("the meta job"),
        "{problems:#?}"
    );

    // A flatpak-builder-lint skip with no flatpak job at all.
    let problems = skip_problems(
        &parse_ci(
            "jobs:\n  pre-commit-all:\n    steps:\n      - env:\n          SKIP: \
             flatpak-builder-lint\n  ci-result:\n    needs: [pre-commit-all]\n",
        ),
        "      - id: flatpak-builder-lint\n",
    );
    assert!(
        problems.len() == 1 && problems[0].contains("does not exist"),
        "{problems:#?}"
    );

    let problems = skip_problems(&parse_ci("jobs:\n  ci-result:\n    needs: []\n"), hooks);
    assert_eq!(
        problems.len(),
        1,
        "a workflow without pre-commit-all: {problems:?}"
    );
    let problems = ci_result_problems(&parse_ci("jobs:\n  test:\n    steps: []\n"));
    assert_eq!(
        problems.len(),
        1,
        "a workflow without ci-result: {problems:?}"
    );
}

/// The negative control of the cargo-test split: ramtest dropped from src/meson.build is tested by
/// neither job, a package that is no member is refused, and so are a flatpak job that skips the
/// tests and a meta job that runs none.
#[test]
fn cargo_test_split_rules() {
    let jobs = parse_ci(
        "jobs:
  flatpak:
    steps:
      - uses: flatpak/flatpak-github-actions/flatpak-builder@0123456789abcdef0123456789abcdef01234567
        with:
          run-tests: true
  meta:
    steps:
      - run: cargo test --locked -p meta
",
    );
    let members: BTreeSet<String> = ["engine", "cautes", "machine", "meta", "ramtest"]
        .map(str::to_owned)
        .into();
    let meson_tests = repo::read(MESON_TESTS);
    assert_eq!(
        meson_tested_packages(&meson_tests),
        ["engine", "cautes", "machine", "ramtest"]
            .map(str::to_owned)
            .into(),
        "{MESON_TESTS}'s cargo-test was not read"
    );
    assert_eq!(
        cargo_test_split_problems(&jobs, &meson_tests, &members),
        Vec::<String>::new()
    );
    // Edits inside the cargo-test block only: the cargo-build target above it names ramtest too.
    let in_cargo_test = |from: &str, to: &str| {
        let at = meson_tests
            .find("'cargo-test'")
            .expect("src/meson.build has a cargo-test");
        let (head, tail) = meson_tests.split_at(at);
        format!("{head}{}", tail.replacen(from, to, 1))
    };
    let without_ramtest = in_cargo_test("            '-p',\n            'ramtest',\n", "");
    assert_ne!(
        without_ramtest, meson_tests,
        "the sample is the file itself"
    );
    let problems = cargo_test_split_problems(&jobs, &without_ramtest, &members);
    assert!(
        problems.len() == 1 && problems[0].contains("ramtest"),
        "{problems:#?}"
    );
    let ghost = in_cargo_test(
        "            'ramtest',\n",
        "            'ramtest',\n            '-p',\n            'ghost',\n",
    );
    assert_ne!(ghost, meson_tests, "the sample is the file itself");
    let problems = cargo_test_split_problems(&jobs, &ghost, &members);
    assert!(
        problems.len() == 1 && problems[0].contains("ghost"),
        "{problems:#?}"
    );
    let no_tests = parse_ci(
        "jobs:\n  flatpak:\n    steps:\n      - uses: \
         flatpak/flatpak-github-actions/flatpak-builder@v6\n  meta:\n    steps:\n      - run: \
         cargo test -p meta\n",
    );
    let problems = cargo_test_split_problems(&no_tests, &meson_tests, &members);
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("run-tests: true")),
        "{problems:#?}"
    );
    let empty_meta = parse_ci(
        "jobs:\n  flatpak:\n    steps:\n      - uses: \
         flatpak/flatpak-github-actions/flatpak-builder@v6\n        with:\n          run-tests: \
         true\n  meta:\n    steps:\n      - run: cargo build\n",
    );
    let problems = cargo_test_split_problems(&empty_meta, &meson_tests, &members);
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("the meta job runs no cargo test")),
        "{problems:#?}"
    );
}

/// Rustdoc warnings must fail both the local verify target and the sdk-checks job, which runs
/// `make rust-doc` in the GNOME SDK.
fn rustdoc_gate_present(fragment: &str, workflow: &str) -> bool {
    let verify = fragment.lines().any(|line| {
        line.starts_with("verify-rust:")
            && line.split_whitespace().any(|target| target == "rust-doc")
    });
    let recipe = fragment.contains(
        "rust-doc: ## Check Rust documentation, warnings as errors\n\tRUSTDOCFLAGS=\"$(RUSTDOCFLAGS) -D warnings\" $(CARGO) doc --workspace --all-features --no-deps --locked\n",
    );
    let ci = parse_ci(workflow).get(SDK_JOB).is_some_and(|job| {
        job.runs
            .iter()
            .flat_map(|run| run.lines())
            .any(|line| line.trim() == "make rust-doc")
    });
    verify && recipe && ci
}

#[test]
fn rust_documentation_is_a_required_gate() {
    assert!(rustdoc_gate_present(
        &repo::read(".mk/rust.mk"),
        &repo::read(CI_WORKFLOW),
    ));
}

/// Negative controls: a gate absent from verify or CI, or one allowing warnings, must fail.
#[test]
fn weakened_rustdoc_gates_are_refused() {
    let fragment = repo::read(".mk/rust.mk");
    let workflow = repo::read(CI_WORKFLOW);
    for broken in [
        fragment.replace("rust-test rust-doc", "rust-test"),
        fragment.replace(" -D warnings", ""),
    ] {
        assert!(!rustdoc_gate_present(&broken, &workflow));
    }
    let without = workflow.replace("make rust-doc\n", "echo missing documentation gate\n");
    assert_ne!(without, workflow, "the workflow runs no make rust-doc line");
    assert!(!rustdoc_gate_present(&fragment, &without));
}
