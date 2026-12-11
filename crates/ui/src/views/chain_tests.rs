//! DC4: the device chain's row, the effect cards' layout and values, and the
//! browser's effect folders (no window: `chain_app_tests` drives the app).

use crate::views::chain::{Row, GAP, HINT_W};
use crate::views::fx;
use crate::automation::AutoOwner;
use crate::bank::{self, Item};
use crate::devices::{AudioEffect, Kind, MidiKind, Unit};
use crate::state::Arrangement;
use crate::theme::tokens::{DEVICE_H, DEVICE_W};

fn on_grid(v: f32) -> bool {
    (v / 4.0).fract() == 0.0
}

fn song() -> (Arrangement, AutoOwner) {
    let mut a = Arrangement::new_project();
    let t = AutoOwner::Track(a.lanes[0].id);
    for k in [Kind::Audio(AudioEffect::Delay), Kind::Midi(MidiKind::ChipArp), Kind::Audio(AudioEffect::Reverb), Kind::Midi(MidiKind::Chord)] {
        a.add_device(t, k, None).unwrap();
    }
    (a, t)
}

#[test]
fn every_card_fits_its_section_on_the_grid() {
    for k in Kind::ALL {
        let lay = fx::layout(k);
        let w = lay.width();
        assert!(on_grid(w) && w >= fx::MIN_W, "{}: width {w}", k.name());
        assert_eq!(lay.cells.len(), k.params().len(), "{}: every parameter has a control", k.name());
        let mut seen: Vec<(usize, usize)> = Vec::new();
        for c in &lay.cells {
            assert!(!seen.contains(&(c.col, c.row)), "{}: two controls in one cell", k.name());
            seen.push((c.col, c.row));
            let (x, y, cw, ch) = lay.cell_rect(c);
            assert!([x, y, cw, ch].iter().all(|v| on_grid(*v)), "{}: cell {c:?} off the grid: {x} {y} {cw} {ch}", k.name());
            assert!(x >= fx::SEC_X + fx::SEC_PAD && x + cw <= w - fx::SEC_X - fx::SEC_PAD, "{}: cell {c:?} outside the section", k.name());
            assert!(y >= fx::SEC_Y && y + ch <= fx::SEC_Y + fx::SEC_H, "{}: cell {c:?} below the section", k.name());
            let p = &k.params()[c.param];
            let (kx, ky, kw, kh) = lay.control_rect(c, p);
            assert!(kx >= x && kx + kw <= x + cw && ky >= y && ky + kh <= y + ch, "{}: {} outside its cell", k.name(), p.name);
            assert_eq!(lay.cell_at(kx + 1.0, ky + 1.0), Some(*c), "{}: {} is found where it's drawn", k.name(), p.name);
        }
    }
}

/// The card's section ends inside the box.
const _: () = assert!(fx::SEC_Y + fx::SEC_H <= DEVICE_H);

#[test]
fn the_row_is_midi_effects_the_instrument_then_audio_effects() {
    let (a, t) = song();
    let row = Row::of(&a, t).unwrap();
    let names = |v: &[crate::views::chain::Slot]| v.iter().map(|s| s.kind.name()).collect::<Vec<_>>();
    assert_eq!(names(&row.midi), ["Chip Arp", "Chord"]);
    assert_eq!(names(&row.audio), ["Delay", "Reverb"]);
    let mut x = 0.0;
    for s in row.midi.iter() {
        assert_eq!(s.x, x, "{} starts after the one before and the gap", s.kind.name());
        assert_eq!(s.w, fx::layout(s.kind).width());
        x += s.w + GAP;
    }
    assert_eq!(row.inst, Some((x, DEVICE_W)), "the instrument sits after the MIDI effects");
    x += DEVICE_W + GAP;
    for s in row.audio.iter() {
        assert_eq!(s.x, x);
        x += s.w + GAP;
    }
    assert_eq!(row.width, x - GAP);
    assert!(row.slots().all(|s| on_grid(s.x) && on_grid(s.w)));
    // A track with no devices: the instrument alone, where it always was.
    let b = Arrangement::new_project();
    let r = Row::of(&b, AutoOwner::Track(b.lanes[0].id)).unwrap();
    assert_eq!((r.inst, r.width), (Some((0.0, DEVICE_W)), DEVICE_W));
}

#[test]
fn mains_row_has_no_instrument_and_an_empty_one_shows_the_hint() {
    let mut a = Arrangement::new_project();
    let r = Row::of(&a, AutoOwner::Main).unwrap();
    assert_eq!((r.inst, r.width), (None, HINT_W));
    a.add_device(AutoOwner::Main, Kind::Audio(AudioEffect::Limiter), None).unwrap();
    let r = Row::of(&a, AutoOwner::Main).unwrap();
    assert_eq!(r.inst, None);
    assert_eq!(r.audio[0].x, 0.0);
    assert_eq!(r.width, fx::layout(Kind::Audio(AudioEffect::Limiter)).width());
}

#[test]
fn a_drop_or_a_move_lands_by_the_cards_middles() {
    let (a, t) = song();
    let row = Row::of(&a, t).unwrap();
    let (m0, m1) = (row.midi[0], row.midi[1]);
    let (a0, a1) = (row.audio[0], row.audio[1]);
    // MIDI effects: before, between and after the MIDI cards (the
    // instrument's place counts as after them).
    assert_eq!(row.insert_at(true, m0.x + 1.0, None), 0);
    assert_eq!(row.insert_at(true, m0.x + m0.w * 0.5 + 1.0, None), 1);
    assert_eq!(row.insert_at(true, m1.x + m1.w - 1.0, None), 2);
    assert_eq!(row.insert_at(true, row.inst.unwrap().0 + 100.0, None), 2);
    // Audio effects: over the instrument is before the first.
    assert_eq!(row.insert_at(false, row.inst.unwrap().0 + 10.0, None), 0);
    assert_eq!(row.insert_at(false, a0.x + a0.w * 0.75, None), 1);
    assert_eq!(row.insert_at(false, a1.x + a1.w, None), 2);
    // A moved card isn't counted: Reverb over Delay's left half goes first.
    assert_eq!(row.insert_at(false, a0.x + 1.0, Some(a1.id)), 0);
    // The line sits in the gap: before a card, after the list's last one,
    // after the instrument for a first audio effect.
    assert_eq!(row.gap_x(false, 0, None), a0.x - GAP * 0.5);
    assert_eq!(row.gap_x(false, 2, None), a1.x + a1.w + GAP * 0.5);
    assert_eq!(row.gap_x(true, 2, None), m1.x + m1.w + GAP * 0.5);
    let b = Arrangement::new_project();
    let r = Row::of(&b, AutoOwner::Track(b.lanes[0].id)).unwrap();
    assert_eq!(r.gap_x(false, 0, None), DEVICE_W + GAP * 0.5);
    assert_eq!(r.gap_x(true, 0, None), 1.0);
}

#[test]
fn knobs_round_trip_and_long_ranges_turn_on_a_log_scale() {
    for k in Kind::ALL {
        for p in k.params() {
            for n in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let v = fx::from_norm(p, n);
                assert!(v >= p.min && v <= p.max, "{} {}: {v}", k.name(), p.name);
                assert_eq!(p.clamp(v), v, "{} {}: on a step", k.name(), p.name);
                if p.step == 0.0 {
                    assert!((fx::to_norm(p, v) - n).abs() < 1e-3, "{} {}: {n} → {v} → {}", k.name(), p.name, fx::to_norm(p, v));
                }
            }
            // A step from either end stays inside.
            assert_eq!(fx::nudge(p, p.max, 1), p.max);
            assert_eq!(fx::nudge(p, p.min, -1), p.min);
            if p.max > p.min {
                assert!(fx::nudge(p, p.min, 1) > p.min, "{} {}: one step up moves", k.name(), p.name);
            }
        }
    }
    // Delay's high cut: 20 Hz to 20 kHz, its middle at about 632 Hz (log), not 10 kHz.
    let hc = Kind::Audio(AudioEffect::Delay).params().iter().find(|p| p.key == "high_cut").unwrap();
    let mid = fx::from_norm(hc, 0.5);
    assert!((mid - 632.5).abs() < 1.0, "{mid}");
}

#[test]
fn values_read_in_their_units() {
    let p = |k: Kind, key: &str| *k.params().iter().find(|p| p.key == key).unwrap();
    let comp = Kind::Audio(AudioEffect::Compressor);
    assert_eq!(fx::value_text(&p(comp, "threshold"), -20.0), "\u{2212}20.0 dB");
    assert_eq!(fx::value_text(&p(comp, "threshold"), -0.01), "0.0 dB");
    assert_eq!(fx::value_text(&p(comp, "ratio"), 4.0), "4.0 : 1");
    assert_eq!(fx::value_text(&p(comp, "attack"), 0.5), "0.5 ms");
    assert_eq!(fx::value_text(&p(comp, "release"), 1500.0), "1.50 s");
    assert_eq!(fx::value_text(&p(comp, "detection"), 0.0), p(comp, "detection").options()[0].name);
    assert_eq!(fx::value_text(&p(comp, "makeup_auto"), 1.0), "On");
    let delay = Kind::Audio(AudioEffect::Delay);
    assert_eq!(fx::value_text(&p(delay, "beats"), 0.25), "¼ beat");
    assert_eq!(fx::value_text(&p(delay, "beats"), 1.0), "1 beat");
    assert_eq!(fx::value_text(&p(delay, "beats"), 1.5), "1 ½ beats");
    assert_eq!(fx::value_text(&p(delay, "high_cut"), 20000.0), "20.0 kHz");
    assert_eq!(fx::value_text(&p(delay, "mix"), 50.0), "50 %");
    let chord = Kind::Midi(MidiKind::Chord);
    assert_eq!(fx::value_text(&p(chord, "shift_1"), 7.0), "+7 st");
    assert_eq!(fx::value_text(&p(chord, "shift_1"), -12.0), "\u{2212}12 st");
    let arp = Kind::Midi(MidiKind::ChipArp);
    assert_eq!(fx::value_text(&p(arp, "rate"), 1.0), "1 frame");
    assert_eq!(fx::value_text(&p(arp, "rate"), 4.0), "4 frames");
    // Every value has words (no unit is shown as a bare index).
    for k in Kind::ALL {
        for q in k.params() {
            let t = fx::value_text(q, q.default);
            assert!(!t.is_empty(), "{} {}", k.name(), q.name);
            if let Unit::Choice(o) = q.unit {
                assert_eq!(t, o[q.default as usize].name);
            }
        }
    }
}

#[test]
fn the_browser_lists_the_effects_in_their_folders() {
    let lib = bank::library();
    let kinds = |f: &bank::Folder| f.items.iter().map(|i| if let Item::Device(i) = i { bank::device_kind(*i).unwrap().name() } else { "?" }).collect::<Vec<_>>();
    assert_eq!(lib.audio_effects.name, "Audio Effects");
    assert_eq!(kinds(&lib.audio_effects), ["Compressor", "Limiter", "Delay", "Reverb"]);
    assert_eq!(lib.midi_effects.name, "MIDI Effects");
    assert_eq!(kinds(&lib.midi_effects), ["Chip Arp", "Chord", "Scale"]);
    for k in Kind::ALL {
        let it = bank::device_item(k);
        assert_eq!(bank::device_kind(match it {
            Item::Device(i) => i,
            _ => unreachable!(),
        }), Some(k));
        // A collection keeps an effect by its file key.
        let key = crate::collections::key(it, &[]).unwrap();
        assert_eq!(key, format!("device:{}", k.key()));
        assert_eq!(crate::collections::item(&key, &[]), Some(it));
    }
}
