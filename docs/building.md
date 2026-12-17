# Building from source

Cautes is meant to be installed from [Flathub](https://flathub.org/apps/com.leinardi.Cautes). The
processor engines, Mlucas and OpenDCDiag, are built as modules of the Flatpak
(`build-aux/modules/`) and installed next to the application; a plain Meson build installs Cautes,
its memory worker `cautes-ramtest` and its engine guard `cautes-engine-guard`, but not the two
engines, so the tests that need them are unavailable there.

## With Meson

On Ubuntu 26.04 (other distributions: GTK 4.22 and libadwaita 1.9, as GNOME 50 ships them):

```bash
sudo apt install libgtk-4-dev libadwaita-1-dev blueprint-compiler meson desktop-file-utils \
    appstream
git clone https://github.com/leinardi/cautes.git
cd cautes
meson setup _build
meson compile -C _build
meson test -C _build
sudo meson install -C _build
```

Rust comes from `rustup`; `rust-toolchain.toml` pins the release.

## As a Flatpak

The development build, `com.leinardi.Cautes.Devel`, installs next to the stable application and
keeps its own settings. It needs `flatpak` with the `org.flatpak.Builder` Flatpak from Flathub:

```bash
make flatpak-install
flatpak run com.leinardi.Cautes.Devel
```

`make flatpak-build-stable` builds the stable manifest, `build-aux/com.leinardi.Cautes.json`, offline
from a clean state, as Flathub does.
[CONTRIBUTING.md](https://github.com/leinardi/cautes/blob/main/CONTRIBUTING.md) lists every
prerequisite and the checks a change has to pass.
