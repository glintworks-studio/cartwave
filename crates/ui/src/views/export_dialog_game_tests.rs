//! EE2: the export dialog's fifth card, For a game (batch 6 spec §5.1):
//! its name and line, its checker (as an NSF), its own "Don't export",
//! its songs, and no number on its face.

use super::*;
use crate::target::Target as Console;

fn project(target: Console) -> crate::file::Project {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut p = crate::file::load(&root.join("docs/songs/v6/layout_0.chipdaw")).unwrap();
    p.target = target;
    p
}

fn game() -> ExportDialog {
    let mut d = ExportDialog::new(false);
    d.pick(Pick::Choice(Choice::Game), None);
    d
}

#[test]
fn the_game_card_shows_for_nes_projects_with_its_line() {
    let d = ExportDialog::new(false);
    assert_eq!(d.shown(), Choice::ALL.to_vec());
    let c = d.cards().into_iter().find(|c| c.choice == Choice::Game).unwrap();
    assert_eq!((c.name, c.line.as_str()), ("For a game (source code)", "The music and its player, as code for your own NES game."));
    assert_eq!(Choice::Game.card_id(), "export-card-game");
    // A "Just music" project has no NES voices: no game card, and a
    // remembered game choice reads as Audio.
    let mut j = game();
    j.nes_project = false;
    assert!(!j.shown().contains(&Choice::Game));
    assert_eq!(j.chosen(), Choice::Audio);
}

#[test]
fn the_game_card_is_checked_as_an_nsf_with_its_own_mode() {
    let mut d = game();
    assert_eq!((d.target(), d.strict()), (Some(Target::Nsf), false));
    assert_eq!(d.blocked().as_deref(), Some("Checking your song…"));
    assert!(d.pick(Pick::DontExport(true), None), "a new mode asks the checker again");
    assert!(d.game_strict && !d.nsf_strict && !d.rom_strict);
    let mut e = ExportDialog::new(false);
    e.restore(&d.remembered(), None);
    assert_eq!((e.chosen(), e.strict()), (Choice::Game, true));
    // The status line names the code.
    d.pick(Pick::DontExport(false), None);
    d.check = Some(Check { marks: 1, ..Check::default() });
    let s = d.status();
    assert_eq!((s.tone, s.rest.as_str()), (Tone::Marks, "The code plays the NES version, the one you hear on the NES side."));
    d.check = Some(Check::default());
    assert_eq!(d.blocked(), None);
}

#[test]
fn songs_are_added_in_order_and_refused_with_a_reason() {
    let mut d = game();
    d.title = "Overworld".into();
    assert_eq!(d.songs_line(), "Exports this song. Songs you add share the same player, and each gets its own number.");
    let items = |d: &ExportDialog| d.more().into_iter().find(|r| r.label == "Songs").unwrap().items.into_iter().map(|i| i.1).collect::<Vec<_>>();
    assert_eq!(items(&d), [Pick::AddSong], "Only this song appears once a song is added");
    let nes = project(Console::Nes2A03);
    let a = std::path::PathBuf::from("songs/Boss.cartwave");
    let b = std::path::PathBuf::from("songs/Title.cartwave");
    assert_eq!(d.add_song(a.clone(), &nes, Console::Nes2A03, "songs/Overworld.cartwave"), Ok(()));
    assert_eq!(d.add_song(b.clone(), &nes, Console::Nes2A03, "songs/Overworld.cartwave"), Ok(()));
    assert_eq!(d.songs_line(), "Three songs, in this order: Overworld, Boss, Title.");
    assert_eq!(d.add_song(a.clone(), &nes, Console::Nes2A03, ""), Err("Boss is in the list already.".to_string()));
    assert_eq!(d.add_song("songs/Overworld.cartwave".into(), &nes, Console::Nes2A03, "songs/Overworld.cartwave"), Err("Overworld is this song: it is in the export already.".to_string()));
    let vrc6 = project(Console::FamicomVrc6);
    assert!(d.add_song("songs/Cave.cartwave".into(), &vrc6, Console::Nes2A03, "").unwrap_err().contains("another console"));
    let none = project(Console::None);
    assert!(d.add_song("songs/Hum.cartwave".into(), &none, Console::Nes2A03, "").unwrap_err().contains("just-music"));
    assert_eq!(d.game_songs, vec![a, b]);
    // Only this song: back to one; then the button goes.
    assert_eq!(items(&d), [Pick::AddSong, Pick::OnlyThisSong]);
    d.pick(Pick::OnlyThisSong, None);
    assert!(d.game_songs.is_empty());
    assert_eq!(items(&d), [Pick::AddSong]);
    // The list is the export's, not a setting.
    assert!(!d.remembered().iter().any(|k| k.contains("Boss")));
}

#[test]
fn more_options_for_a_game() {
    let mut d = game();
    d.more = true;
    let labels: Vec<&str> = d.more().iter().map(|r| r.label).collect();
    assert_eq!(labels, ["Songs", "Studio only", "Files"]);
    assert_eq!(d.status().head, "Checking your song…");
    d.check = Some(Check::default());
    assert_eq!((d.status().tone, d.status().head.as_str()), (Tone::Ready, "Ready: the code plays your song the way the NES side does."));
    let face = d.face_text();
    assert!(face.contains(&"Add a song…".to_string()) && face.contains(&DETAILS.to_string()), "{face:?}");
    // No number on the face (SN7): no cycles, no bytes, no digits.
    for t in face {
        let low = t.to_lowercase();
        assert!(!low.contains("cycle") && !low.contains("byte") && !t.chars().any(|c| c.is_ascii_digit()), "{t:?}");
    }
}
