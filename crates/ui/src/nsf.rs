//! NSF and NSFe export (phase A spec §5.1, §5.2; ticket T50).
//!
//! The file holds our 6502 engine (`chip::engine6502`) and the song data
//! compiled from the project, and the DPCM samples the song can play, laid
//! out in one image at $8000 (not bankswitched, S-01):
//!
//! - $8000: the engine's code, then the song data (`Engine::song`);
//! - $C000 + 64 A: each DPCM sample at the address the editor plays it from
//!   (the editor's sample ROM is the window $C000-$FFFF, D-02), so the
//!   engine's $4012/$4013 writes are the editor's;
//! - the song data spills around the samples (D-03): a channel's stream
//!   jumps over a sample, a table or an instrument goes after it
//!   (`compile::compile_around`). The image ends after the last sample or
//!   the song data, whichever is later.
//!
//! The song's loop and stop: see [`build`].
//!
//! The format code is written from the NESdev wiki pages
//! [NSF](https://www.nesdev.org/wiki/NSF) and
//! [NSFe](https://www.nesdev.org/wiki/NSFe) (read 2026-12-03).
//!
//! **Warn and Strict** (§5, §3.5): Warn writes what the hardware plays and
//! lists every mark of the checker's report; Strict refuses while any mark
//! remains (Info never counts). The exporter feeds the checker its size
//! (S-01) and the engine's measured CPU per frame (S-03), measured by
//! playing the exported file itself ([`Player`]). A song that doesn't fit
//! 32 KB can't be written in either mode.
//!
//! [`Player`] is a minimal NSF player on our 6502 core: it reads only the
//! file's bytes (header and data), maps the image the way a player does,
//! calls INIT, then PLAY once per frame, and logs the APU and VRC6 writes.
//! It is the proof that the file plays what the editor's driver writes
//! (`tests/nsf_export.rs`) and the CPU measure for S-03.

use chip::cpu6502::{Bus, Cpu};
use chip::engine6502::compile::{compile_around, uses_vrc6, CompileError, FrameTick, Input};
use chip::engine6502::{engine, frame_cycle, is_sound_reg, trace_player, DmcReader};

use crate::checker;
use crate::file::Project;
use crate::offline::{self, Start};

/// The NSF's NTSC play speed: 16,639 µs, the NTSC frame (≈ 60.099 Hz, T-01).
pub const NTSC_SPEED: u16 = 0x40FF;
/// Where the image loads (the engine's ORG).
pub const LOAD: u16 = engine::ORG;
/// The DMC's sample window starts here (D-02).
pub const SAMPLE_BASE: u16 = chip::dmc::ROM_BASE;
/// $8000-$FFFF: the most a file that isn't bankswitched can hold (S-01).
pub const CAPACITY: usize = 0x8000;
/// The NSF header's size.
pub const HEADER: usize = 0x80;
/// Expansion flags: bit 0, the VRC6.
pub const EXP_VRC6: u8 = 0x01;
/// Seconds of release tail compiled after the song's end.
const TAIL_SECONDS: f64 = 1.0;
/// The longest song compiled (as the WAV export's limit).
const MAX_SECONDS: f64 = crate::export::MAX_SECONDS;

/// The file's text fields: the project's name and author.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Meta {
    pub title: String,
    pub artist: String,
    pub copyright: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Nsf,
    Nsfe,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Export what the hardware plays and list every mark.
    Warn,
    /// Refuse while any mark remains.
    Strict,
}

/// The laid-out image and what the file's header says about it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Image {
    pub load: u16,
    pub init: u16,
    pub play: u16,
    pub vrc6: bool,
    /// The bytes from `load`.
    pub data: Vec<u8>,
    /// Engine code + song data in bytes, from $8000; the song data may
    /// spill around the samples (D-03), so it may end past them.
    pub code: usize,
    /// The samples' address ranges `[start, end)` (D-02: each on a 64-byte
    /// boundary from $C000), in order; the song data goes around them.
    pub sample_ranges: Vec<(u16, u16)>,
    /// Where the song data ends, from $8000 (holes included).
    pub code_end: usize,
    /// The samples' span from $C000 (0: the DMC plays nothing).
    pub samples: usize,
    /// The first sample's offset from $C000 (0 without samples).
    pub first_sample: usize,
    /// The song's length in milliseconds: one pass without the tail, or,
    /// when it loops, the intro and two passes of the loop (the NSFe's `time`).
    pub length_ms: u32,
    /// The file loops (the NSFe fades out after `length_ms`; otherwise it
    /// stops by itself).
    pub looping: bool,
}

/// The compiled song and the editor's reference.
pub struct Built {
    pub image: Image,
    /// Frames compiled (one per NTSC frame tick).
    pub frames: usize,
    /// The editor's driver: APU (and VRC6, for a VRC6 build) writes per
    /// frame, in order; frame 0 includes the power-up writes.
    pub driver: Vec<Vec<(u16, u8)>>,
    /// Bytes over $8000-$FFFF (S-01); 0: it fits, and `image.data` holds it.
    pub over: usize,
    /// The loop: after the last compiled frame the file plays on as from
    /// this frame (the loop's second pass). `None`: it plays once and stops.
    pub loop_from: Option<usize>,
    /// The project's loop is on but the file can't loop exactly (why): it
    /// plays once and stops.
    pub loop_refused: Option<&'static str>,
}

/// Why an export didn't happen.
#[derive(Clone, Debug, PartialEq)]
pub enum Refused {
    /// The engine can't play something the song uses yet (T47b, T48b).
    Unsupported(&'static str),
    /// Engine, song and samples don't fit $8000-$FFFF (S-01): bytes over,
    /// and the checker's report with its size mark. Refused in either mode:
    /// there is no file to write.
    TooBig { over: usize, report: checker::Report },
    /// Strict: the checker's blocking marks (`Report::blocking`: too busy
    /// never blocks).
    Marks(Vec<checker::Finding>),
    /// The exported file didn't play on our core (a bug in the engine or here).
    Player(String),
}

/// A written export.
#[derive(Clone, Debug, PartialEq)]
pub struct Exported {
    pub bytes: Vec<u8>,
    /// The checker's report the export was made against (with S-01, S-03).
    pub report: checker::Report,
    /// Warn: the marks the file doesn't play as the editor does.
    pub marks: Vec<checker::Finding>,
    /// The engine's CPU per frame: PLAY on every frame (and, for the ROM,
    /// the shell's NMI around it); INIT isn't in it (SN9).
    pub cpu: checker::CpuProfile,
    /// INIT's cycles: it runs once, before the first frame (an NSF player
    /// calls it before PLAY; the ROM's reset code before the frame
    /// interrupt), so it isn't under the per-frame limit. Shown on its own.
    pub init_cycles: u32,
}

// ----------------------------------------------------------------------------
// Building the image
// ----------------------------------------------------------------------------

fn compile_error(e: CompileError) -> Refused {
    match e {
        CompileError::Unsupported(w) => Refused::Unsupported(w),
        // Song data over 64 KB: at least that much over.
        CompileError::TooBig => Refused::TooBig { over: 0xFFFF - CAPACITY, report: checker::Report::default() },
    }
}

/// The writes compared: the APU's, and the VRC6's for a VRC6 build (the
/// driver writes $9003 at power-up either way; a 2A03 file has no VRC6).
pub fn sound_writes(w: &[(u16, u8)], vrc6: bool) -> Vec<(u16, u8)> {
    w.iter().filter(|x| if vrc6 { is_sound_reg(x.0) } else { (0x4000..=0x4017).contains(&x.0) }).copied().collect()
}

/// The editor's playback for the export: with the loop on, the whole song,
/// then from its end back to the loop's start ([`loop_end_of`]); else one
/// pass past the end without wrapping (the tails ring out).
fn start_for(p: &Project) -> Start {
    if looping(p) {
        Start { loop_start: Some(p.loop_start_ticks as f64), loop_end: Some(loop_end_of(p) as f64), seek: None }
    } else {
        Start { loop_end: Some(crate::NO_LOOP_TICKS), ..Default::default() }
    }
}

/// The project's loop is on (and not empty): the export loops.
pub fn looping(p: &Project) -> bool {
    p.loop_on && p.loop_start_ticks < p.loop_end_ticks
}

/// Where a looping file jumps back to the loop's start (the owner's
/// d-2026-12-10-7): the song's end (`export::song_end_ticks`, the end of
/// its last clip), so the whole song plays once; the brace's end when it
/// reaches past the song (the brace makes the song longer).
pub fn loop_end_of(p: &Project) -> u32 {
    p.loop_end_ticks.max(crate::export::song_end_ticks(p))
}

/// The frame ticks the export compiles (before a loop's second wrap cuts
/// them) and the song's length in milliseconds (see [`build`]). Looping, the
/// file plays the whole song, then from its end back to the loop's start
/// ([`loop_end_of`], EX2). With the loop off, the whole song: to the end of
/// its last clip (MS1), not the brace's end.
fn frames_of(p: &Project) -> (usize, u32) {
    frames_to(p, if looping(p) { loop_end_of(p) } else { crate::export::song_end_ticks(p) })
}

/// [`frames_of`] for a first pass that ends at `end` (looping: where the
/// player wraps to the loop's start).
fn frames_to(p: &Project, end: u32) -> (usize, u32) {
    let seconds = crate::tempo::seconds(p, end as f64);
    let fps = chip::tables::FRAME_HZ_NTSC;
    let max = (MAX_SECONDS * fps) as usize;
    let (frames, length_ms) = if looping(p) {
        let lp = seconds - crate::tempo::seconds(p, p.loop_start_ticks as f64);
        // Past the second wrap (found by the compile), a few frames to spare.
        (((seconds + lp) * fps) as usize + 4, ((seconds + lp) * 1000.0).round() as u32)
    } else {
        ((((seconds + TAIL_SECONDS).min(MAX_SECONDS)) * fps) as usize, (seconds * 1000.0).round() as u32)
    };
    (frames.min(max), length_ms)
}

/// How the export compiles `p` (`engine::console::compile_song`), keeping
/// `reserve` bytes free at the top. The editor's engine compiles by the
/// same plan ([`editor_plan`]: only its frame count differs, and a compile
/// is cut at its second wrap), so where it plays the song as the export
/// does, it plays the file's bytes at the file's addresses.
pub fn plan(p: &Project, reserve: usize) -> ::engine::console::Plan {
    ::engine::console::Plan { frames: frames_of(p).0, looping: looping(p), stop_at: None, reserve }
}

/// [`plan`] for the editor's renders (`offline::console_engine`), which wrap
/// at the brace's end when they loop (a WAV's Loop range): the frames to the
/// brace's second wrap, as before EX2, so a render that doesn't wrap (Whole
/// song with the loop on) compiles no more than it did and sounds the same.
/// The render's own length is added by the caller.
pub fn editor_plan(p: &Project, reserve: usize) -> ::engine::console::Plan {
    let end = if looping(p) { p.loop_end_ticks } else { crate::export::song_end_ticks(p) };
    ::engine::console::Plan { frames: frames_to(p, end).0, ..plan(p, reserve) }
}

/// The editor's driver over `frames` frame ticks as the export plays the
/// song ([`start_for`]): the ticks and each frame's sound writes.
/// What [`trace`] returns: the mixdown (its driver as it ended), the song,
/// the frame ticks and each frame's writes.
type Traced = (Box<::engine::Mixdown>, ::engine::SongSnapshot, Vec<FrameTick>, Vec<Vec<(u16, u8)>>);

fn trace(p: &Project, frames: usize) -> Traced {
    let (mut m, snap) = mixdown(p);
    let song = snap.view();
    let mut ticks: Vec<FrameTick> = Vec::with_capacity(frames);
    let mut traced: Vec<Vec<(u16, u8)>> = Vec::with_capacity(frames);
    trace_player(&mut m.player, &song, frames, |t, w| {
        ticks.push(*t);
        traced.push(w.to_vec());
    });
    (m, snap, ticks, traced)
}

/// The export's mixdown, started as the export plays the song.
fn mixdown(p: &Project) -> (Box<::engine::Mixdown>, ::engine::SongSnapshot) {
    let heard = crate::tracks::audible(&p.arrangement, &p.mute, &p.solo);
    let (mut m, snap) = offline::mixdown(p, crate::render::SAMPLE_RATE, &heard, true);
    start_for(p).play(&mut m.player);
    (m, snap)
}

/// The editor's sound writes per frame, as [`Built::driver`] holds them,
/// for any number of frames (past the compiled ones: what the editor plays
/// after the file's end or loop).
pub fn trace_driver(p: &Project, frames: usize) -> Vec<Vec<(u16, u8)>> {
    let (m, snap, _, traced) = trace(p, frames);
    let d = &m.player.driver;
    let song = snap.view();
    let inp = Input { song: &song, params: &d.params, mute: d.mute, solo: d.solo, samples: d.samples(), vrc6: d.vrc6 };
    let vrc6 = uses_vrc6(&inp);
    traced.iter().map(|w| sound_writes(w, vrc6)).collect()
}

/// Compiles `p` and lays out the image (no checker, no file yet).
///
/// **Loop and stop.** With the project's loop on, the compiled frames are
/// the intro and two passes of the loop, and each channel's stream ends in
/// a loop to the second pass's first frame (`compile_loop`): the file plays
/// the editor's first two passes frame for frame, then the second again and
/// again. The second pass, not the first, because the first pass's start
/// follows the intro (or the song's start) and the second's follows the
/// loop's end, as every later pass does. When a channel's state at the end
/// differs from the loop's start (a note held across the loop point), the
/// loop can't be exact: the file plays once and stops, and `loop_refused`
/// says why. With the loop off, the song plays once, its tails ring out
/// ([`TAIL_SECONDS`]) and every stream ends: the file writes nothing more.
///
/// The compilation is `engine::console::compile_song`'s, by [`plan`]: the
/// one the editor's engine plays (T52b).
pub fn build(p: &Project) -> Result<Built, Refused> {
    build_with(p, 0)
}

/// [`build`], keeping the last `reserve` bytes below $10000 free of song
/// data (a ROM's player shell and vectors), unless a sample is there.
pub fn build_with(p: &Project, reserve: usize) -> Result<Built, Refused> {
    let length_ms = frames_of(p).1;
    let (m, snap) = mixdown(p);
    let song = snap.view();
    let c = ::engine::console::compile_song(&m.player, &song, &plan(p, reserve));
    if c.loop_too_long {
        return Err(Refused::Unsupported("a loop longer than the export's limit"));
    }
    let frames = c.ticks.len();
    let vrc6 = c.engine.vrc6;
    let eng = &c.engine;
    let code_len = (eng.song - LOAD) as usize;
    let merged = &c.sample_ranges;
    let sample_bytes: usize = merged.iter().map(|&(a, b)| (b - a) as usize + 1).sum();
    let (samples, first_sample) = match (merged.first(), merged.last()) {
        (Some(f), Some(l)) => ((l.1 - SAMPLE_BASE) as usize + 1, (f.0 - SAMPLE_BASE) as usize),
        _ => (0, 0),
    };
    let driver = c.writes.iter().map(|w| sound_writes(w, vrc6)).collect();
    let (loop_from, loop_refused) = (c.loop_from, c.loop_refused);
    let looping = loop_from.is_some();
    let mut image = Image { load: LOAD, init: eng.init, play: eng.play, vrc6, data: Vec::new(), code: 0, sample_ranges: holes_of(merged), code_end: 0, samples, first_sample, length_ms, looping };
    let (stats, tail) = match c.data {
        Ok(x) => x,
        Err(CompileError::TooBig) => {
            // Over: the data measured with 64 KB of room and no holes (its
            // size doesn't depend on its address: pointers are two bytes);
            // the bytes over are at least engine + song + samples - 32 KB
            // (and 1 when only the gaps between samples are too small).
            let d = &m.player.driver;
            let inp = Input { song: &song, params: &d.params, mute: d.mute, solo: d.solo, samples: d.samples(), vrc6: d.vrc6 };
            let st = compile_around(&inp, &c.ticks, loop_from, 0, &[], &mut vec![0u8; 0xFFFF]).map_err(compile_error)?;
            image.code = code_len + st.bytes;
            let over = layout_over(image.code + reserve, sample_bytes).max(1);
            return Ok(Built { image, frames, driver, over, loop_from, loop_refused });
        }
        Err(e) => return Err(compile_error(e)),
    };
    // Engine + song bytes without the holes inside the data's extent.
    let code_end = code_len + stats.bytes;
    let in_holes: usize = c.holes.iter().map(|&(a, b)| {
        let (a, b) = ((a - LOAD) as usize, (b - LOAD) as usize);
        b.min(code_end).saturating_sub(a.max(code_len))
    }).sum();
    image.code = code_end - in_holes;
    image.code_end = code_end;
    let mut data = Vec::with_capacity(code_len + tail.len());
    data.extend_from_slice(eng.code());
    data.extend_from_slice(&tail);
    image.data = data;
    Ok(Built { image, frames, driver, over: 0, loop_from, loop_refused })
}

/// `[start, end)` ranges from inclusive ones, saturating at $FFFF.
fn holes_of(r: &[(u16, u16)]) -> Vec<(u16, u16)> {
    r.iter().map(|&(a, b)| (a, b.saturating_add(1))).collect()
}

/// Bytes over $8000-$FFFF (S-01, D-03): engine + song (`code`) and the
/// samples (`sample_bytes`) share the 32 KB, the song data spilling around
/// the samples. 0: they fit (the compiler then places the data exactly; a
/// gap between samples too small for a table can cost a few bytes more).
pub fn layout_over(code: usize, sample_bytes: usize) -> usize {
    (code + sample_bytes).saturating_sub(CAPACITY)
}

// ----------------------------------------------------------------------------
// The formats
// ----------------------------------------------------------------------------

/// A text field: ASCII (anything else becomes '?'), truncated to leave the
/// terminating zero, zero-padded to `n` bytes.
fn text_field(s: &str, n: usize) -> Vec<u8> {
    let mut v: Vec<u8> = s.chars().map(|c| if c.is_ascii() && !c.is_ascii_control() { c as u8 } else { b'?' }).take(n - 1).collect();
    v.resize(n, 0);
    v
}

/// The NSF (v1): the 128-byte header, then the image.
pub fn write_nsf(img: &Image, meta: &Meta) -> Vec<u8> {
    let mut h = Vec::with_capacity(HEADER + img.data.len());
    h.extend_from_slice(b"NESM\x1A");
    h.push(1); // version
    h.push(1); // total songs
    h.push(1); // starting song (1-based)
    h.extend_from_slice(&img.load.to_le_bytes());
    h.extend_from_slice(&img.init.to_le_bytes());
    h.extend_from_slice(&img.play.to_le_bytes());
    h.extend_from_slice(&text_field(&meta.title, 32));
    h.extend_from_slice(&text_field(&meta.artist, 32));
    h.extend_from_slice(&text_field(&meta.copyright, 32));
    h.extend_from_slice(&NTSC_SPEED.to_le_bytes());
    h.extend_from_slice(&[0; 8]); // bankswitch: none
    h.extend_from_slice(&[0, 0]); // PAL speed: NTSC only
    h.push(0); // PAL/NTSC: NTSC
    h.push(if img.vrc6 { EXP_VRC6 } else { 0 });
    h.push(0); // reserved (NSF2)
    h.extend_from_slice(&[0, 0, 0]); // data length: 0, to the end of file (v1)
    debug_assert_eq!(h.len(), HEADER);
    h.extend_from_slice(&img.data);
    h
}

fn chunk(out: &mut Vec<u8>, id: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(id);
    out.extend_from_slice(data);
}

/// A null-terminated UTF-8 string (an inner zero would end it early: dropped).
fn cstr(out: &mut Vec<u8>, s: &str) {
    out.extend(s.bytes().filter(|&b| b != 0));
    out.push(0);
}

/// Fade after the song's end in the NSFe `fade` chunk (ms).
pub const FADE_MS: i32 = 1000;

/// The NSFe: INFO, DATA, then auth, tlbl, time, fade, and NEND. No RATE
/// chunk: its ID is upper case (required), so a player that doesn't know
/// it would refuse the file, and the default NTSC rate is the frame's.
pub fn write_nsfe(img: &Image, meta: &Meta) -> Vec<u8> {
    let mut f = Vec::with_capacity(img.data.len() + 128);
    f.extend_from_slice(b"NSFE");
    let mut info = Vec::with_capacity(10);
    info.extend_from_slice(&img.load.to_le_bytes());
    info.extend_from_slice(&img.init.to_le_bytes());
    info.extend_from_slice(&img.play.to_le_bytes());
    info.push(0); // NTSC
    info.push(if img.vrc6 { EXP_VRC6 } else { 0 });
    info.push(1); // total songs
    info.push(0); // starting song (0-based)
    chunk(&mut f, b"INFO", &info);
    chunk(&mut f, b"DATA", &img.data);
    let mut auth = Vec::new();
    cstr(&mut auth, &meta.title);
    cstr(&mut auth, &meta.artist);
    cstr(&mut auth, &meta.copyright);
    cstr(&mut auth, ""); // ripper: nothing was ripped
    chunk(&mut f, b"auth", &auth);
    let mut tlbl = Vec::new();
    cstr(&mut tlbl, &meta.title);
    chunk(&mut f, b"tlbl", &tlbl);
    chunk(&mut f, b"time", &(img.length_ms.min(i32::MAX as u32) as i32).to_le_bytes());
    // A looping file fades out after `time`; one that stops needs none.
    chunk(&mut f, b"fade", &(if img.looping { FADE_MS } else { 0 }).to_le_bytes());
    chunk(&mut f, b"NEND", &[]);
    f
}

// ----------------------------------------------------------------------------
// Warn and Strict
// ----------------------------------------------------------------------------

/// The checker's size numbers for this image (S-01, D-03): engine + song
/// bytes and the samples' bytes, which share $8000-$FFFF (the song data
/// spills around the samples), so the checker's "code + samples over
/// 32 KB" is [`layout_over`].
pub fn export_size(img: &Image) -> checker::ExportSize {
    checker::ExportSize { kind: checker::ExportKind::Nsf, code: img.code as u32, samples: img.sample_bytes() as u32 }
}

impl Image {
    /// The bytes the samples take.
    pub fn sample_bytes(&self) -> usize {
        self.sample_ranges.iter().map(|&(a, b)| (b - a) as usize).sum()
    }
}

/// Exports `p`: builds the image, plays the file on our core for the CPU
/// profile, fills `song` (the checker's view of the project) with the
/// size and the profile, checks it, and writes the file in `mode`.
pub fn export(p: &Project, meta: &Meta, format: Format, mode: Mode, mut song: checker::Song) -> Result<Exported, Refused> {
    let built = build(p)?;
    song.export = Some(export_size(&built.image));
    if built.over > 0 {
        return Err(Refused::TooBig { over: built.over, report: checker::check(&song) });
    }
    let nsf = write_nsf(&built.image, meta);
    let mut player = Player::load(&nsf).map_err(Refused::Player)?;
    let mut cycles = Vec::with_capacity(built.frames);
    // INIT runs once, before the first frame: kept apart from the per-frame profile (SN9).
    let init_cycles = player.init().map_err(Refused::Player)?;
    for _ in 0..built.frames {
        cycles.push(player.play().map_err(Refused::Player)?);
    }
    let cpu = checker::CpuProfile { cycles_per_frame: cycles };
    song.cpu = Some(cpu.clone());
    let report = checker::check(&song);
    let marks: Vec<checker::Finding> = report.marks().cloned().collect();
    if mode == Mode::Strict && report.strict_refuses() {
        return Err(Refused::Marks(report.blocking().cloned().collect()));
    }
    let bytes = match format {
        Format::Nsf => nsf,
        Format::Nsfe => write_nsfe(&built.image, meta),
    };
    Ok(Exported { bytes, report, marks, cpu, init_cycles })
}

// ----------------------------------------------------------------------------
// A minimal NSF player on our 6502 core
// ----------------------------------------------------------------------------

/// Where the player's caller stub lives ($6000-$7FFF is the NSF's RAM).
const STUB: u16 = 0x5000;
const MAX_CALL_CYCLES: u64 = 200_000;

struct Console {
    ram: [u8; 0x800],
    wram: Box<[u8; 0x2000]>,
    rom: Box<[u8; 0x8000]>,
    stub: [u8; 6],
    vrc6: bool,
    log: Vec<(u16, u8)>,
    /// Each logged write's CPU cycle.
    at: Vec<u64>,
    /// A write the file must never make: ROM (other than the VRC6's
    /// registers in a VRC6 file), or anywhere unmapped.
    stray: Option<(u16, u8)>,
    /// The DMC's sample reader: its fetches halt the CPU (D-05, S-03).
    dmc: DmcReader,
}

impl Bus for Console {
    fn read(&mut self, addr: u16, _cycle: u64) -> u8 {
        match addr {
            0x0000..=0x1FFF => self.ram[addr as usize & 0x7FF],
            STUB..=0x5005 => self.stub[(addr - STUB) as usize],
            0x6000..=0x7FFF => self.wram[addr as usize - 0x6000],
            0x8000..=0xFFFF => self.rom[addr as usize - 0x8000],
            _ => 0,
        }
    }

    fn write(&mut self, addr: u16, v: u8, cycle: u64) {
        match addr {
            0x0000..=0x1FFF => self.ram[addr as usize & 0x7FF] = v,
            0x6000..=0x7FFF => self.wram[addr as usize - 0x6000] = v,
            0x4000..=0x4017 => {
                if matches!(addr, 0x4010..=0x4013 | 0x4015) {
                    self.dmc.write(addr, v, cycle);
                }
                self.log.push((addr, v));
                self.at.push(cycle);
            }
            0x9000..=0x9003 | 0xA000..=0xA002 | 0xB000..=0xB002 if self.vrc6 => {
                self.log.push((addr, v));
                self.at.push(cycle);
            }
            _ => {
                if self.stray.is_none() {
                    self.stray = Some((addr, v));
                }
            }
        }
    }

    fn dmc_dma(&mut self, cycle: u64) -> Option<u16> {
        self.dmc.wants(cycle)
    }

    fn dmc_dma_fill(&mut self, _v: u8, _cycle: u64) {
        self.dmc.fetched();
    }
}

/// An NSF loaded from its bytes, as a player loads it.
pub struct Player {
    cpu: Cpu,
    bus: Console,
    pub init_addr: u16,
    pub play_addr: u16,
    pub speed: u16,
    /// The next PLAY's frame: it starts at that frame's cycle.
    frame: usize,
    /// The last call's DMC stall cycles.
    stall: u32,
}

impl Player {
    /// Reads the header and maps the data at the load address (not
    /// bankswitched: the only kind we write).
    pub fn load(file: &[u8]) -> Result<Self, String> {
        if file.len() < HEADER || &file[..5] != b"NESM\x1A" {
            return Err("not an NSF".into());
        }
        let w = |i: usize| u16::from_le_bytes([file[i], file[i + 1]]);
        let (load, init, play) = (w(0x08), w(0x0A), w(0x0C));
        if file[0x70..0x78].iter().any(|&b| b != 0) {
            return Err("bankswitched".into());
        }
        if load < 0x8000 {
            return Err(format!("load address ${load:04X}"));
        }
        let data = &file[HEADER..];
        let at = (load - 0x8000) as usize;
        if at + data.len() > 0x8000 {
            return Err("data past $FFFF".into());
        }
        let mut rom = Box::new([0u8; 0x8000]);
        rom[at..at + data.len()].copy_from_slice(data);
        let bus = Console { ram: [0; 0x800], wram: Box::new([0; 0x2000]), rom, stub: [0; 6], vrc6: file[0x7B] & EXP_VRC6 != 0, log: Vec::new(), at: Vec::new(), stray: None, dmc: DmcReader::new() };
        let mut cpu = Cpu::new();
        cpu.s = 0xFD;
        Ok(Self { cpu, bus, init_addr: init, play_addr: play, speed: w(0x6E), frame: 0, stall: 0 })
    }

    fn call(&mut self, addr: u16, a: u8, x: u8) -> Result<u32, String> {
        // JSR addr; JMP * (the return lands on the JMP).
        self.bus.stub = [0x20, addr as u8, (addr >> 8) as u8, 0x4C, 0x03, (STUB >> 8) as u8];
        self.bus.log.clear();
        self.bus.at.clear();
        self.cpu.pc = STUB;
        self.cpu.a = a;
        self.cpu.x = x;
        self.cpu.y = 0;
        let start = self.cpu.cycle;
        let dma = self.cpu.dma_cycles;
        loop {
            self.cpu.step(&mut self.bus).map_err(|e| format!("{e:?}"))?;
            self.stall = (self.cpu.dma_cycles - dma) as u32;
            if let Some((a, v)) = self.bus.stray {
                return Err(format!("wrote ${v:02X} to ${a:04X}"));
            }
            if self.cpu.pc == STUB + 3 {
                return Ok((self.cpu.cycle - start) as u32);
            }
            if self.cpu.cycle - start > MAX_CALL_CYCLES {
                return Err(format!("${addr:04X} didn't return"));
            }
        }
    }

    /// INIT with song 0 (A) and NTSC (X = 0), Y = 0. The player's own
    /// reset (RAM cleared, $4000-$4013 = 0, $4015 = 0 then $0F, $4017 =
    /// $40) is the console's state at load here: those writes aren't the
    /// file's, so they aren't logged. Returns INIT's cycles; its writes are in [`Player::writes`].
    pub fn init(&mut self) -> Result<u32, String> {
        let init = self.init_addr;
        self.call(init, 0, 0)
    }

    /// One frame's PLAY, at its frame's cycle (the CPU idles until then,
    /// while the DMC fetches what it needs: those halts aren't PLAY's): its
    /// cycles, DMC stalls included (D-05); its writes are in
    /// [`Player::writes`], its stalls in [`Player::stall`].
    pub fn play(&mut self) -> Result<u32, String> {
        let at = frame_cycle(self.frame);
        if at > self.cpu.cycle {
            self.bus.dmc.idle(self.cpu.cycle, at);
            self.cpu.cycle = at;
        }
        self.frame += 1;
        let play = self.play_addr;
        self.call(play, 0, 0)
    }

    /// Of the last call's cycles, those the DMC's fetches halted the CPU.
    pub fn stall(&self) -> u32 {
        self.stall
    }

    /// The last call's APU (and VRC6) writes, in order.
    pub fn writes(&self) -> &[(u16, u8)] {
        &self.bus.log
    }

    /// The CPU cycle of each of [`Player::writes`] (frame `k`'s PLAY starts
    /// at `frame_cycle(k)`, INIT at 0).
    pub fn write_cycles(&self) -> &[u64] {
        &self.bus.at
    }

    /// Whether the file says it plays the VRC6 (its expansion flags).
    pub fn vrc6(&self) -> bool {
        self.bus.vrc6
    }

    /// A byte as the CPU sees it (for the sample checks).
    pub fn peek(&mut self, addr: u16) -> u8 {
        self.bus.read(addr, 0)
    }
}

/// Plays `queue`'s writes made before CPU cycle `end`, each at its cycle.
fn play_queued(synth: &mut chip::synth::Synth, queue: &mut std::collections::VecDeque<(u64, u16, u8)>, end: u64) {
    while let Some(&(at, a, v)) = queue.front() {
        if at >= end {
            break;
        }
        synth.run_until(at);
        synth.write(a, v);
        queue.pop_front();
    }
}

/// What [`render`] heard: the samples, and each frame's writes as (CPU
/// cycles after the frame tick, register, value), INIT's in frame 0.
pub struct Rendered {
    pub samples: Vec<f32>,
    pub frames: Vec<Vec<(u32, u16, u8)>>,
}

/// The file played on our console (phase A spec §7, part 1): the NSF's
/// bytes loaded by [`Player`], INIT and then PLAY at every frame tick
/// (frame `k`'s at CPU cycle `frame_cycle(k)`, the editor's tick times),
/// each register write handed to `synth` at the cycle the 6502 makes it,
/// as the editor's player plays its engine's writes (`chip::player`), and
/// `samples` samples rendered in blocks of `block`. `synth` is the console
/// as the listener sets it up (sample rate, output filter); the file sets
/// the rest: the VRC6 from its expansion flags, and the DMC's sample window
/// ($C000-$FFFF) from its data.
pub fn render(file: &[u8], synth: &mut chip::synth::Synth, samples: usize, block: usize) -> Result<Rendered, String> {
    let mut pl = Player::load(file)?;
    synth.set_vrc6(pl.vrc6());
    for (i, b) in synth.rom.iter_mut().enumerate() {
        *b = pl.peek(SAMPLE_BASE + i as u16);
    }
    let mut out = vec![0f32; samples];
    let mut frames: Vec<Vec<(u32, u16, u8)>> = Vec::new();
    // Writes not yet played: (cycle, register, value), in order.
    let mut queue: std::collections::VecDeque<(u64, u16, u8)> = Default::default();
    for blk in out.chunks_mut(block.max(1)) {
        for chunk in blk.chunks_mut(chip::blep::MAX_FRAMES) {
            let end = synth.cycle_for_samples(chunk.len());
            loop {
                let k = frames.len();
                let t = frame_cycle(k);
                if t >= end {
                    break;
                }
                play_queued(synth, &mut queue, t);
                synth.run_until(t);
                let mut w = Vec::new();
                if k == 0 {
                    pl.init()?;
                    w.extend(pl.write_cycles().iter().zip(pl.writes()).map(|(&c, &(a, v))| (c, a, v)));
                }
                pl.play()?;
                w.extend(pl.write_cycles().iter().zip(pl.writes()).map(|(&c, &(a, v))| (c, a, v)));
                frames.push(w.iter().map(|&(c, a, v)| ((c - t) as u32, a, v)).collect());
                queue.extend(w);
            }
            play_queued(synth, &mut queue, end);
            synth.render(chunk);
        }
    }
    Ok(Rendered { samples: out, frames })
}

#[cfg(test)]
mod tests;
