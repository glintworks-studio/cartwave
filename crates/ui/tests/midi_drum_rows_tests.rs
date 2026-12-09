//! IN1 (d-2026-12-09b-6): a MIDI file's drums (GM channel 10) land on all 16
//! noise rows (they used 7), low to high as the kit's rows are named: kick,
//! then snare (and toms), hat, open hat, crash at the top (the Standard
//! Kit's zones, which name the rows). The export reads them back.

use ui::midi::drum_pitch;
use ui::midi_export::drum_key;
use ui::notes::RowKind;

const NOISE: RowKind = RowKind::Noise;

fn row(key: u8) -> u32 {
    NOISE.row_of(drum_pitch(key))
}

/// The Standard Kit's drum for a noise pitch (its zones by top pitch).
fn kit_drum(pitch: u8) -> &'static str {
    let kit = chip::presets::find("Standard Kit").expect("the Standard Kit");
    kit.zones.iter().find(|z| pitch <= z.top).expect("a zone").preset
}

#[test]
fn gm_drums_use_all_16_rows() {
    let mut used: Vec<u32> = (0..=127).map(row).collect();
    used.sort_unstable();
    used.dedup();
    assert_eq!(used, (0..16).collect::<Vec<_>>());
}

#[test]
fn every_key_lands_exactly_on_a_row() {
    for k in 0..=127u8 {
        let p = drum_pitch(k);
        assert_eq!(NOISE.pitch_of(NOISE.row_of(p)), p, "key {k} -> pitch {p} is a row's pitch");
    }
}

#[test]
fn kick_lowest_then_snare_hat_open_hat_crash() {
    // GM: 35/36 kicks, 38 snare, 42 closed hat, 46 open hat, 49 crash.
    let order = [row(36), row(38), row(42), row(46), row(49)];
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{order:?}");
    assert_eq!(row(35), 0, "the acoustic bass drum is the lowest row");
    assert_eq!(row(52), 15, "the china cymbal is the top row");
    assert!(row(35) < row(36));
    // Toms sit between the kick and the snare, low to high.
    assert!(row(36) < row(41) && row(41) < row(45) && row(45) < row(48) && row(48) <= row(38));
}

#[test]
fn each_drum_lands_in_its_kit_zone() {
    for (keys, drum) in [
        (&[35u8, 36][..], "Kick"),
        (&[37, 38, 39, 40, 45, 47, 48, 50][..], "Snare"),
        (&[42, 44, 54, 69, 70][..], "Closed Hat"),
        (&[46][..], "Open Hat"),
        (&[49, 51, 52, 53, 55, 57, 59][..], "Crash"),
    ] {
        for &k in keys {
            assert_eq!(kit_drum(drum_pitch(k)), drum, "GM key {k}");
        }
    }
}

#[test]
fn the_export_writes_a_key_that_reads_back_to_each_row() {
    for r in 0..16 {
        let p = NOISE.pitch_of(r);
        assert_eq!(drum_pitch(drum_key(p)), p, "row {r}");
    }
    // As before: the kick, snare, hats and crash keep their GM keys.
    assert_eq!([40, 56, 72, 84, 92].map(drum_key), [36, 38, 42, 46, 49]);
}
