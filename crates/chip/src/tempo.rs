//! Tempo automation as the player reads it (docs/tempo/SPEC.md): a map of
//! cells of constant tempo over the song position, built on the UI thread
//! (`engine::tempo`). Here it is only looked up: no allocation.
//!
//! Time is counted in CPU cycles from song position 0. While a map plays, the
//! clock keeps **one** number, the song's time at `cycle0`; the position is
//! looked up from it. Nothing is accumulated, so it doesn't matter how often
//! or with which buffer size it is asked.

/// A stretch of constant tempo: it starts at song position `tick`, which is
/// `cycles` after position 0, and runs at `tpc` ticks per CPU cycle until the
/// next cell (the last one: for ever).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    pub tick: f64,
    pub cycles: f64,
    pub tpc: f64,
}

/// A song's tempo map. `id` 0: none (the player's own tempo); another id
/// means another map.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tempo<'a> {
    pub id: u64,
    pub cells: &'a [Cell],
}

impl Tempo<'_> {
    pub const NONE: Tempo<'static> = Tempo { id: 0, cells: &[] };

    fn cell(&self, i: usize) -> Cell {
        // `partition_point` gave the first cell after: the one before it.
        self.cells[i.saturating_sub(1)]
    }

    /// The time (CPU cycles) of song position `tick`.
    pub fn cycles_at(&self, tick: f64) -> f64 {
        let c = self.cell(self.cells.partition_point(|c| c.tick <= tick));
        c.cycles + (tick - c.tick) / c.tpc
    }

    /// The song position at time `cycles`.
    pub fn tick_at(&self, cycles: f64) -> f64 {
        let c = self.cell(self.cells.partition_point(|c| c.cycles <= cycles));
        c.tick + (cycles - c.cycles) * c.tpc
    }

    /// The tempo (ticks per CPU cycle) at song position `tick`.
    pub fn tpc_at(&self, tick: f64) -> f64 {
        self.cell(self.cells.partition_point(|c| c.tick <= tick)).tpc
    }
}

/// The player's clock while a tempo map plays.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Clock {
    /// The map it follows (0: none).
    pub id: u64,
    /// The song's time at the player's `cycle0` (`NAN`: not looked up since
    /// the position was set).
    t0: f64,
    cell: Cell,
}

impl Clock {
    pub const OFF: Clock = Clock { id: 0, t0: f64::NAN, cell: Cell { tick: 0.0, cycles: 0.0, tpc: 0.0 } };

    /// The position was set (play, seek, a new map): look it up again.
    pub fn moved(&mut self) {
        self.t0 = f64::NAN;
    }

    /// The position `elapsed` CPU cycles after `cycle0`; `None` before the
    /// first `advance`.
    pub fn position(&self, elapsed: u64) -> Option<f64> {
        if self.t0.is_nan() {
            return None;
        }
        Some(self.cell.tick + (self.t0 + elapsed as f64 - self.cell.cycles) * self.cell.tpc)
    }

    /// Ticks per CPU cycle now; `None` before the first `advance`.
    pub fn tpc(&self) -> Option<f64> {
        (!self.t0.is_nan()).then_some(self.cell.tpc)
    }

    /// Moves on to `elapsed` cycles after `cycle0`, where the position was
    /// `pos0`: wraps at the loop end (in time, so a pass always lasts the
    /// same) and finds the cell.
    pub fn advance(&mut self, map: &Tempo, pos0: f64, elapsed: u64, (start, end): (f64, f64)) {
        if map.cells.is_empty() {
            return;
        }
        if self.t0.is_nan() {
            self.t0 = map.cycles_at(pos0);
        }
        if end > 0.0 {
            let start = if start < end { start } else { 0.0 };
            let te = map.cycles_at(end);
            let t = self.t0 + elapsed as f64;
            if t >= te {
                // Whole passes off `t0`, not a new `cycle0`: the same result
                // whichever block the wrap is noticed in.
                let pass = te - map.cycles_at(start);
                let n = ((t - te) / pass) as u64 + 1;
                self.t0 -= n as f64 * pass;
            }
        }
        let t = self.t0 + elapsed as f64;
        let i = map.cells.partition_point(|c| c.cycles <= t);
        self.cell = map.cell(i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CELLS: [Cell; 3] = [
        Cell { tick: 0.0, cycles: 0.0, tpc: 0.5 },
        Cell { tick: 100.0, cycles: 200.0, tpc: 2.0 },
        Cell { tick: 300.0, cycles: 300.0, tpc: 1.0 },
    ];

    #[test]
    fn looks_up_both_ways_and_past_the_last_cell() {
        let m = Tempo { id: 1, cells: &CELLS };
        for (tick, cycles) in [(0.0, 0.0), (50.0, 100.0), (100.0, 200.0), (200.0, 250.0), (300.0, 300.0), (1000.0, 1000.0)] {
            assert_eq!(m.cycles_at(tick), cycles);
            assert_eq!(m.tick_at(cycles), tick);
        }
        assert_eq!((m.tpc_at(99.0), m.tpc_at(100.0)), (0.5, 2.0));
    }

    /// The loop 100 .. 300 lasts 100 cycles: asked every cycle or once in
    /// 1,000, the position is the same.
    #[test]
    fn the_loop_wraps_in_time_whenever_it_is_asked() {
        let m = Tempo { id: 1, cells: &CELLS };
        let mut fine = Clock { id: 1, ..Clock::OFF };
        for k in 0..=1250u64 {
            fine.advance(&m, 0.0, k, (100.0, 300.0));
        }
        let mut coarse = Clock { id: 1, ..Clock::OFF };
        coarse.advance(&m, 0.0, 1250, (100.0, 300.0));
        // 200 cycles to the loop, then 10.5 passes of 100.
        assert_eq!(coarse.position(1250), Some(200.0));
        assert_eq!(fine.position(1250), coarse.position(1250));
    }
}
