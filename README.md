<h1 align="center">
  <img alt="Cautes icon" width="96"
    src="https://raw.githubusercontent.com/leinardi/cautes/main/data/icons/com.leinardi.Cautes.svg">
  <br>Cautes
</h1>

<p align="center"><strong>Stress-test the processor and the memory of a Linux machine, watch it
while the tests run, and get a verdict.</strong></p>

<p align="center">
  <a href="https://github.com/leinardi/cautes/actions/workflows/ci.yaml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/leinardi/cautes/ci.yaml?style=flat-square"></a>
  <a href="https://flathub.org/apps/com.leinardi.Cautes"><img alt="Flathub" src="https://img.shields.io/flathub/v/com.leinardi.Cautes?style=flat-square"></a>
  <a href="https://github.com/leinardi/cautes/actions/workflows/docs.yaml"><img alt="Docs" src="https://img.shields.io/github/actions/workflow/status/leinardi/cautes/docs.yaml?label=docs&style=flat-square"></a>
  <a href="COPYING.txt"><img alt="License" src="https://img.shields.io/github/license/leinardi/cautes?style=flat-square"></a>
</p>

<p align="center">
  <a href="https://leinardi.github.io/cautes/">Documentation</a> ·
  <a href="#-installation">Install</a> ·
  <a href="CONTRIBUTING.md">Contributing</a>
</p>

<p align="center">
  <img alt="The Test view: choose a test, a sequence or the quick check"
    src="https://raw.githubusercontent.com/leinardi/cautes/main/data/screenshots/test.png" width="800">
</p>

Cautes is a GNOME app that stress-tests the processor and the memory of a machine. It watches the
temperatures, clocks and power while the tests run, and ends each run with a verdict read from what
the test engines report. An error is named by where it happened: a core or the memory.

No test can prove that a machine is stable: a pass says that this test found no error in the time
it ran.

## ✨ Features

- **Six tests:** All Cores, Core by Core, Processor Diagnostic (x86-64 only), Memory, Cooling, and
  Processor and Memory.
- **Sequences:** tests run one after another, such as the built-in Quick Check, Overnight and
  Undervolt Check, or your own.
- **Sensors, Hardware and History:** the machine's sensors, its processor and memory modules, and
  every past run with its result.
- **Runs in the background:** a tray icon and notifications, and a question before a running test
  is closed.
- **Command line:** run a test or a sequence, read the sensors, the hardware and the history, and
  save a support report.

<p align="center">
  <img alt="A run that found errors, each named by the core it came from"
    src="https://raw.githubusercontent.com/leinardi/cautes/main/data/screenshots/errors.png" width="800">
</p>

## 📦 Installation

```bash
flatpak install flathub com.leinardi.Cautes
flatpak run com.leinardi.Cautes
```

<a href="https://flathub.org/apps/com.leinardi.Cautes"><img width="200" alt="Get it on Flathub" src="https://flathub.org/api/badge?locale=en"></a>

Cautes is distributed through Flathub. The processor tests are run by Mlucas and OpenDCDiag, which
come with the Flatpak; the memory test is Cautes's own. Everything else about installing is in
[Getting started][start].

### Coming from GST

Cautes is GST (GtkStressTesting), rewritten in Rust with GTK 4 and libadwaita and renamed at
`1.0.0`. On Flathub the old application is replaced by Cautes, and Flatpak moves its data
directory with it. The legacy `0.7.x` Python application stays in the `0.7.x` tags and gets no
more changes.

## 🚀 Usage

Open Cautes, pick a test or a sequence in the Test view and start it. [The tests][tests] explains
what each test does and how to read its result.

The same tests run from a terminal, and each command takes `--help`:

```bash
flatpak run com.leinardi.Cautes run all-cores --duration 30m
flatpak run com.leinardi.Cautes sensors --watch
flatpak run com.leinardi.Cautes history
```

Every command, option and exit status is in [Command line][cli].

## 🛠️ Building from source

Meson and Cargo, with GTK 4.22, libadwaita 1.9 and blueprint-compiler:

```bash
make meson-setup
make meson-compile
make meson-run
```

The packages to install first and the Flatpak build are in [Building from source][build], and the
way the code is laid out is in [Architecture][arch].

## 🤝 Contributing

Bug reports and test reports from your machines go to the
[issue tracker](https://github.com/leinardi/cautes/issues).
[CONTRIBUTING.md](CONTRIBUTING.md) covers building, checks, branches and commits;
[SECURITY.md](SECURITY.md) explains how to report a vulnerability privately.

## 📝 License

Cautes is free software under the [GNU General Public License, version 3 or
later](COPYING.txt).

[start]: https://leinardi.github.io/cautes/getting-started/
[tests]: https://leinardi.github.io/cautes/tests/
[cli]: https://leinardi.github.io/cautes/command-line/
[build]: https://leinardi.github.io/cautes/building/
[arch]: https://leinardi.github.io/cautes/architecture/
