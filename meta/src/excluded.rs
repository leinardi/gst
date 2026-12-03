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

//! The paths outside the hooks until they go: the top-level `exclude` of .pre-commit-config.yaml.
//! scripts/check-license-headers.sh carries the same list, since it lists files itself; the
//! `license_headers` test keeps the two equal, and the `docs` test skips the same files.

use regex::Regex;
use serde_yaml_ng::Value;

use crate::repo;

/// The pre-commit configuration, relative to the root.
pub const PRE_COMMIT_CONFIG: &str = ".pre-commit-config.yaml";

/// The top-level `exclude` pattern of a pre-commit configuration, as written.
///
/// # Errors
///
/// The configuration does not parse, or has no top-level `exclude` string.
pub fn pattern_text(config: &str) -> Result<String, String> {
    let document: Value = serde_yaml_ng::from_str(config).map_err(|error| error.to_string())?;
    document
        .get("exclude")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| "no top-level exclude string".to_owned())
}

/// The repository's exclude pattern, compiled as pre-commit applies it: searched in the
/// slash-separated path relative to the root.
///
/// # Panics
///
/// The configuration cannot be read or parsed, or the pattern does not compile.
#[must_use]
pub fn pattern() -> Regex {
    let text = pattern_text(&repo::read(PRE_COMMIT_CONFIG))
        .unwrap_or_else(|error| panic!("{PRE_COMMIT_CONFIG}: {error}"));
    Regex::new(&text).unwrap_or_else(|error| panic!("{PRE_COMMIT_CONFIG}: exclude: {error}"))
}
