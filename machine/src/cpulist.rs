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

//! The CPU list syntax of the kernel (`0-3,8,10-11`), as in `possible`, `online` and
//! `shared_cpu_list`.

use std::{fmt, ops::RangeInclusive, str::FromStr};

use serde::{Deserialize, Serialize};

/// A set of logical CPU numbers, kept as the sorted, merged ranges of the list.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct CpuList {
    ranges: Vec<RangeInclusive<u32>>,
}

/// A CPU list that does not follow the kernel's syntax.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("invalid CPU list {list:?}")]
pub struct ParseCpuListError {
    list: String,
}

impl CpuList {
    /// The number of CPUs in the list.
    #[must_use]
    pub fn len(&self) -> u64 {
        self.ranges
            .iter()
            .map(|range| u64::from(range.end() - range.start()) + 1)
            .sum()
    }

    /// Whether the list is empty (an empty file).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    /// Whether `cpu` is in the list.
    #[must_use]
    pub fn contains(&self, cpu: u32) -> bool {
        self.ranges.iter().any(|range| range.contains(&cpu))
    }

    /// The CPUs in ascending order.
    pub fn iter(&self) -> impl Iterator<Item = u32> + '_ {
        self.ranges.iter().flat_map(Clone::clone)
    }
}

impl Ord for CpuList {
    /// By the ranges, as pairs of first and last CPU; the ranges are kept merged and sorted, so this
    /// agrees with equality.
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        let pairs = |list: &Self| -> Vec<(u32, u32)> {
            list.ranges
                .iter()
                .map(|range| (*range.start(), *range.end()))
                .collect()
        };
        pairs(self).cmp(&pairs(other))
    }
}

impl PartialOrd for CpuList {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl FromIterator<u32> for CpuList {
    fn from_iter<I: IntoIterator<Item = u32>>(cpus: I) -> Self {
        let mut cpus: Vec<u32> = cpus.into_iter().collect();
        cpus.sort_unstable();
        cpus.dedup();
        let mut ranges: Vec<RangeInclusive<u32>> = Vec::new();
        for cpu in cpus {
            if let Some(last) = ranges.last_mut()
                && last.end().checked_add(1) == Some(cpu)
            {
                *last = *last.start()..=cpu;
            } else {
                ranges.push(cpu..=cpu);
            }
        }
        Self { ranges }
    }
}

impl FromStr for CpuList {
    type Err = ParseCpuListError;

    fn from_str(list: &str) -> Result<Self, Self::Err> {
        let invalid = || ParseCpuListError {
            list: list.to_owned(),
        };
        let trimmed = list.trim();
        let mut ranges: Vec<RangeInclusive<u32>> = Vec::new();
        if trimmed.is_empty() {
            return Ok(Self { ranges });
        }
        for item in trimmed.split(',') {
            let (low, high) = item.split_once('-').unwrap_or((item, item));
            let low: u32 = parse_number(low).ok_or_else(invalid)?;
            let high: u32 = parse_number(high).ok_or_else(invalid)?;
            if low > high {
                return Err(invalid());
            }
            ranges.push(low..=high);
        }
        ranges.sort_by_key(|range| *range.start());
        let mut merged: Vec<RangeInclusive<u32>> = Vec::with_capacity(ranges.len());
        for range in ranges {
            if let Some(previous) = merged.last_mut()
                && *range.start() <= previous.end().saturating_add(1)
            {
                let end = (*previous.end()).max(*range.end());
                *previous = *previous.start()..=end;
                continue;
            }
            merged.push(range);
        }
        Ok(Self { ranges: merged })
    }
}

/// A decimal number of digits only, as the kernel writes it.
fn parse_number(text: &str) -> Option<u32> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

impl fmt::Display for CpuList {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, range) in self.ranges.iter().enumerate() {
            if index > 0 {
                formatter.write_str(",")?;
            }
            if range.start() == range.end() {
                write!(formatter, "{}", range.start())?;
            } else {
                write!(formatter, "{}-{}", range.start(), range.end())?;
            }
        }
        Ok(())
    }
}

impl Serialize for CpuList {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for CpuList {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn parses_the_kernel_syntax() {
        let list: CpuList = "0-3,8,10-11\n".parse().unwrap();
        assert_eq!(list.len(), 7);
        assert_eq!(list.iter().collect::<Vec<_>>(), [0, 1, 2, 3, 8, 10, 11]);
        assert!(list.contains(10));
        assert!(!list.contains(9));
        assert_eq!(list.to_string(), "0-3,8,10-11");
    }

    #[test]
    fn merges_overlapping_ranges() {
        let list: CpuList = "4-7,0-4,9".parse().unwrap();
        assert_eq!(list.to_string(), "0-7,9");
    }

    #[test]
    fn collects_into_ranges() {
        let list: CpuList = [8, 1, 0, 2, 3, 10, 11, 3].into_iter().collect();
        assert_eq!(list.to_string(), "0-3,8,10-11");
    }

    #[test]
    fn an_empty_file_is_an_empty_list() {
        let list: CpuList = "\n".parse().unwrap();
        assert!(list.is_empty());
        assert_eq!(list.len(), 0);
    }

    #[test]
    fn rejects_what_the_kernel_never_writes() {
        for list in ["3-1", "a", "1-", "-1", "1,,2", "+1", "1 - 2"] {
            assert!(list.parse::<CpuList>().is_err(), "{list:?}");
        }
    }

    #[test]
    fn counts_the_whole_range_without_overflow() {
        let list: CpuList = "0-4294967295".parse().unwrap();
        assert_eq!(list.len(), 1 << 32);
    }

    proptest! {
        #[test]
        fn display_round_trips(cpus in proptest::collection::btree_set(0_u32..300, 0..64)) {
            let text = cpus.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
            let list: CpuList = text.parse().unwrap();
            prop_assert_eq!(list.iter().collect::<Vec<_>>(), cpus.iter().copied().collect::<Vec<_>>());
            let again: CpuList = list.to_string().parse().unwrap();
            prop_assert_eq!(again, list);
        }
    }
}
