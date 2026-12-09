//! NW3 (the owner, d-2026-12-08-23): the NES-side WAV's channel count never
//! depends on silent parts (the NES side is mono), and a part with no voice
//! gets no stem file there; the export summary names it. The Studio side is
//! unchanged. Exported the way the dialog's Export… does:
//! `side::audio_export`, then `game_export::export`.

use ui::file::Project;
use ui::game_export::{self, Control, Options, Range, Report, Stems};
use ui::notes::Note;
use ui::offline::{self, Mix, Span, Start, Stop};
use ui::parts::Side;
use ui::side;
use ui::state::{Target, TICKS_PER_BAR};
use ui::views::export_dialog::{ExportDialog, Sound};

fn note(pitch: u8) -> Note {
    Note { id: 1, start: 0, len: TICKS_PER_BAR / 2, pitch, volume: None, fx: Default::default() }
}

/// The legacy NES + extra chip project with a G4 on Pulse 1 and a ninth part
/// with no voice ("Extra part", a C5), panned `pan`, both in bar 1.
fn song(pan: i8) -> (Project, usize) {
    let mut p = Project::new_legacy();
    let a = &mut p.arrangement;
    let id = a.add_clip(0, 0, TICKS_PER_BAR);
    let c = a.clip_mut(id).unwrap();
    c.notes = vec![note(67)];
    c.next_note_id = 2;
    let lane = a.insert_track(8, chip::voice::VoiceKind::Pulse, ui::theme::tokens::Rgba::hex(0x7F86E0));
    a.lanes[lane].name = "Extra part".into();
    a.lanes[lane].pan = pan;
    let id = a.add_clip(lane, 0, TICKS_PER_BAR);
    let c = a.clip_mut(id).unwrap();
    c.notes = vec![note(72)];
    c.next_note_id = 2;
    assert_eq!(p.target, Target::FamicomVrc6);
    assert!(p.arrangement.console(&p.arrangement.lanes[lane], p.target).is_none(), "the part has no voice");
    (p, lane)
}

/// Exports bar 1 of `p` on `side` with `stems`: the report and every file as
/// (name, channels, 16-bit samples).
fn export(p: &Project, side: Side, stems: Stems, tag: &str) -> (Report, Vec<(String, u16, Vec<i16>)>) {
    let dir = std::env::temp_dir().join(format!("cartwave-nw3-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let o = Options { range: Range::Selection { start: 0, end: TICKS_PER_BAR }, split: false, json: false, stems, ..Options::default() };
    let mut d = ExportDialog::new(false);
    d.nes_project = true;
    d.now = side;
    d.sound = Sound::Now;
    let r = game_export::export(&side::audio_export(p, &d), &o, &dir, "song", &Control::default()).unwrap();
    let files = r
        .files
        .iter()
        .map(|f| {
            let b = std::fs::read(f).unwrap();
            let ch = u16::from_le_bytes([b[22], b[23]]);
            let data = b.windows(4).position(|w| w == b"data").expect("a data chunk") + 8;
            let s = b[data..].as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c)).collect();
            (f.file_name().unwrap().to_string_lossy().into_owned(), ch, s)
        })
        .collect();
    let _ = std::fs::remove_dir_all(&dir);
    (r, files)
}

#[test]
fn the_nes_side_wav_is_mono_even_with_a_panned_part_with_no_voice() {
    let (p, _) = song(engine::studio::PAN_MAX);
    let (r, nes) = export(&p, Side::Nes, Stems::None, "nes");
    assert_eq!(r.layout.unwrap().channels, 1);
    assert_eq!(nes[0].1, 1, "NES side: a mono file");
    // The same song with the part centred (mono before this too): the same bytes.
    let (_, centred) = export(&song(0).0, Side::Nes, Stems::None, "nes-centred");
    assert!(nes[0].2 == centred[0].2, "the panned silent part changes nothing");
    let (_, studio) = export(&p, Side::Studio, Stems::None, "studio");
    assert_eq!(studio[0].1, 2, "Studio side: the panned part makes it stereo, as before");
}

/// NES-side playback with a panned part with no voice: the engine's own
/// mixdown with the editor's mask (`side::voiced`), rendered in stereo, has
/// left = right: nothing is panned on the NES side, so its mono file loses
/// nothing.
#[test]
fn nes_side_playback_is_not_panned() {
    let (p, _) = song(engine::studio::PAN_MAX);
    let q = side::project_on(&p, Side::Nes);
    let h = side::voiced(&q.arrangement, q.target, &ui::tracks::audible(&q.arrangement, &q.mute, &q.solo));
    let rate = ui::render::SAMPLE_RATE;
    let (mut m, snap) = offline::mixdown(&q, rate, &h, false);
    Start { loop_end: Some(q.loop_end_ticks as f64), ..Default::default() }.play(&mut m.player);
    let frames = (rate / 2) as usize;
    offline::console_engine(&q, &mut m, &snap, frames, None);
    let x = offline::render(&mut Mix(&mut m, &snap), Span { frames, block: 512, channels: 2, stop: Stop::Never });
    let peak = x.iter().fold(0f32, |a, v| a.max(v.abs()));
    assert!(peak > 0.01, "Pulse 1 plays: peak {peak}");
    let worst = x.as_chunks::<2>().0.iter().map(|f| (f[0] - f[1]).abs()).fold(0f32, f32::max);
    assert_eq!(worst, 0.0, "left = right on the NES side");
}

#[test]
fn a_part_with_no_voice_gets_no_stem_on_the_nes_side_and_the_summary_says_so() {
    let (p, _) = song(0);
    let (r, nes) = export(&p, Side::Nes, Stems::Channels, "stems-nes");
    let names: Vec<&str> = nes.iter().map(|f| f.0.as_str()).collect();
    assert!(!names.iter().any(|n| n.contains("extra_part")), "no stem for the part: {names:?}");
    assert!(names.iter().any(|n| n.contains("_stem_")), "the other parts still get stems: {names:?}");
    assert!(r.notes.iter().any(|n| n == "Extra part: no voice on the NES, no stem written."), "{:?}", r.notes);

    let (r, studio) = export(&p, Side::Studio, Stems::Channels, "stems-studio");
    assert!(studio.iter().any(|f| f.0.contains("extra_part")), "Studio side: the part's stem is written");
    assert!(!r.notes.iter().any(|n| n.contains("no stem written")), "{:?}", r.notes);
}
