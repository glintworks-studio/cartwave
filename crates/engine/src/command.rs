//! UI -> engine commands, carried by a lock-free SPSC queue.

use crate::fx::Chain;
use crate::song::SongSnapshot;
use crate::studio::{Rack, TrackFx};
use chip::driver::ParamId;
use chip::filter::FilterMode;
use std::collections::VecDeque;

pub enum Command {
    /// Replace the song. The old snapshot is returned to the UI thread to be
    /// freed there.
    Song(Box<SongSnapshot>),
    Play,
    /// Stop in place.
    Stop,
    Seek(f64),
    Bpm(f64),
    LoopEnd(f64),
    /// Loop start (ticks); playback wraps from the loop end to here.
    LoopStart(f64),
    /// Audition: play `pitch` (with an optional volume) on `lane` while the
    /// transport is stopped, until the next `Preview` for that lane; `None`
    /// releases it. Ignored while playing; `Play` clears it.
    Preview { lane: u8, note: Option<(u8, Option<u8>)> },
    /// A browser audition on `lane`: `Preview`'s rules, with the song's
    /// preview instrument (`Song::preview_inst`) instead of the lane's.
    Audition { lane: u8, pitch: u8 },
    /// Bit per lane.
    Mute(u8),
    Solo(u8),
    Param { lane: u8, id: ParamId, value: i8 },
    Vrc6(bool),
    Filter(FilterMode),
    /// Output gain (linear).
    Gain(f32),
    /// Per-track gains (linear, lane order): the track volume faders.
    LaneGains([f32; 8]),
    /// Replace the studio rack (a track added, removed, reordered, or a pool
    /// grown). The sounding voices carry over; the old rack goes back to the
    /// UI thread to be freed.
    Rack(Box<Rack>),
    /// Live playback through our 6502 engine (T49b): a console built off
    /// the audio thread (`console::build_live`) replaces the player's; the
    /// old one goes back to the UI thread to be freed.
    Console(Box<crate::console::Live>),
    /// The Main track's gain (linear), after the whole mix.
    MasterGain(f32),
    /// Batch 4: a studio track's audio effects (`None`: none), built on the
    /// UI thread (`TrackFx::new`). Send the rack with the track first; if the
    /// track isn't in the rack yet (a held rack arrives after it), the
    /// effects wait for it (`Mixdown::set_track_fx`). The effects it had go
    /// back to the UI thread to be freed (`Garbage::TrackFx`); devices still
    /// in the new chain (same id and kind) keep their tails.
    TrackFx { id: u32, fx: Option<Box<TrackFx>> },
    /// Batch 4: Main's audio effects (`None`: none), after the mix and the
    /// safety limiter, before the master gain. The old chain goes back to
    /// the UI thread (`Garbage::Chain`).
    MainFx(Option<Box<Chain>>),
    /// XP3: the whole of Main bypassed (its effects, its gain and the gain's
    /// envelope, the last limiter: `Mixdown::set_main_bypass`) while the
    /// editor plays the NES side (d-2026-12-10-39 4), as the NES side's export.
    MainBypass(bool),
    /// Test only: busy-wait this many microseconds inside the next callback,
    /// to validate the underrun detectors.
    TestStall(u32),
    /// Test only: mix a quiet pilot tone (Hz, 0 = off) for loopback glitch
    /// detection.
    TestPilot(f32),
    /// Test only: a short full-scale click at the next frame that crosses this
    /// song position (ticks), for A/V sync measurement. Negative = off.
    TestClickAt(f64),
    /// Test only (Batch 4c): mix the reference-match marker, a -60 dBFS
    /// pseudo-random sequence that makes every stretch of output unique.
    TestMarker(bool),
}

/// Adds `cmd` to the commands waiting for room in the queue (oldest first),
/// leaving out those that no longer change anything: the state after the rest
/// is the state after all of them, and none of them moves. The list stays
/// short whatever is sent (about 240 commands at most: one per control, plus
/// `LOOP_ENDS`).
///
/// Most commands set a state nothing else reads, so the newest replaces the
/// one before it. The transport's don't: `Play` clears the auditions, but
/// only from a stop; a seek and a loop end wrap the position by the loop as it
/// is then.
pub(crate) fn hold(held: &mut VecDeque<Command>, cmd: Command) {
    use Command::{Audition, LoopEnd, LoopStart, Param, Play, Preview, Seek, Stop, TrackFx};
    let playing = held.iter().rev().find_map(|c| match c {
        Play => Some(true),
        Stop => Some(false),
        _ => None,
    });
    match cmd {
        // It is playing (or stopped) already.
        Play if playing == Some(true) => return,
        Stop if playing == Some(false) => return,
        // From a stop: this one clears every audition before it, and starts
        // whatever an earlier one had started. The first stop stays, so that
        // it is from a stop.
        Play if playing == Some(false) => {
            let mut first = true;
            held.retain(|c| match c {
                Play | Preview { .. } | Audition { .. } => false,
                Stop => std::mem::take(&mut first),
                _ => true,
            });
        }
        Play | Stop | Seek(_) | LoopStart(_) | LoopEnd(_) => {}
        _ => held.retain(|old| match (&cmd, old) {
            // One track's effects replace that track's only.
            (TrackFx { id: a, .. }, TrackFx { id: b, .. }) => a != b,
            (Param { lane: a, id: i, .. }, Param { lane: b, id: j, .. }) => a != b || i != j,
            // Both set what the lane auditions.
            (Preview { lane: a, .. } | Audition { lane: a, .. }, Preview { lane: b, .. } | Audition { lane: b, .. }) => a != b,
            _ => std::mem::discriminant(&cmd) != std::mem::discriminant(old),
        }),
    }
    let position = matches!(cmd, Seek(_) | LoopStart(_) | LoopEnd(_));
    held.push_back(cmd);
    if position {
        drop_dead_seeks(held);
    }
}

/// The most held loop ends that each wrap the position. Past it (a loop end
/// dragged down and down, no seek, no device) the oldest go: the loop is
/// still the newest, but the position may be wrapped to another place in it.
const LOOP_ENDS: usize = 64;

/// Drops the held seeks, loop starts and loop ends that change nothing in the
/// end. The last seek replaces the position; a loop end wraps it only if it
/// is lower than the ones since (the position is below those); a loop start
/// matters to the next command that wraps.
fn drop_dead_seeks(held: &mut VecDeque<Command>) {
    let last_seek = held.iter().rposition(|c| matches!(c, Command::Seek(_)));
    let after_seek = |i: usize| last_seek.is_none_or(|s| i > s);
    // Which loop ends wrap: lower than the loop the position is in.
    let mut end = f64::INFINITY;
    let wraps: Vec<bool> = held
        .iter()
        .enumerate()
        .map(|(i, c)| match c {
            Command::LoopEnd(t) => {
                let lower = after_seek(i) && *t < end;
                if lower || !after_seek(i) {
                    end = *t;
                }
                lower
            }
            _ => false,
        })
        .collect();
    // Backwards: what is read later (or is the final value) stays.
    let (mut start_read, mut end_read, mut n) = (true, true, 0);
    let mut keep: Vec<bool> = held
        .iter()
        .enumerate()
        .rev()
        .map(|(i, c)| match c {
            Command::Seek(_) => {
                let last = Some(i) == last_seek;
                start_read |= last;
                end_read |= last;
                last
            }
            Command::LoopStart(_) => std::mem::take(&mut start_read),
            Command::LoopEnd(_) => {
                let wrap = wraps[i] && n < LOOP_ENDS;
                n += wrap as usize;
                start_read |= wrap;
                std::mem::take(&mut end_read) || wrap
            }
            _ => true,
        })
        .collect();
    held.retain(|_| keep.pop().unwrap_or(true));
}
