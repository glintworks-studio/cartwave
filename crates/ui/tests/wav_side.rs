//! SN1 wiring (spec §2, Q7): the audio file follows the switch. The export
//! dialog's sound ("as you hear it now", or Studio / NES from More options)
//! picks the side the WAV is rendered on: a chord on a console part is three
//! notes on the Studio side and one on the NES side, and the NES side's file
//! is the file exported before the switch, byte for byte (editor = export).

use ui::file::Project;
use ui::game_export::{self, Control, Options, Range};
use ui::notes::Note;
use ui::parts::Side;
use ui::side;
use ui::state::{PPQ, TICKS_PER_BAR};
use ui::views::export_dialog::{ExportDialog, Sound};

fn note(id: u32, start: u32, len: u32, pitch: u8) -> Note {
    Note { id, start, len, pitch, volume: None, fx: Default::default() }
}

/// The legacy NES + VRC6 project with C4 E4 G4 (one beat) on Pulse 1 in bar 2.
fn chord_on_pulse_1() -> Project {
    let mut p = Project::new_legacy();
    let a = &mut p.arrangement;
    let id = a.add_clip(0, TICKS_PER_BAR, TICKS_PER_BAR);
    let c = a.clip_mut(id).unwrap();
    c.notes = vec![note(1, 0, PPQ, 60), note(2, 0, PPQ, 64), note(3, 0, PPQ, 67)];
    c.next_note_id = 4;
    p
}

/// The dialog for a console project heard on `now`, its sound set to `sound`.
fn dialog(now: Side, sound: Sound) -> ExportDialog {
    let mut d = ExportDialog::new(false);
    d.nes_project = true;
    d.now = now;
    d.sound = sound;
    d
}

/// Exports bar 2 (the chord) of `p` as one WAV the way the dialog's Export…
/// does (`side::audio_export`, then `game_export::export`): its bytes.
fn wav(p: &Project, d: &ExportDialog, tag: &str) -> Vec<u8> {
    let dir = std::env::temp_dir().join(format!("cartwave-wav-side-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let o = Options { range: Range::Selection { start: TICKS_PER_BAR, end: 2 * TICKS_PER_BAR }, split: false, json: false, ..Options::default() };
    let r = game_export::export(&side::audio_export(p, d), &o, &dir, "chord", &Control::default()).unwrap();
    let b = std::fs::read(&r.files[0]).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    b
}

fn hz(pitch: u8) -> f64 {
    440.0 * 2f64.powf((pitch as f64 - 69.0) / 12.0)
}

/// The strongest magnitude within ±4 Hz of `f` (Hann-windowed DFT).
fn level_near(x: &[f64], rate: f64, f: f64) -> f64 {
    let n = x.len() as f64;
    let mut best = 0.0f64;
    let mut g = f - 4.0;
    while g <= f + 4.0 {
        let (mut re, mut im) = (0.0, 0.0);
        for (i, &v) in x.iter().enumerate() {
            let w = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n).cos();
            let ph = 2.0 * std::f64::consts::PI * g * i as f64 / rate;
            re += v * w * ph.cos();
            im -= v * w * ph.sin();
        }
        best = best.max((re * re + im * im).sqrt() / n);
        g += 0.5;
    }
    best
}

/// The chord's notes heard in the file: each within 20 dB of the loudest,
/// over the middle of the beat.
fn heard(bytes: &[u8], label: &str) -> Vec<u8> {
    let (s, rate, bits, _) = game_export::read_wav(bytes).unwrap();
    assert_eq!(bits, 16);
    let x: Vec<f64> = s.iter().map(|&v| v as f64 / 32768.0).collect();
    let beat = 60.0 / 150.0 * rate as f64;
    let (a, b) = ((beat * 0.25) as usize, (beat * 0.75) as usize);
    let levels: Vec<(u8, f64)> = [60u8, 64, 67].iter().map(|&k| (k, level_near(&x[a..b], rate as f64, hz(k)))).collect();
    let top = levels.iter().map(|l| l.1).fold(0.0, f64::max);
    assert!(top > 1e-4, "{label}: silent");
    eprintln!("{label}: C4 E4 G4 at {:?} dB from the loudest", levels.iter().map(|l| (20.0 * (l.1 / top).log10()).round()).collect::<Vec<_>>());
    levels.iter().filter(|l| l.1 >= top * 0.1).map(|l| l.0).collect()
}

#[test]
fn the_wav_follows_the_switch() {
    let p = chord_on_pulse_1();
    assert_eq!(p.bpm, 150.0);
    // "As you hear it now" on each side, and each side picked in More options.
    for (d, want) in [
        (dialog(Side::Studio, Sound::Now), 3),
        (dialog(Side::Nes, Sound::Studio), 3),
        (dialog(Side::Nes, Sound::Now), 1),
        (dialog(Side::Studio, Sound::Nes), 1),
    ] {
        let label = format!("now {:?}, sound {:?}", d.now, d.sound);
        let notes = heard(&wav(&p, &d, &format!("{:?}{:?}", d.now, d.sound)), &label);
        assert_eq!(notes.len(), want, "{label}: {notes:?}");
        if want == 3 {
            assert_eq!(notes, [60, 64, 67], "{label}");
        }
    }
}

/// The NES side's file is the file the project exported before the switch
/// (the project as it is, unchanged): editor = export holds on that side.
#[test]
fn the_nes_side_wav_is_the_wav_before_the_switch() {
    let p = chord_on_pulse_1();
    let dir = std::env::temp_dir().join(format!("cartwave-wav-side-before-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let o = Options { range: Range::Selection { start: TICKS_PER_BAR, end: 2 * TICKS_PER_BAR }, split: false, json: false, ..Options::default() };
    let r = game_export::export(&p, &o, &dir, "chord", &Control::default()).unwrap();
    let before = std::fs::read(&r.files[0]).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(wav(&p, &dialog(Side::Nes, Sound::Now), "nes-before"), before);
    assert_ne!(wav(&p, &dialog(Side::Studio, Sound::Now), "studio-before"), before, "the Studio file differs (the check can see a change)");
}
