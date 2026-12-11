//! Chip Arp (DC5): one note at a time, on the frame grid, in the style's
//! order, seeded, and a single note passes through.

use super::*;
use crate::devices::{Kind, MidiKind};

const ARP: Kind = Kind::Midi(MidiKind::ChipArp);

/// A Chip Arp with `style`, `rate`, `gate`, `octaves`, `hold`.
fn device(style: Style, rate: u64, gate: u64, octaves: u8, hold: bool) -> Device {
    let mut d = Device::new(7, ARP);
    let style = [Style::Up, Style::Down, Style::UpDown, Style::AsPlayed, Style::Random].iter().position(|s| *s == style).unwrap();
    for (i, v) in [(STYLE, style as f32), (RATE, rate as f32), (GATE, gate as f32), (OCTAVES, octaves as f32), (HOLD, if hold { 1.0 } else { 0.0 })] {
        d.set(i, v);
    }
    d
}

fn chain(notes: &[(u64, u64, u8)]) -> Vec<ChainNote> {
    notes
        .iter()
        .enumerate()
        .map(|(source, &(s, l, p))| {
            let mut note = Note::new(s, l, p);
            note.volume = Some(source as u8 + 3);
            ChainNote { note, source, made_by: None }
        })
        .collect()
}

fn arp(d: &Device, clock: &Clock, notes: &[(u64, u64, u8)], hold_end: u64) -> Vec<ChainNote> {
    let value = |p: usize, _t: u64| d.values[p];
    arpeggiate(d, clock, &value, &|_| hold_end, false, chain(notes))
}

fn pitches(out: &[ChainNote]) -> Vec<u8> {
    out.iter().map(|n| n.note.pitch).collect()
}

const C_MAJOR: [(u64, u64, u8); 3] = [(0, 3840, 60), (0, 3840, 64), (0, 3840, 67)];

#[test]
fn the_table_keeps_dc1s_keys_and_defaults() {
    let keys: Vec<&str> = PARAMS.iter().map(|p| p.key).collect();
    assert_eq!(keys, ["style", "rate", "gate", "octaves", "hold"]);
    let styles: Vec<&str> = STYLES.iter().map(|c| c.key).collect();
    assert_eq!(styles, ["up", "down", "up_down", "as_played", "random"], "saved by key");
    for (k, i) in [("style", STYLE), ("rate", RATE), ("gate", GATE), ("octaves", OCTAVES), ("hold", HOLD)] {
        assert_eq!(ARP.param_index(k), Some(i));
    }
    let d = Device::new(1, ARP);
    assert_eq!(Style::of(d.values[STYLE]), Style::Up);
    assert_eq!((d.values[RATE], d.values[GATE], d.values[OCTAVES], d.values[HOLD]), (1.0, 16.0, 0.0, 0.0));
}

#[test]
fn the_clock_is_the_players_frame_grid() {
    // 150 BPM: a frame tick is 39.93 ticks (chip::player's notes).
    let c = Clock::new(150.0, None);
    assert_eq!(c.pos(0), 0.0);
    assert!((c.pos(1) - 39.93).abs() < 0.01, "{}", c.pos(1));
    for tick in [0u64, 1, 39, 40, 41, 960, 12_345, 1_000_000] {
        let f = c.frame_of(tick);
        assert!(c.pos(f) >= tick as f64, "frame {f} reaches {tick}");
        assert!(f == 0 || c.pos(f - 1) < tick as f64, "and is the first");
    }
    for f in [0u64, 1, 2, 59, 60, 3600, 100_000] {
        let t = c.tick_of(f);
        assert_eq!(c.frame_of(t), f, "a note at frame {f}'s first tick starts on frame {f}");
    }
    // The slowest and fastest tempos keep a frame longer than a tick.
    for bpm in [40.0, 300.0] {
        let c = Clock::new(bpm, None);
        for f in 1..2000 {
            assert!(c.tick_of(f) > c.tick_of(f - 1));
            assert_eq!(c.frame_of(c.tick_of(f)), f);
        }
    }
}

#[test]
fn the_clock_follows_a_tempo_map() {
    use chip::auto::AutoPoint;
    // 120 BPM ramping to 180 over two bars, then 180.
    let map = TempoMap::build(&[AutoPoint { tick: 0, value: 120.0, curve: 0.0 }, AutoPoint { tick: 7680, value: 180.0, curve: 0.0 }]).unwrap();
    let c = Clock::new(120.0, Some(Arc::new(map.clone())));
    for f in 0..2000u64 {
        let want = map.view().tick_at((f * CPU_CYCLES_PER_FRAME_X2 / 2) as f64);
        assert_eq!(c.pos(f), want);
        assert_eq!(c.frame_of(c.tick_of(f)), f);
    }
}

#[test]
fn up_down_up_down_and_as_played_orders() {
    let c = Clock::new(150.0, None);
    let first = |s: Style, notes: &[(u64, u64, u8)], n: usize| pitches(&arp(&device(s, 1, 1, 0, false), &c, notes, 0))[..n].to_vec();
    assert_eq!(first(Style::Up, &C_MAJOR, 7), [60, 64, 67, 60, 64, 67, 60]);
    assert_eq!(first(Style::Down, &C_MAJOR, 7), [67, 64, 60, 67, 64, 60, 67]);
    assert_eq!(first(Style::UpDown, &C_MAJOR, 9), [60, 64, 67, 64, 60, 64, 67, 64, 60]);
    // Two notes Up-Down: no repeated ends.
    assert_eq!(first(Style::UpDown, &C_MAJOR[..2], 4), [60, 64, 60, 64]);
    // As Played: written order for notes on one tick, else start order.
    let played = [(0, 3840, 67), (0, 3840, 60), (0, 3840, 64)];
    assert_eq!(first(Style::AsPlayed, &played, 6), [67, 60, 64, 67, 60, 64]);
    // Written order doesn't matter to Up.
    assert_eq!(first(Style::Up, &played, 3), [60, 64, 67]);
}

#[test]
fn octaves_walk_above_the_chord_in_the_styles_order() {
    let c = Clock::new(150.0, None);
    let up = pitches(&arp(&device(Style::Up, 1, 1, 2, false), &c, &C_MAJOR[..2], 0));
    assert_eq!(up[..7], [60, 64, 72, 76, 84, 88, 60]);
    let down = pitches(&arp(&device(Style::Down, 1, 1, 1, false), &c, &C_MAJOR[..2], 0));
    assert_eq!(down[..5], [76, 72, 64, 60, 76]);
    // Above G9 an octave isn't played.
    let top = pitches(&arp(&device(Style::Up, 1, 1, 3, false), &c, &[(0, 960, 110)], 0));
    assert_eq!(top[..3], [110, 122, 110], "no octave above G9 (127)");
    // Drum rows: no octaves.
    let d = device(Style::Up, 1, 1, 3, false);
    let drums = arpeggiate(&d, &c, &|p, _| d.values[p], &|_| 0, true, chain(&C_MAJOR[..2]));
    assert_eq!(drums.iter().map(|n| n.note.pitch).collect::<Vec<_>>()[..4], [60, 64, 60, 64]);
}

#[test]
fn steps_are_rate_frames_apart_and_last_gate_frames() {
    for bpm in [40.0, 97.0, 150.0, 300.0] {
        let c = Clock::new(bpm, None);
        for rate in [1u64, 2, 3, 7, 16] {
            for gate in [1u64, 2, rate, 16] {
                // A chord that starts off the frame grid.
                let s = 1000;
                let out = arp(&device(Style::Up, rate, gate, 0, false), &c, &[(s, 7680, 60), (s, 7680, 64), (s, 7680, 67)], 0);
                assert!(out.len() > 3);
                let f0 = c.frame_of(s);
                assert_eq!(out[0].note.start, s, "the first step is the chord's start");
                for (k, n) in out.iter().enumerate() {
                    let f = f0 + k as u64 * rate;
                    if k > 0 {
                        assert_eq!(n.note.start, c.tick_of(f), "bpm {bpm} rate {rate}: step {k} on frame {f}");
                    }
                    assert_eq!(c.frame_of(n.note.start), f);
                    let end = n.note.start + n.note.len;
                    if end < s + 7680 {
                        assert_eq!(end, c.tick_of(f + gate.min(rate)), "gate {gate}");
                    } else {
                        assert_eq!(end, s + 7680, "cut at the chord's end");
                    }
                }
            }
        }
    }
}

#[test]
fn notes_it_makes_name_the_device_and_the_written_note() {
    let c = Clock::new(150.0, None);
    let out = arp(&device(Style::Up, 2, 2, 0, false), &c, &[(0, 960, 64), (0, 960, 60)], 0);
    for n in &out {
        assert_eq!(n.made_by, Some(7));
        let src = if n.note.pitch == 64 { 0 } else { 1 };
        assert_eq!(n.source, src);
        assert_eq!(n.note.volume, Some(src as u8 + 3), "the written note's volume");
    }
}

#[test]
fn a_single_note_passes_through() {
    let c = Clock::new(150.0, None);
    let notes = [(100, 500, 60), (700, 300, 62), (1000, 2000, 65)];
    for style in [Style::Up, Style::Down, Style::UpDown, Style::AsPlayed, Style::Random] {
        for (rate, gate) in [(1, 1), (3, 1), (16, 16)] {
            let out = arp(&device(style, rate, gate, 0, false), &c, &notes, 0);
            assert_eq!(out, chain(&notes), "{style:?} rate {rate} gate {gate}");
        }
    }
}

#[test]
fn random_is_seeded_by_the_chords_start() {
    let c = Clock::new(150.0, None);
    let d = device(Style::Random, 1, 1, 1, false);
    let chord = |s: u64| [(s, 3840, 60), (s, 3840, 64), (s, 3840, 67)];
    let a = pitches(&arp(&d, &c, &chord(0), 0));
    assert_eq!(a, pitches(&arp(&d, &c, &chord(0), 0)), "a render repeats");
    let b = pitches(&arp(&d, &c, &chord(960), 0));
    assert_ne!(a, b, "another start, another pattern");
    for p in [60, 64, 67, 72, 76, 79] {
        assert!(a.contains(&p), "{p} plays");
    }
    // Fixed: a change to the hash changes saved songs' sound.
    assert_eq!(a[..8], [72, 67, 76, 79, 64, 72, 72, 72]);
}

#[test]
fn each_new_note_restarts_the_pattern() {
    let c = Clock::new(150.0, None);
    // C-E-G, then A joins at 1000: the arp restarts at 1000 from the bottom.
    let out = arp(&device(Style::Up, 1, 1, 0, false), &c, &[(0, 3840, 60), (0, 3840, 64), (0, 3840, 67), (1000, 2840, 69)], 0);
    let at = out.iter().position(|n| n.note.start == 1000).expect("a step at the new note");
    assert_eq!(pitches(&out[at..at + 5]), [60, 64, 67, 69, 60]);
    assert!(out[..at].iter().all(|n| n.note.start + n.note.len <= 1000), "the run before ends there");
}

#[test]
fn hold_keeps_playing_until_the_next_note_or_the_clips_end() {
    let c = Clock::new(150.0, None);
    let notes = [(0, 480, 60), (0, 480, 64), (1920, 480, 67), (1920, 480, 71)];
    let off = arp(&device(Style::Up, 2, 2, 0, false), &c, &notes, 3840);
    assert!(off.iter().all(|n| n.note.start < 480 || n.note.start >= 1920), "Hold off: silence between the chords");
    let on = arp(&device(Style::Up, 2, 2, 0, true), &c, &notes, 3840);
    let gap: Vec<&ChainNote> = on.iter().filter(|n| n.note.start >= 480 && n.note.start < 1920).collect();
    assert!(!gap.is_empty() && gap.iter().all(|n| [60, 64].contains(&n.note.pitch)), "Hold on: the first chord goes on");
    assert!(on.iter().all(|n| n.note.start + n.note.len <= 3840), "until the clip's end");
    let last = on.last().unwrap();
    assert!(last.note.start + last.note.len > 3840 - 2 * 40, "close to it");
    assert!([67, 71].contains(&last.note.pitch));
}

/// A small deterministic generator for the property test.
fn lcg(s: &mut u64) -> u64 {
    *s = s.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
    *s >> 33
}

#[test]
fn whatever_comes_in_goes_out_one_note_at_a_time_on_the_frame_grid() {
    let mut seed = 5u64;
    for case in 0..400 {
        let bpm = [40.0, 90.0, 133.0, 150.0, 300.0][case % 5];
        let c = Clock::new(bpm, None);
        let mut notes = Vec::new();
        for _ in 0..(1 + lcg(&mut seed) % 12) {
            let s = lcg(&mut seed) % 8000;
            let l = 1 + lcg(&mut seed) % 3000;
            notes.push((s, l, 30 + (lcg(&mut seed) % 60) as u8));
        }
        let style = [Style::Up, Style::Down, Style::UpDown, Style::AsPlayed, Style::Random][(lcg(&mut seed) % 5) as usize];
        let d = device(style, 1 + lcg(&mut seed) % 16, 1 + lcg(&mut seed) % 16, (lcg(&mut seed) % 4) as u8, lcg(&mut seed).is_multiple_of(2));
        let out = arp(&d, &c, &notes, 12_000);
        assert_eq!(out, arp(&d, &c, &notes, 12_000), "deterministic");
        let starts: Vec<u64> = notes.iter().map(|n| n.0).collect();
        for w in out.windows(2) {
            assert!(w[0].note.start + w[0].note.len <= w[1].note.start, "case {case}: {:?} overlaps {:?}", w[0].note, w[1].note);
        }
        for n in &out {
            assert!(n.note.len > 0);
            let on_grid = c.tick_of(c.frame_of(n.note.start)) == n.note.start;
            assert!(on_grid || starts.contains(&n.note.start), "case {case}: {} is a step's frame or a written start", n.note.start);
            assert!(n.source < notes.len());
        }
    }
}
