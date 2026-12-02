# Sandbox data probe

Spike tooling for [06-data-coverage.md](../../docs/internal/research/spikes/06-data-coverage.md),
not part of the application. `probe.py` checks which hardware data an unprivileged process can
read: about 110 items from `/proc`, `/sys`, `/run/udev`, five system calls and three D-Bus
properties. Run on the host and inside a Flatpak sandbox, it shows what the sandbox takes away.

```bash
./probe.py "my machine, host" > host.json

# Inside a sandbox with no permission at all, then with the udev database added.
# Any installed application will do; its runtime must have python3.
dir=$PWD
flatpak run --sandbox --filesystem="$dir:ro" --command=python3 \
    com.leinardi.gx52 "$dir/probe.py" "my machine, sandbox" > sandbox.json
flatpak run --sandbox --filesystem="$dir:ro" --filesystem=/run/udev:ro --command=python3 \
    com.leinardi.gx52 "$dir/probe.py" "my machine, sandbox + udev" > sandbox-udev.json

./compare.py host.json sandbox.json sandbox-udev.json     # a Markdown table
./compare.py --diff host.json sandbox.json                # only what differs
./compare.py --values host.json                           # with the first value read
```

It needs only the Python standard library, writes nothing and needs no root. To test another
machine, copy `probe.py` there, run the three commands and bring the JSON files back.

Each item records how many paths matched, how many could be read, and the first value. In the
table, `yes (20)` means 20 paths, all readable; `missing` means the path does not exist there;
`denied` means it exists and the process may not read it.

The results of the spike are in `~/.cache/gst-spike/probe`.

The JSON contains values read from the machine: CPU model, board and firmware names, memory
part numbers, the kernel command line. Serial numbers are not readable without root and are
not in it. Look at a file before sharing it.
