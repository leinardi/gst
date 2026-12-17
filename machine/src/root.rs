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

//! The directory that stands for `/`: every read of the crate goes through a [`Root`].
//!
//! A root is live (a directory of the running machine, `/` itself or a tree of plain files), recording
//! (live, and keeping the first observation of every operation, see [`crate::recording`]) or a
//! replay of a recording. Paths are absolute in the machine's view (`/sys/...`); symbolic links are
//! resolved by the root itself, so that `..` and absolute link targets stay inside it.

use std::{
    collections::{BTreeMap, VecDeque},
    fmt, fs,
    io::{self, Read},
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
};

use serde::{Deserialize, Serialize};

use crate::{
    cpulist::CpuList,
    recording::{Observations, Recording},
};

/// The error numbers of Linux that decide an outcome. They are the same on every architecture Cautes
/// supports (x86-64 and aarch64 both use the generic table).
pub(crate) mod errno {
    pub(crate) const EPERM: i32 = 1;
    pub(crate) const ENOENT: i32 = 2;
    pub(crate) const EAGAIN: i32 = 11;
    pub(crate) const EACCES: i32 = 13;
    pub(crate) const ENOTDIR: i32 = 20;
    pub(crate) const ELOOP: i32 = 40;
    pub(crate) const ENODATA: i32 = 61;
}

/// The file a hand-built tree puts in an empty directory so that git keeps it; never listed. No
/// file of `/sys`, `/proc` or `/run/udev` has this name.
const GIT_KEEP: &str = ".gitkeep";

/// The most symbolic links one path may go through, as the kernel's `MAXSYMLINKS`.
const MAX_LINKS: usize = 40;

/// The largest number of bytes a read accepts; a file over it is [`Failure::TooLarge`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Bound(u64);

impl Bound {
    /// A sysfs attribute: the kernel fills at most one page.
    pub const ATTRIBUTE: Self = Self(4 * 1024);
    /// An SPD EEPROM image: 512 bytes for DDR4, 1024 for DDR5.
    pub const SPD: Self = Self(1024);
    /// A file of the udev database: a device's properties, a few kilobytes even for the DMI device.
    pub const UDEV_DATA: Self = Self(64 * 1024);
    /// The ceiling of the bounds that scale with the number of CPUs.
    pub const CEILING: Self = Self(16 * 1024 * 1024);
    /// `/proc/cpuinfo`, per possible CPU: about 1.5 KiB on x86-64 today, with room for longer flag
    /// lists.
    pub const CPUINFO_PER_CPU: Self = Self(16 * 1024);
    /// `/proc/stat` without its CPU rows: the `intr` line has one number per interrupt.
    pub const STAT_BASE: Self = Self(256 * 1024);
    /// `/proc/stat`, per possible CPU: one row of ten counters.
    pub const STAT_PER_CPU: Self = Self(1024);
    /// `/proc/interrupts` without its CPU columns: the names of the rows.
    pub const INTERRUPTS_BASE: Self = Self(256 * 1024);
    /// `/proc/interrupts`, per possible CPU: a column of up to eleven characters in each of some
    /// thousand rows (per-CPU vectors grow with the machine too).
    pub const INTERRUPTS_PER_CPU: Self = Self(32 * 1024);

    /// A bound of `bytes` bytes.
    #[must_use]
    pub const fn bytes(bytes: u64) -> Self {
        Self(bytes)
    }

    /// The number of bytes.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }

    /// `base` plus `per_cpu` times `cpus`, at most [`Bound::CEILING`].
    #[must_use]
    pub fn per_cpu(base: Self, per_cpu: Self, cpus: u64) -> Self {
        Self(
            per_cpu
                .0
                .saturating_mul(cpus)
                .saturating_add(base.0)
                .min(Self::CEILING.0),
        )
    }
}

impl fmt::Display for Bound {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} bytes", self.0)
    }
}

/// Why an operation of a [`Root`] gave no value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Failure {
    /// No such file (`ENOENT`, `ENOTDIR`).
    Absent,
    /// The replayed recording never saw this operation: absent, as far as the recording knows.
    NotRecorded,
    /// The file exists and has no value now (`ENODATA`, `EAGAIN`).
    NoValueNow,
    /// Not readable without privileges (`EACCES`, `EPERM`).
    Denied,
    /// Larger than the bound of the read; nothing of it is used.
    TooLarge {
        /// The bound the file exceeded.
        bound: Bound,
    },
    /// The contents are not UTF-8 where text was expected.
    NotText,
    /// Any other error, with its error number where there is one.
    Unreadable {
        /// The error number, `None` for an error that has none.
        errno: Option<i32>,
    },
}

impl Failure {
    /// The outcome an I/O error stands for.
    #[must_use]
    pub fn from_io(error: &io::Error) -> Self {
        match error.raw_os_error() {
            Some(errno::ENOENT | errno::ENOTDIR) => Self::Absent,
            Some(errno::ENODATA | errno::EAGAIN) => Self::NoValueNow,
            Some(errno::EACCES | errno::EPERM) => Self::Denied,
            errno => Self::Unreadable { errno },
        }
    }
}

/// The result of an operation of a [`Root`].
pub type Outcome<T> = Result<T, Failure>;

/// The directory that stands for `/`. Cheap to clone; clones share one view.
#[derive(Clone)]
pub struct Root {
    inner: Arc<Inner>,
}

struct Inner {
    backend: Backend,
    flatpak: bool,
}

enum Backend {
    Live(Live),
    Recording {
        origin: Origin,
        seen: Mutex<Observations>,
    },
    Replay(Recording),
}

/// What a recording root reads through: a live directory, or a recording replayed (a report made
/// on a demo machine).
#[derive(Clone)]
pub(crate) enum Origin {
    /// A directory of the running machine.
    Live(Live),
    /// A recording, already redacted.
    Replay(Recording),
}

impl Origin {
    fn read(&self, path: &str, bound: Bound) -> Outcome<Vec<u8>> {
        match self {
            Self::Live(live) => live.read(path, bound),
            Self::Replay(recording) => within(recording.read(path), bound),
        }
    }

    fn read_dir(&self, path: &str) -> Outcome<Vec<String>> {
        match self {
            Self::Live(live) => live.read_dir(path),
            Self::Replay(recording) => recording.read_dir(path),
        }
    }

    fn read_link(&self, path: &str) -> Outcome<String> {
        match self {
            Self::Live(live) => live.read_link(path),
            Self::Replay(recording) => recording.read_link(path),
        }
    }

    fn exists(&self, path: &str) -> bool {
        match self {
            Self::Live(live) => live.exists(path),
            Self::Replay(recording) => recording.exists(path),
        }
    }

    fn node(&self, path: &str) -> Node {
        match self {
            Self::Live(live) => live.node(path),
            Self::Replay(recording) => recording.node(path),
        }
    }
}

impl fmt::Debug for Root {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match &self.inner.backend {
            Backend::Live(live) => format!("live {}", live.base.display()),
            Backend::Recording {
                origin: Origin::Live(live),
                ..
            } => format!("recording {}", live.base.display()),
            Backend::Recording {
                origin: Origin::Replay(_),
                ..
            } => "recording a replay".to_owned(),
            Backend::Replay(_) => "replay".to_owned(),
        };
        formatter
            .debug_struct("Root")
            .field("kind", &kind)
            .field("flatpak", &self.inner.flatpak)
            .finish()
    }
}

/// A directory of the running machine.
#[derive(Clone)]
pub(crate) struct Live {
    base: PathBuf,
    /// Outcomes that replace the real ones, by resolved path (test-util).
    injected: BTreeMap<String, Failure>,
}

/// What a path is, as far as resolving links goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Node {
    /// A symbolic link, with its target.
    Link(String),
    /// A symbolic link whose target is not UTF-8: it is not followed, and the path is unusable.
    BadTarget,
    /// Anything else, or nothing.
    Other,
}

impl Live {
    pub(crate) fn new(base: PathBuf, injected: BTreeMap<String, Failure>) -> Self {
        Self { base, injected }
    }

    fn host_path(&self, path: &str) -> PathBuf {
        self.base.join(path.trim_start_matches('/'))
    }

    fn node(&self, path: &str) -> Node {
        let host = self.host_path(path);
        let is_link =
            fs::symlink_metadata(&host).is_ok_and(|metadata| metadata.file_type().is_symlink());
        if !is_link {
            return Node::Other;
        }
        let Ok(target) = fs::read_link(&host) else {
            return Node::Other;
        };
        target.into_os_string().into_string().map_or_else(
            |_| {
                tracing::warn!("Not following the link {path}: its target is not UTF-8");
                Node::BadTarget
            },
            Node::Link,
        )
    }

    fn read(&self, path: &str, bound: Bound) -> Outcome<Vec<u8>> {
        if let Some(failure) = self.injected.get(path) {
            return Err(*failure);
        }
        let file = fs::File::open(self.host_path(path)).map_err(|err| Failure::from_io(&err))?;
        let mut contents = Vec::new();
        file.take(bound.0.saturating_add(1))
            .read_to_end(&mut contents)
            .map_err(|err| Failure::from_io(&err))?;
        if u64::try_from(contents.len()).map_or(true, |len| len > bound.0) {
            return Err(Failure::TooLarge { bound });
        }
        Ok(contents)
    }

    fn read_dir(&self, path: &str) -> Outcome<Vec<String>> {
        if let Some(failure) = self.injected.get(path) {
            return Err(*failure);
        }
        let entries = fs::read_dir(self.host_path(path)).map_err(|err| Failure::from_io(&err))?;
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|err| Failure::from_io(&err))?;
            match entry.file_name().into_string() {
                // A tree of plain files marks an empty directory, which git does not keep, with it.
                Ok(name) if name == GIT_KEEP => {}
                Ok(name) => names.push(name),
                Err(name) => tracing::warn!("Skipping {path}/{}: not UTF-8", name.display()),
            }
        }
        names.sort();
        Ok(names)
    }

    fn read_link(&self, path: &str) -> Outcome<String> {
        if let Some(failure) = self.injected.get(path) {
            return Err(*failure);
        }
        let target = fs::read_link(self.host_path(path)).map_err(|err| Failure::from_io(&err))?;
        target
            .into_os_string()
            .into_string()
            .map_err(|_| Failure::NotText)
    }

    fn exists(&self, path: &str) -> bool {
        match self.injected.get(path) {
            Some(Failure::Absent | Failure::NotRecorded) => false,
            Some(_) => true,
            None => fs::symlink_metadata(self.host_path(path)).is_ok(),
        }
    }
}

/// How far [`Root::resolve`] follows links.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Follow {
    /// Every component, the last one too.
    All,
    /// Every component but the last.
    Parents,
}

impl Root {
    /// A live root on the directory `base`, `/` for the running machine.
    #[must_use]
    pub fn live(base: impl Into<PathBuf>) -> Self {
        Self::from_live(Live::new(base.into(), BTreeMap::new()))
    }

    /// A live root whose operations on the given resolved paths give the given failures instead of
    /// their real outcome; for tests of outcomes a directory of files cannot produce (`ENODATA`).
    #[cfg(feature = "test-util")]
    #[must_use]
    pub fn live_with_failures(
        base: impl Into<PathBuf>,
        failures: BTreeMap<String, Failure>,
    ) -> Self {
        Self::from_live(Live::new(base.into(), failures))
    }

    fn from_live(live: Live) -> Self {
        let flatpak = live.exists(FLATPAK_INFO);
        Self {
            inner: Arc::new(Inner {
                backend: Backend::Live(live),
                flatpak,
            }),
        }
    }

    /// A recording root over `origin`; whether it runs in Flatpak is its first observation.
    pub(crate) fn recording(origin: Origin) -> Self {
        let root = Self {
            inner: Arc::new(Inner {
                backend: Backend::Recording {
                    origin,
                    seen: Mutex::new(Observations::default()),
                },
                flatpak: false,
            }),
        };
        let flatpak = root.exists(FLATPAK_INFO);
        let Ok(inner) = Arc::try_unwrap(root.inner) else {
            unreachable!("a root that was just built has no clone");
        };
        Self {
            inner: Arc::new(Inner { flatpak, ..inner }),
        }
    }

    /// A root that replays `recording`.
    pub(crate) fn replay(recording: Recording) -> Self {
        let flatpak = recording.is_flatpak();
        Self {
            inner: Arc::new(Inner {
                backend: Backend::Replay(recording),
                flatpak,
            }),
        }
    }

    /// What a recording root over this root would read through: its directory, its recording, or
    /// what it reads through itself when it records.
    pub(crate) fn origin(&self) -> Origin {
        match &self.inner.backend {
            Backend::Live(live) => Origin::Live(live.clone()),
            Backend::Recording { origin, .. } => origin.clone(),
            Backend::Replay(recording) => Origin::Replay(recording.clone()),
        }
    }

    /// Takes what a recording root observed, leaving it empty; `None` for any other root.
    pub(crate) fn take_observations(&self) -> Option<(Observations, bool)> {
        match &self.inner.backend {
            Backend::Recording { seen, .. } => {
                Some((std::mem::take(&mut *lock(seen)), self.inner.flatpak))
            }
            Backend::Live(_) | Backend::Replay(_) => None,
        }
    }

    /// Whether the machine is seen from inside a Flatpak sandbox (`/.flatpak-info` exists).
    #[must_use]
    pub fn is_flatpak(&self) -> bool {
        self.inner.flatpak
    }

    /// The `os-release` of the distribution: the host's, `/run/host/os-release`, in Flatpak, where
    /// `/etc/os-release` is the runtime's.
    #[must_use]
    pub fn os_release_path(&self) -> &'static str {
        if self.is_flatpak() {
            "/run/host/os-release"
        } else {
            "/etc/os-release"
        }
    }

    /// The contents of the file at `path`, if they are at most `bound` bytes.
    ///
    /// # Errors
    ///
    /// The [`Failure`] the read gave.
    pub fn read_bytes(&self, path: &str, bound: Bound) -> Outcome<Vec<u8>> {
        let path = self.resolve(path, Follow::All)?;
        match &self.inner.backend {
            Backend::Live(live) => live.read(&path, bound),
            Backend::Recording { origin, seen } => {
                let mut seen = lock(seen);
                let observed = seen
                    .reads
                    .entry(path)
                    .or_insert_with_key(|path| origin.read(path, Bound::CEILING));
                within(observed.clone(), bound)
            }
            Backend::Replay(recording) => within(recording.read(&path), bound),
        }
    }

    /// The contents of the file at `path` as text, if they are at most `bound` bytes.
    ///
    /// # Errors
    ///
    /// The [`Failure`] the read gave; [`Failure::NotText`] for contents that are not UTF-8.
    pub fn read_text(&self, path: &str, bound: Bound) -> Outcome<String> {
        String::from_utf8(self.read_bytes(path, bound)?).map_err(|_| Failure::NotText)
    }

    /// The names in the directory at `path`, sorted.
    ///
    /// # Errors
    ///
    /// The [`Failure`] the listing gave.
    pub fn read_dir(&self, path: &str) -> Outcome<Vec<String>> {
        let path = self.resolve(path, Follow::All)?;
        match &self.inner.backend {
            Backend::Live(live) => live.read_dir(&path),
            Backend::Recording { origin, seen } => lock(seen)
                .listings
                .entry(path)
                .or_insert_with_key(|path| origin.read_dir(path))
                .clone(),
            Backend::Replay(recording) => recording.read_dir(&path),
        }
    }

    /// The target of the symbolic link at `path`, as written in the link.
    ///
    /// # Errors
    ///
    /// The [`Failure`] the operation gave: `Unreadable` with `EINVAL` when `path` is not a link.
    pub fn read_link(&self, path: &str) -> Outcome<String> {
        let path = self.resolve(path, Follow::Parents)?;
        match &self.inner.backend {
            Backend::Live(live) => live.read_link(&path),
            Backend::Recording { origin, seen } => {
                let mut seen = lock(seen);
                match seen.nodes.get(&path) {
                    Some(Node::Link(target)) => return Ok(target.clone()),
                    Some(Node::BadTarget) => return Err(Failure::NotText),
                    Some(Node::Other) | None => {}
                }
                seen.read_links
                    .entry(path)
                    .or_insert_with_key(|path| origin.read_link(path))
                    .clone()
            }
            Backend::Replay(recording) => recording.read_link(&path),
        }
    }

    /// Whether something exists at `path`, following links.
    #[must_use]
    pub fn exists(&self, path: &str) -> bool {
        let Ok(path) = self.resolve(path, Follow::All) else {
            return false;
        };
        match &self.inner.backend {
            Backend::Live(live) => live.exists(&path),
            Backend::Recording { origin, seen } => *lock(seen)
                .exists
                .entry(path)
                .or_insert_with_key(|path| origin.exists(path)),
            Backend::Replay(recording) => recording.exists(&path),
        }
    }

    /// The path `path` leads to once every link on it is resolved, inside the root; it need not
    /// exist.
    ///
    /// # Errors
    ///
    /// `Unreadable` with `ELOOP` for a path through more than 40 links.
    pub fn real_path(&self, path: &str) -> Outcome<String> {
        self.resolve(path, Follow::All)
    }

    /// The number of possible CPUs (`/sys/devices/system/cpu/possible`), which bounds the files
    /// that grow with the machine; `None` when it cannot be read.
    #[must_use]
    pub fn possible_cpus(&self) -> Option<u64> {
        let text = self
            .read_text("/sys/devices/system/cpu/possible", Bound::ATTRIBUTE)
            .ok()?;
        text.trim().parse::<CpuList>().ok().map(|cpus| cpus.len())
    }

    /// A bound of `base` bytes plus `per_cpu` bytes per possible CPU, at most [`Bound::CEILING`]; the
    /// ceiling itself when the number of CPUs is unknown.
    #[must_use]
    pub fn per_cpu_bound(&self, base: Bound, per_cpu: Bound) -> Bound {
        self.possible_cpus()
            .map_or(Bound::CEILING, |cpus| Bound::per_cpu(base, per_cpu, cpus))
    }

    /// The link at `path` (a resolved path), if it is one.
    fn node(&self, path: &str) -> Node {
        match &self.inner.backend {
            Backend::Live(live) => live.node(path),
            Backend::Recording { origin, seen } => {
                let mut seen = lock(seen);
                seen.nodes
                    .entry(path.to_owned())
                    .or_insert_with(|| origin.node(path))
                    .clone()
            }
            Backend::Replay(recording) => recording.node(path),
        }
    }

    /// `path` with every `.`, `..` and link resolved inside the root.
    fn resolve(&self, path: &str, follow: Follow) -> Outcome<String> {
        let mut pending: VecDeque<String> = components(path).collect();
        let mut resolved: Vec<String> = Vec::new();
        let mut links = 0;
        while let Some(component) = pending.pop_front() {
            if component == ".." {
                resolved.pop();
                continue;
            }
            resolved.push(component);
            if follow == Follow::Parents && pending.is_empty() {
                break;
            }
            let current = join(&resolved);
            let target = match self.node(&current) {
                Node::Link(target) => target,
                Node::BadTarget => return Err(Failure::NotText),
                Node::Other => continue,
            };
            links += 1;
            if links > MAX_LINKS {
                return Err(Failure::Unreadable {
                    errno: Some(errno::ELOOP),
                });
            }
            resolved.pop();
            if target.starts_with('/') {
                resolved.clear();
            }
            for component in components(&target).collect::<Vec<_>>().into_iter().rev() {
                pending.push_front(component);
            }
        }
        Ok(join(&resolved))
    }
}

/// The marker of a Flatpak sandbox.
const FLATPAK_INFO: &str = "/.flatpak-info";

/// The observed outcome of a read, against the bound of this read.
fn within(observed: Outcome<Vec<u8>>, bound: Bound) -> Outcome<Vec<u8>> {
    let contents = observed?;
    if u64::try_from(contents.len()).map_or(true, |len| len > bound.0) {
        return Err(Failure::TooLarge { bound });
    }
    Ok(contents)
}

fn lock(seen: &Mutex<Observations>) -> MutexGuard<'_, Observations> {
    // A panic while the lock was held leaves the observations as they were before the operation:
    // every entry is inserted whole.
    seen.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The components of a path, without empty ones and `.`.
fn components(path: &str) -> impl Iterator<Item = String> + '_ {
    path.split('/')
        .filter(|component| !component.is_empty() && *component != ".")
        .map(str::to_owned)
}

fn join(components: &[String]) -> String {
    format!("/{}", components.join("/"))
}

/// `path` made absolute, with `.` and `..` resolved lexically.
pub(crate) fn normalise(path: &str) -> String {
    let mut resolved: Vec<String> = Vec::new();
    for component in components(path) {
        if component == ".." {
            resolved.pop();
        } else {
            resolved.push(component);
        }
    }
    join(&resolved)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalise_stays_inside_the_root() {
        assert_eq!(normalise("/sys/../../etc/./os-release"), "/etc/os-release");
        assert_eq!(normalise("sys//class/"), "/sys/class");
        assert_eq!(normalise("/"), "/");
    }

    #[test]
    fn per_cpu_bound_has_a_ceiling() {
        let none = Bound::bytes(0);
        assert_eq!(
            Bound::per_cpu(none, Bound::CPUINFO_PER_CPU, 512).get(),
            8 * 1024 * 1024
        );
        assert_eq!(
            Bound::per_cpu(Bound::STAT_BASE, Bound::STAT_PER_CPU, 2).get(),
            258 * 1024
        );
        assert_eq!(
            Bound::per_cpu(none, Bound::CPUINFO_PER_CPU, 4096),
            Bound::CEILING
        );
        assert_eq!(
            Bound::per_cpu(Bound::CEILING, Bound::CPUINFO_PER_CPU, u64::MAX),
            Bound::CEILING
        );
    }
}
