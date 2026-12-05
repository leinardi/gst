# Heat series of spike 3

The recordings of [spike 3](../../../../docs/internal/research/spikes/05-cpu-heat.md), copied
unchanged from `~/.cache/gst-spike/heat/` on the machine that ran it: one line every two seconds,
tab-separated, a header naming the columns. The tests of `engine::safety` check that no safety stop
fires on them; task 10 classifies them.

| File | Machine | Source |
| --- | --- | --- |
| `desktop-5950x.tsv` | Ryzen 9 5950X, custom water loop | `samples.tsv` |
| `laptop-13700h.tsv` | Core i7-13700H laptop | `laptop1/samples.tsv` |
| `laptop-6600u.tsv` | Core i7-6600U laptop | `laptop2/samples.tsv` |
| `nas-5655g.tsv` | Ryzen 5 PRO 5655G NAS | `nas1/samples.tsv` |
| `nas-e2124g.tsv` | Xeon E-2124G NAS | `nas2/samples.tsv` |

The columns; an empty field is a value the machine does not have:

| Column | Meaning |
| --- | --- |
| `time` | Wall-clock time of the line |
| `load` | What ran: `idle`, or the load of the trial (`mprime-avx2-small`, `mlucas-sse2-small`, `spin`, …) |
| `phase` | `load` while it ran, `cool` after it |
| `second` | Seconds into the phase |
| `tctl` | The processor's temperature, °C: `k10temp` Tctl on AMD, the `coretemp` package on Intel |
| `tccd1`, `tccd2` | The temperatures of the core dies, °C (AMD) |
| `water_in`, `water_out` | The coolant temperatures, °C (desktop) |
| `vrm_temp` | The voltage regulator's temperature, °C (desktop) |
| `volts`, `amps`, `watts` | Core voltage, current and their product, from the board's sensors (desktop) |
| `rapl_watts` | Package power from RAPL |
| `ppt_watts` | Package power from the AMD sensor (NAS) |
| `battery_watts` | Power drawn from the battery (laptops) |
| `mhz`, `mhz_p`, `mhz_e` | Mean clock of all CPUs, of the performance cores, of the efficient cores |
| `busy` | Share of all CPUs busy, from 0 to 1 |
| `throttle_ms` | Throttle time the kernel counted, in milliseconds (Intel) |
