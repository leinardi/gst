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

//! The short summary at the top of the support report's `README.txt`, which About's
//! Troubleshooting shows as its debugging information: Cautes's version and build, the Flatpak
//! runtime and the architecture, the kernel, and the engines found with their versions. Like the
//! rest of the report it is in English, for whoever reads the issue.

use std::{fmt::Write as _, path::Path};

use engine::inventory::{Engine, Inventory};
use machine::{Bound, Root, features::MlucasBuild};

use crate::{config, words::kinds::built_versions};

/// Where Flatpak describes the sandbox.
const FLATPAK_INFO: &str = "/.flatpak-info";
/// Where the kernel names its release.
const OSRELEASE: &str = "/proc/sys/kernel/osrelease";

/// The Flatpak sandbox Cautes runs in, from `/.flatpak-info`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Flatpak {
    /// `runtime` of `[Application]`, without its `runtime/`: `org.gnome.Platform/x86_64/50`.
    pub(crate) runtime: Option<String>,
    /// `arch` of `[Instance]`.
    pub(crate) arch: Option<String>,
    /// `flatpak-version` of `[Instance]`.
    pub(crate) version: Option<String>,
}

impl Flatpak {
    /// The sandbox `info` (the text of `/.flatpak-info`) describes.
    pub(crate) fn parse(info: &str) -> Self {
        let mut flatpak = Self::default();
        let mut section = "";
        for line in info.lines().map(str::trim) {
            if let Some(name) = line
                .strip_prefix('[')
                .and_then(|line| line.strip_suffix(']'))
            {
                section = name;
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = Some(value.trim().to_owned()).filter(|value| !value.is_empty());
            match (section, key.trim()) {
                ("Application", "runtime") => {
                    flatpak.runtime = value.map(|runtime| {
                        runtime
                            .strip_prefix("runtime/")
                            .map_or(runtime.clone(), str::to_owned)
                    });
                }
                ("Instance", "arch") => flatpak.arch = value,
                ("Instance", "flatpak-version") => flatpak.version = value,
                _ => {}
            }
        }
        flatpak
    }
}

/// What the summary says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Facts {
    /// Cautes's version.
    pub(crate) version: String,
    /// Whether this is a development build.
    pub(crate) devel: bool,
    /// The sandbox, when Cautes runs in Flatpak.
    pub(crate) flatpak: Option<Flatpak>,
    /// The architecture Cautes was built for.
    pub(crate) arch: String,
    /// The kernel's release.
    pub(crate) kernel: Option<String>,
    /// The engine programs found, in [`Engine::ALL`]'s order.
    pub(crate) engines: Vec<Engine>,
}

impl Facts {
    /// The facts of this build, read through `root` with the engines of `libexec`. It blocks on
    /// file I/O.
    pub(crate) fn read(root: &Root, libexec: &Path) -> Self {
        let inventory = Inventory::probe(libexec);
        Self {
            version: config::VERSION.to_owned(),
            devel: config::is_devel(),
            flatpak: root
                .read_text(FLATPAK_INFO, Bound::UDEV_DATA)
                .ok()
                .map(|info| Flatpak::parse(&info)),
            arch: std::env::consts::ARCH.to_owned(),
            kernel: root
                .read_text(OSRELEASE, Bound::ATTRIBUTE)
                .ok()
                .map(|text| text.trim().to_owned())
                .filter(|text| !text.is_empty()),
            engines: Engine::ALL
                .into_iter()
                .filter(|engine| inventory.has(*engine))
                .collect(),
        }
    }
}

/// How many of the test engines are found: Mlucas in any build, OpenDCDiag, the memory engine.
pub(crate) fn engine_kinds(engines: &[Engine]) -> usize {
    let mlucas = engines
        .iter()
        .any(|engine| matches!(engine, Engine::Mlucas(_)));
    usize::from(mlucas)
        + usize::from(engines.contains(&Engine::OpenDcDiag))
        + usize::from(engines.contains(&Engine::Ramtest))
}

/// The name of a build of Mlucas.
const fn build_name(build: MlucasBuild) -> &'static str {
    match build {
        MlucasBuild::Sse2 => "SSE2",
        MlucasBuild::Avx2 => "AVX2",
        MlucasBuild::Avx512 => "AVX-512",
        MlucasBuild::Asimd => "ASIMD",
    }
}

/// The summary, a line each: `Cautes <version> (<build>)`, `Flatpak: …`, `Architecture: …`,
/// `Kernel: …`, `Engines: …`.
pub(crate) fn text(facts: &Facts) -> String {
    let mut text = String::new();
    let build = if facts.devel {
        "development build"
    } else {
        "release build"
    };
    let _infallible = writeln!(text, "Cautes {} ({build})", facts.version);
    let unknown = || "unknown".to_owned();
    match &facts.flatpak {
        Some(flatpak) => {
            let _infallible = writeln!(
                text,
                "Flatpak: runtime {}, Flatpak {}",
                flatpak.runtime.clone().unwrap_or_else(unknown),
                flatpak.version.clone().unwrap_or_else(unknown)
            );
        }
        None => text.push_str("Flatpak: no\n"),
    }
    let arch = facts
        .flatpak
        .as_ref()
        .and_then(|flatpak| flatpak.arch.clone())
        .unwrap_or_else(|| facts.arch.clone());
    let _infallible = writeln!(text, "Architecture: {arch}");
    let _infallible = writeln!(
        text,
        "Kernel: {}",
        facts.kernel.clone().unwrap_or_else(unknown)
    );
    let versions = built_versions(&facts.version);
    let mlucas: Vec<&str> = facts
        .engines
        .iter()
        .filter_map(|engine| match engine {
            Engine::Mlucas(build) => Some(build_name(*build)),
            Engine::OpenDcDiag | Engine::Ramtest => None,
        })
        .collect();
    // Every engine this architecture has, found or "not installed": OpenDCDiag is built for
    // x86-64 alone.
    let mut engines = vec![if mlucas.is_empty() {
        "Mlucas: not installed".to_owned()
    } else {
        format!(
            "Mlucas {} ({}): {}",
            versions.mlucas,
            versions.mlucas_snapshot,
            mlucas.join(", ")
        )
    }];
    if facts.engines.contains(&Engine::OpenDcDiag) {
        engines.push(format!("OpenDCDiag ({})", versions.opendcdiag_snapshot));
    } else if arch == "x86_64" {
        engines.push("OpenDCDiag: not installed".to_owned());
    }
    engines.push(if facts.engines.contains(&Engine::Ramtest) {
        format!("Cautes memory engine {}", versions.memory)
    } else {
        "Cautes memory engine: not installed".to_owned()
    });
    let _infallible = writeln!(text, "Engines: {}", engines.join("; "));
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flatpak_info_gives_the_runtime_and_the_arch() {
        let info = "[Application]\nname=com.leinardi.Cautes.Devel\nruntime=runtime/org.gnome.Platform/x86_64/50\n\n[Instance]\narch=x86_64\nflatpak-version=1.16.1\nruntime-commit=abc\n";
        assert_eq!(
            Flatpak::parse(info),
            Flatpak {
                runtime: Some("org.gnome.Platform/x86_64/50".to_owned()),
                arch: Some("x86_64".to_owned()),
                version: Some("1.16.1".to_owned()),
            }
        );
    }

    #[test]
    fn the_summary_names_the_build_the_sandbox_the_kernel_and_the_engines() {
        let facts = Facts {
            version: "1.0.0".to_owned(),
            devel: false,
            flatpak: Some(Flatpak {
                runtime: Some("org.gnome.Platform/x86_64/50".to_owned()),
                arch: Some("x86_64".to_owned()),
                version: Some("1.16.1".to_owned()),
            }),
            arch: "x86_64".to_owned(),
            kernel: Some("6.17.0-test".to_owned()),
            engines: vec![
                Engine::Mlucas(MlucasBuild::Avx2),
                Engine::Mlucas(MlucasBuild::Sse2),
                Engine::Ramtest,
            ],
        };
        let versions = built_versions("1.0.0");
        assert_eq!(
            text(&facts),
            format!(
                "Cautes 1.0.0 (release build)\nFlatpak: runtime org.gnome.Platform/x86_64/50, Flatpak 1.16.1\nArchitecture: x86_64\nKernel: 6.17.0-test\nEngines: Mlucas {} ({}): AVX2, SSE2; OpenDCDiag: not installed; Cautes memory engine 1.0.0\n",
                versions.mlucas, versions.mlucas_snapshot
            )
        );
        let bare = Facts {
            flatpak: None,
            kernel: None,
            engines: Vec::new(),
            ..facts
        };
        assert!(text(&bare).contains("Flatpak: no\n"));
        assert!(text(&bare).contains("Kernel: unknown\n"));
        assert!(text(&bare).ends_with(
            "Engines: Mlucas: not installed; OpenDCDiag: not installed; Cautes memory engine: not installed\n"
        ));
        assert_eq!(engine_kinds(&facts.engines), 2);
        assert_eq!(engine_kinds(&[]), 0);
    }
}
