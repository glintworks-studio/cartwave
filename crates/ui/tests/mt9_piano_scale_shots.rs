//! MT9: stills of the piano roll with a scale, drawn by the app without a
//! window, at 100 % and 150 % (1440 × 920). Written only when `MT9_SHOTS`
//! names a folder; the file builds on main too, so the same code takes the
//! before and the after (`MT9_TAG`). Scenes: the demo song's first pulse
//! clip with no scale; the song in A Minor; that clip with its own E Minor;
//! a selected note next to one outside the scale; the clip set to Chromatic;
//! the drum part in an A Minor song; the SCALE chooser open (after only: on
//! main there is no field to click).

use ui::scales::{self, Key, ALL};
use ui::{AppEvent, AppState};
use vizia::backend::{BackendContext, WindowDescription};
use vizia::events::EventManager;
use vizia::prelude::*;
use vizia::vg;

const W: f32 = 1440.0;
const H: f32 = 920.0;

struct App {
    cx: BackendContext,
    ev: EventManager,
    scale: f32,
    w: f32,
}

impl App {
    fn new(scale: f32) -> App {
        App::sized(W, scale)
    }

    fn sized(w: f32, scale: f32) -> App {
        let cx = ui::headless::app();
        let mut cx = BackendContext::new(cx);
        cx.add_main_window(Entity::root(), &WindowDescription::new().with_inner_size(w as u32, H as u32), 1.0);
        cx.set_scale_factor(scale as f64);
        cx.set_window_size(Entity::root(), w * scale, H * scale);
        let mut app = App { cx, ev: EventManager::new(), scale, w };
        app.send(AppEvent::Tick);
        app.frame();
        app
    }

    fn frame(&mut self) {
        for _ in 0..3 {
            self.ev.flush_events(self.cx.context(), |_| {});
            self.cx.process_style_updates();
            self.cx.process_visual_updates();
        }
    }

    fn send(&mut self, e: AppEvent) {
        self.cx.context().with_current(Entity::root(), |c| c.emit(e));
        self.frame();
    }

    fn arrangement(&mut self, f: impl FnOnce(&mut ui::state::Arrangement)) {
        self.cx.context().data::<AppState>().s.arrangement.update(f);
        self.frame();
    }

    fn with_arrangement<R>(&mut self, f: impl FnOnce(&ui::state::Arrangement) -> R) -> R {
        self.cx.context().data::<AppState>().s.arrangement.with_untracked(f)
    }

    fn select(&mut self, sel: Vec<u32>) {
        self.cx.context().data::<AppState>().s.piano.update(|p| p.sel = sel);
        self.frame();
    }

    fn clip_on(&mut self, chan: usize) -> u32 {
        self.cx
            .context()
            .data::<AppState>()
            .s
            .arrangement
            .with_untracked(|a| a.clips.iter().filter(|c| !c.notes.is_empty() && a.lanes.get(c.lane).is_some_and(|l| l.layout_chan().0 == chan)).map(|c| c.id).min())
            .unwrap_or_else(|| panic!("a clip with notes on channel {chan}"))
    }

    /// A left click on the view with this id; false when there is none.
    fn click(&mut self, id: &str) -> bool {
        let b = {
            let cx = EventContext::new(self.cx.context());
            let Some(e) = cx.resolve_entity_identifier(id) else { return false };
            cx.cache.get_bounds(e)
        };
        let (x, y) = (b.x + b.w * 0.5, b.y + b.h * 0.5);
        // A frame after each event, as the app runs one between them.
        for we in [WindowEvent::MouseMove(x, y), WindowEvent::MouseDown(MouseButton::Left), WindowEvent::MouseUp(MouseButton::Left)] {
            self.cx.emit_window_event(Entity::root(), we);
            self.frame();
        }
        // The pointer away, so no hover shows in the still.
        self.cx.emit_window_event(Entity::root(), WindowEvent::MouseMove(2.0, 2.0));
        self.frame();
        true
    }

    fn shot(&mut self, out: &std::path::Path, name: &str) {
        self.cx.needs_refresh(Entity::root());
        self.frame();
        let (pw, ph) = ((self.w * self.scale) as i32, (H * self.scale) as i32);
        let mut a = vg::surfaces::raster_n32_premul((pw, ph)).unwrap();
        let mut b = vg::surfaces::raster_n32_premul((pw, ph)).unwrap();
        self.cx.draw(Entity::root(), &mut a, &mut b);
        let img = a.image_snapshot();
        let png = img.encode(None, vg::EncodedImageFormat::PNG, None).unwrap();
        std::fs::write(out.join(format!("{name}-{}.png", (self.scale * 100.0) as u32)), png.as_bytes()).unwrap();
    }
}

#[test]
fn piano_scale_stills() {
    let Some(out) = std::env::var_os("MT9_SHOTS") else { return };
    let out = std::path::PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    let dir = std::env::temp_dir().join(format!("cartwave-mt9-shots-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::env::set_var("CARTWAVE_DATA_DIR", &dir);
    let tag = std::env::var("MT9_TAG").unwrap_or_else(|_| "shot".into());
    let a_minor = Key::new(9, &ALL[scales::MINOR]);
    let e_minor = Key::new(4, &ALL[scales::MINOR]);
    for scale in [1.0f32, 1.5] {
        let mut app = App::new(scale);
        let lead = app.clip_on(0);
        app.send(AppEvent::OpenPiano(lead));
        app.shot(&out, &format!("{tag}-1-no-scale"));
        app.arrangement(|a| a.scale = Some(a_minor));
        app.shot(&out, &format!("{tag}-2-song-a-minor"));
        // A selected note next to one outside the scale (d-2026-12-10-58:
        // the dashed outline must not look like a selection).
        let pick = app.with_arrangement(|a| {
            let c = a.clip(lead).unwrap();
            let mut ns: Vec<_> = c.notes.iter().filter(|n| n.start < c.len_ticks).collect();
            ns.sort_by_key(|n| n.start);
            let i = ns.iter().position(|n| !scales::contains(a_minor, n.pitch))?;
            ns.get(i + 1).or(i.checked_sub(1).and_then(|j| ns.get(j))).map(|n| n.id)
        });
        if let Some(id) = pick {
            app.select(vec![id]);
            app.shot(&out, &format!("{tag}-2b-selected-next-to-outside"));
            app.select(Vec::new());
        }
        app.arrangement(|a| a.clip_mut(lead).unwrap().scale = Some(e_minor));
        app.shot(&out, &format!("{tag}-3-clip-e-minor"));
        // Chromatic for this clip only: "No scale (clip)", drawn as none.
        app.arrangement(|a| a.clip_mut(lead).unwrap().scale = Some(Key::new(0, &ALL[scales::CHROMATIC])));
        app.shot(&out, &format!("{tag}-3b-clip-chromatic"));
        app.arrangement(|a| a.clip_mut(lead).unwrap().scale = Some(e_minor));
        let drums = app.clip_on(3);
        app.send(AppEvent::OpenPiano(drums));
        app.shot(&out, &format!("{tag}-4-drums-in-a-minor"));
        app.send(AppEvent::OpenPiano(lead));
        if app.click("piano-scale") {
            app.shot(&out, &format!("{tag}-5-chooser-open"));
            // A second click on the field closes it.
            app.click("piano-scale");
        }
        // Back to no scale anywhere: as scene 1.
        app.arrangement(|a| {
            a.scale = None;
            a.clip_mut(lead).unwrap().scale = None;
        });
        app.shot(&out, &format!("{tag}-6-no-scale-again"));
        // The longest label (d-2026-12-10-59), whole, at 1440 px and at the
        // 1208 px minimum with the longest row read-out: the key hint gives
        // way, never the SCALE box.
        let longest = Key::new(10, &ALL[9]);
        app.arrangement(|a| a.clip_mut(lead).unwrap().scale = Some(longest));
        app.shot(&out, &format!("{tag}-7-longest-label"));
        let mut narrow = App::sized(1208.0, scale);
        let lead = narrow.clip_on(0);
        narrow.send(AppEvent::OpenPiano(lead));
        narrow.arrangement(|a| a.clip_mut(lead).unwrap().scale = Some(longest));
        narrow.cx.context().data::<AppState>().s.piano.update(|p| p.hover = "noise period index 15   (the Period control overrides the row)".into());
        narrow.frame();
        narrow.shot(&out, &format!("{tag}-8-longest-label-1208"));
    }
    let _ = std::fs::remove_dir_all(&dir);
}
