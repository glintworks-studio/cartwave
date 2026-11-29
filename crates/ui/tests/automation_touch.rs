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
        self.s.arrangement.with_untracked(|a| a.automation.engine_track(&a.lanes[self.lane]).0.len())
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
