//! What the status bar says when a project opens (Studio | NES spec §5, SN6).
//!
//! Loading changes nothing (T88): every note and setting comes back as saved,
//! and what the NES can't play is marked as it was before saving. The message
//! says so, in words: "Opened song.cartwave. Nothing was changed: 1 chord the
//! NES plays as one note is kept and marked." With nothing marked it is
//! today's "Opened song.cartwave". A project with no console (Just music) has
//! no marks, so it always gets the short message.

use crate::checker::adapter::project_song;
use crate::checker::{check, Place, Report, Rule, Song};
use crate::file::Project;
use chip::voice::VoiceKind;

/// What a reopened project keeps that the NES plays differently, by kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    /// Chords written on a part with a voice (N-01 on notes): each group of
    /// notes that sound together counts once.
    pub chords: usize,
    /// Drum parts (on the noise voice) with hits at the same time (N-01 on
    /// a noise part): one per part, as the fix list's one row for the beat
    /// (MS5, MS6). Not chords: the words are about drums.
    pub hits: usize,
    /// Parts with a wide sound (K-06: unison, detune or drift).
    pub wide: usize,
    /// Parts the NES leaves out (C-01, C-02, C-03: no voice).
    pub left_out: usize,
    /// Every other mark.
    pub other: usize,
}

impl Kept {
    /// The marks of `report` on `song`, counted by kind (Info never counts).
    pub fn of(song: &Song, report: &Report) -> Self {
        let mut k = Kept::default();
        let mut chord_notes: Vec<Vec<usize>> = vec![Vec::new(); song.tracks.len()];
        let mut hits = Vec::new();
        let mut wide = Vec::new();
        let mut left_out = Vec::new();
        for f in report.marks() {
            match (f.rule, f.place) {
                (Rule::N01, Place::Note { track, .. }) if song.tracks.get(track).is_some_and(|t| t.voice == VoiceKind::Noise) => hits.push(track),
                (Rule::N01, Place::Note { track, note }) if track < song.tracks.len() => chord_notes[track].push(note),
                (Rule::K06, Place::Track(t)) => wide.push(t),
                (Rule::C01 | Rule::C02 | Rule::C03, Place::Track(t)) => left_out.push(t),
                _ => k.other += 1,
            }
        }
        for (t, marked) in chord_notes.iter().enumerate() {
            if !marked.is_empty() {
                k.chords += chords(song, t, marked);
            }
        }
        for v in [&mut wide, &mut left_out, &mut hits] {
            v.sort_unstable();
            v.dedup();
        }
        k.wide = wide.len();
        k.left_out = left_out.len();
        k.hits = hits.len();
        k
    }

    /// Checks `p` as the app does and counts its marks.
    pub fn of_project(p: &Project) -> Self {
        let song = project_song(p);
        let report = check(&song);
        Self::of(&song, &report)
    }

    /// Nothing marked.
    pub fn is_empty(&self) -> bool {
        *self == Kept::default()
    }
}

/// The groups of overlapping notes on track `t` (as the checker finds them,
/// in start order) that hold a marked note.
fn chords(song: &Song, t: usize, marked: &[usize]) -> usize {
    let notes = &song.tracks[t].notes;
    let mut order: Vec<usize> = (0..notes.len()).collect();
    order.sort_by_key(|&n| (notes[n].start, n));
    let mut count = 0;
    let mut held_until = 0u64;
    let mut in_marked_group = false;
    for (i, &n) in order.iter().enumerate() {
        let note = &notes[n];
        let end = note.start.saturating_add(note.len);
        let joins = i > 0 && note.start < held_until;
        if !joins {
            in_marked_group = false;
        }
        if marked.contains(&n) && !in_marked_group {
            count += 1;
            in_marked_group = true;
        }
        held_until = if joins { held_until.max(end) } else { end };
    }
    count
}

fn counted(n: usize, one: &str, many: &str, rest: &str) -> String {
    format!("{n} {} {rest}", if n == 1 { one } else { many })
}

/// The status bar's message on opening `name` with `kept` marked.
pub fn message(name: &str, kept: &Kept) -> String {
    if kept.is_empty() {
        return format!("Opened {name}");
    }
    let mut parts = Vec::new();
    if kept.chords > 0 {
        parts.push(counted(kept.chords, "chord", "chords", "the NES plays as one note"));
    }
    if kept.hits > 0 {
        parts.push(counted(kept.hits, "beat", "beats", "with hits at the same time (the NES plays one)"));
    }
    if kept.wide > 0 {
        parts.push(counted(kept.wide, "wide sound", "wide sounds", "the NES plays as one voice"));
    }
    if kept.left_out > 0 {
        parts.push(counted(kept.left_out, "part", "parts", "the NES leaves out"));
    }
    if kept.other > 0 {
        let (one, many) = if parts.is_empty() { ("thing", "things") } else { ("other thing", "other things") };
        let rest = if kept.other == 1 { "that sounds different on the NES" } else { "that sound different on the NES" };
        parts.push(counted(kept.other, one, many, rest));
    }
    let single = parts.len() == 1 && kept.chords + kept.hits + kept.wide + kept.left_out + kept.other == 1;
    let list = match parts.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => unreachable!("not empty"),
    };
    format!("Opened {name}. Nothing was changed: {list} {} kept and marked.", if single { "is" } else { "are" })
}

/// [`message`] for project `p` opened from a file called `name`.
pub fn opened(name: &str, p: &Project) -> String {
    message(name, &Kept::of_project(p))
}
