//! The device chain in the device panel (DC4; VISION.md "The device chain";
//! the device-chain spec's §2 and its ticket 3).
//!
//! What Live does (Live 12 manual ch. 23.1, 23.2): the Device View shows
//! the selected track's devices left to right in signal order: MIDI effects,
//! the instrument, audio effects; Main's view holds audio effects only. A
//! device is added by double-clicking it in the browser (appended to the
//! chain) or by dragging it onto a track or into the Device View (dropped
//! where the pointer is); removed by selecting its title bar and pressing
//! Delete; reordered by dragging its title bar. Its title bar holds the
//! Activator (on/off: off passes the signal through unprocessed). When the
//! chain is wider than the view, the view scrolls sideways.
//!
//! What we do: the same row. Each effect is a card as tall as the
//! instrument, with the instrument's 40 px title bar (the Activator key,
//! the name, "OFF" while switched off) and its body (`views::fx`). The
//! instrument (`DeviceView::instrument`) sits between the MIDI and the audio
//! effects; while the panel shows Main (a click on Main's header) there is
//! no instrument and an empty chain says where to drop. A device's title
//! bar dragged sideways moves it within its own list (a MIDI effect never
//! goes after the instrument: the model can't hold that, `devices`). Every
//! add, remove, move and switch is one undo step (`devices::events`); a
//! knob dragged is one step at the drag's end. A horizontal scroll bar
//! shows under the boxes when the chain is wider than the panel; the wheel
//! (or a sideways swipe) scrolls it where it isn't over a control. Ours:
//! the "OFF" word (state in words, not colour alone), the hint on Main's
//! empty chain, a value under every knob.
//!
//! The chain view is one custom-drawn view (the effect cards, each cached
//! as an image keyed by what it shows) with the instrument as its only
//! child, placed at its x in the row.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use vizia::prelude::*;
use vizia::vg;

use super::fx;
use super::gfx::{self, Face};
use crate::automation::AutoOwner;
use crate::devices::events::DeviceEvent;
use crate::devices::{Device, Kind, Unit};
use crate::state::Arrangement;
use crate::theme::tokens::*;
use crate::{AppEvent, Signals};

#[cfg(test)]
#[path = "chain_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "chain_app_tests.rs"]
mod app_tests;
#[cfg(test)]
#[path = "chain_fix_tests.rs"]
mod fix_tests;

/// Between two boxes in the row (the panel's own gap).
pub const GAP: f32 = SP_3;
/// The scroll bar: in the boxes' bottom margin (under their sections, which
/// end 12 px above the boxes' bottom), so it shows at every window height
/// (the panel's own padding goes in short windows). Its band (where a press
/// takes it), the bar's height and its top, from the view's top.
pub const BAR_BAND: f32 = SP_3;
pub const BAR_H: f32 = SP_1;
pub const BAR_TOP: f32 = DEVICE_H - SP_2;
/// The chain view's height: the boxes'.
pub const CHAIN_H: f32 = DEVICE_H;
/// The Activator key in the title bar (x, y, size), and where the name starts.
pub const ACT: (f32, f32, f32) = (SP_3, SP_3, SP_4);
pub const NAME_X: f32 = 36.0;
/// Main's empty chain: the hint box's width.
pub const HINT_W: f32 = 240.0;
/// Pixels of pointer travel before a press on a title bar becomes a move.
const DRAG_START: f32 = SP_1;
/// A stepped control: pixels per step (the instrument's knobs: 4; Shift 12).
const STEP_PX: f32 = 4.0;
const STEP_PX_FINE: f32 = 12.0;
/// A smooth knob: pixels for its whole travel (Shift: five times finer).
const TRAVEL_PX: f32 = 200.0;
const TRAVEL_PX_FINE: f32 = 1000.0;
/// A wheel line scrolls the chain this far.
const WHEEL_PX: f32 = 48.0;
/// The shadow room around a card's cached image (the instrument's).
const SHADOW_PAD: f32 = 16.0;

// ───────────────────────────── whose chain ─────────────────────────────

thread_local! {
    /// The panel shows Main's chain (a click on Main's header).
    static MAIN: Cell<Option<Signal<bool>>> = const { Cell::new(None) };
    /// The selection when Main was clicked: a new selection (a track, a
    /// clip) shows that track again.
    static MAIN_KEY: Cell<u64> = const { Cell::new(0) };
    /// The chain as last drawn, for the browser's drops (cleared when the
    /// view that drew it goes: DCF2, review F1).
    static GEOM: RefCell<Option<Geom>> = const { RefCell::new(None) };
    /// Numbers each chain view, so a view going clears only its own `GEOM`.
    static SERIAL: Cell<u64> = const { Cell::new(0) };
}

/// Whether the device panel is on screen: the inspector open, the piano
/// roll not, and not the mixer view without its Detail View (`lib.rs`'s
/// bottom pane). A drop tests this as well as the place drawn last.
pub fn panel_showing(s: &Signals) -> bool {
    s.inspector.get_untracked() && !s.piano_open.get_untracked() && !(s.view_mixer.get_untracked() && !s.mixer_detail.get_untracked())
}

/// Whether the device panel shows Main (a signal views can bind).
pub fn main_signal() -> Signal<bool> {
    MAIN.with(|c| {
        c.get().unwrap_or_else(|| {
            let s = Signal::new(false);
            c.set(Some(s));
            s
        })
    })
}

/// Whether the device panel shows Main's chain now.
pub fn main_shown() -> bool {
    main_signal().get_untracked()
}

/// The selection's fingerprint: the selected clips, tracks and the panel's
/// track.
fn selection_key(s: &Signals) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.arrangement.with_untracked(|a| {
        let mut clips = a.selection.clone();
        clips.sort_unstable();
        (clips, a.track_sel.clone()).hash(&mut h);
    });
    s.lane_sel.get_untracked().hash(&mut h);
    h.finish()
}

/// Main's header was clicked: the panel shows Main's chain until the
/// selection changes (Live: selecting Main shows its devices, 23.1).
pub fn show_main(s: &Signals) {
    MAIN_KEY.with(|k| k.set(selection_key(s)));
    main_signal().set_if_changed(true);
}

/// Back to the selected track's chain when the selection changed since Main
/// was clicked.
fn follow_selection(s: &Signals) {
    if main_shown() && MAIN_KEY.with(|k| k.get()) != selection_key(s) {
        main_signal().set_if_changed(false);
    }
}

/// Whose chain the panel shows: Main's, or the panel's track's.
pub fn owner_shown(s: &Signals) -> Option<AutoOwner> {
    if main_shown() {
        return Some(AutoOwner::Main);
    }
    let lane = s.lane_sel.get_untracked();
    s.arrangement.with_untracked(|a| a.lanes.get(lane).map(|l| AutoOwner::Track(l.id)))
}

/// Track `t`'s lane and device `id`'s place in its chain (signal order, as
/// the checker counts: DC8's `Place::Device`).
fn device_place(s: &Signals, owner: AutoOwner, id: u32) -> Option<(usize, usize)> {
    let AutoOwner::Track(t) = owner else { return None };
    s.arrangement.with_untracked(|a| {
        let lane = a.lanes.iter().position(|l| l.id == t)?;
        Some((lane, a.lanes[lane].devices.iter().position(|d| d.id == id)?))
    })
}

/// Whether device `id` of `owner`'s chain carries a checker mark, drawn on
/// its title bar (device-chain spec §5; DC8's `device_at_marked`). Never on
/// the Studio side, which shows no marks (as the track headers), nor on
/// Main, whose devices are Info, not marks (K-10).
pub fn device_marked(s: &Signals, owner: AutoOwner, id: u32) -> bool {
    super::chrome::marks_shown(s) && device_place(s, owner, id).is_some_and(|(l, p)| s.checked.with_untracked(|c| c.device_at_marked(l, p)))
}

/// What the mark on device `id` says (DC8's `device_marks`, in report
/// order); empty without a mark.
pub fn device_mark_words(s: &Signals, owner: AutoOwner, id: u32) -> Vec<String> {
    if !device_marked(s, owner, id) {
        return Vec::new();
    }
    let Some((l, p)) = device_place(s, owner, id) else { return Vec::new() };
    s.checked.with_untracked(|c| c.device_marks(l, p).map(|f| f.message.clone()).collect())
}

/// The status line for a MIDI effect that can't go on Main.
pub fn midi_on_main_words(k: Kind) -> String {
    format!("Main takes audio effects only: put {} on a track (a MIDI effect plays before the track's instrument)", k.name())
}

/// Adds a device to `owner`'s chain at `at` (`None`: the end of its list),
/// or says why it can't go there.
pub fn add(cx: &mut EventContext, owner: AutoOwner, k: Kind, at: Option<usize>) {
    if owner == AutoOwner::Main && k.is_midi() {
        cx.emit(AppEvent::Status(midi_on_main_words(k)));
        return;
    }
    cx.emit(AppEvent::Device(DeviceEvent::Add { owner, kind: k, at }));
}

/// The browser's double-click: onto the chain the panel shows (Live 23.2:
/// the selected track's, appended).
pub fn add_to_shown(cx: &mut EventContext, s: &Signals, k: Kind) {
    match owner_shown(s) {
        Some(owner) => add(cx, owner, k, None),
        None => cx.emit(AppEvent::Status(format!("Select a track to add {} to its device chain", k.name()))),
    }
}

/// The browser's drop of device `k`: into the chain under the pointer, onto
/// Main, or onto a track (whose chain the panel then shows, as Live selects
/// the track a device lands on).
pub fn drop_device(cx: &mut EventContext, s: &Signals, k: Kind, d: &super::browser::PresetDrag, lane: Option<usize>) {
    if let Some((owner, at)) = d.chain {
        add(cx, owner, k, Some(at));
    } else if d.main {
        add(cx, AutoOwner::Main, k, None);
        if !k.is_midi() {
            show_main(s);
        }
    } else if let Some(lane) = lane {
        let Some(id) = s.arrangement.with_untracked(|a| a.lanes.get(lane).map(|l| l.id)) else { return };
        add(cx, AutoOwner::Track(id), k, None);
        cx.emit(AppEvent::SelectTrack(lane, crate::edit::TrackPick::Only));
        cx.emit(AppEvent::ShowDevice);
    }
}

// ───────────────────────────── the row's geometry ─────────────────────────────

/// One effect's place in the row (logical px from the row's start).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    pub id: u32,
    pub kind: Kind,
    pub x: f32,
    pub w: f32,
}

/// The row: the MIDI effects, the instrument (a track's chain), the audio
/// effects; its whole width.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub owner: AutoOwner,
    pub midi: Vec<Slot>,
    pub inst: Option<(f32, f32)>,
    pub audio: Vec<Slot>,
    pub width: f32,
}

impl Row {
    /// Lays out `owner`'s chain.
    pub fn of(a: &Arrangement, owner: AutoOwner) -> Option<Row> {
        let chain = a.chain(owner)?;
        let mut x = 0.0;
        let mut place = |list: &[Device]| -> Vec<Slot> {
            list.iter()
                .map(|d| {
                    let w = fx::layout(d.kind).width();
                    let sl = Slot { id: d.id, kind: d.kind, x, w };
                    x += w + GAP;
                    sl
                })
                .collect()
        };
        let midi = place(&chain.midi);
        let inst = matches!(owner, AutoOwner::Track(_)).then(|| {
            let r = (x, DEVICE_W);
            x += DEVICE_W + GAP;
            r
        });
        let audio = {
            let mut x2 = x;
            let v: Vec<Slot> = chain
                .audio
                .iter()
                .map(|d| {
                    let w = fx::layout(d.kind).width();
                    let sl = Slot { id: d.id, kind: d.kind, x: x2, w };
                    x2 += w + GAP;
                    sl
                })
                .collect();
            x = x2;
            v
        };
        // Main's empty chain: the hint box takes the place of the devices.
        let width = if midi.is_empty() && inst.is_none() && audio.is_empty() { HINT_W } else { (x - GAP).max(0.0) };
        Some(Row { owner, midi, inst, audio, width })
    }

    pub fn slots(&self) -> impl Iterator<Item = &Slot> {
        self.midi.iter().chain(self.audio.iter())
    }

    pub fn slot(&self, id: u32) -> Option<&Slot> {
        self.slots().find(|s| s.id == id)
    }

    fn list(&self, midi: bool) -> &[Slot] {
        if midi {
            &self.midi
        } else {
            &self.audio
        }
    }

    /// Where a device of this kind lands for a pointer at row x: its place
    /// in its own list (before the first card whose middle is right of x).
    /// `skip`: a device being moved (not counted).
    pub fn insert_at(&self, midi: bool, x: f32, skip: Option<u32>) -> usize {
        self.list(midi).iter().filter(|s| Some(s.id) != skip).take_while(|s| s.x + s.w * 0.5 <= x).count()
    }

    /// The row x of the insertion line for place `at` of a list (`skip` as
    /// in [`Row::insert_at`]): in the gap before that card, or after the
    /// list's last one (after the instrument for the first audio effect,
    /// before it for the last MIDI effect).
    pub fn gap_x(&self, midi: bool, at: usize, skip: Option<u32>) -> f32 {
        let list: Vec<&Slot> = self.list(midi).iter().filter(|s| Some(s.id) != skip).collect();
        if let Some(s) = list.get(at) {
            return (s.x - GAP * 0.5).max(1.0);
        }
        // After the list's last card, or where the list starts: the row's
        // start for the first MIDI effect, after the instrument for the
        // first audio effect (Main: the row's start).
        let end = match (list.last(), midi, self.inst) {
            (Some(s), _, _) => s.x + s.w,
            (None, false, Some((x, w))) => x + w,
            _ => return 1.0,
        };
        end + GAP * 0.5
    }
}

/// The chain as last drawn, for drops (physical px).
#[derive(Clone, Debug)]
struct Geom {
    /// The view that drew it (`ChainView::serial`).
    view: u64,
    bounds: BoundingBox,
    scale: f32,
    scroll: f32,
    row: Row,
}

/// The browser asks: a device of kind `k` dropped at window (`x`, `y`)
/// (physical px) lands in which chain, at which place of its list?
/// Only while the panel shows: the place it was last drawn at is no drop
/// target once it has closed (review F1).
pub fn drop_at(s: &Signals, x: f32, y: f32, k: Kind) -> Option<(AutoOwner, usize)> {
    if !panel_showing(s) {
        return None;
    }
    GEOM.with(|g| {
        let g = g.borrow();
        let g = g.as_ref()?;
        let b = g.bounds;
        let inside = x >= b.x && x < b.x + b.w && y >= b.y && y < b.y + DEVICE_H * g.scale;
        inside.then(|| (g.row.owner, g.row.insert_at(k.is_midi(), (x - b.x) / g.scale + g.scroll, None)))
    })
}

/// What is under the pointer in the chain view.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hit {
    None,
    Activator(u32),
    Title(u32),
    Param(u32, usize),
    Body(u32),
    Bar,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    /// A control held: its value and place when pressed (`moved`: it has
    /// changed since, so a release is no click).
    Param { id: u32, param: usize, y0: f32, v0: f32, n0: f32, moved: bool },
    /// A title bar held: `moving` once past [`DRAG_START`].
    Move { id: u32, x0: f32, moving: bool, at: usize },
    /// The scroll bar's thumb.
    Bar { x0: f32, scroll0: f32 },
}

pub struct ChainView {
    s: Signals,
    serial: u64,
    scroll: f32,
    /// The instrument's x in the view (logical px).
    inst_left: Signal<f32>,
    /// Whether the view clips its content (only while it overflows).
    clip: Signal<bool>,
    /// The scroll bar's thumb (view x, width, lit), drawn over the boxes by
    /// [`ChainBar`]; `None` while the row fits.
    bar: Signal<Option<(f32, f32, bool)>>,
    view_w: Cell<f32>,
    hover: Hit,
    drag: Option<Drag>,
    /// The device whose title bar was clicked: Delete removes it.
    selected: Option<(AutoOwner, u32)>,
    /// The control the last press landed on: ↑ ↓ step it, Delete resets it.
    pressed: Option<(AutoOwner, u32, usize)>,
    wheel: crate::input::WheelSteps,
    /// The devices shown last (to scroll a new one into view).
    shown: (Option<AutoOwner>, Vec<u32>),
    cache: RefCell<HashMap<(AutoOwner, u32), (u64, vg::Image)>>,
    reported: RefCell<String>,
    said: String,
}

impl ChainView {
    pub fn new(cx: &mut Context, s: Signals) -> Handle<'_, Self> {
        let main = main_signal();
        // Main stays shown while the selection is the one it was clicked
        // with: a click on Main's header that closes the piano roll builds
        // this view anew and must still show Main (review F2).
        follow_selection(&s);
        let serial = SERIAL.with(|c| {
            c.set(c.get() + 1);
            c.get()
        });
        let inst_left = Signal::new(0.0f32);
        let clip = Signal::new(false);
        let bar = Signal::new(None);
        Self {
            s,
            serial,
            scroll: 0.0,
            inst_left,
            clip,
            bar,
            view_w: Cell::new(0.0),
            hover: Hit::None,
            drag: None,
            selected: None,
            pressed: None,
            wheel: Default::default(),
            shown: (None, Vec::new()),
            cache: RefCell::new(HashMap::new()),
            reported: RefCell::new(String::new()),
            said: String::new(),
        }
        .build(cx, move |cx| {
            super::device::DeviceView::instrument(cx, s)
                .position_type(PositionType::Absolute)
                .left(inst_left.map(|x| Pixels(*x)))
                .top(Pixels(0.0))
                .display(main.map(|m| if *m { Display::None } else { Display::Flex }));
            // Over the boxes (drawn after them), only while the row overflows.
            ChainBar { bar }
                .build(cx, |_| {})
                .position_type(PositionType::Absolute)
                .top(Pixels(DEVICE_H - BAR_BAND))
                .height(Pixels(BAR_BAND))
                .width(Stretch(1.0))
                .display(bar.map(|b| if b.is_some() { Display::Flex } else { Display::None }))
                .bind(bar, |mut h| h.needs_redraw());
        })
        .class("device-chain")
        .width(Stretch(1.0))
        .height(Pixels(CHAIN_H))
        .overflow(clip.map(|c| if *c { Overflow::Hidden } else { Overflow::Visible }))
        .bind(s.arrangement, move |h| {
            follow_selection(&s);
            h.modify(|v: &mut ChainView| v.sync()).needs_redraw();
        })
        .bind(s.lane_sel, move |h| {
            follow_selection(&s);
            h.modify(|v: &mut ChainView| v.sync()).needs_redraw();
        })
        .bind(main, |h| {
            h.modify(|v: &mut ChainView| {
                v.scroll = 0.0;
                v.selected = None;
                v.pressed = None;
                v.sync();
            })
            .needs_redraw();
        })
        .bind(s.drag_preset, |mut h| h.needs_redraw())
        // The checker's device marks (review F7).
        .bind(s.checked, |mut h| h.needs_redraw())
        .bind(s.side, |mut h| h.needs_redraw())
    }

    fn row(&self) -> Option<Row> {
        let owner = owner_shown(&self.s)?;
        self.s.arrangement.with_untracked(|a| Row::of(a, owner))
    }

    /// How far the row scrolls. A track with no effects never scrolls: its
    /// instrument stays exactly as it was before the chain (cut by the
    /// window when it is narrower, as before).
    fn max_scroll(&self, row: &Row) -> f32 {
        if row.slots().next().is_none() {
            return 0.0;
        }
        (row.width - self.view_w.get()).max(0.0)
    }

    /// After a change: the scroll kept in range (a new device scrolled into
    /// view), the instrument placed, and clipping on only while the row
    /// overflows.
    fn sync(&mut self) {
        let row = self.row();
        let ids: Vec<u32> = row.as_ref().map_or(Vec::new(), |r| r.slots().map(|s| s.id).collect());
        let owner = row.as_ref().map(|r| r.owner);
        if let Some(r) = &row {
            if self.shown.0 == owner && self.view_w.get() > 0.0 {
                if let Some(new) = ids.iter().find(|id| !self.shown.1.contains(id)).and_then(|id| r.slot(*id)) {
                    let vw = self.view_w.get();
                    if new.x < self.scroll {
                        self.scroll = new.x;
                    } else if new.x + new.w > self.scroll + vw {
                        self.scroll = new.x + new.w - vw;
                    }
                }
            }
            self.scroll = self.scroll.clamp(0.0, self.max_scroll(r)).round();
        } else {
            self.scroll = 0.0;
        }
        if self.selected.is_some_and(|(o, id)| Some(o) != owner || !ids.contains(&id)) {
            self.selected = None;
        }
        if self.pressed.is_some_and(|(o, id, _)| Some(o) != owner || !ids.contains(&id)) {
            self.pressed = None;
        }
        self.shown = (owner, ids);
        let inst = row.as_ref().and_then(|r| r.inst).map_or(0.0, |(x, _)| x);
        self.inst_left.set_if_changed(inst - self.scroll);
        let over = row.as_ref().is_some_and(|r| self.max_scroll(r) > 0.0);
        self.clip.set_if_changed(over || self.scroll > 0.0);
        self.push_bar(row.as_ref());
    }

    /// The thumb as [`ChainBar`] draws it.
    fn push_bar(&self, row: Option<&Row>) {
        let lit = self.hover == Hit::Bar || matches!(self.drag, Some(Drag::Bar { .. }));
        self.bar.set_if_changed(row.and_then(|r| self.thumb(r)).map(|(x, w)| (x, w, lit)));
    }

    fn local(cx: &EventContext) -> (f32, f32) {
        let b = cx.bounds();
        let s = cx.scale_factor();
        ((cx.mouse().cursor_x - b.x) / s, (cx.mouse().cursor_y - b.y) / s)
    }

    fn device(&self, owner: AutoOwner, id: u32) -> Option<Device> {
        self.s.arrangement.with_untracked(|a| a.chain(owner).and_then(|c| c.get(id)).copied())
    }

    /// The scroll bar's thumb (view x, width), when the row overflows.
    fn thumb(&self, row: &Row) -> Option<(f32, f32)> {
        let vw = self.view_w.get();
        if row.width <= vw + 0.5 || vw <= 0.0 || self.max_scroll(row) <= 0.0 {
            return None;
        }
        let w = (vw * vw / row.width).max(SP_5);
        let x = (vw - w) * (self.scroll / self.max_scroll(row).max(1.0));
        Some((x, w))
    }

    fn hit(&self, row: &Row, p: (f32, f32)) -> Hit {
        if p.1 >= DEVICE_H - BAR_BAND && p.1 < DEVICE_H && self.thumb(row).is_some() {
            return Hit::Bar;
        }
        if p.1 >= DEVICE_H {
            return Hit::None;
        }
        let x = p.0 + self.scroll;
        for sl in row.slots() {
            if x < sl.x || x >= sl.x + sl.w || p.1 < 0.0 {
                continue;
            }
            let lx = x - sl.x;
            if p.1 < fx::HEADER_H {
                let (ax, ay, aw) = ACT;
                let slop = SP_1;
                if lx >= ax - slop && lx < ax + aw + slop && p.1 >= ay - slop && p.1 < ay + aw + slop {
                    return Hit::Activator(sl.id);
                }
                return Hit::Title(sl.id);
            }
            let lay = fx::layout(sl.kind);
            return match lay.cell_at(lx, p.1) {
                Some(c) => Hit::Param(sl.id, c.param),
                None => Hit::Body(sl.id),
            };
        }
        Hit::None
    }

    fn help(&self, owner: AutoOwner, h: Hit) -> String {
        let dev = |id| self.device(owner, id);
        match h {
            Hit::Activator(id) => dev(id).map_or(String::new(), |d| self.help_of(&d)),
            Hit::Title(id) | Hit::Body(id) => dev(id).map_or(String::new(), |d| {
                let what = if d.kind.is_midi() { "a MIDI effect: it changes the notes before the instrument plays them" } else { "an audio effect: it changes the sound after the instrument" };
                let line = format!("{}: {what} · click to select it, Delete removes it · drag its title bar to move it", d.kind.name());
                // The mark first, in the checker's words (as a track
                // header's mark, AR-90).
                let words = device_mark_words(&self.s, owner, id);
                if words.is_empty() { line } else { format!("{} · {line}", crate::help_words::track_warning(&words)) }
            }),
            Hit::Param(id, i) => dev(id).and_then(|d| d.kind.params().get(i).map(|p| fx::help(d.kind, p, d.values[i]))).unwrap_or_default(),
            Hit::Bar => "Drag to scroll the device chain (or use the wheel over the chain)".into(),
            Hit::None if owner == AutoOwner::Main => "Main's device chain: drag audio effects here from the browser's Audio Effects".into(),
            Hit::None => String::new(),
        }
    }

    fn say(&mut self, cx: &mut EventContext, t: String) {
        self.said = t.clone();
        cx.emit(AppEvent::HoverHelp(t));
    }

    fn set_param(cx: &mut EventContext, owner: AutoOwner, id: u32, param: usize, value: f32) {
        cx.emit(AppEvent::Device(DeviceEvent::SetParam { owner, id, param, value }));
    }

    /// The Activator: on to off or back (one undo step), said in words.
    fn toggle_on(&mut self, cx: &mut EventContext, owner: AutoOwner, id: u32) {
        if let Some(d) = self.device(owner, id) {
            cx.emit(AppEvent::Device(DeviceEvent::SetOn { owner, id, on: !d.on }));
            let t = format!("{} {}", d.kind.name(), if d.on { "off: the sound passes through it unchanged" } else { "on" });
            cx.emit(AppEvent::Status(t));
            // The hover line follows the new state.
            let now = Device { on: !d.on, ..d };
            let line = self.help_of(&now);
            self.say(cx, line);
        }
    }

    /// The Activator's hover line for a device as it is.
    fn help_of(&self, d: &Device) -> String {
        if d.on {
            format!("{} is on: click to switch it off (the sound passes through it unchanged)", d.kind.name())
        } else {
            format!("{} is off: the sound passes through it unchanged · click to switch it on", d.kind.name())
        }
    }

    /// A click on a switch (on / off) or a choice (the next option; Shift:
    /// the one before).
    fn flip(&mut self, cx: &mut EventContext, owner: AutoOwner, id: u32, param: usize) {
        let Some(d) = self.device(owner, id) else { return };
        let Some(pm) = d.kind.params().get(param).copied() else { return };
        let v = d.values[param];
        let v = match pm.unit {
            Unit::Switch => if v >= 0.5 { 0.0 } else { 1.0 },
            Unit::Choice(o) => {
                let n = o.len().max(1) as f32;
                (v + if cx.modifiers().shift() { n - 1.0 } else { 1.0 }) % n
            }
            _ => return,
        };
        Self::set_param(cx, owner, id, param, v);
        self.say(cx, fx::help(d.kind, &pm, v));
    }

    /// The row's content x of a view x.
    fn content_x(&self, x: f32) -> f32 {
        x + self.scroll
    }

    fn set_scroll(&mut self, row: &Row, v: f32) {
        let v = v.clamp(0.0, self.max_scroll(row)).round();
        if v != self.scroll {
            self.scroll = v;
            self.sync();
        }
    }
}

/// The view goes (the panel closed, the piano roll opened): the place it
/// drew is no drop target any more (review F1).
impl Drop for ChainView {
    fn drop(&mut self) {
        GEOM.with(|g| {
            let mut g = g.borrow_mut();
            if g.as_ref().is_some_and(|g| g.view == self.serial) {
                *g = None;
            }
        });
    }
}

impl View for ChainView {
    fn element(&self) -> Option<&'static str> {
        Some("device-chain")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        let Some(row) = self.row() else { return };
        let owner = row.owner;
        event.map(|we, meta| match we {
            WindowEvent::GeometryChanged(_) => {
                self.view_w.set(cx.bounds().w / cx.scale_factor());
                self.sync();
            }
            WindowEvent::MouseMove(..) => {
                let p = Self::local(cx);
                match self.drag {
                    Some(Drag::Param { id, param, y0, v0, n0, moved }) => {
                        let Some(d) = self.device(owner, id) else { return };
                        let Some(pm) = d.kind.params().get(param).copied() else { return };
                        if matches!(pm.unit, Unit::Switch) {
                            return;
                        }
                        let fine = cx.modifiers().shift();
                        let dy = y0 - p.1;
                        let v = if fx::steps(&pm).is_some() {
                            let px = if fine { STEP_PX_FINE } else { STEP_PX };
                            pm.clamp(v0 + (dy / px).round() * pm.step)
                        } else {
                            fx::from_norm(&pm, n0 + dy / if fine { TRAVEL_PX_FINE } else { TRAVEL_PX })
                        };
                        if v != d.values[param] {
                            Self::set_param(cx, owner, id, param, v);
                        }
                        if !moved && dy.abs() >= 1.0 {
                            self.drag = Some(Drag::Param { id, param, y0, v0, n0, moved: true });
                        }
                        self.say(cx, fx::help(d.kind, &pm, v));
                    }
                    Some(Drag::Move { id, x0, moving, .. }) => {
                        let moving = moving || (p.0 - x0).abs() > DRAG_START;
                        let midi = row.slot(id).is_some_and(|s| s.kind.is_midi());
                        let at = row.insert_at(midi, self.content_x(p.0), Some(id));
                        self.drag = Some(Drag::Move { id, x0, moving, at });
                        if moving {
                            cx.needs_redraw();
                        }
                    }
                    Some(Drag::Bar { x0, scroll0 }) => {
                        if let Some((_, w)) = self.thumb(&row) {
                            let room = (self.view_w.get() - w).max(1.0);
                            let v = scroll0 + (p.0 - x0) * self.max_scroll(&row) / room;
                            self.set_scroll(&row, v);
                            self.push_bar(Some(&row));
                            cx.needs_redraw();
                        }
                    }
                    None => {
                        // Over the instrument (the child) it speaks for itself.
                        let own = cx.hovered() == cx.current() || self.hit(&row, p) == Hit::Bar;
                        let h = if own { self.hit(&row, p) } else { Hit::None };
                        if h != self.hover || (!own && !self.said.is_empty()) {
                            self.hover = h;
                            self.push_bar(Some(&row));
                            let t = if own { self.help(owner, h) } else { String::new() };
                            if t.is_empty() {
                                if !self.said.is_empty() {
                                    cx.emit(AppEvent::HoverHelpEnd(std::mem::take(&mut self.said)));
                                }
                            } else {
                                self.say(cx, t);
                            }
                            cx.needs_redraw();
                        }
                    }
                }
            }
            WindowEvent::MouseLeave => {
                if self.drag.is_none() && self.hover != Hit::None {
                    self.hover = Hit::None;
                    cx.emit(AppEvent::HoverHelpEnd(std::mem::take(&mut self.said)));
                    cx.needs_redraw();
                }
            }
            WindowEvent::MouseDown(MouseButton::Left) => {
                let p = Self::local(cx);
                let h = self.hit(&row, p);
                self.pressed = None;
                match h {
                    Hit::Activator(id) => {
                        self.toggle_on(cx, owner, id);
                        self.selected = Some((owner, id));
                        cx.focus();
                    }
                    Hit::Title(id) => {
                        self.selected = Some((owner, id));
                        let midi = row.slot(id).is_some_and(|s| s.kind.is_midi());
                        let at = row.insert_at(midi, self.content_x(p.0), Some(id));
                        self.drag = Some(Drag::Move { id, x0: p.0, moving: false, at });
                        cx.capture();
                        cx.focus();
                    }
                    Hit::Body(id) => {
                        self.selected = Some((owner, id));
                        cx.focus();
                    }
                    Hit::Param(id, param) => {
                        self.selected = Some((owner, id));
                        self.pressed = Some((owner, id, param));
                        cx.focus();
                        if let Some(d) = self.device(owner, id) {
                            if let Some(pm) = d.kind.params().get(param) {
                                let v = d.values[param];
                                if matches!(pm.unit, Unit::Switch) {
                                    self.flip(cx, owner, id, param);
                                } else {
                                    self.drag = Some(Drag::Param { id, param, y0: p.1, v0: v, n0: fx::to_norm(pm, v), moved: false });
                                    cx.capture();
                                    cx.emit(AppEvent::GestureBegin);
                                }
                            }
                        }
                    }
                    Hit::Bar => {
                        if let Some((tx, tw)) = self.thumb(&row) {
                            if p.0 < tx || p.0 >= tx + tw {
                                // A click beside the thumb pages toward it.
                                let page = self.view_w.get() * if p.0 < tx { -1.0 } else { 1.0 };
                                self.set_scroll(&row, self.scroll + page);
                            }
                            self.drag = Some(Drag::Bar { x0: p.0, scroll0: self.scroll });
                            self.push_bar(Some(&row));
                            cx.capture();
                        }
                    }
                    Hit::None => self.selected = None,
                }
                cx.needs_redraw();
                meta.consume();
            }
            WindowEvent::MouseUp(MouseButton::Left) => {
                match self.drag.take() {
                    Some(Drag::Param { id, param, moved, .. }) => {
                        // A click on a choice: the next option (Shift: the one before).
                        if !moved {
                            self.flip(cx, owner, id, param);
                        }
                        cx.release();
                        cx.emit(AppEvent::GestureEnd);
                    }
                    Some(Drag::Move { id, moving, at, .. }) => {
                        cx.release();
                        if moving {
                            cx.emit(AppEvent::Device(DeviceEvent::Move { from: owner, id, to: owner, at }));
                        }
                    }
                    Some(Drag::Bar { .. }) => {
                        cx.release();
                        self.push_bar(Some(&row));
                    }
                    None => {}
                }
                cx.needs_redraw();
            }
            // The toolkit turns a quick second press into a double-click (no
            // press): on the Activator, a switch or a choice it is one more
            // click; on a knob, its default.
            WindowEvent::MouseDoubleClick(MouseButton::Left) => {
                match self.hit(&row, Self::local(cx)) {
                    Hit::Activator(id) => self.toggle_on(cx, owner, id),
                    Hit::Param(id, param) => {
                        if let Some(d) = self.device(owner, id) {
                            if let Some(pm) = d.kind.params().get(param) {
                                if matches!(pm.unit, Unit::Switch | Unit::Choice(_)) {
                                    self.flip(cx, owner, id, param);
                                } else {
                                    Self::set_param(cx, owner, id, param, pm.default);
                                    self.say(cx, fx::help(d.kind, pm, pm.default));
                                }
                            }
                        }
                    }
                    _ => {}
                }
                meta.consume();
            }
            WindowEvent::FocusOut => {
                self.pressed = None;
                self.selected = None;
                cx.needs_redraw();
            }
            WindowEvent::KeyDown(code, key) if !self.s.menu_open() => {
                let m = *cx.modifiers();
                let reset = super::chrome::reset_key(*code, key.as_ref(), &m);
                if let Some((o, id, param)) = self.pressed.filter(|p| p.0 == owner) {
                    let Some(d) = self.device(o, id) else { return };
                    let Some(pm) = d.kind.params().get(param).copied() else { return };
                    let plain = !crate::input::command(&m) && !m.alt();
                    let v = if reset {
                        Some(pm.default)
                    } else if plain && matches!(code, Code::ArrowUp | Code::ArrowDown) {
                        let dir = if *code == Code::ArrowUp { 1 } else { -1 };
                        let n = if m.shift() { 10 } else { 1 };
                        Some((0..n).fold(d.values[param], |v, _| fx::nudge(&pm, v, dir)))
                    } else {
                        None
                    };
                    if let Some(v) = v {
                        Self::set_param(cx, o, id, param, v);
                        self.say(cx, fx::help(d.kind, &pm, v));
                        meta.consume();
                    }
                } else if let Some((o, id)) = self.selected.filter(|s| s.0 == owner) {
                    // Live 23.2: a selected device's title bar, then Delete.
                    if reset {
                        if let Some(d) = self.device(o, id) {
                            cx.emit(AppEvent::Device(DeviceEvent::Remove { owner: o, id }));
                            cx.emit(AppEvent::Status(format!("{} removed (Undo puts it back)", d.kind.name())));
                        }
                        self.selected = None;
                        meta.consume();
                    }
                }
            }
            WindowEvent::MouseScroll(..) | WindowEvent::MouseScrollPixels(..) => {
                let p = Self::local(cx);
                if let Hit::Param(id, param) = self.hit(&row, p) {
                    if let Some(d) = self.device(owner, id) {
                        if let Some(pm) = d.kind.params().get(param).copied() {
                            let steps = self.wheel.steps(crate::input::lines(we).1);
                            if steps != 0 {
                                let v = (0..steps.unsigned_abs()).fold(d.values[param], |v, _| fx::nudge(&pm, v, steps.signum()));
                                Self::set_param(cx, owner, id, param, v);
                                self.say(cx, fx::help(d.kind, &pm, v));
                            }
                        }
                    }
                    meta.consume();
                    return;
                }
                // Elsewhere the wheel scrolls the chain (sideways first).
                if let Some(sc) = crate::input::Scroll::of(we, cx.scale_factor()) {
                    let (dx, dy) = sc.content((WHEEL_PX, WHEEL_PX));
                    let d = if dx.abs() > dy.abs() { dx } else { dy };
                    if self.max_scroll(&row) > 0.0 && d != 0.0 {
                        self.set_scroll(&row, self.scroll - d);
                        cx.needs_redraw();
                        meta.consume();
                    }
                }
            }
            _ => {}
        });
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        let b = cx.bounds();
        let s = cx.scale_factor();
        self.view_w.set(b.w / s);
        let Some(row) = self.row() else {
            GEOM.with(|g| *g.borrow_mut() = None);
            return;
        };
        GEOM.with(|g| *g.borrow_mut() = Some(Geom { view: self.serial, bounds: b, scale: s, scroll: self.scroll, row: row.clone() }));
        let dev = crate::dev::enabled();
        let chain = self.s.arrangement.with_untracked(|a| a.chain(row.owner).cloned()).unwrap_or_default();
        if dev {
            let names: Vec<String> = chain.iter().map(|d| format!("{}{}#{}", d.kind.name(), if d.on { "" } else { "(off)" }, d.id)).collect();
            let cards: Vec<String> = row.slots().map(|sl| format!("{}@{:.0}", sl.id, b.x + (sl.x - self.scroll) * s)).collect();
            let line = format!("dev: chain {:?} [{}] cards [{}] y {:.0} scroll {:.0}", row.owner, names.join(", "), cards.join(" "), b.y, self.scroll);
            if *self.reported.borrow() != line {
                eprintln!("{line}");
                *self.reported.borrow_mut() = line;
            }
        }
        canvas.save();
        canvas.clip_rect(vg::Rect::from_xywh(b.x, b.y - SHADOW_PAD * s, b.w, b.h + 2.0 * SHADOW_PAD * s), vg::ClipOp::Intersect, true);
        let vx = |x: f32| b.x + (x - self.scroll) * s;
        // Main's empty chain: where to drop.
        if row.owner == AutoOwner::Main && chain.is_empty() {
            let r = vg::Rect::from_xywh(vx(0.0), b.y, HINT_W * s, DEVICE_H * s);
            let rr = gfx::rrect(r, RADIUS_PANEL * s);
            let lit = self.s.drag_preset.with_untracked(|d| d.is_some_and(|d| matches!(d.chain, Some((AutoOwner::Main, _)))));
            canvas.draw_rrect(rr, &gfx::fill(Rgba::black(0.18)));
            gfx::ring(canvas, &rr, gfx::hairline(s), &gfx::fill(if lit { NEUTRAL_HI } else { Rgba::hex(0x2A2A2A) }));
            let f = gfx::font(Face::SemiBold, 12.0 * s);
            for (k, t) in ["Drop audio effects here", "(the browser's Audio Effects)"].iter().enumerate() {
                let tw = gfx::text_width(&f, t);
                let cy = r.center_y() + (k as f32 * 2.0 - 1.0) * 10.0 * s;
                gfx::draw_text(canvas, t, (r.center_x() - tw * 0.5).round(), gfx::baseline_for_center(&f, cy).round(), &f, TEXT_LO);
            }
        }
        // The effect cards.
        let mut cache = self.cache.borrow_mut();
        cache.retain(|k, _| k.0 == row.owner && row.slot(k.1).is_some());
        for sl in row.slots() {
            let Some(d) = chain.get(sl.id) else { continue };
            let left = vx(sl.x);
            if left > b.x + b.w || left + sl.w * s < b.x {
                continue;
            }
            let hover = match self.hover {
                Hit::Param(id, p) if id == sl.id => Some(p),
                _ => None,
            };
            let act_hover = self.hover == Hit::Activator(sl.id);
            let selected = self.selected == Some((row.owner, sl.id));
            let marked = device_marked(&self.s, row.owner, sl.id);
            let key = {
                let mut h = std::collections::hash_map::DefaultHasher::new();
                (d.kind.key(), d.on, hover, act_hover, selected, marked, (sl.w as i32), (s * 100.0) as i32).hash(&mut h);
                for v in &d.values {
                    v.to_bits().hash(&mut h);
                }
                h.finish()
            };
            let k = (row.owner, sl.id);
            if cache.get(&k).map(|c| c.0) != Some(key) {
                if let Some(img) = render_card(canvas, d, sl.w, Card { hover, act_hover, selected, marked }, s) {
                    cache.insert(k, (key, img));
                }
            }
            if let Some((_, img)) = cache.get(&k) {
                let pad = (SHADOW_PAD * s).ceil();
                canvas.draw_image(img, (left.round() - pad, b.y - pad), None);
            }
        }
        drop(cache);
        // Where a moved or dropped device lands: a line in the gap.
        let line = match self.drag {
            Some(Drag::Move { id, moving: true, at, .. }) => row.slot(id).map(|sl| row.gap_x(sl.kind.is_midi(), at, Some(id))),
            _ => self.s.drag_preset.with_untracked(|d| {
                let d = (*d)?;
                let (o, at) = d.chain?;
                let k = if let crate::bank::Item::Device(i) = d.item { crate::bank::device_kind(i)? } else { return None };
                (o == row.owner && !(o == AutoOwner::Main && k.is_midi()) && !(o == AutoOwner::Main && chain.is_empty())).then(|| row.gap_x(k.is_midi(), at, None))
            }),
        };
        if let Some(x) = line {
            let r = vg::Rect::from_xywh((vx(x) - s).round(), b.y, (2.0 * s).round(), DEVICE_H * s);
            canvas.draw_rect(r, &gfx::fill(NEUTRAL_HI));
        }
        canvas.restore();
    }
}

/// The chain's scroll bar, over the boxes' bottom margin: a 4 px track
/// across the view and its thumb (lighter while hovered or dragged). It
/// takes no event itself: the chain view under it does (`Hit::Bar`).
pub struct ChainBar {
    bar: Signal<Option<(f32, f32, bool)>>,
}

impl View for ChainBar {
    fn element(&self) -> Option<&'static str> {
        Some("device-chain-bar")
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        let Some((tx, tw, lit)) = self.bar.get_untracked() else { return };
        let b = cx.bounds();
        let s = cx.scale_factor();
        let y = b.y + (BAR_TOP - (DEVICE_H - BAR_BAND)) * s;
        let track = vg::Rect::from_xywh(b.x, y, b.w, BAR_H * s);
        canvas.draw_rrect(gfx::rrect(track, BAR_H * 0.5 * s), &gfx::fill(Rgba::hex(0x0A0A0A)));
        let th = vg::Rect::from_xywh(b.x + tx * s, y, tw * s, BAR_H * s);
        canvas.draw_rrect(gfx::rrect(th, BAR_H * 0.5 * s), &gfx::fill(Rgba::hex(if lit { 0x8A8A8A } else { 0x5A5A5A })));
    }
}

/// How a card shows: the control hovered, the Activator hovered, selected,
/// and whether the checker marks it (its title bar shows the mark).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Card {
    pub hover: Option<usize>,
    pub act_hover: bool,
    pub selected: bool,
    pub marked: bool,
}

/// The checker's mark on a card's title bar (logical px, the card's
/// origin): the track header's amber mark (AR-90), 4 px after the name's
/// drawn width `name_w`, centred in the title bar.
pub(crate) fn mark_at(name_w: f32) -> (f32, f32) {
    (NAME_X + name_w + super::header_layout::row::C_WARN_GAP, ((fx::HEADER_H - super::chrome::WARN_H) * 0.5).round())
}

/// One effect card as an image (`w` × `DEVICE_H` logical px, with room for
/// its shadow): the instrument's box, its title bar, the body.
pub(crate) fn render_card(canvas: &Canvas, d: &Device, w: f32, card: Card, s: f32) -> Option<vg::Image> {
    let Card { hover, act_hover, selected, marked } = card;
    let pad = (SHADOW_PAD * s).ceil();
    let size = ((w * s + 0.5) as i32 + 2 * pad as i32, (DEVICE_H * s + 0.5) as i32 + 2 * pad as i32);
    let mut surface = canvas.new_surface(&vg::ImageInfo::new_n32_premul(size, None), None)?;
    let c = surface.canvas();
    c.clear(vg::Color::TRANSPARENT);
    c.translate((pad, pad));
    let at = |x: f32, y: f32, w: f32, h: f32| vg::Rect::from_xywh(x * s, y * s, w * s, h * s);
    super::device::panel(c, at(0.0, 0.0, w, DEVICE_H), s);
    // The title bar: lifted while selected (Live highlights a selected
    // device's title bar), its line under it.
    if selected {
        let top = gfx::rrect(at(0.0, 0.0, w, fx::HEADER_H), RADIUS_PANEL * s);
        c.save();
        c.clip_rect(at(0.0, 0.0, w, fx::HEADER_H - 1.0), vg::ClipOp::Intersect, true);
        c.draw_rrect(top, &gfx::fill(Rgba::white(0.06)));
        c.restore();
        gfx::ring(c, &gfx::rrect(at(0.0, 0.0, w, DEVICE_H), RADIUS_PANEL * s), gfx::hairline(s), &gfx::fill(NEUTRAL_HI.with_alpha(0.6)));
    }
    c.draw_rect(at(0.0, fx::HEADER_H - 1.0, w, 1.0), &gfx::fill(Rgba::hex(0x262626)));
    // The Activator: a key with a light, lime while on (a switched-on state).
    let (ax, ay, aw) = ACT;
    let kr = at(ax, ay, aw, aw);
    super::device::key_body(c, kr, s, act_hover);
    let dot = if d.on { ACCENT } else { INDICATOR_OFF };
    c.draw_circle((kr.center_x(), kr.center_y()), 3.0 * s, &gfx::fill(dot));
    // The name, and "OFF" while switched off.
    let fname = gfx::font(Face::SemiBold, 13.0 * s);
    let base = gfx::baseline_for_center(&fname, fx::HEADER_H * 0.5 * s);
    let fb = gfx::font(Face::SemiBold, 10.0 * s);
    let off_w = if d.on { 0.0 } else { gfx::tracked_width("OFF", &fb, 0.6 * s) };
    // A mark takes its width and gap from the name's room.
    let mark_room = if marked { super::chrome::WARN_W + super::header_layout::row::C_WARN_GAP } else { 0.0 };
    let room = (w - NAME_X - SP_3 - mark_room) * s - if d.on { 0.0 } else { off_w + SP_2 * s };
    gfx::draw_text_clipped(c, d.kind.name(), (NAME_X * s).round(), base.round(), room, &fname, if d.on { TEXT_HI } else { TEXT_MID });
    if marked {
        let (mx, my) = mark_at(gfx::fitted_width(d.kind.name(), room, &fname) / s);
        super::chrome::draw_warn_mark(c, ((mx * s).round(), (my * s).round()), s);
    }
    if !d.on {
        let bb = gfx::baseline_for_center(&fb, fx::HEADER_H * 0.5 * s);
        gfx::draw_text_tracked(c, "OFF", ((w - SP_3) * s - off_w).round(), bb.round(), &fb, 0.6 * s, DEVICE_INK_LO);
    }
    let lay = fx::layout(d.kind);
    fx::draw_body(c, d.kind, &d.values, &lay, hover, !d.on, s);
    Some(surface.image_snapshot())
}
