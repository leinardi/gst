# Cautes user interface

<!-- The decision rules below are numbered across sections and cited by number ("rule 23"), so
markdownlint's ol-prefix fix would renumber them; the groups of Preferences are bold lead-ins, like
the ones followed by a description; the string templates mark optional parts with brackets, which
the reference-link rule misreads; and URLs in quotes are string values, not links. -->
<!-- markdownlint-disable-file ol-prefix no-emphasis-as-heading reference-links-images -->
<!-- markdownlint-disable-file no-bare-urls -->

The interface of the Rust rewrite: every view, page, dialog and state, with the libadwaita and GTK
widgets behind them and every string a user sees. Written on 2026-12-03 from the final prototype,
and updated the same day after the prototype was revised to show the decisions below in
[`art/prototype`](../../art/prototype) (serve the folder and open `Main.dc.html`; its README says
how), which was designed from the [brief](design/interface-brief.md) and reviewed in three rounds.
What the review settled is recorded under "Interface" in the [research
index](research/README.md#interface); how the pieces run is in
[architecture.md](../architecture.md).

The application is renamed Cautes at `1.0.0` ([architecture.md, "Names"](../architecture.md#names)).
Until M8 makes the change in the application, this document keeps the name Cautes in its strings; M8
replaces it in both.

The parts below were extracted from the prototype's source by one agent per area and checked string
by string against it by a second; line references such as (Main 1746-1799) point into
`art/prototype/Main.dc.html` and its sibling files, so any statement can be checked. Where the
prototype was silent, inconsistent or a sample, the rules in [Decisions on the
gaps](#decisions-on-the-gaps) apply and take precedence over the parts.

## How to read this

- **Strings** in double quotes are the English source strings, verbatim. Every one is translatable;
  where a string contains a number it is built with `ngettext` and named placeholders, whatever
  singular or plural the prototype happened to show.
- **Machines A to E** are the five machines of the brief that the prototype simulates. Values given
  per machine are examples of the rule stated with them; the application computes them from the real
  machine.
- **Sample data** in the prototype (the other programs that load the processor, the battery level,
  seeded history, the user's sequence "Curve Tuning", the list of instruction-set features) shows
  the format, not content to ship.
- **The prototype's own tools**, the review controls on the right, the drawn top bar with its tray
  menu and notification bubbles, and the dashed box that stands for a closed window, are not part of
  Cautes. They are described because they list the states the application must reproduce, and they
  become the demo mode ([architecture](../architecture.md#testing)).
- Where two parts describe the same thing, the part named for it is the authority: notifications,
  the tray and closing the window belong to "The window and the desktop", the Preferences and the
  shortcuts to "History, sharing and the dialogs".

## Principles

- **Stock widgets first.** libadwaita and GTK widgets with their default styles. The custom pieces
  are the ones the design notes list: the CPU map, the graph over time, sparklines, the temperature
  bar, the bit histogram, the slot diagram and the state glyphs
  ([architecture](../architecture.md#interface)).
- **A state is a word, a shape and a colour**, never a colour alone.
- **Say why something is missing.** A value that cannot be read, a test that cannot run and a panel
  without data each say why in a short phrase.
- **Facts, not guesses.** "Throttling" only where the kernel counts it; power only from a sensor or
  a sensor the user defined; limits only when plausible.
- **Adaptive down to 360 × 294**, the libadwaita minimum.
- **Accessible from the first commit**: every interactive widget has an accessible label, drawn
  widgets expose their state as text, decorative parts are hidden from assistive technology.

## Decisions on the gaps

The first extraction found about 120 places where the prototype was silent, inconsistent or showed a
slip. The rules below settled them, and the prototype was then revised to show them; the parts
describe the revised prototype. Each part ends with "Still differs from the decisions", where the
prototype could not or did not follow a rule, and "Open in the prototype", for slips found in the
revision. **Where a part and a rule disagree, the rule applies.** A gap not covered here is settled
by the task that builds it, and this document is updated in the same commit. The list of the
original gaps is in the history of this file (commit 9e6e0d4).

### General rules

1. **Counts** use `ngettext`: "1 error", "1 self-test", "1 step", "1 fan input", "1 thread", "1
   sensor is hidden. Show it with the button in the header bar."
2. **Units.** Every temperature follows the unit preference, including spin rows (the title becomes
   "Stop At, °F" and range and value are converted), discarded limits, stored sentences and the
   cooling texts. Units are separated from the number by a space everywhere ("100 %", "1,200 RPM");
   large numbers use the locale's grouping, never by dropping the unit.
3. **Durations** have one format, rounded, with two-digit minutes and seconds after a larger unit:
   "1 h", "1 h 05 min", "12 min 05 s". Estimates ("about …") are rounded to whole minutes, so "about
   12 min", not "about 12 min 11 s". Dates in shared text and exports are absolute and carry the
   year; relative dates ("Today 19:49") are for the screen only.
4. **A past result shows what applied during its run.** The limit line, the temperature bar, the
   temperature stop, the derived power and the preferences in force are stored in the run record and
   read from there, never from the current preferences.
5. **The user's names and pins** apply everywhere a sensor is named, including the card for an
   interrupted run and the shared text. Names are not truncated in shared text; columns are padded
   to the longest name.
6. **Axes** of fans, currents and power start at zero and never go below it.
7. **Keyboard shortcuts** listed in the shortcuts dialog all work: Ctrl+Return starts the quick
   check through the same warnings dialog as the button; Ctrl+period opens "Stop the Test?".
   Shortcuts do not act while a dialog is open.
8. **High contrast** comes from libadwaita; custom drawing uses the theme's colours and the state
   shapes, so it follows without extra work.
9. **Narrow layout** below 600 sp of width, with an `AdwBreakpoint`. In narrow mode tables become
   two columns, as the design notes say, including "Sensors During the Run". Sorting the history
   when narrow is a menu in the header bar with every column, so the default order by date can be
   restored.

### Loading

Settled after M6a from the prototype's design notes ("Loading"), after a review in which content
filled in late without a sign: nothing appears late without a sign that it is coming.

- The machine is read once and the views share the read (`MachineReads`): the snapshot, then the
  engines installed and the CPUs Cautes may use. The view that asks first reads it, another that
  asks meanwhile waits for that read, and every later visit draws at once. The Test view asks at the
  start; Sensors, Hardware, Preferences and the Derived Power dialog ask when they are first
  opened, so they read nothing at the start of their own.
- Where the layout is known, it stays in place and the part being read shows a spinner:
  - Test view: every test and sequence row in place with its summary (a sequence's subtitle without
    its length, "Built in · All Cores, Memory") and a spinner in place of its arrow; the rows open
    nothing. The quick-check card has its text without the length and the caption "Checking this
    machine and its test engines…", and "Start Quick Check" is insensitive. The history and the
    user's sequences are read first, so the card for an interrupted run and the user's sequences
    are in place too.
  - Preferences, group "Safety Stops": the row "Checking This Machine", subtitle "The temperature
    stop offered depends on the processor’s limit and sensors", with a spinner, stands where the
    temperature stop will be. "Stop When a Laptop Switches to Battery" is shown on every machine, so
    it stays. On the page "Data" the row "Derived Power" shows a spinner in place of its subtitle
    and button.
  - The setup page needs no such row, unlike the prototype's: it opens only once the machine's
    facts are read, and until then the rows that open it wait.
- Where the layout depends on what is read, the view is a status page with a spinner until it is
  ready. Sensors: "Reading the Sensors", "Cautes is asking the kernel for every temperature, fan,
  voltage and power sensor.", until the machine is read and the first sample of its sensors has
  come (without it the view would say there are none). Hardware: "Reading the Hardware", "Cautes is
  reading the processor, the memory modules and the firmware.", until the machine and its engines
  are read. Once drawn, a view does not go back to its status page. The Sensors view's header
  buttons come with its sensors; "Copy as Text", the header button and the menu item, is
  insensitive while the Hardware view waits.
- A button whose action waits for data shows a spinner in place of its label, keeps its size, and
  ignores another click; its dialog opens only once it can be filled in, rather than open empty
  and fill in: "Set Up…", "Change…" and "Set Up Derived Power…" of the derived power. As the machine
  is usually read by then, the wait is rare.
- The spinners are GtkSpinner and turn only while animations are on, as the spinner of "Stopping…"
  (M4b): with reduced motion, and in the demo's capture, they are invisible and the text tells the
  state alone.
- No shimmering placeholders: they are not a GNOME convention.

### Tests and sequences

10. **Built-in sequences** are Quick Check, Overnight and, from M7.5, Undervolt Check. "Curve
    Tuning" is sample data and is not shipped.
11. **Memory threads**: the default is one thread per physical core, as [spike
    2](research/spikes/04-ram-engine.md) concluded. The prototype's cap at 16 is dropped. (Confirmed
    with the maintainer on 2026-12-05.)
12. **Memory size**: the default is what is available less a reserve, and the row's maximum is the
    available memory less the headroom the worker always keeps, so that the interface never offers
    a size the worker would refuse or could only take by eating into the headroom; the default
    never exceeds the maximum. The reserve is a tenth of the memory, at least the headroom
    `min(1 GiB, a quarter of the memory)`, so it shrinks on a machine with little memory and a
    Raspberry Pi with 1 GiB still tests what is available beyond 256 MiB ([architecture.md, "The
    memory worker"](../architecture.md#the-memory-worker)).
13. **Core by Core** has no "Logical CPUs" row. It chooses cores through "Cores to Skip" and "Load
    Both Threads of a Core". Cores to skip are listed by number. In the skip dialog the cores that
    will be tested read "Tested", not "Selected". Its "Load Pattern" (M7.5) pauses the load now and
    then; no other test has one.
14. **"Random" order** is shuffled anew for every round.
15. **Processor Diagnostic** shows no "Computation Size" and no "Instruction Set", which belong to
    Mlucas; its group "Processor" holds only "Logical CPUs". Processor and Memory defaults to
    "Large: also exercises memory", as its description says.
16. **A step of a sequence** is edited like everything else on the sequence page: changes apply at
    once, the header has no "Done", and the back button keeps them. Step mode leaves out "Before You
    Start" and "Safety and Errors", which are global.
17. **"Stop the sequence"** lets the failing step run to its end, subject to "When an error is
    found", and then ends the sequence as failed. It applies to a single step too. A step that runs
    until stopped is allowed only as the last step: for every other step "Until stopped" is left out
    of the choices, and the row's subtitle says "Only the last step can run until stopped."
18. **A step whose test is unavailable** on this machine is skipped when the sequence runs, shows
    "Skipped" in the steps strip, and is left out of the estimate.
19. **Sequence names** must not be empty; a name already in use gets " (2)" appended when the page
    is left.
20. **Warnings before a start** apply to every start: a test, a sequence from its page or its menu,
    the tray. "A test is already running" disables "Start", and the group's description then reads
    "Stop the running test first."
21. **The setup page and Preferences** use the same subtitles for the temperature stop, those of
    Preferences.

### The run

22. **Stop at the first error** ends the run as Failed; CPUs that had not failed read "No errors
    before the stop", and the verdict sentence says that the run stopped at the first error. A
    cooling test cut short this way shows no cooling result, only the errors.
23. **Cooling without settling.** When the maximum time is reached before the chosen temperature
    settles, the run passes if it found no errors, and the cooling result card names the limit it
    saw with "Did not settle within {maximum} min" added.
24. **The steps strip** marks the step where a run stopped, was aborted or was interrupted with that
    verdict's shape, not as waiting.
25. **Core by Core with several rounds**: a core is "Passed" only when all its rounds have passed;
    between rounds it reads "Waiting".
26. **The legend** of the CPU map lists every state shown on the map at that moment.
27. **Tooltips** of a cell give self-tests only for a CPU that ran them; the count is per CPU.
28. **On a finished run** the CPU map shows the last values of the chosen kind; on a machine without
    per-core clocks the "Clock" choice is not offered.
29. **"Clock against its peak"** compares with the peak of the whole run, as its words say.
30. **The graph's range switch** stores the range, not its position. Its caption names only what is
    drawn: the overview strip when there is one, throttling marks only when there are some.
31. **Memory pressure and swap** in the memory card are live values from the worker.
32. **The memory safety stop** also applies while the memory is being taken: pressure during the
    filling paces it, as [spike 2](research/spikes/04-ram-engine.md) found; swap use stops it.
33. **Event texts**: a stop always logs "Stop requested by you", then "Ended: stopped". A stop by
    closing the window or quitting logs "Stopped: the window was closed" or "Stopped: Cautes was
    quit" in its place, then "Ended: stopped", without "Stop requested by you" (settled in M7).
    Events of the same second keep the order in which they happened, with "Ended: …" last.
34. **Error notifications** name the CPU for processor errors and the count for memory and kernel
    errors; "The test continues, to find every failing core." is said only for processor errors. A
    failed run that is then aborted notifies under "End of a Run".

### Sensors and Hardware

35. **A real power sensor** is shown like any sensor, and in the package card as "Power" without the
    "Derived" tag. The setup of a derived power is not offered where one exists, and the reason says
    so: "This machine measures power: {sensor}."
36. **Hiding a pinned sensor** unpins it.
37. **A rename equal to the driver's label** counts as no rename.
38. **Statistics "since Cautes started"** cover the whole session, as the words say.
39. **Battery states** read "Charging, {n} %", "Discharging, {n} %", "Full" and "Not charging, {n}
    %", each followed by " · on mains power" where that applies.
40. **Power mode rows** show "Power Saver" while the system's power saver is on and nothing
    otherwise: the sandbox tells Cautes whether power saving is on and no other mode.
41. **Values that cannot be read** are drawn as such (dimmed, with the phrase that says why), not
    like a value.
42. **The small form of the CPU map** is used from 24 cores up, as the design notes say; in it the
    value of a cell is in its tooltip. The preference rank appears only where the view draws it.
43. **The module temperature** in the Hardware view follows the user's name for the sensor and
    leaves out a hidden one.
44. **Fans at zero** that are shown get the same narrow line and tooltips as other rows.
45. **Copy as Text** in the Hardware view copies what the view shows, so it follows "Show Serial
    Numbers" of that view; "Include Serial Numbers" in Preferences governs shared results only. The
    copied text includes every instruction-set feature, as the group's description promises.

### History, sharing, the window

46. **The card for an interrupted run** concerns only the most recent run, and "Open Result"
    dismisses it.
47. **A run interrupted after an error** is Failed, with "then interrupted" in its sentence: an
    error is a result, whatever happens after it.
48. **Retention**: at start, runs older than "Keep Runs" are deleted without a question; the newest
    run of each test and sequence is kept regardless, so that "Last run: …" stays true.
49. **Clear History** also clears a finished run shown in the Test view.
50. **JSON export** is the run record ([architecture](../architecture.md#the-run-record)) in one
    file, saved through the file chooser portal, with the same privacy switches as the text.
51. **The share dialog and Preferences** list the two privacy switches in the same order: serial
    numbers, then the host name.
52. **The tray icon** has a shape per verdict: Stopped, Aborted and Interrupted are not drawn as
    errors.
53. **"Stop Test"** in the tray and in notifications is disabled while the run is stopping. (Settled
    in M7: the tray shows "Stopping…" in its place, and a notification already shown is sent again
    without the button, since a shown notification cannot change.)
54. **The notification "Cautes Keeps Testing"** is sent whenever the window hides during a run,
    whichever path hid it. It tells where the test went, so no preference turns it off.
55. **Closing the window when no test runs** does what the prototype does: Cautes stays in the tray
    where there is one and running in the background is allowed, and quits otherwise. "Hide Cautes"
    in the tray does exactly what closing the window does (settled in M7, as "Tray icon and menu"
    has it): during a test it follows the preference, so with "Stop the test" it stops the test,
    and where the test cannot go on in the background it asks.
56. **After "Stop Test and Close"** the next start opens on the result of that run. (Settled in M7:
    also after "Stop and Quit", and across a restart of the machine, as the page of a past run,
    until a run goes live or the record is deleted.)

## The window and the desktop

### The window as a whole

Cautes has one main window (Adw.Window in the prototype, an AdwApplicationWindow in the application)
with the title "Cautes". Its content is an AdwNavigationView. The root page (tag "main", title
"Cautes", cannot be popped) is an AdwToolbarView with a header bar on top, an optional AdwBanner
under the header bar, the content of the selected view, and a bottom bar when the window is narrow.
Three other pages are pushed on top of it: "setup" (options of one test), "sequence" (one sequence)
and "result" (a past run). The stacks that occur are main; main, setup; main, sequence; main,
sequence, setup (the options of one step); and main, result. (Main 22-29, 228, 304, 352, 2190-2194)

All dialogs are libadwaita dialogs attached to this window: one AdwAlertDialog reused for every
confirmation, three AdwDialog (share a result, choose CPUs, derived power), AdwPreferencesDialog,
AdwShortcutsDialog and AdwAboutDialog. Toasts appear in an overlay over the window. (Main 361-485)

The prototype draws the window at 1220 by 856 pixels, and at 400 by 820 pixels when the review
control "Narrow Window" is on. It defines no minimum size and no default size other than these two
drawings. The brief asks for a main target of about 1000 to 1400 pixels in width and for a layout
that stays usable down to about 400 pixels. The content of a view is centred with a maximum width of
1180 pixels; the test chooser is limited to 920 pixels and the setup and sequence pages to 760
pixels (an AdwClamp). (Main 2447, 2454; gst.css 33-35; brief 490-491)

The application opens at 1220 by 720 pixels the first time and keeps its size and maximised state
after that; its minimum is 360 by 294 (settled in M4a). The width is the prototype's, inside the
brief's range; the height is the largest that fits the 1366 by 768 screens of the laptops at hand
under GNOME's top bar, since the prototype's 856 does not. The narrow layout applies below 600 sp
(rule 9), through one AdwBreakpoint on `max-width: 599sp`.

### Header bar of the main page

The main page has an AdwHeaderBar with three parts. (Main 2391-2407)

- **Start side**, depending on the selected view:
  - Test: nothing.
  - Sensors, only when the machine has at least one sensor (not on machine E): a GtkButton with the
    icon view-refresh and the tooltip "Reset Minimum, Average and Maximum", which resets the
    statistics and shows the toast "Statistics reset"; then a GtkToggleButton whose icon is
    view-conceal with the tooltip "Show Hidden Sensors" when off, and view-reveal with the tooltip
    "Hide Hidden Sensors" when on. It is off by default.
  - Hardware: a GtkButton with the icon edit-copy and the tooltip "Copy as Text", which copies the
    hardware information and shows the toast "Hardware information copied".
  - History, at every width: a GtkMenuButton with the tooltip "Sort", disabled while the machine has
    no run in the history. Its icon is view-sort-descending while the order is descending and
    view-sort-ascending while it is ascending (see "Open in the prototype"). Its menu has two
    sections of radio items: the columns "Date", "Test or Sequence", "Duration", "Verdict" and
    "Errors", with the current sort column checked; then "Ascending" and "Descending", with the
    current direction checked. Choosing the current column keeps the direction; choosing another
    column sorts it newest first for "Date" and ascending for the others. The sort is the same one
    the column headers of the table set, so the menu can always restore the default order by date.
    (Main 2042-2052, 2402-2403)
- **Title**: in a wide window an AdwViewSwitcher (wide policy, accessible label "Views"). In a
  narrow window the title of the selected view as plain text: "Test", "Sensors", "Hardware" or
  "History".
- **End side**: a GtkMenuButton, the primary menu, with the icon open-menu and the tooltip "Main
  Menu". Its menu has three sections:
  1. "Copy Hardware Information" (Shift+Ctrl+C), "Save Support Report…": both about this
     machine.
  2. "Preferences" (Ctrl+,), "Keyboard Shortcuts" (Ctrl+?), "About Cautes".
  3. "Quit" (Ctrl+Q).

"Preferences", "Keyboard Shortcuts" and "About Cautes" open their dialogs, "Save Support Report…"
the dialog of "Support report". "Copy Hardware Information"
does the same as the "Copy as Text" button. "Quit" follows the rules in "Closing the window and
quitting".

### View switcher and bottom bar

There are four views, in this order: "Test" (icon: a chip with a check mark inside), "Sensors" (a
thermometer), "Hardware" (the stock computer icon) and "History" (the stock document-open-recent
icon). The view shown at the start is Test. Selecting a view only changes the content of the main
page. (Main 2391, 2106, 2189)

- In a wide window the switcher is the title widget of the header bar and there is no bottom bar.
- In a narrow window the header bar shows the name of the view, and an AdwViewSwitcherBar (always
  revealed, accessible label "Views") with the same four pages is the bottom bar of the main page.
  Pushed pages have no bottom bar. (Main 2405-2409)
- The Test page of the switcher carries the needs-attention mark while a test is live, at least one
  error has been found, and another view is selected. (Main 2391)

### Banner on the other views while a test runs

While a run is live (preparing, running or stopping) and the selected view is not Test, an AdwBanner
is revealed under the header bar of the main page. It is not shown on pushed pages and not after the
run has ended. (Main 2408)

- Title, pattern: "<run title> is running, <elapsed>" followed by ", no errors so far" when no error
  has been found, or by ": <n> error found" (n = 1) or ": <n> errors found". The run title is the
  name of the test or of the sequence. Example: "All Cores is running, 47 min 10 s: 2 errors
  found".
- The elapsed time uses the one duration format of the prototype, which this part uses everywhere:
  rounded to the nearest unit shown; below a minute only seconds ("47 s"); below an hour minutes,
  then the seconds in two digits when they are not zero ("20 min", "12 min 05 s", "47 min 10 s");
  from an hour up hours, then the minutes in two digits when they are not zero ("1 h", "1 h 05 min",
  "2 h 11 min"). The prototype no longer has a separate short format. (Main 631-639)
- Button: "Show". It selects the Test view.
- The text says "is running" in the preparing and stopping phases too.

### Pushed pages: titles, back button, header buttons

Each pushed page is an AdwNavigationPage with its own AdwHeaderBar; the back button is the one
AdwNavigationView provides, and the prototype adds none of its own. Going back also closes the CPU
picker if it is open. (Main 2190)

- **Setup page**: the title is the title of the test ("All Cores", "Core by Core", "Processor
  Diagnostic", "Memory", "Cooling", "Processor and Memory"). At the end of the header bar is a
  suggested button "Start". It is disabled while a run is live, and starts the test at once: the
  page shows the warnings in its own group, so the alert of warnings is not used here. When the page
  was opened from a step of a sequence, the header bar has no button: each change is stored in the
  step as it is made, and the back button returns to the sequence page with the changes kept. When
  the test is unavailable on the machine there is no button. (Main 1841-1843, 2195-2208, 2461)
- **Sequence page**: the title is the name of the sequence (for example "Curve Tuning"). At the
  end of the header bar is a suggested button "Start", disabled while a run is live or when no step
  of the sequence can run on this machine (it has no steps, or only steps whose test is
  unavailable). It starts the sequence, through the alert of warnings when a warning applies (see
  "Alert dialog"). (Main 1915-1916, 2248, 2462)
- **Result page**: the title is the title of the run. At the end of the header bar is a
  GtkMenuButton with the icon view-more and the tooltip "Result Menu", with two sections: "Share
  Result…" (opens the share dialog) and "Delete Result" (opens the alert "Delete This Result?").
  (Main 2416-2418, 2464)
- Starting a run from any page selects the Test view and pops to the main page. (Main 2255)
- The fallback titles "Test", "Sequence" and "Result" exist only for a page with no content and are
  never visible. (Main 2461-2464)

### Alert dialog

One AdwAlertDialog serves every confirmation. Each use sets a heading, a body, the responses in
order, the default response and the close response (Escape). Two uses add an extra child under the
body: a bulleted list, or an entry. Any response closes the dialog; only the responses named below
do more. (Main 361-368, 2331-2345, 2467)

| Use | Heading | Body | Responses, in order | Default | Close |
| --- | --- | --- | --- | --- | --- |
| Stop a run | "Stop the Test?" | "The run ends as stopped, which is not a pass, even without errors. Stopping takes a few seconds." | "Keep Testing"; "Stop" (destructive) | "Keep Testing" | "Keep Testing" |
| Start with warnings | "Start the Quick Check?" for the Quick Check, otherwise "Start “<name of the test or of the sequence>”?" | "Something may spoil the result:", or "Stop the running test first." while a run is live; then a bulleted list of the titles of the warnings | "Cancel"; "Start Anyway" (suggested, disabled while a run is live) | "Start Anyway", or "Cancel" while a run is live | "Cancel" |
| Delete a sequence | "Delete “<name>”?" | "The sequence is removed. Results of runs that used it stay in the history." | "Cancel"; "Delete" (destructive) | "Cancel" | "Cancel" |
| Delete a result | "Delete This Result?" | "The run and its full result are removed from the history." | "Cancel"; "Delete" (destructive) | "Cancel" | "Cancel" |
| Clear the history | "Clear the History?" | "Every result on this machine is deleted, with its errors, graphs and events." | "Cancel"; "Clear History" (destructive) | "Cancel" | "Cancel" |
| Close during a run | "A Test Is Running" | one of five texts, see below | "Keep Window Open"; optionally "Keep Testing in the Background" (suggested); "Stop Test and Close" (destructive) | "Keep Window Open" | "Keep Window Open" |
| Quit during a run | "Quit and Stop the Test?" | "The run ends as stopped, which is not a pass." | "Cancel"; "Stop and Quit" (destructive) | "Cancel" | "Cancel" |
| Rename a sensor | "Rename Sensor" | one of two texts, see below, and an entry with the accessible label "Sensor name" | "Cancel"; "Rename" (suggested) | "Rename" | "Cancel" |

What the acting response does:

- **"Stop"**: the run enters the stopping phase and the event "Stop requested by you" is logged. In
  the prototype the run ends 2.5 seconds later (real time). It ends as Stopped, or as Failed if an
  error had been found. (Main 2257-2258, 2155, 2171)
- **"Start Anyway"**: starts the test or the sequence the alert was opened for, unless a run has
  become live meanwhile. The alert serves every start except the "Start" button of the setup page:
  "Start" of the sequence page, "Start" in the menu of a sequence and "Start Quick Check" in the
  quick check card of the chooser, "Run Again" of a finished run, the "Start" submenu of the tray
  and Ctrl+Return. It opens
  only when at least one warning applies, and it shows the window if it was hidden; without
  warnings the start happens at once. The list holds the titles of the warnings that apply, in this
  order: "Power Saver mode is on", "The laptop runs on battery" (laptops only), "Something else is
  using the processor", "Little memory is free" (only when the test, or a step of the sequence that
  can run on this machine, is Memory or Processor and Memory) and "A test is already running".
  While a run is live the last warning always applies, so the alert opens with "Start Anyway"
  disabled. (Main 1798-1806, 2240-2249, 2260, 2334)
- **"Delete"** (sequence): removes the sequence, goes back to the main page, shows the toast
  "Sequence deleted". (Main 2229, 2335)
- **"Delete"** (result): removes the run from the history, goes back to the main page, clears the
  Test view if it showed this run, shows the toast "Result deleted". (Main 2262, 2336)
- **"Clear History"**: the dialog is opened from "Clear History…" in Preferences, which closes the
  preferences dialog first. The response deletes every run of this machine, clears the Test view
  if it shows a finished run of this machine, dismisses the card "The Last Test Did Not Finish",
  goes back to the main page and shows the toast "History cleared". A live run stays. (Main 443,
  2466, 2337)
- **"Rename"**: the entry is filled with the current name. Activating the entry (Enter) is the same
  as "Rename". An empty name, or only spaces, restores the original name, and so does a name equal
  to the driver's own (its label, or the input name when it has no label): it is stored as no
  rename. The body is, for a sensor
  of a driver, "The driver calls it “<driver label, or the input name when it has no label>” (<input
  name> of <device title in lower case>). The new name is used everywhere in Cautes. Leave it empty
  to restore the driver’s name." Example: "The driver calls it “Tctl” (temp1 of processor). …". For
  the derived power sensor it is "Derived from <current input> × <voltage input>. The new name is
  used everywhere in Cautes. Leave it empty to restore “Derived power”." (Main 2364-2368, 2344)
- The close and quit dialogs are described in the next section.

### Closing the window and quitting

Closing the window means the close button of the window or Ctrl+W. In the prototype the drawn
window's own close button is not wired; the review control "Close the Window", Ctrl+W and the tray
item "Hide Cautes" stand for it. (Main 25, 542, 2319-2328, 2380, 2439)

**No run is live.** The window closes without a question. If the desktop has a tray and background
running is allowed, Cautes keeps running with its tray icon; otherwise Cautes quits. (Main 2322)

**A run is live** (preparing, running or stopping). The rules are applied in this order:

1. The preference "Closing the Window During a Test" is "Stop the test": the run ends at once as
   stopped, with the event "Stopped: the window was closed" in its log, the window closes and Cautes
   quits. No question is asked. (Main 2324)
2. Otherwise, the desktop has no tray or background running is not allowed: the alert "A Test Is
   Running" opens with two responses, "Keep Window Open" and "Stop Test and Close". Its body is
   "This desktop doesn’t allow Cautes to run in the background, so the test can’t go on without its
   window." when background running is not allowed, and "This desktop has no tray, so the test can’t
   go on without its window." otherwise. (Main 2312-2317, 2325)
3. Otherwise, the preference is "Ask": the same alert opens with three responses, "Keep Window
   Open", "Keep Testing in the Background" and "Stop Test and Close", and the body "Closing the
   window ends the test unless Cautes keeps it running in the background." (Main 2313-2317, 2325)
4. Otherwise (the preference is "Keep testing in the background", the default): the window hides,
   the run goes on, and the notification "Cautes Keeps Testing" is sent. It is sent on this path and
   through the alert alike, whatever the notification preferences. (Main 2326-2327)

In the application (settled in M7), a Cautes in the Flatpak sandbox asks the desktop whether it may
run in the background when the window is about to hide, and hides only once the desktop says yes;
"Keep Testing in the Background" in the alert asks the same way. While the desktop has not answered
after two seconds, the alert opens with the body "Cautes is still asking the desktop whether it may
run in the background, so the test can’t go on without its window."; when asking failed, "Cautes
could not find out whether it may run in the background, so the test can’t go on without its
window." Both have the two responses "Keep Window Open" and "Stop Test and Close". An answer that
comes while the alert is open changes its body in place, and a yes adds "Keep Testing in the
Background"; the window hides only when that is chosen. With no run, the window stays shown until
the desktop answers, and Cautes quits on a no.

Responses of the alert "A Test Is Running": "Keep Window Open" changes nothing. "Keep Testing in the
Background" hides the window and sends the notification "Cautes Keeps Testing". "Stop Test and
Close" ends the run as stopped with the event "Stopped: the window was closed", closes the window
and quits Cautes. A run stopped this way is Failed, not Stopped, if it had found an error. (Main
2338-2342, 2171)

While the window is hidden during a run, the test goes on and suspend and screen idle stay blocked.
(Main 2456)

**Quit** (primary menu, Ctrl+Q, or "Quit" in the tray menu). With no live run Cautes quits at once.
With a live run the window is shown if it was hidden, and the alert "Quit and Stop the Test?" opens;
"Stop and Quit" ends the run as stopped, with the event "Stopped: Cautes was quit" in its log, and
quits; "Cancel" changes nothing. Here too the run is Failed if it had found an error. (Main 2330,
2343, 2171)

The end of a run by any of these paths sends the end-of-run notification, if it is enabled.

After "Stop Test and Close", "Stop and Quit" or the preference "Stop the test", the ended run stays
the run of the Test view: when Cautes is launched again ("Launch Cautes" in the dashed box, or
"Show" in a notification), the window opens on the result of that run. (Main 2171-2172, 2329, 2443)
In the application (settled in M7) the result opens as the page of a past run over the Test view, as
long as no other run has gone live since and its record is still there; "Done" forgets it too.

#### The preference that controls it

In Preferences, page "General", group "Background", there is an AdwComboRow "Closing the Window
During a Test" with the choices "Keep testing in the background" (default), "Ask" and "Stop the
test". Its subtitle is "Cautes stays reachable through its icon in the top bar." when the desktop
has a tray and allows background running. Otherwise it is "Not available on this desktop: it has no
tray. Cautes asks instead." or, when a tray exists but background running is denied, "Not available
on this desktop: background running is not allowed. Cautes asks instead." The row stays enabled in
every case. (Main 432, 2478-2479)

#### The dashed box (prototype only)

When the window is hidden or Cautes is not running, the prototype draws a dashed box in its place
with the application icon, a title, a sentence and a button. It is not part of the application. Its
texts are: "Cautes Is Testing in the Background" with "<run title>, <elapsed>, no errors so far. The
window is closed; the test goes on, and suspend and screen idle stay blocked." (or ", 1 error" or ",
<n> errors" in place of ", no errors so far") and the button "Show Cautes"; "Cautes Is Running in
the Background" with "The
window is closed." and "Show Cautes"; "Cautes Is Not Running" with "Launch it to see the window."
and "Launch Cautes". (Main 487-494, 2454-2457)

### Tray icon and menu

The tray icon and its menu are drawn by the desktop (a status notifier item); the prototype
simulates them in a drawn top bar, which is not part of the application. The icon exists while
Cautes runs and the desktop has a tray. Its tooltip is "Cautes". (Main 516-527, 2428)

**Icon.** It is monochrome and its shape encodes the state; colour is not used. All seven shapes
are the same chip outline (a rounded square with two pins on each side) with a different mark
inside. Only a failure is drawn with the cross: each verdict of a finished run has its own shape.
(Main 589-599, 2429-2430)

| State | Mark inside the chip | When |
| --- | --- | --- |
| Idle | none | no run is shown in the Test view |
| Running | a triangle pointing right | a run is live and has no error |
| Error | a cross | a run is live and has an error; or the finished run still shown in the Test view failed |
| Finished | a check mark | the finished run still shown in the Test view passed |
| Stopped | a small filled square | the finished run still shown in the Test view was stopped |
| Aborted | an exclamation mark (a short bar over a dot) | the finished run still shown in the Test view was aborted by a safety stop |
| Interrupted | a zigzag line | the finished run still shown in the Test view was interrupted; no path of the prototype reaches it (see "Open in the prototype") |

After the user dismisses a finished run with "Done", the icon is the idle one again.

**Menu**, a plain menu of four sections. (Main 2431-2440)

1. "Hide Cautes" when the window is shown, "Show Cautes" when it is hidden. "Show Cautes" shows the
   window. "Hide Cautes" does exactly what closing the window does, with all the rules above.
2. A status line, disabled, and under it a temperature line, disabled.
   - Status while a run is live: "<run title>: <elapsed>" then " of <total>" when the run has a
     known length, then ", no errors", ", 1 error" or ", <n> errors". Example: "All Cores: 20 min of
     1 h, no errors".
   - Status while a finished run is still shown: "Last run: <verdict word in lower case>, <run
     title>". Example: "Last run: passed, Core by Core".
   - Status otherwise: "No test running".
   - Temperature line: "Hottest: <name of the processor's package sensor, with the user's renaming>
     <temperature with one decimal and the unit>". Example: "Hottest: Tctl 52.3 °C" (the value is
     the one of the moment). The sensor is "Tctl" on machines A and D and "Package id 0" on B and C.
     On machine E, which has no temperature sensor, the line is absent.
3. While a run is preparing or running: "Stop Test". It shows the window and opens the alert "Stop
   the Test?". While the run is stopping the item reads "Stopping…" and is disabled. Otherwise: a
   submenu "Start" with "Quick Check", "All Cores, 1 hour", "Core by Core, 1 round", "Memory, 4
   rounds", "Overnight" and "Undervolt Check". Each shows the window and starts that sequence or
   that test with its default options, through the alert of warnings when a warning applies.
4. "Quit".

The labels and the icon follow the data, which changes once a second, whether the menu is open or
closed. (brief 333-334)

### Notifications

Cautes sends desktop notifications; the prototype draws them as bubbles under the simulated top bar
(at most three, newest first), each with a dismiss button with the tooltip "Dismiss". The bubbles
and that button are not part of the application. Each notification has a title, a body and one or
two buttons. (Main 528-538, 2442-2445)

Buttons: "Show" withdraws the notification, shows the window (starting Cautes if it is not running),
selects the Test view and pops to the main page. "Stop Test" does the same and then opens the alert
"Stop the Test?". While the run is stopping, "Stop Test" is disabled. (Main 2443)

| Notification | Sent when | Title | Body | Buttons |
| --- | --- | --- | --- | --- |
| Background | the window hides during a run and the run goes on, on every path (closing the window, "Hide Cautes" in the tray, or "Keep Testing in the Background" in the alert); no preference turns it off | "Cautes Keeps Testing" | "<run title> goes on in the background. The Cautes icon in the top bar shows the window or stops the test." | "Show", "Stop Test" |
| First error | the first error of a run is found, and the preference "First Error" is on | "Error Found on Core <core number>" for an error of a CPU; "Error Found" for a memory error or one reported by the kernel | "<short text of the error>. " then "The test stops." when the preference stops at the first error, else "The test goes on, to count every error." for a memory error, "The test continues, to find every failing core." for an error of a CPU, and "The test continues." for an error reported by the kernel | "Show" and "Stop Test"; only "Show" when the test stops |
| End of a run | a run ends with any verdict but Aborted, and the preference "End of a Run" is on; this includes a run that had failed and was then ended by a safety stop | "Test Passed", "Test Stopped", "Test Failed: 1 Error" or "Test Failed: <n> Errors" | "<run title>. <text of the verdict>" | "Show" |
| Safety stop | a safety stop ends a run that had found no error (verdict Aborted), and the preference "Safety Stop" is on | "Test Aborted: <reason>", with the reasons "Temperature Limit", "Switched to Battery", "Short of Memory" | "<run title>. <text of the safety stop>" | "Show" |

The preferences are three AdwSwitchRow in the group "Notifications" of Preferences, all on by
default: "End of a Run" (subtitle "With its verdict"), "First Error" and "Safety Stop". (Main
434-438, 2067)

Texts that fill the patterns (Main 1167-1190, 1236-1255, 2163, 2175, 2284, 2299-2301):

- Short text of an error: "CPU <n> (core <n>): wrong result", "… : worker crashed", "… : worker
  hung", "… : diagnostic test failed"; "Memory: <n> errors in “<pattern test>”" ("1 error" for
  one); "Kernel: machine check, corrected". The four words for an error of a CPU are at Main 1167.
  Example of a whole first-error notification: "Error Found on Core
  3" with "CPU 19 (core 3): wrong result. The test continues, to find every failing core."
- Verdict text, passed: "No errors in <duration>." (with " over <n> steps" before the full stop for
  a sequence, counting only the steps that ran, "1 step" for one), then, when steps were skipped, "
  1 step was skipped: not available on this machine." or " <n> steps were skipped: not available on
  this machine." Example: "Core by Core. No errors in 48 min."
- Verdict text, stopped: "Stopped after <duration>, no errors so far."
- Verdict text, failed: the parts "<n> error(s) on <n> core(s): core <n> (<kind>), …", "<n> memory
  error(s)", "<n> reported by the kernel", joined with "; " and ended with a full stop; then " Then
  stopped by you after <duration>.", " Then aborted: <text of the safety stop>" or " The run stopped
  at the first error, after <duration>." when that is how it ended. The counts have a singular: "1
  error on 1 core: …", "1 memory error". Example: "All Cores. 2 errors on 2 cores: core 3 (wrong
  result), core 5 (worker
  crashed)."
- Text of a safety stop: "The processor reached <temperature>, its own reported limit." or "The
  processor reached <temperature>, the limit set in Preferences."; "The laptop switched to battery
  <duration> into the run."; "The system ran short of memory during the memory test: it started
  swapping."
- Durations use the one format described under the banner: "7 s", "23 min", "20 min 10 s", "1 h".

### Toasts

A toast is an AdwToast in an AdwToastOverlay at the bottom centre of the window. Only one is shown
at a time: a new toast replaces the current one. It disappears after 5 seconds or when dismissed.
(Main 481-485, 2182-2184; gst.css 8-9)

The toasts of the application, verbatim:

- "A test is already running" ("Run Again" was asked while a run is live; every other start is
  disabled then, or opens the alert of warnings, which names the running test).
- "Duplicated as “<new name>”" (the new name is the old one followed by " (Copy)").
- "Sequence deleted", "Result deleted", "History cleared".
- "Derived power set up", "Derived power turned off".
- "Sensor hidden" with the action button "Undo", which shows the sensor again.
- "Sensor hidden and unpinned" with the action button "Undo", when the hidden sensor was pinned:
  hiding it also unpins it, and "Undo" shows it and pins it again.
- "Statistics reset".
- "Sensor names, hidden sensors and pins reset".
- "Hardware information copied", "Result copied as text".
- "Saved as cautes-result-<date of the run as YYYY-MM-DD>.json".
- "No temperature per core on this processor" (the per-CPU value "Temperature" was chosen on a
  machine without it).

(Main 1505, 2228, 2252, 2260, 2335-2337, 2350, 2355-2363, 2369-2371, 2470)

The helper that copies text has a fallback toast "Copied to clipboard"; every call gives its own
text, so it is never shown. (Main 2186)

### Support report

Settled in M6b, the dialog revised with the prototype after it. A support report is one archive,
`cautes-report-<date>.tar.gz`, made to be attached to an issue (architecture.md, "The support
report"). Five places offer it, each with the words "Save Support Report…" and the window action
`win.save-support-report`: the primary menu, beside "Copy Hardware Information" since both are
about this machine; a pill on the Sensors view's empty state; a pill beside "Check Again" on "No
Test Engines Installed"; a pill after "Share…" on the verdict card of an aborted run; and the
suggested response of the alert "Could Not Start the Test".

libadwaita 1.9's About dialog keeps its links on the main page and has only the debugging
information on its "Troubleshooting" page, with no place for a link of the application's, so the
link the plan put there is the primary menu's item instead. The About dialog's "Troubleshooting"
page shows the top of the report's README (Cautes's version and build, the Flatpak runtime, the
architecture, the kernel, and each engine with its version or "not installed", OpenDCDiag on
x86-64 only), saved as `cautes-debug-info.txt`, and its support link opens the issue tracker.

Every place opens the same AdwDialog, titled "Save Support Report", 560 pixels wide:

- Header bar without window buttons: "Cancel" at the start, "Save…" (suggested, the default) at
  the end.
- The intro "When Cautes misbehaves, this report gives the developer the facts about this machine
  that are hard to collect by hand. It is one file to attach to an issue.", and under it a dimmed
  status line, "Saved as {name}, in the folder you choose. Attach it to an issue."
- A group "Always Included" with four rows, each with an icon and this machine's summary: "Cautes
  and This System", "Cautes {version} · {runtime} {branch} · {arch} · Linux {kernel} · {n} test
  engine(s) found" (or "no test engines found"; the runtime and the kernel only when known; read
  off the main thread as the dialog opens); "Hardware", "As Cautes sees it, without serial numbers";
  "Sensor and Hardware Recording", "{n} sensor(s) and the hardware files Cautes reads, so the
  developer can replay this machine" (without the count on a machine without sensors); "Diagnostic
  Log", "What Cautes did since it started, and what went wrong".
- A group "Optional" with one switch row, off at every opening: "Include the Last Five Runs",
  subtitle "Their settings, verdicts, errors and sensor values; never the engines’ raw output.",
  preceded by "{n} run(s) so far." with fewer than five runs; with none the row is insensitive and
  its subtitle is "No runs yet on this machine."
- The privacy promise beside a padlock (channel-secure): "Left out: serial numbers, the host name,
  and the names you gave to sensors and sequences. Before saving, Cautes checks every file for
  private values, and saves nothing if it finds one."

"Save…" opens the file chooser with the name `cautes-report-<date>.tar.gz` and the filter "Support
reports"; dismissing it says nothing. Once a file is chosen the report is made off the main thread
and written there, and meanwhile "Save…" shows a spinner at its own width (accessible label
"Saving the report"), the switch is insensitive and the status line reads "Saving {name}…", which
tells the state with animations off too. Closing the dialog ("Cancel", Escape) still stops it: a
report made after it closed is not written, and a write under way is cancelled without leaving a
file; nothing is said. Otherwise the dialog closes and:

- Saved: the toast "Report saved as {name}" with the button "Open Folder", which shows the file in
  its folder.
- A private value found: the alert "Report Not Saved", "Before saving, Cautes found a private value
  in one of the report’s files, so it saved nothing." followed, with the runs included, by "The
  last runs are the likeliest place: try again without them." and the responses "Close" and "Try
  Without the Runs" (suggested), which opens the dialog again with the runs left out; without
  them, by "Please open the issue without the report and mention that its privacy check refused
  it." and "Close" alone.
- Larger than 20 MiB: the alert "Report Too Large", "The report would be {size}, more than the 20
  MiB limit, so Cautes saved nothing." (the size in whole MiB, rounded up) followed by "Without the
  last runs it is much smaller." and the same two responses, or by "Most of it is the sensor
  recording. Please open the issue without the report and mention its size." and "Close".
- Not written: the alert "Could Not Save the Report", "Cautes could not write {name} in the folder
  you chose: {reason}.", the reason as GLib gives it, with "Close" and "Choose Another Folder…"
  (suggested), which opens the dialog again as it was and the file chooser at once. A report that
  could not be made at all says "Cautes could not make the report. Its diagnostic log has the
  details." with "Close" alone.

In the demo the report is that of the machine shown, its recording replayed, without a host name.
The demo's scenario `start-failed` (a case of state 2, on A) shows the alert "Could Not Start the
Test" with its body for a permission refused, so the shot and `make demo-check` can see its
response "Save Support Report…". The demo's shots also show the report's dialog and About on its
page "Troubleshooting", on A; `cautes demo --dialog report` opens the dialog by hand.

### Keyboard

The window handles these keys. (Main 2374-2384)

| Keys | Action |
| --- | --- |
| Alt+1, Alt+2, Alt+3, Alt+4 | Select Test, Sensors, Hardware, History, and pop to the main page |
| Ctrl+, | Open Preferences |
| Ctrl+? | Open Keyboard Shortcuts |
| Ctrl+Q | Quit (with the question during a run) |
| Ctrl+W | Close the window (with the rules above) |
| Shift+Ctrl+C | Copy the hardware information, toast "Hardware information copied" |
| Ctrl+Return | Start the Quick Check, through the alert of warnings when a warning applies (while a run is live the alert opens with "Start Anyway" disabled) |
| Ctrl+. | Open the alert "Stop the Test?" while a run is preparing or running; nothing otherwise, nor while the run is stopping |

The handler is attached to the area of the window, so the keys work on the main page and on the
pushed pages alike, and it does not look at whether a dialog is open. In the prototype the Meta key
counts as Ctrl, and Ctrl+? is also accepted as Shift+Ctrl+/. (Main 23, 2375-2383)

The AdwShortcutsDialog lists, in three sections: "Tests" with "Start the Quick Check" (Ctrl+Return)
and "Stop the Test" (Ctrl+.); "Views" with "Test" (Alt+1), "Sensors" (Alt+2), "Hardware" (Alt+3),
"History" (Alt+4) and "Copy Hardware Information" (Shift+Ctrl+C); "General" with "Preferences"
(Ctrl+,), "Keyboard Shortcuts" (Ctrl+?), "Close Window" (Ctrl+W) and "Quit" (Ctrl+Q). Every
shortcut it lists works. (Main 458-476, 2491)

### Narrow window

The prototype has one narrow layout, shown at 400 pixels of width. It is switched by hand in the
review controls; the width at which the application changes is not defined. What changes: (Main
2405-2409, 2453; gst.css as given)

- **Header bar and switcher**: the view switcher leaves the header bar, the header bar shows the
  name of the view, and a view switcher bar appears at the bottom.
- **Every view** (gst.css 36, 301): smaller margins and gaps.
- **Quick check card** of the chooser (gst.css 57-58): the icon, the text and the button stack in
  one column; the text is centred and the button takes the full width.
- **Card "The Last Test Did Not Finish"** (gst.css 62, 66-67): the icon goes above the body; the
  two-column list of names and values becomes one column, each value under its name.
- **Verdict card** of a finished run (gst.css 99): the round verdict badge goes above the text.
- **Run view** (gst.css 111): the two columns, the main one and the side one, become one column.
- **Cooling result** (gst.css 134): the three limit cards go from a row of three to one column.
- **Card headers** (gst.css 305-306): the title goes above the controls of the header (toggle
  groups, switches), which take the full width.
- **Sensor tables** of the Sensors view (gst.css 293-296; Main 104-112, 124-131, 1953): only three
  columns remain, the sensor, "Now" and the row's buttons. The columns "Minimum", "Average",
  "Maximum" and "Limit" are hidden. A third line appears under the name: "Min <value> · max <value>"
  and, when the sensor reports a limit, " · limit <value>"; a sensor with no value shows only the
  limit part. The rows of fan inputs that read 0 RPM, when they are shown, get the same line.
- **History table** (gst.css 297; Main 207-216, 2042-2054): only two columns remain, "Test or
  Sequence" and "Verdict". The columns "Date", "Duration" and "Errors" and their headers are hidden,
  so the headers sort only by the two that remain; the sort menu of the header bar still offers
  every column. Under the name, the line with the options of the test is replaced by "<date> ·
  <duration> · 1 error", "… · <n> errors" or "… · no errors".
- **Statistics table** "Sensors During the Run" of a run (gst.css 298; RunView 202-205; Main 1657,
  1661): the columns "Minimum" and "Average" are hidden; "Sensor" and "Maximum" remain, and a line
  "Min <minimum> · avg <average>" appears under the name of the sensor.
- **CPU map** (Main 1261-1265, 1501, 1905, 1962, 2018): the boxes of the cores may be narrower (at
  least 64 instead of 76 pixels), so more fit in a row. This holds for the maps of the run view, of
  the Sensors view and of the Hardware view on a machine with fewer than 24 cores. A machine with 24
  cores or more (D) has small boxes at every width (at least 22 pixels with two threads per core, 18
  with
  one). The map in the dialog that chooses CPUs uses the narrow size at every width.
- **Graphs** (Main 1612, 1984): drawn for a width of 340 instead of 1080 pixels; the graph of the
  Sensors view also takes 60 samples instead of 120.

### Light and dark style

Everything is built from the libadwaita tokens and exists in the light and in the dark style. The
prototype switches the style with the review control "Style" ("Light", "Dark"; default "Light"); the
application has no preference for it and follows the system. The drawn top bar is always dark. The
brief also asks for high contrast; the prototype has no control to show it. (Main 22, 25, 516,
545-547, 2513; brief 489)

### Temperature unit

Preferences, page "General", group "Units", has an AdwComboRow "Temperature" with "Celsius (°C)"
(default) and "Fahrenheit (°F)". The choice applies at once to every temperature the application
formats. (Main 421, 629, 643-648, 2203, 2474)

- Full values have one decimal, a space and the unit: "90.2 °C" becomes "194.4 °F".
- Compact values (the temperature in a core box of the CPU map, the ends of the temperature bar, the
  axis of a graph) are rounded and carry only the degree sign: "90°" becomes "194°". The upper end
  of the temperature bar keeps its word in front: "Limit 100°" or "Stop at 95°". (Main 1271, 1379,
  1393, 1519)
- A missing value is "—".
- In this area the unit changes the temperature line of the tray menu, the text of a temperature
  safety stop in the verdict and in its notification, and the description of machine B under the
  review control "Machine" ("limit 100 °C"). Texts that are stored with a run, such as the text of a
  safety stop and the texts of the cooling result, keep their temperatures as numbers and are
  formatted in the current unit when shown. (Main 660-666, 2127, 2163, 2299, 2499)
- The AdwSpinRow for the user's limit, in Preferences and on the setup page, follows the unit too:
  its title is "Stop At, °C" with the range 50 to 110 and the default 95, or "Stop At, °F" with the
  range 122 to 230 and the value converted, both in whole degrees. The value is kept in Celsius, to
  a tenth of a degree. (Main 425, 1896-1898, 2475-2476)

### State at the first launch of the prototype

The prototype opens on machine A in the state "2 · Idle, with a history", light style, wide window,
simulation speed 1×. The defaults of the preferences are: unit Celsius; the temperature stop on for
machines B and C, whose processor reports a limit, and off for A, D and E; stop when a laptop
switches to battery on; at an error, continue; closing the window keeps testing in the background;
the three notifications on; runs kept forever; serial numbers and host name not included in shared
results. The history is sorted by date, newest first. (Main 2065-2080)

### The states of the review controls

The review control "Show" puts the application into one of 19 states. Every state starts from the
same base: Test view, main page, no dialog open, window shown, Cautes running, tray available,
background running allowed, the seeded history of the machine, no toast, no notification, none of
the four start conditions set, no card "The Last Test Did Not Finish", the per-CPU value of the CPU
map back at its default (the clock), the graphs back at their default range, the error rows and the
event list back at their default state, and the temperature stop of every machine back at its
default. Sequences, the other preferences, the style, the width and the speed are kept. Changing the
machine applies the current state again on the new machine. A state with a live run then goes on
live. (Main 2058-2064, 2100-2145)

In the list, "All Cores, 1 hour" is the All Cores test with a duration of one hour; "heavy" means
machines D and E.

1. **"1 · First start, nothing has run"**: the chooser with an empty history and the first-start
   wording of the quick check card (title "Is Anything Broken in This Machine?"). Tray icon idle,
   status "No test running".
2. **"2 · Idle, with a history"**: the chooser, with the seeded history (five runs on machine A, two
   on the others). Tray icon idle.
3. **"3 · Configuring a test"**: the setup page of Core by Core with its default options, pushed on
   the main page.
4. **"3 · Editing a sequence"**: the sequence page of the user's sequence "Curve Tuning", which
   has three steps: Core by Core, All Cores for 15 minutes, and Processor Diagnostic for 15 minutes.
   On machine E the last step is unavailable, and the line with the total time of the page ends with
   "One step is skipped on this machine."
5. **"4 · Warnings before the start"**: the setup page of All Cores with warnings. Power Saver mode
   is on; on the laptops B and C the laptop also runs on battery; on A, D and E other programs also
   load the processor.
6. **"5 · Preparing (memory test)"**: a Memory run with default options (4 rounds) in the preparing
   phase, half way through taking its memory: 9 s in on A, 16 s on B, 6 s on C, 69 s on D, 1 s on E.
   State pill "Preparing". (Settled in M4b: the demo's run is half way through the preparation
   Cautes itself estimates for the machine's memory, 1 s on A, C and E, 2 s on B and 8 s on D; the
   times above were the prototype's model of the memory.)
7. **"6 · Running, no errors"**: on A, B and C a Core by Core run with 180 s per core, one round
   (three rounds on C), at 28 min 15 s on A (the tenth core), 22 min 2 s on B (the eighth core), 6
   min 40 s on C. On D All Cores, 1 hour, at 25 min; on E at 5 min. State pill "Running". Tray icon
   running.
8. **"7 · Running, errors found"**: All Cores, 1 hour, at 47 min 10 s, still running, with these
   errors: A, a wrong result on CPU 19 and a worker crash on CPU 5; B, a wrong result on CPU 13 and
   a worker hang on CPU 2; C, a wrong result on CPU 2; D, a wrong result on CPU 70 and one corrected
   machine check reported by the kernel; E, a wrong result on CPU 1. State pill "Failed · Still
   Testing". Tray icon error; status for A "All Cores: 47 min 10 s of 1 h, 2 errors".
9. **"8 · Stopping"**: All Cores, 1 hour, at 20 min 10 s, in the stopping phase, with the event
   "Stop requested by you". State pill "Stopping", a spinner and a disabled button "Stopping…" in
   place of "Stop". It ends as stopped about 8 seconds later.
10. **"9 · Passed"**: a finished run in the Test view, verdict Passed: on A, B and C one round of
    Core by Core (48 min, 42 min, 6 min); on D and E All Cores, 1 hour. Tray icon finished.
11. **"10 · Failed"**: All Cores, 1 hour, complete, verdict Failed, with the errors of state 7. Tray
    icon error.
12. **"11 · Stopped by the user"**: a Memory run of 4 rounds stopped after 12 min, with the event
    "Stop requested by you" at 11 min 57 s and "Ended: stopped" at 12 min, verdict Stopped. Tray
    icon stopped, status "Last run: stopped, Memory". Where 12 min is longer than the whole test
    lasts, the demo stops the run at half its estimate instead (settled in M4b: the "Questions" this
    pointed to were never written); by Cautes's own estimates that is on A and E, while B, C and D
    stop at 12 min. The stop is asked for 3 s before the end.
13. **"12 · Aborted by a safety stop"**: a finished run, verdict Aborted, with the event "Safety
    stop: <reason in lower case>". On A the preference for the temperature stop is set to on at 90
    for this state, and All Cores was aborted after 7 s: "Temperature Limit", "The processor reached
    90.1 °C, the limit set in Preferences." On B and C All Cores was aborted after 23 min: "Switched
    to Battery", "The laptop switched to battery 23 min into the run." On D and E a Memory run of 4
    rounds was aborted after 4 min 48 s (D) or 2 min 32 s (E): "Short of Memory", "The system ran
    short of memory during the memory test: it started swapping." Tray icon aborted. (Settled in
    M4b: where the memory test lasts less than that, as on E by Cautes's estimate, it is aborted at
    half its estimate, as in state 11.)
14. **"13 · Start after an interrupted run"**: the chooser with the card "The Last Test Did Not
    Finish" on top. On every machine an interrupted run started three hours ago is added on top of
    the history, and the card refers to it, the most recent run: Core by Core on A (17 min 40 s
    in), B (15 min 40 s in) and C (3 min 40 s in), All Cores on D and E (30 min 30 s in). On A the
    seeded history also keeps its older interrupted "Overnight" run, which the card does not name.
15. **"14 · A test unavailable here"**: always on machine E, whatever machine was selected. The
    setup page of Processor Diagnostic shows an AdwStatusPage "Not Available on This Machine" with
    "Needs a 64-bit x86 processor with AVX2. This one has SSE2 only." and no "Start" button.
16. **"15 · Window closed, with a tray"**: All Cores, 1 hour, at 20 min, running; the window is
    hidden; one notification "Cautes Keeps Testing" with "All Cores goes on in the background. The
    Cautes icon in the top bar shows the window or stops the test." and the buttons "Show" and "Stop
    Test". Tray icon running, first menu item "Show Cautes", status "All Cores: 20 min of 1 h, no
    errors".
17. **"15 · Window closed, no tray"**: the same run, the desktop has no tray, the window is still
    shown with the alert "A Test Is Running", the body "This desktop has no tray, so the test can’t
    go on without its window." and the two responses "Keep Window Open" and "Stop Test and Close".
    No tray icon.
18. **"Cooling test result"**: a finished Cooling run, verdict Passed, that ran until the
    temperatures settled: 26 min on A, 7 min on B, 4 min on C, 10 min on D. Machine E has no
    temperature sensor: there the state shows the setup page of Cooling as unavailable, with "Needs
    a processor temperature sensor, and this machine has none."
19. **"Cooling test, not settled in time"**: always on machine A, whatever machine was selected,
    because only there do the temperatures take longer than 10 minutes to settle. A finished
    Cooling run with a maximum time of 20 min, which ran the 20 min, verdict Passed. Its cooling
    result adds the note "Did not settle within 20 min. The limit above is the one the processor
    reached in that time; the values below are those at the end.", its row "Settling" reads "Did
    not settle within 20 min", and the other sensors are listed as "… at the end". Tray icon
    finished.

### The machines A to E

The review control "Machine" offers five machines; the choice re-applies the current state. Its
items and the one-line description shown under it are, verbatim: (Main 2498-2499, 707, 760, 795,
827, 862)

- "A · Enthusiast desktop (AMD)": "16 cores, 32 threads. No per-core temperature, no reported limit,
  no throttle counters. About 50 sensor values."
- "B · Laptop, two kinds of cores (Intel)": "6 performance + 8 efficiency cores. Temperature per
  core, limit 100 °C, throttling counted; no power reading, no fan. Laptop." (the limit follows the
  unit: "limit 212 °F")
- "C · Small older laptop (Intel)": "2 cores, 4 threads. Unlabelled sensors, two power limits.
  Laptop."
- "D · Workstation, 2 packages (layout case)": "2 packages, 64 cores, 128 threads, 16 slots with 8
  filled. A layout check, and a machine with a real power sensor."
- "E · Virtual machine (empty case)": "2 logical CPUs, no sensors, no clocks, no module
  information."

In this area the machines differ in four ways: only B and C are laptops (battery warning, battery
safety stop); only B and C report a limit of the processor (100 °C), so only there the temperature
stop is on by default; E has no temperature sensor, so its tray menu has no temperature line; only
D has a real power sensor ("Processors", in the group "Power meter"), so the derived power is not
offered there. (Main 768, 800, 833, 843)

### Review controls (prototype only, not part of Cautes)

The panel on the right (accessible label "Review controls") is headed "Prototype", "Review
Controls", "Switch machines and states, and simulate the system. Not part of Cautes." It stands for
the system around the application. What it simulates, in order: (Main 497-583, 2268-2311, 2501-2514)

- **"Machine"** and **"State"** ("Show", a combo row with a search field, with the description "Puts
  the application into a state of the brief, on this machine. A run then goes on live."): described
  above.
- **"Top Bar and Notifications"** ("The tray icon and its menu are drawn by the desktop"): the drawn
  top bar (accessible label "Top bar") with a pill at its start, the date and time in the form "Thu
  3 Dec 12:20" (two spaces before the time), the tray icon with its menu, and two fixed icons for
  the network and the volume; under it the notification bubbles, each with the application icon, the
  title, a dismiss button, the body and the buttons. (Main 516-538, 2496) A line under it explains
  the tray: "Click the Cautes icon for its menu. Its shape follows the state: idle, running, an
  error, and the verdict of the last run (passed, failed, stopped, aborted, interrupted)."; "No tray
  on this desktop: Cautes shows no icon here."; "The tray icon shows, but closing
  the window during a test asks first: background running is not allowed."; or "Cautes is not
  running."
- **"Window and Desktop"**: "Close the Window" (the close button of the window; disabled while the
  window is hidden or Cautes is not running); "Tray Available" ("Off: GNOME without an extension");
  "Background Running Allowed" ("Off: the user denied it"); "Style" (a toggle group with the
  accessible label "Style": "Light", "Dark"); "Narrow Window" ("400 px wide: the adaptive layout").
- **"Machine Data"**: "Derived Power Set Up", a shortcut for the derived power setup, which turns it
  on with the pair of sensors the machine suggests and off again, without a toast. It is available
  only on machine A, where its subtitle is "Off: power reads “Not measured”. On: CPU VRM Output
  Current (curr1) × CPU Core Voltage (in0)". On the other machines the row is disabled and its
  subtitle is "Not available. " followed by the reason: on D "This machine measures power: <name
  of the power sensor, with the user's renaming>." ("This machine measures power: Processors."); on
  the laptops "The only current and voltage sensors are the battery’s: their product is the whole
  laptop’s power while it discharges, never the processor’s."; on E "This machine has no current or
  voltage sensor." (Main 552, 1109-1111, 2351, 2486-2487)
- **"Simulation"** ("Simulated time can run faster. Sensors and workers report once a second."):
  "Speed" (a toggle group with the accessible label "Simulation speed") with "1×", "10×", "60×",
  "600×"; the default is "1×".
- **"Inject Into the Running Test"**: "Wrong Result", "Worker Crash", "Worker Hang", "Diagnostic
  Failure", "Memory Error", "Error Reported by the Kernel", "Throttling for 14 s". Each adds that
  error or event to the run, and only while the run of the shown machine is in the running phase
  (not while it prepares or stops). The first error sends the first-error notification, and ends the
  run if the preference or the sequence says so. A wrong result, a crash and a hang need a test with
  workers per CPU, a diagnostic failure needs the Processor Diagnostic test, a memory error needs a
  memory test, an error reported by the kernel needs a machine with hardware error counters (not E),
  and throttling needs a machine that counts it (B and C); the event of throttling reads "The
  processor throttled for 14 s". (Main 2268-2293)
- **"Safety Stops and Failures"**: "Reach the Temperature Limit", "Switch to Battery", "Run Short of
  Memory" end the run as aborted (as Failed if it had found an error), while it is preparing or
  running, not while it stops. "Reach the Temperature
  Limit" needs a limit in force and reports a temperature 0.1 °C above it. "Switch to Battery" works
  on the laptops B and C only, also turns "On Battery" on, and leaves the test running when the
  preference "Stop When a Laptop Switches to Battery" is off. "Run Short of Memory" works only while
  a memory test (Memory, or Processor and Memory) runs or takes its memory. "Freeze the Machine"
  (destructive style)
  works in every phase of a live run: it removes the run, records it as interrupted (as Failed if it
  had found an error) and shows the
  chooser with the card "The Last Test Did Not Finish", as after a restart; it also shows the
  window, starts Cautes if it was not running, closes an open alert and removes the notifications.
  (Main 2294-2311, 1756-1759)
- **"Before the Start"** ("Conditions the check before a test warns about."): "Power Saver Mode",
  "On Battery" ("Laptops B and C only"), "Other Programs Load the Processor", "Little Free Memory".
  Turning "On Battery" on while a run is live does what "Switch to Battery" does. Besides the
  warnings, "Power Saver Mode" makes the power mode of the Sensors and Hardware views read "Power
  Saver", and "On Battery" turns the battery row of B and C from "Charging, 84 % · on mains power"
  (B) or "Not charging, 80 % · on mains power" (C) to "Discharging, 71 %" (B) or "Discharging, 78
  %" (C). (Main 576-581, 899-903, 1761, 2507-2510)
- A line of text under "Simulation" explains for six seconds why a control did nothing, or what it
  did. Its texts are: "Start a test first: errors are injected into a running test."; "Memory errors
  need a running memory test."; "This machine has no hardware error counters."; "Diagnostic failures
  need the Processor Diagnostic test."; "The memory test has no per-CPU workers. Inject a memory
  error instead."; "No worker is running on a healthy CPU right now."; "Start a test first."; "Only
  machines B and C count throttling. On the others Cautes shows the clock against its peak, and
  names no cause."; "No temperature limit is set, so nothing stops the test: only the processor’s
  own protection applies."; "This machine has no temperature sensor."; "Only a laptop can switch to
  battery."; "Stop on battery is off in Preferences, so the test goes on."; "Memory pressure stops
  only a memory test."; "Start a test first: the freeze happens during a run."; "The machine froze
  and was restarted. Cautes found the log of the unfinished run." (Main 560, 2185, 2270-2310)

Outside the panel, the temperature safety stop also happens by itself: every second the package
temperature is compared with the limit in force, while the run prepares or runs, and the run is
aborted when it is reached. (Main 2161-2163)

#### Still differs from the decisions

- Rule 7: the key handler does not check whether a dialog is open, so every shortcut, Ctrl+Return
  and Ctrl+. included, also acts while an alert, the preferences or another dialog is open. (Main
  2374-2384)
- Rule 9: the narrow layout is switched only by the review control "Narrow Window" at 400 pixels;
  the prototype has no breakpoint, so the change below 600 sp is not shown. (Main 548, 2447, 2453)
- Rule 17: with "Stop the sequence", the first error ends a sequence of more than one step at once,
  as a run stopped at the first error ("The run stopped at the first error, after <duration>."),
  instead of letting the failing step run to its end; a single-step run is not affected by the
  setting. (Main 2286)
- Rule 34: the first-error notification of an error reported by the kernel names no count: its body
  is "Kernel: machine check, corrected. The test continues." (Main 1177, 2284)
- The first-error notification under "Stop the sequence" (settled in M7): the prototype ends the
  run at the error yet still says that the test continues and offers "Stop Test". In the
  application the failing step runs to its end (rule 17), so the notification says that the test
  continues and offers "Stop Test"; only "Stop at the first error" gives "The test stops." without
  "Stop Test". (Main 2284-2286)

#### Open in the prototype

- The designer reported that the sort menu of the History view always shows the descending icon,
  but the script picks view-sort-ascending while the order is ascending. Which of the two is meant
  is not settled. (Main 2049)
- The tray shape for Interrupted (a zigzag line) is unreachable: an interrupted run is never the run
  of the Test view ("Freeze the Machine" and the state "13 · Start after an interrupted run" show it
  only as the card "The Last Test Did Not Finish"). (Main 2135, 2308-2309, 2430)
- Rule 3 names a short form of durations ("12 min"), but the prototype now has only one format
  (fmtDurShort is fmtDur), so the banner, the tray status line and the dashed box show seconds below
  an hour ("All Cores is running, 47 min 10 s: 2 errors found") and change every second. Where the
  short form applies is not shown. (Main 639, 2408, 2432, 2456)

## The Test view and setting up tests

### Test view when no test runs

The Test view shows this content only while no run is on display: neither a live run nor a finished
one that has not been dismissed (Main 2460). The content sits in a column of limited width (an
AdwClamp of 920 px, wider than the 760 px one of the setup and sequence pages; gst.css 33-35) and
has, in order: the card for an interrupted run (only when there is one), the quick-check card, the
group "Tests" and the group "Sequences". (Main 32-69)

The five machines of the prototype matter in this area as follows. They are review data, not part of
the application.

| Machine | Cores, logical CPUs | Reported temperature limit | Cores ranked by the system | Laptop | Other |
| --- | --- | --- | --- | --- | --- |
| A | 16, 32 | none | yes | no | 34.2 GiB free of 64 |
| B | 14 (6 performance with 2 threads, 8 efficiency), 20 | 100 °C | yes | yes | 58.3 GiB free of 64 |
| C | 2, 4 | 100 °C | no | yes | 24.6 GiB free of 32 |
| D | 64 in 2 packages, 128 | none | no | no | 241 GiB free of 256 |
| E | 2, 2 (virtual machine) | none, no temperature sensor | no | no | SSE2 only, 2.9 GiB free of 4 |

#### Card for an interrupted run

It is shown when Cautes found, at its start, the log of a run that did not finish; it concerns only
the most recent run, so an older interrupted run in the history does not bring it back. It is the
prototype's state "13 · Start after an interrupted run", which makes a fresh interrupted run on the
machine shown: Core by Core on A, B and C, All Cores on D and E. It is a card whose accessible label
is its title. (Main 35-48, 1830-1834, 2133-2137)

1. A round badge with the shape for "Interrupted": a broken line.
2. The title "The Last Test Did Not Finish".
3. The text "The machine froze or restarted while “{title of the run}” was running. Cautes found its
   log when it started again. " followed by "For someone tuning a processor, that is a result too."
   or, when the run had already found an error, "It had already found an error, so the run is
   failed." Such a run counts as "Failed", not "Interrupted" (Main 1756-1760). The badge keeps the
   shape for "Interrupted" in both cases.
4. A list of pairs, label and value:
   - "Test": "{title}, started {date}".
   - "When the log ended": "{duration} into the run", for example "17 min 40 s into the run".
   - "Running": where the run was, for example "Core by Core (step 2 of 4), Core 7 (CPUs 7 and 23)
     in round 2, 2 min 40 s into its turn". The pattern is the test's title, then " (step {i} of
     {n})" when the run has more than one step, then for a core-by-core step ", Core {N} (CPUs {a}
     and {b})" (or ", Core {N} (CPU {a})" for a core with one thread), " in round {r}" when the step
     is set to more than one round, and ", {duration} into its turn"; for a memory round ", round
     {r}". A test without turns or rounds shows its title alone, for example "All Cores". The
     state 13 shows "Core by Core, Core 5 (CPUs 5 and 21), 2 min 40 s into its turn" on A. (Main
     1738-1743)
   - One pair "Last {name}" per last value: the package temperature, "Core {N} clock" or "Mean
     clock" in GHz, the first voltage sensor whose label contains "Core", and the first two sensors
     that were pinned when the run was interrupted, leaving out a derived power and the package
     sensor. The log keeps sensors and numbers, so the names are the user's names and the
     temperatures follow the unit preference at the time the card is shown. Example on A: "Last
     Tctl" "73.5 °C", "Last Core 5 clock" "4.68 GHz", "Last CPU Core Voltage" "1.333 V", "Last
     Water In" "37.4 °C", "Last CPU VRM Temperature" "48.6 °C"; on C a pinned fan reads "Last fan1"
     "3,374 RPM". A pair is left out when the machine lacks the value: E, with no temperature sensor
     and no readable clock, shows no such pair. (Main 1744-1755) In the application the record's
     checkpoint holds the package temperature, the clock and the core voltage, named as the
     record's snapshot names their sensors; the pinned sensors join it with pinning, in M6a, as a
     field that older records lack. A core is numbered as the kernel numbers it (`core_id`), so a
     laptop whose cores are numbered 0, 4, 8 … shows "Core 20" (settled in M4a).
5. Pill buttons: "Open Result" removes the card and opens the result page of that run (in the
   application from M6b, with the result page); "Retest Affected Cores…" when the run has affected
   cores, at least the core whose turn the freeze cut (M7.5, "Retest Affected Cores"); "Dismiss"
   (flat) removes the card. Starting any run removes the card too (Main 2255), and so does "Clear
   History" (Main 2337).

The durations in this card use the one duration format of the prototype, described under
"Estimates and duration formats", for example "17 min 40 s into the run" or "30 min 30 s into the
run" (Main 632-639). In a narrow window the badge moves above the text and every pair puts its value
under its label (gst.css 62, 66-67).

Dates use the pattern "Today HH:MM", "Yesterday HH:MM", otherwise "Ddd D Mon HH:MM", for example
"Wed 25 Nov 13:51" (Main 668-674).

#### Quick-check card

It is the one-click start for a user who only wants to know whether the machine is sound. It is a
card with the accessible label "Quick check". (Main 49-57, 1826-1829)

1. A rounded tile in the accent colour with the icon "cautes-quick" (a lightning bolt).
2. A title: "Is Anything Broken in This Machine?" at the first start (nothing has run yet: state "1
   · First start, nothing has run"), otherwise "Check This Machine". The first-start wording ends
   when any run starts.
3. A dimmed text. At the first start it begins with "Cautes loads the processor and the memory and
   checks every result: a wrong answer, a crash or a hang is an error. ". It always continues with
   "The quick check runs every core for 10 minutes, then one round of the memory test. About
   {estimate}, then a plain answer." The estimate is the one of the sequence Quick Check: "12 min
   11 s" on A, "12 min 16 s" on B, "12 min 19 s" on C, "16 min 31 s" on D, "10 min 19 s" on E.
4. A caption, only when this machine's history holds a run of the Quick Check: "Last quick check:
   {verdict word in lower case}, {date}", for example "Last quick check: passed, Wed 18 Nov 22:51".
   The verdict words are "Passed", "Failed", "Stopped", "Aborted" and "Interrupted". In its place,
   when a step of the Quick Check cannot run here: "The quick check skips {tests}. {reason}", the
   titles joined by " and " and the reason of the first ("The quick check skips Memory. The Cautes
   memory engine is not installed."); when no step can, "Not available on this machine. {reason}",
   the text has no length and the button is insensitive; while the machine is read, the caption of
   "Loading" (settled after M6a).
5. A pill button in the suggested style, "Start Quick Check". It is disabled while a test runs.

In a narrow window the card stacks its parts vertically, centres the text and stretches the button
(gst.css 57-58).

Activating the button starts the sequence Quick Check as described under "Warnings before a
start": at once when no warning applies, otherwise after the start dialog with the heading "Start
the Quick Check?" (Main 2241-2249).

The Keyboard Shortcuts dialog lists "Start the Quick Check" with Ctrl+Return, and Ctrl+Return does
the same as the button, also while a test runs: the dialog then lists "A test is already running"
and cannot start anything. The shortcut also acts while another dialog is open. (Main 460, 2382,
2491)

#### No test engine

Settled after M6a from the prototype. When the machine has no test engine at all (no build of
Mlucas, no OpenDCDiag and no memory engine where Cautes looks for them), the quick-check card and
the groups "Tests" and "Sequences" are replaced by a compact AdwStatusPage: icon
`application-x-addon`, title "No Test Engines Installed", description "Cautes runs its tests with
separate engine programs, and none of them was found in {directory}. The Cautes Flatpak from Flathub
includes them all. Sensors and Hardware work without them." Under it a pill button in the suggested
style, "Check Again", looks for the engines again (the machine's snapshot is kept), with a pill
"Save Support Report…" beside it (the dialog of "Support report"; the two wrap in a narrow window),
and a group "Test Engines" lists one row per engine with the icon `action-unavailable`, the engine's
name as title and "Not installed · runs {tests}" as subtitle: "Mlucas" (All Cores, Core by Core,
Cooling, Processor and Memory), "OpenDCDiag" (Processor Diagnostic; only on x86-64, the one
architecture it is built for) and "Cautes memory engine" (Memory, Processor and Memory). The card
for an interrupted run stays above it.

The prototype's "Install them from the same place you installed Cautes" was a placeholder: the
Flatpak carries every engine, so only a build installed without them shows this page, and the
directory tells its builder where they belong. "Check Again" has no spinner: looking for the engines
examines a few files and takes no visible time. When only some engines are missing, the tests stay,
each unavailable one with its reason (below).

#### Group "Tests"

An AdwPreferencesGroup with the title "Tests" and the description "Each test checks its own results:
a wrong answer, a crash or a hang is an error, named by the core it ran on." It holds one
activatable AdwActionRow per test, in the fixed order below, each with an icon as prefix and the
arrow of a row that opens a page. Activating a row pushes the setup page of that test with its
default options, also when the test is unavailable. (Main 58-62, 1812-1816, 2191)

The subtitle of a row is the test's summary. When this machine's history holds a run of this test
alone (not inside a sequence), the subtitle continues with " Last run: {verdict word in lower case},
{date}." in which "Today" and "Yesterday" are written in lower case; for example "… where many
undervolts fail. Last run: failed, Mon 30 Nov 19:51." When the test is unavailable, the subtitle is
instead "Not available on this machine. {reason}" and the icon becomes "action-unavailable".

#### The six tests

(Main 907-930)

| Title | Icon | Summary (subtitle of the row) | Engine |
| --- | --- | --- | --- |
| "All Cores" | "cautes-cpu" (chip) | "Every logical CPU at once: the most load and heat. A result per logical CPU." | Mlucas |
| "Core by Core" | "cautes-cores" | "One core at a time, at its highest clock and voltage, where many undervolts fail." | Mlucas |
| "Processor Diagnostic" | "cautes-diag" (list) | "Many small tests of instruction groups: less heat, the most detailed error reports." | OpenDCDiag |
| "Memory" | "cautes-memory" | "Writes patterns over most of the free memory and reads them back, in rounds." | Cautes's memory engine |
| "Cooling" | "cautes-cool" (fan) | "Full load until the temperatures settle. Tells which limit holds the processor back." | Mlucas |
| "Processor and Memory" | "cautes-combined" (chip and memory) | "Large computations next to the memory test, for a machine that fails only when everything is hot." | Mlucas and Cautes's memory engine |

The longer description, shown on the setup page:

- All Cores: "One verifying worker runs on every logical CPU at the same time. Each computes
  something whose answer is known; a wrong answer, a crash or a hang is an error, named by the CPU
  it ran on."
- Core by Core: "Loads one physical core at a time and steps through the cores. A core that works
  alone runs at its highest clock and voltage, which is where many undervolted processors fail."
- Processor Diagnostic: "A battery of many small tests, each for a group of instructions. Less heat
  than the other tests, and the most detailed error reports: the failing test, the expected and the
  actual value."
- Memory: "Eight pattern tests over most of the free memory, in rounds. An error reports the address
  and the bits that differed. The test cannot tell which module holds that address."
- Cooling: "The hottest load on every logical CPU until the slowest temperature stops rising. Under
  full load a processor reaches one of three limits within seconds, so the result names the limit
  and what the processor sustained there, not a maximum temperature. It also checks its
  computations."
- Processor and Memory: "The processor test with large computations, next to the memory test. For a
  machine that fails only when everything is hot."

The engine line on the setup page is "Run by {engine}." with these names (Main 921-923):

- All Cores, Core by Core, Cooling: "Run by Mlucas 21.0.2 (development snapshot e89657d, with
  Cautes’s patches)."
- Processor Diagnostic: "Run by OpenDCDiag (snapshot 2fb0a49)."
- Memory: "Run by Cautes memory engine 1.0.0."
- Processor and Memory: "Run by Mlucas 21.0.2 (development snapshot e89657d, with Cautes’s patches)
  and Cautes memory engine 1.0.0."

A test is unavailable in two cases (Main 926-930); in the prototype both apply to machine E only:

- Processor Diagnostic, when the processor has no AVX2: "Needs a 64-bit x86 processor with AVX2.
  This one has SSE2 only."
- Cooling, when the machine has no processor temperature sensor: "Needs a processor temperature
  sensor, and this machine has none."

The application has more cases than the prototype (`engine::plan::Unavailable`, M3):

- A test whose engine is not installed: "The {engine} engine is not installed.", with "Mlucas",
  "OpenDCDiag" or "Cautes memory" as the engine.
- Processor Diagnostic on an x86-64 processor that has AVX2 but lacks FMA or BMI2: "Needs a 64-bit
  x86 processor with AVX2. This one lacks {flags}.", the flags in capitals joined by ", "; on any
  other processor: "Needs a 64-bit x86 processor with AVX2. This one is not an x86 processor."
- A test of Mlucas set to an instruction set the processor lacks (from a sequence made on another
  machine): "This processor has no {set}."
- When the machine cannot be read: "The processor could not be identified.", "The logical CPUs
  could not be read.", "The free memory could not be read."; when none of the chosen logical CPUs
  may be used by the application (its affinity, set by `taskset` or a cgroup): "None of the chosen
  logical CPUs is available to Cautes."; when less than 64 MiB is free beyond the headroom: "Too
  little memory is free to test."
- When no build of Mlucas runs on the processor (none of the instruction sets of the builds
  installed): "No build of Mlucas runs on this processor." (settled in M4a, the wording of
  `engine::plan::Unavailable::NoMlucasBuild`).

#### Group "Sequences"

An AdwPreferencesGroup with the title "Sequences" and the description "Tests that run one after
another, each with its own options." Its header carries a flat icon button "list-add" with the
tooltip "New Sequence". (Main 63-67, 1817-1825)

Each sequence is an activatable AdwActionRow with the arrow of a row that opens a page; activating
it pushes the sequence page.

- Title: the sequence's name.
- Subtitle: "Built in · " for a built-in sequence, then the titles of the steps' tests joined by ",
  ", then ", repeated {n} times" when the repetition is above 1, then " · about {estimate}", or " ·
  until stopped" when the last step has no end. The titles include steps that are unavailable on
  this machine; the estimate leaves them out. Examples on A: "Built in · All Cores, Memory · about
  12 min 11 s"; "Built in · All Cores, Core by Core, Memory, Processor and Memory · about 3 h 44
  min"; "Built in · Core by Core, All Cores, Processor and Memory · about 2 h 48 min"; "Core by
  Core, All Cores, Processor Diagnostic, repeated 2 times · about 2 h 04 min". On E
  the last one reads "… repeated 2 times · about 38 min". When no step is available on this
  machine, the subtitle ends in " · not available on this machine" instead of an estimate (settled
  in M4a).
- Icon: "cautes-quick" for the Quick Check, "view-list-ordered" for every other sequence.
- Suffix: a flat menu button, icon "view-more", tooltip "Sequence Menu". Its menu has two sections.
  First: "Start", disabled while a test runs; it starts the sequence through the start dialog
  described under "Warnings before a start". Second: "View" for a
  built-in sequence or "Edit" for the user's own, which opens the sequence page; "Duplicate";
  "Delete", disabled for a built-in sequence.

"New Sequence" creates a sequence named "New Sequence" with one step (All Cores for 15 minutes),
repetition 1 and "Go on to the next step", and opens its page (Main 2227). "Duplicate" copies the
sequence as the user's own under the name "{name} (Copy)", opens the copy's page and shows the toast
"Duplicated as “{name} (Copy)”" (Main 2228). "Delete" opens the confirmation described under the
sequence page.

The prototype starts with three sequences (Main 942-949). The application ships its two built-in
ones and, from M7.5, "Undervolt Check"; "Curve Tuning" is sample data of the prototype.

| Name | Kind | Steps | Repetition | At a failed step |
| --- | --- | --- | --- | --- |
| "Quick Check" | built in | All Cores for 10 minutes; Memory for 1 round | 1 | go on |
| "Overnight" | built in | All Cores for 1 hour; Core by Core for 2 rounds with 3 minutes on each core; Memory for 4 rounds; Processor and Memory for 1 hour | 1 | go on |
| "Undervolt Check" | built in | Core by Core for 1 round with 3 minutes on each core, one thread per core and the load pattern "Load and Idle"; All Cores for 1 hour; Processor and Memory for 1 hour | 1 | go on |
| "Curve Tuning" | the user's own | Core by Core for 1 round with 2 minutes on each core, order "Preferred cores first"; All Cores for 15 minutes with the computation size "Small"; Processor Diagnostic for 15 minutes (unavailable on E) | 2 | stop the sequence |

Options a step does not set take the test's defaults.

### Setup page of a test

The page is an AdwNavigationPage pushed over the main page; its title is the test's title. It sets
the options of one run and starts it. The same page, in a second mode, edits the options of one step
of a sequence. Its content is a clamped column. (Main 228-302, 1837-1898)

Header bar: at the end, one button "Start" in the suggested style. It is disabled while a test runs.
The button is absent when the test is unavailable, and in step mode.

- "Start" starts a run of this test with the options shown, at once and without the start dialog
  (the page shows its warnings itself), returns to the root of the Test view and shows the run.
  Should a test already run, nothing starts and the toast "A test is already running" appears.
  (Main 2204-2208, 2250-2256)
- In step mode every change is stored in the step at once, like the other edits of the sequence
  page; the back button returns to the sequence page and keeps the changes (Main 2195-2200).

When the test is unavailable, the page shows only an AdwStatusPage: icon "action-unavailable", title
"Not Available on This Machine", and as description the reason given above.

Otherwise the page shows, in order:

1. An introduction: a rounded tile with the test's icon, the test's longer description in dimmed
   body text, and under it the engine line as a caption.
2. The group "Before You Start", when there are warnings and the page is not in step mode.
3. The group "Duration". The cooling test has its own form of it.
4. The group "Processor", for All Cores, Core by Core, Processor Diagnostic, and Processor and
   Memory.
5. The group "Core by Core", for Core by Core.
6. The group "Memory", for Memory, and Processor and Memory.
7. The group "Safety and Errors", except in step mode.

Every change takes effect at once and updates the estimate.

#### Warnings before a start

The group is an AdwPreferencesGroup with the title "Before You Start" and the description "These may
spoil the result. The test still starts if you want it to.", or "Stop the running test first." while
a test runs. It holds one AdwActionRow, not activatable, per condition that applies, in this order
(Main 240-244, 1798-1807, 1892-1893):

| Condition | Icon | Title | Subtitle |
| --- | --- | --- | --- |
| The power profile is Power Saver | "power-profile-power-saver" | "Power Saver mode is on" | "Clocks are held down, so the load is lighter than usual. Switch to Balanced or Performance in the system menu." |
| The machine is a laptop and runs on battery | "battery-level-70" | "The laptop runs on battery" | "Laptops limit power on battery, so the result is not a fair one. Plug it in to test at full power." |
| Other programs load the processor: over the last 10 s of samples they used more than a quarter of all logical CPUs | "utilities-terminal" | "Something else is using the processor" | "38 % of the processor is busy with other programs (cc1plus, tracker-miner-fs-3). The test and they will slow each other down." The share and the two program names are fixed sample values; the application names no programs, since its load samples carry none (settled in M4a): "38 % of the processor is busy with other programs. The test and they will slow each other down." |
| Little memory is free (the memory test's default size would be below a quarter of all memory), and the test is Memory or Processor and Memory, or a sequence (the Quick Check too) has a step of one of them that is available on this machine | "dialog-warning" | "Little memory is free" | "Only {free} of {total} is free, so the memory test can cover only a small part of the memory." Example on A: "Only 3.1 GiB of 64.0 GiB is free, …". The prototype always shows 3.1 GiB, or the machine's free memory when that is less ("Only 2.9 GiB of 4.0 GiB is free, …" on E). |
| A test is already running | "media-playback-start" | "A test is already running" | "Only one test or sequence runs at a time. Stop it first." |

While a test runs, the load and the free memory are the test's own: "Something else is using the
processor" and "Little memory is free" do not apply then, and the load the test left in the last
10 s of samples is forgotten when it ends.

The review controls simulate the first four with the switches "Power Saver Mode", "On Battery"
(subtitle "Laptops B and C only"), "Other Programs Load the Processor" and "Little Free Memory" in
their group "Before the Start"; the state "4 · Warnings before the start" opens the setup page of
All Cores with Power Saver on, plus battery on a laptop or other load on a desktop. These controls
are not part of the application. (Main 576-581, 2117)

The same conditions apply to every other start: the quick-check card and Ctrl+Return, "Start" on a
sequence page and in a sequence's menu, the tray and "Run Again" on a result. With no condition the
run starts at once. With at least one, an AdwAlertDialog asks first: heading "Start the Quick
Check?" for the Quick Check, otherwise "Start “{name of the sequence or title of the test}”?"; body
"Something may spoil the result:", then a bulleted list with the title of each warning; responses
"Cancel" and "Start Anyway" (suggested, the default response); closing the dialog counts as
"Cancel". While a test runs the list includes "A test is already running", the body is "Stop the
running test first.", "Start Anyway" is disabled and "Cancel" is the default. (Main 361-364,
2241-2249, 2334)

#### Group "Duration"

For every test but Cooling the group has the title "Duration" and no description. (Main 245-251,
1845-1856)

- An AdwComboRow "Run". Choices, in order: "For 15 minutes", "For 1 hour", "For 8 hours", "For a
  custom time", "For a number of rounds" (only for Core by Core and for Memory), "Until stopped".
  Its subtitle is the estimate: "Takes about {duration}.", or "Stop it when you want; the result
  says how long it ran." for "Until stopped".
- In step mode, for every step but the last one of the sequence, "Until stopped" is left out of the
  choices and the subtitle continues with " Only the last step can run until stopped.", for example
  "Takes about 32 min. Only the last step can run until stopped." When an edit of the sequence
  leaves a step that runs until stopped anywhere but last, the step changes to rounds (Core by Core
  and Memory, keeping its number of rounds or else the default) or to a fixed time (the other
  tests, keeping its time or else 1 hour) (Main 2217-2225).
- An AdwSpinRow "Rounds", shown only for "For a number of rounds": from 1 to 100 in steps of 1.
- An AdwSpinRow "Minutes", shown only for "For a custom time": from 1 to 2880 in steps of 5.
  Choosing "For a custom time" sets 120 minutes when the time stored so far is one of the three
  fixed times (also the case for a test that opens in rounds); otherwise it keeps the stored time.

Defaults (Main 931-940):

| Test | "Run" | Estimate on A, B, C, D, E |
| --- | --- | --- |
| All Cores | "For 1 hour" | "Takes about 1 h." on all |
| Core by Core | "For a number of rounds", 1 round | "48 min", "42 min", "6 min", "3 h 12 min", "6 min" |
| Processor Diagnostic | "For 15 minutes" | "Takes about 15 min." (unavailable on E) |
| Memory | "For a number of rounds", 4 rounds | "7 min 48 s", "7 min 31 s", "8 min 37 s", "19 min 10 s", "1 min 07 s" |
| Processor and Memory | "For 1 hour" | "Takes about 1 h." on all |

For Cooling the group has the title "Duration" and the description "The test ends by itself when the
temperatures have settled." (Main 252-257, 1877-1880)

- An AdwSpinRow "Maximum Time" with the subtitle "Minutes": from 10 to 180 in steps of 5, default
  45.
- An AdwComboRow "Settled When" with the subtitle "This temperature stops rising". The first choice,
  the default, is "Automatic: the slowest sensor". Then comes one choice per temperature sensor that
  reports a value, as "{name of the sensor} · {title of its device}", the name being the user's own
  name for the sensor, else the driver's label, else the input name. Settled in M4a: the title of
  the device follows its driver: "Processor" for the processor's drivers, "Motherboard" for the
  board's (`nct…`, `it87`, `asus…`), "Memory modules" (`spd5118`, `jc42`, `ee1004`), "NVMe
  drive" (`nvme`), "Graphics card", "ACPI thermal zone" (`acpitz`), "Wi-Fi", "Laptop"
  (`thinkpad`, `dell_smm`), "Battery", "Network chip" (`r8169`), and the driver's own name for
  any other: the titles of the Sensors view, from M6a, which also brings the user's own names.
  Examples on A: "Tctl · Processor", "Water In · Motherboard", "temp1 · Memory modules". A offers
  22 sensors, B 21, C 10, D 4.

#### Estimates and duration formats

The prototype writes every duration, estimates included, in one format: "{s} s" below one minute;
"{m} min", or "{m} min {ss} s" with two-digit seconds, below one hour; from one hour, rounded to the
nearest minute, "{h} h" or "{h} h {mm} min" with two-digit minutes. Examples: "7 min 48 s", "1 min
07 s", "2 h 04 min", "3 h 12 min" (Main 632-639). The rules for the estimate of one test (Main
967-993, 1006):

- A fixed time: that time. "Until stopped": no estimate.
- Core by Core in rounds: the time on each core, times the number of cores not skipped, times the
  rounds.
- Memory in rounds: a preparation time plus the rounds times the time of one round, both in
  proportion to the amount of memory. The prototype uses invented rates per machine; the application
  needs its own.
- Cooling: the time the temperatures are expected to need, at most the maximum time. The prototype
  uses a fixed value per machine (26, 7, 4 and 10 minutes on A to D). The setup page of Cooling
  shows no estimate; the value appears only for a cooling step of a sequence, as in "Until the
  temperatures settle, at most 45 min · about 26 min" on A.

#### Group "Processor"

Title "Processor", description "The defaults suit most machines." (Main 258-268, 1857-1862)

- An AdwComboRow "Computation Size" with the subtitle "Small sizes stay in the cache and make the
  most heat", for every test of the group but Processor Diagnostic. Choices: "All sizes, in turn"
  (the default; for Processor and Memory the default is "Large: also exercises memory"), "Small: in
  the cache, most heat", "Medium", "Large: also exercises memory".
- An AdwComboRow "Instruction Set". The first choice, the default, is "Automatic ({set})", where the
  set is "AVX2" when the processor has it and "SSE2" otherwise. After it comes each of "SSE2",
  "AVX2" and "AVX-512" that the processor has. The subtitle names what is missing of AVX2 and
  AVX-512, joined by " and ", as "{sets}: not on this processor"; when nothing is missing it is
  "Limited to what this processor has". On A to D the choices are "Automatic (AVX2)", "SSE2", "AVX2"
  and the subtitle is "AVX-512: not on this processor". On E they are "Automatic (SSE2)", "SSE2" and
  the subtitle is "AVX2 and AVX-512: not on this processor".
- An AdwActionRow "Logical CPUs" with a button "Choose…" as suffix, which opens the picker dialog;
  not for Core by Core, which chooses through "Cores to Skip" and "Load Both Threads of a Core".
  Its subtitle is "All {n}" by default ("All 32" on A, "All 20" on B, "All 4" on C, "All 128" on D,
  "All 2" on E), or "{k} of {n}" after a choice.

#### Group "Core by Core"

Title "Core by Core", no description. (Main 269-278, 1863-1868)

- An AdwSpinRow "Time on Each Core" with the subtitle "Minutes": from 0.5 to 30 in steps of 0.5, one
  decimal, default 3.0.
- An AdwComboRow "Order". Choices: "In sequence" (default), "Alternating, distant cores", "Random",
  and "Preferred cores first" only where the system ranks the cores (A and B). Where it does, the
  subtitle is "The system ranks the cores: " followed by the description of the ranking with a
  lower-case first letter: on A "The system ranks the cores: from 236 (cores 0 and 3) down to 166",
  on B "The system ranks the cores: performance cores first (70 to 66), efficiency cores 41".
  Elsewhere (C, D, E) it is "The system does not rank these cores."
- An AdwSwitchRow "Load Both Threads of a Core" with the subtitle "Off: one thread per core, so the
  core reaches its highest clock"; default off. It is shown only when at least one core has more
  than one thread (all machines but E).
- An AdwComboRow "Load Pattern" (M7.5). Choices: "Steady" (default), "Load and Idle" and "Rapid Load
  and Idle". The subtitle says what the selected pattern does: "The load runs without a break";
  "Pauses the load for 1 s after every 10 s, so the core keeps leaving and reaching its boost";
  "Alternates 0.5 s of load and 0.5 s idle, so the clock and the voltage change twice a second".
  The patterns follow CoreCycler's method, by its argument: the moves between idle and load are
  where some undervolted cores fail. Cautes did not measure how many more failures they find than
  "Steady". "Time on Each Core" counts the pauses too, so a core is under load for less of it
  ([architecture.md, "Load pattern"](../architecture.md#load-pattern)).
- An AdwActionRow "Cores to Skip" with a button "Choose…" as suffix, which opens the picker dialog.
  Its subtitle is "None", or the numbers of the skipped cores in ascending order: "Core {N}" for
  one, otherwise "Cores " followed by the numbers joined by ", " with " and " before the last, for
  example "Core 3", "Cores 3 and 5", "Cores 1, 3 and 5" (Main 1669-1672). Settled in M4a: on a
  machine with more than one package, whose cores are numbered in each (D), the subtitle goes by
  package, "Package {n}: core {N}" or "Package {n}: cores {list}", joined by " · ", for example
  "Package 0: cores 3 and 5 · Package 1: core 3".

The order of the cores (Main 950-956). Skipped cores are left out first; every round then goes
through the same list.

- "In sequence": the order of the processor's structure, by package, group and core. On A: 0, 1, 2,
  … 15.
- "Alternating, distant cores": the list is cut into two halves, the first one being the larger for
  an odd count, and the test takes from them in turn. On A: 0, 8, 1, 9, 2, 10, … 7, 15. On B: 0, 25,
  4, 26, 8, 27, 12, 28, 16, 29, 20, 30, 24, 31.
- "Random": a shuffled order.
- "Preferred cores first": by falling rank, cores of equal rank in sequence. On A: 0, 3, 15, 1, 14,
  5, 2, 7, 4, 9, 6, 11, 8, 13, 12, 10.

With a fixed time instead of rounds, the test goes through the list as often as the time allows and
ends when the time is up, also in the middle of a core's turn. With "Until stopped" it goes through
the list again and again until the user stops it (Main 969-978).

#### Group "Memory"

Title "Memory", no description. (Main 279-289, 1869-1876)

- An AdwSpinRow "Memory to Test, GiB" with the subtitle "Default: most of what is free. {free} free
  of {total}.", for example "Default: most of what is free. 34.2 GiB free of 64.0 GiB." It goes from
  1 to the free memory rounded down to a whole GiB (34, 58, 24, 241 and 2 on A to E) in steps of
  0.5, with one decimal. The default for Memory is a sample amount per machine, never above that
  maximum: 30, 52, 21, 230 and 2 GiB on A to E. For Processor and Memory it is 0.6 times the sample
  amount, rounded to a whole number and again never above the maximum: 18, 31, 13, 138 and 2.
  Amounts are written with one decimal below 100 GiB and with none from 100 (Main 931-940).
- Only for Memory: an AdwSpinRow "Threads", from 1 to the number of logical CPUs, default one thread
  per physical core (16, 14, 2, 64 and 2 on A to E).
- Only for Memory: an AdwExpanderRow "Pattern Tests", collapsed when the page opens from the Test
  view; opened from a step of a sequence it keeps the state it had last (Main 2191, 2193). Its
  subtitle is "All eight, in the standard order" while all eight are on and in the standard order,
  otherwise "{n} of 8, in your order". It holds one AdwActionRow per pattern test in the current
  order. The standard order is "Own address", "Mirror copy", "Random data", "Jumps", "Block
  sequential", "Moving inversions", "Walking bits", "Hold". Each row has:
  - as prefix a GtkCheckButton, on by default, with the tooltip "Run “{name}”"; the last one that is
    on cannot be turned off;
  - the name as title and "Runs {position}" as subtitle, written "Runs 1st", "Runs 2nd", "Runs 3rd",
    "Runs 4th" and so on; the row of "Hold" adds ". Writes a pattern, waits several seconds and
    reads it back";
  - as suffix two flat icon buttons, "go-up" with the tooltip "Move Up", disabled in the first row,
    and "go-down" with the tooltip "Move Down", disabled in the last. A button swaps the row with
    its neighbour; the check mark stays with its pattern test (Main 2201).

#### Group "Safety and Errors"

Title "Safety and Errors", description "The same settings as in Preferences." The rows read and
write the application's preferences, not options of this run. The group is left out in step mode.
(Main 290-297, 1881-1891, 1896-1898)

- An AdwSwitchRow for the temperature stop, with the same subtitles as in Preferences (Main 1423).
  The rule is:
  - The processor reports a limit (B and C): title "Stop at the Processor’s Limit", subtitle "This
    processor reports a limit of {temperature}.", for example "This processor reports a limit of
    100.0 °C." On by default.
  - It reports none, but the machine has a processor temperature sensor (A and D): title "Stop Above
    a Temperature", subtitle "This processor reports no limit. Without a value, only its own
    protection applies." Off by default.
  - The machine has no temperature sensor (E): title "Stop Above a Temperature", subtitle "This
    machine has no temperature sensor.", and the row is disabled.
- An AdwSpinRow "Stop At, °C", or "Stop At, °F" when the unit preference is Fahrenheit, shown only
  in the second case while the switch is on. Its range is 50 to 110 °C, converted to the unit and
  rounded to whole degrees (122 to 230 °F); the value is shown in whole degrees of the unit and
  stored in Celsius to one decimal. It shows 95 °C (203 °F) until the user sets a value.
- An AdwSwitchRow "Stop When Switched to Battery", shown only on a laptop (B and C); on by default.
- An AdwComboRow "When an Error Is Found" with the choices "Continue, to find every failing core"
  (default) and "Stop at the first error".

### Dialog for choosing logical CPUs or cores

One AdwDialog serves both "Choose…" buttons. It has a header bar with its title and a content width
of about 680 px. Every click takes effect at once; there is no cancel. Leaving the setup page closes
it. (Main 387-398, 1900-1910, 2209-2214; CpuMap 25-58)

Content, in order:

1. A status text that is announced when it changes.
2. The CPU map in its clickable form, described below.
3. Two buttons at the end: one to reset, and "Done" in the suggested style, which closes the dialog.

The two modes:

|  | From "Logical CPUs" | From "Cores to Skip" |
| --- | --- | --- |
| Title | "Logical CPUs" | "Cores to Skip" |
| Status text | "Choose which logical CPUs take part. {n} of {N} selected." | "Click a core to skip it, or to test it again. {n} skipped.", or "… None skipped." |
| A click on a cell | switches that logical CPU on or off | switches the whole core of that cell, with all its threads, between tested and skipped |
| States and their shapes | "Selected": a check mark. "Not selected": a dashed outline, no shape. | "Tested": a check mark. "Skipped": a dash on a hatched cell. |
| Limit | The last selected CPU cannot be switched off. | The last core that is not skipped cannot be skipped. |
| Reset button | "Select All" | "Skip None" |

In the mode "Logical CPUs", selecting every CPU again brings the subtitle of the row back to "All
{n}"; only "Selected" counts as pressed. In the mode "Cores to Skip", all cells of a skipped core
show "Skipped" and the others "Tested"; no cell counts as pressed, since the prototype marks only
"Selected" as pressed. Closing the dialog in any other way does the same as "Done". (Main
2212-2213, 1903-1909, 1276)

The map has one cell per logical CPU. Cells are grouped in a box per core, the boxes in a group per
set of cores that share a cache, and the groups per package. A package heading (for example "Package
0" with "4 core complexes") appears only when the machine has more than one package (D). A group has
a title and a caption, for example "Core complex 1" and "L3 32 MiB shared · L2 512 KiB per core".
The box of a core shows "Core {N}" and, on a processor with two kinds of cores (B), a badge "P" or
"E"; its tooltip is "Core {N}", then ", performance core" or ", efficiency core"; the dialog shows
no
preference rank, neither drawn nor in the tooltip (Main 1270-1271). A cell is a toggle button that
shows the shape of its state and
the number of the logical CPU; it counts as pressed in the state "Selected". Its tooltip and
accessible label are "CPU {n} · Core {N}", then ", first thread" or ", second thread" when the core
has two, then " · {state}", for example "CPU 19 · Core 3, second thread · Selected". Under the map a
legend, labelled "Legend", shows the two states of the mode with their shapes and words. On a
machine with 24 cores or more (D) the cells shrink to the shape alone and the core headings are
dropped; number and core stay in the tooltip (Main 1261-1264).

Settled in M4a: what may be chosen follows the affinity of Cautes's process (`taskset`, a cpuset),
since a test runs only there. A logical CPU outside it, or in "Cores to Skip" a core with none of
its CPUs inside it, is shown but cannot be clicked. Its cell is hatched with the glyph
"excluded", and its state word is "Outside the CPUs Cautes may use", as in "CPU 0 · Core 0, first
thread · Outside the CPUs Cautes may use". The counts of the status text and of the subtitle ("All
{n}", "{k} of {n}"), the reset buttons and the limits count only the CPUs and cores that can be
chosen. A saved choice that would leave nothing to test here (a list of CPUs all outside the
affinity, every core that could be tested skipped) opens as "All" or "None skipped". On D, whose
cores are numbered 0 to 31 in each package, the same "Core {N}" appears once under each package
heading.

### Sequence page

The page is an AdwNavigationPage pushed over the main page; its title is the sequence's name. It
shows a built-in sequence read-only and edits one of the user's own. Edits apply at once. Its
content is a clamped column. (Main 304-350, 1911-1937)

Header bar: at the end a button "Start" in the suggested style. It is disabled while a test runs and
when no step of the sequence is available on this machine. It starts the sequence through the start
dialog described under "Warnings before a start".

Content, in order:

1. Only for a built-in sequence: a card with the icon "changes-prevent", the heading "Built-in
   Sequence", the caption "It can’t be changed. Duplicate it to make one of your own." and a button
   "Duplicate" (see above).
2. Only for the user's own: a group with one AdwEntryRow "Name". The page title and the row in the
   Test view follow it. When the page is left for anything but a step's options, the name is
   settled: an empty name goes back to the name the sequence had when the page was opened (or
   "Sequence" if there was none), and a name that another sequence already has gets " (2)"
   appended, or " (3)" and so on until it is unique (Main 2081-2095). The other sequences are the
   built-in ones, by the names they show, and the user's; closing the window leaves the page too.
   A name holds at most 200 characters (settled in M4a).
3. The section "Steps", with the accessible label "Steps": a heading "Steps" and, only for the
   user's own, a menu button "Add Step". Its menu lists the six test titles; a test that is
   unavailable on this machine is disabled. Choosing one appends a step with that test's default
   options.
4. The list of steps as a card of rows (a GtkListBox with drag and drop). A row holds, in order:
   - only for the user's own: a drag handle of six dots with the tooltip "Drag to reorder";
   - the number of the step in a circle, from 1;
   - the test's icon;
   - the test's title, and under it a caption: the summary of the step and, when it has an end, " ·
     about {estimate}". When the test is unavailable on this machine the caption is "Not available
     on this machine: skipped";
   - only for the user's own: a flat menu button, icon "view-more", tooltip "Step Menu". Its menu
     has three sections: "Options…"; "Move Up" (disabled for the first step) and "Move Down"
     (disabled for the last); "Remove" (disabled while the sequence has one step).
5. A caption with the total: "About {estimate} in all.", or "About {estimate} in all, {n} times
   through." when the repetition is above 1; the estimate covers all repetitions and leaves out the
   steps that are unavailable on this machine. When the last step has no end it is "Runs until
   stopped: the last step has no end." When steps are unavailable, the caption continues with " One
   step is skipped on this machine." or " {n} steps are skipped on this machine.", counting the
   steps of the list once. Example for Curve Tuning on A: "About 2 h 04 min in all, 2 times
   through."; on E: "About 38 min in all, 2 times through. One step is skipped on this machine."
   When no step is available on this machine, the caption is "No step of this sequence can run on
   this machine." (settled in M4a).
6. A group "Sequence":
   - an AdwSpinRow "Repeat" with the subtitle "Times through the whole sequence": from 1 to 50;
   - an AdwComboRow "When a Step Fails" with the choices "Stop the sequence" and "Go on to the next
     step".
   Both are disabled for a built-in sequence, where they show 1 and "Go on to the next step".
7. Only for the user's own: a group with one AdwButtonRow "Delete Sequence" in the destructive
   style.

The summary of a step (Main 957-964):

- Cooling: "Until the temperatures settle, at most {maximum} min".
- Any other test starts with its duration: "Until stopped"; or "{n} round" or "{n} rounds"; or the
  time, written "10 minutes", "15 minutes", "1 hour", "8 hours", and for any other time in the
  duration format of the estimates, such as "2 h".
- Core by Core adds ", {time} per core", for example "1 round, 3 min per core" or "1 round, 2 min 30
  s per core"; under a load pattern it then adds ", load and idle" or ", rapid load and idle"
  (M7.5), for example "1 round, 2 min per core, load and idle".
- Memory adds ", {amount}", for example "4 rounds, 30.0 GiB".

Examples of whole captions on A: "10 minutes · about 10 min"; "1 round, 30.0 GiB · about 2 min 11
s"; "2 rounds, 3 min per core · about 1 h 36 min".

"Options…" pushes the setup page of the step's test in step mode, over the sequence page: the header
bar has no button, changes are stored in the step at once and the back button returns to the
sequence page; the groups "Before You Start" and "Safety and Errors" are left out, and for any step
but the last "Until stopped" is not offered; everything else is as described above (Main 2193,
1840-1843). For a step whose test is unavailable on this machine the page shows only the status page
(Main 232-234, 1842).

Reordering by dragging: the whole row can be dragged, not only the handle, and the handle is hidden
from assistive technology; while a row is dragged it is dimmed; the row under the pointer shows a
line in the accent colour at its top edge while the pointer is in its upper half, and at its bottom
edge in its lower half; dropping moves the step to that place. "Move Up" and "Move Down" do the same
from the keyboard. (Main 329, 1924-1932, 2230-2236; gst.css 282-284)

Deleting, from the page or from the row's menu, asks in an AdwAlertDialog: heading "Delete
“{name}”?", body "The sequence is removed. Results of runs that used it stay in the history.",
responses "Cancel" (the default, also for closing) and "Delete" (destructive). After "Delete" the
application returns to the main page and shows the toast "Sequence deleted". (Main 2229, 2335)

How a sequence runs (Main 994-1017, 2284-2286): a run goes through the steps in order and repeats
the whole list as often as "Repeat" says; in the run every repetition counts as steps of its own, so
Curve Tuning runs as 6 steps. A step whose test is unavailable on this machine is skipped: it
takes no time, and the run logs "Step {n} skipped: {title} is not available on this machine" (Main
1213). With "Stop the sequence", the run ends at once as failed when an error is found, but only in
a run of more than one step, repetitions and skipped steps counted; its sentence then says that the
run stopped at the first error. With "Go on to the next step" it continues with the remaining steps.
The preference "Stop at the first error" ends any run at its first error, as failed, whatever the
sequence says.

### Prototype states for this area

The review controls offer these states; they are not part of the application: "1 · First start,
nothing has run" (first-start wording, no history), "2 · Idle, with a history", "3 · Configuring a
test" (the setup page of Core by Core), "3 · Editing a sequence" (the page of Curve Tuning), "4 ·
Warnings before the start", "13 · Start after an interrupted run" and "14 · A test unavailable here"
(machine E, the setup page of Processor Diagnostic). The state "Cooling test result" opens, on E,
the setup page of Cooling in its unavailable form. (Main 2058-2064, 2100-2145)

#### Still differs from the decisions

- Rule 3: the prototype has one duration format, so estimates show seconds below one hour ("About 12
  min 11 s, then a plain answer.", "Takes about 7 min 48 s.", "· about 2 min 11 s") instead of the
  short form "12 min" (Main 632-639, 1819, 1828, 1852, 1921, 1925).
- Rule 7: Ctrl+Return also acts while a dialog is open; the key handler does not check for one (Main
  2374-2384).
- Rule 14: "Random" is one shuffled order, the same in every round (Main 950-956, 969-978).
- Rule 17: "Stop the sequence" ends the run at once at the error instead of letting the failing step
  run to its end, and it applies only to a run of more than one step, not to a single step (Main
  2286).

#### Open in the prototype

- The card for an interrupted run keeps the badge shape for "Interrupted" when the run had already
  found an error and counts as "Failed" (Main 37, 1832, 1758).
- In the dialog "Cores to Skip" no cell counts as pressed, because only the state "Selected" is
  marked as pressed and the tested cells now read "Tested" (Main 1276, 1904).
- When a run ends through "Stop the sequence", its sentence says "The run stopped at the first
  error", the wording of the preference "Stop at the first error", which may be off (Main 1249,
  2286).
- "Duplicate" announces "Duplicated as “{name} (Copy)”" even when that name is already used; the
  copy is renamed to "{name} (Copy) (2)" only when its page is left, so the toast can name the
  wrong name (Main 2228, 2081-2095).

## The run and its result

### The run view

The run view replaces the chooser in the Test view from the moment a test or sequence starts until
the user dismisses its result. The same view, built by the same function, shows a past result on the
page pushed from the History. It has two modes: live (the run's phase is preparing, running or
stopping) and done. In the Test view it is shown only when a run exists; "Done" removes it and
brings the chooser back. On the result page the page title is the run's title and the header bar has
a menu button (icon "view-more", tooltip "Result Menu") with "Share Result…" and "Delete Result".
(Main 70-72, 352-356, 2412-2418; RunView 27-221)

Content, top to bottom:

1. Live: the run header card. Done: the verdict card.
2. The steps strip (sequences only).
3. The cooling result card (a completed Cooling test only).
4. A two-column area: on the left the CPU map card and below it the memory card; on the right a
   narrower column (340 px in the prototype) with the package card, the pinned sensors card and, on
   a machine without sensors, a note.
5. The graph card, full width.
6. Two columns: "Errors" on the left, "Events" on the right (the same two columns as in 4, so the
   event log is in the narrow one).
7. Done only, full width: "Sensors During the Run", then the groups "Parameters" and "Hardware and
   Versions".

The cards and sections carry accessible labels: "Run", "Verdict", "Steps of the sequence", "Cooling
result", the heading of the map card and of the package card, "Memory test", "Pinned sensors", "Over
time", "Errors", "Events" and "Sensors during the run".

In a narrow window (the prototype's 400 px case) everything is one column in the order above (map,
memory, package, pinned sensors, graph, errors, events, statistics, parameters); the three parts of
the run header wrap below each other; the verdict card puts its badge above its text; card headers
put the title above their switch; the three limit cards stack; the graph is drawn for the narrow
width, with lower temperature and clock panels; the statistics table becomes two columns, "Sensor"
and "Maximum", and each row adds a dimmed line "Min {minimum} · avg {average}" under the device's
title, for example "Min 52.0 °C · avg 89.6 °C". (RunView 94-220; Main 1392, 1397, 1612, 1657, 1661;
gst.css 81-84, 99, 110-111, 134, 293-298, 305)

Formats used throughout: a duration has one style, rounded to the nearest unit shown: "H h MM min"
from an hour up (rounded to the minute, minutes left out when 0), "M min SS s" (seconds with two
digits, left out when 0) or "S s", for example "1 h", "2 h 11 min", "41 min 12 s", "12 min 05 s",
"3 min", "9 s". The same form serves where a short duration is needed. A temperature is one decimal
and the unit, "90.3 °C" or "194.8 °F", following the unit preference; texts stored with a run (the
safety stop sentence, the cooling texts) keep their temperatures as numbers and are formatted in the
current unit when shown, some of them in whole degrees ("100 °C"); the short form is a rounded
number and "°", for example "63°". A clock is GHz with two decimals. Memory is "30.0 GiB" (no
decimal
from 100 GiB). A fan speed has the thousands grouped, "4,600 RPM". A load is "100 %", with a space.
An event time is "H:MM:SS". Counts take the singular for 1 ("1 step", "1 thread", "1 self-test").
(Main 630-666)

### Phases

A run has the phases preparing, running, stopping and done. (Main 2151-2178, 2250-2258)

- **Preparing** applies while a Memory or Processor and Memory step takes its memory from the system
  (at the start of that step, also inside a sequence). The pill reads "Preparing", the memory card
  shows its progress bar, the CPU cells of Processor and Memory show "Waiting".
- **Running** is the normal state. Every second the time advances; the run ends as complete when it
  reaches its scheduled length.
- **Waiting for the temperatures to settle** is not a phase of its own: it is the Cooling test while
  running, more than 20 s in, shown only as the status sentence under the pill "Running".
- **Stopping** starts when the user confirms the stop. The time no longer advances and the
  temperature stop is no longer checked; the header shows a spinner and a disabled button. In the
  prototype it lasts 2.5 s, then the run ends as stopped.
- **Done** shows the verdict card and the result-only sections. The run is put first in the history.

How a run ends decides the verdict: any error makes it "fail"; otherwise complete gives "pass", a
stop gives "stop", a safety stop gives "abort". With "Stop at the first error" the first error ends
the run at once, as "fail". A freeze gives "int", or "fail" when the run had already found an error.
(Main 2171, 2286, 1756-1760)

### Run header card (live)

A card (accessible label "Run") with three parts. (RunView 29-48; Main 1432-1454)

1. Title and state. The run's title as a heading (the test's title, for example "Core by Core", or
   the sequence's name, for example "Overnight"); next to it the state pill, a custom widget of a
   glyph and a word; below, a dimmed caption; below that a status sentence (announced as a status).
   - Caption: for a sequence "Step {i} of {n}: {test title}", for example "Step 2 of 4: Core by
     Core"; otherwise the summary of the test, see below.
   - Pill and sentence, first match wins:
     - preparing: pill "Preparing" (clock glyph, neutral); sentence "Taking {size} of memory from
       the system, in steps: {taken} so far.", for example "Taking 30.0 GiB of memory from the
       system, in steps: 15.0 GiB so far."
     - stopping: pill "Stopping" (square, neutral); "Stopping the workers and returning the memory.
       This takes a few seconds."
     - at least one error: pill "Failed · Still Testing" (cross, error colour); the "goes on"
       sentence below.
     - Cooling test: pill "Running" (triangle, accent); in the first 20 s of the run "Loading every
       logical CPU.", then "Waiting for the temperatures to settle. The slowest sensor is still
       rising. No errors so far."
     - otherwise: pill "Running"; "No errors so far."
2. Progress. A line with "{elapsed} elapsed" on the left and the remaining part on the right, above
   a GtkProgressBar (accessible label "Progress of the run"). Elapsed and remaining count the whole
   run, also in a sequence.
   - Right text when the length is known: "[{position} · ]{remaining} left". The position is, for
     Core by Core, "Core {n} · {k} of {N} cores[ · round {r} of {R}]" (the round part only with more
     than one round), and for a memory round "Round {r}[ of {R}]". Examples: "Core 9 · 10 of 16
     cores · 19 min 45 s left", "Round 2 of 4 · 4 min 28 s left", "55 min left".
   - A run until stopped has no progress bar; the right text is "[{position} · ]Runs until stopped".
   - Cooling: "Ends when settled, at most {maxMin} min", with the bar filled against the maximum
     time (settled in M4b; the "Questions" this pointed to were never written).
3. Action. A pill GtkButton "Stop", shown while live and not stopping (also while preparing). While
   stopping it is replaced by a spinner (accessible label "Stopping") and a disabled pill button
   "Stopping…". The spinner is shown only while animations are on: with reduced motion, and
   in the demo's capture, it is left out and the disabled "Stopping…" tells the state alone. It is a
   GtkSpinner, since AdwSpinner turns whatever the setting (settled in M4b).

The summary of a test is: Cooling "Until the temperatures settle, at most {maxMin} min"; otherwise
"Until stopped", "{n} round" or "{n} rounds", or the duration in words ("10 minutes", "15 minutes",
"1 hour", "8 hours", else the short form like "30 min", "2 h" or "2 h 30 min"); Core by Core adds ",
{time} per core" (short form, "3 min"); Memory adds ", {size}". Examples: "1 round, 3 min per core",
"4 rounds, 30.0 GiB", "1 hour". (Main 640-641, 957-966)

The "goes on" sentence is "{parts}. The run is failed; {tail}", first letter capitalised. Parts,
joined by ", ": "{n} error(s) on {k} core(s)", "{n} memory error(s)", "{n} reported by the kernel".
Tail: Memory "the test goes on through its pattern tests and rounds, to count every error.";
Processor and Memory "the test goes on, to find every failing core and every memory error."; any
other test "the test goes on to find every failing core." Examples: "1 error on 1 core. The run is
failed; the test goes on to find every failing core.", "1 error on 1 core, 3 memory errors, 1
reported by the kernel. The run is failed; the test goes on, to find every failing core and every
memory error." (Main 1197-1208)

#### Stopping

"Stop" opens an AdwAlertDialog: heading "Stop the Test?", body "The run ends as stopped, which is
not a pass, even without errors. Stopping takes a few seconds.", responses "Keep Testing" (default
and close response) and "Stop" (destructive). "Stop" adds the event "Stop requested by you" and
enters the stopping phase. The shortcuts dialog lists "Stop the Test" with Ctrl+period; the shortcut
opens the same dialog, but only while a run is live and not stopping. (Main 2257-2258, 2333, 461,
2383, 2491)

### Verdict card (done)

A card (accessible label "Verdict"): a round badge in the verdict's colour with its glyph, then a
dimmed caption, the verdict as a large title, a sentence, a dimmed note and a row of pill buttons.
(RunView 50-65; Main 667-676, 1234-1258, 1448-1462)

Caption: "{run title} · {detail} · {start} · ran {duration}". The detail is "{n} steps" ("1 step")
for a sequence, counting skipped steps, else the summary of the test. The start is "Today HH:MM",
"Yesterday HH:MM" or like "Wed 18 Nov 22:53". Examples: "Overnight · 4 steps · Today 22:53 · ran 2 h
11 min", "All Cores · 1 hour · Today 22:01 · ran 1 h".

| Verdict | Glyph and colour | Title | Sentence | Note |
| --- | --- | --- | --- | --- |
| pass | check, success | "Passed" | "No errors in {duration}[ over {n} step(s)].[ {skipped}]" | "No test can prove that a machine is stable. This one found no error in the time it ran." |
| fail | cross, error | "Failed" | see below | "The memory test cannot tell which module holds a failing address." when a memory error exists, else "A run that has found an error is failed, whatever happens after it." |
| stop | filled square, neutral | "Stopped" | "Stopped after {duration}, no errors so far." | "Not a pass: the test did not complete." |
| abort | exclamation mark, warning | "Aborted: {short reason}" | the reason's sentence | "Not a hardware fault: the test stopped to protect the machine." |
| int | broken line, warning | "Interrupted" | "The machine froze or restarted {duration} into the run[, during {where}]." | "For someone tuning a processor, a freeze is a result too." |

The fail sentence joins with "; " the parts "{n} error(s) on {k} core(s): core {a} ({kind}), core
{b} ({kind})", "{n} memory error(s)" and "{n} reported by the kernel", ends with "." and is
capitalised. The kind is the first error kind seen on that core: "wrong result", "worker crashed",
"worker hung" or "diagnostic test failed". If the run was then stopped it adds " Then stopped by you
after {duration}."; if it was then aborted, " Then aborted: {reason sentence}"; if "Stop at the
first error" ended it, " The run stopped at the first error, after {duration}."; if the machine then
froze, " Then interrupted: the machine froze or restarted {duration} into the run[, during
{where}]." Examples: "2 errors on 2 cores: core 3 (wrong result), core 5 (worker crashed).", "1
error
on 1 core: core 6 (wrong result); 1 reported by the kernel.", "3 memory errors.", "1 error on 1
core:
core 3 (wrong result). The run stopped at the first error, after 41 min 12 s."

A run stopped by closing the window or by quitting Cautes adds " Then stopped after {duration}: the
window was closed." or " Then stopped after {duration}: Cautes was quit." (settled in M4b, as the
events name those stops).

In the pass sentence "over {n} step(s)" appears for a run of more than one step and counts only the
steps that ran; the skipped part, "1 step was skipped: not available on this machine." or "{k} steps
were skipped: not available on this machine.", follows when a step of a sequence was skipped because
its test is not available on the machine, for example, for "Curve Tuning" on E, "No errors in 38
min over 4 steps. 2 steps were skipped: not available on this machine." (Main 1236-1238)

The "where" of an interrupted run is "{test title}[ (step {i} of {n})]" followed by ", Core {N} (CPU
{a}|CPUs {a} and {b})[ in round {r}], {duration} into its turn" or ", round {r}". Example: "The
machine froze or restarted 2 h 11 min into the run, during Core by Core (step 2 of 4), Core 7 (CPUs
7 and 23) in round 2, 2 min 40 s into its turn." (Main 1738-1743)

Buttons:

- "Done" (suggested): only in the Test view; it dismisses the run and shows the chooser. The result
  stays in the history.
- "Run Again": always; starts a new run with the same definition and shows it in the Test view. It
  goes through the same warnings as any start: when something may spoil the result it first opens
  the dialog "Start “{title}”?" ("Start the Quick Check?" for Quick Check) with "Something may spoil
  the result:" and the list of warnings, responses "Cancel" and "Start Anyway". If a test is running
  it only shows the toast "A test is already running".
- "Retest Affected Cores…" (a pill before "Share…"): only when the run has affected cores; see
  "Retest Affected Cores" below.
- "Share…": always; opens the share dialog for this run.
- "Save Support Report…" (a pill after "Share…"; the row wraps in a narrow window): only when
  the run was aborted; opens the dialog of "Support report".

(Main 2241-2261)

#### Retest Affected Cores

Added in M7.5 for people who tune a processor by hand: the cores a run found wanting, tested again
alone, without setting the skipped cores by hand. The button "Retest Affected Cores…" is on the
verdict card in the Test view, on the result page and on the card "The Last Test Did Not Finish".

- **The affected cores**: each core with a processor error; the core whose Core by Core turn ran
  when the machine froze or restarted, whatever the verdict (a run that failed on one core and then
  froze on another counts both); the core whose turn ran when the run was aborted, stopped by a
  safety stop, or when the kernel reported an error for no particular CPU. A stop by the user
  affects no core. Without an affected core the button is hidden.
- **Which machine**: the retest compares the run's record with this machine (architecture.md,
  "Retesting the affected cores"). When it cannot be made here, the button is insensitive and its
  tooltip says why: "This run was recorded on another machine, or Cautes cannot tell this machine
  apart.", "This run was recorded on another processor.", "Core {n} is no longer what it was when
  this run was recorded.", "The cores of this run cannot be told apart." or "This run’s record does
  not tell which cores the machine had.". On the verdict card in the Test view it is insensitive
  until the run's record is saved, with the tooltip "The affected cores can be retested once the
  run’s record is saved.".
- **What it opens**: the Test view's main page, then the setup page of Core by Core over it, filled
  in; the page is the confirmation, and its "Start" goes through the warnings of any start (rule
  20). It copies the step during which the first affected core was found: a Core by Core step whole;
  for a step of another kind, the run's first Core by Core step, or Core by Core's defaults when it
  had none, with the computation size and the instruction set of that step when it has them (All
  Cores, Processor and Memory). "Time on Each Core", "Load Both Threads of a Core" and "Load
  Pattern" carry over; "Order" becomes "In sequence" and "Run" one round. "Cores to Skip" lists
  every other core of the machine.
- **A record from before Cautes kept the machine's ID**: its cores are matched by their numbers, and
  the group "Core by Core" has the description "Cores are matched by number: this run was recorded
  before Cautes could tell machines apart."
- **Until "Start"** the page keeps the cores it tests, not the cores it skips: "Start" skips every
  core of the machine as it is then but those, so a core that came online after the page opened is
  skipped, not tested. When one of them is gone, "Start" shows its reason as a toast instead.
  Editing "Cores to Skip" makes the page an ordinary setup.
- From the command line: `cautes run core-by-core --retest <id>`, with the identifier `cautes
  history` lists (architecture.md, "The command line").

#### When a run cannot start, or its record is not saved

Settled in M4b, from the ends `engine::session` returns (architecture.md, "A run"):

- A plan refused, or another run holding the lock: a toast and nothing changes, "A test is already
  running" or, while the engines of an earlier run are still ending, "The previous test is still
  ending".
- Any other failure to start (an unwritable runtime directory, the record, an engine): an alert
  with the heading "Could Not Start the Test", the reason as its body followed by "A support
  report gives the developer what is needed to find out why.", and the responses "Close" and
  "Save Support Report…" (suggested, the default), which opens the dialog of "Support report".
  When a later step of a sequence cannot start, the body names it: "Step {i} of {n}, {test
  title}, could not be started: {reason}".
- On the verdict card, a record not saved in time: "The record was not saved within {bound}" (it
  may still be published); a record that could not be saved: "The record could not be saved:
  {reason}".

### Steps strip

Shown when the run has more than one step (repeats of a sequence count as steps). A wrapping row of
pills (accessible label "Steps of the sequence"), one per step: a state glyph and the bold label
"{i} · {test title}", with the summary of the step as tooltip. Example: "2 · Core by Core" with
tooltip "2 rounds, 3 min per core". State, first match wins:

- the step was skipped, because its test is not available on this machine: dash; the label becomes
  "{i} · {test title} · Skipped", for example "3 · Processor Diagnostic · Skipped" in "Curve
  Tuning" on E, in dimmed text of normal weight, with the tooltip "Skipped: not available on this
  machine";
- an error happened during the step (for the step in which the run ended, also an error at its very
  end): cross on the error colour;
- the step is the current one of a live run: triangle and an accent outline;
- the run is done and ended in this step by a stop, a safety stop, a freeze or "Stop at the first
  error": the glyph of that verdict (filled square, exclamation mark, broken line, cross) in the
  warning colour;
- the step has ended: check in the success colour (the label keeps the normal text colour);
- otherwise ring (waiting).

The current step of a live run keeps its accent outline also when it has an error. (RunView 67-71;
Main 1463-1472; gst.css 87-97)

### CPU map card

The card's heading is "Logical CPUs", or "Processor" when the current step is the Memory test. Its
caption is "{T} logical CPUs on {C} cores[ in {P} packages]" plus, except in the Memory test, a
suffix for the value shown: " · clock in GHz", " · temperature per core", " · self-tests completed"
or " · utilisation", followed by ", at the end" on a finished run. Examples: "32 logical CPUs on 16
cores · clock in GHz", "128 logical CPUs on 64 cores in 2 packages · clock in GHz", "20 logical CPUs
on 14 cores · temperature per core", "32 logical CPUs on 16 cores · clock in GHz, at the end".
(RunView 94-102; Main 1473-1508)

#### Value switch

An AdwToggleGroup (accessible label "Value shown for each logical CPU", allowed to shrink) in the
card header with "Clock" (default), "Temperature", "Self-Tests" and "Load". "Clock" is offered only
on a machine with clock information; on E the choices are "Temperature", "Self-Tests" and "Load",
and "Self-Tests" stands where "Clock" was chosen. The switch is shown in every step but the Memory
test, while live and on a finished run, which shows the last values of the chosen kind; in the
Memory test the cells keep the kind chosen before. The choice is kept between runs. Choosing
"Temperature" on a processor without a temperature per core (A, D, E) changes nothing and shows the
toast "No temperature per core on this processor".

- Clock: the cell shows the CPU's clock, for example "4.31" (on a finished run, its clock at the
  end).
- Temperature: the cell value is empty; each core box shows the core's temperature in its header,
  short form, for example "45°" (B and C only; at the end on a finished run).
- Self-Tests: the number of self-tests the CPU has completed in this step, for a CPU that ran them
  (running, passed, failed, no errors before the stop, or waiting after a turn); empty for the
  others.
- Load: "100 %" for a CPU the test is loading while running, and on a finished run for a CPU the
  test
  loaded at the end; else its utilisation such as "5 %".

#### Structure

The map is a custom widget (CpuMap): packages, inside them groups of cores that share a cache,
inside them one box per core, inside it one cell per logical CPU. A package heading (title and
caption, in a bordered box) is shown only with more than one package. Every group has a title and a
caption. (CpuMap 26-55; Main 1263-1283, 711-713, 764-767, 799, 831-832, 866)

- A: "Core complex 1" and "Core complex 2", each "L3 32 MiB shared · L2 512 KiB per core", 8 cores
  each, two CPUs per core (n and n + 16).
- B: "Performance cores" ("L2 1.25 MiB per core"; cores 0, 4, 8, 12, 16, 20, two CPUs each),
  "Efficiency cluster 1" and "Efficiency cluster 2" ("L2 2 MiB shared"; cores 24 to 27 and 28 to 31,
  one CPU each).
- C: "All cores" ("L3 4 MiB shared · L2 256 KiB per core"), 2 cores, CPUs 0 and 2, 1 and 3.
- D: "Package 0" and "Package 1" (caption "4 core complexes"), each with four groups of 8 cores ("L3
  32 MiB shared · L2 512 KiB per core", like A's; settled in M4a, where the prototype's shorter
  caption follows no rule the other machines keep): "Core complex 1" to "Core complex 4" in the
  first, "Core complex 5" to "Core complex 8"
  in the second; two CPUs per core (n and n + 64).
- E: "Virtual processors" ("Cache layout not exposed"), 2 cores with one CPU each.

A core box has a header with the bold name "Core {n}"; a badge "P" or "E" on a processor with two
kinds of cores; the rank, only in Core by Core with the order "preferred cores first" and when the
system ranks the core (A, B); and the temperature at the end as described above. The rank is the
number, dimmed, "236". In each group of cores that shares a cache, "★" in the accent colour before
it marks the best core and "●" dimmed the second best; cores of equal rank share the mark, and a
group with fewer than two different ranks has none (on B the efficiency clusters, all 41). The
shapes carry the meaning, not a gold or silver colour. Its tooltip is "Core {n}[, performance
core|, efficiency core][, {temperature}][, preference {rank}[, the best of its cache group|, the
second best of its cache group]][, {load pattern} · {n} pause(s)]", for example "Core 0, performance
core, 45.2 °C, preference 70, the best of its cache group". The tooltip names the rank and the
temperature only when the header shows them. When the map draws a mark, the note under the map is
"★ the best core of its cache group, ● the second best. The numbers are the preference rank, as the
system reports it: higher is preferred." (settled after M6b, with the prototype's revision of the
marks).

Under a load pattern (M7.5) the tooltip of a core that ended a turn counts its pauses: the idle
windows in which every thread of the core was confirmed paused, summed over its turns, for example
"Core 3, Load and Idle · 16 pauses". The core whose turn runs has no count yet. The note under the
map then ends with "A pause is an idle window in which every thread of the core was confirmed
paused; each core’s tooltip counts its pauses.", on a line of its own after any other note. The
live view shows nothing else of the pattern. The demo's scenario `load-and-idle` (a case of state
10, on A) is its Core by Core run under "Load and Idle", 16 pauses on each core, at its end.

A cell shows the state glyph, the CPU number (dimmed) and the value at the end. It is not
interactive here. Its tooltip, also its accessible label, is "CPU {n} · Core {N}[, first thread|,
second thread][ · {state word}][ · {clock} GHz][ · load {load}][ · {count} self-test(s)][ · last {s}
s ago]": the thread only on a core with two threads, the clock whenever the machine has clock
information (live, or the value at the end), the load only when "Load" is chosen, the self-tests
only for a CPU that ran them (as for the "Self-Tests" value; never in the Memory test), the last
part only while live for a running CPU. Examples: "CPU 0 · Core 0, first thread · Running · 2.81 GHz
· 56 self-tests · last 1 s ago", "CPU 12 · Core 24 · Running · 2.01 GHz · 57 self-tests · last 1 s
ago", in the Memory test "CPU 0 · Core 0, first thread · Running · 4.31 GHz".

#### States

| State | Word | Shape and look |
| --- | --- | --- |
| none | "Not yet tested" | no shape, dashed outline |
| wait | "Waiting" | ring, neutral fill |
| run | "Running" | filled triangle, accent tint |
| pass | "Passed" | check, success tint |
| fail | "Failed" | cross on the error colour |
| skip | "Skipped" | dash on a hatched cell |
| excl | "Not part of this test" | diagonal slash, dimmed, no fill |
| off | "Not selected" | no shape, dashed outline |
| part | "No errors before the stop" | no shape, plain cell |
| idle | no word | no shape, neutral fill |

(Main 612-622; gst.css 180-188, 304)

Which state a CPU has (Main 1118-1145):

- Core by Core: CPUs of a skipped core are "Skipped"; the second thread of a core is "Not part of
  this test" unless both threads are tested; the core whose turn it is is "Running"; a core that has
  finished all its turns (one per round) is "Passed"; a core that has finished some of its turns is
  "Waiting" while live and "No errors before the stop" once the run is done; a core that has had no
  turn yet is "Waiting" while live and "Not yet tested" once the run is done.
- Memory: the first {threads} CPUs are "Running" while the test runs; all others, and all of them
  while preparing or when done, are idle.
- All Cores, Processor Diagnostic, Cooling, Processor and Memory: a CPU left out of the selection is
  "Not selected"; the others are "Waiting" while preparing, "Running" while live, and when done
  "Passed" if the run completed, else "No errors before the stop".
- Any CPU with an error so far is "Failed", whatever else applies.

#### Legend and note

Under the map a legend (accessible label "Legend") shows a small cell and the word for every state
that a cell of the map has at that moment, in this order: "Waiting", "Running", "Passed", "No errors
before the stop", "Failed", "Skipped", "Not yet tested", "Not part of this test", "Not selected".
The idle state has no entry, so the Memory test shows only "Running" while it runs and no legend
while it prepares or when done; with no entry there is no legend. In the Memory test a note follows:
"The memory test uses {n} thread(s); its result is not per CPU.", for example "The memory test uses
16 threads; its result is not per CPU." (Main 622, 1262, 1281-1282, 1501-1503; CpuMap 50-53)

#### Small variant

From 24 cores up (D) the map is drawn small: core headers (name, kind, rank, temperature) are
hidden and each cell shows only its state shape; number and value are in the tooltip. With
"Temperature" shown, a processor with a temperature per core names its core's temperature in each
cell's tooltip, also its accessible label, after the clock: "CPU 0 · Core 0, first thread · Running
· 4.31 GHz · 45.2 °C" (settled in M4b: the small form has no header to show it). The core boxes
fill their group in a grid of equal columns: at least 76 px wide normally, 64 px in a narrow window,
and in the small variant 22 px for cores with two threads or 18 px for cores with one. (Main
1261-1265, 1275; gst.css 189-194)

### Memory card

Shown when the current step is Memory or Processor and Memory, live and done. Heading "Memory Test".
While preparing it shows "Taken {x} of {y}" (for example "Taken 15.0 GiB of 30.0 GiB") above a
GtkProgressBar (accessible label "Memory taken so far"). Then six values in two columns, each a
dimmed label, a value and a dimmed line. A value that cannot exist yet is drawn as a placeholder
(the style .gs-placeholder: dimmed text of normal weight that says why), not like a value. (RunView
103-113; Main 1561-1581; gst.css 114-118, 271-273) On a finished run (settled in M6b) a value its
record does not hold reads "Not recorded for this run" as a placeholder, without a line, instead of
the words of a live run ("Not started: taking the memory", "0 GiB moved so far").

1. "Under test": the size, for example "30.0 GiB"; "of {free} free when it started".
2. "Locked in place": for example "0.2 GiB"; "Normal: the system lets a program lock little memory.
   The rest is tested all the same."
3. "Pattern test": "Not started: taking the memory" (placeholder) while preparing; "All eight, in
   turn" in Processor and Memory; in Memory "{k}
   of {n}: {name}", for example "5 of 8: Block sequential"; below "Round {r}[ of {R}]" (nothing
   while preparing and in Processor and Memory). The names in order are "Own address", "Mirror
   copy", "Random data", "Jumps", "Block sequential", "Moving inversions", "Walking bits", "Hold".
4. "Throughput": "Not started: taking the memory" (placeholder) while preparing, else like "25.0
   GiB/s"; below "{n} GiB moved[ so far]", from
   1024 GiB like "4.47 TiB moved so far" ("so far" only while live; "0 GiB moved so far" while
   preparing).
5. "Errors": "None" or the number; below "See the list below" when there are any.
6. "System memory": "{x} available"; below "Swap {used} of {size} in use · pressure {pressure}" or
   "No swap · pressure {pressure}". The swap in use has two decimals and the pressure is "None" or
   "Some: {p} %" with one decimal; both are live values that follow the memory taken and move during
   the run (a finished run shows those at its end). For example "Swap 0.02 of 16.0 GiB in use ·
   pressure None", "Swap 0.31 of 16.0 GiB in use · pressure Some: 2.6 %".

### Package card

Heading "Package" while live, "Package During the Run" when done. A value that cannot be read is
drawn as a placeholder (the style .gs-placeholder: dimmed text of normal weight that says why), not
like a value. (RunView 116-136; Main 1509-1560; gst.css 271-273)

**Temperature.** Label "Temperature", then the value in large type and a caption. Live: the current
value and "{sensor name}, now" (for example "Tctl, now"). Done: the highest value and "{sensor
name}, highest during the run · average {value}". Without a temperature sensor (E): "Not measured"
(placeholder) and "This machine has no temperature sensor.", with no bar and no sentence.

The temperature bar (a level bar with a marker) is drawn only when there is a real limit to run to:
the limit the processor reports, or else the stop the user set in Preferences. It runs from 20 °C to
that limit, with a mark in the error colour at its end. The fill takes the warning colour while live
within 5 °C of the limit. Under it are the scale labels "20°" (in Fahrenheit "68°") and "Limit {N}°"
for a reported limit or "Stop at {N}°" for the user's stop, for example "Limit 100°", "Stop at 95°".
With neither there is no bar. The bar and its scale are hidden from assistive technology; the value
and the sentence carry the information. (RunView 122-125)

The sentence under the bar:

- the processor reports a limit: "Limit {T}, reported by the processor." followed by " The test
  stops there." when that limit is the stop in force, or " The safety stop is off." (B, C by
  default: "Limit 100.0 °C, reported by the processor. The test stops there.")
- no reported limit, a stop is set: "This processor reports no limit. The test stops at {T}, set in
  Preferences."
- neither (A, D by default): "This processor reports no limit, and none is set: only its own
  protection applies."
- the processor reports a limit and a stop is set in Preferences, which is the one in force: "Limit
  {T}, reported by the processor. The test stops at {S}, set in Preferences." (settled in M4b; the
  bar's scale then reads "Stop at {N}°").

**Clock.** Label "Clock". Without clock information (E): "Not known" (placeholder) and "This machine
exposes no clock information." Live, one kind of core: the mean, for example "3.70", and "GHz mean ·
highest {x}". Live, two kinds (B): "{P} / {E}", for example "2.80 / 2.00", and "GHz, mean of
performance / efficiency cores · highest {x}". Done: the mean over the run and "GHz, mean over the
run · highest moment {x}".

**Clock against its peak.** Shown only on a machine that does not count throttling and has clock
information (A, D), while the current step is All Cores, Cooling or Processor and Memory (not while
it prepares). The peak is the highest mean clock of the whole run so far, in every step. The value
is "At its peak" or "Below its peak" (below when the compared clock is more than 0.04 GHz under the
peak). The line under it is, live, "{x} GHz now; the highest all-core clock in this run was {y}
GHz." and, done, "Mean {x} GHz; the highest all-core clock in this run was {y} GHz.", where the done
mean is that of the last step only. No cause is named here. Example: "Below its peak", "3.70 GHz
now; the highest all-core clock in this run was 4.05 GHz."

**Power.** Label "Power", with the tag "Derived" when derived power is set up.

- A real power sensor (D, the sensor "Processors" of the device "Power meter"): value like "{W} W"
  (now while live, the average when done); below "{sensor name} · {device title}[, average]", for
  example "Processors · Power meter"; no tag and no button. The sensor follows the user's name for
  it.
- Not set up: value "Not measured" (placeholder); below, the machine's sentence, plus " A current
  and
  a voltage sensor of the board can give a derived value." when the board has a usable current and
  voltage sensor (A only); then, in that case only, a button "Set Up Derived Power…" that opens the
  derived power dialog. The machine's sentences: A "This machine has no power sensor."; B "This
  laptop reports its power limit (45 W), not what it draws."; C "This laptop reports its power
  limits (25 W, then 15 W), not what it draws."; E "No sensors on this machine."
- Set up: value like "162 W" (now while live, the average when done); below "[{the user's name for
  it}: ]{current input} × {voltage input}[, average]", for example "CPU VRM Output Current (curr1) ×
  CPU Core Voltage (in0)"; button "Change…".

**Throttling.** Shown only where the processor counts it (B, C). No event: "None" and "Counted by
the processor: 0 events". Otherwise the summed time, for example "14 s", and "{n} event(s), counted
by the processor".

### Pinned sensors card and the note without sensors

Shown when the machine has sensors. Heading "Pinned Sensors" with the caption "Last 5 minutes"
(live) or "Whole run · highest value" (done). With nothing pinned: "Pin sensors in the Sensors view
to keep them in view here." Otherwise one row per pinned sensor: name, the device's title below it,
a sparkline (the last 5 minutes while live, the whole run when done), and the value (now, or the
highest of the run). A sensor without a value has "No value right now" as a placeholder (the style
.gs-placeholder) while live; on a finished run, whose record holds no value of it, "Not recorded for
this run" (settled in M6b), and so does "Power" of the package card. A pinned derived power has
its row only while derived power is set up. Values are formatted as "40.1 °C", "1,247 RPM", "1.231
V", "132.0 A", "162.0 W". On a machine without sensors (E) the card is replaced by a note with an
information icon: "This machine has no sensors: no temperature, clock or power to show. The test
still checks every result." (RunView 137-150; Main 1600-1610, 651-659)

### Graph card

A custom widget (Graph) in a card with the accessible label "Over time"; the drawing's accessible
label is "Temperature, clock and power over the run". The live run and an opened result keep their
range and position separately; starting a run or dismissing its result resets them. (RunView
153-155; Graph 26-73; Main 1286-1421, 1612, 2255, 2259)

**Bar.** The heading "Over Time"; a button "Back to Now"; an AdwToggleGroup (accessible label "Time
shown").

- Range choices: "Whole Run" (default) always; "Last Hour" once the run is longer than 65 min; "5
  Minutes" once it is longer than 7 min. The switch is shown only with more than one choice.
  Choosing a range returns the view to the end of the run. The switch keeps the range itself, not
  its place in the list, so a choice survives a new choice appearing.
- "Back to Now" is shown only in a live run, with a range other than "Whole Run", after the user
  moved the view more than a second back; it makes the view follow the run again.

**Overview strip.** With a range other than "Whole Run", on a machine with a temperature, a strip
above the panels, labelled "Run", draws the package temperature of the whole run and a highlighted
window for the time shown. A click centres the view on that moment.

**Panels**, stacked on one time axis, each with a bold title, a frame and its highest and lowest
scale value at the left:

1. Temperature: "Temperature · {package sensor name}" (for example "Temperature · Tctl"), scale like
   "100°". Without a sensor the title is "Temperature" and the panel holds the note "This machine
   has no temperature sensor".
2. Clock: with one kind of core "Clock · mean, and highest (dashed)" with the lines "Mean clock"
   and, dashed, "Highest clock"; with two kinds "Clock · performance and efficiency cores" with
   "Performance cores, mean" and "Efficiency cores, mean" in two colours. Scale from "0 GHz".
   Without clock information: title "Clock", note "This machine exposes no clock information".
3. Power: with a real power sensor (D) "Power · {sensor name}", "Power · Processors", line named
   after the sensor, scale in W from 0; with derived power "Power · derived", line "Derived power",
   scale in W from 0. Otherwise title "Power" and the note "Not measured: no power sensor, and no
   derived power set up" where it could be set up (A), else "Not measured on this machine".
4. One panel for each of the first three pinned sensors (a pinned derived power and a pinned real
   power sensor are left out, they have the power panel): "{sensor name} · {device title}", for
   example "Water In · Motherboard". Scale labels are round values by kind: temperature "45°", fan
   "2,200 RPM" (thousands grouped), voltage "1.25 V", current "140 A". The scales of fans, currents
   and power start at zero ("0 RPM", "0 A", "0 W"). A sensor without a value has the note "This
   sensor has no value right now".

A panel with no value in the time shown has the note "No value in this time". A title too long for
the panel ends in "…". A panel that holds a note in place of lines from the start (no sensor, no
clock information, power not measured) is at least 44 pixels high, room for two lines of text, and
higher for a note that wraps further, where a panel with lines has the height of its place; every
frame has its four sides (settled after M6b).

**Limit line.** In the temperature panel a dashed line in the error colour marks the stop
temperature, labelled at its right end "Limit {T}" when it is the processor's own limit or "Stop at
{T}" when the user set it (for example "Stop at 95.0 °C"). The scale grows to include it when the
temperature comes within 16 degrees of it; further away the line is outside the panel and not drawn.
There is no line when no stop is in force. (Main 1392, 1422, 1424, 1322, 1326)

**Phases.** Alternating shaded bands across all panels, labelled at the top when the label fits:
turns of Core by Core "C{core number}", memory rounds "R{n}", and in a sequence only its steps, "{i}
· {test title}". (Main 1403-1409)

**Marks.** A dot at the top with a line down through the panels: errors in the error colour, tooltip
"{short error text}, at {H:MM:SS}" (for example "CPU 19 (core 3): wrong result, at 0:41:12");
throttling in the warning colour, tooltip "The processor throttled for 14 s". (Main 1410-1411)

**Time axis.** Labels are "M:SS" when the run is shorter than two hours, else "H:MM", at round steps
from 5 s to 8 h so that at most about six fit.

**Readout.** Pointing at the panels draws a vertical line and a floating box beside it, on the left
of the pointer in the right 40 % of the graph: the title "At {H:MM:SS}" and a row per line with its
name and value ("90.3 °C", "3.7 GHz", "162 W"; without a value "No value", drawn as a placeholder
in the style .gs-placeholder). The name of a temperature, power or pinned sensor line is the
sensor's name; a panel that holds only a fixed note has no row. It disappears when the pointer
leaves. The box is hidden from assistive technology. (Main 1346-1358; Graph 65-70)

**Caption** under the graph, built from: "Derived power: {inputs}. " (when set up), "The strip above
shows the whole run: click it to move the view. " (when the strip is drawn), "Marks at the top:
{kinds}. " (when there is a mark; the kinds are "errors", "throttling" or "errors and throttling",
naming only the kinds that have a mark), and always "Point at the graph for the values at a moment."
(Main 1412, 1418)

### Errors

A section with the heading "Errors". (RunView 157-186; Main 1613-1622, 1146-1191)

Without errors it is a card with a check icon and: live "None so far. Every worker checks its
results against known answers."; a passed run "None. Every result matched its known answer."; any
other finished run "None before the run ended."

With errors, each error, oldest first, is its own boxed list with one row that expands
(AdwExpanderRow: error icon, title, subtitle, an arrow down or up) into property rows. Activating
the row opens or closes it. All are collapsed at first; a new run collapses them. (Settled in M4b:
the wrong words of one pattern test and round that come one after another share one row, whose
title counts them, whose subtitle names the bits of all of them, whose rows are the first word's
and whose histogram counts all of them; a row that grows keeps whether it is open.)

**Processor errors** (wrong result, crash, hang, diagnostic failure).

- Title: "CPU {n} (core {N}[, first thread|, second thread][, performance core|, efficiency core]):
  {kind} after {duration}{extra}", kind as in the verdict, extra " ({signal})" for a crash and " (no
  progress for {s} s)" for a hang. The thread is named only on a core with two threads. Examples:
  "CPU 19 (core 3, second thread): wrong result after 41 min 12 s", "CPU 5 (core 5, first thread):
  worker crashed after 45 min 06 s (segmentation fault)", "CPU 2 (core 4, first thread, performance
  core): worker hung after 40 min (no progress for 30 s)", "CPU 13 (core 25, efficiency core):
  diagnostic test failed after 5 min". A worker that exited when it should not have, instead of
  dying from a signal, has the extra " (exit status {n})". The signal is named in words:
  "segmentation fault", "bus error", "illegal instruction", "arithmetic exception", "aborted",
  "killed", "terminated", or "signal {n}" for another (settled in M4b).
- Subtitle: "[Size {size}, ]{instruction set}. [{temperature}, ][{clock} GHz.]", for example "Size
  128K, AVX2. 90.3 °C, 3.70 GHz."; the size is left out for an error in the Processor Diagnostic
  test, which has no computation size ("AVX2. 90.3 °C, 3.70 GHz."); for a diagnostic failure
  "{test}. Expected {value}, got {value}.", for example "FMA3, double precision, 256-bit. Expected
  0x3ff3c0ca428c59fb, got 0x3ff3c0ca428c59f9."
- Rows: "Logical CPU" ("CPU 19"); "Physical core" ("Core 3, second thread", or only "Core 25" on a
  core with one thread); "Kind of core" ("Performance" or "Efficiency", only with two kinds); "Time
  into the test"; then "Computation size" (for example "128K"; not in the Processor Diagnostic test)
  and "Instruction set" ("AVX2"), or for a diagnostic failure "Diagnostic test", "Expected",
  "Actual", "Bits that differ" ("Bit 1"); "Temperature" ("{T}, this core" with a temperature per
  core, "{T}, package" otherwise, or the placeholder "Not measured: no temperature sensor"); "Clock"
  ("3.70 GHz", or the placeholder "Not known: no clock information"); for a crash "Signal"
  ("segmentation fault"); for a hang "No progress for" ("30 s"). A placeholder is drawn in the style
  .gs-placeholder, dimmed and of normal weight, not like a value. (Settled in M4b: an error carries
  the processor's temperature the supervisor read last, not its core's, so the row reads "{T},
  package" on every machine; the size is the FFT length the CPU's Mlucas started with; the hang's
  silence is the watchdog of the step's largest length, or the diagnostic's bound; the engine takes
  only the failed test from OpenDCDiag's report, so a diagnostic failure's subtitle is "{test}."
  and the rows "Expected", "Actual" and "Bits that differ" are left out.)

**Memory errors.**

- Title: "Memory: {n} error(s) in “{pattern}”, round {r}", for example "Memory: 3 errors in “Moving
  inversions”, round 2".
- Subtitle: "First after {duration}. Bit {b}[, bit {c}]. The test cannot tell which module holds the
  address."
- Rows: "Address" ("0x7f3a5c2e1040"), "Expected" ("0xffffffffffffffff"), "Read"
  ("0xffffffffffffbfff"), "Bits that differ" ("bit 14"), "Second read" ("Correct: the error did not
  repeat", "Wrong again", or "Wrong again, with another value" when the second read gave neither
  the expected nor the first value; settled in M4b), "Pattern test" ("Moving inversions, round
  2"), "Thread" ("Memory thread 3", counted from 1; settled in M4b).
- Below the rows, while expanded, the bit histogram.

**Errors reported by the kernel.** Title "Reported by the kernel: {n} {kind in lower case}"
("Reported by the kernel: 1 machine check"); subtitle "Counted during the run, {duration} in. The
kernel does not say which core."; rows "Kind" ("Machine check") and "Count" ("1"). The kind follows
the counter that rose: "Machine check", "Deferred error", "Memory error, corrected" or "Memory
error, not corrected" (the EDAC counters); the kernel's interrupt counts do not say whether a
machine check was corrected, so the prototype's "Machine check, corrected" is not used (settled in
M4b).

The short texts used in the event log, the graph marks and notifications are "CPU {n} (core {N}):
{kind}", "Memory: {n} error(s) in “{pattern}”" and "Kernel: {kind in lower case}".

#### Bit histogram

A card under an expanded memory error with the small heading "How often each of the 64 bit positions
was wrong". 64 bars on a base line, bit 63 on the left and bit 0 on the right, with "Bit 63" and
"Bit 0" under the ends. A position that was never wrong is a low neutral stub; a wrong one is a bar
in the error colour, its height by its count, with "{n}×" above and "bit {b}" below it. Tooltips:
"Bit {b}: {n} time(s) wrong" or "Bit {b}: never wrong". Accessible label: "Wrong bit positions: bit
14 3 times. Bit 63 on the left, bit 0 on the right." ("none" when there is none). (RunView 171-182;
Main 1634-1643)

### Events

A section with the heading "Events": a card with rows of time (monospace, "H:MM:SS"), glyph and
text, newest first. The eight newest are shown; with more, a flat button "Show All {n} Events" shows
up to 400 and becomes "Show Fewer". The choice is one for the Test view and the result page;
starting a run and opening a result return it to the eight newest. (RunView 188-196; Main 1210-1233,
1623-1626, 2194, 2255)

| Text | Glyph, colour |
| --- | --- |
| "Started {run title}" | triangle |
| "Core {n} finished its turn[ in round {r}]: no errors" | check, success |
| "Core {n} finished its turn[ in round {r}]: error found" | cross, error |
| "Took {size} of memory; {x} GiB of it could be locked in place" | information mark |
| "Memory round {r}[ of {R}] finished"; "Memory rounds {a} to {b} finished" when one report of the worker covers several (a small size) | check, success |
| "Step {i} finished: {test title}" (sequences) | check |
| "Step {i} skipped: {test title} is not available on this machine" (sequences) | dash |
| the short text of an error | cross, error |
| "The processor throttled for 14 s" | three shortening lines, warning |
| "Stop requested by you" | square, warning |
| "Stopped at the first error" (settled in M4b) | square, warning |
| "Switched to battery; the safety stop is off, so the test goes on" (settled in M4b) | information mark, warning |
| "Stopped: the window was closed" | square, warning |
| "Stopped: Cautes was quit" | square, warning |
| "Safety stop: temperature limit", "Safety stop: switched to battery", "Safety stop: short of memory" | exclamation mark, warning |
| "Ended: passed", "Ended: failed", "Ended: stopped", "Ended: aborted", "Ended: interrupted" | the verdict's glyph; success, error, else warning |

"in round {r}" appears only with more than one round. The events of a turn, of taking the memory, of
a round and of a step appear when that part has ended, with its end as their time; a skipped step
appears at the time its turn came, the time the step before it ended. A stop logs "Stop requested by
you" when the user confirms it and "Ended: stopped" when the workers have stopped; closing the
window
with the choice to stop logs "Stopped: the window was closed", and quitting during a run "Stopped:
Cautes was quit", each followed by "Ended: stopped". Within the same second, "Started …" comes first
and
"Ended: …" last, the others in the order in which they happened. Examples: "0:27:00 Core 8 finished
its turn: no errors", "0:00:18 Took 30.0 GiB of memory; 0.2 GiB of it could be locked in place",
"0:02:10 Memory round 1 of 4 finished", "1:00:00 Ended: failed". (Main 2163, 2258, 2302, 2324,
2340, 2343)

### Result-only sections

**Sensors During the Run.** Shown for a finished run on a machine with sensors: a GtkColumnView with
the columns "Sensor", "Minimum", "Average", "Maximum". Each row has the sensor's name with the
device's title under it and three monospace values. Rows, without repeats and without sensors that
have no value: the package sensor; the pinned sensors; the first four other temperature sensors;
then "Mean clock" with "All logical CPUs" under it and values like "3.70 GHz" (with clock
information); then the derived power with its inputs under the name and values like "160 W" (when
set up). On a machine with a real power sensor (D) that sensor follows the package sensor, as
"Processors" with "Power meter" under it, and there is no derived row. Names are shown in full.
Example: "Tctl", "Processor", "52.0 °C", "89.6 °C", "90.5 °C". In a narrow window see the run view
above. (RunView 198-208; Main 1644-1663)

**Parameters.** An AdwPreferencesGroup of property rows: one per step, titled "[{i} · ]{test
title}", with the value "{parameters}. Run by {engine}."; "When an error is found" ("Stop at the
first error" or "Continue, to find every failing core"); "Temperature stop" (the temperature, or
"Off: only the processor’s own protection"). The parameters are the summary of the test followed by,
as they apply: "all sizes", "small sizes", "medium sizes" or "large sizes"; the instruction set, as
"AVX2 (automatic)" when not chosen ("SSE2 (automatic)" on E); "in sequence", "alternating", "random
order" or "preferred cores first"; "both threads" or "one thread per core"; "skipping core {n}" or
"skipping cores {a}, {b} and {c}" (by core number, ascending), for example "skipping cores 3 and 5";
"{k} of {N} logical CPUs"; "{n} thread(s)"; "{k} of 8 pattern tests". The sizes are given for All
Cores, Core by Core and Processor and Memory, the instruction set for those and Processor
Diagnostic; the order, the threads per core and the skipped cores for Core by Core; the number of
logical CPUs for any test but Core by Core in which not all are selected; the threads and the
pattern tests for Memory. A step that was skipped has its row like any other, its value ending in
"Skipped: not available on this machine." in place of "Run by {engine}.", since it never ran
(settled in M4b). The temperature stop is the one the run had in force, read from the run as rule
4 asks (settled in M4b: the prototype read the current preferences). The engine is "OpenDCDiag
(snapshot 2fb0a49)" for Processor Diagnostic, "Cautes memory engine 1.0.0" for Memory, "Mlucas
21.0.2 (development snapshot e89657d, with Cautes’s patches) and Cautes memory engine 1.0.0" for
Processor and Memory, and "Mlucas 21.0.2 (development snapshot e89657d, with Cautes’s patches)" for
the others. Examples: the row "Memory" with "4 rounds, 30.0 GiB, 16 threads, 8 of 8 pattern tests.
Run by Cautes memory engine 1.0.0."; in a sequence the row "2 · Core by Core" with "2 rounds, 3 min
per core, all sizes, AVX2 (automatic), in sequence, one thread per core. Run by Mlucas 21.0.2
(development snapshot e89657d, with Cautes’s patches)." (RunView 209-218; Main 1628-1629, 1673-1680,
1669-1672, 921-923)

**Hardware and Versions.** A group with the description "A snapshot taken when the run started." and
the rows "Processor", "Memory" (like "4 × 16 GiB DDR4-3600 (Crucial Technology
BL16G36C16U4B.M16FE1)", or "4.0 GiB · no module information"), "Board and firmware" (the board's
name, or the product's name where the firmware describes no board, then the firmware: "ASUSTeK
COMPUTER INC. ROG CROSSHAIR VII HERO · American Megatrends Inc. · 4603 · 2021-09-14"), "System"
("Arch Linux, kernel 6.17.8-arch1-1") and "Versions" ("Cautes 1.0.0 · Mlucas 21.0.2 (development
snapshot e89657d, with Cautes’s patches) · OpenDCDiag (snapshot 2fb0a49) · Cautes memory engine
1.0.0"). (Main 1630, 1664-1668) Settled in M4b: several packages read "2 × {name}"; an Arm
processor, which `/proc/cpuinfo` names by numbers, "Implementer 0x41, part 0xd0c"; modules of
different kinds are counted by kind and joined by " · ", a module the firmware gives no maker and
part, or no type and speed, without them ("4 × 16 GiB DDR4-3600"); the firmware's date is written as
ISO ("2021-09-14"); a value the machine does not give reads "Unknown" ("Unknown, kernel 6.17.8");
"Versions" leaves out OpenDCDiag where it is not built (aarch64): for a run on an Arm processor,
and, where the run's processor is not known, in a build for aarch64.

### Cooling result card

Shown under the verdict of a finished run whose last step is the Cooling test and which completed,
on a machine where the test exists (not E). It completes when the temperatures settle or when it
reaches its maximum time, whichever comes first; a run ended in any other way, including by "Stop at
the first error", shows no cooling result. (RunView 73-92; Main 1582-1599, 991, 751-756, 788-791,
820-823, 848-850)

1. Heading "What Holds This Processor Back" with the caption "Under full load a processor reaches
   one of three limits within seconds, so the result names the limit, not a maximum temperature."
2. Three limit cards side by side:
   - "Limited by Temperature": "At its temperature limit, lowering its clock to stay there. Better
     cooling would make it faster."
   - "Limited by Power": "The clock drops to stay within a power limit; the temperature stays below
     its limit. Typical for laptops."
   - "Limited by Clock": "At its highest all-core clock, and cool. The cooling holds nothing back."

   The one that applies has an accent outline and tint, a check before its title, and the tag "This
   machine", or "This machine · inferred" when the limit was concluded from behaviour and not
   reported. The tag is drawn small, bold, in the accent colour and in capitals by its style; the
   text itself is as written here. (gst.css 135-139)
3. A paragraph for this machine. A: "The processor sits at 90.2 °C and lowers its clock to stay
   there. Better cooling would make it faster." B: "The clock dropped at once to stay within the
   configured 45 W limit. The temperature settled at 72.0 °C, well below its limit of 100 °C.
   Typical for laptops." C: "Two power limits: 25 W for the first half minute, with the processor at
   92 °C, then 15 W at a steady 77 °C. The temperature never reached its limit of 100 °C." D: "Both
   processors run at their highest all-core clock and stay cool, at 71 °C. The cooling is not what
   limits them." The temperatures in these texts follow the unit preference; those of B (the limit),
   C and D are in whole degrees.
4. Only when the test reached its maximum time before the temperatures settled, a note with a
   warning icon: "Did not settle within {maximum} min. The limit above is the one the processor
   reached in that time; the values below are those at the end.", for example "Did not settle within
   20 min. The limit above is the one the processor reached in that time; the values below are those
   at the end."
5. Only when inferred (A), a note with an information icon: "Inferred from behaviour: this processor
   does not report its temperature limit. The temperature stopped rising at 90.2 °C while the clock
   fell from 4.05 to 3.70 GHz."
6. A boxed list of property rows: "Sustained clock", "Highest all-core clock seen", "Power",
   "Settling", then one row for each other sensor, titled "{sensor name} ({device title}) settled
   at", or "{sensor name} ({device title}) at the end" when it did not settle. The sensor names
   follow the user's names. A "Power" value that is not measured on A is a placeholder in the style
   .gs-placeholder; the texts of B and C are drawn as values.

|  | A (temperature, inferred) | B (power) | C (power) | D (clock) |
| --- | --- | --- | --- | --- |
| Sustained clock | "3.70 GHz" | "2.80 GHz performance, 2.00 GHz efficiency" | "2.40 to 2.70 GHz" | "3.30 GHz" |
| Highest all-core clock seen | "4.05 GHz, in the first seconds" | "4.60 / 3.50 GHz in the first second" | "2.90 GHz in the first 30 s" | "3.30 GHz" |
| Power | "Not measured: no power sensor, and no derived power set up", or with derived power "{W} W, derived: {inputs}" (the average of the last two minutes) | "Not measured. The limit is 45 W" | "Not measured. Limits 25 W, then 15 W" | "{W} W, {sensor name}", "{W} W, Processors" (the average of the last two minutes) |
| Settling | "The slowest sensor, Water In, settled after 26 min." (the sensor's name follows the user's name) | "The package temperature settled after 7 min. The throttle counters stayed at 0." | "Settled after 4 min, once the second phase held steady." | "Settled after 10 min." |

When the test did not settle in time, "Settling" reads "Did not settle within {maximum} min" on any
machine.

Settled in M4b: "Highest all-core clock seen" reads "{clock} GHz, {duration} into the run" from the
moment the run recorded, where the prototype wrote a phrase for each machine; a single processor
limited by its clock reads "The processor runs at its highest all-core clock and stays cool, at
{T}. The cooling is not what limits it."

The last rows are, on A: "Water In (Motherboard) settled at" "40.1 °C", "Water Out (Motherboard)
settled at" "41.3 °C", "CPU VRM Temperature (Motherboard) settled at" "63.8 °C", "Memory modules
(temp1 × 4) settled at" "45.2 °C to 47.6 °C", "Composite (NVMe drive) settled at" "41.0 °C"; on B:
"Composite (NVMe drive) settled at" "36.1 °C", "temp2 (ACPI thermal zone) settled at" "31.2 °C",
"temp1 (Wi-Fi) settled at" "43.0 °C"; on C: "fan1 (Laptop) settled at" "4,600 RPM", "temp1 (Laptop)
settled at" "72.4 °C", "temp1 (ACPI thermal zone) settled at" "70.1 °C"; on D: "SYS_FAN1
(Motherboard) settled at" "2,100 RPM", "CPUTIN (Motherboard) settled at" "52.0 °C", "Tctl
(Processor 1) settled at" "69.6 °C". Not settled in time on A, the first reads "Water In
(Motherboard) at the end" "40.1 °C". Example with derived power on A: "162 W, derived: CPU VRM
Output Current (curr1) × CPU Core Voltage (in0)".

Settled in M4b, where the prototype listed a few sensors per machine: the other rows are every
temperature and fan with a value at the end, in the machine's order, but the package sensor's
device (the processor's own), the graphics cards (which the settling leaves out too) and fans that
stood still the whole run; sensors of one name on several devices of one title share a row titled
"{device title} ({sensor name} × {n})" with the range of their values. A device whose title several
devices share is numbered from 0, as the sensors page numbers them ("Processor 1"); the device
titles are those of the Sensors view.
"Sustained clock" under two power limits is the range of the mean clock over the last half of the
run, and the paragraph's first temperature the package's hottest in its first half minute. Limited
by power where the machine reports no power limit or no temperature limit, the paragraph reads
"The clock stays below its highest to keep within a power limit, with the temperature settled at
{T}, below its limit."

### Safety stops

A safety stop ends the run at once as aborted, with a short reason (in the verdict title) and a
sentence, and adds the event "Safety stop: {reason in lower case}". If the run already had an error
it stays failed and the sentence is appended to the verdict. Every safety stop applies while the run
prepares (takes its memory) as well as while it runs. (Main 2162-2163, 2294-2304)

- Temperature: every second while preparing or running, when a stop temperature is in force and the
  package temperature reaches it. Reason "Temperature Limit"; "The processor reached {T}, its own
  reported limit." or "The processor reached {T}, the limit set in Preferences." The {T} is stored
  as
  a number and shown in the current unit, for example "The processor reached 90.1 °C, the limit set
  in Preferences." The stop
  temperature is none when the preference is off, else the user's value, else the processor's
  reported limit.
- Battery (laptops, when "stop on battery" is on in Preferences): reason "Switched to Battery"; "The
  laptop switched to battery {duration} into the run."
- Memory (Memory and Processor and Memory, also while the memory is being taken): reason "Short of
  Memory"; "The system ran short of memory during the memory test: it started swapping."

A run is also aborted when it cannot go on, or when it reached its end with an engine that verified
nothing (architecture.md, "Nothing verified"). These are no safety stops: they log no "Safety stop"
event, and their verdict note is "Not a hardware fault: the test could not go on.", or "Not a pass:
the engine verified no result." for the last. Settled in M4b:

| Cause | Short reason | Sentence |
| --- | --- | --- |
| An engine could not be started | "Engine Not Started" | "The engine could not be started." |
| A guard died before its engine's end | "Supervisor Failed" | "The engine’s supervisor process failed." |
| The memory worker backed off | "Short of Memory" | "The memory test gave its memory back: the system ran short of memory." |
| The memory worker reported its end and did not exit | "Worker Did Not Exit" | "The memory worker reported its end but did not exit." |
| Nothing verified | "Nothing Verified" | "The test ran to its end, but its engine verified no result, so it proves nothing." |

### Notifications sent by a run

These are desktop notifications; the bubbles that show them are a tool of the prototype, which keeps
the three newest. (Main 2170-2178, 2284, 2442-2445, 527-538)

- At the end of a run, when the matching preference is on (safety stops have their own): title "Test
  Passed", "Test Failed: {n} Error(s)" (for example "Test Failed: 1 Error", "Test Failed: 3
  Errors"), "Test Stopped" or "Test Aborted: {reason}"; body "{run title}. {verdict sentence}";
  action "Show". A run that had an error before a safety stop is announced as failed, under the
  preference for the end of a run; only a run that ends as aborted is announced under the preference
  for safety stops.
- At the first error, when that preference is on: title "Error Found on Core {N}" or "Error Found";
  body "{short error text}. " plus "The test stops." (when the run stops at the first error), "The
  test goes on, to count every error." (memory), "The test continues, to find every failing core."
  (processor) or "The test continues." (an error reported by the kernel), for example "CPU 19 (core
  3): wrong result. The test continues, to find every failing core."; actions "Show" and, unless the
  run stops at the first error, "Stop Test".
- "Show" removes the notification, shows the window and the Test view. "Stop Test" does the same and
  opens the dialog "Stop the Test?"; it is disabled while the run is stopping.

### Prototype tools for this area (not part of the application)

The review panel simulates what a real machine would do. (Main 560-581, 2058-2063, 2100-2145,
2268-2311, 2508)

- "Inject Into the Running Test": "Wrong Result", "Worker Crash", "Worker Hang", "Diagnostic
  Failure", "Memory Error", "Error Reported by the Kernel", "Throttling for 14 s". They act only on
  a run in the running phase. An error is added at the current time on a running CPU; with "stop at
  the first error", or in a sequence of more than one step that stops when a step fails, the run
  ends
  at once as failed, with the sentence that it stopped at the first error. A
  memory error has 3 errors on one bit (14, 3 and 41 in turn) and a correct second read.
- "Safety Stops and Failures": "Reach the Temperature Limit", "Switch to Battery", "Run Short of
  Memory", "Freeze the Machine". The first three act on a run that is running or preparing; "Run
  Short of Memory" only in a memory step or while the memory is being taken. The switch "On Battery"
  of the group "Before the Start" also triggers the battery stop while a test is live. The freeze
  removes the run, stores it as interrupted (as failed if it had found an error; see the verdict
  card) and shows the notice about an unfinished test
  on the chooser.
- Hints these controls show in the panel, such as "Start a test first.", "Memory errors need a
  running memory test." or "Only machines B and C count throttling. On the others Cautes shows the
  clock against its peak, and names no cause.", are not application texts.
- The states 5 to 13, "Cooling test result" and "Cooling test, not settled in time" of the state
  list, the machine switch A to E and the speed switch ("1×", "10×", "60×", "600×") set up the cases
  described above. "Cooling test, not settled in time" always shows machine A: a passed Cooling test
  whose maximum time was set 6 min below the time A needs to settle, 20 min against 26.

#### Still differs from the decisions

- Rule 4: a past result does not show what applied during its run. The package card's limit
  sentence and bar, the graph's limit line and the row "Temperature stop" of "Parameters" read the
  temperature stop from the current preferences, and the power of the package card, the graph, the
  statistics and the cooling result reads the current derived power setup. (Main 1512, 1392, 1629,
  1531-1542, 1595, 1660)
- Rule 17: with "Stop the sequence" the first error ends the run at once, as "Stop at the first
  error" does, instead of letting the failing step run to its end; it applies only to a sequence of
  more than one step, and the verdict then says "The run stopped at the first error, after
  {duration}." (Main 2286, 1249)
- Rule 22: after "Stop at the first error" in Core by Core, the cores that had finished all their
  turns read "Passed" and those that had no turn yet "Not yet tested"; only cores part way through
  their rounds, and the CPUs of the other tests, read "No errors before the stop". (Main 1129-1140)
- Rule 34: the notification for an error reported by the kernel names no count: its body is "Kernel:
  {kind in lower case}. The test continues." (Main 2284, 1177)
- Rule 7: Ctrl+period opens "Stop the Test?" also while another dialog is open; the handler checks
  only that a run is live and not stopping. (Main 2383)
- Rule 41: in the cooling result the "Power" texts of B and C ("Not measured. The limit is 45 W",
  "Not measured. Limits 25 W, then 15 W") are drawn as values, not as placeholders. (Main 791, 823,
  1593-1598)
- Rule 5: the row "Memory modules (temp1 × 4) settled at" of A's cooling result is fixed text; it
  does not follow the user's names for the module sensors. (Main 755, 1597)

#### Open in the prototype

- Cooling test, not settled in time (A): the paragraph and the inferred note still describe a
  settled processor ("The processor sits at 90.2 °C …", "The temperature stopped rising at 90.2 °C
  …"), and the rows "… at the end" show the values the settled run has, while the warning note says
  the temperatures did not settle. (Main 752-755, 1590-1597)
- On a finished run a pinned sensor without a value reads "No value right now", although the column
  shows the highest value of the run. (Main 1608) The application reads "Not recorded for this run"
  there (settled in M6b).

## The Sensors and Hardware views

### Sensors view, Hardware view and the Derived Power dialog

This part covers two of the four views of the main window ("Sensors" and "Hardware"), the dialog
titled "Derived Power", and every place from which that dialog is reached. Both views are built from
the description of the machine the application runs on. The prototype simulates five machines, A to
E, chosen in its review controls; the review controls, the machine chooser and the switches "Derived
Power Set Up" and "On Battery" are tools of the prototype and are not part of the application.

### Common elements of both views

#### Header bar buttons

- In the Sensors view, and only when the machine has at least one sensor, the header bar has two
  buttons at its start:
  - A GtkButton with the icon view-refresh and the tooltip "Reset Minimum, Average and Maximum". It
    restarts the statistics of the shown machine from now and shows the toast "Statistics reset".
  - A GtkToggleButton, off by default. Off: icon view-conceal, tooltip "Show Hidden Sensors". On:
    icon view-reveal, tooltip "Hide Hidden Sensors".
- In the Hardware view the header bar has one GtkButton at its start, with the icon edit-copy and
  the tooltip "Copy as Text".
- The main menu (tooltip "Main Menu") has, in every view, the item "Copy Hardware Information" with
  the accelerator Shift+Ctrl+C.
- The toggle "Show Hidden Sensors" is one setting for the whole window: the prototype does not keep
  it per machine, whereas the reset of the statistics is kept per machine.
- The view switcher lists the views as "Test", "Sensors" (icon cautes-thermometer), "Hardware" (icon
  computer) and "History". Alt+2 shows the Sensors view and Alt+3 the Hardware view.

(Main 2376, 2381, 2391-2401)

#### Banner while a test runs

While a run is in progress and the shown view is not the Test view, an AdwBanner is shown under the
header bar, so it appears in the Sensors and Hardware views (and in History).

- Title pattern: "{run title} is running, {elapsed}" followed by ", no errors so far" when no error
  was found, or ": {n} error found" for one error, or ": {n} errors found" for more.
- {run title} is the title of the test or the name of the sequence. {elapsed} is written in the one
  duration format of the prototype (see "Number formats"), the same as everywhere else: "{s} s"
  below
  one minute, "{m} min" or "{m} min {ss} s" below one hour, then "{h} h" or "{h} h {mm} min".
- Example: "All Cores is running, 12 min 05 s, no errors so far"; with errors, "All Cores is
  running, 12 min 05 s: 1 error found".
- Button label: "Show". It switches to the Test view.

(Main 631-640, 2408)

#### Number formats

- Temperature: one decimal and the unit, "52.0 °C", or "125.6 °F" when the preference for the unit
  is Fahrenheit. A missing temperature is "—".
- Rounded temperature (core boxes of the map, axis labels of graphs): integer and a degree sign,
  "52°".
- Fan: integer with the thousands grouped by a comma, and " RPM": "830 RPM", "1,248 RPM".
- Voltage: three decimals and " V", "1.387 V".
- Current: one decimal and " A", "8.9 A".
- Power: one decimal and " W", "12.3 W".
- Clock in the map: gigahertz with two decimals and no unit, "3.70". Where the machine exposes no
  clock (E) the cells of the Sensors view carry no value at all.
- Memory sizes: one decimal below 100 and none from 100 up, with " GiB": "64.0 GiB", "256 GiB".
- Duration (used in "… ago" and in the banner): there is one style, rounded to the nearest unit it
  shows. From one hour up it is rounded to the minute and reads "{h} h", followed by " {mm} min"
  (two digits) when the minutes are not zero: "1 h", "2 h 07 min". Below one hour it reads "{m}
  min",
  followed by " {ss} s" (two digits) when the seconds are not zero: "12 min", "12 min 05 s". Below
  one minute it reads "{s} s".
- A value that cannot be read is written as a phrase that says why and drawn in the placeholder
  style
  (.gs-placeholder): dimmed text in the normal font, normal weight, not italic and not monospace,
  never
  in the look of a value. In a property row only the value is dimmed.

(Main 628-659; gst.css 271-275)

### Sensors view

The view shows what the sensors report now, their statistics, and lets the user rename, hide and pin
sensors. It uses the full content width. Its content, in order:

1. The empty state, only on a machine without sensors.
2. The card of pinned sensors, only when at least one sensor is pinned.
3. A hint about pinning, only when the machine has sensors and none is pinned.
4. The Processor card, always.
5. Only when the machine has sensors: the caption about the statistics, the caption about hidden
   sensors, then one group per device.

(Main 75-144, 1960-1991)

Until the machine is read and the first sample of its sensors has come, the view is the status page
"Reading the Sensors" ("Loading").

#### Empty state

When the machine has no sensor at all (machine E), an AdwStatusPage in its compact form is shown
first: icon cautes-thermometer (a thermometer), title "No Sensors on This Machine", description "The
system exposes no temperature, fan, voltage or power sensor here, which is usual in a virtual
machine. Tests still run, and still check every result. If this machine should have sensors, a
support report helps find out why it shows none." Its child is a pill button, "Save Support
Report…", which opens the dialog of "Support report". The Processor card still follows it. The
two header bar buttons, the captions, the pin hint and the groups are absent.

(Main 77-79, 2399)

#### Pinned sensors card

A card with the accessible label "Pinned sensors" that holds one graph (the custom graph element, a
GtkDrawingArea or similar).

- Heading: "Pinned Sensors", with the range switch beside it (above it in a narrow window): the
  same control as the run graph's, with the choices "5 Minutes", "30 Minutes" and "1 Hour" and the
  accessible label "Time shown". "5 Minutes" is the default. One choice covers every panel, and
  Cautes remembers it (the GSettings key `pinned-sensors-range`). The small graphs of the sensor
  rows stay at 5 minutes, and the run graph is unchanged.
- One panel per pinned sensor, in the order they were pinned, all on one time axis that covers the
  range chosen. The derived power is included only while it is set up. On "5 Minutes" a point is a
  sample, one a second; on "30 Minutes" and "1 Hour" a point is the average of 10 s of samples,
  and the line goes through the averages.
- Cautes keeps history only while it is open. The time of the range before Cautes started is hatched
  across all panels and labelled "Not recorded: Cautes was not open" (where it is wide enough for
  the label), with a dashed edge where the recording began, and the lines start there; it is never
  drawn as a flat line. A sensor pinned late shows everything Cautes recorded since it started.
- Panel title: "{sensor name} · {device title}", for example "Water In · Motherboard"; for the
  derived power only the name, "Derived power". The sensor name is the user's name when the sensor
  is renamed. A title too long for the width of the graph is cut and ends with "…".
- Each panel has a frame on its four sides, as in the graph of a run, one line and two labels on
  its value axis, the top and the bottom of the range.
  Label formats: temperature "40°"; fan with grouped thousands and the unit, "800 RPM", "3,000 RPM";
  voltage with two decimals, "1.39 V"; current without decimals, "9 A"; power "12 W". The top of the
  range is rounded up to a step of 5 for temperatures, 100 for fans, 0.05 for voltages and 20 for
  current and power, after a margin of three tenths of a step is added above the highest value.
  For temperatures and voltages the bottom is rounded down the same way, after the same margin below
  the lowest value (values from 36.8 to 37.2 °C give the labels "40°" and "35°"). For fans, currents
  and power the bottom is always zero ("0 RPM", "0 A", "0 W").
- A pinned sensor that has no value shows the text "This sensor has no value right now" inside its
  panel instead of a line. A panel whose samples are all missing shows "No value in this time".
- Time axis labels, from right to left: on "5 Minutes" "now", "−1 min" to "−5 min"; on "30
  Minutes" "now", "−5 min" to "−30 min" (in a narrow window "now", "−10 min", "−20 min", "−30
  min"); on "1 Hour" "now", "−10 min" to "−50 min", "−1 h" (narrow: "now", "−20 min", "−40 min",
  "−1 h").
- Pointing at the graph shows a vertical line and a readout: title "Now" or "{long duration} ago",
  then one row per panel that draws a line, with the sensor name and its value (temperatures with
  one decimal and unit, the others as on the axis). A missing value reads "No value" in the
  placeholder style. A panel that shows "This sensor has no value right now" has no row.
- On "30 Minutes" and "1 Hour" the readout's title is approximate, "About 2 min ago"; each row
  gives the lowest and the highest value of the 10 s, "36.8 °C to 37.1 °C" (one value where they
  are equal), and a note under the rows reads "Lowest to highest in these 10 s". Over the time
  Cautes was not open each row reads "Not recorded" in the placeholder style and the note "Cautes
  was not open".
- Caption under the graph, its sentences in this order: the range ("The last 5 minutes.", "The
  last 30 minutes.", "The last hour."); when part of the range is not recorded, "Cautes has been
  open for {duration}, so the first {missing} is not recorded: Cautes keeps history only while it is
  open." ("so the rest is not recorded" while Cautes has been open less than a minute); on the
  longer ranges, "Each point is the average of 10 s; the readout gives the lowest and highest.";
  then "Pinned sensors also appear in the live view of a test."
- Accessible label of the drawing: "Pinned sensors over the last 5 minutes" ("the last 30
  minutes", "the last hour"), followed by ", recorded for the last {duration}" when part of the
  range is not recorded.

(Main 80-82, 1288-1293, 1295-1365, 1378-1383, 1980-1988; Graph.dc.html, readout 65-70)

#### Hint when nothing is pinned

A dimmed line with the icon view-pin and the text "Pin a sensor to graph it here and to keep it in
view while a test runs." It is shown when the machine has sensors and no pinned sensor remains
(machine D by default).

(Main 83-85, 1981)

#### Processor card

A card with the accessible label "Processor" and the heading "Processor". Content in order:

1. The CPU map (custom element, see "Structure card" for its anatomy) with these settings: no state
   shapes, every cell is a plain idle cell; the value of each cell is the clock of that logical CPU
   in GHz with two decimals, and empty when the machine exposes no clocks (E); preference ranks are
   neither drawn nor given in tooltips in this view; where the machine has a temperature per core (B
   and C) the core box shows it as a rounded temperature, "40°".
   - Note under the map: "Clock of every logical CPU in GHz." on A and D; "Clock of every logical
     CPU in GHz, temperature per core." on B and C; "This machine exposes no clock information." on
     E.
   - Tooltip of a core box: "Core {n}" plus ", performance core" or ", efficiency core" where cores
     have kinds, plus ", {temperature with one decimal}" where known. Example on B: "Core 0,
     performance core, 39.5 °C".
   - Tooltip and accessible label of a cell: "CPU {n} · Core {n}" plus ", first thread" or ", second
     thread" when the core has two threads. In the small form of the map (D, see "Structure card"),
     where the cells show no value, the tooltip ends with " · {clock} GHz", for example "CPU 64 ·
     Core 0, second thread · {clock} GHz".
2. A two-column list of facts (label dimmed, value beside it; in a narrow window the value goes
   under its label). A value that says why something cannot be read is in the placeholder style.
   Rows, in order:
   - "Frequency driver": the driver name, or "Not exposed in this virtual machine" (placeholder).
   - "Power mode", only while the system's power saver is on: "Power Saver". The prototype named
     every mode ("Balanced", "Performance"); the application cannot. In the Flatpak the one thing
     it can read is whether power saving is on, from the power profile monitor through the portal:
     `power-profiles-daemon` is on the system bus, which the sandbox does not reach, and the
     firmware's platform profile is absent from the machines checked (architecture.md, "Power
     saver"). In the demo the row appears while the review switch "Power Saver Mode" is on.
   - "Battery", laptops only. On mains power: "Charging, {n} % · on mains power", "Not charging, {n}
     % · on mains power" or "Full · on mains power"; on battery: "Discharging, {n} %". B reads
     "Charging, 84 % · on mains power", C "Not charging, 80 % · on mains power"; with the review
     switch "On Battery" on, B reads "Discharging, 71 %" and C "Discharging, 78 %". No machine shows
     "Full".
   - "Throttling", only where the processor counts throttle events: "0 events since boot, package
     and every core".
   - "Machine checks": "0 since boot", or "Not counted on this machine" (placeholder).
   - "Memory errors": "0 since boot" where the machine reports memory errors to the system,
     otherwise "Not reported by this machine" (placeholder).
3. The row that offers the derived power, separated by a line. It is shown only when a derived power
   can be set up on this machine and none is set up (see "When the setup is offered"). Content:
   heading "Power: Not Measured"; caption "This machine has no power sensor. If you know which
   current and voltage sensors belong to the processor’s regulator, Cautes can show their product.";
   a GtkButton "Set Up…" that opens the Derived Power dialog. Once a derived power is set up the row
   disappears; the power is then the first group of the sensor list. On a machine with a real power
   sensor (D) the row is never shown; that sensor is in the sensor list like any other.

Per machine: A shows "amd-pstate-epp", "0 since boot", "Not reported by this machine", and the
power row. B shows "intel_pstate", the Battery and Throttling rows, "0 since boot", "0 since boot".
C is like B except "Memory errors" reads "Not reported by this machine". D shows "acpi-cpufreq",
"Not counted on this machine" (its recording has no machine-check row in `/proc/interrupts`) and
"0 since boot". E shows "Not exposed in this virtual machine", "Not counted on this
machine" and "Not reported by this machine", all three in the placeholder style.

(Main 86-96, 577, 899-904, 1261-1283, 1761, 1962-1969)

#### Captions above the groups

- Statistics caption: "Minimum, average and maximum since Cautes started, {duration} ago.", for
  example "Minimum, average and maximum since Cautes started, 12 min 05 s ago." The statistics then
  cover the whole session of Cautes. After a reset it reads "Minimum, average and maximum since you
  reset them, {duration} ago.", for example "Minimum, average and maximum since you reset them, 2
  min ago." The reset is kept per machine.
- Hidden caption, shown only while at least one sensor is hidden and the header toggle is off: "1
  sensor is hidden. Show it with the button in the header bar." for one, "{n} sensors are hidden.
  Show them with the button in the header bar." for more.

(Main 98-99, 1940, 1970-1971, 1989, 2369)

#### Groups of sensors by device

There is one group per sensor device, in the order the system lists them. A group with no visible
sensor is not shown. Each group has the title of its device as accessible label.

- Group header: the device title as a heading, and beside it a dimmed, ellipsized caption "{driver
  identifier} · {n} values" ("· 1 value" for one). The count is the number of all sensors of the
  device, including hidden ones and fans at zero. Example: "Motherboard" with
  "asus_wmi_sensors-virtual-0 · 32 values".
- While a derived power is set up (and not hidden), a group "Derived" with the caption "Set up by
  you · 1 value" comes first; it holds the single sensor "Derived power".
- Under the header, a table in a card: a boxed GtkListBox whose rows line up in columns, one size
  group a column (a GtkColumnView in the prototype's notes; the rows are few and their values are
  set in place every second, so no list model is needed). Column headers: "Sensor", "Now",
  "Minimum", "Average", "Maximum", "Limit", and a last column without a header for the actions. All
  value columns are right aligned and monospace; minimum, average, maximum and limit are dimmed.

(Main 100-104, 1972-1979)

#### A sensor row

- Name: the user's name if renamed, otherwise the driver's label, otherwise the name of the input
  ("temp1", "fan1", "in0", "curr1").
- Subtitle, a dimmed ellipsized caption made of parts joined with " · ", in this order:
  - "Renamed from “{driver label or input name}”", only when renamed;
  - the input name, followed by " · {device address}" where one device title covers several chips
    (the memory modules of A: "temp1 · jc42-i2c-0-18"); for the derived power this part is "{current
    input} × {voltage input}" instead;
  - "no label from the driver", only when the driver gives no label and the sensor is not renamed;
  - "limit {raw value} discarded", only when the sensor reports an implausible limit. The raw value
    is a temperature in the format of the unit preference, one decimal: "0.0 °C", or "32.0 °F".
  - Examples: "temp7"; "temp1 · jc42-i2c-0-18 · no label from the driver · limit 0.0 °C discarded";
    "Renamed from “Water In” · temp7".
- "Now": the current value in the format of its kind. A sensor that is present but reports nothing
  shows "No value right now" in the placeholder style, with the tooltip "The sensor is present but
  reports nothing right now".
- "Minimum", "Average", "Maximum": statistics since Cautes started or since the last reset, same
  format. For a sensor without a value the three cells are empty.
- "Limit": the limit the sensor reports, in the format of the value, with the tooltip "Reported by
  the sensor". Without a limit the cell reads "None" in the placeholder style, with the tooltip "The
  sensor reports no limit". When the reported limit was discarded the cell reads "Discarded" in the
  placeholder style, with the tooltip "The sensor reports {raw value}: discarded as implausible" (A:
  "0.0 °C" for the four memory modules, "65261.8 °C" for "Sensor 1" and "Sensor 2" of the NVMe
  drive).
- Actions, two flat buttons:
  - A GtkToggleButton with the icon view-pin, active when the sensor is pinned. Tooltip "Pin: graph
    it here and in the live view of a test" when not pinned, "Unpin" when pinned. A pinned row has a
    faint accent tint.
  - A GtkMenuButton with the icon view-more and the tooltip "Sensor Menu" (see "Per-row menu").
- A hidden sensor that is shown because the header toggle is on is drawn at reduced opacity.
- Narrow window: only "Sensor", "Now" and the actions remain as columns. A third caption line under
  the name carries the rest: "Min {minimum} · max {maximum}" plus " · limit {limit}" when the sensor
  has a limit that was not discarded, for example "Min 43.8 °C · max 44.2 °C · limit 105.0 °C". For
  a sensor without a value the line is empty, or, when it has a limit, only " · limit {limit}" (the
  prototype keeps the leading separator; no simulated sensor is in that state).

(Main 105-117, 1938-1958; gst.css 255-256, 272-273, 289-296)

#### Fans at zero

Fan inputs that read 0 are taken out of the table of their device and summarized in one last row:

- Text "{n} fan inputs read 0 RPM" ("1 fan input reads 0 RPM" for one), caption "Nothing is
  connected to them, or the fan is stopped.", and a GtkButton "Show".
- "Show" appends those fans as ordinary rows below and the button becomes "Hide". Each reads "0 RPM"
  in every value column and "None" as limit, and has the same tooltips, the same third line in a
  narrow window ("Min 0 RPM · max 0 RPM"), pin toggle and menu as any other row. The choice is kept
  per device and starts closed.
- The count {n} and the rows behind "Show" leave out hidden fan inputs unless "Show Hidden Sensors"
  is on (A with "CPU Fan" hidden: "5 fan inputs read 0 RPM"). The summary row is absent when no fan
  input at zero is visible.
- Cases: A, Motherboard, 6 inputs ("CPU Fan", "CPU Optional Fan", "Chassis Fan 2", "Chassis Fan 3",
  "AIO Pump", "Water Flow"); D, Motherboard, 1 input ("SYS_FAN3").

(Main 119-138, 695, 1973-1977)

#### Per-row menu, renaming, hiding, pinning

The menu has up to three sections:

1. "Rename…" and "Hide" (the latter reads "Show" for a hidden sensor).
2. "Restore Name", only when the sensor is renamed. It removes the user's name at once.
3. Only on the derived power: "Change Inputs…", which opens the Derived Power dialog, and "Remove",
   which turns the derived power off and shows the toast "Derived power turned off".

Renaming opens an AdwAlertDialog:

- Heading "Rename Sensor".
- Body for a normal sensor: "The driver calls it “{driver label or input name}” ({input name} of
  {device title in lower case}). The new name is used everywhere in Cautes. Leave it empty to
  restore the driver’s name." Example: "The driver calls it “Water In” (temp7 of motherboard). …".
- Body for the derived power: "Derived from {current input} × {voltage input}. The new name is used
  everywhere in Cautes. Leave it empty to restore “Derived power”."
- A text entry with the accessible label "Sensor name", filled with the current name. Enter in the
  entry acts as "Rename".
- Responses "Cancel" (also the close response) and "Rename" (suggested, default). The name is
  trimmed; an empty name restores the original, and so does a name equal to the driver's label (or,
  without a label, to the input name): such a name does not count as a rename.

A sensor whose identity two hwmon devices share (a driver that registers two devices under one
parent) cannot be told apart from the other: its row offers no menu items and no pin toggle, and
the row's tooltip reads "Two devices of this driver give this sensor the same name, so Cautes cannot
rename, hide or pin it". A name, a hidden state or a pin saved while the identity was unique
applies to neither row and is kept.

Hiding removes the row and shows the toast "Sensor hidden" with the action "Undo". Hiding a pinned
sensor also unpins it, and the toast then reads "Sensor hidden and unpinned". "Undo" shows the
sensor
again and, if it was pinned, pins it again (at the end of the pinned list). Hidden sensors come
back,
dimmed, while the header toggle "Show Hidden Sensors" is on; their menu then offers "Show", which
shows no toast and does not pin. While the toggle is on, "Hide" leaves the row in place, dimmed,
still unpins it, and still shows the toast.

Pinning adds the sensor at the end of the pinned list of this machine; activating the toggle of a
pinned sensor removes it from the list. Neither shows a toast. Pinned sensors are graphed in the
pinned card of this view, get their own panel in the graph of a run (the first three, the derived
power and a real power sensor excepted because power has its own panel), are listed in the "Pinned
Sensors" card of a run, and are part of the statistics of a result. Default pins in the prototype: A
"Water In" and
"CPU VRM Temperature"; B "Composite" of the NVMe drive; C "fan1" of the device "Laptop"; D and E
none.

The "Pinned Sensors" card of a run (RunView) is a strip of rows, shown on every machine with
sensors: heading "Pinned Sensors" with the caption "Last 5 minutes" during a run and "Whole run ·
highest value" in a result; per pinned sensor the name, the device title as caption, a sparkline (a
single thin line in the accent colour over that time, scaled between its own minimum and maximum),
and the value (current during a run, highest in a result; "No value right now" in the placeholder
style for a sensor without one). With no pin it shows "Pin sensors in the Sensors view to keep them
in view here."

Preferences, page "Data", group "Sensors", has the button row "Reset Names, Hidden Sensors and
Pins"; it shows the toast "Sensor names, hidden sensors and pins reset".

(Main 361-368, 1402, 1600-1609, 1650, 1954-1957, 2344, 2354-2370; RunView 137-147; Main 449-453)

#### Sensors of each machine

- A: "Processor" (k10temp-pci-00c3): "Tctl", "Tccd1", "Tccd2", no limits. "Motherboard"
  (asus_wmi_sensors-virtual-0, 32 values): 9 fan inputs of which 6 read zero; 14 voltages, two of
  them both labelled "CPU Core Voltage" (in0 and in11, told apart only by the subtitle); 8
  temperatures, of which only "CPU VRM Temperature" has a limit ("105.0 °C"); one current, "CPU VRM
  Output Current". "Memory modules" (caption "jc42 · 4 devices · 4 values"): four unlabelled "temp1"
  with a device address and a discarded limit ("0.0 °C"). "Graphics card" (amdgpu-pci-0b00): "edge"
  (limit
  100.0 °C), "junction" (110.0 °C), "mem" (100.0 °C), an unlabelled "fan1". "NVMe drive"
  (nvme-pci-0100): "Composite" (limit 84.8 °C), "Sensor 1" and "Sensor 2" with discarded limits.
  "Network chip" (r8169_0_2400:00-mdio-0): unlabelled "temp1", limit 120.0 °C. "Wi-Fi"
  (iwlwifi_1-virtual-0): unlabelled "temp1" with "No value".
- B: "Processor" (coretemp-isa-0000, 15 values): "Package id 0" and one per core, "Core 0", "Core
  4", "Core 8", "Core 12", "Core 16", "Core 20", "Core 24" to "Core 31", all with the limit "100.0
  °C". "NVMe drive" (nvme-pci-0400): "Composite" (82.8 °C), "Sensor 1", "Sensor 2". "ACPI thermal
  zone" (acpitz-acpi-0): unlabelled "temp1", "temp2". "Wi-Fi": unlabelled "temp1". "Battery"
  (BAT0-acpi-0): unlabelled "in0" and "curr1"; "curr1" reads "0.0 A" on mains power and from about
  1.4 A up while the prototype's switch "On Battery" is on (the same on C). No fan.
- C: "Processor" (coretemp-isa-0000): "Package id 0", "Core 0", "Core 1", limit 100.0 °C. "Laptop"
  (thinkpad-isa-0000): unlabelled "fan1", "temp1" to "temp4". "ACPI thermal zone": "temp1", "temp2".
  "Wi-Fi": "temp1". "Battery": "in0", "curr1".
- D: "Processor 0" (k10temp-pci-00c3): "Tctl". "Processor 1" (k10temp-pci-00cb): "Tctl". "Power
  meter" (acpi_power_meter-acpi-0, 1 value): "Processors" (power1), a real power sensor that reads
  from about 118 W at idle to about 452 W under load. "Motherboard" (nct6779-isa-0290, 5 values):
  "SYS_FAN1", "SYS_FAN2", "SYS_FAN3" at zero, "SYSTIN", "CPUTIN". No limits.
- E: no devices.

(Main 720-749, 778-786, 810-818, 840-846, 872, 1097)

### Derived power

Cautes never computes power by itself. Where the machine has no real power sensor, the user may name
one current sensor and one voltage sensor of the board; their product is then shown as power, tagged
"Derived", and becomes a sensor of its own,
named "Derived power", in a group "Derived". The setting is kept per machine.

#### When the setup is offered

The setup is offered when the machine has no real power sensor and has at least one candidate
current sensor and one candidate voltage sensor. Candidates are all current and all voltage sensors
except those of a power supply (the battery, a USB-C charger) and of a graphics card (the prototype
recognises the battery by its device, and also leaves out sensors it simulates specially, which
among currents and voltages is only the battery's current; Cautes recognises a supply's sensors as
those of a hwmon device at or below a power supply's directory, and a graphics card by its driver,
as for a power sensor). The battery sentence below is said where there is no candidate and the
machine has a battery.
When it is not offered, the reason is one of three sentences:

- The machine has a real power sensor: "This machine measures power: {sensor name}.", where the name
  follows a rename; on D "This machine measures power: Processors."
- Otherwise, the machine has a battery device: "The only current and voltage sensors are the
  battery’s: their
  product is the whole laptop’s power while it discharges, never the processor’s."
- Otherwise: "This machine has no current or voltage sensor."

Cases: A can set it up (1 current, 14 voltages). B and C cannot, with the battery sentence. D
cannot,
with the sentence about its power sensor. E cannot, with the last sentence. Only D has a real power
sensor.

(Main 1100-1113)

#### Places where the setup is offered

1. Sensors view, Processor card: the row "Power: Not Measured" with the button "Set Up…", as
   described above. Absent when not offered and when already set up.
2. The package card of a run, statistic "Power" (RunView). Not set up: value "Not measured" in the
   placeholder style; caption is the machine's sentence (A "This machine has no power sensor."; B
   "This laptop reports its power limit (45 W), not what it draws."; C "This laptop reports its
   power limits (25 W, then 15 W), not what it draws."; E "No sensors on this machine."), followed,
   only when the setup is offered, by " A current and a voltage sensor of the board can give a
   derived value." and a button "Set Up Derived Power…". Set up: value "{watts, rounded} W" with the
   tag "Derived" beside the word "Power"; caption "{current input} × {voltage input}", prefixed with
   "{user's name}: " when the derived sensor is renamed and suffixed with ", average" in a result;
   button "Change…". With a real power sensor (D): value "{watts, rounded} W" (the mean over the run
   in a result), no tag, caption "{sensor name} · {device title}", "Processors · Power meter",
   suffixed with ", average" in a result, and no button.
3. Preferences, page "Data", group "Sensors", AdwActionRow "Derived Power". Subtitle: "On: {current
   input} × {voltage input}" when set up; "Off. Choose a current and a voltage sensor to show their
   product as power." when offered and not set up; "Not available. {reason sentence}" when not
   offered, on D "Not available. This machine measures power: Processors." A suffix GtkButton, "Set
   Up…" or "Change…" when set up, exists only when the setup is
   offered.

Every button that opens the dialog shows a spinner in place of its label while the machine is read
for it, as "Loading" says (settled after M6a).
4. The menu of the "Derived power" row in the Sensors view: "Change Inputs…" and "Remove".
5. Prototype only: the review control "Derived Power Set Up" in the group "Machine Data" switches
   the state on and off without the dialog; it is disabled where the setup is not offered.

Once set up, power also appears as the panel "Power · derived" in the graph of a run (line named
"Derived power", caption starting "Derived power: {inputs}. "), as a row of the result statistics,
and in the cooling result as "{watts} W, derived: {inputs}". A real power sensor (D) appears instead
as the panel "Power · {sensor name}" ("Power · Processors", line named "Processors"), as a row of
the
result statistics like any sensor, and in the cooling result as "{watts} W, {sensor name}". Without
either, the graph panel "Power" says "Not measured: no power sensor, and no derived power set up"
where the setup is offered and "Not measured on this machine" elsewhere, and the cooling result of a
machine without a power text of its own (A) says "Not measured: no power sensor, and no derived
power set up" in the placeholder style.

(Main 90-95, 449-452, 552, 1399-1402, 1418, 1529-1543, 1593-1597, 1650, 1658-1660, 2483-2487;
RunView 131-132)

#### How an input is named

"{sensor name} ({input name})" when the driver labels the sensor or the user renamed it, for example
"CPU Core Voltage (in0)"; otherwise "{input name} of {device title in lower case}", for example
"fan1 of graphics card". The pair is written "{current input} × {voltage input}", for example "CPU
VRM Output Current (curr1) × CPU Core Voltage (in0)".

(Main 1112-1113)

#### The dialog

An AdwDialog titled "Derived Power" with a header bar and a content width of 560 pixels. Content in
order:

1. Body text: "Cautes can’t tell which board sensors belong to the processor’s voltage regulator, so
   it never computes power by itself. If you know them, choose a current and a voltage: Cautes shows
   their product as power, tagged Derived, wherever power appears."
2. A boxed list with three rows:
   - AdwComboRow "Current". One item per candidate current sensor, written "{input as named above} ·
     {current value}", for example "CPU VRM Output Current (curr1) · 8.9 A".
   - AdwComboRow "Voltage", with search enabled. One item per candidate voltage sensor, for example
     "CPU Core Voltage (in0) · 1.387 V". On A the 14 items are in0 to in13 in the order of the
     device; two of them carry the same label and differ only by the input name, "CPU Core Voltage
     (in0) · 1.387 V" and "CPU Core Voltage (in11) · 1.376 V".
   - A read-only property row "Derived power now" with a numeric value: "{product, one decimal} W =
     {current, one decimal} A × {voltage, three decimals} V" (two spaces on each side of the equals
     sign), for example "12.3 W = 8.9 A × 1.387 V". It is "—" when either value is missing. The
     items and this row follow the sensors, once a second.
3. A dimmed note with the icon dialog-information: "Check the value against what you expect: a wrong
   pair still gives a number that looks plausible."
4. Buttons at the end, right aligned: "Turn Off", only when a derived power is already set up on
   this machine, then "Use This Pair" (suggested).

States and behaviour:

- Opening it without a setup preselects the first current and the first voltage candidate (on
  machine A the prototype preselects "CPU VRM Output Current" and the first "CPU Core Voltage",
  in0). "Turn Off" is absent.
- Opening it with a setup preselects the saved pair and shows "Turn Off".
- "Use This Pair" saves the pair, closes the dialog and shows the toast "Derived power set up", also
  when it replaces an earlier pair.
- When the dialog opens, a saved input that no longer exists is replaced by the first candidate of
  its kind.
- "Turn Off" removes the setup, closes the dialog and shows the toast "Derived power turned off".
- Closing the dialog any other way changes nothing.
- The dialog cannot be opened where the setup is not offered.

(Main 400-417, 1992-2003, 2348-2350)

#### The derived sensor in the Sensors view

Group "Derived", caption "Set up by you · 1 value", one row: name "Derived power" (or the user's
name, with "Renamed from “Derived power”" first in the subtitle), subtitle "{current input} ×
{voltage input}", values in watts with one decimal, limit "None" in the placeholder style with the
tooltip "The sensor reports no limit". It can be renamed, hidden and pinned like any sensor; a pin
on it is ignored while the
derived power is off. In a narrow window its third line reads "Min {minimum} · max {maximum}" in
watts. Turning the derived power off keeps the name, the hidden state and the pin of this sensor,
and they apply again when a pair is set up later; only "Reset Names, Hidden Sensors and Pins" clears
them.

(Main 878, 1944, 1979-1980, 2350, 2370)

### Hardware view

The view describes the machine in read-only rows and can copy a summary as text. Its content is a
centred column narrower than the Sensors view. It has no empty state; a value that cannot be read is
replaced, in the place of the value, by a phrase that says why, drawn in the placeholder style (the
value of the row dimmed, normal weight). Rows called "property row" below are
AdwActionRow with the property style (label small above, value below). Content in order: group
"Processor", card "Structure", group "Instruction Sets", group "Memory", then the card "Slots" and
the group "Modules" (or one note when the firmware describes no slots), group "Machine", and the
button "Copy as Text". Until the machine and its engines are read, the view is the status page
"Reading the Hardware" ("Loading").

(Main 146-197, 2004-2041; gst.css 274-275)

#### Group "Processor"

An AdwPreferencesGroup titled "Processor" with these property rows:

| Label | Value | When it cannot be read |
| --- | --- | --- |
| "Name" | The model name, "AMD Ryzen 9 5950X 16-Core Processor" |  |
| "Vendor and model" | "{vendor} · Family {f}, model {m}, stepping {s}", "AuthenticAMD · Family 25, model 33, stepping 0" |  |
| "Packages, cores and threads" | "1 package, 16 cores, 32 threads"; "2 packages, 64 cores, 128 threads" |  |
| "Kinds of cores" | "One kind of core" (A, C, D, E); "6 performance cores (2 threads each), 8 efficiency cores" (B) |  |
| "Clock range, {kind in lower case}", one row per kind of core | "{low} to {high} GHz". A: "Clock range, all cores" = "0.58 to 5.09 GHz". B: "Clock range, performance cores" = "0.40 to 4.80 GHz" and "Clock range, efficiency cores" = "0.40 to 3.70 GHz". C: "0.40 to 3.40 GHz". D: "1.50 to 3.70 GHz" | A single row "Clock range" = "Not exposed in this virtual machine" (E) |
| "Preference ranking of the cores" | A: "From 236 (cores 0 and 3) down to 166". B: "Performance cores first (70 to 66), efficiency cores 41" | "The system does not rank these cores" (C, D, E) |
| "Microcode" | "0x0a201210" (A), "0x4123" (B), "0xf0" (C), "0x0a0011d5" (D) | "Not exposed in this virtual machine" (E) |
| "Frequency driver and power mode" | "{driver}", followed by " · Power Saver" while the system's power saver is on (rule 40; in the demo, while the review switch "Power Saver Mode" is on): "amd-pstate-epp" (A), "intel_pstate" (B, C), "acpi-cpufreq" (D) | "Not exposed in this virtual machine" (E) |
| "Configured power limits" | "Long term 45 W" (B); "15 W long term, 25 W for the first 28 s" (C) | "Not readable on AMD processors" (A, D); "Not available in this virtual machine" (E) |
| "Test variant on this processor" | "AVX2 workers" (A to D); without AVX2: "SSE2 workers. The diagnostic test needs AVX2." (E) |  |

The phrases of the last column are in the placeholder style.

(Main 149-151, 1761, 2004, 2008-2011)

#### Card "Structure"

A card with the accessible label "Structure of the processor", the heading "Structure" and the
caption "Packages, groups of cores sharing a cache, cores and their threads". It holds the CPU map
without values and without state shapes.

Anatomy of the map (custom element; a grid of cells, or a GtkGridView per group):

- Package: a bordered box with a header "{package title}" and a dimmed subtitle, drawn only when the
  machine has more than one package (D: "Package 0" and "Package 1", each "4 core complexes").
- Group of cores sharing a cache: a tinted box with a header, title and dimmed subtitle. A: "Core
  complex 1" and "Core complex 2", each "L3 32 MiB shared · L2 512 KiB per core", 8 cores each. B:
  "Performance cores" with "L2 1.25 MiB per core" (6 cores), "Efficiency cluster 1" and "Efficiency
  cluster 2", each "L2 2 MiB shared" (4 cores each). C: "All cores" with "L3 4 MiB shared · L2 256
  KiB per core". D: "Core complex 1" to "Core complex 8", each "L3 32 MiB shared · L2 512 KiB per
  core" (settled in M4a, as in the Run view), 8 cores each. E: "Virtual processors" with "Cache
  layout not exposed".
- Core: a box with a header line and one cell per logical CPU below it. The header has the bold name
  "Core {n}" (B numbers its cores 0, 4, 8, 12, 16, 20 and 24 to 31), a small badge "P" or "E" where
  cores have kinds, and here the preference rank where the system ranks cores, with the marks of
  the Run view's map: the number dimmed, "★" in the accent colour before the best core of each
  group and "●" dimmed before the second best (A: "★236" on cores 0 and 3, "●231" on core 5 in core
  complex 1; B "★70" on the best performance core and no mark in the efficiency clusters).
- Cell: the number of the logical CPU, dimmed; no shape and no value in this view.
- The core boxes of a group fill its width in a grid. A box is at least 76 pixels wide (64 in a
  narrow window); in the small form it is at least 22 pixels wide where the first core has two
  threads and 18 otherwise.
- From 24 cores up (D, 64 cores) the small form is used: the core headers, the CPU numbers and the
  values are dropped and only the cells remain.
- Note under the map: "★ the best core of its cache group, ● the second best. The numbers are the
  preference rank, as the system reports it: higher is preferred. Cells are logical CPUs; boxes are
  cores, grouped by shared cache." on A and B; "Cells are logical CPUs; boxes are cores, grouped
  by shared cache." on C, D and E.
- Tooltips as in the Sensors view, without temperatures, and with ", preference {rank}" appended to
  the tooltip of a core box where the system ranks the cores, since this view draws the ranks, and
  the mark's words after it as in the Run view: "Core 0, preference 236, the best of its cache
  group"; "Core 1, preference 226"; "CPU 16 · Core 0, second thread"; on E "CPU 0 · Core 0". The
  cells carry no value here, so the small form adds nothing to their tooltips.

(Main 152-155, 1261-1283, 2018; CpuMap.dc.html 26-54; gst.css 160-198)

#### Group "Instruction Sets"

An AdwPreferencesGroup titled "Instruction Sets" with the description "The few that matter to the
tests. All of them are in the copied text."

- Four AdwActionRow, in this order: "SSE2", "AVX2", "FMA", "AVX-512". Each has a prefix icon and a
  subtitle: icon object-select (a check) and "Available", or icon action-unavailable and "Not on
  this processor". A to D: the first three available, "AVX-512" not. E: only "SSE2" available.
- An AdwExpanderRow titled "All {n} features" (A 140, B 138, C 117, D 106, E 41) with one monospace
  row that lists all {n} flag names in the kernel's order, separated by spaces. On A, B, C and D the
  list starts "fpu vme de pse tsc msr pae mce cx8 apic sep mtrr pge mca cmov pat pse36 clflush" and
  includes "fma" and "avx2"; on E it is "fpu vme de pse tsc msr pae mce cx8 apic sep mtrr pge mca
  cmov pat pse36 clflush mmx fxsr sse sse2 syscall nx lm rep_good nopl cpuid extd_apicid
  tsc_known_freq pni cx16 x2apic hypervisor lahf_lm cmp_legacy svm 3dnowprefetch vmmcall arat npt",
  without any AVX flag.
- An AdwExpanderRow titled "Vulnerability Mitigations" with the subtitle "Mitigated: {a} · Not
  affected: {b} · Vulnerable: {c}" (A and D "10 · 9 · 0", B "8 · 12 · 0", C "11 · 6 · 1", E "2 · 14
  · 0"). It holds one property row per vulnerability, the label being its name and the value the
  kernel's text: "Spectre v1" = "Mitigation: usercopy/swapgs barriers"; "Spectre v2" = "Mitigation:
  Retpolines; IBPB conditional"; "Speculative store bypass" = "Mitigation: disabled via prctl";
  "Meltdown" = "Not affected" (C: "Mitigation: PTI"); "MDS" = "Not affected" (C: "Vulnerable: clear
  CPU buffers attempted, no microcode").

(Main 156-164, 1716-1722, 2007, 2012-2017)

#### Group "Memory"

An AdwPreferencesGroup titled "Memory" with four property rows:

- "Total": "64.0 GiB" (A, B), "32.0 GiB" (C), "256 GiB" (D), "4.0 GiB" (E).
- "Available": "34.2 GiB" (A), "58.3 GiB" (B), "24.6 GiB" (C), "241 GiB" (D), "2.9 GiB" (E).
- "Swap": the size, or "None" (B, E).
- "Reports memory errors to the system": "No: this machine does not report memory errors to the
  system" (A, C); "Yes, through {driver}. Count: {n}", that is "Yes, through igen6_edac. Count: 0"
  (B) and "Yes, through amd64_edac. Count: 0" (D); "Not available in this virtual machine" (E).

(Main 165-167, 2020)

#### Card "Slots" (slot diagram)

Shown when the firmware describes memory slots (A to D). A card with the accessible label "Memory
slots", the heading "Slots" and the caption "{filled} of {total} slots filled, from the firmware’s
description of the machine" (A "4 of 4", B and C "2 of 2", D "8 of 16"). Under it a wrapping row of
upright tiles, one per slot in the firmware's order. A tile shows from top to bottom:

- the size in bold, "16 GiB", or the word "Empty";
- the type, "DDR4" or "DDR5", blank for an empty slot;
- a decorative strip that stands for the contacts;
- the short name of the slot: the firmware's name with a leading "Controller{d}-Channel" shortened
  to "C{d} Ch" and "-DIMM0" removed. "DIMM_A1" stays; "Controller0-ChannelA-DIMM0" becomes "C0 ChA";
  "ChannelA-DIMM0" becomes "ChannelA"; "P1-DIMMA1" stays.

A filled slot is tinted with the accent colour and has a solid outline; an empty slot has a dashed
outline and dimmed text. With more than 8 slots (D) the tiles are smaller. The tiles show and do
nothing: a click neither selects nor focuses one (settled after M6b; the module is the expander row
of the same name below). Tooltip: "{full slot
name}: {size} GiB {type}" or "{full slot name}: empty". On D the slots are "P1-DIMMA1" to
"P1-DIMMH1" and "P2-DIMMA1" to "P2-DIMMH1"; A, C, E and G of each processor are filled with 32 GiB
DDR4 and the others are empty.

When the firmware describes no slots (E) the card and the group "Modules" are replaced by one dimmed
note with the icon dialog-information: "The firmware of this virtual machine describes no memory
modules."

(Main 168-172, 188-190, 2021-2023; gst.css 260-267)

#### Group "Modules", SPD data and the serial number switch

An AdwPreferencesGroup titled "Modules" with the description "What each module declares (SPD) is
what it offers, not what the machine uses: of the settings in use only the speed is known."

- First row: AdwSwitchRow "Show Serial Numbers", off by default. It controls the row "Serial number"
  of every module and whether "Copy as Text" includes serial numbers.
- Then one AdwExpanderRow per filled slot, collapsed by default, with the prefix icon cautes-memory
  (a memory module). Title "{slot name} · {size} GiB {type}", subtitle "{configured speed} ·
  {manufacturer} {part number}". The slot name is the full name from the firmware, not the short one
  of the diagram. Examples: "DIMM_A1 · 16 GiB DDR4" with "3600 MT/s · Crucial Technology
  BL16G36C16U4B.M16FE1"; on B "Controller0-ChannelA-DIMM0 · 32 GiB DDR5" with "4800 MT/s · Samsung
  M425R4GA3BB0-CQKOD".
- Property rows inside, in order:
  - "Form factor": "DIMM" (A), "SO-DIMM" (B, C), "RDIMM" (D).
  - "Configured speed": "{speed}, the only setting in use that is known", for example "3600 MT/s,
    the only setting in use that is known".
  - "Manufacturer".
  - "Part number".
  - "Rank": "Dual rank"; on D "Dual rank, registered".
  - "Temperature": "{temperature} (sensor {sensor name}, no limit)", for example "40.8 °C (sensor
    temp1, no limit)", where the module has a sensor (A; the name follows a rename); otherwise "This
    module has no sensor" in the placeholder style (B, C, D). The row is left out while the module's
    sensor is hidden in the Sensors view, whatever the header toggle "Show Hidden Sensors".
  - "Serial number": the serial number, or "Hidden" while the switch is off.
- Then what the module declares, where the kernel exposes its SPD data:
  - "Memory chips": the maker of the chips, "Micron Technology".
  - "Made": "Week 32, 2021".
  - One row per standard profile, "Standard timings, {grade}" = "{timings} at {voltage}": on A
    "Standard timings, DDR4-2666" = "19-19-19-43 at 1.20 V", "Standard timings, DDR4-2400" =
    "17-17-17-39 at 1.20 V", "Standard timings, DDR4-2133" = "15-15-15-36 at 1.20 V".
  - One row per performance profile, labelled with the profile's name, "{grade}, {timings} at
    {voltage}": on A "XMP profile 1" = "DDR4-3600, 16-18-18-38 at 1.35 V". A module without such
    profiles has one row "Performance profiles (XMP, EXPO)" = "None on this module" (first module of
    C).
- Where the SPD data is not exposed, a single AdwActionRow replaces those rows: icon
  dialog-information, title "Declared by the module (SPD)", subtitle "Not exposed by the kernel for
  these modules" (B, D) or "Not exposed by the kernel for this module" (second module of C).

Per machine: A has four modules, all with a temperature and full SPD data. B has two, without
temperature and without SPD data. C has two; "ChannelA-DIMM0" has SPD data with two standard
profiles and no performance profile, "ChannelB-DIMM0" has none. D has eight, without temperature and
without SPD data. E has none.

(Main 173-187, 699-704, 772-775, 803-807, 852-859, 2024-2035)

#### Group "Machine" and the versions row

An AdwPreferencesGroup titled "Machine" with these property rows:

- "Vendor": the system vendor, "ASUS" on A; when the firmware only gives a placeholder, the text is
  followed by " (a placeholder from the firmware)": "System manufacturer (a placeholder from the
  firmware)".
- "Product": likewise, "System Product Name (a placeholder from the firmware)" on A; "XPS 15 9530"
  on B.
- "Board": "{board vendor} {board name}", "ASUSTeK COMPUTER INC. ROG CROSSHAIR VII HERO"; when
  unknown, "Not described by the firmware" in the placeholder style (E).
- "Firmware": "{vendor} · {version} · {date as YYYY-MM-DD}", "American Megatrends Inc. · 4603 ·
  2021-09-14".
- "System": "{distribution}, kernel {kernel release}", "Arch Linux, kernel 6.17.8-arch1-1".
- "Graphics": the cards joined with ", ", each by the maker of its PCI vendor id and its driver,
  "Intel graphics (i915), NVIDIA graphics (nvidia)", or "Graphics ({driver})" for another maker
  (the prototype's marketing names need a list of PCI devices Cautes does not carry;
  architecture.md, "Decided during implementation").
- "Drives": the names joined with ", ", "Micron 7450 PRO 1.92TB, Micron 7450 PRO 1.92TB".
- "Versions": "Cautes {version} · {Mlucas version} · {OpenDCDiag version} · {memory engine
  version}"; in the prototype "Cautes 1.0.0 · Mlucas 21.0.2 (development snapshot e89657d, with
  Cautes’s patches) · OpenDCDiag (snapshot 2fb0a49) · Cautes memory engine 1.0.0". An engine that is
  not installed reads "{engine}: not installed" instead, "Mlucas: not installed" or "Cautes memory
  engine: not installed"; OpenDCDiag only on x86-64, where it is built (settled after M6a).

(Main 191-193, 921-922, 2036-2038)

#### "Copy as Text"

A pill GtkButton "Copy as Text", centred at the end of the view. It, the header bar button and the
main menu item all copy the same text to the clipboard and show the toast "Hardware information
copied". Serial numbers are included only while "Show Serial Numbers" is on.

The text holds everything the view shows, in its order, so that a report can carry all of it;
every value in the view can also be selected and copied on its own. Its sections are the view's
groups and cards, separated by one empty line: "Processor", "Structure", "Instruction Sets",
"Memory", "Slots", "Modules" (left out where no slot is filled) and "Machine". Section titles start
at the first column, every other line is indented by two spaces, and the rows a row holds (the
mitigations, a module's rows) by four. There is no trailing line break.

```text
Processor
  {label}: {value}, one line per row of the group

Structure
  {group of cores}: {its caption}, {n} cores, under "{package title}" where there are several

Instruction Sets
  {set}: Available|Not on this processor, for SSE2, AVX2, FMA and AVX-512
  All {n} features: {every flag, separated by spaces}
  Vulnerability Mitigations: Mitigated: {a} · Not affected: {b} · Vulnerable: {c}
    {vulnerability}: {the kernel's text}

Memory
  {label}: {value}, one line per row of the group

Slots
  {filled} of {total} slots filled, from the firmware’s description of the machine
  {full slot name}: {size} GiB {type}|empty, as the tiles' tooltips

Modules
  {module title}: {module subtitle}
    {label}: {value}, one line per row of the module, "Serial number: Hidden" while the switch is off

Machine
  {label}: {value}, one line per row of the group
```

A value that cannot be read is written as the phrase the view shows in its place. Where the
firmware describes no slots (E), the section "Slots" holds the note that replaces the card. The
demo's machine A with serial numbers off, as the golden test of the view model checks it:

```text
Processor
  Name: AMD Ryzen 9 5950X 16-Core Processor
  Vendor and model: AuthenticAMD · Family 25, model 33, stepping 2
  Packages, cores and threads: 1 package, 16 cores, 32 threads
  Kinds of cores: One kind of core
  Clock range, all cores: 0.58 to 5.09 GHz
  Preference ranking of the cores: From 236 (cores 0 and 3) down to 166
  Microcode: 0xa201213
  Frequency driver and power mode: amd-pstate-epp
  Configured power limits: Not readable on AMD processors
  Test variant on this processor: AVX2 workers

Structure
  Core complex 1: L3 32 MiB shared · L2 512 KiB per core, 8 cores
  Core complex 2: L3 32 MiB shared · L2 512 KiB per core, 8 cores

Instruction Sets
  SSE2: Available
  AVX2: Available
  FMA: Available
  AVX-512: Not on this processor
  All 140 features: fpu vme de pse tsc msr pae mce cx8 apic sep mtrr pge mca cmov pat pse36 clflush mmx fxsr sse sse2 ht syscall nx mmxext fxsr_opt pdpe1gb rdtscp lm constant_tsc rep_good nopl xtopology nonstop_tsc cpuid extd_apicid aperfmperf rapl pni pclmulqdq monitor ssse3 fma cx16 sse4_1 sse4_2 x2apic movbe popcnt aes xsave avx f16c rdrand lahf_lm cmp_legacy svm extapic cr8_legacy abm sse4a misalignsse 3dnowprefetch osvw ibs skinit wdt tce topoext perfctr_core perfctr_nb bpext perfctr_llc mwaitx cpb cat_l3 cdp_l3 hw_pstate ssbd mba ibrs ibpb stibp vmmcall fsgsbase bmi1 avx2 smep bmi2 erms invpcid cqm rdt_a rdseed adx smap clflushopt clwb sha_ni xsaveopt xsavec xgetbv1 xsaves cqm_llc cqm_occup_llc cqm_mbm_total cqm_mbm_local user_shstk clzero irperf xsaveerptr rdpru wbnoinvd arat npt lbrv svm_lock nrip_save tsc_scale vmcb_clean flushbyasid decodeassists pausefilter pfthreshold avic v_vmsave_vmload vgif v_spec_ctrl umip pku ospke vaes vpclmulqdq rdpid overflow_recov succor smca fsrm debug_swap
  Vulnerability Mitigations: Mitigated: 6 · Not affected: 13 · Vulnerable: 0
    Gather data sampling: Not affected
    GhostWrite: Not affected
    Indirect target selection: Not affected
    iTLB multihit: Not affected
    L1TF: Not affected
    MDS: Not affected
    Meltdown: Not affected
    MMIO stale data: Not affected
    Old microcode: Not affected
    Register file data sampling: Not affected
    Retbleed: Not affected
    Speculative return stack overflow: Mitigation: Safe RET
    Speculative store bypass: Mitigation: Speculative Store Bypass disabled via prctl
    Spectre v1: Mitigation: usercopy/swapgs barriers and __user pointer sanitization
    Spectre v2: Mitigation: Retpolines; IBPB: conditional; IBRS_FW; STIBP: always-on; RSB filling; PBRSB-eIBRS: Not affected; BHI: Not affected
    SRBDS: Not affected
    Transient scheduler attacks: Mitigation: Clear CPU buffers
    TSX asynchronous abort: Not affected
    VMScape: Mitigation: IBPB before exit to userspace

Memory
  Total: 60.7 GiB
  Available: 26.1 GiB
  Swap: 16.0 GiB
  Reports memory errors to the system: No: this machine does not report memory errors to the system

Slots
  4 of 4 slots filled, from the firmware’s description of the machine
  DIMM_A1: 16 GiB DDR4
  DIMM_A2: 16 GiB DDR4
  DIMM_B1: 16 GiB DDR4
  DIMM_B2: 16 GiB DDR4

Modules
  DIMM_A1 · 16 GiB DDR4: 3600 MT/s · Crucial Technology BLM16G40C18U4B.M8FB1
    Form factor: DIMM
    Configured speed: 3600 MT/s, the only setting in use that is known
    Manufacturer: Crucial Technology
    Part number: BLM16G40C18U4B.M8FB1
    Rank: Single rank
    Temperature: 36.0 °C (sensor temp1, no limit)
    Serial number: Hidden
    Memory chips: Micron Technology
    Standard timings, DDR4-2666: 19-19-19-43 at 1.20 V
    Standard timings, DDR4-2400: 18-18-18-39 at 1.20 V
    Standard timings, DDR4-2133: 16-16-16-35 at 1.20 V
    XMP profile 1: DDR4-4000, 18-19-19-39 at 1.35 V
  DIMM_A2 · 16 GiB DDR4: 3600 MT/s · Crucial Technology BLM16G40C18U4B.M8FB1
    Form factor: DIMM
    Configured speed: 3600 MT/s, the only setting in use that is known
    Manufacturer: Crucial Technology
    Part number: BLM16G40C18U4B.M8FB1
    Rank: Single rank
    Temperature: 36.2 °C (sensor temp1, no limit)
    Serial number: Hidden
    Memory chips: Micron Technology
    Standard timings, DDR4-2666: 19-19-19-43 at 1.20 V
    Standard timings, DDR4-2400: 18-18-18-39 at 1.20 V
    Standard timings, DDR4-2133: 16-16-16-35 at 1.20 V
    XMP profile 1: DDR4-4000, 18-19-19-39 at 1.35 V
  DIMM_B1 · 16 GiB DDR4: 3600 MT/s · Crucial Technology BLM16G40C18U4B.M8FB1
    Form factor: DIMM
    Configured speed: 3600 MT/s, the only setting in use that is known
    Manufacturer: Crucial Technology
    Part number: BLM16G40C18U4B.M8FB1
    Rank: Single rank
    Temperature: 34.8 °C (sensor temp1, no limit)
    Serial number: Hidden
    Memory chips: Micron Technology
    Standard timings, DDR4-2666: 19-19-19-43 at 1.20 V
    Standard timings, DDR4-2400: 18-18-18-39 at 1.20 V
    Standard timings, DDR4-2133: 16-16-16-35 at 1.20 V
    XMP profile 1: DDR4-4000, 18-19-19-39 at 1.35 V
  DIMM_B2 · 16 GiB DDR4: 3600 MT/s · Crucial Technology BLM16G40C18U4B.M8FB1
    Form factor: DIMM
    Configured speed: 3600 MT/s, the only setting in use that is known
    Manufacturer: Crucial Technology
    Part number: BLM16G40C18U4B.M8FB1
    Rank: Single rank
    Temperature: 34.2 °C (sensor temp1, no limit)
    Serial number: Hidden
    Memory chips: Micron Technology
    Standard timings, DDR4-2666: 19-19-19-43 at 1.20 V
    Standard timings, DDR4-2400: 18-18-18-39 at 1.20 V
    Standard timings, DDR4-2133: 16-16-16-35 at 1.20 V
    XMP profile 1: DDR4-4000, 18-19-19-39 at 1.35 V

Machine
  Vendor: ASUS
  Product: System Product Name (a placeholder from the firmware)
  Board: ASUSTeK COMPUTER INC. ROG CROSSHAIR VII HERO
  Firmware: American Megatrends Inc. · 5901 · 2025-10-03
  System: Ubuntu 26.04.1 LTS, kernel 7.0.0-44-generic
  Graphics: AMD graphics (amdgpu)
  Drives: Samsung SSD 990 PRO 4TB, CT2000MX500SSD1, Samsung SSD 840, SanDisk SDSSDH32
  Versions: Cautes 1.0.0 · Mlucas 21.0.2 (development snapshot e89657d, with Cautes’s patches) · OpenDCDiag (snapshot 2fb0a49) · Cautes memory engine 1.0.0
```

With serial numbers on, a module's row reads "Serial number: E1A4C3F2".

(Main 194, 1716-1730, 2186, 2371, 2393, 2401)

#### Still differs from the decisions

- Rule 3: the prototype has one duration format only. The banner ("All Cores is running, 12 min 05
  s, …") and the "… ago" captions use it, with seconds below one hour, where the rule asks for a
  short form without seconds ("12 min") besides the long one. (Main 631-639, 1989, 2408)
- Rule 41: some values that cannot be read are still not written as a phrase. For a sensor without a
  value the cells "Minimum", "Average" and "Maximum" are empty and so is the third line in a narrow
  window, and the row "Derived power now" of the Derived Power dialog reads "—" when an input has no
  value. (Main 1949-1953, 2001)

#### Open in the prototype

- "Undo" after hiding a pinned sensor pins it again at the end of the pinned list, not at its former
  place, so the order of the pinned graph and of the panels in the graph of a run can change. (Main
  2356-2362)
- A missing value has two wordings: "No value" in the readout of a graph, "No value right now" in a
  sensor row and in the "Pinned Sensors" card of a run. (Main 1348, 1949, 1607)

## History, sharing and the dialogs

### History, past results, sharing and the dialogs

This part covers the History view, the page of a past result, interrupted runs, the share dialog
with its text format, the primary menu, and the Preferences, Keyboard Shortcuts and About dialogs.
The review controls of the prototype simulate five machines (A to E) and keep one history per
machine; the application has one machine and one history. The preset "13 · Start after an
interrupted run" and the review button "Freeze the Machine" exist only to produce an interrupted run
and are not part of the application. Neither are the review state "Cooling test, not settled in
time" and the other review controls.

### Shared formats

**Dates** (`fmtDate`). On screen, a start time on the current day reads "Today HH:MM"; on the day
before, "Yesterday HH:MM"; anything older reads "Ddd D Mmm HH:MM", for example "Mon 30 Nov 19:49".
The clock is 24-hour with two digits for hours and minutes, the day of the month has no leading
zero, and no year is shown. Day names are "Sun" to "Sat", month names "Jan" to "Dec". The shared
text
uses the absolute form (`fmtDateAbs`) instead, always with the year: "Ddd D Mmm YYYY, HH:MM", for
example "Mon 30 Nov 2026, 19:49". (Main 667-676)

**Durations.** There is one duration style (`fmtDur`); the name `fmtDurShort`, used in the banner
and in estimates, is the same function (Main 630-642):

- Durations: rounded to the nearest second, and from one hour to the nearest minute. From one hour
  "H h" plus " MM min" with two-digit minutes when the minutes are not zero ("1 h", "1 h 05 min",
  "1 h 36 min"); below that "M min" plus " SS s" with two-digit seconds when the seconds are not
  zero
  ("7 min 48 s", "12 min 05 s", "26 min"); below a minute "S s" ("42 s").
- Words (`fmtWords`), used in test summaries: "10 minutes", "15 minutes", "1 hour", "8 hours" for
  exactly 600, 900, 3600 and 28800 s, otherwise the duration style above.
- Clock form (`fmtHMS`), used in the event log: "H:MM:SS".

**Counts** (`plural`, Main 640) read "<n> <word>" with the singular for one: "1 error", "1 step",
"1 round", "1 thread", "2 errors".

**Verdicts.** A verdict is a word, a shape and a colour, drawn as a pill (a 12 px glyph and the word
on a tinted rounded rectangle) and, on a result, as a round badge with the glyph alone (Main
612-626, gst.css 70-76, 100-105):

| Verdict | Word | Shape | Colour |
| --- | --- | --- | --- |
| pass | "Passed" | check mark | success |
| fail | "Failed" | cross | error (solid error background) |
| stop | "Stopped" | filled square | neutral |
| abort | "Aborted" | exclamation mark | warning |
| int | "Interrupted" | broken (zigzag) line | warning |

### Primary menu

The header bar of the main page ends with a GtkMenuButton with the icon `open-menu`, the tooltip
"Main Menu", marked as the primary menu. The header bars of the setup, sequence and result pages do
not carry it. Its menu has three sections (Main 2392-2397, 2404):

1. "Copy Hardware Information" (Shift+Ctrl+C): copies the hardware text and shows the toast
   "Hardware information copied".
2. "Preferences" (Ctrl+,), "Keyboard Shortcuts" (Ctrl+?), "About Cautes": each opens its dialog.
3. "Quit" (Ctrl+Q): quits. While a test runs it first shows the window again if it was hidden and
   opens an AdwAlertDialog with the heading "Quit and Stop the Test?", the body "The run ends as
   stopped, which is not a pass." and the responses "Cancel" (default and close response) and "Stop
   and Quit" (destructive); on "Stop and Quit" the run ends as stopped with the event "Stopped:
   Cautes was
   quit", enters the history, and the application quits. (Main 2330, 2343)

### History view

The fourth view of the view switcher, titled "History" with the icon `document-open-recent`. It
lists every finished run, including the run that has just ended and still shows in the Test view. A
run enters the list when it ends, never while it runs. (Main 199-222, 2042-2056, 2172) The list
follows the history without a restart: a run that ends in this window or in another process (`cautes
run`) appears with its verdict once its record is saved, even when its result is saved late, and it
is never listed as interrupted meanwhile; a record written or removed while the window is open
appears or goes.

#### Header bar and banner

In the History view the header bar holds, at its start, the sort menu (see "Sorting" below), in the
middle the view switcher (in a narrow window the title "History", with an AdwViewSwitcherBar at the
bottom), and at its end the primary menu. While a test runs, an AdwBanner shows under the header bar
of every view except Test. Its title is "<run title> is running, <duration>" followed by ", no
errors so far" or ": <n> error found" / ": <n> errors found", for example "Core by Core is running,
28 min 15 s, no errors so far" or "All Cores is running, 47 min 10 s: 2 errors found"; its button
"Show" switches to the Test view. (Main 2398-2409)

#### Empty state

When there is no run, the view shows only an AdwStatusPage with the icon `document-open-recent`, the
title "No Runs Yet" and the description "Every test you run is kept here with its full result:
errors, graphs, events and the hardware it ran on." This is the case at the first start (preset 1),
after "Clear History…" and after the last result is deleted. (Main 201-203, 2053, 2114) The
application shows it once the history is read and holds no run.

#### Caption and retention

Above the table, a dimmed caption reads "<n> run on this machine, kept <period>." or "<n> runs on
this machine, kept <period>.", where the period follows Preferences › Data › "Keep Runs": "forever",
"for a year", "for 3 months" or "for a month". Example: "5 runs on this machine, kept forever."
(Main 205, 2055)

#### Table

A card holding a table with the accessible label "Runs"; the notes name GtkColumnView for it. Its
rows keep the ends of every table of the application (gst.css 243-256): 14 pixels at both ends, 12
between columns, rows at least 46 pixels high and the header row 36; so do "Sensors During the Run"
and the Sensors view's table (settled after M6b).
Columns, in order (Main 206-219, 2053-2054, gst.css 291):

| Column | Header | Content |
| --- | --- | --- |
| 1 | "Date" | Start time in the date format above, tabular numerals. |
| 2 | "Test or Sequence" | The title of the test or the name of the sequence; under it a dimmed caption: for a sequence "<n> steps" (the steps actually scheduled, repeats counted), for a single test its summary, for example "2 rounds, 3 min per core", "4 rounds, 30.0 GiB", "Until the temperatures settle, at most 45 min", "1 hour". |
| 3 | "Duration" | Time the run lasted, long form: "1 h 36 min", "7 min 48 s". |
| 4 | "Verdict" | The verdict pill with the plain word. An aborted run reads "Aborted" here, without its reason. |
| 5 | "Errors" | The number of errors, end-aligned, or "None". A memory error counts as often as it occurred. |

Each row is activatable as a whole; its accessible label is "<title>, <date>, <verdict word>", for
example "Core by Core, Mon 30 Nov 19:49, Failed". Activating it opens the result page. There is no
selection, no row menu and no per-row button. In a wide window the columns are 150 px, the remaining
width, 120 px, 150 px and 70 px wide; the header "Errors" is end-aligned like its values, the Date,
Duration and Errors cells use tabular numerals, and the title and the caption under it are cut with
an ellipsis when they do not fit. (gst.css 42, 51, 247-253, 291)

#### Sorting

Every column header is a button and sorts the table. The sorted column shows the icon `pan-up` when
ascending and `pan-down` when descending; the others show no icon. The headers expose the sort state
to assistive technology as ascending, descending or none. The default is Date, descending (newest
first). Activating the sorted column reverses the direction; activating another column sorts it
ascending, except Date, which starts descending. Sort keys: Date by start time; Test or Sequence by
title, compared as plain strings; Duration by seconds; Errors by count; Verdict in the fixed order
Passed, Stopped, Aborted, Interrupted, Failed. Rows with equal keys keep the order of the history,
newest first, in both directions. The sort order is not saved in the prototype. (Main 2044-2046,
2078)

The same sorting is offered, at every window width, by a GtkMenuButton at the start of the header
bar, with the tooltip "Sort" and the icon `view-sort-descending`, or `view-sort-ascending` while the
order is ascending. It is insensitive while the history is empty. Its menu has two sections of radio
items bound to stateful actions: the columns "Date", "Test or Sequence", "Duration", "Verdict",
"Errors", with the sorted column checked; and "Ascending", "Descending", with the current direction
checked. Choosing the column already sorted keeps the direction; choosing another column sorts it
ascending, except Date, which starts descending. Choosing a direction applies it to the sorted
column. In a narrow window this menu is the only way to sort by Date, Duration or Errors and to
return to the default order. (Main 2047-2052, 2402-2403)

#### Narrow window

In a narrow window the table has two columns: the run and its verdict. The Date, Duration and Errors
columns and their headers are hidden, as is the caption under the title. Instead, a dimmed line
under the title reads "<date> · <duration> · <n> error" / "<n> errors" / "no errors", for example
"Mon 30 Nov 19:49 · 1 h 36 min · 1 error". Only the headers "Test or Sequence" and "Verdict" remain
to sort by in the table; the sort menu offers every column. (Main 212-216, 2054, gst.css 293-297)

#### Seeded runs in the prototype

These only fill the review states (Main 1762-1775); their start times are counted back from the
moment the prototype is opened. Machine A, newest first: "Core by Core" (2 rounds, 3 min per core),
1 h 36 min, Failed, 1 error; "Memory" (4 rounds, 30.0 GiB), 7 min 48 s, Passed; "Cooling", 26 min,
Passed; "Overnight" (4 steps), 2 h 12 min, Interrupted; "Quick Check" (2 steps), 12 min 11 s,
Passed. Machines B to E each have "Memory" with 2 rounds from yesterday and "Quick Check" from a
week
ago, both Passed, with durations that follow the memory size (B: 4 min 01 s and 12 min 16 s; C: 4
min
25 s and 12 min 19 s; D: 10 min 44 s and 16 min 31 s; E: 42 s and 10 min 22 s).

In the application's demo (settled in M6b) these are records written through the recorder, each
keeping its machine's host name and serial numbers in `private.json`. `cautes demo --result <run>`
opens the page of one of them over the History view (`core-by-core`, `memory`, `cooling`,
`overnight`, `quick-check`) or, in state 13, that of the interrupted run through "Open Result"
(`interrupted`); `--dialog share` and `--dialog delete-result` open a dialog over the page, and
`--dialog clear-history` the alert of "Clear History…" over the History view. The demo's shots show
the History view on A to E, and on A in state 1, empty; the pages of A's Core by Core (failed),
Overnight (interrupted) and Cooling (its limit inferred), of D's Memory (its power measured) and of
E's Quick Check (no sensors); state 13's run on A to E; the share dialog of A's Core by Core with
its two switches off and on, and of E's Quick Check; "Delete This Result?" and the alert of "Clear
History…" on A. Each seeded run is played as a live run of its kind on its machine, so its record
holds the samples, the memory worker's lines and the Cooling result such a run writes; the
"Overnight" run holds all four steps of the sequence and froze in Core by Core, Core 7 (CPU 7, one
thread per core) in round 2, 2 min 40 s into its turn.

### Result page

Opening a run pushes an AdwNavigationPage whose title is the title of the run (Main 352-358, 2194,
2414-2418). Its AdwHeaderBar has the back button and, at the end, a GtkMenuButton with the icon
`view-more` and the tooltip "Result Menu", with two sections: "Share Result…" and "Delete Result".

The content is the run view in its finished form, the same that the Test view shows after a run
ends, with these differences and result-only parts (RunView 50-65, 198-218; Main 1448-1461,
1609-1631):

- The verdict card has no "Done" button. It shows the badge, a dimmed line "<title> · <detail> ·
  <date> · ran <duration>" (for example "Core by Core · 2 rounds, 3 min per core · Mon 30 Nov 19:49
  · ran 1 h 36 min"; the detail is "<n> steps" for a sequence), the verdict as a large title (for an
  aborted run "Aborted: <reason>", for example "Aborted: Temperature Limit"), the verdict sentence,
  a dimmed note, and the pill buttons "Run Again", "Retest Affected Cores…" (when the run has
  affected cores, see "Retest Affected Cores") and "Share…".
- "Run Again" clears a finished run from the Test view and starts a new run with the same
  definition, through the same warnings as every start: when something may spoil the result, an
  AdwAlertDialog with the heading "Start “<test or sequence name>”?" ("Start the Quick Check?" for
  the
  quick check), the body "Something may spoil the result:" with the list of warnings, and the
  responses "Cancel" and "Start Anyway" (suggested, default); without warnings it starts at once.
  The new run shows in the Test view. While another test runs, "Run Again" only shows the toast "A
  test is already running". (Main 2241-2246, 2260) The definition comes from the run's record and is
  planned again on the machine as it is now; a run recorded before Cautes kept its settings cannot
  be run again with the same options, so its "Run Again" is insensitive, with the tooltip "This run
  was recorded before Cautes kept its settings, so it cannot be run again with the same options."
- "Share…" and "Share Result…" open the share dialog.
- The package card is titled "Package During the Run" and gives the highest temperature with
  "<sensor>, highest during the run · average <temperature>", and the clock as "GHz, mean over the
  run · highest moment <GHz>". On a machine that measures power (D) the power is the average of
  the run, without the "Derived" tag, labelled "<sensor name> · <device>, average", for example
  "Processors · Power meter, average". The pinned sensors card has the caption "Whole run · highest
  value". (Main 1531-1535)
- The errors list, when empty, reads "None. Every result matched its known answer." for a passed run
  and "None before the run ended." otherwise.
- "Sensors During the Run": a table with the headers "Sensor", "Minimum", "Average", "Maximum",
  shown when the machine has sensors. Its rows are the same as in the shared text (see below); under
  each name a dimmed caption gives the device of the sensor, "All logical CPUs" for "Mean clock",
  and the two inputs for the derived power. The values are end-aligned and monospace. In a narrow
  window the table has two columns, "Sensor" and "Maximum": the "Minimum" and "Average" columns and
  their headers are hidden, and a second dimmed line under the name reads "Min <minimum> · avg
  <average>", for example "Min 51.9 °C · avg 72.0 °C". (Main 1649-1663; RunView 202-205; gst.css
  292-298)
- "Parameters" (AdwPreferencesGroup of property rows): one row per step, titled "<test title>" or
  "<n> · <test title>" in a sequence, with the value "<parameters>. Run by <engine>." (the
  parameters as in the shared text); then "When an error is found" with "Continue, to find every
  failing core" or "Stop at the first error", and "Temperature stop" with a temperature or "Off:
  only the processor’s own protection".
- "Hardware and Versions", description "A snapshot taken when the run started.": rows "Processor",
  "Memory", "Board and firmware", "System" ("<distribution>, kernel <version>") and "Versions"
  ("Cautes 1.0.0 · Mlucas 21.0.2 (development snapshot e89657d, with Cautes’s patches) · OpenDCDiag
  (snapshot 2fb0a49) · Cautes memory engine 1.0.0").
- The "Temperature stop" row, the limit line and bar, the power source and the engines' versions
  read what applied during the run, from its record (rule 4).
- A record that does not hold the whole run says so in a warning-coloured line under the verdict's
  note: "Part of this run’s data was not saved. The graph and the figures show what was kept." when
  the recorder fell behind and dropped samples or lines, or the samples' file ends early; "Part of
  this run’s log could not be read. The graph and the events end where the readable part ends."
  when the journal stops making sense before its end. Both can show, in that order. The verdict,
  its reason, the error count, the duration and the cooling result come from the saved result even
  then.
- A run recorded before Cautes kept each CPU's clocks and throttling shows its CPU map without
  values and its graph without the highest clock, the clock of each kind and the throttling, rather
  than guessing them; a run interrupted by a freeze likewise has no CPU values, which the machine
  took with it.
- A run recorded before Cautes kept its settings tells each step's row of "Parameters" by its engine
  alone ("Run by <engine>."), still with the run's "When an error is found" and "Temperature
  stop". A record whose machine description does not read back opens all the same, without what is
  drawn on that machine: no CPU map, package, memory or pinned card, graph, "Sensors During the
  Run" or "Hardware and Versions"; its verdict, steps, errors, events and "Parameters" stay.
- A result that cannot be read back shows the toast "The result could not be read." instead of a
  page.

#### Deleting a result

"Delete Result" is the only way to delete a single run. It opens an AdwAlertDialog with the heading
"Delete This Result?", the body "The run and its full result are removed from the history." and the
responses "Cancel" (default, also the close response) and "Delete" (destructive). On "Delete" the
run is removed, the navigation returns to the main page, the Test view is cleared if it still showed
that run, and the toast "Result deleted" appears. The toast has no "Undo" button. (Main 2262, 2336)
A run still being saved is not removed: the toast reads "The result is still being saved. Try again
in a moment." A record that cannot be removed gives the toast "The result could not be deleted."

### Interrupted runs

The application writes a log while it tests. A run whose log ends without an end is kept as
interrupted, with three facts taken from the log: when the log ended, what was running, and the last
sensor values. A run that had already found an error when the log ended is kept as failed instead:
an error is a result, whatever happens after it. (Main 1738-1760)

- **What was running** (`whereAt`): "<test title>", plus " (step <i> of <n>)" in a sequence; during
  a core turn ", Core <N> (CPUs <a> and <b>)" (or "(CPU <a>)" for a core with one thread), " in
  round <r>" when the test has more than one round, ", <duration> into its turn"; during a memory
  round ", round <r>". Example: "Core by Core (step 2 of 4), Core 7 (CPUs 7 and 23) in round 2, 2
  min 40 s into its turn".
- **Last values** (`lastValues`), in order: the package temperature when the machine has one; the
  clock, as "Core <N> clock" during a core turn and "Mean clock" otherwise, when the machine reports
  clocks; the first voltage sensor whose label contains "Core"; the first two sensors the user had
  pinned at that moment, leaving out the package sensor, the derived power and sensors without a
  value. The sensors are kept as sensors with their numbers, so they are shown under the name the
  user gives them now and in the temperature unit chosen now (`lastRows`, Main 1753-1755).

**In the list.** The row has the pill "Interrupted" with the broken line, the time until the log
ended as its duration and "None" in the Errors column. A run that had errors shows the pill
"Failed" and its error count instead.

**When opened.** The verdict title is "Interrupted", the sentence is "The machine froze or restarted
<duration> into the run, during <what was running>." and the note is "For someone tuning a
processor, a freeze is a result too." The event log ends with "Ended: interrupted". For a run that
had errors, the title is "Failed", the sentence is the failed sentence followed by " Then
interrupted: the machine froze or restarted <duration> into the run, during <what was running>.",
the note is "A run that has found an error is failed, whatever happens after it." (or, with memory
errors, "The memory test cannot tell which module holds a failing address."), and the event log ends
with "Ended: failed". "Run Again", sharing and deleting work as for any result. (Main 1228,
1239-1255)

**At the next start.** The card concerns only the run that was interrupted last, which is the most
recent run. The Test view, when no run is shown, puts it above the quick check card (Main 35-48,
1830-1834, 2133-2137). The accessible label of the card is its heading. In order: the
warning-coloured badge with the broken line; the heading "The Last Test Did Not Finish"; the text
"The machine froze or restarted while “<run title>” was running. Cautes found its log when it
started again. For someone tuning a processor, that is a result too." (for a run that had errors,
the last sentence is "It had already found an error, so the run is failed."); a two-column list of
dimmed labels and values:

- "Test": "<title>, started <date>"
- "When the log ended": "<duration> into the run"
- "Running": what was running
- one row "Last <name>" per last value

and the pill buttons "Open Result" (opens the result page and removes the card) and "Dismiss" (flat;
removes the card). The card also goes away when any run starts and after "Clear History…", and it is
not shown when its run has been deleted. In a narrow window the badge sits above the text and the
list becomes one column.

Cases, from the preset (a run started three hours before, so "started Today <HH:MM>"; the values
move
a little with the simulated time): on A ("Core by Core", one round) "When the log ended" is "17 min
40 s into the run", "Running" is "Core by Core, Core 5 (CPUs 5 and 21), 2 min 40 s into its turn",
then "Last Tctl" "73.5 °C", "Last Core 5 clock" "4.68 GHz", "Last CPU Core Voltage" "1.333 V", "Last
Water In" "37.4 °C", "Last CPU VRM Temperature" "48.6 °C". On B ("Core by Core", one round): "When
the
log ended" is "15 min 40 s into the run", "Running" is "Core by Core, Core 20 (CPUs 10 and 11), 40 s
into its turn", then "Last Package id 0", "Last Core 20 clock", "Last Composite". On C (three
rounds): "When the log ended" is "3 min 40 s into the run", "Running" is "Core by Core, Core 1 (CPUs
1 and 3) in round 1, 40 s into its turn", then "Last Package id 0", "Last Core 1 clock", "Last fan1"
(a fan, "3,374 RPM"). On D ("All Cores", "30 min 30 s into the run"): "Running" is just "All Cores",
then "Last Tctl" and "Last Mean clock". On E, with no sensors and no clocks, the list ends after
"Running". The seeded "Overnight" run on A is interrupted too, but has no card.

### Share dialog

An AdwDialog, 600 wide, titled "Share “<run title>”", with an AdwHeaderBar. It opens from "Share…"
on a verdict card (Test view or result page) and from "Share Result…". (Main 370-385, 2261,
2424-2425, 2468-2471)

Content in order:

1. A dimmed paragraph: "Text that reads well when pasted into a forum or a support request. No
   serial numbers and no host name unless you add them."
2. The text preview: a framed, read-only, monospace view (GtkTextView) that wraps long lines and
   scrolls beyond a fixed height (300 px in the prototype; gst.css 286). It changes at once when a
   switch below changes.
3. A boxed list with two AdwSwitchRows, in the same order as in Preferences: "Include Serial
   Numbers" with the subtitle "Of the memory modules"; and "Include the Host Name", with the host
   name as subtitle ("threadripper" on A, "xps" on B, "t460" on C, "render01" on D, "fedora-vm" on
   E). Both are off by default and are the same settings as Preferences › Data › "Sharing Results":
   a change here is kept.
4. End-aligned buttons: "Save as JSON…" and "Copy Text" (suggested).

"Copy Text" copies the previewed text to the clipboard and shows the toast "Result copied as text";
the dialog stays open. "Save as JSON…" closes the dialog and shows the toast "Saved as
cautes-result-<YYYY-MM-DD>.json", with the start date of the run (taken in UTC). The prototype shows
neither a file chooser nor the content of the JSON file. (Main 2470)

In the application (settled in M6b), "Save as JSON…" closes the dialog and opens the file chooser
(the portal) on the suggested name `cautes-result-<YYYY-MM-DD>.json`, with the run's local start
date like every other date, not the prototype's UTC one; once the file is written, the
toast "Saved as <file name>" names the file chosen, and "The result could not be saved." tells a
file that could not be written. Dismissing the chooser saves nothing. The file is the run record
([architecture](../architecture.md#the-export)), with the private values the two switches allow.
A run whose record kept no host name has "Not recorded for this run" under "Include the Host
Name". The text and the file are made from the run's saved record, so the Test view's "Share…" is
insensitive, with the tooltip "The result can be shared once its record is saved.", until the
record is saved.

#### Text format

The text is plain: lines end with a newline, blocks are separated by one empty line, and there is no
trailing newline. Indentation is two spaces, four for the serial lines and the memory error details.
(Main 1683-1715)

```text
Cautes 1.0.0 · <run title>: <VERDICT>
<verdict sentence>
<start date>, ran <duration>[ on <host name>]

Test
  [<i>. ]<test title>: <parameters>

Errors
  <error title>.
  <error details>

Cooling
  Limited by <limit>[ (inferred)]. Sustained <clock>, highest <clock>.

Machine
  <processor name> (<packages, cores, threads>)
  <memory summary>
    <slot name> serial <serial number>
  <board>, firmware <vendor>, <version>, <date>
  <distribution>, kernel <kernel version>
  Cautes 1.0.0 · <Mlucas version> · <OpenDCDiag version> · <memory engine version>

Sensors during the run (min / avg / max)
  <name><minimum> / <average> / <maximum>
```

Which parts are optional or repeat:

- " on <host name>" appears only with "Include the Host Name".
- "Test" has one line per step of the sequence, including a step that was skipped because its test
  is not available on the machine; the number "<i>. " appears only when the run has more than one
  step.
- The block "Errors" appears only when the run has errors, with one group per error.
- The block "Cooling" appears only for a completed Cooling test on a machine that has a cooling
  result (not for one ended by an error, a stop or a safety stop); <limit> is "temperature", "power"
  or "clock", and " (inferred)" is added when the limit was inferred from behaviour. When the
  temperatures did not settle within the maximum time of the test, the line ends with " Did not
  settle within <maximum> min."
- The serial line appears once per filled memory slot, only with "Include Serial Numbers".
- <board> is the board, or the product name when the board is not described.
- The block "Sensors during the run (min / avg / max)" appears only when there is at least one row
  (not on E); <name> is never cut and is padded with spaces to the length of the longest name of
  the block plus two, so that the values line up (24 characters on A, 14 on B and C, 12 on D).

The variable parts:

- **<VERDICT>**: the verdict word in upper case; for an aborted run with its reason: "ABORTED:
  TEMPERATURE LIMIT", "ABORTED: SWITCHED TO BATTERY", "ABORTED: SHORT OF MEMORY".
- **Verdict sentence** (Main 1234-1258), the same as on the verdict card:
  - Passed: "No errors in <duration>." or "No errors in <duration> over <n> steps.", where <n>
    counts the steps that ran ("over 1 step" when only one did); when steps were skipped, followed
    by
    " 1 step was skipped: not available on this machine." or " <n> steps were skipped: not available
    on this machine."
  - Failed: up to three parts joined by "; " and closed by a full stop: "<n> error on 1 core: core
    <N> (<kind>)" / "<n> errors on <m> cores: core <N> (<kind>), core <N> (<kind>)", "<n> memory
    error" / "<n> memory errors", "<n> reported by the kernel". The kinds are "wrong result",
    "worker crashed", "worker hung", "diagnostic test failed". If the run was then stopped: " Then
    stopped by you after <duration>."; if a safety stop followed: " Then aborted: <reason
    sentence>"; if the run stopped at the first error: " The run stopped at the first error, after
    <duration>."; if the machine then froze: " Then interrupted: the machine froze or restarted
    <duration> into the run, during <what was running>."
  - Stopped: "Stopped after <duration>, no errors so far."
  - Aborted: the reason sentence, for example "The processor reached 90.1 °C, the limit set in
    Preferences." or "The laptop switched to battery 23 min into the run." A temperature in it is
    stored as a number and follows the unit chosen when the text is shown ("194.2 °F").
  - Interrupted: as given above.
- **Start date and duration**: the absolute date with the year and the duration style given above,
  for example "Mon 30 Nov 2026, 19:49, ran 1 h 36 min".
- **Parameters** (`paramText`, Main 957-964, 1669-1680), a comma-separated list:
  - the summary: for Cooling "Until the temperatures settle, at most <n> min"; otherwise "Until
    stopped", "<n> round" / "<n> rounds" or the duration in words; Core by Core adds "<short
    duration> per core", and under a load pattern "load and idle" or "rapid load and idle" (M7.5);
    Memory adds the amount, for example "30.0 GiB" (one decimal below 100 GiB, none from 100);
  - for All Cores, Core by Core, and Processor and Memory: "all sizes", "small sizes", "medium
    sizes" or "large sizes"; for these and Processor Diagnostic, which has no size, the instruction
    set, as "AVX2 (automatic)" or "SSE2 (automatic)" when chosen automatically, else its name;
  - for Core by Core: "in sequence", "alternating", "random order" or "preferred cores first"; "both
    threads" or "one thread per core"; when cores are skipped, "skipping core <N>" or "skipping
    cores <N>, <N> and <N>", by core number in ascending order;
  - except for Core by Core, "<k> of <N> logical CPUs" when only some CPUs were chosen;
  - for Memory: "<n> thread" / "<n> threads", "<k> of 8 pattern tests". Processor and Memory gets
    neither these nor the amount of memory: its line reads like "Processor and Memory: 1 hour, large
    sizes, AVX2 (automatic)" (its size defaults to large).
- **Errors** (Main 1168-1191, 1691-1698), one group each:
  - A processor error: " <CPU name>: <kind> after <duration>.", with " (segmentation fault)" (the
    signal) for a crash or " (no progress for 30 s)" for a hang inserted before the full stop; then
    one line, also indented by two spaces: "Size <size>, <instruction set>. <temperature>, <clock>
    GHz." For a diagnostic failure the second line is "<diagnostic test>. Expected <value>, got
    <value>." The temperature is left out on a machine without a temperature sensor and the clock on
    a machine without clock information; on E the line is "Size 16K, SSE2. ", ending with a space.
    The CPU name (`cpuName`, Main 892-898) is "CPU <n> (core <N>" plus ", first thread" or ", second
    thread" when the core has two threads, plus ", performance core" or ", efficiency core" on a
    processor with two kinds of cores, then ")": "CPU 3 (core 3, first thread)", "CPU 13 (core 25,
    efficiency core)", "CPU 2 (core 4, first thread, performance core)", "CPU 1 (core 1)". The
    errors are listed in the order in which they were found.
  - A memory error: " Memory: <n> error in “<pattern test>”, round <r>." (or "errors"), then five
    lines indented by four spaces with the label padded to 15 characters: "Address", "Expected",
    "Read", "Bits differ" (as "bit 14", several separated by ", ") and "Second read" (the prototype
    shows "correct").
  - An error reported by the kernel: one line, " Reported by the kernel: 1 machine check,
    corrected."
- **Memory summary**: "<n> × <size> GiB <type>-<speed> (<manufacturer> <part number>)", for example
  "2 × 32 GiB DDR5-4800 (Samsung M425R4GA3BB0-CQKOD)"; without module information "<total> · no
  module information", for example "4.0 GiB · no module information" (E).
- **Sensors** (`statsRows`, Main 1649-1663): the package temperature sensor; on a machine that
  measures power, its power sensor (D: "Processors", for example "Processors  118.1 W / 187.9 W /
  201.7 W"); then the pinned sensors; then the first four other temperature sensors that have a
  value, in the order in which the machine lists its sensors, device by device; each sensor once
  (one of the four that is already pinned is not replaced by a fifth), a sensor without a value is
  skipped, and each is under the name the user gave it; then "Mean clock" in GHz with two decimals
  when the machine reports clocks, for example "1.88 GHz / 2.17 GHz / 2.54 GHz"; then, on a machine
  without a power sensor, the derived power when it is set up, under its name ("Derived power"
  unless renamed), in whole watts, for example "13 W / 52 W / 55 W". Values use the unit preference:
  temperatures with one decimal and " °C" or " °F", fans "<n> RPM" with a comma between thousands
  ("3,264 RPM"), voltages three decimals and " V", currents one decimal and " A", power one decimal
  and " W".

#### Example

Machine A, the failed "Core by Core" run, with both switches on:

```text
Cautes 1.0.0 · Core by Core: FAILED
1 error on 1 core: core 3 (wrong result).
Mon 30 Nov 2026, 19:49, ran 1 h 36 min on threadripper

Test
  Core by Core: 2 rounds, 3 min per core, all sizes, AVX2 (automatic), in sequence, one thread per core

Errors
  CPU 3 (core 3, first thread): wrong result after 57 min 37 s.
  Size 256K, AVX2. 73.6 °C, 4.75 GHz.

Machine
  AMD Ryzen 9 5950X 16-Core Processor (1 package, 16 cores, 32 threads)
  4 × 16 GiB DDR4-3600 (Crucial Technology BL16G36C16U4B.M16FE1)
    DIMM_A1 serial E1A4C3F2
    DIMM_A2 serial E1A4C40B
    DIMM_B1 serial E1A4C3E9
    DIMM_B2 serial E1A4C411
  ASUSTeK COMPUTER INC. ROG CROSSHAIR VII HERO, firmware American Megatrends Inc., 4603, 2021-09-14
  Arch Linux, kernel 6.17.8-arch1-1
  Cautes 1.0.0 · Mlucas 21.0.2 (development snapshot e89657d, with Cautes’s patches) · OpenDCDiag (snapshot 2fb0a49) · Cautes memory engine 1.0.0

Sensors during the run (min / avg / max)
  Tctl                    51.9 °C / 72.0 °C / 73.8 °C
  Water In                36.9 °C / 37.2 °C / 37.9 °C
  CPU VRM Temperature     43.8 °C / 46.8 °C / 51.0 °C
  Tccd1                   45.0 °C / 66.8 °C / 68.8 °C
  Tccd2                   43.0 °C / 65.0 °C / 67.0 °C
  CPU Temperature         46.9 °C / 59.1 °C / 60.2 °C
  CPU Socket Temperature  39.0 °C / 40.7 °C / 43.9 °C
  Mean clock              1.88 GHz / 2.17 GHz / 2.54 GHz
```

With both switches off, the third line ends after "ran 1 h 36 min" and the four serial lines are
absent. Other first lines, for comparison: "Cautes 1.0.0 · Overnight: INTERRUPTED" followed by "The
machine froze or restarted 2 h 12 min into the run, during Core by Core (step 2 of 4), Core 7 (CPU
7) in round 2, 2 min 40 s into its turn." (one thread per core, as the demo's record has it); and
for a sequence the test lines read " 1. All Cores: 10 minutes, all sizes, AVX2 (automatic)"
and " 2. Memory: 1 round, 30.0 GiB, 16 threads, 8 of 8 pattern tests". The Cooling block on A
reads " Limited by temperature (inferred). Sustained 3.70 GHz, highest 4.05 GHz, in the first
seconds."; in the review state "Cooling test, not settled in time" (a Cooling test with at most 20
min) it reads " Limited by temperature (inferred). Sustained 3.70 GHz, highest 4.05 GHz, in the
first seconds. Did not settle within 20 min."

In the application (settled in M6b) the text is made from what the result page shows, so a few parts
read as the page reads them: the highest clock of the Cooling block tells its moment as the cooling
card does ("highest 4.05 GHz, 12 s into the run"), its sustained clock may name each kind of core or
a range as the card's row does, and the sensor values have the page's precision. A processor error's
second line ends with its full stop, without the prototype's space on E. Two rows of the sensors
that share a name carry their device, as the page's caption names it: "Tctl (Processor 0)" and "Tctl
(Processor 1)" on D. A step that was skipped is marked in the "Test" block: "2. Processor
Diagnostic: 15 minutes (skipped: not available on this machine)". The demo's records keep the host
names above and a serial number for each filled slot, A's those of the example.

### Preferences dialog

An AdwPreferencesDialog with two pages. It opens from the primary menu and with Ctrl+,. Every change
applies at once. (Main 418-456, 2065-2068, 2473-2487)

#### Page "General" (icon `preferences-system`)

**Group "Units"**

- AdwComboRow "Temperature": "Celsius (°C)" (default), "Fahrenheit (°F)". It changes every
  temperature the application shows and the shared text: one decimal with " °C" or " °F".

**Group "Safety Stops"**, description "A safety stop ends a run as aborted. It is not a hardware
fault."

- An AdwSwitchRow for the temperature stop, which depends on the machine (Main 1422-1423,
  1896-1898, 2475-2476); until the machine is read, the row "Checking This Machine" of "Loading"
  stands in its place:
  - The processor reports a limit (B and C, 100 °C): title "Stop at the Processor’s Limit", subtitle
    "This processor reports a limit of 100.0 °C." (in Fahrenheit "212.0 °F"). On by default. No
    further row.
  - The processor reports no limit but has a temperature sensor (A and D): title "Stop Above a
    Temperature", subtitle "This processor reports no limit. Without a value, only its own
    protection applies." Off by default. Below it an AdwSpinRow "Stop At, °C", range 50 to 110, no
    step given (1), showing 95 until a value is set. With Fahrenheit chosen, the title is "Stop At,
    °F" and the range and the value are converted and rounded to whole degrees (122 to 230, 203);
    a value entered is stored in Celsius. The spin row is shown whether the switch is on or off;
    changing it stores the value and turns the switch on.
  - No temperature sensor (E): title "Stop Above a Temperature", subtitle "This machine has no
    temperature sensor." The switch is off and insensitive; no spin row.
  - Effect: while a test runs, also while a memory test is still taking its memory, and the stop is
    on, the run is aborted as soon as the package temperature reaches the limit, with the reason
    "Temperature Limit" and the sentence "The processor reached <temperature>, its own reported
    limit." or "…, the limit set in Preferences." The setting also drives the "Temperature stop" row
    of a result and the limit texts of the package card.
- AdwSwitchRow "Stop When a Laptop Switches to Battery": on by default, shown on every machine. When
  on, a run is aborted with the reason "Switched to Battery" and the sentence "The laptop switched
  to battery <duration> into the run."

**Group "Errors"**

- AdwComboRow "When an Error Is Found": "Continue, to find every failing core" (default), "Stop at
  the first error". Read when a run starts.

**Group "Background"**

- AdwComboRow "Closing the Window During a Test": "Keep testing in the background" (default), "Ask",
  "Stop the test". The subtitle depends on the desktop: with a tray and background running allowed,
  "Cautes stays reachable through its icon in the top bar."; otherwise "Not available on this
  desktop: it has no tray. Cautes asks instead." or "Not available on this desktop: background
  running is not allowed. Cautes asks instead." The row stays sensitive in every case.
- Effect when the window is closed during a test (Main 2312-2328, 2338-2342): with "Stop the test"
  the run ends as stopped, with the event "Stopped: the window was closed", and the application
  quits. With "Ask", or whenever the desktop cannot keep Cautes in the background, an AdwAlertDialog
  "A Test Is Running" offers "Keep Window Open" (default and close response), "Keep Testing in the
  Background" (suggested, only where that is possible) and "Stop Test and Close" (destructive); its
  body is "Closing the window ends the test unless Cautes keeps it running in the background.",
  "This desktop has no tray, so the test can’t go on without its window." or "This desktop doesn’t
  allow Cautes to run in the background, so the test can’t go on without its window." Otherwise the
  window hides, the test goes on, and the notification "Cautes Keeps Testing" appears, with the body
  "<run title> goes on in the background. The Cautes icon in the top bar shows the window or stops
  the test." and the buttons "Show" and "Stop Test". It is sent whenever the window hides during a
  run, also through "Keep Testing in the Background" in the dialog, whatever the notification
  switches say (Main 2179, 2326-2327, 2341).
- After "Stop the test" or "Stop Test and Close", the run stays the run of the Test view, so when
  Cautes
  is launched again the Test view shows its result.
- When the desktop has no tray and also does not allow background running, the subtitle of the row
  names the missing tray, while the body of the dialog names the missing permission (Main 2313,
  2479).
- When no test runs, closing the window only hides it: Cautes stays running where the desktop has a
  tray and allows background running, and quits otherwise (Main 2322).

**Group "Notifications"**: three AdwSwitchRows, all on by default (Main 2173-2175, 2284).

- "End of a Run", subtitle "With its verdict": the notification when a run ends, except a run that
  a safety stop aborted, titled "Test Passed", "Test Stopped" or "Test Failed: <n> Error" / "<n>
  Errors". A run that had failed and was then aborted by a safety stop notifies here, as failed. Its
  body is "<run title>. <verdict sentence>" and its button is "Show".
- "First Error": the notification at the first error of a run, titled "Error Found on Core <N>" for
  a processor error and "Error Found" for a memory error or one reported by the kernel. Its body is
  the short form of the error ("CPU 19 (core 3): wrong result", "Memory: 3 errors in “Moving
  inversions”", "Kernel: machine check, corrected"), a full stop, and "The test stops." when the run
  stops at the first error, "The test goes on, to count every error." for a memory error, "The test
  continues, to find every failing core." for a processor error, and "The test continues." for an
  error reported by the kernel. Its buttons are "Show" and, unless the test stops, "Stop Test".
- "Safety Stop": the notification when a safety stop aborts a run that had no errors, titled "Test
  Aborted: <reason>", with the same body and button as "End of a Run". "Show" on any notification
  shows the window on the Test view; "Stop Test" also opens the "Stop the Test?" dialog, and is
  insensitive while the run is stopping (Main 2443).

#### Page "Data" (icon `document-open-recent`)

**Group "History"**

- AdwComboRow "Keep Runs": "Forever" (default), "For a year", "For 3 months", "For a month". The
  choice shows in the caption of the History view.
- AdwButtonRow "Clear History…" (destructive): closes Preferences and opens an AdwAlertDialog with
  the heading "Clear the History?", the body "Every result on this machine is deleted, with its
  errors, graphs and events." and the responses "Cancel" (default and close response) and "Clear
  History" (destructive). On confirmation every run of the machine is removed, the Test view is
  cleared if it shows a finished run, the card for an interrupted run goes away, the navigation
  returns to the main page, and the toast "History cleared" appears; there is no undo. A running
  test is not touched. A run whose record is still being saved is kept, and the Test view still
  shows it; the toast then reads "History cleared, except a run still being saved"
  ("History cleared, except <n> runs still being saved" for several). When a record cannot be
  deleted (a file system error), the toast reads "Part of the history could not be cleared", or
  "The history could not be cleared" when nothing could be. (Main 2466, 2337)

**Group "Sharing Results"**, description "What a copied or saved result includes."

- AdwSwitchRow "Include Serial Numbers": off by default.
- AdwSwitchRow "Include the Host Name": off by default. Both are the settings of the share dialog;
  neither has a subtitle here. They do not govern "Copy Hardware Information": that text never
  carries the host name, and its serial numbers follow the switch "Show Serial Numbers" of the
  Hardware view (Main 174, 1723-1729, 2371).

**Group "Sensors"**

- AdwActionRow "Derived Power". Its subtitle is "Off. Choose a current and a voltage sensor to show
  their product as power." where a derived power can be set up and is not (A); "On: <current sensor>
  × <voltage sensor>" once set up, for example "On: CPU VRM Output Current (curr1) × CPU Core
  Voltage (in0)"; and where it cannot be set up, "Not available. The only current and voltage
  sensors are the battery’s: their product is the whole laptop’s power while it discharges, never
  the processor’s." (B, C), "Not available. This machine measures power: Processors." (D, which has
  a
  real power sensor; the name follows the user's name for it) or "Not available. This machine has no
  current or voltage sensor." (E). Only where it can be set up, the row has a suffix button, "Set
  Up…" or, once set up, "Change…", which opens the derived power dialog. (Main 450-451, 1109-1113,
  2483-2485)
- AdwButtonRow "Reset Names, Hidden Sensors and Pins": acts at once, without confirmation; sensor
  names return to the driver's, hidden sensors show again, the pins return to their initial set, and
  the toast "Sensor names, hidden sensors and pins reset" appears. (Main 2370)

### Keyboard Shortcuts dialog

An AdwShortcutsDialog, opened from the primary menu and with Ctrl+?. Three sections (Main 458-476,
2491, 2374-2384):

| Section | Title | Keys |
| --- | --- | --- |
| "Tests" | "Start the Quick Check" | Ctrl+Return |
| "Tests" | "Stop the Test" | Ctrl+. |
| "Views" | "Test" | Alt+1 |
| "Views" | "Sensors" | Alt+2 |
| "Views" | "Hardware" | Alt+3 |
| "Views" | "History" | Alt+4 |
| "Views" | "Copy Hardware Information" | Shift+Ctrl+C |
| "General" | "Preferences" | Ctrl+, |
| "General" | "Keyboard Shortcuts" | Ctrl+? |
| "General" | "Close Window" | Ctrl+W |
| "General" | "Quit" | Ctrl+Q |

Alt+1 to Alt+4 also return to the main page when a setup, sequence or result page is open. Ctrl+W
closes the window with the behaviour described under "Background". Ctrl+Q behaves like "Quit" in the
menu. Shift+Ctrl+C copies the hardware text from any view and any page, with the toast "Hardware
information copied". Ctrl+Return starts the quick check like its button, through the same warnings
dialog ("Start the Quick Check?") when something may spoil the result. Ctrl+. opens the "Stop the
Test?" dialog while a test runs and is not already stopping; otherwise it does nothing. The
prototype handles the keys on the window and does not check whether a dialog is open.

### About dialog

An AdwAboutDialog, opened with "About Cautes" (Main 478, 2488-2493):

- Application icon: the Cautes icon. Application name: "Cautes". Developer name: "Roberto Leinardi".
  Version: "1.0.0".
- Comments: "Test whether the processor and the memory work correctly under load, and watch the
  sensors meanwhile. The processor tests run on Mlucas, with changes by the Cautes project, and on
  OpenDCDiag."
- Website: "https://github.com/leinardi/cautes". Issue URL:
  "https://github.com/leinardi/cautes/issues".
- Release notes for version "1.0.0": the paragraph "Cautes is rewritten from scratch for GNOME, with
  GTK 4 and libadwaita." and the list "Every test checks its results and names the core that
  failed"; "Core by core, memory, cooling and diagnostic tests, and sequences of them"; "A verdict
  that says what was tested and for how long"; "Sensors with renaming and pinning, and the hardware
  as copyable text"; "Tests keep running in the background, with a tray icon where the desktop has
  one".
- Developers: "Roberto Leinardi", linked to "https://github.com/leinardi".
- Acknowledgement section "Test Engines": "Mlucas 21.0.2, development snapshot e89657d, by Ernst W.
  Mayer, with changes by the Cautes project", linked to "https://github.com/primesearch/Mlucas";
  "OpenDCDiag, snapshot 2fb0a49, by Intel Corporation and contributors", linked to
  "https://github.com/opendcdiag/opendcdiag".
- Copyright: "© 2018–2026 Roberto Leinardi". Licence: GPL-3.0-or-later.
- Legal sections: "Mlucas, with changes by the Cautes project", "© Ernst W. Mayer", licence
  GPL-2.0-or-later; "OpenDCDiag", "© Intel Corporation", licence Apache-2.0.

#### Still differs from the decisions

- Rule 3: the prototype has one duration style only; `fmtDurShort` is `fmtDur`, so the banner and
  the
  estimates show seconds ("Core by Core is running, 28 min 15 s, no errors so far") instead of a
  short form such as "28 min" (Main 639, 2408).
- Rule 7: the keys are handled on the window wrapper with no check for an open dialog, so the
  shortcuts also act while a dialog is open (Main 23, 2374-2384).
- Rule 48: "Keep Runs" changes only the caption of the History view; no run is deleted at start or
  at any other time (Main 2055, 2481).

#### Open in the prototype

- The designer reported that the history sort menu always uses the descending icon, but the
  prototype switches to `view-sort-ascending` while the order is ascending (Main 2049). The text
  above follows the prototype.
- The card for an interrupted run that had errors still shows the warning-coloured badge with the
  broken line, while its text, the list and the result say Failed (Main 37, 1832).
- "Run Again" on the verdict card of the Test view clears the finished run before the warnings
  dialog opens, so "Cancel" in that dialog leaves the Test view without the result (Main 2260).
