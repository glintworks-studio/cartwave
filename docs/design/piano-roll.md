# The piano roll: how it moves (BA2)

Nadia Okoro, Design Lead, 2026-12-06. Our workflow for a screen (owner, 2026-12-06): first what Live does
(the Live 12 manual, paraphrased; section titles in quotes), then ours and why where it differs.
Acceptance: every PR- line of Rosa's checklist (`docs/qa/BASICS.md` in the factory). Order: how often a
person hits it.

The newcomer of rule #1 has never used a DAW. Two consequences run through this page:
**everything you can see is something you can use** (no rows that can't sound, no grid past the clip's end
that you can scroll into and get lost in), and **the edges stop you** (scrolling stops where the content
stops, at once, both ways).

## 1. The pitch range and its edges (PR-10, PR-11, PR-17)
- **Live** ("The MIDI Note Editor Layout"): the note ruler spans C-2 to C8, or only the pitches a loaded
  tuning system uses, or only a Drum Rack's pads. "Folding and Scales": Fold hides rows with no notes.
- **Ours:** the rows are **the notes the track's channel can play** (Pulse: A1 to C8; Triangle and the
  VRC6/Saw voices their own range; Noise 16 rows; DPCM 8). Scrolling stops with the highest playable note
  on the top edge and the lowest on the bottom edge. A note that sits outside that range (an imported
  MIDI file) widens the range to include it, so nothing is ever hidden; such rows keep the dark "not
  playable" shade and their hover says "not playable on this channel".
- **Why:** before, the range was A0 to C8 for every channel and the rows a channel can't play were shaded.
  Scrolled to the bottom of a Pulse clip, a person saw a block of dark rows that looked like empty space
  and could not be used. Live's own precedent is the tuning-system case: the ruler shows the pitches the
  instrument has. Ours is the hardware's.
- **Rows always fill the grid.** A row is never shorter than the smallest 4 px step at which the range fills
  the grid, so a tall pane never shows empty space under the lowest row (Noise and DPCM rows included).
- **Opening a clip** centres its notes exactly (or middle C when empty), measured from the real pane, not a
  22-row guess.

## 2. Pitch zoom (PR-21) and fit (PR-28)
- **Live** ("Zooming and Navigating in the MIDI Note Editor"): Alt (Win) / Option (Mac) + wheel zooms the key
  tracks; a horizontal drag in the note ruler does too; a double-click there zooms to the notes. Keys
  ("Clip View MIDI Note Editor", shortcuts): W fits the content to the width, H to the height.
- **Ours:** Alt / Option + wheel: rows 8 to 32 px in **4 px steps** (default 12), around the row under the
  pointer; a trackpad's fractions add up to whole steps. **W** fits all the notes (or the whole clip) across
  the width; **H** fits their pitch range down the height (the tallest 4 px step that shows them with a
  spare row above and below), centred. Noise and DPCM rows don't zoom (16 and 8 named rows).
- **Different:** no drag or double-click on the keys column: ours is both Live's note ruler and its piano
  ruler, and a press there plays the note (a person auditioning quickly would zoom by accident).

## 3. Time: the ruler, the wheel, the limits (PR-12, PR-13, PR-18, PR-19, PR-22–PR-25)
- **Live** ("Zooming and Navigating in the MIDI Note Editor"): drag up or down in the time ruler to zoom,
  sideways to scroll; double-click it to zoom to the selection (or the notes); Ctrl / Cmd + wheel zooms.
- **Ours:** the piano roll's ruler now does exactly what our arrangement ruler does (UX.md N1–N4), with the
  same code constants: a click (under 3 px of movement) places the playhead; a drag up or down zooms
  around the grabbed beat (down: in), sideways scrolls, the grabbed beat stays under the pointer; Shift +
  drag scrubs; a double-click zooms to the selected notes, or the whole clip (X goes back). The zoom cursor
  and the ruler's hover help show over it.
- **Limits:** time zoom goes out until the whole clip fits, in to 4096 px a bar. Scrolling stops at the
  clip's start on the left, and on the right when the clip's end reaches three quarters of the width (a
  little dark room past the end, so the end is always seen and the clip can't be scrolled out of sight).
  Every change (wheel, ruler, keys, Follow) goes through one rule, so the stored scroll never overshoots
  and the first notch back always moves.
- **No bar for a sliver (decided 2026-12-06):** while the whole clip fits the view there is nothing to scroll
  (no end room, no bar); the 1/4 end room applies only once the clip is wider than the view. A hide
  threshold would leave scrolling with no bar to show it. Windows hides a scroll bar exactly when the page
  covers the range ([Win32 "About Scroll Bars"](https://learn.microsoft.com/en-us/windows/win32/controls/about-scroll-bars)),
  macOS when the content fits ([NSScrollView autohidesScrollers](https://developer.apple.com/documentation/appkit/nsscrollview/autohidesscrollers)),
  neither with a threshold; Live makes bar display a setting ("Display & Input"). Both bars now follow
  that one rule: shown only while something is out of view.
- **Different:** a double-click with nothing selected shows the whole clip (Live: first to last note). The
  newcomer's clip is the thing they opened; W gives Live's "the notes" view.

## 4. Keyboard scrolling (PR-14–PR-16)
- **Live** (shortcuts, "Clip View MIDI Note Editor"): Page Up / Down scroll an octave; with Shift one key
  track; with Ctrl (Win) / Cmd (Mac) time.
- **Ours:** the same; Ctrl / Cmd + Page Up / Down moves time by 90 % of a screen (a little overlap so the eye
  keeps its place). In the shortcut table (one place) and the shortcut sheet.

## 5. The horizontal scroll bar (PR-09) and the full-size view (PR-69)
- **Live** ("Display & Input"; "Zooming and Navigating in the MIDI Note Editor"): scroll bars can be shown;
  Ctrl+Alt+E (Win) / Cmd+Option+E (Mac) toggles the Clip View to its full height.
- **Ours:** a horizontal bar along the grid's bottom edge, in the vertical bar's style (4 px thick, 4 px
  in), shown while the clip is wider than the view; drag the thumb, or press the track to jump. Its band
  lies over the bottom row, so a note there still wins a press and the row's read-out still shows.
  **Ctrl+Alt+E / Cmd+Option+E**: the piano roll takes all the height but one track; again, back to the
  height it had.

## 6. Measured (the 4 px grid, contrast)
- The ruler is **20 px** (was 18) and the gap above the volume lane **8 px** (was 6): the grid's top and
  bottom edges, and with 4 px-step rows every row line, now land on the 4 px grid.
- The note labels on rows a channel can't play: full `TEXT_LO` on the dark key, **4.85:1** (was half
  alpha, 2.06:1). The rows themselves stay a shade darker (1.17:1 against a playable row); that state is
  also in words (the read-out says "not playable on this channel"), and the keys show it at 11.9:1.

## 7. Not changed here, and why
- Wheel = pitch, Shift + wheel = time, Ctrl / Cmd + wheel = time zoom, the vertical scroll bar: BA1, kept.
- Pinch (PR-20): our toolkit's window layer (vizia_winit) has no pinch handling, so the app never sees one; a toolkit change (macOS trackpads), not this page.
- The header, its hover texts and dialogs belong to other builders tonight.
