//! Automation shapes (Live 12 manual 26.6.3): a lane's context menu inserts
//! one, into the lane's time selection, or at the insert marker one grid step
//! wide. Horizontally it fills that, vertically the parameter's range; a
//! discrete parameter takes only the square. One undo step.
//!
//! The manual gives two sets of ramps that take end values from the envelope
//! beside them, without saying which end is which. Ours: one set starts at
//! the value before it and goes to the top or bottom of the range, the other
//! starts at the top or bottom and ends at the value after it.
//!
//! Also ours, where the manual says nothing: a waveform is one cycle (sine
//! from the middle upward, triangle from the bottom, square high first); the
//! ADSR's stages are a quarter each, with the sustain at the middle;
//! "discrete" is the registry's `stepped`; the menu's words and order within
//! the manual's two rows; a lane without automation counts as flat at the
//! parameter's own value; the last cell of the song doesn't run past its end;
//! the selection and the insert marker stay as they are. Outside the shape
//! the envelope keeps its values, also in the middle of a curved segment.

use vizia::prelude::{SignalGet, SignalUpdate};

#[cfg(test)]
use crate::automation::{self as au, Envelope, Pt};
use crate::automation::{AutoKey, AutoOwner};
use crate::state::{Arrangement, MenuItem, TimeSel};
#[cfg(test)]
use crate::state::{MenuAction, MAX_SONG_TICKS};
#[cfg(test)]
use crate::views::autolanes;
use crate::views::autolanes::{LaneGeo, LaneSel};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Sine,
    Triangle,
    Sawtooth,
    InverseSawtooth,
    Square,
    RampUpFrom,
    RampDownFrom,
    RampUpTo,
    RampDownTo,
    Adsr,
}

impl Shape {
    /// In menu order: the manual's two rows, five each.
    pub const ALL: [Shape; 10] = [
        Shape::Sine,
        Shape::Triangle,
        Shape::Sawtooth,
        Shape::InverseSawtooth,
        Shape::Square,
        Shape::RampUpFrom,
        Shape::RampDownFrom,
        Shape::RampUpTo,
        Shape::RampDownTo,
        Shape::Adsr,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Shape::Sine => "Sine",
            Shape::Triangle => "Triangle",
            Shape::Sawtooth => "Sawtooth",
            Shape::InverseSawtooth => "Inverse Sawtooth",
            Shape::Square => "Square",
            Shape::RampUpFrom => "Ramp Up from Value Before",
            Shape::RampDownFrom => "Ramp Down from Value Before",
            Shape::RampUpTo => "Ramp Up to Value After",
            Shape::RampDownTo => "Ramp Down to Value After",
            Shape::Adsr => "ADSR",
        }
    }
}

/// Where a shape goes: the lane's owner and parameter (its place in the
/// owner's registry) and the ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShapeAt {
    pub owner: AutoOwner,
    pub param: usize,
    pub t0: u32,
    pub t1: u32,
}

impl ShapeAt {
    pub fn key(&self, a: &Arrangement) -> Option<AutoKey> {
        let p = crate::automation::registry_for(&a.lanes, self.owner)?.into_iter().nth(self.param)?;
        Some((self.owner, p.id.to_string()))
    }
}

/// Why a discrete parameter doesn't take the other shapes.
pub const WHY_DISCRETE: &str = "Discrete steps: only the square fits.";

/// Where a right-click at lane-space `y` inserts (`None`: not in a lane).
pub fn site_at(_a: &Arrangement, _lanes: &[LaneGeo], _sel: Option<&LaneSel>, _time: Option<TimeSel>, _y: f32) -> Option<ShapeAt> {
    None
}

/// The shapes as menu items.
pub fn menu(_a: &Arrangement, _at: ShapeAt) -> Vec<MenuItem> {
    Vec::new()
}

/// Inserts `shape`. Returns whether it did.
pub fn apply(_a: &mut Arrangement, _master_db: f32, _at: ShapeAt, _shape: Shape) -> bool {
    false
}

impl crate::AppState {
    /// The menu item was chosen: one undo step.
    pub(crate) fn insert_shape(&mut self, at: ShapeAt, shape: Shape) {
        let master = self.s.master_db.get_untracked();
        let mut done = false;
        self.s.arrangement.update(|a| done = apply(a, master, at, shape));
        if crate::dev::enabled() {
            eprintln!("dev: insert shape {shape:?} {at:?} {done}");
        }
        if done {
            self.commit();
            self.set_status(format!("Inserted an automation shape: {}.", shape.name()));
        }
    }
}

#[cfg(test)]
#[path = "lane_shapes_tests.rs"]
mod tests;
