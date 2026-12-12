# UX.md: the build spec

> Note (RT1, Run 20): most of the old scripts under `docs/*/tools` that this file names were removed; git history keeps them (`git log --diff-filter=D -- docs`).

*Adopted 2026-11-25 from the UX audit's [UX-DRAFT.md](docs/ux-audit/UX-DRAFT.md). **Every priority
was accepted by the CEO as proposed** (✓ in the CEO column). [VISION.md](VISION.md) still wins on
any conflict; this page is the build spec under it. Each line keeps its acceptance test (§6).
Background: [findings](docs/ux-audit/FINDINGS.md), [feasibility](docs/ux-audit/FEASIBILITY.md),
[manual references](docs/ux-audit/manual-refs.md).*

Conventions: **Cmd** = Ctrl on Windows, ⌘ on macOS; **Alt** = ⌥ Option on macOS. macOS keys are
written in Apple's modifier order (⌃⌥⇧⌘), exactly as the menu bar and the shortcut sheet show them
(verified with real key events, MAC-CATCHUP.md §4). Keys follow the Live 12 manual where the audit
verified them (R-numbers → [manual-refs.md](docs/ux-audit/manual-refs.md)); keys marked **(ours)**
are not from the reference. Priority: **M** must · **S** should · **L** later.

## CEO decisions (2026-11-25)

1. **Tempo lives in the top bar** (R116), with the time signature next to it when it arrives. It is
   not in Project Settings.
2. **A single click on an automation breakpoint deletes it** (R108). VISION.md was updated.
3. **Reference shortcuts:** Quantize = **Cmd+U** (Q is retired); **Cmd+I = Insert Silence** (it no
   longer imports MIDI); **Follow = Ctrl+Shift+F** (⌥⇧F on macOS, R135).
4. **The top bar slims down:** the NEW / OPEN / SAVE / MIDI IN / EXPORT keys, CHIP, FILTER and SNAP
   leave it, for the menus, Project Settings and the editors.
5. **Channel layouts become templates** that ask before they change the hardware profile.
6. **The new CLAUDE.md is adopted.**

**Correction to the draft:** the frame-rate cap defaults to **60 fps** (PERF-macos.md §6,
ENGINE-macos.md §1), not "Display rate". The options are **60** and **120**; **Off** exists only in
dev mode (`CARTWAVE_DEV=1`).

---

## 1. Menu structure

Native menus (docs/ux-audit/FEASIBILITY.md §1). On Windows, About goes under Help and Settings… under
Edit (Windows convention), Exit under File.

**macOS (as built, MAC-CATCHUP.md):** the system menu bar: App, File, Edit, Create, View, Window, Help.
- **App menu** (renamed 2026-11-27, RENAME.md): About Cartwave (our About: version, commit, licences, font credits), Settings… ⌘,,
  Services ▸, Hide Cartwave ⌘H, Hide Others ⌥⌘H, Show All, Quit Cartwave ⌘Q. (Unbundled, as `cargo run` starts it: the menu bar's
  bold title reads Cartwave, from the Info.plist built into the binary (MC1); the app runs itself again from a
  minimal `Cartwave.app` it makes next to the binary, so the Dock and Cmd-Tab read Cartwave, with Cartwave's icon
  (MC2, MC3). A folder it can't write to runs unbundled, with the file's name there, as before.)
- **File** has no Quit; **Edit** has no Settings; **Help** has no About. macOS adds its own Edit items
  (Writing Tools, AutoFill, Start Dictation…, Emoji & Symbols) and View ▸ Enter Full Screen.
- **Window:** Minimize ⌘M, Zoom, Bring All to Front. No window tabs (View has no Show Tab Bar).
- While a text field is being edited, Edit ▸ Cut / Copy / Paste / Select All (⌘X / ⌘C / ⌘V / ⌘A)
  act on the field; editor commands do nothing; File and app commands still work. While a dialog
  is open, only File and app commands work from the menu bar.
- Closing the window quits (one window), with the same save sheet as ⌘Q.

### File
| Item | Windows | macOS | Does | Pri | CEO |
|---|---|---|---|---|---|
| New | Ctrl+N | ⌘N | New empty project (asks to save if dirty) | M | ✓ |
| New from MIDI File… | — | — | A new song of the file's parts alone, each with its role and voice as an import gives them (SN3; the voice table asks only when a part gets no voice; asks to save if dirty). **RT2:** the status line also says what the file loses: "2 tempo changes ignored (the song keeps the first tempo)", "1 note past bar 9999, the end of a song, dropped"; nothing when nothing is lost (d-2026-12-10-11) | S | ✓ |
| Open… | Ctrl+O | ⌘O | Open a `.cartwave` or `.chipdaw` (asks to save if dirty) | M | ✓ |
| Open Recent ▸ | — | — | Last 10 projects; "Clear Menu" | M | ✓ |
| Save | Ctrl+S | ⌘S | Save | M | ✓ |
| Save As… | Ctrl+Shift+S | ⇧⌘S | Save under a new name | M | ✓ |
| Import ▸ MIDI File… | — | — | Adds the file's parts as new tracks after the last (F-17; §4f S4, B4B-D17). **RT2:** the status line says what the file loses, as New from MIDI File… does, except that the song keeps its own tempo ("… ignored (the song keeps its own tempo)"); a dropped `.mid` the same (d-2026-12-10-11) | M | ✓ · **done** (4b) |
| Import ▸ Audio as DPCM Sample… | — | — | WAV → DPCM slot | M | ✓ |
| Export… | Ctrl+Shift+R | ⇧⌘R | Export dialog (R124): WAV, NSF, NSFe, NES ROM (T62) | M | ✓ |
| Export MIDI Clip… | Ctrl+Shift+E | ⇧⌘E | Selected clip as `.mid` (R125) | L | ✓ |
| Project Settings… | — | — | Profile, filter (§3) | M | ✓ |
| Exit (Windows) | Alt+F4 | (App menu: Quit ⌘Q) | Quit (asks to save if dirty) | M | ✓ |

### Edit
| Item | Windows | macOS | Does | Pri | CEO |
|---|---|---|---|---|---|
| Undo | Ctrl+Z | ⌘Z | Undo (R21) | M | ✓ |
| Redo | Ctrl+Y (also Ctrl+Shift+Z, ours) | ⇧⌘Z | Redo (R22; Ctrl+Shift+Z on Windows is not in the manual, R23) | M | ✓ |
| Cut / Copy / Paste | Ctrl+X / C / V | ⌘X / C / V | Clips, notes, or the time selection (R24) | M | ✓ · **done** (B3) |
| Duplicate | Ctrl+D | ⌘D | Clips/notes/time, placed right after (R25) | M | ✓ · **done** (B3) |
| Delete | Del | ⌫ / Del | Clips/notes/time (R26) | M | ✓ · **done** (B3) |
| Cut / Copy / Paste / Duplicate / Delete Time | Ctrl+Shift+X/C/V/D/Del | ⇧⌘ + same | Time commands (R46) | S | ✓ · **done** (B3) |
| Insert Silence | Ctrl+I | ⌘I | At the time selection (R47; decision 3: no longer MIDI import) | S | ✓ · **done** (B3) |
| Split | Ctrl+E | ⌘E | Clips at the insert marker or selection edges; notes in the piano roll (R38, R73) | M | ✓ · **done** (B3) |
| Consolidate | Ctrl+J | ⌘J | Selected clips on a track → one clip (R39) | M | ✓ · **done** (B3) |
| Select All | Ctrl+A | ⌘A | In the focused editor (R27) | M | ✓ |
| Rename | Ctrl+R | ⌘R | Selected clip / track / marker (R8–R11) | M | ✓ · **done** (B3) |
| Quantize | Ctrl+U | ⌘U | Selected notes (R64; decision 3: Q retired) | S | ✓ |
| Settings… (Windows) | Ctrl+, | (App menu ⌘,) | Settings window (R129) | M | ✓ |

### Create
| Item | Windows | macOS | Does | Pri | CEO |
|---|---|---|---|---|---|
| Insert Track | Ctrl+Shift+T | ⇧⌘T | A studio track of the current track's type below it (R84) | M (model) | ✓ · **done** (4a) |
| Insert Track ▸ Pulse / Triangle / Noise / DPCM / VRC6 Pulse / Saw | — | — | A track of that type below the current one, on the first free channel of its type, else Studio only (T45). Named by its role, never the voice's name: its channel's role, or with no channel the role its type suggests (Pulse: Melody, Triangle: Bass, Noise: Drums …), numbered when the name is taken ("Melody 2"; IN1). **MS10:** it takes that role's color, a Studio only part too (d-2026-12-10-12); the part still has no role of its own (d-2026-12-08-14) | M (model) | ✓ · **done** (4a) |
| Duplicate Track | (Ctrl+D with a track selected) | (⌘D) | Copies below, with copies of its clips; a copy of a track on a channel is a studio track (R87 unverified) | M (model) | ✓ · **done** (4a) |
| Delete Track | (Del with a track selected) | (⌫) | The track and its clips (R86); the last track stays | M (model) | ✓ · **done** (4a) |
| MIDI Clip | Ctrl+Shift+M | ⇧⌘M | In the time selection (R93) | M | ✓ |
| Time Signature Change | — | — | At the insert marker (R117) | L | ✓ |

### View
| Item | Windows | macOS | Does | Pri | CEO |
|---|---|---|---|---|---|
| Browser | Ctrl+Alt+B | ⌥⌘B | Show/hide (R80) | M | ✓ |
| Mixer | Tab | Tab | Toggle the main view between Arrangement and Mixer, with a check (R77; B4B-D20). In a text field Tab moves to the next field | M | 4b · **done** |
| Piano Roll / Inspector | Shift+Tab | ⇧Tab | Toggle the bottom panel between clip editor and instrument (R78) | S | ✓ |
| Follow | Ctrl+Shift+F | ⌥⇧F | Auto-scroll while playing, both editors (R135; decision 3). A hand scroll pauses it until playback starts or stops (AR-65); Live greys its Follow switch, ours greys too (checked wash kept, label and hairline back to the unchecked greys), the status bar says why once, and the switch's hover line says how it comes back; clicking it (or the key) while paused takes Follow back up (BA16) | S | ✓ |
| Zoom In / Out | + / − | + / − | Time zoom of the focused editor (R34) | M | ✓ · **done** (B3) |
| Zoom to Selection | Z | Z | (R30) | M | ✓ · **done** (B3) |
| Zoom Back | X | X | (R31) | M | ✓ · **done** (B3) |
| Zoom to Fit | (double-click the ruler) | same | Whole song (R32) | M | ✓ · **done** (B3) |
| Fit the Whole Song | W | W | The whole song in view; pressed again, back (the manual's Optimize Arrangement Width, P2-R13) | M | polish 2 · **done** |
| Fit the Tracks to the Height | H | H | Every track the same height, as tall as lets them all fit (down to a 24 px compact row with its number, M, S, pan and volume, T11); pressed again, back (the manual's Optimize Arrangement Height, AR-24) | M | BA13, BA16, BA17 · **done** |
| Show Overview | Ctrl+Alt+O | ⌥⌘O | The Overview strip above the ruler, with a checkmark; on by default, saved per user (P2-R6) | S | polish 2 · **done** |
| Draw Mode | B | B | Toggle (R5) | M | ✓ · **done** (B3) |
| Clock: Bars / Time | — | — | Replaces the click-on-clock toggle (F-38); Home rewinds | S | ✓ · **retired** (design pass): the display shows TIME and POSITION together |
| Automation Mode | A | A | (R104) | L | ✓ |

### Help
| Item | Does | Pri | CEO |
|---|---|---|---|
| Keyboard Shortcuts | A generated sheet from the one shortcut table (F-30), per platform | M | ✓ |
| Getting Started | Reopens the empty-project guide (F-14) | S | ✓ · **done** (B3) |
| About Cartwave (Windows) | Version, commit, licences, font credits (ASSETS.md) | M | ✓ |

### Window (macOS only)
Minimize ⌘M, Zoom, bring all to front: the system defaults.

## 2. Settings window

Built as an **in-app modal panel**, not a second OS window (docs/ux-audit/FEASIBILITY.md §3: the fork's
second window has title and focus bugs, and baseview plugins can't open one).

Stored in `settings.json` in the data dir (`%APPDATA%\Cartwave`, `~/Library/Application
Support/Cartwave`; the pre-rename `ChipDAW` folder moves over on the first launch, RENAME.md). Every field has a default, unknown fields are ignored (today's rule,
`file.rs:677`).

| Tab | Setting | Default | Pri | CEO |
|---|---|---|---|---|
| Audio | Output device | System default | M | ✓ |
| | Buffer size | Device default (show the latency in ms) | M | ✓ |
| | Sample rate | 48 kHz (44.1 / 48 / 96) | M | ✓ |
| Display | Frame-rate cap (replaces F6) | **60 fps** (options 60 / 120; Off in dev mode only) | S | ✓ |
| | Interface scale | 100% (follows the OS) | S | ✓ · **done** (B3): 75–200%, live |
| | Clock shows | Time (m:ss.cc) | S | ✓ · **retired** (design pass): both are shown |
| | Dark menus (Windows) | **On** (owner-drawn dropdowns; docs/design/DARK-MENUS.md) | S | polish pass: **on by default** (CEO-approved) |
| Look & Feel | Track headers | **Left** (or Right) | S | polish 2 · **done** |
| | Colour strip | **Outside** (at the window's edge; or By the clips) | S | polish 2 · **done** |
| | Browser | **Left** (or Right) | S | polish 2 · **done** |
| Editing | Default arrangement grid | **Adaptive** (A23; MS2b, the owner's d-2026-12-10-2). A settings file from before that still holds the old default 1/16 moves to Adaptive once; a 1/16 picked afterwards stays | S | ✓ · Adaptive since MS2b |
| | Default piano-roll grid | 1/16 | S | ✓ |
| | Follow playhead | On | S | ✓ |
| | **Track and Clip Colors:** "Automatic colors for tracks without a role. Parts with a role always use their role's color." (d-2026-12-08-17) | On (off: the **Default track colour**, #7F86E0, for tracks without a role) | S | polish pass · **done** (used by Batch 4's Create Track) |
| | Reduced automatic colours | Off (on: the palette's middle row, 14 colours) | S | polish pass · **done** |
| | New clip colour | **Track colour** (or Random: distinct from the clips beside it) | S | polish pass · **done** |
| Files | Autosave interval | 2 min | S | ✓ |
| | Offer recovery after an unsaved quit | On | M | ✓ |
| | Open last project at start | Off | S | ✓ |
| Warnings | "Don't ask again" choices, each with a Reset | all asking | M (with F-47) | ✓ |
| | Reset all warnings | — | M | ✓ |

Also stored (not shown): recent files, window size/position, browser open, export options,
split height, the track headers' width (380–600, the boundary drag) and View ▸ Show Overview.
The manual has no left/right setting for headers or the browser (P2-R43, P2-R44): those three are ours.

## 3. Project Settings

Stored **in the project file** (v5 since the design pass).

| Setting | Default | Notes | Pri | CEO |
|---|---|---|---|---|
| Hardware target | **None (studio only)** for a new project (4a); NES (2A03) / Famicom + VRC6 | The channel budget is shown under it (§4e). Switching never asks (phase A spec §2, T45): tracks on channels the new target lacks keep them, play as studio tracks (not silent, not dimmed; Run 7) and the checker marks them (C-01) | M | ✓ · **done** (4a; T45) |
| Output filter | Profile's default (NES / Famicom / Off for None) | Moves here from the top bar | M | ✓ · **done** |
| Tempo | — | **Not here: it lives in the top bar** (decision 1, R116) | — | ✓ |
| Time signature | — | **Not here: the top bar**, next to tempo (decision 1, R116) | L | ✓ |
| Root and scale | Off | VISION "Scales" | L | ✓ |
| Sample rate, Bit depth | 48 kHz, 24-bit (files before v5: 48 kHz, 16-bit) | The project's format: the display's indicators show it and Export Audio starts from it. The output device's rate stays in Settings > Audio | S | design pass · **done** |

## 4. Redundancy decisions (one home each)

| Function | Its one home | Removed from |
|---|---|---|
| Hardware chip / profile | Project Settings | CHIP pill; layouts are templates that ask before changing it (decision 5) |
| Output filter | Project Settings | FILTER pill, F7 |
| Tempo (and later time signature) | Top bar | — (not in Project Settings) |
| New / Open / Save / Import / Export | Menus + shortcuts | Top-bar keys |
| Arrangement grid | Arrangement (context menu + Ctrl+1–5) | Top-bar SNAP pill |
| Clip name | In place (Ctrl+R) | Inspector text field becomes a label |
| Loop on/off | Capsule loop light (+ Ctrl+L sets and enables) | — |
| Rewind | Home key / Stop when stopped | Clock double-click |
| Debug tools | `CARTWAVE_DEV=1` builds only | F3–F7 in release |

## 4a. Colours (polish pass)

Reference behaviour, Live 12 Reference Manual, chapter 2 "First Steps", §2.3.2 "Theme & Colors"
(paraphrased): track colours can be auto-assigned or not, with a default colour for all tracks;
"Reduced Automatic Colors" lowers the number of colours used for auto-assigning; the Clip Color
setting makes new clips get random colours or their track's colour. The manual gives no defaults
and doesn't describe the colour chooser itself, so the defaults and the grid below are ours.
**Copied: the behaviour. Not copied: the palette or the look.**

| # | Behaviour | Pri | Status |
|---|---|---|---|
| C1 | **Palette**: our own 70 base colours, 5 × 14 (hue, then lightness), `theme/palette.rs`; today's colours kept; none passes for the toggle lime (one logged exception, the legacy pulse colour) | S | done |
| C2 | **Colour grid**: Colour ▸ in the track and clip menus opens the 70 colours in the menu itself; hovering previews on the selection; a click applies to every selected track or clip (one undo step, unsaved mark, saved); the current colour is ringed. **A clip's colour is its own**: it stays when its track's colour changes; the clip menu's "Track Colour" clears it so the clip follows its track again (format v4) | S | done |
| C3 | **Clip text** is `#111111` or `#F2F2F2`, whichever reaches 4.5:1 on the header | M | done |
| C4 | **Settings ▸ Editing ▸ Track and Clip Colors** (§2) | S | done |
| C5 | New clips follow **New clip colour**; `next_track_color` is ready for Create Track (Batch 4) | S | done (clips) / ready (tracks) |

## 4b. The top bar (design pass, Option D)

See [docs/design/VISUAL-SPEC.md](docs/design/VISUAL-SPEC.md) §2.

| # | Control | Does | Pri | Status |
|---|---|---|---|---|
| TB1 | Arrangement / Mixer keys | Switch the main view (Tab toggles, §4f S6); the shown view's key is lit (a toggle on-state). *Until 4b: Mixer disabled with its reason* | S | done (4b) |
| TB2 | Play, Stop, Record, Loop | Play starts (does nothing while playing, ours); Stop stops, again goes to the start; Record disabled ("Recording arrives with MIDI input"); Loop switches the song loop. The keys never light: the display shows the state | M | done |
| TB3 | The display | Read-only: indicators (playing, looping, the project's rate and bit depth, lime while active), TIME, POSITION, START and LENGTH (the time selection or the selected clips' span), BPM. **BPM**: drag (Shift: finer) or wheel; click (or double-click) to type (MS4) | M | done |
| TB4 | TAP (key **T**, ours) | Each tap sets BPM from the average of the last 4 intervals; taps more than 2 s apart start over; one sequence is one undo step | S | done |
| TB5 | The spectrum | The mix; right-click: Bars, LED Segments, Line, Peak Dots (remembered in settings.json) | S | done |
| TB7 | Lock Envelopes key | After Automation Arm and Re-Enable (manual 26.9.2, R112): the same toggle as Edit ▸ Lock Envelopes (a setting: not in undo, never an unsaved change), lit warm white while on. Shown at every width. Test: `views::lockkey::tests`, `barfit_tests` | S | done |
| TB8 | A narrow window | The owner's order (2026-12-02): the right-hand utilities collapse first, then labels shorten; the transport never hides. Groups stay ≥ 12 px apart; the keys, the display and TAP never change. The export key (SN7: 40 px, 12 px after CPU / MEMORY, the last thing in the bar) comes first; the utilities give way: below 1534 px the spectrum loses bars (8 px each, to 120 px: 12 bars, each the loudest of its bands), below 1438 px CPU / MEMORY goes (112 px since SN11), below 1250 px the spectrum goes, and below 1246 px the export key goes (Ctrl/Cmd+Shift+R and File ▸ Export… still open the dialog). The 1208 px minimum (1144 before MT5's METER cell; never over 1280, d-2026-12-10-53) is where they have all gone, so no label shortens at any allowed width. 1680: everything; 1440 (the start size): a 120 px spectrum and CPU / MEMORY; 1430: the full spectrum, no CPU / MEMORY; 1280: an 80 px spectrum. The manual (38.1.1) only lets the CPU meter be switched off. Test: `barfit_tests` (the real layout, 100 % and 150 %; the order) | S | done |
| TB6 | CPU / MEMORY | The audio callback's load ("–" without output); the process's private memory. Full words, 112 px (SN11; Live 12 manual 38.1.1: Live's CPU meter is one plain read-out) | S | done |
| TB9 | Studio \| NES (row 2) | A second top-bar row, 48 px: the spectrum across it, 12 px, the switch 224 × 40 at its right end (16 px sides); STUDIO and the console's short name (NES, NES+), the lit one lime-filled; one click on the other flips what is heard, nothing else moves; hover: "Studio: hear your song with no limits. NES: hear it the way a real NES plays it."; no switch in a project with no console. Studio plays every part on the studio voices (console parts too); NES plays as before (the golden render and corpus unchanged). Saved with the project (format 13's side). The closest reference is the Control Bar's View Selector (Live 12 manual 3.1, 3.6). Since then TB5's spectrum is in row 2 and TB8 applies to CPU / MEMORY only. **MS12:** on the NES side, while something sounds different, the NES banner takes the spectrum's box in row 2 (N9). Test: `tests/studio_side.rs`, `views::side_switch::tests`, basics CB-19…CB-22 (SN1; studio-nes.md §2) | M | done |

**Text-size exception (design pass, CEO-approved mockup):** the display's labels (TIME,
POSITION, START, LENGTH, BPM) are Inter 600 **10 px**, below the 11 px minimum for informative text
(F-39). They are uppercase, tracked .1em, and `#808080` on `#151515` is 4.6:1, above 4.5:1.

## 4c. The status bar (polish 2)

A 24 px bar along the window's bottom (VISUAL-SPEC.md §10). The reference's Status Bar shows
messages (Live 12 manual, ch. 3 Live Concepts, §3.2 The Status Bar, P2-R38) and its Info View
shows the name and function of the control under the mouse (ch. 2 First Steps, §2.2.2 Info View,
P2-R39). We copy the behaviour, not the look.

| # | Behaviour | Pri | Status |
|---|---|---|---|
| SB1 | Left, `role=status`: the latest non-urgent message with a small icon, 8 s, then the idle text ("Saved · name" / "Unsaved changes · name"). A click shows a long message whole. Every former toast moved here (docs/polish2/notices.md) | S | done |
| SB2 | Persistent problems (no audio device, a device that won't open, dropouts until 10 s pass without one) put a warning icon on the bar until resolved; a click lists them. (In the reference, overloads show in the Control Bar, not the Status Bar: P2-R42, contradicted; our CEO's spec wins.) A hardware profile over its budget joins this list with Batch 4 | S | done |
| SB3 | Right: one line of hover help for the control under the mouse: header controls, transport, display, TAP, ruler, Overview, spectrum, CPU/MEM (their tooltips converted). Inspector, browser and dialog tooltips stay tooltips | S | done |
| SB4 | Dialogs stay for decisions only: save prompts, the MIDI-drop conflict, profile changes, anything destructive, and the restore offer after a crash (a dialog at launch: Restore the default, Don't Restore beside it; owner, Run 16 §3.2). On Linux without zenity the system can't ask the save prompt (rfd asks only through zenity), so it is Cartwave's own dialog in the same style: Don't Save · Cancel · **Save** (the default); Enter Save, Esc Cancel, D or Alt+D Don't Save (⌘⌫ or ⌘D on macOS); the action that asked runs once answered (LX10, `save_question.rs`) | M | done |

## 4d. Navigation: ruler and Overview (polish 2)

| # | Action | Result | Pri | Status |
|---|---|---|---|---|
| N1 | Drag the beat-time ruler **vertically** | Zooms smoothly (down: in), anchored under the mouse so the grabbed bar stays put (P2-R7, ch. 6 Arrangement View, §6.1 Layout item 2, §6.2 Navigation and Zooming) | M | done |
| N2 | Drag the ruler **horizontally** | Scrolls (the grabbed bar follows the mouse) (P2-R7) | M | done |
| N3 | Click the ruler; **the scrub band** | Above the band, a click places the playhead, as before (a press that moves under 3 px is a click; P2-R11). **The scrub band** (PH1, Run 20): the bottom 12 px of both rulers (MS10; the piano roll's ruler keeps its top 8 px for the zoom drag) (the arrangement's and the piano roll's) and the playhead marker. A press there puts the playhead under the pointer at once (stopped: the insert marker moves too; playing: playback jumps there and keeps playing); a drag moves it, snapped to the grid (Alt bypasses); in the piano roll it stays inside the clip. A double-click in the band is two clicks, not Zoom to Fit. Over the band the cursor is a small speaker (CU1, d-2026-12-10-12: our own 16 px drawing, scaled in whole pixels, after the speaker pointer in Live 12 manual's "Clip Scrub Areas" figure; MS10's pointing hand was a stand-in), with its own hover help; the zoom cursor stays above the band. Live: a click in the scrub area plays from there (Live 12 manual 6.3). **Ours:** a held drag moves the playhead (Live loops a quantized piece instead), and the jump snaps to the editing grid (we have no launch quantization). The loop brace keeps its gestures. Test: `ruler_scrub_tests`, `scrub_cursor_tests` | M | done (PH1, MS10, CU1) |
| N4 | Double-click the ruler | Zooms to the time selection, or the whole song (P2-R8, R32) | M | done (B3) |
| N5 | W | Fits the whole song; again, back (P2-R13). The status line says what it did ("The whole song in view: bars 1 to N", "Back to your view from before W"); a hand scroll or zoom that pauses Follow names which one it was ("you scrolled", "you zoomed"; BA19) | M | done |
| N6 | + / − | Zoom in / out (P2-R15) | M | done (B3) |
| N7 | The Overview (32 px above the ruler) | The whole arrangement, one row per track (several per row past 14), the visible part outlined (P2-R1, P2-R2); drag sideways scrolls, up/down zooms where grabbed (P2-R3); a click outside the outline jumps there (ours: P2-R5 unverified); double-click as the ruler (P2-R4) | S | done |
| N8 | View ▸ Show Overview, Ctrl+Alt+O (⌥⌘O) | Shows / hides it (P2-R6); on by default, saved per user; hidden, its 32 px go back to the lanes | S | done |
| N9 | The NES banner and the Overview | On the NES side, while something sounds different, the banner (Studio \| NES spec §2) sits in row 2's spectrum box, left of the Studio \| NES switch and level with it (40 px), and the spectrum is hidden while it shows; on Studio, or with nothing different, the spectrum is back. Row 2 never changes height, so a flip between Studio and NES, or the last fix applied, moves no lane, with the Overview shown or hidden; the Overview is never covered. Show me opens the fix list right under row 2. The mixer has the same row 2, so the banner shows there too (MS12, the owner's d-2026-12-10-17; it retires MS6 F15's overlay on the Overview row). Test: `nes_banner_row2_tests`, basics AR-116 | S | done (MS12) |
| N10 | The wheel and a trackpad | A trackpad's swipe moves every scrolling view as far as the fingers move, 1:1 on screen at any UI scale: the lanes (time, tracks, and both at once for a diagonal swipe over tracks that overflow), the track headers with the lanes, the ruler, the Overview and Main's row in time, the piano roll's rows and time, the mixer's strips, the browser's list and sidebar, the preset picker, and the lists in dialogs and panels (the report, the fix list). A wheel notch keeps each view's step: 60 px in the arrangement, 3 rows or 60 px in the piano roll, half a strip (80 px) sideways and 48 px up or down in the mixer, 48 px in the browser and the picker, 20 px in a dialog's list. Controls that step (knobs, dials, pan, volume, BPM, zoom, Alt+wheel height) count a swipe in notches, as before. Swipes arrive as pixels on macOS (measured) and Wayland (not measured yet); on X11 the toolkit gets wheel lines only; on Windows a precision touchpad sends fractions of a notch (the toolkit has no pixels there), which move in proportion with nothing lost, not 1:1. (BA24, under d-2026-12-07-4 and d-2026-12-10-19; the vizia fork passes the pixels on.) Test: `swipe_tests`, basics AR-120 (trackpad lines skip where no trackpad can be driven) | S | done (BA24) |

## 4e. Tracks, profiles, channels and Main (Batch 4a; its locks retired by T45 and T58)

VISION.md "The core model". Code: `tracks.rs` (model), `track_ui.rs` (commands, warnings),
`engine::studio` / `engine::mixdown` (voices), `views/main_track.rs`. Decisions: RUNLOG B4A-D6…D16.

| # | Behaviour | Pri | Status |
|---|---|---|---|
| M1 | **A track is an instrument** of one voice type (Pulse, Triangle, Noise, DPCM, VRC6 Pulse, Saw; *2026-11-26: becomes Chip Synth with a Voice selector plus the DPCM Sampler in the Presets + Browser + device panel batch, VISION.md "Instruments"*). **Studio** (default): unlimited tracks, unlimited polyphony (a pool of voices grown from the UI thread; the quietest voice is stolen if a pool is ever full), fader and pan work. **Locked**: bound to one real channel, the full chip emulator, monophonic (the last note wins), fader at 0 dB and pan centred | M | done |
| M2 | **Voices ▸** (studio tracks): Unlimited, 1 … 16: a cap on the track's voices | S | done |
| M3 | **The badge** (T45): the track's channel ("2A03 P1", "VRC6 SAW") or, as a studio track, its type ("PULSE"); no lock. When the checker marks the track (its header, notes, devices or strip) or its channel is one the target lacks, the amber warning mark sits right after the track name, at every row height (AR-90, the owner's call 2026-12-06c-2); the badge itself stays plain, no amber ring (one sign per track). A click opens the channel menu | M | done (T45) |
| M4 | *Retired by T45 (phase A spec §2):* putting a track on a channel resets nothing and asks nothing (no "Reset and lock"); the fader and pan stay, and the checker marks them (K-08) | M | retired (T45) |
| M5 | *Retired by T45:* no locked header. The fader and pan work on every track; on a console track the fader is heard in the editor and the export plays at 0 dB (spec §9 answer 2); hover help says so | M | retired (T45) |
| M6 | **The channel budget** (`Pulse 2/2 · Triangle 1/1 · …`), red when over: in Project Settings. The TRACKS cell counts **every** track of each type, studio tracks included, over the console's channels (`P 10/2 · T 1/1 · …` with ten pulse tracks on a 2A03; BA20, the owner's call: never `P 2/2` with ten pulse tracks below it), red when more are on channels than it has; hover help in full (`Pulse 10/2 (8 studio) · …`). One expansion chip per project | M | done |
| M7 | *Retired by T45:* no ask-first dialogs for a chord, a range, a DPCM row or a target switch: the checker marks the note or track and the status bar's problem list is its report (rule, message, then the Info lines). Layout and preset questions about another chip setup stay (M8, W2) | M | retired (T45) |
| M8 | **Authentic presets** are the channel layouts: loading one puts the project under its target and puts the tracks it fills on their channels (B4A-D14; T58b wording). *Presets batch: 42 authentic presets in the browser's Hardware folder (by profile and channel), the layouts there as Bands (§4g W2)* | L | done |
| M9 | **The Main track**: pinned at the bottom of the track list (Live 12 manual, ch. 18 Mixing, §18.4: "the bottom end of the Arrangement View"; never scrolling is ours), a black strip, "Main", OUT and the output device, PEAK (held; a click resets), the master fader (−inf … +6 dB) applied after the whole mix, saved in the project and the export JSON. It follows the header layouts. Its lane: the grid and the playhead (Batch 5: master automation) | M | done |
| M10 | **Migration**: older projects open with every track on its channel; rendered audio is bit-identical (golden render and v2…v6 hashes) | M | done |

### 4e-2. The checker's marks and report panel (phase A: T45, T58, T58b)

Phase A spec §3; VISION.md "The hardware target and the checker". Code: `checker/` (rules,
`adapter.rs`, `panel.rs`), `views/report.rs`, `track_ui.rs` (`report_jump`, `report_fit`).
Visual spec: VISUAL-SPEC.md §4c.

| # | Behaviour | Pri | Status |
|---|---|---|---|
| CK-01 | **Marks where the problem is**: an amber underline on a marked note, an amber mark on its clip, the device header, the mixer strip and the track badge; nothing is dimmed or hidden | M | done (T58) |
| CK-02 | **The report panel** (the status bar's checker item): one row per finding: rule (amber for a Mark, grey for Info), where ("Pulse 1" · bar 1 beat 1 · note E4), the message; **Go to** where there is somewhere to go (a note opens selected in the piano roll; a device or strip selects its track); Close and Esc close. Tests: `checker::panel::tests`; clicks: `tests/report_panel.rs` | M | done (T58); click tests of the row buttons ignored, see T58b |
| CK-03 | **Fit** on a row whose rule has one (N-01 the last note wins, N-02 octaves, N-08 remove), and **Fit all to hardware**: one undo step each. Test: `tests/report_panel.rs` `fit_all_fits_every_mark_with_a_fit` | M | done (T58, T58b) |
| CK-04 | **Automation follows K-08 and K-06** (T58b): a channel track has no Volume or Track On lane (the console channel has no gain or switch to automate; a kept envelope is never heard and never marked); its Pan, Unison, Detune and Drift lanes come after the channel's own controls. An envelope that takes the pan off centre, Unison above 1 or Drift above 0 plays the track as a studio track, where the envelope is heard, and the checker marks it (Mark (S)); overridden, the track's own value decides again. Tests: `automation::tests::studio_automation_moves_a_channel_track_off_the_console`, `checker::adapter::tests::pan_and_unison_automation_reach_the_checker` | M | done (T58b) |
| CK-05 | **Settings > Warnings** lists only questions that still ask (another chip setup, a studio preset on a channel track, no free channel, MIDI import); answers to the retired chord, range and DPCM questions stay in the settings file, unlisted. Test: `warn::tests::settings_rows_are_questions_that_still_ask` | S | done (T58b) |
| CK-06 | **No lock in the interface**: no lock glyph before authentic presets (browser, preset picker, device preset field, the Hardware folder), the badge's menu is "Channel", texts say "on a channel" | M | done (T58b) |
| CK-07 | **Too busy for the cartridge** (S-03): measured off the audio and UI threads whenever the song changes (the ROM export's own 6502 run). Over the peak budget, the fix list has one row for "The song", with no choices: "Very busy at its busiest moment: it may slow down on a real NES." (EX2, the owner's words, d-2026-12-10-8). It counts in the banner and on the export dialog's cartridge card, and Details lists it as S-03 with the cycle count. **It never stops an export**, not even with Don't export (Strict). **EX3:** the NES music file card (NSF, NSFe) counts it only when the file itself is over the budget, by the NSF export's own peak ("The file's engine needs N cycles…"), so a song can count one thing more on the cartridge card than on the music file card. **EX4:** the export's own S-03 mark, a frame that needs more than a whole frame's 29,780 cycles, is counted and listed in the same words, once, and never makes Don't export refuse either; "Not exported: N things…" counts only the marks that block (d-2026-12-10-8). Test: `tests/rom_cpu_fix_list.rs`, `ex3_nsf_too_busy_tests`, `ex4_frame_overflow_tests` | M | done (RB1, EX2, EX3, EX4) |

## 4f. Stereo, unison, MIDI import and the mixer (Batch 4b)

VISION.md roadmap step 3. Code: `engine::studio` / `engine::mixdown` (pan, unison, the bus
limiter), `midi_tracks.rs` / `midi_drop.rs` (import), `views/mixer.rs`. Decisions: RUNLOG
B4B-D4…D27; the rundown: BATCH4B.md.

| # | Behaviour | Pri | Status |
|---|---|---|---|
| S1 | **Pan is heard** on studio tracks: equal power (−3 dB per side at centre, so a centred track is unchanged), −50 … +50. The console stays centred: a track on a channel plays there only while its pan is centred; off centre it is a studio track and the pan is heard (K-08, T58b). A project with nothing panned renders bit-identical to 4a (golden and v2…v7 hashes) | M | done |
| S2 | **Exports follow the mix**: mono until a studio track is panned, then a stereo mix and stereo stems (the stems sum to the mix); the game export's JSON says `"channels"` | M | done |
| S3 | **Unison / Detune / Drift** (studio tracks; the inspector's VOICES row): 1–4 voices per note, spread ±Detune cents (0–50), Drift (0–10 cents) a slow per-voice wander. Saved (format 8). Gain staging: one note at the console's level, unison trimmed 1/√n, a −1 dBFS safety limiter on the studio bus (bit-transparent below it) | M | done |
| S4 | **MIDI import as tracks**: File ▸ Import ▸ MIDI File… adds the parts as new tracks after the last; a `.mid` dragged over the window shows its parts as ghost clips that follow the cursor (onto a track at the cursor's bar, or new tracks under the last), with the conflicts it would cause named in the status bar while dragging; Esc or leaving the window changes nothing | M | done |
| S5 | *Retired by SN3 (Studio \| NES spec §3):* no import dialog on conflict. Every note comes in as written; each part gets a role and a voice by the rule (`voices.rs`); the only question is the voice table (screen 6), asked only when a part gets no voice: Studio only / Take <voice> from <part>. The Fit choices move to the fix list (SN4) | M | retired (SN3) |
| S6 | **The mixer view** (Tab, View ▸ Mixer; the two view keys show which is up): a 152 px strip per track (the Main strip 176 px, pinned right), scrolling sideways; in a pane shorter than the strips (a 720 px window, or with the bottom pane) the wheel moves the whole mixer up and down, with a thin bar at the right showing where (Shift+wheel still scrolls sideways; MX-14); per strip the colour bar, the two-digit number and name, the pan knob (machined), M / S, the plastic fader cap on its scale, stereo LED meters (warm palette) with PEAK (held; a click resets), VOICES in use / the cap, the dB readout (double-click to type). The channel-budget bar across the top. **One model with the headers**: a change in either shows in both and is one undo step | M | done |
| S7 | *Retired by T45:* no locked strips; every strip's fader and pan work | M | retired (T45) |
| S8 | **Header meters** in the pan grey with a white **clip mark** that lights past 0 dBFS and holds until clicked (VISUAL-SPEC §13) | M | done |

## 4g. Presets, the browser and the device panel (Presets + Browser batch)

VISION.md "Instruments", "Presets and the browser". Code: `views/device.rs` (Chip Synth, DPCM
Sampler), `views/browser.rs`, `views/picker.rs`, `preset_ui.rs`, `bank.rs`; the bank
`presets/bank.json` (`presets/tools/design_bank.py`). Decisions: RUNLOG PB-D1…; the rundown:
PRESETS.md. Tests: `cargo test` (`views::device`, `bank`, `tests/presets.rs` PB-B1…B5) and the
scenarios `docs/presets/tools/at_pb.ps1` (PB-01…PB-13).

| # | Behaviour | Pri | Status |
|---|---|---|---|
| D1 | **The Detail View** (Live 12 manual §42.1, R78): the bottom pane shows the **Clip view** (the piano roll) or the **Device view** (the CLIP section and the selected track's instrument). **Shift+Tab** switches; a click on a track header shows its Device view; opening a clip its Clip view (PB-12) | M | done |
| D2 | **Chip Synth** (Pulse, Triangle, Noise, VRC6 Pulse, VRC6 Saw): header (colour tab, name, STUDIO or the track's channel ("2A03 P1"; no lock, T58b), the centred preset field between ◀ ▶), OSCILLATOR (the Voice selector, the voice's real waveform in `#E8DCC0`, Duty / Mode / Rate, Unison, Detune, then Drift and the channel's other hardware controls), ENVELOPES (VOLUME / ARPEGGIO / PITCH / DUTY tabs over one editor; Vib Depth, Vib Rate, Arp Speed, then Vib Delay), OUTPUT (the chip's Volume, large; the hardware Envelope; a level meter). Controls a voice doesn't have are hidden (`views::device` tests) | M | done |
| D3 | **The Voice selector** (studio tracks): switches the voice, one undo step (PB-01, PB-B2); a track on a channel shows its channel (no lock, T58b) | M | done |
| D4 | *Changed by T45/T58:* **A track on a channel**: the channel's voice, the envelopes "4-BIT · PER FRAME"; Unison, Detune and Drift are there (the checker marks them, K-06) and nothing is dimmed for not being hardware (VISION.md); only an inert control ("set by instrument") is drawn at 40 % (PB-02) | M | done |
| D5 | **DPCM Sampler**: SAMPLE (the note picks, the built-in and user slots, Import), PLAYBACK (Rate, Loop), OUTPUT; no envelopes (the DMC ignores them) | M | done |
| D6 | **Arp Speed**: frames per arpeggio step (1–8), saved (format 9), allowed on tracks on a channel | M | done |
| P1 | **The preset picker**: the field opens the browser's folders (a channel track's authentic presets first), **Show in Browser**, **Save Preset As…** (PB-13) | M | done |
| P2 | **◀ ▶** step through the preset's folder and load at once, even while playing; a run of steps is one undo step; a track on a channel skips presets it can't play (PB-10, PB-B4) | M | done |
| P3 | **A studio-only preset on a track on a channel** (Unison / Detune / Drift, or another voice) asks: Make studio track · Cancel (PB-11) | M | done |
| P4 | **A preset remembers its voice**: on a studio track it switches the track's voice (PB-B3) | M | done |
| W1 | **The browser** (Live 12 manual ch. 4): COLLECTIONS / LIBRARY (Sounds by role, Drums, Instruments by voice, Hardware by target, Clips, Samples) / PLACES (User Library, Current Project); folders open and close (PB-03); search across everything with tags (PB-04); select to preview (PB-05); double-click or drag to load (PB-06, PB-07); drag onto empty space for a new track (PB-08); collections from an item's context menu. **PB2:** a renamed or merged preset still answers to its old name in a collection, a project saved before the rename (its tracks' preset field, ◀ ▶, Places ▸ Current Project): Sample Kick and Sample Snare (formerly DPCM Kick and DPCM Snare, merged with the classic pair), Sample Low Tom (formerly DPCM Low Tom), and Sample Kit (formerly DPCM Drum Map, then Sample Drum Map); the bands are NES Band and NES + Extra Chip Band (d-2026-12-10-4, -14, -16) | M | done |
| W2 | **Loading from Hardware** puts the track on a channel and sets the profile; another chip setup asks, no free channel asks (PB-09) | M | done |
| W3 | **Nothing pretends**: Audio Effects, MIDI Effects and Imported Projects aren't shown; no device-chain slots | M | done |

## 5. Behaviour tables

### 5.1 Arrangement
| # | Action | Result | Pri | CEO |
|---|---|---|---|---|
| A1 | Click empty space | Insert marker there; clears clip selection (today). **MS9:** with the Detail View open, it stays open, now on the clicked track, and follows the insert marker (Up/Down); with it closed, it stays closed, so nothing moves between the clicks of a double-click. **MS10:** the clicked track's header lights like a selected one and the light follows Up/Down; Esc or a new project puts it out. Esc or a new project closes it as before. The header selection is still cleared, so Delete and Ctrl+D don't act on a whole track (Live 12 manual 6.9: a click in the background puts the insert marker on that track; 3.12: the Device View shows the selected track's devices) | M | ✓ |
| A2 | Drag empty space | Time selection across tracks (today) | M | ✓ |
| A3 | Shift-click | Extends the time selection, across tracks (R44) | S | ✓ · **done** (B3) |
| A4 | Click / Shift-click / Ctrl-click a clip | Select / add range / toggle (R28: Live 12 manual §42.5 Editing, §42.9 Zooming, Display and Selections). **Batch 4a:** Ctrl-click (⌘-click on macOS) adds or removes one clip; Shift-click selects the range from the last selected clip to this one (every clip on the tracks between that overlaps the time between); a Ctrl-drag (⌥-drag) still copies, made once the drag moves. **MS7:** Shift+click keeps the clips already selected and adds the range to the clicked clip, which the next Shift+click ranges from | M | ✓ · **done** (4a) |
| A5 | Drag clip, edges | Move (also to another track) / resize. **MS8:** the dragged edges snap to the grid and to other clips' edges on any track, within 6 px (Live 12 manual 6.7); while snapping is off (Snap to Grid off, or Alt, Cmd on macOS, held while it is on), to nothing | M | ✓ |
| A6 | Ctrl-drag (⌥-drag on macOS; ⌘-drag there bypasses the snap) clip | Copy (today; unverified for the arrangement, R48) | S | ✓ |
| A7 | Double-click clip | Open in the piano roll (today; R150). **DK2 (Linux, X11 and Wayland):** two presses make a double-click by the times the system stamped on them, not by when the app read them, so a slow frame neither splits a real double-click nor joins two slow clicks into one (in every view: clips, notes, presets). Windows and macOS time a press when the app receives it, as before (DK1) (d-2026-12-10-19) | M | ✓ |
| A8 | Double-click empty lane | New 1-bar clip (today; ours). It is named after its part ("Melody"), with no number; a part with no name gives the voice's short name (MS6 F11; Live 12 manual 10.8: the editor titles a clip with no name by its track's name). While the grid is adaptive (A23), it starts on the bar under the pointer (MS2) | S | ✓ |
| A9 | Cmd+C / X / V | Copy / cut / paste clips at the insert marker | M | ✓ · **done** (B3) |
| A10 | Cmd+D | Duplicate clips or time | M | ✓ · **done** (B3) |
| A11 | Del | Delete clips, or the time selection's contents | M | ✓ · **done** (B3) |
| A12 | Cmd+E / Cmd+J | Split / consolidate | M | ✓ · **done** (B3) |
| A13 | Cmd+R | Rename clip (in place) | M | ✓ · **done** (B3) |
| A14 | Z / X / + / − / double-click ruler | Zoom to selection / back / in / out / fit | M | ✓ · **done** (B3) |
| A15 | ← → | Move insert marker / nudge selected clips by the grid (R50, R51) | S | ✓ · **done** (B3) |
| A16 | Home, Shift+Space | Rewind / continue (R137, R138) | S | ✓ · **done** (B3) |
| A17 | Cmd+1 / 2 / 3 / 4 / 5 | Narrow / widen / triplet / snap / adaptive (R56–R59) | S | ✓ · **done** (B3) |
| A18 | Right-click clip | Cut, Copy, Paste, Duplicate, Delete, Split, Consolidate, Rename, Colour ▸, Loop Clip, Make Instrument Unique, Use Track Instrument, Save Instrument as Preset | M | ✓ · **done** (B3) |
| A19 | Right-click empty / selection | Paste, Insert MIDI Clip, Loop Selection, Insert Silence, Delete Time, Grid ▸ | M | ✓ · **done** (B3) |
| A20 | Right-click ruler / scrub area | Set Loop to Selection, Zoom to Fit, Insert Time Signature Change (L) (R17) | S | ✓ · **done** (B3): Set Loop to Selection, Zoom to Fit; the time-signature item comes with F-45 |
| A21 | Drop a `.mid` | Adds tracks at the drop point (F-17; live preview later, F-47) | M | ✓ |
| A22 | Empty project | Guide overlay until the first clip exists (F-14): centered across the lane area, 24 px under the last lane, or on the area's bottom edge when there's no room, so it covers as little as it can (MS6 F14) | M | ✓ · **done** (B3) |
| A23 | The adaptive grid | Settings ▸ Editing ▸ Arrangement grid offers **Adaptive** first; Ctrl+5 and Grid ▸ reach the same mode. Adaptive: the step follows the zoom (1/4 at the opening 92 px a bar, 1/2 at 60, a bar at 18); edges round to that step. A fixed size picked there stays fixed at every zoom (MS2; Live 12 manual 6.10) | M | done (MS2) |
| A24 | Drag at the lanes' edge | A clip drag (move or an edge) or a time-selection drag held within 24 px of the lanes' left or right edge, or past it, scrolls the view (1.5 to 8 px a step, about 4 bars a second at the opening zoom; never before bar 1); the clip or edge stays under the pointer (MS2 F10) | S | done (MS2) |
| A25 | Press a clip's title strip / body | The title strip (the 16 px name strip) moves the clip, as before, with the hand cursor (copy, off-grid and the change of track too); edges resize over the full height. The body: a click selects the clip; a drag selects time, as on an empty lane (so Ctrl+L loops it); with Shift or Ctrl/Cmd it changes the clip selection and drags nothing. The status line says which: "drag to select time · drag its name strip to move" (MS7; Live 12 manual 6.9) | M | done (MS7) |
| A26 | Select a clip or track while the bottom panel opens | At least four track rows stay in view above the open Detail View, so Melody, Bass and Drums show together (the owner's d-2026-12-10-13). At the opening window the panel gives up its 12 px bottom padding and four 72 px rows fit (MS10). In a shorter window the rows fit to it, in 4 px steps down to the 24 px compact row (T11): 24 px at 1366×768, 32 px at 1280×800 (MS11); in the smallest windows the panel also gives up to 8 px of its top padding, so four 24 px rows fit there too (MS13). The device box never shrinks. With the panel closed every row has its own height back. Rows change only after the panel has stayed open (or closed) for the double-click interval with no mouse button held, so nothing moves between the clicks of a double-click or during a drag; when the pointer is where the panel will open, the panel too waits that long and opens with the fit (at every window size), so a second click never lands on it. The row at the top stays at the top and the panel's track is scrolled into view. The fit isn't a change to the song: the file and Undo keep each row's own height, and a row resized by hand (its edge, Alt+wheel, H) keeps its height. Live fits the tracks to the Arrangement's height on H (Live 12 manual 6.1 Optimize Height); doing it as the panel opens and closes is ours. Live's Clip View is resized by its top border (8), which we don't have yet. Test: `inspector_fit_tests`, `short_fit_tests`, `panel_fit_tests`, `ms13_app_tests`, basics AR-111, AR-115, AR-117, AR-118 | M | done (MS10, MS11, MS13) |

### 5.2 Track headers
| # | Action | Result | Pri | CEO |
|---|---|---|---|---|
| T1 | Click | Select the track (Shift/Ctrl add) | S | ✓ · **done** (B3) |
| T2 | Cmd+R / double-click name | Rename (Tab → next track, R9) | M | ✓ · **done** (B3) |
| T3 | Right-click | Rename, Colour ▸, Insert Track ▸, Duplicate Track, Delete Track, Channel ▸, Voices ▸ (*T58b:* "Lock ▸" became "Channel ▸") | M | ✓ · **done** (4a) |
| T4 | Drag header | Reorder (R88: drag a track by its title bar, Live 12 §6.1 item 11, §18.2); a 2 px line shows where it lands; clips move with their track; one undo step | M (model) | ✓ · **done** (4a) |
| T5 | M / S | Mute / solo (today); Cmd-click solo adds (R143) | S | ✓ · **done** (B3) |
| T6 | Del with a track selected | Delete track (R86) | M (model) | ✓ · **done** (4a) |
| T7 | Click the badge | The channel menu (phase A spec §2, T45): the target's channels of the track's type (P1, P2, …), then Studio; a taken channel is disabled and names its track. A new track takes the first free channel of its type | L | ✓ · **done** (4a; T45) |
| T8 | Volume meter-fader | **Polish 2:** a vertical fader in **dB** (−inf … +6 dB, position `(dB + 48) / 54`): a gain after the chip on every track (RUNLOG P2-D4). Drag (press sets the value) or wheel (1 dB); **double-click the dB value to type it** (`-3`, `-3 dB`, `−3`, `+2.5`, `-inf`; Enter commits, Esc cancels, a click away commits; clamped; one undo step; unsaved mark; P2-R31). The post-fader meter fills from the bottom on the same scale, hot at 0 dB, never past the thumb. dB scale marks (0 6 12 24) on rows ≥ 96 px | S | polish 2 · **done** |
| T9 | Pan | **Polish 2:** editable and saved (−50 … +50, shown 50L … C … 50R): drag, wheel, or double-click the value to type `C`, `0`, `25L`, `30R`, `-25`, `+25`. **Heard since Batch 4b** on studio tracks (§4f S1) | L | polish 2 · **done** (heard: 4b) |
| T10 | Strip | Lights on each note-on and fades over ~250 ms; toned down ~20% (polish 2) | S | design pass · **done** |
| T11 | Row height | 24 … 300 px in 4 px steps, 72 for a new track (and the height a file leaves out): **drag a track's bottom edge** (P2-R19; Alt / ⌥ while dragging: every track, P2-R20) or **Alt+wheel** (⌥+wheel; on a trackpad the steps accumulate, MC-D14, on every platform since BA24, AR-28) over a track (P2-R21). Saved per track in the project (format v6), undoable. Taller rows keep the number, name and column A in a 72 px band; only the fader stretches. **Compact rows (BA17, the owner's call on BA16's name strip: rows keep their number, pan and volume):** Live, Pro Tools and Bitwig drop volume and pan from their smallest tracks; Live and Pro Tools show them elsewhere as small number boxes, and Live keeps the track number on a folded track. Ours keeps them: under 72 px a row is compact, one 24 px line at its top (so nothing on it moves as the row grows): the strip, the number the size of the row (Inter 800 italic as on a full row, its capitals filling the row less 4 px above and below, as far as its column allows and never over the full row's 40 px; #808080 so it reads at 24 px, the same ink as on a full row (AR-93: the full row's was near-black #222222, so next to compact rows its number read as dimmed, a state it doesn't have); centred in its column, which never widens, so names don't move: the owner's call), the name, then in the control block M and S (16 px keys) and the pan and volume as **value boxes** (pan 28 px, volume 40 px in the fader's column; the value inside, the dB without its unit; a fill shows it, the pan from the centre, the volume by its fader position). From 48 px a second line holds the badge and preset (the badge 16 px higher than on a full row). From 72 px the full layout: the boxes become the pan slider and the fader, so a control never shows twice. The boxes are the same controls: drag (pan left or right, 1 step a px; volume up or down, 0.5 dB a px; a press alone changes nothing), the wheel (1 step, 1 dB), double-click types the value (as on the full row), right-click on an overridden value opens its menu; one undo step per drag; the status bar says the new value; hover help in plain words. The too-loud light shows on full rows only (the strip still lights on each note). **A compact row has its level meter too (BA20, the owner, Run 16 §3.5, d-2026-12-06c-2):** a 4 px well 4 px after the volume box, from 4 px under the row's top to 4 px above its bottom, filling from the bottom as the full row's does (post-fader, never past the fader's position) in the **track's colour**, inside the value boxes' **dark well** (`#050505`, 1 px `#323232` ring), so it never reads as a scroll bar; at rest it shows the empty well; its hover line starts "Level" and says what it is. **AR-90 (the owner's call, 2026-12-06c-2):** the checker's amber warning mark sits right after the track name, 4 px after it and centred on its capitals, on compact and full rows alike (it was inside the badge on rows with a badge line); a long name stops 16 px short of the column's end to leave it room. Its hover line says what the checker found, as the badge's does. Why: the owner wants the number, pan and volume on every row; H has to fit every track (AR-24); the number box is the one pattern that shows a value you can read and change on one 24 px line | S | polish 2 · **done** |
| T12 | Header width | Drag the boundary between headers and lanes: 380 … 600 px, extra width to the name only; saved per user. (The manual doesn't describe one: P2-R29, ours) | S | polish 2 · **done** |
| T13 | Layout | Settings ▸ Look & Feel: headers Left / Right, strip Outside / By the clips (the order table, VISUAL-SPEC.md §4a); the TRACKS and OVERVIEW cells move with the headers | S | polish 2 · **done** |

### 5.3 Piano roll
| # | Action | Result | Pri | CEO |
|---|---|---|---|---|
| P1 | Double-click empty | Create a note of the grid length (R2; length unverified, R3) | M | ✓ · **done** (B3) |
| P2 | Double-click note | Delete it (R1) | M | ✓ · **done** (B3) |
| P3 | Click / drag empty (draw mode off) | Deselect / marquee (R76) | M | ✓ · **done** (B3) |
| P4 | B | Toggle draw mode; in draw mode a click draws (today's behaviour) (R5, R6) | M | ✓ · **done** (B3) |
| P5 | ↑ ↓ / Shift | Semitone / octave (today; R60, R61) | M | ✓ |
| P6 | ← → | Nudge by grid (today; R52) | M | ✓ |
| P7 | Shift+← → | Shorten / lengthen (R63) | S | ✓ · **done** (B3) |
| P8 | Cmd+U | Quantize (R64); Q retired | S | ✓ |
| P9 | Cmd+E / Cmd+J | Chop / join notes (R73) | S | ✓ · **done** (B3) |
| P10 | Right-click note / empty | Cut, Copy, Paste, Duplicate, Delete, Quantize, Select All | M | ✓ · **done** (B3) |
| P11 | Z / X / + / − | Zoom (R75) | M | ✓ · **done** (B3) |
| P12 | F / G | Fold / Fold to Scale (R68, R69) | L | ✓ |
| P13 | Cmd+D on notes | The copy lands after the selection's time range, rounded up to a musical length (1/16, 1/8, a beat, half a bar, a bar, then whole bars), so sixteenth hats repeat on the bar line (MS6 F18; the rounding is ours: Live 12 manual 10.5 says only that Duplicate works on the selection) | M | done (MS6) |
| P14 | The ruler | Its numbers and its bar and beat lines follow the song's bars: a clip at 1.1.3 reads 2, 3, 4 … as in the arrangement (MS2 F12; Live 12 manual 10.1). Its bottom band scrubs (N3), and the roll draws the arrangement's playhead: its marker and a hairline down through the volume lane, and the insert marker while playing (PH1) | M | done (MS2, PH1) |
| P15 | Drum rows | On a noise part each row is named after the kit piece its pitch plays (a part that isn't a kit gets Standard Kit's names), cut from the front to fit the 64 px keys ("Open Hat"); hover gives the full name and the period; a stronger line between two drums; an empty drum clip opens on the lowest rows, the kick in view (MS3 F4) | M | done (MS3) |
| P16 | Opening a clip | A clip other than the one shown last opens fitted: its length across the grid's width from its start (MS3 F9) | M | done (MS3) |

### 5.4 Browser
*Decided 2026-11-26:* the flat browser is **replaced, not kept alongside**, by Live's structure
(Collections / Library / Places, folders first). **Built in the Presets + Browser batch (§4g W1–W3).**
The rows below keep their numbers; where the new browser changed one, it says so.

| # | Action | Result | Pri | CEO |
|---|---|---|---|---|
| B1 | Typing in search | Never triggers shortcuts (F-03); Esc clears | M | ✓ · **done** (B3) |
| B2 | Click preset | Select + hear (today); while playing: hear through the preview voice or say why not | S | ✓ · **done** (B3): no preview voice yet, so a click while playing says why |
| B3 | Double-click / drag preset | Load (today) | M | ✓ |
| B4 | Click layout | Select only; double-click or drag loads (F-36). A layout is a template: if it needs another hardware profile, it asks first (decision 5). *Presets batch: the layouts are Hardware ▸ a profile ▸ Bands* | S | ✓ · **done** (B3) |
| B5 | Right-click user preset | Rename, Delete, Show in Explorer/Finder | S | ✓ · **done** (B3) |
| B6 | Authentic preset row | Shows its target in the hover help; loading it puts the track on a channel (VISION; the 🔒 removed in T58b) | L | ✓ · **done** (Presets batch, W2) |
| B7 | Preview on select | Selecting a preset (click or ↑/↓) auditions it while stopped; the header's Preview key (headphones) turns it off and on (on by default, remembered); while playing it says why it's silent | S | design pass · **done** |
| B8 | Search: Ctrl+F (⌘F), type, Down, Enter | Down selects the first result of what was typed, even when the app is busy and gets the last letters and Down together; Enter loads the selected result, and with nothing in the list selected the status line says "Nothing in the list is selected: press Down to select a result, then Enter to load it." instead of loading what an earlier search selected (SR1; Live 12 manual 4.2). Among equal name matches, what loads on the selected part as it is comes first: a sound for its voice (a Studio only part takes any), a sample on a Samples part ("kick" with Drums selected: Thump Kick before Kick-Drop Triangle Bass); the list re-ranks when the selected part changes (SR1, ours: the manual says nothing of ranking). Clips, samples, bands and your presets match by name and kind ("MIDI clip", "sample", "band" and its description, "your preset"), not by their help line's words (MS8). Test: `search_keys_tests`, `search_words_tests`, basics BR-21 | S | done (MS8, SR1) |

### 5.5 Inspector
| # | Action | Result | Pri | CEO |
|---|---|---|---|---|
| I1 | Select a track (no clip) | Shows the track's instrument (*Presets batch: the Device view, §4g D1*) | S | ✓ · **done** (B3) |
| I2 | Controls the channel lacks | Hidden (triangle Duty/Volume macros) (F-05) | S | ✓ · **done** (B3) |
| I3 | Instrument header | Make Unique, Use Track Instrument, Save as Preset as visible buttons (*Presets batch: Make Unique and Use Track Instrument in the CLIP section; Save Preset As… in the preset picker, §4g P1*) | S | ✓ · **done** (B3) |
| I4 | Hover any control | Tooltip; disabled ones say why (F-34) | S | ✓ · **done** (B3) |

### 5.6 Automation lanes (later)
| # | Action | Result | Pri | CEO |
|---|---|---|---|---|
| L1 | A | Show/hide automation (R104) | L | ✓ |
| L2 | Click on envelope | Add a breakpoint (R106) | L | ✓ |
| L3 | Drag breakpoint / Alt-drag segment | Move / curve (R107, R109) | L | ✓ |
| L4 | Click a breakpoint | **Deletes it** (R108; decision 2) | L | ✓ |
| L5 | Touch an automated control | Override; Re-Enable Automation lights (R111) | L | ✓ |
| L6 | Track on a channel | Values quantised to register steps, applied on the frame tick (VISION) | L | ✓ |
| L7 | Cmd+4 (Snap to Grid) | On: the lanes show the rows' grid lines, times snap and Draw Mode draws steps. Off: no lines in the lanes, no snapping, Draw Mode draws freehand. Alt (Cmd on macOS) held inverts it (R7, R49, R58). A view setting | L | built, not marked |
| L8 | Drag a handle of a lane's time selection | Top / bottom: stretch vertically (Shift: fine). Left / right: stretch horizontally, snapped (Alt, Cmd on macOS, bypasses). Corners: skew. Alt (Option) mirrors the opposite handle. Points passed go, at the drop; one undo step. A handle goes before a breakpoint under it. On a handle, the outline shows what earlier drags did (manual 26.7.2; tests in `lane_warp.rs`, `tests/lane_handles.rs`) | L | built, not marked |
| L9 | Right-click a lane ▸ Insert Shape | Sine, triangle, sawtooth, inverse sawtooth, square; two sets of ramps through the top or bottom of the range; ADSR. Both ends of the ramps and the ADSR join the values on either side (the waveforms are as they are). Into the time selection (the lane's, else the clips'), else one grid step at the insert marker, over the parameter's range; a discrete parameter takes only the square. It is added to the place's own menu (A19's items stay, Simplify Envelope too). One undo step (R19; `lane_shapes.rs`) | L | built, not marked |
| L10 | Main's lane | Automation Mode opens it below Main's row, with the lane header (R104). Its chooser has Mixer › Main gain and **Mixer › Song Tempo** (R113), then Show Automated Parameters Only (last in every lane's chooser). Song Tempo's header has the shown range, Min and Max (BPM; a view setting). Acceptance: `tests/main_lane_view.rs`, `ui::tempo` | L | built, not marked |

### 5.7 Export
| # | Action | Result | Pri | CEO |
|---|---|---|---|---|
| E1 | Cmd+Shift+R | Modal dialog with backdrop (F-26) | S | ✓ · **done** (B3) |
| E2 | Esc / Enter | Close / Export | S | ✓ · **done** (B3) |
| E3 | Disabled option | Says why on hover | S | ✓ · **done** (B3) |
| E4 | Reopen | Last options remembered | S | ✓ · **done** (B3) |
| E5 | Four cards: Audio file (WAV) · NES music file (NSF) · NES cartridge (ROM) · MIDI file | One dialog for every export, under the export key (Studio \| NES spec §6, SN7). Each card has its line; the NES cards are hidden in a "Just music" project. One status line in words, never a count of cycles or bytes (only "Too big for an NES file: N bytes over."); the counts are in the checker's report (More options › File details…). More options per card, remembered: NSFe, "If something can't play on the NES: Export the NES version · Don't export" (Warn / Strict), the loop; WAV's sound (as you hear it now · Studio · NES), range (**Whole song**, the default, runs from the start to the last clip's end, whatever the loop, plus the 2 s tail; MS1), format, loop files (only when ticked, Loop range only: one WAV by default; MS1), stems, loudness; MIDI's notes. A file the project doesn't fit (over 32 KB, Don't export with marks) is refused: Export… is disabled and the status line says why, first (E3) (tests `export_dialog::tests`, `export_face_tests`, `hw_export::tests`) | M | built (T62; SN7) |
| E6 | The NES files' loop | With the loop on, the NES music file (NSF) and the cartridge (ROM) play the whole song once, then loop from the song's end back to the loop start: they wrap at the later of the loop brace's end and the last clip's end (32 bars with the loop on bars 3-4: the jump comes at the end of bar 32, not after bar 4). A brace that reaches past the last clip still ends the pass. The editor and the WAV export are unchanged (EX2, the owner's d-2026-12-10-7; Studio \| NES spec) | M | done (EX2) |

## 6. Acceptance tests for every "must"

Written for the scenario harness (`docs/*/tools/*.ps1` synthetic input + a Python checker on the
saved file or screenshot), or as `crates/ui/tests` unit tests where marked [unit].

| ID | Test |
|---|---|
| AT-01 (F-01) | Edit a clip, press Ctrl+N: a "Save changes?" prompt appears; Cancel leaves the clip; Don't Save gives an empty project. Repeat for Ctrl+O, Import MIDI, a dropped `.cartwave` or `.chipdaw`, and closing the window. With no edits, Ctrl+N shows no prompt |
| AT-02 (F-02) | In a release build without `CARTWAVE_DEV`, press F3–F7: the saved project is byte-identical and no overlay appears (screenshot diff) |
| AT-03 (F-03) | Focus the browser search, type "a b": transport stays stopped (playhead tick unchanged in the saved file) and the field reads "a b". Rename a clip, press Ctrl+Z in the field: the saved clip name is the new one |
| AT-04 (F-04) | *Rewritten (Run 7, the owner's decision of 2026-12-04; phase A spec C-01):* set the target to NES (2A03) with clips on VRC6 tracks: nothing asks, nothing is dimmed; the VRC6 tracks play as studio tracks (the same render as the same tracks with no channel), carry the C-01 mark on their badge and take edits like any other track (`tests/routing.rs`, `paste_lands_on_a_track_whose_channel_the_target_lacks`). An old file with such a track opens with it muted, so it sounds as before (`an_old_track_the_profile_silenced_opens_muted`) |
| AT-06 (F-06) | Menus exist: invoking File > Save via the menu API writes the file; every menu item's accelerator matches the shortcut table [unit] |
| AT-07 (F-07) | Select 2 clips, Ctrl+C, click bar 9, Ctrl+V: the file has 2 more clips starting at bar 9 with identical notes |
| AT-08 (F-08) | Select a clip, Ctrl+R, type "Verse", Enter: the clip is named "Verse"; the same on a track header names the track |
| AT-09 (F-09, F-23) | In the piano roll: double-click empty at C4 bar 1 → one note; double-click it → zero notes; B, click → one note |
| AT-10 (F-10) | Right-click on a track header, a note, empty piano-roll space, the ruler: a menu opens each time (screenshot) with the items in §5 |
| AT-11 (F-11) | Clip bars 1–4, insert marker at bar 3, Ctrl+E → two clips 1–2 and 3–4 with the notes split; select both, Ctrl+J → one clip with all notes |
| AT-12 (F-12) | Time-select bars 5–6, Z: the view spans bars 5–6 ± margin (zoom value in a debug read-out or screenshot); X restores; double-click the ruler fits the song |
| AT-13 (F-13) | Ctrl+Shift+T adds a track; drag it above track 1; Delete removes it; colour from the context menu is saved |
| AT-14 (F-14) | New project shows the guide overlay (screenshot); after double-click in a lane it is gone |
| AT-15 (F-15) | Ctrl+, opens Settings; change the buffer size; restart: the value persists in `settings.json` |
| AT-16 (F-16, F-20, F-21) | Project Settings changes the profile and filter; the top bar has no CHIP/FILTER pills; the values are saved in the project |
| AT-17 (F-17) | With an existing song, File > Import > MIDI adds tracks; the old clips are unchanged in the saved file |
| AT-18 (F-18) | Save two projects; File > Open Recent lists both, newest first; Help > About opens; Help > Keyboard Shortcuts lists every table entry |
| AT-19 (F-19) | The top bar has no NEW/OPEN/SAVE/MIDI IN/EXPORT keys (screenshot); Ctrl+S still saves |
| AT-22 (F-22) | Time-select bars 2–3 across two tracks with clips, press Del: notes in that range are gone, clips split at the edges |
| AT-23 (A15, A17) | Select a clip, → → : it moves 2 × 1/16; Ctrl+2, → : one 1/8 more (saved file) |
| AT-24 (A10, R46, R47) | Time-select bar 2 over three tracks, Ctrl+I: a bar of silence on every track; Ctrl+Shift+Del: every note back in place (saved files) |
| AT-25 (T1, T5, I1) | Click a track header: the inspector shows that channel (UIA text); S on track 1 then 2 = only 2 soloed; Ctrl-click S on 3 adds it (saved file); a disabled button's tooltip (screenshot) |
| AT-26 (T3, A18) | Track header menu > Colour > Sky, clip menu > Colour > Coral: both saved |
| AT-27 (P7, P9, P11) | In the piano roll, Ctrl+A, Shift+→: notes one grid step longer; Ctrl+E chops on the grid; Ctrl+J joins (saved files); Z zooms (screenshot) |
| AT-28 (E1–E4) | Ctrl+Shift+R opens the dialog over a backdrop; Esc closes it; a choice is remembered in `settings.json`; the disabled Selection says why (tooltip); Enter exports |
| AT-29 (B1, B4) | Type in the search, Esc: the field is empty; a click on a layout loads nothing; a double-click asks about the profile, then loads it (saved files) |
| AT-30 (§1 menus) | The Edit, View and Help menus show the Batch 3 items (screenshots); the shortcut sheet lists them |
| AT-31 (B5, I3) | Save as Preset (a visible button) writes a user preset; its browser menu offers Rename, Delete, Show in Explorer |
| [unit] (A9–A12, F-22, P7, P9, R46, R47, format v4) | `state::edit_tests`, `notes::tests::batch3_note_ops`, the undo property test (split, consolidate, time commands, paste, rename, colour), `tests/migration.rs` (v3 → v4 hashes), `tests/robustness.rs` (v4 names and colours) |

| P2-01 (T8) | Double-click track 1's dB value, type `-3`, Enter: saved at −3 dB, the title marks it unsaved; one Ctrl+Z restores 0 dB; Esc cancels; `-inf` is silence; `+2.5` and a click elsewhere commits |
| P2-02 (T9) | Type pan values `25L`, `30R` (one Ctrl+Z back to 25L), `-12` (12L): saved |
| P2-03 (T8, T9) | Drag the fader down: lower volume, one Ctrl+Z undoes the drag; drag the pan thumb right: pans right |
| P2-04 (T11) | Drag track 1's bottom edge down 72 px: 144; Alt+wheel up over track 2: 84; Ctrl+Z: 72 (saved files) |
| P2-05 (T12) | Drag the boundary: 520 (and it stops at 600 and 380); settings.json keeps it after a restart |
| P2-06 (T13) | Settings ▸ Look & Feel: Right, By the clips, Browser Right: each saved and applied at once |
| P2-07 (N1–N4) | Ruler: a click places the playhead; a vertical drag zooms in; a horizontal drag scrolls; a double-click fits; its hover help |
| P2-08 (N5) | W fits the song; W again goes back |
| P2-09 (N7, N8) | Overview: a click outside the outline jumps; drags scroll and zoom; a double-click fits; Ctrl+Alt+O hides and shows it (settings.json) |
| P2-10 (SB1–SB3) | Hover help for the fader, M, pan, view keys, transport, display, TAP, spectrum, CPU/MEM, ruler, Overview; a click on the problem icon lists the problems |
| P2-11 (T13, §5.4) | In all four layouts: M, S, the dB value, the pan value, the fader, a row's bottom edge, the name (rename), the width boundary, the ruler and the Overview hit what they should (saved file, settings.json) |
| [unit] (polish 2) | `state::fader_tests` (dB scale round trip, meter rule, value parsing, scale marks, row heights), `header_layout::tests` (the order table, width), `overview::tests` (row plan, the shared nav drag), `palette` (strips lit/unlit apart ≥ 0.15 ΔE, the overview recipe), `chip::mixer` (gained mix = plain mix at unity, a lone channel ×2), `tests/migration.rs` (v5 → v6 hashes, heights/pan/volume saved) |

| B4A-01 (MC-D9) | A clip selected, Export open: Backspace, Delete; Settings open: Return, Backspace, Delete: the clips are unchanged and the piano roll never opens |
| B4A-02 (C2, MC-D15) | Hover a colour, Esc: the old colour, nothing unsaved; hover A, pick B, Ctrl+Z: the original colour |
| B4A-03 (A4, R28) | Ctrl-click toggles a clip (no copies); Shift-click selects the range; Ctrl-drag still copies |
| B4A-04 (AT-13) | Ctrl+Shift+T adds a studio track below track 1; drag it above track 1 (clips move with tracks); Delete removes it; a colour from the header menu is saved |
| B4A-05 (M3, T45) | The channel menu (a taken channel disabled); choosing a channel resets nothing (fader and pan kept, K-08 marked). Test: `tracks::tests::a_channel_resets_nothing_and_studio_keeps_the_mix` |
| B4A-06 (M7, T45) | Switching Famicom + VRC6 → NES with a VRC6 track on its channel asks nothing; the checker marks it (C-01). Test: `checker::adapter::tests::the_target_and_channels_reach_the_checker` |
| B4A-07 (M7, T45) | A chord on a track with a channel asks nothing; the checker marks the note (N-01) with Fit: the last note wins. Test: `checker::adapter::tests::a_chord_on_a_channel_marks_its_note` |
| B4A-08 (M9) | Three wheel notches on the Main fader: −3 dB, saved; PEAK's hover help |
| B4A-09 (T3, M2) | Insert Track ▸ Noise from the header menu; Voices ▸ 4; Ctrl+D on a selected track duplicates it with its clip |
| [unit] (Batch 4a) | `engine::mixdown::tests` (bit-identity without studio tracks, 8-voice chords, quietest-voice stealing, the Voices cap, pool growth, Main gain), `core::studio_rack_plays_and_grows_without_allocating`, `chip::voice::tests` (one implementation; a lone voice = the console within 0.1 dB), `tracks::tests` (names, insert/delete/move/duplicate, lock/unlock, budget, mute/solo), `params::tests`, `palette::black_is_reserved_for_main`, `warn::tests`, `edit::colour_preview_tests`, `selection_tests`, `tests/glyphs.rs`, `tests/migration.rs` (v6 → v7 hashes, the profile rules, the −3 dB report) |
| B4B-M1 (AT-17, S4) | File ▸ Import ▸ MIDI File… on an existing song adds its parts as new tracks; the old clips are unchanged in the saved file |
| B4B-M2 (S4) | A real OS drag of a `.mid` over empty space, no profile: the ghost clips follow the cursor; the drop adds studio tracks with no dialog |
| B4B-M3 (S5) | *Retired by SN3:* a drop that would conflict asks nothing; the parts arrive as written (the voice table asks only when a part has no voice: `tests/voices.rs`, BASICS FI-18) |
| B4B-M4 (S4) | A drag that ends with Esc changes nothing and asks nothing |
| B4B-X1 (S6) | Tab shows the mixer; its fader, pan, M / S and a typed value change the same track as the headers, one undo step each; Tab returns |
| B4B-X2 (S7, T45) | Every strip's fader moves; on a console track the checker marks it (K-08). Test: `tracks::tests::a_channel_resets_nothing_and_studio_keeps_the_mix` |
| B4B-U1 (S3) | Unison 4 and Detune 15 set in the inspector on a studio track are saved; a track on a channel shows no VOICES row |
| B4B-C1 (S8) | A track driven past 0 dBFS lights its clip mark white; it holds; a click resets it |
| [unit] (Batch 4b) | `engine::mixdown::tests::b4b_*` (pan law, the mono path bit-identical, a panned track, unison, drift, gain staging, idle voices), `tests/batch4b.rs` (the stereo golden hash, stereo exports and stems, unison determinism), `tests/migration.rs` (v7 corpus hashes, a v7 panned track heard), `midi_tracks::tests`, `header_layout::number_column_follows_the_largest_number`, `topbar::overhang_*`, `mixer::tests` |

Batch 4b results: B4B-M1…C1 in `docs/batch4b/tools/at_b4b.ps1` (checker `check_b4b.py`); see
[BATCH4B.md](BATCH4B.md).

Batch 4a results: B4A-01…B4A-09 in `docs/batch4a/tools/at_b4a.ps1` (checker `check_b4a.py`); see
[BATCH4A.md](BATCH4A.md).

Polish 2 results: P2-01…P2-11 pass in `docs/polish2/tools/at_p2.ps1` (checker `check_p2.py`); the
earlier suites run through `docs/polish2/tools/run_old_suites.ps1` (see POLISH2.md §5).

| PL-01 (C2) | Colour ▸ on a track, a click on a grid cell: the track takes it, one Ctrl+Z restores it, the file saves it |
| PL-02 (C2) | Two clips selected, Colour ▸ cell: both take it; the track's colour then changes and the clips keep theirs |
| PL-03 (C5) | New clip colour Random: a clip inserted with Ctrl+Shift+M gets a palette colour of its own |
| PL-04 (polish §2.4) | At 1536×816 with the inspector open, the wheel over the headers scrolls the lanes |
| PL-05 (polish §2.4) | The window can't be made smaller than 1208×720 (logical); the top bar's groups don't touch there |
| DP-01 (TB4) | Four taps 500 ms apart → 120 BPM; one Ctrl+Z restores the tempo; the TAP key taps too |
| DP-02 (TB5) | The spectrum style chosen from its menu is in settings.json and back after a restart |
| DP-03 (B7) | A click and ↓ each audition a preset; with the Preview key off a click is silent; while playing it says why |
| DP-04 (TB1, TB2, T8, T9) | The Mixer and Record keys, the pan slider and the triangle's fader show their reasons on hover. *Since 4b: the Mixer key's help says what it shows, the pan's how to edit it (B4B-D31)* |
| DP-05 (§3) | Project Settings' Bit depth is saved (format v5) and shown in the display |
| [unit] (design pass) | `tap::tests` (120 BPM, last four intervals, restart), `state::fader_tests` (the meter never passes the thumb; fader rules), `topbar::tests`, `tests/migration.rs` (v4 → v5 hashes) |

Design pass results: DP-01…DP-05 pass in `docs/design/tools/at_dp.ps1` (checker
`check_dp.py`); AT-01…AT-19 and AT-07…AT-31 still pass with the harness coordinates moved to the
new layout. See [DESIGNPASS.md](DESIGNPASS.md).

Batch 3 results: AT-07…AT-12, AT-14, AT-22 and AT-23…AT-31 pass in
`docs/batch3/tools/at_b3.ps1` (checker `check_b3.py`); AT-01…AT-19 still pass in
`docs/shell/tools/at_shell.ps1`. See [BATCH3.md](BATCH3.md).

## 7. Build order

Batches 1 and 2 were built on `app-shell/batch-1-2` (SHELL.md).

| Batch | Content | Findings | Size |
|---|---|---|---|
| **1. Safety + shell foundation** | Save prompts and dirty flag, debug keys gated, text-field focus rule, one shortcut table, VRC6-off dimming | F-01, F-02, F-03, F-04, F-30 | ~1 week |
| **2. App shell** | Native menus (File/Edit/Create/View/Help, macOS App menu), Open Recent, About, shortcut sheet, Settings window, Project Settings; top bar slimmed (file keys, CHIP, FILTER, SNAP out) | F-06, F-15, F-16, F-18, F-19, F-20, F-21, F-31 | ~2 weeks |
| **3. Ableton-parity quick fixes** | Piano roll double-click/draw mode, zoom keys, rename, context menus, copy/paste, split/consolidate, time-selection editing, keyboard navigation, shortcut conflicts, empty-project guide, export dialog fixes, tooltips | F-07–F-12, F-14, F-22–F-29, F-32–F-39 | ~2–3 weeks |
| **4a. The model change** | Tracks as instruments, voice pools, profiles and locks, the Main track (BATCH4A.md) | F-13, F-40, F-42, F-43, F-48 | **done** |
| **Authenticity A/B** | Reference oracles outside the repo, register-write diffs, Mika's ear review (VISION.md "Sound systems") | | next |
| **4b.** | Visual fixups (§8, VISUAL-SPEC.md §13, the `fixups` and `main-track` boards), the mixer view, stereo pan audible, MIDI import as tracks with the drop preview, unison and detune | F-17 (full), F-47 | **built** (BATCH4B.md) |
| **Presets + Browser + device panel** | Chip Synth (Voice selector), DPCM Sampler, the in-instrument preset picker, the new browser, Mika's 100+ bank | | **built** (PRESETS.md) |
| **5. Automation** | Lanes, clip envelopes, tempo automation (the registry is ready: docs/batch4a/parameters.md) | F-44 | ~3–4 weeks |
| **Then** | The device chain (MIDI effects, then audio effects) → tracker import → recording and MIDI input → time signatures and scales (F-45, F-46) → the export polish → the Metal backend → the arcade board (ymfm) → the SNES (VISION.md roadmap, decided 2026-11-26) | | |

Every batch ends with its acceptance tests in the scenario harness (VISION.md, "How we work").

## 8. Open issues

Known bugs, listed 2026-11-26 (the meeting); Batch 4b's statuses below (RUNLOG B4B-D*).
Each fix gets an automated test.

| # | Issue | Platform | Target | Status |
|---|---|---|---|---|
| K1 | The menu bar (File, Edit, Create…) **flickers while the window is resized**. Suspected cause: the dark-menu owner-drawn bar (docs/design/DARK-MENUS.md). Test with dark menus off | Windows | **0 flashing frames** in a scripted resize capture | **closed: not reproducible** (Presets + Browser batch, PRESETS_PROMPT.md §1.4): not reproduced in 4b (stopped), in 4c while playing (17 captures of a real sizing-loop drag at up to 120 fps, the song playing, four edges, a fast drag, the 64-track project, dark menus on and off: 0 flash frames, 0 misdrawn bars; the positive control finds 12; B4C-D7, `docs/batch4c/flicker/`), nor by the CEO. **It reopens only with a video** (a slow-motion phone video, with the display scale and how the window was resized) |
| K2 | The browser search field's **focus ring is clipped** | macOS | Draw the ring inside the field, or pad the container | **closed** on Windows (B4B-D19: the ring and glow drawn inset; the field doesn't move). Re-check on the next Mac run |
| K3 | **Track numbers ≥ 10** crowd the name | both | The number column's width follows the largest track number (VISUAL-SPEC.md §13) | **closed** (B4B-D3; `header_layout::number_column_follows_the_largest_number`, the fixups match) |
| K4 | **Return and Backspace reach the song behind dialogs** (MAC-CATCHUP.md §8, MC-D9) | shared | Keys never reach the song while a dialog is open | **closed** by Batch 4a (RUNLOG B4A-D2; scenario B4A-01, which fails on the baseline). Tested on Windows; re-run B4A-01's steps on the next Mac run |
| K5 | **Colour-preview leaks**: Esc after hovering a colour kept it; hover A, pick B, undo gave A (MC-D15) | shared | Previews never reach undo | **closed** by Batch 4a (B4A-D3; `edit::colour_preview_tests`, scenario B4A-02). Tested on Windows; re-check on the next Mac run |
| K6 | The project loader **panics on a fuzzed file in debug builds**: `load_clips`' error message adds 1 to a huge lane index (`file.rs:790`); `robustness::project_loader_never_panics_or_hangs` fails under `cargo test`, passes under `--release` (RUNLOG DOC-D17) | shared | The fuzz test passes in debug and release | **closed** (B4B-D2; the fuzz test passes in both) |
