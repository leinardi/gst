# Cautes: brief for the interface prototype

Written on 2026-12-02. This is the complete input for designing the interface of Cautes. It is
written for a designer who has the Adwaita design system and nothing else: not the source code, not
the research behind it. Everything the design has to know about the application, its data and its
technical limits is in this document.

The prototype designed from this brief is in [`art/prototype`](../../../art/prototype). What its
review settled beyond the brief is recorded under "Interface" in the
[research index](../research/README.md).

## 1. What is asked for

An interactive prototype of the whole application, built with the Adwaita design system: one page
that behaves like the application, with invented but realistic data, in light and dark style.

- **Fixed**: the features, the data and the limits described here.
- **Yours to decide**: the structure of the application, the navigation, the names of pages and
  tests, what is grouped with what, which visualisation fits which data, the wording of labels, and
  the visual treatment. Where this brief lists things, that is an inventory, not a request for a
  list on the screen.
- The application should look good. Custom visuals are welcome where they carry information; section
  15 says what can be built and what cannot.
- If something here stands in the way of a good design, do not change a feature silently. Deliver a
  short list of questions and proposals with the prototype.
- Deliver also a list of every element that is not a stock component of the design system, so that
  each can be checked against what GTK can draw.

The prototype needs a way to switch between the machines of section 14 and between the states of
section 13, since most of the difficulty of this interface is in those two dimensions. That switcher
is a tool for reviewing the prototype, not part of the application.

## 2. The application

Cautes (until `1.0.0` GST, GtkStressTesting) is a Linux desktop application that tests whether the
processor and the memory of a computer work correctly under load, and shows what the sensors of the
machine report meanwhile. It has existed since 2018 as a GTK 3 application. This is a new
application written from scratch for GTK 4 and libadwaita, in the style of a GNOME application,
distributed as a Flatpak on Flathub.

What sets it apart: the other graphical tools on Linux generate load and draw temperature graphs.
Cautes checks the results. Every worker computes something whose answer is known; a wrong answer, a
crash or a hang is an error, and it is attributed to the CPU core the worker ran on. The memory test
writes patterns and reads them back. So the outcome of a test is a verdict, not only a graph. People
who know Windows tools will compare it with OCCT, Prime95, CoreCycler, TestMem5 and HWiNFO.

Who uses it:

- **Enthusiasts** who overclock, undervolt or tune memory timings. They run long tests, want every
  number, and want to know which core failed.
- **People checking a machine**: new, second-hand, repaired, or behaving oddly. They want one button
  and a plain answer.
- **People curious about their hardware and their cooling.**

The default experience should serve the second group without hiding anything from the first.

Honesty is part of the product. No test can prove that a machine is stable; it can only say that no
error was found in a given time. Many machines do not expose a given sensor. The application never
guesses and never shows an empty graph without saying why. Wording and visuals must not overclaim:
"Passed: no errors in 1 hour", never "Your system is stable".

## 3. Use cases, in order of priority

1. Is my overclock, undervolt or per-core voltage setting stable? The answer has to name the core.
2. Is my memory stable with its current profile and timings?
3. Is my cooling adequate?
4. Is anything broken in this machine? One click, no knowledge needed.
5. What is in this machine? Readable, and copyable as text.
6. Watch the sensors while something else runs: a game, a compile job, another tool.
7. The machine froze or reset during a test. What was running when it died?
8. Share a result with a forum, a seller or a support desk.

## 4. Tests

The names are working names.

| Test | What it does | Notes |
| --- | --- | --- |
| CPU, all cores | One verifying worker on every logical CPU at the same time. | The heaviest load and the most heat. Result per logical CPU. |
| CPU, core by core | Loads one physical core at a time and steps through the cores. | A core that works alone runs at its highest clock and voltage, which is where many undervolted CPUs fail. |
| CPU diagnostic | A battery of many small tests of different instruction groups. | Less heat, the most detailed error reports. Exists only on x86-64 CPUs with AVX2; on other machines it is unavailable and the interface says why. |
| Memory | Eight pattern tests over most of the free memory, in rounds. | Reports address and bits of an error. It cannot tell which module the error is in. |
| Cooling | The hottest load on all logical CPUs until the slowest temperature stops rising. | Its result is not a maximum temperature, see section 6. It also verifies its computations. |
| CPU and memory together | The CPU test with large computations next to the memory test. | For a machine that fails only when everything is hot. |
| Quick check | A short built-in sequence: CPU on all cores, then memory. | For use case 4. |

**How long a test runs.** For a fixed time (suggested presets: 15 minutes, 1 hour, 8 hours), for a
number of rounds where the test has rounds (core by core, memory), or until stopped. The cooling
test ends by itself when the temperatures have settled, with a maximum time.

**Options.** Every test starts with sensible defaults and needs no configuration. The options an
enthusiast expects:

- CPU tests: the size range of the computation (small sizes stay in the cache of the CPU and make
  the most heat, large sizes also exercise the memory); the instruction set (automatic, SSE2, AVX2,
  AVX-512, limited to what the CPU has); which logical CPUs take part.
- Core by core: the time on each core; the order (in sequence, alternating between distant cores,
  random, the cores the system prefers first); the number of rounds; whether both hardware threads
  of a core are loaded or one; cores to skip.
- Memory: how much memory (default: most of what is free, for example 52 of 64 GiB); how many
  threads; which of the eight tests run and in which order; the number of rounds.
- Cooling: the maximum time; which temperature decides that things have settled.

**Sequences.** The user can build sequences: an ordered list of steps, each step a test with its
options and its duration, and an optional number of repetitions for the whole sequence. Sequences
have a name and can be created, edited, duplicated, reordered and deleted. The built-in ones (Quick
check and whatever else makes sense) cannot be changed but can be duplicated. A sequence either
stops at the first step that fails or goes on to the next, as the user chooses.

Only one test or sequence runs at a time.

## 5. Running a test

**Before the start** the application checks conditions that would spoil a result and warns, without
blocking: the system is in power-saver mode; a laptop runs on battery; something else already loads
the CPU; little memory is free; the chosen test is unavailable on this CPU.

**Preparing.** The memory test first takes its memory from the system, in steps. That takes from
seconds to a minute and is a visible phase.

**Stopping.** A test can be stopped, not paused. Stopping takes up to a few seconds, which is a
visible state.

**When an error is found** the affected core is marked as failed at once and the user is notified.
By default the test continues, so that every failing core is found in one run; "stop at the first
error" is an option. A run that has found an error is already failed, whatever happens later.

**Safety stops.** They end a run as "aborted", which is not a hardware fault:

- A temperature limit. Where the CPU sensor reports its own limit (Intel CPUs do), the stop is on by
  default at that limit. Where it does not (AMD CPUs do not), the user can set a value; without one,
  the application says clearly that only the CPU's own protection applies.
- A laptop switches to battery.
- The system runs short of memory during a memory test (it starts swapping, or reports memory
  pressure).

**While a test runs** the application prevents suspend and screen idle, and it can continue in the
background (section 11).

**What counts as an error:**

| Kind | Meaning | Details that exist |
| --- | --- | --- |
| Wrong result | A computation gave a wrong answer. | Logical CPU, physical core, kind of core, time into the test, size of the computation, instruction set, temperature and clock at that moment. |
| Crash | A worker died. | The same, and the signal, for example "segmentation fault". |
| Hang | A worker made no progress for a set time. | The same, and for how long. |
| Diagnostic failure | A test of the CPU diagnostic failed. | Name of the test, logical CPU, and for wrong data the expected value, the actual value and the bits that differ. |
| Memory error | A word read back differently from what was written. | Address, expected value, actual value, differing bits, whether a second read gave the right value, which of the eight tests, which thread. Many errors: a count, and how often each of the 64 bit positions was wrong. |
| Reported by the kernel | The system counted a hardware error during the run (machine check, or a memory error on machines that report them). | A count per kind. Only some machines have these counters. |

Examples, to show the level of detail:

```text
CPU 19 (core 3, second thread): wrong result after 41 min 12 s.
Computation size 128K, AVX2. 88.4 °C, 4.45 GHz.

CPU 5 (core 5, first thread): worker crashed after 2 h 03 min (segmentation fault).

Memory: 3 errors in "Moving inversions", round 4.
Address 0x7f3a5c2e1040, expected 0xffffffffffffffff, read 0xffffffffffffbfff, bit 14.
Second read: correct.
```

Throttling is not an error. Where the system counts it (Intel), it is shown as an event: "the CPU
throttled for 14 s".

## 6. Verdicts

A run ends in one of four ways:

- **Passed**: the planned time or rounds were completed and no error was found. Always with the
  duration: "no errors in 1 hour".
- **Failed**: at least one error. With how many, of which kinds, on which cores.
- **Stopped**: by the user before the end. Not a pass, even without errors: "stopped after 12
  minutes, no errors so far".
- **Aborted**: a safety stop, or the test could not start or continue. Says which reason. Not a
  hardware fault.

A sequence has a verdict per step and one overall.

**The cooling test** has a result of its own. Under full load a modern CPU reaches one of three
limits within seconds, whatever the cooler, so a maximum temperature says little. The result names
the limit and what the CPU sustained there:

- *Limited by temperature*: the CPU sits at its temperature limit and lowers its clock to stay
  there. Better cooling would make it faster. This is the only case that speaks against the cooling.
- *Limited by power*: the clock drops at once to stay within a configured power limit, and the
  temperature stays below its limit. Typical for laptops. Some have two limits, which shows as a hot
  first half minute followed by a cooler steady state.
- *Limited by clock*: the CPU runs at its highest all-core clock and stays cool.

With it: the sustained clock against the highest all-core clock seen, how long the temperatures took
to settle, where every other sensor settled (water, voltage regulator, memory modules, drives), and
the power where a sensor exists. On CPUs that do not report their temperature limit the first case
is inferred from behaviour (the temperature stopped rising while the clock fell), and the result
says that it is inferred.

## 7. Live data during a run

What exists, and how often it changes. Sensors and clocks are sampled once a second. Workers report
every 1 to 30 seconds, depending on the size of the computation.

**The run**: elapsed time; remaining time or rounds; the phase (preparing, running, waiting for
temperatures to settle, stopping); for a sequence, the step and what comes next; the errors so far.

**Per logical CPU**:

- state: not yet tested, waiting, running, passed (for a finished core-by-core turn), failed,
  skipped;
- the number of self-tests completed and the time since the last one (a worker repeats short
  self-tests; a healthy run completes several hundred per CPU per hour);
- clock in MHz and utilisation;
- temperature, only where the machine has a sensor per core. Intel CPUs have one per physical core.
  AMD CPUs have one for the whole package and sometimes one per group of cores.

**Structure of the CPU.** Logical CPUs belong to physical cores (one or two threads per core), cores
share caches in groups, and a machine has one package, rarely two. Some CPUs have two kinds of
cores, performance and efficiency cores, with different top clocks; the interface should show the
kind and expect a different clock from each. The system also ranks cores by preference. The live
view has to work for 4 logical CPUs, for 20 of two kinds, for 32, and for 128.

**The package**: temperature against its limit (the limit can be unknown); mean and highest clock;
power where a sensor exists, labelled with what it measures; whether the CPU is throttling (counted
on Intel, inferred elsewhere).

**The memory test**: how much memory is under test; how much of it could be locked in place (often
almost none, which is fine and is stated); the current test of the eight and the round; throughput
in GiB/s; total data moved; errors; and for the whole system the memory available, the swap in use
and the memory pressure.

**Other sensors** the user has chosen to keep in view (section 8): fans, water temperature, voltage
regulator, memory modules.

**Over time**: temperature, clock, power and the chosen sensors over the whole run, one sample a
second. A run can last 8 hours or more, so a graph needs both the overview and the last minutes.
Useful on the time axis: the steps of a sequence, the turn of each core in a core-by-core test, the
temperature limit, the moments of errors and of throttling.

**Events**: a log of what happened and when: started, a core finished its turn, an error, a
throttling event, a safety stop.

## 8. Sensors

Available all the time, with or without a test (use case 6).

- Every sensor device the kernel exposes, grouped by device: temperatures, fan speeds, voltages,
  currents, power. A machine has between zero and about fifty values (section 14).
- Per value: current, minimum, maximum and average since the last reset; the limits the sensor
  itself reports; a reset for the statistics.
- The user can rename a sensor, hide it, and pin it. Pinned sensors are graphed and appear in the
  live view of a test.
- The clock of every logical CPU, the system's frequency driver and power mode, the battery state,
  and the error and throttle counters also live here or near here.

The data is messy, and the design has to absorb that:

- Labels come from the driver. Some are good ("Water In", "CPU VRM Temperature"), some are bare
  ("temp1"), some are missing, and two values can carry the same label.
- A sensor can be present and have no value at the moment.
- A fan header with nothing connected reads 0 RPM.
- Reported limits can be nonsense, such as 65261.8 °C or 0 °C. The application discards implausible
  limits, so a sensor has a limit or it has none; the design must not depend on every temperature
  having one.

## 9. Hardware information

As much as can be read without administrator rights (use case 5). Everything is copyable as text.

**Processor**: name; vendor, family, model, stepping; packages, cores, threads; kinds of cores and
how many of each; the structure with shared caches (which cores share which cache, cache sizes per
level); lowest and highest clock per kind of core; the system's preference ranking of the cores;
instruction-set features, of which a few matter to the tests (SSE2, AVX2, AVX-512, FMA) and about a
hundred others exist; which test variant the application will use on this CPU; microcode version;
the frequency driver and power mode; configured power limits (Intel only); the state of the kernel's
mitigations for CPU vulnerabilities.

Not available, by design: code names, manufacturing process, rated power. They would need a table of
CPU models, which this application does not keep.

**Memory**: total, available, swap. Per slot, from the firmware's description of the machine: slot
name, size, type (DDR4, DDR5), form factor, configured speed, manufacturer, part number, rank, and
empty slots. Serial numbers are hidden unless the user asks for them. Temperature of a module where
it has a sensor. Whether the machine reports memory errors to the system.

**What the module itself declares** (its SPD data), where the kernel exposes it: the standard
timings per speed grade, the performance profiles stored on the module (XMP, EXPO) with their speed,
timings and voltage, the manufacturer of the memory chips, and the week and year of manufacture. Two
things to be clear about. First, this is what the module offers, not what the machine is currently
using: of the settings in use only the configured speed is known. Second, it is often unavailable:
readable for most DDR4 modules, for DDR5 mainly on desktops with a recent kernel, rarely on laptops.
When it is unavailable, the interface says so for that module.

**Machine**: vendor, product and board names, firmware vendor, version and date; kernel and
distribution; the versions of the application and of its test engines. Firmware strings can be
placeholders: one of the reference machines calls itself "System Product Name". Graphics cards and
drives appear by name only; their temperatures are in the sensors.

Where something cannot be read, the interface says why in one short phrase ("needs administrator
rights", "this machine has no such sensor", "not exposed by the kernel for these modules").

## 10. Results, history and export

- **The result of a run**: the verdict; the result per core or per step; every error with its
  details; statistics of the sensors during the run (minimum, average, maximum); the graphs; the
  events; the parameters of the test; a snapshot of the hardware; the versions.
- **History**: every run is kept. A list with date, test or sequence, duration, verdict and number
  of errors; any entry opens its full result; entries can be deleted.
- **Interrupted runs** (use case 7): the application writes a log while it tests. If the machine
  froze or reset, the next start finds the unfinished run and says what was running when the log
  ended: which test, which core, how far, the last sensor values. For someone tuning a CPU a freeze
  is a result too. The run stays in the history, marked as interrupted.
- **Export** (use case 8): a result as text that reads well when pasted into a forum, and as a JSON
  file. No serial numbers and no host name unless the user adds them. The hardware information alone
  can also be copied as text.

## 11. Background, tray and notifications

A test can take a night, so the application keeps working with its window closed.

- **Closing the window during a run** does not end the run. The application continues in the
  background and stays reachable through a tray icon.
- **The tray icon** is a small monochrome icon in the panel of the desktop, with a plain menu. Ideas
  for the menu: show or hide the window, the state of the run in one line ("CPU, all cores: 42 min
  of 1 h, no errors"), the hottest CPU temperature, stop the test, start a recent test or sequence,
  quit. Decide what is useful.
- **Notifications**: the end of a run with its verdict, the first error, a safety stop. A
  notification can carry a button or two, such as "Show" and "Stop test".

Limits that the design has to respect:

- The tray menu is drawn by the desktop, not by the application. It can hold items with a label and
  an optional icon, separators, check and radio items, submenus and disabled items (useful for a
  status line). No custom content, no graphs, no colours. Labels and the icon can change while it is
  open or closed.
- On GNOME a single click on the tray icon opens the menu, so "show or hide the window" has to be
  the first item.
- The icon can change with the state (idle, running, error found, finished) by changing its shape.
  Colour is not reliable there.
- Some desktops have no tray: GNOME without an extension, for instance. And the user can deny an
  application the right to run in the background. In both cases closing the window during a run
  needs another answer: a dialog that offers to stop the test or to keep the window, for example.
  The prototype should show the case with a tray and the case without.

## 12. Preferences and the rest

- Temperature unit (°C or °F).
- Safety stops: the temperature limit and its value; stop on battery.
- What happens at an error: continue, or stop at the first one.
- What happens when the window is closed during a run.
- Which notifications are sent.
- History: how long runs are kept; clearing it.
- Export: whether serial numbers and the host name are included.
- Resetting sensor names, hidden sensors and pins.

Also expected of a GNOME application: an About dialog, a keyboard shortcuts dialog, a primary menu.

## 13. States the prototype must show

For the application as a whole:

1. First start, nothing has ever run.
2. Idle, with a history.
3. Choosing and configuring a test; editing a sequence.
4. Warnings before the start.
5. Preparing (memory test).
6. Running, no errors.
7. Running, errors found on one or more cores, test continuing.
8. Stopping.
9. Passed.
10. Failed.
11. Stopped by the user.
12. Aborted by a safety stop.
13. Start after an interrupted run.
14. A test that is unavailable on this machine.
15. The window being closed during a run, with and without a tray.

And for the data: a value that is missing on this machine, a sensor with no value right now, a
machine with no sensors at all, a limit that is unknown, a result that is inferred and not measured.

## 14. The machines

Real machines, with values that were measured on them. The same screen has to work on all of them;
please build the prototype so that they can be switched.

### A. Enthusiast desktop (AMD)

- AMD Ryzen 9 5950X: 1 package, 16 cores, 32 threads, one kind of core. Logical CPUs 0 to 15 are the
  first threads of the cores, 16 to 31 the second ones (CPU 16 shares a core with CPU 0). Two groups
  of 8 cores, each sharing a 32 MiB level-3 cache. Clock from 0.58 to 5.09 GHz. Preference ranking
  from 236 (cores 0 and 3) down to 166.
- CPU temperature: one sensor for the package ("Tctl") and one for each of the two groups of cores
  ("Tccd1", "Tccd2"). **No per-core temperature, no reported limit, no throttle counters.**
- Board sensors (driver "asus_wmi_sensors"): 9 fan inputs, of which 3 are connected (Chassis Fan 1
  at 488 RPM, HAMP Fan at 686, Water Pump at 1247) and 6 read 0; 14 voltages, two of them labelled
  "CPU Core Voltage"; 8 temperatures, among them CPU, CPU Socket, Motherboard, Chipset, CPU VRM,
  Water In and Water Out; the output current of the CPU voltage regulator.
- Power: no direct reading. Regulator current times voltage gives the power of the cores: 12 W idle,
  about 165 W under full load. It is a derived figure and is labelled as such.
- 4 x 16 GiB DDR4-3600 (Crucial, slots DIMM_A1 to DIMM_B2), each with a temperature sensor (about 41
  to 43 °C idle) whose reported limits are 0 °C, so it has none. SPD data readable for all four.
- Also: a graphics card with three temperatures and a fan; an NVMe drive with three temperatures,
  two of which report a limit of 65261.8 °C; a network chip with a temperature; a Wi-Fi chip whose
  temperature has no value while the radio is off. About 50 values in all.
- Firmware calls the machine "System Product Name"; the board is "ROG CROSSHAIR VII HERO".
- Idle: 52 °C, 12 W. All cores loaded: the package reaches 90.2 °C within 6 seconds and stays there,
  and the clock settles at about 3.7 GHz on all cores. This CPU is limited by temperature. The water
  warms from 37 to 40 °C over half an hour. One core loaded alone: 4.5 to 4.75 GHz, the highest on
  the cores the system ranks first.
- 64 GiB of memory with about 34 GiB free in normal use; 16 GiB of swap. A memory round over 24 GiB
  takes 90 seconds at 25 GiB/s.

### B. Laptop with two kinds of cores (Intel)

- Intel Core i7-13700H: 6 performance cores with two threads each (logical CPUs 0 to 11) and 8
  efficiency cores with one thread each (CPUs 12 to 19). Top clock 4.8 GHz for the first kind, 3.7
  GHz for the second.
- CPU temperature: the package and every one of the 14 physical cores, each with a limit of 100 °C.
  The labels follow the core numbers of the system, which are not contiguous: "Core 0", "Core 4",
  "Core 8" up to "Core 20" for the performance cores, "Core 24" to "Core 31" for the efficiency
  cores.
- Throttling is counted, per core and for the package. The configured power limit is readable: 45 W.
  **The power drawn is not. No fan sensor.**
- Battery: state, current and voltage.
- 2 x 32 GiB DDR5-4800 SO-DIMM. **No SPD data and no module temperature.** The machine reports
  memory errors to the system (count: 0). No swap.
- Other sensors: three NVMe temperatures, two unlabelled system temperatures, a Wi-Fi temperature.
  About 25 values in all.
- Idle: 40 °C. All cores loaded: the clocks drop at once to 2.8 GHz and 2.0 GHz, the temperature
  climbs slowly to 72 °C and never reaches the limit, the throttle counters stay at 0. This CPU is
  limited by power.
- The default size of the memory test is 52 GiB of 64. A round takes 105 seconds at 47 GiB/s.

### C. Small older laptop (Intel)

- Intel Core i7-6600U: 2 cores, 4 threads, one kind of core, top clock 3.4 GHz.
- CPU temperature: the package and both cores, with a limit of 100 °C. Throttling is counted. Power
  limits: 15 W long term, 25 W for the first half minute.
- One fan and four temperatures from the laptop's own driver, **all without labels**. Two more
  unlabelled temperatures, a Wi-Fi temperature, the battery. About 13 values in all.
- 2 x 16 GiB DDR4-2133 SO-DIMM. SPD data readable for one module and not for the other.
- All cores loaded: 92 °C in the first 30 seconds at 25 W, then 77 °C at 15 W, with the clock
  between 2.4 and 2.7 GHz. Limited by power, with the two phases visible.

### D. Workstation (layout case)

No measurements. 2 packages, 64 cores, 128 threads; 16 memory slots of which 8 are filled; per-core
temperatures absent. For checking that the views of sections 7 and 9 hold at this size.

### E. Virtual machine (empty case)

No measurements. 2 logical CPUs, no sensors of any kind, no memory module information, no clock
information. Tests run; almost everything else is "not available". For checking that the application
still makes sense when it knows nearly nothing.

## 15. What can be built

The application is written with GTK 4 and libadwaita. The design system reflects libadwaita: its
components, tokens, icons and fonts are all available, and using them as they are is always the
cheapest and the most consistent choice.

**Also available**, although the design system does not show them: virtualised lists, grids and
multi-column tables with sortable columns (GTK's ListView, GridView and ColumnView), for anything
with many rows; tooltips; popovers with arbitrary content; drag and drop for reordering.

**Custom drawing.** A custom element is a widget that paints itself with rectangles, rounded
rectangles, lines, curves, filled areas, gradients, text, shadows, opacity and clipping. That covers
a lot. A rough guide to cost:

- *Cheap*: a graph over time with several series, a limit line, shaded phases and markers; a
  sparkline inside a row; a grid of cells, one per logical CPU, grouped by core, cache group and
  package, each cell showing a state and a value; a bar with a marker; a small pill for a state; a
  ring or arc for progress or for a value against a limit.
- *More work, and fine where it earns its place*: a readout that follows the pointer over a graph;
  zooming and scrolling a graph in time; a diagram of the CPU's structure (packages, cache groups,
  cores, threads); a diagram of the memory slots; a histogram of the 64 bit positions for memory
  errors; an overview strip of a long run next to a detail view.
- *Not possible or not wanted*: blur of what lies behind an element (frosted glass); 3D; window
  decorations that differ from libadwaita's; embedded web content; fonts other than Adwaita Sans and
  Adwaita Mono; layouts that only work at one window size.

**Constraints that come from what the application is:**

- **It runs next to a load that uses every CPU.** The interface gets little processor time during a
  test, and it must not disturb the test. Data arrives once a second. Short transitions between
  values are fine; continuous animation that runs for the whole test is not.
- **A state is never shown by colour alone.** Passed, failed, running and the rest also need a
  shape, an icon or a word. The semantic colours of the design system (success, warning, error,
  accent) are the palette for states.
- **Light and dark style, and high contrast**, all from the design system's tokens.
- **Window size.** The main target is a desktop window of about 1000 to 1400 pixels in width. The
  application must stay usable down to about 400 pixels, with libadwaita's adaptive patterns.
- **Text will be translated.** Labels grow by a third in some languages, and the layout is mirrored
  for right-to-left languages. No text inside images.
- **Numbers.** Temperatures to one decimal at most, clocks in MHz or GHz, sizes in GiB with binary
  prefixes, durations as "1 h 12 min". Figures that change every second should not make the layout
  jump: Adwaita Mono or tabular figures.
- **One main window.** Dialogs and preferences use libadwaita's dialogs.

## 16. Out of scope

Not in this version, and not to be designed: tests of graphics cards or drives; benchmarks and
scores; control of fans, voltages or clocks; logging sensors to a file and alerts on thresholds;
comparing two runs side by side; an online database of results; a command-line mode.
