//! Tempo automation in the app (docs/tempo/SPEC.md): the Main envelope
//! `song.tempo` as the engine's tempo map, and every conversion between song
//! position and time that has to follow it (exports, the display, the local
//! playhead). With no envelope, or an overridden one, each is the arithmetic
//! of the project's one tempo, as before.

use std::cell::RefCell;
use std::sync::Arc;

use chip::auto::AutoPoint;
use engine::TempoMap;
use vizia::prelude::*;

use crate::automation::{AutoKey, AutoOwner};
use crate::file::Project;
use crate::params::{self, Owner, Param};
use crate::state::{Arrangement, MenuAction, MenuItem, PPQ};

/// The registry id.
pub const ID: &str = "song.tempo";

thread_local! {
    /// The last map built, by its envelope's hash: the display and the
    /// playhead ask several times a frame.
    static LAST: RefCell<Option<(u64, Arc<TempoMap>)>> = const { RefCell::new(None) };
}

fn key() -> AutoKey {
    (AutoOwner::Main, ID.to_string())
}

/// The tempo map the song plays (`None`: its one tempo).
pub fn map(a: &Arrangement) -> Option<Arc<TempoMap>> {
    let au = &a.automation;
    // Most songs: no key built.
    if au.envs.is_empty() {
        return None;
    }
    let k = key();
    let e = au.get(&k).filter(|_| !au.overridden.contains(&k))?;
    let h = e.points_hash();
    LAST.with_borrow_mut(|last| {
        if let Some((_, m)) = last.as_ref().filter(|(x, _)| *x == h) {
            return Some(m.clone());
        }
        let pts: Vec<AutoPoint> = e.points.iter().map(|p| AutoPoint { tick: p.t, value: p.v, curve: p.c }).collect();
        let m = Arc::new(TempoMap::build(&pts)?);
        *last = Some((h, m.clone()));
        Some(m)
    })
}

/// The seconds from song position 0 to `ticks`.
pub fn seconds(p: &Project, ticks: f64) -> f64 {
    match map(&p.arrangement) {
        Some(m) => m.seconds_at(ticks),
        None => ticks / (PPQ as f64) * 60.0 / p.bpm as f64,
    }
}

/// The samples (rounded) from song position `from` to `to`.
pub fn samples(p: &Project, from: f64, to: f64, rate: u32) -> usize {
    match map(&p.arrangement) {
        Some(m) => ((m.seconds_at(to) - m.seconds_at(from)) * rate as f64).round() as usize,
        None => ((to - from) / (p.bpm as f64 / 60.0 * PPQ as f64) * rate as f64).round() as usize,
    }
}

/// What the display shows at `ticks`: the time (s) and the tempo.
pub fn shown(a: &Arrangement, bpm: f32, ticks: f64) -> (f64, f32) {
    match map(a) {
        Some(m) => {
            let v = a.automation.get(&key()).and_then(|e| e.value_at(ticks)).unwrap_or(bpm);
            (m.seconds_at(ticks), clamp(v))
        }
        None => (ticks / PPQ as f64 * 60.0 / bpm.max(1.0) as f64, bpm),
    }
}

/// The tempo the display shows now (a drag on it starts there).
pub fn shown_bpm(s: &crate::Signals) -> f32 {
    let (bpm, ticks) = s.transport.with_untracked(|t| (t.bpm, t.playhead_ticks));
    s.arrangement.with_untracked(|a| shown(a, bpm, ticks).1)
}

fn clamp(v: f32) -> f32 {
    v.clamp(engine::tempo::MIN_BPM as f32, engine::tempo::MAX_BPM as f32)
}

/// The registry's entry.
pub fn param() -> Param {
    use crate::state::Transport as T;
    Param { id: ID, name: "Song Tempo", unit: "BPM", min: T::MIN_BPM, max: T::MAX_BPM, default: T::DEFAULT_BPM, stepped: false, rate: params::Rate::Smooth }
}

/// The parameter Main's one lane shows: the lane chosen for it (saved with
/// the shown lanes), else the gain.
pub fn main_param(a: &Arrangement) -> Option<Param> {
    let reg = params::registry(Owner::Main);
    let chosen = a.automation.shown.get(&AutoOwner::Main).and_then(|v| v.first());
    let i = chosen.and_then(|id| reg.iter().position(|p| p.id == id)).unwrap_or(0);
    reg.into_iter().nth(i)
}

/// Main's lane shows the registry's parameter `n`.
pub fn choose(a: &mut Arrangement, n: usize) {
    if let Some(p) = params::registry(Owner::Main).get(n) {
        a.automation.shown.insert(AutoOwner::Main, vec![p.id.to_string()]);
    }
}

/// The menu of Main's lane: what it can show (the reference's choosers).
pub fn lane_menu(a: &Arrangement) -> Vec<MenuItem> {
    let now = main_param(a).map(|p| p.id);
    let item = |(i, p): (usize, &Param)| {
        let label = format!("{}{}", crate::views::autolanes::lane_label(p), if a.automation.has(AutoOwner::Main, p.id) { " (automated)" } else { "" });
        MenuItem::new(MenuAction::MainLaneParam(i), label).checked(now == Some(p.id))
    };
    params::registry(Owner::Main).iter().enumerate().map(item).collect()
}

/// A right-click on Main's lane in Automation Mode opens its menu.
pub fn lane_press(cx: &mut EventContext) {
    let k = cx.scale_factor();
    cx.emit(crate::AppEvent::ContextMenu(crate::edit::MenuSite::MainLane, cx.mouse().cursor_x / k, cx.mouse().cursor_y / k));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automation::{Envelope, Pt};
    use crate::state::Transport;

    fn song(points: &[Pt]) -> Project {
        let mut p = Project::new_empty();
        *p.arrangement.automation.edit(&key()) = Envelope::new(points.to_vec());
        p
    }

    #[test]
    fn the_range_is_the_tempo_fields() {
        assert_eq!((Transport::MIN_BPM as f64, Transport::MAX_BPM as f64), (engine::tempo::MIN_BPM, engine::tempo::MAX_BPM));
    }

    /// No envelope: exactly the arithmetic the exporters had.
    #[test]
    fn without_an_envelope_the_times_are_the_projects_tempo() {
        let mut p = Project::new_empty();
        for bpm in [40.0f32, 97.3, 150.0, 300.0] {
            p.bpm = bpm;
            for t in [1u32, 960, 12_345, 1_000_000] {
                let t = t as f64;
                assert_eq!(seconds(&p, t), t / (PPQ as f64) * 60.0 / bpm as f64);
                assert_eq!(samples(&p, 0.0, t, 44_100), (t / (bpm as f64 / 60.0 * PPQ as f64) * 44_100f64).round() as usize);
            }
        }
    }

    #[test]
    fn the_display_follows_the_envelope_at_the_playhead() {
        let mut p = song(&[Pt::new(0, 60.0), Pt::new(3840, 60.0), Pt::new(3840, 240.0)]);
        assert_eq!(shown(&p.arrangement, 150.0, 1920.0), (2.0, 60.0));
        let (secs, bpm) = shown(&p.arrangement, 150.0, 7680.0);
        assert!((secs - 5.0).abs() < 1e-9 && bpm == 240.0, "{secs} {bpm}");
        assert!(p.arrangement.automation.override_key(&key()));
        assert_eq!(shown(&p.arrangement, 150.0, 2400.0), (1.0, 150.0), "overridden: the project's tempo");
    }

    /// The cached map is never another envelope's, and an edit is seen.
    #[test]
    fn the_map_follows_every_edit() {
        let (mut a, b) = (song(&[Pt::new(0, 60.0)]), song(&[Pt::new(0, 120.0)]));
        assert_eq!((seconds(&a, 960.0), seconds(&b, 960.0), seconds(&a, 960.0)), (1.0, 0.5, 1.0));
        a.arrangement.automation.edit(&key()).points[0].v = 240.0;
        assert_eq!(seconds(&a, 960.0), 0.25);
        a.arrangement.automation.edit(&key()).delete(0);
        assert_eq!(seconds(&a, 960.0), 60.0 / a.bpm as f64);
    }

    #[test]
    fn mains_lane_shows_the_gain_until_the_tempo_is_chosen() {
        let mut p = Project::new_empty();
        let a = &mut p.arrangement;
        assert_eq!(main_param(a).unwrap().id, "main.gain");
        let m = lane_menu(a);
        assert_eq!(m.iter().map(|i| (i.label.as_str(), i.checked)).collect::<Vec<_>>(), [("Mixer \u{203A} Main gain", true), ("Mixer \u{203A} Song Tempo", false)]);
        a.auto_mode = true;
        assert_eq!(m[1].action, MenuAction::MainLaneParam(1));
        choose(a, 1);
        let g = crate::views::autolanes::main_lane(a, 2.0, 71.0).unwrap();
        assert_eq!((g.key, g.param.min, g.param.max), (key(), 40.0, 300.0));
        // Saved with the shown lanes.
        let text = crate::file::to_string(&p);
        assert_eq!(main_param(&crate::file::from_str(&text).unwrap().arrangement).unwrap().id, ID);
    }
}
