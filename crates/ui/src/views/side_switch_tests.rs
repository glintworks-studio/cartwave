//! SN1: the switch's segments (Studio | NES spec §2).

use super::*;

#[test]
fn a_click_finds_its_segment_and_the_inset_is_neither() {
    assert_eq!(SideSwitch::segment_at(2.0), None, "the 4 px inset");
    assert_eq!(SideSwitch::segment_at(4.0), Some(Side::Studio));
    assert_eq!(SideSwitch::segment_at(111.9), Some(Side::Studio));
    assert_eq!(SideSwitch::segment_at(112.0), Some(Side::Nes));
    assert_eq!(SideSwitch::segment_at(219.9), Some(Side::Nes));
    assert_eq!(SideSwitch::segment_at(220.0), None);
}

/// The spec's geometry: two 108 px segments inside a 4 px inset fill the
/// 224 px well exactly; 32 + 2 × 4 = 40; everything on the 4 px grid.
#[test]
fn the_switch_geometry_is_the_specs() {
    assert_eq!(SWITCH_INSET * 2.0 + SWITCH_SEG_W * 2.0, SWITCH_W);
    assert_eq!(SWITCH_INSET * 2.0 + SWITCH_SEG_H, SWITCH_H);
    for v in [SWITCH_W, SWITCH_H, SWITCH_SEG_W, SWITCH_SEG_H, SWITCH_INSET, SWITCH_SEG_RADIUS, TOPBAR_ROW2_H] {
        assert_eq!(v % 4.0, 0.0, "{v} is off the 4 px grid");
    }
}

/// Row 1 keeps CPU / MEMORY while it has room; the spectrum is row 2's, as
/// wide as the row allows beside the switch, with a bar every 8 px.
#[test]
fn the_spectrum_has_row_2_and_cpu_memory_stays_in_row_1() {
    use super::super::barfit;
    assert_eq!(barfit::fit(1280.0, true), barfit::BarFit { spectrum: 1012.0, cpu_mem: false });
    // After the export key (SN7): CPU / MEMORY from 1206 + 52 + 112 px (MT5).
    assert!(barfit::fit(1370.0, true).cpu_mem && !barfit::fit(1369.0, true).cpu_mem);
    assert_eq!(barfit::row2_spectrum(1600.0, true), 1332.0);
    assert_eq!(barfit::row2_spectrum(2560.0, true), 2292.0);
    assert_eq!(barfit::row2_spectrum(1280.0, false), 1248.0, "no switch: the whole row");
    assert_eq!(barfit::bars(1012.0), 124);
    // More bars than bands: the curve through the bands, ends included.
    use super::super::barfit::SPECTRUM_BARS;
    let mut v = [0.0f32; SPECTRUM_BARS];
    v[0] = 1.0;
    v[SPECTRUM_BARS - 1] = 0.5;
    let n = barfit::bars(1012.0);
    assert_eq!(barfit::level(&v, 0, n), 1.0);
    assert_eq!(barfit::level(&v, n - 1, n), 0.5);
    assert!((0..n).all(|k| (0.0..=1.0).contains(&barfit::level(&v, k, n))));
}
