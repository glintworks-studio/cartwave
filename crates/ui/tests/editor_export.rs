//! "Editor = export" (T49, phase A spec §4, §6): a project with a hardware
//! target plays its console through our 6502 engine, in the golden render
//! and in the WAV export; studio-only projects are unchanged.

use std::path::Path;
use ui::offline::{self, Mix, Span, Start, Stop};

fn load(rel: &str) -> ui::file::Project {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    ui::file::load(&root.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// The golden render's setup (`render::render`), with or without the engine;
/// the samples and what the engine did.
fn render(p: &ui::file::Project, secs: f64, engine: bool) -> (Vec<f32>, Option<chip::engine6502::console::ConsoleStats>) {
    let heard = ui::tracks::audible(&p.arrangement, &p.mute, &p.solo);
    let (mut m, snap) = offline::mixdown(p, 48_000, &heard, false);
    Start { loop_end: Some(p.loop_end_ticks as f64), ..Default::default() }.play(&mut m.player);
    let frames = (secs * 48_000.0) as usize;
    if engine {
        assert!(offline::console_engine(p, &mut m, &snap, frames, None), "the song compiles");
    }
    let out = offline::render(&mut Mix(&mut m, &snap), Span { frames, block: 512, channels: 1, stop: Stop::Never });
    (out, m.player.console.as_ref().map(|c| c.stats))
}

/// 2A03 and VRC6 songs: every frame tick of the render is the engine's, its
/// writes land after the tick (not all at it), and the render is the golden
/// render's (`render::render` goes through the engine).
#[test]
fn console_songs_play_through_the_engine_every_frame() {
    for rel in ["docs/songs/v6/layout_0.chipdaw", "docs/songs/v6/layout_3.chipdaw", "docs/songs/v9/demo_band.chipdaw"] {
        let p = load(rel);
        let (out, stats) = render(&p, 8.0, true);
        let s = stats.expect("installed");
        assert_eq!(s.driver_frames, 0, "{rel}: {s:?}");
        assert!(s.engine_frames >= 480, "{rel}: {s:?}");
        assert!(s.max_offset > 100, "{rel}: writes land in the frame, after the tick: {s:?}");
        assert_eq!(out, ui::render::render(&p, 8.0), "{rel}: the golden render is the engine's");
        let (old, _) = render(&p, 8.0, false);
        assert_ne!(out, old, "{rel}: the write times moved");
    }
}

/// The WAV export stops the transport at the song's end: the release tails
/// after it are the engine's too.
#[test]
fn the_export_plays_through_the_engine_to_the_end_of_its_tail() {
    let p = load("docs/songs/v6/layout_0.chipdaw");
    let seconds = ui::tempo::seconds(&p, p.loop_end_ticks as f64);
    let heard = ui::tracks::audible(&p.arrangement, &p.mute, &p.solo);
    let (mut m, snap) = offline::mixdown(&p, 48_000, &heard, true);
    Start { loop_end: Some(ui::NO_LOOP_TICKS), ..Default::default() }.play(&mut m.player);
    let frames = ((seconds + 2.0) * 48_000.0) as usize;
    let stop_at = (seconds * 48_000.0) as usize;
    assert!(offline::console_engine(&p, &mut m, &snap, frames, Some(stop_at.div_ceil(4096) * 4096)));
    let out = offline::render(&mut Mix(&mut m, &snap), Span { frames, block: 4096, channels: 1, stop: Stop::BlockFrom(stop_at) });
    let s = m.player.console.as_ref().unwrap().stats;
    assert_eq!(s.driver_frames, 0, "{s:?}");
    assert_eq!(out, ui::export::render(&p), "the export is the engine's");
}

/// A studio-only project has no console to play: no engine, the same samples.
#[test]
fn studio_only_projects_are_unchanged() {
    let mut p = load("docs/songs/v6/layout_0.chipdaw");
    p.target = ui::target::Target::None;
    let heard = ui::tracks::audible(&p.arrangement, &p.mute, &p.solo);
    let (mut m, snap) = offline::mixdown(&p, 48_000, &heard, false);
    assert!(!offline::console_engine(&p, &mut m, &snap, 48_000, None));
    assert!(m.player.console.is_none());
}
