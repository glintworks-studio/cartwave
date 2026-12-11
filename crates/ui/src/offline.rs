//! The offline render: configure a mixdown, start it, render it block by
//! block, stop it. The golden render (`render`), the WAV export (`export`),
//! the game export (`game_export`) and the app's demo render all run through
//! here, and differ only in what they pass: the block size, where the
//! transport stops, how it starts, mono or stereo.
//!
//! Those are inputs, not details, because each is part of the sound: the
//! Main level fades over the first block (so a 512-frame block and a
//! 4096-frame one differ), and held notes release where the transport stops.
//! Making them the same would move the golden hashes.
//!
//! Nothing here runs on the audio thread.

use std::convert::Infallible;

use chip::player::Player;
use engine::{Mixdown, SongSnapshot};

use crate::file::Project;
use crate::state::db_to_gain;
use crate::tracks::{build_rack, console_mute};

/// The offline mixdown of a project (renders and every export): the
/// console set up from the locked tracks, a rack for the studio tracks,
/// `heard` applied (the project's mute and solo: `tracks::audible`), the
/// project's profile, filter, tempo and Main gain. `samples: false` leaves
/// imported samples out of the ROM (the golden render never loaded them).
pub fn mixdown(p: &Project, rate: u32, heard: &[bool], samples: bool) -> (Box<Mixdown>, SongSnapshot) {
    // The project's tempo is the song's (DC5: a Chip Arp's steps follow it).
    let a = p.arrangement.at_bpm(p.bpm);
    let (a, profile, filter, bpm, master_db) = (&*a, p.target, p.filter, p.bpm as f64, p.master_db);
    let mut m = Box::new(Mixdown::new(rate as f64));
    m.player.set_bpm(bpm);
    m.player.set_vrc6(profile.vrc6());
    m.set_filter(filter);
    // The track volumes (polish 2 §3): a post-chip gain per locked track.
    m.player.synth.set_gains(a.gains(profile));
    m.player.driver.params = a.console_params(profile);
    m.player.driver.mute = console_mute(a, profile, heard);
    m.player.driver.solo = 0;
    let snap = a.song_snapshot(profile, 0);
    // Imported samples into the ROM, as the engine does (the golden render
    // never loaded them: `samples: false` keeps its hashes).
    if samples {
        m.player.synth.rom[chip::samples::USER_BASE..].copy_from_slice(&snap.dpcm.data);
        m.set_user_samples(snap.dpcm.refs);
    }
    let shape = a.rack_shape(profile);
    if !shape.is_empty() {
        let mut ctls = Vec::new();
        let rack = build_rack(&shape, &mut ctls, a, heard);
        m.adopt_rack(rack);
    }
    m.start_master(db_to_gain(master_db));
    (m, snap)
}

/// [`mixdown`] with the tracks' and Main's audio effects on it, as the
/// editor runs them (`devices::engine_map::attach`; batch 4 review F6): what
/// the WAV export renders (`game_export`), the mix and every stem. A project
/// with no device that is on gets no chain and renders exactly as
/// [`mixdown`] does. (`mixdown` itself stays without them: the reference
/// renders, the console's trace for the NES files, and tests that attach
/// their own chains.)
///
/// XP3 (d-2026-12-10-39 4): the NES side (a project with a console target,
/// `side::project_on`) bypasses the whole of Main, its devices, its gain and
/// the gain's envelope, as the NSF and ROM do: the authentic WAV is the
/// console's mix bit for bit, whatever Main's chain and fader are.
pub fn mixdown_fx(p: &Project, rate: u32, heard: &[bool], samples: bool) -> (Box<Mixdown>, SongSnapshot) {
    let (mut m, snap) = mixdown(p, rate, heard, samples);
    crate::devices::engine_map::attach(&mut m, &p.arrangement, p.target, rate as f64);
    if p.target != crate::target::Target::None {
        m.set_main_bypass(true);
    }
    (m, snap)
}

/// T49, "editor = export": a project with a hardware target plays its
/// console through our 6502 engine (`engine::console`), for the next
/// `samples` output samples of `m`, started as it will play, stopping after
/// `stop_at` samples if given. Studio-only projects, and
/// a song the compiler refuses, keep the driver's writes. Returns whether
/// the engine was installed.
///
/// T52b: the song is compiled by the export's plan (`nsf::editor_plan`: its
/// loop, its holes around the samples; its frame count to the brace's
/// second wrap, as the editor loops), over more frames only
/// when the render is longer than the export's, so a render that plays the
/// song as the export does plays the file's bytes at the file's addresses,
/// each write at the file's cycle.
pub fn console_engine(p: &Project, m: &mut Mixdown, snap: &SongSnapshot, samples: usize, stop_at: Option<usize>) -> bool {
    if p.target == crate::target::Target::None {
        return false;
    }
    let rate = m.player.synth.sample_rate();
    let render = (samples as f64 / rate * chip::tables::FRAME_HZ_NTSC).ceil() as usize;
    let mut plan = crate::nsf::editor_plan(p, 0);
    plan.frames = plan.frames.max(render);
    plan.stop_at = stop_at;
    match engine::console::build(&m.player, &snap.view(), &plan) {
        Ok(c) => {
            m.player.console = Some(c);
            true
        }
        Err(_) => false,
    }
}

/// T49b, live playback through our 6502 engine: the console for the
/// editor's audio thread (`engine::Command::Console`), `snap` compiled over
/// a run from the song's start by a player set up as the engine's is (the
/// project's target and channel controls, `heard`, the tempo `bpm`, the loop
/// `loop_start..loop_end`), started as the offline renders start one. With
/// no loop (`NO_LOOP_TICKS`) the run ends 2 s after the song. `None` for a
/// studio-only project; the compiler's refusal as text. Not on the audio
/// thread.
pub fn live_console(p: &Project, snap: &SongSnapshot, rate: u32, heard: &[bool], bpm: f64, loop_start: f64, loop_end: f64) -> Option<Result<Box<engine::console::Live>, String>> {
    if p.target == crate::target::Target::None {
        return None;
    }
    let (mut m, _) = mixdown(p, rate, heard, true);
    m.player.set_bpm(bpm);
    Start { loop_start: Some(loop_start), loop_end: Some(loop_end), seek: Some(0.0) }.play(&mut m.player);
    let max = if loop_end >= crate::NO_LOOP_TICKS {
        let secs = crate::tempo::seconds(p, p.loop_end_ticks as f64) + 2.0;
        (secs * chip::tables::FRAME_HZ_NTSC) as usize
    } else {
        engine::console::MAX_FRAMES
    };
    Some(engine::console::build_live(&m.player, &snap.view(), snap.version, max).map_err(|e| format!("{e:?}")))
}

/// What is rendered: a whole mixdown, or the console's player alone.
pub trait Source {
    fn player(&mut self) -> &mut Player;
    /// Renders one block: mono into `l`, or both channels with `r`.
    fn block(&mut self, l: &mut [f32], r: Option<&mut [f32]>);
}

/// A mixdown playing a song.
pub struct Mix<'a>(pub &'a mut Mixdown, pub &'a SongSnapshot);

impl Source for Mix<'_> {
    fn player(&mut self) -> &mut Player {
        &mut self.0.player
    }

    fn block(&mut self, l: &mut [f32], r: Option<&mut [f32]>) {
        match r {
            Some(r) => {
                self.0.render_stereo(self.1, l, r);
            }
            None => self.0.render(self.1, l),
        }
    }
}

/// The console alone, set up by its caller (no studio tracks, no Main).
pub struct Console<'a>(pub &'a mut Player, pub &'a SongSnapshot);

impl Source for Console<'_> {
    fn player(&mut self) -> &mut Player {
        self.0
    }

    fn block(&mut self, l: &mut [f32], r: Option<&mut [f32]>) {
        self.0.render(&self.1.view(), l);
        if let Some(r) = r {
            r.copy_from_slice(l);
        }
    }
}

/// How the transport starts. `None` leaves the player's own value alone.
#[derive(Clone, Copy, Debug, Default)]
pub struct Start {
    pub loop_start: Option<f64>,
    /// `NO_LOOP_TICKS`: plays past the end without wrapping.
    pub loop_end: Option<f64>,
    pub seek: Option<f64>,
}

impl Start {
    pub fn play(self, p: &mut Player) {
        if let Some(t) = self.loop_start {
            p.set_loop_start(t);
        }
        if let Some(t) = self.loop_end {
            p.set_loop_end(t);
        }
        if let Some(t) = self.seek {
            p.seek(t);
        }
        p.play();
    }
}

/// Where the transport stops, so held notes release and their tails ring out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Never,
    /// Before the first block that starts at or after this frame (so up to a
    /// block late; the blocks aren't cut).
    BlockFrom(usize),
    /// At exactly this frame: a block ends there.
    At(usize),
}

/// One stretch of rendering.
#[derive(Clone, Copy, Debug)]
pub struct Span {
    pub frames: usize,
    /// The block size (frames); a stretch's last block is what is left.
    pub block: usize,
    /// 1 (mono) or 2 (stereo, interleaved).
    pub channels: u16,
    pub stop: Stop,
}

/// Renders `span` onto the end of `out`. `each` hears the frames done after
/// every block (progress), and ends the render with an error (cancel).
pub fn run<E>(s: &mut impl Source, span: Span, out: &mut Vec<f32>, mut each: impl FnMut(usize) -> Result<(), E>) -> Result<(), E> {
    let stereo = span.channels != 1;
    let (mut l, mut r) = if stereo { (vec![0f32; span.block], vec![0f32; span.block]) } else { Default::default() };
    let mut done = 0;
    while done < span.frames {
        let mut n = span.block.min(span.frames - done);
        match span.stop {
            Stop::At(at) if done < at => n = n.min(at - done),
            Stop::At(at) if done == at => s.player().stop(),
            Stop::BlockFrom(at) if done >= at && s.player().playing() => s.player().stop(),
            _ => {}
        }
        if stereo {
            s.block(&mut l[..n], Some(&mut r[..n]));
            out.extend(l[..n].iter().zip(&r[..n]).flat_map(|(a, b)| [*a, *b]));
        } else {
            let at = out.len();
            out.resize(at + n, 0.0);
            s.block(&mut out[at..], None);
        }
        done += n;
        each(done)?;
    }
    Ok(())
}

/// `run` from nothing, with nobody listening: the samples.
pub fn render(s: &mut impl Source, span: Span) -> Vec<f32> {
    let mut out = Vec::with_capacity(span.frames * span.channels as usize);
    let Ok(()) = run(s, span, &mut out, |_| Ok::<(), Infallible>(()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Records what it was asked: each block's (length, stereo, playing).
    struct Log(Box<Player>, Vec<(usize, bool, bool)>);

    impl Source for Log {
        fn player(&mut self) -> &mut Player {
            &mut self.0
        }
        fn block(&mut self, l: &mut [f32], r: Option<&mut [f32]>) {
            self.1.push((l.len(), r.is_some(), self.0.playing()));
            l.fill(self.1.len() as f32);
            if let Some(r) = r {
                r.fill(-(self.1.len() as f32));
            }
        }
    }

    fn log() -> Log {
        let mut p = Box::new(Player::new(48_000.0));
        p.play();
        Log(p, Vec::new())
    }

    fn blocks(frames: usize, block: usize, stop: Stop) -> Vec<(usize, bool)> {
        let mut s = log();
        let out = render(&mut s, Span { frames, block, channels: 1, stop });
        assert_eq!(out.len(), frames);
        s.1.iter().map(|b| (b.0, b.2)).collect()
    }

    #[test]
    fn the_last_block_is_what_is_left() {
        assert_eq!(blocks(10, 4, Stop::Never), [(4, true), (4, true), (2, true)]);
        assert_eq!(blocks(8, 4, Stop::Never), [(4, true), (4, true)]);
        assert_eq!(blocks(0, 4, Stop::Never), []);
    }

    #[test]
    fn block_from_stops_at_the_next_block_start() {
        assert_eq!(blocks(12, 4, Stop::BlockFrom(5)), [(4, true), (4, true), (4, false)]);
        assert_eq!(blocks(12, 4, Stop::BlockFrom(4)), [(4, true), (4, false), (4, false)]);
        assert_eq!(blocks(8, 4, Stop::BlockFrom(0)), [(4, false), (4, false)]);
        assert_eq!(blocks(8, 4, Stop::BlockFrom(100)), [(4, true), (4, true)]);
        // Sample by sample (the register log's blocks): exactly there.
        assert_eq!(blocks(3, 1, Stop::BlockFrom(1)), [(1, true), (1, false), (1, false)]);
    }

    #[test]
    fn at_cuts_the_block_and_stops_exactly_there() {
        assert_eq!(blocks(12, 4, Stop::At(5)), [(4, true), (1, true), (4, false), (3, false)]);
        assert_eq!(blocks(8, 4, Stop::At(4)), [(4, true), (4, false)]);
        assert_eq!(blocks(4, 4, Stop::At(0)), [(4, false)]);
    }

    #[test]
    fn stereo_is_interleaved_and_appended() {
        let mut s = log();
        let mut out = vec![9.0];
        let span = Span { frames: 3, block: 2, channels: 2, stop: Stop::Never };
        run(&mut s, span, &mut out, |_| Ok::<(), ()>(())).unwrap();
        assert_eq!(out, [9.0, 1.0, -1.0, 1.0, -1.0, 2.0, -2.0]);
        assert!(s.1.iter().all(|b| b.1), "both channels asked for");
    }

    #[test]
    fn progress_after_every_block_and_a_cancel_ends_it() {
        let span = Span { frames: 10, block: 4, channels: 1, stop: Stop::At(5) };
        let mut seen = Vec::new();
        run(&mut log(), span, &mut Vec::new(), |d| {
            seen.push(d);
            Ok::<(), ()>(())
        })
        .unwrap();
        assert_eq!(seen, [4, 5, 9, 10]);
        let (mut s, mut out) = (log(), Vec::new());
        assert_eq!(run(&mut s, span, &mut out, |d| if d >= 5 { Err("cancelled") } else { Ok(()) }), Err("cancelled"));
        assert_eq!(out.len(), 5, "nothing is rendered after the cancel");
    }
}
