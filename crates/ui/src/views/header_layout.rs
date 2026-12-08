//! Where a track header's parts sit (polish 2 §3–§5; boards
//! `docs/design/polish2-ref/E1-*`). A header `w` px wide is a `w − 1` px
//! column of rows plus the 1 px divider on the lanes' side (the same views as
//! before polish 2, so every scale rounds the same: RUNLOG P2-D19). Positions
//! are logical px from the **row's** left edge: with the headers on the right
//! the row starts 1 px into the header, after the divider.
//!
//! The parts are laid out "strip first": strip 0–16, number 28–56, name
//! 68 … w − 144, controls w − 132 … w − 12. When the strip sits at the
//! header's right edge the boxes are mirrored as a whole. The control block
//! itself never mirrors: column A (M / S, pan) then column B (the fader).
//!
//! | Headers | Strip        | Left to right                          | Mirrored |
//! |---------|--------------|----------------------------------------|----------|
//! | Left    | Outside      | strip · number · name · controls       | no       |
//! | Left    | By the clips | controls · name · number · strip       | yes      |
//! | Right   | By the clips | strip · number · name · controls       | no       |
//! | Right   | Outside      | controls · name · number · strip       | yes      |

use crate::file::{HEADER_W_MAX, HEADER_W_MIN};

/// The strip, number and name columns (strip-first frame).
pub const STRIP_W: f32 = 16.0;
pub const NUMBER_X: f32 = 28.0;
pub const NUMBER_W: f32 = 28.0;
pub const NAME_X: f32 = 68.0;
/// The gap between the number column and the name (guaranteed, K3).
pub const NUMBER_GAP: f32 = 12.0;
/// The number column for two digits (the `fixups` board: 48 px), and what
/// each further digit adds (VISUAL-SPEC.md §13, K3 / G10).
pub const NUMBER_W_2: f32 = 48.0;
pub const NUMBER_W_PER_DIGIT: f32 = 20.0;

/// The number column's width for a project whose largest track number is
/// `n`: 28 px up to 9 tracks, 48 px for 10–99, 20 px more per digit beyond.
pub fn number_w_for(n: usize) -> f32 {
    let digits = n.max(1).to_string().len() as f32;
    if digits <= 1.0 {
        NUMBER_W
    } else {
        NUMBER_W_2 + (digits - 2.0) * NUMBER_W_PER_DIGIT
    }
}
/// The name column ends 12 px before the control block.
pub const NAME_END_FROM_RIGHT: f32 = 144.0;
/// The control block: 120 px, 12 px in from the header's far edge; its
/// two columns (56 and 40 px, 16 apart) sit at its right, so column A starts
/// 8 px in.
pub const CTRL_W: f32 = 120.0;
pub const CTRL_EDGE: f32 = 12.0;
pub const COL_A_IN: f32 = 8.0;
pub const COL_A_W: f32 = 56.0;
pub const COL_GAP: f32 = 16.0;
pub const COL_B_W: f32 = 40.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeaderLayout {
    /// The header's width including its hairline (380 … 600).
    pub w: f32,
    /// Headers on the right of the lanes.
    pub right: bool,
    /// The strip by the clips (else at the window's edge).
    pub by_clips: bool,
    /// The number column's width: it follows the project's largest track
    /// number (`number_w_for`; K3 / G10). Every row shares it, so rows stay
    /// aligned, and the name always starts 12 px after it.
    pub num_w: f32,
}

impl Default for HeaderLayout {
    fn default() -> Self {
        Self { w: HEADER_W_MIN, right: false, by_clips: false, num_w: NUMBER_W }
    }
}

impl HeaderLayout {
    pub fn of(s: &crate::file::Settings) -> Self {
        Self { w: clamp_width(s.header_width), right: s.headers_right, by_clips: s.strip_by_clips, num_w: NUMBER_W }
    }

    /// The same layout for a project with `tracks` tracks (the number column).
    pub fn with_tracks(self, tracks: usize) -> Self {
        Self { num_w: number_w_for(tracks), ..self }
    }

    /// The strip sits at the header's right edge (the order table's
    /// mirrored rows).
    pub fn mirrored(&self) -> bool {
        self.right != self.by_clips
    }

    /// Where the rows start inside the header (after the divider when the
    /// headers are on the right).
    pub fn row_off(&self) -> f32 {
        if self.right {
            1.0
        } else {
            0.0
        }
    }

    /// The rows' width (the header without its divider).
    pub fn row_w(&self) -> f32 {
        self.w - 1.0
    }

    /// A box `x0 … x0 + w` of the strip-first frame, row-relative.
    pub fn place(&self, x0: f32, w: f32) -> f32 {
        (if self.mirrored() { self.w - x0 - w } else { x0 }) - self.row_off()
    }

    /// The strip's left edge, kept inside the row: where the board's strip
    /// covers the hairline (by the clips) it stops 1 px short of the lanes.
    pub fn strip_x(&self) -> f32 {
        self.place(0.0, STRIP_W).clamp(0.0, self.row_w() - STRIP_W)
    }

    pub fn number_x(&self) -> f32 {
        self.place(NUMBER_X, self.num_w)
    }

    /// The name column's start in the strip-first frame: 12 px after the
    /// number column (68 with the 28 px column).
    fn name_x0(&self) -> f32 {
        NUMBER_X + self.num_w + NUMBER_GAP
    }

    /// The name column (text is always left-aligned in it).
    pub fn name_w(&self) -> f32 {
        self.w - self.name_x0() - NAME_END_FROM_RIGHT
    }

    pub fn name_x(&self) -> f32 {
        self.place(self.name_x0(), self.name_w())
    }

    /// The control block's left edge.
    pub fn ctrl_x(&self) -> f32 {
        self.place(self.w - CTRL_EDGE - CTRL_W, CTRL_W)
    }

    /// Column A (M / S, pan) and column B (the fader): left edges.
    pub fn col_a(&self) -> f32 {
        self.ctrl_x() + COL_A_IN
    }

    pub fn col_b(&self) -> f32 {
        self.col_a() + COL_A_W + COL_GAP
    }

    /// The strip faces the header's inside on this side: its spill goes there.
    pub fn spill_right(&self) -> bool {
        !self.mirrored()
    }
}

pub fn clamp_width(w: f32) -> f32 {
    if w.is_finite() {
        w.round().clamp(HEADER_W_MIN, HEADER_W_MAX)
    } else {
        HEADER_W_MIN
    }
}

/// Positions inside a row (logical px from its top), from E1-header /
/// E1-row-heights. The number, name block and column A keep a 72 px band at
/// the top; only the fader stretches. A row shorter than the band (BA16,
/// AR-24: H shrinks rows to fit, as Live's Optimize Arrangement Height does)
/// is a compact row (BA17): one line with the number, name, M, S and the pan
/// and volume as value boxes, and a second line for the badge and preset
/// where it fits (`parts`).
pub mod row {
    /// The fixed band at the top of a full row (the default height).
    pub const BAND: f32 = 72.0;
    /// The heights (BA17): from 72 the full layout (the big number, the
    /// 24 px keys, the pan slider and the fader); under it a compact row,
    /// whose first line (24 px, at the top, so nothing on it moves as the
    /// row grows) always shows and whose second line (the badge and preset)
    /// shows from 48 px, where it fits whole with 4 px under it.
    pub const H_FULL: f32 = BAND;
    pub const H_LINE2: f32 = 48.0;

    /// Which layout a row `h` px tall (without its hairline) gets.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Parts {
        /// The full layout; else the compact line.
        pub full: bool,
        /// The badge and preset (on the band, or on a compact row's line 2).
        pub badge: bool,
    }

    pub fn parts(h: f32) -> Parts {
        Parts { full: h >= H_FULL, badge: h >= H_LINE2 }
    }

    /// The compact line (BA17): 24 px tall at the row's top; its controls
    /// are 16 px tall, 4 px from its top, so everything on it centres on
    /// y 12. Line 2 (the badge) starts at 24: the badge's band position
    /// (40) moved up 16.
    pub const LINE_H: f32 = 24.0;
    pub const LINE_MID: f32 = 12.0;
    pub const C_TOP: f32 = 4.0;
    pub const C_H: f32 = 16.0;
    /// The compact M / S keys (16 × 16, 4 apart) and the value boxes, as
    /// offsets from column A: M at 0, S at 20, the pan box at 40 (28 wide),
    /// the volume box at column B (40 wide, the fader's column), 4 px
    /// after the pan box.
    pub const C_KEY: f32 = 16.0;
    pub const C_SOLO_X: f32 = 20.0;
    pub const C_PAN_X: f32 = 40.0;
    pub const C_PAN_W: f32 = 28.0;
    pub const C_VOL_W: f32 = 40.0;
    pub const C_BADGE_UP: f32 = 16.0;
    /// The checker's warning mark after the track name (AR-90): a 12 px
    /// slot, 4 px after the name.
    pub const C_WARN_SLOT: f32 = 12.0;
    pub const C_WARN_GAP: f32 = 4.0;
    /// The compact row's level meter (BA19, BA20): 4 px wide, 4 px after
    /// the volume box (inside the 12 px edge), 4 px from the row's top and bottom.
    pub const C_METER_W: f32 = 4.0;
    pub const C_METER_GAP: f32 = 4.0;

    /// The compact meter's length for a row `h` px tall (16 at 24 px).
    pub fn compact_meter_len(h: f32) -> f32 {
        (h - 2.0 * C_TOP).max(0.0)
    }

    /// How far the badge and preset sit above their band position.
    pub fn badge_up(h: f32) -> f32 {
        if parts(h).full {
            0.0
        } else {
            C_BADGE_UP
        }
    }
    /// M / S keys: 24 × 24, 8 apart, at y 10 (column A centred in the band).
    pub const KEYS_Y: f32 = 10.0;
    pub const KEY_GAP: f32 = 8.0;
    /// The pan value (Inter 600 10/12) and the pan slider's well (56 × 4).
    pub const PAN_VALUE_Y: f32 = 42.0;
    pub const PAN_WELL_Y: f32 = 58.0;
    pub const PAN_WELL_H: f32 = 4.0;
    /// The vertical fader: well 4 px wide at column B's centre, from y 8,
    /// `row height − 32` long; the dB value 4 px under it.
    pub const FADER_TOP: f32 = 8.0;
    pub const FADER_WELL_W: f32 = 4.0;
    pub const FADER_SHORTER: f32 = 32.0;
    pub const DB_GAP: f32 = 4.0;
    pub const VALUE_LINE: f32 = 12.0;
    /// The fader's thumb (12 × 8) and the pan's (8 × 12).
    pub const VTHUMB_W: f32 = 12.0;
    pub const VTHUMB_H: f32 = 8.0;
    pub const HTHUMB_W: f32 = 8.0;
    pub const HTHUMB_H: f32 = 12.0;
    /// dB scale marks (rows ≥ 96 px): ticks 4 px long ending 2 px left of
    /// the thumb (well x −10 … −6), labels right-aligned 2 px left of them
    /// (at well x −12), Inter 600 9/10.
    pub const TICK_X: f32 = -10.0;
    pub const TICK_W: f32 = 4.0;
    pub const LABEL_RIGHT: f32 = -12.0;
    pub const LABEL_LINE: f32 = 10.0;

    /// The fader's well length for a row `h` px tall (without its hairline).
    pub fn fader_len(h: f32) -> f32 {
        (h - FADER_SHORTER).max(0.0)
    }

    /// The dB value's top.
    pub fn db_value_y(h: f32) -> f32 {
        FADER_TOP + fader_len(h) + DB_GAP
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Polish 2 §5.3: the order table, against the side-order board's boxes.
    #[test]
    fn order_table_matches_the_board() {
        // Row-relative (a right-side row starts 1 px into the header); the
        // board's header x is row x + row_off.
        let ll = HeaderLayout { w: 380.0, right: false, by_clips: false, num_w: NUMBER_W };
        assert_eq!((ll.strip_x(), ll.number_x(), ll.name_x(), ll.ctrl_x()), (0.0, 28.0, 68.0, 248.0));
        assert_eq!((ll.col_a(), ll.col_b(), ll.row_w()), (256.0, 328.0, 379.0));
        let lc = HeaderLayout { by_clips: true, ..ll };
        assert_eq!((lc.strip_x(), lc.number_x(), lc.name_x(), lc.ctrl_x()), (363.0, 324.0, 144.0, 12.0), "the strip stops at the divider");
        assert_eq!((lc.col_a(), lc.col_b()), (20.0, 92.0), "the block never mirrors inside");
        let rc = HeaderLayout { right: true, by_clips: true, ..ll };
        assert_eq!((rc.strip_x(), rc.number_x() + rc.row_off(), rc.name_x() + 1.0, rc.ctrl_x() + 1.0), (0.0, 28.0, 68.0, 248.0));
        let ro = HeaderLayout { right: true, by_clips: false, ..ll };
        assert_eq!((ro.strip_x(), ro.name_x() + 1.0, ro.ctrl_x() + 1.0), (363.0, 144.0, 12.0));
        assert!(!ll.mirrored() && lc.mirrored() && !rc.mirrored() && ro.mirrored());
    }

    /// Polish 2 §5.1: extra width goes only to the name column.
    #[test]
    fn width_goes_to_the_name() {
        let w = HeaderLayout { w: 520.0, ..Default::default() };
        assert_eq!((w.name_x(), w.name_w(), w.ctrl_x()), (68.0, 308.0, 388.0));
        assert_eq!(w.w - w.ctrl_x() - CTRL_W, CTRL_EDGE, "the block stays at its edge");
        let r = HeaderLayout { right: true, ..w };
        assert_eq!(r.ctrl_x() + r.row_off(), CTRL_EDGE, "on the right, at the left edge");
        assert_eq!(clamp_width(100.0), 380.0);
        assert_eq!(clamp_width(900.0), 600.0);
    }

    /// K3 / G10: the number column follows the largest track number, rows
    /// stay aligned and the name keeps its 12 px gap, in every layout.
    #[test]
    fn number_column_follows_the_largest_number() {
        assert_eq!((number_w_for(0), number_w_for(1), number_w_for(9)), (28.0, 28.0, 28.0));
        assert_eq!((number_w_for(10), number_w_for(64), number_w_for(99)), (48.0, 48.0, 48.0));
        assert_eq!((number_w_for(100), number_w_for(999), number_w_for(1000)), (68.0, 68.0, 88.0));
        for (right, by_clips) in [(false, false), (false, true), (true, false), (true, true)] {
            for n in [4usize, 12, 120] {
                let l = HeaderLayout { w: 380.0, right, by_clips, num_w: NUMBER_W }.with_tracks(n);
                let (num, name) = ((l.number_x(), l.number_x() + l.num_w), (l.name_x(), l.name_x() + l.name_w()));
                let gap = if l.mirrored() { num.0 - name.1 } else { name.0 - num.1 };
                assert_eq!(gap, NUMBER_GAP, "{right} {by_clips} {n}");
                // The control block doesn't move: only the name column gives.
                assert_eq!(l.ctrl_x(), HeaderLayout { num_w: NUMBER_W, ..l }.ctrl_x());
            }
        }
        // The board (`fixups`): 48 px numbers, the name at 88.
        let b = HeaderLayout::default().with_tracks(12);
        assert_eq!((b.number_x(), b.name_x()), (28.0, 88.0));
    }

    /// BA17 (the owner's call on BA16's name strip: rows keep their number,
    /// pan and volume): under 72 px a row is compact, one line from 24 px and
    /// the badge's line from 48; from 72 the full layout.
    #[test]
    fn compact_rows_keep_one_line_and_add_the_badge_where_it_fits() {
        use row::*;
        let full = Parts { full: true, badge: true };
        assert_eq!(parts(crate::state::ROW_H_DEFAULT), full);
        assert_eq!(parts(crate::state::ROW_H_MAX), full);
        assert_eq!(parts(68.0), Parts { full: false, badge: true });
        assert_eq!(parts(48.0), Parts { full: false, badge: true });
        assert_eq!(parts(44.0), Parts { full: false, badge: false });
        assert_eq!(parts(crate::state::ROW_H_MIN), Parts { full: false, badge: false });
        // Line 1 fits the smallest row with 4 px above and below its controls.
        assert_eq!(C_TOP + C_H + C_TOP, crate::state::ROW_H_MIN);
        assert_eq!(C_TOP + C_H * 0.5, LINE_MID);
        // Line 2: the badge (18 px, from 40 − 16) ends 4 px or more above 48.
        let badge_bottom = 40.0 - C_BADGE_UP + 18.0;
        assert!(badge_bottom - LINE_H >= 0.0 && H_LINE2 - badge_bottom >= 4.0, "{badge_bottom}");
        assert_eq!((badge_up(72.0), badge_up(68.0)), (0.0, C_BADGE_UP));
        // The line's parts sit on the 4 px grid and inside the control block:
        // M, S, the pan box, then the volume box in the fader's column.
        let l = HeaderLayout::default();
        let xs = [0.0, C_SOLO_X, C_PAN_X, l.col_b() - l.col_a()];
        let ws = [C_KEY, C_KEY, C_PAN_W, C_VOL_W];
        for k in 0..4 {
            assert!(xs[k] % 4.0 == 0.0 && ws[k] % 4.0 == 0.0);
            if k > 0 {
                assert_eq!(xs[k] - (xs[k - 1] + ws[k - 1]), 4.0, "4 px apart: {k}");
            }
        }
        assert_eq!(l.col_a() + xs[3] + ws[3], l.ctrl_x() + CTRL_W, "the volume box ends where the block does");
        assert_eq!(fader_len(crate::state::ROW_H_MIN), 0.0, "never a negative well");
    }
}
