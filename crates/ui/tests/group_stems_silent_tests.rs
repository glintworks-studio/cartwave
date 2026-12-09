//! IN1 (d-2026-12-09b-6, Run 19's NW3 finding): group stems leave out their
//! silent parts. On the NES side a part with no voice is silent: the summary
//! names it as left out of its group stem, and a group in which no part plays
//! writes no file. The Studio side plays every part, as before. Exported the
//! way the dialog's Export… does: `side::audio_export`, then
//! `game_export::export`.

use chip::voice::VoiceKind;
use ui::file::Project;
use ui::game_export::{self, default_groups, Control, Group, Options, Range, Report, Stems};
use ui::notes::Note;
use ui::parts::Side;
use ui::side;
use ui::state::TICKS_PER_BAR;
use ui::theme::tokens::Rgba;
use ui::views::export_dialog::{ExportDialog, Sound};

fn note(pitch: u8) -> Note {
    Note { id: 1, start: 0, len: TICKS_PER_BAR / 2, pitch, volume: None, fx: Default::default() }
}

fn clip(p: &mut Project, lane: usize, pitch: u8) {
    let a = &mut p.arrangement;
    let id = a.add_clip(lane, 0, TICKS_PER_BAR);
    let c = a.clip_mut(id).unwrap();
    c.notes = vec![note(pitch)];
    c.next_note_id = 2;
}

/// A new NES project (Melody on Pulse 1 … Samples) with a G4 on Melody, a C3
/// on Bass, and a part of `kind` with no voice ("Extra part", a C5).
fn song(kind: VoiceKind) -> Project {
    let mut p = ui::new_project::project(ui::new_project::Choice::Nes);
    clip(&mut p, 0, 67);
    clip(&mut p, 2, 48);
    let n = p.arrangement.lanes.len();
    let lane = p.arrangement.insert_track(n, kind, Rgba::hex(0x7F86E0));
    p.arrangement.lanes[lane].name = "Extra part".into();
    clip(&mut p, lane, 72);
    assert!(p.arrangement.console(&p.arrangement.lanes[lane], p.target).is_none(), "the part has no voice");
    p
}

/// Exports bar 1 on `side` with `stems`: the report and each file's name and
/// 16-bit samples.
fn export(p: &Project, side: Side, stems: Stems, tag: &str) -> (Report, Vec<(String, Vec<i16>)>) {
    let dir = std::env::temp_dir().join(format!("cartwave-in1-{}-{tag}", std::process::id()));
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
            let data = b.windows(4).position(|w| w == b"data").expect("a data chunk") + 8;
            let s = b[data..].as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c)).collect();
            (f.file_name().unwrap().to_string_lossy().into_owned(), s)
        })
        .collect();
    let _ = std::fs::remove_dir_all(&dir);
    (r, files)
}

fn names(f: &[(String, Vec<i16>)]) -> Vec<&str> {
    f.iter().map(|x| x.0.as_str()).collect()
}

#[test]
fn a_part_with_no_voice_is_left_out_of_its_group_stem_and_named() {
    let p = song(VoiceKind::Pulse);
    let (r, nes) = export(&p, Side::Nes, Stems::Groups(default_groups()), "groups-nes");
    let n = names(&nes);
    assert!(n.iter().any(|x| x.contains("_stem_melody")), "{n:?}");
    assert!(r.notes.iter().any(|x| x == "Extra part: no voice on the NES, left out of its group stem."), "{:?}", r.notes);
    // The melody stem is what Melody plays alone: the same samples as the song
    // without the extra part.
    let mut without = song(VoiceKind::Pulse);
    let last = without.arrangement.lanes.len() - 1;
    without.arrangement.delete_track(last);
    let (_, alone) = export(&without, Side::Nes, Stems::Groups(default_groups()), "groups-nes-alone");
    let melody = |f: &[(String, Vec<i16>)]| f.iter().find(|x| x.0.contains("_stem_melody")).unwrap().1.clone();
    assert!(melody(&nes) == melody(&alone), "the silent part adds nothing to the melody stem");
    // The Studio side plays it, and says nothing.
    let (r, studio) = export(&p, Side::Studio, Stems::Groups(default_groups()), "groups-studio");
    assert!(names(&studio).iter().any(|x| x.contains("_stem_melody")));
    assert!(!r.notes.iter().any(|x| x.contains("group stem")), "{:?}", r.notes);
    assert!(melody(&studio) != melody(&alone), "Studio side: the part is in the melody stem");
}

#[test]
fn a_group_in_which_no_part_plays_writes_no_file() {
    // The NES has no saw: a saw part has no voice there.
    let p = song(VoiceKind::Saw);
    let groups = vec![Group { name: "lead".into(), lanes: 0b0000_0001 }, Group { name: "saws".into(), lanes: 0b1000_0000 }];
    let (r, nes) = export(&p, Side::Nes, Stems::Groups(groups.clone()), "saws-nes");
    let n = names(&nes);
    assert!(n.iter().any(|x| x.contains("_stem_lead")), "{n:?}");
    assert!(!n.iter().any(|x| x.contains("_stem_saws")), "no file for a group that plays nothing: {n:?}");
    assert!(r.notes.iter().any(|x| x == "Extra part: no voice on the NES, left out of its group stem."), "{:?}", r.notes);
    assert!(r.notes.iter().any(|x| x == "saws: no part plays in this group, no stem written."), "{:?}", r.notes);
    // Studio side: the saw part plays, so the group gets its file.
    let (r, studio) = export(&p, Side::Studio, Stems::Groups(groups), "saws-studio");
    assert!(names(&studio).iter().any(|x| x.contains("_stem_saws")), "{:?}", names(&studio));
    assert!(!r.notes.iter().any(|x| x.contains("no stem written")), "{:?}", r.notes);
}

#[test]
fn a_group_with_no_part_of_its_types_writes_no_file_on_either_side() {
    let mut p = ui::new_project::project(ui::new_project::Choice::Nes);
    clip(&mut p, 0, 67);
    let groups = vec![Group { name: "lead".into(), lanes: 0b0000_0001 }, Group { name: "saws".into(), lanes: 0b1000_0000 }];
    for side in [Side::Nes, Side::Studio] {
        let (r, f) = export(&p, side, Stems::Groups(groups.clone()), &format!("empty-{side:?}"));
        assert!(!names(&f).iter().any(|x| x.contains("_stem_saws")), "{side:?}: {:?}", names(&f));
        assert!(r.notes.iter().any(|x| x == "saws: no part plays in this group, no stem written."), "{side:?}: {:?}", r.notes);
    }
}
