//! Chord (MIDI effect, DC6): adds up to six pitches to every incoming note.
//!
//! **Live (manual 30.3).** Each incoming note plus up to six more pitches,
//! Shift 1 to 6, each within ±36 semitones of the input; +4 and +7 make a
//! major chord. Which Shift holds a pitch doesn't matter, and one pitch is
//! never on two Shifts (the second is deactivated). Live also has a
//! Velocity and a Chance per Shift, Strum, Tension, Crescendo, Learn and Use
//! Current Scale.
//!
//! **Ours** (the device-chain spec §3, which reduces Live's Chord): six
//! shifts, each on/off and −36 to +36 semitones, and Level, the added
//! notes' volume relative to the note's (0–100 %; Live's Velocity, one for
//! all six). Each note that comes in goes out with its chord:
//! - the added pitches, in shift order, at the note's start, length and
//!   source; a pitch already in the chord (the note's own, as a shift on 0,
//!   or an earlier shift's) is added once; a pitch outside MIDI's 0–127 is
//!   left out;
//! - then the note itself, unchanged. Last on purpose: a console channel
//!   keeps the last note given on one start (`engine::song`), so a Chord on
//!   a console track plays what was written there, and the checker marks
//!   the Chord (N-01, a studio feature: the Studio side plays the chord).
//!
//! An added note is the Chord's (`made_by` is its id; the checker puts the
//! N-01 mark on the device). Its volume is the note's scaled by Level,
//! rounded, 0–15; a note with no volume of its own starts from the track's
//! Volume control. At 100 % the added notes keep the volume exactly as
//! written; at 0 % there are none (the owner, d-2026-12-10-36), so the
//! checker has nothing to mark. The parameters are read at each note's start (spec §3, §6:
//! their envelopes, Device On included, are read there and held).
//!
//! Strum, Tension, Crescendo, Chance, Learn and Use Current Scale are not
//! in the spec. Defaults are ours: every shift off at 0, Level 100 %, so a
//! new Chord changes nothing until a shift is on.

use super::{Device, Param, Unit};
use crate::automation::AutoOwner;
use crate::checker::adapter::ChainNote;
use crate::checker::Note;
use crate::notes::MAX_VOLUME;
use crate::params::DeviceParamId;
use crate::state::{Arrangement, Lane};

pub const PARAMS: &[Param] = &[
    Param::switch("shift_1_on", "Shift 1 On", false),
    Param::number("shift_1", "Shift 1", -36.0, 36.0, 0.0, 1.0, Unit::Semitones),
    Param::switch("shift_2_on", "Shift 2 On", false),
    Param::number("shift_2", "Shift 2", -36.0, 36.0, 0.0, 1.0, Unit::Semitones),
    Param::switch("shift_3_on", "Shift 3 On", false),
    Param::number("shift_3", "Shift 3", -36.0, 36.0, 0.0, 1.0, Unit::Semitones),
    Param::switch("shift_4_on", "Shift 4 On", false),
    Param::number("shift_4", "Shift 4", -36.0, 36.0, 0.0, 1.0, Unit::Semitones),
    Param::switch("shift_5_on", "Shift 5 On", false),
    Param::number("shift_5", "Shift 5", -36.0, 36.0, 0.0, 1.0, Unit::Semitones),
    Param::switch("shift_6_on", "Shift 6 On", false),
    Param::number("shift_6", "Shift 6", -36.0, 36.0, 0.0, 1.0, Unit::Semitones),
    Param::number("level", "Level", 0.0, 100.0, 100.0, 0.0, Unit::Percent),
];

/// How many shifts.
pub const SHIFTS: usize = 6;
/// Level's place in [`PARAMS`].
pub const LEVEL: usize = 2 * SHIFTS;
/// The highest MIDI pitch.
const TOP: i32 = 127;

/// Shift `s`'s (0-based) on/off switch, its place in [`PARAMS`].
pub const fn on_param(s: usize) -> usize {
    2 * s
}

/// Shift `s`'s (0-based) semitones, its place in [`PARAMS`].
pub const fn shift_param(s: usize) -> usize {
    2 * s + 1
}

/// The device's settings at one note.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Settings {
    /// Device On (automated: off at this note adds nothing).
    on: bool,
    /// Each shift's semitones, `None` when it is off.
    shifts: [Option<i32>; SHIFTS],
    /// Level, 0 to 100 %.
    level: f32,
}

impl Settings {
    /// From each parameter's value (`value(None)`: Device On).
    fn read(value: impl Fn(Option<usize>) -> f32) -> Self {
        let mut shifts = [None; SHIFTS];
        for (s, slot) in shifts.iter_mut().enumerate() {
            if value(Some(on_param(s))) >= 0.5 {
                *slot = Some(value(Some(shift_param(s))).round().clamp(-36.0, 36.0) as i32);
            }
        }
        Self { on: value(None) >= 0.5, shifts, level: value(Some(LEVEL)).clamp(0.0, 100.0) }
    }

    /// Off, no shift on, or Level 0 % (under 0.5, what the card shows as
    /// "0 %"): no added notes, so nothing for N-01 (d-2026-12-10-36).
    fn adds_nothing(&self) -> bool {
        !self.on || self.level < 0.5 || self.shifts.iter().all(Option::is_none)
    }

    /// An added note's volume, from the note's (`own`) and the track's
    /// Volume control (`track`, for a note with none).
    fn volume(&self, own: Option<u8>, track: u8) -> Option<u8> {
        if self.level >= 100.0 {
            return own;
        }
        let base = f32::from(own.unwrap_or(track).min(MAX_VOLUME));
        Some((base * self.level / 100.0).round().clamp(0.0, f32::from(MAX_VOLUME)) as u8)
    }
}

/// The pitches a chord adds to `pitch` (see the module notes): in shift
/// order, each once, never `pitch` itself, only 0–127. The count, and the
/// pitches in the first slots.
pub fn added(pitch: u8, shifts: &[Option<i32>; SHIFTS]) -> ([u8; SHIFTS], usize) {
    let mut out = [0u8; SHIFTS];
    let mut n = 0;
    for s in shifts.iter().flatten() {
        let p = i32::from(pitch) + s;
        if !(0..=TOP).contains(&p) || p == i32::from(pitch) || out[..n].contains(&(p as u8)) {
            continue;
        }
        out[n] = p as u8;
        n += 1;
    }
    (out, n)
}

/// The track's Volume control, where a note with no volume starts from.
fn track_volume(l: &Lane) -> u8 {
    l.params[chip::driver::ParamId::Volume as usize].clamp(0, MAX_VOLUME as i8) as u8
}

/// The device on the notes before it (the MIDI chain's arm, `devices::midi`;
/// `ix`: the track in `a`): each note's chord, then the note.
pub fn run(d: &Device, a: &Arrangement, ix: usize, notes: Vec<ChainNote>) -> Vec<ChainNote> {
    let Some(l) = a.lanes.get(ix) else { return notes };
    let owner = AutoOwner::Track(l.id);
    let own = Settings::read(|p| match p {
        Some(i) => d.values.get(i).copied().unwrap_or(0.0),
        None => f32::from(u8::from(d.on)),
    });
    // Read each note's settings from the envelopes only when this device has
    // one (else every note reads the device's own values).
    let automated = a.automation.automated(owner).iter().any(|k| DeviceParamId::parse(k).is_some_and(|p| p.kind == d.kind && p.device == d.id));
    if !automated && own.adds_nothing() {
        return notes;
    }
    let track = track_volume(l);
    let mut out = Vec::with_capacity(notes.len() * (1 + own.shifts.iter().flatten().count()));
    for cn in notes {
        let s = if automated { Settings::read(|p| a.automation.midi_value(owner, d, p, cn.note.start as f64)) } else { own };
        if !s.adds_nothing() {
            let (pitches, n) = added(cn.note.pitch, &s.shifts);
            let volume = s.volume(cn.note.volume, track);
            for &pitch in &pitches[..n] {
                out.push(ChainNote { note: Note { pitch, volume, ..cn.note }, source: cn.source, made_by: Some(d.id) });
            }
        }
        out.push(cn);
    }
    out
}

#[cfg(test)]
#[path = "chord_tests.rs"]
mod tests;
