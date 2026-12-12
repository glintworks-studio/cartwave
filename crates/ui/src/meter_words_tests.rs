//! MT3 (batch 5 spec §2.6, §2.8): the checker's locations, Zoom to Fit's
//! words and a MIDI import's whole-bar trim count the meter map's bars; 4/4
//! is unchanged.

use crate::state::meter::{Change, MeterMap, Sig};
use crate::state::{Arrangement, Target, TICKS_PER_BAR};

fn sig(n: u8, d: u8) -> Sig {
    Sig::new(n, d).unwrap()
}

/// 4/4 → 3/4 (bar 5) → 7/8 (bar 9) → 4/4 (bar 12).
fn exit_map() -> MeterMap {
    MeterMap::new(sig(4, 4), vec![Change { tick: 15_360, sig: sig(3, 4) }, Change { tick: 26_880, sig: sig(7, 8) }, Change { tick: 36_960, sig: sig(4, 4) }])
}

/// 4/4 with a 3/4 change at 4.3.1 (bar 4 is short).
fn mid_bar_map() -> MeterMap {
    MeterMap::new(sig(4, 4), vec![Change { tick: 13_440, sig: sig(3, 4) }])
}

fn words_bars(m: &MeterMap, end: u32) -> String {
    let w = crate::edit::fit_song_words(m, Some(end));
    w.split(" \u{B7} ").next().unwrap().to_string()
}

#[test]
fn zoom_to_fit_names_the_maps_last_bar() {
    let four = MeterMap::default();
    for end in (0..30 * TICKS_PER_BAR).step_by(97) {
        let old = (end as f64 / TICKS_PER_BAR as f64).ceil().max(1.0) as u32;
        assert_eq!(words_bars(&four, end), format!("The whole song in view: bars 1 to {old}"), "4/4 end {end}");
    }
    let m = exit_map();
    assert_eq!(words_bars(&m, 15_360), "The whole song in view: bars 1 to 4");
    assert_eq!(words_bars(&m, 15_360 + 1), "The whole song in view: bars 1 to 5");
    assert_eq!(words_bars(&m, 26_880 + 1), "The whole song in view: bars 1 to 9");
    assert_eq!(words_bars(&m, 36_960 + 3840), "The whole song in view: bars 1 to 12");
    assert_eq!(words_bars(&mid_bar_map(), 13_440), "The whole song in view: bars 1 to 4", "the short bar is bar 4");
}

/// A chord on Pulse 1 in a clip at `clip_start`, its notes `at` ticks in:
/// the checker marks the notes (N-01), and the panel says where.
fn chord_place(meter: MeterMap, clip_start: u32, at: u32) -> String {
    let mut a = Arrangement::empty();
    a.meter = meter;
    let id = a.add_clip(0, clip_start, 3840);
    let c = a.clip_mut(id).unwrap();
    c.notes = [60u8, 64, 67].iter().enumerate().map(|(i, &p)| crate::notes::Note { id: i as u32 + 1, start: at, len: 240, pitch: p, volume: None, fx: Default::default() }).collect();
    c.next_note_id = 4;
    let k = crate::checker::adapter::check_project(&a, Target::FamicomVrc6, 0.0, false);
    let rows = crate::checker::panel::rows(&a, &k);
    rows.into_iter().find(|r| r.place.contains(" bar ")).expect("a note row").place
}

#[test]
fn checker_locations_use_the_map() {
    assert!(chord_place(MeterMap::default(), 2 * TICKS_PER_BAR, 960).contains("bar 3 beat 2"), "4/4 as before");
    assert!(chord_place(exit_map(), 26_880, 480).contains("bar 9 beat 2"), "7/8: eighth-note beats");
    assert!(chord_place(exit_map(), 15_360 + 2880, 2 * 960).contains("bar 6 beat 3"), "3/4");
    assert!(chord_place(mid_bar_map(), 13_440, 0).contains("bar 5 beat 1"), "bar 5 starts at the mid-bar change");
}

fn span(start: u32, end: u32) -> crate::midi_tracks::Span {
    (start, end, 60, 100)
}

#[test]
fn import_trims_to_the_maps_whole_bars() {
    use crate::midi_tracks::{part, part_in};
    use chip::voice::VoiceKind;
    // 4/4: the same clip as before the map.
    for (a, b) in [(0u32, 10u32), (100, 3840), (5000, 9000), (3840, 7681), (40_000, 40_001)] {
        let old_first = a / TICKS_PER_BAR * TICKS_PER_BAR;
        let old_len = (b.div_ceil(TICKS_PER_BAR) * TICKS_PER_BAR).saturating_sub(old_first).max(TICKS_PER_BAR);
        let p = part_in("P".into(), VoiceKind::Pulse, vec![span(a, b)], &MeterMap::default());
        assert_eq!((p.first, p.len), (old_first, old_len), "{a}..{b}");
        let q = part("P".into(), VoiceKind::Pulse, vec![span(a, b)]);
        assert_eq!((q.first, q.len), (old_first, old_len));
    }
    // 3/4 bars of 2880.
    let p = part_in("P".into(), VoiceKind::Pulse, vec![span(3000, 3500)], &MeterMap::new(sig(3, 4), vec![]));
    assert_eq!((p.first, p.len), (2880, 2880));
    let p = part_in("P".into(), VoiceKind::Pulse, vec![span(3000, 5760)], &MeterMap::new(sig(3, 4), vec![]));
    assert_eq!((p.first, p.len), (2880, 2880), "an end on a bar line stays there");
    // Across changes: bar 5 (3/4) to the end of bar 9 (7/8).
    let p = part_in("P".into(), VoiceKind::Pulse, vec![span(16_000, 17_000), span(20_000, 27_000)], &exit_map());
    assert_eq!((p.first, p.len), (15_360, 26_880 + 3360 - 15_360));
    // A short bar is a bar: at least its length.
    let p = part_in("P".into(), VoiceKind::Pulse, vec![span(12_000, 12_500)], &mid_bar_map());
    assert_eq!((p.first, p.len), (11_520, 1920));
}
