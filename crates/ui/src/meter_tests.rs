//! `meter.rs`: the map against the spec's worked examples (batch 5 §1, §2.2,
//! §2.3) and against today's 4/4 arithmetic.

use super::*;

const Q: i64 = PPQ as i64;

fn sig(n: u8, d: u8) -> Sig {
    Sig::new(n, d).unwrap()
}

fn ch(tick: i64, n: u8, d: u8) -> Change {
    Change { tick: tick as u32, sig: sig(n, d) }
}

/// The spec's exit map (§2.3): 4/4, 3/4 from bar 5, 7/8 from bar 9, 4/4
/// from bar 12.
fn exit_map() -> MeterMap {
    let b5 = 4 * 4 * Q;
    let b9 = b5 + 4 * 3 * Q;
    let b12 = b9 + 3 * 7 * Q / 2;
    MeterMap::new(Sig::FOUR_FOUR, vec![ch(b5, 3, 4), ch(b9, 7, 8), ch(b12, 4, 4)])
}

#[test]
fn bar_and_beat_lengths_are_the_specs() {
    assert_eq!(sig(4, 4).bar_ticks(), 3840);
    assert_eq!(sig(3, 4).bar_ticks(), 2880);
    assert_eq!(sig(6, 8).bar_ticks(), 2880);
    assert_eq!(sig(7, 8).bar_ticks(), 3360);
    assert_eq!(sig(5, 4).bar_ticks(), 4800);
    assert_eq!(sig(6, 8).beat_ticks(), 480, "6/8 counts eighths");
    assert_eq!(sig(3, 16).beat_ticks(), 240);
    assert_eq!(sig(1, 1).bar_ticks(), 3840);
    assert_eq!(sig(99, 16).bar_ticks(), 99 * 240);
}

#[test]
fn only_one_or_two_digits_over_1_2_4_8_16_are_signatures() {
    assert_eq!(Sig::new(0, 4), None);
    assert_eq!(Sig::new(100, 4), None);
    for d in [0, 3, 5, 6, 32] {
        assert_eq!(Sig::new(4, d), None, "/{d}");
    }
    for d in DENOMINATORS {
        assert!(Sig::new(1, d).is_some() && Sig::new(99, d).is_some());
    }
}

#[test]
fn typed_signatures_take_lives_separators() {
    for t in ["3/4", "3 4", " 3/4 ", "3,4", "3.4", "3  4", "3 / 4"] {
        assert_eq!(Sig::parse(t), Some(sig(3, 4)), "{t:?}");
    }
    assert_eq!(Sig::parse("12/8"), Some(sig(12, 8)));
    for t in ["", "3", "3/4/4", "3/5", "0/4", "100/4", "x/4", "3/04x", "-3/4", "003/4"] {
        assert_eq!(Sig::parse(t), None, "{t:?}");
    }
    assert_eq!(sig(7, 8).text(), "7/8");
    assert_eq!(Sig::parse(&sig(13, 16).text()), Some(sig(13, 16)));
}

/// A 4/4 map with no changes gives exactly today's numbers: bar `n` at
/// `(n-1) × TICKS_PER_BAR`, Snap to Bar as `Snap::Bar` rounds, on both sides
/// of tick 0.
#[test]
fn four_four_with_no_changes_is_todays_arithmetic() {
    let m = MeterMap::default();
    assert!(m.is_four_four());
    let tpb = crate::state::TICKS_PER_BAR as i64;
    for t in (-3 * tpb..40 * tpb).step_by(97) {
        let b = m.bar_at(t);
        assert_eq!(b.start, t.div_euclid(tpb) * tpb, "{t}");
        assert_eq!(b.number, t.div_euclid(tpb) + 1);
        assert_eq!(b.len as i64, tpb);
        assert_eq!(m.round_to_bar(t), crate::state::Snap::Bar.round(t), "{t}");
        assert_eq!(m.floor_to_bar(t), t.div_euclid(tpb) * tpb);
        if t >= 0 {
            let p = m.place(t);
            assert_eq!((p.bar, p.beat, p.ticks), (t / tpb + 1, (t % tpb / Q) as u32 + 1, (t % Q) as u32));
        }
    }
    assert!(m.short_bars().is_empty());
    let starts: Vec<i64> = m.bars(0, 4 * tpb).map(|b| b.start).collect();
    assert_eq!(starts, [0, tpb, 2 * tpb, 3 * tpb]);
}

/// The exit map: bars count on 1-14 through each change (Q1 a), each bar its
/// signature's length.
#[test]
fn bars_count_on_through_every_change() {
    let m = exit_map();
    let bars: Vec<(i64, i64, u32)> = m.bars(0, m.bar_start(15)).map(|b| (b.number, b.start, b.len)).collect();
    let mut want = Vec::new();
    let mut t = 0;
    for n in 1..=14 {
        let len = match n {
            1..=4 => 3840,
            5..=8 => 2880,
            9..=11 => 3360,
            _ => 3840,
        };
        want.push((n, t, len));
        t += len as i64;
    }
    assert_eq!(bars, want);
    for &(n, start, _) in &want {
        assert_eq!(m.bar_start(n), start);
        assert_eq!(m.bar_at(start).number, n);
        assert_eq!(m.place(start), Place { bar: n, beat: 1, ticks: 0, sig: m.sig_at(start) });
    }
    assert_eq!(m.sig_at(m.bar_start(9)), sig(7, 8));
    assert_eq!(m.sig_at(m.bar_start(9) - 1), sig(3, 4));
    // Mid-bar 9 (7/8): beat 4 of 7, 100 ticks in.
    let p = m.place(m.bar_start(9) + 3 * Q / 2 + 100);
    assert_eq!((p.bar, p.beat, p.ticks), (9, 4, 100));
    assert!(m.short_bars().is_empty(), "every change here is on a bar line");
}

/// Snap to Bar lands on the map's bar lines: 2880- and 3360-tick bars.
#[test]
fn snap_to_bar_follows_the_map() {
    let m = exit_map();
    let (b6, b7) = (m.bar_start(6), m.bar_start(7));
    assert_eq!(b7 - b6, 2880);
    assert_eq!(m.round_to_bar(b6 + 1439), b6);
    assert_eq!(m.round_to_bar(b6 + 1440), b7, "a tie goes to the later line, as the fixed grids");
    let (b10, b11) = (m.bar_start(10), m.bar_start(11));
    assert_eq!(b11 - b10, 3360);
    assert_eq!(m.round_to_bar(b10 + 1679), b10);
    assert_eq!(m.round_to_bar(b10 + 1680), b11);
    assert_eq!(m.floor_to_bar(b11 - 1), b10);
}

/// Spec §2.2: a 3/4 change at 4.3.1 in 4/4 makes bar 4 two beats long; bar
/// 5 starts at the change.
#[test]
fn a_change_mid_bar_leaves_a_short_bar_with_its_own_number() {
    let at = 3 * 3840 + 2 * Q;
    let m = MeterMap::new(Sig::FOUR_FOUR, vec![ch(at, 3, 4)]);
    let b4 = m.bar(4);
    assert_eq!((b4.start, b4.len, b4.sig), (3 * 3840, 1920, Sig::FOUR_FOUR));
    assert!(b4.is_short());
    assert_eq!(m.bar_start(5), at);
    assert_eq!(m.bar(5).sig, sig(3, 4));
    assert_eq!(m.bar_start(6), at + 2880);
    assert_eq!(m.short_bars(), vec![b4]);
    // Snap inside the short bar rounds between its own ends.
    assert_eq!(m.round_to_bar(3 * 3840 + 959), 3 * 3840);
    assert_eq!(m.round_to_bar(3 * 3840 + 960), at);
    let p = m.place(at - 1);
    assert_eq!((p.bar, p.beat), (4, 2));
}

#[test]
fn beat_lines_are_the_denominators_note() {
    let m = exit_map();
    let b9 = m.bar_start(9);
    let beats: Vec<i64> = m.beats(b9, b9 + 3360).collect();
    assert_eq!(beats.len(), 7, "seven eighths in a 7/8 bar");
    assert!(beats.windows(2).all(|w| w[1] - w[0] == 480));
    // Across the 3/4 → 7/8 line: quarters, then eighths.
    let around: Vec<i64> = m.beats(b9 - 2 * Q, b9 + Q).collect();
    assert_eq!(around, [b9 - 2 * Q, b9 - Q, b9, b9 + Q / 2]);
}

#[test]
fn changes_stay_sorted_one_per_tick_and_after_zero() {
    let mut m = MeterMap::new(sig(3, 4), vec![ch(5760, 7, 8), ch(2880, 6, 8), ch(5760, 5, 4), ch(0, 2, 4)]);
    assert_eq!(m.song(), sig(2, 4), "a change at tick 0 is the song's signature");
    assert_eq!(m.changes(), [ch(2880, 6, 8), ch(5760, 5, 4)], "the later of two at one tick wins");
    m.insert(ch(2880, 3, 8));
    assert_eq!(m.changes()[0], ch(2880, 3, 8), "a change at a taken tick replaces it");
    assert!(!m.remove(0), "the song's own signature can't be removed");
    assert!(!m.remove(1234));
    assert!(m.remove(2880));
    assert_eq!(m.changes(), [ch(5760, 5, 4)]);
    assert!(!m.is_four_four());
    m.set_song(Sig::FOUR_FOUR);
    assert!(m.remove(5760));
    assert!(m.is_four_four());
    assert_eq!(m, MeterMap::default(), "an emptied map equals a new one (no unsaved change left behind)");
}

#[test]
fn the_meter_cell_edits_the_signature_in_force_and_never_adds_one() {
    let mut m = exit_map();
    let b10 = m.bar_start(10);
    m.set_in_force(b10 as u32, sig(5, 8));
    assert_eq!(m.changes().len(), 3);
    assert_eq!(m.sig_at(m.bar_start(9)), sig(5, 8));
    m.set_in_force(100, sig(3, 4));
    assert_eq!(m.song(), sig(3, 4));
    assert_eq!(m.changes().len(), 3);
    // Bars recount after an edit: bar 2 is now 2880 ticks in.
    assert_eq!(m.bar_start(2), 2880);
}
