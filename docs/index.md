---
title: Home
template: home.html
hide: [navigation, toc]
home:
  tagline: Stress-test the processor and the memory of a Linux machine, watch it while the tests run, and get a verdict.
  logo: https://raw.githubusercontent.com/leinardi/cautes/main/data/icons/com.leinardi.Cautes.svg
  actions:
    - { text: Get it on Flathub, link: https://flathub.org/apps/com.leinardi.Cautes, primary: true }
    - { text: Getting started, link: getting-started/ }
    - { text: GitHub, link: https://github.com/leinardi/cautes }
---

<div class="rdt-showcase" markdown>

![Choose a test, a sequence or the quick check](https://raw.githubusercontent.com/leinardi/cautes/main/data/screenshots/test.png)

</div>

<div class="rdt-install" markdown>

```bash
flatpak install flathub com.leinardi.Cautes
flatpak run com.leinardi.Cautes
```

</div>

## Features

<div class="grid cards" markdown>

- :lucide-cpu:{ .lg }

    **Tests that end in a verdict**

    Processor tests with Mlucas and, on x86-64, OpenDCDiag; a memory test of its own; a cooling
    test. Each run ends Passed, Failed, Stopped, Aborted or Interrupted, and says why.

- :lucide-grid-3x3:{ .lg }

    **Every core, by name**

    A map of every logical CPU, an error named by the core it came from, and Core by Core runs
    that test one core at a time.

- :lucide-thermometer:{ .lg }

    **Watches the machine**

    Sensors, clocks and temperatures over the whole run, and safety stops at a temperature limit,
    on battery or when memory runs short.

- :lucide-history:{ .lg }

    **History and sharing**

    Every run kept with its record, a text to share, a support report, and a command line for
    scripts.

</div>

## Coming from GST

GST is now Cautes, rewritten from scratch. The update from Flathub moves GST to the new name;
nothing is carried over from GST 0.7. [Getting started](getting-started.md#coming-from-gst) says
what changed.

## Screenshots

<div class="grid" markdown>

![Watch a run find errors, each named by the core it came from](https://raw.githubusercontent.com/leinardi/cautes/main/data/screenshots/errors.png)

![Read the temperature and the clock of a passed run over time](https://raw.githubusercontent.com/leinardi/cautes/main/data/screenshots/passed.png)

![Follow every logical CPU of a large workstation](https://raw.githubusercontent.com/leinardi/cautes/main/data/screenshots/cpu-map.png)

![Set the options of a test before it starts](https://raw.githubusercontent.com/leinardi/cautes/main/data/screenshots/setup.png)

</div>
