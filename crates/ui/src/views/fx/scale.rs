//! Scale's card in the device chain (DC7): the generic card, Root, Scale and
//! Mode in one column, in table order. Its three controls are choices, as
//! the generic card draws them. A wider Scale field, so names like "Minor
//! Pentatonic" don't need "…", needs a field width in `Layout` (DC4's file);
//! until then the full name shows on hover.

use crate::devices::{MidiKind, Kind, Param};

pub fn layout() -> super::Layout {
    super::generic(Kind::Midi(MidiKind::Scale))
}

/// What Degrees mode does, in its hover line (d-2026-12-10-30 d).
pub const DEGREES: &str = "White keys play the degrees of the chosen key";

/// The words a control's hover line adds after its value, if any: Mode on
/// Degrees says what it does.
pub fn note(p: &Param, v: f32) -> Option<&'static str> {
    (p.key == "mode" && v.round() == 1.0).then_some(DEGREES)
}

#[cfg(test)]
#[path = "scale_tests.rs"]
mod tests;
