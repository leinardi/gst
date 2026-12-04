# SPD images

Published SPD images the decoder of `machine::spd` is checked against (`machine/tests/spd.rs`).
Each comes from a project whose licence allows it here, at a pinned commit. The DDR4 images of the
tests are built field by field in the test itself: no published DDR4 image under a compatible
licence was found, and the real ones of the development machine come with its capture.

| File | Source | Licence | Changed |
| --- | --- | --- | --- |
| `ddr5-5600-jedec.bin` | [DDR5SPDEditor], `SPD examples/Sample DDR5 5600.spd` | GPL-3.0 | No |
| `ddr5-5600-xmp-expo.bin` | [DDR5SPDEditor], `SPD examples/Sample DDR5 5600 - EXPO XMP Hybrid.spd` | GPL-3.0 | No |
| `teamgroup-ud5-6000.bin` | [DDR5SPDEditor], `SPD examples/DDR5 XMP+EXPO.spd` | GPL-3.0 | Serial zeroed |

[DDR5SPDEditor] is at commit `3513e3bffaa69629d85b9ffb4c471f19f15f724e`.

- The two samples are images the editor wrote: a DDR5-5600 module with only the JEDEC settings,
  and the same one with an XMP 3.0 and an EXPO profile at 6400 MT/s. The editor's own tests assert
  their clock period of 357 ps and that the second carries both blocks.
- `teamgroup-ud5-6000.bin` is the dump of a Team Group UD5-6000 module: JEDEC DDR5-4800, two XMP
  3.0 profiles named `TG-6000-38-38-78` and `TG-5600-40-40-84`, and the same two as EXPO
  profiles. Its four serial bytes (517 to 520) are zeroed here; no CRC covers them.

[DDR5SPDEditor]: https://github.com/edlf/DDR5SPDEditor
