//! Tempo automation at the project level (docs/tempo/SPEC.md): the song's
//! timing follows the envelope on Main, in renders and in both exports.

use ui::automation::{AutoOwner, Envelope, Pt};
use ui::game_export::{self as gx, Range};
use ui::notes::{Note, NoteFx};
use ui::state::{Clip, PPQ, TICKS_PER_BAR};
use ui::{export, file, render};

const RATE: f64 = 48_000.0;
const FRAME: f64 = 1.0 / 60.0988;

fn tempo_key() -> (AutoOwner, String) {
    (AutoOwner::Main, "song.tempo".to_string())
}

/// A short note on every beat of `bars` bars, on a studio Pulse track.
fn beats(bars: u32, tempo: &[Pt]) -> file::Project {
    let mut p = file::Project::new_empty();
    p.bpm = 120.0;
    p.loop_start_ticks = 0;
    p.loop_end_ticks = bars * TICKS_PER_BAR;
    let n = p.arrangement.lanes.len();
    let lane = p.arrangement.insert_track(n, chip::voice::VoiceKind::Pulse, ui::theme::tokens::Rgba::hex(0x4FA8E0));
    let notes = (0..bars * 4).map(|b| Note { id: b + 1, start: b * PPQ, len: PPQ / 4, pitch: 69, volume: None, fx: NoteFx::default() }).collect();
    p.arrangement.clips.push(std::sync::Arc::new(Clip::new(1, lane, 0, bars * TICKS_PER_BAR, "s".into(), notes)));
    if !tempo.is_empty() {
        *p.arrangement.automation.edit(&tempo_key()) = Envelope::new(tempo.to_vec());
    }
    p
}

/// The times (s) the sound starts again after at least 30 ms of near silence.
fn onsets(x: &[f32]) -> Vec<f64> {
    let (mut out, mut quiet) = (Vec::new(), usize::MAX / 2);
    for (i, v) in x.iter().enumerate() {
        if v.abs() > 0.02 {
            if quiet > (0.03 * RATE) as usize {
                out.push(i as f64 / RATE);
            }
            quiet = 0;
        } else {
            quiet += 1;
        }
    }
    out
}

/// Every beat sounds at `time(beat)`, at most one frame tick late (plus 3 ms
/// for the band-limiting delay and the attack's rise).
fn assert_beats(x: &[f32], n: u32, time: impl Fn(f64) -> f64) {
    let got = onsets(x);
    assert_eq!(got.len(), n as usize, "{got:?}");
    for (b, t) in got.iter().enumerate() {
        let late = t - time(b as f64);
        assert!((-0.001..FRAME + 0.003).contains(&late), "beat {b}: {t} s, {:.2} ms after its time", late * 1e3);
    }
}

/// A jump: 120 BPM for one bar, then 60.
#[test]
fn a_tempo_jump_moves_the_notes_after_it() {
    let p = beats(2, &[Pt::new(0, 120.0), Pt::new(TICKS_PER_BAR, 120.0), Pt::new(TICKS_PER_BAR, 60.0)]);
    let x = export::render(&p);
    assert_eq!(x.len(), ((2.0 + 4.0 + 2.0) * RATE) as usize, "the length follows the envelope");
    assert_beats(&x, 8, |b| if b <= 4.0 { b * 0.5 } else { 2.0 + (b - 4.0) });
}

/// A straight ramp 60 -> 180 BPM: the time of beat b is 60/s ln((60 + s b)/60),
/// s the slope in BPM per beat.
fn ramp_time(b: f64, beats: f64) -> f64 {
    let s = 120.0 / beats;
    60.0 / s * ((60.0 + s * b) / 60.0).ln()
}

#[test]
fn a_tempo_ramp_follows_its_integral() {
    let p = beats(4, &[Pt::new(0, 60.0), Pt::new(4 * TICKS_PER_BAR, 180.0)]);
    let x = export::render(&p);
    let want = (ramp_time(16.0, 16.0) + 2.0) * RATE;
    assert!((x.len() as f64 - want).abs() <= 2.0, "{} samples, {want:.1} expected", x.len());
    assert_beats(&x, 16, |b| ramp_time(b, 16.0));
}

/// A selection that starts mid-ramp has the same timing from its start.
#[test]
fn a_selection_inside_a_ramp_lasts_its_own_integral() {
    let p = beats(4, &[Pt::new(0, 60.0), Pt::new(4 * TICKS_PER_BAR, 180.0)]);
    let (x, l) = gx::render(&p, 48_000, 0, Range::Selection { start: TICKS_PER_BAR, end: 3 * TICKS_PER_BAR }, 2, None).unwrap();
    let t = |b: f64| ramp_time(b, 16.0) - ramp_time(4.0, 16.0);
    let want = (t(12.0) + gx::TAIL_SECONDS) * RATE;
    assert!((l.total as f64 - want).abs() <= 2.0, "{} samples, {want:.1} expected", l.total);
    let heard: Vec<f64> = onsets(&x).into_iter().take(8).collect();
    for (k, at) in heard.iter().enumerate() {
        let late = at - t(4.0 + k as f64);
        assert!((-0.001..FRAME + 0.003).contains(&late), "beat {k}: {:.2} ms", late * 1e3);
    }
    assert_eq!(heard.len(), 8);
}

/// The seamless loop: intro + loop x 3 is a continuous render, with a curve
/// and a jump inside the loop; the pass lasts the envelope's time.
#[test]
fn the_loop_export_stays_seamless() {
    let mut p = beats(4, &[Pt::new(0, 90.0), Pt { t: 2 * TICKS_PER_BAR, v: 200.0, c: 0.6 }, Pt::new(3 * TICKS_PER_BAR, 70.0), Pt::new(3 * TICKS_PER_BAR, 140.0)]);
    p.loop_start_ticks = TICKS_PER_BAR;
    let (four, l) = gx::render(&p, 48_000, 0, Range::Loop, 4, None).unwrap();
    let (a, b) = l.loop_.unwrap();
    let mut joined = four[..b].to_vec();
    for _ in 0..2 {
        joined.extend_from_slice(&four[a..b]);
    }
    assert_eq!(joined.len(), four.len());
    assert_eq!(joined.iter().zip(&four).position(|(x, y)| x.to_bits() != y.to_bits()), None);
    let mut q = beats(4, &[]);
    q.loop_start_ticks = TICKS_PER_BAR;
    let plain = gx::render(&q, 48_000, 0, Range::Loop, 4, None).unwrap().1.loop_.unwrap();
    assert_ne!(b - a, plain.1 - plain.0, "the pass follows the envelope");
}

/// The same samples whatever the block size (offline = any audio device).
#[test]
fn the_render_does_not_depend_on_the_block_size() {
    let p = beats(2, &[Pt::new(0, 70.0), Pt { t: TICKS_PER_BAR, v: 280.0, c: -0.7 }, Pt::new(2 * TICKS_PER_BAR, 45.0)]);
    let run = |p: &file::Project, block: usize| {
        let heard = vec![true; p.arrangement.lanes.len()];
        let (mut m, snap) = ui::tracks::offline_mixdown(p, 48_000, &heard, true);
        m.player.set_loop_end(p.loop_end_ticks as f64);
        m.player.play();
        let mut out = vec![0f32; 48_000 * 20];
        for c in out.chunks_mut(block) {
            m.render(&snap, c);
        }
        render::hash(&out)
    };
    let want = run(&p, 4096);
    for block in [64, 333, 480, 1000] {
        assert_eq!(run(&p, block), want, "block {block}");
    }
    assert_ne!(want, run(&beats(2, &[]), 4096), "the envelope is heard");
}

/// No envelope, an overridden one, and a flat one at the project's tempo all
/// render exactly as the project did before.
#[test]
fn without_a_playing_envelope_the_render_is_the_plain_one() {
    let plain = render::hash(&export::render(&beats(2, &[])));
    let flat = beats(2, &[Pt::new(0, 120.0)]);
    assert_eq!(render::hash(&export::render(&flat)), plain, "flat at the project's tempo");
    let mut over = beats(2, &[Pt::new(0, 60.0)]);
    assert_ne!(render::hash(&export::render(&over)), plain);
    assert!(over.arrangement.automation.override_key(&tempo_key()));
    assert_eq!(render::hash(&export::render(&over)), plain, "overridden: the project's tempo");
}

/// Saved and reloaded, every point, value and curve, and the same sound:
/// format 11 brought it (a build from before it refuses it as a newer
/// file); saved as format 12 now.
#[test]
fn tempo_automation_round_trips_in_format_11() {
    let p = beats(2, &[Pt::new(0, 70.5), Pt { t: TICKS_PER_BAR, v: 200.25, c: 0.3 }, Pt::new(2 * TICKS_PER_BAR, 90.0)]);
    let text = file::to_string(&p);
    assert!(text.contains(&format!("\"version\": {}", file::VERSION)) && text.contains("\"song.tempo\""));
    let q = file::from_str(&text).unwrap();
    assert_eq!(q.arrangement.automation.envs, p.arrangement.automation.envs);
    assert_eq!(render::hash(&export::render(&q)), render::hash(&export::render(&p)));
    // A value out of range plays at the nearest tempo there is.
    for (bad, limit) in [(-70.0, 40.0), (9000.0, 300.0)] {
        assert_eq!(render::hash(&export::render(&beats(1, &[Pt::new(0, bad)]))), render::hash(&export::render(&beats(1, &[Pt::new(0, limit)]))));
    }
}
