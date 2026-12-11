//! DCF1 (batch 4 review F3): a format 13 song that gains a device would save
//! as format 14, which a build that reads format 13 refuses, so File > Save
//! asks for Save As first, as it does for a file from an older format
//! (d-2026-12-07c-13), in words that give the real reason: the song isn't
//! old, its device chain is new. The decision the Save command takes
//! (`save_question`), on real files: the version is the one the app keeps
//! from Open (`file::load_with_version`) and from its last Save.

use crate::automation::AutoOwner;
use crate::devices::{AudioEffect, Kind};
use crate::file;

fn v13_song() -> (file::Project, u32) {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    file::load_with_version(&root.join("docs/songs/v13/demo_band.cartwave")).unwrap()
}

fn asks(older: bool, version: Option<u32>, p: &file::Project) -> Option<(String, String)> {
    super::save_question(older, version, p, "Demo")
}

#[test]
fn a_format_13_song_that_gains_a_device_asks_for_save_as() {
    let (mut p, v) = v13_song();
    assert_eq!(v, 13);
    let older = file::asks_save_as(v);
    assert!(!older, "setup: format 13 is the current format without devices");
    assert_eq!(asks(older, Some(v), &p), None, "unchanged, it saves as format 13: no question");

    let t = AutoOwner::Track(p.arrangement.lanes[0].id);
    let id = p.arrangement.add_device(t, Kind::Audio(AudioEffect::Reverb), None).unwrap();
    assert_eq!(file::version_for(&p), 14);
    let (question, not_saved) = asks(older, Some(v), &p).expect("with a device it would become format 14: ask");
    // The real reason, not "made by an older version": the song isn't old.
    assert!(question.contains("\"Demo\" adds its device chain, which older versions of Cartwave can't open"), "{question}");
    assert!(question.contains("Save As"), "{question}");
    assert!(!question.contains("was made by an older version"), "{question}");
    assert_ne!(question, file::older_format_question("Demo"));
    assert!(not_saved.starts_with("Not saved:") && not_saved.contains("device chain") && !not_saved.contains("is from an older Cartwave"), "{not_saved}");
    // A device on Main alike.
    let mut q = v13_song().0;
    q.arrangement.add_device(AutoOwner::Main, Kind::Audio(AudioEffect::Limiter), None).unwrap();
    assert!(asks(false, Some(13), &q).is_some());

    // Saved (Save As, or after the question): the file is format 14 now, and
    // the next Save doesn't ask.
    let dir = std::env::temp_dir().join(format!("cartwave-dcf1-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("with_device.cartwave");
    file::save(&p, &path).unwrap();
    let (back, v14) = file::load_with_version(&path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(v14, 14);
    assert_eq!(asks(file::asks_save_as(v14), Some(v14), &back), None);

    // Its device removed again, it saves as format 13: not an upgrade.
    p.arrangement.remove_device(t, id).unwrap();
    assert_eq!(asks(false, Some(14), &p), None);
}

#[test]
fn older_formats_keep_their_words_and_unsaved_songs_are_not_asked() {
    let (mut p, _) = v13_song();
    // A file from an older format asks with its own words, devices or not.
    let (question, not_saved) = asks(true, Some(12), &p).expect("an older format asks");
    assert_eq!(question, file::older_format_question("Demo"));
    assert_eq!(not_saved, "Not saved: \"Demo\" is from an older Cartwave. Use Save As to keep the original.");
    p.arrangement.add_device(AutoOwner::Main, Kind::Audio(AudioEffect::Limiter), None).unwrap();
    assert_eq!(asks(true, Some(12), &p).unwrap().0, file::older_format_question("Demo"));
    // A song with no file yet: Save is Save As anyway, nothing to protect.
    assert_eq!(asks(false, None, &p), None);
}
