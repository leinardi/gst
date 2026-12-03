# Spike 5: the engines as Flatpak modules, with the Mlucas patch set

Run on 2026-12-02 on the development machine (Ryzen 9 5950X, kernel 7.0). Tooling:
[spikes/engine-modules](../../../../spikes/engine-modules/README.md).

It answers two questions that the decisions of 2026-12-02 left open: do Mlucas and OpenDCDiag
build as Flatpak modules and run with no permissions, and can a small patch set make Mlucas
report its result in a way a program can rely on?

## Result in short

- Both engines build inside `org.gnome.Sdk//51` (GCC 16.2, glibc 2.44) from pinned commits,
  with no network access during the build, and run in a sandbox with no permissions at all.
  The installed application is 14.6 MB.
- Four patches to Mlucas, 134 added lines, give it an exit status, a machine-readable report,
  a loop mode and a fix for a hang. With them, all 84 injected faults that Mlucas noticed were
  reported through the exit status and the report, at most 0.9 s after the fault.
- A verdict needs no table of expected results. The earlier plan to ship the expected number
  of accepted radix sets per FFT length is obsolete.
- Three things came up that were not expected: looping the self-tests fails on a healthy CPU
  unless the residue shift is fixed (a known bug in Mlucas and a limit of its self-test),
  OpenDCDiag aborts at start with Flatpak's default compiler flags, and a hang is still
  possible, so the application keeps its watchdog.

## The modules

| Module | Source | Build | Installed |
| --- | --- | --- | --- |
| `mlucas` | Git commit `de5f779` plus 4 patches | `makemake.sh <mode> no_gmp`, once per mode | `mlucas-sse2`, `mlucas-avx2`, `mlucas-avx512`, about 4 MB each |
| `opendcdiag` | Git commit `f428e9a`, unpatched | Meson, release | `opendcdiag`, 2.9 MB |
| `boost-headers` | Boost 1.90.0 archive (171 MB) | headers copied | nothing |
| `eigen` | Eigen 3.4.0 archive | CMake | nothing |

- **Permissions**: none. `flatpak info --show-permissions` prints nothing.
- **Libraries**: Mlucas needs only `libc` and `libm`. OpenDCDiag also needs `libstdc++`,
  `libgcc_s`, `libz` and `libzstd`, all of which are in the runtime.
- **Licences**: flatpak-builder records the licence files of each module on its own, under
  `/app/share/licenses/<app id>/<module>/`.
- **Debug information** goes to a separate extension (73 MB) that users do not install.
- **Speed**: the SDK build is as fast as a build with the host compiler (GCC 15.2). 1000
  iterations of all radix sets, AVX2, one core: 1.41 s against 1.42 s at 64K, 23.9 s against
  23.9 s at 512K.
- **Three Mlucas binaries, chosen at run time.** With an explicit mode `makemake.sh` does not
  use `-march=native`, so the build machine does not leak into the binaries. The SSE2 build
  runs on every x86-64 CPU. The application picks the best one from the CPU flags in
  `/proc/cpuinfo`.
- **The AVX-512 binary** was built but could not be run: no machine at hand has AVX-512. On
  this CPU it stops at start with an assertion and exit status 134, which is a clean refusal.

### What had to be solved

1. **Compiler flags.** Flatpak passes the flags of the SDK to every module, among them
   `-O2` and `_FORTIFY_SOURCE=3`. Both modules set `cflags-override` and build with the flags
   their own build systems choose (for Mlucas `-O3`).
2. **OpenDCDiag aborts before `main` with `_FORTIFY_SOURCE=3`**: `*** buffer overflow detected
   ***`. It replaces `malloc` with a wrapper that clears `malloc_usable_size()` bytes of every
   block, which is more than the size that was asked for, and level 3 checks against that
   size. Level 2, which OpenDCDiag sets itself, does not. The first allocation comes from
   the C++ runtime, so not even `--version` works. A 15-line program with the same wrapper
   confirms it: built in the SDK with level 2 it runs, with level 3 it aborts with the same
   message. glibc documents that `malloc_usable_size` and level 3 do not go together, so
   upstream may see this as a matter of build flags; it only shows where a distribution
   forces level 3 on.
3. **Eigen** has to be installed with CMake, because OpenDCDiag looks for it with pkg-config;
   copying the headers is not enough. Boost is found by its headers alone.
4. **Boost is a 171 MB download** for three header families. It is the common way on Flathub
   and only costs build time.

### OpenDCDiag and `-F`

Spike 1c saw OpenDCDiag run on after a failure although `-F` (stop at the first failure) was
given. That is not a bug. After a failure it runs the same test again, by default many times,
and stops when those runs are done: in a trial of spike 1c, one failed run of
`eigen_gemm_float_dynamic_square` is followed by 20 runs of it that pass. With
`--retest-on-failure=0` and a test that always fails, it stops after 48 ms; without the
option, after 0.16 s and 11 failed runs. The application can choose: stop at once, or keep
the retests, which tell a fault that repeats from one that does not.

### Limits of OpenDCDiag

- x86-64 only in this manifest (`only-arches`).
- Built with `-Dselftests=false`, which leaves out the tests of its own framework that fail on
  purpose. `--list-tests` shows the same 22 tests as before, and a 10 s run on one core
  passed (288 test runs passed, 2 skipped).
- Its build targets Haswell by default (`-march=haswell`), so the binary needs AVX2, FMA and
  BMI2. The application has to hide it on older CPUs, again from the CPU flags. This was read
  in its build file, not tested: all five test machines are new enough.

## The patch set for Mlucas

In [spikes/engine-modules/patches/mlucas](../../../../spikes/engine-modules/patches/mlucas),
as `git format-patch` files against the pinned commit, ready to be offered upstream.

| Patch | Change |
| --- | --- |
| 0001 threadpool | A failed `pthread_cond_wait` reports the error and aborts |
| 0002 exit status | A self-test exits with status 1 when a radix set failed |
| 0003 `-loop N` | Repeats the self-tests in one process; 0 means until one fails |
| 0004 `-report FILE` | Appends one JSON object per line with the outcome |

### What counts as a failure

Spike 1c left this open, because Mlucas rejects some radix sets for their round-off error on a
healthy CPU (two of three at 16K), and the same message appeared for most injected faults.
The two cases differ in a way the code can see:

- A rejection on a healthy CPU **completes** the run with the **correct residue**. Only the
  error level (0.4375 at 16K) is above what Mlucas accepts for production use.
- A fault **halts** the run (`ERR_ROUNDOFF` with an error of 0.5, or `ERR_CARRY`) or ends with
  a **wrong residue** (`ERR_INCORRECT_RES64`).

Patch 0002 counts only the second kind. The report names them apart: `"status":"roundoff"` for
the first, `"status":"failed"` with the error code for the second. So the verdict is simply
"a radix set failed", and no table of expected results has to be shipped.

### The report

```json
{"type":"radix_set","pass":0,"number":"M1327099","fft_k":64,"radix_set":0,"radices":[64,32,16],"iters":1000,"status":"passed","error":null,"max_err":0.289062500,"seconds":0.277}
{"type":"fft_length","pass":0,"fft_k":64,"passed":5,"tested":5}
{"type":"done","passes":1,"failed":0}
```

`status` is `passed`, `roundoff`, `skipped` (a radix the build or CPU does not support) or
`failed`. The file can be a FIFO or a descriptor inherited from the application
(`-report /dev/fd/3` was tested in the sandbox). It must not be `/dev/stdout`: Mlucas prints its
start-up information there, not on stderr like the rest.

### The loop

- 20 passes at 64K take 30.9 s as 20 program starts and 28.2 s with `-loop 20`, of which 28.0 s
  are computation. The core is busy 99 % of the time instead of 91 %.
- Memory does not grow: 7.9 MB resident after 3 s, 43 s and 83 s (277 passes).
- Only the first pass writes `mlucas.cfg`, so the file does not grow either. Mlucas still
  needs a writable current directory for it.
- The text output is about 1 kB per radix set. A long run has to drain it or discard it.
- `-s tiny` (32 FFT lengths, 8K to 120K) works with `-loop`: two passes at 100 iterations took
  9.2 s. So one process can cycle through many lengths. `-s small` (120K to 1920K, which
  reaches into RAM) uses the same code and was not run.
- A looping run stops at the first failed radix set. Without that it finished the pass first,
  which at 512K took longer than the 30 s limit of 11 trials.

### Looping needs `-shift 0`

Mlucas shifts the starting value of each test by a number of bits and continues with the shift
the previous test ended with. Started fresh, the sequence is always the same, which is why the
self-tests are reproducible. In a loop the shifts keep changing, and on this healthy CPU:

- at 8K the 48th pass aborts with an assertion (`Input a[j] noninteger`),
- at 16K the 16th pass halts with a fatal round-off error.

Both happen at the same pass every time, and both were reproduced with the unpatched Mlucas of
the pinned commit in a fresh process, so they come neither from the hardware nor from the
patches:

- **The assertion is a known bug in Mlucas.** `Mlucas -fft 8 -iters 100 -radset 0 -shift 56`
  aborts, in the SSE2 and the AVX2 build. At 8K every shift from 43 to 63 does (1 to 42 and
  64 to 140 do not); at 16K, 32K, 64K and 128K shifts 56 and 57 do. Upstream has an open pull
  request, [#389](https://github.com/primesearch/Mlucas/pull/389), that describes the same
  message and the same ranges: a seed shifted into one particular word is weighted twice. It
  was not merged when this was written. It was tried afterwards: with it, every shift listed
  here passes in both builds.
- **The round-off error is a limit, not a bug.** `Mlucas -fft 16 -iters 1000 -radset 1 -shift
  296426` reaches an error of 0.5 at iteration 223 in the AVX2 build and halts. The SSE2 build
  reaches 0.4375 at the same iteration and finishes with the correct residue. The self-test
  uses the largest exponent the FFT length allows, so there is no margin, and the shift
  decides on which side a radix set falls.

With `-shift 0` every pass is the same computation: 300 passes at 8K and 100 at 16K gave
identical results, and 24 control trials of 30 s were clean. The application always passes
`-shift 0`. That also keeps it clear of the assertion until the fix is in a commit we pin.

## Validation by fault injection

The method of [spike 1c](03-cpu-fault-injection.md), with the patched Mlucas run as
`-fft L -iters 1000 -cpu N -shift 0 -loop 0 -report FILE` and judged **only** by its exit status
and the report, never by the text.

| Build | Mode | Trials | Detected | Crash | Masked | Hang |
| --- | --- | --- | --- | --- | --- | --- |
| AVX2 | control | 12 | 0 | 0 | 12 | 0 |
|  | simd | 60 | 20 | 0 | 40 | 0 |
|  | mem | 48 | 15 | 0 | 33 | 0 |
|  | gpr | 24 | 2 | 9 | 13 | 0 |
| SSE2 | control | 12 | 0 | 0 | 12 | 0 |
|  | simd | 60 | 20 | 2 | 38 | 0 |
|  | mem | 48 | 26 | 1 | 21 | 0 |
|  | gpr | 24 | 1 | 9 | 13 | 1 |

- **All 84 detections** came as exit status 1 together with a `failed` line: 72
  `ERR_ROUNDOFF`, 8 `ERR_INCORRECT_RES64`, 4 `ERR_CARRY`. No run had an error in its text
  that the status and the report did not show.
- **No false alarm** in 24 control trials, which include 16K and 32K with their round-off
  rejections.
- **The process ends at most 0.9 s after the fault** (median under 0.1 s). In spike 1c the
  delay was up to 5.4 s, and mprime needed up to 0.9 s.
- **21 crashes** from signals 11, 7 and 6, as before. A crash is a result.
- **One hang remains**: a pointer in `r15` moved by 64 bytes while the thread was inside
  libc. No error is returned in that case, so no check can catch it. The watchdog on progress
  stays necessary, and it has to look at the report, not at CPU use.

The same injection works on the binary **inside the sandbox** of the installed application
(the injector runs on the host and the sandboxed process is its descendant): 12 control trials
clean, and 29 of 84 SIMD and memory flips detected, all by exit status and report. The note in
spike 1c that `ptrace` is blocked holds only for a tracer inside the sandbox.

The hang of patch 0001 was reproduced without injection, by letting one `pthread_cond_wait`
fail: the unpatched program hung in 2 of 6 positions tried, the patched one aborts in all 6
with `threadpool: pthread_cond_wait failed`, in the sandbox too.

## Consequences for the application

- **How to run Mlucas**: one process per logical CPU under test, `mlucas-<mode> <-fft L | -s
  tiny | -s small> -iters 1000 -cpu N -shift 0 -loop 0 -report /dev/fd/N`, started in an empty
  directory of its own, text output discarded or kept in a small ring buffer.
- **Verdict**: `failed` line or exit status 1 means a computation error on that CPU; death by
  a signal means a crash on that CPU; no report line within a bound means a hang. A normal
  stop is the application killing the process.
- **Choice of binary** and whether OpenDCDiag is offered: from the CPU flags, at run time.
- **Engines cannot outlive the application in Flatpak**, where they are its children in the
  same sandbox. Outside Flatpak they can, so the application should also ask the kernel to
  kill them when it dies. Seen here the other way round: `flatpak run` killed with SIGKILL
  left 72 looping engines behind until `--die-with-parent` was added.
- **Both modules override Flatpak's compiler flags**, for the reasons given above. The final
  manifest should keep that, and OpenDCDiag cannot be built without it.

## Not done

- **Nothing was sent upstream during the spike.** The bugs were reported afterwards (the hang
  with patch 0001 as its fix, and the abort of OpenDCDiag); the
  [index](../README.md#upstream-reports) tracks them. The other three patches for Mlucas
  wait for the first release.
- **ARM**: the Mlucas module has an `asimd` build for aarch64, which was not built or run.
- **AVX-512** at run time, and OpenDCDiag on a CPU older than Haswell.
- **A Flathub build**: the manifest was built locally with flatpak-builder 1.4.8 only.
- A source fix for OpenDCDiag's `malloc` wrapper within the spike; the build flags are a
  workaround. A fix was proposed upstream afterwards, see the index.
- The sensitivity of Mlucas on a marginal CPU compared with Prime95 is unchanged by this
  spike: no failing core is available.
