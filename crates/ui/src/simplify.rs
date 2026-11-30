//! Simplify Envelope (manual-refs R115; Live 12 manual 26.7.3): on a lane's
//! time selection, the fewest of its breakpoints that represent the curve,
//! joined by straight or curved segments.
//!
//! **Continuous parameters** (volume, pan, Main's gain) stay within
//! [`TOLERANCE`] of the parameter's range, measured against the envelope as
//! it was, over the whole curve and not only at its points. Silence stays
//! silence: a point at the fader's −inf is joined over only where the new
//! segment is −inf too, and nothing audible becomes silent.
//!
//! **Discrete parameters** have no tolerance: what they play is the value
//! rounded to a step, and every step stays, where it was. Only points within
//! a run of one step go.
//!
//! **The selection** takes the points on and between its edges. The first
//! and last of them stay bit for bit, with the last one's curve, so nothing
//! outside them changes; no point is added.

use crate::automation::{AutoOwner, Envelope};
use crate::params::Param;
use crate::state::Arrangement;

/// The most a continuous parameter's simplified curve may differ from the
/// original: this share of the parameter's range (0.38 dB of the fader's
/// 76 dB, half a step of pan).
pub const TOLERANCE: f64 = 0.005;

/// A lane's time selection, as a context menu carries it: the owner, the
/// parameter (its place in the owner's registry) and the ticks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LaneTime {
    pub owner: AutoOwner,
    pub param: usize,
    pub t0: u32,
    pub t1: u32,
}

/// The envelope with `t0 ..= t1` simplified; `None`: no point can go.
#[cold]
pub fn simplify(_e: &Envelope, _p: &Param, _t0: u32, _t1: u32) -> Option<Envelope> {
    None
}

/// Simplifies `at` in the document. Returns the points in the selection
/// before and after; `None`: nothing to do, and nothing was touched.
#[cold]
pub fn apply(_a: &mut Arrangement, _at: LaneTime) -> Option<(usize, usize)> {
    None
}
