//! DC8: the checker reads the device chain (device-chain spec §5; phase A
//! spec K-07, N-01, K-10).
//!
//! - K-07: an audio effect that is on, on a console track, is a studio mark
//!   on that device (its chain position), in words that say the effect is
//!   left out on the NES side, where the part plays dry on its channel
//!   (owner, d-2026-12-10-39 (2)); the fix list shows those words.
//! - N-01 is judged on the notes after the MIDI effects: overlapping notes a
//!   MIDI effect made are one mark on that effect; an output that is one
//!   note at a time is never marked, whatever the effects are. The note
//!   rewrite doesn't exist yet (DC3): these tests hand the checker the notes
//!   a chain plays (`check_project_with`).
//! - K-10: Main's devices that are on are Info on Main, never a mark.

use ui::automation::AutoOwner;
use ui::checker::adapter::{check_project, check_project_with, written, ChainNote, Live};
use ui::checker::{panel, AudioEffect, Fit, Note, Place, Rule, Severity};
use ui::devices::{Kind, MidiKind};
use ui::state::{Arrangement, Target};

const T: Target = Target::FamicomVrc6;

fn note(id: u32, start: u32, len: u32, pitch: u8) -> ui::notes::Note {
    ui::notes::Note { id, start, len, pitch, volume: None, fx: Default::default() }
}

/// Pulse 1 (track 0) with `notes` in one clip at the song's start.
fn with_notes(notes: Vec<ui::notes::Note>) -> (Arrangement, u32) {
    let mut a = Arrangement::empty();
    let id = a.add_clip(0, 0, 3840);
    let c = a.clip_mut(id).unwrap();
    c.next_note_id = notes.iter().map(|n| n.id).max().unwrap_or(0) + 1;
    c.notes = notes;
    (a, id)
}

fn track(a: &Arrangement, i: usize) -> AutoOwner {
    AutoOwner::Track(a.lanes[i].id)
}

fn add(a: &mut Arrangement, i: usize, kind: Kind) -> u32 {
    let owner = track(a, i);
    a.add_device(owner, kind, None).expect("added")
}

const CHORD: Kind = Kind::Midi(MidiKind::Chord);
const ARP: Kind = Kind::Midi(MidiKind::ChipArp);
const SCALE: Kind = Kind::Midi(MidiKind::Scale);
const REVERB: Kind = Kind::Audio(AudioEffect::Reverb);
const DELAY: Kind = Kind::Audio(AudioEffect::Delay);

// ---- Hand-built chains: what DC3's rewrite will play, in miniature ----

/// Each MIDI effect that is on, in order: a Chord adds a major third and a
/// fifth to every note; a Chip Arp plays every group of notes that start
/// together one after another (a step each, never overlapping); a Scale
/// moves every note up a semitone, one for one.
fn toy_chain(a: &Arrangement, ix: usize, notes: &[Note]) -> Vec<ChainNote> {
    let mut out: Vec<ChainNote> = written(a, ix, notes);
    for d in a.lanes[ix].devices.midi.iter().filter(|d| d.on) {
        match d.kind {
            Kind::Midi(MidiKind::Chord) => {
                let mut next = Vec::new();
                for cn in &out {
                    next.push(*cn);
                    for up in [4, 7] {
                        let mut n = cn.note;
                        n.pitch += up;
                        next.push(ChainNote { note: n, source: cn.source, made_by: Some(d.id) });
                    }
                }
                out = next;
            }
            Kind::Midi(MidiKind::ChipArp) => {
                let mut next: Vec<ChainNote> = Vec::new();
                let mut i = 0;
                while i < out.len() {
                    let group: Vec<ChainNote> = out[i..].iter().take_while(|c| c.note.start == out[i].note.start).copied().collect();
                    let k = group.len() as u64;
                    for (j, cn) in group.iter().enumerate() {
                        let mut n = cn.note;
                        let step = n.len / k;
                        n.start += j as u64 * step;
                        n.len = step;
                        next.push(ChainNote { note: n, source: cn.source, made_by: if k > 1 { Some(d.id) } else { cn.made_by } });
                    }
                    i += group.len();
                }
                out = next;
            }
            Kind::Midi(MidiKind::Scale) => {
                for cn in &mut out {
                    cn.note.pitch += 1;
                }
            }
            Kind::Audio(_) => {}
        }
    }
    out
}

/// A broken arp: its steps overlap (each lasts twice its step).
fn overlapping_arp(a: &Arrangement, ix: usize, notes: &[Note]) -> Vec<ChainNote> {
    let id = a.lanes[ix].devices.midi.first().map(|d| d.id);
    notes
        .iter()
        .enumerate()
        .flat_map(|(source, n)| {
            (0..4u64).map(move |j| {
                let mut x = *n;
                x.start += j * 60;
                x.len = 120;
                ChainNote { note: x, source, made_by: id }
            })
        })
        .collect()
}

/// A chain that puts its added notes before the written note (order must
/// not matter).
fn chord_first(a: &Arrangement, ix: usize, notes: &[Note]) -> Vec<ChainNote> {
    let mut v = toy_chain(a, ix, notes);
    v.reverse();
    v
}

/// One for one, but far down: every note to MIDI 20 (below the pulse's A1).
fn too_low(_: &Arrangement, _: usize, notes: &[Note]) -> Vec<ChainNote> {
    notes.iter().enumerate().map(|(source, n)| ChainNote { note: Note { pitch: 20, ..*n }, source, made_by: None }).collect()
}

// ---- K-07 ----

/// An audio effect on a console track: one studio mark per effect, on the
/// device's chain position; the header shows it; the words say the effect
/// is left out on the NES side (d-2026-12-10-39 (2)). Off, on a studio track, or in a studio
/// project: no mark.
#[test]
fn k07_an_audio_effect_on_a_console_track_is_a_studio_mark_on_its_device() {
    let (mut a, _) = with_notes(vec![note(1, 0, 240, 60)]);
    add(&mut a, 0, SCALE);
    let rev = add(&mut a, 0, REVERB);
    let k = check_project(&a, T, 0.0, false);
    let m: Vec<_> = k.report.of(Rule::K07).collect();
    assert_eq!(m.len(), 1, "{:?}", k.report);
    assert_eq!((m[0].place, m[0].studio, m[0].severity), (Place::Device { track: 0, device: 1 }, true, Severity::Mark), "position 1: after the Scale");
    assert_eq!(m[0].message, "\"Melody\": the Reverb is left out on the NES side: the NES has no audio effects, so this part plays there without it.");
    assert!(k.device_at_marked(0, 1) && !k.device_at_marked(0, 0), "the Reverb's header, not the Scale's");
    assert_eq!(k.device_marks(0, 1).count(), 1);
    assert!(k.track_marked(0) && k.device_marked(0));
    assert!(k.report.strict_refuses(), "a mark: Strict refuses");
    // The fix list says it in the same words, without the part's name.
    let rows = ui::fixes::rows(&a, &k);
    let row = rows.iter().find(|r| r.lane == Some(0)).expect("a row for Pulse 1");
    assert_eq!(row.says, "The Reverb is left out on the NES side: the NES has no audio effects, so this part plays there without it.");
    // The report panel names the device.
    let p = panel::rows(&a, &k).into_iter().find(|r| r.rule == "K-07").unwrap();
    assert_eq!(p.place, "Reverb on \"Melody\"");
    let j = panel::jump_of(&k, p.index).unwrap();
    assert_eq!((j.lane, j.device, j.at, j.note), (0, true, Some(1), None));
    // Switched off: like a temporary delete.
    let owner = track(&a, 0);
    assert!(a.set_device_on(owner, rev, false));
    let k = check_project(&a, T, 0.0, false);
    assert!(k.report.of(Rule::K07).next().is_none() && !k.device_at_marked(0, 1));
    assert!(k.report.marks().next().is_none(), "clean: {:?}", k.report);
    // A studio track: no K-07 (C-03 is its mark); a studio project: nothing.
    assert!(a.set_device_on(owner, rev, true));
    a.lanes[0].channel = None;
    let k = check_project(&a, T, 0.0, false);
    assert!(k.report.of(Rule::K07).next().is_none() && k.report.of(Rule::C03).next().is_some());
    assert!(check_project(&a, Target::None, 0.0, false).report.findings.is_empty());
}

/// Two audio effects: a mark on each, naming its own effect as one of the
/// two left out (d-2026-12-10-39 (2)); an effect switched off before them
/// still counts for the position.
#[test]
fn k07_each_audio_effect_is_marked_at_its_place_in_the_chain() {
    let (mut a, _) = with_notes(vec![note(1, 0, 240, 60)]);
    let off = add(&mut a, 0, DELAY);
    add(&mut a, 0, DELAY);
    add(&mut a, 0, REVERB);
    let owner = track(&a, 0);
    a.set_device_on(owner, off, false);
    let k = check_project(&a, T, 0.0, false);
    let places: Vec<Place> = k.report.of(Rule::K07).map(|f| f.place).collect();
    assert_eq!(places, vec![Place::Device { track: 0, device: 1 }, Place::Device { track: 0, device: 2 }]);
    let words: Vec<&str> = k.report.of(Rule::K07).map(|f| f.message.as_str()).collect();
    assert_eq!(
        words,
        [
            "\"Melody\": the Delay (one of its 2 audio effects) is left out on the NES side: the NES has no audio effects, so this part plays there without it.",
            "\"Melody\": the Reverb (one of its 2 audio effects) is left out on the NES side: the NES has no audio effects, so this part plays there without it.",
        ],
        "{:?}",
        k.report
    );
    assert!(!k.device_at_marked(0, 0) && k.device_at_marked(0, 1) && k.device_at_marked(0, 2));
    // With another studio feature on the part, the same words: each mark
    // says only what the NES side leaves out of it.
    a.lanes[0].unison.voices = 3;
    let k = check_project(&a, T, 0.0, false);
    assert_eq!(k.report.of(Rule::K07).count(), 2, "{:?}", k.report);
    assert!(k.report.of(Rule::K07).all(|f| f.message.ends_with("is left out on the NES side: the NES has no audio effects, so this part plays there without it.")), "{:?}", k.report);
}

// ---- N-01 from the chain's output ----

/// A Chord on a console track: its chords are one N-01 mark on the Chord
/// (studio, the fit the checker gives a Chord), not a mark per added note,
/// and no written note is marked. Wherever the chain puts its added notes.
#[test]
fn n01_a_chords_output_is_one_mark_on_the_chord() {
    let (mut a, clip) = with_notes(vec![note(1, 0, 240, 60), note(2, 480, 240, 62)]);
    add(&mut a, 0, SCALE);
    add(&mut a, 0, CHORD);
    for chain in [toy_chain as ui::checker::adapter::MidiChain, chord_first] {
        let k = check_project_with(&a, T, 0.0, false, chain);
        let m: Vec<_> = k.report.of(Rule::N01).collect();
        assert_eq!(m.len(), 1, "{:?}", k.report);
        assert_eq!((m[0].place, m[0].studio, m[0].fit), (Place::Device { track: 0, device: 1 }, true, Some(Fit::LastNoteWins)));
        assert_eq!(m[0].message, "\"Melody\": the Chord makes chords, and the NES plays one note at a time on a part.");
        assert!(k.marked_notes(clip).is_empty(), "no written note is marked");
        assert!(k.device_at_marked(0, 1) && !k.device_at_marked(0, 0));
        // The fix list's Chord-effect row, and nothing for the notes.
        let rows = ui::fixes::rows(&a, &k);
        assert_eq!(rows.iter().map(|r| r.key.1).collect::<Vec<_>>(), vec![ui::fixes::Kind::ChordEffect]);
        assert!(panel::fit_plan(&k, None).is_empty(), "no note to fit");
    }
}

/// Judged from the output, not from which effects there are: a Chord then a
/// Chip Arp plays one note at a time (clear); a Chip Arp then a Chord makes
/// chords again (marked on the Chord); a Chip Arp takes written chords one
/// note at a time (clear); written chords through a Scale stay chords, on the
/// written notes as before; an arp whose steps overlap is marked on it.
#[test]
fn n01_is_judged_on_what_the_chain_plays() {
    let (mut a, _) = with_notes(vec![note(1, 0, 240, 60)]);
    add(&mut a, 0, CHORD);
    add(&mut a, 0, ARP);
    assert!(check_project_with(&a, T, 0.0, false, toy_chain).report.marks().next().is_none(), "Chord → Chip Arp: one note at a time");
    let (mut b, _) = with_notes(vec![note(1, 0, 240, 60)]);
    add(&mut b, 0, ARP);
    let chord = add(&mut b, 0, CHORD);
    let k = check_project_with(&b, T, 0.0, false, toy_chain);
    assert_eq!(k.report.of(Rule::N01).map(|f| f.place).collect::<Vec<_>>(), vec![Place::Device { track: 0, device: 1 }], "Chip Arp → Chord: the Chord's");
    assert_eq!(b.lanes[0].devices.iter().nth(1).map(|d| d.id), Some(chord));
    // Written chords through a Chip Arp: clear.
    let (mut c, _) = with_notes(vec![note(1, 0, 240, 60), note(2, 0, 240, 64), note(3, 0, 240, 67)]);
    add(&mut c, 0, ARP);
    assert!(check_project_with(&c, T, 0.0, false, toy_chain).report.marks().next().is_none());
    // The same chord through a Scale: the written notes are marked, as without effects.
    let (mut d, did) = with_notes(vec![note(1, 0, 240, 60), note(2, 0, 240, 64), note(3, 0, 240, 67)]);
    add(&mut d, 0, SCALE);
    let k = check_project_with(&d, T, 0.0, false, toy_chain);
    assert!(k.report.of(Rule::N01).all(|f| matches!(f.place, Place::Note { .. })));
    assert_eq!(k.marked_notes(did), &[2, 3]);
    let plain = check_project(&with_notes(vec![note(1, 0, 240, 60), note(2, 0, 240, 64), note(3, 0, 240, 67)]).0, T, 0.0, false);
    assert_eq!(k.marked_notes(did), plain.marked_notes(did), "as without the Scale");
    // An arp whose output overlaps: N-01 on the arp, whatever its kind says.
    let k = check_project_with(&c, T, 0.0, false, overlapping_arp);
    assert_eq!(k.report.of(Rule::N01).map(|f| (f.place, f.message.as_str())).collect::<Vec<_>>(), vec![(Place::Device { track: 0, device: 0 }, "\"Melody\": the Chip Arp plays notes over each other, and the NES plays one note at a time on a part.")]);
}

/// The range rules see the moved notes, and mark the written note they come
/// from (its clip and id), with the octave fit.
#[test]
fn ranges_are_judged_on_the_moved_notes() {
    let (mut a, clip) = with_notes(vec![note(1, 0, 240, 60), note(2, 480, 240, 64)]);
    add(&mut a, 0, SCALE);
    assert!(check_project(&a, T, 0.0, false).report.marks().next().is_none());
    let k = check_project_with(&a, T, 0.0, false, too_low);
    assert_eq!(k.report.of(Rule::N02).count(), 2, "{:?}", k.report);
    assert_eq!(k.marked_notes(clip), &[1, 2]);
    assert!(panel::fit_plan(&k, None).iter().all(|p| p.0 == Fit::FoldOctaves && p.1 == clip));
}

/// Until the note rewrite exists (DC3), the app's chain passes the written
/// notes through: a MIDI effect changes nothing the editor plays, so a Chord
/// alone is not marked; the export's song reads the same notes.
#[test]
fn the_apps_chain_reads_the_written_notes_until_the_rewrite() {
    let (mut a, _) = with_notes(vec![note(1, 0, 240, 60), note(2, 480, 240, 62)]);
    let plain = check_project(&a, T, 0.0, false);
    add(&mut a, 0, CHORD);
    add(&mut a, 0, ARP);
    let k = check_project(&a, T, 0.0, false);
    assert_eq!(k.report, plain.report);
    assert_eq!(k.notes, plain.notes);
    assert_eq!(check_project_with(&a, T, 0.0, false, written), k);
}

/// The DPCM sample of a played note follows its played pitch (N-08).
#[test]
fn a_drum_notes_sample_follows_the_moved_pitch() {
    let mut a = Arrangement::empty();
    let dmc = a.lanes.iter().position(|l| l.voice == chip::voice::VoiceKind::Dpcm).expect("a DPCM track");
    a.samples.clear();
    a.lanes[dmc].params[chip::driver::ParamId::Sample as usize] = -1;
    let id = a.add_clip(dmc, 0, 960);
    a.clip_mut(id).unwrap().notes = vec![note(1, 0, 120, 36)];
    assert!(check_project(&a, T, 0.0, false).report.of(Rule::N08).next().is_none(), "a built-in sample");
    let k = check_project_with(&a, T, 0.0, false, |_, _, ns| ns.iter().enumerate().map(|(source, n)| ChainNote { note: Note { pitch: 36 + chip::samples::BUILTIN_COUNT as u8, ..*n }, source, made_by: None }).collect());
    assert_eq!(k.report.of(Rule::N08).count(), 1, "an empty slot: {:?}", k.report);
    assert!(k.note_marked(id, 1));
}

// ---- K-10 ----

/// Main's devices that are on: K-10 Info on Main, never a mark; switched
/// off, not counted.
#[test]
fn k10_mains_devices_are_info_on_main() {
    let (mut a, _) = with_notes(vec![note(1, 0, 240, 60)]);
    assert!(check_project(&a, T, 0.0, false).report.of(Rule::K10).next().is_none());
    let lim = a.add_device(AutoOwner::Main, Kind::Audio(AudioEffect::Limiter), None).unwrap();
    let k = check_project(&a, T, 0.0, false);
    let f: Vec<_> = k.report.of(Rule::K10).collect();
    assert_eq!((f.len(), f[0].place, f[0].severity), (1, Place::Main, Severity::Info));
    assert!(k.report.marks().next().is_none() && !k.report.strict_refuses());
    assert!(ui::fixes::rows(&a, &k).is_empty(), "Info is not in the fix list");
    a.set_device_on(AutoOwner::Main, lim, false);
    assert!(check_project(&a, T, 0.0, false).report.of(Rule::K10).next().is_none());
}

// ---- The app's checker ----

/// Adding, switching or removing a device re-checks (the key covers the
/// chains), and the new marks are handed on.
#[test]
fn a_device_edit_is_checked() {
    let (mut a, _) = with_notes(vec![note(1, 0, 240, 60)]);
    let mut live = Live::default();
    assert!(live.sync(&a, T, 0.0, false, false).is_some());
    let rev = add(&mut a, 2, REVERB);
    let k = live.sync(&a, T, 0.0, false, false).expect("new marks");
    assert!(k.device_at_marked(2, 0));
    let owner = track(&a, 2);
    a.set_device_on(owner, rev, false);
    assert!(!live.sync(&a, T, 0.0, false, false).expect("marks gone").device_at_marked(2, 0));
    a.remove_device(owner, rev);
    assert!(live.sync(&a, T, 0.0, false, false).is_none(), "the same marks as switched off");
    assert_eq!(live.checks(), 4);
}
