//! MS3 (make-a-song frictions F4, F9, F16): a Drums part's noise rows are
//! named by the drum they play, a clip opens fitted to its length, and a
//! note dragged past the grid's top or bottom scrolls the rows. The
//! interface tests build the whole app with no window and send it the
//! window events a mouse sends (as `piano_scroll_tests`), each in a process
//! of its own because the model reads its folders from the environment.

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

use crate::instruments::{KitPiece, LaneInstrument};
use crate::notes::{self, RowKind};
use crate::shortcuts::Action;
use crate::state::{PianoState, TICKS_PER_BAR};
use crate::views::piano_roll::{EdgeScroll, KEYS_W, RULER_H};
use crate::{AppEvent, AppState};

// ───────────────────────────── F4: drum names ─────────────────────────────

/// The row a noise pitch is drawn on, and its name.
fn name_of(names: &[String], pitch: u8) -> &str {
    &names[RowKind::Noise.row_of(pitch) as usize]
}

#[test]
fn a_kit_names_each_noise_row_by_its_drum() {
    let piece = |top: u8, name: &str| KitPiece { top, name: name.into(), inst: chip::instrument::Instrument::PLAIN, pitch: chip::instrument::NONE };
    let mut kit = LaneInstrument::plain();
    kit.name = "Punchy Noise Kit".into();
    // Out of order on purpose: the zones are found by their tops.
    kit.kit = vec![piece(64, "Punchy Snare"), piece(47, "Punchy Kick"), piece(127, "Punchy Crash"), piece(79, "Punchy Hat")];
    let names = notes::noise_row_names(Some(&kit));
    assert_eq!(names.len(), notes::NOISE_ROWS as usize);
    for row in 0..notes::NOISE_ROWS as u32 {
        let pitch = RowKind::Noise.pitch_of(row);
        let want = match pitch {
            0..=47 => "Punchy Kick",
            48..=64 => "Punchy Snare",
            65..=79 => "Punchy Hat",
            _ => "Punchy Crash",
        };
        assert_eq!(names[row as usize], want, "row {row} (pitch {pitch})");
    }
}

#[test]
fn other_noise_instruments_name_rows_as_the_default_kit_and_midi_drums() {
    // A plain noise instrument (no kit) and no instrument at all: the
    // Standard Kit's names, which agree with where a MIDI file's drums land.
    for inst in [Some(LaneInstrument::named("Closed Hat")), Some(LaneInstrument::plain()), None] {
        let names = notes::noise_row_names(inst.as_ref());
        let at = |key: u8| name_of(&names, crate::midi::drum_pitch(key)).to_string();
        assert_eq!(at(36), "Kick", "{inst:?}");
        assert_eq!(at(38), "Snare");
        assert_eq!(at(42), "Closed Hat");
        assert_eq!(at(46), "Open Hat");
        assert_eq!(at(49), "Crash");
        assert_eq!(names[0], "Kick", "the bottom row");
        assert_eq!(names[15], "Crash", "the top row");
    }
}

#[test]
fn the_default_drums_kit_is_the_row_naming_kit() {
    let inst = LaneInstrument::named(notes::NOISE_ROW_KIT);
    assert!(inst.is_kit(), "{} is a kit", notes::NOISE_ROW_KIT);
    assert_eq!(chip::presets::DEFAULT_LAYOUT[3], notes::NOISE_ROW_KIT, "the new song's Drums part plays it");
}

#[test]
fn a_long_drum_name_drops_words_from_the_front_to_fit() {
    let fits = |n: usize| move |s: &str| s.chars().count() <= n;
    assert_eq!(notes::fit_row_name("Punchy Open Hat", fits(15)), "Punchy Open Hat");
    assert_eq!(notes::fit_row_name("Punchy Open Hat", fits(9)), "Open Hat");
    assert_eq!(notes::fit_row_name("Noise Kit Open Hat", fits(8)), "Open Hat");
    assert_eq!(notes::fit_row_name("Closed Hat", fits(8)), "Hat");
    assert_eq!(notes::fit_row_name("Anvil", fits(8)), "Anvil");
    assert_eq!(notes::fit_row_name("Thunderclap", fits(4)), "Thunderclap", "the last word if nothing fits");
}

// ───────────────────────────── F9: rows on open ─────────────────────────────

#[test]
fn rows_shrink_on_open_only_when_the_notes_do_not_show() {
    use crate::views::piano_roll::open_row_h;
    // 10 rows (+2 spare) at 12 px fit in 400 px: unchanged.
    assert_eq!(open_row_h(12.0, 400.0, 10), 12.0);
    // 40 rows (+2) at 12 px don't fit in 400 px: 400/42 = 9.5 -> 8.
    assert_eq!(open_row_h(12.0, 400.0, 40), 8.0);
    // 25 (+2) at 24 px in 400 px: 14.8 -> 12.
    assert_eq!(open_row_h(24.0, 400.0, 25), 12.0);
    // Never below the smallest step, never taller than it was.
    assert_eq!(open_row_h(12.0, 100.0, 80), PianoState::ROW_H_MIN);
    assert_eq!(open_row_h(8.0, 400.0, 70), 8.0);
}

#[test]
fn fit_clip_fills_the_width_from_the_start() {
    let mut p = PianoState { scroll_ticks: 500.0, ..Default::default() };
    for bars in [1u32, 2, 8, 64] {
        let len = bars * TICKS_PER_BAR;
        p.fit_clip(len, 1200.0);
        let shown = 1200.0 / p.px_per_tick;
        assert!((shown - len as f64 * PianoState::FIT_MARGIN).abs() < 1e-6, "{bars} bars: {shown} ticks shown");
        assert_eq!(p.scroll_ticks, 0.0);
    }
}

// ───────────────────────────── The interface ─────────────────────────────

const CHILD: &str = "CARTWAVE_TEST_PIANO_FIT_CHILD";

fn in_child(test: &str) {
    let dir = std::env::temp_dir().join(format!("cartwave-{}-{}", test.replace("::", "-"), std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env("CARTWAVE_DATA_DIR", &dir)
        .env("CARTWAVE_AUDIO", "0")
        .env_remove("CARTWAVE_NO_AUTO_KEYS")
        .env(CHILD, "1")
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && text.contains("1 passed"), "{text}");
}

fn is_child() -> bool {
    std::env::var_os(CHILD).is_some()
}

struct App {
    cx: BackendContext,
    ev: EventManager,
    scale: f32,
}

impl App {
    fn new(w: f32, h: f32, scale: f32) -> App {
        let mut app = App { cx: BackendContext::new(crate::headless::app()), ev: EventManager::new(), scale };
        app.cx.set_scale_factor(scale as f64);
        app.cx.set_window_size(Entity::root(), w * scale, h * scale);
        app.lay_out();
        app.send(AppEvent::Tick);
        app.lay_out();
        app
    }

    fn lay_out(&mut self) {
        for _ in 0..2 {
            self.cx.process_style_updates();
            self.cx.process_visual_updates();
            self.ev.flush_events(self.cx.context(), |_| {});
        }
    }

    fn send(&mut self, e: AppEvent) {
        self.cx.with_current(Entity::root(), |cx| cx.emit(e));
        self.ev.flush_events(self.cx.context(), |_| {});
    }

    fn window(&mut self, we: WindowEvent) {
        self.cx.emit_window_event(Entity::root(), we);
        self.ev.flush_events(self.cx.context(), |_| {});
    }

    fn point(&mut self, x: f32, y: f32) {
        let s = self.scale;
        self.window(WindowEvent::MouseMove(x * s, y * s));
    }

    fn state<R>(&mut self, f: impl FnOnce(&AppState) -> R) -> R {
        f(self.cx.context().data::<AppState>())
    }

    fn open(&mut self, id: u32) {
        self.send(AppEvent::OpenPiano(id));
        self.lay_out();
    }

    fn cmd(&mut self, a: Action) {
        self.cx.with_current(Entity::root(), |cx| {
            cx.emit_custom(Event::new(crate::PianoCmd(a)).target(Entity::root()).propagate(Propagation::Subtree))
        });
        self.ev.flush_events(self.cx.context(), |_| {});
    }

    /// The edge auto-scroll's timer firing once (`secs` of scrolling).
    fn edge_tick(&mut self, secs: f32) {
        let e = EventContext::new(self.cx.context()).resolve_entity_identifier("piano-roll").expect("the piano roll");
        self.cx.with_current(Entity::root(), |cx| cx.emit_custom(Event::new(EdgeScroll(secs)).target(e).propagate(Propagation::Direct)));
        self.ev.flush_events(self.cx.context(), |_| {});
    }

    fn roll(&mut self) -> BoundingBox {
        let s = self.scale;
        let cx = EventContext::new(self.cx.context());
        let e = cx.resolve_entity_identifier("piano-roll").expect("the piano roll");
        let b = cx.cache.get_bounds(e);
        BoundingBox { x: b.x / s, y: b.y / s, w: b.w / s, h: b.h / s }
    }

    fn piano(&mut self) -> PianoState {
        self.state(|s| s.s.piano.get_untracked())
    }

    /// The first clip of a track playing channel `chan` (0 pulse … 3 noise).
    fn clip_on(&mut self, chan: usize) -> u32 {
        self.state(|s| {
            s.s.arrangement.with_untracked(|a| {
                a.clips
                    .iter()
                    .filter(|c| a.lanes.get(c.lane).is_some_and(|l| l.layout_chan().0 == chan))
                    .min_by_key(|c| (c.lane, c.start_ticks))
                    .map(|c| c.id)
            })
        })
        .unwrap_or_else(|| panic!("a clip on channel {chan}"))
    }

    fn set_len(&mut self, id: u32, len: u32) {
        self.state(|s| s.s.arrangement.update(|a| a.clip_mut(id).unwrap().len_ticks = len));
    }
}

#[test]
fn a_clip_opens_fitted_to_its_length() {
    in_child("piano_fit_tests::fit_in_its_own_process");
}

#[test]
fn the_noise_rows_read_out_their_drum() {
    in_child("piano_fit_tests::drums_in_its_own_process");
}

#[test]
fn a_note_dragged_past_the_edge_scrolls_the_rows() {
    in_child("piano_fit_tests::edge_in_its_own_process");
}

#[test]
fn fit_in_its_own_process() {
    if !is_child() {
        return;
    }
    for scale in [1.0f32, 1.5] {
        let mut app = App::new(1440.0, 920.0, scale);
        let (a, b) = {
            let ids: Vec<u32> = app.state(|s| s.s.arrangement.with_untracked(|a| {
                let mut v: Vec<_> = a.clips.iter().filter(|c| !c.notes.is_empty()).map(|c| (c.lane, c.start_ticks, c.id)).collect();
                v.sort();
                v.into_iter().map(|t| t.2).collect()
            }));
            (ids[0], ids[1])
        };
        for (id, bars) in [(a, 1u32), (b, 8), (a, 2), (b, 16)] {
            app.set_len(id, bars * TICKS_PER_BAR);
            app.send(AppEvent::ClosePiano);
            // Another zoom before: opening doesn't keep it.
            app.state(|s| s.s.piano.update(|p| p.px_per_tick *= 3.0));
            app.open(id);
            let roll = app.roll();
            let grid_w = (roll.w - KEYS_W) as f64;
            let p = app.piano();
            let len = (bars * TICKS_PER_BAR) as f64;
            let end_x = len * p.px_per_tick;
            let at = format!("{scale}x, {bars} bars");
            assert!(!p.fit_pending, "{at}: the fit is settled");
            assert_eq!(p.scroll_ticks, 0.0, "{at}: from the clip's start");
            assert!(end_x <= grid_w && end_x >= grid_w * 0.9, "{at}: the clip fills the width: end at {end_x:.1} of {grid_w:.1}");
            // The notes all show, vertically.
            let (rows_ok, n) = app.state(|s| {
                let c = s.s.arrangement.with_untracked(|a| a.clip(id).cloned()).unwrap();
                let chan = s.s.arrangement.with_untracked(|a| a.lanes[c.lane].layout_chan());
                let (hi, lo) = crate::views::piano_roll::visible_pitches(&p, roll.w, roll.h, chan, Some(&c));
                let audible: Vec<_> = c.audible_notes().collect();
                (audible.iter().filter(|n| n.pitch >= lo && n.pitch <= hi).count(), audible.len())
            });
            assert_eq!(rows_ok, n, "{at}: every note's row shows");
            // X (back) after the fit has nowhere wider to go than the clip.
            app.cmd(Action::ZoomIn);
        }
        // Reopening the clip shown last keeps its view (BA2, PR-60).
        app.cmd(Action::ZoomIn);
        let before = app.piano().px_per_tick;
        app.send(AppEvent::ClosePiano);
        app.open(b);
        assert_eq!(app.piano().px_per_tick, before, "{scale}x: reopening keeps the zoom");
    }
}

#[test]
fn drums_in_its_own_process() {
    if !is_child() {
        return;
    }
    let mut app = App::new(1440.0, 920.0, 1.0);
    let id = app.clip_on(3);
    app.open(id);
    let roll = app.roll();
    // The instrument the clip plays names the rows.
    let names = app.state(|s| {
        s.s.arrangement.with_untracked(|a| {
            let c = a.clip(id).unwrap();
            notes::noise_row_names(a.instruments.get(a.instruments.id_for(c)))
        })
    });
    assert!(names.iter().any(|n| n.contains("Kick")) && names.iter().any(|n| n.contains("Snare")), "{names:?}");
    // The bottom row's read-out: its drum and its period.
    let y = roll.y + roll.h - 1.0;
    let mut bottom = None;
    for dy in (0..400).step_by(4) {
        app.point(roll.x + KEYS_W + 40.0, y - dy as f32);
        let h = app.state(|s| s.s.piano.with_untracked(|p| p.hover.clone()));
        if h.contains("noise period index") {
            bottom = Some(h);
            break;
        }
    }
    let bottom = bottom.expect("a noise row under the pointer");
    assert!(bottom.contains("noise period index"), "{bottom}");
    let named = names.iter().any(|n| bottom.starts_with(n.as_str()));
    assert!(named, "the read-out names the drum: {bottom:?}");

    // An empty drum clip opens on its lowest rows: the kick is in view.
    app.send(AppEvent::ClosePiano);
    let empty = app.state(|s| s.s.arrangement.with_untracked(|a| a.clips.iter().find(|c| c.id != id).map(|c| c.id))).unwrap();
    let noise_lane = app.state(|s| s.s.arrangement.with_untracked(|a| a.clip(id).unwrap().lane));
    app.state(|s| s.s.arrangement.update(|a| {
        let c = a.clip_mut(empty).unwrap();
        c.lane = noise_lane;
        c.notes.clear();
    }));
    app.open(empty);
    let c = app.state(|s| s.s.arrangement.with_untracked(|a| a.clip(empty).cloned())).unwrap();
    let chan = app.state(|s| s.s.arrangement.with_untracked(|a| a.lanes[noise_lane].layout_chan()));
    let (_, lo) = crate::views::piano_roll::visible_pitches(&app.piano(), roll.w, roll.h, chan, Some(&c));
    assert_eq!(RowKind::Noise.row_of(lo), 0, "the bottom row shows (pitch {lo})");
    assert_eq!(names[0], names[RowKind::Noise.row_of(crate::midi::drum_pitch(36)) as usize], "and it is a kick row");
}

#[test]
fn edge_in_its_own_process() {
    if !is_child() {
        return;
    }
    for scale in [1.0f32, 1.5] {
        let mut app = App::new(1440.0, 920.0, scale);
        let id = app.clip_on(0);
        app.open(id);
        let roll = app.roll();
        // The view's rows, scrolled so plenty are above.
        let p0 = app.piano();
        assert!(p0.top > 4.0, "{scale}x: rows above the view ({})", p0.top);
        // The highest note shown, and where it is.
        let (note, ppt, row_h) = app.state(|s| {
            let p = s.s.piano.get_untracked();
            let c = s.s.arrangement.with_untracked(|a| a.clip(id).cloned()).unwrap();
            let n = *c.audible_notes().max_by_key(|n| (n.pitch, std::cmp::Reverse(n.start))).unwrap();
            (n, p.px_per_tick, p.row_h)
        });
        let chan = app.state(|s| s.s.arrangement.with_untracked(|a| a.lanes[0].layout_chan()));
        let c = app.state(|s| s.s.arrangement.with_untracked(|a| a.clip(id).cloned())).unwrap();
        let (hi_pitch, lo_pitch) = crate::views::piano_roll::visible_pitches(&app.piano(), roll.w, roll.h, chan, Some(&c));
        assert!(note.pitch <= hi_pitch && note.pitch >= lo_pitch, "{scale}x: the note shows");
        let x = roll.x + KEYS_W + ((note.start as f64 + note.len as f64 * 0.5) * ppt) as f32;
        // Its row's centre: rows above it to the top of the view.
        let kind = RowKind::for_lane(chan.0);
        let rows_above = kind.row_of(hi_pitch) as f32 - kind.row_of(note.pitch) as f32;
        let frac = app.piano().top.fract();
        let y = roll.y + RULER_H + (rows_above + 0.5 - frac) * row_h;
        app.point(x, y);
        app.window(WindowEvent::MouseDown(MouseButton::Left));
        // Up past the grid, into the ruler and above the pane.
        for i in 1..=10 {
            app.point(x, y - (y - roll.y + 30.0) * i as f32 / 10.0);
        }
        let pitch_of = |app: &mut App| app.state(|s| s.s.arrangement.with_untracked(|a| a.clip(id).unwrap().notes.iter().find(|n| n.id == note.id).unwrap().pitch));
        let shown = |app: &mut App| {
            let c = app.state(|s| s.s.arrangement.with_untracked(|a| a.clip(id).cloned())).unwrap();
            crate::views::piano_roll::visible_pitches(&app.piano(), roll.w, roll.h, chan, Some(&c))
        };
        let p1 = pitch_of(&mut app);
        let (hi1, _) = shown(&mut app);
        assert!(p1 > note.pitch, "{scale}x: the note went up ({} -> {p1})", note.pitch);
        assert!(p1 <= hi1, "{scale}x: held past the top, the note stays in view ({p1} vs top row {hi1})");
        // Held there: the rows scroll up and the note follows, in view.
        let top1 = app.piano().top;
        for _ in 0..10 {
            app.edge_tick(0.05);
        }
        let top2 = app.piano().top;
        let p2 = pitch_of(&mut app);
        let (hi2, lo2) = shown(&mut app);
        assert!(top2 < top1, "{scale}x: the rows scrolled up ({top1} -> {top2})");
        assert!(p2 > p1, "{scale}x: the note kept going up ({p1} -> {p2})");
        assert!(p2 <= hi2 && p2 >= lo2, "{scale}x: and stays in view ({p2} in {lo2}..={hi2})");
        // Back inside the grid: the scrolling stops; the note is under the pointer.
        let mid = roll.y + RULER_H + 5.0 * row_h;
        app.point(x, mid);
        let top3 = app.piano().top;
        app.edge_tick(0.05);
        assert_eq!(app.piano().top, top3, "{scale}x: no scrolling away from the edges");
        app.window(WindowEvent::MouseUp(MouseButton::Left));
        let p3 = pitch_of(&mut app);
        let (hi3, _) = shown(&mut app);
        assert!(p3 <= hi3, "{scale}x: dropped in view");
        app.send(AppEvent::Run(Action::Undo));
        assert_eq!(pitch_of(&mut app), note.pitch, "{scale}x: one undo puts it back");

        // And down: past the grid's bottom, the rows scroll down.
        let c = app.state(|s| s.s.arrangement.with_untracked(|a| a.clip(id).cloned())).unwrap();
        let low = *c.audible_notes().min_by_key(|n| (n.pitch, n.start)).unwrap();
        app.state(|s| s.s.piano.update(|p| {
            p.top = 0.0;
            p.centre_row = Some(kind.row_of(low.pitch));
        }));
        app.lay_out();
        let (hi4, _) = shown(&mut app);
        let p4 = app.piano();
        let rows_above = kind.row_of(hi4) as f32 - kind.row_of(low.pitch) as f32;
        let ppt = p4.px_per_tick;
        let x = roll.x + KEYS_W + ((low.start as f64 + low.len as f64 * 0.5) * ppt) as f32;
        // The partly shown top row: start from the real `top`.
        let frac = p4.top.fract();
        let y = roll.y + RULER_H + (rows_above + 0.5 - frac) * p4.row_h;
        app.point(x, y);
        app.window(WindowEvent::MouseDown(MouseButton::Left));
        for i in 1..=10 {
            app.point(x, y + (roll.y + roll.h + 30.0 - y) * i as f32 / 10.0);
        }
        let top5 = app.piano().top;
        for _ in 0..10 {
            app.edge_tick(0.05);
        }
        let low_now = app.state(|s| s.s.arrangement.with_untracked(|a| a.clip(id).unwrap().notes.iter().find(|n| n.id == low.id).unwrap().pitch));
        let (_, lo6) = shown(&mut app);
        assert!(app.piano().top > top5 || low_now <= lo6, "{scale}x: the rows scrolled down ({top5} -> {})", app.piano().top);
        assert!(low_now < low.pitch && low_now >= lo6, "{scale}x: the note went down, in view ({} -> {low_now}, bottom row {lo6})", low.pitch);
        app.window(WindowEvent::MouseUp(MouseButton::Left));
        app.send(AppEvent::Run(Action::Undo));
    }
}
