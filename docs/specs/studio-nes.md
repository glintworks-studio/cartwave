# Studio | NES: the batch spec

*Draft for the owner's sign-off · 2026-12-05 · Design (Sam), Run 12 §4 · Builds nothing.*
*Sources: the owner's decisions of 2026-12-05 (Run 12 §0, recorded in the factory's DECISIONS), Sam's canvas
(the six boards of 2026-12-05), [VISION.md](../../VISION.md), [UX.md](../../UX.md),
[VISUAL-SPEC.md](../design/VISUAL-SPEC.md), the code at `main` b6a487e. Mockups: [studio-nes/](studio-nes/)
(HTML in the app's tokens and fonts; `render.sh` draws them to PNG with a headless Chromium).*

**The workflow in one line:** write freely in **Studio**; flip the switch to **NES** to hear what a real NES
plays; fix what differs in plain words, with a preview, keeping your original; export.

**Rule #1 (the owner's): anyone can use it. If a newcomer would have to ask what something means, it's wrong.**
In this spec "a newcomer" is VISION's audience: someone who knows a modern DAW, and nothing about the NES or
trackers (owner question Q1). A word passes when it is clear from itself or from what sits beside it on the
screen; hover help backs a word up, it never rescues one.

---

## 0. What the owner decided, and what follows from it

| # | Decision (Run 12 §0) | What it means in this batch |
|---|---|---|
| 0.1 | Rule #1 | §7: every word on every screen, checked |
| 0.2 | The switch is **Studio \| (the project's console)**; "Normal" is now "Studio" everywhere; no "Listen as" label, hovering explains | §2 |
| 0.3 | The switch never chooses the console; the console is chosen once on the new-project screen and stays; no ▾ | §1; Project Settings shows the console, read-only (today it is a choice: `views/modal.rs` "Hardware target") |
| 0.4 | Moving a song to another console or app is MIDI; MIDI export writes the notes you wrote, no question, with the line "Saves your notes as you wrote them. Sounds aren't included."; "The notes the NES plays" behind More options; the new-project screen gets "Start from a MIDI file" | §1, §6 |
| 0.5 | Every applied fix keeps a copy of the original part | §4 |
| 0.6 | T88: Cartwave never drops notes on reopen; a chord on a console track is kept and marked | §5 (T88 itself is fixed in Run 12; this batch adds what you see) |
| 0.12 | T86 and T95 fold into this batch | T86: §1 (one part per channel); T95: §6.3 |

**Two consequences to sign off with the spec** (they change VISION's text, which Marcus updates in Run 12 §3):
- **A part with no voice is silent on the NES side.** VISION says a studio track "is heard in the editor and
  marked". With the switch, the NES side is *what the NES plays*, so a part with no free voice is heard on the
  Studio side only, drawn faint on the NES side, and counted in the banner. Nothing is lost: flip to Studio.
- **The Studio side plays every part with no limits, console parts included** (chords, wide sounds, effects
  later). Today a part on a channel always plays through the console. The NES side plays exactly what the
  editor plays today, so the golden render and corpus hashes don't move (SN1's acceptance).

## The screens

| File | Screen | In the pack |
|---|---|---|
| `1-new-project.png` | New project: what's it for? | **yes (1)** |
| `2-switch.png` | The switch in row 2, on Studio | |
| `3-nes.png` | Flipped to NES: the banner and the marks | **yes (2)** |
| `4-fix-list.png` | The fix list: listen, then apply | **yes (3)** |
| `5-original.png` | After a fix: the kept original | |
| `6-start-from-midi.png` | Start from a MIDI file: 7 parts, 5 voices | **yes (4)** |
| `7-reopen.png` | Reopened: the chord is still there, marked | |
| `8-export.png` | The export dialog from the icon key | **yes (5)** |
| `9-export-midi.png` | MIDI export, More options open | |

Purple dashed boxes on the screens are notes for the reader, not part of the app.

---

## 1. New project: "What's it for?" (closes T86)

Opens on File ▸ New and on first start (and from File ▸ New from MIDI File…, which goes straight to §3's
table). Screen 1.

- **Three choices**, one selected (NES by default; the last choice is remembered in settings):
  - **Just music**: "Any sound, as big as you like. No console." No switch (§2).
  - **NES**: "The classic 8-bit sound. Five voices: two pulse voices (square waves), a triangle, noise for
    drums, and short samples." (`Target::Nes2A03`)
  - **NES with an extra sound chip**: "Three more voices (two extra pulses and a saw), as some Japanese
    cartridges had. They play on the Japanese NES, the Famicom." (`Target::FamicomVrc6`)
  - Genesis, Game Boy and SNES are **not listed until they exist** (VISION principle 3: nothing pretends to
    work). The canvas showed them as "Later": owner question Q6.
- **"It starts with these parts"**, beside the choice, updates with it. **One part per voice**, named by role:

  | Part | NES voice | Colour (palette) | Starting sound |
  |---|---|---|---|
  | Melody | Pulse 1 | Sky `#4FA8E0` (`NEW_PULSE`) | a lead from the NES sounds |
  | Harmony | Pulse 2 | a teal from the palette | a soft pulse |
  | Bass | Triangle | `LANE_TRI` | the triangle bass |
  | Drums | Noise | `LANE_NOISE` | the noise kit |
  | Samples | Samples | `LANE_DPCM` | the sample kit |
  | *with the extra chip:* Lead 2 | Extra pulse 1 | `LANE_VRC6_PULSE` | a lead |
  | Pad | Extra pulse 2 | a palette pink | a soft pulse (Pads play arpeggios, §4) |
  | Brass | Saw | `LANE_VRC6_SAW` | a saw brass |

  "Just music" starts the same five parts with no voices. Today `Arrangement::new_project` makes four studio
  tracks (Pulse 1, Pulse 2, Triangle, Noise) with no target: **this is T86** (a new NES project has no part on
  a channel). The new screen replaces it; the starting sounds are Mika's pick from the bank (SN2).
- The line under the parts: "One part for each of the NES's five voices. Add more parts anytime: a part with no
  free voice plays in Studio only."
- The footer line: "To move a song to another console later: export it as MIDI, start a new project, and
  start from that MIDI file."
- **Buttons:** Start from a MIDI file… (a file dialog, then §3's table) · Open an example song · Cancel ·
  **Create** (Enter). Esc cancels; on first start Cancel opens an empty NES project.
- The console is never chosen anywhere else: Project Settings shows "Console: NES" read-only with the
  footer line as its hover help.

## 2. The switch: row 2 of the top bar

Screens 2 and 3. Replaces the right-hand group of row 1 (UX.md TB5, TB8).

- **The top bar gets a second row**, 48 px, attached under today's 76 px row (no gap, one hairline `#1A1A1A`
  under row 2): **the spectrum** takes the row's width, 16 px side padding, then 12 px, then **the switch** at
  the right end. Both are 40 px tall (the key height). The spectrum keeps its well (`#151515`, 1 px `#323232`,
  radius 8), its styles (right-click) and its bars (4 px wide, 4 apart); a wider well shows more bars.
- **Row 1** loses the spectrum; CPU / MEM move left by its width; **the export key** (§6) sits right of them.
- **The switch:** a well 224 × 40 (`#0C0C0C`, 1 px `#323232`, radius 8, the inset shadow), two segments
  108 × 32 (radius 4) inside a 4 px inset, no gap. Text Inter 700 12, tracking .06em, uppercase:
  **STUDIO** and the console's short name (**NES**; **NES + CHIP** with the extra chip (design's pick, 2026-12-08: "NES+" didn't say what the plus is); later GENESIS, GAME BOY, SNES:
  108 px fits the longest, so the bar never shifts between projects). The lit segment: the canvas's lime fill
  (`#D6E464 → #B9C845`, text `#141414`, 10.0:1 at its darkest); the other: text `#9A9A9A` (6.9:1).
  Lime here is a toggle on-state (VISUAL-SPEC §1); a *filled* lime segment is new: owner question Q4.
- **One click** on the other segment flips it; **nothing else moves**. Keyboard: a shortcut is proposed in
  SN1 (the shortcut table owns it). Flipping during playback switches the sound at the next audio block with
  no gap and no click (an equal-power crossfade over one block is allowed).
- **Hover help** (status bar, right): "Studio: hear your song with no limits. NES: hear it the way a real NES
  plays it."
- **No switch in a "Just music" project**: the spectrum takes the whole row.
- **What each side plays:**
  - **Studio:** every part as written, with no limits (chords, wide sounds, any number of parts), each on
    its own chip voice: today's studio path, now for console parts too.
  - **NES:** exactly what the NES plays: today's console path (our 6502 engine in the emulator; editor =
    export). Parts with no voice are silent.
- **Saved with the project** (the side last used); a project opens on that side. New projects open on Studio.
- **The banner** (screen 3): on the NES side only, and only when something differs, a 40 px band in the top
  bar's row 2, in the spectrum's box left of the Studio | NES switch (the owner, d-2026-12-10-17), in every layout:
  the spectrum is hidden while it shows, and the lanes never move when it comes and goes. Amber warning mark,
  "You're hearing your song the way a real NES plays it." then, in `#9A9A9A`, "3 things sound different from Studio." and **Show me** (opens §4's list). Nothing
  differs: no banner (VISION principle 6). The count is the fix list's row count (one row per *kind of thing
  per part*, §4), never the checker's raw mark count.
- **On the NES side the lanes show the difference:** a note the NES won't play is drawn at 30 % opacity
  (the chord's other notes, a part with no voice); an amber tag sits on the clip where it starts ("Chord: the
  NES plays 1 note"; "8 chords: the NES plays 1 note each"); the part gets the amber mark after its name, and a click on it
  opens the fix list at its row (the owner, 2026-12-08: no ring on the voice badge; the badge stays the
  voice menu on both sides). The Studio side shows no marks at all (you're writing freely).

## 3. Voices are assigned automatically; more parts than voices

Screen 6. Today: `midi_tracks::plan` (drums → Noise, a part named DPCM/Samples → DPCM, the lowest melodic part →
Triangle, the rest → Pulse) and the badge's channel menu.

**Where it applies:** a new part (Create ▸ Part, ▸ a role), Start from a MIDI file, File ▸ Import ▸ MIDI File…,
a dragged `.mid`, and loading a NES sound onto a part that has no voice.

**The rule, in order:**
1. **A role for each part.** From the MIDI file: a drum part (channel 10, or a percussion program) → Drums; a
   second drum part, or one named "kick", "snare", "sample(s)", "DPCM" → Samples; of the melodic parts, the
   lowest on average → Bass; the one with the most notes in the top half of the pitch range → Melody; the next
   → Harmony; with the extra chip, the next → Lead 2, then the one with the most chords → Pad, then → Brass.
   Parts that don't fit a role keep their name and get the role "Part".
2. **Each role's voice:** Melody → Pulse 1, Harmony → Pulse 2, Bass → Triangle, Drums → Noise, Samples →
   Samples, Lead 2 → Extra pulse 1, Pad → Extra pulse 2, Brass → Saw. A role whose voice is taken takes a free
   voice of the same kind (a pulse for a pulse), else none.
3. **More parts than voices:** a voice goes to the part with the most notes among those that want it; the
   others become **Studio only**: kept as written, heard on the Studio side, silent on the NES side, counted in
   the banner, listed in the fix list.
4. **Every note comes in as written.** A chord on a part with a voice is kept and marked (§5), never reduced
   on the way in. *Changes today's import:* its "Fit" and "Fit, chords as arpeggios" choices move into the fix
   list (§4), and the import's conflict dialog goes (VISION "Importing MIDI"; UX.md S5): **the table on screen 6
   is the only question**, and it is asked only when the file has more parts than voices or a part gets no
   voice. Otherwise the parts arrive with no question.

**Screen 6's table:** IN THE FILE (the file's part names) · NOTES · BECOMES (the role) · PLAYS ON THE NES (the
voice, or an amber menu "Studio only: no free voice"). The menu offers:
- **Studio only: no free voice** — "You hear it in Studio; the NES leaves it out."
- **Take Pulse 2 from Harmony** (one per voice of that kind) — "Harmony becomes Studio only."
- **Share Pulse 2 with Harmony** — "Plays where Harmony rests; Harmony wins where both play." *A proposal (SN12):* the
  engine plays one part per voice today, so sharing is new engine, checker and file work. Owner question Q3;
  without it, the menu has the first two items.

The line under the table: "Every note comes in as written. Chords on one voice are kept and marked, and the fix
list offers a fix. You can change any part's voice later in its header."

**Later changes:** the voice badge in the part's header is the voice menu (today's channel menu, in new words:
"Plays on: Pulse 1 ›", "Studio only"), with the same Take / Share items.

## 4. The fix list, in plain words: listen, then apply; the original is kept

Screens 4 and 5. Replaces the checker report panel's face (VISUAL-SPEC §4c; UX.md CK-02, CK-03) for everything
that has a fix; the checker's rules (`checker/`) are unchanged and stay the source.

- **Opens** from the banner's Show me, from a click on an amber tag or on the mark after a part's name (scrolled to that row), and from the
  status bar's checker item. A panel 640 px wide at the right, under the top bar's row 2 (where the banner is), over the lanes, so the parts
  stay in view. Title: "3 things sound different on the NES"; under it "Listen to a fix first. Nothing changes
  until you apply it."
- **One row per kind of thing per part** (eight chords in one part are one row, "8 chords, bars 1 to 8"). Each
  row: the part's name (amber) and where; one sentence that says what the NES does, in words; the fix choices
  as radio buttons (a row with one fix says it as a sentence instead: "The fix: play one voice."); **Listen**
  and **Apply**; at the right, in `#9A9A9A`, why the default was chosen, in the role's words ("Bass: the lowest
  note keeps the line"; no checker IDs).
- **Listen** plays the fixed version from the row's place, looped over its bars, on the NES side, until
  **Stop** (the same button) or another Listen. Nothing is written to the song. The status bar says "Listening
  to the fix: Harmony as fast arpeggios. Nothing has changed yet."
- **Apply** applies that row (one undo step) and keeps the original (below); **Apply all 3** applies every row
  with its current choice (one undo step). **Close** and Esc close. A row that is applied leaves the list.
- **Defaults by role** (the owner's): **Melody, Lead 2 → keep the top note; Bass → keep the bottom note;
  Harmony, Pad, and any part named or detected as chords → play them as fast arpeggios**; anything else → keep
  the top note. Arpeggio speed: one note per frame (today's `midi_tracks` arpeggio), the classic chip trick.
- **What the list says, rule by rule** (the checker's IDs never show here; they stay in the report's details for
  people who want them):

  | Rule | The row says | Fix choices (default first by role) |
  |---|---|---|
  | N-01 chord on a voice | "A chord of 3 notes. The NES plays one note at a time on a part." | Keep the top note · Keep the bottom note · Play it as a fast arpeggio (the notes take turns) |
  | N-02, N-03, N-05 range | "Too low for the triangle: the NES can't play below A0." (the real limit, in note names) | Move it up an octave · Leave it out |
  | K-06 Unison / Detune / Drift | "A wide sound (3 voices per note). The NES plays one voice." | Play one voice |
  | K-08 fader or pan | "Turned down to −6 dB: the NES plays this voice at its own level." / "Panned left: the NES plays in the middle." | Set it to 0 dB / to the middle |
  | no free voice (C-rules) | "No free voice: the NES leaves this part out." | Take a voice from … · (Share, if Q3) · Leave it out |
  | S-01, S-02 too big | "Too big for an NES file: 1,204 bytes over." | none in the list: Show me lists the biggest parts and samples |
  | D-rules (samples) | "This sample is too long for the NES's sample memory." | Shorten it to fit · Leave it out |
  | S-03 over budget, ROM (RB1, d-2026-12-09b-4; words d-2026-12-10-8) | "Very busy at its busiest moment: it may slow down on a real NES." (the count is in Details only; counted on the cartridge card, and on the NES music file card when the file itself is over budget by its own peak; never stops an export, nor does the export's own S-03 mark, a frame over 29,780 cycles, listed in the same words: EX4) | none |

- **The kept original (owner's 0.5).** Every Apply stores the part's notes and settings as they were, once per
  part (a second fix keeps the first original, the one you wrote). The clip where the fix was made carries a
  neutral tag "Fixed · original kept" (`#C8C8C8` on `#1C1C1C`, 10.2:1; not amber, nothing is wrong). The part's
  menu (right-click the header or a clip) gets: **Listen to my original** (plays it on the Studio side, from the
  playhead, until stopped) · **Go back to my original** (one undo step; the marks come back) · **Forget my
  original** (frees it; one undo step) · and a grey line saying what was fixed ("Fixed: 1 chord, top note kept
  (bar 3)"). The original is saved in the project (file format: SN5, one-way) until you go back or forget it.
- **Undo** still works as always: Apply, Apply all, Go back and Forget are each one undo step.

## 5. Reopening keeps everything and marks what doesn't fit (T88)

Screen 7. T88 (Run 12 §2) stops `file.rs` making console parts monophonic on load (`resolve_mono`, lines
974-977). This batch adds what you see:
- **Load changes nothing**: every note, setting and kept original comes back as saved (the save → reopen → save
  round trip is byte-identical: SN6's test).
- What the NES can't play is marked as it was before saving: faint notes and the amber tag on the NES side, the
  banner's count, the fix list's rows.
- The status bar's message on opening, when anything is marked: "Opened · My song. Nothing was changed: 1 chord
  the NES plays as one note is kept and marked." With nothing marked: today's "Opened · My song".
- A file from before T88 that was already reduced on a reopen can't be repaired (the note was not saved); nothing
  to say about it.

## 6. Export: the simple dialog

Screens 8 and 9. Replaces today's dialog face (`views/export_dialog.rs`, UX.md §5.7 E1-E5); its behaviour
(remembered choices, Esc / Enter, refusals that say why) stays.

### 6.1 The export key
An icon key (40 × 40, the key material, the canvas's upload arrow, `#D6D6D6`) right of CPU / MEM, 12 px after
them, the last thing in row 1. Hover help: "Export: save your song as audio, an NES file or MIDI." Cmd+Shift+R
still opens the dialog. The dialog opens under the key, right-aligned with it, 560 px wide.

### 6.2 The dialog
- **Four choices** (radio cards, the selected one with the `#9A9A9A` ring):

  | Choice | Its line |
  |---|---|
  | **Audio file** (WAV) | "For videos, games and sharing. Sounds the way you hear it now: Studio." (or "…: NES.") |
  | **NES music file** (NSF) | "Plays in NES music players, exactly like the NES side." |
  | **NES cartridge** (ROM) | "Plays in NES emulators and on a flash cartridge, exactly like the NES side." |
  | **MIDI file** | "Saves your notes as you wrote them. Sounds aren't included." (the owner's line) |

  In a "Just music" project the two NES choices are not shown (nothing to export them from).
- **One status line** under the choices, in words, never numbers of cycles or bytes:
  - all clear: "✓ Ready for the NES: everything plays exactly as you hear it on the NES side."
  - marks: amber mark, "**3 things sound different on the NES.** The cartridge plays the NES version, the one you
    hear on the NES side." and **Show me** (the fix list).
  - too big: "Too big for an NES file: 1,204 bytes over." and Show me. (The only number, and only when it's a
    problem; it says how much to cut.)
  - MIDI: "✓ Every part is included, one MIDI track per part, with its name."
- **More options ›** (a toggle; "Fewer options ‹" when open), remembered:
  - **MIDI:** "The notes you wrote" (default) · "The notes the NES plays" — "One note at a time per part, the NES
    version of every chord; parts with no voice left out."
  - **NES music file:** "Add song names and lengths (NSFe)" · "If something can't play on the NES: Export the
    NES version (default) · Don't export" (today's Warn / Strict) · Loop.
  - **NES cartridge:** the same "If something can't play…" choice · the title shown on screen.
  - **Audio file:** "Sound: as you hear it now (default) · Studio · NES" · Range (whole song, loop, selection) ·
    "One file per part (stems)" · Loudness (today's options).
- **Buttons:** More options · Cancel · **Export…** (Enter; it opens the save dialog). A refusal (Don't export
  with marks, too big) disables Export… and the status line says why, first (E3, E5).
- **Gone from the face:** Target, Mode, Warn, Strict, the Size, CPU and Loop lines, the checker's IDs.

### 6.3 T95: why the peak said 7,712 of 3,000 with no mark — and the answer
**It is frame 0's INIT.** Found in the code and confirmed by the run evidence:
- The export's CPU profile adds INIT to the first frame: `nsf.rs` lines 452-455 and `rom.rs` lines 615-618 push
  `c + init` for `k == 0` into `cycles_per_frame`. The checker's S-03 (`checker/mod.rs` `cpu`) takes the max of
  that list as the "peak", so frame 0 (INIT plus the first PLAY) is the peak.
- The corpus test that holds the budget (`crates/ui/tests/engine6502.rs`) measures PLAY's peak and reports INIT
  separately (`PLAY avg … peak …; INIT …`), and every corpus song passes ≤ 3,000 (2A03). So the same engine
  shows ≤ 3,000 in its test and 7,712 in the dialog: the dialog counts INIT.
- Run 11's late-write scan agrees: all 2,895 late writes (0.213 %) are in frame 0, all in the first PLAY, from
  2,668 to 8,185 cycles after the tick (`runs/r11-T76/part2-late-writes.txt`): the first PLAY starts after INIT.
  Elsewhere the latest write is 772 cycles after its tick.
- **No mark is right.** S-03's hard limit is the frame, 29,780 cycles; the 1,500 / 3,000 figures are the engine
  team's budget (phase A spec §6.3), shown as Info. 7,712 is a quarter of a frame.
- **Not shown, and not counted.** INIT runs once, before the song's first frame (an NSF player calls it before
  PLAY; the ROM's reset code runs it before turning on the frame interrupt), so it isn't under the per-frame
  limit. SN9: the per-frame profile is PLAY only (INIT kept as its own number in the report's details), and the
  dialog shows no cycle counts at all (§6.2).
- **Found on the way:** the checker's VRC6 budget is 2,000 / 4,000 (`checker/mod.rs`), the spec's is 3,000 /
  6,000 since 2026-12-04 (phase A spec §6.3; the corpus test uses 3,000 / 6,000). VRC6 songs over 4,000 show
  "budget 2000 / 4000" while within the real budget. SN9 aligns the checker with the spec.

### 6.4 MIDI export (new: MIDI export doesn't exist today; import does)
- A Type 1 file, 960 PPQ (the song's own resolution), the tempo map and time signature, **one track per part**
  in the order of the parts, named as the part, each part on its own MIDI channel (Drums on channel 10).
- **The notes you wrote:** every note as written (chords, overlaps), velocities, the Studio side's notes,
  Studio-only parts included. Kept originals are not exported (the current part is).
- **The notes the NES plays:** the notes after the NES's changes, as the NES side plays them: one note at a time
  per part (the console's own reduction, "the last note wins", or the applied fix), arpeggios written out as
  notes, parts with no voice left out.
- Round trip: export, then Start from a MIDI file, gives the same parts, names, roles and notes (SN8's test).

## 7. Every word on every screen, checked against rule #1

✓ passes (clear from itself or what's beside it) · ✗ fails (changed, the new words are on the screens) ·
~ borderline (passes for VISION's newcomer; flagged). The words are the mockups' visible text (extracted from the
rendered pages, annotations excluded), first screen where each appears; then the words this batch removes.

### 7.1 On the screens

| Screen | Words | Rule #1 | Note |
|---|---|---|---|
| all | 48k · 24-bit | ✓ | DAW-standard rate and depth (UX.md TB3) |
| all | 0:00.00 TIME · 1.1.1 POSITION · – START · – LENGTH · 150.00 BPM | ✓ | the DAW's own display; "–" = no selection |
| all | TAP | ✓ | tap tempo, as in every DAW; hover help explains |
| all | CPU · 4 % | ✓ | the DAW's CPU meter. Today "OFF" with no audio output: ✗, shows "–" and the status bar's "no audio output" problem says why |
| all | MEM · 100 MB | ~ | an abbreviation a DAW user may not read as memory; SN11 proposes **MEMORY** (the cell widens to 112 px) |
| all | STUDIO · NES | ✓ | the owner's switch; hover says what each does |
| all | (export key, icon) | ✓ | the share/upload arrow; hover help "Export: save your song as audio, an NES file or MIDI." |
| all | BROWSER · Search sounds and clips | ✓ | today "Search sounds, devices, clips": "devices" ✗ until devices exist |
| all | COLLECTIONS · Favourites · LIBRARY · Sounds · Drums · Instruments · Clips · Samples | ✓ | |
| all | NES sounds | ✗→✓ | today **Hardware**: a newcomer asks "what hardware?". Sounds made for the NES's voices |
| all | SOUNDS · Leads · Basses · Pads · Bells & Keys · Game Sounds | ✓ | |
| all | Arpeggios | ✗→✓ | today **Arps** (slang) |
| all | PLACES · My sounds · This project | ✗→✓ | today **User Library**, **Current Project** |
| all | PARTS | ✗→✓ | today **TRACKS**: the owner's parts named by role (§0 docs item 1). "Track" stays in menus where a DAW user looks for it (Create ▸ Part *(Track)*): SN10 lists them |
| all | 1 … 8 (ruler) | ✓ | bars |
| all | Melody · Harmony · Bass · Drums · Samples (part names) | ✓ | roles; the user can rename |
| all | Pulse 1 · Pulse 2 · Triangle · Noise · Samples (voice badges) | ~ | the NES's own voice names, needed to be exact; introduced on screen 1 ("two pulse voices (square waves), a triangle, noise for drums, and short samples"). Today **2A03 P1, 2A03 TRI, 2A03 NOI, 2A03 DPCM**: ✗ (chip code names) |
| all | Extra pulse 1 · Extra pulse 2 · Saw | ✓ | today **VRC6 P1, VRC6 P2, VRC6 SAW**: ✗ |
| all | Studio only | ✓ | a part with no voice; today **PULSE / TRIANGLE …** (the type on a studio track): ✗ |
| all | Bright Square Lead · Soft Square Pad · Round Triangle Bass · Punchy Noise Kit · Kick and Snare | ✓ | sound names (the bank's) |
| all | Hook · Chords · Bassline · Beat · Hits · Line | ✓ | example clip names (the user's) |
| all | M · S | ✓ | mute / solo, every DAW |
| all | 0.0 dB · Main · PEAK · −inf | ✓ | DAW-standard |
| all | Saved · My song · Opened · My song | ✓ | today's status messages |
| 1 | New project: what's it for? | ✓ | |
| 1 | Choose where your song will play. You choose this once: it stays with the project. | ✓ | the canvas said "You can change this anytime": ✗ against §0.3, changed |
| 1 | Just music · Any sound, as big as you like. No console. | ✓ | |
| 1 | NES · The classic 8-bit sound. Five voices: two pulse voices (square waves), a triangle, noise for drums, and short samples. | ✓ | introduces every voice name the badges use |
| 1 | NES with an extra sound chip · Three more voices (two extra pulses and a saw), as some Japanese cartridges had. They play on the Japanese NES, the Famicom. | ~ | "Famicom" is explained in place; "VRC6" never shows. "saw" is a DAW user's word (a saw wave) |
| 1 | IT STARTS WITH THESE PARTS | ✓ | |
| 1 | One part for each of the NES's five voices. Add more parts anytime: a part with no free voice plays in Studio only. | ✓ | |
| 1 | To move a song to another console later: export it as MIDI, start a new project, and start from that MIDI file. | ✓ | the owner's §0.4 route, in steps |
| 1 | Start from a MIDI file… · Open an example song · Cancel · Create | ✓ | |
| 2 | Studio: hear your song with no limits. NES: hear it the way a real NES plays it. | ✓ | the switch's hover help (no label, §0.2) |
| 3 | You're hearing your song the way a real NES plays it. · 3 things sound different from Studio. · Show me | ✓ | |
| 3 | ⚠ Chord: the NES plays 1 note · ⚠ 8 chords: the NES plays 1 note each | ✓ | the canvas's "Chord → plays 1 note": the arrow reads as "becomes", reworded |
| 3 | Soft Square Pad · Wide | ✓ | a sound with Unison > 1 shows "Wide" after its name; the canvas's "Big (unison)": "unison" ✗ |
| 3 | NES: you hear what a real NES plays. Your song is unchanged; click Studio to hear it with no limits. | ✓ | the switch's hover help on the NES side |
| 4 | 3 things sound different on the NES · Listen to a fix first. Nothing changes until you apply it. | ✓ | |
| 4 | bar 3 · 8 chords, bars 1 to 8 · the sound | ✓ | where |
| 4 | A chord of 3 notes. The NES plays one note at a time on a part. · Chords. The NES plays one note at a time on a part. | ✓ | |
| 4 | Keep the top note · Keep the bottom note | ✓ | |
| 4 | Play it as a fast arpeggio (the notes take turns) · Play them as fast arpeggios (the notes take turns) | ✓ | "arpeggio" glossed in place |
| 4 | A wide sound (3 voices per note). The NES plays one voice. · Play one voice | ✓ | today "Unison" in the message: ✗ |
| 4 | ▶ Listen · ■ Stop · Apply · Apply all 3 · Close | ✓ | |
| 4 | Melody: the top note carries the tune · Bass: the lowest note keeps the line · Harmony: an arpeggio keeps every note | ✓ | why the default, in role words |
| 4 | The fix: play one voice. | ✓ | a row with one fix: a sentence, no lone radio |
| 4 | Every fix keeps a copy of your original part. Go back to it anytime (right-click the part). | ✓ | |
| 4 | Listening to the fix: Harmony as fast arpeggios. Nothing has changed yet. | ✓ | status bar |
| 5 | Fixed · original kept | ✓ | |
| 5 | Rename · Colour › · Plays on: Pulse 1 › · Delete | ✓ | today's track menu; "Channel ›" ✗ → "Plays on" |
| 5 | Listen to my original · Go back to my original · Forget my original | ✓ | |
| 5 | Fixed: 1 chord, top note kept (bar 3) | ✓ | |
| 5 | Fixed: Melody, bar 3: kept the top note. Your original is kept (right-click the part). | ✓ | status bar |
| 5 | Go back to my original: Melody plays exactly as you wrote it again. One undo step. | ✓ | hover help |
| 6 | Start from a MIDI file: my-song.mid | ✓ | |
| 6 | A new NES project. This file has 7 parts; the NES has 5 voices. Each part gets the voice that suits it best. | ✓ | |
| 6 | IN THE FILE · NOTES · BECOMES · PLAYS ON THE NES | ✓ | |
| 6 | Lead · Counter melody · Drum kit · Kick and snare · Piano chords · Strings (and their note counts) | ✓ | the file's own names |
| 6 | Chords · Pad | ✓ | roles |
| 6 | Studio only: no free voice · You hear it in Studio; the NES leaves it out. | ✓ | |
| 6 | Take Pulse 2 from Harmony · Harmony becomes Studio only. | ✓ | |
| 6 | Share Pulse 2 with Harmony · Plays where Harmony rests; Harmony wins where both play. | ✓ | Q3 |
| 6 | Every note comes in as written. Chords on one voice are kept and marked, and the fix list offers a fix. You can change any part's voice later in its header. | ✓ | |
| 6 | Back | ✓ | |
| 7 | 1 thing sounds different from Studio. | ✓ | |
| 7 | Opened · My song. Nothing was changed: 1 chord the NES plays as one note is kept and marked. | ✓ | |
| 8 | Export | ✓ | |
| 8 | Audio file (WAV) · For videos, games and sharing. Sounds the way you hear it now: Studio. | ✓ | the format in brackets, after the plain name |
| 8 | NES music file (NSF) · Plays in NES music players, exactly like the NES side. | ✓ | |
| 8 | NES cartridge (ROM) · Plays in NES emulators and on a flash cartridge, exactly like the NES side. | ~ | "emulator" and "flash cartridge" are the words of the people who need this choice; others pass it by |
| 8 | MIDI file · Saves your notes as you wrote them. Sounds aren't included. | ✓ | the owner's line |
| 8 | 3 things sound different on the NES. The cartridge plays the NES version, the one you hear on the NES side. · Show me | ✓ | |
| 8 | More options › · Cancel · Export… | ✓ | |
| 8 | Export: save your song as audio, an NES file or MIDI. | ✓ | hover help |
| 9 | ✓ Every part is included, one MIDI track per part, with its name. | ✓ | |
| 9 | MORE OPTIONS · The notes you wrote · The notes the NES plays · One note at a time per part, the NES version of every chord; parts with no voice left out. · Fewer options ‹ | ✓ | |

**Specified but not drawn** (§6.2's More options, §4's rows): "Add song names and lengths (NSFe)" ✓ · "If
something can't play on the NES: Export the NES version · Don't export" ✓ · Loop ✓ · "Sound: as you hear it now ·
Studio · NES" ✓ · Range ✓ · "One file per part (stems)" ✓ · Loudness ✓ · "Too low for the triangle: the NES can't
play below A0." ✓ · "Move it up an octave · Leave it out" ✓ · "Turned down to −6 dB: the NES plays this voice at its
own level." ✓ · "Panned left: the NES plays in the middle." ✓ · "Too big for an NES file: 1,204 bytes over." ✓ ·
"This sample is too long for the NES's sample memory." · "Shorten it to fit" ✓ · "Console: NES" (Project Settings) ✓.

### 7.2 Words this batch removes from these screens (all ✗)

| Today | Where | Becomes |
|---|---|---|
| Normal | (the owner's word in the canvas) | Studio |
| Listen as | the canvas's switch label | none (hover help) |
| Target · Hardware target | export dialog, Project Settings | none · "Console" (read-only) |
| Mode · Warn · Strict | export dialog | More options: "If something can't play on the NES: Export the NES version · Don't export" |
| WAV · NSF · NSFe · NES ROM (as the choices) | export dialog | Audio file (WAV) · NES music file (NSF) · NES cartridge (ROM) · NSFe in More options |
| Size: engine and song 3,844 bytes, samples 5,124 bytes, of 32,768. | export dialog | none (only "Too big … bytes over" when it is) |
| CPU: Engine CPU per frame: average 1081, peak 7712 cycles (budget 1500 / 3000). | export dialog | none (§6.3) |
| Loop: plays the song, then the loop again and again. | export dialog | Loop, in More options |
| Checker: no marks. What you hear is what the console plays. | export dialog | "✓ Ready for the NES: everything plays exactly as you hear it on the NES side." |
| checker · mark · N-01 … S-03 | report panel, status bar | "things that sound different", the fix list; IDs only in the report's details |
| Fit · Fit all to hardware | report panel | Apply · Apply all |
| studio track · on a channel | hover help, menus | Studio only · plays on Pulse 1 |
| 2A03 P1 · 2A03 TRI · 2A03 NOI · 2A03 DPCM · VRC6 P1 · VRC6 SAW | badges, device header, mixer strip | Pulse 1 · Triangle · Noise · Samples · Extra pulse 1 · Saw |
| Channel › | track menu | Plays on › |
| TRACKS · P 2/2 · T 1/1 · N 1/1 · D 0/1 | the TRACKS cell (the channel budget) | PARTS; the budget moves to hover help in words ("Pulse voices: 2 of 2 used …"), red-equivalent problems go to the banner |
| DPCM | badges, menus | Samples |
| Import as studio tracks · Fit to hardware · Fit, chords as arpeggios · Don't ask again | MIDI import dialog | gone (§3) |
| OFF (CPU) | top bar | – |

---

## 8. Measured on the mockups

- **Geometry:** a DOM audit (`kit.js`, `?audit`) lists every app element whose size is off the 4 px grid. Off:
  text-sized boxes (badges, the badge line, auto-height dialog bodies) and clip widths (they follow the zoom), as
  in the app. The switch was 222 px wide (2 × 104 + 4 + 8 + 2): fixed to 224 (2 × 108 inside a 4 px inset).
- **Contrast** (WCAG, the darker stop of each gradient): switch lit text 10.0:1, unlit 6.9:1; banner text 14.8:1,
  its second part 6.6:1; amber on the tag 8.7:1, on the fix list 8.7-8.9:1, on a button 8.6:1; modal secondary
  text 6.6:1; the caps labels `#808080` on `#141414` 4.7:1; the neutral "Fixed" tag 10.2:1; the white Create /
  Export… button 15.1:1. All ≥ 4.5:1.
- **Lime audit:** lime on the screens only in the lit switch segment and the lit view icon (today's). Amber only
  for things that sound different. Neutral elsewhere.
- **New for the owner's eye (taste):** the lime-filled switch segment (Q4), the white default button, one per
  dialog (Q5), the amber banner band.

## 9. Tickets (for the hub to file in Inbox; the owner signs off the list)

Estimates are one agent job unless said; "one-way" and file-format work carry sign-off.

**SN1 · The Studio | NES switch in a second top-bar row**
- *Why:* §0.2-0.3; the core of the batch. Studio must play console parts with no limits (new), NES exactly as
  today.
- *Acceptance:* row 2 (48 px: spectrum to the switch, 12 px gap, 16 px sides) at 1280, 1600 and 2560 px, dark,
  geometry and contrast measured; one click flips, no other box moves (screenshot diff of the top bar's other
  boxes = 0 px); hover help text; no switch in a "Just music" project; Studio plays a chord on a console part
  (a test renders it: three notes heard), NES plays one; **the NES side renders bit-identical to today's editor
  (golden render and corpus unchanged)**; the side is saved with the project (format: with SN5's bump);
  flipping while playing has no dropout (`audio-dropout` gate). Shortcut proposed in the shortcut table.
- *Estimate:* large (2-3 jobs: the row, the Studio render of console parts, the save). VISIBLE taste (Q4).

**SN2 · New project: "What's it for?", parts named by role, one per voice (closes T86)**
- *Why:* §0.3, T86.
- *Acceptance:* screen 1's layout and words; File ▸ New and first start open it; NES makes Melody, Harmony,
  Bass, Drums, Samples on Pulse 1, Pulse 2, Triangle, Noise, Samples; the extra chip adds Lead 2, Pad, Brass;
  Just music makes the five with no voices; Start from a MIDI file and Open an example song work; the console is
  read-only in Project Settings; tests for each choice's parts and voices. Starting sounds from Mika.
- *Estimate:* medium. One-way (removes changing the console of an existing project: a feature removed).

**SN3 · Voices assigned automatically; more parts than voices**
- *Why:* §3.
- *Acceptance:* the role and voice rule as §3 (unit tests on 6 MIDI files: fewer, equal and more parts than
  voices; two drum parts; a file with no bass); screen 6's table only when a part has no voice; Studio only /
  Take; no conflict dialog on import (UX.md S5 retired); every note imported as written (a test: chords kept).
- *Estimate:* medium.

**SN4 · The fix list in plain words: listen, then apply; defaults by role**
- *Why:* §4; replaces the report panel's face and Fit.
- *Acceptance:* rows grouped by kind per part; §4's sentences for each rule (a test per rule's text); Listen
  previews the fixed notes on the NES side without changing the song (the song's hash before and after Listen is
  equal); Apply and Apply all are one undo step each; defaults by role (tests: melody top, bass bottom, harmony
  arpeggio); the banner with Show me; the faint notes and amber tags on the NES side (screen 3).
- *Estimate:* large (2 jobs: the list and preview; the lane drawing).

**SN5 · Every fix keeps the original (file format)**
- *Why:* §0.5.
- *Acceptance:* Apply stores the original once per part; Listen to / Go back to / Forget my original; the neutral
  tag; saved and reloaded exactly; file format v13 with an exact, tested migration (older files open, unchanged;
  golden and migration hashes unchanged). Also carries SN1's saved side.
- *Estimate:* medium. **One-way (file format).**

**SN6 · Reopen shows what was kept (after T88)**
- *Why:* §5; T88 keeps the notes, this says so.
- *Acceptance:* save → reopen → save is byte-identical for a project with a chord on a console part, wide sounds,
  a Studio-only part and a kept original; the status message; marks as before saving.
- *Estimate:* small.

**SN7 · The simple export dialog and its key**
- *Why:* §6.1-6.2.
- *Acceptance:* the icon key right of CPU / MEM; four choices with their lines; the status line in words, no
  cycle or byte counts (a test scans the dialog's text for "cycles" and digits other than the over-size count);
  More options per choice (Warn / Strict, NSFe, loop, WAV's sound/range/stems/loudness) remembered; refusals as
  today (E3, E5). WAV "as you hear it now" follows the switch (Q7).
- *Estimate:* medium.

**SN8 · MIDI export**
- *Why:* §0.4, §6.4. MIDI export is in no batch today (import is: UX.md S4).
- *Acceptance:* Type 1, 960 PPQ, tempo and meter, one named track per part, Drums on channel 10; "the notes you
  wrote" by default with the owner's line; "the notes the NES plays" in More options; round trip through Start
  from a MIDI file gives the same parts, names and notes (test); external check: the file opens in a second MIDI
  reader (a test tool, not shipped).
- *Estimate:* medium.

**SN9 · T95: the CPU profile counts PLAY only; the VRC6 budget matches the spec**
- *Why:* §6.3: the peak counted INIT in frame 0 (`nsf.rs` 452-455, `rom.rs` 615-618); the checker's VRC6 budget
  is the old 2,000 / 4,000.
- *Acceptance:* `cycles_per_frame` holds PLAY's cycles (plus the ROM's NMI overhead) for every frame, INIT reported
  separately in the report's details; a test: the e2e NES song's export peak equals the corpus test's PLAY peak
  and is ≤ 3,000; the VRC6 budget reads 3,000 / 6,000; the S-03 mark still fires over 29,780 (existing test).
- *Estimate:* small. Can go before the rest of the batch.

**SN10 · Plain words everywhere (§7.2)**
- *Why:* rule #1.
- *Acceptance:* every "becomes" in §7.2 and §7.1's ✗→✓ rows applied in the app (badges, device header, mixer
  strip, menus, browser, hover help, status messages); a test lists the app's visible strings and fails on the
  removed words (2A03, VRC6, DPCM as a label, Warn, Strict, Target, Fit, checker, studio track, Normal, Listen as,
  Arps, User Library, Current Project, Hardware as a folder). *Tests that assert today's words are in the way*
  (e.g. `tracks::tests::the_badge_names_the_channel_never_a_lock`, `views::device::tests::the_device_badge_is_the_channel`,
  `checker::panel::tests`): a finding for the hub, not changed by the job.
- *Estimate:* medium.

**SN11 · MEM → MEMORY, CPU's "OFF" → "–"**
- *Why:* §7.1 (borderline words).
- *Acceptance:* the cell 112 px, the narrow-window order (UX.md TB8) re-measured at its widths; `barfit_tests`.
- *Estimate:* small. Taste (VISIBLE).

**SN12 · Share a voice between two parts** *(only if the owner says yes to Q3)*
- *Why:* §3: more parts than voices without leaving any out.
- *Acceptance:* the engine plays the second part where the first rests (the first wins), the checker marks
  overlaps, the export plays the same, bit for bit (editor = export); saved (format).
- *Estimate:* large. One-way (format, engine).

Order: SN9 → SN2 → SN1 → SN3 → SN4 → SN5 → SN6 → SN7 → SN8 → SN10 → SN11 (→ SN12).

## 10. Questions for the owner

1. **Who is rule #1's newcomer?** This spec assumes VISION's audience: someone who knows a modern DAW (so TAP,
   BPM, M / S, dB, −inf, saw pass). If it's someone who has never used a DAW, the top bar's words need their own
   pass.
2. **"Just music" projects never get a console** (§0.3 read literally): moving one to the NES is MIDI, and its
   sounds stay behind. Confirm, or allow choosing a console once, later?
3. **More parts than voices:** add "Share Pulse 2 with Harmony" (two parts on one voice; SN12, large, a format
   and engine change), or keep "Studio only" and "Take" only?
4. **The lit switch** (taste): the canvas's lime-filled segment (drawn), or lime text on a neutral key, like the
   lit view icon?
5. **A white default button** (taste): one per dialog, the Enter action (Create, Export…). New in the app (today
   every dialog button is the flat one).
6. **Later consoles on the new-project screen:** hidden until they exist (spec), or shown as "Later" (canvas)?
7. **Audio export of a NES project:** follows the switch ("sounds the way you hear it now", spec), or always the
   NES side, as today?
