//! Limiter's card in the device chain (DC4 stub: the generic card, its
//! parameters in table order; DC11 owns this file and lays out its own).

use crate::devices::{AudioEffect, Kind};

pub fn layout() -> super::Layout {
    super::generic(Kind::Audio(AudioEffect::Limiter))
}
