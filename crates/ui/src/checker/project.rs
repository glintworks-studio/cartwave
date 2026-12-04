//! The project-to-checker adapter for export (spec §3; T62; the app's own
//! per-edit check is `adapter`, T45): builds the
//! checker's [`Song`] from a [`Project`], so the checker stays a pure
//! function of its own types.
//!
//! What it reads: the target, each track (voice, channel, name, the notes
//! that sound, fader, pan, unison, the channel controls the hardware rules
//! look at, and which of its parameters are automated), the DPCM samples
//! the editor plays (the built-ins and the imported ones, at the editor's
//! addresses), Main's gain and the output filter. Not here, because the
//! model has none yet: MIDI and audio effects (the device chain). The
//! exporters add the size and the CPU measure (`nsf::export`, `rom::export`).

use chip::driver::{ParamId, LANE_DMC};
use chip::samples::{sample_for_pitch, BUILTIN_COUNT, SAMPLE_COUNT};
use chip::voice::VoiceKind;

use super::{Automated, Main, Note, Sample, Song, Target, Track};
use crate::automation::AutoOwner;
use crate::file::Project;

/// The checker's target for the model's (the same three values).
pub fn target_of(t: crate::target::Target) -> Target {
    match t {
        crate::target::Target::None => Target::None,
        crate::target::Target::Nes2A03 => Target::Nes2A03,
        crate::target::Target::FamicomVrc6 => Target::FamicomVrc6,
    }
}

/// The checker's view of `p`.
pub fn song_of(p: &Project) -> Song {
    let a = &p.arrangement;
    let mut song = Song::new(target_of(p.target));
    // Where each sample is: the built-ins (always there) and the imported ones.
    let mut rom = Box::new([0u8; chip::dmc::ROM_SIZE]);
    let mut refs = chip::samples::build(&mut rom);
    let user = crate::dpcm::bank(&a.samples);
    refs[BUILTIN_COUNT..].copy_from_slice(&user.refs);
    for (i, r) in refs.iter().enumerate().filter(|(_, r)| r.present) {
        song.samples.push(Sample { name: chip::samples::NAMES[i].into(), address: super::DPCM_BASE + r.addr_reg as u32 * 64, length: r.len_reg as u32 * 16 + 1 });
    }
    let clips = a.resolved_clips();
    for (ix, l) in a.lanes.iter().enumerate() {
        let mut t = Track::new(&l.name, l.voice, l.channel);
        let fixed = l.params[ParamId::Sample as usize];
        for c in clips.iter().filter(|c| c.lane == ix) {
            for n in c.audible_notes() {
                let len = n.len.min(c.len_ticks - n.start);
                let mut note = Note::new((c.start_ticks + n.start) as u64, len as u64, n.pitch);
                note.volume = n.volume;
                if l.voice == VoiceKind::Dpcm || l.channel == Some(LANE_DMC) {
                    let s = if fixed >= 0 { fixed as usize } else { sample_for_pitch(n.pitch) };
                    note.sample = (s < SAMPLE_COUNT && refs[s].present).then_some(s);
                }
                t.notes.push(note);
            }
        }
        t.notes.sort_by_key(|n| (n.start, n.pitch));
        t.fader_db = l.vol_db;
        t.pan = l.pan;
        t.unison = l.unison.voices;
        t.detune = l.unison.detune;
        t.drift = l.unison.drift;
        t.hw_envelope = matches!(l.voice, VoiceKind::Pulse | VoiceKind::Noise) && l.params[ParamId::Envelope as usize] != 0;
        t.sweep = l.voice == VoiceKind::Pulse && l.params[ParamId::Sweep as usize] != 0;
        if l.voice == VoiceKind::Saw {
            t.saw_rate = l.params[ParamId::Rate as usize].max(0) as u8;
        }
        for id in a.automation.automated(AutoOwner::Track(l.id)) {
            let what = match id.as_str() {
                "track.gain" => Automated::Fader,
                "track.pan" => Automated::Pan,
                _ => Automated::Control,
            };
            if !t.automation.contains(&what) {
                t.automation.push(what);
            }
        }
        song.tracks.push(t);
    }
    song.main = Main { gain_db: p.master_db, devices: 0, output_filter: p.filter != chip::filter::FilterMode::Off };
    song
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checker::{check, Rule};

    fn load(rel: &str) -> Project {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        crate::file::load(&root.join(rel)).unwrap()
    }

    #[test]
    fn a_corpus_project_maps_track_for_track_and_note_for_note() {
        let p = load("docs/songs/v6/layout_0.chipdaw");
        let s = song_of(&p);
        assert_eq!(s.target, target_of(p.target));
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
        let clean = check(&song_of(&p));
        assert!(clean.of(Rule::C03).next().is_none() && clean.of(Rule::K08).next().is_none(), "{clean:?}");
        let i = p.arrangement.lanes.iter().position(|l| l.channel.is_some()).unwrap();
        p.arrangement.lanes[i].vol_db = -6.0;
        assert!(check(&song_of(&p)).of(Rule::K08).next().is_some(), "a fader below 0 dB on a console track");
        p.arrangement.lanes[i].vol_db = 0.0;
        p.arrangement.lanes[i].channel = None;
        assert!(check(&song_of(&p)).of(Rule::C03).next().is_some(), "a studio track under a target");
    }

    #[test]
    fn a_dpcm_note_on_an_empty_slot_has_no_sample() {
        let mut p = load("docs/songs/v6/layout_0.chipdaw");
        p.arrangement.samples.clear();
        let i = p.arrangement.lanes.iter().position(|l| l.voice == VoiceKind::Dpcm).expect("a DPCM track");
        p.arrangement.lanes[i].params[ParamId::Sample as usize] = -1;
        let id = p.arrangement.next_id;
        p.arrangement.push_clip(crate::state::Clip::new(id, i, 0, 480, "x".into(), vec![crate::notes::Note::new(1, 0, 120, 36 + BUILTIN_COUNT as u8)]));
        let s = song_of(&p);
        assert!(s.tracks[i].notes.iter().any(|n| n.sample.is_none()));
        assert!(check(&s).of(Rule::N08).next().is_some());
    }
}
