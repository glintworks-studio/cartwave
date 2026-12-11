//! The one path from the project model to the checker (T45, T62; one since
//! T67): the app checks with it after every edit, and the export with it
//! before it writes, so both see the same [`Song`].
//!
//! What it reads: the target, every track in order with the channel it has
//! (`Lane::channel`; the checker decides what plays on the console), each
//! clip's audible notes in arrangement ticks as the engine plays them
//! (`Arrangement::resolved_clips`), fader, pan, unison, the channel controls
//! the hardware rules look at and which parameters are automated, the DPCM
//! samples at the editor's addresses (the built-ins and the imported ones),
//! Main's gain and the output filter, and the device chain (DC8). Not here,
//! because the model has none yet: the instrument macros' reach (N-04: "not
//! in use", so only Info). The exporters add the size and the CPU measure
//! (`nsf::export`, `rom::export`).
//!
//! **The device chain (DC8; device-chain spec §5).** A track's notes reach the
//! checker *after* its MIDI effects: [`MidiChain`] turns the written notes
//! into the notes the track plays, each with the written note it comes from
//! and the device that made it ([`ChainNote`]). The rules judge that output:
//! N-01 marks overlapping notes, on the device that made them (a Chord's
//! chords, on the Chord) or on the written note; a Chip Arp's one note at a
//! time is never marked; the range rules see the moved notes. The checker's
//! own `Track::midi_effects` stays empty, because the notes already are the
//! chain's output. Audio effects that are on become `Track::audio_effects`
//! (K-07, a studio feature, said with what removing them does), and Main's
//! devices that are on its device count (K-10, Info). A device switched off
//! is like a temporary delete (Live 12 manual 23.2.1) and is never counted.
//! `Place::Device { device }` is the device's position in its track's chain
//! in signal order (`Chain::iter`, devices switched off included), so the
//! view that draws the chain can put the mark on the device's header.
//!
//! [`Checked::notes`] maps a finding's `Place::Note` back to its clip and
//! note ids; [`Checked`] also holds the marks the views draw, worked out once
//! per check. [`Live`] is the app's per-frame side: it checks when what the
//! checker reads changed, not while an edit is in progress (a drag), and
//! hands on a result only when it differs from the last one.

use std::sync::{Arc, OnceLock};

use super::{check, Automated, Finding, Main, Note, Place, Report, Rule, Sample, Severity, Song, Target, Track};
use crate::automation::AutoOwner;
use crate::file::Project;
use crate::state::Arrangement;
use chip::driver::{ParamId, LANE_DMC};
use chip::samples::{SampleRef, BUILTIN_COUNT, SAMPLE_COUNT};
use chip::voice::VoiceKind;

/// A checked project: its report, each track's notes as (clip id, note id)
/// indexed like [`Track::notes`], and the marks the views draw.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Checked {
    pub report: Report,
    pub notes: Vec<Vec<(u32, u32)>>,
    marks: Marks,
}

/// The marks as the views read them, worked out once per check (T67): a
/// frame reads them without going through the findings or allocating.
#[derive(Clone, Debug, Default, PartialEq)]
struct Marks {
    /// The clips with a marked note, sorted.
    clips: Vec<u32>,
    /// Per clip (sorted by clip id), its marked notes' ids, sorted.
    notes: Vec<(u32, Vec<u32>)>,
    /// Per track: [`HEADER`], [`DEVICE`], [`STRIP`].
    tracks: Vec<u8>,
    /// The marked devices: (track, position in its chain), sorted (DC8).
    devices: Vec<(usize, usize)>,
}

const HEADER: u8 = 1;
const DEVICE: u8 = 2;
const STRIP: u8 = 4;

impl Checked {
    /// The result of checking: the report and its note map, with the marks.
    pub fn new(report: Report, notes: Vec<Vec<(u32, u32)>>) -> Self {
        let tracks = notes.len().max(report.findings.iter().filter_map(|f| track_of(f.place)).map(|i| i + 1).max().unwrap_or(0));
        let mut m = Marks { tracks: vec![0; tracks], ..Default::default() };
        let mut pairs = Vec::new();
        for f in report.marks() {
            if let Some(i) = track_of(f.place) {
                m.tracks[i] |= HEADER;
            }
            match f.place {
                Place::Note { track, note } => {
                    if let Some(&p) = notes.get(track).and_then(|v| v.get(note)) {
                        pairs.push(p);
                    }
                }
                Place::Device { track, device } => {
                    m.tracks[track] |= DEVICE;
                    m.devices.push((track, device));
                }
                Place::Track(t) if f.rule == super::Rule::K06 => m.tracks[t] |= DEVICE,
                Place::Strip(t) => m.tracks[t] |= STRIP,
                _ => {}
            }
        }
        pairs.sort_unstable();
        pairs.dedup();
        m.devices.sort_unstable();
        m.devices.dedup();
        for (clip, note) in pairs {
            match m.notes.last_mut() {
                Some((c, v)) if *c == clip => v.push(note),
                _ => m.notes.push((clip, vec![note])),
            }
        }
        m.clips = m.notes.iter().map(|(c, _)| *c).collect();
        Self { report, notes, marks: m }
    }

    /// The marks (not Info) on track `i`'s header: the track itself, its
    /// notes, devices and strip.
    pub fn track_marks(&self, i: usize) -> impl Iterator<Item = &super::Finding> {
        self.report.marks().filter(move |f| track_of(f.place) == Some(i))
    }

    /// Whether track `i`'s header carries a mark (any of [`Self::track_marks`]).
    pub fn track_marked(&self, i: usize) -> bool {
        self.flags(i) & HEADER != 0
    }

    /// Whether note `note` of clip `clip` carries a mark.
    pub fn note_marked(&self, clip: u32, note: u32) -> bool {
        self.marked_notes(clip).binary_search(&note).is_ok()
    }

    /// Ids of the marked notes of clip `clip`, sorted.
    pub fn marked_notes(&self, clip: u32) -> &[u32] {
        match self.marks.notes.binary_search_by_key(&clip, |(c, _)| *c) {
            Ok(i) => &self.marks.notes[i].1,
            Err(_) => &[],
        }
    }

    /// The clips with a marked note, sorted.
    pub fn marked_clips(&self) -> &[u32] {
        &self.marks.clips
    }

    /// Whether clip `clip` has a marked note (its header carries the mark).
    pub fn clip_marked(&self, clip: u32) -> bool {
        self.marks.clips.binary_search(&clip).is_ok()
    }

    /// Whether track `i` has a mark on one of its devices (a MIDI or audio
    /// effect, or a studio control of its instrument).
    pub fn device_marked(&self, i: usize) -> bool {
        self.flags(i) & DEVICE != 0
    }

    /// Whether the device at `position` in track `i`'s chain (signal order,
    /// `Chain::iter`) carries a mark: its header shows it (DC8: K-07 on an
    /// audio effect, N-01 on the MIDI effect that makes chords).
    pub fn device_at_marked(&self, i: usize, position: usize) -> bool {
        self.marks.devices.binary_search(&(i, position)).is_ok()
    }

    /// The marks on the device at `position` in track `i`'s chain, in report
    /// order (what its header says when it is pointed at).
    pub fn device_marks(&self, i: usize, position: usize) -> impl Iterator<Item = &super::Finding> {
        self.report.marks().filter(move |f| f.place == Place::Device { track: i, device: position })
    }

    /// Whether track `i`'s mixer strip (fader, pan) carries a mark.
    pub fn strip_marked(&self, i: usize) -> bool {
        self.flags(i) & STRIP != 0
    }

    fn flags(&self, i: usize) -> u8 {
        self.marks.tracks.get(i).copied().unwrap_or(0)
    }
}

/// The track a place belongs to, if any.
pub fn track_of(p: Place) -> Option<usize> {
    match p {
        Place::Track(i) | Place::Strip(i) | Place::Note { track: i, .. } | Place::Device { track: i, .. } => Some(i),
        _ => None,
    }
}

/// The built-in samples' places in the DPCM area (fixed; built once).
fn builtin_refs() -> &'static [SampleRef; SAMPLE_COUNT] {
    static REFS: OnceLock<[SampleRef; SAMPLE_COUNT]> = OnceLock::new();
    REFS.get_or_init(|| {
        let mut rom = Box::new([0u8; chip::dmc::ROM_SIZE]);
        chip::samples::build(&mut rom)
    })
}

/// One note after a track's MIDI effects: what the track plays (DC8; the
/// device-chain spec §5: the rules run on the chain's output).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChainNote {
    /// The note as played, in arrangement ticks. Its `sample` is left to the
    /// adapter (worked out from the played pitch, N-08).
    pub note: Note,
    /// The written note it comes from: its index in the notes the chain was
    /// given. A note the chain makes (a Chord's added note, an arp step)
    /// names the written note it was made from.
    pub source: usize,
    /// The MIDI effect (its device id in the track's chain) that made this
    /// note, when it isn't the written note one for one: a Chord's added
    /// notes, a Chip Arp's steps. `None`: the written note, untouched or
    /// moved one for one (Scale).
    pub made_by: Option<u32>,
}

/// A track's MIDI chain as the checker reads it: given the arrangement, the
/// track's index and its written notes (in arrangement ticks, in the order of
/// [`Checked::notes`]), the notes it plays after its MIDI effects that are on.
/// A pure function: the same input gives the same notes. The note rewrite
/// (DC3, `devices/midi.rs`) plugs in here through [`MIDI_CHAIN`], so the app,
/// the export and the checker read one note list.
pub type MidiChain = fn(&Arrangement, usize, &[Note]) -> Vec<ChainNote>;

/// The chain that changes nothing: every written note as it is.
pub fn written(_: &Arrangement, _: usize, notes: &[Note]) -> Vec<ChainNote> {
    notes.iter().enumerate().map(|(source, &note)| ChainNote { note, source, made_by: None }).collect()
}

/// The MIDI chain the app's checker and the export's song use. Until the
/// note rewrite exists (DC3) the editor plays the written notes, so the
/// checker reads them: a MIDI effect changes nothing yet, and there is
/// nothing to mark for it. DC3 points this at its rewrite.
pub const MIDI_CHAIN: MidiChain = crate::devices::midi::rewrite;

/// The checker's song for `a` under `target` (`main_db`: the Main gain;
/// `filter`: the output filter is on), and each track's notes as (clip id,
/// note id), indexed like the song's.
pub fn song_of(a: &Arrangement, target: Target, main_db: f32, filter: bool) -> (Song, Vec<Vec<(u32, u32)>>) {
    let b = build(a, target, main_db, filter, MIDI_CHAIN);
    (b.song, b.notes)
}

/// What [`build`] knows beyond the song: where each note and effect came from.
struct Built {
    song: Song,
    /// Per track, per played note: the written note's (clip id, note id).
    notes: Vec<Vec<(u32, u32)>>,
    /// Per track, per played note: the MIDI effect that made it.
    made_by: Vec<Vec<Option<u32>>>,
    /// Per track, per entry of `Track::audio_effects`: its chain position.
    audio: Vec<Vec<usize>>,
}

fn build(a: &Arrangement, target: Target, main_db: f32, filter: bool, chain: MidiChain) -> Built {
    let mut song = Song::new(target);
    // Where each sample is: the built-ins (always there) and the imported
    // ones, placed as the export places them.
    let mut refs = *builtin_refs();
    let user = crate::dpcm::bank(&a.samples);
    refs[BUILTIN_COUNT..].copy_from_slice(&user.refs);
    for (i, r) in refs.iter().enumerate().filter(|(_, r)| r.present) {
        song.samples.push(Sample { name: chip::samples::NAMES[i].into(), address: super::DPCM_BASE + r.addr_reg as u32 * 64, length: r.len_reg as u32 * 16 + 1 });
    }
    let clips = a.resolved_clips();
    let mut ids = Vec::with_capacity(a.lanes.len());
    let mut made = Vec::with_capacity(a.lanes.len());
    let mut audio = Vec::with_capacity(a.lanes.len());
    for (ix, l) in a.lanes.iter().enumerate() {
        let mut t = Track::new(&l.name, l.voice, l.channel);
        let mut written = Vec::new();
        let mut refs_of = Vec::new();
        let fixed = l.params[ParamId::Sample as usize];
        let mut on: Vec<_> = clips.iter().filter(|c| c.lane == ix).collect();
        on.sort_by_key(|c| (c.start_ticks, c.id));
        for c in on {
            for n in c.audible_notes() {
                let len = n.len.min(c.len_ticks - n.start);
                let mut note = Note::new(c.start_ticks as u64 + n.start as u64, len as u64, n.pitch);
                note.volume = n.volume;
                written.push(note);
                refs_of.push((c.id, n.id));
            }
        }
        // The notes the track plays: after its MIDI effects (DC8).
        let dpcm = l.voice == VoiceKind::Dpcm || l.channel == Some(LANE_DMC);
        let mut played_refs = Vec::with_capacity(written.len());
        let mut by = Vec::with_capacity(written.len());
        for cn in chain(a, ix, &written) {
            let Some(&r) = refs_of.get(cn.source) else {
                debug_assert!(false, "a chain note names written note {} of {}", cn.source, refs_of.len());
                continue;
            };
            let mut note = cn.note;
            note.sample = None;
            if dpcm {
                // The track's fixed sample, else the row's; none when
                // that slot is empty (N-08).
                let s = if fixed >= 0 { fixed as usize } else { chip::samples::sample_for_pitch(note.pitch) };
                note.sample = (s < SAMPLE_COUNT && refs[s].present).then_some(s);
            }
            t.notes.push(note);
            played_refs.push(r);
            by.push(cn.made_by);
        }
        // The audio effects that are on (K-07), and where each sits.
        let first = l.devices.midi.len();
        let mut at = Vec::new();
        for (k, d) in l.devices.audio.iter().enumerate().filter(|(_, d)| d.on) {
            if let Some(fx) = d.audio_effect() {
                t.audio_effects.push(fx);
                at.push(first + k);
            }
        }
        t.fader_db = l.vol_db;
        t.pan = l.pan;
        t.unison = l.unison.voices;
        t.detune = l.unison.detune;
        t.drift = if crate::params::has_drift(l.voice) { l.unison.drift } else { 0 }; // T81: no Drift on the noise or the DPCM, so no K-06 for it
        let owner = AutoOwner::Track(l.id);
        for id in a.automation.automated(owner) {
            // T58b: only what the track plays. A channel track has no fader
            // lane (a kept envelope is never heard); its pan, Unison and
            // Drift envelopes count when they leave the neutral value, as
            // they then move it off the console (`Automation::console`).
            if !crate::automation::valid_for(&id, l.voice, l.channel.is_some()) {
                continue;
            }
            let peak = |lo, hi| a.automation.get(&(owner, id.clone())).map_or(0, |e| e.points.iter().map(|p| chip::auto::quantise(p.v, lo, hi).abs()).max().unwrap_or(0));
            let what = match id.as_str() {
                "track.gain" => Automated::Fader,
                "track.pan" if peak(-(engine::studio::PAN_MAX as i32), engine::studio::PAN_MAX as i32) != 0 => Automated::Pan,
                "voice.unison" => {
                    t.unison = t.unison.max(peak(1, engine::studio::UNISON_MAX as i32) as u8);
                    continue;
                }
                "voice.drift" => {
                    t.drift = t.drift.max(peak(0, engine::studio::DRIFT_MAX as i32) as u8);
                    continue;
                }
                "voice.detune" => {
                    t.detune = t.detune.max(peak(0, engine::studio::DETUNE_MAX as i32) as u8);
                    continue;
                }
                "track.pan" => continue,
                _ => Automated::Control,
            };
            if !t.automation.contains(&what) {
                t.automation.push(what);
            }
        }
        let param = |p: ParamId| l.params[p as usize];
        match l.voice {
            VoiceKind::Saw => t.saw_rate = param(ParamId::Rate).clamp(0, 63) as u8,
            VoiceKind::Pulse => {
                t.hw_envelope = param(ParamId::Envelope) != 0;
                t.sweep = param(ParamId::Sweep) != 0;
            }
            VoiceKind::Noise => t.hw_envelope = param(ParamId::Envelope) != 0,
            _ => {}
        }
        song.tracks.push(t);
        ids.push(played_refs);
        made.push(by);
        audio.push(at);
    }
    // Main's devices that are on (K-10: after the chip mix; Info).
    let devices = a.main_devices.iter().filter(|d| d.on).count();
    song.main = Main { gain_db: main_db, devices, output_filter: filter };
    Built { song, notes: ids, made_by: made, audio }
}

/// The export's song: [`song_of`] under the project's own target, Main and
/// output filter.
pub fn project_song(p: &Project) -> Song {
    song_of(&p.arrangement.at_bpm(p.bpm), p.target, p.master_db, p.filter != chip::filter::FilterMode::Off).0
}

/// Checks `a` under `target`: the report, the note map and the marks.
pub fn check_project(a: &Arrangement, target: Target, main_db: f32, filter: bool) -> Checked {
    check_project_with(a, target, main_db, filter, MIDI_CHAIN)
}

/// [`check_project`] with the MIDI chain `chain` (DC8: tests hand it the
/// notes a chain would play; DC3 its rewrite).
pub fn check_project_with(a: &Arrangement, target: Target, main_db: f32, filter: bool, chain: MidiChain) -> Checked {
    let b = build(a, target, main_db, filter, chain);
    let mut report = check(&b.song);
    on_devices(a, &b, &mut report);
    let notes = b.notes;
    // A part with no voice type is Studio only: never marked (SN5,
    // d-2026-12-07c-12).
    if a.lanes.iter().any(|l| l.voiceless) {
        report.findings.retain(|f| track_of(f.place).is_none_or(|t| a.lanes.get(t).is_none_or(|l| !l.voiceless)));
    }
    Checked::new(report, notes)
}

/// Puts the device marks where the chain view draws them (DC8): K-07 on its
/// audio effect's chain position, in words that say what removing it does;
/// N-01 on overlapping notes that a MIDI effect made, once, on that effect
/// (a written note that only overlaps notes the effect made counts as the
/// effect's too). Other findings keep their place and order.
fn on_devices(a: &Arrangement, b: &Built, report: &mut Report) {
    let notes_of = |t: usize| b.song.tracks.get(t).map_or(&[][..], |t| &t.notes[..]);
    let maker = |t: usize, n: usize| -> Option<u32> {
        let by = b.made_by.get(t)?;
        if let Some(id) = by.get(n).copied().flatten() {
            return Some(id);
        }
        let ns = notes_of(t);
        let me = ns.get(n)?;
        let over = |m: &Note| m.start < me.start.saturating_add(me.len) && me.start < m.start.saturating_add(m.len);
        let mut others = (0..ns.len()).filter(|&m| m != n && over(&ns[m])).peekable();
        others.peek()?;
        let mut first = None;
        for m in others {
            let id = by.get(m).copied().flatten()?;
            first.get_or_insert(id);
        }
        first
    };
    let position = |t: usize, id: u32| a.lanes.get(t).and_then(|l| l.devices.iter().position(|d| d.id == id));
    // Whether a track has a studio mark other than its audio effects (the
    // K-07 words then don't promise the NES sound back on their own).
    let other_studio = |t: usize| report.findings.iter().any(|f| f.studio && f.rule != Rule::K07 && track_of(f.place) == Some(t));
    let others: Vec<bool> = (0..b.song.tracks.len()).map(other_studio).collect();
    let mut seen: Vec<(usize, u32)> = Vec::new();
    let mut out = Vec::with_capacity(report.findings.len());
    for mut f in report.findings.drain(..) {
        match (f.rule, f.place) {
            (Rule::K07, Place::Device { track, device }) => {
                if let Some(&pos) = b.audio.get(track).and_then(|v| v.get(device)) {
                    f.place = Place::Device { track, device: pos };
                    if let Some(d) = a.lanes[track].devices.iter().nth(pos) {
                        let count = b.song.tracks[track].audio_effects.len();
                        f.message = k07_words(&a.lanes[track].name, d.kind.name(), count, others[track]);
                    }
                }
            }
            (Rule::N01, Place::Note { track, note }) => {
                if let Some(id) = maker(track, note) {
                    if seen.contains(&(track, id)) {
                        continue;
                    }
                    seen.push((track, id));
                    let (Some(pos), Some(d)) = (position(track, id), a.lanes.get(track).and_then(|l| l.devices.get(id))) else {
                        out.push(f);
                        continue;
                    };
                    let what = match d.kind {
                        crate::devices::Kind::Midi(crate::devices::MidiKind::Chord) => "the Chord makes chords".to_string(),
                        k => format!("the {} plays notes over each other", k.name()),
                    };
                    f = Finding {
                        rule: Rule::N01,
                        severity: Severity::Mark,
                        studio: true,
                        place: Place::Device { track, device: pos },
                        message: format!("\"{}\": {what}, and the NES plays one note at a time on a part.", a.lanes[track].name),
                        fit: f.fit,
                    };
                }
            }
            _ => {}
        }
        out.push(f);
    }
    report.findings = out;
}

/// K-07 in plain words (the fix list shows them without the part's name):
/// what the effect does to the part, and that removing it brings back the
/// NES sound; with more than one audio effect, all of them; with other
/// studio marks on the part, those too.
fn k07_words(part: &str, effect: &str, count: usize, others: bool) -> String {
    let remove = match count {
        0 | 1 => format!("the {effect}"),
        n => format!("its {n} audio effects"),
    };
    let rest = if others { ", and fixing the rest listed for this part," } else { "" };
    format!("\"{part}\": the {effect} is an audio effect, and the NES has none, so this part plays on the Studio side. Removing {remove}{rest} brings back its NES sound.")
}

/// Changes whenever anything the checker reads changes: the notes, the
/// tracks' names, channels, faders, pans, unison and controls, automation,
/// which sample slots are filled, the target, Main, and every device chain
/// (`Arrangement::content_key` hashes them, DC1).
pub fn key(a: &Arrangement, target: Target, main_db: f32, filter: bool) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (a.content_key(target), a.automation.content_hash(), target, main_db.to_bits(), filter).hash(&mut h);
    for l in &a.lanes {
        (&l.name, l.channel, l.vol_db.to_bits(), l.pan, l.unison.voices, l.unison.detune, l.unison.drift, l.params, l.voiceless).hash(&mut h);
    }
    a.samples.len().hash(&mut h);
    for s in &a.samples {
        s.is_some().hash(&mut h);
    }
    h.finish()
}

/// The app's checker, frame by frame (T67).
///
/// - While an edit is in progress (a note or clip drag, a gesture), nothing
///   is checked and the marks stay as they were: a drag changes the notes
///   every frame, and the drop (which resolves overlaps) is what the
///   checker has to judge. The first frame after it checks the result.
/// - Otherwise it checks when [`key`] changed, and hands on the result only
///   when it differs from the one before: the views redraw their marks only
///   when the marks change.
#[derive(Debug, Default)]
pub struct Live {
    key: Option<u64>,
    checked: Arc<Checked>,
    checks: u64,
}

impl Live {
    /// One frame. `busy`: an edit is in progress. `Some`: a new result.
    pub fn sync(&mut self, a: &Arrangement, target: Target, main_db: f32, filter: bool, busy: bool) -> Option<Arc<Checked>> {
        if busy {
            return None;
        }
        let key = key(a, target, main_db, filter);
        if self.key == Some(key) {
            return None;
        }
        self.key = Some(key);
        self.checks += 1;
        let checked = check_project(a, target, main_db, filter);
        if checked == *self.checked {
            return None;
        }
        self.checked = Arc::new(checked);
        Some(self.checked.clone())
    }

    /// The last result.
    pub fn checked(&self) -> &Arc<Checked> {
        &self.checked
    }

    /// How many checks ran (for tests and the bench).
    pub fn checks(&self) -> u64 {
        self.checks
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checker::Rule;

    fn note(id: u32, start: u32, pitch: u8) -> crate::notes::Note {
        crate::notes::Note { id, start, len: 240, pitch, volume: None, fx: Default::default() }
    }

    /// The legacy eight tracks with a chord on Pulse 1: N-01 on both notes'
    /// later one, mapped back to its clip and note ids.
    #[test]
    fn a_chord_on_a_channel_marks_its_note() {
        let mut a = Arrangement::empty();
        let id = a.add_clip(0, 0, 960);
        let c = a.clip_mut(id).unwrap();
        c.notes = vec![note(1, 0, 60), note(2, 0, 64)];
        c.next_note_id = 3;
        let (n1, n2) = (1, 2);
        let k = check_project(&a, Target::FamicomVrc6, 0.0, false);
        let marked: Vec<bool> = [n1, n2].iter().map(|&n| k.note_marked(id, n)).collect();
        assert_eq!(marked.iter().filter(|m| **m).count(), 1, "{:?}", k.report);
        assert!(k.track_marks(0).any(|f| f.rule == Rule::N01));
        assert!(k.track_marks(1).next().is_none(), "Pulse 2 is clean");
    }

    /// Spec §2 / C-01, C-03: under NES the VRC6 tracks have no channel; a
    /// studio track is marked; no target: nothing to say.
    #[test]
    fn the_target_and_channels_reach_the_checker() {
        let mut a = Arrangement::empty();
        let k = check_project(&a, Target::Nes2A03, 0.0, false);
        for i in 5..8 {
            assert!(k.track_marks(i).any(|f| f.rule == Rule::C01), "track {i}");
        }
        a.make_studio(2);
        let k = check_project(&a, Target::FamicomVrc6, 0.0, false);
        assert!(k.track_marks(2).any(|f| f.rule == Rule::C03));
        assert!(check_project(&a, Target::None, 0.0, false).report.findings.is_empty());
        // The report lines: a summary, then the marks in words; rule IDs and
        // Info lines only in the report's Details… (SN10, spec §7.2).
        let lines = crate::checker_lines(&k.report);
        assert!(lines[0].starts_with("1 thing sounds different on the NES"), "{lines:?}");
        assert_eq!(lines[1], k.report.marks().next().unwrap().message, "{lines:?}");
        assert_eq!(lines.len(), 2, "the marks only: {lines:?}");
        assert!(lines.iter().all(|l| !l.contains("C-03") && !l.contains("Info")), "{lines:?}");
        assert!(crate::checker_lines(&check_project(&Arrangement::empty(), Target::FamicomVrc6, 0.0, false).report).is_empty(), "no mark: no problem line");
    }

    /// K-06 and K-08 from the model's fields.
    #[test]
    fn unison_fader_and_pan_reach_the_checker() {
        let mut a = Arrangement::empty();
        a.lanes[0].unison.voices = 3;
        a.lanes[1].vol_db = -3.0;
        a.lanes[3].pan = 7;
        let k = check_project(&a, Target::FamicomVrc6, 0.0, false);
        assert!(k.track_marks(0).any(|f| f.rule == Rule::K06 && f.studio));
        assert!(k.track_marks(1).any(|f| f.rule == Rule::K08 && !f.studio), "the fader: a Mark");
        assert!(k.track_marks(3).any(|f| f.rule == Rule::K08 && f.studio), "pan: a studio feature");
    }

    /// T58b: K-08 and K-06 from automation. A pan envelope off centre and a
    /// Unison envelope above 1 are marked as studio features; a centred pan
    /// envelope isn't; a kept fader envelope on a channel track (no lane,
    /// never heard) isn't marked.
    #[test]
    fn pan_and_unison_automation_reach_the_checker() {
        use crate::automation::Envelope;
        let mut a = Arrangement::empty();
        let env = |v: &[(u32, f32)]| Envelope::new(v.iter().map(|&(t, v)| crate::automation::Pt::new(t, v)).collect());
        let id = |a: &Arrangement, i: usize| AutoOwner::Track(a.lanes[i].id);
        let (t0, t1, t2) = (id(&a, 0), id(&a, 1), id(&a, 2));
        *a.automation.edit(&(t0, "track.pan".into())) = env(&[(0, 0.0), (960, -40.0)]);
        *a.automation.edit(&(t1, "track.pan".into())) = env(&[(0, 0.0), (960, 0.2)]);
        *a.automation.edit(&(t1, "track.gain".into())) = env(&[(0, -6.0)]);
        *a.automation.edit(&(t2, "voice.unison".into())) = env(&[(0, 1.0), (960, 3.0)]);
        let k = check_project(&a, Target::FamicomVrc6, 0.0, false);
        assert!(k.track_marks(0).any(|f| f.rule == Rule::K08 && f.studio), "pan automation off centre");
        assert!(!k.track_marks(1).any(|f| f.rule == Rule::K08), "a centred pan envelope; a fader envelope with no lane");
        assert!(k.track_marks(2).any(|f| f.rule == Rule::K06 && f.studio), "Unison automation");
        assert_eq!((a.console(&a.lanes[0], Target::FamicomVrc6), a.console(&a.lanes[1], Target::FamicomVrc6), a.console(&a.lanes[2], Target::FamicomVrc6)), (None, Some(1), None), "the checker's studio marks are where the track plays");
    }

    /// T58: the marks reach what draws them: the note, its clip, the
    /// device (a studio control), the strip; a clean track has none.
    #[test]
    fn marks_reach_notes_clips_devices_and_strips() {
        let mut a = Arrangement::empty();
        let id = a.add_clip(0, 0, 960);
        let c = a.clip_mut(id).unwrap();
        c.notes = vec![note(1, 0, 60), note(2, 0, 64)];
        c.next_note_id = 3;
        a.lanes[0].unison.voices = 3;
        a.lanes[1].vol_db = -3.0;
        let k = check_project(&a, Target::FamicomVrc6, 0.0, false);
        assert_eq!(k.marked_notes(id).len(), 1);
        assert_eq!(k.marked_clips(), &[id]);
        assert!(k.clip_marked(id) && !k.clip_marked(id + 1));
        assert!(k.device_marked(0) && !k.device_marked(1), "K-06 on Pulse 1's device");
        assert!(k.strip_marked(1) && !k.strip_marked(0));
        assert!(!k.device_marked(3) && !k.strip_marked(3));
    }

    /// T67: the cached marks say what the findings say, track by track and
    /// note by note (the old per-draw queries, written out).
    #[test]
    fn the_cached_marks_are_the_findings_marks() {
        let mut a = Arrangement::empty();
        let id = a.add_clip(0, 0, 960);
        let c = a.clip_mut(id).unwrap();
        c.notes = vec![note(1, 0, 60), note(2, 0, 64), note(3, 480, 1), note(4, 480, 127), note(5, 700, 70)];
        c.next_note_id = 6;
        let id2 = a.add_clip(1, 0, 960);
        a.clip_mut(id2).unwrap().notes = vec![note(1, 0, 60), note(2, 120, 62)];
        a.lanes[2].pan = 5;
        a.lanes[4].unison.voices = 2;
        a.make_studio(6);
        for t in [Target::Nes2A03, Target::FamicomVrc6, Target::None] {
            let k = check_project(&a, t, 0.0, false);
            for i in 0..a.lanes.len() {
                assert_eq!(k.track_marked(i), k.track_marks(i).next().is_some(), "{t:?} track {i}");
                let device = k.report.marks().any(|f| match f.place {
                    Place::Device { track, .. } => track == i,
                    Place::Track(x) => x == i && f.rule == Rule::K06,
                    _ => false,
                });
                assert_eq!(k.device_marked(i), device, "{t:?} track {i}");
                assert_eq!(k.strip_marked(i), k.report.marks().any(|f| f.place == Place::Strip(i)), "{t:?} track {i}");
            }
            for c in &a.clips {
                for n in &c.notes {
                    let want = k.report.marks().any(|f| match f.place {
                        Place::Note { track, note } => k.notes.get(track).and_then(|v| v.get(note)) == Some(&(c.id, n.id)),
                        _ => false,
                    });
                    assert_eq!(k.note_marked(c.id, n.id), want, "{t:?} clip {} note {}", c.id, n.id);
                }
                assert_eq!(k.clip_marked(c.id), !k.marked_notes(c.id).is_empty());
            }
        }
        let k = check_project(&a, Target::FamicomVrc6, 0.0, false);
        assert!(k.note_marked(id, 2) && k.clip_marked(id), "a chord: {:?}", k.report);
        assert!(!k.marked_clips().is_empty() && k.track_marked(2) && k.strip_marked(2));
    }

    /// T67: a drag changes the notes every frame; the checker waits for the
    /// drop and then judges what the drop left, the same as a full check.
    /// Until then the marks are the ones from before the drag.
    #[test]
    fn a_drag_is_checked_when_it_ends() {
        let mut a = Arrangement::empty();
        let id = a.add_clip(0, 0, 1920);
        let c = a.clip_mut(id).unwrap();
        c.notes = vec![note(1, 0, 60), note(2, 480, 62), note(3, 960, 64)];
        c.next_note_id = 4;
        let mut live = Live::default();
        let first = live.sync(&a, Target::FamicomVrc6, 0.0, false, false).expect("the first check");
        assert!(first.marked_notes(id).is_empty());
        // The drag: note 1 over note 2, frame by frame (piano_roll.rs `on_drag`).
        a.editing_notes = Some((id, vec![1]));
        for start in [120, 240, 360, 480] {
            a.clip_mut(id).unwrap().notes[0].start = start;
            assert!(live.sync(&a, Target::FamicomVrc6, 0.0, false, true).is_none(), "nothing while it drags");
        }
        assert_eq!(live.checks(), 1, "no check during the drag");
        assert_eq!(**live.checked(), *first, "the marks stay as they were");
        // The drop: the dragged note wins (`finish_drag`), and the next frame
        // checks it.
        a.editing_notes = None;
        let c = a.clip_mut(id).unwrap();
        let mut next = c.next_note_id;
        crate::notes::resolve(true, &mut c.notes, &[1], &mut next);
        c.next_note_id = next;
        let _ = live.sync(&a, Target::FamicomVrc6, 0.0, false, false);
        assert_eq!(live.checks(), 2);
        assert_eq!(**live.checked(), check_project(&a, Target::FamicomVrc6, 0.0, false), "after the drop: a full check's result");
        // A fader drag (a gesture) that ends below 0 dB on a console track:
        // marked once it ends (K-08), not while it moves.
        for db in [-1.0, -2.0, -3.0] {
            a.lanes[1].vol_db = db;
            assert!(live.sync(&a, Target::FamicomVrc6, 0.0, false, true).is_none());
        }
        let got = live.sync(&a, Target::FamicomVrc6, 0.0, false, false).expect("new marks");
        assert_eq!(*got, check_project(&a, Target::FamicomVrc6, 0.0, false));
        assert!(got.strip_marked(1) && got.track_marked(1), "{:?}", got.report);
        assert_eq!(live.checks(), 3);
    }

    /// T67: an edit the checker doesn't see differently hands on nothing (no
    /// redraw); one it does hands on the new marks.
    #[test]
    fn the_marks_are_handed_on_only_when_they_change() {
        let mut a = Arrangement::empty();
        let id = a.add_clip(0, 0, 960);
        a.clip_mut(id).unwrap().notes = vec![note(1, 0, 60)];
        let mut live = Live::default();
        assert!(live.sync(&a, Target::FamicomVrc6, 0.0, false, false).is_some());
        assert!(live.sync(&a, Target::FamicomVrc6, 0.0, false, false).is_none(), "nothing changed");
        // A new revision of the clip with the same notes: checked, the same.
        let _ = a.clip_mut(id);
        assert!(live.sync(&a, Target::FamicomVrc6, 0.0, false, false).is_none());
        assert_eq!(live.checks(), 2);
        // A chord: new marks.
        a.clip_mut(id).unwrap().notes.push(note(2, 0, 64));
        let k = live.sync(&a, Target::FamicomVrc6, 0.0, false, false).expect("a mark");
        assert!(k.note_marked(id, 2));
    }

    // ---- The export's song (T62's tests, on the one adapter) ----

    fn load(rel: &str) -> Project {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        crate::file::load(&root.join(rel)).unwrap()
    }

    #[test]
    fn a_corpus_project_maps_track_for_track_and_note_for_note() {
        let p = load("docs/songs/v6/layout_0.chipdaw");
        let s = project_song(&p);
        assert_eq!(s.target, p.target);
        assert_eq!(s.tracks.len(), p.arrangement.lanes.len());
        for (ix, (t, l)) in s.tracks.iter().zip(&p.arrangement.lanes).enumerate() {
            assert_eq!((t.voice, t.channel, t.name.as_str()), (l.voice, l.channel, l.name.as_str()));
            let want: usize = p.arrangement.clips.iter().filter(|c| c.lane == ix).map(|c| c.audible_notes().count()).sum();
            assert_eq!(t.notes.len(), want, "{}", l.name);
        }
        assert!(s.samples.len() >= BUILTIN_COUNT, "the built-in kit");
        assert!(s.samples.iter().all(|x| x.address >= 0xC000 && x.address % 64 == 0));
    }

    #[test]
    fn a_studio_track_and_a_fader_are_marked_through_the_adapter() {
        let mut p = load("docs/songs/v6/layout_0.chipdaw");
        let clean = check(&project_song(&p));
        assert!(clean.of(Rule::C03).next().is_none() && clean.of(Rule::K08).next().is_none(), "{clean:?}");
        let i = p.arrangement.lanes.iter().position(|l| l.channel.is_some()).unwrap();
        p.arrangement.lanes[i].vol_db = -6.0;
        assert!(check(&project_song(&p)).of(Rule::K08).next().is_some(), "a fader below 0 dB on a console track");
        p.arrangement.lanes[i].vol_db = 0.0;
        p.arrangement.lanes[i].channel = None;
        assert!(check(&project_song(&p)).of(Rule::C03).next().is_some(), "a studio track under a target");
    }

    #[test]
    fn a_dpcm_note_on_an_empty_slot_has_no_sample() {
        let mut p = load("docs/songs/v6/layout_0.chipdaw");
        p.arrangement.samples.clear();
        let i = p.arrangement.lanes.iter().position(|l| l.voice == VoiceKind::Dpcm).expect("a DPCM track");
        p.arrangement.lanes[i].params[ParamId::Sample as usize] = -1;
        let id = p.arrangement.next_id;
        p.arrangement.push_clip(crate::state::Clip::new(id, i, 0, 480, "x".into(), vec![crate::notes::Note::new(1, 0, 120, 36 + BUILTIN_COUNT as u8)]));
        let s = project_song(&p);
        assert!(s.tracks[i].notes.iter().any(|n| n.sample.is_none()));
        assert!(check(&s).of(Rule::N08).next().is_some());
    }

    /// T67: the app and the export read one song.
    #[test]
    fn the_app_and_the_export_check_the_same_song() {
        let p = load("docs/songs/v6/layout_0.chipdaw");
        let filter = p.filter != chip::filter::FilterMode::Off;
        let (song, _) = song_of(&p.arrangement, p.target, p.master_db, filter);
        let k = check_project(&p.arrangement, p.target, p.master_db, filter);
        assert_eq!(check(&project_song(&p)), check(&song));
        assert_eq!(check(&song), k.report);
    }
}
