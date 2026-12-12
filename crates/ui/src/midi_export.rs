//! MIDI export (Studio | NES spec §6.4, SN8): the song as a Standard MIDI
//! File, for another program. The dialog (SN7) calls [`write`] and saves the
//! bytes; this module never touches the disk.
//!
//! **The file.** Type 1 at 960 PPQ (the song's own resolution). Track 0 holds
//! the tempo map and the meter map (batch 5 spec §2.6: the song's time
//! signature at tick 0 and one event per change at its tick; a 4/4 song with
//! no changes writes the one 4/4 event it always did); then
//! **one track per part**, in the order of the parts, named as the part. Each
//! part has its own MIDI channel, in part order (1, 2, …, skipping 10, and
//! round again after 16); the Drums part is on channel 10, its kit rows
//! written as General MIDI drum keys (the import's map read backwards, so
//! Start from a MIDI file gives the same rows back). A Samples part gets a
//! percussion program (Synth Drum), so the import reads it as a drum part
//! again and its notes stay as written.
//!
//! **Which notes** ([`Notes`]):
//! - [`Notes::Written`], the default: every note as written, chords and
//!   overlaps, with its velocity; Studio only parts too. A part's kept
//!   original (spec §4) is not exported: the part as it is now is.
//! - [`Notes::NesPlays`]: what the NES side plays, taken from the engine's
//!   own console lanes (`Arrangement::song_snapshot`): one note at a time per
//!   part (the last note wins), any applied fix as it is (a fix's arpeggio
//!   is notes already, so it is written out). A part with no voice is left
//!   out. An instrument's arpeggio macro is part of its sound, not notes, and
//!   is not written out.
//!
//! A note's volume (0–15) becomes its velocity (the import's map read
//! backwards); a note at the track's own volume gets velocity 100.

use crate::file::Project;
use crate::parts::Role;
use crate::state::meter::Sig;
use crate::state::{Arrangement, Lane, PPQ};

/// Which notes the file holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Notes {
    /// "The notes you wrote" (the default).
    #[default]
    Written,
    /// "The notes the NES plays".
    NesPlays,
}

/// The MIDI channel (0-based) of the drums.
pub const DRUM_CHANNEL: u8 = 9;

/// General MIDI's Synth Drum (0-based program 118): a Samples part's
/// program, a percussion program for the import (`voices::is_percussion_program`).
pub const SAMPLES_PROGRAM: u8 = 118;

/// Velocity for a note at its track's own volume.
pub const DEFAULT_VELOCITY: u8 = 100;

/// A note in song ticks: (start, end, pitch, velocity).
type Span = (u32, u32, u8, u8);

/// The song as a Standard MIDI File (Type 1, 960 PPQ). The caller saves it.
pub fn write(p: &Project, which: Notes) -> Vec<u8> {
    let a = &*p.arrangement.at_bpm(p.bpm);
    let channels = channels(a);
    let nes = (which == Notes::NesPlays).then(|| a.song_snapshot(p.target, 0));
    let mut tracks = vec![conductor(p)];
    for (i, l) in a.lanes.iter().enumerate() {
        let notes: Vec<Span> = match &nes {
            None => written(a, i),
            Some(snap) => match a.console(l, p.target) {
                Some(c) => snap.lanes[c].iter().map(|n| (n.start, n.end, n.pitch, velocity(n.volume))).collect(),
                // No voice: the NES leaves it out.
                None => continue,
            },
        };
        tracks.push(part_track(l, channels[i], &notes));
    }
    let mut f = b"MThd".to_vec();
    f.extend(6u32.to_be_bytes());
    f.extend(1u16.to_be_bytes());
    f.extend((tracks.len().min(u16::MAX as usize) as u16).to_be_bytes());
    f.extend((PPQ as u16).to_be_bytes());
    for t in tracks.iter().take(u16::MAX as usize) {
        f.extend(b"MTrk");
        f.extend((t.len() as u32).to_be_bytes());
        f.extend(t);
    }
    f
}

/// Whether a part goes on channel 10: its role is Drums (a track with no
/// role, from an older file: it plays on the noise).
pub fn is_drums(l: &Lane) -> bool {
    match l.role {
        Some(r) => r == Role::Drums,
        None => l.voice == chip::voice::VoiceKind::Noise,
    }
}

/// Each part's MIDI channel (0-based), in part order: Drums on 10, the
/// others 1, 2, … skipping 10.
pub fn channels(a: &Arrangement) -> Vec<u8> {
    let mut next = 0u8;
    a.lanes
        .iter()
        .map(|l| {
            if is_drums(l) {
                return DRUM_CHANNEL;
            }
            let c = next;
            next = (next + 1) % 16;
            if next == DRUM_CHANNEL {
                next += 1;
            }
            c
        })
        .collect()
}

/// A note volume (0–15, `None`: the track's own) as a velocity (1–127): the
/// import's `(v * 15 + 63) / 127` read backwards.
pub fn velocity(volume: Option<u8>) -> u8 {
    match volume {
        None => DEFAULT_VELOCITY,
        Some(v) => ((v.min(15) as u32 * 127 + 7) / 15).clamp(1, 127) as u8,
    }
}

/// A noise kit row (the import's `midi::drum_pitch`) as a GM drum key that
/// maps back to it; another noise row takes the nearest kit row's key.
pub fn drum_key(pitch: u8) -> u8 {
    // Each of the 16 rows (36, 40 … 96) and a key `drum_pitch` maps to it.
    const KIT: [(u8, u8); 16] = [
        (36, 35), (40, 36), (44, 41), (48, 45), (52, 48), (56, 38), (60, 39), (64, 60),
        (68, 44), (72, 42), (76, 76), (80, 56), (84, 46), (88, 51), (92, 49), (96, 52),
    ];
    KIT.iter().min_by_key(|(row, _)| (row.abs_diff(pitch), *row)).map_or(pitch, |k| k.1)
}

/// Track `i`'s notes as written: every clip's notes that sound (cut at the
/// clip's end), in song ticks.
fn written(a: &Arrangement, i: usize) -> Vec<Span> {
    a.clips
        .iter()
        .filter(|c| c.lane == i)
        .flat_map(|c| {
            let end = c.end_ticks();
            c.audible_notes().filter_map(move |n| {
                let s = c.start_ticks.saturating_add(n.start);
                let e = s.saturating_add(n.len.max(1)).min(end);
                (s < e).then_some((s, e, n.pitch, velocity(n.volume)))
            })
        })
        .collect()
}

/// Track 0: the tempo map and the meter map. At one tick a time signature
/// comes before a tempo.
fn conductor(p: &Project) -> Vec<u8> {
    let mut ev = Events::default();
    let meter = &p.arrangement.meter;
    ev.at(0, 0, time_signature(meter.song()));
    for c in meter.changes() {
        ev.at(c.tick, 0, time_signature(c.sig));
    }
    for (tick, bpm) in tempos(p) {
        let us = (60_000_000.0 / bpm.max(1.0)).round().clamp(1.0, 0xFF_FFFF as f64) as u32;
        let b = us.to_be_bytes();
        ev.at(tick, 1, vec![0xFF, 0x51, 0x03, b[1], b[2], b[3]]);
    }
    ev.finish()
}

/// A time signature event: numerator, the denominator's power of two, 24
/// MIDI clocks a click, 8 32nds a quarter (the bytes 4/4 always had).
fn time_signature(sig: Sig) -> Vec<u8> {
    vec![0xFF, 0x58, 0x04, sig.num(), sig.den().trailing_zeros() as u8, 24, 8]
}

/// The tempo at each change: the engine's tempo map (its cells of one
/// tempo each), or the song's one tempo.
fn tempos(p: &Project) -> Vec<(u32, f64)> {
    let Some(m) = crate::tempo::map(&p.arrangement) else { return vec![(0, p.bpm as f64)] };
    let mut out: Vec<(u32, f64)> = Vec::new();
    for c in m.cells() {
        let bpm = c.tpc * chip::tables::CPU_HZ_NTSC * 60.0 / PPQ as f64;
        let tick = c.tick.max(0.0).round() as u32;
        match out.last_mut() {
            Some(last) if last.0 == tick => last.1 = bpm,
            Some(last) if (60e6 / last.1).round() == (60e6 / bpm).round() => {}
            _ => out.push((tick, bpm)),
        }
    }
    if out.first().is_none_or(|f| f.0 > 0) {
        out.insert(0, (0, p.bpm as f64));
    }
    out
}

/// One part's track: its name, its program (Samples), its notes.
fn part_track(l: &Lane, ch: u8, notes: &[Span]) -> Vec<u8> {
    let mut ev = Events::default();
    let name = l.name.as_bytes();
    let mut meta = vec![0xFF, 0x03];
    meta.extend(var(name.len() as u32));
    meta.extend(name);
    ev.at(0, 0, meta);
    if l.role == Some(Role::Samples) && ch != DRUM_CHANNEL {
        ev.at(0, 1, vec![0xC0 | ch, SAMPLES_PROGRAM]);
    }
    let drums = ch == DRUM_CHANNEL;
    let mut notes: Vec<Span> = notes.iter().map(|&(s, e, p, v)| (s, e, if drums { drum_key(p) } else { p.min(127) }, v)).collect();
    notes.sort_by_key(|n| (n.0, n.2));
    // One pitch on one channel sounds once at a time in MIDI: the same note
    // again ends the one before (a duplicate is dropped).
    notes.dedup_by(|b, a| a.0 == b.0 && a.2 == b.2);
    for k in 0..notes.len() {
        if let Some(next) = notes[k + 1..].iter().find(|n| n.2 == notes[k].2) {
            notes[k].1 = notes[k].1.min(next.0);
        }
    }
    for (s, e, p, v) in notes {
        // At one tick: note-offs before note-ons.
        ev.at(e, 2, vec![0x80 | ch, p, 0x40]);
        ev.at(s, 3, vec![0x90 | ch, p, v.clamp(1, 127)]);
    }
    ev.finish()
}

/// A track's events: (tick, order at that tick, bytes).
#[derive(Default)]
struct Events(Vec<(u32, u8, Vec<u8>)>);

impl Events {
    fn at(&mut self, tick: u32, order: u8, bytes: Vec<u8>) {
        self.0.push((tick, order, bytes));
    }

    /// The track's bytes, ending with End of Track.
    fn finish(mut self) -> Vec<u8> {
        self.0.sort_by_key(|e| (e.0, e.1));
        let mut out = Vec::new();
        let mut now = 0;
        for (tick, _, b) in self.0 {
            out.extend(var(tick - now));
            now = tick;
            out.extend(b);
        }
        out.extend([0x00, 0xFF, 0x2F, 0x00]);
        out
    }
}

/// A variable-length quantity.
fn var(mut v: u32) -> Vec<u8> {
    v &= 0x0FFF_FFFF;
    let mut out = vec![(v & 0x7F) as u8];
    v >>= 7;
    while v > 0 {
        out.insert(0, (v & 0x7F) as u8 | 0x80);
        v >>= 7;
    }
    out
}
