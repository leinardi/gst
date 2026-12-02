# Engines as Flatpak modules

Spike tooling, not part of the application. It builds the two CPU engines inside the Flatpak
SDK, with the patch set for Mlucas, and checks the result in the sandbox. Findings are in
[07-engine-modules.md](../../docs/internal/research/spikes/07-engine-modules.md).

## Contents

| Path | What it is |
| --- | --- |
| `com.leinardi.gst.EngineSpike.json` | Manifest of an application with no permissions that only holds the engine binaries |
| `modules/mlucas.json` | Mlucas at the pinned commit with the patches: `mlucas-sse2`, `mlucas-avx2`, `mlucas-avx512` (x86-64) or `mlucas-asimd` (ARM) |
| `modules/opendcdiag.json` | OpenDCDiag at the pinned commit, unpatched, x86-64 only |
| `modules/boost-headers.json`, `modules/eigen.json` | Headers OpenDCDiag needs at build time; nothing of them is installed |
| `patches/mlucas/` | The patch set, as `git format-patch` files against commit `de5f779` |
| `build.sh` | Builds everything and installs it for the current user |
| `test/engine-patched.sh` | Runs the patched Mlucas and judges it by exit status and report only; drives the fault injection |
| `test/condfail.c` | Preload library that makes one `pthread_cond_wait` fail |
| `test/fortify-usable-size.cpp` | OpenDCDiag's `malloc` wrapper in 15 lines: runs with `_FORTIFY_SOURCE=2`, aborts with 3 |

## Build and run

Needs `flatpak-builder` and the GNOME 51 runtime and SDK. No root.

```sh
./build.sh
flatpak run --sandbox --command=sh com.leinardi.gst.EngineSpike -c '
    cd "$(mktemp -d)" &&
    mlucas-avx2 -fft 64 -iters 1000 -cpu 0 -shift 0 -loop 3 -report report.jsonl
    cat report.jsonl'
flatpak run --sandbox --command=opendcdiag com.leinardi.gst.EngineSpike --cpuset=c0 -T 10s -Y -o -
flatpak uninstall --user com.leinardi.gst.EngineSpike
```

The build state and a local repository go to `~/.cache/gst-spike/flatpak` (`GST_SPIKE_DIR`
changes that). `flatpak-builder --install` also updates the extensions of the runtime that are
installed for the user.

Both engine modules set `cflags-override`: they build with the flags of their own build
systems, not with the ones Flatpak passes to every module. OpenDCDiag aborts at start
otherwise (see the findings).

Mlucas writes `mlucas.cfg` into the current directory, so it has to be started in a writable
one. `flatpak run` leaves the sandbox running when it is killed with SIGKILL; add
`--die-with-parent` in scripts that stop an engine that way.

## What the patches add to Mlucas

| Patch | Effect |
| --- | --- |
| 0001 | A failed `pthread_cond_wait` aborts the program. Before, it lost a worker thread and hung. |
| 0002 | A self-test exits with status 1 when a radix set gives a wrong residue or is halted by an error. |
| 0003 | `-loop N` repeats the self-tests in one process (0: until one fails) and stops at the first failure. |
| 0004 | `-report FILE` appends one JSON object per line: every radix set, every FFT length, and the end. |

Use `-shift 0` with `-loop`: without it every test continues with the residue shift left by
the one before, and some shifts fail on a healthy CPU. Do not use `/dev/stdout` for the report:
Mlucas prints its start-up information there.

To change a patch, apply the set to a checkout of Mlucas at the pinned commit (`git apply`, or
`patch -p1`), commit each one, and export again. The author line is left out of the files:

```sh
git format-patch --no-signature --zero-commit -N -o patches/mlucas de5f779..HEAD
sed -i '/^From: .*<.*@.*>$/d' patches/mlucas/*.patch
```

## Tests

The patched source also builds outside Flatpak (`bash makemake.sh avx2 no_gmp` in a checkout),
which is what the fault injection of [../cpu-fault-injection](../cpu-fault-injection/README.md)
used first:

```sh
# <tools> holds mlucas/obj_avx2/Mlucas, a build of the patched source
python3 -I ../cpu-fault-injection/inject.py --engine mlucas-avx2 --mode simd --trials 60 \
    --cpus 0-11 --dwell 30 --tools <tools> --out <results> --engine-sh test/engine-patched.sh

# the same against the binary inside the sandbox of the installed application
ENGINE_FLATPAK=1 python3 -I ../cpu-fault-injection/inject.py --exe mlucas-avx2 \
    --engine mlucas-avx2 --mode simd --trials 48 --cpus 0-11 --dwell 30 --tools <tools> \
    --out <results> --engine-sh test/engine-patched.sh
```

The hang that patch 0001 removes can be reproduced without injection:

```sh
gcc -shared -fPIC -O2 -o condfail.so test/condfail.c
CONDFAIL_NTH=1 LD_PRELOAD=$PWD/condfail.so timeout 20 <Mlucas> -fft 64 -iters 100 -cpu 3
```

An unpatched Mlucas prints `pthread_cond_wait: : Success` and hangs; the patched one prints
`threadpool: pthread_cond_wait failed: Invalid argument` and aborts.
