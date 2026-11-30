//! Automation Arm: a control moved outside a gesture (a double-click's reset,
//! a wheel notch, a click that picks a value) is a touch of its own. The next
//! move erases none of the recorded points between the two; only a drag
//! replaces what it passes over (the reference manual, 26.2: what is moved
//! while recording is what is replaced).
//!
//! The real app model without a window: `build_ui` in a bare vizia context,
//! no audio device, its own data folder, driven by the events the views send.
//! The vibrato depth and typed values have their tests elsewhere.

use std::sync::Once;

use chip::driver::ParamId;
use chip::instrument::Seq;
use chip::voice::VoiceKind;
use ui::automation::{AutoOwner, Envelope, Pt};
use ui::state::{lane_dials, Arrangement};
use ui::views::dial::UniField;
use ui::{AppEvent, AppState, Signals};
use vizia::events::EventManager;
use vizia::prelude::*;

type Key = (AutoOwner, String);
type Points = Vec<(u32, f32)>;

struct App {
    cx: Context,
    ev: EventManager,
    s: Signals,
    lane: usize,
    owner: AutoOwner,
}

impl App {
    /// The app with a selected studio track of `kind`. Its instrument sets no
    /// volume or duty, so every dial is live.
    fn new(kind: VoiceKind) -> App {
        static ENV: Once = Once::new();
        ENV.call_once(|| {
            let dir = std::env::temp_dir().join(format!("cartwave-outside-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::env::set_var("CARTWAVE_DATA_DIR", &dir);
            std::env::set_var("CARTWAVE_AUDIO", "0");
        });
        let mut cx = Context::new();
        // What a windowing backend does before it builds the app.
        cx.windows.insert(Entity::root(), WindowState::default());
        ui::build_ui(&mut cx);
        let s = cx.data::<AppState>().s;
        let mut app = App { cx, ev: EventManager::new(), s, lane: 0, owner: AutoOwner::Main };
        s.arrangement.update(|a| {
            a.selection.clear();
            let at = a.lanes.len();
            app.lane = a.insert_track(at, kind, ui::theme::tokens::Rgba::hex(0x4FA8E0));
            app.owner = AutoOwner::Track(a.lanes[app.lane].id);
            let inst = a.current_instrument(app.lane);
            if let Some(i) = a.instruments.get_mut(inst) {
                i.inst.volume = Seq::default();
                i.inst.duty = Seq::default();
            }
        });
        app.send(AppEvent::SelectTrack(app.lane, false));
        app.s.dial_state.set(Default::default());
        app.send(AppEvent::Commit);
        app
    }

    fn send(&mut self, e: AppEvent) {
        // To the root, where the app model lives.
        self.cx.with_current(Entity::root(), |cx| cx.emit(e));
        self.ev.flush_events(&mut self.cx, |_| {});
    }

    fn key(&self, id: &str) -> Key {
        let owner = if id == "main.gain" { AutoOwner::Main } else { self.owner };
        (owner, id.to_string())
    }

    fn set_points(&mut self, id: &str, pts: &[(u32, f32)]) {
        let key = self.key(id);
        self.s.arrangement.update(|a| *a.automation.edit(&key) = Envelope::new(pts.iter().map(|p| Pt::new(p.0, p.1)).collect()));
    }

    fn points(&self, id: &str) -> Points {
        let key = self.key(id);
        self.s.arrangement.with_untracked(|a| a.automation.get(&key).map_or(Vec::new(), |e| e.points.iter().map(|p| (p.t, p.v)).collect()))
    }

    /// Armed and playing at `tick`.
    fn record_at(&mut self, tick: f64) {
        self.s.auto_arm.set(true);
        self.seek(tick);
    }

    fn seek(&mut self, tick: f64) {
        self.s.transport.update(|t| {
            t.playing = true;
            t.playhead_ticks = tick;
        });
    }

    /// The device's control `p`, as the view sets it.
    fn dial(&self, p: ParamId, v: i32) -> AppEvent {
        let chan = self.s.arrangement.with_untracked(|a| a.lanes[self.lane].chan());
        let slot = lane_dials(chan).iter().position(|d| d.0 == p).expect("a dial of this track");
        AppEvent::SetDial(slot, v as f32)
    }
}

/// The envelope before: its ends, and a recorded point between the two moves.
fn before(v: f32, mid: f32) -> Points {
    vec![(0, v), (1200, mid), (3840, v)]
}

/// After a move to `a` at 960 and one to `b` at 1440, each its own touch.
fn kept(v: f32, mid: f32, a: f32, b: f32) -> Points {
    vec![(0, v), (960, a), (1200, mid), (1440, b), (3840, v)]
}

/// A reset at 960 outside any gesture (`reset`, to `a`), then a drag at 1440
/// (`drag`, to `b`): the point between is kept.
fn reset_then_drag(app: &mut App, id: &str, (v, mid): (f32, f32), (reset, a): (AppEvent, f32), (drag, b): (AppEvent, f32)) {
    app.set_points(id, &before(v, mid));
    app.record_at(960.0);
    app.send(reset);
    app.send(AppEvent::Commit);
    app.seek(1440.0);
    app.send(AppEvent::GestureBegin);
    app.send(drag);
    app.send(AppEvent::GestureEnd);
    assert_eq!(app.points(id), kept(v, mid, a, b), "{id}: a reset, then a drag");
}

/// Two moves outside any gesture (wheel notches, clicks): the same.
fn move_then_move(app: &mut App, id: &str, (v, mid): (f32, f32), (first, a): (AppEvent, f32), (second, b): (AppEvent, f32)) {
    app.set_points(id, &before(v, mid));
    app.record_at(960.0);
    app.send(first);
    app.send(AppEvent::Commit);
    app.seek(1440.0);
    app.send(second);
    app.send(AppEvent::Commit);
    assert_eq!(app.points(id), kept(v, mid, a, b), "{id}: two moves");
}

/// A device control: its default by a double-click, then a drag to an end.
fn dial_reset(kind: VoiceKind, p: ParamId, id: &str) {
    let mut app = App::new(kind);
    let (lo, hi, def) = p.range(kind.lane());
    let end = if def == hi { lo } else { hi };
    let (reset, drag) = (app.dial(p, def), app.dial(p, end));
    reset_then_drag(&mut app, id, (lo as f32, hi as f32), (reset, def as f32), (drag, end as f32));
}

/// The same control, two wheel notches.
fn dial_wheel(kind: VoiceKind, p: ParamId, id: &str) {
    let mut app = App::new(kind);
    let (lo, hi, _) = p.range(kind.lane());
    let (one, two) = (app.dial(p, hi), app.dial(p, lo));
    move_then_move(&mut app, id, (lo as f32, hi as f32), (one, hi as f32), (two, lo as f32));
}

macro_rules! dials {
    ($($name:ident: $kind:ident $param:ident $id:literal;)*) => {
        mod dial_resets {
            use super::*;
            $(#[test] fn $name() { dial_reset(VoiceKind::$kind, ParamId::$param, $id); })*
        }
        mod dial_wheels {
            use super::*;
            $(#[test] fn $name() { dial_wheel(VoiceKind::$kind, ParamId::$param, $id); })*
        }
    };
}

dials! {
    pulse_duty: Pulse Duty "chip.duty";
    pulse_volume: Pulse Volume "chip.volume";
    pulse_envelope: Pulse Envelope "chip.envelope";
    pulse_sweep: Pulse Sweep "chip.sweep";
    pulse_sweep_rate: Pulse SweepRate "chip.sweep_rate";
    noise_mode: Noise NoiseMode "chip.noise_mode";
    noise_period: Noise NoisePeriod "chip.noise_period";
    noise_volume: Noise Volume "chip.volume";
    noise_envelope: Noise Envelope "chip.envelope";
    dpcm_sample: Dpcm Sample "chip.sample";
    dpcm_rate: Dpcm Rate "chip.rate";
    dpcm_loop: Dpcm Loop "chip.loop";
    vrc6_duty: Vrc6Pulse Duty "chip.duty";
    vrc6_volume: Vrc6Pulse Volume "chip.volume";
    saw_rate: Saw Rate "chip.rate";
}

/// Every dial of every track type is in the list above.
#[test]
fn the_dial_list_is_complete() {
    let n: usize = VoiceKind::ALL.iter().map(|k| ParamId::for_lane(k.lane()).len()).sum();
    assert_eq!(n, 15);
}

fn uni(f: UniField, v: u8) -> AppEvent {
    AppEvent::SetUnison(f, v)
}

#[test]
fn a_reset_unison() {
    reset_then_drag(&mut App::new(VoiceKind::Pulse), "voice.unison", (2.0, 5.0), (uni(UniField::Voices, 1), 1.0), (uni(UniField::Voices, 4), 4.0));
}

#[test]
fn a_reset_detune() {
    reset_then_drag(&mut App::new(VoiceKind::Pulse), "voice.detune", (2.0, 5.0), (uni(UniField::Detune, 0), 0.0), (uni(UniField::Detune, 9), 9.0));
}

#[test]
fn a_reset_drift() {
    reset_then_drag(&mut App::new(VoiceKind::Pulse), "voice.drift", (2.0, 5.0), (uni(UniField::Drift, 0), 0.0), (uni(UniField::Drift, 9), 9.0));
}

#[test]
fn a_wheeled_unison_detune_and_drift() {
    for (f, id) in [(UniField::Voices, "voice.unison"), (UniField::Detune, "voice.detune"), (UniField::Drift, "voice.drift")] {
        move_then_move(&mut App::new(VoiceKind::Pulse), id, (2.0, 5.0), (uni(f, 3), 3.0), (uni(f, 4), 4.0));
    }
}

#[test]
fn a_wheeled_volume() {
    let mut app = App::new(VoiceKind::Pulse);
    let l = app.lane;
    move_then_move(&mut app, "track.gain", (-20.0, -3.0), (AppEvent::SetLaneVolume(l, -1.0), -1.0), (AppEvent::SetLaneVolume(l, -2.0), -2.0));
}

#[test]
fn a_wheeled_volume_then_a_drag() {
    let mut app = App::new(VoiceKind::Pulse);
    let l = app.lane;
    reset_then_drag(&mut app, "track.gain", (-20.0, -3.0), (AppEvent::SetLaneVolume(l, -1.0), -1.0), (AppEvent::SetLaneVolume(l, -9.0), -9.0));
}

#[test]
fn a_wheeled_pan() {
    let mut app = App::new(VoiceKind::Pulse);
    let l = app.lane;
    move_then_move(&mut app, "track.pan", (0.0, 30.0), (AppEvent::SetLanePan(l, 1), 1.0), (AppEvent::SetLanePan(l, 2), 2.0));
}

#[test]
fn a_wheeled_pan_then_a_drag() {
    let mut app = App::new(VoiceKind::Pulse);
    let l = app.lane;
    reset_then_drag(&mut app, "track.pan", (0.0, 30.0), (AppEvent::SetLanePan(l, 1), 1.0), (AppEvent::SetLanePan(l, -40), -40.0));
}

#[test]
fn a_wheeled_main_gain() {
    move_then_move(&mut App::new(VoiceKind::Pulse), "main.gain", (-20.0, -3.0), (AppEvent::SetMasterDb(-1.0), -1.0), (AppEvent::SetMasterDb(-2.0), -2.0));
}

#[test]
fn a_wheeled_main_gain_then_a_drag() {
    reset_then_drag(&mut App::new(VoiceKind::Pulse), "main.gain", (-20.0, -3.0), (AppEvent::SetMasterDb(-1.0), -1.0), (AppEvent::SetMasterDb(-9.0), -9.0));
}

/// Control (passes before and after): the other way round, a drag and then a
/// wheel notch. The drag's touch ends at its release.
#[test]
fn a_drag_then_a_wheel_notch() {
    let mut app = App::new(VoiceKind::Pulse);
    let l = app.lane;
    app.set_points("track.pan", &before(0.0, 30.0));
    app.record_at(960.0);
    app.send(AppEvent::GestureBegin);
    app.send(AppEvent::SetLanePan(l, 7));
    app.send(AppEvent::GestureEnd);
    app.seek(1440.0);
    app.send(AppEvent::SetLanePan(l, 8));
    assert_eq!(app.points("track.pan"), kept(0.0, 30.0, 7.0, 8.0));
}

/// Control (passes before and after): one drag is one touch, and replaces
/// the points it passes over.
#[test]
fn a_drag_still_replaces_what_it_passes_over() {
    let mut app = App::new(VoiceKind::Pulse);
    let l = app.lane;
    app.set_points("track.pan", &before(0.0, 30.0));
    app.set_points("voice.detune", &before(2.0, 5.0));
    app.record_at(960.0);
    app.send(AppEvent::GestureBegin);
    app.send(AppEvent::SetLanePan(l, 7));
    app.send(uni(UniField::Detune, 3));
    app.seek(1440.0);
    app.send(AppEvent::SetLanePan(l, 8));
    app.send(uni(UniField::Detune, 4));
    app.send(AppEvent::GestureEnd);
    assert_eq!(app.points("track.pan"), [(0, 0.0), (960, 7.0), (1440, 8.0), (3840, 0.0)]);
    assert_eq!(app.points("voice.detune"), [(0, 2.0), (960, 3.0), (1440, 4.0), (3840, 2.0)]);
}

// ─────────────────────────── The render itself ───────────────────────────

const SR: usize = 48_000;

/// Both channels, four seconds from the start, only `lane` heard.
fn render(arrangement: Arrangement, lane: usize) -> Vec<f32> {
    let heard: Vec<bool> = (0..arrangement.lanes.len()).map(|i| i == lane).collect();
    let p = ui::file::Project { arrangement, bpm: 120.0, ..ui::file::Project::new_empty() };
    let (mut m, snap) = ui::tracks::offline_mixdown(&p, SR as u32, &heard, false);
    m.player.set_loop_end(1.0e12);
    m.player.play();
    let mut out = Vec::new();
    let (mut l, mut r) = ([0f32; 512], [0f32; 512]);
    for _ in 0..(4 * SR / 512) {
        m.render_stereo(&snap, &mut l, &mut r);
        out.extend(l.iter().chain(&r));
    }
    out
}

/// What was recorded renders, bit for bit, as the envelope written by hand
/// with the point kept; and not as the one with it erased.
fn null_test(kind: VoiceKind, id: &str, (v, mid): (f32, f32), reset: impl Fn(&App) -> AppEvent, a: f32, drag: impl Fn(&App) -> AppEvent, b: f32) {
    let mut app = App::new(kind);
    let lane = app.lane;
    app.s.arrangement.update(|arr| {
        arr.lanes[lane].unison.voices = 3;
        let clip = arr.add_clip(lane, 0, 3840);
        let c = arr.clip_mut(clip).unwrap();
        for (k, pitch) in [57u8, 60, 64, 69].into_iter().enumerate() {
            c.notes.push(ui::notes::Note::new(k as u32 + 1, 120 + k as u32 * 900, 700, pitch));
        }
        c.next_note_id = 5;
        arr.selection.clear();
    });
    let key = app.key(id);
    let (reset, drag) = (reset(&app), drag(&app));
    app.set_points(id, &before(v, mid));
    app.record_at(960.0);
    app.send(reset);
    app.seek(1440.0);
    app.send(AppEvent::GestureBegin);
    app.send(drag);
    app.send(AppEvent::GestureEnd);
    let recorded = app.s.arrangement.get_untracked();
    let with = |pts: Points| {
        let mut arr = recorded.clone();
        *arr.automation.edit(&key) = Envelope::new(pts.into_iter().map(|p| Pt::new(p.0, p.1)).collect());
        render(arr, lane)
    };
    let expected = with(kept(v, mid, a, b));
    let erased = with(vec![(0, v), (960, a), (1440, b), (3840, v)]);
    let got = render(recorded.clone(), lane);
    assert!(expected.iter().any(|s| *s != 0.0), "{id}: it sounds");
    assert!(expected != erased, "{id}: the kept point is heard, or this proves nothing");
    let bits = |x: &[f32]| ui::render::hash(x);
    assert_eq!(bits(&got), bits(&expected), "{id}: sample-identical to the envelope with the point kept");
    assert!(got == expected, "{id}");
}

#[test]
fn null_test_volume() {
    null_test(VoiceKind::Pulse, "track.gain", (-20.0, -3.0), |a| AppEvent::SetLaneVolume(a.lane, -1.0), -1.0, |a| AppEvent::SetLaneVolume(a.lane, -9.0), -9.0);
}

#[test]
fn null_test_pan() {
    null_test(VoiceKind::Pulse, "track.pan", (0.0, 40.0), |a| AppEvent::SetLanePan(a.lane, 1), 1.0, |a| AppEvent::SetLanePan(a.lane, -40), -40.0);
}

#[test]
fn null_test_unison() {
    null_test(VoiceKind::Pulse, "voice.unison", (1.0, 5.0), |_| uni(UniField::Voices, 1), 1.0, |_| uni(UniField::Voices, 2), 2.0);
}

#[test]
fn null_test_detune() {
    null_test(VoiceKind::Pulse, "voice.detune", (5.0, 45.0), |_| uni(UniField::Detune, 0), 0.0, |_| uni(UniField::Detune, 10), 10.0);
}

#[test]
fn null_test_drift() {
    null_test(VoiceKind::Pulse, "voice.drift", (2.0, 20.0), |_| uni(UniField::Drift, 0), 0.0, |_| uni(UniField::Drift, 4), 4.0);
}

#[test]
fn null_test_pulse_duty() {
    null_test(VoiceKind::Pulse, "chip.duty", (0.0, 3.0), |a| a.dial(ParamId::Duty, 2), 2.0, |a| a.dial(ParamId::Duty, 0), 0.0);
}

#[test]
fn null_test_pulse_volume() {
    null_test(VoiceKind::Pulse, "chip.volume", (15.0, 2.0), |a| a.dial(ParamId::Volume, 12), 12.0, |a| a.dial(ParamId::Volume, 15), 15.0);
}

#[test]
fn null_test_noise_period() {
    null_test(VoiceKind::Noise, "chip.noise_period", (2.0, 14.0), |a| a.dial(ParamId::NoisePeriod, 4), 4.0, |a| a.dial(ParamId::NoisePeriod, 1), 1.0);
}

#[test]
fn null_test_saw_rate() {
    null_test(VoiceKind::Saw, "chip.rate", (4.0, 40.0), |a| a.dial(ParamId::Rate, 10), 10.0, |a| a.dial(ParamId::Rate, 20), 20.0);
}
