//! DCF1 (batch 4 review F3): a format 13 song that gains a device would save
//! as format 14, which a build that reads format 13 refuses, so File > Save
//! asks for Save As first, as it does for a file from an older format
//! (d-2026-12-07c-13). The decision the Save command takes
//! (`save_asks_save_as`), on real files: the version is the one the app keeps
//! from Open (`file::load_with_version`) and from its last Save.

use crate::automation::AutoOwner;
use crate::devices::{AudioEffect, Kind};
use crate::file;

fn v13_song() -> (file::Project, u32) {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    file::load_with_version(&root.join("docs/songs/v13/demo_band.cartwave")).unwrap()
}

#[test]
fn a_format_13_song_that_gains_a_device_asks_for_save_as() {
    let (mut p, v) = v13_song();
    assert_eq!(v, 13);
    let older = file::asks_save_as(v);
    assert!(
        !older,
        "setup: format 13 is the current format without devices"
    );
    assert!(
        !super::save_asks_save_as(older, Some(v), &p),
        "unchanged, it saves as format 13: no question"
    );

    let id = p
        .arrangement
        .add_device(
            AutoOwner::Track(p.arrangement.lanes[0].id),
            Kind::Audio(AudioEffect::Reverb),
            None,
        )
        .unwrap();
    assert_eq!(file::version_for(&p), 14);
    assert!(
        super::save_asks_save_as(older, Some(v), &p),
        "with a device it would become format 14: ask"
    );
    // A MIDI effect, or a device on Main, alike.
    let mut q = v13_song().0;
    q.arrangement
        .add_device(AutoOwner::Main, Kind::Audio(AudioEffect::Limiter), None)
        .unwrap();
    assert!(super::save_asks_save_as(false, Some(13), &q));

    // Saved (Save As, or after the question): the file is format 14 now, and
    // the next Save doesn't ask.
    let dir = std::env::temp_dir().join(format!("cartwave-dcf1-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("with_device.cartwave");
    file::save(&p, &path).unwrap();
    let (back, v14) = file::load_with_version(&path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(v14, 14);
    assert!(!super::save_asks_save_as(
        file::asks_save_as(v14),
        Some(v14),
        &back
    ));

    // Its device removed again, it saves as format 13: not an upgrade.
    p.arrangement
        .remove_device(AutoOwner::Track(p.arrangement.lanes[0].id), id)
        .unwrap();
    assert!(!super::save_asks_save_as(false, Some(14), &p));
}

#[test]
fn older_formats_and_unsaved_songs_keep_their_rules() {
    let (mut p, _) = v13_song();
    // A file from an older format asks, devices or not.
    assert!(super::save_asks_save_as(true, Some(12), &p));
    // A song with no file yet: Save is Save As anyway, nothing to protect.
    p.arrangement
        .add_device(AutoOwner::Main, Kind::Audio(AudioEffect::Limiter), None)
        .unwrap();
    assert!(!super::save_asks_save_as(false, None, &p));
}
