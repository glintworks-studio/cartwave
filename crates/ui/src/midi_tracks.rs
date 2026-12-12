//! MIDI import as tracks (BATCH4B_PROMPT.md §6, VISION.md "Importing MIDI"):
//! a `.mid` dropped on the arrangement (or File ▸ Import ▸ MIDI File…) adds
//! **one track per MIDI part** to the song; nothing already there changes.
//!
//! - **The plan** (`plan`): each part's name, its note count, the voice type
//!   it gets (drums → Noise, a part named "DPCM"/"Samples" → DPCM, with two or
//!   more melodic parts the lowest → Triangle, the rest → Pulse) and what it
//!   would break under the active hardware profile (`conflicts`).
//! - **Where** (`Target`): on empty space, new tracks after the last one; onto
//!   a track, the first part's clip goes on that track and the other parts get
//!   new tracks right below it (as the reference does with a multi-part file,
//!   unverified in the manual: logged B4B-D17). The clips start at the drop
//!   position, snapped to the bar.
//! - **How** (`Mode`): **Studio** plays everything as written on studio tracks;
//!   **Fit** assigns the profile's free channels (locked tracks), folds notes
//!   into each channel's range and reduces chords to one note at a time, or,
//!   with `arp`, turns each chord into a fast arpeggio (one note per frame
//!   tick, the classic chip trick). Parts left without a free channel stay
//!   studio tracks, so nothing is lost; the report says so.
//! - **Asking** (VISION principle 6): under no profile nothing conflicts and
//!   the parts arrive as studio tracks; under a profile, if every part fits
//!   they arrive locked with no question; otherwise the caller asks (Import as
//!   studio tracks · Fit to hardware · Fit, chords as arpeggios · Cancel).
//!
//! SN3 (Studio | NES spec §3): the app no longer asks that question. Each
//! part's role and voice come from `voices.rs`, which imports through
//! `Mode::Studio` (every note as written) and then puts each part on its
//! voice; `Mode::Fit`, `reduce` and `arpeggiate` stay for the fix list (SN4).

use std::sync::Arc;

use chip::voice::VoiceKind;

use crate::midi::{MidiSong, Unused};
use crate::notes::{Note, NoteFx, RowKind};
use crate::state::{Arrangement, Clip, MeterMap, Target as HwTarget, MAX_SONG_TICKS, PPQ};

/// (start, end, pitch, velocity) at 960 PPQ.
pub type Span = (u32, u32, u8, u8);

/// One part of the file, as a track to be.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedPart {
    pub name: String,
    pub kind: VoiceKind,
    pub notes: Vec<Span>,
    /// The most notes sounding at once.
    pub poly: usize,
    /// From the part's first bar to the end of its last note (ticks).
    pub first: u32,
    pub len: u32,
    /// A drum part: MIDI channel 10, or a percussion program (`voices.rs`).
    pub drum: bool,
}

impl PlannedPart {
    pub fn count(&self) -> usize {
        self.notes.len()
    }
}

/// What a part would break under a profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Conflict {
    /// No free channel of its type (the budget).
    NoChannel,
    /// Chords or overlaps: a channel plays one note at a time.
    Chords,
    /// Notes outside the channel's range.
    Range(usize),
}

impl Conflict {
    pub fn text(&self) -> String {
        match self {
            Conflict::NoChannel => "no free voice".into(),
            Conflict::Chords => "chords".into(),
            Conflict::Range(n) => format!("{n} notes out of range"),
        }
    }
}

/// Where the parts land.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    /// New tracks after the last one.
    End,
    /// The first part onto track `i`, the others on new tracks below it.
    Onto(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Studio,
    /// Fit to hardware; `arp`: chords become fast arpeggios.
    Fit { arp: bool },
}

fn max_poly(notes: &[Span]) -> usize {
    let mut ends: Vec<u32> = Vec::new();
    let mut best = 0;
    for n in notes {
        ends.retain(|&e| e > n.0);
        ends.push(n.1.max(n.0 + 1));
        best = best.max(ends.len());
    }
    best
}

/// The file's parts as tracks: the melodic parts in file order, then the
/// drum parts in file order (SN3: each drum part on its own, so a second
/// one can become Samples; they were merged into one "Drums" part before).
/// A channel-10 part's keys go to the noise kit's rows; a part on another
/// channel with a percussion program (`voices::is_percussion_program`) is a
/// drum part with its notes as written.
pub fn plan(song: &MidiSong) -> Vec<PlannedPart> {
    plan_in(song, &MeterMap::default())
}

/// [`plan`] with each part's whole-bar trim in `meter`'s bars (batch 5 spec
/// §2.6: the file's map for a new song from the file; the song's for an
/// import into it). [`plan`] is this in 4/4.
pub fn plan_in(song: &MidiSong, meter: &MeterMap) -> Vec<PlannedPart> {
    let part = |name, kind, notes| part_in(name, kind, notes, meter);
    let parts = song.parts();
    let name_of = |t: usize, ch: u8| song.track_names.get(t).filter(|n| !n.is_empty()).cloned().unwrap_or_else(|| format!("Track {} ch {}", t + 1, ch + 1));
    let is_dpcm = |t: usize| song.track_names.get(t).map(|n| n.to_lowercase()).is_some_and(|n| n.contains("dpcm") || n.contains("sample"));
    let mut out: Vec<PlannedPart> = Vec::new();
    let mut drums: Vec<PlannedPart> = Vec::new();
    for p in parts.iter() {
        if p.1 == 9 {
            let notes: Vec<Span> = p.2.iter().map(|n| (n.0, n.1, crate::midi::drum_pitch(n.2), n.3)).collect();
            let name = song.track_names.get(p.0).filter(|n| !n.is_empty()).cloned().unwrap_or_else(|| "Drums".into());
            let mut d = part(name, VoiceKind::Noise, notes);
            d.drum = true;
            drums.push(d);
            continue;
        }
        if song.program(p.0, p.1).is_some_and(crate::voices::is_percussion_program) {
            let mut d = part(name_of(p.0, p.1), VoiceKind::Noise, p.2.clone());
            d.drum = true;
            drums.push(d);
            continue;
        }
        let kind = if is_dpcm(p.0) { VoiceKind::Dpcm } else { VoiceKind::Pulse };
        out.push(part(name_of(p.0, p.1), kind, p.2.clone()));
    }
    // With two or more melodic parts, the lowest is the bass (triangle).
    let melodic: Vec<usize> = out.iter().enumerate().filter(|(_, p)| p.kind == VoiceKind::Pulse).map(|(i, _)| i).collect();
    if melodic.len() >= 2 {
        let avg = |p: &PlannedPart| p.notes.iter().map(|n| n.2 as f32).sum::<f32>() / p.notes.len().max(1) as f32;
        if let Some(&b) = melodic.iter().min_by(|a, b| avg(&out[**a]).total_cmp(&avg(&out[**b]))) {
            out[b].kind = VoiceKind::Triangle;
        }
    }
    out.extend(drums);
    out.retain(|p| !p.notes.is_empty());
    out
}

/// What an import of `song` leaves out, in plain words for the status line,
/// "; "-separated (empty when nothing): the tempo changes after the first (a
/// song has one tempo) and the notes that end past bar `MAX_SONG_BARS`, the
/// end of a song (`part` drops them). `new_song`: File ▸ New from MIDI File…,
/// where the song takes the file's first tempo; else an import or a drop into
/// a song, which keeps its own tempo. The old arranger said both (RT2).
/// The time signatures are as [`left_out_in`] says them, an import into a
/// 4/4 song with no changes.
pub fn left_out(song: &MidiSong, new_song: bool) -> String {
    let four_four = MeterMap::default();
    left_out_in(song, (!new_song).then_some(&four_four))
}

/// [`left_out`], with the meter (batch 5 spec §2.6, Q7 a, d-2026-12-10-22
/// and -54): `into` is the open song's map for an import or a drop (`None`:
/// a new song from the file, which takes the file's map). Either way,
/// events no song can hold are named: a denominator other than 1, 2, 4, 8
/// or 16 (or a numerator out of 1-99) and a change past the end of a song.
/// An import keeps the song's map, so when the file states a meter that
/// differs from it, one plain sentence ends the words ([`meter_words`]),
/// after a period: "…; 2 tempo changes ignored (the song keeps its own
/// tempo). This file is in 6/8. Its notes were placed in your song's 4/4
/// bars." The rest are lowercase phrases, "; "-separated.
pub fn left_out_in(song: &MidiSong, into: Option<&MeterMap>) -> String {
    let s = |n: usize| if n == 1 { "" } else { "s" };
    let was = |n: usize| if n == 1 { "wasn't" } else { "weren't" };
    let mut out = Vec::new();
    let changes = song.tempo_events.saturating_sub(1);
    if changes > 0 {
        let keeps = if into.is_none() { "the first tempo" } else { "its own tempo" };
        out.push(format!("{changes} tempo change{} ignored (the song keeps {keeps})", s(changes)));
    }
    let unused = song.unused();
    let odd: Vec<String> = unused
        .iter()
        .filter_map(|u| match *u {
            Unused::Signature(n, p) => Some(Unused::text(n, p)),
            Unused::PastEnd => None,
        })
        .collect();
    if !odd.is_empty() {
        out.push(format!("{} time signature{} ({}) {} used", odd.len(), s(odd.len()), odd.join(", "), was(odd.len())));
    }
    let past = unused.len() - odd.len();
    if past > 0 {
        out.push(format!("{past} time signature change{} past bar {}, the end of a song, dropped", s(past), crate::state::MAX_SONG_BARS));
    }
    let dropped = song.parts().iter().flat_map(|p| p.2.iter()).filter(|n| n.1 > MAX_SONG_TICKS).count();
    if dropped > 0 {
        out.push(format!("{dropped} note{} past bar {}, the end of a song, dropped", s(dropped), crate::state::MAX_SONG_BARS));
    }
    let phrases = out.join("; ");
    match into.and_then(|m| meter_words(&song.meter(), m, !song.time_signatures.is_empty())) {
        Some(w) => with_left_out(phrases, &w),
        None => phrases,
    }
}

/// The sentence an import says when the file's map `file` isn't the song's
/// `song`: "This file is in 6/8. Its notes were placed in your song's 4/4
/// bars." The file's changes are counted ("in 3/4 with 2 time signature
/// changes"); a song with changes of its own has "your song's bars". None
/// when the file states no time signature (`stated`), when the maps match,
/// or when the file's only signature is the song's own (the owner's
/// readings, d-2026-12-10-54).
pub fn meter_words(file: &MeterMap, song: &MeterMap, stated: bool) -> Option<String> {
    let n = file.changes().len();
    if !stated || file == song || (n == 0 && file.song() == song.song()) {
        return None;
    }
    let with = match n {
        0 => String::new(),
        1 => " with 1 time signature change".into(),
        _ => format!(" with {n} time signature changes"),
    };
    let bars = if song.changes().is_empty() { format!("{} bars", song.song().text()) } else { "bars".into() };
    Some(format!("This file is in {}{with}. Its notes were placed in your song's {bars}.", file.song().text()))
}

/// `report` with `left_out`'s words after it: a lowercase phrase after
/// "; ", a sentence (it starts with a capital: [`meter_words`]) after ". ",
/// so a drop's whole report stays one line.
pub fn with_left_out(report: String, left_out: &str) -> String {
    let sentence = left_out.starts_with(|c: char| c.is_uppercase());
    match (report.is_empty(), left_out.is_empty()) {
        (_, true) => report,
        (true, false) => left_out.to_string(),
        (false, false) if sentence => format!("{report}. {left_out}"),
        (false, false) => format!("{report}; {left_out}"),
    }
}

/// One part from its notes (sorted; the clip's first bar and length), in
/// 4/4 bars.
pub fn part(name: String, kind: VoiceKind, notes: Vec<Span>) -> PlannedPart {
    part_in(name, kind, notes, &MeterMap::default())
}

/// [`part`] in `meter`'s bars: the clip starts on the bar line at or before
/// the first note and ends on the bar line at or after the last note's end,
/// at least the first bar long (a short bar is a bar).
pub fn part_in(name: String, kind: VoiceKind, mut notes: Vec<Span>, meter: &MeterMap) -> PlannedPart {
    notes.retain(|n| n.1 <= MAX_SONG_TICKS);
    notes.sort_by_key(|n| (n.0, n.2));
    let first = notes.first().map_or(0, |n| meter.floor_to_bar(n.0 as i64).max(0) as u32);
    let last = notes.iter().map(|n| n.1).max().unwrap_or(first);
    let end = match meter.bar_at(last as i64) {
        b if b.start == last as i64 => last,
        b => b.end() as u32,
    };
    let len = end.saturating_sub(first).max(meter.bar_at(first as i64).len);
    PlannedPart { name, kind, poly: max_poly(&notes), notes, first, len, drum: false }
}

/// The playable range of console channel `c`'s rows (melodic channels).
fn range_of(c: usize) -> Option<(u8, u8)> {
    match RowKind::for_lane(c) {
        RowKind::Piano { play_lo, play_hi, .. } => Some((play_lo, play_hi)),
        _ => None,
    }
}

/// The channels each part would get under profile `p` (free ones of its
/// type, in part order), given the song's tracks: `None` = no free channel.
pub fn channels_for(parts: &[PlannedPart], a: &Arrangement, p: HwTarget) -> Vec<Option<usize>> {
    let mut taken: Vec<usize> = a.lanes.iter().filter_map(|l| l.channel).collect();
    parts
        .iter()
        .map(|part| {
            // A pulse part may also take a VRC6 pulse or the saw when the
            // profile has them.
            let mut cands: Vec<usize> = crate::tracks::channels_of(part.kind).to_vec();
            if part.kind == VoiceKind::Pulse {
                cands.extend([5, 6, 7]);
            }
            let c = cands.into_iter().find(|c| p.has_channel(*c) && !taken.contains(c));
            if let Some(c) = c {
                taken.push(c);
            }
            c
        })
        .collect()
}

/// What each part would break under profile `p` (empty: it fits). Under no
/// profile (studio only) nothing conflicts.
pub fn conflicts(parts: &[PlannedPart], a: &Arrangement, p: HwTarget) -> Vec<Vec<Conflict>> {
    if p == HwTarget::None {
        return vec![Vec::new(); parts.len()];
    }
    let chans = channels_for(parts, a, p);
    parts
        .iter()
        .zip(chans)
        .map(|(part, c)| {
            let mut v = Vec::new();
            let Some(c) = c else { return vec![Conflict::NoChannel] };
            if part.poly > 1 {
                v.push(Conflict::Chords);
            }
            if let Some((lo, hi)) = range_of(c) {
                let n = part.notes.iter().filter(|n| n.2 < lo || n.2 > hi).count();
                if n > 0 {
                    v.push(Conflict::Range(n));
                }
            }
            v
        })
        .collect()
}

/// Whether anything conflicts (the dialog is shown only then).
pub fn any_conflict(c: &[Vec<Conflict>]) -> bool {
    c.iter().any(|v| !v.is_empty())
}

/// Ticks per frame tick at `bpm` (the arpeggio step: one note per frame).
pub fn ticks_per_frame(bpm: f32) -> u32 {
    let frames_per_sec = chip::tables::FRAME_HZ_NTSC;
    ((PPQ as f64 * bpm as f64 / 60.0 / frames_per_sec).round() as u32).max(1)
}

/// One note at a time: at a shared start the highest note wins (a melody's
/// top line; for the triangle bass the lowest), and a note ends where the
/// next begins.
pub fn reduce(notes: &[Span], keep_low: bool) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::with_capacity(notes.len());
    let mut i = 0;
    while i < notes.len() {
        let start = notes[i].0;
        let mut j = i;
        while j < notes.len() && notes[j].0 == start {
            j += 1;
        }
        let pick = notes[i..j].iter().copied().reduce(|a, b| if (keep_low && b.2 < a.2) || (!keep_low && b.2 > a.2) { b } else { a }).unwrap();
        if let Some(last) = out.last_mut() {
            if last.1 > start {
                last.1 = start;
            }
        }
        out.push(pick);
        i = j;
    }
    out.retain(|n| n.1 > n.0);
    out
}

/// Chords into fast arpeggios: while several notes sound, one plays at a
/// time, cycling through them low to high every `step` ticks (a frame tick).
pub fn arpeggiate(notes: &[Span], step: u32) -> Vec<Span> {
    let mut cuts: Vec<u32> = notes.iter().flat_map(|n| [n.0, n.1]).collect();
    cuts.sort_unstable();
    cuts.dedup();
    let mut out: Vec<Span> = Vec::new();
    for w in cuts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let mut held: Vec<Span> = notes.iter().filter(|n| n.0 <= a && n.1 >= b && n.1 > a).copied().collect();
        if held.is_empty() {
            continue;
        }
        held.sort_by_key(|n| n.2);
        held.dedup_by_key(|n| n.2);
        if held.len() == 1 {
            let n = held[0];
            // Continue the same note across a cut when nothing else changed.
            if let Some(last) = out.last_mut() {
                if last.1 == a && last.2 == n.2 && last.3 == n.3 {
                    last.1 = b;
                    continue;
                }
            }
            out.push((a, b, n.2, n.3));
            continue;
        }
        let mut t = a;
        let mut k = 0;
        while t < b {
            let n = held[k % held.len()];
            let e = (t + step).min(b);
            out.push((t, e, n.2, n.3));
            t = e;
            k += 1;
        }
    }
    out
}

/// Notes folded into `(lo, hi)` by octaves; returns how many moved.
fn fold(notes: &mut [Span], range: Option<(u8, u8)>) -> usize {
    let Some((lo, hi)) = range else { return 0 };
    let mut moved = 0;
    for n in notes.iter_mut() {
        let mut q = n.2;
        while q < lo && q <= 127 - 12 {
            q += 12;
        }
        while q > hi && q >= 12 {
            q -= 12;
        }
        moved += usize::from(q != n.2);
        n.2 = q;
    }
    moved
}

/// Adds the parts to `a` at tick `at` (snapped by the caller), `target` and
/// `mode` as above, under profile `p` at `bpm`. Returns the report and the
/// indices of the tracks that got clips. Every existing clip and track keeps
/// its content (new tracks shift the ones below them, as Insert Track does).
#[allow(clippy::too_many_arguments)]
pub fn import(a: &mut Arrangement, parts: &[PlannedPart], at: u32, target: Target, mode: Mode, p: HwTarget, bpm: f32, pick_colour: &mut dyn FnMut(VoiceKind) -> crate::theme::tokens::Rgba) -> (String, Vec<usize>) {
    let mut report = Vec::new();
    let mut lanes = Vec::new();
    let chans = match mode {
        Mode::Fit { .. } if p != HwTarget::None => channels_for(parts, a, p),
        _ => vec![None; parts.len()],
    };
    // Under a profile with nothing conflicting the parts arrive locked; with
    // Studio they stay studio tracks.
    let mut next = match target {
        Target::End => a.lanes.len(),
        Target::Onto(i) => i.min(a.lanes.len()),
    };
    for (k, part) in parts.iter().enumerate() {
        let onto = matches!(target, Target::Onto(_)) && k == 0;
        let lane = if onto {
            next
        } else {
            let at_ix = match target {
                Target::End => a.lanes.len(),
                Target::Onto(_) => next + 1,
            };
            // Fit: a new track takes its channel's voice (a pulse part on a
            // VRC6 pulse or the saw; Batch 5: they were made as Pulse tracks,
            // which can't lock there, and silently stayed studio tracks).
            let kind = match mode {
                Mode::Fit { .. } => chans.get(k).copied().flatten().map_or(part.kind, VoiceKind::of_lane),
                Mode::Studio => part.kind,
            };
            let i = a.insert_track(at_ix, kind, pick_colour(kind));
            a.lanes[i].name = part.name.chars().take(crate::user_presets::MAX_NAME).collect();
            i
        };
        next = lane;
        let mut notes = part.notes.clone();
        let mut how = String::new();
        let chan = chans.get(k).copied().flatten();
        let lane_kind = a.lanes[lane].voice;
        if let Mode::Fit { arp } = mode {
            // The channel this part plays on: its own (locked), or the type's
            // first for the range check of a studio leftover.
            let range = range_of(chan.unwrap_or(lane_kind.lane()));
            if part.poly > 1 {
                notes = if arp && part.kind != VoiceKind::Noise {
                    how.push_str("chords as arpeggios, ");
                    arpeggiate(&notes, ticks_per_frame(bpm))
                } else {
                    how.push_str("chords reduced, ");
                    reduce(&notes, part.kind == VoiceKind::Triangle)
                };
            }
            let moved = fold(&mut notes, range);
            if moved > 0 {
                how.push_str(&format!("{moved} notes folded into range, "));
            }
            match chan {
                Some(c) if (!onto || a.lanes[lane].channel.is_none()) && a.lanes[lane].voice == VoiceKind::of_lane(c) && a.channel_owner(crate::ids::Chan(c)).is_none() => {
                    a.set_channel(lane, c);
                    how.push_str(&format!("on {}", crate::tracks::channel_name(c)));
                }
                None => how.push_str("no free voice: Studio only"),
                // The part's own track (dropped onto) can't take the voice.
                Some(_) => how.push_str("its part can't take that voice: Studio only"),
            }
        }
        let first = part.first;
        let ns: Vec<Note> = notes
            .iter()
            .enumerate()
            .map(|(i, n)| Note {
                id: i as u32 + 1,
                start: n.0.saturating_sub(first),
                len: (n.1 - n.0).max(1),
                pitch: n.2,
                volume: Some(((n.3 as u32 * 15 + 63) / 127).clamp(1, 15) as u8),
                fx: NoteFx::default(),
            })
            .collect();
        let start = at.saturating_add(first).min(MAX_SONG_TICKS.saturating_sub(part.len));
        let id = a.next_id;
        a.next_id += 1;
        a.clips.push(Arc::new(Clip::new(id, lane, start, part.len, part.name.clone(), ns)));
        lanes.push(lane);
        let how = how.trim_end_matches(", ").to_string();
        report.push(if how.is_empty() { format!("{} ({} notes)", part.name, part.count()) } else { format!("{} ({} notes, {how})", part.name, part.count()) });
    }
    (report.join("; "), lanes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::TICKS_PER_BAR;
    use crate::theme::tokens::Rgba;

    fn p(name: &str, kind: VoiceKind, notes: Vec<Span>) -> PlannedPart {
        part(name.into(), kind, notes)
    }

    fn chordy() -> PlannedPart {
        // C-E-G for a beat, then D alone.
        p("Keys", VoiceKind::Pulse, vec![(0, 960, 60, 100), (0, 960, 64, 100), (0, 960, 67, 100), (960, 1920, 62, 90)])
    }

    #[test]
    fn studio_only_never_conflicts_and_a_profile_finds_chords_range_and_budget() {
        let a = Arrangement::new_project();
        let parts = vec![chordy(), p("Bass", VoiceKind::Triangle, vec![(0, 960, 10, 100)])];
        assert!(!any_conflict(&conflicts(&parts, &a, HwTarget::None)));
        let mut locked = Arrangement::empty(); // every channel taken
        let c = conflicts(&parts, &locked, HwTarget::FamicomVrc6);
        assert_eq!(c[0], vec![Conflict::NoChannel]);
        locked.lanes.truncate(1); // only Pulse 1 taken
        let c = conflicts(&parts, &locked, HwTarget::Nes2A03);
        assert_eq!(c[0], vec![Conflict::Chords]);
        assert!(matches!(c[1][..], [Conflict::Range(1)]), "{c:?}");
    }

    #[test]
    fn reduce_keeps_one_note_at_a_time() {
        let r = reduce(&chordy().notes, false);
        assert_eq!(r, vec![(0, 960, 67, 100), (960, 1920, 62, 90)]);
        assert_eq!(max_poly(&r), 1);
        let low = reduce(&chordy().notes, true);
        assert_eq!(low[0].2, 60);
    }

    #[test]
    fn arpeggios_cycle_the_chord_one_frame_at_a_time() {
        let step = ticks_per_frame(150.0);
        assert_eq!(step, 40, "960 PPQ at 150 BPM: 40 ticks per 60.1 Hz frame");
        let r = arpeggiate(&chordy().notes, step);
        assert_eq!(max_poly(&r), 1);
        assert_eq!(&r[..4].iter().map(|n| (n.0, n.2)).collect::<Vec<_>>(), &[(0, 60), (40, 64), (80, 67), (120, 60)]);
        assert_eq!(*r.last().unwrap(), (960, 1920, 62, 90), "a lone note stays whole");
        // The chord's time is covered exactly.
        assert_eq!(r.iter().filter(|n| n.0 < 960).map(|n| n.1 - n.0).sum::<u32>(), 960);
    }

    #[test]
    fn importing_adds_tracks_and_leaves_the_song() {
        let mut a = Arrangement::new_project();
        let before_tracks = a.lanes.len();
        let c0 = a.add_clip(0, 0, TICKS_PER_BAR);
        let before = a.clip(c0).unwrap().clone();
        let parts = vec![chordy(), p("Bass", VoiceKind::Triangle, vec![(0, 960, 40, 100)])];
        let mut col = |_| Rgba::hex(0x4FA8E0);
        let (rep, lanes) = import(&mut a, &parts, 2 * TICKS_PER_BAR, Target::End, Mode::Studio, HwTarget::None, 150.0, &mut col);
        assert_eq!(a.lanes.len(), before_tracks + 2);
        assert_eq!(lanes, vec![before_tracks, before_tracks + 1]);
        assert_eq!(a.lanes[before_tracks].name, "Keys");
        assert!(a.lanes[before_tracks..].iter().all(|l| l.channel.is_none()), "studio tracks");
        let keys = a.clips.iter().find(|c| c.lane == before_tracks).unwrap();
        assert_eq!((keys.start_ticks, keys.notes.len()), (2 * TICKS_PER_BAR, 4), "as written, at the drop bar");
        assert_eq!(*a.clip(c0).unwrap(), before, "the old clip is untouched");
        assert!(rep.contains("Keys (4 notes)"));
    }

    #[test]
    fn onto_a_track_puts_the_first_part_there_and_the_rest_below() {
        let mut a = Arrangement::new_project();
        let n = a.lanes.len();
        let parts = vec![chordy(), p("Bass", VoiceKind::Triangle, vec![(0, 960, 40, 100)])];
        let mut col = |_| Rgba::hex(0x4FA8E0);
        let (_, lanes) = import(&mut a, &parts, 0, Target::Onto(1), Mode::Studio, HwTarget::None, 150.0, &mut col);
        assert_eq!(lanes, vec![1, 2]);
        assert_eq!(a.lanes.len(), n + 1);
        assert_eq!(a.lanes[2].name, "Bass");
    }

    #[test]
    fn fit_locks_free_channels_and_makes_parts_playable() {
        let mut a = Arrangement::new_project(); // studio tracks only: every channel free
        let parts = vec![chordy(), p("Bass", VoiceKind::Triangle, vec![(0, 960, 10, 100)])];
        let mut col = |_| Rgba::hex(0x4FA8E0);
        let n = a.lanes.len();
        let (rep, lanes) = import(&mut a, &parts, 0, Target::End, Mode::Fit { arp: false }, HwTarget::Nes2A03, 150.0, &mut col);
        assert_eq!((a.lanes[lanes[0]].channel, a.lanes[lanes[1]].channel), (Some(0), Some(2)), "{rep}");
        let keys = a.clips.iter().find(|c| c.lane == n).unwrap();
        assert_eq!(keys.notes.len(), 2, "the chord reduced");
        let bass = a.clips.iter().find(|c| c.lane == n + 1).unwrap();
        let (lo, _) = range_of(2).unwrap();
        assert!(bass.notes[0].pitch >= lo, "folded into the triangle's range");
        // Arpeggios.
        let mut b = Arrangement::new_project();
        let (_, l2) = import(&mut b, &parts[..1], 0, Target::End, Mode::Fit { arp: true }, HwTarget::Nes2A03, 150.0, &mut col);
        let arp = b.clips.iter().find(|c| c.lane == l2[0]).unwrap();
        assert!(arp.notes.len() > 20, "a beat of 40-tick steps plus the D");
    }

    /// Batch 5: under 2A03 + VRC6, pulse parts past the two 2A03 pulses go
    /// onto the VRC6 pulses and the saw, as `channels_for` plans (they were
    /// left as studio Pulse tracks without a word).
    #[test]
    fn fit_puts_extra_pulse_parts_on_the_vrc6() {
        let mut a = Arrangement::empty();
        a.lanes.clear();
        let parts: Vec<PlannedPart> = (0..5).map(|i| p(&format!("Lead {i}"), VoiceKind::Pulse, vec![(0, 960, 60 + i as u8, 100)])).collect();
        let mut col = |_| Rgba::hex(0x4FA8E0);
        let (rep, lanes) = import(&mut a, &parts, 0, Target::End, Mode::Fit { arp: false }, HwTarget::FamicomVrc6, 150.0, &mut col);
        let locks: Vec<Option<usize>> = lanes.iter().map(|&l| a.lanes[l].channel).collect();
        assert_eq!(locks, vec![Some(0), Some(1), Some(5), Some(6), Some(7)], "{rep}");
        assert_eq!(a.lanes[lanes[4]].voice, VoiceKind::Saw);
        assert!(rep.contains("on Pulse 1") && rep.contains("on Extra pulse 1"), "{rep}");
    }
}
