//! Snap to Grid (Ctrl+4 / Cmd+4) in the arrangement and its automation lanes
//! (Live 12 manual 6.10 and 26.6.2): a view setting, never in the file, in
//! undo or in the unsaved mark.

use crate::state::{Arrangement, Snap, Step};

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
        self.step_held(key).round(t).max(0) as u32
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
            .unwrap_or_else(|| step.round(first) - first)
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
