//! DC5: Chip Arp's steps land on the console's frames. The arp's output for
//! a chord, written as plain notes on a console track, is traced through
//! the editor's own driver (`nsf::trace_driver`, the frames the NSF
//! compiler writes): the pulse channel's pitch changes on exactly the
//! frames Rate counts, at several tempos and under a tempo envelope, and
//! the checker marks no N-01 on it while the chord as written has one.

use std::sync::Arc;
use ui::automation::{AutoOwner, Envelope, Pt};
use ui::checker::adapter::ChainNote;
use ui::checker::{self, Note};
use ui::devices::chip_arp::{self, Clock, Style};
use ui::devices::{Device, Kind, MidiKind};
use ui::file::Project;
use ui::state::{Clip, Target, TICKS_PER_BAR};

/// A Chip Arp with `style`, `rate`, `gate`.
fn device(style: Style, rate: u64, gate: u64) -> Device {
    let mut d = Device::new(1, Kind::Midi(MidiKind::ChipArp));
    let s = [Style::Up, Style::Down, Style::UpDown, Style::AsPlayed, Style::Random].iter().position(|x| *x == style).unwrap();
    d.set(chip_arp::STYLE, s as f32);
    d.set(chip_arp::RATE, rate as f32);
    d.set(chip_arp::GATE, gate as f32);
    d
}

/// A song on the NES with `notes` (arrangement ticks) on Melody (Pulse 1),
/// one clip of two bars, no loop.
fn song(bpm: f32, notes: &[Note]) -> Project {
    let mut p = Project::new_empty();
    p.bpm = bpm;
    p.target = Target::Nes2A03;
    p.loop_on = false;
    p.arrangement.clips.clear();
    p.arrangement.lanes[0].channel = Some(0);
    let notes = notes
        .iter()
        .enumerate()
        .map(|(i, n)| ui::notes::Note { id: i as u32 + 1, start: n.start as u32, len: n.len as u32, pitch: n.pitch, volume: n.volume, fx: Default::default() })
        .collect();
    p.arrangement.clips.push(Arc::new(Clip::new(900, 0, 0, 2 * TICKS_PER_BAR, "arp".into(), notes)));
    p
}

/// The frames on which Pulse 1's period is written ($4002, $4003).
fn pitch_frames(p: &Project, frames: usize) -> Vec<usize> {
    ui::nsf::trace_driver(p, frames).iter().enumerate().filter(|(_, w)| w.iter().any(|(a, _)| matches!(a, 0x4002 | 0x4003))).map(|(f, _)| f).collect()
}

fn arp(d: &Device, clock: &Clock, chord: &[Note]) -> Vec<Note> {
    let input: Vec<ChainNote> = chord.iter().enumerate().map(|(source, &note)| ChainNote { note, source, made_by: None }).collect();
    chip_arp::arpeggiate(d, clock, &|p, _| d.values[p], &|_| 0, false, input).into_iter().map(|c| c.note).collect()
}

/// C, E, G, B over 1.5 bars, starting `at`.
fn chord(at: u64) -> Vec<Note> {
    [60u8, 64, 67, 71].iter().map(|&p| Note::new(at, TICKS_PER_BAR as u64 * 3 / 2, p)).collect()
}

#[test]
fn the_drivers_pitch_changes_on_every_step_frame() {
    for bpm in [60.0f32, 133.0, 150.0, 211.0] {
        let clock = Clock::new(bpm, None);
        for (style, rate, gate) in [(Style::Up, 1, 1), (Style::Up, 2, 2), (Style::Down, 3, 1), (Style::UpDown, 4, 4), (Style::Random, 5, 2)] {
            let d = device(style, rate, gate);
            let at = 517; // off the frame grid
            let steps = arp(&d, &clock, &chord(at));
            let mut want: Vec<usize> = Vec::new();
            for (k, n) in steps.iter().enumerate() {
                // A step on the pitch the last one played needn't write it.
                if k == 0 || steps[k - 1].pitch != n.pitch || gate < rate {
                    want.push(clock.frame_of(n.start) as usize);
                }
            }
            let last = clock.frame_of(steps.last().unwrap().start) as usize;
            let got: Vec<usize> = pitch_frames(&song(bpm, &steps), last + 2).into_iter().filter(|&f| f <= last).collect();
            let want: Vec<usize> = want.into_iter().filter(|&f| f <= last).collect();
            assert_eq!(got, want, "{bpm} BPM, {style:?} rate {rate} gate {gate}");
            // Rate frames apart, from the chord's first frame.
            let f0 = clock.frame_of(at);
            for (k, n) in steps.iter().enumerate() {
                assert_eq!(clock.frame_of(n.start), f0 + k as u64 * rate);
            }
        }
    }
}

#[test]
fn under_a_tempo_envelope_too() {
    let bpm = 120.0;
    let mut p = song(bpm, &[]);
    let key = (AutoOwner::Main, ui::tempo::ID.to_string());
    *p.arrangement.automation.edit(&key) = Envelope::new(vec![Pt::new(0, 90.0), Pt::new(2 * TICKS_PER_BAR, 240.0)]);
    let clock = Clock::new(bpm, ui::tempo::map(&p.arrangement));
    let d = device(Style::Up, 2, 2);
    let steps = arp(&d, &clock, &chord(300));
    let c = Arc::make_mut(&mut p.arrangement.clips[0]);
    c.notes = steps.iter().enumerate().map(|(i, n)| ui::notes::Note { id: i as u32 + 1, start: n.start as u32, len: n.len as u32, pitch: n.pitch, volume: None, fx: Default::default() }).collect();
    let last = clock.frame_of(steps.last().unwrap().start) as usize;
    let got: Vec<usize> = pitch_frames(&p, last + 2).into_iter().filter(|&f| f <= last).collect();
    let want: Vec<usize> = steps.iter().map(|n| clock.frame_of(n.start) as usize).collect();
    assert_eq!(got, want);
    // The steps speed up in ticks as the tempo rises, two frames each.
    assert!(steps[steps.len() - 2].len > steps[1].len);
}

#[test]
fn the_checker_marks_the_chord_and_not_the_arp() {
    let clock = Clock::new(150.0, None);
    let written = song(150.0, &chord(0));
    let arped = song(150.0, &arp(&device(Style::Up, 1, 1), &clock, &chord(0)));
    let n01 = |p: &Project| {
        let (s, _) = checker::adapter::song_of(&p.arrangement, p.target, p.master_db, true);
        checker::check(&s).findings.iter().filter(|f| f.rule == checker::Rule::N01).count()
    };
    // A clip's notes never overlap (the monophonic rule), so the chord as
    // written is four overlapping notes the checker sees as such.
    assert!(n01(&written) > 0, "the chord on one channel");
    assert_eq!(n01(&arped), 0, "one note at a time");
}

/// A song with a C-E-G-B chord on Melody and, if `arp`, a Chip Arp (Up,
/// 3 frames) on it, at `bpm` (the project's tempo and the arrangement's copy).
fn arp_song(bpm: f32, arp: bool) -> Project {
    let mut p = song(bpm, &chord(0));
    p.arrangement.bpm = bpm;
    if arp {
        let t = AutoOwner::Track(p.arrangement.lanes[0].id);
        let id = p.arrangement.add_device(t, Kind::Midi(MidiKind::ChipArp), None).unwrap();
        p.arrangement.set_device_param(t, id, chip_arp::RATE, 3.0);
    }
    p
}

/// The hub's check (DC5 wiring): a tempo change re-runs the rewrite. With a
/// Chip Arp on, the song's key moves with the tempo (so the app rebuilds
/// the snapshot and re-checks), and the snapshot plays the arp at the new
/// tempo: the same as its output written as notes at that tempo. Without
/// one, the key ignores the tempo, as before.
#[test]
fn a_tempo_change_reruns_the_rewrite() {
    let t = Target::Nes2A03;
    // One song, only the tempo changed (two built songs differ in their
    // clips' revisions, which the key reads).
    let at = |p: &Project, bpm: f32| Project { bpm, arrangement: ui::state::Arrangement { bpm, ..p.arrangement.clone() }, ..p.clone() };
    let slow = arp_song(120.0, true);
    let fast = at(&slow, 150.0);
    assert_ne!(slow.arrangement.content_key(t), fast.arrangement.content_key(t), "the key follows the tempo");
    let plain = arp_song(120.0, false);
    assert_eq!(plain.arrangement.content_key(t), at(&plain, 150.0).arrangement.content_key(t), "no Chip Arp: today's key");
    let mut off = arp_song(120.0, true);
    let id = off.arrangement.lanes[0].devices.midi[0].id;
    off.arrangement.set_device_on(AutoOwner::Track(off.arrangement.lanes[0].id), id, false);
    let mut off_fast = off.clone();
    off_fast.arrangement.bpm = 150.0;
    assert_eq!(off.arrangement.content_key(t), off_fast.arrangement.content_key(t), "a Chip Arp switched off: no tempo in the key");
    for bpm in [120.0f32, 150.0] {
        let p = arp_song(bpm, true);
        let d = p.arrangement.lanes[0].devices.midi[0];
        let baked = song(bpm, &arp(&d, &Clock::new(bpm, None), &chord(0)));
        assert_eq!(p.arrangement.song_snapshot(t, 1), baked.arrangement.song_snapshot(t, 1), "{bpm} BPM: the editor plays the arp at its tempo");
    }
    assert_ne!(slow.arrangement.song_snapshot(t, 1), fast.arrangement.song_snapshot(t, 1));
    // A project whose arrangement copy is stale still exports at its own
    // tempo (the readers that hold a project use `at_bpm`).
    let mut stale = arp_song(120.0, true);
    stale.arrangement.bpm = 150.0;
    assert_eq!(ui::nsf::trace_driver(&stale, 400), ui::nsf::trace_driver(&slow, 400));
    assert_eq!(ui::checker::adapter::project_song(&stale), ui::checker::adapter::project_song(&slow));
}

/// The arrangement's tempo copy is never saved: the file is byte for byte
/// the same whatever it holds, and opening a song sets it from the file's
/// tempo.
#[test]
fn the_tempo_copy_is_never_saved_and_is_set_on_load() {
    let p = arp_song(133.0, true);
    let text = ui::file::to_string(&p);
    let mut other = p.clone();
    other.arrangement.bpm = 77.0;
    assert_eq!(ui::file::to_string(&other), text);
    let q = ui::file::from_str(&text).unwrap();
    assert_eq!((q.bpm, q.arrangement.bpm), (133.0, 133.0));
    // A song with no device: the same bytes as before DC5 (no field).
    let plain = song(133.0, &chord(0));
    assert_eq!(ui::file::from_str(&ui::file::to_string(&plain)).unwrap().arrangement.bpm, 133.0);
}
