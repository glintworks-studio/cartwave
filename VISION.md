# VISION: Cartwave

*Signed off by the CEO · 2026-11-25, updated 2026-11-26 (the meeting) and 2026-12-03 (the new
direction: the hardware target and the checker, hardware export, phases A–D; signed off by the CEO
on 2026-12-03) and 2026-12-05 (the meeting on Run 11: rule #1, the Studio | console switch, parts
named by role, fixes that keep the original, MIDI in and out; *awaiting the CEO's sign-off*) · Owners: Product (Leo Brandt) and Design (Nadia Okoro) · Sound design: Mika Torres*

**Every prompt, spec and review starts from this page.** If a change conflicts with it,
the change is wrong, or this page needs updating first, with the CEO's sign-off.

> **Cartwave** is the app, made by **Glintworks** (below). **The rename is done** (2026-11-27,
> RENAME.md): the app, its files (`.cartwave`; `.chipdaw` opens forever), settings folder,
> environment variables and identifiers say Cartwave, and the repository is
> `glintworks-studio/cartwave`.

*Decided 2026-11-26:* the working title "ChipDAW" is replaced by **Cartwave**, and Mika Torres
(Sound Design) joins the team.

---

## The one-liner
**Cartwave is a chiptune DAW with Ableton's workflow:** make chiptune music as easily as in
Ableton, with the power of a modern retro-sound instrument, and a song that plays on the real
console whenever you want it.

## Why Cartwave
A producer's DAW whose console side is exact. Write freely in **Studio**, as in any modern DAW: any
number of parts, chords, wide sounds. Flip the switch to the project's console (**NES**) and you hear
exactly what a real NES plays, because the editor runs the same engine as the exported file. What
differs is listed in plain words, with a fix you can listen to before you apply it. It is not a
tracker: no hexadecimal, no pattern grid, no channel columns; the piano roll, the arrangement and
the mixer do the work.

## Who it's for
Indie game developers and musicians who already know a modern DAW. **Ableton Live is the
only workflow reference.** Tracker conventions are not a design input: purists get frame-level
control through the piano roll's effect lane (phase B), not through a tracker view.

Three audiences, each with its own must (the creators research, December 2026):
- **Hardware purists and homebrew game developers** must get a file that runs on the console
  and sounds the same as the editor: the checker and hardware export (phase A).
- **Chip-sound producers** must get the chip inside their DAW: the plugin and MIDI input
  (phase B).
- **Newcomers** must not meet hexadecimal on day one: the newcomer path (every phase).

## The three pillars
1. **As easy as Ableton.** If an Ableton user reaches for a behaviour (a double-click, a
   shortcut, a drag, a menu item), it should do what they expect.
2. **As powerful as a professional retro instrument library.** Rich, playable sounds:
   polyphony, layering, modulation, effects and a big preset library, across many classic
   sound chips over time.
3. **Authentic when you want it.** Choose the console when you create the project, and one
   switch, **Studio | NES**, lets you hear the song with no limits or exactly as the console
   plays it. What the console can't play is listed, exactly. When nothing is listed, the song
   you hear is the song the console plays: the export runs the same sound engine as the
   editor.

## Design principles
**Rule #1: anyone can use it.** If a newcomer would have to ask what something means, it's wrong.
Every word on every screen is checked against it (the Studio | NES spec, §7). A word passes when it
is clear from itself or from what sits beside it; hover help backs a word up, it never rescues one.
*Open:* who the newcomer is (the spec assumes this page's audience, someone who knows a modern DAW
and nothing about the NES; owner question Q1 of the spec).

1. **Copy behaviour, never identity.** We match Ableton's *workflow conventions*, not its
   look, names, icons or text. "Ableton" never appears in the product.
2. **Every control has exactly one home.** No duplicates. If two places do the same thing,
   one of them goes.
3. **Nothing pretends to work.** A control that does nothing in the current state is hidden
   or clearly disabled, with the reason on hover (in the status bar: there are no tooltips).
4. **The console is chosen once, per project, and never a lock.** The new-project screen asks
   what the project is for (just music, or a console) and the choice stays with the project.
   Nothing is blocked: the checker marks what the hardware can't do, and only an export set to
   "don't export" when something can't play (today's **strict**) refuses.
5. **Warn, don't surprise, and never be wrong.** The checker says why, in plain words, and
   offers a fix: you **listen to it first, then apply it**, and the part you wrote is kept
   (below). Its rules are exact: a rule the real hardware doesn't have is a bug (creators
   object to *wrong* restrictions more than to any).
6. **Ask only when it matters.** No dialog when nothing conflicts.
7. **Game-ready output.** Seamless loops, stems and sensible loudness are core features.
8. **Fast and glitch-free on ordinary computers.** PERF.md and ENGINE.md budgets are
   requirements.
9. **Open core.** The app and the NES/Famicom engine are open source (MIT OR Apache-2.0),
   free forever, with every asset provably ours (ASSETS.md). Paid extensions live outside this
   repository (see "Company, product and business model").

*Decided 2026-11-26:* principle 9 is open core (it was "open source"); hover help goes to the
status bar (principle 3).

*Decided 2026-12-03:* principles 4 and 5 are rewritten for the checker (they were
"authenticity is opt-in, per track" and "any action that would break an active profile asks
first").

*Decided 2026-12-05:* rule #1 is new; principle 4 is rewritten for the console chosen once (it
was "a project has no hardware target by default"); principle 5's way forward is the fix list
(it was Fit to hardware).

## The core model

### Tracks are instruments
Every track is an instrument and a **musical part, named by its role**: a new NES project starts
with **Melody, Harmony, Bass, Drums and Samples**, one on each of the console's five channels
(the extra chip adds Lead 2, Pad and Brass). **Channels are assigned automatically** (on screen,
"voices"): by role when a part is created or imported, and changeable in the part's header. When
parts outnumber channels, the extra parts are **Studio only** (no channel: unrestricted, heard on
the Studio side, silent on the console side, listed). "Studio" means *unrestricted*, not a
pricing tier. There are no locked tracks. The rule in detail: the Studio | NES spec, §1 and §3.

- **Studio tracks are unlimited, as in Ableton:** any number of tracks, unlimited polyphony
  and unlimited effects per track. The only limit is the computer's CPU, which a CPU meter
  shows. Each instrument has an optional **Voices** setting (default: unlimited) for anyone
  who wants a cap.
- Behind the scenes, the engine keeps a large pre-allocated voice pool that grows from the
  UI thread when needed. The audio thread never allocates (ENGINE.md §1). If a pool is ever
  exhausted, the quietest voice is stolen gracefully rather than glitching.
- Each track is an instrument: it plays chords, holds a preset, and has its own effects and
  modulation.
- Every track runs its own emulated chip voice(s). The emulator is cheap (~0.2% CPU per
  chip), so many instances are fine.
- MIDI clips on tracks, edited in the piano roll, as in Ableton.

### Instruments
- **Chip Synth** is the main instrument. Its **Voice** selector picks the sound source:
  **Pulse · Triangle · Noise · VRC6 Pulse · VRC6 Saw**. A preset remembers its voice.
- **DPCM Sampler** is a separate instrument. **FM Synth** arrives with the Genesis.
- **Studio-only controls:** Unison, Detune and Drift (pitch wander). They always work; on a track
  that plays on a hardware channel the checker marks them (the console has none).
- **On a hardware channel** the voice is the channel's, and the device shows which of its
  controls the console has. Nothing is dimmed or hidden for being "not hardware": it is
  marked by the checker instead.
- Reference: `docs/design/meeting-2026-11-26/workflow-chip-synth.*` (locked for layout).

*Built in 4a:* a track is typed by its voice (Pulse, Triangle, Noise, DPCM, VRC6 Pulse, Saw:
Create ▸ Insert Track ▸ a type, the badge shows the type) and the inspector has no Chip Synth
device, voice selector or studio-only controls. **To change in the Presets + Browser + device
panel batch** (Unison and Detune come first, in 4b).

*Decided 2026-11-26:* this section is new.

*Built in the Presets + Browser batch (PRESETS.md):* Chip Synth with its Voice selector (one undo
step; locked: the channel's voice) and the DPCM Sampler, in the bottom pane's Device view
(Shift+Tab ⇄ the Clip view); the locked device dimmed with readable labels; Arp Speed added to
the macros (format 9).

### The device chain (as in Ableton)
Every track runs **MIDI effects → instrument → audio effects**. Devices are dragged from the
browser onto any track, including Main.
- **MIDI effects:** **Chip Arp** (chords into frame-locked arpeggios), **Chord** and **Scale**.
  On a hardware channel the checker marks a result that isn't one note at a time.
- **Audio effects:** **Compressor, Limiter, Delay and Reverb.** Allowed on every track; on a
  hardware channel the checker marks them (the real chip has none). **Always allowed on
  Main**, which comes after the chip mix; the hardware export bypasses Main.

*Built in 4a:* no MIDI or audio effects exist yet, and Main has no device slot (its OUT badge
and output device only). **To change in the device-chain batch** (MIDI effects, then audio
effects).

*Decided 2026-11-26:* this section is new; it answers the "first effects set" question.
*Changed 2026-12-03:* effects on hardware channels are marked by the checker instead of
asking to unlock.

### The hardware target and the checker
*Decided 2026-12-03: this section replaces "Hardware profiles and locked tracks". Updated
2026-12-05: the console is chosen once, and the Studio | console switch.*

- A project can have a **hardware target** (on screen, its **console**): one real console setup.
  The first targets are **NES (2A03)** and **Famicom + VRC6** (on screen, "NES with an extra
  sound chip"). More consoles arrive as more targets.
- **The console is chosen once**, on the new-project screen ("What's it for?": just music, NES,
  NES with an extra sound chip), and **stays with the project**. Project Settings shows it,
  read-only. Nothing else chooses or changes it: not the switch, not a preset.
- **The switch: Studio | (the project's console)**, for example **STUDIO | NES**, in the top bar.
  **Studio** plays every part as written, with no limits; **NES** plays exactly what the NES
  plays (the console path, "Editor = export"). One click flips it; no label ("Listen as" is
  gone); hovering explains it. The switch never chooses the console (no ▾ menu). A "just
  music" project has no switch. "Normal" is now "Studio" everywhere.
- **The checker** marks everything in the project the target can't play: too many tracks for
  its channels, a chord on a channel, a note outside a channel's range, studio-only controls,
  effects, a fader or pan the console doesn't have, DPCM that doesn't fit, a song too large
  for the export. **Warn by default:** nothing is blocked, the marks sit where the problem is
  (track header, note, device, mixer strip) and in one report. **A strict export refuses**
  while any mark remains, and says which.
- **The rules are exact.** Every rule is the real hardware's, cited from its documentation
  (`docs/specs/phase-a-checker-export.md`). Something the hardware does, even oddly (a VRC6
  saw rate above 42, a triangle at period 0), is not marked as an error. A rule that is wrong
  is a bug, fixed like one.
- **Channels:** under a target, each part plays on one of the console's channels (assigned
  automatically by role, changeable in the part's header), or is Studio only. A Studio-only
  part is heard on the Studio side, silent and listed on the console side, and isn't in the
  hardware export. *Proposed with the Studio | NES spec, for sign-off:* the Studio side also
  plays console parts with no limits (chords, wide sounds); the console side plays exactly what
  the editor plays today.
- **The checker is the list of differences.** When it is clear, what you hear is what the
  console plays. Every mark is something the editor plays that the hardware export won't.
- **Authentic presets** belong to a target and live in the browser's **Hardware** folder.
  Loading one puts the part on a free channel; it no longer sets the project's target (the
  console is chosen once, above). *Open:* what loading one does in a "just music" project.
- **Channel budget**, shown for the project: e.g. *Pulse 2/2 · Triangle 1/1 · Noise 1/1 ·
  DPCM 0/1 · VRC6 Pulse 1/2 · Saw 0/1*. It turns red when over.
  **Checker clear = the song plays on real hardware.**
- **One expansion chip per project**, as on a real cartridge.
- **The Main track** is pinned at the bottom: a black strip (black is reserved for it), PEAK,
  and a master fader that always works. Main's devices come after the chip mix (above).
  Reference: `docs/design/meeting-2026-11-26/main-track.*`.
- **Under the hood:** tracks on hardware channels play through **one virtual console**: our
  own 6502 sound engine running in our emulator, with the console's real (non-linear) mixer
  ("Editor = export", below). Studio tracks each get their own chip instance, an ordinary mixer
  and effects.
- **Fixes: previewed, then applied, keeping the original.** What the console can't play is
  listed in plain words, one row per kind of thing per part, each with its fix choices (keep
  the top note, keep the bottom note, play the chord as a fast arpeggio, move it up an
  octave…; by default, melodies keep the top note, basses the bottom note, harmony and pads
  play arpeggios). **Listen** plays the fix without changing the song; **Apply** changes it, as
  one undo step. **Every applied fix keeps a copy of the original part**, saved with the
  project, for undo and "go back to my original". The fix list replaces Fit to hardware and the
  import's conflict dialog; it is offered, never forced (the spec, §4).
- **Nothing is dropped on reopen.** Opening a project changes nothing: a chord on a console
  part is kept and marked, not reduced (T88).
- **No locks.** Locked tracks (🔒), "Reset and lock", pinned faders and pans, and the dialogs
  that asked before breaking a profile are gone. Faders and pans work on every track; on a
  hardware channel the checker marks a fader that isn't at 0 dB or a pan that isn't centred.
- **Old projects move over and sound exactly the same:** a locked track becomes a track on the
  same channel, the profile becomes the target, and every corpus project renders to the same
  hash before and after (the spec says how this is proven).

*Built in 4a (superseded by the section above):* the locked fader and pan, "Reset and lock",
restore on unlock, and the Main track (black strip, PEAK, a master fader after the whole mix)
(UX.md §4e); the channel budget and profile warnings. The Main track, the budget and Fit to
hardware carry over; the locks and their dialogs go in phase A.

### Editor = export
*Decided 2026-12-03.*
- **Hardware playback in the editor runs our own 6502 sound engine** inside our emulator: the
  same machine code, the same song data and the same emulated console as the exported file.
  **The song you hear is the export.**
- **Our own engine**, written for Cartwave and open source with the app (MIT OR Apache-2.0).
  No borrowed engine: their licences decide what we may ship, and a borrowed driver is the
  reason editors and exports disagree.
- Every feature the editor offers on a hardware channel exists in the engine; a feature that
  costs CPU or ROM is only included when the song uses it. The engine's size and CPU time per
  frame are measured and shown (the spec sets the budget).
- **Hardware export, in the first build:** **NSF and NSFe**, and an **NES ROM** that plays the
  song on a console or a flash cartridge, for the **2A03** and the **VRC6**.
- Tested, not promised: the editor's hardware render equals the exported NSF played in our
  emulator, bit for bit, and matches the NSF played by NSFPlay within a stated tolerance (the
  spec).

### MIDI in and out
*Decided 2026-12-05.* **Moving a song to another console or app is MIDI:** export MIDI, start a
new project, import it.
- **MIDI export** writes **the notes you wrote**, with no question, and one line says: "Saves
  your notes as you wrote them. Sounds aren't included." **"The notes the NES plays"** sits
  behind **More options**. One MIDI track per part, named as the part. *Not built yet:* the
  Studio | NES spec proposes it (its ticket SN8).
- **The new-project screen** offers **"Start from a MIDI file"**: the file's parts arrive named
  by role, on channels assigned automatically, every note as written.
- MIDI import into an open song is built (below). MIDI keyboard input and recording are phase B.

### Importing MIDI (drag and drop)
*Built in 4b as below. The Studio | NES spec proposes, for sign-off, that every note comes in as
written and that the conflict dialog goes: its Fit choices move into the fix list, and the only
question left is which part gets a channel when parts outnumber them.*
- Drag a `.mid` over the arrangement and a **live ghost preview** shows the tracks to be
  added: one per MIDI part, with its name and note count, at the drop position. Drop on
  empty space for new tracks, or onto an existing track to put the clip there.
- Parts the checker would mark under the project's target show a warning **while dragging**.
- On drop, a dialog appears **only if something conflicts**:
  - **Import as studio tracks** (recommended): plays everything as written.
  - **Fit to hardware**: assigns channels, folds notes into range, and reduces chords, with
    an option to turn **chords into fast arpeggios** (the classic chip trick).
  - **Cancel**.
  - ☐ *Don't ask again* (changeable in Settings).
- *To verify in the audit:* whether we can track the cursor during an operating-system file
  drag on Windows and macOS.

### Importing tracker projects
- In this order: **FamiStudio** projects (MIT), then **FamiTracker text export**, then
  **`.ftm`**. The format names may appear in the Import menu (CEO decision).
- **Clean-room, from format documentation, never from GPL source.**
- Channels become tracks, instrument sequences become macros, and effects become frame-tick
  automation.
- **NSF import is not allowed:** an NSF is a ROM rip (the ROM rule, "Sound systems").
- **Round-trip (phase C):** export to FamiStudio and FamiTracker text as well, so a song can
  go to the trackers and their engines and come back.

*Decided 2026-11-26:* this section is new.

*2026-12-03, NSF export and the "never NSF" rule:* the 2026-11-26 decision forbids NSF
**import**, and it stands: reading an NSF means running someone's game code and lifting its
music. **Exporting** an NSF is a different act: the file holds only the user's own song and
our own engine, written by us. So Cartwave writes NSFs and never reads them. The
2026-11-26 record said "tracker import (never NSF)"; that was about import only.

### Automation (as in Ableton)
- **Arrangement automation:** every track has automation lanes for any parameter
  (instrument, mixer, effects, macros). Breakpoint envelopes: click to add a point, drag to
  move it, drag a segment to curve it, draw freehand in draw mode, delete with a
  **single click** on the breakpoint (as in the reference) or Delete. Lanes show and hide per track.
- **Clip envelopes:** automation that lives inside a clip and moves with it.
- **Touching an automated control** overrides it until playback re-engages the automation
  (the standard re-enable behaviour). The control shows clearly that it's automated.
- **Tracks on hardware channels automate authentically:** values are quantised to the
  register's real steps (e.g. volume 0–15) and applied on the console's 60 Hz frame tick,
  which is exactly how game sound drivers did it. Studio tracks automate smoothly.
- Automation is undoable, saved in the project, and rendered identically in export.
- **Tempo automation** is in the first build, as in Ableton. It doesn't break any hardware
  target: game drivers changed tempo freely, and notes on hardware channels are already
  quantised to the console's frame tick.

### Time signatures and tempo (exactly as in Ableton)
- **Real hardware has no idea what a time signature is.** The chips just play register
  writes on each frame tick, so any meter (3/4, 6/8, 5/4, 7/8, …) and any **mid-song
  change** plays back on the real console. Time signatures therefore **never** trigger a
  checker mark.
- Behaviour matches Ableton: a project time signature, plus **time-signature change
  markers** on the timeline. The ruler, grid, snap, bars.beats clock, loop brace, MIDI
  import and export all follow the signature in force.
- The only real hardware limit on timing is the **frame tick** (60 Hz): note starts on
  hardware channels land on frame boundaries, as they always have. That's tempo resolution, not
  meter. (A "frame-locked tempo" helper stays in IDEAS.md.)

### Scales (piano roll)
- Pick a **root and a scale** (C Major, A Minor, Dorian, Pentatonic, Blues, …) for the
  project, with an optional override per clip.
- Notes outside the scale are **disabled for input**: their rows are dimmed and drawing
  snaps to the scale. A **Fold** toggle shows only in-scale rows.
- **Existing notes are never deleted** when the scale changes. Out-of-scale notes are
  flagged so the user decides.
- Transposing with ↑/↓ moves **within the scale**. Shift still moves an octave.
- Scale has no effect on drum and sample rows (noise kits, DPCM).
- *Proposed:* suggest a scale when a MIDI file is imported.

### Sound systems (target roadmap)
Each new system ships as **an emulator + a hardware target with its checker rules + an
idiomatic preset set**, built clean-room from public documentation, and, where the console
has a homebrew route, a hardware export. A system is done only when its presets sound the way
that hardware was commonly used. **The whole Famicom is part of the free open core**; the
consoles after it are paid **Emulations** (see "Company, product and business model").

| Order | System | Chips | Character |
|---|---|---|---|
| 1 (2A03 + VRC6 done; the rest in phase C) | NES / Famicom | 2A03, + VRC6; then N163, FDS, VRC7, MMC5, Sunsoft 5B | Pulses, triangle bass, noise drums, 1-bit samples; the expansions' saws, wavetables and FM |
| 2 | **Sega Genesis / Mega Drive** | YM2612 (6-voice, 4-operator FM) + SN76489 (PSG) | FM bass and brass, the PSG's squares and noise, sampled drums on channel 6 |
| 3 | **Game Boy** | DMG APU (two pulses, a 32-step wave channel, noise) | Thin pulses, wavetable bass, noise drums |
| 4 | **SNES** | S-DSP (8 sample voices, BRR samples, ADSR, echo with FIR filter) | Sampled orchestra, pads and choirs, the famous echo |

*Decided 2026-12-03:* Genesis, then Game Boy, then SNES, the order the creators research
found the clearest demand and homebrew pipelines for. **The late-'80s arcade FM board (YM2151 +
K007232 + µPD7759) is dropped from the plan**, and with it the FM Synth's arrival "with the
arcade board" (FM now arrives with the Genesis).

- **Presets per system** follow that hardware's common idioms, for example:
  - NES: thin-duty leads, triangle kick-bass, noise hats
  - Genesis: FM bass, brass and bells, PSG hats
  - Game Boy: thin-duty leads, wave-channel bass
  - SNES: strings, choir and pads through the echo

  Every preset is our own creation. **We never extract patches, samples or music from game
  ROMs.**
- Sample-based systems (the SNES, the Genesis's sample channel) need **our own sample library**,
  recorded or synthesised, and listed in ASSETS.md. That's a content effort as well as an
  engineering one.
- **Naming:** targets are named after the hardware ("Genesis (YM2612 + SN76489)"), never
  after a game or publisher. Publishers and game titles don't appear in the product.
- **Not affiliated:** "Cartwave is not affiliated with, endorsed or sponsored by Nintendo, Sega
  or any console maker. Console names are used only to say what hardware a song plays on."
  A lawyer checks naming before the first release.

**The authenticity method:**
- **Never translate or paraphrase GPL code.**
- Accurate open-source cores serve as **external reference oracles**, kept outside the repo:
  feed both the same register writes, diff the audio, then Mika reviews by ear.
- Where a permissively licensed core exists, use it: **ymfm (BSD-3)** covers the Genesis's
  YM2612.
- **Sound engines for hardware export are our own** (the 6502 engine first), never a borrowed
  driver.

**Reference listening:** a fan MIDI of copyrighted game music may be used **privately, by ear,
only**. It lives in `reference-private/`, which is git-ignored, and never appears in the repo, screenshots, demos, fixtures or release
notes. Presets are never tuned to copy a specific game's sound.

*Decided 2026-11-26:* the authenticity method, reference listening, ymfm for the YM2151, and
paid Emulations after the NES. *Changed 2026-12-03:* the YM2151 is dropped; ymfm is
for the YM2612; the full Famicom is free.

## Presets and the browser

### Presets
- Every preset is **credited to Jeffrey Scott Frederick** as its author, and every preset has
  its own provenance entry in ASSETS.md. Nothing is derived from any third-party library, game
  ROM or ripped patch.
- The NES/Famicom starter bank is free and genuinely good; Mika builds the 100+ preset bank.

*Built in 4a:* the 60 presets and 5 channel layouts share one ASSETS.md row. **Per-preset
entries to add in the Presets + Browser batch**, with Mika's bank.

*Built in the Presets + Browser batch:* the first bank, 141 presets designed from scratch
(42 authentic, in Hardware), the classic ones folded in; one provenance entry per preset
(`presets/PROVENANCE.md`, linked from ASSETS.md); a listening pack (`docs/audio/presets/`).

### The browser (Live's structure)
- **Sidebar:** **Collections / Library / Places**.
- **Library:** **Sounds** (by role: Leads, Basses, Arps, Pads, Bells & Keys, FX, Game
  Sounds), **Drums**, **Instruments**, **Hardware** (authentic presets by target; loading one
  sets the target and puts the track on a channel), **Audio Effects**, **MIDI Effects**, **Clips**, **Samples**.
- **Places:** User Library, Current Project, Imported Projects.
- **Folders with expand and collapse are the main way to browse;** tags only power search.
- Select to preview; double-click or drag to load.
- **The old flat browser is replaced, not kept alongside.**

### The preset picker inside the instrument
A centred preset field with **◀ ▶** to step through its folder (with preview), a dropdown with
the same folders as the browser, *Show in Browser* and *Save Preset As…*.

*Built in 4a:* the browser is one flat, searchable list (presets by category, then "Channel
Layouts") with a Preview key (UX.md §5.4), and the inspector has no preset field. **To change
in the Presets + Browser + device panel batch.** Reference:
`docs/design/meeting-2026-11-26/workflow-chip-synth.*`.

*Built in the Presets + Browser batch:* the browser in Live's structure (Collections / Library /
Places, folders, search with tags; Audio Effects, MIDI Effects and Imported Projects not shown
until they have content) and the in-instrument picker (◀ ▶ with one undo step for a run, Show in
Browser, Save Preset As…), UX.md §4g.

*Decided 2026-11-26:* this section is new.

## The mixer view
- **Machined knobs, plastic fader caps,** and 24 px M/S keys in the mixer's darker key style.
- **Warm meters:** warm white → amber → orange → red above 0 dB; **PEAK** per channel;
  **VOICES n / ∞** on studio tracks, the hardware channel on tracks that play on one.
- **The channel-budget bar** across the top, **two-digit number slots**, and wider strips that
  scroll sideways.
- Reference: `docs/design/meeting-2026-11-26/mixer.*` and `knobs.*` (option A);
  `meter-colours.*` option 2.

*Built in 4a:* the Mixer view key is disabled with its reason. *Built in 4b:* the mixer view
(Tab), as above (BATCH4B.md).

*Decided 2026-11-26:* this section is new.

## Export
- Seamless loops, stems and the game export, as today.
- **MIDI file:** the notes you wrote, or, behind More options, the notes the NES plays ("MIDI in
  and out", above).
- **Loudness targets** are an export setting (e.g. "Game: −16 LUFS / −1 dBTP").
- **Authentic export** bypasses Main's devices, so the file is exactly the chip mix.
- **Hardware export (phase A, in the first build):** **NSF**, **NSFe** (track names and
  lengths) and an **NES ROM** (iNES), for the 2A03 and the Famicom + VRC6. They contain the
  song and our own 6502 sound engine. **Warn** exports what the hardware can play and lists
  what was left out; **Strict** refuses while the checker has any mark. Formats, limits and
  the ROM's mapper are in `docs/specs/phase-a-checker-export.md`.

*Built in 4a:* the export applies Main's master gain after the mix and writes it to the JSON;
there are no loudness targets and no devices on Main yet. **To change in the export polish**
(authentic export once Main has devices).

*Decided 2026-11-26:* this section is new. *Decided 2026-12-03:* hardware export.

## The app shell (baseline for a real app)
- **Native menus.** On macOS the system menu bar: App, File, Edit, Create, View, Window, Help.
  On Windows the standard in-window menu bar.
  - **File:** New, Open, Open Recent, Save, Save As, Import (MIDI, audio, tracker projects),
    Export…, Project Settings, Quit
  - **Edit:** Undo, Redo, Cut, Copy, Paste, Duplicate, Delete, Select All, Rename
  - **Create:** Track, MIDI Clip
  - **View:** browser, piano roll, zoom
  - **Help:** keyboard shortcuts, About
- **Settings window** (Preferences on macOS): Audio (device, buffer size, sample rate),
  Display (frame-rate cap), Editing (default grid, follow playhead), Files (autosave,
  recovery), Warnings ("don't ask again" resets).
- **Project settings:** the console (shown, read-only: chosen once on the new-project screen),
  output filter. The chip and filter move **out of
  the top bar**. **Tempo lives in the top bar**, as in the reference, with the time signature
  next to it (not in Project Settings).
- **Ableton-standard editing**, including: double-click a note to delete it, double-click
  empty space to create one; Ctrl/Cmd+R renames clips and tracks; right-click context menus
  everywhere; a full shortcut map.
- **A new-project start** ("What's it for?") that tells a new user what to do first: it starts
  with parts named by role, one per channel, or from a MIDI file.

## What carries over (nothing important is thrown away)
The emulator, band-limited synthesis, the real-time engine (zero-dropout architecture), the
Vizia rendering and performance work, the piano roll, undo, the file format with its
migrations, the asset provenance, and seamless loop and stem export. What changes is the
model above them: fixed hardware lanes became instrument tracks, and profiles with locks
become a hardware target with a checker.

## Not in the first build (confirm)
Audio recording tracks and third-party plugin hosting. The next consoles (phase D) come after
the Famicom is complete. See IDEAS.md. *(2026-12-03: hardware export moved into the
first build; it was listed here.)*

## Dropped (2026-12-03)
- **Locks:** locked tracks (🔒), "Reset and lock", pinned faders and pans, unlocking, and the
  dialogs that asked before breaking a profile. The hardware target and the checker replace
  them.
- **The arcade board (YM2151 + K007232 + µPD7759).**
- **Studio and Analog instruments** (stays dropped): Cartwave is a chiptune DAW with Ableton's
  workflow, not a general synth workstation.

## Company, product and business model
- **Company: Glintworks.** Website **glintworks.studio**: one domain that hosts every product
  page (e.g. `glintworks.studio/cartwave`), in the style of getartcraft.com.
- **App: Cartwave.**
- **App icon:** concept A, "Chip, refined": a graphite board, a brushed-metal lid with an
  etched square wave, and one lime LED. A simplified variant is used at 32 px and below. It's
  drawn as vector. Reference: `docs/design/meeting-2026-11-26/cartwave-icon.*` (column A).
- **Company logo:** an **eight-point glint** (four long curved points plus four short
  diagonal triangles) in **one plain colour**: warm white `#F2E9D6` on dark, near-black
  `#1A1A1A` on light. No gradient, no glow.
  - Beside it, **Glintworks** in bold, with **STUDIO** letter-spaced underneath and tight to
    the wordmark.
  - The glint alone is the avatar and favicon.
  - Final-file tweaks (Sam): the star 3 px lower (centred on the visible letters), a 10 px gap
    to the wordmark, STUDIO's trailing letter-space trimmed, and slightly customised
    letterforms.
  - Reference: `docs/design/meeting-2026-11-26/glintworks-logo.*` (column A).
- **Business model: open core.**
  - **Free and open source forever** (MIT OR Apache-2.0): the app, **the full Famicom** (the
    2A03 and every expansion: VRC6, N163, FDS, VRC7, MMC5, Sunsoft 5B) with its targets, the
    hardware export and our 6502 sound engine, the core effects, and a genuinely good starter
    preset bank. **A free feature is never moved behind a paywall.**
  - **A free NES plugin** (VST3 and CLAP, then AU; phase B).
  - **Paid extensions**, from private repos under a commercial licence:
    - **Emulations** (the Genesis, the Game Boy, the SNES, future systems);
    - **premium effects;**
    - **Cartridges:** premium preset banks, kits, templates and genre packs, under a content
      licence.
  - One store on glintworks.studio. No nag screens, no crippled free version, and
    offline-friendly licence keys.
  - **Outside contributions** go into the open core only. GPL stays excluded everywhere. BSD-3
    (e.g. ymfm) is fine inside paid extensions, with attribution.
- ~~Still to do (CEO): official trademark checks for Glintworks and Cartwave~~: **cleared**
  (the rename prompt, 2026-11-27); the code rename is done (RENAME.md).

*Decided 2026-11-26:* this section is new. It answers open questions 1 (business model) and 3
(product name). *Decided 2026-12-03:* the full Famicom is free; a free NES plugin;
Emulations are the next consoles.

## Open questions for the CEO
1. ~~Business model~~: **decided 2026-11-26**, open core ("Company, product and business
   model").
2. ~~The first effects set~~: **decided 2026-11-26** for audio effects (Compressor, Limiter,
   Delay, Reverb) and MIDI effects (Chip Arp, Chord, Scale): "The device chain". Premium
   effects are paid extensions.
3. ~~The product name~~: **decided 2026-11-26**, Cartwave by Glintworks.

*Decided 2026-11-25:* studio tracks are unlimited (tracks, voices, effects). Time
signatures and tempo work exactly as in Ableton, including mid-song changes and tempo
automation. The second system is the 1989 arcade FM board *(dropped 2026-12-03)*.

## Build roadmap (2026-12-03; replaces the order of 2026-11-26)
- **A: the route to hardware.** The hardware target and the checker (exact rules for the 2A03
  and VRC6, warn by default, strict export refuses); old projects migrate and sound the same;
  our own 6502 sound engine plays hardware tracks in the editor ("editor = export"); NSF,
  NSFe and NES ROM export. Spec: `docs/specs/phase-a-checker-export.md`.
- **B: the producer's DAW.** A frame-level **effect lane** in the piano roll (arpeggio speed,
  slides, vibrato, duty, cuts, with readable names); **MIDI input and recording**; **the
  plugin** (VST3 and CLAP, then AU).
- **C: the whole Famicom.** N163, FDS, VRC7, MMC5 and Sunsoft 5B, with their real
  combination rules; **round-trip** with FamiStudio and FamiTracker text (import and export).
- **D: the next consoles:** Genesis, then Game Boy, then SNES (paid Emulations).
- **Alongside every phase: the newcomer path:** templates per style, a first-run guide and
  plain-language hover help (the status bar), so a newcomer never meets hexadecimal on day
  one.

Tracker import moves into phase C's round-trip; recording and MIDI input into phase B. Work
already planned that isn't above (the device chain, time signatures and scales, the export
polish, the Metal backend) keeps its place in the queue between phases; the order of
2026-11-26 is kept below for the record.

<details><summary>The order of 2026-11-26 (replaced)</summary>

1. **4a** (done, merged: tracks as instruments, hardware profiles and locks, the Main track);
2. **the authenticity A/B pass;**
3. **4b** (built on `batch4b/mixer`, BATCH4B.md: visual fixups, the mixer view, audible stereo
   pan, MIDI import, unison and detune);
4. **Presets + Browser + device panel** (Chip Synth, DPCM Sampler, the in-instrument picker,
   Mika's 100+ bank);
5. **Batch 5: automation** (the parameter registry is ready: docs/batch4a/parameters.md);
6. **the device chain** (MIDI effects, then audio effects);
7. **tracker import;**
8. **recording and MIDI input;**
9. **time signatures and scales;**
10. **the export polish;**
11. **the Metal backend;**
12. **the arcade board** (ymfm);
13. **the SNES.**

</details>

## Release plan (2026-12-04)
**1.0 ships complete, on Windows, macOS and Linux, with no public preview before it:** a chiptune DAW with
Ableton's workflow, where everything this document calls core works and the NES/Famicom route to hardware is
finished and tested end to end.

**In 1.0:** the DAW core; phase A (target and checker, our 6502 engine, NSF/NSFe and ROM export); phase B
without the plugin (the effect lane, MIDI keyboard input and recording, engine-data export; *to confirm*);
the device chain; time signatures and scales; the export polish; the newcomer path; Linux.
**Not in 1.0:** the plugin, the other Famicom chips and tracker round-trip (phase C); the next consoles (phase D).

The road to 1.0, in batches; each ends when its exit check passes:
1. **Finish phase A.** Exit: every phase A ticket merged; the exported NSF renders bit for bit like the editor.
2. **Phase A QA sweep.** Exit: every step passes or has a ticket.
3. **Studio | NES** (added 2026-12-05): the new-project screen, the switch, parts named by role with channels
   assigned automatically, the fix list that keeps the original, the simple export dialog; spec
   `docs/specs/studio-nes.md`, *its tickets awaiting the CEO's sign-off*. The device chain waits for that
   sign-off.
4. **The device chain:** MIDI effects (Chip Arp, Chord, Scale), then audio effects (Compressor, Limiter, Delay,
   Reverb), on any track and Main, with checker marks on console tracks. Exit: effects load from the browser,
   automate, and render identically in export.
5. **Time signatures and scales.** Exit: meter changes follow the ruler, grid, clock, loop and MIDI; scale input
   and fold work.
6. **Phase B without the plugin:** the effect lane, MIDI keyboard input and recording, engine-data export. Exit:
   recording is sample-accurate and undoable; engine data assembles in a test homebrew project.
7. **The export polish:** loudness targets, authentic export. Exit: within 0.5 LU and -1 dBTP.
8. **The newcomer path:** templates per style, a first-run guide, plain-language help. Exit: a scripted check
   that a new user can finish a template song.
9. **Linux:** the Wayland window, ALSA/PipeWire, in-window menus, file dialogs, drag and drop, an AppImage, the
   test harness. Exit: the full test suite passes on Linux.
10. **Release prep and the final full sweep.** Exit: every release checklist item done; the sweep passes on all
   three systems.

## How we work from here
1. **Every prompt starts with VISION.md.** Claude reads it first.
2. **New ideas go to IDEAS.md**, not straight into a build.
3. **Next step:** a code-free **UX audit** of the current app, measured against this page,
   which Nadia turns into UX.md (must / should / later, marked by the CEO).
4. Then build in batches, **with an automated test for every specified behaviour**. Then
   dogfood with real songs.

## Decisions

*2026-11-25, CEO, recorded by the app-shell run (SHELL_PROMPT.md):*
- **Tempo lives in the top bar**, as in the reference, with the time signature next to it.
  It is not repeated in Project Settings (principle 2). Changed in "The app shell".
- **A single click on an automation breakpoint deletes it**, as in the reference (it was a
  double-click here). Changed in "Automation".
- **UX.md** (from the UX audit's draft, every proposed priority accepted) is the build spec
  from now on. The replaced `CLAUDE.md` points here first.

*2026-11-26, CEO, the meeting, recorded by the docs update (DOCS_UPDATE_PROMPT.md,
[DOCS-2026-11-26.md](DOCS-2026-11-26.md), RUNLOG DOC-D*):*
- Cartwave by Glintworks, open core, the icon and the logo; Mika Torres joins (Sound Design).
- Chip Synth with a Voice selector, DPCM Sampler, FM Synth later; studio-only Unison, Detune
  and Drift (pitch wander); locked devices dimmed.
- Locked tracks in the mixer; the Main track; the device chain and which effects are allowed
  where; export loudness targets and authentic export.
- The browser in Live's structure (replacing the flat one) and the in-instrument preset picker;
  presets credited to Jeffrey Scott Frederick.
- The mixer view; tracker import (never NSF); the authenticity method; reference listening.
- The roadmap of 2026-11-26. Reference boards: `docs/design/meeting-2026-11-26/` (its README gives
  each board's status).

*2026-12-03, CEO, the meeting of 2026-12-02/03, from the creators research
(`reviews/2026-12-creators/`), signed off by the CEO on 2026-12-03:*
- **The checker replaces locks:** a hardware target (NES 2A03, Famicom + VRC6); the checker
  warns by default and a strict export refuses; the rules are exact; no locked tracks, "Reset
  and lock" or pinned faders; old projects move over and sound exactly the same.
- **Hardware export in the first build:** NSF/NSFe and an NES ROM, for the 2A03 and the VRC6
  (one-way, approved by the CEO). NSF import stays forbidden; export is not import.
- **Editor = export:** our own 6502 sound engine in our emulator; no borrowed engine.
- **The roadmap A–D** and the newcomer path alongside every phase.
- **Business:** the full Famicom is free; other consoles are paid Emulations; Cartridges are
  paid; a free NES plugin.
- **Next consoles:** Genesis, then Game Boy, then SNES; the arcade board (YM2151) is dropped.
- **Studio and Analog instruments stay dropped:** Cartwave is a chiptune DAW with Ableton's
  workflow.

*2026-12-05, CEO, the meeting on Run 11's report, recorded by Run 12 (awaiting the CEO's sign-off
of this text):*
- **Rule #1: anyone can use it.** If a newcomer would have to ask what something means, it's wrong.
- **The switch is Studio | (the project's console)**, for example STUDIO | NES; "Normal" is now
  "Studio" everywhere; no "Listen as" label, hovering explains it. **The switch never chooses the
  console:** it is chosen once, on the new-project screen ("What's it for?"), and stays with the
  project; no ▾ menu.
- **Moving a song to another console or app is MIDI:** MIDI export writes the notes you wrote,
  with no question; "the notes the NES plays" is behind More options; the new-project screen gets
  "Start from a MIDI file".
- **Every applied fix keeps a copy of the original part**, for undo and "go back to my original".
- **Cartwave never drops notes on reopen:** a chord on a console track is kept and marked.
- **The Studio | NES batch** comes before the device chain, which waits for its sign-off.
