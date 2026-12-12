//! Snap to Grid (Ctrl+4 / Cmd+4) in the arrangement and its automation lanes
//! (Live 12 manual 6.10 and 26.6.2): a view setting, never in the file, in
//! undo or in the unsaved mark.

use crate::state::{Arrangement, MeterMap, Sig, Snap, Step};

/// Settings ▸ Editing's arrangement grid that follows the zoom (Live 12
/// manual 6.10; F2: a fixed 1/16 put new clips and edges off the bar at
/// the usual zooms).
pub const ADAPTIVE: &str = "Adaptive";

/// How near (logical px) a dragged clip's edge must come to another clip's
/// edge to snap to it (manual 6.7). Under half the adaptive grid's closest
/// spacing (`ADAPTIVE_MIN_PX`), so a grid line beside a clip edge stays reachable.
pub const EDGE_SNAP_PX: f64 = 6.0;

impl Arrangement {
    /// The grid Settings ▸ Editing names: `ADAPTIVE` follows the zoom; a
    /// size ("1/16", "1/4", "Bar") is the person's fixed choice and stays.
    pub fn use_default_grid(&mut self, label: &str) {
        self.grid_opts.adaptive = label == ADAPTIVE;
        if !self.grid_opts.adaptive {
            self.snap = Snap::from_label(label);
        }
    }

    /// The grid for one gesture. `key`: the bypass key (Alt, Cmd on macOS;
    /// `input::bypass_snap`) is held: it suspends the grid while it is on and
    /// turns it on while it is off (manual 6.10).
    pub fn step_held(&self, key: bool) -> Step {
        let g = self.grid();
        Step { on: g.on != key, ..g }
    }

    /// The tick a gesture at `x` (lane-local logical px) means.
    pub fn snap_x(&self, x: f32, key: bool) -> u32 {
        let t = self.view.x_to_tick(x as f64).max(0.0).round() as i64;
        self.grid_held(key).round(t).max(0) as u32
    }

    /// The grid in effect in this song's meter ([`Grid`]).
    pub fn grid_in(&self) -> Grid<'_> {
        Grid { meter: &self.meter, step: self.grid(), bars: self.grid_is_bars() }
    }

    /// [`Arrangement::grid_in`] for one gesture (`key`: [`Arrangement::step_held`]).
    pub fn grid_held(&self, key: bool) -> Grid<'_> {
        Grid { step: self.step_held(key), ..self.grid_in() }
    }

    /// How far a drag of `dx` logical px moves something in time: whole grid
    /// steps while the grid is on.
    pub fn snap_delta(&self, dx: f32, key: bool) -> i64 {
        let d = self.view.px_to_ticks(dx as f64);
        let step = self.step_held(key);
        if !step.on {
            return d as i64;
        }
        let g = step.ticks as i64;
        (d / g as f64).round() as i64 * g
    }

    /// Every clip's start and end but the `moving` clips': where a dragged
    /// clip's edges snap (manual 6.7: "the edges of other clips"), on any
    /// track.
    pub fn clip_edges(&self, moving: &[u32]) -> Vec<i64> {
        self.clips
            .iter()
            .filter(|c| !moving.contains(&c.id))
            .flat_map(|c| [c.start_ticks as i64, c.end_ticks() as i64])
            .collect()
    }

    /// The shift (ticks) that snaps a clip drag (manual 6.7): `edges` are
    /// the dragged edges where the pointer puts them, the anchor's first.
    /// The dragged edge nearest another clip's edge (`others`), within
    /// `EDGE_SNAP_PX`, snaps onto it; else the anchor's edge snaps to the
    /// grid. Nothing snaps while the grid is off (or the bypass key, `key`,
    /// suspends it).
    pub fn snap_shift(&self, edges: &[i64], others: &[i64], key: bool) -> i64 {
        let step = self.step_held(key);
        let Some(&first) = edges.first() else { return 0 };
        if !step.on {
            return 0;
        }
        let reach = EDGE_SNAP_PX / self.view.px_per_tick;
        edges
            .iter()
            .flat_map(|&e| others.iter().map(move |&o| o - e))
            .filter(|d| (*d as f64).abs() <= reach)
            .min_by_key(|d| d.abs())
            .unwrap_or_else(|| self.grid_held(key).round(first) - first)
    }

    /// Another project replaces `cur`: what belongs to the view, not to the
    /// project, stays (the zoom and the grid). The scroll is the new
    /// project's own (the file keeps no view, so its start): the old
    /// session's place could open onto empty bars (BA21, FI-09).
    pub fn keep_view(&mut self, cur: &Arrangement) {
        self.view.px_per_tick = cur.view.px_per_tick;
        self.snap = cur.snap;
        self.grid_opts = cur.grid_opts;
    }
}

/// The grid in effect in a song's meter (batch 5 spec §2.3): the ticks its
/// lines are on (`lane_grid`) and the ones positions snap to, the same ticks.
///
/// - A bar grid's lines are the map's bar lines.
/// - A triplet bar is two thirds of the bar of the span it is in.
/// - A triplet bar counts from the start of its span (the song's start or
///   the meter change before it), so a 4/4 song's is where it always was.
/// - A note value (1/16, 1/4 …) restarts at each bar line, so every bar line
///   is a line and an odd bar's last cell is short (7/8 at 1/4: three
///   quarters and an eighth), as the ruler's ticks count. Every note value,
///   straight or triplet, divides a 4/4 bar, so a 4/4 song's lines are the
///   ones counted from the song's start, as the grid always had them
///   ([`Step::round`]).
#[derive(Clone, Copy, Debug)]
pub struct Grid<'a> {
    pub meter: &'a MeterMap,
    pub step: Step,
    /// The size is a bar (straight or triplet).
    pub bars: bool,
}

impl Grid<'_> {
    /// The span `t` is in: its start, signature and end (the next change).
    pub fn span(&self, t: i64) -> (i64, Sig, Option<i64>) {
        let ch = self.meter.changes();
        let i = ch.partition_point(|c| c.tick as i64 <= t);
        let end = ch.get(i).map(|c| c.tick as i64);
        match i {
            0 => (0, self.meter.song(), end),
            _ => (ch[i - 1].tick as i64, ch[i - 1].sig, end),
        }
    }

    /// The grid's spacing in a span of `sig`.
    pub fn ticks_in(&self, sig: Sig) -> u32 {
        match (self.bars, self.step.bar) {
            (true, true) => sig.bar_ticks(),
            (true, false) => sig.bar_ticks() * 2 / 3,
            _ => self.step.ticks,
        }
        .max(1)
    }

    /// The grid's spacing where `t` is (the bar in force there for a bar
    /// grid): the least length a gesture's selection or loop takes.
    pub fn ticks_at(&self, t: i64) -> u32 {
        self.ticks_in(self.span(t).1)
    }

    /// Where the grid's lines count from for a line at or after `t`, and
    /// where they stop (a line itself): the bar for a note value, the span
    /// for a triplet bar.
    pub fn counted_from(&self, t: i64) -> (i64, Option<i64>) {
        if self.bars {
            let (s0, _, end) = self.span(t);
            (s0, end)
        } else {
            let b = self.meter.bar_at(t);
            (b.start, Some(b.end()))
        }
    }

    /// The grid lines at or before `t` and after it (the later one stops at
    /// the bar's end for a note value, at the next change for a triplet bar).
    fn around(&self, t: i64) -> (i64, i64) {
        let (s0, end) = self.counted_from(t);
        let g = self.ticks_at(t) as i64;
        let lo = s0 + (t - s0).div_euclid(g) * g;
        (lo, end.map_or(lo + g, |e| (lo + g).min(e)))
    }

    /// The nearest grid line (on a tie the later), or `t` while snapping is
    /// off. A 4/4 song with no changes: exactly [`Step::round`].
    pub fn round(&self, t: i64) -> i64 {
        match (self.step.on, self.step.bar) {
            (false, _) => t,
            (true, true) => self.meter.round_to_bar(t),
            (true, false) => {
                let (lo, hi) = self.around(t);
                if t - lo >= hi - t {
                    hi
                } else {
                    lo
                }
            }
        }
    }

    /// The grid line at or before `t`, or `t` while snapping is off.
    pub fn floor(&self, t: i64) -> i64 {
        match (self.step.on, self.step.bar) {
            (false, _) => t,
            (true, true) => self.meter.floor_to_bar(t),
            (true, false) => self.around(t).0,
        }
    }
}

/// A key for caches of what the meter map draws (bar lines, numbers).
pub fn meter_key(m: &MeterMap) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    m.song().hash(&mut h);
    m.changes().hash(&mut h);
    h.finish()
}

#[cfg(test)]
#[path = "snap_meter_tests.rs"]
pub(crate) mod meter_tests;

#[cfg(test)]
mod tests {
    use crate::state::{Arrangement, GridOpts, Snap, PPQ};

    fn arr(on: bool) -> Arrangement {
        let mut a = Arrangement::new_project();
        a.grid_opts.snap = on;
        a
    }

    /// Manual 6.10: the key suspends the grid while it is on, and turns it on
    /// while it is off.
    #[test]
    fn the_key_inverts_snap_to_grid() {
        for (on, key, want) in [(true, false, true), (true, true, false), (false, false, false), (false, true, true)] {
            assert_eq!(arr(on).step_held(key).on, want, "snap {on}, key {key}");
        }
        assert_eq!(arr(false).step_held(true).ticks, PPQ / 4, "the grid's own size");
    }

    #[test]
    fn a_position_snaps_only_while_the_grid_is_on() {
        for (on, key, snapped) in [(true, false, true), (true, true, false), (false, false, false), (false, true, true)] {
            let a = arr(on);
            let x = a.view.tick_to_x(1000.0) as f32;
            assert_eq!(a.snap_x(x, key), if snapped { 960 } else { 1000 }, "snap {on}, key {key}");
        }
        assert_eq!(arr(true).snap_x(-50.0, false), 0, "never before the song's start");
    }

    /// A time selection's envelope drags by whole steps only while the grid is on.
    #[test]
    fn a_drag_moves_by_steps_only_while_the_grid_is_on() {
        for (on, key, want) in [(true, false, 240), (true, true, 300), (false, false, 300), (false, true, 240)] {
            let a = arr(on);
            let d = a.snap_delta((300.0 * a.view.px_per_tick) as f32, key);
            assert!((d - want).abs() <= 1, "snap {on}, key {key}: moved {d}, expected {want}");
        }
    }

    /// Opening a project keeps the view's settings, Snap to Grid with them;
    /// it opens at its own start, not the old song's place (BA21, FI-09).
    #[test]
    fn opening_a_project_keeps_the_grid() {
        let mut cur = arr(false);
        cur.snap = Snap::Quarter;
        cur.grid_opts.adaptive = true;
        cur.view.scroll_ticks = 960.0;
        let mut a = Arrangement::new_project();
        assert_eq!(a.grid_opts, GridOpts::default());
        a.keep_view(&cur);
        assert_eq!((a.grid_opts, a.snap, a.view.px_per_tick), (cur.grid_opts, cur.snap, cur.view.px_per_tick));
        assert_eq!(a.view.scroll_ticks, 0.0, "the new song's start, not bar 59 of the old one");
    }
}
