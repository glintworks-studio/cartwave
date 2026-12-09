//! NW1 (the owner, d-2026-12-08-21; Studio | NES spec §2, §3, §6): the WAV
//! sounds like what you hear. On the NES side a part with no voice is silent
//! in the editor (SN4 job 3), so the NES-side WAV export leaves it out too;
//! the Studio-side WAV still plays it. Exported the way the dialog's
//! Export… does: `side::audio_export`, then `game_export::export`.

use ui::file::Project;
use ui::game_export::{self, Control, Options, Range, Stems};
use ui::notes::Note;
use ui::parts::Side;
use ui::side;
use ui::state::{Target, TICKS_PER_BAR};
use ui::tracks::TrackSet;
use ui::views::export_dialog::{ExportDialog, Sound};

fn note(pitch: u8) -> Note {
    Note { id: 1, start: 0, len: TICKS_PER_BAR / 2, pitch, volume: None, fx: Default::default() }
}

/// The legacy NES + extra chip project with a G4 on Pulse 1 (a voiced part)
/// and a ninth part with no voice playing a C5, both in bar 1.
fn song() -> (Project, usize) {
    let mut p = Project::new_legacy();
    let a = &mut p.arrangement;
    let id = a.add_clip(0, 0, TICKS_PER_BAR);
    let c = a.clip_mut(id).unwrap();
    c.notes = vec![note(67)];
    c.next_note_id = 2;
    let lane = a.insert_track(8, chip::voice::VoiceKind::Pulse, ui::theme::tokens::Rgba::hex(0x7F86E0));
    a.lanes[lane].name = "Extra part".into();
    let id = a.add_clip(lane, 0, TICKS_PER_BAR);
    let c = a.clip_mut(id).unwrap();
    c.notes = vec![note(72)];
    c.next_note_id = 2;
    assert_eq!(p.target, Target::FamicomVrc6);
    assert!(p.arrangement.console(&p.arrangement.lanes[lane], p.target).is_none(), "the part has no voice");
    assert!(p.arrangement.console(&p.arrangement.lanes[0], p.target).is_some(), "Pulse 1 has its voice");
    (p, lane)
}

/// `p` with `lane` muted.
fn muted(p: &Project, lane: usize) -> Project {
    let mut q = p.clone();
    q.mute = TrackSet(vec![q.arrangement.lanes[lane].id]);
    q
}

fn dialog(side: Side) -> ExportDialog {
    let mut d = ExportDialog::new(false);
    d.nes_project = true;
    d.now = side;
    d.sound = Sound::Now;
    d
}

/// Every file the dialog's Export… writes for bar 1 of `p` on `side` with
/// `stems`: (file name, 16-bit samples).
fn export(p: &Project, side: Side, stems: Stems, tag: &str) -> Vec<(String, Vec<i16>)> {
    let dir = std::env::temp_dir().join(format!("cartwave-nw1-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let o = Options { range: Range::Selection { start: 0, end: TICKS_PER_BAR }, split: false, json: false, stems, ..Options::default() };
    let d = dialog(side);
    assert_eq!(d.sound_side(), side);
    let r = game_export::export(&side::audio_export(p, &d), &o, &dir, "song", &Control::default()).unwrap();
    let out = r
        .files
        .iter()
        .map(|f| {
            let b = std::fs::read(f).unwrap();
            let data = b.windows(4).position(|w| w == b"data").expect("a data chunk") + 8;
            let s = b[data..].as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c)).collect();
            (f.file_name().unwrap().to_string_lossy().into_owned(), s)
        })
        .collect();
    let _ = std::fs::remove_dir_all(&dir);
    out
}

fn peak(x: &[i16]) -> i32 {
    x.iter().map(|v| (*v as i32).abs()).max().unwrap_or(0)
}

#[test]
fn the_nes_side_wav_leaves_out_a_part_with_no_voice() {
    let (p, lane) = song();
    let nes = export(&p, Side::Nes, Stems::None, "nes");
    let nes_muted = export(&muted(&p, lane), Side::Nes, Stems::None, "nes-muted");
    assert_eq!(nes.len(), 1);
    assert!(peak(&nes[0].1) > 100, "Pulse 1 still plays: peak {}", peak(&nes[0].1));
    assert!(nes[0].1 == nes_muted[0].1, "the NES-side WAV is the song with the voiceless part muted");
}

#[test]
fn the_studio_side_wav_still_plays_it() {
    let (p, lane) = song();
    let studio = export(&p, Side::Studio, Stems::None, "studio");
    let studio_muted = export(&muted(&p, lane), Side::Studio, Stems::None, "studio-muted");
    assert!(studio[0].1 != studio_muted[0].1, "the Studio-side WAV plays the part with no voice");
    let nes = export(&p, Side::Nes, Stems::None, "nes-2");
    assert!(studio[0].1 != nes[0].1, "the two sides differ");
}

#[test]
fn its_stem_is_silent_on_the_nes_side_only() {
    // NW3 (d-2026-12-08-23): on the NES side the part gets no stem file at
    // all (was: a silent one); `nes_side_wav_mono_stems.rs` checks the note.
    let (p, _) = song();
    let name = "extra_part";
    let stem = |files: &[(String, Vec<i16>)]| files.iter().find(|(f, _)| f.contains(name) && !f.contains("mix")).map(|f| peak(&f.1));
    let nes = export(&p, Side::Nes, Stems::Channels, "stems-nes");
    let studio = export(&p, Side::Studio, Stems::Channels, "stems-studio");
    assert_eq!(stem(&nes), None, "NES side: no stem for the part");
    assert!(stem(&studio).expect("the part's stem") > 100, "Studio side: the part's stem plays");
}
