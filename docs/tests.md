# The tests

Cautes has six tests and three built-in sequences. Each test checks its own results: a wrong
answer, a crash or a hang is an error, named by the core it ran on. This page describes what each
test does, which engine runs it, its options, and what ends a run.

## Engines

Cautes runs its tests with separate engine programs, all included in the Flatpak:

| Engine | Runs | Machines |
| --- | --- | --- |
| [Mlucas](https://github.com/primesearch/Mlucas) | All Cores, Core by Core, Cooling, Processor and Memory | x86-64 and aarch64 |
| [OpenDCDiag](https://github.com/opendcdiag/opendcdiag) | Processor Diagnostic | x86-64 only |
| Cautes memory engine | Memory, Processor and Memory | x86-64 and aarch64 |

Mlucas computes results whose answers are known and checks them. OpenDCDiag runs a battery of many
small tests, each for a group of instructions. The Cautes memory engine writes patterns over the
memory and reads them back.

## The six tests

| Test | What it does | Default length |
| --- | --- | --- |
| All Cores | One verifying worker on every logical CPU at the same time: the most load and heat. A result per logical CPU. | 1 hour |
| Core by Core | Loads one physical core at a time and steps through the cores. A core that works alone runs at its highest clock and voltage, which is where many undervolted processors fail. | 1 round, 3 minutes on each core |
| Processor Diagnostic | Many small tests of instruction groups. Less heat than the other tests, and the most detailed error reports. | 15 minutes |
| Memory | Eight pattern tests over most of the free memory, in rounds. An error reports the address and the bits that differed. | 4 rounds |
| Cooling | The hottest load on every logical CPU until the slowest temperature stops rising. The result names the limit that holds the processor back. | Until the temperatures settle, at most 45 minutes |
| Processor and Memory | Large computations next to the memory test, for a machine that fails only when everything is hot. | 1 hour |

### Requirements

A test that cannot run on this machine is shown as not available, with the reason.

- **Processor Diagnostic** needs a 64-bit x86 processor with AVX2, FMA and BMI2.
- **Cooling** needs a processor temperature sensor that reports a value.
- **Memory** and **Processor and Memory** need at least 64 MiB free beyond the memory Cautes leaves
  to the rest of the system.
- Every test needs its engine to be installed.

## Options

Every change on a test's setup page takes effect at once and updates the estimate.

### Duration

For every test but Cooling, **Run** sets the length:

| Choice | Notes |
| --- | --- |
| For 15 minutes, For 1 hour, For 8 hours | A fixed time. |
| For a custom time | 1 to 2880 minutes. |
| For a number of rounds | 1 to 100 rounds. Core by Core and Memory only. |
| Until stopped | Runs until you stop it. The result says how long it ran. |

Cooling ends by itself when the temperatures have settled. Its options are:

| Option | Default | Range |
| --- | --- | --- |
| Maximum Time | 45 minutes | 10 to 180 minutes, in steps of 5 |
| Settled When | Automatic: the slowest sensor | Any temperature sensor that reports a value |

### Processor

All Cores, Core by Core and Processor and Memory share these options. Processor Diagnostic has only
**Logical CPUs**.

| Option | Default | Choices |
| --- | --- | --- |
| Computation Size | All sizes, in turn (Large for Processor and Memory) | Small: in the cache, most heat; Medium; Large: also exercises memory |
| Instruction Set | Automatic: the widest set the processor has, at most AVX2 | SSE2, AVX2 or AVX-512, each where the processor has it |
| Logical CPUs | All of them | Any set of logical CPUs. Not for Core by Core, which chooses cores instead. |

The computation sizes are the lengths of the computations Mlucas runs. Small ones stay in the cache
and make the most heat; large ones also exercise the memory.

### Core by Core

| Option | Default | Choices |
| --- | --- | --- |
| Time on Each Core | 3 minutes | 0.5 to 30 minutes, in steps of 0.5 |
| Order | In sequence | In sequence; Alternating, distant cores; Random; Preferred cores first (only where the system ranks the cores) |
| Load Both Threads of a Core | Off: one thread per core, so the core reaches its highest clock | On or off. Shown only when a core has more than one thread. |
| Load Pattern | Steady | Steady; Load and Idle; Rapid Load and Idle |
| Cores to Skip | None | Any cores |

The load patterns:

- **Steady**: the load runs without a break.
- **Load and Idle**: pauses the load for 1 s after every 10 s, so the core keeps leaving and
  reaching its boost.
- **Rapid Load and Idle**: alternates 0.5 s of load and 0.5 s idle, so the clock and the voltage
  change twice a second.

The patterns follow CoreCycler's method: the moves between idle and load are where some undervolted
cores fail. Cautes did not measure how many more failures they find than Steady. **Time on Each
Core** counts the pauses too, so a core is under load for less of it.

In rounds, each round goes once through the cores that are not skipped, so the test takes the time
on each core, times the cores, times the rounds. With a fixed time it goes through the cores as
often as the time allows. "Random" shuffles the order again for every round.

### Memory

| Option | Default | Range |
| --- | --- | --- |
| Memory to Test | Most of what is free | From 1 GiB to what is available less a headroom, in steps of 0.5 GiB |
| Threads | One per physical core | 1 to the number of logical CPUs |
| Pattern Tests | All eight, in the standard order | Any of the eight, in any order |

The eight pattern tests, in the standard order: Own address, Mirror copy, Random data, Jumps, Block
sequential, Moving inversions, Walking bits and Hold. Hold writes a pattern, waits several seconds
and reads it back.

By default the memory engine takes the available memory less a reserve of a tenth of all memory.
The reserve is never smaller than the headroom: 1 GiB, or a quarter of all memory on a machine with
less than 4 GiB. It takes its memory in steps and pauses when the system comes under memory
pressure.

Processor and Memory has only **Memory to Test** of this group. Its default leaves room for the
Mlucas processes that run next to the memory test.

### Safety and errors

These rows on a setup page are the same settings as in Preferences, not options of one run.

| Setting | Default |
| --- | --- |
| Stop at the Processor's Limit (when the processor reports a limit) | On |
| Stop Above a Temperature (when it reports none) | Off; **Stop At** 50 to 110 °C, 95 °C until you set a value |
| Stop When Switched to Battery (laptops) | On |
| When an Error Is Found | Continue, to find every failing core |

## Sequences

A sequence runs tests one after another, each with its own options. The Test view lists the
sequences with their estimate on this machine.

### Built-in sequences

| Sequence | Steps | Length |
| --- | --- | --- |
| Quick Check | All Cores for 10 minutes; Memory for 1 round | 10 minutes plus one memory round |
| Overnight | All Cores for 1 hour; Core by Core for 2 rounds with 3 minutes on each core; Memory for 4 rounds; Processor and Memory for 1 hour | 2 hours, plus 6 minutes per core, plus four memory rounds |
| Undervolt Check | Core by Core for 1 round with 3 minutes on each core, one thread per core and the load pattern Load and Idle; All Cores for 1 hour; Processor and Memory for 1 hour | 2 hours plus 3 minutes per core |

Each built-in sequence runs once and goes on to the next step when a step fails. A step takes the
test's defaults for every option the table does not name. The length of a memory round depends on
the amount of memory and the machine.

Undervolt Check is for a processor tuned by hand: the moves between load and idle, and the long
loads after them, are where an undervolt that passes a steady load can still fail.

### Your own sequences

**New Sequence** in the Test view creates a sequence with one step, All Cores for 15 minutes.
**Duplicate** copies any sequence, a built-in one included, as your own. A sequence of your own can
be edited and deleted; a built-in one can only be viewed.

| Setting | Range |
| --- | --- |
| Steps | 1 to 100 |
| Repeat | 1 to 50 times through the whole sequence |
| When a Step Fails | Go on to the next step (the default), or stop the sequence |
| Name | Not blank, at most 200 characters |

With "Stop the sequence", the failing step runs to its end, then the sequence ends as failed. Only
the last step can run until stopped. A step whose test is not available on this machine is skipped,
and the estimate leaves it out.

## What an error is

Each test reports only the errors its engine can prove:

| Test | An error is |
| --- | --- |
| All Cores, Core by Core, Cooling, Processor and Memory | A wrong result of a Mlucas computation, a Mlucas worker that crashed, or one that hung (stopped reporting progress) |
| Processor Diagnostic | An OpenDCDiag test that failed, with the logical CPU it ran on |
| Memory, Processor and Memory | A word read back with another value than was written: the address, the expected and the read value, the bits that differ, and whether a second read was wrong again |

During any test, an error the kernel counts also fails the run: a machine check, a deferred error,
or a memory error, corrected or not. The kernel does not say which core it was. Throttling is
logged as an event, not counted as an error.

The memory test cannot tell which module holds a failing address.

## What ends a run

A run ends when its time or rounds are done, when Cooling settles or reaches its maximum time, or
when one of these happens:

- **Stop**: you stop it with the Stop button or Ctrl+period. The run ends as Stopped, which is not a
  pass, or Failed if it had found an error.
- **Stop at the first error**: with **When an Error Is Found** set to "Stop at the first error", the
  whole run ends at the first error, whatever its sequence says. The default is to continue, to find
  every failing core.
- **Temperature limit**: the processor's package temperature reaches the limit in force. That is the
  value you set, else the limit the processor reports. Some processors report no limit; then only
  their own protection applies until you set a value.
- **Switched to battery**: a laptop switches from mains to battery during the run. With the setting
  off, the run goes on and logs the switch.
- **Short of memory**: during a memory test the system starts swapping or comes under memory
  pressure, so the memory engine gives its memory back.

The last three are safety stops: they end the run as Aborted, or leave it Failed if it had already
found an error. They apply while a memory test is still taking its memory, too. See
[Getting started](getting-started.md#what-the-verdicts-mean) for every verdict, and
[the command line](command-line.md) to run tests from a terminal.
