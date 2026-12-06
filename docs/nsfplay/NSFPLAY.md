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
- NSFPlay's triangle, noise and DMC solos are raised by 20·log10(1/0.95) = +0.446 dB before
  comparing (§5, rule 3); `NSFPLAY_TND_DB=0` compares with NSFPlay's own table.
- `MASK`: bit 0 pulse 1, 1 pulse 2, 2 triangle, 3 noise, 4 DMC, 12–14 VRC6 pulse 1, pulse 2, saw.
  A masked channel's DAC input reads 0; ours does the same with `Synth::set_mask`, so a solo goes
  through the non-linear mixer alone in both.

## 3. What it measures

Ours: the NSF's bytes in our NSF player (`ui::nsf::Player`), each frame's writes into
`chip::synth::Synth` at the frame's first cycle, as the editor's driver does, **heard through
NSFPlay's output path** (since T53, Run 12, the owner's decision of 2026-12-05c): our emulator
rendered at 480 kHz (its own band-limited steps), then NSFPlay's rate converter applied to it
exactly: the 21-tap Hamming window (M = 10, normalised, taps quantised to 16 bits as xgm
`RateConverter` does), every tenth sample kept. NSFPlay's converter can't be turned off; it is
a weak low-pass (below) that also lets through the aliases of 24-72 kHz content, so applying the
same converter to ours is the faithful comparison. Comparing both below 6 kHz instead would still
hold the converter's -0.5 dB near 6 kHz and the aliases folded below 6 kHz from 42-54 kHz, and
would throw away every channel's upper band. (NSFPlay point-samples its chips at 480 kHz; ours is
band-limited there: what point sampling folds from above 240 kHz is a few tenths of a percent of
a pulse's power.) `NSFPLAY_OURS_PATH=blep48k` gives Run 11's method, our 48 kHz output as the
editor plays it. NSFPlay's render is
read through the time map by windowed-sinc interpolation (64 taps, flat to 20 kHz; linear
interpolation, used first, was a low-pass of up to -10 dB near 20 kHz at half-sample fractions).

The detector is **driven by the registers** (the driver's writes, the same bytes both players run;
written to `frames/<project>.writes.tsv`) and measures each render **at sample resolution**:

| Check | Tolerance | How |
|---|---|---|
| Alignment | — | Cross-correlation of the mixes per 1 s block, a line through the lags (lag + drift); the mix's map for its solos |
| Global gain | — | NSFPlay's scale against ours: the median of ours − NSFPlay over every pulse 1 solo's loud frames |
| Level per frame | ±1.0 dB solo, ±1.5 dB mix, frames above −40 dBFS | **The mix's level is the power sum of its solos' levels**, per frame, in each emulator (the owner's 2026-12-05c): free-running phases differ between the emulators, so how the channels add inside a frame differs (T69); the mix against NSFPlay's mix is still reported (`mix_direct_*`).  RMS, the window's mean removed, from 0.2 frame after each tick to the next (after both players' writes: NSFPlay's 6502 writes the VRC6 up to ~0.17 frame after the tick); on pitched solos over whole register periods. **Slow noise by its setting over the song** (T53d rule 1, below), **long periods inside the frame's registers and racing frames over their run** (T53d rule 4), and (T100, the owner's 2026-12-06, tolerance unchanged) a pitched frame whose period moved at its tick (or with the pulse sweep on) over the moving frames around it, two each side. One window from 0.2 frame after the first frame's tick to the last frame's end, its mean removed; every other frame keeps its own window. `span_frames` in `frames/*.tsv` (for pooled noise: the pool's frames). A frame is judged where ours is loud, or NSFPlay's is and the registers say the channel sounds (on, volume above 0; a triangle with a linear-counter reload of 0 is silent) (T53d: a note ours drops is a level miss too; before, a frame silent in ours wasn't judged). The song's last frame isn't judged: its window reaches past the song's end, where NSFPlay's PLAY goes on into the loop and ours stops. `NSFPLAY_AA=1` (ours against ours), `NSFPLAY_PLANT=<view>:<dB>` (a known level error on our solo), `<view>:pitch` (that channel's period a semitone up in ours) and `<view>:drop` (one note silenced in ours) check the tool itself (§5). **Gated on steady frames** (from each frame's own window): a frame next to a level step > 3 dB is left out |
| Onsets | the same frame | The frames whose registers start a note: a note-start register ($4003, $4007, $400B, $400F, $4015 starting the DMC, a VRC6 E bit set), the channel turned on, the register volume up ≥ 6 dB, or a new period > 40 cents away and held. The kind is decided once for both renders: a **level** start where their mean rise (RMS over whole periods, before vs after the tick) is ≥ 3 dB, else a **pitch** start for a held move, else nothing to hear (`onset_silent`, not gated: e.g. $400B rewritten inside a slide). Each render's start in samples: a level start where the waveform first departs halfway from its excursion before toward its excursion after (peak at least doubling), or where a trailing peak-to-peak passes halfway; a pitch start at the first rising-crossing interval at the new period. **Gated:** `onset_absent` (a render with no start: under 1 dB of rise, or none found) and `onset_miss` (both start, more than half a frame plus the period apart: a start found from extremes or crossings is only known to the period; a pitch move: plus the old period too, T53d rule 4). **The noise's notes over the hit** (T53d rule 2): rise and start measured over at least 16 LFSR steps before and after the tick, the start the first sample past halfway to the hit's largest departure, and the slack half a frame plus 15 steps (the LFSR's longest muted run) |
| Pitch | ±1 cent | Per stretch of frames with **one register period** (no pulse sweep), one volume and duty, loud in both renders, from a quarter frame after its first tick to a quarter frame before the next change (at most 0.5 s): the lag near the register period where each render best matches itself, refined over up to 256 periods. Ours against NSFPlay's; each also against the register (`notes.tsv`). A stretch is also cut where the volume or duty changes (a changing waveform moves the self-match). A note-start register inside a stretch ends it (a pulse's sequencer restarts there, at a different moment in each render; T53d). A stretch long enough to measure where one render has no period within 5 % of the register's and the other has is `pitch_absent`, gated (T53d: a semitone is 5.9 %, so a wrong note there was skipped before). Stretches under 600 samples or three periods are counted in `pitch_skipped`, not measured: on a one-frame stretch (a 400-sample window) the estimator's own spread against the exact register period, on our render, is ±1.1 cents (p95), so it can't resolve 1 cent; from two frames ±0.4 |
| Null residual | reported | Global (the map, one gain) and local (each 0.5 s at its best lag ±32 samples) |
| Mix vs its solos | reported | `powersum.tsv`: per frame, each mix against the power sum of its solos, in both emulators; where the sums agree and the mixes don't, the channels add with different phases |

Outputs in `<out>`: `results.tsv` (a row per project and view, verdict `pass`/`miss`; on the
mix, `mix_direct_steady_over` / `mix_direct_max_db`: the mix against NSFPlay's mix, not gated),
`notes.tsv`, `powersum.tsv`, `frames/<project>.<view>.tsv` (per frame: ours, NSFPlay,
difference, steady), `frames/<project>.<view>.onsets.tsv` (per note start: each render's start
in samples from the tick, verdict), `frames/<project>.powersum.tsv`.

## 4. Known differences (not ours to fix)

Bit for bit is impossible by design (spec §7): different APU models, mixers, filters,
resampling. Measured (T53):

- **NSFPlay's output path is a low-pass** on every channel (since Run 12 ours goes through
  the same converter, so it no longer shows as a difference): its rate converter (xgm
  `RateConverter`) renders at 10 × 48 kHz and decimates through a 21-tap Hamming window
  (−0.8 dB at 8 kHz, −1.8 at 12, −3.3 at 16, −4.9 at 19.5 kHz). It can't be turned off (the
  window's length in time is fixed by `QUALITY`'s own scaling). Channels with much
  high-frequency content lose level: the noise at its fast periods most (−2.6 dB at period 0
  against −0.4 at period 15).
- **The triangle/noise/DMC group ≈ 0.35–0.45 dB lower** against the pulses in NSFPlay at low
  frequencies (Batch 4c A/B finding #1, `docs/ab/AB.md` §3.1). Compared with NESdev's published
  non-linear mixer (<https://www.nesdev.org/wiki/APU_Mixer>, T100): ours evaluates that page's two
  group formulas exactly (`chip::mixer`), and so does NSFPlay 2.6, with the same constants, except
  that NSFPlay scales its whole triangle/noise/DMC table by 0.95 against the pulse table (xgm
  `NES_DMC::InitializeTNDTable`; its source comment calls it an adjustment from the author's own
  measurements of the triangle). 20·log10(0.95) = −0.446 dB, the triangle's and the DMC's
  measured −0.42 to −0.45 dB. So against the published formula ours is the one that agrees and
  the difference is NSFPlay's deliberate choice; which one hardware matches stays open (no
  hardware recording is planned, the owner's 2026-12-06). Since T53d the comparison undoes the
  0.95 by default (§5, rule 3).
- **Free-running phases** (the triangle's sequencer, the pulse dividers, the noise LFSR, the saw's
  divider) differ, so the null residual is poor even where every frame matches, and a mix's
  per-frame level moves where channels interfere with a different phase (`powersum.tsv`).
- **The VRC6 saw**: NSFPlay applies a period write at once (its up-counter is compared with the
  new period) and freezes the divider while the saw is disabled, resetting its 14-step count on
  enable; ours reloads the divider with the new period at its next underflow and keeps it running
  while disabled. Both hold the register pitch; the saw's phase at a note's start differs. Which is
  right: §5, rule 5.
- **The noise's level per frame at slow periods** depends on the LFSR's bits in that frame
  (period 15: about 7 LFSR steps a frame), and the two LFSRs run at different phases.
- **Levels on frames where the pitch moves every frame** (slides, vibrato, the swept saw): the
  level window holds one or a few periods of a pitch that changes at a different moment in each
  player (NSFPlay's 6502 writes as PLAY runs, ours at the tick; the saw's divider rules differ),
  so its level measures where the change falls, not the channel's volume. On held pitches the
  pitched solos agree within ±1 dB on all but two frames of the corpus (T53, Run 12).

## 5. The judging rules of T53d (the owner's 2026-12-06, decision d-2026-12-06-13)

The tolerances are unchanged (±1.0 dB solo, ±1.5 dB mix, ±1 cent, onsets on the same frame) and no
view is skipped. Each rule says what a listener hears where one frame of one render can't say it.

1. **Slow noise is judged by its setting over the whole song.** A noise frame whose own window holds
   fewer than 128 LFSR steps (periods 8–15; the 128 from T100's LFSR simulation, before any
   comparison) gets the level of its *setting*: the power over every frame of the song with the same
   period, mode, envelope flag and register volume (each window 0.2 frame after the tick to the next,
   its mean removed), the same frames in both renders. Membership is by the registers alone (a frame
   whose bits happen to be muted in one render stays in its pool). Why: the hits in this corpus last
   at most 6 frames, about 35–45 random bits at period 15, and which bits play is not the emulator's
   level; the setting's level over the song is what the listener hears of that drum, and it holds
   hundreds of steps. Chosen before looking at which views pass. What it gives up: a level error on
   one slow-noise hit alone is diluted by its pool (a level error on the noise is still caught: the
   planted −2 dB below). Fast periods (0–7) keep each frame's own window.
2. **A noise note's start is judged over the hit.** Its rise is the RMS over at least 16 LFSR steps
   (and at least 0.55 frame) before the tick against at least 16 steps (and a frame) after; its start
   in each render is the first sample past halfway between the stretch before's and the hit's largest
   departure from the line through the stretch before (the noise is two-level, so the first sounding
   bit crosses it at once); the two starts may differ by half a frame plus 15 steps, the LFSR's
   longest muted run (either mode, by simulation): the reference itself can start that late. A note
   absent in a render (under 1 dB of rise) is still gated.
3. **NSFPlay's 0.95 on the triangle/noise/DMC group is undone.** NESdev's mixer page
   (<https://www.nesdev.org/wiki/APU_Mixer>) gives the group's formula with no such factor; ours
   follows it (`chip::mixer`); NSFPlay 2.6 multiplies its table by 0.95 (xgm
   `xgm/devices/Sound/nes_dmc.cpp`, `NES_DMC::InitializeTNDTable`, commit 6af5406). Its solos of those
   three channels are raised by +0.446 dB before comparing; `NSFPLAY_TND_DB=<dB>` sets another value.
4. **A frame is judged against the registers it holds in both renders, not a race with the tick.**
   NSFPlay's 6502 applies a frame's writes up to ~0.17 frame after the tick, ours at the tick.
   - A pitched frame whose register period is longer than 0.8 frame is measured over one whole
     period inside the stretch where both renders hold its registers: from 0.2 frame after its tick
     as before, unless that period reaches the next tick that changes the registers; then the period
     ending at that tick, if the registers don't change at this frame's tick (both renders then hold
     them from the tick). Where neither fits (a *racing* frame, e.g. a low saw whose rate changes every frame), the frame is
     judged over the run of consecutive racing frames around it (at most 12 each side; a run of one:
     with the next frame).
   - A pitch stretch ends at a note-start register (the pulse's sequencer restarts there at a
     different moment in each render).
   - A pitch move's start may differ by half a frame plus the old period plus the new: the new period
     only starts at the timer's next reload, up to one old period after the write.
   - Moving pitch over the moving frames around it, two each side (T100, unchanged).
5. **The VRC6 saw.** NESdev "VRC6 audio" (<https://www.nesdev.org/wiki/VRC6_audio>): the divider
   counts down to zero, then reloads and clocks the accumulator; clearing E forces the accumulator to
   zero, and clearing then setting E resets the saw's phase all but the divider, which E doesn't reset.
   Kevin Horton's VRC6 notes (<https://www.nesdev.org/vrcvi.txt>) add nothing on either point. So:
   - **A period write takes effect at the next reload**: ours does this; NSFPlay compares an up-counter
     with the new period at once, which the wiki doesn't describe (Mesen 2 reloads at underflow like
     ours). Here NSFPlay departs from the documented behaviour, and over a song the two saws' phases
     drift apart. Where the saw's period is about a frame and its rate changes every frame (a volume
     envelope on a low saw), each frame's level depends on that phase; rule 4's racing frames judge
     those over their run.
   - **Clearing E restarts the step sequence**: ours reset the accumulator and its add count but not
     the every-second-clock parity, so a re-enabled saw could add on its first divider clock instead
     of its second. A fix with its unit test is on a separate branch (`factory/T53d-saw`): it changes
     the render of every song whose saw is switched off and on, so it waits for the owner's decision
     on the corpus (T53d report).
   - Whether the divider runs or is frozen while E is clear the sources don't say (NSFPlay and Mesen
     freeze it; ours keeps it running, "not reset"); left as is.

Checks of the tool itself (each run the whole corpus): a clean A/A (`NSFPLAY_AA=1`) passes every view;
planted faults on our render (`NSFPLAY_PLANT`) are caught: noise −2 dB, triangle −2 dB, pulse 2 −2 dB
(pulse 1 sets the global gain, so a pulse 1 fault moves every other view instead), pulse 1 a
semitone up, a dropped pulse 1 note. The T53d report has the table.
