//! Scale (MIDI effect, DC7): moves each note into a key, one note in, one
//! note out.
//!
//! **Live (manual 30.7).** Scale remaps each incoming note through a 13 × 13
//! note matrix set by a Base (root) and a Scale Name, with Transpose, a User
//! scale, Fold, and Lowest / Range to limit the remapping to a span. The
//! manual doesn't say where a named scale sends an out-of-scale note.
//!
//! **Ours** (the device-chain spec §3, with the batch 5 spec §3.7 signed on
//! d-2026-12-10-22): Root (C to B), Scale (the 14 of the shared list,
//! [`crate::scales`], the same list as the piano roll's) and Mode:
//! - **Snap** sends a note outside the key to [`scales::nearest`]: the nearer
//!   pitch of the key, the lower one on a tie, which is Live's Fit to Scale
//!   rule (10.5.9.2), so this device and our Fit to Scale always agree. A
//!   note in the key is left alone. (DC1's stub said "the nearest pitch
//!   below"; the signed batch 5 spec replaced it.)
//! - **Degrees** is a re-key: the white keys are read as degrees counted
//!   from C (C major), and degree n plays degree n of the chosen key,
//!   counted from its root in the same octave. Write in C major, hear it in
//!   A Minor or D Dorian. A black key first goes to its nearer white key, the
//!   lower on a tie (C# reads as C). For the seven-note scales this is degree
//!   for degree; a scale with another count (the pentatonics, Blues, Whole
//!   Tone, Chromatic) takes the major degree's interval above the root and
//!   snaps it as Snap does. A result above G9 (127) drops by octaves, so it
//!   stays in the key.
//!
//! Live's Transpose, note matrix, User scale, Fold and Lowest / Range are not
//! in the spec. Drum and sample rows (noise and DPCM parts) pass through
//! untouched, as the piano roll's scale ignores them (batch 5 spec §3.6).
//! A device never changes the count, the order, the times or the volumes:
//! only pitches, and a moved note is still its written note (`made_by` stays
//! as it was). Choices are saved by key, so the list can grow without
//! changing saved songs. Defaults are ours: C, Major, Snap.

use super::{Choice, Device, Param};
use crate::checker::adapter::ChainNote;
use crate::notes::RowKind;
use crate::scales::{self, Key};
use crate::state::Lane;

/// The roots, as the shared list names them (file keys "c" … "b").
pub const ROOTS: &[Choice] = &ROOT_CHOICES;
const ROOT_CHOICES: [Choice; 12] = {
    let mut out = [Choice { key: "", name: "" }; 12];
    let mut i = 0;
    while i < 12 {
        out[i] = Choice { key: scales::ROOTS[i].key, name: scales::ROOTS[i].name };
        i += 1;
    }
    out
};

/// The scales: the shared list, in its order (file keys "major" …).
pub const SCALES: &[Choice] = &SCALE_CHOICES;
const SCALE_CHOICES: [Choice; scales::COUNT] = {
    let mut out = [Choice { key: "", name: "" }; scales::COUNT];
    let mut i = 0;
    while i < scales::COUNT {
        out[i] = Choice { key: scales::ALL[i].key, name: scales::ALL[i].name };
        i += 1;
    }
    out
};

pub const MODES: &[Choice] = &[Choice { key: "snap", name: "Snap" }, Choice { key: "degrees", name: "Degrees" }];

pub const PARAMS: &[Param] = &[
    Param::choice("root", "Root", ROOTS, 0),
    Param::choice("scale", "Scale", SCALES, 0),
    Param::choice("mode", "Mode", MODES, 0),
];

/// The parameters' places in [`PARAMS`].
const ROOT: usize = 0;
const SCALE: usize = 1;
const MODE: usize = 2;

/// How the device moves a note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Snap,
    Degrees,
}

/// A choice parameter's option index (clamped to its list).
fn option(d: &Device, i: usize, n: usize) -> usize {
    (d.values[i].round().max(0.0) as usize).min(n - 1)
}

/// The device's key (its Root and Scale).
pub fn key(d: &Device) -> Key {
    Key::new(option(d, ROOT, 12) as u8, &scales::ALL[option(d, SCALE, scales::COUNT)])
}

pub fn mode(d: &Device) -> Mode {
    if option(d, MODE, MODES.len()) == 1 {
        Mode::Degrees
    } else {
        Mode::Snap
    }
}

/// The pitch `pitch` plays as, in `k` and mode `m`.
pub fn play(k: Key, m: Mode, pitch: u8) -> u8 {
    match m {
        Mode::Snap => scales::nearest(k, pitch),
        Mode::Degrees => degrees(k, pitch),
    }
}

/// Degrees (see the module notes): white keys are degrees from C, played as
/// the same degrees of `k`.
pub fn degrees(k: Key, pitch: u8) -> u8 {
    let major = &scales::ALL[scales::MAJOR];
    let white = scales::nearest(Key::new(0, major), pitch);
    let (octave, pc) = (white / 12, white % 12);
    let degree = major.intervals().position(|i| i == pc).unwrap_or(0);
    let seven = k.scale.len() == 7;
    let above = if seven { k.scale.intervals().nth(degree) } else { major.intervals().nth(degree) }.unwrap_or(0);
    let mut p = octave as u32 * 12 + k.root as u32 + above as u32;
    while p > scales::TOP as u32 {
        p -= 12;
    }
    if seven {
        p as u8
    } else {
        scales::nearest(k, p as u8)
    }
}

/// Whether `l`'s notes are drum or sample rows (noise, DPCM), which a scale
/// leaves alone.
pub fn drum_rows(l: &Lane) -> bool {
    matches!(RowKind::for_lane(l.layout_chan().0), RowKind::Noise | RowKind::Dpcm)
}

/// The device on the notes before it (the MIDI chain's arm, `devices::midi`):
/// each note's pitch moved into the key, nothing else changed; drum and
/// sample rows (`lane`) untouched.
pub fn run(d: &Device, lane: Option<&Lane>, mut notes: Vec<ChainNote>) -> Vec<ChainNote> {
    if lane.is_some_and(drum_rows) {
        return notes;
    }
    let (k, m) = (key(d), mode(d));
    for cn in &mut notes {
        cn.note.pitch = play(k, m, cn.note.pitch);
    }
    notes
}

#[cfg(test)]
#[path = "scale_tests.rs"]
mod tests;
