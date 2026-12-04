//! Touching an automated control by hand overrides its automation (VISION.md
//! "Automation"; UX.md §5.6 L5; R111), whichever way it is touched: the fader
//! dragged, a typed volume or pan, the device's vibrato knobs and macro graph.
//!
//! The real app model without a window: `build_ui` in a bare vizia context,
//! no audio device, its own data folder, driven by the events the views send.

use std::sync::Once;

use chip::voice::VoiceKind;
use ui::automation::{AutoOwner, Envelope, Pt};
use ui::edit::{RenameSpec, RenameTarget};
use ui::{AppEvent, AppState, Signals};
use vizia::events::EventManager;
use vizia::prelude::*;

struct App {
    cx: Context,
    ev: EventManager,
    s: Signals,
    lane: usize,
    owner: AutoOwner,
}

impl App {
    /// The app with a selected studio track of `kind`, with an envelope for
    /// each of `automated`.
    fn new(kind: VoiceKind, automated: &[&str]) -> App {
        static ENV: Once = Once::new();
        ENV.call_once(|| {
            let dir = std::env::temp_dir().join(format!("cartwave-touch-{}", std::process::id()));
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
            for id in automated {
                *a.automation.edit(&(app.owner, id.to_string())) = Envelope::new(vec![Pt::new(0, 1.0), Pt::new(3840, 2.0)]);
            }
        });
        app.send(AppEvent::SelectTrack(app.lane, false));
        app.send(AppEvent::Commit);
        assert_eq!(app.overridden(), Vec::<String>::new(), "nothing touched yet");
        app
    }

    fn send(&mut self, e: AppEvent) {
        // To the root, where the app model lives.
        self.cx.with_current(Entity::root(), |cx| cx.emit(e));
        self.ev.flush_events(&mut self.cx, |_| {});
    }

    /// A value typed into the track's volume or pan field, then Enter (what
    /// the field sends; `open_rename` needs a drawn row to place it).
    fn type_value(&mut self, target: RenameTarget, text: &str) {
        self.s.rename.set(Some(RenameSpec { target, x: 0.0, y: 0.0, w: 60.0, text: "(before)".into() }));
        self.send(AppEvent::RenameSubmit(target, text.into()));
        assert!(self.s.rename.get_untracked().is_none(), "the field closed");
    }

    fn inst(&self) -> ui::instruments::InstId {
        self.s.arrangement.with_untracked(|a| a.current_instrument(self.lane))
    }

    /// The overridden parameters of the track (sorted).
    fn overridden(&self) -> Vec<String> {
        self.s.arrangement.with_untracked(|a| a.automation.overridden.iter().filter(|(o, _)| *o == self.owner).map(|(_, id)| id.clone()).collect())
    }

    /// How many of the track's envelopes the engine hears.
    fn heard(&self) -> usize {
        self.s.arrangement.with_untracked(|a| a.automation.engine_track(&a.lanes[self.lane], self.s.target.get_untracked()).0.len())
    }

    fn points(&self, id: &str) -> usize {
        self.s.arrangement.with_untracked(|a| a.automation.get(&(self.owner, id.to_string())).map_or(0, |e| e.len()))
    }

    /// Armed and playing at `tick`.
    fn record_at(&mut self, tick: f64) {
        self.s.auto_arm.set(true);
        self.s.transport.update(|t| {
            t.playing = true;
            t.playhead_ticks = tick;
        });
    }
}

const FADER_PAN: &[&str] = &["track.gain", "track.pan"];
const MACROS: &[&str] = &["macro.volume", "macro.arpeggio", "macro.pitch", "macro.vibrato", "macro.duty"];

/// The control: the paths that already override (this harness sees them).
#[test]
fn a_dragged_fader_and_pan_override() {
    let mut app = App::new(VoiceKind::Pulse, FADER_PAN);
    app.send(AppEvent::SetLaneVolume(app.lane, -6.0));
    assert_eq!(app.overridden(), ["track.gain"]);
    app.send(AppEvent::SetLanePan(app.lane, 10));
    assert_eq!(app.overridden(), ["track.gain", "track.pan"]);
    assert_eq!(app.heard(), 0);
}

#[test]
fn a_typed_volume_overrides_its_automation() {
    for text in ["-6", "-inf"] {
        let mut app = App::new(VoiceKind::Pulse, FADER_PAN);
        app.type_value(RenameTarget::Volume(app.lane), text);
        let db = app.s.arrangement.with_untracked(|a| a.lanes[app.lane].vol_db);
        assert_eq!(db, if text == "-6" { -6.0 } else { f32::NEG_INFINITY }, "the typed value is stored");
        assert_eq!(app.overridden(), ["track.gain"], "{text}");
        assert_eq!(app.heard(), 1, "the typed volume plays; the pan's envelope still does");
    }
}

#[test]
fn a_typed_pan_overrides_its_automation() {
    let mut app = App::new(VoiceKind::Pulse, FADER_PAN);
    app.type_value(RenameTarget::Pan(app.lane), "25L");
    assert_eq!(app.s.arrangement.with_untracked(|a| a.lanes[app.lane].pan), -25, "the typed value is stored");
    assert_eq!(app.overridden(), ["track.pan"]);
    assert_eq!(app.heard(), 1);
}

/// The envelope drives the vibrato's depth only: Rate and Delay are heard as
/// they are, so moving them overrides nothing.
#[test]
fn the_vibrato_depth_overrides_its_automation() {
    let mut app = App::new(VoiceKind::Pulse, MACROS);
    for which in [1, 2] {
        app.send(AppEvent::EditVibrato { inst: app.inst(), which, value: 9 });
        assert_eq!(app.overridden(), Vec::<String>::new(), "rate and delay aren't automated");
    }
    app.send(AppEvent::EditVibrato { inst: app.inst(), which: 0, value: 37 });
    assert_eq!(app.overridden(), ["macro.vibrato"]);
    assert_eq!(app.heard(), MACROS.len() - 1);
}

#[test]
fn a_drawn_macro_overrides_its_automation() {
    for (which, id) in [(0, "macro.volume"), (1, "macro.arpeggio"), (2, "macro.pitch"), (3, "macro.duty")] {
        let mut app = App::new(VoiceKind::Pulse, MACROS);
        app.send(AppEvent::EditMacro { inst: app.inst(), which, step: 0, value: 3 });
        assert_eq!(app.overridden(), [id]);
    }
    // The triangle's volume macro is its gate.
    let mut app = App::new(VoiceKind::Triangle, &["macro.gate", "macro.pitch"]);
    app.send(AppEvent::EditMacro { inst: app.inst(), which: 0, step: 0, value: 3 });
    assert_eq!(app.overridden(), ["macro.gate"]);
}

/// The loop and release points are part of the macro the envelope replaces.
#[test]
fn a_moved_macro_point_overrides_its_automation() {
    let mut app = App::new(VoiceKind::Pulse, MACROS);
    app.s.arrangement.update(|a| {
        let id = a.current_instrument(app.lane);
        a.instruments.get_mut(id).unwrap().inst.arp = chip::instrument::Seq::new(&[0, 4, 7], chip::instrument::NONE, chip::instrument::NONE);
    });
    app.send(AppEvent::EditMacroPoint { inst: app.inst(), which: 1, release: false, at: Some(1) });
    assert_eq!(app.overridden(), ["macro.arpeggio"]);
}

/// Only what was touched, only where there is automation, and only if it
/// changed (as the fader).
#[test]
fn nothing_else_is_overridden() {
    let mut app = App::new(VoiceKind::Pulse, &[]);
    app.type_value(RenameTarget::Volume(app.lane), "-6");
    app.send(AppEvent::EditVibrato { inst: app.inst(), which: 0, value: 37 });
    app.send(AppEvent::EditMacro { inst: app.inst(), which: 0, step: 0, value: 3 });
    assert_eq!(app.overridden(), Vec::<String>::new(), "no envelope, nothing to override");
    let mut app = App::new(VoiceKind::Pulse, FADER_PAN);
    app.type_value(RenameTarget::Volume(app.lane), "loud");
    app.type_value(RenameTarget::Pan(app.lane), "C");
    assert_eq!(app.overridden(), Vec::<String>::new(), "not a volume; the pan is already centred");
}

/// Re-Enable puts a typed value's envelope back, and it is one undo step.
#[test]
fn a_typed_value_re_enables_and_undoes() {
    let mut app = App::new(VoiceKind::Pulse, FADER_PAN);
    app.type_value(RenameTarget::Volume(app.lane), "-6");
    assert_eq!(app.heard(), 1);
    app.s.arrangement.update(|a| {
        a.automation.re_enable();
    });
    assert_eq!(app.heard(), 2, "the envelope was kept");
    app.send(AppEvent::Undo);
    assert_eq!(app.s.arrangement.with_untracked(|a| a.lanes[app.lane].vol_db), 0.0, "one undo step");
    assert_eq!(app.points("track.gain"), 2);
}

/// Armed and playing, a typed value is recorded at the playhead (as a moved
/// fader), in the typed value's undo step; the next typed value erases
/// nothing between the two (each is its own touch).
#[test]
fn armed_a_typed_value_is_recorded() {
    let mut app = App::new(VoiceKind::Pulse, FADER_PAN);
    app.record_at(960.0);
    app.type_value(RenameTarget::Volume(app.lane), "-6");
    assert_eq!((app.points("track.gain"), app.overridden().len()), (3, 0), "recorded, not overridden");
    app.s.arrangement.update(|a| {
        a.automation.edit(&(app.owner, "track.gain".into())).add(1440, -1.0);
    });
    app.send(AppEvent::Commit);
    app.s.transport.update(|t| t.playhead_ticks = 1920.0);
    app.type_value(RenameTarget::Volume(app.lane), "-9");
    assert_eq!(app.points("track.gain"), 5, "the point at 1440 is still there");
    app.send(AppEvent::Undo);
    assert_eq!(app.points("track.gain"), 4, "the point and the value: one undo step");
}

/// Armed and playing, a drawn macro step isn't a value to record (it is one
/// frame of a shape): the macro still overrides, and the envelope is kept.
#[test]
fn armed_a_drawn_macro_overrides_and_keeps_the_envelope() {
    let mut app = App::new(VoiceKind::Pulse, MACROS);
    app.record_at(960.0);
    app.send(AppEvent::EditMacro { inst: app.inst(), which: 0, step: 0, value: 3 });
    assert_eq!(app.overridden(), ["macro.volume"]);
    assert_eq!(app.points("macro.volume"), 2);
}

// ─────────────────────────── The render itself ───────────────────────────
//
// The three choices, each with the section that decided it (the reference
// manual, checked 2026-11-29):
//
// 1. A drawn macro step overrides, armed or not, and is never recorded. 26.2
//    records parameter values; a drawn step isn't one (the envelope holds
//    one value in place of the whole macro). The manual is silent on drawn
//    data; 26.4 (a hand change not recorded overrides) is the nearest rule.
// 2. Vibrato rate and delay override nothing: 26.4 is per parameter, and
//    only the depth has an envelope (`macro.vibrato`).
// 3. On a shared instrument only the edited track's envelope is overridden:
//    26.4 is per parameter, and 26.5.2 gives envelopes to tracks. The manual
//    is silent on shared instruments.

const SR: usize = 48_000;

/// A render's bits, compared exactly; a failure prints its hash and peak.
#[derive(PartialEq)]
struct Bits(Vec<f32>);

impl std::fmt::Debug for Bits {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let peak = self.0.iter().fold(0f32, |m, v| m.max(v.abs()));
        write!(f, "{:016x} (peak {peak})", ui::render::hash(&self.0))
    }
}

/// Both channels of `arrangement`, four seconds from the start, with only
/// track `lane` heard.
fn bits_of(arrangement: ui::state::Arrangement, lane: usize) -> Bits {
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
    Bits(out)
}

/// The first note's tick. Not 0: a track starts a render at its fader's and
/// pan's own values and ramps to the envelope's at the first frame tick (see
/// `a_render_from_zero_starts_at_the_controls_own_value`).
const FIRST_NOTE: u32 = 120;

fn add_notes(a: &mut ui::state::Arrangement, lane: usize) {
    add_notes_at(a, lane, FIRST_NOTE);
}

fn add_notes_at(a: &mut ui::state::Arrangement, lane: usize, first: u32) {
    let id = a.add_clip(lane, 0, 3840);
    let c = a.clip_mut(id).unwrap();
    for (k, pitch) in [57u8, 60, 64, 69].into_iter().enumerate() {
        c.notes.push(ui::notes::Note::new(k as u32 + 1, first + k as u32 * 900, 700, pitch));
    }
    c.next_note_id = 5;
    a.selection.clear();
}

impl App {
    fn key(&self, id: &str) -> (AutoOwner, String) {
        (self.owner, id.to_string())
    }

    /// Notes to hear on the track, and one envelope.
    fn sounding(kind: VoiceKind, id: &str, env: (f32, f32)) -> App {
        let mut app = App::new(kind, &[]);
        let (lane, key) = (app.lane, app.key(id));
        app.s.arrangement.update(|a| {
            add_notes(a, lane);
            *a.automation.edit(&key) = Envelope::new(vec![Pt::new(0, env.0), Pt::new(3840, env.1)]);
        });
        app.send(AppEvent::Commit);
        app
    }

    /// What the engine would play now.
    fn bits(&self, lane: usize) -> Bits {
        bits_of(self.s.arrangement.get_untracked(), lane)
    }

    /// The same with the envelope `id` deleted: the control's value alone.
    fn bits_without(&self, id: &str) -> Bits {
        let mut a = self.s.arrangement.get_untracked();
        a.automation.envs.remove(&self.key(id));
        a.automation.overridden.clear();
        bits_of(a, self.lane)
    }

    fn pts(&self, id: &str) -> Vec<(u32, f32)> {
        self.s.arrangement.with_untracked(|a| a.automation.get(&self.key(id)).map_or(Vec::new(), |e| e.points.iter().map(|p| (p.t, p.v)).collect()))
    }

    fn depth(&self) -> u8 {
        self.s.arrangement.with_untracked(|a| a.instruments.get(a.current_instrument(self.lane)).unwrap().inst.vibrato.depth)
    }
}

/// The measurement: with the envelope heard, `edit` by hand overrides it;
/// the render is then, bit for bit, the render with the envelope deleted (its
/// value no longer reaches the control or the sound); Re-Enable puts the
/// first render back, bit for bit.
fn measure(kind: VoiceKind, id: &str, env: (f32, f32), edit: impl Fn(&mut App)) {
    let mut app = App::sounding(kind, id, env);
    let lane = app.lane;
    let before = app.bits(lane);
    assert!(before.0.iter().any(|v| *v != 0.0), "{id}: it sounds");
    assert_ne!(before, app.bits_without(id), "{id}: the envelope is heard, or this proves nothing");
    edit(&mut app);
    assert_eq!(app.overridden(), [id], "{id}: in `overridden`");
    assert_eq!(app.points(id), 2, "{id}: the envelope is kept");
    let after = app.bits(lane);
    assert_ne!(after, before, "{id}: the hand's value is heard");
    assert_eq!(after, app.bits_without(id), "{id}: the envelope's value is gone from the render");
    app.send(AppEvent::Run(ui::shortcuts::Action::ReEnableAutomation));
    assert_eq!(app.overridden(), Vec::<String>::new(), "{id}: re-enabled");
    assert_eq!(app.bits(lane), before, "{id}: Re-Enable restores the render");
}

#[test]
fn measured_a_typed_volume() {
    for text in ["-6", "-inf"] {
        measure(VoiceKind::Pulse, "track.gain", (-20.0, -3.0), |a| a.type_value(RenameTarget::Volume(a.lane), text));
    }
}

#[test]
fn measured_a_typed_pan() {
    measure(VoiceKind::Pulse, "track.pan", (40.0, -40.0), |a| a.type_value(RenameTarget::Pan(a.lane), "25L"));
}

#[test]
fn measured_the_vibrato_depth() {
    measure(VoiceKind::Pulse, "macro.vibrato", (40.0, 80.0), |a| a.send(AppEvent::EditVibrato { inst: a.inst(), which: 0, value: 5 }));
}

fn measure_macro(kind: VoiceKind, which: usize, id: &str, env: (f32, f32), value: i8) {
    measure(kind, id, env, |a| a.send(AppEvent::EditMacro { inst: a.inst(), which, step: 0, value }));
}

#[test]
fn measured_the_volume_macro() {
    measure_macro(VoiceKind::Pulse, 0, "macro.volume", (4.0, 12.0), 2);
}

#[test]
fn measured_the_arpeggio_macro() {
    measure_macro(VoiceKind::Pulse, 1, "macro.arpeggio", (3.0, 9.0), 5);
}

#[test]
fn measured_the_pitch_macro() {
    measure_macro(VoiceKind::Pulse, 2, "macro.pitch", (30.0, 60.0), 5);
}

#[test]
fn measured_the_duty_macro() {
    measure_macro(VoiceKind::Pulse, 3, "macro.duty", (2.0, 8.0), 12);
}

#[test]
fn measured_the_triangles_gate() {
    measure_macro(VoiceKind::Triangle, 0, "macro.gate", (1.0, 0.0), 0);
}

#[test]
fn measured_a_moved_macro_point() {
    measure(VoiceKind::Pulse, "macro.arpeggio", (3.0, 9.0), |a| {
        let inst = a.inst();
        a.s.arrangement.update(|arr| {
            arr.instruments.get_mut(inst).unwrap().inst.arp = chip::instrument::Seq::new(&[0, 4, 7], chip::instrument::NONE, chip::instrument::NONE);
        });
        a.send(AppEvent::EditMacroPoint { inst, which: 1, release: false, at: Some(1) });
    });
}

/// With a clip that has its own instrument selected, the device edits that
/// one: the envelope of the clip's track (it drives every note there) is
/// overridden. An edit of an instrument the device doesn't show overrides
/// nothing.
#[test]
fn a_selected_clips_own_instrument_overrides_its_tracks_envelope() {
    let mut app = App::new(VoiceKind::Pulse, MACROS);
    let (lane, default) = (app.lane, app.inst());
    let mut own = 0;
    app.s.arrangement.update(|a| {
        let clip = a.add_clip(lane, 0, 3840);
        own = a.instruments.add(ui::instruments::LaneInstrument::named("Square Lead")).unwrap();
        a.clip_mut(clip).unwrap().instrument = Some(own);
        a.selection = vec![clip];
    });
    assert_eq!(app.inst(), own, "the device shows the clip's");
    app.send(AppEvent::EditMacro { inst: default, which: 0, step: 0, value: 3 });
    assert_eq!(app.overridden(), Vec::<String>::new());
    app.send(AppEvent::EditMacro { inst: own, which: 0, step: 0, value: 3 });
    assert_eq!(app.overridden(), ["macro.volume"]);
}

/// Choice 2: with the depth automated, the rate and the delay are heard at
/// once and override nothing.
#[test]
fn measured_rate_and_delay_are_heard_under_the_envelope() {
    for (which, value) in [(1, 13), (2, 40)] {
        let mut app = App::sounding(VoiceKind::Pulse, "macro.vibrato", (40.0, 80.0));
        let before = app.bits(app.lane);
        app.send(AppEvent::EditVibrato { inst: app.inst(), which, value });
        assert_eq!(app.overridden(), Vec::<String>::new(), "knob {which}");
        assert_ne!(app.bits(app.lane), before, "knob {which} is heard");
    }
}

/// Choice 3: two tracks play one instrument, each with its own envelopes. An
/// edit on the selected track's device overrides that track's; the other's
/// still play, and its render doesn't change by a bit.
#[test]
fn measured_a_shared_instrument_overrides_the_selected_track_only() {
    let mut app = App::new(VoiceKind::Pulse, &[]);
    let (a0, b) = (app.lane, app.lane + 1);
    app.s.arrangement.update(|a| {
        a.insert_track(b, VoiceKind::Pulse, ui::theme::tokens::Rgba::hex(0x7F86E0));
        a.instruments.lanes[b] = a.instruments.lane_id(a0);
        for l in [a0, b] {
            add_notes(a, l);
            let owner = AutoOwner::Track(a.lanes[l].id);
            *a.automation.edit(&(owner, "macro.volume".into())) = Envelope::new(vec![Pt::new(0, 4.0), Pt::new(3840, 12.0)]);
            *a.automation.edit(&(owner, "macro.vibrato".into())) = Envelope::new(vec![Pt::new(0, 40.0), Pt::new(3840, 80.0)]);
        }
    });
    app.send(AppEvent::SelectTrack(a0, false));
    app.send(AppEvent::Commit);
    let (a_was, b_was) = (app.bits(a0), app.bits(b));
    app.send(AppEvent::EditMacro { inst: app.inst(), which: 0, step: 0, value: 2 });
    app.send(AppEvent::EditVibrato { inst: app.inst(), which: 0, value: 5 });
    assert_eq!(app.s.arrangement.with_untracked(|a| a.automation.overridden.len()), 2, "none of the other track's");
    assert_eq!(app.overridden(), ["macro.vibrato", "macro.volume"]);
    assert_ne!(app.bits(a0), a_was, "heard on the edited track");
    assert_eq!(app.bits(b), b_was, "the other track's envelopes still play");
}

/// A note on tick 0 hears the fader's own value before the first frame tick's
/// ramp takes it to the envelope's, whichever way the fader was set: a typed
/// value and the same value dragged give one render after Re-Enable.
#[test]
fn a_render_from_zero_starts_at_the_controls_own_value() {
    let render = |typed: Option<bool>| {
        let mut app = App::new(VoiceKind::Pulse, &[]);
        let (lane, key) = (app.lane, app.key("track.gain"));
        app.s.arrangement.update(|a| {
            add_notes_at(a, lane, 0);
            *a.automation.edit(&key) = Envelope::new(vec![Pt::new(0, -20.0), Pt::new(3840, -3.0)]);
        });
        app.send(AppEvent::Commit);
        match typed {
            Some(true) => app.type_value(RenameTarget::Volume(lane), "-6"),
            Some(false) => app.send(AppEvent::SetLaneVolume(lane, -6.0)),
            None => {}
        }
        app.send(AppEvent::Run(ui::shortcuts::Action::ReEnableAutomation));
        app.bits(lane)
    };
    let (untouched, typed, dragged) = (render(None), render(Some(true)), render(Some(false)));
    assert_eq!(typed, dragged, "typed as dragged");
    // The ramp, then the output filter's decay: gone within half a second.
    assert_ne!(untouched, typed, "the start differs");
    let half = SR / 2 / 512 * 1024;
    assert!(untouched.0[half..] == typed.0[half..], "and nothing after it");
}

/// Choice 1: armed and playing, no macro drawn is recorded: each overrides.
#[test]
fn armed_no_macro_is_recorded() {
    for (which, id) in [(0, "macro.volume"), (1, "macro.arpeggio"), (2, "macro.pitch"), (3, "macro.duty")] {
        let mut app = App::new(VoiceKind::Pulse, MACROS);
        let was = app.pts(id);
        app.record_at(960.0);
        app.send(AppEvent::GestureBegin);
        for (step, value) in [(0, 3), (1, 5), (2, 7)] {
            app.s.transport.update(|t| t.playhead_ticks += 100.0);
            app.send(AppEvent::EditMacro { inst: app.inst(), which, step, value });
        }
        app.send(AppEvent::GestureEnd);
        assert_eq!(app.overridden(), [id]);
        assert_eq!(app.pts(id), was, "{id}: no point added or moved");
    }
}

/// Armed and playing, a dragged vibrato depth is recorded as a moved fader:
/// it replaces what was between its points, in one undo step with the knob.
#[test]
fn armed_a_dragged_vibrato_depth_is_recorded() {
    let mut app = App::new(VoiceKind::Pulse, MACROS);
    let key = app.key("macro.vibrato");
    app.s.arrangement.update(|a| {
        a.automation.edit(&key).add(1200, 90.0);
    });
    app.send(AppEvent::Commit);
    let was = (app.pts("macro.vibrato"), app.depth());
    app.record_at(960.0);
    app.send(AppEvent::GestureBegin);
    app.send(AppEvent::EditVibrato { inst: app.inst(), which: 0, value: 31 });
    app.s.transport.update(|t| t.playhead_ticks = 1440.0);
    app.send(AppEvent::EditVibrato { inst: app.inst(), which: 0, value: 47 });
    app.send(AppEvent::GestureEnd);
    assert_eq!(app.pts("macro.vibrato"), [(0, 1.0), (960, 31.0), (1440, 47.0), (3840, 2.0)]);
    assert_eq!(app.overridden(), Vec::<String>::new(), "recorded, not overridden");
    app.send(AppEvent::Undo);
    assert_eq!((app.pts("macro.vibrato"), app.depth()), was, "one undo step");
}

/// Armed and playing, recording the depth ends its override (as a fader).
#[test]
fn armed_the_vibrato_depth_is_recorded_over_an_override() {
    let mut app = App::new(VoiceKind::Pulse, MACROS);
    app.send(AppEvent::EditVibrato { inst: app.inst(), which: 0, value: 31 });
    assert_eq!(app.overridden(), ["macro.vibrato"]);
    app.record_at(960.0);
    app.send(AppEvent::EditVibrato { inst: app.inst(), which: 0, value: 47 });
    assert_eq!((app.overridden(), app.points("macro.vibrato")), (Vec::new(), 3));
}

/// A double-click resets the knob outside any gesture: a touch of its own.
/// The next drag erases nothing between the two.
#[test]
fn armed_a_reset_vibrato_depth_is_a_touch_of_its_own() {
    let mut app = App::new(VoiceKind::Pulse, MACROS);
    let (key, inst) = (app.key("macro.vibrato"), app.inst());
    app.s.arrangement.update(|a| {
        a.instruments.get_mut(inst).unwrap().inst.vibrato.depth = 20;
        a.automation.edit(&key).add(1200, 90.0);
    });
    app.send(AppEvent::Commit);
    app.record_at(960.0);
    app.send(AppEvent::EditVibrato { inst, which: 0, value: 0 });
    app.send(AppEvent::Commit);
    app.s.transport.update(|t| t.playhead_ticks = 1440.0);
    app.send(AppEvent::GestureBegin);
    app.send(AppEvent::EditVibrato { inst, which: 0, value: 47 });
    app.send(AppEvent::GestureEnd);
    assert_eq!(app.pts("macro.vibrato"), [(0, 1.0), (960, 0.0), (1200, 90.0), (1440, 47.0), (3840, 2.0)]);
}
