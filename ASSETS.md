# Assets and provenance

Where each drawn or bundled asset comes from, and its licence.

## The ROM's title screen (T51b, 2026-12-04)
- `crates/ui/src/rom/art.rs`: the ROM title screen's font (64 glyphs, ASCII $20-$5F: 5x7 squared capitals, digits
  and punctuation with a 1-px drop shadow), a double-line frame with rounded corners (6 tiles), a square-wave divider
  tile, and play and stop icons. Drawn for Cartwave, stored as code (bit rows) and generated into the ROM's CHR. No
  third-party font or asset was used or traced. Licence: the project's (MIT OR Apache-2.0).
- `crates/ui/src/rom/art.rs` `nes_rgb`: our own NTSC-signal model of the NES palette, written from the NESdev
  description of the signal (levels per luminance, 12 phases). No palette file was copied.
