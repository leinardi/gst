---
name: Bug report
about: Report a bug or unexpected behavior
title: "[Bug]: "
labels: ["bug"]
assignees: []
---
## Step 1: Are you in the right place?

* [ ] I have checked that there are no duplicate active or recent issues (bugs, questions, or
      feature requests) describing this problem.
* [ ] I am using the latest released version of GST (or have tested on the main/default branch).
* [ ] This is a problem of GST itself, not a failure GST found on my machine (a test that fails
      because of unstable settings is GST working as intended).

## Step 2: Describe your environment

* GST version (About dialog, or `flatpak info com.leinardi.gst`): `?`
* Installed from Flathub stable, Flathub beta, or built from source: `?`
* Distribution name and version (e.g. Fedora 43, Ubuntu 26.04): `?`
* Desktop environment and session type (e.g. GNOME 51 on Wayland, KDE Plasma 6 on X11): `?`

## Step 3: Describe the machine

* CPU model, and the output of `lscpu`: `?`
* Memory (size, number of modules, speed and timings if set by hand): `?`
* Motherboard and firmware version: `?`
* Overclocking or undervolting, if any: `?`

## Step 4: Describe the problem

* Test and engine involved (Mlucas, OpenDCDiag, the memory test), with the settings used: `?`

### Steps to reproduce

1. ---
2. ---
3. ---

### Observed results

<!-- What happened? This could be a description, error message, or log output. -->

*

### Expected results

<!-- What did you expect to happen? -->

*

### Support report

<!-- Attach a support report: in GST, open the main menu and choose "Save a Support Report…"
     (About › Troubleshooting shows its summary), or run
     flatpak run com.leinardi.gst report
     which saves it in ~/.var/app/com.leinardi.gst/data and prints its path. It holds no
     serial number, host name or name you gave, and every file is checked for them before it
     is saved. -->

### Log output

<!-- Start GST from a terminal with debug logging and paste the output here:
     RUST_LOG=debug flatpak run com.leinardi.gst -->

```text
<paste logs or error messages here>
```

<!-- Adding screenshots, screen recordings, or additional context is always helpful. -->
