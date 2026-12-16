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

//! The store listing as Flathub's quality guidelines review it (docs/internal/release.md, "The
//! listing"), the rules `appstreamcli` does not check: a name shorter than 20 characters, a
//! summary of at most 35, a light and a dark brand colour, and a caption for every screenshot,
//! one sentence without a full stop. GX52 was asked for the summary and the colours after its
//! `1.0.0`; Cautes has them before its first submission.

use std::sync::LazyLock;

use meta::repo;
use regex::Regex;

const METAINFO: &str = "data/com.leinardi.Cautes.metainfo.xml.in.in";

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|error| panic!("invalid pattern {pattern}: {error}"))
}

static NAME: LazyLock<Regex> = LazyLock::new(|| regex(r"(?m)^  <name>([^<]*)</name>$"));
static SUMMARY: LazyLock<Regex> = LazyLock::new(|| regex(r"(?m)^  <summary>([^<]*)</summary>$"));
static COLOR: LazyLock<Regex> = LazyLock::new(|| {
    regex(r#"<color type="primary" scheme_preference="(light|dark)">#[0-9a-f]{6}</color>"#)
});
static SCREENSHOT: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?s)<screenshot(?: [^>]*)?>(.*?)</screenshot>"));
static CAPTION: LazyLock<Regex> = LazyLock::new(|| regex(r"<caption>([^<]*)</caption>"));

/// Every rule of the listing `metainfo` breaks.
fn problems(metainfo: &str) -> Vec<String> {
    let mut problems = Vec::new();
    match NAME.captures(metainfo) {
        Some(name) if name[1].chars().count() < 20 => {}
        Some(name) => problems.push(format!(
            "the name {:?} is 20 characters or longer",
            &name[1]
        )),
        None => problems.push("no <name>".to_owned()),
    }
    match SUMMARY.captures(metainfo) {
        Some(summary) if summary[1].chars().count() <= 35 => {}
        Some(summary) => problems.push(format!(
            "the summary {:?} is longer than 35 characters",
            &summary[1]
        )),
        None => problems.push("no <summary>".to_owned()),
    }
    let schemes: Vec<&str> = COLOR
        .captures_iter(metainfo)
        .filter_map(|captures| captures.get(1).map(|scheme| scheme.as_str()))
        .collect();
    if schemes != ["light", "dark"] {
        problems.push(format!(
            "the brand colours are {schemes:?}, want one light and one dark"
        ));
    }
    let mut count = 0;
    for screenshot in SCREENSHOT.captures_iter(metainfo) {
        count += 1;
        let captions: Vec<&str> = CAPTION
            .captures_iter(&screenshot[1])
            .filter_map(|captures| captures.get(1).map(|caption| caption.as_str()))
            .collect();
        match captions.as_slice() {
            [""] => {
                problems.push(format!("screenshot {count} has an empty caption"));
            }
            [caption] if caption.ends_with('.') || caption.contains(". ") => problems.push(
                format!("the caption {caption:?} is not one sentence without a full stop"),
            ),
            [_] => {}
            _ => problems.push(format!(
                "screenshot {count} has {} captions",
                captions.len()
            )),
        }
    }
    if count == 0 {
        problems.push("no <screenshot>".to_owned());
    }
    problems
}

#[test]
fn the_listing_follows_flathub_s_quality_guidelines() {
    let problems = problems(&repo::read(METAINFO));
    assert!(problems.is_empty(), "{METAINFO}:\n{}", problems.join("\n"));
}

fn listing(name: &str, summary: &str, colors: &str, captions: &[&str]) -> String {
    let mut screenshots = String::new();
    for caption in captions {
        screenshots.push_str("<screenshot><caption>");
        screenshots.push_str(caption);
        screenshots.push_str("</caption></screenshot>\n");
    }
    format!(
        "<component>\n  <name>{name}</name>\n  <summary>{summary}</summary>\n\
         <branding>{colors}</branding>\n{screenshots}</component>\n"
    )
}

const COLORS: &str = r#"<color type="primary" scheme_preference="light">#99c1f1</color>
<color type="primary" scheme_preference="dark">#153f7a</color>"#;

#[test]
fn the_rules_accept_a_good_listing_and_refuse_each_fault() {
    assert_eq!(
        problems(&listing(
            "Cautes",
            "Stress-test processor and memory",
            COLORS,
            &["Run a test"]
        )),
        Vec::<String>::new()
    );
    for (case, metainfo) in [
        (
            "a 20-character name",
            listing(
                "Cautes Cautes Cautes Cautes Cautes.",
                "Short",
                COLORS,
                &["A"],
            ),
        ),
        (
            "a 36-character summary",
            listing("Cautes", &"s".repeat(36), COLORS, &["A"]),
        ),
        (
            "no dark colour",
            listing(
                "Cautes",
                "Short",
                r#"<color type="primary" scheme_preference="light">#99c1f1</color>"#,
                &["A"],
            ),
        ),
        (
            "a full stop",
            listing("Cautes", "Short", COLORS, &["Run a test."]),
        ),
        (
            "two sentences",
            listing("Cautes", "Short", COLORS, &["Run a test. Then another"]),
        ),
        (
            "an empty caption",
            listing("Cautes", "Short", COLORS, &[""]),
        ),
        ("no screenshot", listing("Cautes", "Short", COLORS, &[])),
    ] {
        assert_eq!(
            problems(&metainfo).len(),
            1,
            "{case}: {:#?}",
            problems(&metainfo)
        );
    }
}
