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

//! Drives scripts/flathub-manifest.sh on a copy of this repository's `build-aux/` (the stable
//! manifest, the module files of the engines and their patches) and on altered copies of it: the
//! payload holds the manifest, with the app's `dir` source turned into the tagged git source and
//! nothing else changed, and exactly the files it refers to, byte for byte at the same relative
//! paths; a missing file, a path leading outside the payload, a local source, a manifest it cannot
//! migrate unambiguously, a malformed tag or commit and a payload directory in use are refused, and
//! a refusal leaves no payload behind.
//!
//! Adapted from GX52's `meta/tests/flathub_manifest.rs` at 3ff21b7 (same author and licence), for a
//! payload instead of a single manifest.

use std::collections::BTreeSet;

use meta::repo;
use meta::scratch::{Run, Scratch};
use serde_yaml_ng::{Mapping, Value};

const SCRIPT: &str = "scripts/flathub-manifest.sh";
const REFS: &str = "scripts/flathub-refs.jq";
const STABLE: &str = "build-aux/com.leinardi.Cautes.json";
const TAG: &str = "v0.99.0";
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
const PAYLOAD: &str = "payload";

/// A stand-in for the generated cargo-sources.json, which git does not keep.
const CARGO_SOURCES: &str = r#"[{"type": "archive", "url": "https://example.org/a.crate", "sha256": "00", "dest": "cargo/vendor/a"}]"#;

/// JSON is YAML, so the YAML reader the other meta-tests use parses the manifests.
fn parse(json: &str) -> Value {
    serde_yaml_ng::from_str(json).unwrap_or_else(|error| panic!("parse {json}: {error}"))
}

/// The files of the repository's `build-aux/` the payload is made of: the stable manifest, the
/// module files and the patches.
fn tracked_build_aux() -> Vec<String> {
    repo::tracked(&["build-aux/modules", "build-aux/patches"])
        .into_iter()
        .chain([STABLE.to_owned()])
        .collect()
}

/// A scratch tree with the script, the jq filter and `build-aux/` as this repository has it.
fn tree() -> Scratch {
    let scratch = Scratch::new();
    scratch.copy_script(SCRIPT);
    scratch.write(REFS, &repo::read(REFS));
    for file in tracked_build_aux() {
        scratch.write(&file, &repo::read(&file));
    }
    scratch.write("build-aux/cargo-sources.json", CARGO_SOURCES);
    scratch
}

fn run(scratch: &Scratch, args: &[&str]) -> Run {
    scratch.run(SCRIPT, args, &[])
}

fn run_stable(scratch: &Scratch) -> Run {
    run(scratch, &[STABLE, TAG, COMMIT, PAYLOAD])
}

/// The regular files under `dir` of the scratch tree, relative to it.
fn files(scratch: &Scratch, dir: &str) -> BTreeSet<String> {
    let root = scratch.join(dir);
    let mut found = BTreeSet::new();
    let mut stack = vec![root.clone()];
    while let Some(path) = stack.pop() {
        for entry in
            std::fs::read_dir(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
        {
            let entry = entry.unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let relative = path
                    .strip_prefix(&root)
                    .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
                found.insert(relative.to_string_lossy().into_owned());
            }
        }
    }
    found
}

fn git_source() -> Value {
    let mut map = Mapping::new();
    for (key, value) in [
        ("type", Value::from("git")),
        ("url", "https://github.com/leinardi/cautes.git".into()),
        ("tag", TAG.into()),
        ("commit", COMMIT.into()),
        ("disable-submodules", true.into()),
    ] {
        map.insert(key.into(), value);
    }
    Value::Mapping(map)
}

/// The index of the `cautes` module: the engines' module files come first, as strings.
fn app_index(manifest: &Value) -> usize {
    manifest["modules"]
        .as_sequence()
        .and_then(|modules| {
            modules
                .iter()
                .position(|module| module["name"].as_str() == Some("cautes"))
        })
        .unwrap_or_else(|| panic!("the manifest has a cautes module"))
}

/// Every `dir` source anywhere in `value`.
fn dir_sources(value: &Value) -> usize {
    match value {
        Value::Mapping(map) => {
            let own = usize::from(map.get("type").and_then(Value::as_str) == Some("dir"));
            own + map.values().map(dir_sources).sum::<usize>()
        }
        Value::Sequence(items) => items.iter().map(dir_sources).sum(),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) | Value::Tagged(_) => 0,
    }
}

#[test]
fn the_stable_manifest_becomes_a_self_contained_payload() {
    let scratch = tree();
    let result = run_stable(&scratch);
    assert!(result.success, "refused, want a payload:\n{}", result.text);

    let want: BTreeSet<String> = tracked_build_aux()
        .iter()
        .map(|file| file.trim_start_matches("build-aux/").to_owned())
        .chain(["cargo-sources.json".to_owned()])
        .collect();
    assert_eq!(files(&scratch, PAYLOAD), want, "the payload's files");
    for file in tracked_build_aux().iter().filter(|file| *file != STABLE) {
        let relative = file.trim_start_matches("build-aux/");
        assert_eq!(
            scratch.read(&format!("{PAYLOAD}/{relative}")),
            repo::read(file),
            "{relative} is not the tree's"
        );
    }
    assert_eq!(
        scratch.read(&format!("{PAYLOAD}/cargo-sources.json")),
        CARGO_SOURCES
    );

    let input = parse(&repo::read(STABLE));
    let output = parse(&scratch.read(&format!("{PAYLOAD}/com.leinardi.Cautes.json")));
    assert_eq!(
        dir_sources(&input),
        1,
        "the stable manifest builds from one dir source"
    );
    assert_eq!(dir_sources(&output), 0, "a dir source is left");
    let mut expected = input.clone();
    let app = app_index(&expected);
    let sources = expected["modules"][app]["sources"]
        .as_sequence_mut()
        .unwrap_or_else(|| panic!("sources"));
    let dir = sources
        .iter()
        .position(|source| source["type"].as_str() == Some("dir"))
        .unwrap_or_else(|| panic!("the stable manifest has a dir source"));
    sources[dir] = git_source();
    assert_eq!(output, expected, "anything but the app source changed");
    assert_eq!(output["finish-args"], input["finish-args"], "finish-args");
    assert!(
        output["modules"][app]["sources"]
            .as_sequence()
            .is_some_and(|sources| sources.contains(&Value::from("cargo-sources.json"))),
        "the cargo-sources.json entry is gone"
    );
    assert!(
        scratch
            .read(&format!("{PAYLOAD}/com.leinardi.Cautes.json"))
            .contains("\n    \"id\""),
        "the manifest is not indented with four spaces"
    );
}

/// The script fails, says `reason`, and leaves no payload and no staging directory.
fn refused(scratch: &Scratch, args: &[&str], case: &str, reason: &str) {
    let result = run(scratch, args);
    assert!(
        !result.success,
        "{case}: written, want refused:\n{}",
        result.text
    );
    assert!(
        result.text.contains(reason),
        "{case}: want '{reason}', got:\n{}",
        result.text
    );
    let left: Vec<String> = std::fs::read_dir(scratch.path())
        .unwrap_or_else(|error| panic!("{error}"))
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(PAYLOAD))
        .collect();
    assert!(left.is_empty(), "{case}: left {left:?}");
}

/// A tree whose stable manifest, or one of its files, `change` altered.
fn altered(file: &str, change: &dyn Fn(&mut Value)) -> Scratch {
    let scratch = tree();
    let mut value = parse(&scratch.read(file));
    change(&mut value);
    let json = serde_json_like(&value);
    scratch.write(file, &json);
    scratch
}

/// A JSON rendering of `value` (a manifest holds strings, numbers, booleans, lists and maps).
fn serde_json_like(value: &Value) -> String {
    match value {
        Value::Null => "null".to_owned(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => {
            let mut out = String::from("\"");
            for character in text.chars() {
                match character {
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    '\n' => out.push_str("\\n"),
                    other => out.push(other),
                }
            }
            out.push('"');
            out
        }
        Value::Sequence(items) => {
            let items: Vec<String> = items.iter().map(serde_json_like).collect();
            format!("[{}]", items.join(","))
        }
        Value::Mapping(map) => {
            let entries: Vec<String> = map
                .iter()
                .map(|(key, value)| format!("{}:{}", serde_json_like(key), serde_json_like(value)))
                .collect();
            format!("{{{}}}", entries.join(","))
        }
        Value::Tagged(_) => panic!("a manifest holds no tagged value"),
    }
}

const MLUCAS: &str = "build-aux/modules/mlucas.json";

/// Sets the first patch path of the Mlucas module to `path`.
fn mlucas_patch(path: &'static str) -> Scratch {
    altered(MLUCAS, &|module| {
        for source in module["sources"].as_sequence_mut().into_iter().flatten() {
            if source["type"].as_str() == Some("patch") {
                source["paths"][0] = path.into();
            }
        }
    })
}

#[test]
fn a_payload_that_would_be_incomplete_or_leak_is_refused() {
    // A patch the module names is missing.
    let missing = tree();
    let patch = repo::tracked(&["build-aux/patches"])
        .into_iter()
        .next()
        .unwrap_or_else(|| panic!("the tree has patches"));
    std::fs::remove_file(missing.join(&patch)).unwrap_or_else(|error| panic!("{error}"));
    refused(
        &missing,
        &[STABLE, TAG, COMMIT, PAYLOAD],
        "a missing patch",
        "does not exist",
    );

    // A patch above the manifest's directory, which exists.
    let above = mlucas_patch("../../outside.patch");
    above.write("outside.patch", "a patch\n");
    refused(
        &above,
        &[STABLE, TAG, COMMIT, PAYLOAD],
        "a path above the manifest",
        "outside the payload",
    );

    // An absolute path.
    let absolute = mlucas_patch("/etc/hostname");
    refused(
        &absolute,
        &[STABLE, TAG, COMMIT, PAYLOAD],
        "an absolute path",
        "outside the payload",
    );

    // A module file outside the payload.
    let module_outside = altered(STABLE, &|manifest| {
        manifest["modules"][0] = "../outside.json".into();
    });
    module_outside.write("outside.json", "{\"name\": \"outside\"}");
    refused(
        &module_outside,
        &[STABLE, TAG, COMMIT, PAYLOAD],
        "a module file above the manifest",
        "outside the payload",
    );

    // A local source left in a module file: a directory Flathub's builder does not have.
    let local = altered(MLUCAS, &|module| {
        if let Some(sources) = module["sources"].as_sequence_mut() {
            sources.push(parse(r#"{"type": "dir", "path": "../.."}"#));
        }
    });
    refused(
        &local,
        &[STABLE, TAG, COMMIT, PAYLOAD],
        "a dir source in a module",
        "local source",
    );
}

#[test]
fn ambiguous_manifests_and_malformed_inputs_are_refused() {
    let app = app_index(&parse(&repo::read(STABLE)));
    let dir_of = |manifest: &Value| {
        manifest["modules"][app]["sources"]
            .as_sequence()
            .and_then(|sources| {
                sources
                    .iter()
                    .find(|source| source["type"].as_str() == Some("dir"))
            })
            .cloned()
            .unwrap_or_else(|| panic!("a dir source"))
    };
    let second_dir = altered(STABLE, &|manifest| {
        let dir = dir_of(manifest);
        if let Some(sources) = manifest["modules"][app]["sources"].as_sequence_mut() {
            sources.push(dir);
        }
    });
    let no_dir = altered(STABLE, &|manifest| {
        if let Some(sources) = manifest["modules"][app]["sources"].as_sequence_mut() {
            sources.retain(|source| source["type"].as_str() != Some("dir"));
        }
    });
    let renamed = altered(STABLE, &|manifest| {
        manifest["modules"][app]["name"] = "app".into();
    });
    let two_apps = altered(STABLE, &|manifest| {
        let module = manifest["modules"][app].clone();
        if let Some(modules) = manifest["modules"].as_sequence_mut() {
            modules.push(module);
        }
    });
    for (case, scratch, reason) in [
        ("two dir sources", &second_dir, "2 dir sources"),
        ("no dir source", &no_dir, "0 dir sources"),
        ("no cautes module", &renamed, "0 cautes modules"),
        ("two cautes modules", &two_apps, "2 cautes modules"),
    ] {
        refused(scratch, &[STABLE, TAG, COMMIT, PAYLOAD], case, reason);
    }

    let scratch = tree();
    for (case, args, reason) in [
        (
            "a tag without v",
            [STABLE, "0.99.0", COMMIT, PAYLOAD],
            "must be vX.Y.Z",
        ),
        (
            "a pre-release tag",
            [STABLE, "v0.99.0-rc.1", COMMIT, PAYLOAD],
            "must be vX.Y.Z",
        ),
        (
            "a short commit",
            [STABLE, TAG, "0123456", PAYLOAD],
            "full 40-hex",
        ),
    ] {
        refused(&scratch, &args, case, reason);
    }
    scratch.write(&format!("{PAYLOAD}/stale"), "left over\n");
    let result = run_stable(&scratch);
    assert!(
        !result.success,
        "a payload directory in use: written, want refused:\n{}",
        result.text
    );
    assert!(
        result.text.contains("not an empty directory"),
        "{}",
        result.text
    );
    assert_eq!(
        scratch.read(&format!("{PAYLOAD}/stale")),
        "left over\n",
        "the old payload was touched"
    );
}
