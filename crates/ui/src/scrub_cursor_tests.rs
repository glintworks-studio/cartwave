//! The scrub area's own cursor (CU1, d-2026-12-10-12): over the scrub band of
//! the arrangement's ruler and of the piano roll's ruler the pointer is a small
//! speaker, as Live's; above the band the ruler keeps its zoom cursor. The
//! speaker is our own pixel art, handed to the toolkit as a cursor image. The
//! headless part builds the whole app with no window and sends it the window
//! events a mouse sends (as `ruler_scrub_tests`).

use std::cell::RefCell;

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

use crate::scrub_cursor::{art_scale, is_speaker, speaker, speaker_rgba, SPEAKER, SPEAKER_HOTSPOT};
use crate::theme::tokens::{RULER_HEIGHT, RULER_SCRUB_H};
use crate::views::piano_roll::{KEYS_W, RULER_H};
use crate::views::ruler::Ruler;
use crate::{AppEvent, AppState};

#[test]
fn the_speaker_is_square_with_room_for_its_outline() {
    let n = SPEAKER.len();
    assert_eq!(n, 16);
    for (r, row) in SPEAKER.iter().enumerate() {
        assert_eq!(row.len(), n, "row {r}");
        if r == 0 || r == n - 1 {
            assert!(!row.contains('#'), "row {r}: ink on the edge leaves no room for the outline");
        }
        assert!(!row.starts_with('#') && !row.ends_with('#'), "row {r}: ink on the edge");
    }
    assert!(SPEAKER_HOTSPOT.0 < n as u16 && SPEAKER_HOTSPOT.1 < n as u16);
}

#[test]
fn the_speaker_is_black_ink_outlined_in_white_on_clear() {
    let (rgba, side) = speaker_rgba(1);
    assert_eq!(side, 16);
    let px = |x: usize, y: usize| <[u8; 4]>::try_from(&rgba[(y * 16 + x) * 4..][..4]).unwrap();
    assert_eq!(px(2, 7), [0, 0, 0, 255], "the box is ink");
    assert_eq!(px(0, 7), [255, 255, 255, 255], "the box's left outline");
    assert_eq!(px(13, 7), [0, 0, 0, 255], "the outer wave is ink");
    assert_eq!(px(0, 0), [0, 0, 0, 0], "a corner is clear");
    assert_eq!(px(15, 15), [0, 0, 0, 0], "a corner is clear");
    // Every ink pixel's neighbors are ink or outline: it shows on dark and light.
    for y in 0..16 {
        for x in 0..16 {
            if px(x, y) == [0, 0, 0, 255] {
                for (nx, ny) in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)] {
                    assert_eq!(px(nx, ny)[3], 255, "({x}, {y}) has a clear neighbor ({nx}, {ny})");
                }
            }
        }
    }
}

#[test]
fn the_speaker_grows_with_the_scale_in_whole_pixels() {
    let one = speaker(1.0);
    assert_eq!((one.width(), one.height(), one.hotspot()), (16, 16, SPEAKER_HOTSPOT));
    assert_eq!(art_scale(1.25), 1);
    if cfg!(target_os = "macos") {
        // macOS sizes a cursor image in points: the 100 % image at every scale.
        assert_eq!(art_scale(2.0), 1);
    } else {
        assert_eq!(art_scale(1.5), 2);
        let two = speaker(2.0);
        assert_eq!((two.width(), two.hotspot()), (32, (16, 16)));
        let (rgba, _) = speaker_rgba(2);
        // The 100 % box pixel (2, 7) covers (4..6, 14..16).
        assert_eq!(&rgba[(15 * 32 + 5) * 4..][..4], &[0, 0, 0, 255]);
    }
    assert!(is_speaker(&one) && is_speaker(&speaker(2.0)));
    let other = CursorImage::from_rgba(vec![0u8; 16 * 16 * 4], 16, 16, 8, 8).unwrap();
    assert!(!is_speaker(&other));
}

// --- headless: the app sets the speaker over both scrub bands ---

const CHILD: &str = "CARTWAVE_TEST_SCRUB_CURSOR_CHILD";

fn in_child(test: &str) {
    let dir = std::env::temp_dir().join(format!("cartwave-{}-{}", test.replace("::", "-"), std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env("CARTWAVE_DATA_DIR", &dir)
        .env("CARTWAVE_AUDIO", "0")
        .env_remove("CARTWAVE_NO_AUTO_KEYS")
        .env(CHILD, "1")
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && text.contains("1 passed"), "{text}");
    println!("{text}");
}

fn is_child() -> bool {
    std::env::var_os(CHILD).is_some()
}

#[test]
fn the_arrangements_scrub_area_shows_the_speaker() {
    in_child("scrub_cursor_tests::arrangement_in_its_own_process");
}

#[test]
fn the_piano_rolls_scrub_area_shows_the_speaker() {
    in_child("scrub_cursor_tests::piano_in_its_own_process");
}

/// The pointer as the window was last told to show it.
#[derive(Clone, Debug, PartialEq)]
enum Shown {
    Icon(CursorIcon),
    Image(CursorImage),
}

thread_local! {
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
}

fn shown() -> Option<Shown> {
    SHOWN.with(|s| s.borrow().clone())
}

struct App {
    cx: BackendContext,
    ev: EventManager,
    scale: f32,
}

impl App {
    fn open(scale: f32) -> App {
        let mut cx = crate::headless::app();
        cx.add_global_listener(|_, event| {
            event.map(|we: &WindowEvent, _| {
                let s = match we {
                    WindowEvent::SetCursor(c) => Shown::Icon(*c),
                    WindowEvent::SetCursorImage(img) => Shown::Image(img.clone()),
                    _ => return,
                };
                SHOWN.with(|v| *v.borrow_mut() = Some(s));
            })
        });
        let mut app = App { cx: BackendContext::new(cx), ev: EventManager::new(), scale };
        app.cx.set_scale_factor(scale as f64);
        app.cx.set_window_size(Entity::root(), 1440.0 * scale, 920.0 * scale);
        app.lay_out();
        app.send(AppEvent::Tick);
        app.lay_out();
        app
    }

    fn flush(&mut self) {
        self.ev.flush_events(self.cx.context(), |_| {});
    }

    fn lay_out(&mut self) {
        for _ in 0..2 {
            self.cx.process_style_updates();
            self.cx.process_visual_updates();
            self.flush();
        }
    }

    fn send(&mut self, e: AppEvent) {
        self.cx.with_current(Entity::root(), |cx| cx.emit(e));
        self.flush();
    }

    fn window(&mut self, we: WindowEvent) {
        self.cx.emit_window_event(Entity::root(), we);
        self.flush();
    }

    fn point(&mut self, x: f32, y: f32) {
        let s = self.scale;
        self.window(WindowEvent::MouseMove(x * s, y * s));
    }

    fn bounds_of(&mut self, e: Entity) -> BoundingBox {
        let s = self.scale;
        let b = self.cx.cache().get_bounds(e);
        BoundingBox { x: b.x / s, y: b.y / s, w: b.w / s, h: b.h / s }
    }

    fn ruler(&mut self) -> BoundingBox {
        let c = self.cx.context();
        let all: Vec<Entity> = (&c.tree).into_iter().collect();
        let ecx = EventContext::new(c);
        let e = all.into_iter().find(|e| ecx.get_view_with::<Ruler>(*e).is_some()).expect("the ruler is built");
        self.bounds_of(e)
    }

    fn piano(&mut self) -> BoundingBox {
        let id = self.state(|s| {
            s.s.arrangement.with_untracked(|a| a.clips.iter().filter(|c| c.lane == 0).min_by_key(|c| c.start_ticks).map(|c| c.id))
        });
        self.send(AppEvent::OpenPiano(id.expect("a clip on the first track")));
        self.lay_out();
        let e = EventContext::new(self.cx.context()).resolve_entity_identifier("piano-roll").expect("the piano roll is built");
        self.bounds_of(e)
    }

    fn state<R>(&mut self, f: impl FnOnce(&AppState) -> R) -> R {
        f(self.cx.context().data::<AppState>())
    }

    /// Over the band at x, then above it (the zoom part), then back, then a
    /// scrub drag along it: the speaker, the zoom cursor, the speaker held.
    fn check_band(&mut self, x: f32, band_y: f32, zoom_y: f32, what: &str) {
        let sp = Some(Shown::Image(speaker(self.scale)));
        self.point(x, band_y);
        assert_eq!(shown(), sp, "{what} at {}: over the scrub band", self.scale);
        self.point(x + 4.0, zoom_y);
        assert_eq!(shown(), Some(Shown::Icon(CursorIcon::ZoomIn)), "{what} at {}: above the band, the zoom cursor", self.scale);
        self.point(x, band_y);
        assert_eq!(shown(), sp, "{what} at {}: back over the band", self.scale);
        self.window(WindowEvent::MouseDown(MouseButton::Left));
        for dx in [-30.0, -60.0, -90.0] {
            self.point(x + dx, band_y);
            assert_eq!(shown(), sp, "{what} at {}: while scrubbing", self.scale);
        }
        self.window(WindowEvent::MouseUp(MouseButton::Left));
    }
}

#[test]
fn arrangement_in_its_own_process() {
    if !is_child() {
        return;
    }
    for scale in [1.0f32, 1.5, 2.0] {
        let mut app = App::open(scale);
        let r = app.ruler();
        // Above the band, below the loop brace's grab strip: the zoom part.
        let zoom_y = r.y + RULER_HEIGHT - RULER_SCRUB_H - 3.0;
        app.check_band(r.x + r.w * 0.5, r.y + RULER_HEIGHT - RULER_SCRUB_H * 0.5, zoom_y, "arrangement");
    }
}

#[test]
fn piano_in_its_own_process() {
    if !is_child() {
        return;
    }
    for scale in [1.0f32, 1.5, 2.0] {
        let mut app = App::open(scale);
        let roll = app.piano();
        let x = roll.x + KEYS_W + (roll.w - KEYS_W) * 0.6;
        app.check_band(x, roll.y + RULER_H - RULER_SCRUB_H * 0.5, roll.y + (RULER_H - RULER_SCRUB_H) * 0.5, "piano roll");
    }
}
