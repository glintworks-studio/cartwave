//! One project through the Rust driver and through our 6502 engine (T47,
//! T48 for the VRC6):
//! the console set up as the golden render sets it up, the driver's writes
//! traced per frame, the song compiled from the same frame ticks, and the
//! engine run on our 6502 core, INIT then PLAY once per frame. The writes
//! compared: the APU's, and the VRC6's when the song is compiled for the
//! VRC6 build (the driver writes $9003 at power-up either way; a 2A03
//! song's export has no VRC6 to write to). Shared by
//! the test (`tests/engine6502.rs`) and the corpus report
//! (a corpus runner kept outside this repository).

use chip::engine6502::compile::{compile, uses_vrc6, CompileError, FrameTick, Input};
use chip::engine6502::{engine as e6502, frame_cycle, is_sound_reg, trace_player, Machine};
use ui::file::Project;
use ui::offline::{self, Start};
use ui::tracks;

/// A frame that differs: (frame, driver's writes, engine's).
pub type Diff = (usize, Vec<(u16, u8)>, Vec<(u16, u8)>);

/// What a comparison found.
#[derive(Debug, Default)]
pub struct Report {
    pub frames: usize,
    pub matched: usize,
    /// The first frame that differs.
    pub first_bad: Option<Diff>,
    /// PLAY's cycles per frame, the caller's JSR and the RTS included, and
    /// the DMC's DMA stalls (each PLAY at its frame's cycle).
    pub peak: u32,
    /// Of `total`, the DMC's DMA stalls.
    pub stall: u64,
    /// INIT's cycles (once, before the first PLAY).
    pub init: u32,
    pub total: u64,
    /// APU writes compared.
    pub writes: usize,
    pub song_bytes: usize,
    pub note_ons: u32,
    /// Frames in which some write's cycle within the frame differs from the
    /// driver's (which writes them all at the frame tick's cycle).
    pub max_write_cycle: u32,
    /// Compiled for the VRC6 build.
    pub vrc6: bool,
    /// That build's code and tables, and RAM outside the zero page.
    pub code_bytes: usize,
    pub ram_bytes: usize,
}

impl Report {
    pub fn average(&self) -> u64 {
        self.total / self.frames.max(1) as u64
    }
}

/// The frames the golden render plays of `p` (its length plus a second, at
/// most a minute), capped at `cap`.
pub fn frames_of(p: &Project, cap: usize) -> usize {
    let secs = p.loop_end_ticks as f64 / ui::state::PPQ as f64 * 60.0 / p.bpm as f64 + 1.0;
    ((secs.min(60.0) * chip::tables::FRAME_HZ_NTSC) as usize).min(cap)
}

/// The writes compared: the APU's, and the VRC6's with `vrc6`.
fn regs(w: &[(u16, u8)], vrc6: bool) -> Vec<(u16, u8)> {
    w.iter().filter(|x| if vrc6 { is_sound_reg(x.0) } else { (0x4000..=0x4017).contains(&x.0) }).copied().collect()
}

pub fn check(p: &Project, frames: usize) -> Result<Report, CompileError> {
    let heard = tracks::audible(&p.arrangement, &p.mute, &p.solo);
    let (mut m, snap) = offline::mixdown(p, ui::render::SAMPLE_RATE, &heard, false);
    Start { loop_end: Some(p.loop_end_ticks as f64), ..Default::default() }.play(&mut m.player);
    let song = snap.view();
    let mut ticks: Vec<FrameTick> = Vec::new();
    let mut traced: Vec<Vec<(u16, u8)>> = Vec::new();
    trace_player(&mut m.player, &song, frames, |t, w| {
        ticks.push(*t);
        traced.push(w.to_vec());
    });
    let d = &m.player.driver;
    let inp = Input { song: &song, params: &d.params, mute: d.mute, solo: d.solo, samples: d.samples(), vrc6: d.vrc6 };
    let vrc6 = uses_vrc6(&inp);
    let want: Vec<Vec<(u16, u8)>> = traced.iter().map(|w| regs(w, vrc6)).collect();
    let eng = e6502::build_for(vrc6);
    let mut data = vec![0u8; 0x10000 - eng.song as usize];
    let stats = compile(&inp, &ticks, eng.song, &mut data)?;
    let mut cpu = Box::new(Machine::new(&eng, &data[..stats.bytes]));
    let mut r = Report { frames, song_bytes: stats.bytes, note_ons: stats.note_ons, vrc6, code_bytes: eng.code().len(), ram_bytes: eng.ram_bytes(), ..Default::default() };
    for (k, w) in want.iter().enumerate() {
        let mut got = Vec::new();
        let mut cycles = 0;
        if k == 0 {
            r.init = cpu.call(eng.init, 0, 0).expect("INIT runs").cycles;
            got.extend(cpu.writes().iter().map(|x| (x.0, x.1)));
        }
        cpu.wait_until(frame_cycle(k));
        let c = cpu.call(eng.play, 0, 0).expect("PLAY runs");
        cycles += c.cycles;
        r.stall += c.stall as u64;
        got.extend(cpu.writes().iter().map(|x| (x.0, x.1)));
        if let Some(last) = cpu.writes().last() {
            r.max_write_cycle = r.max_write_cycle.max(last.2);
        }
        r.peak = r.peak.max(cycles);
        r.total += cycles as u64;
        r.writes += w.len();
        if got == *w {
            r.matched += 1;
        } else if r.first_bad.is_none() {
            r.first_bad = Some((k, w.clone(), got));
        }
    }
    Ok(r)
}

