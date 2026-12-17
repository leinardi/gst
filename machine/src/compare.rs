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

//! The host-against-Flatpak comparison: three snapshots of one machine (the host, the sandbox,
//! the host again, read in that order within a minute) and what their differences mean.
//!
//! A snapshot is compared as the JSON it is published as, field by field (each leaf, by its JSON
//! pointer). The **stable** fields (topology, features, sensor identities and limits, memory
//! modules, system) must be equal; the **live** fields (clocks, load counters, counters, memory
//! totals and pressure, sensor values, power supply state and RAPL energy) are compared by whether
//! a value is there and, when it is not, by the reason, never by the value. The one field spike 4
//! expects to differ is the os-release path, which the sandbox reads from `/run/host`.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What three snapshots say about the sandbox.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// The sandbox reads what the host reads.
    Equal,
    /// A stable field is different in the sandbox from both host reads.
    Difference,
    /// No stable difference, but a live field the two host reads agree on is there in one and
    /// not the other, or missing for another reason: not yet a difference, since the sandbox read
    /// may have landed in a brief `ENODATA`.
    Suspect,
    /// No difference and no suspect, but the two host reads disagree: the machine changed while
    /// it was read.
    StateChange,
}

impl Outcome {
    /// The exit status that gives the outcome: 0 equal, 1 difference, 2 state change, 4 suspect
    /// (3, inconclusive, is the script's).
    #[must_use]
    pub const fn exit_status(self) -> u8 {
        match self {
            Self::Equal => 0,
            Self::Difference => 1,
            Self::StateChange => 2,
            Self::Suspect => 4,
        }
    }
}

/// One field and what each read found there: the JSON of a stable value, `*` for a live value,
/// the reason of no value, or nothing when the field is not there.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Mismatch {
    /// The JSON pointer of the field.
    pub field: String,
    /// The first host read.
    pub host_before: Option<String>,
    /// The sandbox read.
    pub sandbox: Option<String>,
    /// The second host read.
    pub host_after: Option<String>,
}

/// The outcome of a triple, with the fields behind it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comparison {
    /// What the triple says.
    pub outcome: Outcome,
    /// The stable fields the sandbox reads differently from both host reads.
    pub differences: Vec<Mismatch>,
    /// The live fields the sandbox reads differently.
    pub suspects: Vec<Mismatch>,
    /// The fields the two host reads disagree on.
    pub changes: Vec<Mismatch>,
    /// The fields expected to differ in the sandbox, and how they did.
    pub expected: Vec<Mismatch>,
}

/// Compares the snapshots of a triple: the host, the sandbox, the host again.
#[must_use]
pub fn triple(host_before: &Value, sandbox: &Value, host_after: &Value) -> Comparison {
    let [before, inside, after] = [host_before, sandbox, host_after].map(|snapshot| {
        let mut fields = BTreeMap::new();
        flatten(snapshot, &mut Vec::new(), false, &mut fields);
        fields
    });
    let all: BTreeSet<&String> = before
        .keys()
        .chain(inside.keys())
        .chain(after.keys())
        .collect();
    let mut comparison = Comparison {
        outcome: Outcome::Equal,
        differences: Vec::new(),
        suspects: Vec::new(),
        changes: Vec::new(),
        expected: Vec::new(),
    };
    for field in all {
        let mismatch = Mismatch {
            field: field.clone(),
            host_before: before.get(field).map(|leaf| leaf.text.clone()),
            sandbox: inside.get(field).map(|leaf| leaf.text.clone()),
            host_after: after.get(field).map(|leaf| leaf.text.clone()),
        };
        let hosts_agree = mismatch.host_before == mismatch.host_after;
        if hosts_agree && mismatch.sandbox == mismatch.host_before {
            continue;
        }
        let live = [&before, &inside, &after]
            .iter()
            .any(|fields| fields.get(field).is_some_and(|leaf| leaf.live));
        let sandbox_alone =
            mismatch.sandbox != mismatch.host_before && mismatch.sandbox != mismatch.host_after;
        let list = if EXPECTED.contains(&field.as_str()) {
            &mut comparison.expected
        } else if !live && sandbox_alone {
            &mut comparison.differences
        } else if !hosts_agree {
            &mut comparison.changes
        } else {
            &mut comparison.suspects
        };
        list.push(mismatch);
    }
    comparison.outcome = if !comparison.differences.is_empty() {
        Outcome::Difference
    } else if !comparison.suspects.is_empty() {
        Outcome::Suspect
    } else if !comparison.changes.is_empty() {
        Outcome::StateChange
    } else {
        Outcome::Equal
    };
    comparison
}

/// The suspects found in at least two of `comparisons`, each counted once a triple: the same
/// field with the same finding on each side. These are differences.
#[must_use]
pub fn recurring(comparisons: &[Comparison]) -> Vec<Mismatch> {
    let mut seen: BTreeMap<&Mismatch, usize> = BTreeMap::new();
    for comparison in comparisons {
        let suspects: BTreeSet<&Mismatch> = comparison.suspects.iter().collect();
        for suspect in suspects {
            *seen.entry(suspect).or_default() += 1;
        }
    }
    seen.into_iter()
        .filter(|(_, count)| *count >= 2)
        .map(|(suspect, _)| suspect.clone())
        .collect()
}

/// The fields spike 4 expects the sandbox to read differently: the os-release of the host is
/// `/run/host/os-release` there.
const EXPECTED: [&str; 1] = ["/system/os/value/path"];

/// The top-level sections whose every field is live.
const LIVE_SECTIONS: [&str; 3] = ["clocks", "load", "counters"];

/// The fields of a power supply that tell what it is; the rest is its state.
const SUPPLY_IDENTITY: [&str; 3] = ["name", "kind", "scope"];

/// A field as compared, and whether it is live.
struct Leaf {
    text: String,
    live: bool,
}

/// Whether the field at `path` (its keys from the root) and everything below it is live.
fn is_live(path: &[String]) -> bool {
    let keys: Vec<&str> = path.iter().map(String::as_str).collect();
    match keys.as_slice() {
        [section, ..] if LIVE_SECTIONS.contains(section) => true,
        ["memory", "info" | "pressure", ..]
        | [
            "sensors",
            "devices",
            "value",
            _,
            "channels",
            "value",
            _,
            "value",
            ..,
        ]
        | ["power", "zones", "value", _, "energy_uj", ..] => true,
        ["power", "supplies", "value", _, field, ..] => !SUPPLY_IDENTITY.contains(field),
        _ => false,
    }
}

/// Collects the leaves of `value` by JSON pointer. A live scalar becomes `*`, but for what is
/// inside a `no_value`: the reason and its details (a bound, an errno).
fn flatten(value: &Value, path: &mut Vec<String>, live: bool, fields: &mut BTreeMap<String, Leaf>) {
    let live = live || is_live(path);
    let masked = live && !path.iter().any(|key| key == "no_value");
    match value {
        Value::Object(members) => {
            for (key, member) in members {
                path.push(key.clone());
                flatten(member, path, live, fields);
                path.pop();
            }
            if members.is_empty() {
                insert(path, "{}".to_owned(), live, fields);
            }
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                path.push(index.to_string());
                flatten(item, path, live, fields);
                path.pop();
            }
            if items.is_empty() {
                insert(path, "[]".to_owned(), live, fields);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {
            let text = if masked {
                "*".to_owned()
            } else {
                value.to_string()
            };
            insert(path, text, live, fields);
        }
    }
}

fn insert(path: &[String], text: String, live: bool, fields: &mut BTreeMap<String, Leaf>) {
    let mut pointer = String::new();
    for key in path {
        pointer.push('/');
        pointer.push_str(&key.replace('~', "~0").replace('/', "~1"));
    }
    fields.insert(pointer, Leaf { text, live });
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn snapshot(cpus: u32, clock: &Value, kernel: &str) -> Value {
        json!({
            "topology": {"cpus": (0..cpus).map(|id| json!({"id": id})).collect::<Vec<_>>()},
            "clocks": {"cpus": clock},
            "sensors": {"devices": {"value": [{
                "driver": {"value": "k10temp"},
                "channels": {"value": [{"label": {"value": "Tctl"}, "value": {"value": 41_000},
                    "limits": [{"kind": "max", "value": {"value": 95_000}}]}]}
            }]}},
            "system": {"kernel": {"value": kernel}, "os": {"value": {"path": "/etc/os-release"}}}
        })
    }

    fn value(khz: u32) -> Value {
        json!({"value": [{"current": {"value": {"khz": khz, "source": "momentary"}}}]})
    }

    fn missing(reason: &str) -> Value {
        json!({"no_value": {"reason": reason}})
    }

    #[test]
    fn live_values_that_move_are_equal() {
        let comparison = triple(
            &snapshot(2, &value(3_400_000), "7.0"),
            &snapshot(2, &value(2_200_000), "7.0"),
            &snapshot(2, &value(4_900_000), "7.0"),
        );
        assert_eq!(comparison.outcome, Outcome::Equal, "{comparison:?}");
    }

    #[test]
    fn a_sensor_value_moves_but_its_limit_may_not() {
        let host = snapshot(2, &value(1), "7.0");
        let mut inside = host.clone();
        inside["sensors"]["devices"]["value"][0]["channels"]["value"][0]["value"]["value"] =
            json!(57_000);
        assert_eq!(triple(&host, &inside, &host).outcome, Outcome::Equal);
        inside["sensors"]["devices"]["value"][0]["channels"]["value"][0]["limits"][0]["value"]["value"] =
            json!(105_000);
        let comparison = triple(&host, &inside, &host);
        assert_eq!(comparison.outcome, Outcome::Difference);
        assert_eq!(
            comparison.differences[0].field,
            "/sensors/devices/value/0/channels/value/0/limits/0/value/value"
        );
    }

    #[test]
    fn a_stable_difference_is_a_difference() {
        let host = snapshot(4, &value(1), "7.0");
        let comparison = triple(&host, &snapshot(2, &value(1), "7.0"), &host);
        assert_eq!(comparison.outcome, Outcome::Difference);
        assert_eq!(
            comparison
                .differences
                .iter()
                .map(|mismatch| mismatch.field.as_str())
                .collect::<Vec<_>>(),
            ["/topology/cpus/2/id", "/topology/cpus/3/id"]
        );
        assert_eq!(comparison.differences[0].sandbox, None);
        assert_eq!(comparison.differences[0].host_before.as_deref(), Some("2"));
    }

    #[test]
    fn a_live_field_missing_in_the_sandbox_alone_is_a_suspect() {
        let host = snapshot(2, &value(1), "7.0");
        let comparison = triple(&host, &snapshot(2, &missing("no_value_now"), "7.0"), &host);
        assert_eq!(comparison.outcome, Outcome::Suspect, "{comparison:?}");
        assert_eq!(comparison.differences, [] as [crate::compare::Mismatch; 0]);
        assert!(comparison.suspects.iter().any(|mismatch| {
            mismatch.field == "/clocks/cpus/no_value/reason"
                && mismatch.sandbox.as_deref() == Some("\"no_value_now\"")
                && mismatch.host_before.is_none()
        }));
    }

    #[test]
    fn host_reads_that_disagree_are_a_state_change() {
        let comparison = triple(
            &snapshot(2, &value(1), "7.0"),
            &snapshot(2, &missing("no_value_now"), "7.0"),
            &snapshot(2, &missing("no_value_now"), "7.0"),
        );
        assert_eq!(comparison.outcome, Outcome::StateChange, "{comparison:?}");
        assert_eq!(comparison.suspects, [] as [crate::compare::Mismatch; 0]);
    }

    #[test]
    fn a_stable_field_the_sandbox_reads_unlike_both_host_reads_is_a_difference() {
        let comparison = triple(
            &snapshot(2, &value(1), "7.0"),
            &snapshot(2, &value(1), "6.8"),
            &snapshot(2, &value(1), "7.1"),
        );
        assert_eq!(comparison.outcome, Outcome::Difference);
        assert_eq!(comparison.differences[0].field, "/system/kernel/value");
    }

    #[test]
    fn the_details_of_a_reason_are_compared() {
        let unreadable = |errno: i32| json!({"no_value": {"reason": "unreadable", "errno": errno}});
        let host = snapshot(2, &unreadable(5), "7.0");
        assert_eq!(triple(&host, &host, &host).outcome, Outcome::Equal);
        let comparison = triple(&host, &snapshot(2, &unreadable(6), "7.0"), &host);
        assert_eq!(comparison.outcome, Outcome::Suspect);
        assert_eq!(comparison.suspects[0].field, "/clocks/cpus/no_value/errno");
    }

    #[test]
    fn a_stable_field_the_host_changes_is_a_state_change_too() {
        let comparison = triple(
            &snapshot(2, &value(1), "7.0"),
            &snapshot(2, &value(1), "7.0"),
            &snapshot(2, &value(1), "7.1"),
        );
        assert_eq!(comparison.outcome, Outcome::StateChange);
    }

    #[test]
    fn the_os_release_path_is_expected_to_differ() {
        let host = snapshot(2, &value(1), "7.0");
        let mut inside = host.clone();
        inside["system"]["os"]["value"]["path"] = json!("/run/host/os-release");
        let comparison = triple(&host, &inside, &host);
        assert_eq!(comparison.outcome, Outcome::Equal);
        assert_eq!(comparison.expected.len(), 1);
    }

    #[test]
    fn a_power_supply_state_is_live_and_its_kind_is_not() {
        let supply = |status: &str, kind: &str| {
            json!({"power": {"supplies": {"value": [
                {"name": "BAT0", "kind": {"value": kind}, "status": {"value": status}}
            ]}}})
        };
        let host = supply("Charging", "Battery");
        assert_eq!(
            triple(&host, &supply("Full", "Battery"), &host).outcome,
            Outcome::Equal
        );
        assert_eq!(
            triple(&host, &supply("Charging", "Mains"), &host).outcome,
            Outcome::Difference
        );
    }

    #[test]
    fn a_suspect_in_two_triples_recurs_and_one_alone_does_not() {
        let host = snapshot(2, &value(1), "7.0");
        let suspect = triple(&host, &snapshot(2, &missing("no_value_now"), "7.0"), &host);
        // Another field gone: a sensor value.
        let mut elsewhere = host.clone();
        elsewhere["sensors"]["devices"]["value"][0]["channels"]["value"][0]["value"] =
            missing("no_value_now");
        let other = triple(&host, &elsewhere, &host);
        let equal = triple(&host, &host, &host);
        assert_eq!(
            recurring(&[suspect.clone(), equal.clone()]),
            [] as [crate::compare::Mismatch; 0]
        );
        assert_eq!(
            recurring(&[suspect.clone(), other]),
            [] as [crate::compare::Mismatch; 0]
        );
        let recurring = recurring(&[suspect.clone(), equal, suspect]);
        assert_ne!(recurring, [] as [crate::compare::Mismatch; 0]);
        assert!(
            recurring
                .iter()
                .any(|mismatch| mismatch.field == "/clocks/cpus/no_value/reason")
        );
    }

    #[test]
    fn exit_statuses_are_the_documented_ones() {
        assert_eq!(
            [
                Outcome::Equal,
                Outcome::Difference,
                Outcome::StateChange,
                Outcome::Suspect
            ]
            .map(Outcome::exit_status),
            [0, 1, 2, 4]
        );
    }
}
