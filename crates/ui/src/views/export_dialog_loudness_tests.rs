//! XP2: the export dialog's loudness presets (Game −16 LUFS / −1 dBTP,
//! Streaming −14, Broadcast −23, Custom), remembered, and the result's
//! plain words when the limiter's cap held a song back (XP1, owner
//! d-2026-12-10-44).

use super::*;
use crate::loudness::Outcome;

fn lufs(d: &ExportDialog) -> (f64, f64) {
    match d.opts.loudness {
        Loudness::Lufs { lufs, ceiling_dbtp } => (lufs, ceiling_dbtp),
        l => panic!("not a LUFS target: {l:?}"),
    }
}

fn audio_more() -> ExportDialog {
    let mut d = ExportDialog::new(false);
    d.pick(Pick::More, None);
    d
}

/// The rows of More options from "Loudness" on.
fn loud_rows(d: &ExportDialog) -> Vec<MoreRow> {
    let rows = d.more();
    let at = rows.iter().position(|r| r.label == "Loudness").expect("a Loudness row");
    rows[at..].to_vec()
}

#[test]
fn each_preset_exports_at_its_own_numbers() {
    let mut d = audio_more();
    assert_eq!(d.opts.loudness, Loudness::Authentic, "the chip's own level stays the default");
    for (p, want) in [(Preset::Game, (-16.0, -1.0)), (Preset::Streaming, (-14.0, -1.0)), (Preset::Broadcast, (-23.0, -1.0)), (Preset::Custom, (-18.0, -1.0))] {
        d.pick(Pick::Loud(p), None);
        assert_eq!(lufs(&d), want, "{p:?}");
        assert_eq!(d.options().loudness, d.opts.loudness, "{p:?}: the export runs what the dialog shows");
        assert!(d.picked(Pick::Loud(p)) && d.picked(Pick::LoudLufs) && !d.picked(Pick::LoudAuthentic), "{p:?}");
        for q in Preset::ALL.into_iter().filter(|q| *q != p) {
            assert!(!d.picked(Pick::Loud(q)), "{p:?} and {q:?} both look chosen");
        }
    }
    // As it plays and Peak turn the presets off, and keep the one chosen for later.
    d.pick(Pick::Loud(Preset::Broadcast), None);
    d.pick(Pick::LoudPeak, None);
    assert!(Preset::ALL.iter().all(|p| !d.picked(Pick::Loud(*p))));
    d.pick(Pick::LoudLufs, None);
    assert_eq!(lufs(&d), (-23.0, -1.0));
}

#[test]
fn the_loudness_rows_say_the_numbers_of_the_chosen_preset() {
    let mut d = audio_more();
    let rows = loud_rows(&d);
    let words = |r: &MoreRow| r.items.iter().map(|i| i.0.clone()).collect::<Vec<_>>();
    assert_eq!(words(&rows[0]), ["As it plays", "Peak −1 dBFS"]);
    assert_eq!((rows[1].label, words(&rows[1])), ("", vec!["Game".to_string(), "Streaming".into(), "Broadcast".into(), "Custom".into()]));
    assert_eq!(rows.len(), 2, "no Custom steps while the chip's level is chosen");
    assert_eq!(rows[1].line, "", "no numbers while no target is chosen");
    for (p, line) in [
        (Preset::Game, "Game: −16 LUFS, true peak −1 dBTP or under, for games."),
        (Preset::Streaming, "Streaming: −14 LUFS, true peak −1 dBTP or under, for music streaming sites."),
        (Preset::Broadcast, "Broadcast: −23 LUFS, true peak −1 dBTP or under, for TV and radio (EBU R128)."),
    ] {
        d.pick(Pick::Loud(p), None);
        let rows = loud_rows(&d);
        assert_eq!((rows.len(), rows[1].line.as_str()), (2, line));
    }
    d.pick(Pick::Loud(Preset::Custom), None);
    let rows = loud_rows(&d);
    assert_eq!(rows.len(), 3, "Custom's steps on a row of their own");
    assert_eq!(rows[1].line, "", "Custom's numbers go under its steps");
    assert_eq!(words(&rows[2]), ["Quieter", "Louder", "Lower peak", "Higher peak"]);
    assert_eq!(rows[2].line, "Custom: −18 LUFS, true peak −1.0 dBTP or under, your own target.");
    // Every face word: the presets' names hold no number; only the chosen line does.
    assert!(d.face_text().contains(&"Custom: −18 LUFS, true peak −1.0 dBTP or under, your own target.".to_string()));
    // While exporting, nothing can be picked.
    d.running = Some(10);
    assert!(loud_rows(&d).iter().flat_map(|r| r.items.iter()).all(|i| !i.2));
}

#[test]
fn custom_steps_one_lu_and_half_a_db_and_stop_at_the_ends() {
    let mut d = audio_more();
    d.pick(Pick::Loud(Preset::Custom), None);
    d.pick(Pick::Custom(Step::Louder), None);
    d.pick(Pick::Custom(Step::Louder), None);
    d.pick(Pick::Custom(Step::LowerPeak), None);
    assert_eq!(lufs(&d), (-16.0, -1.5));
    for _ in 0..40 {
        d.pick(Pick::Custom(Step::Louder), None);
        d.pick(Pick::Custom(Step::HigherPeak), None);
    }
    assert_eq!(lufs(&d), (-9.0, -0.5), "the loudest target and the highest ceiling: never full scale");
    let enabled = |d: &ExportDialog, s: Step| loud_rows(d)[2].items.iter().find(|i| i.1 == Pick::Custom(s)).map(|i| (i.2, i.3.is_some())).unwrap();
    assert_eq!(enabled(&d, Step::Louder), (false, true), "disabled at the end, and says why");
    assert_eq!(enabled(&d, Step::HigherPeak), (false, true));
    assert_eq!(enabled(&d, Step::Quieter), (true, false));
    for _ in 0..40 {
        d.pick(Pick::Custom(Step::Quieter), None);
        d.pick(Pick::Custom(Step::LowerPeak), None);
    }
    assert_eq!(lufs(&d), (-30.0, -3.0));
    assert_eq!(loud_rows(&d)[2].line, "Custom: −30 LUFS, true peak −3.0 dBTP or under, your own target.");
    // Steps while another preset is chosen keep Custom's numbers for later, and change nothing now.
    d.pick(Pick::Loud(Preset::Streaming), None);
    d.pick(Pick::Custom(Step::Louder), None);
    assert_eq!(lufs(&d), (-14.0, -1.0));
    d.pick(Pick::Loud(Preset::Custom), None);
    assert_eq!(lufs(&d), (-29.0, -3.0));
}

#[test]
fn the_preset_and_custom_numbers_are_remembered() {
    let mut d = audio_more();
    d.pick(Pick::Loud(Preset::Custom), None);
    d.pick(Pick::Custom(Step::Quieter), None);
    d.pick(Pick::Custom(Step::LowerPeak), None);
    let mut e = ExportDialog::new(false);
    e.restore(&d.remembered(), None);
    assert_eq!((e.preset, e.custom, e.opts.loudness), (Preset::Custom, (-19, -3), d.opts.loudness));
    // A preset is remembered while As it plays is chosen, without choosing it.
    d.pick(Pick::Loud(Preset::Broadcast), None);
    d.pick(Pick::LoudAuthentic, None);
    let mut e = ExportDialog::new(false);
    e.restore(&d.remembered(), None);
    assert_eq!((e.preset, e.opts.loudness), (Preset::Broadcast, Loudness::Authentic));
    e.pick(Pick::LoudLufs, None);
    assert_eq!(lufs(&e), (-23.0, -1.0));
    // Settings from before XP2 (only `loud:lufs`) open on Game: today's −16 / −1.
    let mut f = ExportDialog::new(false);
    f.restore(&["loud:lufs".to_string()], None);
    assert_eq!((f.preset, lufs(&f)), (Preset::Game, (-16.0, -1.0)));
    // Numbers out of range are brought into it; nonsense is skipped.
    let mut g = ExportDialog::new(false);
    g.restore(&["loud:lufs".into(), "loud-preset:custom".into(), "loud-custom:-99/7".into()], None);
    assert_eq!(lufs(&g), (-30.0, -0.5));
    let mut h = ExportDialog::new(false);
    h.restore(&["loud:lufs".into(), "loud-preset:loudest".into(), "loud-custom:x/y".into()], None);
    assert_eq!((h.preset, h.custom), (Preset::Game, CUSTOM_START));
}

fn outcome(capped: bool) -> Outcome {
    Outcome { gain_db: 9.0, limited_db: if capped { 3.0 } else { 0.4 }, lufs: if capped { -17.9 } else { -14.0 }, true_peak: -1.1, capped }
}

#[test]
fn a_song_the_cap_held_back_says_so_first_in_plain_words() {
    let mut d = audio_more();
    d.pick(Pick::Loud(Preset::Streaming), None);
    let said = "Exported song.wav. Loudness of the song reached -17.9 LUFS, not -14.0: more would squash the drums and other attacks (the true-peak limiter already takes 3.0 dB off the loudest moments, its most).";
    d.result = said.into();
    d.finished(Some(outcome(true)));
    let s = d.status();
    assert_eq!(s.tone, Tone::Marks, "an amber mark, as for things that sound different");
    assert_eq!(s.head, "Not as loud as the Streaming target: any louder would flatten the drums and other sharp sounds.");
    assert_eq!(s.rest, said, "the export's own words and numbers follow");
    assert!(!s.show_me);
    // Custom names itself.
    d.pick(Pick::Loud(Preset::Custom), None);
    d.result = said.into();
    d.finished(Some(outcome(true)));
    assert!(d.status().head.starts_with("Not as loud as your Custom target: "));
    // Reached: the result as before, no mark.
    d.finished(Some(outcome(false)));
    assert_eq!(d.status(), Status { tone: Tone::Plain, head: said.into(), rest: String::new(), show_me: false });
    // No loudness stage (As it plays, Peak, NSF): nothing to say.
    d.finished(None);
    assert_eq!(d.status().tone, Tone::Plain);
    // Another card: the old result and its words go.
    d.finished(Some(outcome(true)));
    d.pick(Pick::Choice(Choice::Midi), None);
    assert_eq!((d.result.as_str(), d.held_back.as_deref()), ("", None));
}

/// The whole path: the corpus song the cap holds back (XP4's pinned capped
/// rows) exported with the dialog's Streaming preset, then with Broadcast,
/// which it reaches.
#[test]
fn a_real_export_of_the_capped_song_reports_it_to_the_dialog() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let p = crate::file::load(&root.join("docs/songs/v13/v11_tempo_locked.cartwave")).unwrap();
    let dir = std::env::temp_dir().join(format!("xp2-dialog-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut d = ExportDialog::new(false);
    d.sound = Sound::Studio;
    for (preset, capped) in [(Preset::Streaming, true), (Preset::Broadcast, false)] {
        d.pick(Pick::Loud(preset), None);
        let r = crate::game_export::export(&crate::side::audio_export(&p, &d), &d.options(), &dir, "xp2", &crate::game_export::Control::default()).unwrap();
        let level = r.level.expect("a LUFS target reports its outcome");
        assert_eq!(level.capped, capped, "{preset:?}: {level:?}");
        d.result = format!("Exported xp2.wav. {}", r.notes.join(" "));
        d.finished(r.level);
        let s = d.status();
        if capped {
            assert_eq!(s.tone, Tone::Marks, "{s:?}");
            assert!(s.head.starts_with("Not as loud as the Streaming target"), "{s:?}");
            assert!(s.rest.contains("not -14.0"), "{s:?}");
        } else {
            assert_eq!(s.tone, Tone::Plain, "{s:?}");
            assert!(s.head.contains("set to -23.0 LUFS"), "{s:?}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
