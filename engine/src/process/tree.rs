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

//! The processes around an engine, read from `/proc` and signalled only through pidfds, so a pid
//! that was reused after the listing is never hit.

use std::fs;
use std::os::fd::AsFd;
use std::path::Path;

use rustix::process::{self, Pid, PidfdFlags, Signal};

/// One process, from `/proc/<pid>/stat`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub pid: i32,
    pub ppid: i32,
    pub pgrp: i32,
    /// Its start time in clock ticks since boot: with the pid, what makes it this process.
    pub start: u64,
    /// Whether it has exited and waits to be reaped.
    pub zombie: bool,
    /// Whether a signal stopped it (state `T`).
    pub stopped: bool,
}

/// Reads one process's entry, `None` when it is gone or the file does not parse.
pub(crate) fn entry(pid: i32) -> Option<Entry> {
    let text = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    parse_stat(pid, &text)
}

/// Parses the text of `/proc/<pid>/stat`: the command name sits in parentheses and may hold
/// anything, so the fields are counted after the last `)`.
pub(crate) fn parse_stat(pid: i32, text: &str) -> Option<Entry> {
    let (_, fields) = text.rsplit_once(')')?;
    let fields: Vec<&str> = fields.split_ascii_whitespace().collect();
    // After the name: state (field 3), ppid (4), pgrp (5), ..., starttime (22).
    Some(Entry {
        pid,
        ppid: fields.get(1)?.parse().ok()?,
        pgrp: fields.get(2)?.parse().ok()?,
        start: fields.get(19)?.parse().ok()?,
        zombie: *fields.first()? == "Z",
        stopped: *fields.first()? == "T",
    })
}

/// Every process `/proc` lists, as far as it can be read.
pub(crate) fn processes() -> Vec<Entry> {
    let Ok(directory) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    directory
        .filter_map(|item| item.ok()?.file_name().to_str()?.parse::<i32>().ok())
        .filter_map(entry)
        .collect()
}

/// Sends `signal` to the process `listed` names, through a pidfd: only if the process the pidfd
/// opened still has the listed start time and still passes `still` (read again after the open).
/// Whether the signal was sent.
pub(crate) fn signal(listed: &Entry, still: impl Fn(&Entry) -> bool, signal: Signal) -> bool {
    let Some(pid) = Pid::from_raw(listed.pid) else {
        return false;
    };
    let Ok(pidfd) = process::pidfd_open(pid, PidfdFlags::empty()) else {
        return false;
    };
    match entry(listed.pid) {
        Some(now) if now.start == listed.start && still(&now) => {
            process::pidfd_send_signal(pidfd.as_fd(), signal).is_ok()
        }
        Some(_) | None => false,
    }
}

/// Whether the process holds a descriptor to `file` (an absolute, canonical path).
pub(crate) fn holds(pid: i32, file: &Path) -> bool {
    let Ok(descriptors) = fs::read_dir(format!("/proc/{pid}/fd")) else {
        return false;
    };
    descriptors
        .filter_map(Result::ok)
        .any(|descriptor| fs::read_link(descriptor.path()).is_ok_and(|target| target == file))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fields_are_counted_after_the_name() {
        let text = "4242 (a) b (c) R 17 4242 4242 0 -1 4194560 100 0 0 0 1 2 0 0 20 0 1 0 987654 \
                    1000 100 18446744073709551615";
        let entry = parse_stat(4242, text).unwrap();
        assert_eq!(
            entry,
            Entry {
                pid: 4242,
                ppid: 17,
                pgrp: 4242,
                start: 987_654,
                zombie: false,
                stopped: false,
            }
        );
        assert_eq!(parse_stat(1, "1 (init) S 0"), None);
        let zombie = parse_stat(7, "7 (x) Z 1 7 7 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 55 0 0").unwrap();
        assert!(zombie.zombie);
        let stopped =
            parse_stat(8, "8 (x) T 1 8 8 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 56 0 0").unwrap();
        assert!(stopped.stopped && !stopped.zombie);
    }

    #[test]
    fn this_process_is_listed() {
        let me = i32::try_from(std::process::id()).unwrap();
        let mine = entry(me).unwrap();
        assert!(processes().contains(&mine));
    }
}
