# Command line

Cautes has a command line for the terminal next to its window. It runs a test or a sequence, shows
the sensors and the hardware, lists the past runs and saves a support report. The commands use the
same settings and the same history as the window, so a run started from the terminal appears in
the History view.

Run `cautes` without a command to open the window.

## Running the commands

When Cautes is installed from Flathub, run a command through Flatpak:

```sh
flatpak run --command=cautes com.leinardi.Cautes <command> [options]
```

For example:

```sh
flatpak run --command=cautes com.leinardi.Cautes sensors
```

The examples below write `cautes` alone; under Flatpak, put
`flatpak run --command=cautes com.leinardi.Cautes` in its place. A development build uses the
app ID `com.leinardi.Cautes.Devel` instead.

Every command takes `--help` (or `-h`) and prints its options. `cautes help` lists the
commands, and `cautes help <command>` prints the help of one of them. The commands print their
text in the language of your environment, as the window does. What they print as JSON is not
translated.

A mistake on the command line prints a message on standard error, as
`cautes <command>: <message>`, followed by a hint to run `cautes <command> --help`. The exit
status is then 64.

## Exit statuses

| Status | Meaning |
| --- | --- |
| 0 | Done, or the run passed |
| 1 | Something went wrong |
| 2 | The run failed |
| 3 | The run ended with another verdict (stopped, aborted, interrupted), or with none |
| 4 | The run was refused: another run is active, or nothing of it can run here |
| 5 | The run's record was not saved |
| 64 | The command line is wrong |

Statuses 2 to 5 come only from `cautes run`. The other commands end with 0, 1 or 64.

## cautes run

```text
cautes run TEST [OPTIONS]
cautes run --sequence NAME [OPTIONS]
```

Runs one test or one sequence as the window does. The run uses the window's sensor settings and
safety preferences, and it is kept in the history. Give either one test or one sequence, not
both.

The tests are named as follows. A name may use dashes or underscores (`all-cores` or
`all_cores`).

| Name | Test | Default length |
| --- | --- | --- |
| `all-cores` | All Cores | 60 minutes |
| `core-by-core` | Core by Core | 1 round |
| `processor-diagnostic` | Processor Diagnostic | 15 minutes |
| `memory` | Memory | 4 rounds |
| `cooling` | Cooling | Until its temperatures settle, at most 45 minutes |
| `processor-and-memory` | Processor and Memory | 60 minutes |

The other options of a test start from the test's defaults, not from what the Test view shows.

`--sequence NAME` runs a sequence. NAME is a built-in sequence (Quick Check, Overnight or
Undervolt Check), one of your own sequences by its name, or the path of a sequence file. Names
are matched without regard to case, and the built-in ones also take the forms `quick-check`,
`overnight` and `undervolt-check`. A built-in name is looked up first. If two of your sequences
have the same name, give the file instead.

Only one run can be active at a time. `cautes run` is refused, with exit status 4, while the
window or another `cautes run` has a run going on.

Press Ctrl+C to stop the run, as the Stop button does. The run ends as stopped and is saved. This
also works under `flatpak run`. While a run goes on, Ctrl+Z and Ctrl+\ do nothing.

### Length

| Option | Meaning |
| --- | --- |
| `--duration TIME` | How long, in whole minutes, as `45`, `45m`, `2h` or `1h30m` |
| `--minutes N` | How long, in minutes |
| `--rounds N` | How many rounds |
| `--until-stopped` | Run until Ctrl+C |

A time is 1 to 2880 minutes. Rounds are 1 to 100, and only Core by Core, Memory and Processor and
Memory take them; for Processor and Memory, the test ends after that many rounds of its memory
test. Cooling takes none of these options: it ends when its temperatures settle, or at
`--maximum-minutes`.

### Processor options

| Option | Applies to | Meaning |
| --- | --- | --- |
| `--cpus LIST` | All Cores, Processor Diagnostic, Processor and Memory | The logical CPUs to test, as `0-3,8` |
| `--size all\|small\|medium\|large` | All Cores, Core by Core, Processor and Memory | The computation size |
| `--instruction-set automatic\|sse2\|avx2\|avx512` | All Cores, Core by Core, Processor and Memory | The instruction set |

By default every logical CPU is tested and the instruction set is `automatic`: the widest the
processor has, at most AVX2. The default size is `all`, except for Processor and Memory, whose
default is `large`.

### Core by Core options

| Option | Meaning |
| --- | --- |
| `--time-on-each-core SECONDS` | The time on each core: 30 to 1800 seconds, in steps of 30 (default 180) |
| `--skip-cores PACKAGE:CORE,...` | The cores to skip, as `0:3,1:3` |
| `--order in-sequence\|alternating\|random\|preferred-first` | The order of the cores (default `in-sequence`) |
| `--both-threads` | Load both threads of each core (default: one thread) |
| `--load-pattern steady\|load-and-idle\|rapid` | Pauses in the load (default `steady`) |
| `--retest RUN` | Test again the affected cores of a past run |

`--load-pattern load-and-idle` runs 10 seconds of load, then 1 second idle. `rapid` runs 500
milliseconds of load, then 500 milliseconds idle.

`--retest RUN` takes the identifier of a run that `cautes history` lists. It does what "Retest
Affected Cores" does in the window: it runs Core by Core with the past run's settings on the cores
that run found affected, and skips every other core. The other options you give override what
the retest copies. `--retest` works only with `core-by-core`, and not together with
`--skip-cores`. A run that has not ended, or that cannot be retested on this machine, is an
error.

### Memory options

| Option | Applies to | Meaning |
| --- | --- | --- |
| `--memory-gib GIB` | Memory, Processor and Memory | The memory to test, at least 1 GiB, in steps of 0.5 (`2`, `2.5`) |
| `--threads N` | Memory | The memory test's threads, 1 to 8192 |
| `--patterns NAME,...` | Memory | The pattern tests, in the order they run |

The pattern tests are `own-address`, `mirror-copy`, `random`, `jump`, `block-sequential`,
`moving-inversions`, `walking-bits` and `hold`. By default all eight run, in that order. Each
may be named once.

Without `--memory-gib` and `--threads`, the test takes most of the free memory and one thread
per core.

### Cooling options

| Option | Meaning |
| --- | --- |
| `--settle-sensor DRIVER,DEVICE,CHANNEL` | The temperature sensor Cooling waits on (default: the slowest sensor) |
| `--maximum-minutes N` | Cooling's longest time: 10 to 180 minutes, in steps of 5 (default 45) |

### Safety options

These options override a safety preference of the window for this run only. Without them, the run
uses the preferences you set in the window.

| Option | Meaning |
| --- | --- |
| `--stop-at-first-error` | Stop at the first error |
| `--continue-at-first-error` | Continue after an error |
| `--stop-on-battery` | Stop when the machine switches to battery |
| `--no-stop-on-battery` | Continue on battery |
| `--temperature-limit CELSIUS` | Stop at this temperature: 50 to 110 °C, at most one decimal (`93.5`) |
| `--no-temperature-stop` | No temperature stop |

`--temperature-limit` also turns the temperature stop on, unless `--no-temperature-stop` is
given too.

### Output

By default the run prints a line for each event that matters: a step started, finished or
skipped, an error, a stop and the end. Each line starts with the time. On a terminal, a status
line shows the elapsed time and the errors found so far, updated once a second. At the end the
run prints its verdict and the identifier it is kept under in the history.

With `--json`, the run prints JSON lines instead, each with `"format": 1`:

- `{"format": 1, "event": ...}` for every event except the sensor samples;
- `{"format": 1, "cooling": ...}` with the cooling result, when there is one;
- `{"format": 1, "refused": "<reason>"}` or `{"format": 1, "error": "<reason>"}` when the
  run does not start;
- a last line `{"format": 1, "end": {"id", "directory", "outcome", "not_saved",
  "dropped_lines"}}`.

The run never waits for its output. If standard output does not keep up, progress lines are left
out and counted, and the run says how many at the end.

### Examples

```sh
cautes run all-cores --duration 2h
cautes run core-by-core --time-on-each-core 360 --load-pattern load-and-idle
cautes run memory --memory-gib 8 --rounds 2 --stop-at-first-error
cautes run --sequence "Quick Check"
cautes run core-by-core --retest <identifier>
cautes run cooling --json > cooling.jsonl
```

## cautes sensors

```text
cautes sensors [--all] [--watch] [--json]
```

Shows the sensors as the Sensors view does, grouped and with the names you gave them.

| Option | Meaning |
| --- | --- |
| `--all` | Show the hidden sensors too, marked `(hidden)` |
| `--watch` | Read the sensors again every second, with their minimum, average and maximum |
| `--json` | JSON instead of text |

With `--watch` on a terminal, the screen is redrawn in place; otherwise a new block is printed
each second. Press Ctrl+C to end it.

`--json` prints `{"format": 1, "groups": [...]}`. Each group has `title`, `caption` and
`rows`. Each row has `name`, `sensor`, `kind`, `value`, `minimum`, `average`,
`maximum`, `hidden` and `text`. The values are raw, as the kernel gives them: millidegrees,
RPM, millivolts, milliamperes or microwatts. `text` holds the words the text output shows. With
`--watch`, a JSON document is printed each second.

```sh
cautes sensors --watch
```

## cautes hardware

```text
cautes hardware [--serial-numbers] [--json]
```

Prints the hardware as the Hardware view's "Copy as Text" copies it. The serial numbers of the
memory modules are left out unless you give `--serial-numbers`.

`--json` prints `{"format": 1, "snapshot": ...}`, the machine's description, which holds no
serial numbers. `--serial-numbers` cannot be combined with `--json`.

```sh
cautes hardware > hardware.txt
```

## cautes history

```text
cautes history [--json]
cautes history ID [--serial-numbers] [--host-name] [--json]
```

Without an identifier, lists the past runs, newest first, as a table with the columns Date, Test
or Sequence, Duration, Verdict, Errors and Identifier. `--json` prints
`{"format": 1, "runs": [...]}`, each run with `id`, `title`, `started_unix_ms`, `origin`,
`outcome` and `counts`.

With an identifier, shows that run as the text the Share dialog copies. The serial numbers of the
memory modules tested and the host name are left out unless you give `--serial-numbers` or
`--host-name`; these two options need an identifier. With `--json`, it prints the run's record
instead, with the same privacy options.

`cautes history` only reads the history. It never removes a run.

```sh
cautes history
cautes history <identifier>
```

## cautes report

```text
cautes report [-o FILE] [--runs]
```

Saves a support report to attach to an issue. It holds Cautes's version and the test engines
found, the hardware without serial numbers, a recording of the sensors and of the hardware files
Cautes reads, and Cautes's diagnostic log. Serial numbers, the host name and the names you gave
are left out, and every file is checked for private values before the report is saved. A report
that fails these checks, or is larger than 20 MiB, is not saved, and the exit status is 1.

| Option | Meaning |
| --- | --- |
| `-o FILE`, `--output FILE` | Where to save the report |
| `--runs` | Include the last five runs |

Without `-o`, the report is saved as `cautes-report-DATE.tar.gz` in the current directory. Under
Flatpak it goes to `~/.var/app/com.leinardi.Cautes/data` instead, the only place the sandbox
can write that you can reach afterwards. The command prints where it saved the report.

```sh
cautes report --runs -o ~/cautes-report.tar.gz
```

## cautes help

```text
cautes help [COMMAND]
```

Lists the commands, or prints the help of one command, the same text as `cautes COMMAND
--help`.

```sh
cautes help run
```

## Development commands

Development builds also have `cautes harness` and `cautes demo`. They exist for developing
Cautes and are not covered here.
