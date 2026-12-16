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

//! Where the application keeps its files, resolved once in `main` and passed down, so that nothing
//! reads the environment later and the demo mode can point everything at a directory of its own.

use std::path::{Path, PathBuf};

use engine::{
    lock,
    record::{self, Profile},
};

/// The application's directories.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Paths {
    /// The user's sequences: `$XDG_CONFIG_HOME/cautes/sequences/`, `cautes-devel` for Devel.
    pub(crate) sequences: PathBuf,
    /// The sensor settings: `$XDG_CONFIG_HOME/cautes/sensors.toml`, `cautes-devel` for Devel.
    pub(crate) sensors: PathBuf,
    /// The run records: `engine::record::runs_dir`.
    pub(crate) runs: PathBuf,
    /// The runtime directory of the active-run lock, when `XDG_RUNTIME_DIR` is usable.
    pub(crate) runtime: Option<PathBuf>,
    /// The engines: `CAUTES_LIBEXEC_DIR`, else where Meson installed them.
    pub(crate) libexec: PathBuf,
}

impl Paths {
    /// The directories of this build's profile, from the XDG directories of the session.
    pub(crate) fn resolve(profile: Profile) -> Self {
        let libexec = engine::process::libexec_dir(Path::new(crate::config::LIBEXECDIR));
        Self::under(
            &gtk::glib::user_config_dir(),
            &gtk::glib::user_data_dir(),
            lock::runtime_dir(),
            libexec,
            profile,
        )
    }

    /// The directories of `profile` under the given homes.
    pub(crate) fn under(
        config_home: &Path,
        data_home: &Path,
        runtime: Option<PathBuf>,
        libexec: PathBuf,
        profile: Profile,
    ) -> Self {
        let config = config_home.join(record::app_dir_name(profile));
        Self {
            libexec,
            sequences: config.join("sequences"),
            sensors: config.join("sensors.toml"),
            runs: record::runs_dir(data_home, profile),
            runtime,
        }
    }
}

/// The profile of this build.
pub(crate) const fn profile() -> Profile {
    if crate::config::is_devel() {
        Profile::Development
    } else {
        Profile::Default
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_profile_has_its_own_directories() {
        let config = Path::new("/home/u/.config");
        let data = Path::new("/home/u/.local/share");
        let stable = Paths::under(
            config,
            data,
            None,
            PathBuf::from("/app/libexec"),
            Profile::Default,
        );
        assert_eq!(
            stable.sequences,
            Path::new("/home/u/.config/cautes/sequences")
        );
        assert_eq!(
            stable.sensors,
            Path::new("/home/u/.config/cautes/sensors.toml")
        );
        assert_eq!(stable.runs, Path::new("/home/u/.local/share/cautes/runs"));
        let devel = Paths::under(
            config,
            data,
            Some(PathBuf::from("/run/user/1000")),
            PathBuf::from("/app/libexec"),
            Profile::Development,
        );
        assert_eq!(
            devel.sequences,
            Path::new("/home/u/.config/cautes-devel/sequences")
        );
        assert_eq!(
            devel.runs,
            Path::new("/home/u/.local/share/cautes-devel/runs")
        );
        assert_eq!(
            devel.sensors,
            Path::new("/home/u/.config/cautes-devel/sensors.toml")
        );
        assert_eq!(devel.runtime.as_deref(), Some(Path::new("/run/user/1000")));
    }

    /// Every file under `root`, with its bytes, in a stable order.
    fn tree(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut files = Vec::new();
        let mut pending = vec![root.to_path_buf()];
        while let Some(directory) = pending.pop() {
            for entry in std::fs::read_dir(&directory).expect("read the tree") {
                let path = entry.expect("an entry").path();
                if path.is_dir() {
                    pending.push(path);
                } else {
                    let bytes = std::fs::read(&path).expect("read a file");
                    files.push((path, bytes));
                }
            }
        }
        files.sort();
        files
    }

    /// When Flathub rebases the old ID onto this application, Flatpak moves 0.7's directory
    /// into the new ID's, so its `gst` directories (`gst.db`, which held only settings) arrive
    /// beside this application's own (docs/architecture.md, "Names"). They are ignored by
    /// construction: no directory of either profile is in them, and listing the runs neither reads
    /// nor writes there.
    #[test]
    fn the_directories_of_0_7_moved_by_the_rebase_are_left_alone() {
        let home = tempfile::tempdir().expect("a temporary directory");
        let config = home.path().join("config");
        let data = home.path().join("data");
        let legacy = [config.join("gst"), data.join("gst")];
        for directory in &legacy {
            std::fs::create_dir_all(directory).expect("the legacy directory");
        }
        std::fs::write(legacy[0].join("gst.db"), b"SQLite format 3\0settings")
            .expect("the legacy database");
        let before: Vec<_> = legacy.iter().map(|directory| tree(directory)).collect();
        for profile in [Profile::Default, Profile::Development] {
            let paths = Paths::under(&config, &data, None, PathBuf::from("/app/libexec"), profile);
            for path in [&paths.sequences, &paths.sensors, &paths.runs] {
                assert!(
                    !legacy.iter().any(|directory| path.starts_with(directory)),
                    "{} is in a directory of 0.7",
                    path.display()
                );
            }
            assert_eq!(record::list(&paths.runs).len(), 0);
        }
        let after: Vec<_> = legacy.iter().map(|directory| tree(directory)).collect();
        assert_eq!(before, after);
    }
}
