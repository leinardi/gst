# Security policy

## Supported versions

Only the latest release on Flathub receives fixes. The legacy `0.7.x` Python application is
being replaced by the Rust rewrite and receives no more changes; once the `0.99.x` development
builds reach Flathub beta, they and the stable release that follows are what is supported.

## Reporting a vulnerability

Report it privately through GitHub's [private vulnerability
reporting](https://github.com/leinardi/gst/security/advisories/new), not in a public issue or pull
request. Include the GST version, how it was installed, what the issue exposes or weakens, and how
to reproduce it.

GST is maintained in spare time, so reports are handled on a best-effort basis. You will get an
answer in the advisory, and the fix is credited there unless you prefer otherwise.

## Scope

In scope: anything GST itself does wrong, such as a crafted settings, sequence or run-record file,
engine output or firmware string that makes the application crash, write outside its own
directories or start a program it should not; an engine left running after GST asked it to stop; or
a Flatpak permission wider than the application needs.

Out of scope: a machine that crashes, overheats or corrupts data because it is unstable. Stress
tests push the processor and the memory to their limits on purpose, and finding an unstable machine
is what they are for. Vulnerabilities in the bundled engines themselves are reported to their
projects (Mlucas, OpenDCDiag), and those in the GNOME runtime to Flathub, which updates it.

## Security model

- GST runs as a Flatpak with these permissions, and no others (see
  [docs/architecture.md](docs/architecture.md#sandbox-modules-and-architectures)):
  - the display sockets (`wayland`, `fallback-x11`, `ipc`);
  - `--device=dri`, so that GTK draws with the GPU and not with the processor under test;
  - `--filesystem=/run/udev:ro`, to read the names and properties of the memory modules and
    sensors;
  - `--talk-name=org.kde.StatusNotifierWatcher`: the tray icon.
- No network access, and no host filesystem access beyond its own configuration and data
  directories and the read-only `/run/udev` above.
- The test engines (Mlucas, OpenDCDiag and GST's own memory test) are bundled with the application
  and run as child processes of it, as the user, inside the same sandbox. GST never asks for root,
  never installs anything on the host and never changes firmware, clock or voltage settings.
- Engine output, configuration files, run records read back, SPD bytes and values from sysfs,
  procfs, udev and hwmon are treated as untrusted input: sizes are capped, parsers do not panic,
  and only an engine's documented signals become a verdict
  ([docs/architecture.md](docs/architecture.md#untrusted-input)).
