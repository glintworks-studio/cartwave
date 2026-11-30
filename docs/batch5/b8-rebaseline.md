# B8: the intentional re-baseline (offline renders start at the Main level)

**Why these hashes change.** An offline render's Main gain started at 0 dB and was ramped to the
Main fader's level over its first block (512 frames in `render::render`, 4096 in the WAV and game
exports), so the start was too loud (below 0 dB) or too quiet (above), and a Main at -inf let a
burst through. With a Main envelope, the first quarter frame (200 samples at 48 kHz) ramped from
0 dB to the envelope's first value the same way. Now the level is there from the first sample
(`Mixdown::start_master`, called by `offline_mixdown`). The live engine doesn't call it: its
fader moves still ramp.

**Which samples change.** Only those of the first block (or, with a Main envelope, of the first
quarter frame), except the last, which was already at the level, and those that are 0. Only in
files whose Main isn't at 0 dB or that have a Main envelope. In the five values below, frames
2 to 510 of the render and 2 to 4094 of the export.

## The five values

The owner approved these five on 2026-11-29. No other golden or migration value changed.

| Test | Value | Old | New |
|---|---|---|---|
| `batch4b.rs` `b4b_stereo_golden_render` (`STEREO_GOLDEN`) | the panned showcase's stereo render (Main -2 dB) | `0x3a95c3776a9bc7d3` | `0x9c28b4d78851947a` |
| `migration.rs` `version_7_files_render_bit_identically_in_version_8` (`V7`) | `v7_studio_showcase` render | `0xfab8c43558778610` | `0x50e2b5b2e0462ac9` |
| `migration.rs`, the same (`V7`) | `v7_studio_showcase` export | `0x9fb5eecddcf833f6` | `0x74b6da871ee4f25f` |
| `migration.rs` `version_8_files_render_bit_identically_in_version_9` (`V8`) | `v7_studio_showcase` render | `0xfab8c43558778610` | `0x50e2b5b2e0462ac9` |
| `migration.rs`, the same (`V8`) | `v7_studio_showcase` export | `0x9fb5eecddcf833f6` | `0x74b6da871ee4f25f` |

**Taken apart** (`main_level rebuild`): from each song's render at 0 dB, the gain with only the
first block ramped from 0 dB reproduces every **old** value bit for bit; the gain throughout
reproduces every **new** value bit for bit. So the ramp, and nothing else, is what changed.

## Measured

`crates/ui/examples/main_level.rs`: `dump` in the build before the fix, `compare` in this one.
Two songs (the mono scale test, a panned studio song in stereo), three paths each
(`render::render`, the WAV export, the game export at 44.1 kHz).

| Main | Before: residual against gain x the 0 dB render | Now | Frames that change |
|---|---|---|---|
| 0 dB, no envelope | exact | exact, bit-identical to before | none |
| -6 dB | -13.3 to -18.2 dBFS | **exact (0)** | 2 to 510 (render), 2 to 4094 (exports) |
| -12 dB | -9.7 to -14.7 dBFS | **exact (0)** | the same |
| -inf | -7.2 to -12.2 dBFS | **exact (silence)** | the same |
| envelope held at -6 dB (fader at 0 or -12 dB) | -14.0 to -18.7 dBFS | **exact (0)** | 2 to 198 at 48 kHz, 2 to 181 at 44.1 kHz |
| envelope rising -12 to 0 dB over 2 bars (fader at 0 dB or -inf): the gain heard against the drawn line | first ramp off by 11.4 to 11.6 dB, 0.062 dB after it | **0.016 dB, 0.062 dB**; the first ramp exactly -12 dB | the same; after it bit-identical to before |

The rise's 0.062 dB is the gain following the line in frame steps, which didn't change.

## Nothing else moved

Every project file under `docs/` (308): render, WAV export and game export hashes before and
after. **302 have the Main at 0 dB and no Main envelope, and all 302 are identical in all three.**
The other 6 (Main not at 0 dB) all changed; no file has a Main envelope.

| File | Main | Render | WAV export | Game export (44.1 kHz) |
|---|---|---|---|---|
| `docs/batch4a/audio/data_S64M_256/recovery.chipdaw` | -40 dB | `b1f4bc259b743384` -> `88a2ba49646ae381` | `caf6ea30e0826495` -> `ca6b9c3b400bc722` | `221f8edc5fa02c30` -> `79f339a765c77c10` |
| `docs/batch4a/songs/stress64_main-40.chipdaw` | -40 dB | the same | the same | the same |
| `docs/batch4a/suites/b4a/b408.chipdaw` | -3 dB | `123adb00d79d63c5` -> `a420deafa200218c` | `9f35b0cb913d10d8` -> `d23480babbba1900` | `82ea3ae34a01dd7e` -> `834991191eda89ea` |
| `docs/batch4a/suites/b4a/b408_minus3.chipdaw` | -3 dB | the same | the same | the same |
| `docs/songs/v7/v7_studio_showcase.chipdaw` | -2 dB | `fab8c43558778610` -> `50e2b5b2e0462ac9` | `9fb5eecddcf833f6` -> `74b6da871ee4f25f` | `2d0f8956e4ab2832` -> `e9c30bd205f9217e` |
| `docs/songs/v8/v7_studio_showcase.chipdaw` | -2 dB | the same | the same | the same |

"The same" is the row above. Earlier reports and tables (`docs/batch5/identity/`) keep the old
hashes of these files: they record what those builds rendered.
