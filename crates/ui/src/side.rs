//! The Studio | NES switch (docs/specs/studio-nes.md §2, SN1): which side of
//! a console project the editor plays.
//!
//! - **NES:** exactly what the NES plays, today's console path: the parts on
//!   the console's channels play through it (our 6502 engine live); a part
//!   with no voice is silent in the editor and in the dialog's WAV export
//!   (`voiced`, d-2026-12-08-21; `game_export::export`). The golden render
//!   and the corpus's render are unchanged, so they stay bit-identical.
//! - **Studio:** every part as written, with no limits: the console is left
//!   out and every part (console parts too) plays on the studio path, each on
//!   its own chip voice (chords, any number of parts).
//!
//! The switch only chooses what is heard. The project's console, the
//! checker, the save and the exports keep the project's target.

use crate::file::Project;
use crate::parts::Side;
use crate::target::Target;

/// The switch's hover help (spec §2).
pub const HELP: &str = "Studio: hear your song with no limits. NES: hear it the way a real NES plays it.";

/// The STUDIO segment's word.
pub const STUDIO: &str = "STUDIO";

/// What the engine plays for a project of `target` on `side`: the console on
/// the NES side; none on the Studio side (every part plays as a studio
/// track). A "Just music" project (`Target::None`) has no console either way.
pub fn heard(target: Target, side: Side) -> Target {
    match side {
        Side::Studio => Target::None,
        Side::Nes => target,
    }
}

/// Which parts the editor plays, given `audible` (mute and solo,
/// `tracks::audible`) and the target it hears (`heard`): on the NES side a
/// part with no voice (no console channel) is silent, as the spec (§2, §3)
/// and the NES export say; on the Studio side, and in a project with no
/// console, every part plays (the owner, d-2026-12-08-21). The live
/// engine's parts and the dialog's WAV export (`game_export::export`, NW1)
/// follow it; the console's own channels, the golden render and the
/// corpus's render are untouched.
pub fn voiced(a: &crate::state::Arrangement, heard: Target, audible: &[bool]) -> Vec<bool> {
    a.lanes.iter().zip(audible).map(|(l, &h)| h && (heard == Target::None || a.console(l, heard).is_some())).collect()
}

/// Whether the project has the switch: only a console project ("Just music"
/// has none; the spectrum takes the whole row).
pub fn shown(target: Target) -> bool {
    target != Target::None
}

/// The console segment's word: the console's short name (spec §2; 108 px
/// fits the longest, so the bar never shifts between projects). With the
/// extra chip it says so in words, "NES + CHIP" (the owner left the pick to
/// design, d-2026-12-08-20: "NES+" alone didn't say what the plus is).
pub fn console_word(target: Target) -> &'static str {
    match target {
        Target::None => "",
        Target::Nes2A03 => "NES",
        Target::FamicomVrc6 => "NES + CHIP",
    }
}

/// The other side: what one click on the unlit segment gives.
pub fn flipped(side: Side) -> Side {
    match side {
        Side::Studio => Side::Nes,
        Side::Nes => Side::Studio,
    }
}

/// `p` as it is heard on `side`: the input of an offline render of that
/// side. On the NES side it is `p` itself.
pub fn project_on(p: &Project, side: Side) -> Project {
    Project { target: heard(p.target, side), ..p.clone() }
}

/// The project an audio export renders (SN1, spec Q7): `p` as heard on the
/// export dialog's side ("as you hear it now", or Studio / NES from More
/// options; a project with no console is Studio).
pub fn audio_export(p: &Project, d: &crate::views::export_dialog::ExportDialog) -> Project {
    project_on(p, d.sound_side())
}
