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

//! A recording root over a synthetic tree, replayed from memory and from a git clone of the
//! recording, gives the same values and the same failures.

// The whole crate is test code: its helpers may unwrap, as the tests do.
#![cfg(test)]

mod common;
#[path = "../examples/capture/write.rs"]
mod write;

use std::{collections::BTreeMap, fs, path::Path, process::Command};

use common::Tree;
use machine::{
    Bound, Failure, Outcome, Root,
    recording::{Recorder, Recording},
};

/// What the test reader saw: one line per operation.
fn read_all(root: &Root) -> Vec<String> {
    let mut seen = Vec::new();
    let text = |path: &str, bound: Bound| -> Outcome<String> { root.read_text(path, bound) };
    for path in [
        "/sys/class/hwmon/hwmon0/name",
        "/sys/class/hwmon/hwmon0/temp1_input",
        "/sys/class/hwmon/hwmon0/empty",
        "/sys/class/hwmon/hwmon0/missing",
        "/sys/class/hwmon/hwmon0/device/../escape/../../../../../../etc/os-release",
        "/sys/absolute/file",
        "/proc/big",
    ] {
        seen.push(format!("read {path}: {:?}", text(path, Bound::bytes(64))));
    }
    for path in [
        "/sys/class/hwmon",
        "/sys/empty",
        "/sys/class/hwmon/hwmon0",
        "/sys/missing",
    ] {
        seen.push(format!("list {path}: {:?}", root.read_dir(path)));
    }
    for path in [
        "/sys/class/hwmon/hwmon0",
        "/sys/class/hwmon/hwmon0/device",
        "/sys/class/hwmon/hwmon0/name",
    ] {
        seen.push(format!("link {path}: {:?}", root.read_link(path)));
    }
    for path in [
        "/sys/class/hwmon/hwmon0/device",
        "/sys/nothing",
        "/sys/empty",
    ] {
        seen.push(format!("exists {path}: {}", root.exists(path)));
    }
    seen.push(format!(
        "real {:?}",
        root.real_path("/sys/class/hwmon/hwmon0/device")
    ));
    seen.push(format!(
        "flatpak {} {}",
        root.is_flatpak(),
        root.os_release_path()
    ));
    seen
}

fn synthetic() -> Tree {
    let tree = Tree::new();
    tree.file(
        "/sys/devices/platform/nct6775.656/hwmon/hwmon3/name",
        "nct6798\n",
    )
    .file(
        "/sys/devices/platform/nct6775.656/hwmon/hwmon3/temp1_input",
        "41000\n",
    )
    .file("/sys/devices/platform/nct6775.656/hwmon/hwmon3/empty", "")
    .file(
        "/sys/devices/platform/nct6775.656/hwmon/hwmon3/unread",
        "never read\n",
    )
    .file(
        "/sys/devices/platform/nct6775.656/hwmon/hwmon3/temp2_input",
        "",
    )
    .link(
        "/sys/devices/platform/nct6775.656/hwmon/hwmon3/device",
        "../../../nct6775.656",
    )
    .link(
        "/sys/class/hwmon/hwmon0",
        "../../devices/platform/nct6775.656/hwmon/hwmon3",
    )
    .link("/sys/absolute", "/sys/devices/platform")
    .file(
        "/sys/devices/platform/file",
        "absolute target, inside the root\n",
    )
    .file("/etc/os-release", "ID=test\n")
    .file("/proc/big", "x".repeat(65))
    .dir("/sys/empty");
    tree
}

/// The resolved path of the `temp1_input` that gives `ENODATA`.
const NO_DATA: &str = "/sys/devices/platform/nct6775.656/hwmon/hwmon3/temp1_input";

fn record(tree: &Tree) -> (Vec<String>, Recording) {
    let failures = BTreeMap::from([(NO_DATA.to_owned(), Failure::NoValueNow)]);
    let recorder = Recorder::with_failures(tree.path(), failures);
    let seen = read_all(recorder.root());
    (seen, recorder.finish().recording)
}

#[test]
fn live_and_recording_roots_agree() {
    let tree = synthetic();
    let failures = BTreeMap::from([(NO_DATA.to_owned(), Failure::NoValueNow)]);
    let live = read_all(&Root::live_with_failures(tree.path(), failures));
    let (recorded, _) = record(&tree);
    assert_eq!(recorded, live);
    assert!(live.contains(&"read /sys/class/hwmon/hwmon0/temp1_input: Err(NoValueNow)".to_owned()));
    assert!(live.contains(&"read /sys/class/hwmon/hwmon0/empty: Ok(\"\")".to_owned()));
    assert!(live.contains(
        &"read /sys/absolute/file: Ok(\"absolute target, inside the root\\n\")".to_owned()
    ));
    assert!(live.contains(&format!(
        "read /proc/big: Err(TooLarge {{ bound: {:?} }})",
        Bound::bytes(64)
    )));
    assert!(
        live.iter()
            .any(|line| line.contains("os-release: Ok(\"ID=test\\n\")")),
        "{live:#?}"
    );
    assert!(live.contains(&"list /sys/empty: Ok([])".to_owned()));
}

#[test]
fn a_replay_gives_what_the_capture_read() {
    let tree = synthetic();
    let (recorded, recording) = record(&tree);
    assert_eq!(read_all(&recording.clone().into_root()), recorded);
    assert!(
        !recording.files().any(|(path, _)| path.ends_with("/unread")),
        "a listed entry that no reader opened is not recorded"
    );
}

#[test]
fn a_replay_of_a_git_clone_gives_what_the_capture_read() {
    let tree = synthetic();
    let (recorded, recording) = record(&tree);
    let scratch = tempfile::tempdir().unwrap();
    let repository = scratch.path().join("repository");
    fs::create_dir(&repository).unwrap();
    write::write_recording(&recording, &repository).unwrap();
    git(&repository, &["init", "--quiet"]);
    git(&repository, &["add", "."]);
    git(
        &repository,
        &[
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "--quiet",
            "-m",
            "capture",
        ],
    );
    let clone = scratch.path().join("clone");
    git(
        scratch.path(),
        &[
            "clone",
            "--quiet",
            repository.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    let loaded = Recording::load(&clone).unwrap();
    assert_eq!(loaded, recording);
    assert_eq!(read_all(&loaded.into_root()), recorded);
}

fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .current_dir(dir)
        .args(args)
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

#[test]
fn a_value_that_changes_gives_its_first_observation() {
    let tree = Tree::new();
    tree.file("/proc/value", "1\n").dir("/sys/dir");
    let recorder = Recorder::new(tree.path());
    let root = recorder.root().clone();
    assert_eq!(
        root.read_text("/proc/value", Bound::ATTRIBUTE).unwrap(),
        "1\n"
    );
    assert_eq!(root.read_dir("/sys/dir").unwrap(), Vec::<String>::new());
    tree.file("/proc/value", "2\n").file("/sys/dir/new", "");
    assert_eq!(
        root.read_text("/proc/value", Bound::ATTRIBUTE).unwrap(),
        "1\n"
    );
    assert_eq!(root.read_dir("/sys/dir").unwrap(), Vec::<String>::new());
    let replay = recorder.finish().recording.into_root();
    assert_eq!(
        replay.read_text("/proc/value", Bound::ATTRIBUTE).unwrap(),
        "1\n"
    );
    assert_eq!(
        replay.read_text("/proc/value", Bound::ATTRIBUTE).unwrap(),
        "1\n"
    );
    assert_eq!(replay.read_dir("/sys/dir").unwrap(), Vec::<String>::new());
}

#[test]
fn a_replay_knows_what_it_never_saw() {
    let tree = synthetic();
    let (_, recording) = record(&tree);
    let replay = recording.into_root();
    assert_eq!(
        replay.read_text(
            "/sys/devices/platform/nct6775.656/hwmon/hwmon3/unread",
            Bound::ATTRIBUTE
        ),
        Err(Failure::NotRecorded)
    );
    assert_eq!(replay.read_dir("/proc"), Err(Failure::NotRecorded));
    assert!(!replay.exists("/sys/devices/platform/nct6775.656/hwmon/hwmon3/unread"));
}

#[test]
fn a_bound_applies_to_every_read_of_a_recorded_file() {
    let tree = Tree::new();
    tree.file("/proc/cpuinfo", "x".repeat(100));
    let recorder = Recorder::new(tree.path());
    assert_eq!(
        recorder
            .root()
            .read_bytes("/proc/cpuinfo", Bound::bytes(100))
            .unwrap()
            .len(),
        100
    );
    assert_eq!(
        recorder
            .root()
            .read_bytes("/proc/cpuinfo", Bound::bytes(99)),
        Err(Failure::TooLarge {
            bound: Bound::bytes(99)
        })
    );
    let replay = recorder.finish().recording.into_root();
    assert_eq!(
        replay.read_bytes("/proc/cpuinfo", Bound::bytes(99)),
        Err(Failure::TooLarge {
            bound: Bound::bytes(99)
        })
    );
}

#[test]
fn links_never_leave_the_root() {
    let tree = Tree::new();
    tree.link("/sys/up", "../../../../..")
        .link("/sys/abs", "/")
        .file("/etc/passwd", "inside\n");
    let root = Root::live(tree.path());
    assert_eq!(root.real_path("/sys/up/etc/passwd").unwrap(), "/etc/passwd");
    assert_eq!(
        root.read_text("/sys/up/etc/passwd", Bound::ATTRIBUTE)
            .unwrap(),
        "inside\n"
    );
    assert_eq!(
        root.read_text("/sys/abs/etc/passwd", Bound::ATTRIBUTE)
            .unwrap(),
        "inside\n"
    );
    assert_eq!(
        root.read_text("/../../etc/passwd", Bound::ATTRIBUTE)
            .unwrap(),
        "inside\n"
    );
}

#[test]
fn a_link_loop_is_unreadable() {
    let tree = Tree::new();
    tree.link("/sys/a", "b").link("/sys/b", "a");
    let root = Root::live(tree.path());
    assert!(matches!(
        root.read_text("/sys/a", Bound::ATTRIBUTE),
        Err(Failure::Unreadable { errno: Some(40) })
    ));
}

#[test]
fn flatpak_reads_the_host_os_release_and_the_recording_knows() {
    let tree = Tree::new();
    tree.file("/.flatpak-info", "[Application]\n");
    let root = Root::live(tree.path());
    assert!(root.is_flatpak());
    assert_eq!(root.os_release_path(), "/run/host/os-release");
    let recorder = Recorder::new(tree.path());
    assert!(recorder.root().is_flatpak());
    let recording = recorder.finish().recording;
    assert!(recording.is_flatpak());
    assert!(recording.into_root().is_flatpak());
    let host = Tree::new();
    assert_eq!(Root::live(host.path()).os_release_path(), "/etc/os-release");
}

#[test]
fn a_manifest_path_outside_the_tree_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let manifest = r#"{"format":1,"kernel":null,"flatpak":false,"files":["/../outside"],"failed_reads":{},
        "listings":{},"failed_listings":{},"links":{},"failed_links":{},"exists":{}}"#;
    fs::write(dir.path().join("recording.json"), manifest).unwrap();
    assert!(Recording::load(dir.path()).is_err());
}
#[test]
fn a_live_root_on_slash_resolves_links_as_every_other_root() {
    let root = Root::live("/");
    let real = root.real_path("/proc/self").unwrap();
    assert_ne!(real, "/proc/self", "the link is resolved");
    assert!(real.starts_with("/proc/"), "{real}");
    assert_eq!(
        root.real_path("/proc/self/../self").unwrap(),
        real,
        "`..` goes up from where the link leads"
    );
}

#[test]
fn a_smaller_bound_first_does_not_hide_the_value_from_a_larger_one() {
    let tree = Tree::new();
    tree.file("/proc/cpuinfo", "x".repeat(100));
    let live = Root::live(tree.path());
    let recorder = Recorder::new(tree.path());
    let small = Bound::bytes(10);
    let large = Bound::bytes(1000);
    for root in [&live, recorder.root()] {
        assert_eq!(
            root.read_bytes("/proc/cpuinfo", small),
            Err(Failure::TooLarge { bound: small })
        );
        assert_eq!(root.read_bytes("/proc/cpuinfo", large).unwrap().len(), 100);
    }
    let replay = recorder.finish().recording.into_root();
    assert_eq!(
        replay.read_bytes("/proc/cpuinfo", small),
        Err(Failure::TooLarge { bound: small })
    );
    assert_eq!(
        replay.read_bytes("/proc/cpuinfo", large).unwrap().len(),
        100
    );
}

#[test]
fn a_link_whose_target_is_not_utf8_is_not_followed() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    let tree = Tree::new();
    tree.dir("/sys/class");
    std::os::unix::fs::symlink(
        OsStr::from_bytes(b"/\xff"),
        tree.path().join("sys/class/bad"),
    )
    .unwrap();
    let live = Root::live(tree.path());
    let recorder = Recorder::new(tree.path());
    for root in [&live, recorder.root()] {
        assert_eq!(
            root.read_text("/sys/class/bad/name", Bound::ATTRIBUTE),
            Err(Failure::NotText)
        );
        assert_eq!(root.real_path("/sys/class/bad"), Err(Failure::NotText));
    }
    let replay = recorder.finish().recording.into_root();
    assert_eq!(
        replay.read_text("/sys/class/bad/name", Bound::ATTRIBUTE),
        Err(Failure::NotText)
    );
}
