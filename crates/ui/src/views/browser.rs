//! The browser (left, Ctrl+Alt+B; PRESETS_PROMPT.md §5, VISION.md "The
//! browser"; the `workflow-chip-synth` board, locked for layout). It
//! **replaces** the old flat list.
//!
//! Live's structure (Live 12 manual, ch. 4 "Working with the Browser"):
//! a **sidebar** of COLLECTIONS (coloured labels, assigned from an item's
//! context menu), LIBRARY (Sounds by role, Drums, Instruments by voice,
//! Hardware: the authentic presets by profile with a lock, Clips, Samples)
//! and PLACES (User Library, Current Project), and a **content pane** of
//! folders with disclosure chevrons, the main way to browse. **Search**
//! looks across everything, tags included. Labels with no content yet
//! (Imported Projects) aren't shown. **Audio Effects** and **MIDI Effects**
//! (DC4) list the device chain's effects: double-click adds one to the
//! selected track's chain (or Main's, while the device panel shows Main);
//! drag one onto a track, onto Main or into the device panel's chain
//! (`views::chain`). A MIDI effect never goes on Main (Live 12 manual, ch.
//! 23: MIDI effects only on MIDI tracks).
//!
//! Select an item to preview it (the header's Preview key), double-click or
//! drag it to load it: onto a track (or a clip), or onto empty space for a
//! new track. Loading from Hardware locks the track (`preset_ui`).
//!
//! The sidebar and the content pane are one custom-drawn view (no child per
//! row): it scrolls, hovers and hit-tests itself, so 200+ rows cost one draw.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;

use chip::presets::lane_kind;
use vizia::prelude::*;
use vizia::vg;

use super::gfx::{self, Face};
use crate::bank::{self, Folder, Item};
use crate::theme::tokens::*;
use crate::HelpExt;
use crate::{AppEvent, Signals};

/// The browser's width (logical px): the board's 150 px sidebar and 270 px
/// content pane.
pub const BROWSER_W: f32 = 420.0;

/// The browser's width as built: `BROWSER_W`, or (dev mode only) the
/// `CARTWAVE_BROWSER_W` hook, which the earlier scenario suites set to the
/// old 240 so their arrangement coordinates hold (as `CARTWAVE_OVERVIEW=0`
/// does for theirs; RUNLOG P2-D16, PB-D12).
pub fn browser_w() -> f32 {
    crate::dev::var("CARTWAVE_BROWSER_W").and_then(|v| v.parse::<f32>().ok()).map_or(BROWSER_W, |w| w.clamp(160.0, 800.0))
}

/// The width range a drag of the browser's edge allows (logical px; BR-17).
pub const BROWSER_W_MIN: f32 = 240.0;
pub const BROWSER_W_MAX: f32 = 800.0;

/// A width kept in range (a bad saved value gives the default).
pub fn clamp_width(w: f32) -> f32 {
    if w.is_finite() {
        w.round().clamp(BROWSER_W_MIN, BROWSER_W_MAX)
    } else {
        BROWSER_W
    }
}

/// The width the browser has: the dev hook when set, else the saved width.
fn width_now(st: &crate::file::Settings) -> f32 {
    if crate::dev::var("CARTWAVE_BROWSER_W").is_some() {
        browser_w()
    } else {
        clamp_width(st.browser_width)
    }
}

/// The width an edge drag gives: `dx` is how far the pointer moved right;
/// the outer edge is the right one for a browser on the left, the left one
/// for a browser on the right.
pub fn dragged_width(w0: f32, dx: f32, browser_right: bool) -> f32 {
    clamp_width(if browser_right { w0 - dx } else { w0 + dx })
}

/// How far a list can scroll (0 when it fits).
fn max_scroll(content_h: f32, view_h: f32) -> f32 {
    (content_h - view_h).max(0.0)
}

/// The scroll bar's thumb: (top, height) in a track `view_h` tall, or
/// `None` when everything fits (BR-04).
fn thumb(content_h: f32, view_h: f32, scroll: f32) -> Option<(f32, f32)> {
    if view_h <= 0.0 || content_h <= view_h {
        return None;
    }
    let h = (view_h * view_h / content_h).max(THUMB_MIN).min(view_h);
    let top = (view_h - h) * (scroll / max_scroll(content_h, view_h)).clamp(0.0, 1.0);
    Some((top, h))
}

/// The scroll after dragging the thumb `dy` px from where it was grabbed
/// at scroll `s0`.
fn scroll_for_thumb_drag(content_h: f32, view_h: f32, s0: f32, dy: f32) -> f32 {
    let Some((_, h)) = thumb(content_h, view_h, s0) else { return 0.0 };
    let max = max_scroll(content_h, view_h);
    (s0 + dy * max / (view_h - h).max(1.0)).clamp(0.0, max)
}

/// ↑ / ↓: the row the selection moves to, folder or item (BR-08); `None`
/// at either end.
fn step(n: usize, cur: Option<usize>, down: bool) -> Option<usize> {
    match (cur, down) {
        (None, true) => (n > 0).then_some(0),
        (None, false) => n.checked_sub(1),
        (Some(i), true) => (i + 1 < n).then_some(i + 1),
        (Some(i), false) => i.checked_sub(1),
    }
}

/// ← / →: the selected folder row to close (←) or open (→), when it is a
/// folder in the other state (BR-08).
fn folder_to_toggle(rows: &[Row], cur: Option<usize>, open: bool) -> Option<usize> {
    cur.filter(|&i| matches!(rows.get(i), Some(Row::Folder { open: o, .. }) if *o != open))
}

/// The browser's two panes, side by side: the wheel scrolls the one under
/// the pointer (BR-03).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pane {
    Sidebar,
    List,
}

impl Pane {
    /// The pane at a logical x inside the view.
    fn at(x: f32) -> Pane {
        if x < SIDEBAR_W {
            Pane::Sidebar
        } else {
            Pane::List
        }
    }
}

const SIDEBAR_W: f32 = 150.0;
const ROW_H: f32 = 24.0;
const TITLE_H: f32 = 28.0;
const SIDE_TITLE_H: f32 = 28.0;
const INDENT: f32 = 16.0;
const PAD_X: f32 = 12.0;
const DRAG_START_PX: f32 = 4.0;
const WHEEL_PX: f32 = 48.0;
/// The list's scroll bar: width, gap to the browser's right edge, the
/// smallest thumb (logical px; BR-04).
const BAR_W: f32 = 6.0;
const BAR_GAP: f32 = 4.0;
const THUMB_MIN: f32 = 24.0;
/// The browser's outer edge a drag grabs (logical px, inside it; BR-17).
const EDGE_W: f32 = 4.0;

/// What is being dragged out of the browser, and where (physical window px).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PresetDrag {
    pub item: Item,
    pub x: f32,
    pub y: f32,
    /// The lane under the pointer, if any.
    pub target: Option<usize>,
    /// The clip under the pointer, if any: a preset dropped there becomes
    /// that clip's own instrument.
    pub clip: Option<u32>,
    /// Over empty space below the tracks: the drop makes a new track.
    pub empty: bool,
    /// Over the Main track's row (DC4: an audio effect goes on Main).
    pub main: bool,
    /// Over the device panel's chain: whose chain and the place in the
    /// dragged device's list (DC4, `views::chain::drop_at`).
    pub chain: Option<(crate::automation::AutoOwner, usize)>,
}

impl PresetDrag {
    /// The preset index (factory, or `bank::len()` + user) being dragged.
    pub fn preset(&self) -> Option<usize> {
        match self.item {
            Item::Preset(i) => Some(i),
            Item::User(u) => Some(bank::len() + u),
            _ => None,
        }
    }
}

thread_local! {
    /// Each track row's bounds as last drawn (physical px): drop targets
    /// (any number of tracks: the list grows as rows draw).
    static LANE_ROWS: RefCell<Vec<Option<BoundingBox>>> = const { RefCell::new(Vec::new()) };
    /// The arrangement's lanes area (physical px), for drops on empty space.
    static LANES_AREA: Cell<Option<(f32, f32, f32, f32)>> = const { Cell::new(None) };
    /// The project's track count when the arrangement last drew: rows past
    /// it are stale (a project with fewer tracks; PB-08 caught it).
    static TRACKS: Cell<usize> = const { Cell::new(usize::MAX) };
    /// The Main track's header and lane as last drawn (physical px; DC4).
    static MAIN_ROWS: Cell<[Option<Area>; 2]> = const { Cell::new([None, None]) };
}

/// A drop area: x, y, width, height (physical px).
type Area = (f32, f32, f32, f32);

/// Called by the Main track's header (0) and lane (1) when they draw: drop
/// targets for an audio effect (DC4).
pub fn register_main_row(part: usize, b: BoundingBox) {
    MAIN_ROWS.with(|c| {
        let mut v = c.get();
        if let Some(slot) = v.get_mut(part) {
            *slot = Some((b.x, b.y, b.w, b.h));
        }
        c.set(v);
    });
}

/// The Main track's header (0) or lane (1) went: its place is no drop
/// target any more (DCF2, review F1).
pub fn forget_main_row(part: usize) {
    MAIN_ROWS.with(|c| {
        let mut v = c.get();
        if let Some(slot) = v.get_mut(part) {
            *slot = None;
        }
        c.set(v);
    });
}

/// Whether a window position is over the Main track (its header or lane).
/// Never in the mixer view, which has no Main row (review F1).
pub fn over_main(s: &Signals, x: f32, y: f32) -> bool {
    if s.view_mixer.get_untracked() {
        return false;
    }
    MAIN_ROWS.with(|c| c.get().iter().flatten().any(|&(bx, by, bw, bh)| x >= bx && x < bx + bw && y >= by && y < by + bh))
}

/// While an item is dragged: how Main looks, as [`drag_state`] for a track.
/// Main takes audio effects only; anything else dims it (DC4).
pub fn main_drag_state(s: &Signals) -> Option<(bool, bool)> {
    let d = s.drag_preset.get_untracked()?;
    let fits = matches!(d.item, Item::Device(i) if bank::device_kind(i).is_some_and(|k| !k.is_midi()));
    Some((fits, d.main && fits))
}

/// Called by the arrangement when it draws: how many tracks there are.
pub fn register_track_count(n: usize) {
    TRACKS.with(|c| c.set(n));
}

/// Called by the track rows when they draw.
pub fn register_lane_row(lane: usize, b: BoundingBox) {
    LANE_ROWS.with(|r| {
        let mut r = r.borrow_mut();
        if r.len() <= lane {
            r.resize(lane + 1, None);
        }
        r[lane] = Some(b);
    });
}

/// Called by the arrangement when it draws: its lanes' box (physical px).
pub fn register_lanes_area(left: f32, top: f32, right: f32, bottom: f32) {
    LANES_AREA.with(|c| c.set(Some((left, top, right, bottom))));
}

/// The lane at a window position: over its track header or its lane in the
/// arrangement, wherever the headers are (polish 2 §5.4: they can be on the
/// right of the lanes).
pub fn lane_at(x: f32, y: f32) -> Option<usize> {
    let lanes = super::arrangement::arrangement_at();
    let n = TRACKS.with(|c| c.get());
    LANE_ROWS.with(|r| {
        r.borrow().iter().take(n).position(|b| {
            b.is_some_and(|b| {
                let over_header = x >= b.x && x < b.x + b.w;
                let over_lane = lanes.is_some_and(|(l, rt, _)| x >= l && x < rt);
                (over_header || over_lane) && y >= b.y && y < b.y + b.h
            })
        })
    })
}

/// Whether a window position is empty arrangement space under the last
/// track (a drop there makes a new track, §5.3).
pub fn over_empty_space(x: f32, y: f32, tracks: usize) -> bool {
    let Some((l, t, r, b)) = LANES_AREA.with(|c| c.get()) else { return false };
    let last = LANE_ROWS.with(|rows| rows.borrow().iter().take(tracks).flatten().map(|b| b.y + b.h).fold(t, f32::max));
    let headers = LANE_ROWS.with(|rows| rows.borrow().iter().take(tracks).flatten().next().map(|b| (b.x, b.x + b.w)));
    let in_x = (x >= l && x < r) || headers.is_some_and(|(h0, h1)| x >= h0 && x < h1);
    in_x && y >= last && y < b && lane_at(x, y).is_none()
}

/// A track row's bounds as last drawn (physical px).
pub fn lane_row(lane: usize) -> Option<BoundingBox> {
    LANE_ROWS.with(|r| r.borrow().get(lane).copied().flatten())
}

/// The vertical span of a lane's row (physical px), for the arrangement's dimming.
pub fn lane_span(lane: usize) -> Option<(f32, f32)> {
    LANE_ROWS.with(|r| r.borrow().get(lane).copied().flatten().map(|b| (b.y, b.y + b.h)))
}

/// While an item is dragged: how a lane looks. `Some((fits, target))`:
/// `fits` false dims it (it can't take the item as it is), `target` tints
/// the one it would land on; `None` = normal.
pub fn drag_state(s: &Signals, lane: usize) -> Option<(bool, bool)> {
    let d = s.drag_preset.get_untracked()?;
    let target = d.target == Some(lane);
    let fits = s.arrangement.with_untracked(|a| {
        let Some(l) = a.lanes.get(lane) else { return false };
        match d.item {
            Item::Preset(_) | Item::User(_) => {
                let Some(p) = d.preset().and_then(|p| s.user_presets.with_untracked(|u| crate::user_presets::view(p, u))) else { return false };
                // A studio track takes any preset (it switches voice); a
                // locked one a preset of its channel with no studio-only control.
                match l.channel {
                    None => true,
                    Some(c) => p.kinds & lane_kind(c) != 0 && !p.studio_only(),
                }
            }
            Item::Sample(_) => l.voice == chip::voice::VoiceKind::Dpcm,
            // Every track takes MIDI and audio effects (each is an
            // instrument track: Live's MIDI track, manual ch. 23).
            Item::Clip(_) | Item::Band(_) | Item::ImportAudio | Item::Device(_) => true,
        }
    });
    Some((fits, target))
}

// ───────────────────────────── the sidebar's entries ─────────────────────────────

/// A sidebar entry (the content pane shows one at a time).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Collection(usize),
    Sounds,
    Drums,
    Instruments,
    AudioEffects,
    MidiEffects,
    Hardware,
    Clips,
    Samples,
    User,
    Project,
}

impl Section {
    pub fn key(self) -> String {
        match self {
            Section::Collection(k) => format!("Collection {k}"),
            // The saved names stay today's (settings files): only the
            // shown words changed (SN10).
            Section::Hardware => "Hardware".into(),
            Section::User => "User Library".into(),
            Section::Project => "Current Project".into(),
            s => s.label().to_string(),
        }
    }

    pub fn from_key(k: &str) -> Section {
        if let Some(n) = k.strip_prefix("Collection ").and_then(|n| n.parse().ok()) {
            return Section::Collection(n);
        }
        [Section::Sounds, Section::Drums, Section::Instruments, Section::AudioEffects, Section::MidiEffects, Section::Hardware, Section::Clips, Section::Samples, Section::User, Section::Project]
            .into_iter()
            .find(|s| s.key() == k)
            .unwrap_or(Section::Sounds)
    }

    pub fn label(self) -> &'static str {
        match self {
            Section::Collection(k) => crate::collections::COLLECTIONS.get(k).map_or("Collection", |c| c.0),
            Section::Sounds => "Sounds",
            Section::Drums => "Drums",
            Section::Instruments => "Instruments",
            Section::AudioEffects => bank::AUDIO_EFFECTS,
            Section::MidiEffects => bank::MIDI_EFFECTS,
            Section::Hardware => bank::NES_SOUNDS,
            Section::Clips => "Clips",
            Section::Samples => "Samples",
            Section::User => crate::views::picker::MY_SOUNDS,
            Section::Project => "This project",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Side {
    Title(&'static str),
    Entry(Section),
}

/// A row of the content pane.
#[derive(Clone, Debug, PartialEq)]
enum Row {
    /// A folder: its path in the section (the key of its open state).
    Folder { path: Vec<String>, depth: usize, open: bool },
    Item { item: Item, depth: usize },
}

impl Row {
    fn depth(&self) -> usize {
        match self {
            Row::Folder { depth, .. } | Row::Item { depth, .. } => *depth,
        }
    }
}

// ───────────────────────────── the view ─────────────────────────────

pub struct LibraryView {
    s: Signals,
    section: Section,
    side: Vec<Side>,
    rows: Vec<Row>,
    /// Open folders, by section and path ("Sounds/Leads/Square").
    open: HashSet<String>,
    scroll: f32,
    /// The sidebar's own scroll (a short window cuts it off; BR-03).
    side_scroll: f32,
    /// A folder row as the selection (its key), instead of an item (BR-08).
    sel_folder: Option<String>,
    /// The scroll bar's thumb being dragged: pointer y (physical) and the
    /// scroll at the grab (BR-04).
    bar_drag: Option<(f32, f32)>,
    hover_side: Option<usize>,
    hover: Option<usize>,
    sel: Option<Item>,
    /// Pressed row and the press position (physical).
    press: Option<(usize, f32, f32)>,
    dragging: bool,
    /// A held sample audition (released on mouse up).
    sample_held: bool,
    /// The search words and the selected part the rows were built for
    /// (SR1: a busy app can get a key before the rows catch up).
    built_for: (Vec<String>, usize),
}

/// An item's label.
fn item_name(s: &Signals, it: Item) -> String {
    match it {
        Item::Preset(i) => bank::get(i).map_or(String::new(), |p| p.name.clone()),
        Item::User(u) => s.user_presets.with_untracked(|v| v.get(u).map_or(String::new(), |p| p.name.clone())),
        Item::Band(i) => chip::presets::LAYOUTS.get(i).map_or(String::new(), |l| l.name.to_string()),
        Item::Clip(i) => bank::PHRASES.get(i).map_or(String::new(), |p| p.name.to_string()),
        Item::Sample(i) => sample_name(s, i),
        Item::ImportAudio => {
            let free = s.arrangement.with_untracked(|a| crate::dpcm::free_bytes(&a.samples));
            format!("Import audio as a sample…  ·  {:.1} KB free", free as f32 / 1024.0)
        }
        Item::Device(i) => bank::device_kind(i).map_or(String::new(), |k| k.name().to_string()),
    }
}

/// An item's old names (a renamed or merged preset or band: SR2, owner
/// d-2026-12-10-4, -14, -16).
fn item_formerly(it: Item) -> Vec<String> {
    match it {
        Item::Preset(i) => bank::get(i).map_or(Vec::new(), |p| p.formerly.clone()),
        Item::Band(i) => chip::presets::LAYOUTS.get(i).map_or(Vec::new(), |l| l.formerly.iter().map(|o| o.to_string()).collect()),
        _ => Vec::new(),
    }
}

fn sample_name(s: &Signals, i: usize) -> String {
    let b = chip::samples::BUILTIN_COUNT;
    if i < b {
        return chip::samples::NAMES[i].to_string();
    }
    s.arrangement.with_untracked(|a| a.samples.get(i - b).cloned().flatten().map_or(format!("User {}", i - b + 1), |x| x.name))
}

/// Whether a search's words (lower case) all match an item.
pub(crate) fn item_matches(s: &Signals, it: Item, words: &[String]) -> bool {
    match it {
        Item::Preset(i) => bank::get(i).is_some_and(|p| p.matches(words)),
        Item::ImportAudio => false,
        // MS8: by name and kind, not by the help line's words ("load",
        // "drag" matched every clip and sample); a band also by its
        // description, as a preset is.
        other => {
            let kind = match other {
                Item::User(_) => "your preset".to_string(),
                Item::Band(i) => chip::presets::LAYOUTS.get(i).map_or("band".into(), |l| format!("band {} {}", l.blurb, l.formerly.join(" "))),
                Item::Clip(_) => "MIDI clip".into(),
                Item::Device(i) => if bank::device_kind(i).is_some_and(|k| k.is_midi()) { "MIDI effect" } else { "audio effect" }.into(),
                _ => "sample".into(),
            };
            let hay = format!("{} {kind}", item_name(s, other)).to_lowercase();
            words.iter().all(|w| hay.contains(w.as_str()))
        }
    }
}

/// An item's one-line help (the status bar).
fn item_help(s: &Signals, it: Item) -> String {
    let load = "double-click or drag to load (onto empty space: a new track)";
    match it {
        Item::Preset(i) => bank::get(i).map_or(String::new(), |p| {
            let here = s.target.get_untracked();
            let target = match p.profile {
                // The console never changes (PO1): one this project's console can't play loads as Studio only.
                Some(pr) if !crate::tracks::channels_of(p.voice).iter().any(|&c| here.has_channel(c)) => format!(" · made for the {}: here it loads as Studio only", pr.label()),
                Some(pr) => format!(" · made for the {}: loading it puts the part on its voice", pr.label()),
                None if p.studio_only() => " · Studio only (Unison, Detune or Drift)".into(),
                None => String::new(),
            };
            format!("{}: {} · {}{target} · {load}", p.name, p.blurb, bank::voice_name(p.voice))
        }),
        Item::User(u) => format!("{}: your preset · {load} · right-click to rename or delete", item_name(s, Item::User(u))),
        Item::Band(i) => chip::presets::LAYOUTS.get(i).map_or(String::new(), |l| format!("{}: {} · a whole band, each part on its own voice · double-click or drag to load", l.name, l.blurb)),
        Item::Clip(i) => bank::PHRASES.get(i).map_or(String::new(), |p| format!("{}: a {}-bar MIDI clip · double-click: on the selected part at the insert marker · drag onto a part, or onto empty space", p.name, p.bars)),
        Item::Sample(i) => format!("{}: a sample · click to hear it · double-click or drag onto a Samples part (empty space: a new one)", sample_name(s, i)),
        Item::ImportAudio => "Import a WAV file as a sample (into a free slot)".into(),
        Item::Device(i) => bank::device_kind(i).map_or(String::new(), |k| {
            if k.is_midi() {
                format!("{}: a MIDI effect, it plays before the track's instrument · double-click: onto the selected track · drag onto a track or into its device chain", k.name())
            } else {
                format!("{}: an audio effect, after the track's instrument · double-click: onto the selected track (or Main) · drag onto a track, Main or into a device chain", k.name())
            }
        }),
    }
}

impl LibraryView {
    pub fn new(cx: &mut Context, s: Signals) -> Handle<'_, Self> {
        let section = Section::from_key(&s.settings.with_untracked(|st| st.browser_section.clone()));
        let mut v = Self { s, section, side: Vec::new(), rows: Vec::new(), open: HashSet::new(), scroll: 0.0, side_scroll: 0.0, sel_folder: None, bar_drag: None, hover_side: None, hover: None, sel: None, press: None, dragging: false, sample_held: false, built_for: (Vec::new(), usize::MAX) };
        v.refresh();
        v.build(cx, |_| {})
            .class("preset-list")
            .bind(s.browser_query, |h| {
                h.modify(|v: &mut LibraryView| {
                    v.scroll = 0.0;
                    v.refresh();
                })
                .needs_redraw();
            })
            .bind(s.user_presets, |h| {
                h.modify(|v: &mut LibraryView| v.refresh()).needs_redraw();
            })
            .bind(s.collections_rev, |h| {
                h.modify(|v: &mut LibraryView| v.refresh()).needs_redraw();
            })
            .bind(s.arrangement, |h| {
                // Samples and the Current Project follow the project.
                h.modify(|v: &mut LibraryView| {
                    if matches!(v.section, Section::Samples | Section::Project) {
                        v.refresh();
                    }
                })
                .needs_redraw();
            })
            .bind(s.lane_sel, |h| {
                // A search ranks what loads on the selected part first (SR1).
                h.modify(|v: &mut LibraryView| {
                    if !v.built_for.0.is_empty() {
                        v.refresh();
                    }
                })
                .needs_redraw();
            })
            .bind(s.browser_reveal, |h| {
                h.modify(|v: &mut LibraryView| v.reveal()).needs_redraw();
            })
            .bind(s.browser_sel, |mut h| h.needs_redraw())
    }

    fn query_words(&self) -> Vec<String> {
        self.s.browser_query.with_untracked(|q| q.split_whitespace().map(|w| w.to_lowercase()).collect())
    }

    /// The sidebar: COLLECTIONS (Favorites, and any that has items),
    /// LIBRARY, PLACES.
    fn side_entries(&self) -> Vec<Side> {
        let lists = self.s.settings.with_untracked(|st| st.collections.clone());
        let mut v = vec![Side::Title("COLLECTIONS")];
        for k in 0..crate::collections::COLLECTIONS.len() {
            if k == 0 || lists.get(k).is_some_and(|l| !l.is_empty()) || self.section == Section::Collection(k) {
                v.push(Side::Entry(Section::Collection(k)));
            }
        }
        v.push(Side::Title("LIBRARY"));
        // Live's order (manual 4.6): the effects after Instruments.
        for s in [Section::Sounds, Section::Drums, Section::Instruments, Section::AudioEffects, Section::MidiEffects, Section::Hardware, Section::Clips, Section::Samples] {
            v.push(Side::Entry(s));
        }
        v.push(Side::Title("PLACES"));
        v.push(Side::Entry(Section::User));
        v.push(Side::Entry(Section::Project));
        v
    }

    /// A section's folder (dynamic ones built from the project and files).
    fn folder_of(&self, sec: Section) -> Folder {
        let lib = bank::library();
        match sec {
            Section::Sounds => lib.sounds.clone(),
            Section::Drums => lib.drums.clone(),
            Section::Instruments => lib.instruments.clone(),
            Section::AudioEffects => lib.audio_effects.clone(),
            Section::MidiEffects => lib.midi_effects.clone(),
            Section::Hardware => lib.hardware.clone(),
            Section::Clips => lib.clips.clone(),
            Section::Samples => {
                let mut f = Folder { name: "Samples".into(), ..Default::default() };
                let b = chip::samples::BUILTIN_COUNT;
                f.items = (0..b).map(Item::Sample).collect();
                let filled: Vec<usize> = self.s.arrangement.with_untracked(|a| a.samples.iter().enumerate().filter(|(_, x)| x.is_some()).map(|(i, _)| b + i).collect());
                f.items.extend(filled.into_iter().map(Item::Sample));
                f.items.push(Item::ImportAudio);
                f
            }
            Section::User => Folder { name: crate::views::picker::MY_SOUNDS.into(), items: (0..self.s.user_presets.with_untracked(|u| u.len())).map(Item::User).collect(), ..Default::default() },
            Section::Project => {
                // The presets the project's tracks play, in track order.
                let names: Vec<String> = self.s.arrangement.with_untracked(|a| (0..a.lanes.len()).filter_map(|l| a.instruments.lane(l).map(|i| i.name.clone())).collect());
                let mut items: Vec<Item> = Vec::new();
                for n in names {
                    let it = bank::index_of(&n).map(Item::Preset).or_else(|| self.s.user_presets.with_untracked(|u| u.iter().position(|p| p.name.eq_ignore_ascii_case(n.trim_end_matches('*')))).map(Item::User));
                    if let Some(it) = it.filter(|it| !items.contains(it)) {
                        items.push(it);
                    }
                }
                let b = chip::samples::BUILTIN_COUNT;
                let used: Vec<usize> = self.s.arrangement.with_untracked(|a| a.samples.iter().enumerate().filter(|(_, x)| x.is_some()).map(|(i, _)| b + i).collect());
                items.extend(used.into_iter().map(Item::Sample));
                Folder { name: Section::Project.label().into(), items, ..Default::default() }
            }
            Section::Collection(k) => {
                let lists = self.s.settings.with_untracked(|st| st.collections.clone());
                let items = self.s.user_presets.with_untracked(|u| crate::collections::items(&lists, k, u));
                Folder { name: Section::Collection(k).label().into(), items, ..Default::default() }
            }
        }
    }

    fn matches(&self, it: Item, words: &[String]) -> bool {
        item_matches(&self.s, it, words)
    }

    /// Whether an item loads on the selected part as it is: a sound for its
    /// voice (a part on no voice, Studio only, takes any), a sample on a
    /// Samples part. Clips and bands go anywhere.
    fn fits_selected(&self, it: Item) -> bool {
        let lane = self.s.lane_sel.get_untracked();
        let (chan, dpcm) = self.s.arrangement.with_untracked(|a| a.lanes.get(lane).map_or((None, false), |l| (l.channel, l.voice == chip::voice::VoiceKind::Dpcm)));
        let kind_fits = |kinds: u8| chan.is_none_or(|c| kinds & chip::presets::lane_kind(c) != 0);
        match it {
            Item::Preset(i) => bank::get(i).is_none_or(|p| {
                if p.authentic() {
                    chan.is_none_or(|c| crate::tracks::channels_of(p.voice).contains(&c))
                } else {
                    kind_fits(p.kinds) && (chan.is_none() || !p.studio_only())
                }
            }),
            Item::User(u) => self.s.user_presets.with_untracked(|v| v.get(u).is_none_or(|p| kind_fits(p.kinds))),
            Item::Sample(_) => dpcm,
            Item::Clip(_) | Item::Band(_) | Item::ImportAudio | Item::Device(_) => true,
        }
    }

    /// The rows for what the search field holds now. Typing and a key can
    /// reach the app in one batch when it's busy: the field takes the
    /// letters, but the rows follow only after the toolkit's bindings run,
    /// after the key (SR1: Down picked the first result of "k", not "kit").
    fn catch_up(&mut self) {
        if (self.query_words(), self.s.lane_sel.get_untracked()) != self.built_for {
            if self.query_words() != self.built_for.0 {
                self.scroll = 0.0;
            }
            self.refresh();
        }
    }

    /// The rows: the section's folders (open ones expanded), or with a
    /// query, every match across the library under its folders.
    fn refresh(&mut self) {
        self.side = self.side_entries();
        let words = self.query_words();
        let mut rows = Vec::new();
        if words.is_empty() {
            let f = self.folder_of(self.section);
            let key = self.section.key();
            push_folder(&mut rows, &f, &[key], 0, &|k| self.open.contains(k), None);
        } else {
            // Name matches first (F6): each section by its best match.
            let mut parts: Vec<(u8, Vec<Row>)> = Vec::new();
            // The effects last: among equal matches, sounds come first (DC4).
            for sec in [Section::Sounds, Section::Drums, Section::Hardware, Section::Clips, Section::Samples, Section::User, Section::AudioEffects, Section::MidiEffects] {
                let f = self.folder_of(sec);
                // Among equal name matches, what loads on the selected part
                // as it is comes first (SR1: "kit" with Drums selected).
                // A current name above an old one (SR2).
                let rank = |it: &Item| self.matches(*it, &words).then(|| search_rank(&item_name(&self.s, *it), &item_formerly(*it), &words, self.fits_selected(*it)));
                let mut part = vec![Row::Folder { path: vec![sec.key()], depth: 0, open: true }];
                if let Some(r) = push_ranked(&mut part, &f, &[sec.key()], 1, &rank) {
                    parts.push((r, part));
                }
            }
            parts.sort_by_key(|p| p.0);
            rows.extend(parts.into_iter().flat_map(|p| p.1));
        }
        self.rows = rows;
        self.hover = None;
        self.built_for = (words.clone(), self.s.lane_sel.get_untracked());
        if crate::dev::enabled() {
            let items = self.rows.iter().filter(|r| matches!(r, Row::Item { .. })).count();
            eprintln!("dev: browser {} rows {} items {items} query {:?}", self.section.key(), self.rows.len(), words.join(" "));
        }
    }

    /// Show in Browser: the preset's section, its folders opened, selected.
    fn reveal(&mut self) {
        let Some(p) = self.s.browser_reveal.get_untracked() else { return };
        let it = if p >= bank::len() { Item::User(p - bank::len()) } else { Item::Preset(p) };
        if p >= bank::len() {
            self.section = Section::User;
        } else if let Some((path, _)) = bank::home_of(p) {
            self.section = Section::from_key(&path[0]);
            let mut key = String::new();
            for (k, part) in path.iter().enumerate() {
                key = if k == 0 { part.clone() } else { format!("{key}/{part}") };
                self.open.insert(key.clone());
            }
        }
        self.s.browser_query.set(String::new());
        self.sel = Some(it);
        self.refresh();
        if let Some(i) = self.rows.iter().position(|r| matches!(r, Row::Item { item, .. } if *item == it)) {
            self.scroll = (i as f32 * ROW_H - 3.0 * ROW_H).max(0.0);
        }
        self.s.browser_reveal.set(None);
    }

    fn content_h(&self) -> f32 {
        TITLE_H + self.rows.len() as f32 * ROW_H
    }

    fn side_h(&self) -> f32 {
        self.side.iter().map(|e| if matches!(e, Side::Title(_)) { SIDE_TITLE_H } else { ROW_H }).sum()
    }

    /// The list's scroll and height, and the sidebar's width, logical px
    /// (BA24's swipe tests).
    #[cfg(test)]
    pub(crate) fn list_px(&self) -> (f32, f32, f32) {
        (self.scroll, self.content_h(), SIDEBAR_W)
    }

    /// The selection's row: the selected folder's or the selected item's.
    fn cur_row(&self) -> Option<usize> {
        if let Some(k) = &self.sel_folder {
            return self.rows.iter().position(|r| matches!(r, Row::Folder { path, .. } if path.join("/") == *k));
        }
        self.sel.and_then(|it| self.rows.iter().position(|r| matches!(r, Row::Item { item, .. } if *item == it)))
    }

    /// Selects a folder row: no preview (a folder makes no sound), and the
    /// status line says what the arrows do with it (BR-08).
    fn select_folder(&mut self, cx: &mut EventContext, i: usize) {
        if let Some(Row::Folder { path, .. }) = self.rows.get(i) {
            self.sel_folder = Some(path.join("/"));
            self.sel = None;
            cx.emit(AppEvent::Audition(None));
            cx.emit(AppEvent::BrowserSelect(None));
            cx.emit(AppEvent::HoverHelp(folder_help(path)));
        }
    }

    /// The list's scroll bar track, logical px inside the view: (x, top, height).
    fn bar_track(w: f32, h: f32) -> (f32, f32, f32) {
        (w - BAR_W - BAR_GAP, TITLE_H, h - TITLE_H)
    }

    fn local(cx: &EventContext) -> (f32, f32) {
        let b = cx.bounds();
        let s = cx.scale_factor();
        ((cx.mouse().cursor_x - b.x) / s, (cx.mouse().cursor_y - b.y) / s)
    }

    fn inside(cx: &EventContext) -> bool {
        let b = cx.bounds();
        let (x, y) = (cx.mouse().cursor_x, cx.mouse().cursor_y);
        x >= b.x && x <= b.x + b.w && y >= b.y && y <= b.y + b.h
    }

    fn side_at(&self, p: (f32, f32)) -> Option<usize> {
        if p.0 >= SIDEBAR_W {
            return None;
        }
        let mut y = -self.side_scroll;
        for (i, e) in self.side.iter().enumerate() {
            let h = if matches!(e, Side::Title(_)) { SIDE_TITLE_H } else { ROW_H };
            if p.1 >= y && p.1 < y + h {
                return matches!(e, Side::Entry(_)).then_some(i);
            }
            y += h;
        }
        None
    }

    fn row_at(&self, p: (f32, f32)) -> Option<usize> {
        if p.0 < SIDEBAR_W || p.1 < TITLE_H {
            return None;
        }
        let i = ((p.1 - TITLE_H + self.scroll) / ROW_H).floor();
        (i >= 0.0 && (i as usize) < self.rows.len()).then_some(i as usize)
    }

    fn toggle(&mut self, i: usize) {
        if let Some(Row::Folder { path, .. }) = self.rows.get(i) {
            if !self.query_words().is_empty() {
                return;
            }
            let key = path.join("/");
            let opened = !self.open.remove(&key);
            if opened {
                self.open.insert(key.clone());
            }
            if crate::dev::enabled() {
                eprintln!("dev: browser {} {key}", if opened { "open" } else { "close" });
            }
            self.refresh();
        }
    }

    /// Selects an item and previews it (the Preview key, while stopped).
    fn select(&mut self, cx: &mut EventContext, it: Item, brief: bool) {
        self.sel = Some(it);
        self.sel_folder = None;
        let preset = match it {
            Item::Preset(i) => Some(i),
            Item::User(u) => Some(bank::len() + u),
            _ => None,
        };
        cx.emit(AppEvent::BrowserSelect(preset));
        cx.emit(AppEvent::HoverHelp(item_help(&self.s, it)));
        match (it, preset) {
            (_, Some(p)) => cx.emit(if brief { AppEvent::AuditionBrief(p) } else { AppEvent::Audition(Some(p)) }),
            (Item::Sample(i), _) if !brief => {
                cx.emit(AppEvent::Preview { lane: chip::driver::LANE_DMC, note: Some(((36 + i) as u8, None)) });
                self.sample_held = true;
            }
            _ => {}
        }
    }

    /// Double-click / Enter: load the item (a clip on the selected track
    /// at the insert marker; a sample on the selected DPCM Sampler track,
    /// else the first one, else a new one).
    fn load(&self, cx: &mut EventContext, it: Item) {
        let sel = self.s.lane_sel.get_untracked();
        let (n, dpcm) = self.s.arrangement.with_untracked(|a| {
            let is = |l: usize| a.lanes.get(l).is_some_and(|t| t.voice == chip::voice::VoiceKind::Dpcm);
            (a.lanes.len(), if is(sel) { Some(sel) } else { (0..a.lanes.len()).find(|&l| is(l)) })
        });
        match it {
            Item::Preset(i) => cx.emit(AppEvent::AssignPreset { lane: None, preset: i }),
            Item::User(u) => cx.emit(AppEvent::AssignPreset { lane: None, preset: bank::len() + u }),
            Item::Band(i) => cx.emit(AppEvent::ApplyLayout(i)),
            Item::Clip(i) => cx.emit(AppEvent::InsertPhrase { phrase: i, lane: (sel < n).then_some(sel), tick: None }),
            Item::Sample(i) => cx.emit(AppEvent::AssignSample { slot: i, lane: dpcm }),
            Item::ImportAudio => cx.emit(AppEvent::ImportAudio),
            // Live 23.2: appended to the selected track's chain (Main's
            // while the device panel shows Main).
            Item::Device(i) => {
                if let Some(k) = bank::device_kind(i) {
                    super::chain::add_to_shown(cx, &self.s, k);
                }
            }
        }
    }

    fn keep_visible(&mut self, i: usize, view_h: f32) {
        let top = i as f32 * ROW_H;
        let room = view_h - TITLE_H;
        if top < self.scroll {
            self.scroll = top;
        } else if top + ROW_H > self.scroll + room {
            self.scroll = top + ROW_H - room;
        }
    }

    /// The tick at a window x (snapped to the bar), for a clip drop.
    fn tick_at(&self, x: f32) -> Option<u32> {
        let (left, _, s) = super::arrangement::arrangement_at()?;
        let t = self.s.arrangement.with_untracked(|a| a.view.x_to_tick(((x - left) / s) as f64));
        let bar = crate::state::TICKS_PER_BAR as f64;
        Some(((t.max(0.0) / bar).floor() * bar) as u32)
    }
}

/// Lists a folder's rows below `path`: sub-folders (with their open state),
/// then items. `keep` (search): only items it keeps, folders that hold any,
/// all open.
fn push_folder(rows: &mut Vec<Row>, f: &Folder, path: &[String], depth: usize, open: &dyn Fn(&str) -> bool, keep: Option<&dyn Fn(&Item) -> bool>) {
    if let Some(k) = keep {
        push_ranked(rows, f, path, depth, &|it| k(it).then_some(0));
        return;
    }
    for sub in &f.folders {
        let mut p = path.to_vec();
        p.push(sub.name.clone());
        let key = p.join("/");
        if let Some(k) = keep {
            let mut inner = Vec::new();
            push_folder(&mut inner, sub, &p, depth + 1, open, Some(k));
            if !inner.is_empty() {
                rows.push(Row::Folder { path: p, depth, open: true });
                rows.extend(inner);
            }
        } else {
            let o = open(&key);
            rows.push(Row::Folder { path: p.clone(), depth, open: o });
            if o {
                push_folder(rows, sub, &p, depth + 1, open, None);
            }
        }
    }
    for it in &f.items {
        if keep.is_none_or(|k| k(it)) {
            rows.push(Row::Item { item: *it, depth });
        }
    }
}

/// How well a name answers a search (F6, Live 4.2: every word must match):
/// 0 when each word starts a word of the name ("round tri" for Round
/// Triangle Bass), 1 when each is somewhere in the name, 2 otherwise (the
/// match is in its tags, blurb or folder). Lower comes first.
pub(crate) fn name_rank(name: &str, words: &[String]) -> u8 {
    let name = name.to_lowercase();
    let parts: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    if words.iter().all(|w| parts.iter().any(|p| p.starts_with(w.as_str()))) {
        0
    } else if words.iter().all(|w| name.contains(w.as_str())) {
        1
    } else {
        2
    }
}

/// How well an item's names answer a search: its current name's
/// `name_rank` (0 or 1); 2 when only an old name has the words (SR2: "DPCM
/// Kick" finds Sample Kick, shown by its current name); 3 when the match is
/// elsewhere (tags, blurb, folder). Lower comes first.
pub(crate) fn names_rank(name: &str, formerly: &[String], words: &[String]) -> u8 {
    match name_rank(name, words) {
        r @ (0 | 1) => r,
        _ if formerly.iter().any(|o| name_rank(o, words) < 2) => 2,
        _ => 3,
    }
}

/// An item's place in a search's results, lower first: its `names_rank`;
/// then, among names where each word starts a word (level 0), the fewer
/// words that only start one (SR3: "sample kick" puts Sample Kick above
/// Sampled Kick); then what loads on the selected part (SR1).
pub(crate) fn search_rank(name: &str, formerly: &[String], words: &[String], fits: bool) -> u8 {
    let level = names_rank(name, formerly, words);
    let partial = if level == 0 { partial_words(name, words).min(15) } else { 0 };
    level * 32 + partial * 2 + u8::from(!fits)
}

/// How many of the words are not a whole word of the name.
fn partial_words(name: &str, words: &[String]) -> u8 {
    let name = name.to_lowercase();
    let parts: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let n = words.iter().filter(|w| !parts.contains(&w.as_str())).count();
    u8::try_from(n).unwrap_or(u8::MAX)
}

/// A search's rows below `path`, all folders open: the items `rank` keeps,
/// best first, and the folders that hold any, by their best item; ties keep
/// the library's order. Returns the best rank found.
fn push_ranked(rows: &mut Vec<Row>, f: &Folder, path: &[String], depth: usize, rank: &dyn Fn(&Item) -> Option<u8>) -> Option<u8> {
    let mut blocks: Vec<(u8, Vec<Row>)> = Vec::new();
    for sub in &f.folders {
        let mut p = path.to_vec();
        p.push(sub.name.clone());
        let mut inner = vec![Row::Folder { path: p.clone(), depth, open: true }];
        if let Some(r) = push_ranked(&mut inner, sub, &p, depth + 1, rank) {
            blocks.push((r, inner));
        }
    }
    for it in &f.items {
        if let Some(r) = rank(it) {
            blocks.push((r, vec![Row::Item { item: *it, depth }]));
        }
    }
    blocks.sort_by_key(|b| b.0);
    let best = blocks.first().map(|b| b.0);
    rows.extend(blocks.into_iter().flat_map(|b| b.1));
    best
}

/// The first item row (Down from the search field selects it, F6).
fn first_item(rows: &[Row]) -> Option<usize> {
    rows.iter().position(|r| matches!(r, Row::Item { .. }))
}

impl View for LibraryView {
    fn element(&self) -> Option<&'static str> {
        Some("preset-list")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|msg, _| match msg {
            ListMsg::FirstResult => {
                cx.focus();
                self.catch_up();
                if let Some(i) = first_item(&self.rows) {
                    if let Row::Item { item, .. } = self.rows[i] {
                        self.select(cx, item, true);
                        self.keep_visible(i, cx.bounds().h / cx.scale_factor());
                    }
                }
                cx.needs_redraw();
            }
        });
        event.map(|we, meta| match we {
            WindowEvent::KeyDown(code, _) if self.s.rename.with_untracked(|r| r.is_none()) && !self.s.menu_open() => {
                self.catch_up();
                if self.rows.is_empty() {
                    return;
                }
                let cur = self.cur_row().or(self.hover);
                let view_h = cx.bounds().h / cx.scale_factor();
                match code {
                    Code::ArrowUp | Code::ArrowDown => {
                        // Folders and items alike (BR-08), as in the reference's browser.
                        if let Some(i) = step(self.rows.len(), cur, *code == Code::ArrowDown) {
                            match self.rows[i].clone() {
                                Row::Item { item, .. } => self.select(cx, item, true),
                                Row::Folder { .. } => self.select_folder(cx, i),
                            }
                            self.keep_visible(i, view_h);
                        }
                    }
                    Code::ArrowLeft | Code::ArrowRight => {
                        // → opens the selected folder, ← closes it (BR-08).
                        let Some(i) = self.cur_row() else { return };
                        if let Some(i) = folder_to_toggle(&self.rows, Some(i), *code == Code::ArrowRight) {
                            self.toggle(i);
                        }
                    }
                    Code::Enter => {
                        if let Some(i) = self.cur_row().filter(|i| matches!(self.rows[*i], Row::Folder { .. })) {
                            self.toggle(i);
                        } else if let Some(it) = self.sel.filter(|_| self.cur_row().is_some()) {
                            self.load(cx, it);
                        } else {
                            // Never a silent Enter, nor one that loads a sound the list doesn't show.
                            cx.emit(AppEvent::Status("Nothing in the list is selected: press Down to select a result, then Enter to load it.".into()));
                        }
                    }
                    _ => return,
                }
                cx.needs_redraw();
                meta.consume();
            }
            WindowEvent::MouseScroll(..) | WindowEvent::MouseScrollPixels(..) => {
                // The pane under the pointer scrolls, never the one beside it (BR-03).
                // A notch moves 48 px; a swipe as far as the fingers.
                let view_h = cx.bounds().h / cx.scale_factor();
                let dy = crate::input::Scroll::of(we, cx.scale_factor()).map_or(0.0, |d| d.content((WHEEL_PX, WHEEL_PX)).1);
                match Pane::at(Self::local(cx).0) {
                    Pane::Sidebar => self.side_scroll = (self.side_scroll - dy).clamp(0.0, max_scroll(self.side_h(), view_h)),
                    Pane::List => self.scroll = (self.scroll - dy).clamp(0.0, max_scroll(self.content_h(), view_h)),
                }
                self.hover = self.row_at(Self::local(cx));
                cx.needs_redraw();
                meta.consume();
            }
            WindowEvent::MouseDown(MouseButton::Left) => {
                let p = Self::local(cx);
                cx.focus();
                let k = cx.scale_factor();
                let (bx, bt, bh) = Self::bar_track(cx.bounds().w / k, cx.bounds().h / k);
                let list_h = self.content_h() - TITLE_H;
                if let (true, Some((t, th))) = (p.0 >= bx - 2.0 && p.1 >= bt, thumb(list_h, bh, self.scroll)) {
                    // The scroll bar (BR-04): grab the thumb, or move it to the click first.
                    if p.1 < bt + t || p.1 > bt + t + th {
                        let max = max_scroll(list_h, bh);
                        self.scroll = ((p.1 - bt - th / 2.0) / (bh - th).max(1.0) * max).clamp(0.0, max);
                    }
                    self.bar_drag = Some((cx.mouse().cursor_y, self.scroll));
                    cx.capture();
                    cx.needs_redraw();
                    meta.consume();
                    return;
                }
                if let Some(i) = self.side_at(p) {
                    if let Side::Entry(sec) = self.side[i] {
                        self.section = sec;
                        self.scroll = 0.0;
                        self.sel_folder = None;
                        self.s.browser_query.set(String::new());
                        self.refresh();
                        cx.emit(AppEvent::BrowserSection(sec.key()));
                        cx.needs_redraw();
                    }
                } else if let Some(i) = self.row_at(p) {
                    match self.rows[i].clone() {
                        Row::Folder { .. } => {
                            // A click selects the folder (BR-08) and opens or closes it (BR-11).
                            self.select_folder(cx, i);
                            self.toggle(i);
                        }
                        Row::Item { item, .. } => {
                            if item == Item::ImportAudio {
                                cx.emit(AppEvent::ImportAudio);
                            } else {
                                self.press = Some((i, cx.mouse().cursor_x, cx.mouse().cursor_y));
                                self.dragging = false;
                                cx.capture();
                                self.select(cx, item, false);
                            }
                        }
                    }
                    cx.needs_redraw();
                }
                meta.consume();
            }
            WindowEvent::MouseDoubleClick(MouseButton::Left) => {
                if let Some(i) = self.row_at(Self::local(cx)) {
                    if let Row::Item { item, .. } = self.rows[i] {
                        self.load(cx, item);
                    }
                }
                meta.consume();
            }
            WindowEvent::MouseDown(MouseButton::Right) => {
                if let Some(i) = self.row_at(Self::local(cx)) {
                    if let Row::Item { item, .. } = self.rows[i] {
                        if item != Item::ImportAudio {
                            self.sel = Some(item);
                            let s = cx.scale_factor();
                            cx.emit(AppEvent::ContextMenu(crate::edit::MenuSite::BrowserItem(item), cx.mouse().cursor_x / s, cx.mouse().cursor_y / s));
                            cx.needs_redraw();
                        }
                    }
                }
                meta.consume();
            }
            WindowEvent::MouseMove(_, y) if self.bar_drag.is_some() => {
                if let Some((y0, s0)) = self.bar_drag {
                    let k = cx.scale_factor();
                    let bh = cx.bounds().h / k - TITLE_H;
                    self.scroll = scroll_for_thumb_drag(self.content_h() - TITLE_H, bh, s0, (y - y0) / k);
                    cx.needs_redraw();
                }
            }
            WindowEvent::MouseUp(MouseButton::Left) if self.bar_drag.is_some() => {
                self.bar_drag = None;
                cx.release();
                cx.needs_redraw();
                meta.consume();
            }
            WindowEvent::MouseMove(x, y) => {
                if let Some((i, px, py)) = self.press {
                    let s = cx.scale_factor();
                    if !self.dragging && ((x - px).abs() > DRAG_START_PX * s || (y - py).abs() > DRAG_START_PX * s) {
                        self.dragging = true;
                        cx.emit(AppEvent::Audition(None));
                    }
                    if self.dragging {
                        if let Some(Row::Item { item, .. }) = self.rows.get(i) {
                            let out = !Self::inside(cx);
                            let target = lane_at(*x, *y).filter(|_| out);
                            let n = self.s.arrangement.with_untracked(|a| a.lanes.len());
                            let device = if let Item::Device(i) = item { bank::device_kind(*i) } else { None };
                            // A device makes no new track (DC4: follow-up).
                            let empty = out && target.is_none() && device.is_none() && over_empty_space(*x, *y, n);
                            let is_preset = matches!(item, Item::Preset(_) | Item::User(_));
                            let clip = target
                                .filter(|_| is_preset)
                                .and_then(|_| self.s.arrangement.with_untracked(|a| super::arrangement::clip_at(a, *x, *y)));
                            let main = out && device.is_some() && over_main(&self.s, *x, *y);
                            let chain = device.filter(|_| out).and_then(|k| super::chain::drop_at(&self.s, *x, *y, k));
                            self.s.drag_preset.set(Some(PresetDrag { item: *item, x: *x, y: *y, target, clip, empty, main, chain }));
                        }
                    }
                } else {
                    let p = Self::local(cx);
                    let inside = Self::inside(cx);
                    let h = inside.then(|| self.row_at(p)).flatten();
                    let hs = inside.then(|| self.side_at(p)).flatten();
                    if h != self.hover || hs != self.hover_side {
                        self.hover = h;
                        self.hover_side = hs;
                        let help = match h.map(|i| self.rows[i].clone()) {
                            Some(Row::Item { item, .. }) => item_help(&self.s, item),
                            Some(Row::Folder { path, .. }) => folder_help(&path),
                            None => match hs.map(|i| self.side[i].clone()) {
                                Some(Side::Entry(Section::Hardware)) => "NES sounds: sounds made for the NES's voices; loading one puts the part on its voice".into(),
                                Some(Side::Entry(Section::Collection(_))) => "A collection: right-click any item to add it".into(),
                                Some(Side::Entry(sec)) => sec.label().to_string(),
                                _ => String::new(),
                            },
                        };
                        cx.emit(AppEvent::HoverHelp(help));
                        cx.needs_redraw();
                    }
                }
            }
            WindowEvent::MouseUp(MouseButton::Left) if self.press.is_some() => {
                cx.release();
                if self.sample_held {
                    cx.emit(AppEvent::Preview { lane: chip::driver::LANE_DMC, note: None });
                    self.sample_held = false;
                }
                if self.dragging {
                    if let Some(d) = self.s.drag_preset.get_untracked() {
                        let tick = self.tick_at(d.x);
                        match (d.item, d.target, d.clip, d.empty) {
                            (Item::Preset(_) | Item::User(_), _, Some(clip), _) => cx.emit(AppEvent::AssignPresetToClip { clip, preset: d.preset().unwrap_or(0) }),
                            (Item::Preset(_) | Item::User(_), Some(lane), None, _) => cx.emit(AppEvent::AssignPreset { lane: Some(lane), preset: d.preset().unwrap_or(0) }),
                            (Item::Preset(_) | Item::User(_), None, _, true) => cx.emit(AppEvent::PresetNewTrack(d.preset().unwrap_or(0))),
                            (Item::Band(i), t, _, e) if t.is_some() || e => cx.emit(AppEvent::ApplyLayout(i)),
                            (Item::Clip(i), Some(lane), _, _) => cx.emit(AppEvent::InsertPhrase { phrase: i, lane: Some(lane), tick }),
                            (Item::Clip(i), None, _, true) => cx.emit(AppEvent::InsertPhrase { phrase: i, lane: None, tick }),
                            (Item::Sample(i), Some(lane), _, _) => cx.emit(AppEvent::AssignSample { slot: i, lane: Some(lane) }),
                            (Item::Sample(i), None, _, true) => cx.emit(AppEvent::AssignSample { slot: i, lane: None }),
                            (Item::Device(i), target, _, _) => {
                                if let Some(k) = bank::device_kind(i) {
                                    super::chain::drop_device(cx, &self.s, k, &d, target);
                                }
                            }
                            _ => {}
                        }
                    }
                    self.s.drag_preset.set(None);
                } else {
                    cx.emit(AppEvent::Audition(None));
                }
                self.press = None;
                self.dragging = false;
                meta.consume();
            }
            WindowEvent::MouseLeave if self.hover.is_some() || self.hover_side.is_some() => {
                self.hover = None;
                self.hover_side = None;
                cx.needs_redraw();
            }
            _ => {}
        });
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        crate::state_out::note_browser(|| crate::state_out::BrowserProbe {
            section: self.section.label().to_string(),
            scroll: self.scroll,
            rows: self.rows.len(),
            selected_row: self.cur_row(),
        });
        let b = cx.bounds();
        let s = cx.scale_factor();
        let rect: vg::Rect = b.into();
        canvas.save();
        canvas.clip_rect(rect, None, None);
        let ftitle = gfx::font(Face::SemiBold, 10.0 * s);
        let fside = gfx::font(Face::Medium, 12.0 * s);
        let ffold = gfx::font(Face::SemiBold, 12.0 * s);
        // ── The sidebar.
        let side = vg::Rect::from_xywh(rect.left, rect.top, SIDEBAR_W * s, rect.height());
        canvas.draw_rect(vg::Rect::from_xywh(side.right - s, rect.top, s, rect.height()), &gfx::fill(Rgba::hex(0x1A1A1A)));
        canvas.save();
        canvas.clip_rect(side, None, None);
        let mut y = rect.top - self.side_scroll * s;
        for (i, e) in self.side.iter().enumerate() {
            match e {
                Side::Title(t) => {
                    let base = gfx::css_baseline(&ftitle, y + 12.0 * s, 12.0 * s);
                    gfx::draw_text_tracked(canvas, t, (rect.left + PAD_X * s).round(), base.round(), &ftitle, 1.0 * s, DEVICE_INK_LO);
                    y += SIDE_TITLE_H * s;
                }
                Side::Entry(sec) => {
                    let r = vg::Rect::from_xywh(rect.left, y, SIDEBAR_W * s - s, ROW_H * s);
                    let selected = *sec == self.section && self.s.browser_query.with_untracked(|q| q.trim().is_empty());
                    if selected {
                        canvas.draw_rect(r, &gfx::fill(Rgba::hex(0x242424)));
                        canvas.draw_rect(vg::Rect::from_xywh(r.left, r.top, 2.0 * s, r.height()), &gfx::fill(Rgba::hex(0x8C8C8C)));
                    } else if self.hover_side == Some(i) {
                        canvas.draw_rect(r, &gfx::fill(Rgba::white(0.03)));
                    }
                    let mut x = r.left + PAD_X * s;
                    let base = gfx::baseline_for_center(&fside, r.center_y());
                    if let Section::Collection(k) = sec {
                        let sw = vg::Rect::from_xywh(x, r.center_y() - 4.0 * s, 8.0 * s, 8.0 * s);
                        canvas.draw_rrect(gfx::rrect(sw, 2.0 * s), &gfx::fill(crate::collections::COLLECTIONS[*k].1));
                        x += 16.0 * s;
                    }
                    gfx::draw_text(canvas, sec.label(), x.round(), base.round(), &fside, if selected { TEXT_HI } else { Rgba::hex(0xB0B0B0) });
                    y += ROW_H * s;
                }
            }
        }
        canvas.restore();
        // ── The content pane.
        let pane = vg::Rect::from_ltrb(side.right, rect.top, rect.right, rect.bottom);
        let searching = !self.query_words().is_empty();
        let title = if searching { format!("RESULTS  ·  {}", self.rows.iter().filter(|r| matches!(r, Row::Item { .. })).count()) } else { self.section.label().to_uppercase() };
        let tbase = gfx::baseline_for_center(&ftitle, pane.top + TITLE_H * 0.5 * s);
        gfx::draw_text_tracked(canvas, &title, (pane.left + PAD_X * s).round(), tbase.round(), &ftitle, 1.0 * s, DEVICE_INK_LO);
        canvas.draw_rect(vg::Rect::from_xywh(pane.left, pane.top + TITLE_H * s - s, pane.width(), s), &gfx::fill(Rgba::hex(0x1A1A1A)));
        canvas.save();
        let list = vg::Rect::from_ltrb(pane.left, pane.top + TITLE_H * s, pane.right, pane.bottom);
        canvas.clip_rect(list, None, None);
        let sel = self.sel;
        for (i, row) in self.rows.iter().enumerate() {
            let top = list.top + (i as f32 * ROW_H - self.scroll) * s;
            if top + ROW_H * s < list.top || top > list.bottom {
                continue;
            }
            let r = vg::Rect::from_xywh(pane.left, top.round(), pane.width(), (ROW_H * s).round());
            let x = r.left + (PAD_X + row.depth() as f32 * INDENT) * s;
            match row {
                Row::Folder { path, open, .. } => {
                    // A selected folder looks like a selected item (BR-08).
                    let picked = self.sel_folder.as_deref() == Some(path.join("/").as_str());
                    if picked {
                        canvas.draw_rect(r, &gfx::fill(Rgba::hex(0xBDBDBD)));
                    } else if self.hover == Some(i) {
                        canvas.draw_rect(r, &gfx::fill(Rgba::white(0.03)));
                    }
                    let d = if *open { "M1 2L4 6L7 2" } else { "M2 1L6 4L2 7" };
                    let ink = match (picked, *open) {
                        (true, _) => Rgba::hex(0x111111),
                        (false, true) => Rgba::hex(0x9A9A9A),
                        (false, false) => Rgba::hex(0x808080),
                    };
                    let mut st = gfx::stroke(ink, 1.4 * s);
                    st.set_stroke_cap(vg::PaintCap::Butt);
                    canvas.draw_path(&gfx::svg_path(d, (x.round(), (r.center_y() - 4.0 * s).round()), s), &st);
                    let name = path.last().map(String::as_str).unwrap_or("");
                    gfx::draw_text(canvas, name, (x + 16.0 * s).round(), gfx::baseline_for_center(&ffold, r.center_y()).round(), &ffold, if picked { Rgba::hex(0x111111) } else { Rgba::hex(0xD0D0D0) });
                }
                Row::Item { item, .. } => {
                    let selected = sel == Some(*item);
                    if selected {
                        canvas.draw_rect(r, &gfx::fill(Rgba::hex(0xBDBDBD)));
                    } else if self.hover == Some(i) {
                        canvas.draw_rect(r, &gfx::fill(Rgba::white(0.05)));
                    }
                    let ink = if selected { Rgba::hex(0x111111) } else { Rgba::hex(0xB0B0B0) };
                    // No lock glyph before an authentic preset (T58b).
                    let tx = x + 16.0 * s;
                    if *item == Item::ImportAudio {
                        gfx::draw_text(canvas, "+", x.round(), gfx::baseline_for_center(&fside, r.center_y()).round(), &fside, ink);
                    } else {
                        canvas.draw_circle((x + 4.0 * s, r.center_y()), 2.0 * s, &gfx::fill(Rgba::hex(0x5A5A5A)));
                    }
                    let base = gfx::baseline_for_center(&fside, r.center_y());
                    gfx::draw_text_clipped(canvas, &item_name(&self.s, *item), tx.round(), base.round(), r.right - tx - 8.0 * s, &fside, ink);
                }
            }
        }
        canvas.restore();
        // The scroll bar, when the list is longer than its pane (BR-04).
        let (bx, bt, bh) = Self::bar_track(rect.width() / s, rect.height() / s);
        if let Some((t, th)) = thumb(self.content_h() - TITLE_H, bh, self.scroll) {
            let r = vg::Rect::from_xywh(rect.left + bx * s, rect.top + (bt + t) * s, BAR_W * s, th * s);
            let ink = if self.bar_drag.is_some() { Rgba::hex(0x9A9A9A) } else { Rgba::hex(0x5E5E5E) };
            canvas.draw_rrect(gfx::rrect(r, BAR_W * 0.5 * s), &gfx::fill(ink));
        }
        canvas.restore();
    }
}

/// A folder row's status-line help.
fn folder_help(path: &[String]) -> String {
    format!("{}: click to open or close; → opens it, ← closes it", path.last().cloned().unwrap_or_default())
}

/// The search field's class, for Ctrl/Cmd+F (BA21, BR-12).
const SEARCH_FIELD: &str = "browser-search-field";

thread_local! {
    static FIND_ON_BUILD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Ctrl/Cmd+F with the browser open: its search field starts editing.
pub fn find(cx: &mut EventContext) {
    if let Some(&e) = cx.get_entities_by_class(SEARCH_FIELD).first() {
        cx.emit_custom(Event::new(TextEvent::StartEdit).target(e).origin(e).propagate(Propagation::Up));
    }
}

/// Ctrl/Cmd+F with the browser closed: the field starts editing once built.
pub fn find_on_build() {
    FIND_ON_BUILD.with(|f| f.set(true));
}

/// A message to the browser's list.
enum ListMsg {
    /// Down in the search field (F6, Live 4.2): the list takes the keys and
    /// selects the first result.
    FirstResult,
}

/// The search field's row: Down while typing jumps to the results (F6, Live
/// 4.2), where Up/Down move and Enter loads onto the selected part.
struct SearchRow;

impl View for SearchRow {
    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|we, meta| {
            if let WindowEvent::KeyDown(Code::ArrowDown, _) = we {
                let field = cx.get_entities_by_class(SEARCH_FIELD).first().copied();
                // The list is a sibling: looked up from the root (the lookup searches below `current`).
                let list = cx.with_current(Entity::root(), |cx| cx.get_entities_by_class("preset-list").first().copied());
                if let (Some(field), Some(list)) = (field, list) {
                    cx.emit_custom(Event::new(TextEvent::EndEdit).target(field).origin(field).propagate(Propagation::Direct));
                    cx.emit_custom(Event::new(ListMsg::FirstResult).target(list).origin(list).propagate(Propagation::Direct));
                    meta.consume();
                }
            }
        });
    }
}

/// The magnifier in the search field (the board's 12 px glyph).
pub struct SearchGlyph;

impl View for SearchGlyph {
    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        let s = cx.scale_factor();
        let b = cx.bounds();
        let o = ((b.x).round(), (b.y + b.h * 0.5 - 6.0 * s).round());
        let ink = Rgba::hex(0x6A6A6A);
        canvas.draw_circle((o.0 + 5.0 * s, o.1 + 5.0 * s), 3.5 * s, &gfx::stroke(ink, 1.3 * s));
        canvas.draw_line((o.0 + 8.0 * s, o.1 + 8.0 * s), (o.0 + 11.0 * s, o.1 + 11.0 * s), &gfx::stroke(ink, 1.3 * s));
    }
}

/// The browser.
pub fn browser(cx: &mut Context, s: Signals) {
    // The layout is rebuilt when the browser changes side, so reading it once here holds.
    let right = s.settings.with_untracked(|st| st.browser_right);
    VStack::new(cx, |cx| {
        HStack::new(cx, |cx| {
            Label::new(cx, "BROWSER").class("browser-title").help(format!("The browser ({} shows or hides it)", crate::shortcuts::label(crate::shortcuts::Action::ToggleBrowser)));
            Element::new(cx).width(Stretch(1.0)).height(Pixels(1.0));
            PreviewKey::new(cx, s).help_fn(move || {
                if s.settings.with_untracked(|st| st.preview_on_select) {
                    "Preview is on: selecting an item (click or the arrow keys) plays it while the song is stopped. Click to turn it off."
                } else {
                    "Preview is off: selecting an item is silent. Click to turn it on."
                }
                .into()
            });
        })
        .class("browser-head");
        SearchRow.build(cx, |cx| {
            SearchGlyph.build(cx, |_| {}).width(Pixels(12.0)).height(Stretch(1.0)).hoverable(false);
            Textbox::new(cx, s.browser_query)
                .placeholder("Search sounds and clips")
                .on_edit(move |_cx, t| s.browser_query.set(t))
                // B1: Esc clears the search and leaves the field.
                .on_cancel(move |cx| {
                    s.browser_query.set(String::new());
                    cx.emit(TextEvent::EndEdit);
                })
                .on_build(|cx| {
                    if FIND_ON_BUILD.with(|f| f.replace(false)) {
                        cx.emit(TextEvent::StartEdit);
                    }
                })
                .class(SEARCH_FIELD)
                .width(Stretch(1.0));
        })
        .layout_type(LayoutType::Row)
        .role(Role::GenericContainer)
        .class("field")
        .class("browser-search")
        .id(crate::state_out::BROWSER_SEARCH);
        LibraryView::new(cx, s).height(Stretch(1.0)).width(Stretch(1.0));
        BrowserEdge { s, drag: None }
            .build(cx, |_| {})
            .position_type(PositionType::Absolute)
            .width(Pixels(EDGE_W))
            .height(Stretch(1.0))
            .left(s.settings.map(move |st| Pixels(if right { 0.0 } else { width_now(st) - EDGE_W })))
            .cursor(CursorIcon::EwResize);
    })
    .class("browser")
    .width(s.settings.map(|st| Pixels(width_now(st))))
    .display(s.browser_open.map(|o| if *o { Display::Flex } else { Display::None }));
}

/// The browser's outer edge (BR-17): drag it to make the browser wider or
/// narrower; the width is kept in the settings file when the drag ends.
pub struct BrowserEdge {
    s: Signals,
    /// Pointer x (logical) and the width at the grab.
    drag: Option<(f32, f32)>,
}

impl View for BrowserEdge {
    fn element(&self) -> Option<&'static str> {
        Some("browser-edge")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|we, meta| match we {
            WindowEvent::MouseDown(MouseButton::Left) => {
                let x = cx.mouse().cursor_x / cx.scale_factor();
                self.drag = Some((x, self.s.settings.with_untracked(width_now)));
                cx.capture();
                meta.consume();
            }
            WindowEvent::MouseMove(_, _) => {
                if let Some((x0, w0)) = self.drag {
                    let x = cx.mouse().cursor_x / cx.scale_factor();
                    let w = dragged_width(w0, x - x0, self.s.settings.with_untracked(|st| st.browser_right));
                    // Live while dragging; saved once, on release.
                    if self.s.settings.with_untracked(|st| st.browser_width) != w {
                        self.s.settings.update(|st| st.browser_width = w);
                    }
                }
                cx.emit(AppEvent::HoverHelp("The browser's edge: drag it to make the browser wider or narrower (240 to 800 px)".into()));
            }
            WindowEvent::MouseUp(MouseButton::Left) if self.drag.is_some() => {
                self.drag = None;
                cx.release();
                let w = self.s.settings.with_untracked(|st| st.browser_width);
                cx.emit(AppEvent::SetSetting(crate::views::modal::Set::BrowserWidth(w)));
                meta.consume();
            }
            WindowEvent::MouseLeave if self.drag.is_none() => cx.emit(AppEvent::HoverHelp(String::new())),
            _ => {}
        });
    }
}

/// The item following the pointer while dragging.
pub struct DragGhost {
    s: Signals,
}

impl DragGhost {
    pub fn new(cx: &mut Context, s: Signals) -> Handle<'_, Self> {
        Self { s }
            .build(cx, |_| {})
            .position_type(PositionType::Absolute)
            .width(Stretch(1.0))
            .height(Stretch(1.0))
            .hoverable(false)
            .bind(s.drag_preset, |mut h| h.needs_redraw())
    }
}

impl View for DragGhost {
    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        let Some(d) = self.s.drag_preset.get_untracked() else { return };
        let s = cx.scale_factor();
        let name = item_name(&self.s, d.item);
        let fits = d.target.and_then(|l| drag_state(&self.s, l)).map(|(f, _)| f);
        let f = gfx::font(Face::SemiBold, 12.0 * s);
        let track = |l: usize| self.s.arrangement.with_untracked(|a| a.lanes.get(l).map_or(String::new(), |t| t.name.clone()));
        // DC4: a device onto Main or into a device chain.
        let device = if let Item::Device(i) = d.item { bank::device_kind(i) } else { None };
        let on_main = device.is_some() && (d.main || matches!(d.chain, Some((crate::automation::AutoOwner::Main, _))));
        let fits = if on_main { Some(device.is_some_and(|k| !k.is_midi())) } else { fits };
        let fits = match (device, d.chain) {
            (Some(_), Some((crate::automation::AutoOwner::Track(_), _))) => Some(true),
            _ => fits,
        };
        let chain_track = match d.chain {
            Some((crate::automation::AutoOwner::Track(id), _)) => self.s.arrangement.with_untracked(|a| a.lanes.iter().find(|l| l.id == id).map(|l| l.name.clone())),
            _ => None,
        };
        let label = match (d.target, fits, d.empty) {
            _ if on_main && fits == Some(true) => format!("{name}  →  Main"),
            _ if on_main => format!("{name}  →  Main takes audio effects only"),
            _ if chain_track.is_some() => format!("{name}  →  {}", chain_track.unwrap_or_default()),
            (Some(_), Some(true), _) if d.clip.is_some() => format!("{name}  →  this clip"),
            (Some(l), Some(true), _) => format!("{name}  →  {}", track(l)),
            (Some(l), Some(false), _) => format!("{name}  →  {} (asks first)", track(l)),
            (None, _, true) => format!("{name}  →  a new track"),
            _ => name,
        };
        let w = gfx::text_width(&f, &label) + 32.0 * s;
        let r = vg::Rect::from_xywh(d.x + 12.0 * s, d.y + 8.0 * s, w, 28.0 * s);
        let rr = gfx::rrect(r, RADIUS_BOX * s);
        gfx::drop_shadow(canvas, &rr, 0.0, 6.0 * s, 16.0 * s, 0.0, Rgba::black(0.55));
        canvas.draw_rrect(rr, &gfx::vgrad(r, Rgba::hex(0x262626), Rgba::hex(0x161616)));
        let edge = match (fits, d.empty) {
            (Some(true), _) | (_, true) => NEUTRAL_HI,
            (Some(false), _) => RECORD,
            _ => STROKE,
        };
        gfx::ring(canvas, &rr, gfx::hairline(s), &gfx::fill(edge.with_alpha(0.7)));
        gfx::top_sheen(canvas, &rr, gfx::hairline(s), KEY_STROKE, KEY_SHEEN);
        canvas.draw_circle((r.left + 16.0 * s, r.center_y()), 2.5 * s, &gfx::fill(Rgba::hex(0x9A9A9A)));
        let base = gfx::baseline_for_center(&f, r.center_y());
        gfx::draw_text(canvas, &label, (r.left + 24.0 * s).round(), base.round(), &f, TEXT_HI);
    }
}

/// The browser header's Preview key (design pass §3.7): a headphone glyph
/// in a plain hairline key. On: auditions items on select; off: silent.
/// Neutral in both states (lime is for the listed on-states only).
pub struct PreviewKey {
    s: Signals,
    hover: bool,
}

/// The key's size (logical px): 24 × 24, centred on the title row.
const PREVIEW_W: f32 = 24.0;
const PREVIEW_H: f32 = 24.0;

impl PreviewKey {
    pub fn new(cx: &mut Context, s: Signals) -> Handle<'_, Self> {
        Self { s, hover: false }
            .build(cx, |_| {})
            .id("preview-key")
            .width(Pixels(PREVIEW_W))
            .height(Pixels(PREVIEW_H))
            .cursor(CursorIcon::Hand)
            .bind(s.settings, |mut h| h.needs_redraw())
    }
}

impl View for PreviewKey {
    fn element(&self) -> Option<&'static str> {
        Some("preview-key")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|we, meta| match we {
            WindowEvent::MouseDown(MouseButton::Left) => {
                cx.emit(AppEvent::TogglePreviewOnSelect);
                meta.consume();
            }
            WindowEvent::MouseEnter => {
                self.hover = true;
                cx.needs_redraw();
            }
            WindowEvent::MouseLeave => {
                self.hover = false;
                cx.needs_redraw();
            }
            _ => {}
        });
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        let s = cx.scale_factor();
        let r = gfx::snap(cx.bounds().into());
        let on = self.s.settings.with_untracked(|st| st.preview_on_select);
        let rr = gfx::rrect(r, RADIUS_KEY * s);
        // The board's key: lit from below, a #383838 hairline.
        canvas.draw_rrect(rr, &gfx::vgrad(r, Rgba::hex(0x161616), Rgba::hex(if self.hover { 0x4A4A4A } else { 0x424242 })));
        gfx::ring(canvas, &rr, gfx::hairline(s), &gfx::fill(Rgba::hex(0x383838)));
        let ink = if on { Rgba::hex(0x9A9A9A) } else { TEXT_LO };
        // A 12 × 12 headphone: the band (an arc) and two cups.
        let o = ((r.center_x() - 6.0 * s).round(), (r.center_y() - 6.0 * s).round());
        let band = gfx::svg_path("M2 7V6a4 4 0 0 1 8 0v1", o, s);
        let mut st = gfx::stroke(ink, 1.3 * s);
        st.set_stroke_cap(vg::PaintCap::Round);
        canvas.draw_path(&band, &st);
        for x in [1.5, 8.0] {
            let cup = vg::Rect::from_xywh(o.0 + x * s, o.1 + 7.0 * s, 2.5 * s, 3.5 * s);
            canvas.draw_rrect(gfx::rrect(cup, 1.0 * s), &gfx::fill(ink));
        }
        if !on {
            // Off: a slash through the glyph.
            let mut sl = gfx::stroke(ink, 1.3 * s);
            sl.set_stroke_cap(vg::PaintCap::Round);
            canvas.draw_line((o.0 + 0.5 * s, o.1 + 11.0 * s), (o.0 + 11.5 * s, o.1), &sl);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_round_trip_and_nothing_pretends() {
        for s in [Section::Sounds, Section::Drums, Section::Instruments, Section::AudioEffects, Section::MidiEffects, Section::Hardware, Section::Clips, Section::Samples, Section::User, Section::Project, Section::Collection(3)] {
            assert_eq!(Section::from_key(&s.key()), s);
        }
        // No section for content that doesn't exist yet (DC4: Audio Effects
        // and MIDI Effects have their devices now, and round-trip above).
        assert_eq!(Section::from_key("Imported Projects"), Section::Sounds);
    }

    fn folder(name: &str, open: bool) -> Row {
        Row::Folder { path: vec!["Sounds".into(), name.into()], depth: 0, open }
    }

    fn item(i: usize) -> Row {
        Row::Item { item: Item::Preset(i), depth: 1 }
    }

    /// BR-08 (FX2): ↑ / ↓ step onto folder rows too, so a folder can be
    /// the selection; ← closes an open folder, → opens a closed one, and
    /// neither does anything on an item or a folder already that way.
    #[test]
    fn arrows_step_onto_folders_and_left_right_close_and_open_them() {
        let rows = vec![folder("Leads", true), item(0), item(1), folder("Bass", false)];
        assert_eq!(step(rows.len(), Some(1), false), Some(0), "↑ from the first preset lands on its folder");
        assert_eq!(step(rows.len(), Some(2), true), Some(3), "↓ from the last preset lands on the next folder");
        assert_eq!(step(rows.len(), Some(3), true), None, "↓ stops at the end");
        assert_eq!(step(rows.len(), Some(0), false), None, "↑ stops at the top");
        assert_eq!(step(rows.len(), None, true), Some(0), "↓ with nothing selected: the first row");
        assert_eq!(step(rows.len(), None, false), Some(3), "↑ with nothing selected: the last row");
        assert_eq!(folder_to_toggle(&rows, Some(0), false), Some(0), "← closes the open folder");
        assert_eq!(folder_to_toggle(&rows, Some(0), true), None, "→ on an open folder: nothing");
        assert_eq!(folder_to_toggle(&rows, Some(3), true), Some(3), "→ opens the closed folder");
        assert_eq!(folder_to_toggle(&rows, Some(3), false), None, "← on a closed folder: nothing");
        assert_eq!(folder_to_toggle(&rows, Some(1), false), None, "← on a preset: nothing");
        assert_eq!(folder_to_toggle(&rows, None, true), None);
    }

    /// BR-03 (FX2): the wheel scrolls the pane under the pointer.
    #[test]
    fn the_wheel_scrolls_the_pane_under_the_pointer() {
        assert_eq!(Pane::at(10.0), Pane::Sidebar);
        assert_eq!(Pane::at(SIDEBAR_W - 1.0), Pane::Sidebar);
        assert_eq!(Pane::at(SIDEBAR_W), Pane::List);
        assert_eq!(Pane::at(400.0), Pane::List);
    }

    /// BR-04 (FX2): a list longer than its pane shows a scroll bar whose
    /// thumb tracks the scroll; a list that fits shows none.
    #[test]
    fn the_scroll_bar_shows_only_when_the_list_overflows() {
        assert_eq!(thumb(100.0, 200.0, 0.0), None);
        assert_eq!(thumb(200.0, 200.0, 0.0), None);
        assert_eq!(thumb(400.0, 200.0, 0.0), Some((0.0, 100.0)));
        let (t, h) = thumb(400.0, 200.0, max_scroll(400.0, 200.0)).unwrap();
        assert!((t + h - 200.0).abs() < 0.01, "the thumb ends at the track's end at the last scroll");
        assert_eq!(thumb(100_000.0, 200.0, 0.0).unwrap().1, THUMB_MIN, "a long list keeps a thumb big enough to grab");
        // Dragging the thumb by its free travel scrolls the whole way.
        let (_, h) = thumb(400.0, 200.0, 0.0).unwrap();
        assert_eq!(scroll_for_thumb_drag(400.0, 200.0, 0.0, 200.0 - h), 200.0);
        assert_eq!(scroll_for_thumb_drag(400.0, 200.0, 0.0, -50.0), 0.0);
    }

    /// BR-17 (FX2): dragging the browser's outer edge widens or narrows it,
    /// within its range; a bad saved width gives the default.
    #[test]
    fn the_edge_drag_follows_the_side_and_keeps_the_range() {
        assert_eq!(dragged_width(420.0, 80.0, false), 500.0);
        assert_eq!(dragged_width(420.0, 80.0, true), 340.0, "on the right, the outer edge is the left one");
        assert_eq!(dragged_width(420.0, -900.0, false), BROWSER_W_MIN);
        assert_eq!(dragged_width(420.0, 900.0, false), BROWSER_W_MAX);
        assert_eq!(clamp_width(f32::NAN), BROWSER_W);
        assert_eq!(clamp_width(f32::INFINITY), BROWSER_W);
    }

    #[test]
    fn folders_list_and_search_opens_them() {
        let lib = bank::library();
        let mut rows = Vec::new();
        push_folder(&mut rows, &lib.sounds, &["Sounds".into()], 0, &|k| k == "Sounds/Leads", None);
        // Leads open, its sub-folders closed; the other roles closed.
        assert!(matches!(&rows[0], Row::Folder { path, open: true, .. } if path.last().unwrap() == "Leads"));
        assert!(rows.iter().filter(|r| matches!(r, Row::Folder { depth: 0, .. })).count() == 7);
        assert!(rows.iter().all(|r| !matches!(r, Row::Item { .. })), "items stay in their sub-folders");
        // A search keeps only matches, folders opened.
        let words = vec!["echo".to_string()];
        let keep = |it: &Item| matches!(it, Item::Preset(i) if bank::get(*i).unwrap().matches(&words));
        let mut found = Vec::new();
        push_folder(&mut found, &lib.sounds, &["Sounds".into()], 0, &|_| false, Some(&keep));
        let names: Vec<String> = found.iter().filter_map(|r| if let Row::Item { item: Item::Preset(i), .. } = r { Some(bank::get(*i).unwrap().name.clone()) } else { None }).collect();
        assert!(names.contains(&"Echo Square".to_string()) && names.iter().all(|n| bank::find(n).unwrap().matches(&words)));
        assert!(found.iter().all(|r| !matches!(r, Row::Folder { open: false, .. })));
    }
}

#[cfg(test)]
#[path = "browser_search_tests.rs"]
mod search_tests;
