//! The checker's rules, one by one: each test builds the smallest song that
//! breaks a rule (or triggers an info line) and the nearest legal one, at the
//! exact limit. Each cites the spec (`docs/specs/phase-a-checker-export.md`
//! §3) and, where the spec does, the NESdev page.

use super::*;
use chip::driver::{LANE_DMC, LANE_NOISE, LANE_P1, LANE_P2, LANE_SAW, LANE_TRI, LANE_V1, LANE_V2};
use chip::voice::VoiceKind::{Dpcm, Noise, Pulse, Saw, Triangle, Vrc6Pulse};

fn song(target: Target, tracks: Vec<Track>) -> Song {
    Song { tracks, ..Song::new(target) }
}

fn track(voice: VoiceKind, channel: Option<usize>) -> Track {
    Track::new("T", voice, channel)
}

fn with_notes(mut t: Track, pitches: &[u8]) -> Track {
    t.notes = pitches.iter().enumerate().map(|(k, &p)| Note::new(k as u64 * 10, 10, p)).collect();
    t
}

fn one(target: Target, t: Track) -> Report {
    check(&song(target, vec![t]))
}

fn rules(r: &Report) -> Vec<Rule> {
    r.findings.iter().map(|f| f.rule).collect()
}

fn marks_of(r: &Report, rule: Rule) -> Vec<&Finding> {
    r.of(rule).filter(|f| f.severity == Severity::Mark).collect()
}

fn infos_of(r: &Report, rule: Rule) -> Vec<&Finding> {
    r.of(rule).filter(|f| f.severity == Severity::Info).collect()
}

// --- The rules' own table ----------------------------------------------------

#[test]
fn every_rule_has_its_spec_id_and_the_hardware_rules_cite_nesdev() {
    let ids: Vec<&str> = Rule::ALL.iter().map(|r| r.id()).collect();
    for (k, id) in ids.iter().enumerate() {
        assert_eq!(id.len(), 4, "{id}");
        assert!(!ids[k + 1..].contains(id), "{id} twice");
    }
    // Spec §3: C-01..C-04, N-01..N-08, K-01..K-10, D-01..D-06, S-01..S-03, T-01..T-03.
    assert_eq!(ids.len(), 4 + 8 + 10 + 6 + 3 + 3);
    let own = [Rule::C03, Rule::N06, Rule::N08, Rule::K06, Rule::K07, Rule::K09, Rule::K10, Rule::T02, Rule::T03];
    for r in Rule::ALL {
        if own.contains(&r) {
            assert!(r.sources().is_empty(), "{}", r.id());
        } else {
            assert!(!r.sources().is_empty() && r.sources().iter().all(|s| s.starts_with("https://www.nesdev.org/wiki/")), "{}", r.id());
        }
    }
}

#[test]
fn a_studio_project_has_nothing_to_check() {
    // Spec §2: target None = no console, every track a studio track.
    let mut t = with_notes(track(Saw, None), &[0, 0]);
    t.fader_db = -6.0;
    t.unison = 4;
    let mut s = song(Target::None, vec![t]);
    s.samples.push(Sample { name: "x".into(), address: 0x8001, length: 2 });
    assert_eq!(check(&s), Report::default());
}

#[test]
fn a_plain_song_on_every_channel_is_clear() {
    // The nearest legal case for the whole of §3: every channel used, legal notes.
    let tracks = vec![
        with_notes(track(Pulse, Some(LANE_P1)), &[60]),
        with_notes(track(Pulse, Some(LANE_P2)), &[64]),
        with_notes(track(Triangle, Some(LANE_TRI)), &[48]),
        with_notes(track(Noise, Some(LANE_NOISE)), &[40]),
        track(Dpcm, Some(LANE_DMC)),
        with_notes(track(Vrc6Pulse, Some(LANE_V1)), &[60]),
        with_notes(track(Vrc6Pulse, Some(LANE_V2)), &[67]),
        with_notes(track(Saw, Some(LANE_SAW)), &[36]),
    ];
    let r = check(&song(Target::FamicomVrc6, tracks));
    assert!(r.is_clear(), "{:#?}", r.marks().collect::<Vec<_>>());
    assert!(!r.findings.is_empty(), "the info lines are still there");
}

// --- 3.1 Channels and the target ---------------------------------------------

#[test]
fn c01_a_voice_the_target_lacks_has_no_channel() {
    // C-01 (APU; VRC6 audio): the NES has no Saw and no VRC6 pulses.
    for v in [Saw, Vrc6Pulse] {
        let r = one(Target::Nes2A03, track(v, None));
        assert_eq!(marks_of(&r, Rule::C01).len(), 1, "{v:?}");
        assert_eq!(r.of(Rule::C01).next().unwrap().place, Place::Track(0));
    }
    // Nearest legal: the same tracks under Famicom + VRC6.
    assert!(one(Target::FamicomVrc6, track(Saw, Some(LANE_SAW))).is_clear());
    assert!(one(Target::FamicomVrc6, track(Vrc6Pulse, Some(LANE_V2))).is_clear());
}

#[test]
fn c01_a_channel_the_target_lacks_or_of_another_type() {
    // C-01: an old or hand-edited file: a VRC6 channel under NES, a pulse on the triangle.
    let r = one(Target::Nes2A03, track(Pulse, Some(LANE_V1)));
    assert_eq!(marks_of(&r, Rule::C01).len(), 1);
    let r = one(Target::Nes2A03, track(Pulse, Some(LANE_TRI)));
    assert_eq!(marks_of(&r, Rule::C01).len(), 1);
    let r = one(Target::Nes2A03, track(Pulse, Some(99)));
    assert_eq!(marks_of(&r, Rule::C01).len(), 1);
    // A track off its channel is not a console track: no per-track rules.
    let mut t = track(Pulse, Some(LANE_TRI));
    t.fader_db = -3.0;
    assert!(one(Target::Nes2A03, t).of(Rule::K08).next().is_none());
    // Legal: the last 2A03 channel (DMC) under NES.
    assert!(one(Target::Nes2A03, track(Dpcm, Some(LANE_DMC))).is_clear());
}

#[test]
fn c02_more_tracks_of_a_type_than_channels() {
    // C-02 (APU): two 2A03 pulses. Two pulse tracks fit; a third has no channel.
    let two = vec![track(Pulse, Some(LANE_P1)), track(Pulse, Some(LANE_P2))];
    assert!(check(&song(Target::Nes2A03, two.clone())).is_clear());
    let mut three = two;
    three.push(track(Pulse, None));
    let r = check(&song(Target::Nes2A03, three));
    assert_eq!(rules(&r).iter().filter(|&&x| x == Rule::C02).count(), 1);
    assert_eq!(marks_of(&r, Rule::C02)[0].place, Place::Track(2));
    assert!(r.of(Rule::C03).next().is_none());
    // One triangle: the second triangle track is over budget.
    let r = check(&song(Target::Nes2A03, vec![track(Triangle, Some(LANE_TRI)), track(Triangle, None)]));
    assert_eq!(marks_of(&r, Rule::C02).len(), 1);
    // VRC6: two VRC6 pulses fit, a third doesn't.
    let r = check(&song(Target::FamicomVrc6, vec![track(Vrc6Pulse, Some(LANE_V1)), track(Vrc6Pulse, Some(LANE_V2)), track(Vrc6Pulse, None)]));
    assert_eq!(marks_of(&r, Rule::C02).len(), 1);
}

#[test]
fn c02_two_tracks_never_share_a_channel() {
    // Spec §2: the second gets none, and the checker marks it (C-02).
    let r = check(&song(Target::Nes2A03, vec![track(Noise, Some(LANE_NOISE)), track(Noise, Some(LANE_NOISE))]));
    let m = marks_of(&r, Rule::C02);
    assert_eq!((m.len(), m[0].place), (1, Place::Track(1)));
}

#[test]
fn c03_a_studio_track_under_a_target() {
    // C-03: a pulse track with Pulse 2 free but no channel: a studio track.
    let r = check(&song(Target::Nes2A03, vec![track(Pulse, Some(LANE_P1)), track(Pulse, None)]));
    let m = marks_of(&r, Rule::C03);
    assert_eq!((m.len(), m[0].place, m[0].studio), (1, Place::Track(1), false));
    // Nearest legal: on Pulse 2.
    assert!(check(&song(Target::Nes2A03, vec![track(Pulse, Some(LANE_P1)), track(Pulse, Some(LANE_P2))])).is_clear());
}

#[test]
fn c04_one_expansion_per_project() {
    // C-04 (VRC6): phase A has one expansion, so a VRC6 project never breaks
    // it; the rule can only fire once a second expansion exists.
    let r = check(&song(Target::FamicomVrc6, vec![track(Vrc6Pulse, Some(LANE_V1)), track(Saw, Some(LANE_SAW))]));
    assert!(r.of(Rule::C04).next().is_none());
    assert_eq!(expansion_of(Vrc6Pulse), Some(Expansion::Vrc6));
    assert_eq!(expansion_of(Saw), Some(Expansion::Vrc6));
    for v in [Pulse, Triangle, Noise, Dpcm] {
        assert_eq!(expansion_of(v), None);
    }
}

// --- 3.2 Notes and pitch -----------------------------------------------------

#[test]
fn n01_notes_that_touch_are_one_at_a_time_and_overlap_by_one_tick_is_not() {
    // N-01 (APU): one note at a time per channel. Fit: the last note wins.
    let mut t = track(Pulse, Some(LANE_P1));
    t.notes = vec![Note::new(0, 10, 60), Note::new(10, 10, 62)];
    assert!(one(Target::Nes2A03, t.clone()).is_clear());
    t.notes[1].start = 9;
    let r = one(Target::Nes2A03, t);
    let m = marks_of(&r, Rule::N01);
    assert_eq!(m.len(), 1);
    assert_eq!((m[0].place, m[0].studio, m[0].fit), (Place::Note { track: 0, note: 1 }, true, Some(Fit::LastNoteWins)));
}

#[test]
fn n01_a_chord_on_a_channel() {
    // N-01: a chord (same start) is overlapping notes.
    let mut t = track(Triangle, Some(LANE_TRI));
    t.notes = vec![Note::new(0, 10, 48), Note::new(0, 10, 52)];
    assert_eq!(marks_of(&one(Target::Nes2A03, t), Rule::N01).len(), 1);
}

#[test]
fn n01_midi_effects_in_chain_order() {
    // N-01: "also a MIDI effect's chord" (VISION "The device chain": Chip Arp
    // turns chords into frame-locked arpeggios).
    let base = with_notes(track(Pulse, Some(LANE_P1)), &[60]);
    let with = |fx: Vec<MidiEffect>| {
        let mut t = base.clone();
        t.midi_effects = fx;
        one(Target::Nes2A03, t)
    };
    let r = with(vec![MidiEffect::Chord { extra: 1 }]);
    let m = marks_of(&r, Rule::N01);
    assert_eq!((m.len(), m[0].place), (1, Place::Device { track: 0, device: 0 }));
    assert!(with(vec![MidiEffect::Chord { extra: 0 }]).is_clear());
    assert!(with(vec![MidiEffect::Scale]).is_clear());
    assert!(with(vec![MidiEffect::Chord { extra: 2 }, MidiEffect::ChipArp]).is_clear());
    assert_eq!(marks_of(&with(vec![MidiEffect::ChipArp, MidiEffect::Chord { extra: 2 }]), Rule::N01).len(), 1);
    // Chip Arp also takes overlapping notes one at a time.
    let mut t = base.clone();
    t.notes.push(Note::new(0, 10, 64));
    t.midi_effects = vec![MidiEffect::ChipArp];
    assert!(one(Target::Nes2A03, t).is_clear());
}

#[test]
fn n02_pulse_range_a1_to_g9() {
    // N-02 (APU Pulse, APU Sweep): t = 8..$7FF, f = CPU / (16 (t + 1)).
    assert_eq!(pitch::period_for(Osc::Pulse, 33), Some(2033), "A1 is inside $7FF");
    assert_eq!(pitch::period_for(Osc::Pulse, 127), Some(8), "G9 is period 8, the lowest unsilenced");
    let t_above = chip::tables::CPU_HZ_NTSC / (16.0 * pitch::midi_hz(128.0)) - 1.0;
    assert!(t_above.round() < 8.0, "a semitone above G9 is below 8: silenced");
    assert_eq!((lowest_note(Osc::Pulse), highest_note(Osc::Pulse)), (33, 127));
    for ch in [LANE_P1, LANE_P2] {
        assert!(one(Target::Nes2A03, with_notes(track(Pulse, Some(ch)), &[33, 127])).is_clear());
        let r = one(Target::Nes2A03, with_notes(track(Pulse, Some(ch)), &[32]));
        let m = marks_of(&r, Rule::N02);
        assert_eq!((m.len(), m[0].place, m[0].fit, m[0].studio), (1, Place::Note { track: 0, note: 0 }, Some(Fit::FoldOctaves), false));
    }
}

#[test]
fn n03_triangle_range_a0_to_g9() {
    // N-03 (APU Triangle): t = 0..$7FF, f = CPU / (32 (t + 1)).
    assert_eq!((lowest_note(Osc::Triangle), highest_note(Osc::Triangle)), (21, 127));
    assert!(one(Target::Nes2A03, with_notes(track(Triangle, Some(LANE_TRI)), &[21, 127])).is_clear());
    let r = one(Target::Nes2A03, with_notes(track(Triangle, Some(LANE_TRI)), &[20]));
    assert_eq!(marks_of(&r, Rule::N03).len(), 1);
}

#[test]
fn n04_triangle_periods_0_and_1_are_info() {
    // N-04 (APU Triangle): ultrasonic, the hardware's own; never a mark.
    // MIDI 138 is the first pitch whose period rounds to 1 (137 rounds to 2).
    assert_eq!(pitch::period_for_f(Osc::Triangle, 137.0), Some(2));
    assert_eq!(pitch::period_for_f(Osc::Triangle, 138.0), Some(1));
    let mut t = with_notes(track(Triangle, Some(LANE_TRI)), &[127]);
    t.macro_up = 10;
    assert!(one(Target::Nes2A03, t.clone()).of(Rule::N04).next().is_none());
    t.macro_up = 11;
    let r = one(Target::Nes2A03, t);
    assert_eq!(infos_of(&r, Rule::N04).len(), 1);
    assert!(r.is_clear());
}

#[test]
fn n05_vrc6_pulse_from_a0_and_saw_from_c1() {
    // N-05 (VRC6 audio): 12-bit t; pulse f = CPU / (16 (t + 1)), saw CPU / (14 (t + 1)).
    assert_eq!(pitch::period_for(Osc::Vrc6Pulse, 21), Some(4067));
    assert_eq!(pitch::period_for(Osc::Saw, 24), Some(3908));
    assert_eq!((lowest_note(Osc::Vrc6Pulse), lowest_note(Osc::Saw)), (21, 24));
    assert!(one(Target::FamicomVrc6, with_notes(track(Vrc6Pulse, Some(LANE_V1)), &[21, 127])).is_clear());
    assert_eq!(marks_of(&one(Target::FamicomVrc6, with_notes(track(Vrc6Pulse, Some(LANE_V1)), &[20])), Rule::N05).len(), 1);
    assert!(one(Target::FamicomVrc6, with_notes(track(Saw, Some(LANE_SAW)), &[24, 127])).is_clear());
    assert_eq!(marks_of(&one(Target::FamicomVrc6, with_notes(track(Saw, Some(LANE_SAW)), &[23])), Rule::N05).len(), 1);
}

#[test]
fn n06_tuning_error_is_shown_never_marked() {
    // N-06 (`chip::pitch`): A4 on a pulse is period 253, +1.56 cents.
    let r = one(Target::Nes2A03, with_notes(track(Pulse, Some(LANE_P1)), &[69]));
    let i = infos_of(&r, Rule::N06);
    assert_eq!(i.len(), 1);
    assert!(i[0].message.contains("+1.6 cents"), "{}", i[0].message);
    assert!(marks_of(&r, Rule::N06).is_empty());
}

#[test]
fn n07_noise_never_marks_a_note() {
    // N-07 (APU Noise): every note maps to one of the 16 periods.
    let all: Vec<u8> = (0..=127).collect();
    let r = one(Target::Nes2A03, with_notes(track(Noise, Some(LANE_NOISE)), &all));
    assert!(r.is_clear());
    assert_eq!(infos_of(&r, Rule::N07).len(), 1);
}

#[test]
fn n08_a_dpcm_note_with_no_sample() {
    // N-08 (UX.md M7): Fit: removed.
    let mut t = with_notes(track(Dpcm, Some(LANE_DMC)), &[36]);
    t.notes[0].sample = Some(0);
    assert!(one(Target::Nes2A03, t.clone()).is_clear());
    t.notes[0].sample = None;
    let r = one(Target::Nes2A03, t);
    let m = marks_of(&r, Rule::N08);
    assert_eq!((m.len(), m[0].fit), (1, Some(Fit::RemoveNote)));
}

// --- 3.3 Controls ------------------------------------------------------------

#[test]
fn k01_duty_is_info() {
    // K-01 (APU Pulse, VRC6 audio): 4 duties on the 2A03 pulse, 8 + mode on the VRC6.
    assert_eq!(chip::tables::PULSE_DUTY.len(), 4);
    assert_eq!(infos_of(&one(Target::Nes2A03, track(Pulse, Some(LANE_P1))), Rule::K01).len(), 1);
    assert_eq!(infos_of(&one(Target::FamicomVrc6, track(Vrc6Pulse, Some(LANE_V1))), Rule::K01).len(), 1);
    assert!(one(Target::Nes2A03, track(Triangle, Some(LANE_TRI))).of(Rule::K01).next().is_none());
}

#[test]
fn k02_triangle_volume_is_info_not_a_mark() {
    // K-02 (APU Triangle): the triangle has no volume.
    let mut t = with_notes(track(Triangle, Some(LANE_TRI)), &[48]);
    assert!(one(Target::Nes2A03, t.clone()).of(Rule::K02).next().is_none());
    t.notes[0].volume = Some(5);
    let r = one(Target::Nes2A03, t);
    assert_eq!(infos_of(&r, Rule::K02).len(), 1);
    assert!(r.is_clear());
    let mut p = with_notes(track(Pulse, Some(LANE_P1)), &[60]);
    p.notes[0].volume = Some(5);
    assert!(one(Target::Nes2A03, p).of(Rule::K02).next().is_none());
}

#[test]
fn k03_hardware_envelope_is_info() {
    // K-03 (APU Envelope).
    let mut t = track(Noise, Some(LANE_NOISE));
    assert!(one(Target::Nes2A03, t.clone()).of(Rule::K03).next().is_none());
    t.hw_envelope = true;
    let r = one(Target::Nes2A03, t);
    assert_eq!(infos_of(&r, Rule::K03).len(), 1);
    assert!(r.is_clear());
}

#[test]
fn k04_sweep_negate_is_info() {
    // K-04 (APU Sweep): the emulator models both negate modes.
    let mut t = track(Pulse, Some(LANE_P2));
    assert!(one(Target::Nes2A03, t.clone()).of(Rule::K04).next().is_none());
    t.sweep = true;
    let r = one(Target::Nes2A03, t);
    assert_eq!(infos_of(&r, Rule::K04).len(), 1);
    assert!(r.is_clear());
}

#[test]
fn k05_saw_rate_above_42_is_info_never_an_error() {
    // K-05 (VRC6 audio): 6-bit rate; above 42 the accumulator wraps.
    let mut t = track(Saw, Some(LANE_SAW));
    t.saw_rate = 42;
    assert!(one(Target::FamicomVrc6, t.clone()).of(Rule::K05).next().is_none());
    for rate in [43, 63] {
        t.saw_rate = rate;
        let r = one(Target::FamicomVrc6, t.clone());
        assert_eq!(infos_of(&r, Rule::K05).len(), 1, "{rate}");
        assert!(r.is_clear());
    }
}

#[test]
fn k06_studio_only_controls_each_heard_one() {
    // K-06 (VISION "Instruments"): Unison, Detune, Drift.
    let base = track(Pulse, Some(LANE_P1));
    let k06 = |t: Track| marks_of(&one(Target::Nes2A03, t), Rule::K06).iter().map(|f| f.studio).collect::<Vec<_>>();
    assert!(k06(base.clone()).is_empty());
    let mut t = base.clone();
    t.unison = 2;
    assert_eq!(k06(t.clone()), vec![true]);
    t.detune = 1;
    assert_eq!(k06(t), vec![true, true]);
    // Detune with one voice spreads nothing (`engine::studio::unison_cents`): not heard, not marked.
    let mut t = base.clone();
    t.detune = 50;
    assert!(k06(t).is_empty());
    let mut t = base;
    t.drift = 1;
    assert_eq!(k06(t), vec![true]);
}

#[test]
fn k07_audio_effects_on_a_console_track() {
    // K-07 (VISION "The device chain"): the real chip has none.
    let mut t = track(Noise, Some(LANE_NOISE));
    t.audio_effects = vec![AudioEffect::Compressor, AudioEffect::Reverb];
    let r = one(Target::Nes2A03, t);
    let m = marks_of(&r, Rule::K07);
    assert_eq!(m.len(), 2);
    assert_eq!((m[1].place, m[1].studio), (Place::Device { track: 0, device: 1 }, true));
    // On a studio track the effects are fine (C-03 is the mark).
    let mut s = track(Pulse, None);
    s.audio_effects = vec![AudioEffect::Delay];
    let r = check(&song(Target::Nes2A03, vec![s]));
    assert!(r.of(Rule::K07).next().is_none());
}

#[test]
fn k08_fader_off_0_db_is_a_mark_and_pan_off_centre_a_studio_mark() {
    // K-08 (APU Mixer; spec §9 answer 2): the fader works and is heard, the
    // checker marks it, the export plays at 0 dB. The console is mono.
    let base = track(Pulse, Some(LANE_P1));
    assert!(one(Target::Nes2A03, base.clone()).is_clear());
    for db in [-0.1, 0.1, -60.0] {
        let mut t = base.clone();
        t.fader_db = db;
        let r = one(Target::Nes2A03, t);
        let m = marks_of(&r, Rule::K08);
        assert_eq!((m.len(), m[0].place, m[0].studio), (1, Place::Strip(0), false), "{db}");
    }
    for pan in [-1, 1] {
        let mut t = base.clone();
        t.pan = pan;
        let m: Vec<bool> = marks_of(&one(Target::Nes2A03, t), Rule::K08).iter().map(|f| f.studio).collect();
        assert_eq!(m, vec![true]);
    }
    // Smooth fader automation falls under K-08.
    let mut t = base;
    t.automation = vec![Automated::Fader];
    assert_eq!(marks_of(&one(Target::Nes2A03, t), Rule::K08).len(), 1);
}

#[test]
fn k09_control_automation_is_info() {
    // K-09: quantised to the register, on the frame tick.
    let mut t = track(Pulse, Some(LANE_P1));
    t.automation = vec![Automated::Control];
    let r = one(Target::Nes2A03, t);
    assert_eq!(infos_of(&r, Rule::K09).len(), 1);
    assert!(r.is_clear());
}

#[test]
fn k10_main_and_the_output_filter_never_refuse() {
    // K-10 (VISION "Export"): after the chip mix; listed, never a refusal.
    let mut s = song(Target::Nes2A03, vec![track(Pulse, Some(LANE_P1))]);
    assert!(check(&s).of(Rule::K10).next().is_none());
    for m in [Main { gain_db: -3.0, ..Main::default() }, Main { devices: 1, ..Main::default() }, Main { output_filter: true, ..Main::default() }] {
        s.main = m;
        let r = check(&s);
        assert_eq!(infos_of(&r, Rule::K10).len(), 1);
        assert_eq!(r.of(Rule::K10).next().unwrap().place, Place::Main);
        assert!(r.is_clear());
    }
}

// --- 3.4 DPCM ----------------------------------------------------------------

fn dpcm(samples: Vec<Sample>) -> Report {
    let mut s = song(Target::Nes2A03, vec![track(Dpcm, Some(LANE_DMC))]);
    s.samples = samples;
    check(&s)
}

fn smp(address: u32, length: u32) -> Sample {
    Sample { name: "S".into(), address, length }
}

#[test]
fn d01_d05_d06_dpcm_facts_are_info() {
    // D-01 (APU DMC): the 16 NTSC rates, exactly the spec's table.
    assert_eq!(chip::tables::DMC_RATE_NTSC, [428, 380, 340, 320, 286, 254, 226, 214, 190, 160, 142, 128, 106, 84, 72, 54]);
    // D-06: 7-bit output, start level 64.
    assert_eq!(chip::samples::START_LEVEL, 64);
    let r = dpcm(vec![]);
    for rule in [Rule::D01, Rule::D05, Rule::D06] {
        assert_eq!(infos_of(&r, rule).len(), 1, "{}", rule.id());
    }
    assert!(r.is_clear());
    assert!(one(Target::Nes2A03, track(Pulse, Some(LANE_P1))).of(Rule::D01).next().is_none());
}

#[test]
fn d02_sample_address_on_64_byte_boundaries_from_c000_to_ffc0() {
    // D-02 (APU DMC): $C000 + A × 64, A = 0..255.
    for a in [0xC000, 0xC040, 0xFFC0] {
        assert!(dpcm(vec![smp(a, 1)]).of(Rule::D02).next().is_none(), "{a:04X}");
    }
    for a in [0xBFC0, 0xC001, 0xC03F, 0xFFC1, 0x1_0000] {
        let r = dpcm(vec![smp(a, 1)]);
        let m = marks_of(&r, Rule::D02);
        assert_eq!((m.len(), m[0].place), (1, Place::Sample(0)), "{a:04X}");
    }
}

#[test]
fn d02_sample_length_16l_plus_1_at_most_4081() {
    // D-02 (APU DMC): L × 16 + 1 bytes, at most 4,081 (`chip::samples::MAX_SAMPLE_BYTES`).
    assert_eq!(chip::samples::MAX_SAMPLE_BYTES as u32, DPCM_MAX_BYTES);
    for len in [1, 17, 4065, 4081] {
        assert!(dpcm(vec![smp(0xC000, len)]).of(Rule::D02).next().is_none(), "{len}");
    }
    for len in [0, 2, 16, 4082, 4097] {
        assert_eq!(marks_of(&dpcm(vec![smp(0xC000, len)]), Rule::D02).len(), 1, "{len}");
    }
}

#[test]
fn d03_samples_over_the_c000_window() {
    // D-03 (APU DMC, CPU memory map): $C000–$FFFF; a ROM's vectors take $FFFA–$FFFF.
    let fits = |kind, samples| {
        let mut s = song(Target::Nes2A03, vec![]);
        s.export = Some(ExportSize { kind, code: 0, samples });
        marks_of(&check(&s), Rule::D03).len()
    };
    assert_eq!((fits(ExportKind::Nsf, 16384), fits(ExportKind::Nsf, 16385)), (0, 1));
    assert_eq!((fits(ExportKind::Rom, 16378), fits(ExportKind::Rom, 16379)), (0, 1));
}

#[test]
fn d04_a_sample_across_ffff_is_info() {
    // D-04 (APU DMC): the address wraps to $8000; the exporter never places one there.
    assert!(dpcm(vec![smp(0xFFC0, 49)]).of(Rule::D04).next().is_none());
    assert!(dpcm(vec![smp(0xFF80, 113)]).of(Rule::D04).next().is_none());
    let r = dpcm(vec![smp(0xFFC0, 65)]);
    assert_eq!(infos_of(&r, Rule::D04).len(), 1);
    assert!(r.is_clear());
}

// --- 3.5 Size and CPU --------------------------------------------------------

#[test]
fn s01_nsf_holds_32_kb() {
    // S-01 (NSF): $8000–$FFFF, not bankswitched.
    let over = |code, samples| {
        let mut s = song(Target::Nes2A03, vec![]);
        s.export = Some(ExportSize { kind: ExportKind::Nsf, code, samples });
        check(&s)
    };
    assert!(over(16384, 16384).is_clear());
    let r = over(16385, 16384);
    let m = marks_of(&r, Rule::S01);
    assert_eq!(m.len(), 1);
    assert!(m[0].message.contains(": 1 bytes over"), "{}", m[0].message);
    assert!(over(32768, 0).is_clear());
    assert_eq!(marks_of(&over(32769, 0), Rule::S01).len(), 1);
}

#[test]
fn s02_rom_holds_32_kb_less_the_vectors() {
    // S-02 (NROM, VRC6): 32 KB of PRG; the vectors at $FFFA–$FFFF.
    for target in [Target::Nes2A03, Target::FamicomVrc6] {
        let over = |code| {
            let mut s = song(target, vec![]);
            s.export = Some(ExportSize { kind: ExportKind::Rom, code, samples: 0 });
            check(&s)
        };
        assert!(over(32762).is_clear());
        assert_eq!(marks_of(&over(32763), Rule::S02).len(), 1);
    }
}

#[test]
fn s03_cpu_per_frame_hard_limit_and_budget_info() {
    // S-03 (Cycle reference chart): 29,780 cycles per NTSC frame.
    let run = |target, frames: Vec<u32>| {
        let mut s = song(target, vec![]);
        s.cpu = Some(CpuProfile { cycles_per_frame: frames });
        check(&s)
    };
    let r = run(Target::Nes2A03, vec![800, 29_780]);
    assert!(r.is_clear());
    let i = infos_of(&r, Rule::S03);
    assert!(i.len() == 1 && i[0].message.contains("average 15290, peak 29780") && i[0].message.contains("1500 / 3000"), "{}", i[0].message);
    assert_eq!(marks_of(&run(Target::Nes2A03, vec![800, 29_781]), Rule::S03).len(), 1);
    assert!(infos_of(&run(Target::FamicomVrc6, vec![1]), Rule::S03)[0].message.contains("3000 / 6000"));
    // Stubbed: no numbers, nothing said.
    assert!(song(Target::Nes2A03, vec![]).cpu.is_none());
    assert!(check(&song(Target::Nes2A03, vec![])).of(Rule::S03).next().is_none());
}

// --- 3.6 Timing --------------------------------------------------------------

#[test]
fn t01_t02_timing_is_info_and_t03_never_appears() {
    // T-01 (Cycle reference chart, NSF): the editor's frame tick is 60.0988 Hz.
    assert!((chip::tables::FRAME_HZ_NTSC - 60.0988).abs() < 0.0001, "{}", chip::tables::FRAME_HZ_NTSC);
    let r = one(Target::Nes2A03, track(Pulse, Some(LANE_P1)));
    assert_eq!((infos_of(&r, Rule::T01).len(), infos_of(&r, Rule::T02).len()), (1, 1));
    // T-02 only with a console track; T-03 (tempo, meter) is never in a report.
    let r = check(&song(Target::Nes2A03, vec![track(Pulse, None)]));
    assert!(r.of(Rule::T02).next().is_none());
    assert!(r.of(Rule::T03).next().is_none());
}

// --- The report --------------------------------------------------------------

#[test]
fn info_rules_never_warn_or_refuse() {
    // Issue acceptance: triangle period 0/1, saw rate above 42, sweep negate,
    // DMC steps, and every other info line, all at once: clear.
    let mut tri = with_notes(track(Triangle, Some(LANE_TRI)), &[127]);
    tri.macro_up = 24;
    tri.notes[0].volume = Some(3);
    tri.automation = vec![Automated::Control];
    let mut p = with_notes(track(Pulse, Some(LANE_P1)), &[69]);
    p.sweep = true;
    p.hw_envelope = true;
    let mut saw = with_notes(track(Saw, Some(LANE_SAW)), &[40]);
    saw.saw_rate = 63;
    let mut d = with_notes(track(Dpcm, Some(LANE_DMC)), &[36]);
    d.notes[0].sample = Some(0);
    let mut s = song(Target::FamicomVrc6, vec![tri, p, saw, d, track(Noise, Some(LANE_NOISE))]);
    s.samples = vec![smp(0xFFC0, 65)];
    s.main = Main { gain_db: -6.0, devices: 2, output_filter: true };
    s.cpu = Some(CpuProfile { cycles_per_frame: vec![1000] });
    let r = check(&s);
    assert!(r.is_clear(), "{:#?}", r.marks().collect::<Vec<_>>());
    let seen: Vec<Rule> = r.infos().map(|f| f.rule).collect();
    for rule in [Rule::N04, Rule::N06, Rule::N07, Rule::K01, Rule::K02, Rule::K03, Rule::K04, Rule::K05, Rule::K09, Rule::K10, Rule::D01, Rule::D04, Rule::D05, Rule::D06, Rule::S03, Rule::T01, Rule::T02] {
        assert!(seen.contains(&rule), "{} missing", rule.id());
    }
}

#[test]
fn strict_refuses_while_any_mark_remains() {
    // Spec §5: Warn exports and lists; Strict refuses while any mark remains.
    let mut t = track(Pulse, Some(LANE_P1));
    assert!(!one(Target::Nes2A03, t.clone()).strict_refuses());
    t.fader_db = -1.0;
    let r = one(Target::Nes2A03, t);
    assert!(r.strict_refuses());
    assert_eq!(r.marks().count(), 1);
    assert!(r.marks().all(|f| !f.message.is_empty()));
}

#[test]
fn per_track_rules_apply_only_to_console_tracks() {
    // Spec §2: a studio track (C-02, C-03) isn't in the export; its other differences aren't listed.
    let mut t = with_notes(track(Pulse, None), &[10, 10]);
    t.unison = 4;
    t.pan = 5;
    let r = check(&song(Target::Nes2A03, vec![track(Pulse, Some(LANE_P1)), t]));
    assert_eq!(r.marks().map(|f| f.rule).collect::<Vec<_>>(), vec![Rule::C03]);
}
