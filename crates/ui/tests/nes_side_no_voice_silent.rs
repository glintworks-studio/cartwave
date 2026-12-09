//! SN1's fix (the owner, d-2026-12-08-21; Studio | NES spec §2, §3): on the
//! NES side a part with no voice is silent, as the NES export leaves it out;
//! the Studio side still plays it. The editor's parts follow
//! `side::voiced` (the live engine's track controls); here the same mask
//! drives the engine's own mixdown and the output is measured.

use ui::file::Project;
use ui::notes::Note;
use ui::offline::{self, Mix, Span, Start, Stop};
use ui::parts::Side;
use ui::render::SAMPLE_RATE;
use ui::side;
use ui::state::{Target, PPQ, TICKS_PER_BAR};
use ui::tracks;

/// The legacy NES + extra chip project (every track on its voice) and a
/// ninth part with no voice, playing one held C5 for a bar; nothing else.
fn a_part_with_no_voice() -> (Project, usize) {
    let mut p = Project::new_legacy();
    let a = &mut p.arrangement;
    let lane = a.insert_track(8, chip::voice::VoiceKind::Pulse, ui::theme::tokens::Rgba::hex(0x7F86E0));
    let id = a.add_clip(lane, 0, TICKS_PER_BAR);
    let c = a.clip_mut(id).unwrap();
    c.notes = vec![Note { id: 1, start: 0, len: TICKS_PER_BAR, pitch: 72, volume: None, fx: Default::default() }];
    c.next_note_id = 2;
    assert_eq!(p.target, Target::FamicomVrc6);
    assert!(p.arrangement.console(&p.arrangement.lanes[lane], p.target).is_none(), "the part has no voice");
    (p, lane)
}

/// Half a second from the start of `p` heard on `side`, the parts heard as
/// `heard` gives them (the engine's mixdown, as the editor builds it).
fn render(p: &Project, side: Side, heard: &dyn Fn(&Project) -> Vec<bool>) -> Vec<f32> {
    let q = side::project_on(p, side);
    let h = heard(&q);
    let (mut m, snap) = offline::mixdown(&q, SAMPLE_RATE, &h, false);
    Start { loop_end: Some(q.loop_end_ticks as f64), ..Default::default() }.play(&mut m.player);
    let frames = (SAMPLE_RATE / 2) as usize;
    offline::console_engine(&q, &mut m, &snap, frames, None);
    offline::render(&mut Mix(&mut m, &snap), Span { frames, block: 512, channels: 1, stop: Stop::Never })
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

/// The editor's mask: mute and solo, then no voice → silent on the NES side.
fn editor(q: &Project) -> Vec<bool> {
    side::voiced(&q.arrangement, q.target, &tracks::audible(&q.arrangement, &q.mute, &q.solo))
}

#[test]
fn a_part_with_no_voice_is_silent_on_the_nes_side_only() {
    let (p, lane) = a_part_with_no_voice();
    let all = vec![true; p.arrangement.lanes.len()];
    let nes = side::voiced(&p.arrangement, side::heard(p.target, Side::Nes), &all);
    assert!(!nes[lane] && nes[..lane].iter().all(|&h| h), "NES: only the part with no voice is out: {nes:?}");
    let studio = side::voiced(&p.arrangement, side::heard(p.target, Side::Studio), &all);
    assert!(studio.iter().all(|&h| h), "Studio: every part plays");
    let just_music = side::voiced(&p.arrangement, Target::None, &all);
    assert!(just_music.iter().all(|&h| h), "no console: every part plays");
    // Mute still wins on either side.
    let mut muted = all.clone();
    muted[0] = false;
    assert!(!side::voiced(&p.arrangement, Target::None, &muted)[0]);

    // Measured through the engine: the NES side is silent (nothing else in
    // the song), the Studio side plays the note; without the mask (the
    // editor before this fix) the NES side played it too.
    let n = peak(&render(&p, Side::Nes, &editor));
    let s = peak(&render(&p, Side::Studio, &editor));
    let before = peak(&render(&p, Side::Nes, &|q| tracks::audible(&q.arrangement, &q.mute, &q.solo)));
    eprintln!("peak: NES {n:.6}, Studio {s:.4}, NES before the fix {before:.4} (beat {PPQ} ticks)");
    assert!(n < 1e-4, "NES side: silent, peak {n}");
    assert!(s > 0.01, "Studio side: the part plays, peak {s}");
    assert!(before > 0.01, "the mask is what silences it: {before}");
}
