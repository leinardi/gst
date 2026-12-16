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

//! Drives scripts/flathub-release.sh against local stand-ins: a bare repository for
//! flathub/com.leinardi.Cautes holding the legacy Python tree (submodule included), an upstream
//! repository with release tags, release assets served through file:// (each a flathub-payload.tar
//! written as the Flathub check writes it) and a fake gh that keeps its pull requests in a
//! directory. The pull request branch carries exactly the payload, flathub.json and the README;
//! its pull request is opened once and then updated; master is never pushed; beta is created once,
//! at the tested head of the test-build pull request and only then; a 0.x merge into master is
//! refused; and a payload that is incomplete, leads outside itself or holds anything but the files
//! its manifest refers to is refused before anything is extracted, cloned or pushed.
//!
//! Adapted from GX52's `meta/tests/flathub_release.rs` at 3ff21b7 (same author and licence), for a
//! payload instead of two assets and a beta created at a tested commit.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};

use meta::repo;
use meta::scratch::{Run, Scratch};

const SCRIPT: &str = "scripts/flathub-release.sh";
const REFS: &str = "scripts/flathub-refs.jq";
const FILES: [&str; 3] = [
    "build-aux/flathub/flathub.json",
    "build-aux/flathub/README.md",
    "build-aux/flathub/permissions.md",
];
const MANIFEST: &str = "com.leinardi.Cautes.json";
const PR: &str = "https://github.com/flathub/com.leinardi.Cautes/pull";

/// The legacy Python manifest: no cautes module vendoring cargo-sources.json.
const LEGACY_MANIFEST: &str = r#"{"id": "com.leinardi.Cautes", "modules": ["shared-modules/glu/glu-9.json", "python3-requirements.json"]}"#;

/// A gh that knows `pr list`, `pr create`, `pr edit`, `pr close`, `pr checks`, `pr view` and
/// `pr merge`: each call is a line of `GH_STATE/log` (`action|url|head|base|title`), an open pull
/// request is `GH_STATE/open/N` (holding `head base`), its body `GH_STATE/body-N`, its checks
/// `GH_STATE/checks-N` (`bucket name` lines), its comments `GH_STATE/comments-N` and its head commit
/// `GH_STATE/head-N` (default a fixed one; `GH_STATE/head-N-next` replaces it after one read).
/// `pr merge` logs the commit it is pinned to
/// (`--match-head-commit`) as `head`; `pr close` fails while `GH_STATE/close-fails` exists.
const FAKE_GH: &str = r#"#!/usr/bin/env bash
set -euo pipefail
state="${GH_STATE:?}"
mkdir -p "$state/open" "$state/closed" "$state/merged"
action="$1 $2"
shift 2
url="" head="" base="" title="" body="" json=""
case "$action" in
"pr list" | "pr create") ;;
*)
	url="$1"
	shift
	;;
esac
while (($#)); do
	case "$1" in
	--head) head="$2" ;;
	--base) base="$2" ;;
	--title) title="$2" ;;
	--body) body="$2" ;;
	--json) json="$2" ;;
	--match-head-commit) head="$2" ;;
	--merge) shift && continue ;;
	esac
	shift 2
done
echo "$action|$url|$head|$base|$title" >>"$state/log"
prefix=https://github.com/flathub/com.leinardi.Cautes/pull
number="${url##*/}"
case "$action" in
"pr list")
	for file in "$state"/open/*; do
		[[ -f "$file" ]] || continue
		read -r open_head open_base <"$file"
		if [[ -n "$head" && "$open_head $open_base" == "$head $base" ]]; then
			echo "$prefix/${file##*/}"
		elif [[ -z "$head" && "$open_base" == "$base" ]]; then
			echo "$prefix/${file##*/} $open_head"
		fi
	done
	;;
"pr create")
	number=$(($(cat "$state/count" 2>/dev/null || echo 0) + 1))
	echo "$number" >"$state/count"
	echo "$head $base" >"$state/open/$number"
	printf '%s' "$body" >"$state/body-$number"
	echo "$prefix/$number"
	;;
"pr edit") printf '%s' "$body" >"$state/body-$number" ;;
"pr close")
	[[ ! -f "$state/close-fails" ]] || exit 1
	mv "$state/open/$number" "$state/closed/"
	;;
"pr checks") cat "$state/checks-$number" 2>/dev/null || true ;;
"pr view")
	if [[ "$json" == headRefOid ]]; then
		cat "$state/head-$number" 2>/dev/null || echo 0123456789abcdef0123456789abcdef01234567
		# A push after this read: the next one sees head-N-next.
		if [[ -f "$state/head-$number-next" ]]; then
			mv "$state/head-$number-next" "$state/head-$number"
		fi
	else
		cat "$state/comments-$number" 2>/dev/null || true
	fi
	;;
"pr merge") mv "$state/open/$number" "$state/merged/" ;;
*) exit 2 ;;
esac
"#;

/// A payload: its files, and what its archive lists beyond them.
struct Payload {
    files: Vec<(String, String)>,
    /// Names the archive lists after the files, in order (a duplicate, a path with ..).
    extra_names: Vec<String>,
    /// Symbolic links: (name, target).
    links: Vec<(String, String)>,
}

impl Payload {
    /// The payload of `tag` at `commit`: a manifest with one engine module file, its patch and
    /// cargo-sources.json.
    fn of(tag: &str, commit: &str) -> Self {
        let manifest = format!(
            r#"{{"id": "com.leinardi.Cautes", "modules": ["modules/eigen.json", {{"name": "cautes", "sources": [
                {{"type": "git", "url": "https://github.com/leinardi/cautes.git", "tag": "{tag}",
                  "commit": "{commit}", "disable-submodules": true}},
                "cargo-sources.json"]}}]}}"#
        );
        let files = [
            (MANIFEST, manifest.as_str()),
            (
                "cargo-sources.json",
                r#"[{"type": "file", "dest": "cargo/vendor"}]"#,
            ),
            (
                "modules/eigen.json",
                r#"{"name": "eigen", "sources": [{"type": "archive", "url": "https://example.org/eigen.tar.gz", "sha256": "00"},
                    {"type": "patch", "paths": ["../patches/eigen/fix.patch"]}]}"#,
            ),
            ("patches/eigen/fix.patch", "--- a\n+++ b\n"),
        ];
        Self {
            files: files
                .iter()
                .map(|(name, content)| ((*name).to_owned(), (*content).to_owned()))
                .collect(),
            extra_names: Vec::new(),
            links: Vec::new(),
        }
    }

    fn set(&mut self, name: &str, content: &str) -> &mut Self {
        self.files.retain(|(file, _)| file != name);
        self.files.push((name.to_owned(), content.to_owned()));
        self
    }

    fn remove(&mut self, name: &str) -> &mut Self {
        self.files.retain(|(file, _)| file != name);
        self
    }

    /// Writes the archive as the Flathub check writes it: every entry, sorted, no ./ prefix.
    fn write(&self, dir: &Path, tar: &Path) {
        for (name, content) in &self.files {
            let path = dir.join(name);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)
                    .unwrap_or_else(|error| panic!("{}: {error}", parent.display()));
            }
            fs::write(&path, content).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        }
        for (name, target) in &self.links {
            std::os::unix::fs::symlink(target, dir.join(name))
                .unwrap_or_else(|error| panic!("{name}: {error}"));
        }
        let mut names = Vec::new();
        entries(dir, dir, &mut names);
        names.sort();
        names.extend(self.extra_names.iter().cloned());
        let mut child = Command::new("tar")
            .args([
                "--create",
                "--no-recursion",
                "--format=gnu",
                "--owner=0",
                "--group=0",
                "--numeric-owner",
                "--mtime=@0",
                "--mode=u+rw,go+r,go-w",
                "--files-from=-",
            ])
            // Kept as listed: GNU tar strips a .. path and stores a second listing as a hard link,
            // and these entries are there to be refused as they are.
            .args(if self.extra_names.is_empty() {
                &[][..]
            } else {
                &["--absolute-names", "--hard-dereference"][..]
            })
            .arg(format!("--file={}", tar.display()))
            .current_dir(dir)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap_or_else(|error| panic!("tar: {error}"));
        {
            use std::io::Write as _;
            let mut stdin = child.stdin.take().unwrap_or_else(|| panic!("tar's stdin"));
            stdin
                .write_all(format!("{}\n", names.join("\n")).as_bytes())
                .unwrap_or_else(|error| panic!("tar's stdin: {error}"));
        }
        let status = child.wait().unwrap_or_else(|error| panic!("tar: {error}"));
        assert!(status.success(), "tar failed");
    }
}

/// Every entry under `dir` (directories, files, links), relative to `root`, links not followed.
fn entries(root: &Path, dir: &Path, out: &mut Vec<String>) {
    for entry in fs::read_dir(dir).unwrap_or_else(|error| panic!("{}: {error}", dir.display())) {
        let entry = entry.unwrap_or_else(|error| panic!("{}: {error}", dir.display()));
        let path = entry.path();
        let relative = path
            .strip_prefix(root)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
            .display()
            .to_string();
        out.push(relative);
        let kind = entry
            .file_type()
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        if kind.is_dir() {
            entries(root, &path, out);
        }
    }
}

/// The release tree's files, in `git ls-files` order.
const RELEASE_TREE: [&str; 6] = [
    "README.md",
    "cargo-sources.json",
    "com.leinardi.Cautes.json",
    "flathub.json",
    "modules/eigen.json",
    "patches/eigen/fix.patch",
];

struct Setup {
    /// The cautes checkout the script runs from.
    cautes: Scratch,
    upstream: Scratch,
    /// The working repository behind the bare Flathub remote, holding its legacy tree.
    legacy: Scratch,
    /// Holds `flathub.git`, the clones directory and the release assets.
    outside: tempfile::TempDir,
}

impl Setup {
    fn new() -> Self {
        let cautes = Scratch::new();
        cautes.copy_script(SCRIPT);
        cautes.write(REFS, &repo::read(REFS));
        for file in FILES {
            cautes.write(file, &repo::read(file));
        }

        let legacy = Scratch::new();
        legacy.git(&["switch", "--quiet", "--create", "master"]);
        legacy.write("README.md", "Flathub packaging of Cautes.\n");
        legacy.write(MANIFEST, LEGACY_MANIFEST);
        legacy.write("python3-requirements.json", "{}\n");
        legacy.write(
            ".gitmodules",
            "[submodule \"shared-modules\"]\n\tpath = shared-modules\n\turl = https://github.com/flathub/shared-modules.git\n",
        );
        legacy.git(&[
            "update-index",
            "--add",
            "--cacheinfo",
            "160000,0123456789abcdef0123456789abcdef01234567,shared-modules",
        ]);
        // An unpopulated submodule: its directory is there, empty, as in a clone without
        // --recurse-submodules.
        fs::create_dir_all(legacy.join("shared-modules"))
            .unwrap_or_else(|error| panic!("shared-modules: {error}"));
        legacy.commit("Update to 0.7.7");

        let outside = tempfile::tempdir().unwrap_or_else(|error| panic!("temporary dir: {error}"));
        let setup = Self {
            cautes,
            upstream: Scratch::new(),
            legacy,
            outside,
        };
        setup
            .legacy
            .git(&["clone", "--quiet", "--bare", ".", &setup.remote()]);
        let gh = setup.outside.path().join("gh");
        fs::write(&gh, FAKE_GH).unwrap_or_else(|error| panic!("write the fake gh: {error}"));
        fs::set_permissions(&gh, fs::Permissions::from_mode(0o755))
            .unwrap_or_else(|error| panic!("make the fake gh executable: {error}"));
        setup
    }

    fn outside(&self, relative: &str) -> String {
        self.outside.path().join(relative).display().to_string()
    }

    fn remote(&self) -> String {
        self.outside("flathub.git")
    }

    /// Tags a new upstream commit `tag` and publishes its payload, as `change` leaves it.
    fn release_with(&self, tag: &str, change: &dyn Fn(&mut Payload)) {
        self.upstream.write("version", tag);
        self.upstream.commit(tag);
        self.upstream.tag(tag);
        let head = self.upstream.git_stdout(&["rev-parse", "HEAD"]);
        let mut payload = Payload::of(tag, &head);
        change(&mut payload);
        let source = self.outside.path().join("payloads").join(tag);
        fs::create_dir_all(&source).unwrap_or_else(|error| panic!("{}: {error}", source.display()));
        let assets = self.outside.path().join("releases/download").join(tag);
        fs::create_dir_all(&assets).unwrap_or_else(|error| panic!("{}: {error}", assets.display()));
        payload.write(&source, &assets.join("flathub-payload.tar"));
    }

    fn release(&self, tag: &str) {
        self.release_with(tag, &|_| {});
    }

    fn run(&self, args: &[&str]) -> Run {
        self.run_with(args, &[])
    }

    fn run_with(&self, args: &[&str], extra: &[(&str, &str)]) -> Run {
        let releases = format!("file://{}", self.outside("releases"));
        let clones = self.outside("clones");
        let remote = self.remote();
        let upstream = self.upstream.path().display().to_string();
        let gh = self.outside("gh");
        let gh_state = self.outside("gh-state");
        let mut env: Vec<(&str, &str)> = vec![
            ("FLATHUB_DIR", clones.as_str()),
            ("FLATHUB_URL", remote.as_str()),
            ("UPSTREAM_URL", upstream.as_str()),
            ("RELEASES_URL", releases.as_str()),
            ("GH", gh.as_str()),
            ("GH_STATE", gh_state.as_str()),
            ("GIT_AUTHOR_NAME", "Maintainer"),
            ("GIT_AUTHOR_EMAIL", "maintainer@example.com"),
            ("GIT_COMMITTER_NAME", "Maintainer"),
            ("GIT_COMMITTER_EMAIL", "maintainer@example.com"),
            ("POLL_SECONDS", "1"),
        ];
        env.extend_from_slice(extra);
        self.cautes.run(SCRIPT, args, &env)
    }

    fn succeeds(&self, args: &[&str]) -> String {
        let run = self.run(args);
        assert!(run.success, "{args:?} failed:\n{}", run.text);
        run.text
    }

    fn refused(&self, args: &[&str], reason: &str) {
        let run = self.run(args);
        assert!(
            !run.success,
            "{args:?} succeeded, want refused:\n{}",
            run.text
        );
        assert!(
            run.text.contains(reason),
            "{args:?}: want '{reason}', got:\n{}",
            run.text
        );
    }

    /// Runs git in the bare remote.
    fn remote_git(&self, args: &[&str]) -> String {
        let remote = self.remote();
        let mut all = vec!["--git-dir", remote.as_str()];
        all.extend_from_slice(args);
        self.legacy.git_stdout(&all)
    }

    fn branches(&self) -> Vec<String> {
        self.remote_git(&["for-each-ref", "--format=%(refname:short)", "refs/heads"])
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn files(&self, branch: &str) -> Vec<String> {
        self.remote_git(&["ls-tree", "-r", "--name-only", branch])
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn show(&self, branch: &str, file: &str) -> String {
        self.remote_git(&["show", &format!("{branch}:{file}")])
    }

    fn tip(&self, branch: &str) -> String {
        self.remote_git(&["rev-parse", branch])
    }

    /// The fake gh's calls, one `action|url|head|base|title` line each, `pr list` left out.
    fn gh_calls(&self) -> Vec<String> {
        fs::read_to_string(self.outside("gh-state/log"))
            .unwrap_or_default()
            .lines()
            .filter(|line| !line.starts_with("pr list|"))
            .map(str::to_owned)
            .collect()
    }

    fn state(&self, file: &str, content: &str) {
        fs::create_dir_all(self.outside("gh-state")).unwrap_or_else(|error| panic!("{error}"));
        let path = self.outside(&format!("gh-state/{file}"));
        fs::write(&path, content).unwrap_or_else(|error| panic!("{path}: {error}"));
    }

    fn body(&self, number: u32) -> String {
        let path = self.outside(&format!("gh-state/body-{number}"));
        fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
    }

    fn open_pull_requests(&self) -> usize {
        fs::read_dir(self.outside("gh-state/open"))
            .map(Iterator::count)
            .unwrap_or_default()
    }

    /// Opens the test build of `version` and returns the head commit it printed for flathub-beta.
    fn test_build(&self, version: &str) -> String {
        let output = self.succeeds(&["pr", version, "master"]);
        let hint = format!("make flathub-beta VERSION={version} TESTED=");
        let tested = output
            .lines()
            .find_map(|line| line.trim().strip_prefix(hint.as_str()))
            .unwrap_or_else(|| panic!("no flathub-beta hint:\n{output}"))
            .to_owned();
        assert_eq!(
            tested,
            self.tip(&format!("cautes/v{version}-master")),
            "the hint's commit"
        );
        tested
    }
}

#[test]
fn the_migration_branch_carries_exactly_the_payload() {
    let setup = Setup::new();
    setup.release("v0.99.0");
    let master = setup.tip("master");
    let output = setup.succeeds(&["pr", "0.99.0", "master"]);

    let branch = "cautes/v0.99.0-master";
    assert_eq!(setup.branches(), [branch, "master"], "pushed branches");
    assert_eq!(setup.files(branch), RELEASE_TREE, "the branch's tree");
    assert_eq!(setup.tip("master"), master, "master was pushed");
    let payload = setup.outside("payloads/v0.99.0");
    for file in RELEASE_TREE
        .iter()
        .filter(|file| !matches!(**file, "README.md" | "flathub.json"))
    {
        let want = fs::read_to_string(format!("{payload}/{file}"))
            .unwrap_or_else(|error| panic!("{file}: {error}"));
        assert_eq!(setup.show(branch, file), want.trim_end(), "{file}");
    }
    for (file, source) in [("flathub.json", FILES[0]), ("README.md", FILES[1])] {
        assert_eq!(
            setup.show(branch, file),
            repo::read(source).trim_end(),
            "{file}"
        );
    }
    assert_eq!(
        setup.remote_git(&["rev-parse", &format!("{branch}~1")]),
        master,
        "the branch is one commit on master"
    );
    let title = "Migrate to the Rust rewrite (v0.99.0): test build for the beta branch";
    assert_eq!(
        setup.gh_calls(),
        [format!("pr create||{branch}|master|{title}")],
        "the pull request"
    );
    assert!(
        output.contains(&format!("Opened the pull request: {PR}/1")),
        "{output}"
    );
    let body = setup.body(1);
    assert!(
        body.starts_with("Release: https://github.com/leinardi/cautes/releases/tag/v0.99.0\n"),
        "the body does not link the GitHub release:\n{body}"
    );
    assert!(body.contains("not to be merged into master"), "{body}");
    assert!(
        body.contains(repo::read(FILES[2]).trim_end()),
        "the body lacks the permissions:\n{body}"
    );
    assert!(body.contains("removes the files only it used"), "{body}");

    // A second run rebuilds the same branch, still one commit on master, and updates the same
    // pull request.
    let again = setup.succeeds(&["pr", "0.99.0", "master"]);
    assert_eq!(
        setup.remote_git(&["rev-list", "--count", &format!("master..{branch}")]),
        "1",
        "a re-run stacked a commit"
    );
    assert_eq!(
        setup.gh_calls().last().map(String::as_str),
        Some(format!("pr edit|{PR}/1|||{title}").as_str()),
        "a re-run did not update the open pull request"
    );
    assert!(again.contains("Updated the pull request"), "{again}");
    assert_eq!(setup.open_pull_requests(), 1);
    assert_eq!(setup.tip("master"), master, "master was pushed");
}

#[test]
fn beta_is_created_once_at_the_tested_head() {
    let setup = Setup::new();
    setup.release("v0.99.0");
    let master = setup.tip("master");
    let unknown = "fedcba9876543210fedcba9876543210fedcba98";
    setup.refused(&["beta", "0.99.0", unknown], "run 'pr 0.99.0 master' first");
    setup.refused(&["beta", "0.99.0", "abc123"], "full 40-hex SHA");
    setup.refused(&["pr", "0.99.0", "beta"], "has no beta branch yet");

    let tested = setup.test_build("0.99.0");
    // Built on another commit than the tested one, then not built yet, then failed.
    setup.state("checks-1", "pass flathub/permissions\npass flathub/build\n");
    setup.refused(&["beta", "0.99.0", &tested], "it moved");
    setup.state("head-1", &tested);
    setup.state(
        "checks-1",
        "pass flathub/permissions\npending flathub/build\n",
    );
    setup.refused(&["beta", "0.99.0", &tested], "has not passed");
    setup.state("checks-1", "pass flathub/permissions\nfail flathub/build\n");
    setup.refused(&["beta", "0.99.0", &tested], "fail flathub/build");
    setup.state("checks-1", "pass flathub/permissions\npass flathub/build\n");
    // A push between the read of the head and the read of its checks.
    setup.state("head-1-next", unknown);
    setup.refused(&["beta", "0.99.0", &tested], "while its checks were read");
    // A head that is not the branch's tip either.
    setup.state("head-1", unknown);
    setup.refused(&["beta", "0.99.0", unknown], "is at");
    setup.state("head-1", &tested);
    assert!(
        !setup.branches().contains(&"beta".to_owned()),
        "beta created early"
    );

    // The push goes through, the close fails: the retry only closes.
    setup.state("close-fails", "");
    let run = setup.run(&["beta", "0.99.0", &tested]);
    assert!(!run.success, "the close failed, but:\n{}", run.text);
    assert_eq!(setup.tip("beta"), tested, "beta is not the tested commit");
    fs::remove_file(setup.outside("gh-state/close-fails"))
        .unwrap_or_else(|error| panic!("{error}"));
    let closed = setup.succeeds(&["beta", "0.99.0", &tested]);
    assert!(closed.contains("beta is already at"), "{closed}");
    assert!(
        closed.contains(&format!("Closed the test-build pull request: {PR}/1")),
        "{closed}"
    );
    assert_eq!(
        setup.open_pull_requests(),
        0,
        "the test build is still open"
    );
    assert_eq!(setup.tip("master"), master, "master was pushed");
    assert_eq!(
        setup.files("master"),
        [
            ".gitmodules",
            "README.md",
            MANIFEST,
            "python3-requirements.json",
            "shared-modules"
        ]
    );

    // beta elsewhere stops; beta is never moved by this command.
    setup.refused(&["beta", "0.99.0", unknown], "already has a beta branch");
    assert_eq!(setup.tip("beta"), tested);

    // Nothing changes for the release beta already has; the next one is an update.
    let same = setup.succeeds(&["pr", "0.99.0", "beta"]);
    assert!(same.contains("Nothing to change"), "{same}");
    assert!(!setup.branches().contains(&"cautes/v0.99.0-beta".to_owned()));
    setup.release("v0.99.1");
    setup.succeeds(&["pr", "0.99.1", "beta"]);
    assert_eq!(
        setup.gh_calls().last().map(String::as_str),
        Some("pr create||cautes/v0.99.1-beta|beta|Update to v0.99.1"),
    );
    assert_eq!(setup.files("cautes/v0.99.1-beta"), RELEASE_TREE);
    assert_eq!(setup.tip("beta"), tested, "beta was pushed by pr");
}

#[test]
fn a_built_pull_request_is_merged_on_confirmation_only() {
    let setup = Setup::new();
    setup.release("v0.99.0");
    setup.refused(
        &["merge", "beta"],
        "no open cautes/* pull request into beta",
    );
    let tested = setup.test_build("0.99.0");
    setup.state("checks-1", "pass flathub/permissions\npass flathub/build\n");
    setup.refused(&["merge", "master"], "a 0.x release into master");
    setup.state("head-1", &tested);
    setup.succeeds(&["beta", "0.99.0", &tested]);
    setup.release("v0.99.1");
    setup.succeeds(&["pr", "0.99.1", "beta"]);

    let refused_with = |checks: &str, reason: &str| {
        setup.state("checks-2", checks);
        let run = setup.run_with(
            &["merge", "beta"],
            &[("WAIT_SECONDS", "2"), ("ASSUME_YES", "1")],
        );
        assert!(!run.success, "{checks:?}: merged:\n{}", run.text);
        assert!(
            run.text.contains(reason),
            "{checks:?}: want '{reason}':\n{}",
            run.text
        );
    };
    // Not built yet: no checks, or only the ones that pass before the build starts.
    refused_with("", "flathub/build has not passed");
    refused_with("pass flathub/permissions\n", "flathub/build has not passed");
    refused_with(
        "pass flathub/permissions\npending flathub/build\n",
        "flathub/build has not passed",
    );
    refused_with(
        "pass flathub/permissions\nskipping flathub/build\n",
        "flathub/build was skipped",
    );
    refused_with(
        "pass flathub/permissions\nfail flathub/build\n",
        "fail flathub/build",
    );
    refused_with(
        "fail flathub/permissions\npass flathub/build\n",
        "fail flathub/permissions",
    );
    assert_eq!(
        setup.open_pull_requests(),
        1,
        "an unbuilt pull request was merged"
    );
    assert!(
        !setup
            .gh_calls()
            .iter()
            .any(|call| call.starts_with("pr merge|")),
        "gh pr merge ran"
    );

    setup.state("checks-2", "pass flathub/permissions\npass flathub/build\n");
    setup.state(
        "comments-2",
        "Test build succeeded. Install it from the testing repository:\nflatpak install --user https://dl.flathub.org/build-repo/12345/com.leinardi.Cautes.flatpakref\n",
    );
    let declined = setup.run(&["merge", "beta"]);
    assert!(
        !declined.success,
        "merged without a confirmation:\n{}",
        declined.text
    );
    assert!(
        declined.text.contains(
            "flatpak install --user https://dl.flathub.org/build-repo/12345/com.leinardi.Cautes.flatpakref"
        ),
        "no test build install command:\n{}",
        declined.text
    );
    assert_eq!(setup.open_pull_requests(), 1, "declined, but merged");

    let merged = setup.run_with(&["merge", "beta"], &[("ASSUME_YES", "1")]);
    assert!(merged.success, "{}", merged.text);
    assert_eq!(
        setup.gh_calls().last().map(String::as_str),
        Some(format!("pr merge|{PR}/2|0123456789abcdef0123456789abcdef01234567||").as_str()),
        "the merge is not pinned to the built commit"
    );
    assert_eq!(setup.open_pull_requests(), 0);
}

/// A release whose payload `change` spoiled is refused with `reason`, before the clone exists,
/// before any push and before any gh call.
fn spoiled(case: &str, change: &dyn Fn(&mut Payload), reason: &str) {
    let setup = Setup::new();
    setup.release_with("v0.99.0", change);
    let run = setup.run(&["pr", "0.99.0", "master"]);
    assert!(!run.success, "{case}: accepted:\n{}", run.text);
    assert!(
        run.text.contains(reason),
        "{case}: want '{reason}', got:\n{}",
        run.text
    );
    assert!(
        !Path::new(&setup.outside("clones")).exists(),
        "{case}: the clone was made"
    );
    assert_eq!(setup.branches(), ["master"], "{case}: pushed");
    assert!(setup.gh_calls().is_empty(), "{case}: called gh");
}

/// A module file of the payload's Eigen module with these `sources`.
fn eigen(sources: &str) -> String {
    format!(r#"{{"name": "eigen", "sources": [{sources}]}}"#)
}

const PATCH_SOURCE: &str = r#"{"type": "patch", "paths": ["../patches/eigen/fix.patch"]}"#;
const GIT_CONFIG: &str = "[core]\n\tfsmonitor = touch owned\n";

#[test]
fn a_payload_that_is_incomplete_or_leads_outside_is_refused() {
    spoiled(
        "a missing patch",
        &|payload| {
            payload.remove("patches/eigen/fix.patch");
        },
        "has no patches/eigen/fix.patch",
    );
    spoiled(
        "a missing module file",
        &|payload| {
            payload.remove("modules/eigen.json");
        },
        "has no modules/eigen.json",
    );
    spoiled(
        "a patch outside the payload",
        &|payload| {
            payload
                .set(
                    "modules/eigen.json",
                    &eigen(r#"{"type": "patch", "paths": ["../../outside.patch"]}"#),
                )
                .remove("patches/eigen/fix.patch");
        },
        "outside the payload",
    );
    spoiled(
        "an absolute path",
        &|payload| {
            payload
                .set(
                    "modules/eigen.json",
                    &eigen(r#"{"type": "file", "path": "/etc/hostname"}"#),
                )
                .remove("patches/eigen/fix.patch");
        },
        "outside the payload",
    );
    spoiled(
        "a local source",
        &|payload| {
            payload.set(
                "modules/eigen.json",
                &eigen(&format!(
                    r#"{{"type": "dir", "path": "."}}, {PATCH_SOURCE}"#
                )),
            );
        },
        "local source",
    );
}

#[test]
fn an_archive_with_more_than_the_manifest_refers_to_is_refused() {
    spoiled(
        "an extra file",
        &|payload| {
            payload.set("modules/extra.json", "{}");
        },
        "exactly the files the manifest refers to",
    );
    spoiled(
        "a file outside the allowed places",
        &|payload| {
            payload.set("run.sh", "#!/bin/sh\n");
        },
        "holds a file outside",
    );
    spoiled(
        "a symlink",
        &|payload| {
            payload.links.push((
                "modules/link.json".to_owned(),
                "../cargo-sources.json".to_owned(),
            ));
        },
        "not a regular file or a directory",
    );
    spoiled(
        "a .. entry",
        &|payload| {
            payload
                .extra_names
                .push("modules/../cargo-sources.json".to_owned());
        },
        "a path that is not allowed",
    );
    spoiled(
        "a .git/config entry",
        &|payload| {
            payload.set(".git/config", GIT_CONFIG);
        },
        "a path that is not allowed",
    );
    spoiled(
        "a .git/config entry the manifest names",
        &|payload| {
            payload.set(".git/config", GIT_CONFIG).set(
                "modules/eigen.json",
                &eigen(&format!(
                    r#"{{"type": "file", "path": "../.git/config"}}, {PATCH_SOURCE}"#
                )),
            );
        },
        "a path that is not allowed",
    );
    spoiled(
        "a duplicate entry",
        &|payload| {
            payload.extra_names.push("cargo-sources.json".to_owned());
        },
        "more than once",
    );
    spoiled(
        "another commit",
        &|payload| {
            let other = Payload::of("v0.99.0", "0123456789abcdef0123456789abcdef01234567");
            let (_, manifest) = other.files[0].clone();
            payload.set(MANIFEST, &manifest);
        },
        "does not name v0.99.0 at",
    );
}

#[test]
fn bad_inputs_are_refused() {
    let setup = Setup::new();
    setup.release("v0.99.0");
    setup.refused(&["pr", "0.99", "master"], "must be X.Y.Z");
    setup.refused(&["pr", "v0.99.0", "master"], "must be X.Y.Z");
    setup.refused(&["pr", "0.99.0", "stable"], "must be beta or master");
    setup.refused(&["pr", "0.98.0", "master"], "does not exist");
    setup.refused(&["publish"], "usage");
    setup.refused(&["beta", "0.99.0"], "usage");
    assert_eq!(setup.branches(), ["master"], "a refused run pushed");
    assert!(setup.gh_calls().is_empty(), "a refused run called gh");

    setup.succeeds(&["pr", "0.99.0", "master"]);
    let clone = setup.outside("clones/com.leinardi.Cautes");
    fs::write(format!("{clone}/stray"), "").unwrap_or_else(|error| panic!("{error}"));
    setup.refused(&["pr", "0.99.0", "master"], "has uncommitted changes");
}

#[test]
fn a_clone_of_the_same_repository_under_another_url_is_switched() {
    let setup = Setup::new();
    setup.release("v0.99.0");
    setup.succeeds(&["pr", "0.99.0", "master"]);
    let clone = setup.outside("clones/com.leinardi.Cautes");
    let ssh = "git@github.com:flathub/com.leinardi.Cautes.git";
    let in_clone = |args: &[&str]| {
        let mut all = vec!["-C", clone.as_str()];
        all.extend_from_slice(args);
        setup.legacy.git_stdout(&all)
    };
    // An HTTPS clone, run with the SSH URL; the SSH URL resolves to the local stand-in, offline.
    in_clone(&[
        "remote",
        "set-url",
        "origin",
        "https://github.com/flathub/com.leinardi.Cautes.git",
    ]);
    in_clone(&["config", &format!("url.{}.insteadOf", setup.remote()), ssh]);
    let run = setup.run_with(&["pr", "0.99.0", "master"], &[("FLATHUB_URL", ssh)]);
    assert!(run.success, "{}", run.text);
    assert!(
        run.text.contains(&format!("origin is now {ssh}")),
        "{}",
        run.text
    );
    assert_eq!(in_clone(&["config", "--get", "remote.origin.url"]), ssh);

    // A clone of another repository is never repointed.
    in_clone(&[
        "remote",
        "set-url",
        "origin",
        "https://github.com/someone/else.git",
    ]);
    let run = setup.run_with(&["pr", "0.99.0", "master"], &[("FLATHUB_URL", ssh)]);
    assert!(
        !run.success,
        "repointed a clone of another repository:\n{}",
        run.text
    );
    assert!(
        run.text
            .contains("is a clone of https://github.com/someone/else.git"),
        "{}",
        run.text
    );
}
