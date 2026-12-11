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
