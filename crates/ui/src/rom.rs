//! NES ROM export (phase A spec §5.3; ticket T51a).
//!
//! One song per ROM, NTSC. The PRG is the NSF's image ([`nsf::build`]: the
//! engine and the song from $8000, the DPCM samples at the editor's
//! addresses from $C000) plus a small **player shell** and the vectors:
//!
//! - **2A03: mapper 0, NROM-256** ([NROM](https://www.nesdev.org/wiki/NROM)):
//!   32 KB PRG, 8 KB CHR.
//! - **VRC6: mapper 24 (VRC6a)** ([VRC6](https://www.nesdev.org/wiki/VRC6)):
//!   the same 32 KB, mapped as one fixed set of banks (16 KB switchable at
//!   $8000 = bank 0, 8 KB at $C000 = bank 2, 8 KB fixed at $E000), so the
//!   layout is the NSF's. The shell sits in the fixed bank, because the
//!   banks are undefined at power-up.
//!
//! The header is NES 2.0 ([NES 2.0](https://www.nesdev.org/wiki/NES_2.0)),
//! NTSC timing. The shell resets the way [Init code](https://www.nesdev.org/wiki/Init_code)
//! describes, waits two vblanks, clears RAM, starts the APU, calls the
//! engine's INIT (song 0, NTSC) and enables the NMI; the NMI calls PLAY once
//! per frame. Its source is ca65 syntax (`docs/rom/*.s`), assembled by our
//! own assembler (`chip::engine6502::asm`); the binaries and listings in
//! `docs/rom/` are the committed output and a test keeps them equal.
//!
//! The title screen (song and artist, a play/stop button) and its art are
//! not here yet (T51b): the PPU stays off and the CHR is blank.
//!
//! [`Player`] is a minimal console on our 6502 core: it reads only the
//! ROM's bytes (header, mapper, vectors), runs the reset sequence, models
//! the vblank flag and the NMI, and logs the APU and VRC6 writes per NMI.
//! It is the proof that the ROM writes what the NSF writes, frame by frame
//! (`tests/rom_export.rs`).

use chip::cpu6502::{Bus, Cpu};
use chip::engine6502::asm::{Addr, Am, Am::*, Asm, Label, Op, Op::*};
use chip::engine6502::is_sound_reg;

use crate::checker;
use crate::file::Project;
use crate::nsf::{self, Exported, Image, Mode, Refused};

/// The PRG, always 32 KB in phase A.
pub const PRG: usize = 0x8000;
/// The CHR ROM: 8 KB, blank.
pub const CHR: usize = 0x2000;
pub const HEADER: usize = 16;
/// NMI, reset and IRQ vectors at $FFFA-$FFFF.
pub const VECTORS: usize = 6;
/// The vblank in CPU cycles: NMI entry (7) + JSR (6) + RTI (6) around PLAY.
pub const NMI_OVERHEAD: u32 = 19;

// ----------------------------------------------------------------------------
// The shell, written once and emitted as machine code, ca65 source and listing
// ----------------------------------------------------------------------------

/// The assembled shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shell {
    pub org: u16,
    pub bytes: Vec<u8>,
    pub reset: u16,
    pub nmi: u16,
    pub irq: u16,
    /// ca65 source (`.org`, equates, labels, instructions).
    pub source: String,
    /// Address, bytes, text for every instruction.
    pub listing: String,
}

enum Row {
    Text(String),
    Label(String),
    Ins(u16, String),
}

struct Src {
    a: Asm,
    rows: Vec<Row>,
    names: Vec<(Label, String)>,
    syms: Vec<(u16, &'static str)>,
    /// A name for the next absolute operand (an address two symbols share).
    as_name: Option<&'static str>,
}

impl Src {
    fn label(&mut self, name: &str) -> Label {
        let l = self.a.label();
        self.names.push((l, name.to_string()));
        l
    }

    fn bind(&mut self, l: Label) {
        let name = self.names.iter().find(|n| n.0 == l).map(|n| n.1.clone()).unwrap();
        self.rows.push(Row::Label(name));
        self.a.bind(l);
    }

    fn note(&mut self, t: &str) {
        self.rows.push(Row::Text(format!("; {t}")));
    }

    fn name(&self, l: Label) -> &str {
        &self.names.iter().find(|n| n.0 == l).unwrap().1
    }

    fn abs(&mut self, a: Addr) -> String {
        match a {
            Addr::At(v) => match self.as_name.take().map(|n| (v, n)).or_else(|| self.syms.iter().find(|s| s.0 == v).copied()) {
                Some(s) => s.1.to_string(),
                None => format!("${v:04X}"),
            },
            Addr::L(l, 0) => self.name(l).to_string(),
            Addr::L(l, o) => format!("{}+{o}", self.name(l)),
        }
    }

    fn i(&mut self, op: Op, am: Am) {
        let operand = match am {
            Imp => String::new(),
            Imm(v) => format!(" #${v:02X}"),
            Zp(v) => format!(" ${v:02X}"),
            Abs(a) => format!(" {}", self.abs(a)),
            AbsX(a) => format!(" {},x", self.abs(a)),
            Rel(l) => format!(" {}", self.name(l)),
            _ => unreachable!("the shell uses few modes"),
        };
        let text = format!("{}{operand}", format!("{op:?}").to_lowercase());
        self.rows.push(Row::Ins(self.a.here(), text));
        self.a.i(op, am);
    }
}

/// The shell for a build whose engine has INIT at `init` and PLAY at `play`,
/// assembled to run at `org`.
pub fn shell(org: u16, init: u16, play: u16, vrc6: bool) -> Shell {
    let mut s = Src {
        a: Asm::new(org),
        rows: Vec::new(),
        names: Vec::new(),
        as_name: None,
        syms: vec![
            (init, "ENGINE_INIT"),
            (play, "ENGINE_PLAY"),
            (0x2000, "PPUCTRL"),
            (0x2001, "PPUMASK"),
            (0x2002, "PPUSTATUS"),
            (0x4010, "DMC_FREQ"),
            (0x4015, "APU_STATUS"),
            (0x4017, "APU_FRAME"),
            (0x9003, "VRC6_FREQ"),
            
            (0x8000, "VRC6_PRG16"),
            (0xC000, "VRC6_PRG8"),
        ],
    };
    let (reset, nmi, irq) = (s.label("reset"), s.label("nmi"), s.label("irq"));
    let (vb1, vb2, clr, forever) = (s.label("vblank1"), s.label("vblank2"), s.label("clear"), s.label("forever"));
    let (a_status, a_frame, d_freq, ctrl, mask, pstat) = (0x4015, 0x4017, 0x4010, 0x2000, 0x2001, 0x2002);

    s.bind(reset);
    s.i(SEI, Imp);
    s.i(CLD, Imp);
    if vrc6 {
        s.note("the banks are undefined at power-up and this code is in the fixed bank ($E000):");
        s.note("$8000-$BFFF = PRG bank 0 (first 16 KB), $C000-$DFFF = 8 KB bank 2 (the next 8 KB).");
        s.i(LDA, Imm(0));
        s.as_name = Some("VRC6_PRG16");
        s.i(STA, Abs(0x8000.into()));
        s.i(LDA, Imm(2));
        s.i(STA, Abs(0xC000.into()));
    }
    s.i(LDX, Imm(0x40));
    s.i(STX, Abs(a_frame.into())); // frame IRQ off
    s.i(LDX, Imm(0xFF));
    s.i(TXS, Imp);
    s.i(INX, Imp); // X = 0
    s.i(STX, Abs(ctrl.into())); // NMI off
    s.i(STX, Abs(mask.into())); // rendering off
    s.i(STX, Abs(d_freq.into())); // DMC IRQ off
    if vrc6 {
        s.i(STX, Abs(0x9003.into())); // frequency scaling off, as the original games do
    }
    s.i(BIT, Abs(pstat.into()));
    s.bind(vb1);
    s.i(BIT, Abs(pstat.into()));
    s.i(BPL, Rel(vb1));
    s.note("RAM = 0");
    s.i(TXA, Imp);
    s.bind(clr);
    for page in 0..8u16 {
        s.i(STA, AbsX((page * 0x100).into()));
    }
    s.i(INX, Imp);
    s.i(BNE, Rel(clr));
    s.bind(vb2);
    s.i(BIT, Abs(pstat.into()));
    s.i(BPL, Rel(vb2));
    s.i(LDA, Imm(0x0F));
    s.i(STA, Abs(a_status.into())); // pulse, triangle, noise and DMC on
    s.i(LDA, Imm(0));
    s.i(TAX, Imp);
    s.note("INIT: song 0 in A, NTSC (0) in X");
    s.i(JSR, Abs(init.into()));
    s.i(LDA, Imm(0x80));
    s.i(STA, Abs(ctrl.into())); // NMI on
    s.bind(forever);
    s.i(JMP, Abs(forever.into()));
    s.bind(nmi);
    s.i(JSR, Abs(play.into()));
    s.bind(irq);
    s.i(RTI, Imp);

    let (r, n, q) = (s.a.addr_of(reset), s.a.addr_of(nmi), s.a.addr_of(irq));
    let bytes = s.a.finish().to_vec();
    let mut source = String::new();
    source.push_str(&format!(
        "; Cartwave ROM player shell ({}). Generated by ui::rom::shell, assembled by our own\n; assembler; kept in ca65 syntax. NMI calls the engine's PLAY once per frame.\n.setcpu \"6502\"\n",
        if vrc6 { "mapper 24, VRC6" } else { "mapper 0, NROM-256" }
    ));
    let used = |name: &str| s.rows.iter().any(|r| matches!(r, Row::Ins(_, t) if t.contains(name)));
    for (v, name) in s.syms.iter().filter(|(_, n)| used(n)) {
        source.push_str(&format!("{name} = ${v:04X}\n"));
    }
    source.push_str(&format!(".org ${org:04X}\n"));
    // The NMI handler's `irq` label is the RTI itself: both vectors may share it.
    let mut listing = source.clone();
    for row in &s.rows {
        match row {
            Row::Text(t) => {
                source.push_str(&format!("    {t}\n"));
                listing.push_str(&format!("{:22}{t}\n", ""));
            }
            Row::Label(l) => {
                source.push_str(&format!("{l}:\n"));
                listing.push_str(&format!("{:22}{l}:\n", ""));
            }
            Row::Ins(at, t) => {
                source.push_str(&format!("    {t}\n"));
                let next = s.rows.iter().filter_map(|r| if let Row::Ins(a, _) = r { Some(*a) } else { None }).find(|a| *a > *at).unwrap_or(org + bytes.len() as u16);
                let b: Vec<String> = bytes[(*at - org) as usize..(next - org) as usize].iter().map(|b| format!("{b:02X}")).collect();
                listing.push_str(&format!("{at:04X}  {:<16}    {t}\n", b.join(" ")));
            }
        }
    }
    Shell { org, bytes, reset: r, nmi: n, irq: q, source, listing }
}

/// The reference build the committed files hold: at $F000 with the engine's
/// own INIT and PLAY addresses for the chip.
pub fn reference(vrc6: bool) -> Shell {
    let e = chip::engine6502::engine::build_for(vrc6);
    shell(0xF000, e.init, e.play, vrc6)
}

// ----------------------------------------------------------------------------
// The layout
// ----------------------------------------------------------------------------

/// The shell's size in bytes (the same for any addresses).
pub fn shell_len(vrc6: bool) -> usize {
    shell(0xF000, 0x8000, 0x8000, vrc6).bytes.len()
}

/// Where the shell goes, or the bytes over (S-02, D-03). The NSF's image is
/// engine and song from $8000 (the song data around the samples, up to
/// `code_end`), the samples at the editor's addresses; the vectors take the
/// last six bytes. The shell goes in the first gap of its size after the
/// song data that no sample uses, below the vectors; the VRC6's in the
/// fixed bank ($E000-$FFFF), because the banks are undefined at power-up.
/// [`export`] builds the image with the shell's room kept free below the
/// vectors, so it fits whenever engine, song, samples and shell do.
pub fn place(img: &Image) -> Result<u16, usize> {
    let n = shell_len(img.vrc6) as u32;
    let vectors = 0x10000 - VECTORS as u32;
    let least = nsf::layout_over(img.code + n as usize + VECTORS, img.sample_bytes()).max(1);
    if img.sample_ranges.iter().any(|&(_, b)| b as u32 > vectors) {
        return Err(least);
    }
    // The free gaps from the song data's end (the fixed bank's start for
    // the VRC6) to the vectors, between the samples.
    let mut lo = 0x8000 + img.code_end.max(img.code) as u32;
    if img.vrc6 {
        lo = lo.max(0xE000);
    }
    let mut gaps: Vec<(u32, u32)> = Vec::new();
    for &(a, b) in &img.sample_ranges {
        if a as u32 > lo {
            gaps.push((lo, (a as u32).min(vectors)));
        }
        lo = lo.max(b as u32);
    }
    if lo < vectors {
        gaps.push((lo, vectors));
    }
    // The tail first (right below the vectors), else the first gap that holds it.
    match gaps.last() {
        Some(&(a, b)) if b == vectors && b - a >= n => return Ok((vectors - n) as u16),
        _ => {}
    }
    if let Some(&(a, _)) = gaps.iter().find(|&&(a, b)| b - a >= n) {
        return Ok(a as u16);
    }
    let widest = gaps.iter().map(|&(a, b)| b.saturating_sub(a)).max().unwrap_or(0);
    Err(((n - widest) as usize).max(least))
}

/// The header: NES 2.0, 2 x 16 KB PRG, 1 x 8 KB CHR, NTSC.
pub fn header(vrc6: bool) -> [u8; HEADER] {
    let mapper: u8 = if vrc6 { 24 } else { 0 };
    let mut h = [0u8; HEADER];
    h[..4].copy_from_slice(b"NES\x1A");
    h[4] = (PRG / 0x4000) as u8;
    h[5] = (CHR / 0x2000) as u8;
    h[6] = (mapper & 0x0F) << 4; // horizontal mirroring, no battery, no trainer
    h[7] = (mapper & 0xF0) | 0x08; // NES 2.0 (bits 2-3 = 10)
    // 8: mapper bits 8-11 (0 for both) and submapper 0.
    // 9: PRG/CHR size high nibbles 0; 10, 11: no RAM; 12: NTSC (0); 13-15: 0.
    h
}

/// The ROM file for an image that fits; `Err(over)` when it doesn't.
pub fn write_rom(img: &Image) -> Result<Vec<u8>, usize> {
    let org = place(img)?;
    let sh = shell(org, img.init, img.play, img.vrc6);
    let mut prg = vec![0xFFu8; PRG];
    prg[..img.data.len()].copy_from_slice(&img.data);
    let at = (org - 0x8000) as usize;
    prg[at..at + sh.bytes.len()].copy_from_slice(&sh.bytes);
    for (i, v) in [sh.nmi, sh.reset, sh.irq].iter().enumerate() {
        prg[PRG - VECTORS + 2 * i..PRG - VECTORS + 2 * i + 2].copy_from_slice(&v.to_le_bytes());
    }
    let mut out = Vec::with_capacity(HEADER + PRG + CHR);
    out.extend_from_slice(&header(img.vrc6));
    out.extend_from_slice(&prg);
    out.resize(HEADER + PRG + CHR, 0);
    Ok(out)
}

/// The shell's own sound-register writes before INIT, in order.
pub fn shell_writes(vrc6: bool) -> Vec<(u16, u8)> {
    let mut w = vec![(0x4017, 0x40), (0x4010, 0)];
    if vrc6 {
        w.push((0x9003, 0));
    }
    w.push((0x4015, 0x0F));
    w
}

/// Words for a refusal.
pub fn refusal_message(r: &Refused) -> String {
    match r {
        Refused::TooBig { over, .. } => format!("The ROM holds 32 KB. Engine, song, samples and the player shell are {over} bytes over."),
        Refused::Unsupported(w) => format!("The ROM's engine can't play this yet: {w}."),
        Refused::Marks(m) => format!("Strict export refused: {} mark(s) remain. Fix them or export with Warn.", m.len()),
        Refused::Player(e) => format!("The exported ROM didn't play on our 6502 core: {e}."),
    }
}

/// Exports `p` as a ROM: like [`nsf::export`], with the ROM's layout (S-02)
/// and the NMI's overhead in the CPU profile (S-03). A song that doesn't fit
/// 32 KB is refused in both modes (there is no file to write).
pub fn export(p: &Project, mode: Mode, mut song: checker::Song) -> Result<Exported, Refused> {
    // Room for the shell (the larger, the VRC6's) and the vectors.
    let n = shell_len(true).max(shell_len(false));
    let built = nsf::build_with(p, n + VECTORS)?;
    let img = &built.image;
    let n = shell_len(img.vrc6);
    song.export = Some(checker::ExportSize { kind: checker::ExportKind::Rom, code: (img.code + n) as u32, samples: img.sample_bytes() as u32 });
    let over = if built.over > 0 {
        nsf::layout_over(img.code + n + VECTORS, img.sample_bytes()).max(1)
    } else {
        match place(img) {
            Err(o) => o,
            Ok(_) => 0,
        }
    };
    if over > 0 {
        return Err(Refused::TooBig { over, report: checker::check(&song) });
    }
    // The CPU profile: PLAY as the NSF player runs it, plus the NMI's entry and return.
    let meta = nsf::Meta::default();
    let nsf_file = nsf::write_nsf(img, &meta);
    let mut player = nsf::Player::load(&nsf_file).map_err(Refused::Player)?;
    let mut cycles = Vec::with_capacity(built.frames);
    let init = player.init().map_err(Refused::Player)?;
    for k in 0..built.frames {
        let c = player.play().map_err(Refused::Player)? + NMI_OVERHEAD;
        cycles.push(if k == 0 { c + init } else { c });
    }
    song.cpu = Some(checker::CpuProfile { cycles_per_frame: cycles });
    let report = checker::check(&song);
    let marks: Vec<checker::Finding> = report.marks().cloned().collect();
    if mode == Mode::Strict && report.strict_refuses() {
        return Err(Refused::Marks(marks));
    }
    let bytes = write_rom(img).map_err(|over| Refused::TooBig { over, report: checker::Report::default() })?;
    Ok(Exported { bytes, report, marks })
}

// ----------------------------------------------------------------------------
// A minimal console on our 6502 core
// ----------------------------------------------------------------------------

const FRAME_CYCLES_X2: u64 = 59_561; // 29,780.5 CPU cycles per NTSC frame
const VBLANK_CYCLES: u64 = 2_273; // 20 scanlines

struct Console {
    ram: [u8; 0x800],
    prg: Box<[u8; PRG]>,
    mapper24: bool,
    bank16: usize,
    bank8: usize,
    /// $2000 bit 7.
    nmi_on: bool,
    vbl: bool,
    next_vbl: u64,
    vbl_end: u64,
    frame: u64,
    log: Vec<(u16, u8)>,
    stray: Option<(u16, u8)>,
}

impl Console {
    fn tick(&mut self, cycle: u64) {
        while cycle >= self.next_vbl {
            self.vbl = true;
            self.vbl_end = self.next_vbl + VBLANK_CYCLES;
            self.frame += 1;
            self.next_vbl = (self.frame + 1) * FRAME_CYCLES_X2 / 2;
        }
        if self.vbl && cycle >= self.vbl_end {
            self.vbl = false;
        }
    }
}

impl Bus for Console {
    fn read(&mut self, addr: u16, cycle: u64) -> u8 {
        self.tick(cycle);
        match addr {
            0x0000..=0x1FFF => self.ram[addr as usize & 0x7FF],
            0x2002 => {
                let v = (self.vbl as u8) << 7;
                self.vbl = false;
                v
            }
            0x8000..=0xFFFF => {
                let o = addr as usize - 0x8000;
                if !self.mapper24 {
                    return self.prg[o];
                }
                let i = match o {
                    0..=0x3FFF => self.bank16 * 0x4000 + o,
                    0x4000..=0x5FFF => self.bank8 * 0x2000 + (o - 0x4000),
                    _ => PRG - 0x2000 + (o - 0x6000),
                };
                self.prg[i % PRG]
            }
            _ => 0,
        }
    }

    fn write(&mut self, addr: u16, v: u8, cycle: u64) {
        self.tick(cycle);
        match addr {
            0x0000..=0x1FFF => self.ram[addr as usize & 0x7FF] = v,
            0x2000 => self.nmi_on = v & 0x80 != 0,
            0x2001 => {
                if v != 0 {
                    self.stray = Some((addr, v)); // no picture yet
                }
            }
            0x4000..=0x4017 => self.log.push((addr, v)),
            0x8000..=0x8003 if self.mapper24 => self.bank16 = (v & 0x0F) as usize,
            0xC000..=0xC003 if self.mapper24 => self.bank8 = (v & 0x1F) as usize,
            0x9000..=0x9003 | 0xA000..=0xA002 | 0xB000..=0xB002 if self.mapper24 => self.log.push((addr, v)),
            _ => {
                if self.stray.is_none() {
                    self.stray = Some((addr, v));
                }
            }
        }
    }

    fn nmi(&mut self, cycle: u64) -> bool {
        self.tick(cycle);
        self.nmi_on && self.vbl
    }
}

/// What the console logged: before the first NMI (the shell and INIT), then
/// the writes of each NMI.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Run {
    pub pre: Vec<(u16, u8)>,
    pub frames: Vec<Vec<(u16, u8)>>,
}

/// A ROM loaded from its bytes, as a console loads it.
pub struct Player {
    cpu: Cpu,
    bus: Console,
    pub mapper: u16,
    pub nmi: u16,
    pub reset: u16,
}

impl Player {
    pub fn load(file: &[u8]) -> Result<Self, String> {
        if file.len() < HEADER || &file[..4] != b"NES\x1A" {
            return Err("not an iNES file".into());
        }
        if file[7] & 0x0C != 0x08 {
            return Err("not NES 2.0".into());
        }
        let mapper = (file[6] >> 4) as u16 | (file[7] & 0xF0) as u16 | (file[8] as u16 & 0x0F) << 8;
        let mapper24 = match mapper {
            0 => false,
            24 => true,
            m => return Err(format!("mapper {m}")),
        };
        if file[12] & 3 != 0 {
            return Err("not NTSC".into());
        }
        let prg_len = file[4] as usize * 0x4000;
        if prg_len != PRG || file.len() < HEADER + prg_len {
            return Err("PRG is not 32 KB".into());
        }
        let mut prg = Box::new([0u8; PRG]);
        prg.copy_from_slice(&file[HEADER..HEADER + PRG]);
        let w = |a: usize| u16::from_le_bytes([prg[a - 0x8000], prg[a - 0x8000 + 1]]);
        let (nmi, reset) = (w(0xFFFA), w(0xFFFC));
        let bus = Console {
            ram: [0x55; 0x800], // not zero: the shell must clear it
            prg,
            mapper24,
            bank16: 0,
            bank8: 0,
            nmi_on: false,
            vbl: false,
            next_vbl: 27_000, // the PPU's warm-up: the first vblank comes a little after power-on
            vbl_end: 0,
            frame: 0,
            log: Vec::new(),
            stray: None,
        };
        // Power-up state, then the reset sequence.
        let mut p = Self { cpu: Cpu::new(), bus, mapper, nmi, reset };
        // A VRC6 console's banks at power-up are unknown: the fixed bank must carry the reset vector.
        if mapper24 {
            p.bus.bank16 = 5;
            p.bus.bank8 = 7;
        }
        p.cpu.reset(&mut p.bus);
        Ok(p)
    }

    /// Runs until `n` NMIs have been handled; the writes by phase.
    pub fn run(&mut self, n: usize) -> Result<Run, String> {
        let mut run = Run::default();
        let mut cur: Vec<(u16, u8)> = Vec::new();
        let mut entered = 0usize;
        let mut was_in = false;
        while entered <= n {
            self.cpu.step(&mut self.bus).map_err(|e| format!("{e:?}"))?;
            if let Some((a, v)) = self.bus.stray {
                return Err(format!("wrote ${v:02X} to ${a:04X}"));
            }
            let log = std::mem::take(&mut self.bus.log);
            cur.extend(log.into_iter().filter(|w| is_sound_reg(w.0)));
            let at_nmi = self.cpu.pc == self.nmi;
            if at_nmi && !was_in {
                if entered == 0 {
                    run.pre = std::mem::take(&mut cur);
                } else {
                    run.frames.push(std::mem::take(&mut cur));
                }
                entered += 1;
            }
            was_in = at_nmi;
            if self.cpu.cycle > (n as u64 + 4) * 30_000 + 100_000 {
                return Err("ran too long".into());
            }
        }
        Ok(run)
    }
}

#[cfg(test)]
mod tests;
