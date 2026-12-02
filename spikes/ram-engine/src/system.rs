// Spike tool, not part of the application. GPL-3.0-or-later.
//! What the kernel tells an unprivileged process about memory, read from /proc.

use std::fs;

fn field_kb(text: &str, key: &str) -> Option<u64> {
    text.lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix(':'))
        .and_then(|rest| rest.split_whitespace().next()?.parse().ok())
}

/// A field of /proc/meminfo in kB, such as `MemAvailable`.
pub fn meminfo_kb(key: &str) -> Option<u64> {
    field_kb(&fs::read_to_string("/proc/meminfo").ok()?, key)
}

/// How much of this process is in swap, in kB.
pub fn own_swap_kb() -> Option<u64> {
    field_kb(&fs::read_to_string("/proc/self/status").ok()?, "VmSwap")
}

/// How much of this process is backed by transparent huge pages, in kB.
pub fn own_huge_pages_kb() -> Option<u64> {
    field_kb(
        &fs::read_to_string("/proc/self/smaps_rollup").ok()?,
        "AnonHugePages",
    )
}

/// Share of the last 10 s in which some task was stalled on memory, in percent.
pub fn memory_pressure() -> Option<f64> {
    let text = fs::read_to_string("/proc/pressure/memory").ok()?;
    let some = text.lines().find(|line| line.starts_with("some"))?;
    some.split_whitespace()
        .find_map(|part| part.strip_prefix("avg10=")?.parse().ok())
}

/// Makes this process the preferred victim of the kernel's out-of-memory killer, so that it
/// goes before the user interface. Raising the score needs no privilege.
pub fn prefer_as_oom_victim() -> bool {
    fs::write("/proc/self/oom_score_adj", "1000").is_ok()
}
