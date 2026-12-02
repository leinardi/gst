# CPU heat comparison

Spike tooling for [05-cpu-heat.md](../../docs/internal/research/spikes/05-cpu-heat.md), not part
of the application. It runs one load after another on all logical CPUs and records how much
power the CPU draws and how hot it gets, to see which engine can serve as a cooling test.

```bash
../cpu-engine-validation/run.sh --prepare-only   # Mlucas, OpenDCDiag, mprime; no root
(cd ../ram-engine && cargo build --release)
./prepare.sh                                     # builds stress-ng; no root
./heat.py                                        # 15 loads, about 23 minutes
./heat.py --loads idle,mlucas-avx2-small --secs 300
```

No root is needed. What is sampled, every 2 s:

- `k10temp`: Tctl and the two die temperatures.
- `asus_wmi_sensors`, where the board has it: output current and voltage of the CPU voltage
  regulator (their product is the power of the cores, without the SoC rail), the water
  temperatures and the regulator temperature. Without this driver those columns stay empty.
- The mean clock of all CPUs and the share of CPU time in use.
- RAPL package power, only when the script runs as root.
- On Intel: the package temperature from `coretemp`, the mean clock of performance and of
  efficiency cores, and the share of time the kernel counted as thermally throttled.
- On a laptop running on battery: what the battery delivers.

Each load runs for `--secs` (60) and is followed by `--cool` (30) seconds of idle. The summary
uses the second half of each load. With a water loop the water keeps warming for the whole
session, so the summary also gives the CPU temperature above the water.

## Files

- `heat.py`: the loads (`LOADS` at the top) and the sampling. `./heat.py --help`.
- `mlucas-loop.sh`: Mlucas self-tests on one logical CPU until killed; one per CPU makes the
  all-core load.
- `prepare.sh`: stress-ng at a pinned release.

Results go to `~/.cache/gst-spike/heat`: `samples.tsv` (every sample), `summary-HHMMSS.tsv`
(one line per load) and `run/<load>/` (what the engines printed).

## Notes

- Do not poll `asus_wmi_sensors` faster than once a second; the kernel documentation warns
  that some boards misbehave.
- The top loads bring a Ryzen 5950X to its 90 °C limit even on a custom water loop. The CPU
  then lowers its clock by itself; nothing here needs to intervene.
