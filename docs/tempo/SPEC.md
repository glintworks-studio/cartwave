# Tempo automation: spec (T5)

**Status: built (T5).** VISION.md "Automation" puts tempo automation in the first build. This page
says how it affects the clock, tracks on a channel (then "locked tracks"), export and MIDI. *Owner, 2026-11-30:* file format 11
for projects with a tempo envelope, and the manual decides where Song Tempo is found and how its
lane is shown.

## What the reference says

Live 12 manual, [26.9.1 Automating the Tempo](https://www.ableton.com/en/live-manual/12/automation/#additional-tips-for-working-with-automation)
(`docs/ux-audit/manual-refs.md` R113): the tempo is an envelope of the Main track, under Mixer ▸ Song
Tempo; two sliders set the BPM range the lane shows. 26.5.2: Automation Mode opens each track's main
lane below its header; the choosers are in the lane, and the entry that narrows them to automated
parameters is the list's last; Main is at the bottom of the Arrangement (18.4). 26.2–26.4: recording
and overriding treat the tempo like any other parameter. *Unverified* (the manual doesn't say): what the tempo field shows while it
is automated; the shape of the tempo between two breakpoints in time rather than in beats; the order
of Mixer's parameters in Main's list (ours: the registry's, the gain first); the range's starting
values (ours: all of 40 … 300) and whether it is saved.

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

## Tracks on a channel ("locked tracks" before T45)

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

**Version 11 = version 10 plus the Main envelope `song.tempo`** (an envelope record as before: a
parameter id and its points; no new field). A project is written as version 11 when it has that
envelope (overridden or not), and as version 10, byte for byte as before, when it doesn't
(`file::version_of`). So a project without tempo automation keeps opening in older builds, and an
older build refuses a project with it on its version alone ("saved by a newer Cartwave … Update
Cartwave to open it") before reading anything else.

Migration 10 → 11: none is needed on load (nothing is converted; nothing is reported). Adding the
envelope changes the version and adds one record; removing it gives the version 10 file back. A
version 10 file that holds the envelope (builds of this branch before the bump wrote such files)
still opens, and is saved as 11.

Tests: `tests/migration.rs` (`docs/songs/v10` written by the build before the bump, `docs/songs/v11`
pinned from here on), `tests/corpus.rs` (every project file of the repository: load, render, export
and saved text).

## Interface

- **Main's lane** opens below Main's row in Automation Mode, pinned with it, with the tracks' lane
  header: the chooser "Device › Parameter", the value at the playhead, − and +. It opens on Main's
  first automated parameter, else the gain. **Song Tempo is in its chooser, under Mixer**, after the
  gain. The gain's lane, drawn over Main's row until now, moved there too. The lanes shown are saved
  as a track's are. In every lane's chooser "Show Automated Parameters Only" is the last entry.
- **The range**: two boxes in Song Tempo's lane header, Min and Max, dragged like the tempo field
  (0.25 BPM a pixel, Shift finer; whole BPM, at least 1 apart). They set what the lane shows and how
  far a vertical drag or a drawn step reaches; no breakpoint's value changes. A value outside the
  range is drawn at the lane's edge. A view setting: not saved, all of 40 … 300 at the start.
- While the tempo is automated, the display's BPM and TIME follow the envelope at the playhead.
  Moving the BPM by hand (drag, wheel, type, tap) overrides it, as with every automated control.
- **Not in this version**: a marker on the BPM field, time commands moving Main's envelopes, typing
  a range value, MIDI mapping of the range.

## Tests

`crates/ui/tests/tempo.rs`, `engine::tempo`, `chip::tempo`: onsets against the closed-form integral;
export length; seamless loop; buffer-size independence; seek; playback equal to export; no
allocation; round trip; no envelope, or an overridden one, identical to today. The lane:
`ui::tempo` (place, chooser, range), `crates/ui/tests/main_lane_view.rs` (the app drawn without a
window: geometry, contrast, no lime, the mouse).
