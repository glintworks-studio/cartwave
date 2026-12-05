//! NSF and NSFe export (phase A spec §5.1, §5.2; ticket T50).
//!
//! The file holds our 6502 engine (`chip::engine6502`) and the song data
//! compiled from the project, and the DPCM samples the song can play, laid
//! out in one image at $8000 (not bankswitched, S-01):
//!
//! - $8000: the engine's code, then the song data (`Engine::song`);
//! - $C000 + 64 A: each DPCM sample at the address the editor plays it from
//!   (the editor's sample ROM is the window $C000-$FFFF, D-02), so the
//!   engine's $4012/$4013 writes are the editor's. The image ends after the
//!   last sample (or after the song data when the DMC plays nothing).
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
use chip::engine6502::compile::{compile, uses_vrc6, CompileError, FrameTick, Input};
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub load: u16,
    pub init: u16,
    pub play: u16,
    pub vrc6: bool,
    /// The bytes from `load`.
    pub data: Vec<u8>,
    /// Engine code + song data, from $8000.
    pub code: usize,
    /// The samples' span from $C000 (0: the DMC plays nothing).
    pub samples: usize,
    /// The first sample's offset from $C000 (0 without samples).
    pub first_sample: usize,
    /// The song's length in milliseconds (one pass, without the tail).
    pub length_ms: u32,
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
    /// Strict: the checker's marks.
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

/// Compiles `p` and lays out the image (no checker, no file yet).
pub fn build(p: &Project) -> Result<Built, Refused> {
    let heard = crate::tracks::audible(&p.arrangement, &p.mute, &p.solo);
    let (mut m, snap) = offline::mixdown(p, crate::render::SAMPLE_RATE, &heard, true);
    let seconds = crate::tempo::seconds(p, p.loop_end_ticks as f64);
    let frames = (((seconds + TAIL_SECONDS).min(MAX_SECONDS)) * chip::tables::FRAME_HZ_NTSC) as usize;
    // One pass: past the end without wrapping (the loop event is T47b).
    Start { loop_end: Some(crate::NO_LOOP_TICKS), ..Default::default() }.play(&mut m.player);
    let song = snap.view();
    let mut ticks: Vec<FrameTick> = Vec::with_capacity(frames);
    let mut traced: Vec<Vec<(u16, u8)>> = Vec::with_capacity(frames);
    trace_player(&mut m.player, &song, frames, |t, w| {
        ticks.push(*t);
        traced.push(w.to_vec());
    });
    let d = &m.player.driver;
    let inp = Input { song: &song, params: &d.params, mute: d.mute, solo: d.solo, samples: d.samples(), vrc6: d.vrc6 };
    let vrc6 = uses_vrc6(&inp);
    let eng = engine::build_for(vrc6);
    let code_len = (eng.song - LOAD) as usize;
    // The song data's room: up to $FFFF (the compiler's addresses are 16-bit).
    let mut buf = vec![0u8; CAPACITY - code_len];
    let stats = match compile(&inp, &ticks, eng.song, &mut buf) {
        // Over: measured again at base 0 with 64 KB of room (the data's size
        // doesn't depend on its address: pointers are two bytes), so the
        // bytes over are exact; this pass's data is never written.
        Err(CompileError::TooBig) => compile(&inp, &ticks, 0, &mut vec![0u8; 0xFFFF]).map_err(compile_error)?,
        r => r.map_err(compile_error)?,
    };
    let code = code_len + stats.bytes;

    // The samples the DMC can play: every present one when the DMC lane
    // is heard and has notes (the song's sample table names them all).
    let dmc = chip::driver::LANE_DMC;
    let dmc_plays = !song.lanes[dmc].is_empty() && heard_lane(d.mute, d.solo, dmc);
    let mut lo = usize::MAX;
    let mut hi = 0usize;
    if dmc_plays {
        for s in d.samples().iter().filter(|s| s.present) {
            let at = s.addr_reg as usize * 64;
            lo = lo.min(at);
            hi = hi.max(at + s.len_reg as usize * 16 + 1);
        }
    }
    let samples = hi;
    let base = (SAMPLE_BASE - LOAD) as usize;
    let end = if samples > 0 { base + samples } else { code };
    let first_sample = if samples > 0 { lo } else { 0 };
    let over = layout_over(code, samples, first_sample);
    let driver = traced.iter().map(|w| sound_writes(w, vrc6)).collect();
    let length_ms = (seconds * 1000.0).round() as u32;
    if over > 0 {
        let image = Image { load: LOAD, init: eng.init, play: eng.play, vrc6, data: Vec::new(), code, samples, first_sample, length_ms };
        return Ok(Built { image, frames, driver, over });
    }
    let mut data = vec![0u8; end];
    data[..code_len].copy_from_slice(eng.code());
    data[code_len..code].copy_from_slice(&buf[..stats.bytes]);
    if samples > 0 {
        let rom = &m.player.synth.rom;
        for s in d.samples().iter().filter(|s| s.present) {
            let at = s.addr_reg as usize * 64;
            let n = s.len_reg as usize * 16 + 1;
            data[base + at..base + at + n].copy_from_slice(&rom[at..at + n]);
        }
    }
    let image = Image { load: LOAD, init: eng.init, play: eng.play, vrc6, data, code, samples, first_sample, length_ms };
    Ok(Built { image, frames, driver, over: 0 })
}

/// Bytes over the layout (S-01, D-03): engine + song from $8000 must end
/// before the first sample (`first`, its offset from $C000) when there are
/// samples (`samples`: their span from $C000), and everything inside
/// $8000-$FFFF. 0: it fits.
pub fn layout_over(code: usize, samples: usize, first: usize) -> usize {
    let base = (SAMPLE_BASE - LOAD) as usize;
    if samples == 0 {
        return code.saturating_sub(CAPACITY);
    }
    let into_samples = code.saturating_sub(base + first);
    let past_end = (base + samples).saturating_sub(CAPACITY);
    into_samples.max(past_end)
}

/// The driver's own mute/solo rule for one lane (bit per lane).
fn heard_lane(mute: u8, solo: u8, lane: usize) -> bool {
    let bit = 1u8 << lane;
    if solo != 0 {
        solo & bit != 0
    } else {
        mute & bit == 0
    }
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
    chunk(&mut f, b"fade", &FADE_MS.to_le_bytes());
    chunk(&mut f, b"NEND", &[]);
    f
}

// ----------------------------------------------------------------------------
// Warn and Strict
// ----------------------------------------------------------------------------

/// The checker's size numbers for this image (S-01, D-03). The samples
/// stay at the editor's addresses and the song data is one block from the
/// engine's end, so the samples reserve the window from the first sample to
/// $FFFF: with that as `samples`, the checker's "code + samples over 32 KB"
/// is exactly [`layout_over`] (the editor's sample window never passes $FFFF).
pub fn export_size(img: &Image) -> checker::ExportSize {
    let reserved = if img.samples > 0 { (0x10000 - SAMPLE_BASE as usize) - img.first_sample } else { 0 };
    checker::ExportSize { kind: checker::ExportKind::Nsf, code: img.code as u32, samples: reserved as u32 }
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
    let init = player.init().map_err(Refused::Player)?;
    for k in 0..built.frames {
        let c = player.play().map_err(Refused::Player)?;
        cycles.push(if k == 0 { c + init } else { c });
    }
    song.cpu = Some(checker::CpuProfile { cycles_per_frame: cycles });
    let report = checker::check(&song);
    let marks: Vec<checker::Finding> = report.marks().cloned().collect();
    if mode == Mode::Strict && report.strict_refuses() {
        return Err(Refused::Marks(marks));
    }
    let bytes = match format {
        Format::Nsf => nsf,
        Format::Nsfe => write_nsfe(&built.image, meta),
    };
    Ok(Exported { bytes, report, marks })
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
            }
            0x9000..=0x9003 | 0xA000..=0xA002 | 0xB000..=0xB002 if self.vrc6 => self.log.push((addr, v)),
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
        let bus = Console { ram: [0; 0x800], wram: Box::new([0; 0x2000]), rom, stub: [0; 6], vrc6: file[0x7B] & EXP_VRC6 != 0, log: Vec::new(), stray: None, dmc: DmcReader::new() };
        let mut cpu = Cpu::new();
        cpu.s = 0xFD;
        Ok(Self { cpu, bus, init_addr: init, play_addr: play, speed: w(0x6E), frame: 0, stall: 0 })
    }

    fn call(&mut self, addr: u16, a: u8, x: u8) -> Result<u32, String> {
        // JSR addr; JMP * (the return lands on the JMP).
        self.bus.stub = [0x20, addr as u8, (addr >> 8) as u8, 0x4C, 0x03, (STUB >> 8) as u8];
        self.bus.log.clear();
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

    /// A byte as the CPU sees it (for the sample checks).
    pub fn peek(&mut self, addr: u16) -> u8 {
        self.bus.read(addr, 0)
    }
}

#[cfg(test)]
mod tests;
