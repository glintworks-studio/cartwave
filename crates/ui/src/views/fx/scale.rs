//! Scale's card in the device chain (DC7): the generic card, Root, Scale and
//! Mode in one column, in table order. Its three controls are choices, as
//! the generic card draws them. A wider Scale field, so names like "Minor
//! Pentatonic" don't need "…", needs a field width in `Layout` (DC4's file);
//! until then the full name shows on hover.

use crate::devices::{MidiKind, Kind};

pub fn layout() -> super::Layout {
    super::generic(Kind::Midi(MidiKind::Scale))
}
