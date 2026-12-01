//! Main's automation lane on screen (docs/tempo/SPEC.md "Interface";
//! VISUAL-SPEC.md §14; the reference manual 26.5.2 and 26.9.1): the whole app
//! laid out and drawn without a window, measured in pixels and driven with
//! the mouse. The pictures are left in the build folder's `tmp`.

use ui::automation::{AutoOwner, Envelope, Pt};
use ui::{tempo, AppEvent, AppState, Signals};
use vizia::backend::{BackendContext, WindowDescription};
use vizia::events::EventManager;
use vizia::prelude::*;
use vizia::vg;

const W: f32 = 1296.0;
const H: f32 = 800.0;
const MAIN: usize = usize::MAX;

struct App {
    cx: BackendContext,
    ev: EventManager,
    s: Signals,
    scale: f32,
    surfaces: [vg::Surface; 2],
}

impl App {
    fn new(scale: f32) -> App {
        let dir = std::env::temp_dir().join(format!("cartwave-main-lane-{}", std::process::id()));
        std::env::set_var("CARTWAVE_DATA_DIR", &dir);
        std::env::set_var("CARTWAVE_AUDIO", "0");
        let mut cx = Context::new();
        cx.windows.insert(Entity::root(), WindowState::default());
        ui::build_ui(&mut cx);
        let s = cx.data::<AppState>().s;
        let mut cx = BackendContext::new(cx);
        cx.add_main_window(Entity::root(), &WindowDescription::new().with_inner_size(W as u32, H as u32), scale);
        cx.set_window_size(Entity::root(), W * scale, H * scale);
        let surface = || vg::surfaces::raster_n32_premul(((W * scale) as i32, (H * scale) as i32)).unwrap();
        let mut app = App { cx, ev: EventManager::new(), s, scale, surfaces: [surface(), surface()] };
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

    fn mouse(&mut self, x: f32, y: f32, e: Option<WindowEvent>) {
        self.cx.emit_window_event(Entity::root(), WindowEvent::MouseMove(x * self.scale, y * self.scale));
        if let Some(e) = e {
            self.cx.emit_window_event(Entity::root(), e);
        }
        self.frame();
    }

    fn click(&mut self, x: f32, y: f32) {
        self.mouse(x, y, Some(WindowEvent::MouseDown(MouseButton::Left)));
        self.mouse(x, y, Some(WindowEvent::MouseUp(MouseButton::Left)));
    }

    /// The window as drawn: the pixel at (x, y) in logical px.
    fn draw(&mut self, name: &str) -> impl Fn(f32, f32) -> (u8, u8, u8) {
        self.cx.needs_refresh(Entity::root());
        self.frame();
        let [a, b] = &mut self.surfaces;
        self.cx.draw(Entity::root(), a, b);
        let img = a.image_snapshot();
        let png = img.encode(None, vg::EncodedImageFormat::PNG, None).unwrap();
        std::fs::write(std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("main_lane_{name}.png")), png.as_bytes()).unwrap();
        let (s, info) = (self.scale, img.image_info().with_color_type(vg::ColorType::RGBA8888));
        let (w, h) = (img.width() as usize, img.height() as usize);
        let mut px = vec![0u8; w * h * 4];
        assert!(img.read_pixels(&info, &mut px, w * 4, (0, 0), vg::image::CachingHint::Allow));
        move |x, y| {
            let i = ((y * s) as usize * w + (x * s) as usize) * 4;
            (px[i], px[i + 1], px[i + 2])
        }
    }
}

fn key() -> (AutoOwner, String) {
    (AutoOwner::Main, tempo::ID.to_string())
}

/// Relative luminance (WCAG).
fn lum((r, g, b): (u8, u8, u8)) -> f64 {
    let f = |v: u8| {
        let v = v as f64 / 255.0;
        if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b)
}

fn contrast(a: (u8, u8, u8), b: (u8, u8, u8)) -> f64 {
    let (a, b) = (lum(a), lum(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

const DIVIDER: (u8, u8, u8) = (0x2E, 0x2E, 0x2E);
const BAND: (u8, u8, u8) = (0x11, 0x11, 0x11);
const HAIRLINE: (u8, u8, u8) = (0x1A, 0x1A, 0x1A);
const LINE: (u8, u8, u8) = (0xD6, 0xD0, 0xC4);
const LABEL: (u8, u8, u8) = (0xA8, 0xA8, 0xA8);

/// One test: the app model reads its environment once, and draws are slow.
#[test]
fn mains_lane_on_screen() {
    for scale in [1.0, 2.0] {
        let mut app = App::new(scale);
        // A column of the lanes' area, and one of the header column, that
        // nothing else crosses; found on screen, not from the layout code.
        let (lane_x, label_x) = (1250.0, 520.0);
        let px = app.draw(&format!("mode_off_{scale}x"));
        // The Main row's divider, from the bottom up.
        let row = |px: &dyn Fn(f32, f32) -> (u8, u8, u8)| (400..H as i32).rev().map(|y| y as f32).find(|y| px(lane_x, *y) == DIVIDER).expect("the Main row");
        let off = row(&px);

        app.s.arrangement.update(|a| {
            *a.automation.edit(&key()) = Envelope::new(vec![Pt::new(0, 170.0)]);
            a.set_auto_mode(true);
            a.auto_lane_choose(MAIN, 0, 1);
        });
        app.s.lane_scroll.set(0.0);
        let px = app.draw(&format!("song_tempo_{scale}x"));
        let on = row(&px);
        assert_eq!(off - on, 73.0, "{scale}x: the row gives a lane's height, a row and a hairline");
        // The lane: 72 px of #111111 (Bar and beat lines aside) and the
        // row hairline, from 73 px under the row's top.
        let top = on + 73.0;
        let band: Vec<_> = (0..72).map(|k| px(lane_x, top + k as f32)).collect();
        let foreign = band.iter().filter(|p| **p != BAND && **p != LINE).count();
        assert!(foreign <= 4, "{scale}x: {foreign} rows of the band are neither its ground nor the line: {band:?}");
        assert_eq!(px(lane_x, top + 72.0), HAIRLINE, "{scale}x: the hairline");
        // The line: 170 BPM is the middle of 40 ... 300.
        let y: Vec<f32> = (0..72).map(|k| k as f32).filter(|k| px(lane_x, top + k) == LINE).collect();
        assert!(!y.is_empty() && (y.iter().sum::<f32>() / y.len() as f32 - 35.5).abs() <= 1.5, "{scale}x: the line is at {y:?}");
        // The header: the label at 16 px, contrast of its ink on its ground.
        let left = (300..700).map(|x| x as f32).find(|x| (0..20).any(|k| px(*x, top + k as f32) == LABEL)).expect("the label");
        let ground = px(label_x, top + 60.0);
        assert!(contrast(LABEL, ground) >= 4.5, "{scale}x: {:.1} : 1", contrast(LABEL, ground));
        let first = (300..700).map(|x| x as f32).find(|x| px(*x, top + 60.0) == BAND).expect("the header's left");
        // (The ink: an M's side bearing is about a pixel.)
        assert!((0.0..=2.0).contains(&(left - first - 16.0)), "{scale}x: the label's left is {left}, the header's {first}");
        // The range boxes: 16 and 88 px from the left, 64 x 16, on 5 % white.
        for x in [16.0, 88.0] {
            let inside = px(first + x + 4.0, top + 44.0 + 8.0);
            assert_ne!(inside, BAND, "{scale}x: a box at {x}");
            let outside = px(first + x + 66.0, top + 44.0 + 8.0);
            assert_eq!(outside, BAND, "{scale}x: nothing right of the box at {x}");
            assert!(contrast(LABEL, inside) >= 4.5, "{scale}x: the box's text");
        }
        // Never lime (VISUAL-SPEC.md §14): no green-dominant pixel in the
        // header or the band.
        for k in 0..72 {
            for x in (0..W as i32).map(|x| x as f32) {
                let (r, g, b) = px(x, top + k as f32);
                assert!((g as i32) <= r as i32 + 4 || (g as i32) <= b as i32 + 4, "{scale}x: a green pixel ({r}, {g}, {b}) at {x}, {k}");
            }
        }

        // The mouse. The chooser is the label: it opens Main's menu.
        app.click(left + 4.0, top + 12.0);
        let labels: Vec<String> = app.s.menu.with_untracked(|m| m.as_ref().map(|m| m.items.iter().map(|i| i.label.to_string()).collect()).unwrap_or_default());
        assert_eq!(labels.iter().filter(|l| !l.is_empty()).collect::<Vec<_>>(), ["Mixer \u{203A} Main gain", "Mixer \u{203A} Song Tempo (automated)", "Show Automated Parameters Only"], "{scale}x: the chooser is open");
        let _ = app.draw(&format!("chooser_{scale}x"));
        app.cx.with_current(Entity::root(), |cx| cx.emit(AppEvent::CloseMenu));
        app.frame();
        // The range box drags like the tempo field: 4 px a BPM. The envelope
        // keeps its points.
        app.mouse(first + 20.0, top + 52.0, Some(WindowEvent::MouseDown(MouseButton::Left)));
        app.mouse(first + 20.0, top + 52.0 - 80.0, None);
        app.mouse(first + 20.0, top + 52.0 - 80.0, Some(WindowEvent::MouseUp(MouseButton::Left)));
        assert_eq!(app.s.arrangement.with_untracked(tempo::range), (60.0, 300.0), "{scale}x");
        assert_eq!(app.s.arrangement.with_untracked(|a| a.automation.get(&key()).unwrap().points.clone()), [Pt::new(0, 170.0)], "{scale}x");
        app.s.arrangement.update(|a| a.automation.tempo_range = None);
        // A double-click in the lane adds a breakpoint at the mouse's value:
        // 60 px down the 72 px lane (6 px insets) is 40 + 260 * 6 / 59.
        app.frame();
        app.click(lane_x, top + 60.0);
        app.click(lane_x, top + 60.0);
        let pts = app.s.arrangement.with_untracked(|a| a.automation.get(&key()).unwrap().points.clone());
        assert_eq!(pts.len(), 2, "{scale}x: {pts:?}");
        assert!((pts[1].v - 66.4).abs() < 5.0, "{scale}x: {pts:?}");
        // Automation Mode off: the row is where it was.
        app.s.arrangement.update(|a| a.set_auto_mode(false));
        let px = app.draw(&format!("mode_off_again_{scale}x"));
        assert_eq!(row(&px), off, "{scale}x");
    }
}
