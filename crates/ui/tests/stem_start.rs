//! T49b part 3: a stem of a console project plays the mix's console with the
//! other channels at gain 0, so the stems sum to the mix. The start must not
//! click: the triangle rests on step 0 (DAC level 15) from power-up, a level
//! the mix treats as always there; a stem that silences the triangle by its
//! gain must start from its own share of that level, not step away from it.

use ui::game_export::{heard_for_mask, render_heard, Range};
use ui::state::TICKS_PER_BAR;

const RATE: u32 = 48_000;

/// A console project with one pulse note from bar 2: nothing sounds before.
fn late_note() -> ui::file::Project {
    use ui::notes::Note;
    let mut p = ui::file::Project::new_legacy();
    p.loop_end_ticks = 4 * TICKS_PER_BAR;
    p.arrangement.instruments = ui::instruments::InstrumentTable::from_lanes(vec![ui::instruments::LaneInstrument::plain(); 8]);
    let n = Note::new(1, TICKS_PER_BAR, TICKS_PER_BAR, 69);
    p.arrangement.clips.push(std::sync::Arc::new(ui::state::Clip::new(1, 0, 0, 4 * TICKS_PER_BAR, "a".into(), vec![n])));
    p
}

fn peak(x: &[f32]) -> f64 {
    x.iter().fold(0f64, |m, &v| m.max((v as f64).abs()))
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-12).log10()
}

/// Every per-track stem is silent while nothing plays (the first bar), and
/// the stems sum to the mix from the first sample.
#[test]
fn console_stems_start_silent_and_sum_to_the_mix_from_the_first_sample() {
    let p = late_note();
    let range = Range::Selection { start: 0, end: 2 * TICKS_PER_BAR };
    let n = p.arrangement.lanes.len();
    let (mix, layout) = render_heard(&p, RATE, &heard_for_mask(&p, 0), range, 1, None).unwrap();
    assert!(layout.engine.is_some(), "the console plays through the engine");
    let quiet = (60.0 / p.bpm as f64 * 4.0 * RATE as f64) as usize * layout.channels as usize;
    assert!(db(peak(&mix[..quiet])) < -100.0, "mix, first bar: {:.1} dBFS", db(peak(&mix[..quiet])));
    let mut sum = vec![0f64; mix.len()];
    for i in 0..n {
        let heard: Vec<bool> = (0..n).map(|j| j == i).collect();
        let (s, _) = render_heard(&p, RATE, &heard, range, 1, None).unwrap();
        let first = db(peak(&s[..quiet]));
        assert!(first < -100.0, "stem {i} ({}), first bar: {first:.1} dBFS", p.arrangement.lanes[i].name);
        for (a, &b) in sum.iter_mut().zip(&s) {
            *a += b as f64;
        }
    }
    let residual = sum.iter().zip(&mix).fold(0f64, |m, (&s, &x)| m.max((s - x as f64).abs()));
    assert!(db(residual) < -100.0, "stems - mix: peak {:.1} dBFS", db(residual));
}
