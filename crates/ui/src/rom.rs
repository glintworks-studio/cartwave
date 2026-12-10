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
//! **The title screen** (T51b, [`art`]): the song's title and artist in our
//! own font inside our own frame, and a status line. The reset draws it with
//! the picture off; the first NMI draws the status line and turns the
//! picture on. **Play and stop:** A or Start toggles; stop turns every
//! channel off ($4015 = 0, and the VRC6's enable bits), play runs INIT again
//! and PLAY from the next frame, so the song starts over as at power-up.
//! **The loop:** the image is the NSF's ([`build`], [`nsf::build`]), so the
//! stream loops at the project's loop point, or plays once and stops.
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
use crate::nsf::{self, Exported, Image, Meta, Mode, Refused};

pub mod art;

/// The PRG, always 32 KB in phase A.
pub const PRG: usize = 0x8000;
/// The CHR ROM: 8 KB, blank.
pub const CHR: usize = 0x2000;
pub const HEADER: usize = 16;
/// NMI, reset and IRQ vectors at $FFFA-$FFFF.
pub const VECTORS: usize = 6;
/// The shell's NMI around PLAY while playing, in CPU cycles: entry, the pad,
/// the JSR and the RTI, on a frame without a status redraw (measured:
/// `rom::tests::nmi_overhead_is_measured`).
pub const NMI_OVERHEAD: u32 = 197;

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
    Data(u16, usize),
}

struct Src {
    a: Asm,
    rows: Vec<Row>,
    names: Vec<(Label, String)>,
    syms: Vec<(u16, &'static str)>,
    /// A name for the next absolute operand (an address two symbols share).
    as_name: Option<&'static str>,
    /// Text for the next immediate operand (`<screen`).
    imm_name: Option<String>,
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

    fn data(&mut self, b: &[u8]) {
        self.rows.push(Row::Data(self.a.here(), b.len()));
        self.a.bytes(b);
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
            Imm(v) => match self.imm_name.take() {
                Some(n) => format!(" #{n}"),
                None => format!(" #${v:02X}"),
            },
            Zp(v) => format!(" ${v:02X}"),
            IzY(v) => format!(" (${v:02X}),y"),
            Abs(a) => format!(" {}", self.abs(a)),
            AbsX(a) => format!(" {},x", self.abs(a)),
            AbsY(a) => format!(" {},y", self.abs(a)),
            Rel(l) => format!(" {}", self.name(l)),
            _ => unreachable!("the shell uses few modes"),
        };
        let text = format!("{}{operand}", format!("{op:?}").to_lowercase());
        self.rows.push(Row::Ins(self.a.here(), text));
        self.a.i(op, am);
    }
}

/// The shell's RAM, above the engine's ($0300 on) and below nothing else:
/// playing (1) or stopped (0), the pad last frame and now, the status line to redraw.
pub const PLAYING: u16 = 0x07F0;
const PAD_PREV: u16 = 0x07F1;
const PAD: u16 = 0x07F2;
const DIRTY: u16 = 0x07F3;
/// Zero page the shell uses during reset only (the engine's is $00-$0F).
const PTR: u8 = 0x10;
const CTL: u8 = 0x12;
/// Buttons as the shell reads them (A first, into bit 7): A or Start.
const PRESS: u8 = 0x90;
/// PPUMASK: background on (left column too), sprites off.
const MASK_ON: u8 = 0x0A;

/// The shell for a build whose engine has INIT at `init` and PLAY at `play`,
/// assembled to run at `org`, with `meta`'s title and artist on its screen.
pub fn shell(org: u16, init: u16, play: u16, vrc6: bool, meta: &Meta) -> Shell {
    let mut s = Src {
        a: Asm::new(org),
        rows: Vec::new(),
        names: Vec::new(),
        as_name: None,
        imm_name: None,
        syms: vec![
            (init, "ENGINE_INIT"),
            (play, "ENGINE_PLAY"),
            (0x2000, "PPUCTRL"),
            (0x2001, "PPUMASK"),
            (0x2002, "PPUSTATUS"),
            (0x2005, "PPUSCROLL"),
            (0x2006, "PPUADDR"),
            (0x2007, "PPUDATA"),
            (0x4010, "DMC_FREQ"),
            (0x4015, "APU_STATUS"),
            (0x4016, "JOYPAD1"),
            (0x4017, "APU_FRAME"),
            (0x9002, "VRC6_PULSE1_HI"),
            (0x9003, "VRC6_FREQ"),
            (0xA002, "VRC6_PULSE2_HI"),
            (0xB002, "VRC6_SAW_HI"),
            (0x8000, "VRC6_PRG16"),
            (0xC000, "VRC6_PRG8"),
            (PLAYING, "PLAYING"),
            (PAD_PREV, "PAD_PREV"),
            (PAD, "PAD"),
            (DIRTY, "DIRTY"),
        ],
    };
    let (reset, nmi, irq) = (s.label("reset"), s.label("nmi"), s.label("irq"));
    let (vb1, vb2, clr, forever) = (s.label("vblank1"), s.label("vblank2"), s.label("clear"), s.label("forever"));
    let (screen, status, cls, draw, rep, copy, next, drawn) =
        (s.label("screen"), s.label("status"), s.label("cls"), s.label("draw"), s.label("rep"), s.label("copy"), s.label("next"), s.label("drawn"));
    let (same, shown, pad, press, stop, idle) = (s.label("same"), s.label("shown"), s.label("pad"), s.label("press"), s.label("stop"), s.label("idle"));
    let (a_status, a_frame, d_freq, ctrl, mask, pstat) = (0x4015, 0x4017, 0x4010, 0x2000, 0x2001, 0x2002);
    let (scroll, paddr, pdata, joy) = (0x2005, 0x2006, 0x2007, 0x4016);

    // ---- Data: the screen's runs (art::Run) and the two status lines.
    s.note("the screen: runs of PPU writes (address, flags and length, bytes), then $FF");
    s.bind(screen);
    let screen_at = s.a.here();
    s.data(&art::encode(&art::screen(&meta.title, &meta.artist)));
    s.note("the status line while playing, then while stopped");
    s.bind(status);
    for line in art::status() {
        s.data(&line);
    }

    // ---- Reset.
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
    s.note("rendering is off: clear nametable 0 (tile 0, attributes 0), then draw the screen's runs");
    s.i(LDA, Imm(0x20));
    s.i(STA, Abs(paddr.into()));
    s.i(TXA, Imp); // A = X = 0
    s.i(STA, Abs(paddr.into()));
    s.i(LDY, Imm(4));
    s.bind(cls);
    s.i(STA, Abs(pdata.into()));
    s.i(INX, Imp);
    s.i(BNE, Rel(cls));
    s.i(DEY, Imp);
    s.i(BNE, Rel(cls));
    s.imm_name = Some("<screen".into());
    s.i(LDA, Imm(screen_at as u8));
    s.i(STA, Zp(PTR));
    s.imm_name = Some(">screen".into());
    s.i(LDA, Imm((screen_at >> 8) as u8));
    s.i(STA, Zp(PTR + 1));
    s.bind(draw);
    s.i(LDY, Imm(0));
    s.i(LDA, IzY(PTR));
    s.i(BMI, Rel(drawn)); // $FF: the end
    s.i(STA, Abs(paddr.into()));
    s.i(INY, Imp);
    s.i(LDA, IzY(PTR));
    s.i(STA, Abs(paddr.into()));
    s.i(INY, Imp);
    s.i(LDA, IzY(PTR));
    s.i(STA, Zp(CTL));
    s.note("bit 6 (down) to PPUCTRL bit 2 (+32); NMI stays off");
    s.i(AND, Imm(0x40));
    for _ in 0..4 {
        s.i(LSR, Imp);
    }
    s.i(STA, Abs(ctrl.into()));
    s.i(LDA, Zp(CTL));
    s.i(AND, Imm(0x3F));
    s.i(TAX, Imp);
    s.i(INY, Imp);
    s.i(BIT, Zp(CTL));
    s.i(BPL, Rel(copy));
    s.i(LDA, IzY(PTR));
    s.i(INY, Imp);
    s.bind(rep);
    s.i(STA, Abs(pdata.into()));
    s.i(DEX, Imp);
    s.i(BNE, Rel(rep));
    s.i(BEQ, Rel(next));
    s.bind(copy);
    s.i(LDA, IzY(PTR));
    s.i(STA, Abs(pdata.into()));
    s.i(INY, Imp);
    s.i(DEX, Imp);
    s.i(BNE, Rel(copy));
    s.bind(next);
    s.i(TYA, Imp);
    s.i(CLC, Imp);
    s.i(ADC, Zp(PTR));
    s.i(STA, Zp(PTR));
    s.i(BCC, Rel(draw));
    s.i(INC, Zp(PTR + 1));
    s.i(JMP, Abs(draw.into()));
    s.bind(drawn);
    s.i(LDA, Imm(0x0F));
    s.i(STA, Abs(a_status.into())); // pulse, triangle, noise and DMC on
    s.i(LDA, Imm(0));
    s.i(TAX, Imp);
    s.note("INIT: song 0 in A, NTSC (0) in X");
    s.i(JSR, Abs(init.into()));
    s.note("playing; the first NMI draws the status line and turns the picture on");
    s.i(LDA, Imm(1));
    s.i(STA, Abs(PLAYING.into()));
    s.i(STA, Abs(DIRTY.into()));
    s.i(LDA, Imm(0x80));
    s.i(STA, Abs(ctrl.into())); // NMI on
    s.bind(forever);
    s.i(JMP, Abs(forever.into()));

    // ---- NMI: the status line (in vblank, only when it changed), the pad, PLAY.
    s.bind(nmi);
    let status_at = art::nt(art::STATUS_COL, art::layout(&meta.title).status);
    s.i(LDA, Abs(DIRTY.into()));
    s.i(BEQ, Rel(shown));
    s.i(BIT, Abs(pstat.into()));
    s.i(LDA, Imm((status_at >> 8) as u8));
    s.i(STA, Abs(paddr.into()));
    s.i(LDA, Imm(status_at as u8));
    s.i(STA, Abs(paddr.into()));
    s.i(LDY, Imm(0));
    s.i(LDA, Abs(PLAYING.into()));
    s.i(BNE, Rel(same));
    s.i(LDY, Imm(art::STATUS_LEN as u8));
    s.bind(same);
    s.i(LDX, Imm(art::STATUS_LEN as u8));
    let line = s.label("line");
    s.bind(line);
    s.i(LDA, AbsY(status.into()));
    s.i(STA, Abs(pdata.into()));
    s.i(INY, Imp);
    s.i(DEX, Imp);
    s.i(BNE, Rel(line));
    s.i(STX, Abs(scroll.into())); // X = 0: scroll 0, 0
    s.i(STX, Abs(scroll.into()));
    s.i(STX, Abs(DIRTY.into()));
    s.i(LDA, Imm(0x80));
    s.i(STA, Abs(ctrl.into())); // nametable 0, +1, NMI on
    s.i(LDA, Imm(MASK_ON));
    s.i(STA, Abs(mask.into()));
    s.bind(shown);
    s.note("the pad: strobe, then eight reads, A first");
    s.i(LDA, Imm(1));
    s.i(STA, Abs(joy.into()));
    s.i(LDA, Imm(0));
    s.i(STA, Abs(joy.into()));
    s.i(LDX, Imm(8));
    s.bind(pad);
    s.i(LDA, Abs(joy.into()));
    s.i(LSR, Imp);
    s.i(ROL, Abs(PAD.into()));
    s.i(DEX, Imp);
    s.i(BNE, Rel(pad));
    s.note("a press is a button down now and up last frame");
    s.i(LDA, Abs(PAD_PREV.into()));
    s.i(EOR, Imm(0xFF));
    s.i(AND, Abs(PAD.into()));
    s.i(LDX, Abs(PAD.into()));
    s.i(STX, Abs(PAD_PREV.into()));
    s.i(AND, Imm(PRESS));
    s.i(BNE, Rel(press));
    s.i(LDA, Abs(PLAYING.into()));
    s.i(BEQ, Rel(idle));
    s.i(JSR, Abs(play.into()));
    s.bind(idle);
    s.i(RTI, Imp);
    s.bind(press);
    s.i(LDA, Imm(1));
    s.i(STA, Abs(DIRTY.into()));
    s.i(EOR, Abs(PLAYING.into()));
    s.i(STA, Abs(PLAYING.into()));
    s.i(BEQ, Rel(stop));
    s.note("play: from the start (INIT sets the engine and the APU as at power-up); PLAY from the next frame");
    s.i(LDA, Imm(0));
    s.i(TAX, Imp);
    s.i(JSR, Abs(init.into()));
    s.i(RTI, Imp);
    s.bind(stop);
    s.note("stop: every channel off (A = 0)");
    s.i(STA, Abs(a_status.into()));
    if vrc6 {
        for r in [0x9002u16, 0xA002, 0xB002] {
            s.i(STA, Abs(r.into()));
        }
    }
    s.bind(irq);
    s.i(RTI, Imp);

    let (r, n, q) = (s.a.addr_of(reset), s.a.addr_of(nmi), s.a.addr_of(irq));
    let bytes = s.a.finish().to_vec();
    let mut source = String::new();
    source.push_str(&format!(
        "; Cartwave ROM player shell ({}). Generated by ui::rom::shell, assembled by our own\n; assembler; kept in ca65 syntax. The title screen, play/stop on A or Start; NMI calls PLAY.\n.setcpu \"6502\"\n",
        if vrc6 { "mapper 24, VRC6" } else { "mapper 0, NROM-256" }
    ));
    let used = |name: &str| s.rows.iter().any(|r| matches!(r, Row::Ins(_, t) if t.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').any(|w| w == name)));
    for (v, name) in s.syms.iter().filter(|(_, n)| used(n)) {
        source.push_str(&format!("{name} = ${v:04X}\n"));
    }
    for (v, name) in [(PTR, "PTR"), (CTL, "CTL")] {
        source.push_str(&format!("; {name} = ${v:02X} (zero page, reset only)\n"));
    }
    source.push_str(&format!(".org ${org:04X}\n"));
    // The NMI handler's `irq` label is the RTI itself: both vectors may share it.
    let mut listing = source.clone();
    let starts: Vec<u16> = s.rows.iter().filter_map(|r| match r {
        Row::Ins(a, _) | Row::Data(a, _) => Some(*a),
        _ => None,
    }).collect();
    let hex = |b: &[u8]| b.iter().map(|b| format!("${b:02X}")).collect::<Vec<_>>().join(",");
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
            Row::Data(at, len) => {
                let d = &bytes[(*at - org) as usize..(*at - org) as usize + len];
                for (k, chunk) in d.chunks(16).enumerate() {
                    source.push_str(&format!("    .byte {}\n", hex(chunk)));
                    listing.push_str(&format!("{:04X}  {:<16}    .byte {}\n", *at as usize + 16 * k, "", hex(chunk)));
                }
            }
            Row::Ins(at, t) => {
                source.push_str(&format!("    {t}\n"));
                let next = starts.iter().copied().find(|a| *a > *at).unwrap_or(org + bytes.len() as u16);
                let b: Vec<String> = bytes[(*at - org) as usize..(next - org) as usize].iter().map(|b| format!("{b:02X}")).collect();
                listing.push_str(&format!("{at:04X}  {:<16}    {t}\n", b.join(" ")));
            }
        }
    }
    Shell { org, bytes, reset: r, nmi: n, irq: q, source, listing }
}

/// The title and artist of the committed reference files.
pub fn reference_meta() -> Meta {
    Meta { title: "Song title".into(), artist: "Artist".into(), copyright: String::new() }
}

/// The shell's size: the same for every title (the text slots are fixed).
pub fn shell_len(vrc6: bool) -> usize {
    shell(0xF000, 0x8000, 0x8003, vrc6, &Meta::default()).bytes.len()
}

/// The reference build the committed files hold: at $F000 with the engine's
/// own INIT and PLAY addresses for the chip.
pub fn reference(vrc6: bool) -> Shell {
    let e = chip::engine6502::engine::build_for(vrc6);
    shell(0xF000, e.init, e.play, vrc6, &reference_meta())
}

// ----------------------------------------------------------------------------
// The layout
// ----------------------------------------------------------------------------

/// The image for a ROM: [`nsf::build_with`] with the room for the shell
/// (the larger, the VRC6's) and the vectors kept free below $10000. The
/// song's loop and stop are the NSF's ([`nsf::build`]).
pub fn build(p: &Project) -> Result<nsf::Built, Refused> {
    nsf::build_with(p, shell_len(true).max(shell_len(false)) + VECTORS)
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

/// The ROM file for an image that fits, with `meta`'s title and artist on
/// its screen; `Err(over)` when it doesn't.
pub fn write_rom(img: &Image, meta: &Meta) -> Result<Vec<u8>, usize> {
    let org = place(img)?;
    let sh = shell(org, img.init, img.play, img.vrc6, meta);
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
    out.extend_from_slice(&art::chr());
    debug_assert_eq!(out.len(), HEADER + PRG + CHR);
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
        Refused::Marks(m) => format!("Not exported: {} thing(s) sound different on the NES. Fix them first, or choose Export the NES version in More options.", m.len()),
        Refused::Player(e) => format!("The exported ROM didn't play on our 6502 core: {e}."),
    }
}

/// The ROM's CPU profile (S-03): PLAY on every compiled frame as the NSF
/// player runs it, plus the shell's NMI around it; and INIT's cycles, kept
/// apart (it runs once, from the reset code before the frame interrupt: SN9).
/// The export's measure, and the fix list's (`rom_cpu`, RB1).
pub fn cpu_profile(built: &nsf::Built) -> Result<(Vec<u32>, u32), Refused> {
    let nsf_file = nsf::write_nsf(&built.image, &Meta::default());
    let mut player = nsf::Player::load(&nsf_file).map_err(Refused::Player)?;
    let mut cycles = Vec::with_capacity(built.frames);
    let init_cycles = player.init().map_err(Refused::Player)?;
    for _ in 0..built.frames {
        cycles.push(player.play().map_err(Refused::Player)? + NMI_OVERHEAD);
    }
    Ok((cycles, init_cycles))
}

/// Exports `p` as a ROM with `meta`'s title and artist on its screen: like
/// [`nsf::export`] (the song's loop and stop included), with the ROM's
/// layout (S-02) and the shell's NMI in the CPU profile (S-03). A song that
/// doesn't fit 32 KB is refused in both modes (there is no file to write).
pub fn export(p: &Project, mode: Mode, mut song: checker::Song, meta: &Meta) -> Result<Exported, Refused> {
    let built = build(p)?;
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
    let (cycles, init_cycles) = cpu_profile(&built)?;
    let cpu = checker::CpuProfile { cycles_per_frame: cycles };
    song.cpu = Some(cpu.clone());
    let report = checker::check(&song);
    let marks: Vec<checker::Finding> = report.marks().cloned().collect();
    if mode == Mode::Strict && report.strict_refuses() {
        return Err(Refused::Marks(report.blocking().cloned().collect()));
    }
    let bytes = write_rom(img, meta).map_err(|over| Refused::TooBig { over, report: checker::Report::default() })?;
    Ok(Exported { bytes, report, marks, cpu, init_cycles })
}

// ----------------------------------------------------------------------------
// A minimal console on our 6502 core
// ----------------------------------------------------------------------------

const FRAME_CYCLES_X2: u64 = 59_561; // 29,780.5 CPU cycles per NTSC frame
const VBLANK_CYCLES: u64 = 2_273; // 20 scanlines

/// The pad's buttons as [`Player::set_pad`] takes them (the read order: A first).
pub const BUTTON_A: u8 = 0x01;
pub const BUTTON_START: u8 = 0x08;

/// The PPU as far as the shell uses it: the address and scroll latches,
/// nametable 0 and 1 (horizontal mirroring), the palette, PPUCTRL's
/// increment and NMI bits, PPUMASK.
#[derive(Clone)]
struct Ppu {
    vram: [u8; 0x800],
    pal: [u8; 32],
    v: u16,
    latch: bool,
    inc32: bool,
    mask: u8,
    scroll: [u8; 2],
    /// A VRAM or palette write while the picture was on outside vblank.
    late: Option<u16>,
}

impl Ppu {
    fn write_data(&mut self, v: u8) {
        let a = self.v & 0x3FFF;
        match a {
            0x2000..=0x3EFF => {
                // Horizontal mirroring: $2000 = $2400, $2800 = $2C00.
                let i = ((a & 0x800) >> 1 | (a & 0x3FF)) as usize;
                self.vram[i] = v;
            }
            0x3F00..=0x3FFF => {
                let mut i = (a & 0x1F) as usize;
                if i & 0x13 == 0x10 {
                    i &= 0x0F;
                }
                self.pal[i] = v & 0x3F;
            }
            _ => {}
        }
        self.v = self.v.wrapping_add(if self.inc32 { 32 } else { 1 });
    }
}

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
    ppu: Ppu,
    /// The pad's buttons (bit 0 = A, read first), its strobe and shift register.
    pad: u8,
    strobe: bool,
    shift: u8,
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

    fn in_vblank(&self, cycle: u64) -> bool {
        self.frame > 0 && cycle < self.vbl_end && cycle + VBLANK_CYCLES >= self.vbl_end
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
                self.ppu.latch = false;
                v
            }
            0x4016 => {
                let bit = if self.strobe { self.pad & 1 } else { self.shift & 1 };
                if !self.strobe {
                    self.shift = self.shift >> 1 | 0x80;
                }
                0x40 | bit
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
            0x2000 => {
                self.nmi_on = v & 0x80 != 0;
                self.ppu.inc32 = v & 0x04 != 0;
                if v & 0x7B != 0 {
                    self.stray = Some((addr, v)); // only nametable 0, pattern table 0, 8 x 8
                }
            }
            0x2001 => self.ppu.mask = v,
            0x2005 => {
                self.ppu.scroll[self.ppu.latch as usize] = v;
                self.ppu.latch = !self.ppu.latch;
            }
            0x2006 => {
                self.ppu.v = if self.ppu.latch { self.ppu.v & 0xFF00 | v as u16 } else { (v as u16 & 0x3F) << 8 | self.ppu.v & 0xFF };
                self.ppu.latch = !self.ppu.latch;
            }
            0x2007 => {
                if self.ppu.mask & 0x18 != 0 && !self.in_vblank(cycle) && self.ppu.late.is_none() {
                    self.ppu.late = Some(self.ppu.v);
                }
                self.ppu.write_data(v);
            }
            0x4016 => {
                // The controller port, not sound.
                let s = v & 1 != 0;
                if self.strobe && !s {
                    self.shift = self.pad;
                }
                self.strobe = s;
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
/// the writes of each NMI, and the CPU cycles each NMI took (entry to RTI).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Run {
    pub pre: Vec<(u16, u8)>,
    pub frames: Vec<Vec<(u16, u8)>>,
    pub nmi_cycles: Vec<u64>,
}

/// A ROM loaded from its bytes, as a console loads it.
pub struct Player {
    cpu: Cpu,
    bus: Console,
    chr: Vec<u8>,
    pub mapper: u16,
    pub nmi: u16,
    pub reset: u16,
    /// NMIs entered so far, the writes since the last one, the open NMI's start.
    entered: usize,
    cur: Vec<(u16, u8)>,
    in_nmi: Option<(u64, u8)>,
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
        if prg_len != PRG || file[5] != 1 || file.len() < HEADER + prg_len + CHR {
            return Err("PRG is not 32 KB or CHR not 8 KB".into());
        }
        let mut prg = Box::new([0u8; PRG]);
        prg.copy_from_slice(&file[HEADER..HEADER + PRG]);
        let chr = file[HEADER + PRG..HEADER + PRG + CHR].to_vec();
        let w = |a: usize| u16::from_le_bytes([prg[a - 0x8000], prg[a - 0x8000 + 1]]);
        let (nmi, reset) = (w(0xFFFA), w(0xFFFC));
        let ppu = Ppu { vram: [0x55; 0x800], pal: [0x2A; 32], v: 0, latch: false, inc32: false, mask: 0, scroll: [0x55; 2], late: None };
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
            ppu,
            pad: 0,
            strobe: false,
            shift: 0,
            log: Vec::new(),
            stray: None,
        };
        // Power-up state, then the reset sequence.
        let mut p = Self { cpu: Cpu::new(), bus, chr, mapper, nmi, reset, entered: 0, cur: Vec::new(), in_nmi: None };
        // A VRC6 console's banks at power-up are unknown: the fixed bank must carry the reset vector.
        if mapper24 {
            p.bus.bank16 = 5;
            p.bus.bank8 = 7;
        }
        p.cpu.reset(&mut p.bus);
        Ok(p)
    }

    /// The buttons held from now on ([`BUTTON_A`], [`BUTTON_START`]).
    pub fn set_pad(&mut self, buttons: u8) {
        self.bus.pad = buttons;
    }

    /// Runs until `n` more NMIs have been entered; the writes by phase (the
    /// first call's `pre` holds the reset's, later calls' is empty).
    pub fn run(&mut self, n: usize) -> Result<Run, String> {
        let mut run = Run::default();
        let target = self.entered + n + usize::from(self.entered == 0);
        let limit = self.cpu.cycle + (n as u64 + 4) * 30_000 + 100_000;
        while self.entered < target {
            let before = self.cpu.cycle;
            self.cpu.step(&mut self.bus).map_err(|e| format!("{e:?}"))?;
            if let Some((a, v)) = self.bus.stray {
                return Err(format!("wrote ${v:02X} to ${a:04X}"));
            }
            if let Some(a) = self.bus.ppu.late {
                return Err(format!("wrote PPU ${a:04X} with the picture on, outside vblank"));
            }
            let log = std::mem::take(&mut self.bus.log);
            self.cur.extend(log.into_iter().filter(|w| is_sound_reg(w.0)));
            if let Some((start, s)) = self.in_nmi {
                if self.cpu.s == s {
                    run.nmi_cycles.push(self.cpu.cycle - start);
                    self.in_nmi = None;
                }
            }
            if self.cpu.pc == self.nmi && self.in_nmi.is_none() {
                if self.entered == 0 {
                    run.pre = std::mem::take(&mut self.cur);
                } else {
                    run.frames.push(std::mem::take(&mut self.cur));
                }
                self.in_nmi = Some((before, self.cpu.s.wrapping_add(3)));
                self.entered += 1;
            }
            if self.cpu.cycle > limit {
                return Err("ran too long".into());
            }
        }
        Ok(run)
    }

    /// The scroll the picture shows (both 0 on the title screen).
    pub fn scroll(&self) -> [u8; 2] {
        self.bus.ppu.scroll
    }

    /// The background is on (PPUMASK).
    pub fn picture_on(&self) -> bool {
        self.bus.ppu.mask & 0x08 != 0
    }

    /// The picture as the PPU would draw nametable 0 at scroll 0: 256 x 240
    /// NES colour indices (pattern table 0, the attributes, the palette).
    pub fn screen(&self) -> Vec<u8> {
        let ppu = &self.bus.ppu;
        let mut out = vec![0u8; 256 * 240];
        for ty in 0..30 {
            for tx in 0..32 {
                let tile = ppu.vram[ty * 32 + tx] as usize;
                let attr = ppu.vram[0x3C0 + ty / 4 * 8 + tx / 4];
                let pal = attr >> ((ty & 2) * 2 + (tx & 2)) & 3;
                for y in 0..8 {
                    let (lo, hi) = (self.chr[tile * 16 + y], self.chr[tile * 16 + 8 + y]);
                    for x in 0..8 {
                        let c = (lo >> (7 - x) & 1) | (hi >> (7 - x) & 1) << 1;
                        let i = if c == 0 { 0 } else { (pal * 4 + c) as usize };
                        out[(ty * 8 + y) * 256 + tx * 8 + x] = ppu.pal[i];
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests;
