# Tempo automation: spec (T5)

**Status: a proposal, not signed off.** VISION.md "Automation" puts tempo automation in the first
build. This page says how it affects the clock, locked tracks, export and MIDI.

## What the reference says

Live 12 manual, [26.9.1 Automating the Tempo](https://www.ableton.com/en/live-manual/12/automation/#additional-tips-for-working-with-automation)
(`docs/ux-audit/manual-refs.md` R113): the tempo is an envelope of the Main track, under Mixer ▸ Song
Tempo; two boxes set the BPM range the lane shows. 26.2–26.4: recording and overriding treat the tempo
like any other parameter. *Unverified* (the manual doesn't say): what the tempo field shows while it
is automated; the shape of the tempo between two breakpoints in time rather than in beats.

## The parameter

`song.tempo` on Main, BPM, 40 … 300 (the tempo field's own range), smooth. The envelope is over
**song position** (beats), as every other envelope is: breakpoints, jumps and curves as they are.
Before the first point its first value holds, after the last its last. The project's tempo (`bpm`)
is what plays with no envelope, or while it is overridden.

## The clock

The tempo is a function of position, so the time of a position is an integral, and there is one
answer for each position. The UI thread builds a **tempo map** from the envelope
(`engine::tempo`): cells of constant tempo, each with the exact duration the curve gives it, cut
until no position inside a cell is more than 20 µs off. Breakpoints and jumps are cell edges. The
audio thread only looks up (`chip::tempo`): no allocation, no accumulation, so the position is the
same with any buffer size, from any seek, and on every loop pass.

Rejected: reading the envelope once per frame tick, like the other parameters. Simpler, but a jump
would land up to 16.6 ms late and the length of a loop pass would depend on the frame phase it
started at, which breaks seamless loops.

**No envelope: the old clock code runs, unchanged** (the same arithmetic, bit for bit).

## Locked tracks

The frame tick stays at 60.0988 Hz. The tempo changes which tick a note falls on, never the tick:
notes, macros and register writes stay frame-quantised (≤ 16.6 ms late, ENGINE.md §4). Profiles
never warn about it.

## Export

The WAV and game exports take every length (song, intro, loop, selection) from the same map the
player uses. A loop pass lasts the map's time between the loop points, so loops stay seamless. The
game export's JSON keeps `bpm` (the project's tempo). No authentic-export difference: tempo is
timing, not mix.

## MIDI

- **Import**: unchanged in this version (the first tempo is taken, later ones are reported as
  ignored). Follow-up: steps of the file's tempo events become breakpoints.
- **Export**: the app has none yet. When it does: one tempo event per cell edge.

## File format

**Not bumped (10).** An envelope record holds a parameter id and points; `song.tempo` is a new id,
not a new field. A build from before this refuses such a file ("Unknown automation parameter"), so
nothing is lost silently. *For the owner:* a bump to 11 would make that message "Update Cartwave to
open it", at the price of every new file, with or without tempo automation, being unreadable to
format 10 builds.

## Interface

- Main's row shows one lane in Automation Mode. A right-click on it picks **Mixer › Main gain** or
  **Mixer › Song Tempo** (saved with the shown lanes). No pixel changes until it is picked.
- While the tempo is automated, the display's BPM and TIME follow the envelope at the playhead.
  Moving the BPM by hand (drag, wheel, type, tap) overrides it, as with every automated control.
- **Not in this version**: the choosers and the two range boxes (Main has no lane header to hold
  them: a design question), a marker on the BPM field, tempo in a Main lane of its own, time
  commands moving Main's envelopes.

## Tests

`crates/ui/tests/tempo.rs`, `engine::tempo`, `chip::tempo`: onsets against the closed-form integral;
export length; seamless loop; buffer-size independence; seek; playback equal to export; no
allocation; round trip; no envelope, or an overridden one, identical to today.
