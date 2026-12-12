//! The app side of MIDI import as tracks (BATCH4B_PROMPT.md §6): the drag
//! preview, the drop, File ▸ Import ▸ MIDI File…, File ▸ New from MIDI
//! File… (a new song of the file's parts: `new_from_midi`), and the voice
//! table.
//! The parts are `midi_tracks::plan_in`, counted in the song's meter map for
//! an import or a drop (the song keeps its meter, and the status line says
//! what of the file's wasn't used: batch 5 spec §2.6, Q7 a) and in the
//! file's for a new song from it (the song takes the file's meter); each part's role and voice is
//! `voices` (Studio | NES spec §3, SN3): every note comes in as written, and
//! the only question is the voice table (screen 6), asked only when a part
//! gets no voice. The conflict dialog (Import as studio tracks · Fit to
//! hardware · Fit, chords as arpeggios; UX.md S5) is gone: its fixes move to
//! the fix list (spec §4).
//!
//! **Tracking the cursor during an OS file drag (VISION.md's "to verify").**
//! On Windows the file comes through OLE drag and drop: while it lasts the
//! window gets no mouse messages and winit reports only "a file entered"
//! (`HoveredFile`, forwarded by our vizia fork as `WindowEvent::FileHover`),
//! the drop and "it left". The preview still follows the cursor: between the
//! hover and the drop the app polls the OS cursor every frame
//! (`GetCursorPos` → client px). Verified on this machine with a scripted
//! OLE drag (docs/batch4b/tools/drag_midi.ps1, removed in RT1, in git history; RUNLOG B4B-D16). On
//! Wayland the drag itself reports the pointer: the vizia fork reads the drop
//! beside winit (which has none there) and sends the pointer's place over the
//! window as `MouseMove` during the hover (LX5); the preview takes it
//! (`DragView::pointer_moved`). Elsewhere (macOS and X11, where the dragging
//! program holds the pointer) there is neither: the preview shows where an
//! import lands without a position (after the last track) until the drop.

use std::path::{Path, PathBuf};

use vizia::prelude::*;

use crate::midi_tracks::{self, PlannedPart, Target};
use crate::state::{MenuAction, MenuItem, MeterMap};
use crate::views::voice_table::VoiceTable;
use crate::voices::{Assignment, Choice};
use crate::AppState;

/// A MIDI import waiting on the voice table.
#[derive(Clone, Debug)]
pub struct Pending {
    /// The file's name (no folders).
    pub name: String,
    pub plan: Vec<PlannedPart>,
    pub target: Target,
    pub at: u32,
    /// File ▸ New from MIDI File…: the file becomes a new song at its tempo
    /// and in its meter map (`Some((bpm, meter))`); `None`: its parts join
    /// the song.
    pub new_song: Option<(Option<f32>, MeterMap)>,
    /// What the import leaves out, for the status line (`midi_tracks::left_out`).
    pub left_out: String,
}

/// One part in the drag preview.
#[derive(Clone, Debug, PartialEq)]
pub struct Ghost {
    pub name: String,
    pub count: usize,
    pub first: u32,
    pub len: u32,
    /// "Studio only" when it would get no voice under the project's console;
    /// empty otherwise (a chord is kept and marked, never asked about).
    pub warn: String,
}

/// What the arrangement draws while a `.mid` is dragged over the window.
#[derive(Clone, Debug, PartialEq)]
pub struct DragView {
    pub ghosts: Vec<Ghost>,
    /// The cursor (window client px, physical), when the platform lets us
    /// track it.
    pub pos: Option<(f32, f32)>,
}

impl DragView {
    /// The pointer moved over the window during the drag (window client px,
    /// physical). Whether the place changed.
    pub fn pointer_moved(&mut self, x: f32, y: f32) -> bool {
        let changed = self.pos != Some((x, y));
        self.pos = Some((x, y));
        changed
    }

    /// Each frame: the OS cursor, where there's a poll (Windows), is the
    /// place; with none, the last place the drag reported stays. Whether the
    /// place changed.
    pub fn frame(&mut self, os_cursor: Option<(f32, f32)>) -> bool {
        match os_cursor {
            Some((x, y)) => self.pointer_moved(x, y),
            None => false,
        }
    }
}

pub fn is_midi(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "mid" | "midi"))
}

/// The OS cursor in the window's client px (Windows; None elsewhere).
pub fn cursor_client(hwnd: Option<isize>) -> Option<(f32, f32)> {
    #[cfg(all(windows, feature = "menus"))]
    {
        use windows_sys::Win32::Foundation::POINT;
        use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
        use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
        let hwnd = hwnd?;
        let mut p = POINT { x: 0, y: 0 };
        // SAFETY: plain Win32 calls with a valid out pointer and our own window.
        let ok = unsafe { GetCursorPos(&mut p) != 0 && ScreenToClient(hwnd as _, &mut p) != 0 };
        ok.then_some((p.x as f32, p.y as f32))
    }
    #[cfg(not(all(windows, feature = "menus")))]
    {
        let _ = hwnd;
        None
    }
}

/// Where a drop at `pos` (client px) lands: the track under it (onto) or
/// the end, and the bar under it (ticks, snapped down to the song's bar line).
pub fn target_at(a: &crate::state::Arrangement, pos: Option<(f32, f32)>) -> (Target, u32) {
    let Some((x, y)) = pos else { return (Target::End, 0) };
    let lane = crate::views::browser::lane_at(x, y);
    let tick = match crate::views::arrangement::arrangement_at() {
        Some((left, right, s)) if x >= left && x < right => {
            let t = a.view.x_to_tick(((x - left) / s) as f64).max(0.0) as i64;
            a.meter.floor_to_bar(t).max(0) as u32
        }
        _ => 0,
    };
    (lane.map_or(Target::End, Target::Onto), tick)
}

/// A kept plan (`AppState::midi_plan`): path, the song's map it was planned
/// in, the parts, what the import leaves out.
pub type CachedPlan = (PathBuf, MeterMap, Vec<PlannedPart>, String);

/// The kept plan, if it is `path`'s planned in `meter` (a plan made before
/// the song's meter changed is made again: MT6).
pub fn cached<'a>(kept: &'a Option<CachedPlan>, path: &Path, meter: &MeterMap) -> Option<&'a CachedPlan> {
    kept.as_ref().filter(|k| k.0 == path && k.1 == *meter)
}

impl AppState {
    /// `path`'s parts, in the song's bars, and what an import into the song
    /// leaves out (`midi_tracks::left_out_in` with the song's meter map).
    /// The parts are kept for the path and the song's map they were planned
    /// in: the same file in a song whose meter changed since is planned again.
    fn midi_plan_for(&mut self, path: &Path) -> Result<(Vec<PlannedPart>, String), String> {
        let meter = self.s.arrangement.with_untracked(|a| a.meter.clone());
        if let Some((_, _, plan, left)) = cached(&self.midi_plan, path, &meter) {
            return Ok((plan.clone(), left.clone()));
        }
        let bytes = std::fs::read(path).map_err(|e| format!("Can't open {}: {e}", crate::shown::file_name(path)))?;
        let song = crate::midi::parse(&bytes)?;
        let plan = midi_tracks::plan_in(&song, &meter);
        if plan.is_empty() {
            return Err(format!("{} has no notes.", path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()));
        }
        let left = midi_tracks::left_out_in(&song, Some(&meter));
        self.midi_plan = Some((path.to_path_buf(), meter, plan.clone(), left.clone()));
        Ok((plan, left))
    }

    /// A file entered the window (an OS drag).
    pub(crate) fn midi_hover(&mut self, path: &std::path::Path) {
        if !is_midi(path) {
            return;
        }
        let Ok((plan, _)) = self.midi_plan_for(path) else { return };
        let chip = self.s.target.get_untracked();
        let assign = self.s.arrangement.with_untracked(|a| Assignment::for_song(&plan, chip, a));
        let ghosts = plan
            .iter()
            .zip(&assign.rows)
            .map(|(p, r)| Ghost {
                name: p.name.clone(),
                count: p.count(),
                first: p.first,
                len: p.len,
                warn: if assign.asks() && r.voice.is_none() { "Studio only".into() } else { String::new() },
            })
            .collect();
        if crate::dev::enabled() {
            eprintln!("dev: midi hover {} ({} parts)", crate::shown::path(path), plan.len());
        }
        self.s.midi_drag.set(Some(DragView { ghosts, pos: cursor_client(self.hwnd) }));
    }

    pub(crate) fn midi_hover_end(&mut self) {
        if self.s.midi_drag.with_untracked(|d| d.is_some()) {
            self.s.midi_drag.set(None);
        }
    }

    /// Every frame while a drag is over the window: the preview follows the
    /// cursor.
    pub(crate) fn midi_drag_tick(&mut self) {
        if self.s.midi_drag.with_untracked(|d| d.is_none()) {
            return;
        }
        let os_cursor = cursor_client(self.hwnd);
        if os_cursor.is_some() && self.s.midi_drag.with_untracked(|d| d.as_ref().is_some_and(|d| d.pos != os_cursor)) {
            self.s.midi_drag.update(|d| {
                if let Some(d) = d {
                    d.frame(os_cursor);
                }
            });
        }
        self.log_drag_place();
    }

    /// The pointer moved over the window (`MouseMove`): during an OS file
    /// drag on Wayland that's the drag's own place (LX5), and the preview
    /// follows it. No drag: nothing.
    pub(crate) fn midi_drag_moved(&mut self, x: f32, y: f32) {
        if self.s.midi_drag.with_untracked(|d| d.as_ref().is_none_or(|d| d.pos == Some((x, y)))) {
            return;
        }
        self.s.midi_drag.update(|d| {
            if let Some(d) = d {
                d.pointer_moved(x, y);
            }
        });
        self.log_drag_place();
    }

    /// Dev builds: where a drop would land now, when that changes.
    fn log_drag_place(&mut self) {
        if crate::dev::enabled() {
            if let Some((x, y)) = self.s.midi_drag.with_untracked(|d| d.as_ref().and_then(|d| d.pos)) {
                let t = self.s.arrangement.with_untracked(|a| target_at(a, Some((x, y))));
                if self.last_drag_log != Some(t) {
                    self.last_drag_log = Some(t);
                    let bar = self.s.arrangement.with_untracked(|a| a.meter.bar_at(t.1 as i64).number);
                    eprintln!("dev: midi drag at {x:.0},{y:.0} -> {:?} bar {bar}", t.0);
                }
            }
        }
    }

    /// A `.mid` dropped on the window: tracks added where it landed.
    pub(crate) fn midi_drop(&mut self, path: &Path) {
        // LX10: no import (nor its voice table) under Cartwave's own save
        // question; the question is answered first.
        if self.save_question_open() {
            self.midi_hover_end();
            return;
        }
        let pos = cursor_client(self.hwnd).or_else(|| self.s.midi_drag.with_untracked(|d| d.as_ref().and_then(|d| d.pos)));
        self.midi_hover_end();
        let (target, at) = self.s.arrangement.with_untracked(|a| target_at(a, pos));
        self.import_midi_parts(path, target, at);
    }

    /// File ▸ Import ▸ MIDI File…: new tracks after the last one, at the
    /// insert marker's bar.
    pub(crate) fn import_midi_menu(&mut self) {
        let Some(path) = self.pick_midi() else { return };
        self.import_midi_file(&path);
    }

    /// File ▸ Import ▸ MIDI File… once `path` is picked
    /// (`AppEvent::ImportMidiFile`): at the bar line at or before the insert
    /// marker, in the song's meter.
    pub(crate) fn import_midi_file(&mut self, path: &Path) {
        let at = self.s.arrangement.with_untracked(|a| a.meter.floor_to_bar(a.insert.0 as i64).max(0) as u32);
        self.import_midi_parts(path, Target::End, at);
    }

    /// Adds `path`'s parts as tracks, each with its role and voice
    /// (`voices`); the voice table asks first only when a part gets no voice.
    /// One undo step.
    pub(crate) fn import_midi_parts(&mut self, path: &Path, target: Target, at: u32) {
        if self.voice_table_waits(path) {
            return;
        }
        let (plan, left_out) = match self.midi_plan_for(path) {
            Ok(p) => p,
            Err(e) => return self.set_status(e),
        };
        self.midi_plan = None;
        let chip = self.s.target.get_untracked();
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let assign = self.s.arrangement.with_untracked(|a| Assignment::for_song(&plan, chip, a));
        if assign.asks() {
            if crate::dev::enabled() {
                eprintln!("dev: midi import {name}: the voice table asks ({} parts, {} voices)", assign.rows.len(), assign.voice_count());
            }
            self.s.voice_table.set(Some(VoiceTable { name: name.clone(), assign }));
            self.midi_pending = Some(Pending { name, plan, target, at, new_song: None, left_out });
            return;
        }
        self.finish_midi_import(&name, &plan, target, at, &assign, &left_out);
    }

    /// File ▸ New from MIDI File…, a `.mid` opened from the command line, and
    /// the new-project screen's "Start from a MIDI file": `path` becomes a
    /// new song of its parts alone, each with its role and voice (`voices`)
    /// under the project's console, at the file's tempo and in its meter map
    /// (batch 5 spec §2.6: the parts' whole bars are the file's). The voice table
    /// asks first only when a part gets no voice; its Cancel keeps the song.
    /// The caller has asked to save the current song.
    pub(crate) fn new_from_midi(&mut self, path: &Path) {
        if self.voice_table_waits(path) {
            return;
        }
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let song = match std::fs::read(path).map_err(|e| format!("Can't open {}: {e}", crate::shown::file_name(path))).and_then(|b| crate::midi::parse(&b)) {
            Ok(s) => s,
            Err(e) => return self.set_status(e),
        };
        let meter = song.meter();
        let plan = midi_tracks::plan_in(&song, &meter);
        if plan.is_empty() {
            return self.set_status(format!("{name} has no notes."));
        }
        let left_out = midi_tracks::left_out_in(&song, None);
        let assign = Assignment::new(&plan, self.s.target.get_untracked(), &[]);
        if assign.asks() {
            if crate::dev::enabled() {
                eprintln!("dev: new from midi {name}: the voice table asks ({} parts, {} voices)", assign.rows.len(), assign.voice_count());
            }
            self.s.voice_table.set(Some(VoiceTable { name: name.clone(), assign }));
            self.midi_pending = Some(Pending { name, plan, target: Target::End, at: 0, new_song: Some((song.bpm, meter)), left_out });
            return;
        }
        self.finish_new_from_midi(&name, &plan, song.bpm, meter, &assign, &left_out);
    }

    fn finish_new_from_midi(&mut self, name: &str, plan: &[PlannedPart], bpm: Option<f32>, meter: MeterMap, assign: &Assignment, left_out: &str) {
        let mut pick = self.colour_picker(Vec::new());
        let (p, report) = crate::voices::new_project_in(plan, assign, bpm, meter, &mut pick);
        let report = midi_tracks::with_left_out(report, left_out);
        let tracks = p.arrangement.lanes.len();
        self.load_project(p);
        self.s.file_path.set(String::new());
        // A new song nobody has saved yet.
        self.mark_unsaved();
        if crate::dev::enabled() {
            eprintln!("dev: new from midi {name}: {tracks} tracks: {report}");
        }
        self.set_status_for(format!("New song from {name}: {tracks} tracks: {report}"), crate::REPORT_SECS);
    }

    /// The voice table's Import (Enter): the parts arrive as the table says.
    pub(crate) fn voice_table_import(&mut self) {
        let Some(t) = self.s.voice_table.get_untracked() else { return };
        self.s.voice_table.set(None);
        let Some(p) = self.midi_pending.take() else { return };
        match p.new_song {
            Some((bpm, meter)) => self.finish_new_from_midi(&p.name, &p.plan, bpm, meter, &t.assign, &p.left_out),
            None => self.finish_midi_import(&p.name, &p.plan, p.target, p.at, &t.assign, &p.left_out),
        }
    }

    /// The voice table's Cancel (Esc): nothing is imported, and the status
    /// line says so (PO1: a dismissed table never drops a file silently).
    pub(crate) fn voice_table_cancel(&mut self) {
        self.s.voice_table.set(None);
        if let Some(p) = self.midi_pending.take() {
            self.set_status(format!("Import of {} canceled: nothing was added.", p.name));
        }
    }

    /// Whether the voice table is open for another file (PO1): then `path`
    /// isn't imported, the open table stays as it is (its file still waits
    /// for Import or Cancel), and the status line says why. Without this a
    /// second drop or import replaced the waiting file without a word.
    fn voice_table_waits(&mut self, path: &Path) -> bool {
        let Some(waiting) = self.s.voice_table.with_untracked(|t| t.as_ref().map(|t| t.name.clone())) else { return false };
        let name = crate::shown::file_name(path);
        self.set_status(format!("{name} wasn't imported: {waiting} is waiting in its table. Choose Import or Cancel first."));
        true
    }

    /// A Studio only row's menu: Studio only, then Take <voice> from <part>,
    /// each with its line (spec §3).
    pub(crate) fn voice_menu_items(&self, row: usize) -> Vec<MenuItem> {
        self.s.voice_table.with_untracked(|t| {
            let Some(t) = t else { return Vec::new() };
            let mut v = Vec::new();
            for ch in t.assign.choices(row) {
                let (label, line) = t.assign.words(ch);
                if ch != Choice::StudioOnly {
                    v.push(MenuItem::sep());
                }
                v.push(MenuItem::new(MenuAction::VoiceChoice(row, ch), label).checked(ch == Choice::StudioOnly && t.assign.rows.get(row).is_some_and(|r| r.voice.is_none())));
                // The grey line under it, wrapped as the status line's menu wraps (the menu is one width).
                v.extend(crate::edit::wrap_lines(&line, crate::edit::MESSAGE_WRAP).into_iter().map(|l| MenuItem::new(MenuAction::Info, l)));
            }
            v
        })
    }

    /// A choice in a row's menu.
    pub(crate) fn voice_choose(&mut self, row: usize, ch: Choice) {
        self.s.voice_table.update(|t| {
            if let Some(t) = t {
                t.assign.choose(row, ch);
            }
        });
        if crate::dev::enabled() {
            eprintln!("dev: voice table row {row}: {ch:?}");
        }
    }

    /// Each new track's colour: automatic (distinct from the last tracks,
    /// `all`, and the earlier picks), or the default colour (Settings).
    fn colour_picker(&self, mut all: Vec<crate::theme::tokens::Rgba>) -> impl FnMut(chip::voice::VoiceKind) -> crate::theme::tokens::Rgba {
        let auto = self.settings.auto_track_colours;
        let reduced = self.settings.reduced_auto_colours;
        let fixed = self.next_track_color();
        move |_| {
            if !auto {
                return fixed;
            }
            let lo = all.len().saturating_sub(2);
            let c = crate::theme::palette::next_track_color(&all, &all[lo..], reduced);
            all.push(c);
            c
        }
    }

    fn finish_midi_import(&mut self, name: &str, plan: &[PlannedPart], target: Target, at: u32, assign: &Assignment, left_out: &str) {
        let mut pick = self.colour_picker(self.s.arrangement.with_untracked(|a| a.lanes.iter().map(|l| l.color).collect()));
        let mut out = (String::new(), Vec::new());
        self.s.arrangement.update(|a| out = crate::voices::import(a, plan, assign, at, target, &mut pick));
        // The song grows to hold the new clips.
        let end = self.s.arrangement.with_untracked(|a| a.clips.iter().map(|c| c.start_ticks + c.len_ticks).max().unwrap_or(0));
        let x = self.extras();
        if end > x.loop_end {
            self.set_song_loop(x.loop_start as f64, end as f64, false);
        }
        self.sync_tracks();
        self.commit();
        if crate::dev::enabled() {
            let bar = self.s.arrangement.with_untracked(|a| a.meter.bar_at(at as i64).number);
            eprintln!("dev: midi import {name}: {:?} at bar {bar}: {}", target, out.0);
        }
        let report = midi_tracks::with_left_out(out.0, left_out);
        self.set_status_for(format!("Imported {name} as {} tracks: {report}", out.1.len()), crate::REPORT_SECS);
    }
}

impl AppState {
    /// The file to import: `CARTWAVE_IMPORT_FROM=file.mid` (dev, scripted UI
    /// tests: no native dialog), else the native open dialog. When none can
    /// open (Linux with no desktop portal file chooser and no zenity), the
    /// status line says so (LX10, LX4's check) instead of nothing happening.
    pub(crate) fn pick_midi(&mut self) -> Option<PathBuf> {
        if let Some(p) = crate::dev::var_os("CARTWAVE_IMPORT_FROM") {
            return Some(PathBuf::from(p));
        }
        let r = crate::dialogs::Chooser::midi().pick(crate::dialogs::IMPORT_MIDI);
        self.picked(r)
    }
}

#[cfg(test)]
#[path = "midi_drop_follow_tests.rs"]
mod follow_tests;

#[cfg(test)]
#[path = "midi_drop_cache_tests.rs"]
mod cache_tests;
