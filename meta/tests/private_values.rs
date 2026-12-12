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
//! application only the
//! Hardware view model reads a `machine::Private` value with `expose`, and only while "Show Serial
//! Numbers" is on. Every other module of `src/` reads none.

use std::fs;
use std::path::Path;

use meta::repo;

/// The application's sources.
const SOURCES: &str = "src";

/// The files that may call `expose`: the Hardware view model and its tests.
const ALLOWED: [&str; 2] = [
    "src/hardware_view_model.rs",
    "src/hardware_view_model/tests.rs",
];

/// The lines of the Rust sources under `directory` that call `expose`, as `file:line: text`,
/// with the files they are in.
fn calls(root: &Path, directory: &Path) -> Vec<(String, String)> {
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
fn only_the_hardware_view_model_exposes_a_private_value() {
    let root = repo::path("");
    let found = calls(&root, &repo::path(SOURCES));
    assert!(
        found.iter().any(|(file, _)| file == ALLOWED[0]),
        "{} calls expose nowhere; the check would pass on nothing",
        ALLOWED[0]
    );
    let outside: Vec<&str> = found
        .iter()
        .filter(|(file, _)| !ALLOWED.contains(&file.as_str()))
        .map(|(_, line)| line.as_str())
        .collect();
    assert!(
        outside.is_empty(),
        "a private value exposed outside the Hardware view model:\n{}",
        outside.join("\n")
    );
}
