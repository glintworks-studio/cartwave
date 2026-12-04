//! Where a track plays when the target lacks its channel (phase A spec §2,
//! rule C-01; the owner's decision of 2026-12-04): it is heard as a studio
//! track, exactly as the same track with no channel, and the checker marks
//! it. It is neither silent nor dimmed (VISION.md: nothing is dimmed for
//! being "not hardware").

use ui::file::{self, Project};
use ui::state::Target;
use ui::{export, render};

fn v9() -> Project {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs/v12");
    let mut p = file::load(&root.join("v9_vrc6_presets.cartwave")).unwrap();
    p.loop_end_ticks = p.loop_end_ticks.min(4 * ui::state::TICKS_PER_BAR);
    p
}

/// The VRC6 tracks (on channels the NES target doesn't have).
fn vrc6_tracks(p: &Project) -> Vec<usize> {
    p.arrangement.lanes.iter().enumerate().filter(|(_, l)| l.channel.is_some_and(|c| c >= engine::chip::driver::LANE_V1)).map(|(i, _)| i).collect()
}

/// C-01 under NES: the VRC6 tracks keep their channels and play through the
/// studio path, bit for bit as the same tracks made studio tracks, and they
/// are heard (muting them changes the render).
#[test]
fn a_track_on_a_channel_the_target_lacks_plays_as_a_studio_track() {
    let mut p = v9();
    let vrc6 = vrc6_tracks(&p);
    assert_eq!(vrc6.len(), 3, "the scenario: VRC6 Pulse 1, Pulse 2 and Saw");
    assert!(vrc6.iter().all(|&i| p.arrangement.clips.iter().any(|c| c.lane == i)), "the scenario: each has clips");
    p.target = Target::Nes2A03;
    let mut studio = p.clone();
    for &i in &vrc6 {
        studio.arrangement.lanes[i].channel = None;
    }
    let mut muted = p.clone();
    for &i in &vrc6 {
        muted.mute.set(muted.arrangement.lanes[i].id, true);
    }
    let secs = p.loop_end_ticks as f64 / ui::state::PPQ as f64 * 60.0 / p.bpm as f64;
    let (r, s, m) = (render::render(&p, secs), render::render(&studio, secs), render::render(&muted, secs));
    assert_eq!(render::hash(&r), render::hash(&s), "heard as studio tracks");
    assert_ne!(render::hash(&r), render::hash(&m), "heard at all (not silent)");
    assert_eq!(render::hash(&export::render(&p)), render::hash(&export::render(&studio)), "the WAV export too");
    // They keep their channels (a VRC6 target puts them back on the console).
    assert!(vrc6.iter().all(|&i| p.arrangement.lanes[i].channel.is_some()));
    // The checker marks each one (C-01).
    let c = ui::checker::adapter::check_project(&p.arrangement, p.target, p.master_db, p.filter != engine::FilterMode::Off);
    for &i in &vrc6 {
        assert!(c.track_marks(i).any(|f| f.rule == ui::checker::Rule::C01), "track {i} is marked C-01");
    }
}

/// The same tracks under the VRC6 target play on the console again: the
/// routing follows the target, not a stored copy of it.
#[test]
fn the_vrc6_target_puts_them_back_on_the_console() {
    let p = v9();
    let mut nes = p.clone();
    nes.target = Target::Nes2A03;
    let mut back = nes.clone();
    back.target = Target::FamicomVrc6;
    let secs = 2.0;
    assert_eq!(render::hash(&render::render(&back, secs)), render::hash(&render::render(&p, secs)));
    assert_ne!(render::hash(&render::render(&nes, secs)), render::hash(&render::render(&p, secs)));
}
