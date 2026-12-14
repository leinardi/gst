# GST, interactive prototype: design reference

This is the design mockup of the Rust rewrite of GST, made in a visual design tool from the brief in
[`docs/internal/design/interface-brief.md`](../../docs/internal/design/interface-brief.md) and the
Adwaita design system, and exported as a standalone page. Treat it as a reference mockup, not as
production code: the markup and styles carry the design's values (colours, font sizes, spacing,
radii, layout), which the application reproduces with its own GTK 4 and libadwaita widgets.

What the review of the prototype settled is recorded under "Interface" in
[`docs/internal/research/README.md`](../../docs/internal/research/README.md).

## Contents

- `Main.dc.html`: the artboard "GST, interactive prototype". The window is on the left, the review
  controls on the right; they switch between the five machines and the states of the brief, and
  simulate the tray, notifications, a narrow window and the dark style. The review controls, the
  drawn top bar and the notification bubbles are not part of GST.
- `Notes.dc.html`: the design notes: structure, the rules a screen does not show by itself, and
  the elements that are not stock components, with their cost.
- `RunView.dc.html`, `CpuMap.dc.html`, `Graph.dc.html`: the components `Main.dc.html` uses for
  a run, the map of logical CPUs and the graph over time. Opened alone they show a placeholder.
- `gst.css`: the styles of the elements that are not stock components.
- `canvas.json`: the position of the artboards on the design canvas; not needed to view them.
- `ds/adw/`: the Adwaita design system the prototype is built on: tokens, components, symbolic
  icons and fonts.
- `assets/`: the one file uploaded to the design, the application icon.
- `support.js`: the runtime that renders the components in a browser; not part of the design.

Each `.dc.html` file is a design component: an `<x-dc>` template followed by a small logic class.

## Export

Exported on 2026-12-02 from the design canvas "GST prototype", and again on 2026-12-03 after a
revision that built the decisions of
[`docs/internal/ui.md`](../../docs/internal/ui.md#decisions-on-the-gaps), and again on 2026-12-12
after the loading states, the page without test engines and the "Animations" review switch were
aligned with the application (ui.md, "Loading"), and again on 2026-12-13 after the marks of the
preference rank were revised ("★" the best core of a cache group, "●" the second best), the graphs
drawn in the accent colour and the support report designed, its start alert giving the reason
GST got back, and again on 2026-12-14 after the "Pinned Sensors" graph of the Sensors view gained
its range switch (5 minutes, 30 minutes, 1 hour) and showed the time before GST was open, its
label then moved into the first panel's hatched area as in the application. The
files are byte-identical to the canvas, with one exception: `Main.dc.html` refers to the application icon as
`assets/c227fe26cde2eb1e56347caf2cfc4f8a.svg`, where the canvas has
`/_blob/c227fe26cde2eb1e56347caf2cfc4f8a` (three places). `support.js` is the runtime of the canvas
under the name the pages load it by.

## Viewing

Serve the folder and open `Main.dc.html`; browsers block the scripts over `file://`.

```sh
python3 -m http.server --bind 127.0.0.1 8000
```

Then open <http://127.0.0.1:8000/Main.dc.html>.
