//! `CARTWAVE_STATE_OUT=<path>` (a test hook, dev mode only; see `dev.rs`):
//! a JSON snapshot of what a person sees, for tests that drive the real app
//! with real input and then read the result (the factory's `basics` runner).
//!
//! The UI thread builds the snapshot at most every [`MIN_GAP`] (about 20 a
//! second) and writes it only when it changed, atomically (a temporary file
//! in the same folder, then a rename), so a reader never sees half a file.
//! Nothing here runs on the audio thread, and nothing runs at all without
//! the variable.
//!
//! The field names are the contract with the tests; [`Snapshot`] documents
//! each. Positions in `regions` and `hover` are physical px from the
//! window's top-left (what an input driver moves the pointer by); bars and
//! beats are 1-based as the rulers show them (bar 1 starts at tick 0).

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Serialize;

/// The least time between two snapshots.
pub const MIN_GAP: Duration = Duration::from_millis(50);

/// The format's version (a field a test can check).
pub const VERSION: u32 = 1;

/// Controls listed by their id (`.id(..)`), while the piano roll shows.
pub const ID_REGIONS: [&str; 6] = ["piano-draw", "piano-grid", "piano-follow", "piano-loop", "piano-readout", "piano-close"];

/// The restore offer's keys, listed by their id while the offer shows (BA22).
pub const RESTORE_REGIONS: [&str; 2] = ["restore-key", "dont-restore-key"];

/// The new-project screen's choices and buttons, listed by their id while
/// it shows (SN2).
pub const NEW_PROJECT_REGIONS: [&str; 7] = ["np-just-music", "np-nes", "np-nes-extra", "np-from-midi", "np-example", "np-cancel", "np-create"];

/// Project Settings' console (read-only), listed by its id while it shows (SN2).
pub const PROJECT_SETTINGS_REGIONS: [&str; 1] = ["project-console"];

/// The MIDI import's voice table: its keys and the first rows' Studio only
/// menus (`voice-menu-<row>`), listed by their id while it shows (SN3).
pub const VOICE_REGIONS: [&str; 14] = [
    "voice-import-key",
    "voice-cancel-key",
    "voice-menu-0",
    "voice-menu-1",
    "voice-menu-2",
    "voice-menu-3",
    "voice-menu-4",
    "voice-menu-5",
    "voice-menu-6",
    "voice-menu-7",
    "voice-menu-8",
    "voice-menu-9",
    "voice-menu-10",
    "voice-menu-11",
];

/// The fix list (SN4): the panel, its first rows' first choice, Listen and
/// Apply (`fix-listen-<row>`), a single fix's sentence (`fix-one-<row>`),
/// Apply all and Close, listed by their id while it shows.
pub const FIX_REGIONS: [&str; 20] = [
    "fix-panel",
    "fix-apply-all",
    "fix-details",
    "fix-close",
    "fix-listen-0",
    "fix-apply-0",
    "fix-opt-0-1",
    "fix-listen-1",
    "fix-apply-1",
    "fix-opt-1-1",
    "fix-listen-2",
    "fix-apply-2",
    "fix-opt-2-1",
    "fix-listen-3",
    "fix-apply-3",
    "fix-opt-3-1",
    "fix-one-0",
    "fix-one-1",
    "fix-one-2",
    "fix-one-3",
];

/// The banner and its Show me (SN4 job 2), listed by their id while they show.
pub const BANNER_REGIONS: [&str; 2] = ["nes-banner", "nes-banner-show"];

/// What the lanes show on the NES side (Studio | NES spec §2, SN4 job 2).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Nes {
    /// The banner's two sentences as drawn ([] when it doesn't show).
    pub banner: Vec<String>,
    /// How many notes are drawn faint (a chord's other notes, a part with no voice).
    pub faint: usize,
    /// The amber tags drawn on the lanes: their words and rectangles
    /// (physical px), in the fix list's order.
    pub tags: Vec<Tag>,
    /// The tracks with a row in the fix list: the track, its ⚠'s rectangle
    /// (a click opens the list there) and its voice badge's (the voice menu;
    /// never ringed, d-2026-12-08-20). Physical px; [0, 0, 0, 0] when the
    /// row is out of view.
    pub warns: Vec<(usize, [i32; 4], [i32; 4])>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Tag {
    pub text: String,
    pub rect: [i32; 4],
}

/// The export key (SN7), listed by its id.
pub const EXPORT_KEY: &str = "key-export";
/// The browser's search field, while the browser shows (QT1: the basics
/// line BR-13 clicks it where it is drawn, not at a fixed point).
pub const BROWSER_SEARCH: &str = "browser-search";

/// The export dialog's parts, listed by their id while it shows (SN7).
pub const EXPORT_REGIONS: [&str; 10] = [
    "export-dialog",
    "export-card-audio",
    "export-card-nsf",
    "export-card-rom",
    "export-card-midi",
    "export-show-me",
    "export-details",
    "export-more",
    "export-cancel",
    "export-go",
];

/// The named views whose rectangles the snapshot lists (their `element`
/// names); the hovered and focused element are found among them.
pub const REGIONS: [&str; 25] = [
    "arrangement",
    "fader",
    "pan",
    "ruler",
    "track-column",
    "pianoroll",
    "split-handle",
    "device-view",
    "mixer-strips",
    "preset-list",
    "status-bar",
    "overview",
    "main-lane",
    "main-header",
    "display",
    "context-menu",
    "modal-backdrop",
    "rename-box",
    "preset-picker",
    "budget-bar",
    "auto-lane-headers",
    "header-edge",
    "spectrum-box",
    "cpu-mem",
    "side-switch",
];

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Snapshot {
    pub v: u32,
    pub window: Window,
    /// The focused view's element name ("text" while a text field is being
    /// edited, "window" for the root, "other" for an unnamed view).
    pub focus: String,
    pub hover: Hover,
    /// The pointer's shape as the app last set it ("Default", "Hand",
    /// "Crosshair", "EwResize", …).
    pub cursor: String,
    /// The open context menu.
    pub menu: Option<Menu>,
    /// The open dialog (in-app panel or a native one blocking the app).
    pub dialog: Option<Dialog>,
    pub project: Project,
    pub arrangement: ArrangementView,
    pub piano: Piano,
    pub mixer: Mixer,
    pub browser: Browser,
    pub transport: Transport,
    /// The status line (saved, errors).
    pub status: String,
    /// What the status line's left side shows now: the message, else the
    /// idle line ("Saved · …"; BA22).
    pub status_line: String,
    /// The getting-started guide shows.
    pub guide: bool,
    /// The restore offer's question while it shows ("" otherwise; BA22).
    pub recovery: String,
    /// The Device view's Clip section, while it shows (BA19): the clip's
    /// name ("" with none), the line under it, and whether its buttons show.
    pub clip_panel: Option<ClipPanel>,
    /// The top bar's CPU / MEMORY read-out as drawn: [label, value] per row
    /// ("–" for no value), shown or not (`regions` has "cpu-mem" when shown).
    pub cpu_mem: Vec<[String; 2]>,
    /// The Studio | NES switch's lit side ("studio" or "nes"; SN1), and the
    /// console segment's word ("" in a "Just music" project: no switch).
    pub side: String,
    pub side_word: String,
    /// The lanes' pane height while the piano roll is open (logical px).
    pub piano_pane_h: f32,
    /// What the lanes show on the NES side (SN4 job 2; all empty on the
    /// Studio side).
    pub nes: Nes,
    /// Rectangles of the named views (physical px: x, y, w, h); views not
    /// shown are left out.
    pub regions: std::collections::BTreeMap<&'static str, [i32; 4]>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ClipPanel {
    pub name: String,
    pub hint: String,
    pub buttons: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Window {
    /// Physical px.
    pub w: i32,
    pub h: i32,
    /// The window's scale factor (system scale × Settings ▸ Display ▸ UI scale).
    pub scale: f32,
    /// Settings ▸ Display ▸ UI scale, %.
    pub ui_scale: u32,
    pub title: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Hover {
    /// Physical px.
    pub x: i32,
    pub y: i32,
    /// The innermost named view under the pointer ("" for none).
    pub element: String,
    /// The hover explanation shown for the control under the pointer
    /// (the status bar's help line; Cartwave's tooltips).
    pub help: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Menu {
    pub x: i32,
    pub y: i32,
    pub items: Vec<MenuItem>,
    /// An open submenu's items.
    pub sub: Option<Vec<MenuItem>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct MenuItem {
    pub label: String,
    pub shortcut: String,
    pub enabled: bool,
    pub checked: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Dialog {
    /// "settings", "project-settings", "about", "shortcuts", "export",
    /// "report", "voices" (the MIDI import's voice table); a native one: "save-changes", "open-file", "save-file".
    pub name: String,
    /// Settings: the tab shown ("Audio", "Display", …).
    pub tab: String,
    pub native: bool,
    /// The buttons, in order.
    pub buttons: Vec<String>,
    /// The button Enter presses ("" when Enter presses none).
    pub default: String,
    /// The button with keyboard focus ("" when none).
    pub focused: String,
    /// The export dialog: every word it shows, in reading order (SN7). The
    /// report panel: the NES file's details from the export dialog's last
    /// check (size, loop, CPU, INIT, marks). The voice table: its rows
    /// ("Lead · 412 · Melody · Pulse 1").
    /// Settings ▸ Files: its data-folder line, as shown (PV1).
    pub lines: Vec<String>,
    /// The export dialog's chosen card ("audio", "nsf", "rom", "midi").
    pub choice: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Project {
    /// The file shown in the title ("" before the first save).
    pub path: String,
    pub dirty: bool,
    pub tracks: usize,
    pub clips: usize,
    /// Undo and redo steps available.
    pub undo: usize,
    pub redo: usize,
    /// The song's content hash (hex): anything audible in the song changes
    /// it, nothing else does (SN4: Listen in the fix list leaves it as it is).
    pub song: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ArrangementView {
    /// The arrangement is shown (not the mixer).
    pub shown: bool,
    pub scroll_ticks: f64,
    /// Vertical lane scroll and its maximum, logical px.
    pub scroll_y: f32,
    pub scroll_y_max: f32,
    pub px_per_bar: f64,
    /// 1-based bar at the left and right edges (fractional).
    pub first_bar: f64,
    pub last_bar: f64,
    /// First and last (partly) visible track, 0-based.
    pub first_track: usize,
    pub last_track: usize,
    /// Selected clip ids and track indices.
    pub selected_clips: Vec<u32>,
    pub selected_tracks: Vec<usize>,
    /// The time selection, ticks and tracks.
    pub time_sel: Option<[u32; 4]>,
    /// Each track row's top in lane space (logical px from the first row's
    /// top, before the vertical scroll), and the bottom of the last.
    pub track_tops: Vec<f32>,
    /// Each track's volume and pan as its row shows them ("+2.0 dB", "12L").
    pub track_values: Vec<[String; 2]>,
    /// The first [`MAX_LISTED`] clips: [id, track, start tick, length].
    pub clips: Vec<[u32; 4]>,
    pub ticks_per_bar: u32,
    /// The insert marker: [tick, track].
    pub insert: [u32; 2],
    /// Automation lanes show (A).
    pub automation: bool,
    /// The arrangement's grid.
    pub snap: String,
}

/// How many clips or notes the snapshot lists.
pub const MAX_LISTED: usize = 256;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Piano {
    pub open: bool,
    pub clip: Option<u32>,
    /// The track of the open clip.
    pub track: Option<usize>,
    /// Highest and lowest (partly) visible row's MIDI pitch.
    pub top_pitch: u8,
    pub bottom_pitch: u8,
    /// Rows scrolled down from the top row (as stored).
    pub top_rows: f32,
    pub row_h: f32,
    /// 1-based beat (clip-relative) at the grid's left and right edges.
    pub first_beat: f64,
    pub last_beat: f64,
    pub px_per_beat: f64,
    /// The open clip's notes, and the selected note ids.
    pub notes: usize,
    /// The first [`MAX_LISTED`] notes: [id, start tick (clip-relative),
    /// length, pitch, volume (0-15; 255: the channel's default)].
    pub note_list: Vec<[u32; 5]>,
    /// The open clip's length, ticks.
    pub clip_len: u32,
    /// The grid ("1/16", …), Follow and Loop clip.
    pub grid: String,
    pub follow: bool,
    pub loop_clip: bool,
    pub ticks_per_beat: u32,
    pub selected: Vec<u32>,
    /// "draw" (Draw Mode) or "pointer".
    pub tool: String,
    /// The hovered row's read-out.
    pub hover: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Mixer {
    pub open: bool,
    /// Logical px.
    pub scroll: f32,
    /// The selected track (the device panel's), if any.
    pub selected: Option<usize>,
    /// The budget bar's status in full (PO1), and each part's line under
    /// PEAK ("PULSE 1", "STUDIO ONLY"), in track order.
    pub status: String,
    pub lines: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Browser {
    pub open: bool,
    pub section: String,
    /// Logical px.
    pub scroll: f32,
    pub rows: usize,
    /// The highlighted row's index in the list, if shown.
    pub selected_row: Option<usize>,
    pub query: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Transport {
    pub playing: bool,
    pub position_ticks: f64,
    /// 1-based bar (fractional).
    pub position_bar: f64,
    pub bpm: f32,
    pub loop_on: bool,
    /// The song loop, ticks.
    pub loop_start: f64,
    pub loop_end: f64,
}

/// What the browser's list view last drew (it keeps its scroll to itself).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BrowserProbe {
    pub section: String,
    pub scroll: f32,
    pub rows: usize,
    pub selected_row: Option<usize>,
}

thread_local! {
    static CURSOR: Cell<Option<vizia::prelude::CursorIcon>> = const { Cell::new(None) };
    /// The app's own cursor image last set (CU1), until a `SetCursor`.
    static IMAGE: Cell<Option<&'static str>> = const { Cell::new(None) };
    static BROWSER: RefCell<BrowserProbe> = RefCell::new(BrowserProbe::default());
}

/// Whether the hook is on (decided once per process).
pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::dev::var_os("CARTWAVE_STATE_OUT").is_some())
}

/// The browser list's view reports itself here when it draws (hook on only).
pub fn note_browser(p: impl FnOnce() -> BrowserProbe) {
    if enabled() {
        let p = p();
        BROWSER.with(|b| *b.borrow_mut() = p);
    }
}

pub fn browser_probe() -> BrowserProbe {
    BROWSER.with(|b| b.borrow().clone())
}

/// The pointer shape last set: a toolkit cursor's name, or "Speaker" (the
/// scrub area's own, CU1) or "Image" (another drawn one).
pub fn cursor() -> String {
    if let Some(name) = IMAGE.with(|i| i.get()) {
        return name.to_string();
    }
    CURSOR.with(|c| c.get()).map_or_else(|| "Default".to_string(), |c| format!("{c:?}"))
}

/// Remembers every pointer shape the app or the toolkit sets (`build_ui`;
/// hook on only).
pub fn track_cursor(cx: &mut vizia::prelude::Context) {
    if !enabled() {
        return;
    }
    cx.add_global_listener(|_cx, event| {
        event.map(|we: &vizia::prelude::WindowEvent, _| {
            match we {
                vizia::prelude::WindowEvent::SetCursor(c) => {
                    CURSOR.with(|cur| cur.set(Some(*c)));
                    IMAGE.with(|i| i.set(None));
                }
                vizia::prelude::WindowEvent::SetCursorImage(img) => {
                    let name = if crate::scrub_cursor::is_speaker(img) { "Speaker" } else { "Image" };
                    IMAGE.with(|i| i.set(Some(name)));
                }
                _ => {}
            }
        });
    });
}

/// Writes snapshots to one path: only changed ones, at most one per
/// [`MIN_GAP`].
pub struct Writer {
    path: PathBuf,
    tmp: PathBuf,
    last: Option<Snapshot>,
    last_check: Option<Instant>,
    /// Writes made (a test can see the file is live).
    pub writes: u64,
    /// The last write's error, once (then quiet).
    failed: bool,
}

impl Writer {
    pub fn new(path: PathBuf) -> Self {
        let mut tmp = path.clone().into_os_string();
        tmp.push(".tmp");
        Self { path, tmp: PathBuf::from(tmp), last: None, last_check: None, writes: 0, failed: false }
    }

    /// The writer for `CARTWAVE_STATE_OUT`, if set (dev mode).
    pub fn from_env() -> Option<Self> {
        crate::dev::var_os("CARTWAVE_STATE_OUT").filter(|p| !p.is_empty()).map(|p| Self::new(PathBuf::from(p)))
    }

    /// Whether a snapshot is due (`MIN_GAP` since the last check).
    pub fn due(&self, now: Instant) -> bool {
        self.last_check.is_none_or(|t| now.duration_since(t) >= MIN_GAP)
    }

    /// Offers a snapshot taken at `now`: written if it differs from the
    /// last one written. Returns whether it was written.
    pub fn offer(&mut self, snap: Snapshot, now: Instant) -> bool {
        self.last_check = Some(now);
        if self.last.as_ref() == Some(&snap) {
            return false;
        }
        let ok = self.write(&snap);
        self.last = Some(snap);
        ok
    }

    /// Writes the last snapshot again with `dialog` in it, now (a native
    /// dialog is about to block the UI thread; `None`: it closed).
    pub fn blocking(&mut self, dialog: Option<Dialog>) {
        let mut snap = self.last.clone().unwrap_or_default();
        snap.dialog = dialog;
        self.write(&snap);
        self.last = Some(snap);
    }

    fn write(&mut self, snap: &Snapshot) -> bool {
        match write_atomic(&self.path, &self.tmp, &to_json(snap)) {
            Ok(()) => {
                self.writes += 1;
                true
            }
            Err(e) => {
                if !self.failed {
                    eprintln!("dev: state out: can't write {}: {e}", crate::shown::path(&self.path));
                    self.failed = true;
                }
                false
            }
        }
    }
}

/// The snapshot as pretty JSON (one field per line: easy to read and diff).
pub fn to_json(snap: &Snapshot) -> String {
    let mut s = serde_json::to_string_pretty(snap).unwrap_or_else(|_| "{}".into());
    s.push('\n');
    s
}

/// Writes `text` to `tmp`, then renames it over `path`.
pub fn write_atomic(path: &Path, tmp: &Path, text: &str) -> std::io::Result<()> {
    std::fs::write(tmp, text)?;
    std::fs::rename(tmp, path)
}

/// The innermost of `rects` containing (x, y): the smallest by area.
pub fn innermost<'a>(rects: &[(&'a str, [i32; 4])], x: i32, y: i32) -> Option<&'a str> {
    rects
        .iter()
        .filter(|(_, [rx, ry, w, h])| *w > 0 && *h > 0 && x >= *rx && y >= *ry && x < rx + w && y < ry + h)
        .min_by_key(|(_, [_, _, w, h])| *w as i64 * *h as i64)
        .map(|(n, _)| *n)
}

/// A 1-based ruler position (bar or beat) for `ticks` with `per` ticks per unit.
pub fn one_based(ticks: f64, per: f64) -> f64 {
    1.0 + ticks / per
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Snapshot {
        let mut s = Snapshot { v: VERSION, focus: "pianoroll".into(), cursor: "Default".into(), ..Default::default() };
        s.window = Window { w: 1600, h: 1000, scale: 1.5, ui_scale: 150, title: "Untitled — Cartwave".into() };
        s.piano = Piano { open: true, clip: Some(7), top_pitch: 84, bottom_pitch: 60, tool: "pointer".into(), selected: vec![1, 2], ..Default::default() };
        s.regions.insert("pianoroll", [0, 500, 1600, 400]);
        s.dialog = Some(Dialog { name: "export".into(), buttons: vec!["Cancel".into(), "Export…".into()], default: "Export…".into(), ..Default::default() });
        s
    }

    #[test]
    fn the_json_names_what_a_test_reads() {
        let j: serde_json::Value = serde_json::from_str(&to_json(&sample())).unwrap();
        assert_eq!(j["v"], 1);
        assert_eq!(j["window"]["w"], 1600);
        assert_eq!(j["window"]["ui_scale"], 150);
        assert_eq!(j["window"]["title"], "Untitled — Cartwave");
        assert_eq!(j["focus"], "pianoroll");
        assert_eq!(j["piano"]["open"], true);
        assert_eq!(j["piano"]["clip"], 7);
        assert_eq!(j["piano"]["top_pitch"], 84);
        assert_eq!(j["piano"]["bottom_pitch"], 60);
        assert_eq!(j["piano"]["selected"], serde_json::json!([1, 2]));
        assert_eq!(j["piano"]["tool"], "pointer");
        assert_eq!(j["regions"]["pianoroll"], serde_json::json!([0, 500, 1600, 400]));
        assert_eq!(j["dialog"]["default"], "Export…");
        assert_eq!(j["menu"], serde_json::Value::Null);
        for k in ["hover", "cursor", "project", "arrangement", "mixer", "browser", "transport", "status"] {
            assert!(j.get(k).is_some(), "{k} missing");
        }
        for k in ["path", "dirty", "tracks", "clips", "undo", "redo"] {
            assert!(j["project"].get(k).is_some(), "project.{k} missing");
        }
        for k in ["scroll_ticks", "scroll_y", "px_per_bar", "first_bar", "last_bar", "first_track", "selected_clips", "time_sel"] {
            assert!(j["arrangement"].get(k).is_some(), "arrangement.{k} missing");
        }
        for k in ["first_beat", "last_beat", "px_per_beat", "notes", "top_rows"] {
            assert!(j["piano"].get(k).is_some(), "piano.{k} missing");
        }
    }

    #[test]
    fn writes_only_changes_and_atomically() {
        let dir = std::env::temp_dir().join(format!("cw-state-out-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.json");
        let mut w = Writer::new(path.clone());
        let t0 = Instant::now();
        assert!(w.due(t0));
        assert!(w.offer(sample(), t0));
        assert!(!w.due(t0 + Duration::from_millis(10)));
        assert!(w.due(t0 + MIN_GAP));
        // The same snapshot again: no write.
        assert!(!w.offer(sample(), t0 + MIN_GAP));
        let mut s = sample();
        s.piano.top_pitch = 90;
        assert!(w.offer(s, t0 + 2 * MIN_GAP));
        assert_eq!(w.writes, 2);
        let j: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(j["piano"]["top_pitch"], 90);
        // No temporary file is left behind.
        assert!(!dir.join("state.json.tmp").exists());
        // A native dialog is written at once, and its end too.
        w.blocking(Some(Dialog { name: "save-changes".into(), native: true, ..Default::default() }));
        let j: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(j["dialog"]["name"], "save-changes");
        assert_eq!(j["piano"]["top_pitch"], 90);
        w.blocking(None);
        let j: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(j["dialog"], serde_json::Value::Null);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn hover_finds_the_innermost_view() {
        let r = [("arrangement", [0, 100, 1600, 800]), ("pianoroll", [0, 500, 1600, 400]), ("context-menu", [10, 10, 0, 0])];
        assert_eq!(innermost(&r, 50, 600), Some("pianoroll"));
        assert_eq!(innermost(&r, 50, 200), Some("arrangement"));
        assert_eq!(innermost(&r, 50, 50), None);
        assert_eq!(innermost(&r, 10, 10), None);
    }

    #[test]
    fn rulers_count_from_one() {
        assert_eq!(one_based(0.0, 1920.0), 1.0);
        assert_eq!(one_based(1920.0 * 2.5, 1920.0), 3.5);
    }
}
