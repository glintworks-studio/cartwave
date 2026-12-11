//! `scales.rs`: the list, and `nearest` / `contains` / `step` against plain
//! brute force over every root, scale and pitch.

use super::*;

/// Every key: 12 roots × 14 scales.
fn keys() -> impl Iterator<Item = Key> {
    (0..12u8).flat_map(|r| ALL.iter().map(move |s| Key::new(r, s)))
}

/// The list the owner signed (batch 5 spec Q6, d-2026-12-10-22 6a), names
/// and order exactly.
#[test]
fn the_fourteen_scales_of_the_spec_in_its_order() {
    let names: Vec<&str> = ALL.iter().map(|s| s.name).collect();
    assert_eq!(
        names,
        [
            "Major",
            "Minor",
            "Dorian",
            "Phrygian",
            "Lydian",
            "Mixolydian",
            "Locrian",
            "Harmonic Minor",
            "Melodic Minor",
            "Major Pentatonic",
            "Minor Pentatonic",
            "Blues",
            "Whole Tone",
            "Chromatic",
        ]
    );
    assert_eq!(ALL[MAJOR].name, "Major");
    assert_eq!(ALL[MINOR].name, "Minor");
    assert_eq!(ALL[CHROMATIC].name, "Chromatic");
    // Keys are unique, lower case, and find their scale.
    for (i, s) in ALL.iter().enumerate() {
        assert_eq!(s.key, s.key.to_lowercase());
        assert_eq!(by_key(s.key), Some(&ALL[i]));
        assert!(s.has(0), "{} holds its root", s.name);
        assert!(!s.is_empty());
    }
    assert_eq!(by_key("hirajoshi"), None);
}

/// The intervals, written out: a wrong bit in a mask is a wrong note.
#[test]
fn each_scale_has_its_intervals() {
    let want: [&[u8]; COUNT] = [
        &[0, 2, 4, 5, 7, 9, 11],
        &[0, 2, 3, 5, 7, 8, 10],
        &[0, 2, 3, 5, 7, 9, 10],
        &[0, 1, 3, 5, 7, 8, 10],
        &[0, 2, 4, 6, 7, 9, 11],
        &[0, 2, 4, 5, 7, 9, 10],
        &[0, 1, 3, 5, 6, 8, 10],
        &[0, 2, 3, 5, 7, 8, 11],
        &[0, 2, 3, 5, 7, 9, 11],
        &[0, 2, 4, 7, 9],
        &[0, 3, 5, 7, 10],
        &[0, 3, 5, 6, 7, 10],
        &[0, 2, 4, 6, 8, 10],
        &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
    ];
    for (s, w) in ALL.iter().zip(want) {
        assert_eq!(s.intervals().collect::<Vec<_>>(), w, "{}", s.name);
        assert_eq!(s.len() as usize, w.len());
    }
    // The seven modes are rotations of the major scale.
    let major: Vec<u8> = ALL[MAJOR].intervals().collect();
    for (shift, ix) in [(2u8, 2usize), (4, 3), (5, 4), (7, 5), (9, 1), (11, 6)] {
        let mode: Vec<u8> = (0..7).map(|i| (major[(i + major.iter().position(|&x| x == shift).unwrap()) % 7] + 12 - shift) % 12).collect();
        assert_eq!(ALL[ix].intervals().collect::<Vec<_>>(), mode, "{} is major from {}", ALL[ix].name, shift);
    }
}

#[test]
fn the_roots_are_c_to_b() {
    let names: Vec<&str> = ROOTS.iter().map(|r| r.name).collect();
    assert_eq!(names, ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"]);
    assert_eq!(Key::new(9, &ALL[MINOR]).name(), "A Minor");
    assert_eq!(Key::new(21, &ALL[MAJOR]).root, 9);
}

/// `contains`, by pitch class from the written intervals.
#[test]
fn contains_is_the_pitch_class_test() {
    for k in keys() {
        for p in 0..=127u8 {
            let pc = (p as i32 - k.root as i32).rem_euclid(12) as u8;
            assert_eq!(contains(k, p), k.scale.intervals().any(|i| i == pc), "{} {p}", k.name());
        }
    }
}

/// The nearest pitch by brute force: every key pitch in 0-127, the smallest
/// distance, the lower one on a tie.
fn oracle(k: Key, p: u8) -> u8 {
    (0..=127u8)
        .filter(|&q| contains(k, q))
        .min_by_key(|&q| ((q as i32 - p as i32).abs(), q))
        .unwrap()
}

/// The exit check: 12 roots × 14 scales × every pitch 0-127.
#[test]
fn nearest_is_the_nearer_key_pitch_lower_on_a_tie_for_every_root_scale_and_pitch() {
    let mut moved = 0;
    let mut ties = 0;
    for k in keys() {
        for p in 0..=127u8 {
            let n = nearest(k, p);
            assert_eq!(n, oracle(k, p), "{} pitch {p}", k.name());
            assert!(contains(k, n));
            if contains(k, p) {
                assert_eq!(n, p, "a key pitch stays");
            } else {
                moved += 1;
                let d = (n as i32 - p as i32).abs();
                if p as i32 + d <= 127 && n < p && contains(k, p + d as u8) {
                    ties += 1;
                }
            }
        }
    }
    // The run did test both moves and ties (not vacuous).
    assert!(moved > 5000, "{moved}");
    assert!(ties > 500, "{ties}");
    // Above 127 (a pitch u8 can hold): the nearest one inside 0-127.
    for k in keys() {
        for p in 128..=255u8 {
            assert_eq!(nearest(k, p), (0..=127u8).rev().find(|&q| contains(k, q)).unwrap());
        }
    }
}

/// Worked cases, readable: the spec's mockup 3 (G#4 in A Minor goes to G4,
/// a tie), and the ends of the MIDI range.
#[test]
fn nearest_worked_cases() {
    let a_minor = Key::new(9, &ALL[MINOR]);
    assert_eq!(nearest(a_minor, 68), 67, "G#4 → G4 (G4 and A4 equally near: the lower)");
    let c_major = Key::new(0, &ALL[MAJOR]);
    assert_eq!(nearest(c_major, 61), 60, "C#4 → C4 (tie)");
    assert_eq!(nearest(c_major, 66), 65, "F#4 → F4 (tie)");
    let c_pent = Key::new(0, &ALL[9]);
    assert_eq!(nearest(c_pent, 65), 64, "F4 → E4 (1 below, 2 above)");
    assert_eq!(nearest(c_pent, 71), 72, "B4 → C5 (1 above, 2 below): not always down");
    let b_major = Key::new(11, &ALL[MAJOR]);
    assert_eq!(nearest(b_major, 0), 1, "C-1 is not in B major; C#-1 is");
    let c_pent_top = nearest(c_pent, 127);
    assert_eq!(c_pent_top, 127, "G9 is in C major pentatonic");
    let cs_major = Key::new(1, &ALL[MAJOR]);
    assert_eq!(nearest(cs_major, 127), 126, "G9 isn't in C# major: F#9 (G#9 is out of range)");
    for k in keys().filter(|k| k.scale.key == "chromatic") {
        assert!((0..=127u8).all(|p| nearest(k, p) == p), "Chromatic moves nothing");
    }
}

#[test]
fn step_moves_by_key_pitches() {
    let c_major = Key::new(0, &ALL[MAJOR]);
    assert_eq!(step(c_major, 60, 0), Some(60));
    assert_eq!(step(c_major, 60, 1), Some(62));
    assert_eq!(step(c_major, 60, 7), Some(72));
    assert_eq!(step(c_major, 60, -1), Some(59));
    assert_eq!(step(c_major, 61, 1), Some(62), "from outside: the next one above");
    assert_eq!(step(c_major, 61, -1), Some(60), "from outside: the next one below");
    assert_eq!(step(c_major, 127, 1), None);
    assert_eq!(step(c_major, 0, -1), None);
    // Every key: n steps up then n down from a key pitch comes back; each
    // step lands on a key pitch and skips none.
    for k in keys() {
        for p in (0..=127u8).filter(|&p| contains(k, p)) {
            for n in 1..=8 {
                if let Some(up) = step(k, p, n) {
                    assert!(contains(k, up));
                    assert_eq!((p + 1..up).filter(|&q| contains(k, q)).count() as i32, n - 1, "{} {p} +{n}", k.name());
                    assert_eq!(step(k, up, -n), Some(p));
                }
            }
        }
    }
}
