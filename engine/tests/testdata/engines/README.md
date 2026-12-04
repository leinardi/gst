# Engine fixtures

What the engines wrote, byte for byte, for the parsers of `engine::driver`
(`engine/tests/parsers.rs`). The hooks that tidy files leave `testdata/` alone; the OpenDCDiag
logs are YAML but named `.log`, so that the YAML hooks do not rewrite or reject them.

| File | What | Source |
| --- | --- | --- |
| `mlucas-pass.jsonl` | Two passes of the 64K self-tests, all passed | `mlucas-avx2 -fft 64 -iters 1000 -cpu 2 -shift 0 -loop 2 -report …`, Devel Flatpak, development machine, 2026-12-04 |
| `mlucas-roundoff.jsonl` | One pass at 16K: two radix sets passed, one rejected for its round-off with a correct residue | `mlucas-avx2 -fft 16 -iters 1000 -cpu 2 -shift 0 -loop 1 -report …`, as above |
| `mlucas-failed-carry.jsonl` | A failure with `ERR_CARRY` | Spike 5, the injection campaign in the sandbox: `mlucas-sse2/mem/trial043` |
| `mlucas-failed-roundoff.jsonl` | A failure with `ERR_ROUNDOFF` | Spike 5, `mlucas-sse2/mem/trial009` |
| `mlucas-failed-residue.jsonl` | A failure with `ERR_INCORRECT_RES64` | Spike 5, `mlucas-sse2/mem/trial005` |
| `mlucas-truncated.jsonl` | `mlucas-pass.jsonl` cut in the middle of its sixth line | Cut by hand |
| `opendcdiag-pass.log` | A passing run: 149 tests passed, one skipped, `exit: pass` | `opendcdiag --cpuset=2 -T 1s -Y -o - --retest-on-failure=0 -e eigen_gemm_double14 -e zlib`, Devel Flatpak, development machine, 2026-12-04 |
| `opendcdiag-skip.log` | Every test skipped, exit status 0 and `exit: pass`: a run that proves nothing | `opendcdiag --cpuset=2 -T 1s -Y -o - --max-test-count=2 -e ifs -e ifs_array_bist --disable=mce_check --disable=smi_count`, as above |
| `opendcdiag-fail.log` | A failure with a data miscompare on logical CPU 1, then its retests, `exit: fail` | Spike 1c, `fault-injection/opendcdiag/mem/trial043/run.yaml` (same commit, host build) |
| `opendcdiag-cut.log` | `opendcdiag-pass.log` cut in the middle of the `result` line of its 40th entry | Cut by hand |
| `garbage.txt` | Lines of the right shape with wrong values, and lines of no shape | Written by hand |

The worker's fixture is its golden file, `ramtest/tests/golden/session.jsonl`, read where it is.
