# The NSF against NSFPlay (phase A spec §7, part 2)

A release check on one machine, not a build gate: the exported NSF played by **NSFPlay** (the
reference player creators use) against our render of the same file, to a stated tolerance.
NSFPlay is an external oracle: it is built and run **outside the repo**; nothing of it is linked,
vendored or copied here, only its output is measured.

## 1. Build NSFPlay's command-line renderer (outside the repo)

Source: the official repository, <https://github.com/bbbradsmith/nsfplay>, branch `master`
(T53 used commit `6af5406e3325b5507bea1ae1a57c77d5efe5c7f3`, 2025-02-04, `git describe`:
`2.6-16-g6af5406`; the emulation core is NSFPlay 2.6's `xgm`). Its `contrib/` folder builds the
core as a library plus `nsf2wav`, a command-line NSF-to-WAV converter, with `make` and the
system C++ compiler (Linux, macOS, Windows under MSYS2); no other dependency.

`nsf2wav` as published can't set NSFPlay's configuration (filters, channel mask, play rate), so
add one option locally, outside the repo: **`-o KEY=VALUE`** (repeatable), which sets
`config[KEY] = VALUE` just before `player.SetConfig(&config)`. Also add `t:` and `q` to its short
options string (published, `-t` and `-q` exist only as `--track` and `--quiet`). About fifteen
lines of `contrib/nsf2wav.cpp`; then:

```
git clone https://github.com/bbbradsmith/nsfplay && cd nsfplay/contrib
# edit nsf2wav.cpp as above
make release                     # builds ./nsf2wav (no warnings needed from us: not our code)
```

## 2. Run the comparison

```
NSFPLAY_NSF2WAV=/path/to/nsfplay/contrib/nsf2wav \
  cargo run --release -p ui --example nsfplay_compare -- <out dir> [project.chipdaw ...]
```

Without `NSFPLAY_NSF2WAV` (or with a path that isn't a file) it prints `skip: …` and exits 0.
Default projects: the export corpus of `crates/ui/tests/engine6502.rs` (7 2A03 songs, 7 VRC6
songs). `NSFPLAY_KEEP_WAVS=1` also writes every render (ours and NSFPlay's, aligned) to
`<out>/wav/` for analysis. Fourteen projects take about 10 minutes.

How it calls NSFPlay, per project and view (the mix, then each channel the song plays):

```
nsf2wav -q -s 48000 -c 1 -t 1 -f 0 -l <song ms + 500> \
  -o LPF=0 -o HPF=256 -o AUTO_STOP=0 -o AUTO_DETECT=0 -o MASTER_VOLUME=64 -o VSYNC_ADJUST=1 \
  -o MASK=<all channels but one, or 0> song.nsf out.wav
```

- `LPF=0`, `HPF=256`: NSFPlay's low-pass and DC filter off (ours: filter Off, a 5 Hz DC blocker,
  applied to both renders before measuring).
- `MASTER_VOLUME=64`: with its DC filter off NSFPlay's output carries the APU's DC; at
  `nsf2wav`'s own 256 the mix clips 16 bits. One global gain is measured anyway.
- `VSYNC_ADJUST=1`: PLAY at 60.0988 Hz. At the header's speed ($40FF = 16,639 µs) NSFPlay's frame
  is 29,780.04 CPU cycles against our 29,780.5 (T-01): 0.7 samples a second of drift.
- `MASK`: bit 0 pulse 1, 1 pulse 2, 2 triangle, 3 noise, 4 DMC, 12–14 VRC6 pulse 1, pulse 2, saw.
  A masked channel's DAC input reads 0; ours does the same with `Synth::set_mask`, so a solo goes
  through the non-linear mixer alone in both.

## 3. What it measures

Ours: the NSF's bytes in our NSF player (`ui::nsf::Player`), each frame's writes into
`chip::synth::Synth` at the frame's first cycle, as the editor's driver does. Then, per NTSC frame
(analysis windows start a quarter frame before each tick, so the tick's writes land inside):

| Check | Tolerance | How |
|---|---|---|
| Alignment | — | Cross-correlation of the mixes per 1 s block, a line through the lags (lag + drift); the mix's map for its solos |
| Global gain | — | NSFPlay's scale against ours: the median of ours − NSFPlay over every pulse 1 solo's loud frames |
| Level per frame | ±1.0 dB solo, ±1.5 dB mix, frames above −40 dBFS | RMS, the window's mean removed; on pitched solos over whole periods (a partial period's RMS depends on the phase, and free-running phases differ). **Gated on steady frames**: a frame next to a level step > 3 dB is left out (sub-frame write timing: our writes at the tick, NSFPlay's as its 6502 runs PLAY) |
| Onsets | the same frame | Level up ≥ 6 dB on the frame before, or the pitch moved > 40 cents across the tick. **Gated: `onset_absent`** (no counterpart within ±2 frames). A counterpart on the neighbouring frame counts in `onset_miss`, not gated: hardware envelope and length clocks run on the APU's 240 Hz grid, not the frame tick, so a frame-level detector can't place them to the frame |
| Pitch per note | ±1 cent | The mean period between rising crossings (with hysteresis) over the note's frames after its first, up to 0.5 s; pulses, triangle, VRC6 |
| Null residual | reported | Global (the map, one gain) and local (each 0.5 s at its best lag ±32 samples) |

Outputs in `<out>`: `results.tsv` (a row per project and view, verdict `pass`/`miss`),
`notes.tsv` (per note: frame, Hz, cents), `frames/<project>.<view>.tsv` (per frame: ours,
NSFPlay, difference, steady) and `frames/<project>.<view>.onsets.tsv`.

## 4. Known differences (not ours to fix)

Bit for bit is impossible by design (spec §7): different APU models, mixers, filters,
resampling. Free-running phases (the triangle's sequencer, the pulse dividers, the noise LFSR)
differ, so the null residual is poor even where every frame matches, and a mix's per-frame level
moves where two channels at related pitches interfere with a different phase. The Batch 4c A/B
(`docs/ab/AB.md`) found the triangle/noise/DMC group ≈ 1 dB lower against the pulses in NSFPlay;
this check measures it again on songs.
