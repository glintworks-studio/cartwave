//! One end-to-end run, as a user makes a song (T84; QA sweep §1.6).
//!
//! The whole app (`build_ui` in the shared headless context, no window, no audio
//! device, its own data folder) driven through the events its menus, track
//! headers, report panel and export dialog emit:
//!
//! 1. File > New, then Project Settings > Hardware target (NES, or Famicom +
//!    VRC6);
//! 2. a track on every channel: the new project's four tracks moved onto
//!    their channels (the track header's channel menu), DPCM (and the VRC6
//!    pulses and saw) added with Create > track type; a short loop; a time
//!    selection over every track and Create > MIDI Clip; a short phrase in
//!    each clip, with one chord on a pulse track (two notes at once: the
//!    checker marks it, N-01);
//!    File > Save, File > New and File > Open Recent: the reopened song has
//!    every note and the same marks (T88);
//! 3. the report panel: Fit on every mark, until the checker is clear;
//!    File > Save;
//! 4. File > Export: WAV, then NSF, NSFe and the ROM with Strict on (Strict
//!    refuses while a mark remains, so each file is also the checker's
//!    all-clear);
//! 5. the files on our own console: the NSF in our NSF player against the
//!    editor's console (the render, bit for bit, and its hash; the register
//!    writes frame by frame against the editor's driver, and their timing
//!    against the editor's engine), the NSFe's code and data against the
//!    NSF's, and the ROM on our minimal console (header, mapper, reset, NMI)
//!    against the NSF's writes and the editor's driver.
//!
//! Not driven through a UI event (there is none headless, or it is a mouse
//! gesture on a drawn canvas): the time selection (an arrangement drag: the
//! signal it sets), the notes (the piano roll's Draw-mode press: the same
//! `notes::add` the press calls, under the piano roll's polyphonic edit
//! rule, then the Commit its release sends), and the native save dialogs
//! (the `CARTWAVE_EXPORT_TO` hook and the project path field, as the
//! scripted UI tests do).
//!
//! The projects (`<name>_marked.cartwave` before Fit, `<name>.cartwave`
//! after) and the exported files stay in the build folder's
//! `tmp/end_to_end/<name>/`, for a look or a screenshot of each step.

use std::path::PathBuf;
use std::sync::Mutex;

use chip::engine6502::console::{ConsoleStats, HIST_STEP, HIST_STEPS};
use chip::engine6502::frame_cycle;
use chip::synth::Synth;
use chip::voice::VoiceKind;
use ui::checker::panel::rows;
use ui::file::{self, Project};
use ui::hw_export;
use ui::menus::Cmd;
use ui::notes::{self, RowKind};
use ui::offline::{self, Span, Start, Stop};
use ui::shortcuts::Action;
use ui::state::{MenuAction, Target, TimeSel, PPQ, TICKS_PER_BAR};
use ui::views::export_dialog::Pick;
use ui::{nsf, rom};
use ui::{AppEvent, AppState, Signals};
use vizia::events::EventManager;
use vizia::prelude::*;

const RATE: u32 = 48_000;
/// The WAV export's block (as `editor_is_export`).
const BLOCK: usize = 4096;
/// The song's loop: two bars.
const LOOP_END: u32 = 2 * TICKS_PER_BAR;
const STEP: u32 = PPQ / 2;

/// One test at a time: `CARTWAVE_EXPORT_TO` is the process's.
static ONE: Mutex<()> = Mutex::new(());

struct App {
    cx: Context,
    ev: EventManager,
    s: Signals,
    dir: PathBuf,
}

impl App {
    fn new(name: &str) -> App {
        // Kept after the run (the build folder's `tmp`): the projects and the
        // exported files, for a look or a screenshot of each step.
        let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("end_to_end").join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("CARTWAVE_DATA_DIR", dir.join("data"));
        std::env::set_var("CARTWAVE_AUDIO", "0");
        // The export dialog's test hook works in dev mode only (a release build).
        std::env::set_var("CARTWAVE_DEV", "1");
        // The app's own setup with vizia's built-in styles (T80).
        let cx = ui::headless::app();
        let s = cx.data::<AppState>().s;
        App { cx, ev: EventManager::new(), s, dir }
    }

    fn send(&mut self, e: AppEvent) {
        self.cx.with_current(Entity::root(), |cx| cx.emit(e));
        self.ev.flush_events(&mut self.cx, |_| {});
    }

    /// A pump tick: the checker runs, a finished export reports.
    fn tick(&mut self) {
        self.send(AppEvent::Tick);
    }

    fn lanes(&self) -> Vec<(VoiceKind, Option<usize>)> {
        self.s.arrangement.with_untracked(|a| a.lanes.iter().map(|l| (l.voice, l.channel)).collect())
    }

    /// The checker's marks (rule ids), after a tick.
    fn marks(&mut self) -> Vec<&'static str> {
        self.tick();
        let s = self.s;
        s.arrangement.with_untracked(|a| s.checked.with_untracked(|c| rows(a, c))).into_iter().filter(|r| r.mark).map(|r| r.rule).collect()
    }

    /// A short phrase in clip `id` (track `lane`, console channel `chan`):
    /// each note as the piano roll's Draw-mode press adds it.
    fn write(&mut self, id: u32, chan: usize, steps: &[(u32, u32, u32)]) {
        self.send(AppEvent::OpenPiano(id));
        let kind = RowKind::for_lane(chan);
        self.s.arrangement.update(|a| {
            let _rule = notes::rule_scope(true);
            let c = a.clip_mut(id).unwrap();
            let mut next = c.next_note_id;
            for &(start, len, v) in steps {
                // `v`: a semitone above the playable floor on piano rows, a row on drum rows.
                let pitch = match kind {
                    RowKind::Piano { play_lo, .. } => play_lo + v as u8,
                    _ => kind.pitch_of(v),
                };
                notes::add(&mut c.notes, &mut next, start, len, pitch);
            }
            c.next_note_id = next;
        });
        self.send(AppEvent::Commit);
        self.send(AppEvent::ClosePiano);
    }

    /// File > Export… with `pick`, Strict for the hardware files, to `name`
    /// in the test's folder; waits for the result line.
    fn export(&mut self, pick: hw_export::Target, name: &str) -> (PathBuf, String) {
        let path = self.dir.join(name);
        std::env::set_var("CARTWAVE_EXPORT_TO", &path);
        self.send(AppEvent::Run(Action::ExportAudio));
        assert!(self.s.export_dlg.with_untracked(|d| d.is_some()), "the export dialog opens");
        self.send(AppEvent::ExportPick(Pick::Target(pick)));
        if pick.hardware() {
            self.send(AppEvent::ExportPick(Pick::Strict));
            let d = self.s.export_dlg.get_untracked().unwrap();
            assert!(d.strict, "Strict is on");
            assert_eq!(d.blocked(), None, "{name}: the dialog lets the export go");
        }
        self.send(AppEvent::ExportGo);
        let t0 = std::time::Instant::now();
        let msg = loop {
            self.tick();
            let d = self.s.export_dlg.get_untracked().unwrap();
            if d.running.is_none() && !d.result.is_empty() {
                break d.result;
            }
            assert!(t0.elapsed().as_secs() < 300, "{name}: the export finishes");
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        std::env::remove_var("CARTWAVE_EXPORT_TO");
        self.send(AppEvent::ExportClose);
        assert!(msg.starts_with("Exported "), "{name}: {msg}");
        assert!(!msg.contains("mark(s)"), "{name}: no marks play as the hardware does: {msg}");
        (path, msg)
    }
}

/// FNV-1a, 64 bits.
fn fnv(bytes: impl IntoIterator<Item = u8>) -> u64 {
    // FNV-1a 64: offset basis and prime, in decimal.
    bytes.into_iter().fold(14_695_981_039_346_656_037_u64, |h, b| (h ^ b as u64).wrapping_mul(1_099_511_628_211))
}

fn hash_samples(v: &[f32]) -> u64 {
    fnv(v.iter().flat_map(|x| x.to_bits().to_le_bytes()))
}

/// A write log's hash: each frame's (register, value) in order, frames apart.
fn hash_writes(frames: &[Vec<(u16, u8)>]) -> u64 {
    fnv(frames.iter().flat_map(|f| f.iter().flat_map(|&(r, v)| [r as u8, (r >> 8) as u8, v]).chain([0xFF, 0xFF, 0xFF, 0xFF])))
}

fn stats_of(frames: &[Vec<(u32, u16, u8)>]) -> ConsoleStats {
    let mut s = ConsoleStats::default();
    for f in frames {
        s.peak_writes = s.peak_writes.max(f.len() as u32);
        for &(off, _, _) in f {
            s.max_offset = s.max_offset.max(off);
            s.writes += 1;
            s.offset_sum += off as u64;
            s.hist[((off / HIST_STEP) as usize).min(HIST_STEPS - 1)] += 1;
        }
    }
    s
}

/// The NSFe's INFO (load, init, play, expansion) and DATA chunks.
fn nsfe_parts(f: &[u8]) -> ([u8; 7], Vec<u8>) {
    assert_eq!(&f[..4], b"NSFE");
    let (mut info, mut data, mut end) = (None, None, false);
    let mut i = 4;
    while i + 8 <= f.len() {
        let n = u32::from_le_bytes(f[i..i + 4].try_into().unwrap()) as usize;
        let id = &f[i + 4..i + 8];
        let body = &f[i + 8..i + 8 + n];
        match id {
            b"INFO" => info = Some(<[u8; 7]>::try_from(&[&body[..6], &body[7..8]].concat()[..]).unwrap()),
            b"DATA" => data = Some(body.to_vec()),
            b"NEND" => end = true,
            _ => {}
        }
        i += 8 + n;
    }
    assert!(end && i == f.len(), "the NSFe ends with NEND");
    (info.expect("INFO"), data.expect("DATA"))
}

/// What the run compared, for the report.
#[derive(Debug)]
struct Hashes {
    samples: usize,
    frames: usize,
    editor_render: u64,
    nsf_render: u64,
    driver_writes: u64,
    nsf_writes: u64,
    rom_writes: u64,
    wav: u64,
}

/// The song on every channel of `target`, checked, fitted, saved, exported
/// and played back.
fn end_to_end(target: Target, name: &str) -> Hashes {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = App::new(name);
    let vrc6 = target == Target::FamicomVrc6;

    // 1. File > New, then the hardware target (Project Settings).
    app.tick();
    app.send(AppEvent::Run(Action::New));
    assert_eq!(app.s.target.get_untracked(), Target::None, "a new project has no target");
    app.send(AppEvent::SetProfile(target));
    assert_eq!(app.s.target.get_untracked(), target);

    // 2. A track on every channel. The new project's tracks are studio
    // tracks: each goes onto its channel from the header's channel menu.
    let start = app.lanes();
    assert_eq!(start.iter().map(|l| l.0).collect::<Vec<_>>(), [VoiceKind::Pulse, VoiceKind::Pulse, VoiceKind::Triangle, VoiceKind::Noise]);
    for (lane, chan) in [0, 1, 2, 3].into_iter().enumerate() {
        app.send(AppEvent::Menu(MenuAction::SetChannel(lane, Some(chan))));
    }
    // Create > DPCM (and the VRC6 types) below the last track: each takes the
    // first free channel of its type.
    let mut more = vec![VoiceKind::Dpcm];
    if vrc6 {
        more.extend([VoiceKind::Vrc6Pulse, VoiceKind::Vrc6Pulse, VoiceKind::Saw]);
    }
    for k in more {
        let last = app.lanes().len() - 1;
        app.send(AppEvent::SelectTrack(last, ui::edit::TrackPick::Only));
        let ki = VoiceKind::ALL.iter().position(|x| *x == k).unwrap() as u8;
        app.send(AppEvent::MenuCmd(Cmd::InsertTrackKind(ki)));
    }
    let channels: Vec<usize> = (0..if vrc6 { 8 } else { 5 }).collect();
    assert_eq!(app.lanes().iter().map(|l| l.1).collect::<Vec<_>>(), channels.iter().map(|c| Some(*c)).collect::<Vec<_>>(), "every channel has its track, in order");

    // A two-bar loop (the loop brace), then a time selection over every
    // track and Create > MIDI Clip.
    app.send(AppEvent::SetLoop(0.0, LOOP_END as f64));
    app.s.time_sel.set(Some(TimeSel { start: 0, end: LOOP_END, lane0: 0, lane1: channels.len() - 1 }));
    app.send(AppEvent::Run(Action::InsertClip));
    let clips: Vec<(u32, usize)> = app.s.arrangement.with_untracked(|a| {
        let mut v: Vec<(u32, usize)> = a.clips.iter().map(|c| (c.id, c.lane)).collect();
        v.sort_by_key(|c| c.1);
        v
    });
    assert_eq!(clips.iter().map(|c| c.1).collect::<Vec<_>>(), channels, "one clip on each track");

    // A phrase per channel: (start, length, semitone above the floor / drum row).
    let q = |i: u32| i * STEP;
    for &(id, lane) in &clips {
        let steps: Vec<(u32, u32, u32)> = match lane {
            // Pulse 1: an arpeggio, and a chord at its start (N-01).
            0 => (0..8).map(|i| (q(i), STEP, 27 + [0, 4, 7, 12][i as usize % 4])).chain([(0, STEP, 34)]).collect(),
            1 => (0..4).map(|i| (q(2 * i), 2 * STEP, 24 + [0, 3, 5, 7][i as usize])).collect(),
            2 => (0..4).map(|i| (q(2 * i), STEP + STEP / 2, 12 + [0, 0, 5, 7][i as usize])).collect(),
            3 => (0..8).map(|i| (q(i), STEP / 2, if i % 2 == 0 { 12 } else { 4 })).collect(),
            4 => (0..4).map(|i| (q(2 * i), STEP, i % 2)).collect(),
            5 | 6 => (0..4).map(|i| (q(2 * i) + if lane == 6 { STEP } else { 0 }, STEP, 36 + [0, 4, 7, 4][i as usize])).collect(),
            // Saw: a bass line, and a chord on its third note (N-01).
            7 => (0..4).map(|i| (q(2 * i), 2 * STEP, 12 + [0, 7, 5, 3][i as usize])).chain([(q(4), STEP, 19)]).collect(),
            _ => unreachable!(),
        };
        app.write(id, channels[lane], &steps);
    }
    let heard = app.s.arrangement.with_untracked(|a| a.clips.iter().map(|c| c.notes.len()).sum::<usize>());
    assert!(heard >= 5 * 4, "{heard} notes");

    // 3. The checker: the chords are marked; Fit on each mark (the row's
    // button), until it's clear.
    let marks = app.marks();
    println!("{name}: marks before Fit: {marks:?}");
    let want = if vrc6 { 2 } else { 1 };
    assert_eq!(marks.iter().filter(|r| **r == "N-01").count(), want, "the chords are marked: {marks:?}");
    // File > Save as the song is now (marked), for a look at the marks.
    app.send(AppEvent::SetFilePath(app.dir.join(format!("{name}_marked.cartwave")).display().to_string()));
    app.send(AppEvent::Run(Action::Save));
    // T88: reopen it (File > New, then File > Open Recent): every note is
    // still there, the chords too, and the checker marks them as before; the
    // Fit below runs on the reopened song.
    let notes_now = |app: &App| {
        app.s.arrangement.with_untracked(|a| {
            let mut v: Vec<(usize, u32, u32, u8)> = a.clips.iter().flat_map(|c| c.notes.iter().map(|n| (c.lane, c.start_ticks + n.start, n.len, n.pitch))).collect();
            v.sort_unstable();
            v
        })
    };
    let written = notes_now(&app);
    app.send(AppEvent::Run(Action::New));
    assert!(notes_now(&app).is_empty(), "File > New empties the song");
    app.send(AppEvent::OpenRecent(0));
    assert!(app.s.file_path.get_untracked().ends_with(&format!("{name}_marked.cartwave")), "reopened the marked file");
    assert_eq!(notes_now(&app), written, "{name}: reopening keeps every note");
    let reopened = app.marks();
    assert_eq!(reopened, marks, "{name}: the reopened chords are marked as before");
    let mut fits = 0;
    loop {
        app.tick();
        let s = app.s;
        let list = s.arrangement.with_untracked(|a| s.checked.with_untracked(|c| rows(a, c)));
        let Some(r) = list.iter().find(|r| r.mark) else { break };
        assert!(r.fit.is_some(), "{name}: a mark with no Fit: {} {}", r.rule, r.message);
        app.send(AppEvent::ReportOpen);
        app.send(AppEvent::ReportFit(Some(r.index)));
        app.send(AppEvent::ReportClose);
        fits += 1;
        assert!(fits <= 8, "{name}: Fit doesn't clear the marks");
    }
    assert_eq!(fits, want, "one Fit per mark");
    assert!(app.marks().is_empty(), "the checker is clear");

    // File > Save (the project path, then Save): the project as the editor has it.
    let saved = app.dir.join(format!("{name}.cartwave"));
    app.send(AppEvent::SetFilePath(saved.display().to_string()));
    app.send(AppEvent::Run(Action::Save));
    let p: Project = file::load(&saved).expect("the saved project loads");
    assert_eq!(p.target, target);
    assert!((p.loop_on, p.loop_start_ticks, p.loop_end_ticks) == (true, 0, LOOP_END));

    // 4. File > Export: WAV, NSF, NSFe, ROM.
    let (wav_path, msg) = app.export(hw_export::Target::Wav, &format!("{name}.wav"));
    println!("{name}: {msg}");
    let wav = std::fs::read(&wav_path).expect("the WAV");
    assert_eq!((&wav[..4], &wav[8..12]), (&b"RIFF"[..], &b"WAVE"[..]));
    let data = wav.windows(4).position(|w| w == b"data").expect("a data chunk") + 8;
    assert!(wav[data..].iter().any(|&b| b != 0), "the WAV isn't silent");
    let wav_hash = fnv(wav.iter().copied());

    let stem = name.to_string();
    let meta = hw_export::meta_for(&stem);
    let mut files = Vec::new();
    for (t, ext) in [(hw_export::Target::Nsf, "nsf"), (hw_export::Target::Nsfe, "nsfe"), (hw_export::Target::Rom, "nes")] {
        let (path, msg) = app.export(t, &format!("{name}.{ext}"));
        println!("{name}: {msg}");
        let bytes = std::fs::read(&path).unwrap();
        // The file is the saved project's, as the export makes it (Strict).
        let want = hw_export::export(&p, t, true, &meta).expect("Strict exports the saved project");
        assert!(want.marks.is_empty());
        assert_eq!(bytes, want.bytes, "{name}.{ext}: the dialog's file is the saved project's");
        files.push(bytes);
    }
    let [nsf_file, nsfe_file, rom_file] = <[Vec<u8>; 3]>::try_from(files).unwrap();

    // 5a. The NSF on our console against the editor's console.
    let b = nsf::build(&p).expect("the song compiles");
    assert_eq!(b.over, 0);
    assert_eq!(b.image.vrc6, vrc6, "the engine build");
    assert_eq!(nsf_file, nsf::write_nsf(&b.image, &meta), "the export is the build's image");
    assert_eq!(nsf_file[0x7B] != 0, vrc6, "the NSF's VRC6 flag");
    assert!(b.loop_from.is_some(), "the song loops ({:?})", b.loop_refused);
    let samples = (frame_cycle(b.frames.saturating_sub(1)) as f64 / chip::tables::CPU_HZ_NTSC * RATE as f64) as usize;
    let audible = ui::tracks::audible(&p.arrangement, &p.mute, &p.solo);
    let (mut m, snap) = offline::mixdown(&p, RATE, &audible, true);
    assert!(p.arrangement.gains(p.target).iter().all(|&g| g == 1.0), "console faders at 0 dB (no K-08)");
    Start { loop_start: Some(p.loop_start_ticks as f64), loop_end: Some(p.loop_end_ticks as f64), seek: None }.play(&mut m.player);
    assert!(offline::console_engine(&p, &mut m, &snap, samples, None), "the editor plays the song through the engine");
    let editor = offline::render(&mut offline::Console(&mut m.player, &snap), Span { frames: samples, block: BLOCK, channels: 1, stop: Stop::Never });
    let est = m.player.console.as_ref().map(|c| c.stats).expect("the editor's engine");
    let mut synth = Synth::new(RATE as f64);
    synth.set_filter(p.filter);
    let r = nsf::render(&nsf_file, &mut synth, samples, BLOCK).expect("the NSF plays");
    assert_eq!(editor.len(), r.samples.len());
    assert!(editor.iter().any(|x| *x != 0.0), "the editor isn't silent");
    let first = editor.iter().zip(&r.samples).position(|(a, b)| a.to_bits() != b.to_bits());
    assert_eq!(first, None, "{name}: the NSF's samples are the editor's, bit for bit");
    let nsf_writes: Vec<Vec<(u16, u8)>> = r.frames.iter().map(|f| f.iter().map(|w| (w.1, w.2)).collect()).collect();
    // The samples end at the last frame's tick: its writes need not land before the end.
    let n = nsf_writes.len();
    assert!(n + 1 >= b.frames && n <= b.frames, "{n} of {} frames played", b.frames);
    for (k, (f, d)) in nsf_writes.iter().zip(&b.driver).enumerate() {
        assert_eq!(f, d, "{name}: frame {k}'s writes, the NSF's against the editor's driver");
    }
    let f = stats_of(&r.frames);
    let key = |s: &ConsoleStats| (s.writes, s.offset_sum, s.max_offset, s.peak_writes, s.hist);
    assert_eq!(key(&est), key(&f), "{name}: the writes' times, the editor's engine against the NSF");
    assert!(est.writes > 0);

    // 5b. The NSFe: the NSF's code and data, with the NSF's addresses and expansion.
    let (info, data) = nsfe_parts(&nsfe_file);
    assert_eq!(&info[..6], &nsf_file[0x08..0x0E], "the NSFe's load, init and play");
    assert_eq!(info[6], nsf_file[0x7B], "the NSFe's expansion");
    assert_eq!(data, nsf_file[0x80..], "the NSFe's data is the NSF's");

    // 5c. The ROM on our console: the shell's writes, INIT's, then each NMI's
    // the NSF's PLAY and the editor's driver frame (past the loop, the second pass's).
    assert_eq!(rom_file[6] >> 4 | rom_file[7] & 0xF0, if vrc6 { 24 } else { 0 }, "mapper");
    let mut rp = rom::Player::load(&rom_file).expect("the ROM loads");
    let f1 = b.loop_from.unwrap();
    let frames = b.frames + (b.frames - f1).min(300);
    let run = rp.run(frames).expect("the ROM runs");
    let mut np = nsf::Player::load(&nsf_file).unwrap();
    np.init().unwrap();
    let init = np.writes().to_vec();
    let sound = |w: &[(u16, u8)]| nsf::sound_writes(w, vrc6);
    let shell = rom::shell_writes(vrc6);
    assert_eq!(&run.pre[..shell.len()], &shell[..], "the shell's own writes");
    assert_eq!(&run.pre[shell.len()..], &sound(&init)[..], "INIT's writes");
    let mut rom_log = Vec::with_capacity(frames);
    for k in 0..frames {
        np.play().unwrap();
        assert_eq!(run.frames[k], sound(np.writes()), "{name}: ROM frame {k} against the NSF's PLAY");
        let mut got = if k == 0 { run.pre[shell.len()..].to_vec() } else { Vec::new() };
        got.extend(&run.frames[k]);
        let want = if k >= b.frames { k - b.frames + f1 } else { k };
        assert_eq!(got, b.driver[want], "{name}: ROM frame {k} against the editor's driver frame {want}");
        rom_log.push(got);
    }

    let h = Hashes {
        samples,
        frames: n,
        editor_render: hash_samples(&editor),
        nsf_render: hash_samples(&r.samples),
        driver_writes: hash_writes(&b.driver[..n]),
        nsf_writes: hash_writes(&nsf_writes),
        rom_writes: hash_writes(&rom_log[..n]),
        wav: wav_hash,
    };
    println!(
        "{name}: {} frames, {} samples; render editor {:016x} NSF {:016x}; writes driver {:016x} NSF {:016x} ROM {:016x} (ROM ran {frames} frames, loop at {f1}); WAV {:016x} ({} bytes); NSF {} bytes, NSFe {}, ROM {}",
        h.frames, h.samples, h.editor_render, h.nsf_render, h.driver_writes, h.nsf_writes, h.rom_writes, h.wav, wav.len(), nsf_file.len(), nsfe_file.len(), rom_file.len()
    );
    assert_eq!(h.editor_render, h.nsf_render);
    assert_eq!(h.driver_writes, h.nsf_writes);
    assert_eq!(h.driver_writes, h.rom_writes);
    h
}

#[test]
fn a_nes_song_on_every_channel_exports_and_plays_as_the_editor() {
    end_to_end(Target::Nes2A03, "e2e_nes");
}

#[test]
fn a_famicom_vrc6_song_on_every_channel_exports_and_plays_as_the_editor() {
    end_to_end(Target::FamicomVrc6, "e2e_vrc6");
}
