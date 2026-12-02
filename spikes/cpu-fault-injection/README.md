# CPU engine fault injection

Spike tooling for [03-cpu-fault-injection.md](../../docs/internal/research/spikes/03-cpu-fault-injection.md),
not part of the application. It flips one bit inside a running, unmodified engine and records
whether the engine reports an error, crashes, hangs or carries on.

```bash
../cpu-engine-validation/run.sh --prepare-only   # builds the engines, no root
./campaign.sh --quick                            # a tenth of the trials, about 10 minutes
./campaign.sh                                    # 588 trials, about 40 minutes on 12 cores
./summary.py                                     # tables from the results
```

No root is needed: the engine is started by the injector, and the default ptrace policy
(`kernel.yama.ptrace_scope = 1`) lets a process trace its descendants. x86-64 only. It does not
work inside a Flatpak, where `ptrace` is blocked.

## Files

- `inject.py`: one engine, one mode, N trials. `./inject.py --help` lists the options;
  `--mode` is `control`, `simd`, `mem` or `gpr`. The engines are run through
  `../cpu-engine-validation/engine.sh`, which also decides pass, fail or crash.
- `campaign.sh`: all engines and modes with the trial counts used for the spike document.
  `CPUS=0-3 ./campaign.sh` uses fewer cores.
- `summary.py`: outcome counts, detection delay, and how failures were reported.

Results are appended to `~/.cache/gst-spike/fault-injection/results.tsv`; the output of every
trial is kept next to it under `<engine>/<mode>/trialNNN/`. Each trial is reproducible from its
seed (`--seed`, with the trial number), as far as the timing allows.

## Notes

- Do not run it together with `../cpu-engine-validation/run.sh`: that script takes cores away
  from the rest of the system, and this load lowers the boost frequency of the core it tests.
- Only threads that are on a CPU at that moment are chosen. Mlucas hands work back and forth
  between two threads, and a waiting thread holds nothing in its SIMD registers.
- Engine processes are recognised by their executable, because OpenDCDiag runs every test in a
  short-lived child process with renamed threads.
- A hang costs the dwell time plus two minutes before the trial is given up.
