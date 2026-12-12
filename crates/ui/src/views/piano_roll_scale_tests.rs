//! MT9 (batch 5 spec §3.2, §3.6): the piano roll draws the scale. Rows in the
//! scale lighter, the root's warm, outside dimmed; keys outside the scale at
//! 30 %; the root's keys named; a note outside the scale outlined with a
//! dashed white line and never moved; drum and sample rows untouched. With
//! no scale the roll is drawn exactly as before.

use super::*;
use crate::scales::{Key, ALL, MAJOR, MINOR};

const W: i32 = 800;
const H: i32 = 480;

/// A minor (root 9).
fn a_minor() -> Key {
    Key::new(9, &ALL[MINOR])
}

/// A clip on `lane` with notes at the given pitches, one beat apart.
fn clip_with(lane: usize, pitches: &[u8]) -> (crate::state::Arrangement, u32) {
    let mut a = crate::state::Arrangement::empty();
    let id = a.add_clip(lane, 0, TICKS_PER_BAR * 2);
    let c = a.clip_mut(id).unwrap();
    c.notes = pitches.iter().enumerate().map(|(i, &p)| Note { id: i as u32 + 1, start: i as u32 * PPQ, len: PPQ / 2, pitch: p, volume: None, fx: Default::default() }).collect();
    c.next_note_id = pitches.len() as u32 + 1;
    (a, id)
}

/// The roll's static layer for clip `id`, drawn in `key`, and its map.
fn paint(a: &crate::state::Arrangement, id: u32, key: Option<Key>, centre: u8) -> (Vec<u8>, Map) {
    paint_sel(a, id, key, centre, &[])
}

/// As [`paint`], with the notes `sel` selected.
fn paint_sel(a: &crate::state::Arrangement, id: u32, key: Option<Key>, centre: u8, sel: &[u32]) -> (Vec<u8>, Map) {
    let c = a.clip(id).unwrap();
    let chan = a.lanes[c.lane].layout_chan();
    let kind = RowKind::for_lane(chan.0);
    let p = PianoState { centre_row: Some(kind.row_of(centre)), row_h: 12.0, sel: sel.to_vec(), ..Default::default() };
    let m = Map::new(&p, Geo::new(W as f32, H as f32, chan), kind, note_rows(c, kind), c.len_ticks);
    let mut surface = vg::surfaces::raster_n32_premul((W, H)).unwrap();
    let cv = surface.canvas();
    let names: Vec<String> = match kind {
        RowKind::Noise => notes::noise_row_names(None),
        RowKind::Dpcm => notes::dpcm_row_names(&a.samples).to_vec(),
        RowKind::Piano { .. } => Vec::new(),
    };
    draw_static(cv, 1.0, &m, (c, &a.meter, key), Rgba::hex(0x4FB8C9), &p, &names, &[], &[]);
    let info = vg::ImageInfo::new((W, H), vg::ColorType::RGBA8888, vg::AlphaType::Premul, None);
    let mut px = vec![0u8; (W * H * 4) as usize];
    assert!(cv.read_pixels(&info, &mut px, (W * 4) as usize, (0, 0)));
    (px, m)
}

fn at(px: &[u8], x: f32, y: f32) -> [u8; 3] {
    let i = ((y as i32 * W + x as i32) * 4) as usize;
    [px[i], px[i + 1], px[i + 2]]
}

fn rgb(c: Rgba) -> [u8; 3] {
    [(c.r * 255.0).round() as u8, (c.g * 255.0).round() as u8, (c.b * 255.0).round() as u8]
}

/// The middle of pitch `p`'s row, `x` px into the grid (past any note).
fn row_px(px: &[u8], m: &Map, p: u8, x: f32) -> [u8; 3] {
    let y = m.y_of_row(m.kind.row_of(p)) + m.row_h * 0.5;
    at(px, m.geo.grid_x0 + x, y)
}

/// The key column at pitch `p` (left edge, where white and black keys both are).
fn key_px(px: &[u8], m: &Map, p: u8) -> [u8; 3] {
    let y = m.y_of_row(m.kind.row_of(p)) + m.row_h * 0.5;
    at(px, 4.0, y)
}

#[test]
fn rows_in_a_minor_are_lit_the_root_warm_and_the_rest_dimmed() {
    let (a, id) = clip_with(0, &[]);
    let (px, m) = paint(&a, id, Some(a_minor()), 72);
    // A grid x between the beat lines (a 16th line is 3.5 % white at most):
    // read the row colour where no vertical line is.
    let x = (m.x_of(PPQ as f64 * 0.125) - m.geo.grid_x0).max(2.0);
    for p in 57..=72u8 {
        let want = if p % 12 == 9 {
            ROW_ROOT
        } else if scales::contains(a_minor(), p) {
            ROW_IN_SCALE
        } else {
            ROW_OUT_OF_SCALE
        };
        assert_eq!(row_px(&px, &m, p, x), rgb(want), "pitch {p} ({})", notes::note_name(p));
    }
}

#[test]
fn keys_outside_the_scale_are_dimmed_to_30_percent() {
    let (a, id) = clip_with(0, &[]);
    let (plain, m) = paint(&a, id, None, 72);
    let (lit, _) = paint(&a, id, Some(a_minor()), 72);
    for p in 60..=71u8 {
        let (before, after) = (key_px(&plain, &m, p), key_px(&lit, &m, p));
        if scales::contains(a_minor(), p) {
            assert_eq!(before, after, "{} is in A Minor: its key is unchanged", notes::note_name(p));
        } else {
            let bg = rgb(BG_INSET.lighten(0.02));
            for ch in 0..3 {
                let want = bg[ch] as f32 + (before[ch] as f32 - bg[ch] as f32) * KEY_OUT_OF_SCALE;
                assert!((after[ch] as f32 - want).abs() <= 1.5, "{}: {after:?} is 30 % of {before:?}", notes::note_name(p));
            }
        }
    }
}

#[test]
fn a_note_outside_the_scale_is_outlined_and_the_others_are_not() {
    // A4, G#4 (outside A Minor), C5.
    let (a, id) = clip_with(0, &[69, 68, 72]);
    let (plain, m) = paint(&a, id, None, 76);
    let (lit, _) = paint(&a, id, Some(a_minor()), 76);
    let c = a.clip(id).unwrap();
    // Count the pixels on each note's top edge that the scale brightens.
    let edge = |px: &[u8], n: &Note| {
        let y = (m.y_of_row(m.kind.row_of(n.pitch)) + 1.0).round();
        let (x0, x1) = (m.x_of(n.start as f64).round() as i32, m.x_of(n.end() as f64).round() as i32);
        let sum = |p: [u8; 3]| p.iter().map(|&v| v as i32).sum::<i32>();
        (x0 + 2..x1 - 2).filter(|&x| sum(at(px, x as f32, y)) > sum(at(&plain, x as f32, y)) + 30).count()
    };
    for n in &c.notes {
        let outside = !scales::contains(a_minor(), n.pitch);
        let after = edge(&lit, n);
        if outside {
            assert!(after >= 4, "{} is outlined: {after} white px", notes::note_name(n.pitch));
            let w = (m.x_of(n.end() as f64) - m.x_of(n.start as f64)) as usize;
            assert!(after < w - 2, "dashed, not solid: {after} of {w}");
        } else {
            assert_eq!(after, 0, "{} is in the scale: not outlined", notes::note_name(n.pitch));
        }
    }
    // Never moved: the notes are where they were.
    assert_eq!(c.notes.iter().map(|n| n.pitch).collect::<Vec<_>>(), vec![69, 68, 72]);
}

#[test]
fn the_root_keys_are_named_next_to_the_cs() {
    let (a, id) = clip_with(0, &[]);
    let (plain, m) = paint(&a, id, None, 72);
    let (lit, _) = paint(&a, id, Some(a_minor()), 72);
    // The label sits at gx0 - 30 px on a white key: dark ink there means text.
    let ink = |px: &[u8], p: u8| {
        let y0 = m.y_of_row(m.kind.row_of(p));
        let x0 = m.geo.grid_x0 - 30.0;
        (1..m.row_h as i32 - 1).flat_map(|dy| (0..20).map(move |dx| (dx, dy))).filter(|&(dx, dy)| at(px, x0 + dx as f32, y0 + dy as f32)[0] < 120).count()
    };
    assert!(ink(&plain, 60) > 0 && ink(&plain, 69) == 0, "today: C4 is named, A4 isn't: {} {} rh {} gx0 {}", ink(&plain, 60), ink(&plain, 69), m.row_h, m.geo.grid_x0);
    assert!(ink(&lit, 69) > 0 && ink(&lit, 60) > 0, "in A Minor: A4 is named and C4 still is (d-2026-12-10-58)");
    assert_eq!(ink(&lit, 64), 0, "E4 (in the scale, neither C nor the root) isn't");
}

#[test]
fn no_scale_draws_exactly_as_before_and_a_drum_part_never_shows_one() {
    let (a, id) = clip_with(0, &[69, 68]);
    let (plain, _) = paint(&a, id, None, 76);
    let (minor, _) = paint(&a, id, Some(a_minor()), 76);
    let (major, _) = paint(&a, id, Some(Key::new(0, &ALL[MAJOR])), 76);
    assert_ne!(plain, minor);
    assert_ne!(minor, major, "a different scale lights other rows");
    // The view passes no scale for noise and DPCM rows; and even if one came
    // in, those rows aren't notes, so nothing would change (§3.6).
    for lane in [3usize, 4] {
        let (a, id) = clip_with(lane, &[60, 64]);
        let top = RowKind::for_lane(a.lanes[lane].layout_chan().0).pitch_of(15);
        assert_eq!(paint(&a, id, None, top).0, paint(&a, id, Some(a_minor()), top).0, "lane {lane}");
    }
}

#[test]
fn the_hover_line_names_a_note_outside_the_scale() {
    let (mut a, id) = clip_with(0, &[69, 68]);
    assert_eq!(outside_words(&a, a.clip(id).unwrap(), 2), None, "no scale: nothing to say");
    a.scale = Some(a_minor());
    let c = a.clip(id).unwrap().clone();
    assert_eq!(outside_words(&a, &c, 2).as_deref(), Some("G#4 is outside A Minor."));
    assert_eq!(outside_words(&a, &c, 1), None, "A4 is in it");
    a.clip_mut(id).unwrap().scale = Some(Key::new(8, &ALL[MAJOR]));
    let c = a.clip(id).unwrap().clone();
    assert_eq!(outside_words(&a, &c, 1).as_deref(), Some("A4 is outside G# Major."), "the clip's own scale wins");
    let (mut d, did) = clip_with(3, &[60]);
    d.scale = Some(a_minor());
    let c = d.clip(did).unwrap().clone();
    assert_eq!(outside_words(&d, &c, 1), None, "drums: never");
}

/// d-2026-12-10-58 (3): the dashed outline must not look like a selection.
/// Next to a selected note it is fainter: its outline pixels are dimmer
/// than the selection ring's, and it has no glow around the note.
#[test]
fn the_out_of_scale_outline_is_quieter_than_a_selection() {
    // G#4 (outside A Minor) and A4 selected, side by side.
    let (a, id) = clip_with(0, &[68, 69]);
    let (lit, m) = paint_sel(&a, id, Some(a_minor()), 72, &[2]);
    let c = a.clip(id).unwrap();
    let top = |n: &Note| (m.y_of_row(m.kind.row_of(n.pitch)) + 1.0).round();
    let span = |n: &Note| (m.x_of(n.start as f64).round() as i32 + 3, m.x_of(n.end() as f64).round() as i32 - 3);
    let mean = |n: &Note| {
        let (x0, x1) = span(n);
        let v: Vec<i32> = (x0..x1).map(|x| at(&lit, x as f32, top(n)).iter().map(|&v| v as i32).sum::<i32>()).collect();
        (v.iter().sum::<i32>() as f32 / v.len() as f32, *v.iter().max().unwrap())
    };
    let (out_mean, out_max) = mean(&c.notes[0]);
    let (sel_mean, sel_max) = mean(&c.notes[1]);
    assert!(out_mean + 60.0 < sel_mean, "the dashes are fainter on average: {out_mean} vs the selection's {sel_mean}");
    assert!(out_max < sel_max, "and never as bright: {out_max} vs {sel_max}");
    // No glow: the row just above the out-of-scale note is plain row color.
    let (x0, x1) = span(&c.notes[0]);
    let above = top(&c.notes[0]) - 2.0;
    for x in x0..x1 {
        let p = at(&lit, x as f32, above);
        assert!(p.iter().all(|&v| v < 60), "no glow above the dashed note at x {x}: {p:?}");
    }
}

/// d-2026-12-10-58: Chromatic (every note) draws as no scale.
#[test]
fn chromatic_draws_as_no_scale_in_the_view() {
    let (mut a, id) = clip_with(0, &[68]);
    a.clip_mut(id).unwrap().scale = Some(Key::new(0, &ALL[scales::CHROMATIC]));
    let c = a.clip(id).unwrap().clone();
    assert_eq!(outside_words(&a, &c, 1), None);
    assert!(!super::super::scale_menu::lights(Key::new(0, &ALL[scales::CHROMATIC])));
    assert!(super::super::scale_menu::lights(a_minor()));
}
