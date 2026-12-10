# Export examples: the showcase as a game would use it

Made from the repository root with
`cargo run --release -p ui --example game_export -- --rate 44100 --loop-bars 8 --stems channels --name showcase docs/songs/showcase.mid docs/songs/hey.wav <dir>`,
then copying the files below from `<dir>` (the song is 16 bars at 140 BPM; the last 8 bars loop).
44.1 kHz, 16-bit mono, authentic level. See [`../EXPORT.md`](../EXPORT.md).

**Provenance.** Regenerated on 2026-12-10 (EX3) through the current MIDI import, after the old MIDI
arranger was removed (RT1): the commit is the one that last changed these files,
`git log -1 -- docs/export-examples/`. The same command run twice on Linux gave the same bytes
(not checked on Windows or macOS). The earlier files came from the old arranger, which is gone, so
they can't be made again; they named their stems by channel (`showcase_stem_pulse_1_loop.wav` …),
and the import names them by track. A later change to the import or the engine changes a new export.

| File | What |
|---|---|
| `showcase.wav` | One file with the loop in its `smpl` chunk (loop = samples 1209598..1814397) |
| `showcase_intro.wav` + `showcase_loop.wav` | Play the intro once, then repeat the loop |
| `showcase.json` | Loop points and tempo |
| `showcase_stem_<track>_loop.wav` (8: lead, arpeggio, strings, counter, saw_riff, bass, dpcm_samples, drums) | Each track's stem of the loop (one track per channel), same length and alignment as `showcase_loop.wav` |

To keep the repository small, only the stems' loop files are committed. The command above also
writes each stem's single file and intro.
