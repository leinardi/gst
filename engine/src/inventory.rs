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

//! What a plan needs to know beyond the snapshot: which engine programs are installed, and which
//! logical CPUs this process may run on.

use std::{
    fmt, fs, io,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

use machine::{cpulist::CpuList, features::MlucasBuild};

/// An engine program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Engine {
    /// A build of Mlucas.
    Mlucas(MlucasBuild),
    /// OpenDCDiag.
    OpenDcDiag,
    /// The memory worker, `cautes-ramtest`.
    Ramtest,
}

impl Engine {
    /// Every engine program the application can install.
    pub const ALL: [Self; 6] = [
        Self::Mlucas(MlucasBuild::Sse2),
        Self::Mlucas(MlucasBuild::Avx2),
        Self::Mlucas(MlucasBuild::Avx512),
        Self::Mlucas(MlucasBuild::Asimd),
        Self::OpenDcDiag,
        Self::Ramtest,
    ];

    /// The name of its program in `libexec`.
    #[must_use]
    pub const fn program(self) -> &'static str {
        match self {
            Self::Mlucas(MlucasBuild::Sse2) => "mlucas-sse2",
            Self::Mlucas(MlucasBuild::Avx2) => "mlucas-avx2",
            Self::Mlucas(MlucasBuild::Avx512) => "mlucas-avx512",
            Self::Mlucas(MlucasBuild::Asimd) => "mlucas-asimd",
            Self::OpenDcDiag => "opendcdiag",
            Self::Ramtest => "cautes-ramtest",
        }
    }
}

impl fmt::Display for Engine {
    /// The engine's name as the user sees it: "Mlucas", "OpenDCDiag", "Cautes memory".
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Mlucas(_) => "Mlucas",
            Self::OpenDcDiag => "OpenDCDiag",
            Self::Ramtest => "Cautes memory",
        })
    }
}

/// The engine programs found in one directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inventory {
    dir: PathBuf,
    present: Vec<Engine>,
}

impl Inventory {
    /// The engine programs in `dir`: regular files with an execute bit. A file that cannot be
    /// examined counts as absent.
    #[must_use]
    pub fn probe(dir: &Path) -> Self {
        let present = Engine::ALL
            .into_iter()
            .filter(|engine| {
                fs::metadata(dir.join(engine.program())).is_ok_and(|metadata| {
                    metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
                })
            })
            .collect();
        Self {
            dir: dir.to_owned(),
            present,
        }
    }

    /// An inventory of these engines in `dir`, without looking: for tests and replays.
    #[must_use]
    pub fn with(dir: &Path, present: impl IntoIterator<Item = Engine>) -> Self {
        Self {
            dir: dir.to_owned(),
            present: present.into_iter().collect(),
        }
    }

    /// Whether `engine` is installed.
    #[must_use]
    pub fn has(&self, engine: Engine) -> bool {
        self.present.contains(&engine)
    }

    /// The path of `engine`'s program, installed or not.
    #[must_use]
    pub fn path(&self, engine: Engine) -> PathBuf {
        self.dir.join(engine.program())
    }
}

/// The logical CPUs this process may run on: its affinity, which `taskset` or a cpuset can narrow
/// below the online CPUs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CpuMask(CpuList);

impl CpuMask {
    /// The mask of this process, from `Cpus_allowed_list` of `/proc/self/status`: the kernel's
    /// affinity mask, as `sched_getaffinity` gives it, but in any size (a fixed `cpu_set_t` ends
    /// at 1024 CPUs).
    ///
    /// # Errors
    ///
    /// The error of reading the file, or [`io::ErrorKind::InvalidData`] when it has no valid
    /// line.
    pub fn current() -> io::Result<Self> {
        let status = fs::read_to_string("/proc/self/status")?;
        Self::from_status(&status).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "no valid Cpus_allowed_list in /proc/self/status",
            )
        })
    }

    /// The mask in the text of a `/proc/<pid>/status` file; `None` without a valid, non-empty
    /// `Cpus_allowed_list`.
    #[must_use]
    pub fn from_status(status: &str) -> Option<Self> {
        let list = status
            .lines()
            .find_map(|line| line.strip_prefix("Cpus_allowed_list:"))?;
        let cpus: CpuList = list.trim().parse().ok()?;
        (!cpus.is_empty()).then_some(Self(cpus))
    }

    /// A mask of these CPUs.
    #[must_use]
    pub const fn new(cpus: CpuList) -> Self {
        Self(cpus)
    }

    /// Whether the process may run on `cpu`.
    #[must_use]
    pub fn contains(&self, cpu: u32) -> bool {
        self.0.contains(cpu)
    }

    /// The CPUs.
    #[must_use]
    pub const fn cpus(&self) -> &CpuList {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_mask_from_a_status_file() {
        let status =
            "Name:\tcautes\nCpus_allowed:\tffff\nCpus_allowed_list:\t1-3,8\nMems_allowed:\t1\n";
        let mask = CpuMask::from_status(status).expect("a valid list");
        assert_eq!(mask.cpus().to_string(), "1-3,8");
        assert!(!mask.contains(0));
        assert_eq!(CpuMask::from_status("Cpus_allowed_list:\t\n"), None);
        assert_eq!(CpuMask::from_status("Name:\tcautes\n"), None);
    }

    #[test]
    fn the_current_mask_has_a_cpu() {
        let mask = CpuMask::current().expect("/proc/self/status");
        assert!(!mask.cpus().is_empty());
    }

    #[test]
    fn probes_executables_only() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let program = dir.path().join("opendcdiag");
        fs::write(&program, "#!/bin/sh\n").expect("write");
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).expect("chmod");
        fs::write(dir.path().join("cautes-ramtest"), "not executable").expect("write");
        fs::create_dir(dir.path().join("mlucas-avx2")).expect("mkdir");
        let inventory = Inventory::probe(dir.path());
        assert!(inventory.has(Engine::OpenDcDiag));
        assert!(!inventory.has(Engine::Ramtest));
        assert!(!inventory.has(Engine::Mlucas(MlucasBuild::Avx2)));
        assert_eq!(
            inventory.path(Engine::Ramtest),
            dir.path().join("cautes-ramtest")
        );
    }
}
