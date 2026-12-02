# RAM engine prototype

Spike tooling for [04-ram-engine.md](../../docs/internal/research/spikes/04-ram-engine.md), not
part of the application. `ramspike` is a prototype of the native memory test engine: one
anonymous mapping, one thread per CPU, tests that know the value every word must hold, and no
dependence on locking the memory. The other scripts measure it and inject faults into it.

```bash
cargo build --release
./target/release/ramspike --size-mib 4096          # one round of all tests on 4 GiB
./target/release/ramspike --secs 600               # 10 minutes on all the memory it may take
./bench.py --size-mib 8192                         # the same run as a table per test
./flip.py --mode stuck --trials 50                 # force bits from outside, expect reports
./measure.sh                                       # everything in the spike document, 35 min
```

No root is needed for any of it. `ramspike --help` lists the options.

## What ramspike does

- Maps the memory (`--size-mib`, or what `MemAvailable` says less a reserve of 10 % of the RAM,
  at least 1 GiB), asks for transparent huge pages and tries `mlock`, which fails above what
  an unprivileged process may lock: 8 MiB on some systems, an eighth of the RAM on others. It
  carries on unlocked.
- Raises its own `oom_score_adj` to 1000, so the kernel kills it first when memory runs out.
- Gives each thread its own part of the mapping and runs the tests on it, round after round.
- Once a second reports progress and stops when its own memory starts going to swap
  (`--max-swap-mib`) or the system reports memory pressure (`--max-psi`): a swapped page is read
  back from disk, which tests the disk and stalls the desktop.
- Exits with 0 (no error), 1 (errors found), 2 (could not start) or 3 (stopped by swap or
  pressure).

## Tests

A round runs them in this order. "Passes" is how often a round reads or writes the memory.

| Test | Passes | What it does |
| --- | --- | --- |
| `own_address` | 4 | every word holds its own address, then the complement |
| `mirror_copy` | 3 | random data copied from one half to the other and back inverted |
| `random` | 4 | random data, then its complement |
| `jump` | 2 | 4 KiB blocks written in one scattered order and verified in another |
| `block_seq` | 32 | all bytes set to one value; 16 of the 256 values per round |
| `moving_inv` | 12 | check the old value and write its complement, upwards then downwards |
| `walking_bits` | 32 | a single one, and a single zero, in every word; 8 of 64 positions per round |
| `hold` | 4 | all ones, then all zeros, left alone for `--hold-secs` before reading back |

`--backend crate` runs the 20 tests of Mozilla's [memtest](https://crates.io/crates/memtest)
crate on the same threads instead, for comparison.

## Events

One JSON object per line on stdout: `start` (size, threads, address of the mapping, whether it
is locked), `test` (a thread finished a test), `progress` (once a second: GiB moved, errors,
own swap, memory pressure, `MemAvailable`, huge pages), `error` and `end`.

```json
{"event":"error","secs":12.345,"thread":3,"test":"block_seq","address":"0x7f12a4c01238",
 "expected":"0x1010101010101010","actual":"0x1010101010101000","xor":"0x0000000000000010",
 "reread":"same"}
```

`reread` says what a second read of the same word gave: `same` (the wrong value is stored),
`correct` (it was read wrong once) or `other`. The address is virtual; an unprivileged process
cannot learn the physical one. Only the first 200 errors are printed in detail
(`--error-details`); `end` has the total and how often each bit position was wrong.

## Files

- `src/patterns.rs`: the tests, and unit tests that flip a bit between every write and its
  verification and expect the report (`cargo test`).
- `src/main.rs`: options, threads, the monitor loop. `src/region.rs`: the mapping.
  `src/system.rs`: what is read from `/proc`. `src/report.rs`: counters and events.
  `src/reference.rs`: the `memtest` crate backend.
- `bench.py`: runs `ramspike` with the given options and prints seconds and GiB/s per test.
- `flip.py`: fault injection from outside through `/proc/PID/mem`; `--mode transient` flips a
  bit once, `--mode stuck` keeps forcing a bit to one value. It checks that every reported
  error is one of its faults. `./flip.py --help` lists the options.
- `measure.sh`: the runs behind the numbers of the spike document. Results go to
  `~/.cache/gst-spike/ram`.

## Notes

- `flip.py` does not work inside a Flatpak, where writing another process's memory is blocked.
- A flipped bit that lands after a word was verified is overwritten by the next write and
  cannot be noticed by any tester, so `transient` never reaches 100 %.
- Testing all the available memory takes page cache away from the rest of the system for the
  duration. Start with an explicit `--size-mib` when the machine is in use.
