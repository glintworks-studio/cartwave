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
use crate::params::{self, Param};
use crate::state::{Arrangement, PPQ};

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

/// The BPM range the Song Tempo lane shows (the manual's 26.9.1: two
/// sliders). It changes what the lane shows and what a vertical drag can
/// reach, never a point's value by itself.
pub fn range(a: &Arrangement) -> (f32, f32) {
    let p = param();
    a.automation.tempo_range.unwrap_or((p.min, p.max))
}

/// Sets one end of the range (`min`: the lower), whole BPM, at least 1 apart.
pub fn set_range(a: &mut Arrangement, min: bool, bpm: f32) {
    let (lo, hi) = range(a);
    let p = param();
    let r = if min { (bpm.round().clamp(p.min, hi - 1.0), hi) } else { (lo, bpm.round().clamp(lo + 1.0, p.max)) };
    a.automation.tempo_range = Some(r).filter(|r| *r != (p.min, p.max));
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

    fn lanes(a: &Arrangement) -> Vec<(String, f32, f32)> {
        crate::views::autolanes::main_lanes(a).into_iter().map(|g| (g.key.1, g.top, g.h)).collect()
    }

    /// Manual 26.5.2, 26.9.1: Automation Mode opens Main's lane below its
    /// row (72 px rows, 1 px lines); Song Tempo is in its chooser, under
    /// Mixer; the list's last item narrows the lists.
    #[test]
    fn mains_lane_is_below_its_row_and_its_chooser_has_the_tempo() {
        use crate::state::MenuAction as M;
        const MAIN: usize = usize::MAX;
        let mut p = Project::new_empty();
        let a = &mut p.arrangement;
        assert!(lanes(a).is_empty() && a.main_lane_count() == 0, "outside Automation Mode");
        a.set_auto_mode(true);
        assert_eq!(lanes(a), [("main.gain".to_string(), 73.0, 72.0)]);
        let menu = crate::views::autolanes::chooser_menu(a, MAIN, 0);
        let got: Vec<_> = menu.iter().map(|i| (i.label.as_str(), i.checked, i.action)).collect();
        assert_eq!(got[..2], [("Mixer \u{203A} Main gain", true, M::AutoParam(MAIN, 0, 0)), ("Mixer \u{203A} Song Tempo", false, M::AutoParam(MAIN, 0, 1))]);
        assert_eq!((got.len(), got[3].0, got[3].2), (4, "Show Automated Parameters Only", M::AutoShowAutomated(MAIN)));
        // The default lane is view state: nothing to save until one is chosen.
        assert!(!crate::file::to_string(&p).contains("auto_lanes"));
        let a = &mut p.arrangement;
        a.auto_lane_choose(MAIN, 0, 1);
        assert_eq!(lanes(a), [(ID.to_string(), 73.0, 72.0)]);
        // Another lane, under it; hidden again.
        a.auto_lane_add(MAIN);
        assert_eq!(lanes(a), [(ID.to_string(), 73.0, 72.0), ("main.gain".to_string(), 146.0, 72.0)]);
        a.auto_lane_remove(MAIN, 1);
        assert_eq!(a.main_lane_count(), 1);
        // Saved with the shown lanes (no tempo envelope: version 10 before
        // format 12, which every project saves as now).
        let text = crate::file::to_string(&p);
        assert!(text.contains(&format!("\"version\": {}", crate::file::VERSION)));
        let mut q = crate::file::from_str(&text).unwrap().arrangement;
        q.set_auto_mode(true);
        assert_eq!(lanes(&q), [(ID.to_string(), 73.0, 72.0)]);
    }

    /// An automated tempo is what the lane opens on, as on a track.
    #[test]
    fn mains_lane_opens_on_its_automated_parameter() {
        let mut p = song(&[Pt::new(0, 60.0)]);
        p.arrangement.set_auto_mode(true);
        assert_eq!(lanes(&p.arrangement)[0].0, ID);
    }

    /// The range boxes: whole BPM, at least 1 apart, inside the parameter's.
    /// They move the lane's scale and no point.
    #[test]
    fn the_range_sets_what_the_lane_shows_and_no_value() {
        let mut p = song(&[Pt::new(0, 100.0), Pt::new(3840, 250.0)]);
        let a = &mut p.arrangement;
        let before = a.automation.envs.clone();
        a.set_auto_mode(true);
        let geo = |a: &Arrangement| crate::views::autolanes::main_lanes(a).remove(0);
        assert_eq!((geo(a).param.min, geo(a).param.max), (40.0, 300.0));
        set_range(a, true, 60.4);
        set_range(a, false, 200.0);
        let g = geo(a);
        assert_eq!((g.param.min, g.param.max), (60.0, 200.0));
        // The lane's bottom and top are the range's ends, its middle 130 BPM.
        assert_eq!((g.v_of(g.top + g.h), g.v_of(g.top)), (60.0, 200.0));
        assert!((g.y_of(130.0) - (g.y_of(60.0) + g.y_of(200.0)) * 0.5).abs() < 1e-3);
        assert_eq!(g.y_of(250.0), g.y_of(200.0), "outside the range: at its edge");
        assert_eq!(a.automation.envs, before);
        set_range(a, true, 999.0);
        assert_eq!(range(a), (199.0, 200.0));
        set_range(a, true, 0.0);
        set_range(a, false, 999.0);
        assert_eq!((range(a), a.automation.tempo_range), ((40.0, 300.0), None));
    }
}
