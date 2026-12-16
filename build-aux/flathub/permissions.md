<!-- The tail of the body of every Flathub pull request (scripts/flathub-release.sh). -->
<!-- markdownlint-disable-next-line MD041 -->
## Permissions

The finish-args, each needed by the code of this release:

- `--socket=wayland` and `--socket=fallback-x11`, with `--share=ipc` for X11's shared memory: the
  window, a GTK 4 and libadwaita application.
- `--device=dri`: GTK renders with the GPU, so that drawing the window does not load the processor
  under test.
- `--filesystem=/run/udev:ro`: the udev database entry of the DMI device
  (`/run/udev/data/+dmi:id`), read-only, which names the memory modules in their slots for the
  Hardware and run views; nothing is written.
- `--talk-name=org.kde.StatusNotifierWatcher`: the tray icon, which keeps a test reachable while
  its window is closed; it registers under Cautes's unique bus name, so no name is owned.

Nothing else: no network, no host filesystem beyond that read-only file, no owned bus name. The
test engines (Mlucas, OpenDCDiag and Cautes's own memory test) are bundled modules run as child
processes inside the same sandbox, as the user.

Removed from 0.7.x: `--share=network` (the update check), `--talk-name=org.freedesktop.Flatpak`
(dmidecode, run on the host), `--filesystem=/sys:ro` (the default sandbox shows the parts of
`/sys` Cautes reads; `scripts/compare-machine.sh` in leinardi/cautes checks the Flatpak reads what the
host does) and the `PATH` override.
