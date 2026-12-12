//! SN7: the simple export dialog's face (Studio | NES spec §6.2): no cycle or
//! byte counts, each card's line, the NES cards hidden in a "Just music"
//! project, More options remembered, and a refusal that disables Export….

use crate::hw_export::{self, Check};
use crate::parts::Side;
use crate::views::export_dialog::{Choice, ExportDialog, MidiNotes, Pick, Sound, Tone};

fn load(rel: &str) -> crate::file::Project {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    crate::file::load(&root.join(rel)).unwrap()
}

/// The words More options may show with digits in them: today's WAV format
/// and loudness choices (not counts).
const OPTION_WORDS: [&str; 6] = ["44.1 kHz", "48 kHz", "16-bit", "24-bit", "Peak −1 dBFS", "−16 LUFS"];

/// Fails on "cycles" anywhere, and on a digit anywhere but the over-size
/// count ("Too big for an NES file: N bytes over.") and the option words.
fn scan(d: &ExportDialog, what: &str) {
    for t in d.face_text() {
        let low = t.to_lowercase();
        assert!(!low.contains("cycle"), "{what}: the dialog shows cycles: {t:?}");
        if t.starts_with("Too big for an NES file: ") && t.ends_with(" bytes over.") {
            continue;
        }
        assert!(!low.contains("byte"), "{what}: the dialog shows bytes: {t:?}");
        if OPTION_WORDS.contains(&t.as_str()) {
            continue;
        }
        assert!(!t.chars().any(|c| c.is_ascii_digit()), "{what}: a number on the dialog: {t:?}");
    }
}

fn states() -> Vec<(String, ExportDialog)> {
    // A real check of a corpus song (an NES song with VRC6 tracks: marks).
    let p = load("docs/songs/v6/layout_0.chipdaw");
    let mut v = Vec::new();
    for nes in [true, false] {
        for c in Choice::ALL {
            for more in [false, true] {
                for strict in [false, true] {
                    let mut d = ExportDialog::new(true);
                    d.nes_project = nes;
                    d.pick(Pick::Choice(c), None);
                    d.pick(Pick::DontExport(strict), None);
                    d.more = more;
                    if let Some(t) = d.target() {
                        d.check = Some(hw_export::check(&p, t, strict));
                    }
                    v.push((format!("{c:?} nes {nes} more {more} strict {strict}"), d));
                }
            }
        }
    }
    // Every status by hand: ready, marks, too big, Don't export with marks.
    for (name, check, strict) in [
        ("ready", Check::default(), false),
        ("marks", Check { marks: 3, ..Check::default() }, false),
        ("too big", Check { refused: Some("x".into()), over: 1204, ..Check::default() }, false),
        ("strict", Check { refused: Some("x".into()), marks: 12, ..Check::default() }, true),
    ] {
        for c in [Choice::NesMusic, Choice::Cartridge] {
            let mut d = ExportDialog::new(false);
            d.pick(Pick::Choice(c), None);
            d.pick(Pick::DontExport(strict), None);
            d.check = Some(check.clone());
            v.push((format!("{name} {c:?}"), d));
        }
    }
    v
}

#[test]
fn the_dialog_shows_no_cycles_and_no_numbers_but_the_bytes_over() {
    let all = states();
    for (what, d) in &all {
        scan(d, what);
    }
    // The real check has the counts: they are in its details, not on the face.
    let (_, d) = all.iter().find(|(w, _)| w == "NesMusic nes true more false strict false").unwrap();
    let c = d.check.as_ref().unwrap();
    assert!(c.lines.iter().any(|l| l.contains("cycles")) && c.lines.iter().any(|l| l.contains("bytes")), "the details lost the counts: {:?}", c.lines);
    // The over-size count is the one number, said as the spec says it.
    let (_, d) = all.iter().find(|(w, _)| w == "too big Cartridge").unwrap();
    assert!(d.face_text().contains(&"Too big for an NES file: 1,204 bytes over.".to_string()), "{:?}", d.face_text());
    // The marks are counted in words.
    let (_, d) = all.iter().find(|(w, _)| w == "marks NesMusic").unwrap();
    assert!(d.face_text().contains(&"Three things sound different on the NES.".to_string()), "{:?}", d.face_text());
}

#[test]
fn the_scan_catches_a_count() {
    // The scan itself fails on a cycle count and a byte count (its positive control).
    let mut d = ExportDialog::new(false);
    d.result = "CPU: peak 7712 cycles".into();
    assert!(std::panic::catch_unwind(|| scan(&d, "control")).is_err());
    d.result = "Exported song.nsf (32768 bytes).".into();
    assert!(std::panic::catch_unwind(|| scan(&d, "control")).is_err());
}

#[test]
fn each_choice_has_its_line() {
    let mut d = ExportDialog::new(false);
    d.now = Side::Studio;
    let lines: Vec<(&str, String)> = d.cards().into_iter().map(|c| (c.name, c.line)).collect();
    assert_eq!(
        lines,
        vec![
            ("Audio file (WAV)", "For videos, games and sharing. Sounds the way you hear it now: Studio.".to_string()),
            ("NES music file (NSF)", "Plays in NES music players, exactly like the NES side.".to_string()),
            ("NES cartridge (ROM)", "Plays in NES emulators and on a flash cartridge, exactly like the NES side.".to_string()),
            ("For a game (source code)", "The music and its player, as code for your own NES game.".to_string()),
            ("MIDI file", "Saves your notes as you wrote them. Sounds aren't included.".to_string()),
        ]
    );
    // The audio line follows the switch (Q7), or the side chosen in More options.
    d.now = Side::Nes;
    assert_eq!(d.line(Choice::Audio), "For videos, games and sharing. Sounds the way you hear it now: NES.");
    d.pick(Pick::Sound(Sound::Studio), None);
    assert_eq!(d.sound_side(), Side::Studio);
    assert_eq!(d.line(Choice::Audio), "For videos, games and sharing. Sounds like the Studio side.");
    // The status lines.
    d.pick(Pick::Choice(Choice::Midi), None);
    assert_eq!(d.status().head, "Every part is included, one MIDI track per part, with its name.");
    d.pick(Pick::Choice(Choice::Cartridge), None);
    d.check = Some(Check::default());
    assert_eq!((d.status().tone, d.status().head.as_str()), (Tone::Ready, "Ready for the NES: everything plays exactly as you hear it on the NES side."));
    d.check = Some(Check { marks: 1, ..Check::default() });
    let s = d.status();
    assert_eq!((s.tone, s.head.as_str(), s.rest.as_str(), s.show_me), (Tone::Marks, "One thing sounds different on the NES.", "The cartridge plays the NES version, the one you hear on the NES side.", true));
    // MIDI's More options: the notes you wrote by default, the NES's with its line.
    d.pick(Pick::Choice(Choice::Midi), None);
    assert_eq!(d.midi_notes(), MidiNotes::Written);
    let more = d.more();
    assert_eq!(more[0].items.iter().map(|i| i.0.as_str()).collect::<Vec<_>>(), ["The notes you wrote", "The notes the NES plays"]);
    assert_eq!(more[0].line, "One note at a time per part, the NES version of every chord; parts with no voice left out.");
    // The buttons, and More options' toggle words.
    assert_eq!(d.buttons(), ["More options ›", "Cancel", "Export…"]);
    d.pick(Pick::More, None);
    assert_eq!(d.buttons(), ["Fewer options ‹", "Cancel", "Export…"]);
}

#[test]
fn a_just_music_project_shows_no_nes_choices() {
    let mut d = ExportDialog::new(false);
    d.restore(&["choice:rom".to_string(), "midi:nes".to_string(), "sound:nes".to_string()], None);
    d.nes_project = false;
    d.now = Side::Studio;
    assert_eq!(d.shown(), [Choice::Audio, Choice::Midi]);
    assert_eq!(d.cards().iter().map(|c| c.name).collect::<Vec<_>>(), ["Audio file (WAV)", "MIDI file"]);
    // A remembered NES card reads as the audio file; nothing NES in More options.
    assert_eq!((d.chosen(), d.target()), (Choice::Audio, None));
    assert_eq!(d.sound_side(), Side::Studio);
    assert!(d.more().iter().all(|r| r.label != "Sound"), "a Sound row in a Just music project");
    d.pick(Pick::Choice(Choice::Midi), None);
    assert_eq!(d.midi_notes(), MidiNotes::Written);
    d.more = true;
    let text = d.face_text().join(" | ");
    assert!(!text.contains("NES"), "{text}");
}

#[test]
fn more_options_are_remembered_per_choice() {
    let mut d = ExportDialog::new(true);
    d.pick(Pick::More, None);
    d.pick(Pick::Choice(Choice::NesMusic), None);
    d.pick(Pick::Nsfe, None);
    d.pick(Pick::DontExport(true), None);
    d.pick(Pick::Choice(Choice::Cartridge), None);
    d.pick(Pick::DontExport(false), None);
    d.pick(Pick::Choice(Choice::Audio), None);
    d.pick(Pick::Sound(Sound::Nes), None);
    d.pick(Pick::RangeSong, None);
    d.pick(Pick::StemsChannels, None);
    d.pick(Pick::LoudLufs, None);
    d.pick(Pick::Midi(MidiNotes::NesPlays), None);
    d.pick(Pick::Choice(Choice::Midi), None);
    let mut e = ExportDialog::new(true);
    e.restore(&d.remembered(), None);
    assert_eq!((e.choice, e.more, e.nsfe, e.nsf_strict, e.rom_strict, e.sound, e.midi), (Choice::Midi, true, true, true, false, Sound::Nes, MidiNotes::NesPlays));
    assert_eq!(e.opts, d.opts);
    // Each NES card keeps its own "If something can't play" answer.
    e.pick(Pick::Choice(Choice::NesMusic), None);
    assert!(e.strict());
    e.pick(Pick::Choice(Choice::Cartridge), None);
    assert!(!e.strict());
}

#[test]
fn a_refusal_disables_export_and_says_why_first() {
    let mut d = ExportDialog::new(false);
    d.pick(Pick::Choice(Choice::NesMusic), None);
    assert!(d.blocked().is_some(), "Export… waits for the check");
    // Too big (E5): refused, the bytes over first, and Show me.
    d.check = Some(Check { refused: Some("Doesn't fit".into()), over: 1204, ..Check::default() });
    assert_eq!(d.blocked().as_deref(), Some("Too big for an NES file: 1,204 bytes over."));
    assert_eq!(d.face_text()[d.cards().len() * 2 + 1], "Too big for an NES file: 1,204 bytes over.", "the reason comes first, under the cards");
    // Don't export with marks: refused; Export the NES version with marks: exports.
    d.pick(Pick::DontExport(true), None);
    d.check = Some(Check { refused: Some("Strict refuses".into()), marks: 2, ..Check::default() });
    let s = d.status();
    assert_eq!(s.tone, Tone::Refused);
    assert!(s.head.starts_with("Two things sound different on the NES") && s.show_me, "{s:?}");
    assert!(d.blocked().unwrap().starts_with("Two things"));
    d.pick(Pick::DontExport(false), None);
    d.check = Some(Check { marks: 2, ..Check::default() });
    assert_eq!(d.blocked(), None);
    // A real refusal from the checker: a song too big for the file.
    let p = load("docs/songs/v6/layout_0.chipdaw");
    let c = hw_export::check(&p, hw_export::Target::Nsf, true);
    d.pick(Pick::DontExport(true), None);
    d.check = Some(c.clone());
    assert_eq!(d.blocked().is_some(), c.refused.is_some(), "{:?}", d.status());
}

#[test]
fn midi_export_goes_through_one_function_to_sn8s_writer() {
    // The dialog's two choices reach SN8's writer as its own two: the same bytes.
    let p = load("docs/songs/v6/layout_0.chipdaw");
    for (n, w) in [(MidiNotes::Written, crate::midi_export::Notes::Written), (MidiNotes::NesPlays, crate::midi_export::Notes::NesPlays)] {
        let bytes = crate::AppState::midi_bytes(&p, n).expect("MIDI export writes a file");
        assert!(bytes.starts_with(b"MThd"), "{n:?}: not a MIDI file");
        assert_eq!(bytes, crate::midi_export::write(&p, w), "{n:?}");
    }
}

#[test]
fn the_export_key_comes_before_the_read_outs_and_keeps_the_minimum() {
    use crate::views::barfit;
    let fixed = barfit::fixed_w(true);
    assert!(!barfit::export_key(crate::TOPBAR_MIN_W as f32, true), "no room at the minimum: the shortcut and the menu open it");
    assert!(barfit::export_key(fixed + 40.0, true));
    assert!(!barfit::export_key(fixed + 39.0, true));
    // Its 40 px and 12 px gap come off the read-outs: the start size keeps CPU / MEMORY.
    // SN1: the spectrum is row 2's (1172 px at 1440 beside the switch), so row
    // 1's right group is CPU / MEMORY, 12 px, the key.
    assert!(barfit::export_key(1440.0, true));
    assert_eq!(barfit::fit(1440.0, true), barfit::BarFit { spectrum: 1172.0, cpu_mem: true });
    let used = |w: f32| {
        let f = barfit::fit(w, true);
        (if f.cpu_mem { crate::views::topbar::CPU_MEM_W + barfit::GAP } else { 0.0 }) + 40.0
    };
    for w in (1246..=1920).map(|w| w as f32) {
        assert!(used(w) <= w - fixed + 0.01, "{w} px: the right group needs {} of {}", used(w), w - fixed);
    }
}
