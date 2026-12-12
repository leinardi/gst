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

//! Private values stay private (architecture.md, "Decided during implementation"): in the
//! application only the Hardware view model reads a `machine::Private` value with `expose`, and
//! only while "Show Serial Numbers" is on; in `engine` only `RunPrivate::of`, which takes the
//! values a run keeps in `private.json`. Every other module of `src/` and `engine/` reads none.

use std::fs;
use std::path::Path;

use meta::repo;

/// The application's sources, and the engine's.
const SOURCES: [&str; 2] = ["src", "engine/src"];

/// The files that may call `expose`: the Hardware view model and its tests, and the record's
/// private values, in the one function [`ENGINE_FUNCTION`].
const ALLOWED: [&str; 3] = [
    "src/hardware_view_model.rs",
    "src/hardware_view_model/tests.rs",
    ENGINE_FILE,
];

/// The file of `engine` that may call `expose`.
const ENGINE_FILE: &str = "engine/src/record/private.rs";

/// The one function of [`ENGINE_FILE`] that may call it.
const ENGINE_FUNCTION: &str = "    pub fn of(";

/// The lines, from 1, of the body of [`ENGINE_FUNCTION`] in [`ENGINE_FILE`].
fn engine_function(root: &Path) -> std::ops::RangeInclusive<usize> {
    let path = root.join(ENGINE_FILE);
    let content =
        fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let lines: Vec<&str> = content.lines().collect();
    let start = lines
        .iter()
        .position(|line| line.starts_with(ENGINE_FUNCTION))
        .unwrap_or_else(|| panic!("{ENGINE_FILE} has no {ENGINE_FUNCTION:?}"));
    let end = lines[start..]
        .iter()
        .position(|line| *line == "    }")
        .unwrap_or_else(|| panic!("{ENGINE_FUNCTION:?} has no end"));
    (start + 1)..=(start + end + 1)
}

/// The lines of the Rust sources under `directory` that call `expose`, as `file:line: text`,
/// with the files they are in and the line numbers, from 1.
fn calls(root: &Path, directory: &Path) -> Vec<(String, usize, String)> {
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
                let relative = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .into_owned();
                found.extend(content.lines().enumerate().filter_map(|(index, line)| {
                    let code = line.split("//").next().unwrap_or_default();
                    code.contains("expose(").then(|| {
                        (
                            relative.clone(),
                            index + 1,
                            format!("{relative}:{}: {}", index + 1, line.trim()),
                        )
                    })
                }));
            }
        }
    }
    found.sort();
    found
}

#[test]
fn only_the_hardware_view_model_and_the_record_expose_a_private_value() {
    let root = repo::path("");
    let found: Vec<(String, usize, String)> = SOURCES
        .iter()
        .flat_map(|sources| calls(&root, &repo::path(sources)))
        .collect();
    for allowed in [ALLOWED[0], ENGINE_FILE] {
        assert!(
            found.iter().any(|(file, _, _)| file == allowed),
            "{allowed} calls expose nowhere; the check would pass on nothing"
        );
    }
    let function = engine_function(&root);
    let outside: Vec<&str> = found
        .iter()
        .filter(|(file, line, _)| {
            !ALLOWED.contains(&file.as_str()) || (file == ENGINE_FILE && !function.contains(line))
        })
        .map(|(_, _, line)| line.as_str())
        .collect();
    assert!(
        outside.is_empty(),
        "a private value exposed outside the Hardware view model and RunPrivate::of:\n{}",
        outside.join("\n")
    );
}
