//! The engine against the Rust driver, frame by frame, on songs written to
//! reach every path (macros, release tails, kits, envelopes, the triangle's
//! mute, noise, DPCM, a loop wrap; the VRC6's pulses and saw, T48); and the
//! assembler's opcodes against the core's list of official ones.

use super::asm::{Am, Asm, Op};
use super::compile::{compile, uses_vrc6, CompileError, FrameTick, Input};
use super::*;
use crate::driver::{Note, ParamId, LANES, LANE_DMC, LANE_NOISE, LANE_P1, LANE_P2, LANE_SAW, LANE_TRI, LANE_V1, LANE_V2};
use crate::instrument::{Instrument, KitZone, Seq, Vibrato, NONE};
use std::boxed::Box;
use std::vec::Vec;

/// A frame that differs: (frame, driver's writes, engine's).
type Diff = (usize, Vec<(u16, u8)>, Vec<(u16, u8)>);

/// What a comparison found.
#[derive(Debug)]
struct Outcome {
    frames: usize,
    matched: usize,
    /// The first frame that differs.
    first_bad: Option<Diff>,
    peak: u32,
    total: u64,
    writes: usize,
    /// DMC DMA stall cycles inside PLAY (counted in `peak` and `total`).
    stall: u64,
    /// Compiled for the VRC6 build.
    vrc6: bool,
}

/// The writes compared: the APU's, and the VRC6's for a VRC6 song (the
/// driver writes $9003 at power-up either way).
fn regs(w: &[(u16, u8)], vrc6: bool) -> Vec<(u16, u8)> {
    w.iter().filter(|x| if vrc6 { is_sound_reg(x.0) } else { (0x4000..=0x4017).contains(&x.0) }).copied().collect()
}

/// Runs the driver and the engine over `frames` frames and compares them.
fn compare(p: &mut Player, song: &Song, frames: usize) -> Result<Outcome, CompileError> {
    compare_with(p, song, &[frames], |_, _| {})
}

/// [`compare`] over spans of frames, `between(p, k)` after the `k`th span
/// (a stop, a play).
fn compare_with(p: &mut Player, song: &Song, spans: &[usize], mut between: impl FnMut(&mut Player, usize)) -> Result<Outcome, CompileError> {
    let mut ticks: Vec<FrameTick> = Vec::new();
    let mut traced: Vec<Vec<(u16, u8)>> = Vec::new();
    for (k, &n) in spans.iter().enumerate() {
        trace_player(p, song, n, |t, w| {
            ticks.push(*t);
            traced.push(w.to_vec());
        });
        between(p, k);
    }
    let frames = ticks.len();
    let d = &p.driver;
    let inp = Input { song, params: &d.params, mute: d.mute, solo: d.solo, samples: d.samples(), vrc6: d.vrc6 };
    let vrc6 = uses_vrc6(&inp);
    let want: Vec<Vec<(u16, u8)>> = traced.iter().map(|w| regs(w, vrc6)).collect();
    let eng = engine::build_for(vrc6);
    let mut data = std::vec![0u8; 0x8000 - (eng.song - 0x8000) as usize];
    let stats = compile(&inp, &ticks, eng.song, &mut data)?;
    let mut m = Box::new(Machine::new(&eng, &data[..stats.bytes]));
    let mut out = Outcome { frames, matched: 0, first_bad: None, peak: 0, total: 0, writes: 0, stall: 0, vrc6 };
    for (k, w) in want.iter().enumerate() {
        let mut got = Vec::new();
        if k == 0 {
            m.call(eng.init, 0, 0).expect("INIT runs");
            got.extend(m.writes().iter().map(|x| (x.0, x.1)));
        }
        // Each PLAY at its frame's cycle (the DMC's reader runs in between).
        m.wait_until(frame_cycle(k));
        let c = m.call(eng.play, 0, 0).expect("PLAY runs");
        got.extend(m.writes().iter().map(|x| (x.0, x.1)));
        out.stall += c.stall as u64;
        out.peak = out.peak.max(c.cycles);
        out.total += c.cycles as u64;
        out.writes += w.len();
        if got == *w {
            out.matched += 1;
        } else if out.first_bad.is_none() {
            out.first_bad = Some((k, w.clone(), got));
        }
    }
    Ok(out)
}

fn assert_same(o: &Outcome) {
    assert!(o.first_bad.is_none(), "first differing frame: {:x?}", o.first_bad);
    assert_eq!(o.matched, o.frames);
    assert!(o.writes > 0, "the song wrote something");
}

fn player(bpm: f64) -> Box<Player> {
    let mut p = Box::new(Player::new(48_000.0));
    p.set_bpm(bpm);
    p
}

fn seq(v: &[i8], lp: u8, rel: u8) -> Seq {
    Seq::new(v, lp, rel)
}

#[test]
fn every_official_opcode_the_assembler_emits_is_official() {
    use Op::*;
    let ops = [
        ADC, AND, ASL, BCC, BCS, BEQ, BIT, BMI, BNE, BPL, BRK, BVC, BVS, CLC, CLD, CLI, CLV, CMP, CPX, CPY, DEC, DEX, DEY, EOR, INC, INX, INY, JMP, JSR, LDA, LDX, LDY, LSR, NOP, ORA, PHA, PHP, PLA, PLP, ROL, ROR, RTI, RTS, SBC, SEC, SED, SEI, STA, STX, STY, TAX, TAY, TSX, TXA, TXS, TYA,
    ];
    let mut n = 0;
    let mut seen = [false; 256];
    for op in ops {
        for am in [Am::Imp, Am::Imm(1), Am::Zp(1), Am::ZpX(1), Am::ZpY(1), Am::Abs(0x1234.into()), Am::AbsX(0x1234.into()), Am::AbsY(0x1234.into()), Am::IzX(1), Am::IzY(1), Am::Ind(0x1234.into())] {
            if let Some(code) = super::asm::encoding(op, am) {
                assert!(crate::cpu6502::Cpu::is_official(code), "{op:?} {am:?} = {code:02x}");
                assert!(!seen[code as usize], "{code:02x} twice");
                seen[code as usize] = true;
                n += 1;
            }
        }
    }
    let mut a = Asm::new(0x8000);
    let l = a.here_label();
    for op in ops {
        if let Some(code) = super::asm::encoding(op, Am::Rel(l)) {
            assert!(crate::cpu6502::Cpu::is_official(code) && !seen[code as usize]);
            seen[code as usize] = true;
            n += 1;
        }
    }
    // Every official opcode, each once (the 6502 has 151).
    assert_eq!(n, 151);
}

#[test]
fn the_assembler_encodes_operands_and_branches() {
    let mut a = Asm::new(0x8000);
    let back = a.here_label();
    let fwd = a.label();
    a.i(Op::LDA, Am::Imm(0x12));
    a.i(Op::STA, Am::AbsX(0x4000.into()));
    a.i(Op::BNE, Am::Rel(back));
    a.i(Op::BEQ, Am::Rel(fwd));
    a.i(Op::JMP, Am::Abs(fwd.into()));
    a.bind(fwd);
    a.i(Op::RTS, Am::Imp);
    assert_eq!(a.finish(), &[0xA9, 0x12, 0x9D, 0x00, 0x40, 0xD0, 0xF9, 0xF0, 0x03, 0x4C, 0x0C, 0x80, 0x60]);
}

#[test]
fn plain_notes_volumes_and_unplayable_pitches() {
    let p1 = [
        Note { volume: Some(9), ..Note::new(0, 480, 69) },
        Note::new(480, 960, 72),
        Note::new(1000, 1010, 76), // shorter than a frame
        Note::new(1200, 1500, 20), // below the pulse's range: not played
        Note { volume: Some(0), ..Note::new(1600, 2000, 60) },
        Note::new(2000, 2400, 108),
    ];
    let p2 = [Note::new(240, 2200, 45), Note::new(2300, 2500, 33)];
    let tri = [Note::new(0, 700, 40), Note::new(700, 1900, 21), Note::new(1900, 2400, 100)];
    let mut lanes: [&[Note]; LANES] = [&[]; LANES];
    lanes[LANE_P1] = &p1;
    lanes[LANE_P2] = &p2;
    lanes[LANE_TRI] = &tri;
    let song = Song::plain(lanes);
    let mut p = player(150.0);
    p.driver.params.set(LANE_P1, ParamId::Volume, 11);
    p.driver.params.set(LANE_P2, ParamId::Duty, 1);
    p.driver.params.set(LANE_P2, ParamId::Sweep, -3);
    p.driver.params.set(LANE_P2, ParamId::SweepRate, 5);
    p.play();
    let o = compare(&mut p, &song, 80).unwrap();
    assert_same(&o);
}

fn bank() -> [Instrument; 6] {
    // 0: volume with loop and release, arpeggio at speed 2, a duty macro.
    let lead = Instrument {
        volume: seq(&[15, 12, 10, 8, 9, 8, 6, 4, 2, 0], 4, 5),
        arp: seq(&[0, 4, 7, 12], 0, NONE),
        duty: seq(&[2, 4, 8, 12], 2, NONE),
        arp_speed: 2,
        ..Instrument::PLAIN
    };
    // 1: a decay without release (ends at once), negative arpeggio.
    let pluck = Instrument { volume: seq(&[15, 10, 6, 3, 1, 0], NONE, NONE), arp: seq(&[12, 0, -12], NONE, NONE), ..Instrument::PLAIN };
    // 2: a triangle gate: the volume macro mutes and unmutes.
    let gate = Instrument { volume: seq(&[15, 0, 15, 15, 0], 0, NONE), ..Instrument::PLAIN };
    // 3: noise hat: short mode by the duty macro, an arpeggio, a release tail.
    let hat = Instrument { volume: seq(&[14, 9, 5, 7, 3, 1], NONE, 2), arp: seq(&[-3, 2, 20, -20], NONE, NONE), duty: seq(&[1, 0, 1], 1, NONE), ..Instrument::PLAIN };
    // 4: a long release whose loop is after the release point.
    let pad = Instrument { volume: seq(&[4, 8, 12, 10, 8, 6, 5, 4], 6, 2), ..Instrument::PLAIN };
    // 5: a kit: low notes the pluck, the rest the hat, top notes plain.
    let mut kit = Instrument::PLAIN;
    kit.kit_len = 3;
    kit.kit[0] = Some(KitZone { top: 40, inst: 1, fixed_pitch: NONE });
    kit.kit[1] = Some(KitZone { top: 80, inst: 3, fixed_pitch: 60 });
    kit.kit[2] = Some(KitZone { top: 100, inst: 5, fixed_pitch: NONE }); // a kit in a kit: plain
    [lead, pluck, gate, hat, pad, kit]
}

#[test]
fn macros_release_tails_and_kits() {
    let bank = bank();
    let p1 = [
        Note { inst: 0, ..Note::new(0, 600, 64) },
        Note { inst: 0, volume: Some(7), ..Note::new(800, 1500, 67) },
        Note { inst: 1, ..Note::new(1600, 1900, 72) },
        Note { inst: 4, ..Note::new(2000, 2100, 60) },
        Note { inst: 4, ..Note::new(2700, 3800, 62) },
    ];
    let p2 = [Note { inst: 4, ..Note::new(100, 400, 55) }, Note { inst: 1, ..Note::new(500, 3000, 57) }];
    let tri = [Note { inst: 2, ..Note::new(0, 1200, 45) }, Note { inst: 0, ..Note::new(1300, 2600, 52) }];
    let noise = [
        Note { inst: 3, ..Note::new(0, 100, 60) },
        Note { inst: 5, ..Note::new(240, 300, 30) },
        Note { inst: 5, ..Note::new(480, 600, 70) },
        Note { inst: 5, volume: Some(5), ..Note::new(720, 800, 90) },
        Note { inst: 3, ..Note::new(960, 2000, 40) },
    ];
    let mut lanes: [&[Note]; LANES] = [&[]; LANES];
    lanes[LANE_P1] = &p1;
    lanes[LANE_P2] = &p2;
    lanes[LANE_TRI] = &tri;
    lanes[LANE_NOISE] = &noise;
    let song = Song { instruments: &bank, ..Song::plain(lanes) };
    for (env, vol) in [(0, 15), (0, 6), (1, 9), (2, 4)] {
        let mut p = player(140.0);
        for lane in [LANE_P1, LANE_P2, LANE_NOISE] {
            p.driver.params.set(lane, ParamId::Envelope, env);
            p.driver.params.set(lane, ParamId::Volume, vol);
        }
        p.play();
        let o = compare(&mut p, &song, 140).unwrap();
        assert_same(&o);
    }
}

#[test]
fn noise_controls_and_lane_instruments() {
    let bank = bank();
    let noise = [Note::new(0, 300, 50), Note::new(300, 600, 80), Note { volume: Some(3), ..Note::new(700, 900, 20) }];
    let mut lanes: [&[Note]; LANES] = [&[]; LANES];
    lanes[LANE_NOISE] = &noise;
    let mut song = Song { instruments: &bank, ..Song::plain(lanes) };
    for (inst, period, mode) in [(NONE, -1, 0), (NONE, 4, 1), (3, 12, 0), (3, -1, 1)] {
        song.lane_inst[LANE_NOISE] = inst;
        let mut p = player(120.0);
        p.driver.params.set(LANE_NOISE, ParamId::NoisePeriod, period);
        p.driver.params.set(LANE_NOISE, ParamId::NoiseMode, mode);
        p.play();
        assert_same(&compare(&mut p, &song, 60).unwrap());
    }
}

#[test]
fn dpcm_notes_samples_and_loop() {
    let dmc = [Note::new(0, 200, 36), Note::new(240, 480, 37), Note::new(480, 490, 38), Note::new(720, 1400, 41), Note::new(1500, 1700, 61)];
    let mut lanes: [&[Note]; LANES] = [&[]; LANES];
    lanes[LANE_DMC] = &dmc;
    let song = Song::plain(lanes);
    for (sample, lp, rate) in [(-1, 0, 15), (-1, 1, 9), (2, 1, 3)] {
        let mut p = player(150.0);
        p.driver.params.set(LANE_DMC, ParamId::Sample, sample);
        p.driver.params.set(LANE_DMC, ParamId::Loop, lp);
        p.driver.params.set(LANE_DMC, ParamId::Rate, rate);
        p.play();
        assert_same(&compare(&mut p, &song, 50).unwrap());
    }
}

/// Spec D-05 and S-03: a playing DMC sample halts the CPU 3 or 4 cycles
/// per byte its reader fetches, and PLAY's cycles count them.
#[test]
fn dmc_dma_stalls_are_counted_in_play() {
    let bank = bank();
    let p1 = [Note { inst: 0, ..Note::new(0, 4000, 64) }];
    let dmc = [Note::new(0, 4000, 36)];
    let mut lanes: [&[Note]; LANES] = [&[]; LANES];
    lanes[LANE_P1] = &p1;
    lanes[LANE_DMC] = &dmc;
    let song = Song { instruments: &bank, ..Song::plain(lanes) };
    // A looping sample at the fastest rate (a byte every 8 × 54 cycles).
    let mut p = player(150.0);
    p.driver.params.set(LANE_DMC, ParamId::Loop, 1);
    p.driver.params.set(LANE_DMC, ParamId::Rate, 15);
    p.play();
    let o = compare(&mut p, &song, 200).unwrap();
    assert_same(&o);
    let fetches = o.total / 432 + o.frames as u64;
    assert!(o.stall > 0 && o.stall >= 3 * (o.total / 432).saturating_sub(o.frames as u64) && o.stall <= 4 * fetches, "{} stall cycles in {} cycles", o.stall, o.total);
    // Without the DMC: none.
    lanes[LANE_DMC] = &[];
    let song = Song { instruments: &bank, ..Song::plain(lanes) };
    let mut p = player(150.0);
    p.play();
    let o = compare(&mut p, &song, 200).unwrap();
    assert_eq!(o.stall, 0);
}

/// Stopping releases every lane at the next frame (tails ring out), as the
/// driver does with no note auditioned (an export has none); playing again
/// starts the notes running at that point, as after a seek.
#[test]
fn stop_and_play_again() {
    let bank = bank();
    let p1 = [Note { inst: 4, ..Note::new(0, 2000, 60) }, Note { inst: 0, ..Note::new(2000, 4000, 64) }];
    let tri = [Note::new(0, 4000, 45)];
    let v1 = [Note { inst: 1, ..Note::new(0, 4000, 62) }];
    let saw = [Note::new(0, 4000, 40)];
    let mut lanes: [&[Note]; LANES] = [&[]; LANES];
    lanes[LANE_P1] = &p1;
    lanes[LANE_TRI] = &tri;
    for vrc6 in [false, true] {
        if vrc6 {
            lanes[LANE_V1] = &v1;
            lanes[LANE_SAW] = &saw;
        }
        let song = Song { instruments: &bank, ..Song::plain(lanes) };
        let mut p = player(130.0);
        p.play();
        let o = compare_with(&mut p, &song, &[30, 50, 60, 5, 20], |p, k| if k % 2 == 0 { p.stop() } else { p.play() }).unwrap();
        assert_eq!(o.vrc6, vrc6);
        assert_same(&o);
    }
}

#[test]
fn a_loop_wrap_and_a_note_wanted_again_in_its_tail() {
    // The pad's tail outlives the loop: at the wrap the same note (same start,
    // same pitch) is wanted again while it is still releasing: a hold.
    let bank = bank();
    let p1 = [Note { inst: 4, ..Note::new(0, 400, 60) }];
    let tri = [Note::new(0, 10, 50), Note::new(600, 900, 57)];
    let mut lanes: [&[Note]; LANES] = [&[]; LANES];
    lanes[LANE_P1] = &p1;
    lanes[LANE_TRI] = &tri;
    let song = Song { instruments: &bank, ..Song::plain(lanes) };
    let mut p = player(150.0);
    p.set_loop_end(960.0);
    p.play();
    let o = compare(&mut p, &song, 200).unwrap();
    assert_same(&o);
}

#[test]
fn mute_and_solo_leave_lanes_silent() {
    let p1 = [Note::new(0, 900, 69)];
    let p2 = [Note::new(0, 900, 64)];
    let mut lanes: [&[Note]; LANES] = [&[]; LANES];
    lanes[LANE_P1] = &p1;
    lanes[LANE_P2] = &p2;
    let song = Song::plain(lanes);
    for (mute, solo) in [(1, 0), (0, 2)] {
        let mut p = player(150.0);
        p.driver.mute = mute;
        p.driver.solo = solo;
        p.play();
        assert_same(&compare(&mut p, &song, 30).unwrap());
    }
}

#[test]
fn vibrato_with_delay_fade_arpeggio_and_tails() {
    let bank = [
        // Delay and fade-in, then a 6-frame period, a release tail.
        Instrument { vibrato: Vibrato { depth: 40, period: 6, delay: 8 }, volume: seq(&[15, 13, 11, 9, 7, 5, 3, 1, 0], NONE, 3), ..Instrument::PLAIN },
        // No delay, an arpeggio on top.
        Instrument { vibrato: Vibrato { depth: 25, period: 5, delay: 0 }, arp: seq(&[0, 7, 12], 0, NONE), ..Instrument::PLAIN },
        // Deep and slow.
        Instrument { vibrato: Vibrato { depth: 100, period: 13, delay: 3 }, ..Instrument::PLAIN },
    ];
    let p1 = [Note { inst: 0, ..Note::new(0, 1500, 69) }, Note { inst: 1, ..Note::new(1600, 2600, 76) }, Note { inst: 2, ..Note::new(2700, 4000, 34) }];
    let p2 = [Note { inst: 2, ..Note::new(0, 2000, 108) }, Note { inst: 0, ..Note::new(2000, 3000, 57) }];
    let tri = [Note { inst: 0, ..Note::new(0, 1900, 45) }, Note { inst: 1, ..Note::new(2000, 4000, 22) }];
    let noise = [Note { inst: 0, ..Note::new(0, 900, 50) }];
    let mut lanes: [&[Note]; LANES] = [&[]; LANES];
    lanes[LANE_P1] = &p1;
    lanes[LANE_P2] = &p2;
    lanes[LANE_TRI] = &tri;
    lanes[LANE_NOISE] = &noise;
    let song = Song { instruments: &bank, ..Song::plain(lanes) };
    let mut p = player(130.0);
    p.play();
    assert_same(&compare(&mut p, &song, 160).unwrap());
}

/// The presets' scoops (Portamento Lead, Cello, Flute, Brass, Trumpet): a
/// pitch macro that returns to 0 before a delayed vibrato starts, on every
/// channel with a period, with an arpeggio, a release tail and a retrigger
/// inside the slide; and a pitch macro that stays off 0 under the vibrato.
#[test]
fn pitch_macros_with_vibrato_on_both_chips() {
    let bank = [
        // Portamento Lead: -3 semitones, back by 1/2 a frame; vibrato after 20 frames.
        Instrument { volume: seq(&[13, 14, 15, 13, 12, 9, 6, 3, 0], NONE, 4), pitch: seq(&[-48, 8, 8, 8, 8, 8, 8], NONE, NONE), duty: seq(&[4, 8], NONE, NONE), vibrato: Vibrato { depth: 16, period: 6, delay: 20 }, ..Instrument::PLAIN },
        // Cello: a short scoop, a looping duty, vibrato after 10 frames.
        Instrument { volume: seq(&[4, 6, 8, 9, 10, 11, 12, 12, 11, 9, 7, 5, 3, 2, 1, 0], NONE, 7), pitch: seq(&[-6, 2, 2, 2], NONE, NONE), duty: seq(&[4, 4, 5, 5], 2, NONE), vibrato: Vibrato { depth: 22, period: 6, delay: 10 }, ..Instrument::PLAIN },
        // A scoop with an arpeggio, the vibrato's delay as short as the scoop.
        Instrument { pitch: seq(&[-24, 6, 6, 6, 6], NONE, NONE), arp: seq(&[0, 12], 0, NONE), vibrato: Vibrato { depth: 14, period: 5, delay: 5 }, ..Instrument::PLAIN },
    ];
    let p1 = [Note { inst: 0, ..Note::new(0, 1500, 69) }, Note { inst: 1, ..Note::new(1500, 1530, 72) }, Note { inst: 0, ..Note::new(1560, 3000, 60) }];
    let p2 = [Note { inst: 1, ..Note::new(0, 2000, 57) }, Note { inst: 2, ..Note::new(2100, 3200, 64) }];
    let tri = [Note { inst: 2, ..Note::new(0, 1900, 45) }, Note { inst: 0, ..Note::new(2000, 4000, 40) }];
    let v1 = [Note { inst: 0, ..Note::new(0, 2600, 62) }];
    let v2 = [Note { inst: 2, ..Note::new(0, 900, 70) }, Note { inst: 1, ..Note::new(1000, 3500, 66) }];
    let saw = [Note { inst: 1, ..Note::new(0, 700, 48) }, Note { inst: 0, volume: Some(9), ..Note::new(800, 3000, 40) }];
    let mut lanes: [&[Note]; LANES] = [&[]; LANES];
    lanes[LANE_P1] = &p1;
    lanes[LANE_P2] = &p2;
    lanes[LANE_TRI] = &tri;
    let song = Song { instruments: &bank, ..Song::plain(lanes) };
    let mut p = player(120.0);
    p.play();
    let o = compare(&mut p, &song, 260).unwrap();
    assert!(!o.vrc6);
    assert_same(&o);
    lanes[LANE_V1] = &v1;
    lanes[LANE_V2] = &v2;
    lanes[LANE_SAW] = &saw;
    let song = Song { instruments: &bank, ..Song::plain(lanes) };
    let mut p = player(120.0);
    p.play();
    let o = compare(&mut p, &song, 260).unwrap();
    assert!(o.vrc6);
    assert_same(&o);
}

/// A pitch macro that stays off 0 while the vibrato moves (a slide with
/// vibrato from the first frame, a detuned voice with a delayed one): the
/// driver's pitch is then their float sum, from the instrument's own
/// tables per vibrato phase.
#[test]
fn a_pitch_macro_and_vibrato_at_once() {
    let bank = [
        // Slides down 1 semitone a frame with vibrato from the start.
        Instrument { pitch: seq(&[-16], 0, NONE), vibrato: Vibrato { depth: 30, period: 6, delay: 0 }, ..Instrument::PLAIN },
        // Detuned by -3/16, then vibrato after 4 frames; a release tail.
        Instrument { pitch: seq(&[-3, 0], NONE, NONE), volume: seq(&[15, 12, 10, 8, 6, 4, 2, 0], 2, 3), vibrato: Vibrato { depth: 25, period: 5, delay: 4 }, ..Instrument::PLAIN },
    ];
    let p1 = [Note { inst: 0, ..Note::new(0, 960, 90) }, Note { inst: 1, ..Note::new(1000, 2000, 60) }];
    let tri = [Note { inst: 1, ..Note::new(0, 1500, 45) }];
    let v1 = [Note { inst: 1, ..Note::new(0, 1800, 62) }];
    let saw = [Note { inst: 0, ..Note::new(0, 700, 70) }, Note { inst: 1, ..Note::new(800, 1800, 41) }];
    let mut lanes: [&[Note]; LANES] = [&[]; LANES];
    lanes[LANE_P1] = &p1;
    lanes[LANE_TRI] = &tri;
    lanes[LANE_V1] = &v1;
    lanes[LANE_SAW] = &saw;
    let song = Song { instruments: &bank, ..Song::plain(lanes) };
    let mut p = player(120.0);
    p.play();
    let o = compare(&mut p, &song, 200).unwrap();
    assert!(o.vrc6);
    assert_same(&o);
}

#[test]
fn a_pitch_macro_with_vibrato_and_a_release_point_is_refused() {
    // Its period would depend on when the note is released, not only on the
    // note and the frame (no envelope can hold it).
    for (pitch, arp) in [(seq(&[-16, 2], NONE, 0), Seq::EMPTY), (seq(&[-16, 2], NONE, NONE), seq(&[0, 12], 0, 1))] {
        let both = [Instrument { pitch, arp, vibrato: Vibrato { depth: 30, period: 6, delay: 0 }, ..Instrument::PLAIN }];
        let n = [Note { inst: 0, ..Note::new(0, 960, 60) }];
        let mut lanes: [&[Note]; LANES] = [&[]; LANES];
        lanes[LANE_P1] = &n;
        let song = Song { instruments: &both, ..Song::plain(lanes) };
        let mut p = player(150.0);
        p.play();
        assert_eq!(compare(&mut p, &song, 4).unwrap_err(), CompileError::Unsupported("a pitch macro with vibrato and a release point on the pitch or arpeggio"));
    }
}

#[test]
fn pitch_macros_slide_clamp_and_release_on_both_chips() {
    let bank = [
        // A slide down held at its last step: -1 semitone a frame, to the clamp (-96).
        Instrument { pitch: seq(&[-16], NONE, NONE), ..Instrument::PLAIN },
        // A blip that returns, with an arpeggio and a volume tail.
        Instrument { pitch: seq(&[24, -12, -12, 0], NONE, NONE), arp: seq(&[0, 7], 0, NONE), volume: seq(&[15, 12, 9, 6, 3, 0], NONE, 2), ..Instrument::PLAIN },
        // A rise that loops until the release, then falls (release point, fine steps).
        Instrument { pitch: seq(&[3, 1, -2, -5, -7], 0, 2), volume: seq(&[15, 15, 10, 5, 0], 1, 1), ..Instrument::PLAIN },
        // Up 1/16 a frame, held: a long slow rise to the clamp (+96).
        Instrument { pitch: seq(&[0, 0, 16], 2, NONE), duty: seq(&[2, 6], 0, NONE), ..Instrument::PLAIN },
    ];
    let p1 = [Note { inst: 0, ..Note::new(0, 5000, 100) }, Note { inst: 2, ..Note::new(5100, 5600, 60) }];
    let p2 = [Note { inst: 1, ..Note::new(0, 400, 64) }, Note { inst: 1, volume: Some(6), ..Note::new(480, 800, 52) }, Note { inst: 3, ..Note::new(900, 4000, 40) }];
    let tri = [Note { inst: 2, ..Note::new(0, 900, 45) }, Note { inst: 1, ..Note::new(1000, 1400, 50) }];
    let noise = [Note { inst: 0, ..Note::new(0, 500, 60) }];
    let v1 = [Note { inst: 3, ..Note::new(0, 4000, 30) }];
    let v2 = [Note { inst: 2, ..Note::new(0, 600, 70) }, Note { inst: 0, ..Note::new(700, 3500, 90) }];
    let saw = [Note { inst: 1, ..Note::new(0, 700, 48) }, Note { inst: 2, volume: Some(9), ..Note::new(800, 2000, 40) }];
    let mut lanes: [&[Note]; LANES] = [&[]; LANES];
    lanes[LANE_P1] = &p1;
    lanes[LANE_P2] = &p2;
    lanes[LANE_TRI] = &tri;
    lanes[LANE_NOISE] = &noise;
    let song_2a03 = Song { instruments: &bank, ..Song::plain(lanes) };
    let mut p = player(120.0);
    p.play();
    let o = compare(&mut p, &song_2a03, 380).unwrap();
    assert!(!o.vrc6);
    assert_same(&o);
    lanes[LANE_V1] = &v1;
    lanes[LANE_V2] = &v2;
    lanes[LANE_SAW] = &saw;
    let song = Song { instruments: &bank, ..Song::plain(lanes) };
    let mut p = player(120.0);
    p.play();
    let o = compare(&mut p, &song, 380).unwrap();
    assert!(o.vrc6);
    assert_same(&o);
}

#[test]
fn the_engine_fits_its_budgets() {
    let e = engine::build();
    // Spec §6.3 (the 2A03 code limit as amended on 2026-12-04): engine code
    // ≤ 3,000 bytes, ≤ 16 zero page, ≤ 160 RAM.
    std::println!("2A03 build: {} bytes of code, {} of RAM", e.code().len(), e.ram_bytes());
    assert!(e.code().len() <= 3000, "{} bytes", e.code().len());
    const { assert!(engine::ZP_BYTES <= 16) };
    const { assert!(engine::RAM_BYTES <= 160) };
    // All five lanes busy with macros every frame: the per-frame cost.
    let bank = bank();
    let a = [Note { inst: 0, ..Note::new(0, 4000, 64) }];
    let b = [Note { inst: 0, ..Note::new(0, 4000, 67) }];
    let t = [Note { inst: 0, ..Note::new(0, 4000, 52) }];
    let nz: Vec<Note> = (0..40).map(|i| Note { inst: 3, ..Note::new(i * 100, i * 100 + 50, 60) }).collect();
    let d: Vec<Note> = (0..40).map(|i| Note::new(i * 100, i * 100 + 50, 36 + (i % 4) as u8)).collect();
    let mut lanes: [&[Note]; LANES] = [&[]; LANES];
    lanes[LANE_P1] = &a;
    lanes[LANE_P2] = &b;
    lanes[LANE_TRI] = &t;
    lanes[LANE_NOISE] = &nz;
    lanes[LANE_DMC] = &d;
    let song = Song { instruments: &bank, ..Song::plain(lanes) };
    let mut p = player(150.0);
    p.play();
    let o = compare(&mut p, &song, 100).unwrap();
    assert_same(&o);
    // A worst case, not a song: every lane's macros move on every frame.
    // The spec's budget is for the corpus (crates/ui/tests/engine6502.rs);
    // here, the hard limit: PLAY ends well inside the frame (S-03).
    std::println!("every lane busy: average {} cycles, peak {}", o.total / o.frames as u64, o.peak);
    assert!(o.peak < 29_780 / 4, "peak {}", o.peak);
}

/// VRC6 instruments: duty macros (the 16ths mapped to the VRC6's eight
/// duties), volume with loop and release, arpeggio, vibrato.
fn vrc6_bank() -> [Instrument; 4] {
    let sweep = Instrument { duty: seq(&[1, 3, 5, 8, 12, 16, 0], 2, NONE), volume: seq(&[15, 11, 8, 10, 6, 3, 0], 2, 4), arp: seq(&[0, 12, 7], 0, NONE), ..Instrument::PLAIN };
    let decay = Instrument { volume: seq(&[15, 14, 12, 9, 7, 4, 2, 1, 0], NONE, NONE), ..Instrument::PLAIN };
    let vib = Instrument { vibrato: Vibrato { depth: 30, period: 7, delay: 5 }, volume: seq(&[15, 12, 13, 12], 1, 3), ..Instrument::PLAIN };
    let arp = Instrument { arp: seq(&[0, 3, 7, 12, -12], 0, NONE), arp_speed: 3, ..Instrument::PLAIN };
    [sweep, decay, vib, arp]
}

#[test]
fn vrc6_pulses_and_saw_write_the_same_registers_every_frame() {
    let bank = vrc6_bank();
    // Pulse 1: macros, a low note the 2A03 pulse can't play, per-note volumes.
    let v1 = [
        Note { inst: 0, ..Note::new(0, 700, 60) },
        Note { inst: 1, volume: Some(9), ..Note::new(800, 1200, 24) },
        Note { inst: 2, ..Note::new(1300, 2600, 69) },
        Note { inst: 3, volume: Some(4), ..Note::new(2700, 3500, 45) },
        Note::new(3600, 3700, 120),
    ];
    // Pulse 2: plain notes, the lane's duty and volume.
    let v2 = [Note::new(0, 500, 64), Note { volume: Some(0), ..Note::new(600, 900, 66) }, Note { volume: Some(12), ..Note::new(1000, 3000, 21) }];
    // Saw: per-note volumes (its rate), a volume macro on top, vibrato, arpeggio.
    let saw = [
        Note::new(0, 400, 48),
        Note { volume: Some(7), ..Note::new(480, 900, 50) },
        Note { inst: 1, volume: Some(11), ..Note::new(960, 1500, 36) },
        Note { inst: 2, ..Note::new(1600, 2800, 40) },
        Note { inst: 3, volume: Some(15), ..Note::new(2900, 3600, 52) },
        Note { inst: 0, volume: Some(2), ..Note::new(3600, 3900, 24) },
    ];
    let p1 = [Note { inst: 0, ..Note::new(0, 2000, 72) }];
    let mut lanes: [&[Note]; LANES] = [&[]; LANES];
    lanes[LANE_P1] = &p1;
    lanes[LANE_V1] = &v1;
    lanes[LANE_V2] = &v2;
    lanes[LANE_SAW] = &saw;
    let song = Song { instruments: &bank, ..Song::plain(lanes) };
    // The lane controls: duty (8 = the mode bit), volume, the saw's rate (above 42 it wraps).
    for (duty, vol, rate) in [(7, 12, 42), (8, 15, 63), (0, 5, 20), (3, 0, 0)] {
        let mut p = player(130.0);
        p.driver.params.set(LANE_V2, ParamId::Duty, duty);
        p.driver.params.set(LANE_V1, ParamId::Volume, vol);
        p.driver.params.set(LANE_V2, ParamId::Volume, 15 - vol);
        p.driver.params.set(LANE_SAW, ParamId::Rate, rate);
        p.play();
        let o = compare(&mut p, &song, 220).unwrap();
        assert!(o.vrc6, "compiled for the VRC6 build");
        assert_same(&o);
    }
}

#[test]
fn vrc6_power_up_tails_mute_and_a_missing_chip() {
    let bank = vrc6_bank();
    let v1 = [Note { inst: 0, ..Note::new(0, 300, 62) }, Note { inst: 2, ..Note::new(300, 500, 62) }];
    let saw = [Note { inst: 0, ..Note::new(0, 250, 43) }, Note { inst: 0, ..Note::new(600, 700, 43) }];
    let mut lanes: [&[Note]; LANES] = [&[]; LANES];
    lanes[LANE_V1] = &v1;
    lanes[LANE_SAW] = &saw;
    let song = Song { instruments: &bank, ..Song::plain(lanes) };
    // Frame 0 starts with the driver's power-up writes, $9003 = $00 last.
    let mut p = player(150.0);
    p.play();
    let mut first = Vec::new();
    trace_player(&mut p, &song, 1, |_, w| first.extend_from_slice(w));
    assert_eq!(&first[..6], &[(0x4015, 0x0F), (0x4017, 0x40), (0x4001, 0x08), (0x4005, 0x08), (0x4008, 0x80), (0x9003, 0x00)]);
    let mut p = player(150.0);
    p.set_loop_end(960.0);
    p.play();
    assert_same(&compare(&mut p, &song, 120).unwrap());
    // Muted or soloed away, the VRC6 lanes play nothing; without the chip,
    // a 2A03 song (the 2A03 build) and nothing of the VRC6's.
    for (mute, solo, chip) in [(1 << LANE_SAW, 0, true), (0, 1 << LANE_V1, true), (0, 0, false)] {
        let mut p = player(150.0);
        p.driver.mute = mute;
        p.driver.solo = solo;
        p.driver.vrc6 = chip;
        p.play();
        let o = compare(&mut p, &song, 60).unwrap();
        assert_eq!(o.vrc6, chip, "the VRC6 build only with the chip");
        if chip {
            assert_same(&o);
        } else {
            assert!(o.first_bad.is_none() && o.matched == o.frames);
        }
    }
}

#[test]
fn the_vrc6_engine_fits_its_budgets() {
    let e = engine::build_for(true);
    // Spec §6.3, + VRC6: engine code ≤ 3,600 bytes (the owner, 2026-12-04), ≤ 16 zero page, ≤ 200 RAM.
    std::println!("VRC6 build: {} bytes of code, {} of RAM", e.code().len(), e.ram_bytes());
    assert!(e.code().len() <= 3600, "{} bytes", e.code().len());
    assert!(e.ram_bytes() <= 200);
    const { assert!(engine::RAM_BYTES_VRC6 <= 200) };
    // All eight lanes busy with macros every frame: the per-frame cost.
    let bank = bank();
    let vb = vrc6_bank();
    let insts: Vec<Instrument> = bank.iter().chain(vb.iter()).copied().collect();
    let a = [Note { inst: 0, ..Note::new(0, 4000, 64) }];
    let b = [Note { inst: 0, ..Note::new(0, 4000, 67) }];
    let t = [Note { inst: 0, ..Note::new(0, 4000, 52) }];
    let nz: Vec<Note> = (0..40).map(|i| Note { inst: 3, ..Note::new(i * 100, i * 100 + 50, 60) }).collect();
    let d: Vec<Note> = (0..40).map(|i| Note::new(i * 100, i * 100 + 50, 36 + (i % 4) as u8)).collect();
    let v1 = [Note { inst: 6, ..Note::new(0, 4000, 60) }];
    let v2 = [Note { inst: 8, ..Note::new(0, 4000, 64) }];
    let sw: Vec<Note> = (0..20).map(|i| Note { inst: 6 + (i % 4) as u8, ..Note::new(i * 200, i * 200 + 150, 40 + (i % 5) as u8) }).collect();
    let mut lanes: [&[Note]; LANES] = [&[]; LANES];
    lanes[LANE_P1] = &a;
    lanes[LANE_P2] = &b;
    lanes[LANE_TRI] = &t;
    lanes[LANE_NOISE] = &nz;
    lanes[LANE_DMC] = &d;
    lanes[LANE_V1] = &v1;
    lanes[LANE_V2] = &v2;
    lanes[LANE_SAW] = &sw;
    let song = Song { instruments: &insts, ..Song::plain(lanes) };
    let mut p = player(150.0);
    p.play();
    let o = compare(&mut p, &song, 100).unwrap();
    assert_same(&o);
    // A worst case, not a song (the corpus budget: crates/ui/tests/engine6502.rs);
    // here the hard limit: PLAY ends well inside the frame (S-03).
    std::println!("every lane busy (VRC6): average {} cycles, peak {}", o.total / o.frames as u64, o.peak);
    assert!(o.peak < 29_780 / 3, "peak {}", o.peak);
}

/// Song data that would pass $FFFF is refused (it doesn't fit the 6502's
/// address space), never wrapped: whatever buffer the caller hands over.
#[test]
fn song_data_past_the_address_space_is_refused() {
    let bank = [Instrument { vibrato: Vibrato { depth: 40, period: 6, delay: 2 }, ..Instrument::PLAIN }];
    let p1: Vec<Note> = (0..40).map(|i| Note { inst: 0, ..Note::new(i * 120, i * 120 + 100, 40 + (i % 30) as u8) }).collect();
    let mut lanes: [&[Note]; LANES] = [&[]; LANES];
    lanes[LANE_P1] = &p1;
    let song = Song { instruments: &bank, ..Song::plain(lanes) };
    let mut p = player(150.0);
    p.play();
    let mut ticks: Vec<FrameTick> = Vec::new();
    trace_player(&mut p, &song, 400, |t, _| ticks.push(*t));
    let d = &p.driver;
    let inp = Input { song: &song, params: &d.params, mute: d.mute, solo: d.solo, samples: d.samples(), vrc6: d.vrc6 };
    let mut out = std::vec![0u8; 0x10000];
    let n = compile(&inp, &ticks, 0x8000, &mut out).unwrap().bytes;
    // The same data loaded so that it ends exactly at $FFFF fits; one byte later doesn't.
    let fit = (0x10000 - n) as u16;
    assert_eq!(compile(&inp, &ticks, fit, &mut out).unwrap().bytes, n);
    for base in [fit + 1, fit + 37, 0xFFF0, 0xFFFF] {
        assert_eq!(compile(&inp, &ticks, base, &mut out).unwrap_err(), CompileError::TooBig, "at ${base:04X}");
    }
}

/// The machine's DMC reader: a byte every 8 output clocks once playing,
/// none left pending after idle time, none once stopped.
#[test]
fn the_dmc_reader_fetches_a_byte_every_eight_clocks() {
    let mut d = DmcReader { bits: 8, ..DmcReader::default() };
    d.write(0x4010, 0x4F, 0); // loop, rate 15: 54 cycles a clock
    d.write(0x4013, 1, 0); // 17 bytes
    d.write(0x4015, 0x1F, 0);
    let mut fetches = 0;
    let mut c = 0;
    for to in [1_000u64, 5_000, 29_780, 59_561, 100_000] {
        while c < to {
            if d.wants(c).is_some() {
                d.fetched();
                fetches += 1;
            }
            c += 1;
        }
        assert!(d.wants(to).is_none() || d.next - 54 == to, "a byte pending at {to}");
    }
    // The first at the enable; then one at the end of each output byte:
    // the 8th clock (the first period still the power-up rate's, 428
    // cycles: 428 + 7 × 54 − 54 = 752), then every 8 × 54 cycles.
    assert_eq!(fetches, 1 + 1 + (100_000 - 1 - 752) / 432);
    let mut e = DmcReader { bits: 8, ..DmcReader::default() };
    e.write(0x4010, 0x4F, 0);
    e.write(0x4013, 1, 0);
    e.write(0x4015, 0x1F, 0);
    e.idle(0, 100_000);
    assert!(e.wants(100_000).is_none() || e.next - 54 == 100_000, "idle leaves nothing pending");
    e.write(0x4015, 0x0F, 100_000);
    e.idle(100_000, 200_000);
    assert!(e.wants(200_000).is_none(), "stopped");
}

/// The loop event: compiled to the end of pass 2 with a loop to pass 2's
/// first frame, the engine's pass 3 is the driver's pass 2, frame for
/// frame (and passes 1 and 2 are the driver's own).
#[test]
fn the_loop_event_replays_from_the_loop_frame() {
    let bank = bank();
    let p1 = [Note { inst: 0, ..Note::new(0, 300, 64) }, Note { inst: 1, ..Note::new(480, 700, 67) }];
    let tri = [Note::new(120, 600, 45)];
    let v1 = [Note { inst: 2, ..Note::new(0, 400, 60) }];
    let mut lanes: [&[Note]; LANES] = [&[]; LANES];
    lanes[LANE_P1] = &p1;
    lanes[LANE_TRI] = &tri;
    lanes[LANE_V1] = &v1;
    let song = Song { instruments: &bank, ..Song::plain(lanes) };
    let mut p = player(150.0);
    p.set_loop_end(960.0);
    p.play();
    let mut ticks: Vec<FrameTick> = Vec::new();
    let mut traced: Vec<Vec<(u16, u8)>> = Vec::new();
    trace_player(&mut p, &song, 200, |t, w| {
        ticks.push(*t);
        traced.push(regs(w, true));
    });
    let wraps: Vec<usize> = (1..ticks.len()).filter(|&k| ticks[k].pos < ticks[k - 1].pos).collect();
    let (f1, f2) = (wraps[0], wraps[1]);
    let d = &p.driver;
    let inp = Input { song: &song, params: &d.params, mute: d.mute, solo: d.solo, samples: d.samples(), vrc6: d.vrc6 };
    let eng = engine::build_for(uses_vrc6(&inp));
    let mut data = std::vec![0u8; 0x8000 - (eng.song - 0x8000) as usize];
    let st = super::compile::compile_loop(&inp, &ticks[..f2], Some(f1), eng.song, &mut data).unwrap();
    let mut m = Box::new(Machine::new(&eng, &data[..st.bytes]));
    for k in 0..f2 + (f2 - f1) {
        let mut got = Vec::new();
        if k == 0 {
            m.call(eng.init, 0, 0).unwrap();
            got.extend(m.writes().iter().map(|x| (x.0, x.1)));
        }
        m.wait_until(frame_cycle(k));
        m.call(eng.play, 0, 0).unwrap();
        got.extend(m.writes().iter().map(|x| (x.0, x.1)));
        let want = if k < f2 { &traced[k] } else { &traced[k - f2 + f1] };
        assert_eq!(&got, want, "frame {k} (passes start at {f1} and {f2})");
    }
}

#[test]
fn a_loop_where_a_lane_differs_is_refused() {
    let bank = bank();
    // Held across the loop point: its macros are elsewhere at the end.
    let p1 = [Note { inst: 0, ..Note::new(0, 960, 64) }];
    let mut lanes: [&[Note]; LANES] = [&[]; LANES];
    lanes[LANE_P1] = &p1;
    let song = Song { instruments: &bank, ..Song::plain(lanes) };
    let mut p = player(150.0);
    p.play();
    let mut ticks: Vec<FrameTick> = Vec::new();
    trace_player(&mut p, &song, 60, |t, _| ticks.push(*t));
    let d = &p.driver;
    let inp = Input { song: &song, params: &d.params, mute: d.mute, solo: d.solo, samples: d.samples(), vrc6: d.vrc6 };
    let mut data = std::vec![0u8; 0x4000];
    let e = super::compile::compile_loop(&inp, &ticks, Some(10), 0x8C00, &mut data).unwrap_err();
    assert_eq!(e, CompileError::Unsupported("a loop where a lane's state differs from the loop's start"));
    assert!(super::compile::compile_loop(&inp, &ticks, Some(60), 0x8C00, &mut data).is_err());
}

/// The disassembler reads back every official opcode the assembler emits.
#[test]
fn the_disassembler_reads_every_opcode_back() {
    use super::asm::{disassemble, encoding, OPS};
    let mut n = 0;
    for op in OPS {
        for (am, len, text) in [
            (Am::Imp, 1, std::format!("{op:?}")),
            (Am::Imm(0x34), 2, std::format!("{op:?} #$34")),
            (Am::Zp(0x34), 2, std::format!("{op:?} $34")),
            (Am::ZpX(0x34), 2, std::format!("{op:?} $34,X")),
            (Am::ZpY(0x34), 2, std::format!("{op:?} $34,Y")),
            (Am::Abs(0x1234.into()), 3, std::format!("{op:?} $1234")),
            (Am::AbsX(0x1234.into()), 3, std::format!("{op:?} $1234,X")),
            (Am::AbsY(0x1234.into()), 3, std::format!("{op:?} $1234,Y")),
            (Am::IzX(0x34), 2, std::format!("{op:?} ($34,X)")),
            (Am::IzY(0x34), 2, std::format!("{op:?} ($34),Y")),
            (Am::Ind(0x1234.into()), 3, std::format!("{op:?} ($1234)")),
        ] {
            if let Some(c) = encoding(op, am) {
                let mut s = std::string::String::new();
                assert_eq!(disassemble(&[c, 0x34, 0x12], 0, 0x8000, &mut s).unwrap(), len);
                assert_eq!(s, text);
                n += 1;
            }
        }
        // Branches: to the address after the operand plus the displacement.
        let mut a = Asm::new(0x8000);
        let l = a.label();
        a.i(Op::NOP, Am::Imp);
        a.bind(l);
        if encoding(op, Am::Rel(l)).is_some() {
            a.i(op, Am::Rel(l));
            let code = a.finish();
            let mut s = std::string::String::new();
            assert_eq!(disassemble(code, 1, 0x8000, &mut s).unwrap(), 2);
            assert_eq!(s, std::format!("{op:?} $8001"));
            n += 1;
        }
    }
    assert_eq!(n, 151);
}

/// The listing covers every byte of each build, names every routine, and
/// decodes all the code (only the volume table is data).
#[test]
fn the_listing_covers_the_engine() {
    for vrc6 in [false, true] {
        let e = engine::build_for(vrc6);
        let mut s = std::string::String::new();
        e.listing(&mut s).unwrap();
        for m in e.marks() {
            assert!(s.contains(&std::format!("; ---- {}\n", m.0)), "{}", m.0);
        }
        let (mut bytes, mut data) = (0, false);
        for line in s.lines().filter(|l| l.starts_with('$')) {
            let addr = u16::from_str_radix(&line[1..5], 16).unwrap();
            assert_eq!(addr as usize, engine::ORG as usize + bytes, "{line}");
            if line[7..].starts_with(".byte") {
                data = true;
                bytes += line[13..].split(',').count();
            } else {
                assert!(!data, "code after the table: {line}");
                bytes += line[7..16].split_whitespace().count();
            }
        }
        assert_eq!(bytes, e.code().len());
    }
}

/// Seeking (spec §6.1): a snapshot every 960 ticks, loaded into a fresh
/// machine, plays on with exactly the writes of the run from the start;
/// its registers are the last values written before it.
#[test]
fn snapshots_resume_exactly() {
    let bank = bank();
    let vb = vrc6_bank();
    let insts: Vec<Instrument> = bank.iter().chain(vb.iter()).copied().collect();
    let p1: Vec<Note> = (0..12).map(|i| Note { inst: (i % 3) as u8, ..Note::new(i * 400, i * 400 + 300, 60 + (i % 7) as u8) }).collect();
    let tri = [Note::new(0, 2000, 45), Note::new(2400, 4800, 40)];
    let d: Vec<Note> = (0..20).map(|i| Note::new(i * 240, i * 240 + 100, 36 + (i % 4) as u8)).collect();
    let v1 = [Note { inst: 6, ..Note::new(0, 3000, 60) }];
    let saw: Vec<Note> = (0..10).map(|i| Note { inst: 4 + (i % 4) as u8, ..Note::new(i * 480, i * 480 + 400, 40 + (i % 5) as u8) }).collect();
    let mut lanes: [&[Note]; LANES] = [&[]; LANES];
    lanes[LANE_P1] = &p1;
    lanes[LANE_TRI] = &tri;
    lanes[LANE_DMC] = &d;
    lanes[LANE_V1] = &v1;
    lanes[LANE_SAW] = &saw;
    let song = Song { instruments: &insts, ..Song::plain(lanes) };
    let mut p = player(140.0);
    p.play();
    let frames = 400;
    let mut ticks: Vec<FrameTick> = Vec::new();
    trace_player(&mut p, &song, frames, |t, _| ticks.push(*t));
    let dr = &p.driver;
    let inp = Input { song: &song, params: &dr.params, mute: dr.mute, solo: dr.solo, samples: dr.samples(), vrc6: dr.vrc6 };
    let eng = engine::build_for(uses_vrc6(&inp));
    let mut data = std::vec![0u8; 0x8000 - (eng.song - 0x8000) as usize];
    let st = compile(&inp, &ticks, eng.song, &mut data).unwrap();
    let mut at = [0usize; 16];
    let n = snapshot_frames(&ticks, 960.0, &mut at);
    assert!(n >= 4, "{n} snapshots");
    // The run from the start: each frame's writes, and the snapshots.
    let mut m = Box::new(Machine::new(&eng, &data[..st.bytes]));
    m.call(eng.init, 0, 0).unwrap();
    let mut all: Vec<Vec<(u16, u8)>> = Vec::new();
    let mut snaps = Vec::new();
    let mut regs = [None; SOUND_REGS];
    for w in m.writes() {
        regs[reg_index(w.0).unwrap()] = Some(w.1);
    }
    for k in 0..frames {
        if at[..n].contains(&k) {
            let s = m.snapshot(k);
            assert_eq!(s.regs, regs, "registers before frame {k}");
            snaps.push(s);
        }
        m.wait_until(frame_cycle(k));
        m.call(eng.play, 0, 0).unwrap();
        all.push(m.writes().iter().map(|x| (x.0, x.1)).collect());
        for w in m.writes() {
            regs[reg_index(w.0).unwrap()] = Some(w.1);
        }
    }
    let busy = all.iter().filter(|w| !w.is_empty()).count();
    std::println!("{busy} of {frames} frames write; snapshots before {:?}", &at[..n]);
    assert!(busy > frames / 4, "{busy} frames write");
    for s in &snaps {
        let mut f = Box::new(Machine::new(&eng, &data[..st.bytes]));
        f.restore(s);
        for (k, want) in all.iter().enumerate().skip(s.frame) {
            f.wait_until(frame_cycle(k));
            f.call(eng.play, 0, 0).unwrap();
            let got: Vec<(u16, u8)> = f.writes().iter().map(|x| (x.0, x.1)).collect();
            assert_eq!(&got, want, "from the snapshot before frame {}, frame {k}", s.frame);
        }
    }
}
