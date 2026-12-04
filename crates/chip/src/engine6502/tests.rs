//! The engine against the Rust driver, frame by frame, on songs written to
//! reach every path (macros, release tails, kits, envelopes, the triangle's
//! mute, noise, DPCM, a loop wrap); and the assembler's opcodes against the
//! core's list of official ones.

use super::asm::{Am, Asm, Op};
use super::compile::{compile, CompileError, FrameTick, Input};
use super::*;
use crate::driver::{Note, ParamId, LANES, LANE_DMC, LANE_NOISE, LANE_P1, LANE_P2, LANE_TRI};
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
}

fn apu(w: &[(u16, u8)]) -> Vec<(u16, u8)> {
    w.iter().filter(|x| (0x4000..=0x4017).contains(&x.0)).copied().collect()
}

/// Runs the driver and the engine over `frames` frames and compares them.
fn compare(p: &mut Player, song: &Song, frames: usize) -> Result<Outcome, CompileError> {
    let mut ticks: Vec<FrameTick> = Vec::new();
    let mut want: Vec<Vec<(u16, u8)>> = Vec::new();
    trace_player(p, song, frames, |t, w| {
        ticks.push(*t);
        want.push(apu(w));
    });
    let d = &p.driver;
    let inp = Input { song, params: &d.params, mute: d.mute, solo: d.solo, samples: d.samples(), vrc6: d.vrc6 };
    let eng = engine::build();
    let mut data = std::vec![0u8; 0x8000 - (eng.song - 0x8000) as usize];
    let stats = compile(&inp, &ticks, eng.song, &mut data)?;
    let mut m = Box::new(Machine::new(&eng, &data[..stats.bytes]));
    let mut out = Outcome { frames, matched: 0, first_bad: None, peak: 0, total: 0, writes: 0 };
    for (k, w) in want.iter().enumerate() {
        let mut got = Vec::new();
        if k == 0 {
            m.call(eng.init, 0, 0).expect("INIT runs");
            got.extend(m.writes().iter().map(|x| (x.0, x.1)));
        }
        let c = m.call(eng.play, 0, 0).expect("PLAY runs");
        got.extend(m.writes().iter().map(|x| (x.0, x.1)));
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

#[test]
fn what_the_engine_does_not_do_yet_is_refused() {
    let pitchm = [Instrument { pitch: seq(&[-16], 0, NONE), ..Instrument::PLAIN }];
    let n = [Note { inst: 0, ..Note::new(0, 960, 60) }];
    let mut lanes: [&[Note]; LANES] = [&[]; LANES];
    lanes[LANE_P1] = &n;
    let song = Song { instruments: &pitchm, ..Song::plain(lanes) };
    let mut p = player(150.0);
    p.play();
    assert_eq!(compare(&mut p, &song, 4).unwrap_err(), CompileError::Unsupported("pitch macro (T47b)"));
    let mut vrc = lanes;
    vrc[crate::driver::LANE_V1] = &n;
    let mut p = player(150.0);
    p.play();
    assert_eq!(compare(&mut p, &Song::plain(vrc), 4).unwrap_err(), CompileError::Unsupported("VRC6 (T48)"));
}

#[test]
fn the_engine_fits_its_budgets() {
    let e = engine::build();
    // Spec §6.3: engine code ≤ 2,500 bytes, ≤ 16 zero page, ≤ 160 RAM.
    assert!(e.code().len() <= 2500, "{} bytes", e.code().len());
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
