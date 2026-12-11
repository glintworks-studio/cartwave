# Assets and provenance

Where each drawn or bundled asset comes from, and its licence.

## The ROM's title screen (T51b, 2026-12-04)
- `crates/ui/src/rom/art.rs`: the ROM title screen's font (64 glyphs, ASCII $20-$5F: 5x7 squared capitals, digits
  and punctuation with a 1-px drop shadow), a double-line frame with rounded corners (6 tiles), a square-wave divider
  tile, and play and stop icons. Drawn for Cartwave, stored as code (bit rows) and generated into the ROM's CHR. No
  third-party font or asset was used or traced. Licence: the project's (MIT OR Apache-2.0).
- `crates/ui/src/rom/art.rs` `nes_rgb`: our own NTSC-signal model of the NES palette, written from the NESdev
  description of the signal (levels per luminance, 12 phases). No palette file was copied.

## The app icon, Linux set (LX6, 2026-12-11)
- `assets/icons/hicolor/<size>/apps/cartwave.png` (16, 22, 24, 32, 48, 64, 128, 256 and 512 px) and
  `assets/icons/hicolor/scalable/apps/cartwave.svg`: the existing Cartwave icon, column A ("Chip, refined") of the
  locked icon board `docs/design/meeting-2026-11-26/cartwave-icon.html` (VISION.md "App icon"), the same drawing as
  `assets/icons/Cartwave.icns`. The set is the owner's, supplied for LX6 (d-2026-12-10-34); the SVG is the board's
  drawing unchanged. Made for Cartwave (the 2026-11-26 icon board); no third-party art. The files carry no embedded license or
  credit metadata. License: the project's (MIT OR Apache-2.0).
