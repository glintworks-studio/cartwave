//! T49b, "editor = export" live: the editor's audio thread (`engine::core`)
//! plays a console project through our 6502 engine, frame for frame the
//! writes of the offline run from the song's start (T49's path); a seek
//! joins from the engine's snapshots with the registers and every later
//! frame as from the top.

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use chip::engine6502::SOUND_REGS;
use engine::core::{Core, Garbage};
use engine::rtrb;
use engine::{Command, ParamId, SongSnapshot};
use ui::offline::{self, Start};

fn load(rel: &str) -> ui::file::Project {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    ui::file::load(&root.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// The corpus songs T49 played through the engine (2A03, VRC6, both).
const SONGS: [&str; 3] = ["docs/songs/v6/layout_0.chipdaw", "docs/songs/v6/layout_3.chipdaw", "docs/songs/v9/demo_band.chipdaw"];

type Frames = Vec<Vec<(u16, u8)>>;

/// The offline run (T49): a player started from the top with the song
/// compiled over `frames` frames; each frame's engine writes, and the
/// engine's registers before each frame.
fn offline_frames(p: &ui::file::Project, heard: &[bool], frames: usize) -> (Frames, Vec<[Option<u8>; SOUND_REGS]>) {
    let (mut m, snap) = offline::mixdown(p, 48_000, heard, true);
    Start { loop_start: Some(p.loop_start_ticks as f64), loop_end: Some(p.loop_end_ticks as f64), seek: Some(0.0) }.play(&mut m.player);
    m.player.console = Some(engine::console::build(&m.player, &snap.view(), &engine::console::Plan { frames, looping: false, stop_at: None, reserve: 0 }).expect("compiles"));
    let (mut writes, mut regs) = (Vec::new(), vec![[None; SOUND_REGS]]);
    let mut buf = [0f32; 64];
    while writes.len() < frames {
        let t = m.player.driver.ticks;
        m.player.render(&snap.view(), &mut buf);
        if m.player.driver.ticks > t {
            let c = m.player.console.as_ref().unwrap();
            assert!(c.running(), "offline frame {}", writes.len());
            writes.push(c.frame_writes().collect());
            regs.push(c.regs());
        }
    }
    (writes, regs)
}

/// The engine's audio-thread core set up as the app sets it up for `p`.
fn live_core(p: &ui::file::Project, heard: &[bool], snap: &SongSnapshot) -> (Box<Core>, rtrb::Producer<Command>, rtrb::Consumer<Garbage>, Arc<engine::Shared>) {
    let (mut tx, rx) = rtrb::RingBuffer::new(256);
    let (gtx, grx) = rtrb::RingBuffer::new(4);
    let shared = Arc::new(engine::Shared::default());
    let c = Core::new(48_000, rx, gtx, shared.clone(), Instant::now());
    let a = &p.arrangement;
    let params = a.console_params(p.target);
    let mut cmds = vec![
        Command::Vrc6(p.target.vrc6()),
        Command::Bpm(p.bpm as f64),
        Command::LoopStart(p.loop_start_ticks as f64),
        Command::LoopEnd(p.loop_end_ticks as f64),
        Command::Mute(ui::tracks::console_mute(a, p.target, heard)),
        Command::Solo(0),
    ];
    for lane in 0..engine::LANES {
        for &id in ParamId::for_lane(lane) {
            cmds.push(Command::Param { lane: lane as u8, id, value: params.get(lane, id) as i8 });
        }
    }
    cmds.push(Command::Song(Box::new(snap.clone())));
    for cmd in cmds {
        tx.push(cmd).ok().unwrap();
    }
    (c, tx, grx, shared)
}

/// Runs `callbacks` callbacks of 512 frames (under a frame tick each at
/// 48 kHz), checking each frame the engine plays against `want` (frame `n`
/// of the run plays compiled frame `at(n)`); returns the next frame.
fn play(c: &mut Core, callbacks: usize, from: usize, want: &Frames, at: &dyn Fn(usize) -> usize, rel: &str) -> usize {
    let mut out = vec![0f32; 512 * 2];
    let mut k = from;
    for _ in 0..callbacks {
        let t = c.player().driver.ticks;
        c.process(&mut out, 2, 30_000_000);
        if c.player().driver.ticks > t {
            let con = c.player().console.as_ref().unwrap();
            assert!(con.running(), "{rel}: live frame {k} not the engine's: {:?}", con.stats);
            let got: Vec<(u16, u8)> = con.frame_writes().collect();
            assert_eq!(got, want[at(k)], "{rel}: live frame {k} (compiled frame {})", at(k));
            k += 1;
        }
    }
    k
}

/// Live = offline, frame for frame, through the first loop pass, the second
/// and back; then seeks at four places in each song.
#[test]
fn live_playback_is_the_offline_run_frame_for_frame_and_seeks_as_from_the_top() {
    for rel in SONGS {
        let p = load(rel);
        let heard = ui::tracks::audible(&p.arrangement, &p.mute, &p.solo);
        let (_, snap) = offline::mixdown(&p, 48_000, &heard, true);
        let t0 = Instant::now();
        let live = offline::live_console(&p, &snap, 48_000, &heard, p.bpm as f64, p.loop_start_ticks as f64, p.loop_end_ticks as f64).expect("a console project").expect("compiles");
        let built = t0.elapsed();
        let (len, w, snaps, bytes) = (live.ticks.len(), live.loop_frame.expect("the song loops"), live.snaps.len(), live.stats.bytes);
        let (want, regs) = offline_frames(&p, &heard, len);
        let at = |n: usize| if n < len { n } else { w + (n - len) % (len - w) };
        let (mut c, mut tx, _grx, shared) = live_core(&p, &heard, &snap);
        tx.push(Command::Console(live)).ok().unwrap();
        tx.push(Command::Play).ok().unwrap();
        // Through both passes and 100 frames into the third (512 frames are
        // 0.626 frame ticks).
        let frames = len + 100;
        let n = play(&mut c, frames * 8 / 5 + 8, 0, &want, &at, rel);
        assert!(n >= frames, "{rel}: {n} frames");
        let s = c.player().console.as_ref().unwrap().stats;
        assert_eq!((s.driver_frames, s.differed), (0, 0), "{rel}: {s:?}");
        // Seeks while playing, at four places in the first pass.
        let joins = shared.console_joins.load(std::sync::atomic::Ordering::Relaxed);
        let mut seeks = Vec::new();
        for f in [0.13, 0.37, 0.61, 0.89] {
            let pos = (p.loop_end_ticks as f64 * f).floor();
            tx.push(Command::Seek(pos)).ok().unwrap();
            // The callback that applies the seek; its frame (if any) is the
            // joined one.
            let k = {
                let mut out = vec![0f32; 512 * 2];
                let t = c.player().driver.ticks;
                c.process(&mut out, 2, 30_000_000);
                let con = c.player().console.as_ref().unwrap();
                let next = con.next_frame().expect("joined");
                if c.player().driver.ticks > t {
                    let got: Vec<(u16, u8)> = con.frame_writes().collect();
                    assert_eq!(got, want[next - 1], "{rel}: the joined frame {}", next - 1);
                    next - 1
                } else {
                    next
                }
            };
            // The joined frame is the first at or after the seek.
            assert!(k < w, "{rel}: {pos} -> {k}");
            seeks.push((pos, k));
            let from = c.player().console.as_ref().unwrap().next_frame().unwrap();
            let next = play(&mut c, 100, from, &want, &at, rel);
            assert!(next > k + 50, "{rel}: {next}");
            // The engine's registers are the run's from the top.
            let con = c.player().console.as_ref().unwrap();
            assert_eq!(con.regs(), regs[next], "{rel}: registers before frame {next}");
        }
        assert_eq!(shared.console_joins.load(std::sync::atomic::Ordering::Relaxed), joins + 4);
        println!("{rel}: {len} frames (loop from {w}), {snaps} snapshots, {bytes} bytes; built in {:.0} ms; seeks {seeks:?}", built.as_secs_f64() * 1e3);
    }
}

/// The game export (loops, stems: `game_export`) plays the console through
/// the engine too: every frame tick of the loop export (intro, the first
/// pass, the second, and a third replayed from the latch) and of the song
/// export (to the stop and through the release tail), for the mix and each
/// stem, is the engine's, its writes the driver's frame for frame.
#[test]
fn the_game_export_plays_every_frame_through_the_engine() {
    use ui::game_export::{heard_for_mask, render_heard, Range};
    for rel in SONGS {
        let p = load(rel);
        for mask in [0u8, 0x01, 0x04, 0x08, 0x20] {
            let heard = heard_for_mask(&p, mask);
            if !heard.iter().any(|&h| h) {
                continue;
            }
            for (range, passes) in [(Range::Loop, 3), (Range::Song, 1)] {
                let (out, layout) = render_heard(&p, 48_000, &heard, range, passes, None).expect("renders");
                let (engine, driver, differed) = layout.engine.unwrap_or_else(|| panic!("{rel} {mask:#x} {range:?}: no engine"));
                let frames = (out.len() / layout.channels as usize) as f64 / 48_000.0 * chip::tables::FRAME_HZ_NTSC;
                assert_eq!((driver, differed), (0, 0), "{rel} {mask:#x} {range:?}: {engine} engine frames");
                assert!(engine as f64 >= frames - 2.0, "{rel} {mask:#x} {range:?}: {engine} engine frames of {frames:.0}");
            }
        }
    }
}
