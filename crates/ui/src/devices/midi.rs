//! The MIDI effects' note rewrite (DC3; the device-chain spec §3).
//!
//! In Live a MIDI effect sits before the instrument and changes the notes on
//! their way to it (manual ch. 30; ch. 23: signal left to right, a device
//! switched off passes its input through). Here a track's MIDI effects are a
//! pure function from the notes the track's clips hold to the notes it plays,
//! worked out on the UI side when the project changes, never on the audio
//! thread. One function, [`rewrite`], serves every reader, so they read one
//! note list:
//! - the editor: `Arrangement::song_snapshot` (`tracks.rs`), which also feeds
//!   the offline render, and through it the NSF, NSFe and ROM compilers
//!   (`nsf.rs`, `rom.rs`, `hw_export.rs` build from that snapshot);
//! - the checker: `checker::adapter::MIDI_CHAIN` is [`rewrite`].
//!
//! The input is a track's written notes in arrangement ticks, cut at their
//! clip's end, clips in (start, id) order: [`written`], the order the
//! checker reads them in. Each device that is on runs in chain order on the
//! previous one's output ([`run`]). A device that is off is skipped, as if
//! it weren't there. A track with no MIDI effect on keeps today's path in
//! the snapshot ([`played`] returns `None`), so it plays bit for bit as
//! before.
//!
//! Every device is the identity until its ticket fills it in (DC5 Chip Arp,
//! DC6 Chord, DC7 Scale): each changes its own arm of [`run`] to call its
//! module, with the contract on [`ChainNote`]: `source` keeps naming the
//! written note an output note comes from, and `made_by` is the device's id
//! for a note it makes (a Chord's added notes, an arp's steps).

use super::{Device, Kind, MidiKind};
use crate::checker::adapter::{ChainNote, MidiChain};
use crate::checker::Note;
use crate::state::{Arrangement, Clip, Lane};
use std::sync::Arc;

/// A track's written notes as its MIDI chain reads them, and the resolved
/// clip each comes from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Written {
    /// In arrangement ticks, each cut at its clip's end; clips in (start,
    /// id) order, each clip's audible notes in their own order.
    pub notes: Vec<Note>,
    /// Per note: its clip's index in the `clips` given to [`written`].
    pub clip: Vec<usize>,
}

/// Whether `l` has a MIDI effect that is on (else its notes are as written).
pub fn active(l: &Lane) -> bool {
    l.devices.midi.iter().any(|d| d.on)
}

/// Track `ix`'s written notes from `clips` (the arrangement's resolved
/// clips), as the checker's adapter lists them.
pub fn written(clips: &[Arc<Clip>], ix: usize) -> Written {
    let mut on: Vec<(usize, &Arc<Clip>)> = clips.iter().enumerate().filter(|(_, c)| c.lane == ix).collect();
    on.sort_by_key(|(_, c)| (c.start_ticks, c.id));
    let mut w = Written::default();
    for (k, c) in on {
        for n in c.audible_notes() {
            let len = n.len.min(c.len_ticks - n.start);
            let mut note = Note::new(c.start_ticks as u64 + n.start as u64, len as u64, n.pitch);
            note.volume = n.volume;
            w.notes.push(note);
            w.clip.push(k);
        }
    }
    w
}

/// The notes track `ix` of `a` plays, given its written `notes` (arrangement
/// ticks): its MIDI effects that are on, in chain order. A pure function
/// (the same input gives the same notes), and the checker's MIDI chain
/// (`checker::adapter::MidiChain`).
pub fn rewrite(a: &Arrangement, ix: usize, notes: &[Note]) -> Vec<ChainNote> {
    let mut out: Vec<ChainNote> = notes.iter().enumerate().map(|(source, &note)| ChainNote { note, source, made_by: None }).collect();
    let Some(l) = a.lanes.get(ix) else { return out };
    for d in l.devices.midi.iter().filter(|d| d.on) {
        out = run(d, a, ix, out);
    }
    out
}

/// One MIDI effect on the notes before it (`a`, `ix`: the arrangement and
/// the track, for what a device needs to know, such as the tempo map for a
/// frame-locked arp). Every device is the identity until its ticket.
fn run(d: &Device, a: &Arrangement, ix: usize, notes: Vec<ChainNote>) -> Vec<ChainNote> {
    match d.kind {
        // DC5: on the song's frame grid (its tempo and tempo envelope).
        Kind::Midi(MidiKind::ChipArp) => super::chip_arp::run(d, a, ix, &super::chip_arp::Clock::new(a.bpm, crate::tempo::map(a)), notes),
        // DC6: `chord`.
        Kind::Midi(MidiKind::Chord) => super::chord::run(d, a, ix, notes),
        // DC7: `scale`.
        Kind::Midi(MidiKind::Scale) => super::scale::run(d, a.lanes.get(ix), notes),
        // Never in a MIDI chain (the model refuses it); passes through.
        Kind::Audio(_) => notes,
    }
}

/// What the engine plays of track `ix` after its MIDI effects (`chain`: the
/// app's is [`rewrite`], `checker::adapter::MIDI_CHAIN`), grouped by the
/// clip each note comes from (its written note's clip): per clip, its index
/// in `clips` and its notes in **arrangement ticks**, clips in `clips`'
/// order. `None` when the track has no MIDI effect on: its clips play as
/// written (today's path, bit for bit).
pub fn played(a: &Arrangement, clips: &[Arc<Clip>], ix: usize, chain: MidiChain) -> Option<Vec<(usize, Vec<engine::NoteInput>)>> {
    if !active(a.lanes.get(ix)?) {
        return None;
    }
    let w = written(clips, ix);
    let out = chain(a, ix, &w.notes);
    // Clips in `clips`' order (not the chain's), as the snapshot adds them:
    // the engine keeps the later of two notes on one start, so the order
    // must be today's.
    let mut groups: Vec<(usize, Vec<engine::NoteInput>)> = clips.iter().enumerate().filter(|(_, c)| c.lane == ix).map(|(k, _)| (k, Vec::new())).collect();
    let mut slot = vec![usize::MAX; clips.len()];
    for (g, (k, _)) in groups.iter().enumerate() {
        slot[*k] = g;
    }
    let tick = |v: u64| u32::try_from(v).unwrap_or(u32::MAX);
    for cn in &out {
        let Some(&k) = w.clip.get(cn.source) else {
            debug_assert!(false, "a chain note names written note {} of {}", cn.source, w.clip.len());
            continue;
        };
        groups[slot[k]].1.push((tick(cn.note.start), tick(cn.note.len), cn.note.pitch, cn.note.volume));
    }
    Some(groups)
}
