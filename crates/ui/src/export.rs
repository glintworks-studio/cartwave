//! Offline render to a WAV file: the same chip emulation and driver the
//! engine runs, driven faster than real time on the UI thread's request.
//! 48 kHz, 16-bit, mono (the console's output is mono).

use std::io::Write;
use std::path::Path;

use crate::file::Project;
use crate::offline::{self, Mix, Span, Start, Stop};

pub const SAMPLE_RATE: u32 = 48_000;
/// Silence-detection tail after the song end, so release tails ring out.
const TAIL_SECONDS: f64 = 2.0;
const BLOCK: usize = 4096;

/// The longest render (song plus tail), so a damaged or hand-edited loop end
/// can't ask for hours of audio.
pub const MAX_SECONDS: f64 = 60.0 * 60.0;

/// Where "Whole song" ends (MS1): the end of the last clip, whatever the
/// loop brace says (a person loops a section while working on it); the loop
/// end when there are no clips.
pub fn song_end_ticks(p: &Project) -> u32 {
    match p.arrangement.song_end() {
        0 => p.loop_end_ticks,
        end => end,
    }
}

/// Renders the song from the start to its loop end (plus the tail): the
/// corpus's and the goldens' reference render. The dialog's WAV export is
/// `game_export` (its Song range ends at [`song_end_ticks`]).
pub fn render(p: &Project) -> Vec<f32> {
    render_limited(p, MAX_SECONDS)
}

/// `render`, cut off after `max_seconds` (song and tail together).
pub fn render_limited(p: &Project, max_seconds: f64) -> Vec<f32> {
    song(p, 1, max_seconds)
}

/// The song and its tail, `channels` interleaved.
fn song(p: &Project, channels: u16, max_seconds: f64) -> Vec<f32> {
    let heard = crate::tracks::audible(&p.arrangement, &p.mute, &p.solo);
    let (mut m, snap) = offline::mixdown(p, SAMPLE_RATE, &heard, true);
    let seconds = crate::tempo::seconds(p, p.loop_end_ticks as f64);
    let frames = ((seconds + TAIL_SECONDS).min(max_seconds) * SAMPLE_RATE as f64) as usize;
    // Song over: stop so held notes release and their tails play out.
    let stop = Stop::BlockFrom((seconds * SAMPLE_RATE as f64) as usize);
    // Render past the end without wrapping.
    Start { loop_end: Some(crate::NO_LOOP_TICKS), ..Default::default() }.play(&mut m.player);
    // Where `Stop::BlockFrom` stops it: the first block at or after the end.
    let stop_at = (seconds * SAMPLE_RATE as f64) as usize;
    offline::console_engine(p, &mut m, &snap, frames, Some(stop_at.div_ceil(BLOCK) * BLOCK));
    offline::render(&mut Mix(&mut m, &snap), Span { frames, block: BLOCK, channels, stop })
}

/// Whether a studio track's pan envelope takes it off centre: the engine's
/// own envelopes (so not an overridden one), in the engine's pan steps.
/// Between two points an envelope never leaves their values, so the points
/// are enough. Plain loops, cold, and here rather than in `tracks`: more code
/// there makes the compiler split the crate differently, which recompiles the
/// drawing code this has nothing to do with.
#[cold]
#[inline(never)]
pub(crate) fn pan_automated(a: &crate::state::Arrangement, t: crate::state::Target) -> bool {
    const MAX: i32 = engine::studio::PAN_MAX as i32;
    for l in &a.lanes {
        if a.console(l, t).is_some() {
            continue;
        }
        let (envs, pts) = a.automation.engine_track(l, t);
        for e in &envs {
            if e.target == chip::auto::AutoTarget::Pan {
                for p in e.points(&pts) {
                    if chip::auto::quantise(p.value, -MAX, MAX) != 0 {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// `render` with both channels: (interleaved samples, channels). A project
/// with no panned studio track is mono (`tracks::channels`): then this is
/// `render` exactly, one channel.
pub fn render_channels(p: &Project) -> (Vec<f32>, u16) {
    let ch = crate::tracks::channels(&p.arrangement, p.target);
    (song(p, ch, MAX_SECONDS), ch)
}

/// Writes 16-bit PCM, `channels` interleaved.
pub fn write_wav_ch(samples: &[f32], channels: u16, path: &Path) -> Result<(), String> {
    let b = crate::game_export::wav_bytes_ch(samples, SAMPLE_RATE, 16, channels, None);
    let tmp = path.with_extension("wav.tmp");
    std::fs::File::create(&tmp)
        .and_then(|mut f| f.write_all(&b))
        .map_err(|e| format!("Can't write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("Can't save {}: {e}", path.display()))
}

/// Writes 16-bit mono PCM.
pub fn write_wav(samples: &[f32], path: &Path) -> Result<(), String> {
    let data_len = (samples.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + data_len as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&1u16.to_le_bytes()); // mono
    b.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    b.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        let v = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        b.extend_from_slice(&v.to_le_bytes());
    }
    let tmp = path.with_extension("wav.tmp");
    std::fs::File::create(&tmp)
        .and_then(|mut f| f.write_all(&b))
        .map_err(|e| format!("Can't write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("Can't save {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_renders_audio_and_a_valid_header() {
        let mut p = Project::new_legacy();
        p.arrangement = crate::mock::demo_arrangement();
        p.loop_end_ticks = 4 * crate::state::TICKS_PER_BAR;
        let s = render(&p);
        assert!(s.iter().all(|x| x.is_finite()));
        let peak = s.iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!(peak > 0.05, "peak {peak}");
        let dir = std::env::temp_dir().join("cartwave-export-test.wav");
        write_wav(&s[..4800], &dir).unwrap();
        let bytes = std::fs::read(&dir).unwrap();
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(bytes.len(), 44 + 9600);
        let _ = std::fs::remove_file(dir);
    }

    #[test]
    fn an_imported_sample_plays_on_its_dpcm_row() {
        use crate::notes::{Note, NoteFx};
        use crate::state::{Clip, PPQ};
        let tone: Vec<f32> = (0..20_000).map(|i| (i as f32 * 0.03).sin()).collect();
        let (smp, _) = crate::dpcm::convert("tone", &tone, 44_100, chip::samples::USER_ROM).unwrap();
        let mut p = Project::new_empty();
        p.arrangement.samples = vec![None, Some(smp)];
        p.loop_end_ticks = crate::state::TICKS_PER_BAR;
        // A studio DPCM track (Batch 4a: its voices read the same ROM).
        let lane = p.arrangement.insert_track(4, chip::voice::VoiceKind::Dpcm, crate::theme::tokens::Rgba::hex(0xE39A42));
        let row = crate::notes::RowKind::for_lane(4).pitch_of(5); // "User 2"
        let n = Note { id: 1, start: 0, len: PPQ, pitch: row, volume: None, fx: NoteFx::default() };
        p.arrangement.clips.push(std::sync::Arc::new(Clip::new(1, lane, 0, PPQ * 4, "s".into(), vec![n])));
        let out = render(&p);
        let peak = out[..24_000].iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!(peak > 0.02, "peak {peak}");
        // An empty slot stays silent.
        p.arrangement.samples = vec![Some(p.arrangement.samples[1].clone().unwrap())];
        let quiet = render(&p);
        let peak = quiet[..24_000].iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!(peak < 0.02, "empty slot played: {peak}");
    }
}

// ----------------------------------------------------------------------------
// EE2: Export ▸ For a game (batch 6 spec §5.1): the music and its player as
// ca65 source, in a folder of its own.
// ----------------------------------------------------------------------------

/// The player and the files around it (EE1, EE2). Declared here, beside the
/// export that uses it, so the shared `lib.rs` keeps its list.
#[path = "game_code.rs"]
pub mod game_code;
/// The songs, samples and files of a game export (EE2).
#[path = "game_songs.rs"]
pub mod game_songs;

use game_songs::{GameMusic, GameSong, SongFacts};
use vizia::prelude::SignalUpdate;

/// One song to export: its name (its file's) and project.
pub struct GameInput {
    pub name: String,
    pub project: Project,
}

/// A song as the NSF export plays it: its mixdown, song, ticks and loop.
struct Prepared {
    mix: Box<::engine::Mixdown>,
    snap: ::engine::SongSnapshot,
    c: ::engine::console::Compiled,
}

fn prepare(p: &Project) -> Prepared {
    let hw = crate::hw_export::console_only(p);
    let heard = crate::tracks::audible(&hw.arrangement, &hw.mute, &hw.solo);
    let (mut mix, snap) = offline::mixdown(&hw, crate::render::SAMPLE_RATE, &heard, true);
    let start = if crate::nsf::looping(&hw) {
        Start { loop_start: Some(hw.loop_start_ticks as f64), loop_end: Some(crate::nsf::loop_end_of(&hw) as f64), seek: None }
    } else {
        Start { loop_end: Some(crate::NO_LOOP_TICKS), ..Default::default() }
    };
    start.play(&mut mix.player);
    let c = ::engine::console::compile_song(&mix.player, &snap.view(), &crate::nsf::plan(&hw, 0));
    Prepared { mix, snap, c }
}

/// The song data for the build `vrc6` at `base`, with its pointers
/// (`relocs`), or (`relocs` false, the song's own build) as `compile_loop`
/// writes it, for the tests' comparison.
fn compile_prepared(o: &Prepared, base: u16, vrc6: bool, relocs: bool, dmc_map: Option<&[u8; chip::samples::SAMPLE_COUNT]>) -> Result<(Vec<u8>, Vec<chip::engine6502::compile::Reloc>), chip::engine6502::compile::CompileError> {
    use chip::engine6502::compile::{compile_loop, compile_relocatable, Input, Reloc};
    let d = &o.mix.player.driver;
    let song = o.snap.view();
    let inp = Input { song: &song, params: &d.params, mute: d.mute, solo: d.solo, samples: d.samples(), vrc6: d.vrc6 };
    let mut buf = vec![0u8; 0x10000 - base as usize];
    if !relocs {
        let st = compile_loop(&inp, &o.c.ticks, o.c.loop_from, base, &mut buf)?;
        buf.truncate(st.bytes);
        return Ok((buf, Vec::new()));
    }
    let mut rel = vec![Reloc::default(); buf.len() / 2];
    let (st, n) = compile_relocatable(&inp, &o.c.ticks, o.c.loop_from, base, vrc6, dmc_map, &mut buf, &mut rel)?;
    buf.truncate(st.bytes);
    rel.truncate(n);
    Ok((buf, rel))
}

/// For the tests: `p`'s song data at `base`, for the build `vrc6` (`None`:
/// its own), with every pointer listed; or, with `relocs` false, as
/// `compile_loop` writes it for its own build (no holes).
pub fn game_song_data(p: &Project, base: u16, vrc6: Option<bool>, relocs: bool) -> Result<(Vec<u8>, Vec<chip::engine6502::compile::Reloc>), String> {
    let o = prepare(p);
    let v = vrc6.unwrap_or(o.c.engine.vrc6);
    compile_prepared(&o, base, v, relocs, None).map_err(|e| format!("{e:?}"))
}

/// Compiles the songs into one export: the player's build is the VRC6's if
/// any song plays a VRC6 voice (the others are compiled for it too), and
/// each song is checked as an NSF would be (`strict`: "Don't export" when
/// something sounds different). Song 0 first. Never on the audio thread.
pub fn game_music(songs: &[GameInput], strict: bool) -> Result<GameMusic, String> {
    use chip::engine6502::compile::CompileError;
    if songs.is_empty() {
        return Err("No song to export.".into());
    }
    let mut ones = Vec::new();
    for g in songs {
        // The NSF's checks and refusals, said with the song's name.
        crate::hw_export::export(&g.project, crate::hw_export::Target::Nsf, strict, &crate::hw_export::meta_for(&g.name)).map_err(|why| {
            let why = why.replacen("The NSF", "The song", 1);
            if songs.len() > 1 { format!("{}: {why}", g.name) } else { why }
        })?;
        ones.push(prepare(&g.project));
    }
    let vrc6 = ones.iter().any(|o| o.c.engine.vrc6);
    let mut music = GameMusic { vrc6, songs: Vec::new(), samples: Vec::new(), dmc_table: Vec::new(), unmeasured: None };
    // Compiled at $4000 (any address: every pointer is listed and the
    // songs file writes each as a label).
    const BASE: u16 = 0x4000;
    for (g, o) in songs.iter().zip(&ones) {
        let words = |e: CompileError| match e {
            CompileError::TooBig => format!("{}: the song's data is over 48 KB.", g.name),
            CompileError::Unsupported(why) => format!("{}: the NES player can't play {why} yet.", g.name),
        };
        let (data, relocs) = compile_prepared(o, BASE, vrc6, true, None).map_err(words)?;
        // The samples the DMC plays (as the NSF holds them), each once.
        let mut slots = [None; chip::samples::SAMPLE_COUNT];
        if !o.c.sample_ranges.is_empty() {
            let rom = &o.mix.player.synth.rom;
            for (slot, s) in o.mix.player.driver.samples().iter().enumerate().filter(|(_, s)| s.present) {
                let off = s.addr_reg as usize * 64;
                let n = (s.len_reg as usize * 16 + 1).min(chip::dmc::ROM_SIZE - off);
                let bytes = rom[off..off + n].to_vec();
                let k = match music.samples.iter().position(|b| *b == bytes) {
                    Some(k) => k,
                    None => {
                        music.samples.push(bytes);
                        music.samples.len() - 1
                    }
                };
                slots[slot] = Some(k);
            }
        }
        let facts = SongFacts { frames: o.c.ticks.len(), loop_from: o.c.loop_from, avg_cycles: 0, peak_cycles: 0 };
        music.songs.push(GameSong { name: g.name.clone(), data, relocs, samples: slots, facts });
    }
    // Several songs share one DMC sample table (the player reads it at
    // cw_song+H_SAMPLES): an entry per control byte, sample and length,
    // each song's DMC notes compiled again as its entries' numbers.
    if music.several() {
        let samp = chip::engine6502::engine::Header::new(vrc6).samp as usize;
        for (k, (g, o)) in songs.iter().zip(&ones).enumerate() {
            let mut map = [0u8; chip::samples::SAMPLE_COUNT];
            let mut any = false;
            for slot in 0..chip::samples::SAMPLE_COUNT {
                let Some(smp) = music.songs[k].samples[slot] else { continue };
                let d = &music.songs[k].data;
                let key = (d[samp + 3 * slot], smp, d[samp + 3 * slot + 2]);
                let e = match music.dmc_table.iter().position(|x| *x == key) {
                    Some(e) => e,
                    None => {
                        music.dmc_table.push(key);
                        music.dmc_table.len() - 1
                    }
                };
                if e > 85 {
                    return Err(format!("{}: more than 85 sample settings across the songs.", g.name));
                }
                map[slot] = e as u8;
                any = true;
            }
            if any {
                let words = |e: CompileError| format!("{}: {e:?}", g.name);
                let (data, relocs) = compile_prepared(o, BASE, vrc6, true, Some(&map)).map_err(words)?;
                let s = &mut music.songs[k];
                (s.data, s.relocs) = (data, relocs);
            }
        }
    }
    // The CPU per frame, measured by playing each song as a game would
    // (today's layout; when the songs don't fit 32 KB together, unmeasured).
    match game_songs::link(&music, game_songs::GAME_TODAY) {
        Ok(l) => {
            for k in 0..music.songs.len() {
                let frames = music.songs[k].facts.frames;
                if let Ok((_, cycles)) = game_songs::play(&l, k as u8, frames) {
                    let f = &mut music.songs[k].facts;
                    f.peak_cycles = cycles.iter().copied().max().unwrap_or(0);
                    f.avg_cycles = (cycles.iter().map(|&c| c as u64).sum::<u64>() / cycles.len().max(1) as u64) as u32;
                }
            }
        }
        Err(why) => music.unmeasured = Some(why),
    }
    Ok(music)
}

/// The files of a game export, by name, in the order they are written.
pub fn game_files(m: &GameMusic) -> Vec<(&'static str, String)> {
    let player = game_code::player_source(m.vrc6);
    let player_bytes = chip::engine6502::engine::build_for(m.vrc6).code().len();
    vec![
        ("cartwave.inc", game_songs::include_source(m)),
        ("cartwave_player.s", player),
        ("cartwave_songs.s", game_songs::songs_source(m)),
        ("cartwave_samples.s", game_songs::samples_source(m)),
        ("example.cfg", game_songs::example_cfg()),
        ("README.txt", game_songs::readme(m, player_bytes)),
    ]
}

/// Writes the export into `dir` (made if missing): its files' paths.
pub fn write_game(m: &GameMusic, dir: &Path) -> Result<Vec<std::path::PathBuf>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Couldn't make the folder {}: {e}", crate::shown::file_name(dir)))?;
    let mut out = Vec::new();
    for (name, text) in game_files(m) {
        let p = dir.join(name);
        std::fs::write(&p, text).map_err(|e| format!("Couldn't write {name}: {e}"))?;
        out.push(p);
    }
    Ok(out)
}

/// The words the dialog shows after a game export.
pub fn game_result(m: &GameMusic, dir: &Path) -> String {
    let n = m.songs.len();
    let songs = if n == 1 { "one song".to_string() } else { format!("{} songs", crate::views::export_dialog::words(n)) };
    let fit = if m.unmeasured.is_some() { " They don't fit one 32 KB layout together: the README says more." } else { "" };
    format!("Exported {songs} and the player to the folder {}. Its README says how to use them.{fit}", crate::shown::file_name(dir))
}

/// Export… on the For a game card: the songs (this one first, then the
/// ones added in More options), the folder to make, the files.
pub(crate) fn game_go(app: &mut crate::AppState, dlg: &crate::views::export_dialog::ExportDialog, cur: &Path, stem: &str) {
    let say = |app: &mut crate::AppState, msg: String| {
        app.s.export_dlg.update(|d| {
            if let Some(d) = d {
                d.result = crate::shown::without_home(&msg);
            }
        });
    };
    let mut songs = vec![GameInput { name: stem.to_string(), project: app.project() }];
    for path in &dlg.game_songs {
        match crate::file::load(path) {
            Ok(p) => songs.push(GameInput { name: path.file_stem().and_then(|n| n.to_str()).unwrap_or("song").to_string(), project: p }),
            Err(e) => return say(app, format!("Couldn't open {}: {e}", crate::shown::file_name(path))),
        }
    }
    let m = match game_music(&songs, dlg.game_strict) {
        Ok(m) => m,
        Err(why) => return say(app, why),
    };
    let Some(dir) = game_folder(stem, cur) else { return };
    let msg = match write_game(&m, &dir) {
        Ok(_) => game_result(&m, &dir),
        Err(e) => e,
    };
    say(app, msg);
}

/// Where the folder goes: `CARTWAVE_EXPORT_TO` (scripted tests), else the
/// save chooser, for a folder named after the song, in the project's folder.
fn game_folder(stem: &str, cur: &Path) -> Option<std::path::PathBuf> {
    if let Some(p) = crate::dev::var_os("CARTWAVE_EXPORT_TO") {
        return Some(std::path::PathBuf::from(p));
    }
    let mut d = rfd::FileDialog::new().set_title("Export for a game: the folder to make").set_file_name(format!("{stem} for a game"));
    if let Some(dir) = cur.parent().filter(|d| d.is_dir()) {
        d = d.set_directory(dir);
    }
    d.save_file()
}
