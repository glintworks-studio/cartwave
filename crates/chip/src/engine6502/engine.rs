//! Our 6502 sound engine for the 2A03 (phase A spec §6.1), as a program
//! for [`super::asm`]. Written for Cartwave from the NESdev APU pages and
//! Cartwave's own driver (`crate::driver`, `crate::instrument`): it does on
//! the console what `Driver::tick_lane` does in Rust, lane by lane, so the
//! APU writes of every frame are the same writes, in the same order.
//!
//! Entry points, as an NSF's: **INIT** (A = song, X = region; both ignored
//! in phase A: one song, NTSC) and **PLAY**, once per frame. The song data
//! (`super::compile`) follows the code; its header is at [`Engine::song`].
//!
//! What the 6502 does each frame, per lane (Pulse 1, Pulse 2, Triangle,
//! Noise, DMC): read the lane's events (note-on, release, hold, instrument,
//! volume, wait); step the volume, arpeggio and duty macros (loop, release
//! point, arpeggio speed); end a release tail when the volume macro is done;
//! look up the period (note + arpeggio) in the song's period table; scale
//! the volume (note × macro × channel, the driver's `scale_volume`, from a
//! 256-byte table); and write only the registers whose value changed, as
//! the driver does (a period's high byte only when its bits change).
//!
//! Vibrato is the driver's float pitch arithmetic, so the compiler
//! tabulates it per instrument (one row per vibrato phase, one column per
//! note) and the engine steps the phase like a looping macro.
//!
//! **Cost.** The driver writes a register only when its value changes, and
//! its values depend only on the macro positions (and the note, fixed from
//! its note-on). So a frame in which no position moved writes nothing, and
//! the engine skips it; a frame in which only the volume or duty moved
//! keeps the period, and one in which only the arpeggio or vibrato moved
//! keeps the control byte (`DIRTY`). A frame that stopped at "no period"
//! marks the control byte stale, so the next one computes it. Each shortcut
//! gives exactly the writes the full computation would.
//!
//! Not yet (ticket T47b): pitch macros, frame-tick automation,
//! the song's loop, the 4-bar seek snapshots, VRC6 (T48), and leaving out
//! the code of features a song doesn't use.

use super::asm::{Addr, Am, Am::*, Asm, Label, Op::*};

/// Where the engine's code starts (the NSF load address).
pub const ORG: u16 = 0x8000;

// Zero page (16 bytes).
const PTR: u8 = 0x00; // event stream pointer
const IP: u8 = 0x02; // instrument pointer (also the instrument table's)
const PPL: u8 = 0x04; // pulse period table: low bytes, high bytes
const PPH: u8 = 0x06;
const PTL: u8 = 0x08; // triangle period table: low bytes, high bytes
const PTH: u8 = 0x0A;
const T0: u8 = 0x0C;
const T1: u8 = 0x0D;
const T2: u8 = 0x0E; // a note-on event was read; on noise, a note-on frame
const DIRTY: u8 = 0x0F; // what moved this frame (`D_*`)
/// Zero-page bytes the engine uses.
pub const ZP_BYTES: usize = 16;
// DIRTY bits: the volume or duty macro moved (the control byte may
// change); the arpeggio or vibrato moved (the period may change); the
// period is the one already written (from the shadows, not the table).
const D_CTL: u8 = 1;
const D_PER: u8 = 2;
const D_SHADOW: u8 = 0x80;
// F_VALID bits: the control and sweep shadows hold what was written; the
// last period lookup found none; the control byte wasn't computed since a
// macro moved (that frame stopped at "no period").
const V_CTL: u8 = 1;
const V_SWP: u8 = 2;
const V_NONE: u8 = 4;
const V_STALE: u8 = 8;

/// Lane fields: 5 bytes each (one per lane, indexed by X) from `RAM`.
pub const RAM: u16 = 0x0300;
const LANES: u16 = 5;
const fn f(k: u16) -> u16 {
    RAM + LANES * k
}
const F_SPL: u16 = f(0);
const F_SPH: u16 = f(1);
const F_WAIT: u16 = f(2);
const F_ON: u16 = f(3);
const F_WANT: u16 = f(4);
const F_REL: u16 = f(5);
const F_PITCH: u16 = f(6);
const F_VOL: u16 = f(7);
const F_IPL: u16 = f(8);
const F_IPH: u16 = f(9);
const F_PV: u16 = f(10);
const F_PA: u16 = f(11);
const F_PD: u16 = f(12);
const F_HOLD: u16 = f(13);
const F_CTL: u16 = f(14);
const F_SWP: u16 = f(15);
const F_PLO: u16 = f(16);
const F_PHI: u16 = f(17);
const F_VALID: u16 = f(18);
const F_NIL: u16 = f(19);
const F_NIH: u16 = f(20);
const F_NV: u16 = f(21);
const F_PB: u16 = f(22); // vibrato phase
const NFIELDS: u16 = 23;
// Globals after the lane fields.
const G: u16 = f(NFIELDS);
const FVOL: u16 = G;
const FARP: u16 = G + 1;
const FDUTY: u16 = G + 2;
const NLO: u16 = G + 3;
const NHI: u16 = G + 4;
const YSAVE: u16 = G + 5;
/// RAM bytes the engine uses outside the zero page.
pub const RAM_BYTES: usize = (LANES * NFIELDS) as usize + 6;

// The song header (written by `super::compile`), offsets from `song`.
pub const H_SPL: u16 = 0;
pub const H_SPH: u16 = 5;
pub const H_LEVEL: u16 = 10;
pub const H_MODE: u16 = 15;
pub const H_DUTY: u16 = 20;
pub const H_SWEEP: u16 = 25;
pub const H_PT_PULSE: u16 = 30;
pub const H_PT_TRI: u16 = 35;
pub const H_SAMP: u16 = 40;
pub const H_ITAB: u16 = 64;
pub const HEADER_LEN: usize = 66;

// Event bytes (super::compile writes them).
pub const EV_NOTE_MAX: u8 = 0x7F;
pub const EV_REL: u8 = 0x80;
pub const EV_INST: u8 = 0x81;
pub const EV_VOL: u8 = 0x82;
pub const EV_WAIT: u8 = 0x83;
pub const EV_END: u8 = 0x84;
pub const EV_HOLD: u8 = 0x85;

// Instrument layout: flags, arpeggio speed, then the offsets (from the
// instrument's start; 0 = none) of the volume, arpeggio and duty sequences,
// then the vibrato's (`I_VIB_*`).
// Each sequence: the compiler's answers to `Seq::step`'s questions (`S_*`),
// then the data.
pub const I_VOL: u8 = 1;
pub const I_ARP: u8 = 2;
pub const I_DUTY: u8 = 4;
pub const I_RELEASE: u8 = 8;
pub const I_VIB: u8 = 16;
/// Instrument header: the vibrato phase sequence's offset (slot 5), the
/// first note of its period block, the notes per row, the block's address
/// (row addresses: low bytes [phases], then high bytes [phases]; a row is
/// the period low bytes [notes], then the high bytes [notes]), the phases.
pub const I_VIB_SEQ: u8 = 5;
pub const I_VIB_BASE: u8 = 6;
pub const I_VIB_NOTES: u8 = 7;
pub const I_VIB_BLOCK: u8 = 8;
pub const I_VIB_PHASES: u8 = 10;
pub const I_HEADER: u8 = 11;
/// The release point ($FF: none).
pub const S_REL: u8 = 0;
/// The last step.
pub const S_LAST: u8 = 1;
/// Where a held note goes from the release point.
pub const S_HELD: u8 = 2;
/// Where it goes from the last step, held and released.
pub const S_END_HELD: u8 = 3;
pub const S_END_REL: u8 = 4;
/// `Seq::release_pos` ($FF: stay).
pub const S_RELPOS: u8 = 5;
/// 1 if the tail can finish (`Seq::finished` at the last step).
pub const S_CAN_END: u8 = 6;
/// The values start here.
pub const S_DATA: u8 = 7;

/// The assembled engine.
pub struct Engine {
    bytes: [u8; super::asm::MAX_BYTES],
    len: usize,
    pub init: u16,
    pub play: u16,
    /// Where the song data (its header first) must be loaded: the first
    /// address after the code.
    pub song: u16,
}

impl Engine {
    /// The machine code, loaded at [`ORG`].
    pub fn code(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

fn ab(a: u16) -> Am {
    Abs(Addr::At(a))
}
fn abx(a: u16) -> Am {
    AbsX(Addr::At(a))
}
fn aby(a: u16) -> Am {
    AbsY(Addr::At(a))
}

/// Builds the engine.
pub fn build() -> Engine {
    let mut a = Asm::new(ORG);
    let a = &mut a;
    let song = a.label();
    let stab = a.label();
    let sx = |off: u16| AbsX(Addr::L(song, off));
    let sy = |off: u16| AbsY(Addr::L(song, off));
    let sa = |off: u16| Abs(Addr::L(song, off));
    let l = |a: &mut Asm| a.label();

    // Shared routines, bound below.
    let lane = l(a);
    let update = l(a);
    let note_on = l(a);
    let note_off = l(a);
    let advance = l(a);
    let release = l(a);
    let relpos = l(a);
    let done = l(a);
    let apply = l(a);
    let volbits = l(a);
    let wperiod = l(a);
    let vperiod = l(a);

    // ---- INIT: the driver's power-up writes; lane state from the header.
    let init = a.here();
    a.i(LDA, Imm(0x0F));
    a.i(STA, ab(0x4015));
    a.i(LDA, Imm(0x40)); // 4-step sequence, IRQ inhibited
    a.i(STA, ab(0x4017));
    a.i(LDA, Imm(0x08)); // sweeps off, negate set
    a.i(STA, ab(0x4001));
    a.i(STA, ab(0x4005));
    a.i(LDA, Imm(0x80)); // triangle linear counter halted at 0
    a.i(STA, ab(0x4008));
    a.i(LDX, Imm(0));
    a.i(LDA, Imm(0));
    let clr = a.here_label();
    a.i(STA, abx(RAM));
    a.i(INX, Imp);
    a.i(CPX, Imm((LANES * NFIELDS) as u8));
    a.i(BNE, Rel(clr));
    a.i(LDX, Imm(LANES as u8 - 1));
    let il = a.here_label();
    a.i(LDA, sx(H_SPL));
    a.i(STA, abx(F_SPL));
    a.i(LDA, sx(H_SPH));
    a.i(STA, abx(F_SPH));
    a.i(LDA, Imm(0xFF));
    a.i(STA, abx(F_PHI));
    a.i(DEX, Imp);
    a.i(BPL, Rel(il));
    a.i(LDX, Imm(3));
    let pt = a.here_label();
    a.i(LDA, sx(H_PT_PULSE));
    a.i(STA, ZpX(PPL));
    a.i(LDA, sx(H_PT_TRI));
    a.i(STA, ZpX(PTL));
    a.i(DEX, Imp);
    a.i(BPL, Rel(pt));
    a.i(RTS, Imp);

    // ---- PLAY: every lane, in the driver's order.
    let play = a.here();
    for x in 0..LANES as u8 - 1 {
        a.i(LDX, Imm(x));
        a.i(JSR, Abs(lane.into()));
    }
    a.i(LDX, Imm(LANES as u8 - 1));
    a.i(JMP, Abs(lane.into())); // its RTS is PLAY's

    // ---- One lane (X). Events first.
    a.bind(lane);
    let go = l(a);
    a.i(LDA, sx(H_SPH));
    a.i(BNE, Rel(go));
    a.i(RTS, Imp); // a lane with no events
    a.bind(go);
    let read = l(a);
    a.i(LDA, abx(F_WAIT));
    a.i(BEQ, Rel(read));
    a.i(DEC, abx(F_WAIT));
    a.i(JMP, Abs(update.into()));
    a.bind(read);
    a.i(LDA, Imm(0));
    a.i(STA, Zp(T2));
    a.i(LDA, abx(F_SPL));
    a.i(STA, Zp(PTR));
    a.i(LDA, abx(F_SPH));
    a.i(STA, Zp(PTR + 1));
    a.i(LDY, Imm(0));
    let rloop = a.here_label();
    let (ev_note, ev_rel, ev_inst, ev_vol, ev_wait, ev_hold, save) = (l(a), l(a), l(a), l(a), l(a), l(a), l(a));
    a.i(LDA, IzY(PTR));
    a.i(INY, Imp);
    a.i(CMP, Imm(EV_REL));
    a.i(BCC, Rel(ev_note));
    a.i(BEQ, Rel(ev_rel));
    a.i(CMP, Imm(EV_INST));
    a.i(BEQ, Rel(ev_inst));
    a.i(CMP, Imm(EV_VOL));
    a.i(BEQ, Rel(ev_vol));
    a.i(CMP, Imm(EV_WAIT));
    a.i(BEQ, Rel(ev_wait));
    a.i(CMP, Imm(EV_HOLD));
    a.i(BEQ, Rel(ev_hold));
    // EV_END: stay on it, every frame.
    a.i(DEY, Imp);
    a.i(JMP, Abs(save.into()));
    a.bind(ev_inst);
    a.i(LDA, IzY(PTR));
    a.i(INY, Imp);
    a.i(STY, ab(YSAVE));
    a.i(ASL, Imp);
    a.i(TAY, Imp);
    a.i(LDA, sa(H_ITAB));
    a.i(STA, Zp(IP));
    a.i(LDA, sa(H_ITAB + 1));
    a.i(STA, Zp(IP + 1));
    a.i(LDA, IzY(IP));
    a.i(STA, abx(F_NIL));
    a.i(INY, Imp);
    a.i(LDA, IzY(IP));
    a.i(STA, abx(F_NIH));
    a.i(LDY, ab(YSAVE));
    a.i(JMP, Abs(rloop.into()));
    a.bind(ev_vol);
    a.i(LDA, IzY(PTR));
    a.i(INY, Imp);
    a.i(STA, abx(F_NV));
    a.i(JMP, Abs(rloop.into()));
    a.bind(ev_wait);
    a.i(LDA, IzY(PTR));
    a.i(INY, Imp);
    a.i(SEC, Imp);
    a.i(SBC, Imm(1));
    a.i(STA, abx(F_WAIT));
    a.i(JMP, Abs(save.into()));
    a.bind(ev_hold);
    a.i(LDA, Imm(1));
    a.i(STA, abx(F_WANT));
    a.i(JMP, Abs(save.into()));
    a.bind(ev_rel);
    a.i(LDA, Imm(0));
    a.i(STA, abx(F_WANT));
    a.i(JMP, Abs(save.into()));
    a.bind(ev_note);
    a.i(STA, abx(F_PITCH));
    a.i(LDA, Imm(1));
    a.i(STA, Zp(T2));
    a.bind(save);
    a.i(TYA, Imp);
    a.i(CLC, Imp);
    a.i(ADC, Zp(PTR));
    a.i(STA, abx(F_SPL));
    a.i(LDA, Zp(PTR + 1));
    a.i(ADC, Imm(0));
    a.i(STA, abx(F_SPH));
    a.i(LDA, Zp(T2));
    let to_on = l(a);
    a.i(BNE, Rel(to_on));
    a.i(JMP, Abs(update.into()));
    a.bind(to_on);
    a.i(JMP, Abs(note_on.into()));

    // ---- No note-on this frame: hold, release tail, or nothing.
    a.bind(update);
    let u1 = l(a);
    a.i(LDA, abx(F_ON));
    a.i(BNE, Rel(u1));
    a.i(RTS, Imp);
    a.bind(u1);
    load_ip(a);
    a.i(LDA, Imm(0));
    a.i(STA, Zp(DIRTY));
    let (releasing, maybe) = (l(a), l(a));
    a.i(LDA, abx(F_WANT));
    a.i(BEQ, Rel(releasing));
    a.i(JSR, Abs(advance.into()));
    a.i(JMP, Abs(maybe.into()));
    a.bind(releasing);
    let (to_off, r_adv, r_chk) = (l(a), l(a), l(a));
    a.i(CPX, Imm(4)); // the DMC has no tail
    a.i(BEQ, Rel(to_off));
    a.i(LDY, Imm(0));
    a.i(LDA, IzY(IP));
    a.i(AND, Imm(I_RELEASE));
    a.i(BEQ, Rel(to_off));
    a.i(LDA, abx(F_REL));
    a.i(BNE, Rel(r_adv));
    a.i(JSR, Abs(release.into()));
    a.i(JMP, Abs(r_chk.into()));
    a.bind(r_adv);
    a.i(JSR, Abs(advance.into()));
    a.bind(r_chk);
    a.i(JSR, Abs(done.into()));
    a.i(BCS, Rel(to_off));
    // No macro moved: the same values as last frame, so the driver writes
    // nothing either (its registers already hold them).
    a.bind(maybe);
    let ap = l(a);
    a.i(LDA, Zp(DIRTY));
    a.i(BNE, Rel(ap));
    a.i(RTS, Imp);
    a.bind(ap);
    a.i(JMP, Abs(apply.into()));
    a.bind(to_off);
    a.i(JMP, Abs(note_off.into()));

    // ---- Note-on: the macros restart, the shadows are forgotten.
    a.bind(note_on);
    a.i(LDA, Imm(1));
    a.i(STA, abx(F_ON));
    a.i(STA, abx(F_WANT));
    a.i(LDA, Imm(0));
    for fld in [F_REL, F_PV, F_PA, F_PD, F_PB, F_HOLD, F_VALID] {
        a.i(STA, abx(fld));
    }
    a.i(LDA, Imm(0xFF));
    a.i(STA, abx(F_PHI));
    a.i(LDA, abx(F_NIL));
    a.i(STA, abx(F_IPL));
    a.i(LDA, abx(F_NIH));
    a.i(STA, abx(F_IPH));
    a.i(LDA, abx(F_NV));
    a.i(STA, abx(F_VOL));
    load_ip(a);
    a.i(LDA, Imm(D_CTL | D_PER));
    a.i(STA, Zp(DIRTY));
    a.i(JMP, Abs(apply.into()));

    // ---- Macros one frame on (MacroState::advance). DIRTY: a position moved.
    a.bind(advance);
    let (adv_arp, adv_noarp, adv_d, adv_end) = (l(a), l(a), l(a), l(a));
    a.i(LDY, Imm(0));
    a.i(LDA, IzY(IP));
    a.i(AND, Imm(I_VOL | I_ARP | I_DUTY | I_VIB));
    a.far(BEQ, adv_end);
    a.i(LDY, Imm(1));
    a.i(LDA, IzY(IP));
    a.i(CMP, Imm(2));
    a.i(BCC, Rel(adv_arp));
    a.i(STA, Zp(T0));
    a.i(INC, abx(F_HOLD));
    a.i(LDA, abx(F_HOLD));
    a.i(CMP, Zp(T0));
    a.far(BCC, adv_noarp);
    a.i(LDA, Imm(0));
    a.i(STA, abx(F_HOLD));
    a.bind(adv_arp);
    step_inline(a, 3, F_PA, D_PER, adv_noarp);
    a.bind(adv_noarp);
    step_inline(a, 2, F_PV, D_CTL, adv_d);
    a.bind(adv_d);
    let adv_v = l(a);
    step_inline(a, 4, F_PD, D_CTL, adv_v);
    a.bind(adv_v);
    // The vibrato's phase: MacroState::frames, looped once the fade is in.
    step_inline(a, I_VIB_SEQ, F_PB, D_PER, adv_end);
    a.bind(adv_end);
    a.i(RTS, Imp);

    // ---- MacroState::release.
    a.bind(release);
    let (rl_a, rl_d, rl_end) = (l(a), l(a), l(a));
    a.i(LDA, Imm(1));
    a.i(STA, abx(F_REL));
    seq_call(a, 2, F_PV, relpos, rl_a, D_CTL);
    a.bind(rl_a);
    seq_call(a, 3, F_PA, relpos, rl_d, D_PER);
    a.bind(rl_d);
    seq_call(a, 4, F_PD, relpos, rl_end, D_CTL);
    a.bind(rl_end);
    a.i(RTS, Imp);
    // Seq::release_pos: Y = offset, T1 = pos; returns A.
    a.bind(relpos);
    let rp_keep = l(a);
    for _ in 0..S_RELPOS {
        a.i(INY, Imp);
    }
    a.i(LDA, IzY(IP));
    a.i(CMP, Imm(0xFF));
    a.i(BEQ, Rel(rp_keep));
    a.i(RTS, Imp);
    a.bind(rp_keep);
    a.i(LDA, Zp(T1));
    a.i(RTS, Imp);

    // ---- The release tail is over (the volume macro's `finished`): C set.
    a.bind(done);
    let dn_no = l(a);
    a.i(LDY, Imm(2));
    a.i(LDA, IzY(IP));
    a.i(TAY, Imp);
    a.i(INY, Imp);
    a.i(LDA, abx(F_PV));
    a.i(CMP, IzY(IP)); // S_LAST
    a.i(BCC, Rel(dn_no));
    for _ in S_LAST..S_CAN_END {
        a.i(INY, Imp);
    }
    a.i(LDA, IzY(IP));
    a.i(BEQ, Rel(dn_no));
    a.i(SEC, Imp);
    a.i(RTS, Imp);
    a.bind(dn_no);
    a.i(CLC, Imp);
    a.i(RTS, Imp);

    // ---- This frame's registers for the lane (Driver::apply).
    // The macro values are read where they are used (MacroState::frame).
    a.bind(apply);
    let (ap_pulse, ap_tri, ap_noise, ap_dmc) = (l(a), l(a), l(a), l(a));
    a.i(CPX, Imm(2));
    a.far(BCC, ap_pulse);
    a.far(BEQ, ap_tri);
    a.i(CPX, Imm(3));
    a.far(BEQ, ap_noise);
    a.i(JMP, Abs(ap_dmc.into()));

    // Pulse 1 and 2.
    a.bind(ap_pulse);
    let (pp_have, pp_wc, pp_sw, pp_ws, pp_per, pp_end) = (l(a), l(a), l(a), l(a), l(a), l(a));
    lookup(a, PPL, PPH, sa(H_PT_PULSE + 4), vperiod, pp_have);
    a.bind(pp_have);
    // The control byte and sweep, unless nothing they depend on moved.
    a.i(LDA, abx(F_VALID));
    a.i(AND, Imm(V_CTL | V_SWP | V_STALE));
    a.i(CMP, Imm(V_CTL | V_SWP));
    a.i(BNE, Rel(pp_wc));
    a.i(LDA, Zp(DIRTY));
    a.i(AND, Imm(D_CTL));
    a.far(BEQ, pp_per);
    a.bind(pp_wc);
    frame_value(a, 2, F_PV, FVOL, Imm(15));
    frame_value(a, 4, F_PD, FDUTY, sx(H_DUTY));
    a.i(JSR, Abs(volbits.into()));
    a.i(ORA, ab(FDUTY));
    a.i(STA, Zp(T0));
    a.i(TXA, Imp);
    a.i(ASL, Imp);
    a.i(ASL, Imp);
    a.i(TAY, Imp);
    let pp_w = l(a);
    a.i(LDA, abx(F_VALID));
    a.i(AND, Imm(V_CTL));
    a.i(BEQ, Rel(pp_w));
    a.i(LDA, abx(F_CTL));
    a.i(CMP, Zp(T0));
    a.i(BEQ, Rel(pp_sw));
    a.bind(pp_w);
    a.i(LDA, Zp(T0));
    a.i(STA, aby(0x4000));
    a.i(STA, abx(F_CTL));
    a.i(LDA, abx(F_VALID));
    a.i(ORA, Imm(V_CTL));
    a.i(STA, abx(F_VALID));
    a.bind(pp_sw);
    a.i(LDA, sx(H_SWEEP));
    a.i(STA, Zp(T0));
    a.i(LDA, abx(F_VALID));
    a.i(AND, Imm(V_SWP));
    a.i(BEQ, Rel(pp_ws));
    a.i(LDA, abx(F_SWP));
    a.i(CMP, Zp(T0));
    a.i(BEQ, Rel(pp_end));
    a.bind(pp_ws);
    a.i(LDA, Zp(T0));
    a.i(STA, aby(0x4001));
    a.i(STA, abx(F_SWP));
    a.i(LDA, abx(F_VALID));
    a.i(ORA, Imm(V_SWP));
    a.i(STA, abx(F_VALID));
    a.bind(pp_end);
    a.i(LDA, abx(F_VALID));
    a.i(AND, Imm(!V_STALE));
    a.i(STA, abx(F_VALID));
    a.bind(pp_per);
    a.i(BIT, Zp(DIRTY));
    let pp_w2 = l(a);
    a.i(BPL, Rel(pp_w2));
    a.i(RTS, Imp); // the period written already
    a.bind(pp_w2);
    a.i(TXA, Imp);
    a.i(ASL, Imp);
    a.i(ASL, Imp);
    a.i(TAY, Imp);
    a.i(JMP, Abs(wperiod.into()));

    // Triangle.
    a.bind(ap_tri);
    let (t1, t_mute, t_c, t_w, t_per) = (l(a), l(a), l(a), l(a), l(a));
    lookup(a, PTL, PTH, sa(H_PT_TRI + 4), vperiod, t1);
    a.bind(t1);
    frame_value(a, 2, F_PV, FVOL, Imm(15));
    a.i(LDA, ab(FVOL));
    a.i(BEQ, Rel(t_mute));
    a.i(LDA, Imm(0xFF));
    a.i(JMP, Abs(t_c.into()));
    a.bind(t_mute);
    a.i(LDA, Imm(0x80));
    a.bind(t_c);
    a.i(STA, Zp(T0));
    a.i(LDA, abx(F_VALID));
    a.i(AND, Imm(V_CTL));
    a.i(BEQ, Rel(t_w));
    a.i(LDA, abx(F_CTL));
    a.i(CMP, Zp(T0));
    a.i(BEQ, Rel(t_per));
    a.i(CMP, Imm(0x80));
    a.i(BNE, Rel(t_w));
    // Unmuted: the linear counter reloads only after a $400B write.
    a.i(LDA, Imm(0xFF));
    a.i(STA, abx(F_PHI));
    a.i(LDA, Imm(D_CTL | D_PER));
    a.i(STA, Zp(DIRTY));
    a.bind(t_w);
    a.i(LDA, Zp(T0));
    a.i(STA, ab(0x4008));
    a.i(STA, abx(F_CTL));
    a.i(LDA, abx(F_VALID));
    a.i(ORA, Imm(V_CTL));
    a.i(STA, abx(F_VALID));
    a.bind(t_per);
    a.i(BIT, Zp(DIRTY));
    let t_w2 = l(a);
    a.i(BPL, Rel(t_w2));
    a.i(RTS, Imp);
    a.bind(t_w2);
    a.i(LDY, Imm(8));
    a.i(JMP, Abs(wperiod.into()));

    // Noise.
    a.bind(ap_noise);
    // A note-on frame: no shadow yet (the control byte is always written).
    a.i(LDA, abx(F_VALID));
    a.i(EOR, Imm(V_CTL));
    a.i(AND, Imm(V_CTL));
    a.i(STA, Zp(T2));
    frame_value(a, 2, F_PV, FVOL, Imm(15));
    frame_value(a, 3, F_PA, FARP, Imm(0));
    frame_value(a, 4, F_PD, FDUTY, sx(H_DUTY));
    let (n_wc, n_per, n_p1, n_p2, n_ws, n_len, n_end) = (l(a), l(a), l(a), l(a), l(a), l(a), l(a));
    a.i(JSR, Abs(volbits.into()));
    a.i(STA, Zp(T0));
    a.i(LDA, abx(F_VALID));
    a.i(AND, Imm(1));
    a.i(BEQ, Rel(n_wc));
    a.i(LDA, abx(F_CTL));
    a.i(CMP, Zp(T0));
    a.i(BEQ, Rel(n_per));
    a.bind(n_wc);
    a.i(LDA, Zp(T0));
    a.i(STA, ab(0x400C));
    a.i(STA, abx(F_CTL));
    a.i(LDA, abx(F_VALID));
    a.i(ORA, Imm(1));
    a.i(STA, abx(F_VALID));
    a.bind(n_per);
    // Period index: the note's minus the arpeggio, clamped to 0..=15.
    a.i(LDA, abx(F_PITCH));
    a.i(SEC, Imp);
    a.i(SBC, ab(FARP));
    a.i(BPL, Rel(n_p1));
    a.i(LDA, Imm(0));
    a.bind(n_p1);
    a.i(CMP, Imm(16));
    a.i(BCC, Rel(n_p2));
    a.i(LDA, Imm(15));
    a.bind(n_p2);
    a.i(ORA, ab(FDUTY)); // the mode bit
    a.i(STA, Zp(T0));
    a.i(LDA, abx(F_VALID));
    a.i(AND, Imm(2));
    a.i(BEQ, Rel(n_ws));
    a.i(LDA, abx(F_SWP));
    a.i(CMP, Zp(T0));
    a.i(BEQ, Rel(n_len));
    a.bind(n_ws);
    a.i(LDA, Zp(T0));
    a.i(STA, ab(0x400E));
    a.i(STA, abx(F_SWP));
    a.i(LDA, abx(F_VALID));
    a.i(ORA, Imm(2));
    a.i(STA, abx(F_VALID));
    a.bind(n_len);
    a.i(LDA, Zp(T2));
    a.i(BEQ, Rel(n_end));
    a.i(LDA, Imm(0x08));
    a.i(STA, ab(0x400F));
    a.bind(n_end);
    a.i(RTS, Imp);

    // DMC: everything at the note-on; nothing while it plays.
    a.bind(ap_dmc);
    let d_end = l(a);
    a.i(LDA, abx(F_VALID)); // set at the note-on's frame
    a.i(BNE, Rel(d_end));
    a.i(LDA, Imm(V_CTL));
    a.i(STA, abx(F_VALID));
    a.i(LDA, abx(F_PITCH)); // the sample's index
    a.i(STA, Zp(T0));
    a.i(ASL, Imp);
    a.i(ADC, Zp(T0));
    a.i(TAY, Imp);
    a.i(LDA, sy(H_SAMP));
    a.i(STA, ab(0x4010));
    a.i(STA, abx(F_CTL));
    a.i(LDA, Imm(crate::samples::START_LEVEL));
    a.i(STA, ab(0x4011));
    a.i(LDA, sy(H_SAMP + 1));
    a.i(STA, ab(0x4012));
    a.i(LDA, sy(H_SAMP + 2));
    a.i(STA, ab(0x4013));
    // Clear D first so setting it restarts even mid-sample.
    a.i(LDA, Imm(0x0F));
    a.i(STA, ab(0x4015));
    a.i(LDA, Imm(0x1F));
    a.i(STA, ab(0x4015));
    a.bind(d_end);
    a.i(RTS, Imp);

    // ---- Envelope bits + volume for pulse and noise (Driver::env_bits).
    a.bind(volbits);
    let (vb2, vb_raw) = (l(a), l(a));
    a.i(LDA, abx(F_VOL));
    a.i(STA, Zp(T0));
    a.i(LDA, sx(H_MODE));
    a.i(STA, Zp(T1));
    a.i(LDY, Imm(0));
    a.i(LDA, IzY(IP));
    a.i(AND, Imm(I_VOL));
    a.i(BEQ, Rel(vb2));
    // A volume macro: note × macro, then always × channel.
    a.i(LDA, Zp(T0));
    for _ in 0..4 {
        a.i(ASL, Imp);
    }
    a.i(ORA, ab(FVOL));
    a.i(TAY, Imp);
    a.i(LDA, AbsY(stab.into()));
    a.i(STA, Zp(T0));
    a.i(LDA, Imm(0x80));
    a.i(STA, Zp(T1));
    a.bind(vb2);
    a.i(LDA, Zp(T1));
    a.i(BPL, Rel(vb_raw));
    a.i(LDA, Zp(T0));
    for _ in 0..4 {
        a.i(ASL, Imp);
    }
    a.i(ORA, sx(H_LEVEL));
    a.i(TAY, Imp);
    a.i(LDA, AbsY(stab.into()));
    a.i(ORA, Imm(0x30));
    a.i(RTS, Imp);
    // A hardware decay: V is its speed, unscaled.
    a.bind(vb_raw);
    a.i(LDA, Zp(T0));
    a.i(ORA, Zp(T1));
    a.i(RTS, Imp);

    // ---- The period under vibrato: the instrument's block, row = the
    // vibrato's phase, column = note + arpeggio. C set: none.
    a.bind(vperiod);
    let (vp_c, vp_none) = (l(a), l(a));
    a.i(LDY, Imm(I_VIB_BLOCK));
    a.i(LDA, IzY(IP));
    a.i(STA, Zp(T0));
    a.i(INY, Imp);
    a.i(LDA, IzY(IP));
    a.i(STA, Zp(T1));
    a.i(LDY, abx(F_PB));
    a.i(LDA, IzY(T0));
    a.i(STA, Zp(PTR));
    a.i(LDY, Imm(I_VIB_PHASES));
    a.i(LDA, IzY(IP));
    a.i(CLC, Imp);
    a.i(ADC, abx(F_PB));
    a.i(TAY, Imp);
    a.i(LDA, IzY(T0));
    a.i(STA, Zp(PTR + 1));
    a.i(LDY, Imm(I_VIB_BASE));
    a.i(LDA, abx(F_PITCH));
    a.i(CLC, Imp);
    a.i(ADC, ab(FARP));
    a.i(SEC, Imp);
    a.i(SBC, IzY(IP));
    a.i(STA, Zp(T0));
    a.i(TAY, Imp);
    a.i(LDA, IzY(PTR));
    a.i(STA, ab(NLO));
    a.i(LDY, Imm(I_VIB_NOTES));
    a.i(LDA, IzY(IP));
    a.i(CLC, Imp);
    a.i(ADC, Zp(PTR));
    a.i(STA, Zp(PTR));
    a.i(BCC, Rel(vp_c));
    a.i(INC, Zp(PTR + 1));
    a.bind(vp_c);
    a.i(LDY, Zp(T0));
    a.i(LDA, IzY(PTR));
    a.i(CMP, Imm(0xFF));
    a.i(BEQ, Rel(vp_none));
    a.i(STA, ab(NHI));
    a.i(CLC, Imp);
    a.i(RTS, Imp);
    a.bind(vp_none);
    a.i(SEC, Imp);
    a.i(RTS, Imp);

    // ---- Driver::write_period: Y = 4 × the channel. The low byte when it
    // changed; the high byte only when its bits changed (a click).
    a.bind(wperiod);
    let (wp_lo, wp_hi, wp_whi, wp_end) = (l(a), l(a), l(a), l(a));
    a.i(LDA, abx(F_PHI));
    a.i(CMP, Imm(0xFF));
    a.i(BEQ, Rel(wp_lo));
    a.i(LDA, abx(F_PLO));
    a.i(CMP, ab(NLO));
    a.i(BEQ, Rel(wp_hi));
    a.bind(wp_lo);
    a.i(LDA, ab(NLO));
    a.i(STA, aby(0x4002));
    a.bind(wp_hi);
    a.i(LDA, abx(F_PHI));
    a.i(CMP, Imm(0xFF));
    a.i(BEQ, Rel(wp_whi));
    a.i(CMP, ab(NHI));
    a.i(BEQ, Rel(wp_end));
    a.bind(wp_whi);
    a.i(LDA, ab(NHI));
    a.i(ORA, Imm(0x08)); // length index 1
    a.i(STA, aby(0x4003));
    a.bind(wp_end);
    a.i(LDA, ab(NLO));
    a.i(STA, abx(F_PLO));
    a.i(LDA, ab(NHI));
    a.i(STA, abx(F_PHI));
    a.i(RTS, Imp);

    // ---- Note-off (Driver::note_off).
    a.bind(note_off);
    let (no_p0, no1, no2, no3, no_clr) = (l(a), l(a), l(a), l(a), l(a));
    a.i(CPX, Imm(2));
    a.i(BCS, Rel(no1));
    a.i(LDA, abx(F_VALID));
    a.i(AND, Imm(1));
    a.i(BEQ, Rel(no_p0));
    a.i(LDA, abx(F_CTL));
    a.i(AND, Imm(0xC0)); // keep the duty
    a.bind(no_p0);
    a.i(ORA, Imm(0x30));
    a.i(STA, Zp(T0));
    a.i(TXA, Imp);
    a.i(ASL, Imp);
    a.i(ASL, Imp);
    a.i(TAY, Imp);
    a.i(LDA, Zp(T0));
    a.i(STA, aby(0x4000));
    a.i(JMP, Abs(no_clr.into()));
    a.bind(no1);
    a.i(BNE, Rel(no2));
    a.i(LDA, Imm(0x80));
    a.i(STA, ab(0x4008));
    a.i(JMP, Abs(no_clr.into()));
    a.bind(no2);
    a.i(CPX, Imm(3));
    a.i(BNE, Rel(no3));
    a.i(LDA, Imm(0x30));
    a.i(STA, ab(0x400C));
    a.i(JMP, Abs(no_clr.into()));
    a.bind(no3);
    // DMC: a one-shot sample finishes on its own; a looping one is stopped.
    a.i(LDA, sx(H_DUTY));
    a.i(BEQ, Rel(no_clr));
    a.i(LDA, Imm(0x0F));
    a.i(STA, ab(0x4015));
    a.bind(no_clr);
    a.i(LDA, Imm(0));
    for fld in [F_ON, F_WANT, F_REL, F_VALID, F_PV, F_PA, F_PD, F_PB, F_HOLD] {
        a.i(STA, abx(fld));
    }
    a.i(LDA, Imm(0xFF));
    a.i(STA, abx(F_PHI));
    a.i(RTS, Imp);

    // ---- scale_volume(a, b) at a × 16 + b.
    a.bind(stab);
    for x in 0..=255u8 {
        a.byte(crate::instrument::scale_volume(x >> 4, x & 15));
    }

    a.bind(song);
    let song_addr = a.addr_of(song);
    let play_addr = play;
    let code = a.finish();
    let mut bytes = [0u8; super::asm::MAX_BYTES];
    bytes[..code.len()].copy_from_slice(code);
    Engine { bytes, len: code.len(), init, play: play_addr, song: song_addr }
}

/// IP = the lane's instrument.
fn load_ip(a: &mut Asm) {
    a.i(LDA, abx(F_IPL));
    a.i(STA, Zp(IP));
    a.i(LDA, abx(F_IPH));
    a.i(STA, Zp(IP + 1));
}

/// NLO, NHI = this frame's period, then on to `found`; with none, the
/// lane returns (nothing is written, the control byte goes stale). When
/// the arpeggio and vibrato didn't move, the period is the one last found
/// (D_SHADOW: already written). Else from the instrument's vibrato block
/// (`vperiod`) or the table at `lo`/`hi` (zero page) starting at `base`.
fn lookup(a: &mut Asm, lo: u8, hi: u8, base: Am, vperiod: Label, found: Label) {
    let (look, none, plain, got) = (a.label(), a.label(), a.label(), a.label());
    a.i(LDA, Zp(DIRTY));
    a.i(AND, Imm(D_PER));
    a.i(BNE, Rel(look));
    a.i(LDA, abx(F_VALID));
    a.i(AND, Imm(V_NONE));
    a.i(BNE, Rel(none));
    a.i(LDA, abx(F_PHI));
    a.i(CMP, Imm(0xFF));
    a.i(BEQ, Rel(look));
    a.i(STA, ab(NHI));
    a.i(LDA, abx(F_PLO));
    a.i(STA, ab(NLO));
    a.i(LDA, Zp(DIRTY));
    a.i(ORA, Imm(D_SHADOW));
    a.i(STA, Zp(DIRTY));
    a.i(JMP, Abs(found.into()));
    a.bind(look);
    frame_value(a, 3, F_PA, FARP, Imm(0));
    a.i(LDY, Imm(0));
    a.i(LDA, IzY(IP));
    a.i(AND, Imm(I_VIB));
    a.i(BEQ, Rel(plain));
    a.i(JSR, Abs(vperiod.into()));
    a.i(BCS, Rel(none));
    a.i(BCC, Rel(got));
    a.bind(plain);
    a.i(LDA, abx(F_PITCH));
    a.i(CLC, Imp);
    a.i(ADC, ab(FARP));
    a.i(SEC, Imp);
    a.i(SBC, base);
    a.i(TAY, Imp);
    a.i(LDA, IzY(hi));
    a.i(CMP, Imm(0xFF));
    a.i(BEQ, Rel(none));
    a.i(STA, ab(NHI));
    a.i(LDA, IzY(lo));
    a.i(STA, ab(NLO));
    a.bind(got);
    a.i(LDA, abx(F_VALID));
    a.i(AND, Imm(!V_NONE));
    a.i(STA, abx(F_VALID));
    a.i(JMP, Abs(found.into()));
    a.bind(none);
    a.i(LDA, abx(F_VALID));
    a.i(ORA, Imm(V_NONE | V_STALE));
    a.i(STA, abx(F_VALID));
    a.i(RTS, Imp);
}

/// One step of the sequence whose offset is at IP + `slot` (`Seq::step`),
/// for the lane's `pos` field; if it moved, `bit` goes into DIRTY. Without
/// the sequence, on to `skip`.
fn step_inline(a: &mut Asm, slot: u8, pos: u16, bit: u8, skip: Label) {
    let (s_r, s_end, s_h, got) = (a.label(), a.label(), a.label(), a.label());
    a.i(LDY, Imm(slot));
    a.i(LDA, IzY(IP));
    a.i(BEQ, Rel(skip));
    a.i(TAY, Imp);
    a.i(LDA, abx(F_REL));
    a.i(BNE, Rel(s_r));
    // Held at or past the release point ($FF: none, never reached).
    a.i(LDA, abx(pos));
    a.i(CMP, IzY(IP));
    a.i(BCC, Rel(s_r));
    a.i(INY, Imp);
    a.i(INY, Imp);
    a.i(LDA, IzY(IP)); // S_HELD
    a.i(JMP, Abs(got.into()));
    a.bind(s_r);
    a.i(INY, Imp);
    a.i(LDA, abx(pos));
    a.i(CMP, IzY(IP)); // S_LAST
    a.i(BCS, Rel(s_end));
    a.i(ADC, Imm(1)); // C clear: pos + 1
    a.i(JMP, Abs(got.into()));
    a.bind(s_end);
    a.i(INY, Imp);
    a.i(INY, Imp);
    a.i(LDA, abx(F_REL));
    a.i(BEQ, Rel(s_h));
    a.i(INY, Imp);
    a.bind(s_h);
    a.i(LDA, IzY(IP)); // S_END_HELD or S_END_REL
    a.bind(got);
    a.i(CMP, abx(pos));
    a.i(BEQ, Rel(skip));
    a.i(STA, abx(pos));
    a.i(LDA, Imm(bit));
    a.i(ORA, Zp(DIRTY));
    a.i(STA, Zp(DIRTY));
}

/// If the instrument has the sequence whose offset is at IP + `slot`, sets
/// the lane's `pos` field to `routine(offset in Y, pos in T1)` and `bit`
/// in DIRTY if it moved; else skips to `skip`.
fn seq_call(a: &mut Asm, slot: u8, pos: u16, routine: Label, skip: Label, bit: u8) {
    a.i(LDY, Imm(slot));
    a.i(LDA, IzY(IP));
    a.i(BEQ, Rel(skip));
    a.i(TAY, Imp);
    a.i(LDA, abx(pos));
    a.i(STA, Zp(T1));
    a.i(JSR, Abs(routine.into()));
    a.i(CMP, abx(pos));
    a.i(BEQ, Rel(skip));
    a.i(STA, abx(pos));
    a.i(LDA, Imm(bit));
    a.i(ORA, Zp(DIRTY));
    a.i(STA, Zp(DIRTY));
}

/// `dst` = the sequence's value at the lane's `pos`, or `default` if the
/// instrument has no such sequence (MacroState::frame).
fn frame_value(a: &mut Asm, slot: u8, pos: u16, dst: u16, default: Am) {
    let (def, set) = (a.label(), a.label());
    a.i(LDY, Imm(slot));
    a.i(LDA, IzY(IP));
    a.i(BEQ, Rel(def));
    a.i(CLC, Imp);
    a.i(ADC, Imm(S_DATA));
    a.i(ADC, abx(pos));
    a.i(TAY, Imp);
    a.i(LDA, IzY(IP));
    a.i(JMP, Abs(set.into()));
    a.bind(def);
    a.i(LDA, default);
    a.bind(set);
    a.i(STA, ab(dst));
}
