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
//! Main's gain and the output filter. Not here, because the model has none
//! yet: MIDI and audio effects (the device chain), and the instrument macros'
//! reach (N-04: "not in use", so only Info). The exporters add the size and
//! the CPU measure (`nsf::export`, `rom::export`).
//!
//! [`Checked::notes`] maps a finding's `Place::Note` back to its clip and
//! note ids; [`Checked`] also holds the marks the views draw, worked out once
//! per check. [`Live`] is the app's per-frame side: it checks when what the
//! checker reads changed, not while an edit is in progress (a drag), and
//! hands on a result only when it differs from the last one.

use std::sync::{Arc, OnceLock};

use super::{check, Automated, Main, Note, Place, Report, Sample, Song, Target, Track};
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
                Place::Device { track, .. } => m.tracks[track] |= DEVICE,
                Place::Track(t) if f.rule == super::Rule::K06 => m.tracks[t] |= DEVICE,
                Place::Strip(t) => m.tracks[t] |= STRIP,
                _ => {}
            }
        }
        pairs.sort_unstable();
        pairs.dedup();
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

/// The checker's song for `a` under `target` (`main_db`: the Main gain;
/// `filter`: the output filter is on), and each track's notes as (clip id,
/// note id), indexed like the song's.
pub fn song_of(a: &Arrangement, target: Target, main_db: f32, filter: bool) -> (Song, Vec<Vec<(u32, u32)>>) {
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
    for (ix, l) in a.lanes.iter().enumerate() {
        let mut t = Track::new(&l.name, l.voice, l.channel);
        let mut refs_of = Vec::new();
        let fixed = l.params[ParamId::Sample as usize];
        let mut on: Vec<_> = clips.iter().filter(|c| c.lane == ix).collect();
        on.sort_by_key(|c| (c.start_ticks, c.id));
        for c in on {
            for n in c.audible_notes() {
                let len = n.len.min(c.len_ticks - n.start);
                let mut note = Note::new(c.start_ticks as u64 + n.start as u64, len as u64, n.pitch);
                note.volume = n.volume;
                if l.voice == VoiceKind::Dpcm || l.channel == Some(LANE_DMC) {
                    // The track's fixed sample, else the row's; none when
                    // that slot is empty (N-08).
                    let s = if fixed >= 0 { fixed as usize } else { chip::samples::sample_for_pitch(n.pitch) };
                    note.sample = (s < SAMPLE_COUNT && refs[s].present).then_some(s);
                }
                t.notes.push(note);
                refs_of.push((c.id, n.id));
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
        ids.push(refs_of);
    }
    song.main = Main { gain_db: main_db, devices: 0, output_filter: filter };
    (song, ids)
}

/// The export's song: [`song_of`] under the project's own target, Main and
/// output filter.
pub fn project_song(p: &Project) -> Song {
    song_of(&p.arrangement, p.target, p.master_db, p.filter != chip::filter::FilterMode::Off).0
}

/// Checks `a` under `target`: the report, the note map and the marks.
pub fn check_project(a: &Arrangement, target: Target, main_db: f32, filter: bool) -> Checked {
    let (song, notes) = song_of(a, target, main_db, filter);
    let mut report = check(&song);
    // A part with no voice type is Studio only: never marked (SN5,
    // d-2026-12-07c-12).
    if a.lanes.iter().any(|l| l.voiceless) {
        report.findings.retain(|f| track_of(f.place).is_none_or(|t| a.lanes.get(t).is_none_or(|l| !l.voiceless)));
    }
    Checked::new(report, notes)
}

/// Changes whenever anything the checker reads changes: the notes, the
/// tracks' names, channels, faders, pans, unison and controls, automation,
/// which sample slots are filled, the target, Main.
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
