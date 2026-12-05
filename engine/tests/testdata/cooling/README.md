# Cooling recordings

Full-length Cooling tests taken with the harness in the Devel Flatpak, each the `samples.csv` of its record, unchanged: one line a second, the seconds into the run, the
mean clock of the logical CPUs in kHz, then every temperature and power channel of the machine by
`driver/device/channel`, in millidegrees Celsius and microwatts. `engine/tests/cooling.rs` settles
and classifies them.

| File | Machine | Taken |
| --- | --- | --- |
| `laptop-13700h.csv` | Core i7-13700H laptop (laptop 1), on mains, Mlucas Small on its 20 logical CPUs | 2026-12-05, a fixed 45 min (`--seconds 2700`, before the settling rule existed), from cold |
| `desktop-5950x.csv` | Ryzen 9 5950X on a custom water loop (the development machine), Mlucas Small on its 32 logical CPUs | 2026-12-05, `--seconds 4500`: it settled and ended itself after 45 min; the water started at 36 °C, warm from a run an hour before |
