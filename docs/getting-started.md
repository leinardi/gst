# Getting started

Cautes stress-tests the processor and the memory of a Linux machine, watches the machine while the
tests run, and gives a verdict at the end. This page covers installing it, running the first Quick
Check, reading the result and what changed for users of GST.

## Install

Cautes is distributed through Flathub as `com.leinardi.Cautes`:

```bash
flatpak install flathub com.leinardi.Cautes
flatpak run com.leinardi.Cautes
```

The Flatpak includes every test engine. Cautes runs on x86-64 and on 64-bit ARM (aarch64). To build
it yourself, see [Building from source](building.md).

## The first Quick Check

The Quick Check answers one question: is anything broken in this machine? It is a built-in sequence
of two steps:

1. All Cores for 10 minutes: every logical CPU runs a computation whose answer is known.
2. One round of the Memory test over most of the free memory.

The whole check takes about 10 minutes plus one memory round. The card at the top of the Test view
shows the estimate for this machine, for example "About 12 min 11 s, then a plain answer."

To start it, use **Start Quick Check** on that card, or press Ctrl+Return anywhere in the window.
The [tests](tests.md) page describes every test and the other sequences.

### Warnings before a start

Before any run starts, Cautes checks for conditions that may spoil the result. When one applies, a
dialog lists it and asks before starting. The test still starts if you choose **Start Anyway**.

| Warning | What it means |
| --- | --- |
| Power Saver mode is on | Clocks are held down, so the load is lighter than usual. |
| The laptop runs on battery | Laptops limit power on battery, so the result is not a fair one. |
| Something else is using the processor | Other programs used more than a quarter of all logical CPUs over the last 10 seconds. |
| Little memory is free | The memory test could cover only a small part of the memory. Shown only when the run includes a memory test. |
| A test is already running | Only one test or sequence runs at a time. Stop it first. |

## What the verdicts mean

Every run ends with one verdict.

| Verdict | Meaning |
| --- | --- |
| Passed | No errors in the time the run lasted. No test can prove that a machine is stable; this one found no error in the time it ran. |
| Failed | At least one error was found. A run that found an error is failed, whatever happens after it. |
| Stopped | You stopped the run before its end, without an error. It is not a pass: the test did not complete. |
| Aborted | The run ended for a reason that is not a hardware fault. The verdict names the reason, for example "Aborted: Temperature Limit". |
| Interrupted | The machine froze or restarted while the run was going on. For someone tuning a processor, a freeze is a result too. |

A run is aborted for one of these reasons:

| Reason | What happened |
| --- | --- |
| Temperature Limit | The processor reached the temperature limit in force: its own reported limit, or the one set in Preferences. |
| Switched to Battery | The laptop switched from mains to battery during the run. |
| Short of Memory | The system ran short of memory during the memory test, so the test gave its memory back. |
| Engine Not Started | A test engine could not be started. |
| Supervisor Failed | The process that supervises an engine failed. |
| Worker Did Not Exit | The memory worker reported its end but did not exit. |
| Nothing Verified | The test ran to its end, but its engine verified no result, so it proves nothing. |

The first three are safety stops, which protect the machine; the others mean the test could not go
on. When a run already had an error, a safety stop does not change its verdict: it stays Failed, and
the sentence says how it then ended.

Stopping a run asks first, because a stopped run is not a pass. Closing the window or quitting
Cautes during a run can also stop it, depending on your preferences.

When Cautes starts and finds that the last run never finished, the Test view shows the card "The
Last Test Did Not Finish" with where the run was and the last sensor values it logged. If that run
had already found an error, it counts as Failed rather than Interrupted.

The CPU map of a run colours each logical CPU by its state: Waiting, Running, Passed, Failed,
Skipped, Not yet tested, Not part of this test, Not selected, or **No errors before the stop**. The
last one marks a CPU that found no error but did not finish its share of the test, because the run
ended early or, in Core by Core, only some of its turns ran. It did not pass.

## Where results go

- **History**: the History view lists every finished run with its date, duration, verdict and
  number of errors. Opening a run shows its full result: errors, graphs, events and the hardware it
  ran on. Preferences decide how long runs are kept (forever by default, or for a year, 3 months or
  a month) and can clear the history.
- **Sharing**: **Share…** on a result shows a text that reads well in a forum or a support request,
  with **Copy Text** and **Save as JSON…**. Serial numbers and the host name are left out unless you
  turn them on.
- **Retesting**: when a run found errors on some cores, **Retest Affected Cores…** opens Core by
  Core set up to test only those cores again.
- **Support report**: when Cautes misbehaves, **Save Support Report…** in the main menu saves one
  archive, `cautes-report-<date>.tar.gz`, to attach to an issue. It holds facts about this machine,
  its sensors and the diagnostic log, and optionally the last five runs. Serial numbers, the host
  name and the names you gave to sensors and sequences are left out, and Cautes checks every file
  for private values before saving.

## Running in the background

Closing the window during a run does not have to end it. Under Preferences, "Closing the Window
During a Test" has three choices:

- **Keep testing in the background** (the default): the window hides, the run goes on, and the
  notification "Cautes Keeps Testing" says so.
- **Ask**: a dialog offers to keep the window open, keep testing in the background, or stop the test
  and close.
- **Stop the test**: the run ends as stopped and Cautes quits.

Background running needs a desktop with a tray that allows it. Without one, Cautes asks instead.
While the window is hidden during a run, suspend and screen idle stay blocked.

The tray icon shows the state of the run by its shape: idle, running, an error, passed, stopped or
aborted. Its menu shows or hides the window, shows the run's progress and the hottest processor
temperature, stops a run, starts the Quick Check, Overnight, Undervolt Check, or All Cores, Core by
Core or Memory with their default options, and quits Cautes.

Cautes also sends notifications at the end of a run, at the first error and at a safety stop. Each
can be turned off in Preferences.

## Coming from GST

GST (GtkStressTesting) 0.7 is now Cautes, rewritten in Rust with GTK 4 and libadwaita. Its
application ID changed from `com.leinardi.gst` to `com.leinardi.Cautes`, and the Flatpak update
moves an installed GST to the new ID.

Flatpak moves GST's data folder along with it, but Cautes keeps nothing from GST 0.7: its settings
start from their defaults, and the old files are left unread. See
[Names](architecture.md#names) in the architecture.

Not kept from GST 0.7:

- the benchmarks;
- the check for updates.

New in Cautes:

- New tests on new engines. [Mlucas](https://github.com/primesearch/Mlucas) and OpenDCDiag load the
  processor, and Cautes's own memory test checks the memory. stress-ng is no longer used. OpenDCDiag
  runs only on x86-64.
- Cautes runs on 64-bit ARM (aarch64) as well as on x86-64.
- Fewer permissions: no network access and no commands run on the host.
