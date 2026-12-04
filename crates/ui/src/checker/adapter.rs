//! The adapter from the project model to the checker's [`Song`] (T45): what
//! the app checks after every edit, and where each finding's note lives.
//!
//! Every track goes in, in order, with the channel it has (`Lane::channel`):
//! the checker decides what plays on the console. Notes are each clip's
//! audible notes in arrangement ticks; [`Checked::notes`] maps a finding's
//! `Place::Note` back to its clip and note ids. Per-instrument facts the
//! model doesn't hold yet (the instrument macros' reach, N-04) are left at
//! "not in use": they only ever give Info lines.

use super::{check, Automated, Main, Note, Place, Report, Song, Track};
use crate::automation::AutoOwner;
use crate::state::{Arrangement, Target};
use chip::driver::ParamId;
use chip::voice::VoiceKind;

/// A checked project: the song the checker saw, its report, and each
/// track's notes as (clip id, note id), indexed like [`Track::notes`].
#[derive(Clone, Debug, Default)]
pub struct Checked {
    pub report: Report,
    pub notes: Vec<Vec<(u32, u32)>>,
}

impl Checked {
    /// The marks (not Info) on track `i`'s header: the track itself, its
    /// notes, devices and strip.
    pub fn track_marks(&self, i: usize) -> impl Iterator<Item = &super::Finding> {
        self.report.marks().filter(move |f| track_of(f.place) == Some(i))
    }

    /// Whether note `note` of clip `clip` carries a mark.
    pub fn note_marked(&self, clip: u32, note: u32) -> bool {
        self.report.marks().any(|f| match f.place {
            Place::Note { track, note: n } => self.notes.get(track).and_then(|v| v.get(n)) == Some(&(clip, note)),
            _ => false,
        })
    }
}

impl Checked {
    /// Ids of the marked notes of clip `clip` (computed once per draw).
    pub fn marked_notes(&self, clip: u32) -> Vec<u32> {
        let mut v: Vec<u32> = self
            .report
            .marks()
            .filter_map(|f| match f.place {
                Place::Note { track, note } => self.notes.get(track).and_then(|v| v.get(note)).copied().filter(|(c, _)| *c == clip).map(|(_, n)| n),
                _ => None,
            })
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// The clips with a marked note, sorted.
    pub fn marked_clips(&self) -> Vec<u32> {
        let mut v: Vec<u32> = self
            .report
            .marks()
            .filter_map(|f| match f.place {
                Place::Note { track, note } => self.notes.get(track).and_then(|v| v.get(note)).map(|(c, _)| *c),
                _ => None,
            })
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// Whether clip `clip` has a marked note (its header carries the mark).
    pub fn clip_marked(&self, clip: u32) -> bool {
        self.report.marks().any(|f| match f.place {
            Place::Note { track, note } => self.notes.get(track).and_then(|v| v.get(note)).is_some_and(|(c, _)| *c == clip),
            _ => false,
        })
    }

    /// Whether track `i` has a mark on one of its devices (a MIDI or audio
    /// effect, or a studio control of its instrument).
    pub fn device_marked(&self, i: usize) -> bool {
        self.report.marks().any(|f| match f.place {
            Place::Device { track, .. } => track == i,
            Place::Track(t) => t == i && f.rule == super::Rule::K06,
            _ => false,
        })
    }

    /// Whether track `i`'s mixer strip (fader, pan) carries a mark.
    pub fn strip_marked(&self, i: usize) -> bool {
        self.report.marks().any(|f| f.place == Place::Strip(i))
    }
}

/// The track a place belongs to, if any.
pub fn track_of(p: Place) -> Option<usize> {
    match p {
        Place::Track(i) | Place::Strip(i) | Place::Note { track: i, .. } | Place::Device { track: i, .. } => Some(i),
        _ => None,
    }
}

/// The checker's song for `a` under `target` (`main_db`: the Main gain;
/// `filter`: the output filter is on).
pub fn song_of(a: &Arrangement, target: Target, main_db: f32, filter: bool) -> (Song, Vec<Vec<(u32, u32)>>) {
    let mut song = Song::new(target);
    let mut refs = Vec::with_capacity(a.lanes.len());
    for (i, l) in a.lanes.iter().enumerate() {
        let mut t = Track::new(&l.name, l.voice, l.channel);
        let mut ids = Vec::new();
        let mut clips: Vec<_> = a.clips.iter().filter(|c| c.lane == i).collect();
        clips.sort_by_key(|c| (c.start_ticks, c.id));
        for c in clips {
            for n in c.audible_notes() {
                let len = n.len.min(c.len_ticks - n.start);
                let mut note = Note::new(c.start_ticks as u64 + n.start as u64, len as u64, n.pitch);
                note.volume = n.volume;
                if l.voice == VoiceKind::Dpcm {
                    note.sample = sample_of(a, l, n.pitch);
                }
                t.notes.push(note);
                ids.push((c.id, n.id));
            }
        }
        t.fader_db = l.vol_db;
        t.pan = l.pan;
        t.unison = l.unison.voices;
        t.detune = l.unison.detune;
        t.drift = l.unison.drift;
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
        refs.push(ids);
    }
    song.main = Main { gain_db: main_db, devices: 0, output_filter: filter };
    (song, refs)
}

/// The sample a DPCM note plays (the track's fixed sample, else the row's),
/// `None` when that slot is empty (N-08).
fn sample_of(a: &Arrangement, l: &crate::state::Lane, pitch: u8) -> Option<usize> {
    let fixed = l.params[ParamId::Sample as usize];
    let slot = if fixed >= 0 { fixed as usize } else { chip::samples::sample_for_pitch(pitch) };
    let present = slot < chip::samples::BUILTIN_COUNT || a.samples.get(slot - chip::samples::BUILTIN_COUNT).is_some_and(|s| s.is_some());
    present.then_some(slot)
}

/// Checks `a` under `target`: the report and the note map.
pub fn check_project(a: &Arrangement, target: Target, main_db: f32, filter: bool) -> Checked {
    let (song, notes) = song_of(a, target, main_db, filter);
    Checked { report: check(&song), notes }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checker::Rule;

    /// The legacy eight tracks with a chord on Pulse 1: N-01 on both notes'
    /// later one, mapped back to its clip and note ids.
    #[test]
    fn a_chord_on_a_channel_marks_its_note() {
        let mut a = Arrangement::empty();
        let id = a.add_clip(0, 0, 960);
        let c = a.clip_mut(id).unwrap();
        let note = |id, pitch| crate::notes::Note { id, start: 0, len: 240, pitch, volume: None, fx: Default::default() };
        c.notes = vec![note(1, 60), note(2, 64)];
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
        // The report lines: a summary, the marks, then the Info lines.
        let lines = crate::checker_lines(&k.report);
        assert!(lines[0].starts_with("The checker: 1 mark(s)"), "{lines:?}");
        assert!(lines[1].starts_with("C-03 · "));
        assert!(lines[2..].iter().all(|l| l.contains(" · Info · ")));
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
        let note = |id, pitch| crate::notes::Note { id, start: 0, len: 240, pitch, volume: None, fx: Default::default() };
        c.notes = vec![note(1, 60), note(2, 64)];
        c.next_note_id = 3;
        a.lanes[0].unison.voices = 3;
        a.lanes[1].vol_db = -3.0;
        let k = check_project(&a, Target::FamicomVrc6, 0.0, false);
        assert_eq!(k.marked_notes(id).len(), 1);
        assert_eq!(k.marked_clips(), vec![id]);
        assert!(k.clip_marked(id) && !k.clip_marked(id + 1));
        assert!(k.device_marked(0) && !k.device_marked(1), "K-06 on Pulse 1's device");
        assert!(k.strip_marked(1) && !k.strip_marked(0));
        assert!(!k.device_marked(3) && !k.strip_marked(3));
    }
}
