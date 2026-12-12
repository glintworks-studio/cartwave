//! NP2 (batch 8 spec §1): the five styles a new project can start with.
//! Each style × each choice opens with its parts and clips, at its tempo,
//! loop and scale; nothing on the NES side is marked; the editor plays what
//! the NSF export plays, sample for sample, with a scripted melody added;
//! no part ever plays two notes at once; the written notes are in the
//! style's scale; a saved style song loads back the same.
//!
//! The owner's listening WAVs (two passes of each style, and again with a
//! scripted melody) are written by the ignored test at the end:
//!   NP2_WAV_DIR=<dir> cargo test --release -p ui --test templates -- --ignored

use chip::engine6502::frame_cycle;
use chip::synth::Synth;
use ui::checker::adapter::{check_project, project_song};
use ui::file::{self, Project};
use ui::fixes;
use ui::new_project::templates::{Style, YOUR_MELODY};
use ui::new_project::{self as np, Choice};
use ui::notes::Note;
use ui::nsf::{self, Format, Meta, Mode};
use ui::offline::{self, Span, Start, Stop};
use ui::parts::Role;
use ui::scales;
use ui::state::{Arrangement, PPQ, TICKS_PER_BAR};

const RATE: u32 = 48_000;
const BLOCK: usize = 4096;
const EIGHT_BARS: u32 = 8 * TICKS_PER_BAR;

fn lane_of(a: &Arrangement, role: Role) -> Option<usize> {
    a.lanes.iter().position(|l| l.role == Some(role))
}

fn clips_on(a: &Arrangement, role: Role) -> Vec<&ui::state::Clip> {
    let lane = lane_of(a, role);
    a.clips.iter().filter(|c| Some(c.lane) == lane).map(|c| &**c).collect()
}

/// The newcomer's melody, as `factory song --newcomer` writes it (spec §5,
/// N2.3): 16 notes, one a beat, over bars 1-4, from the style's scale
/// (rising from the root in octave 5, then falling).
fn add_melody(p: &mut Project, s: Style) {
    let k = s.scale().unwrap();
    let base = 60 + k.root;
    let rising: Vec<u8> = (0..8).map(|i| scales::step(k, base, i).unwrap()).collect();
    let pitches: Vec<u8> = rising.iter().chain(rising.iter().rev()).copied().collect();
    let a = &mut p.arrangement;
    let lane = lane_of(a, Role::Melody).unwrap();
    let id = a.clips.iter().find(|c| c.lane == lane).unwrap().id;
    let c = a.clip_mut(id).unwrap();
    c.notes = pitches.iter().enumerate().map(|(i, &pitch)| Note { id: i as u32 + 1, start: i as u32 * PPQ, len: PPQ * 3 / 4, pitch, volume: None, fx: Default::default() }).collect();
    c.next_note_id = 17;
}

/// What the NES side's banner counts (the fix list's rows) and every mark
/// the checker gives, at the project's tempo, Main and filter.
fn marks(p: &Project) -> (usize, Vec<String>) {
    let a = p.arrangement.at_bpm(p.bpm);
    let k = check_project(&a, p.target, p.master_db, p.filter != chip::filter::FilterMode::Off);
    let rows = fixes::rows(&a, &k).len();
    (rows, k.report.marks().map(|f| format!("{:?} {:?}", f.rule, f.place)).collect())
}

#[test]
fn style_keys_round_trip_and_anything_else_is_empty() {
    for s in Style::ALL {
        assert_eq!(Style::of_key(s.key()), s);
    }
    assert_eq!(Style::of_key(""), Style::Empty);
    assert_eq!(Style::of_key("jazz"), Style::Empty);
    assert_eq!(Style::default(), Style::Empty);
    assert_eq!(Style::WRITTEN.len(), 5);
    let titles: Vec<&str> = Style::ALL.iter().map(|s| s.title()).collect();
    assert_eq!(titles, ["Empty", "Adventure", "Battle", "Town", "Spooky", "Dance"]);
}

/// The signed tempos (spec Q1) and a scale for each of the five (MT1).
#[test]
fn each_style_has_its_tempo_and_a_scale() {
    let bpm: Vec<f32> = Style::WRITTEN.iter().map(|s| s.bpm()).collect();
    assert_eq!(bpm, [150.0, 170.0, 100.0, 90.0, 128.0]);
    for s in Style::WRITTEN {
        assert!(s.scale().is_some(), "{s:?}");
    }
    assert_eq!(Style::Empty.scale(), None);
    let names: Vec<String> = Style::WRITTEN.iter().map(|s| s.scale().unwrap().name()).collect();
    assert_eq!(names, ["C Major", "A Minor", "F Major", "D Harmonic Minor", "D Dorian"]);
}

/// Empty is SN2's new project, unchanged: the same parts and sounds, no
/// clips, no scale, its tempo and loop.
#[test]
fn empty_is_the_new_project_as_before() {
    for c in Choice::ALL {
        let a = np::project(c);
        let b = np::project_in(c, Style::Empty);
        assert!(b.arrangement.clips.is_empty(), "{c:?}");
        assert_eq!(b.arrangement.scale, None);
        assert_eq!(file::to_string(&a), file::to_string(&b), "{c:?}");
    }
}

/// Spec §1's exit: each style × each choice opens with the choice's parts,
/// Melody's empty "Your melody", written Harmony, Bass and Drums clips,
/// Samples and the extra chip's parts empty; 8 bars at the style's tempo,
/// the loop on bars 1-8, the style's scale.
#[test]
fn each_style_on_each_choice_opens_with_its_parts_clips_tempo_loop_and_scale() {
    for s in Style::WRITTEN {
        for c in Choice::ALL {
            let p = np::project_in(c, s);
            let a = &p.arrangement;
            let at = format!("{s:?} on {c:?}");
            let roles: Vec<Option<Role>> = a.lanes.iter().map(|l| l.role).collect();
            let want: Vec<Option<Role>> = np::parts(c).iter().map(|p| Some(p.role)).collect();
            assert_eq!(roles, want, "{at}: the choice's parts");
            assert_eq!(p.target, c.target(), "{at}");
            assert_eq!(p.bpm, s.bpm(), "{at}");
            assert_eq!(a.bpm, s.bpm(), "{at}: the runtime tempo");
            assert_eq!((p.loop_start_ticks, p.loop_end_ticks, p.loop_on), (0, EIGHT_BARS, true), "{at}: the loop");
            assert_eq!(a.scale, s.scale(), "{at}: the scale");
            assert_eq!(a.clips.len(), 4, "{at}: four clips");
            for c in &a.clips {
                assert_eq!((c.start_ticks, c.len_ticks), (0, EIGHT_BARS), "{at}: {} is bars 1-8", c.name);
                assert_eq!(c.scale, None, "{at}: a clip follows the song's scale");
            }
            let mel = clips_on(a, Role::Melody);
            assert_eq!(mel.len(), 1, "{at}");
            assert_eq!(mel[0].name, YOUR_MELODY, "{at}");
            assert!(mel[0].notes.is_empty(), "{at}: the melody is the newcomer's");
            for role in [Role::Harmony, Role::Bass, Role::Drums] {
                let v = clips_on(a, role);
                assert_eq!(v.len(), 1, "{at}: {role:?}");
                assert!(v[0].notes.len() >= 16, "{at}: {role:?} is written ({} notes)", v[0].notes.len());
                assert!(v[0].notes.iter().all(|n| n.start + n.len <= EIGHT_BARS), "{at}: {role:?} ends in bar 8");
            }
            for role in [Role::Samples, Role::Lead2, Role::Pad, Role::Brass] {
                assert!(clips_on(a, role).is_empty(), "{at}: {role:?} is empty");
            }
        }
    }
}

/// One note at a time on every part (spec §1: the harmony is an arpeggio):
/// no note starts before the one before it ends.
#[test]
fn no_part_plays_two_notes_at_once() {
    for s in Style::WRITTEN {
        let p = np::project_in(Choice::Nes, s);
        for c in &p.arrangement.clips {
            let mut v: Vec<&Note> = c.notes.iter().collect();
            v.sort_by_key(|n| n.start);
            for w in v.windows(2) {
                assert!(w[0].start + w[0].len <= w[1].start, "{s:?} {}: a note at {} overlaps the one at {}", c.name, w[0].start, w[1].start);
            }
            let mut ids: Vec<u32> = c.notes.iter().map(|n| n.id).collect();
            ids.sort_unstable();
            ids.dedup();
            assert_eq!(ids.len(), c.notes.len(), "{s:?} {}: note ids are unique", c.name);
            assert!(c.notes.iter().all(|n| n.id < c.next_note_id), "{s:?} {}", c.name);
        }
    }
}

/// The harmony and the bass stay in the style's scale, so the rows the
/// piano roll lights are the ones the song uses (drum rows are drums).
#[test]
fn harmony_and_bass_are_in_the_styles_scale() {
    for s in Style::WRITTEN {
        let p = np::project_in(Choice::Nes, s);
        let k = s.scale().unwrap();
        for role in [Role::Harmony, Role::Bass] {
            for n in &clips_on(&p.arrangement, role)[0].notes {
                assert!(scales::contains(k, n.pitch), "{s:?} {role:?}: pitch {} at {} is not in {}", n.pitch, n.start, k.name());
            }
        }
    }
}

/// A style's sounds are presets of the bank, each one the part's voice can
/// play; the parts not named keep their own sound.
#[test]
fn a_styles_sounds_fit_the_parts_voices() {
    for s in Style::WRITTEN {
        for c in Choice::ALL {
            let p = np::project_in(c, s);
            for (i, part) in np::parts(c).iter().enumerate() {
                let want = s.sound(part.role).unwrap_or(part.sound);
                let pr = chip::presets::find(want).unwrap_or_else(|| panic!("{s:?}: {want} is a preset"));
                assert!(pr.fits(part.kind.lane()), "{s:?} on {c:?}: {want} fits {:?}", part.kind);
                let got = p.arrangement.instruments.lane(i).map(|li| li.name.clone());
                assert_eq!(got.as_deref(), Some(want), "{s:?} on {c:?}: {:?}'s sound", part.role);
            }
        }
    }
}

/// Nothing marked on the NES side (spec §1, N1.3), as the style opens and
/// with the newcomer's melody written.
#[test]
fn nothing_is_marked_on_the_nes_side() {
    for s in Style::WRITTEN {
        for c in [Choice::Nes, Choice::NesExtra, Choice::JustMusic] {
            let mut p = np::project_in(c, s);
            let (rows, all) = marks(&p);
            assert_eq!((rows, all.len()), (0, 0), "{s:?} on {c:?}: {all:?}");
            add_melody(&mut p, s);
            let (rows, all) = marks(&p);
            assert_eq!((rows, all.len()), (0, 0), "{s:?} on {c:?} with a melody: {all:?}");
        }
    }
}

/// A style song saves and loads back as the same project (an ordinary
/// project: format 15 for its scale, MT1).
#[test]
fn a_style_song_saves_and_loads_back() {
    for s in Style::WRITTEN {
        let p = np::project_in(Choice::Nes, s);
        let text = file::to_string(&p);
        let q = file::from_str(&text).unwrap_or_else(|e| panic!("{s:?}: {e}"));
        assert_eq!(file::to_string(&q), text, "{s:?}");
        assert_eq!(q.arrangement.scale, s.scale(), "{s:?}");
        assert_eq!(file::version_for(&q), file::VERSION_METER, "{s:?}: the scale is format 15's");
    }
}

/// The NSF export's samples against the editor's, bit for bit, as
/// `editor_is_export.rs` compares the corpus: the file on our 6502 and
/// console, the editor's console as the export plays the song.
fn editor_is_nsf(p: &Project, at: &str) {
    let b = nsf::build(p).unwrap_or_else(|e| panic!("{at}: {e:?}"));
    assert_eq!(b.over, 0, "{at}: fits in 32 KB");
    let meta = Meta { title: "Style".into(), artist: "Cartwave".into(), copyright: "2026".into() };
    let x = nsf::export(p, &meta, Format::Nsf, Mode::Warn, project_song(p)).unwrap_or_else(|e| panic!("{at}: {e:?}"));
    assert!(!x.report.strict_refuses(), "{at}: Strict exports it too");
    let samples = (frame_cycle(b.frames.saturating_sub(1)) as f64 / chip::tables::CPU_HZ_NTSC * RATE as f64) as usize;
    assert!(samples > RATE as usize * 4, "{at}: {samples} samples");

    let heard = ui::tracks::audible(&p.arrangement, &p.mute, &p.solo);
    let (mut m, snap) = offline::mixdown(p, RATE, &heard, true);
    Start { loop_start: Some(p.loop_start_ticks as f64), loop_end: Some(nsf::loop_end_of(p) as f64), seek: None }.play(&mut m.player);
    assert!(offline::console_engine(p, &mut m, &snap, samples, None), "{at}: the engine plays it");
    let editor = offline::render(&mut offline::Console(&mut m.player, &snap), Span { frames: samples, block: BLOCK, channels: 1, stop: Stop::Never });

    let mut synth = Synth::new(RATE as f64);
    synth.set_filter(p.filter);
    let r = nsf::render(&x.bytes, &mut synth, samples, BLOCK).unwrap_or_else(|e| panic!("{at}: the file doesn't play: {e}"));
    assert_eq!(editor.len(), r.samples.len(), "{at}");
    let first = editor.iter().zip(&r.samples).position(|(a, b)| a.to_bits() != b.to_bits());
    assert_eq!(first, None, "{at}: the first sample that differs");
    let first_frame = r.frames.iter().zip(&b.driver).position(|(f, d)| f.iter().map(|w| (w.1, w.2)).ne(d.iter().copied()));
    assert_eq!(first_frame, None, "{at}: the first frame whose writes differ");
    let peak = editor.iter().fold(0f32, |m, s| m.max(s.abs()));
    assert!(peak > 0.05, "{at}: not silent (peak {peak})");
}

/// Editor = export for each style on both consoles, with the newcomer's
/// melody (spec §6, NP2's test).
#[test]
fn the_editor_plays_what_the_nsf_plays_for_each_style() {
    for s in Style::WRITTEN {
        for c in [Choice::Nes, Choice::NesExtra] {
            let mut p = np::project_in(c, s);
            add_melody(&mut p, s);
            editor_is_nsf(&p, &format!("{s:?} on {c:?}"));
        }
    }
}

/// The owner's listening pack: each style twice through (as it opens),
/// and again with the scripted melody (the lead's sound only, not music).
/// Prints each file's length, peak and RMS.
#[test]
#[ignore = "writes WAVs: NP2_WAV_DIR=<dir> cargo test --release -p ui --test templates -- --ignored"]
fn listening_wavs() {
    let dir = std::path::PathBuf::from(std::env::var("NP2_WAV_DIR").expect("NP2_WAV_DIR"));
    std::fs::create_dir_all(&dir).unwrap();
    for s in Style::WRITTEN {
        for melody in [false, true] {
            let mut p = np::project_in(Choice::Nes, s);
            if melody {
                add_melody(&mut p, s);
            }
            // Twice through: the clips again at bar 9, the end at bar 17.
            let again: Vec<ui::state::Clip> = p.arrangement.clips.iter().map(|c| ui::state::Clip { id: c.id + 1000, start_ticks: c.start_ticks + EIGHT_BARS, ..(**c).clone() }).collect();
            for c in again {
                p.arrangement.push_clip(c);
            }
            p.loop_end_ticks = 2 * EIGHT_BARS;
            let v = ui::export::render(&p);
            let name = format!("{}{}.wav", s.key(), if melody { "-melody" } else { "" });
            ui::export::write_wav(&v, &dir.join(&name)).unwrap();
            let peak = v.iter().fold(0f32, |m, x| m.max(x.abs()));
            let rms = (v.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / v.len() as f64).sqrt();
            println!("{name}\t{:.2} s\tpeak {:.1} dBFS\tRMS {:.1} dBFS", v.len() as f64 / ui::export::SAMPLE_RATE as f64, 20.0 * (peak as f64).log10(), 20.0 * rms.log10());
        }
    }
}
