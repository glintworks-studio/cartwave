//! MT5: stills of the top bar at 100 % and 150 % (1440 px wide), drawn by the
//! app without a window, in a new song (4/4) and with the widest allowed
//! meter, 99/16 (d-2026-12-10-53: the bar never shifts). Written only when
//! `MT5_SHOTS` names a folder; the file builds on main too, so the same code
//! takes the before and after.

use ui::{AppEvent, AppState};
use vizia::backend::{BackendContext, WindowDescription};
use vizia::events::EventManager;
use vizia::prelude::*;
use vizia::vg;

const W: f32 = 1440.0;
const H: f32 = 920.0;
/// The two rows of the top bar and a little of what is under them.
const CROP_H: f32 = 140.0;

#[test]
fn top_bar_stills() {
    let Some(out) = std::env::var_os("MT5_SHOTS") else { return };
    let out = std::path::PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    let tag = std::env::var("MT5_TAG").unwrap_or_else(|_| "shot".into());
    for (scene, scale) in [("", 1.0f32), ("", 1.5), ("-99-16", 1.0), ("-99-16", 1.5)] {
        // A fresh data folder per still: an earlier still's edited song
        // would leave a recovery offer for the next one.
        let dir = std::env::temp_dir().join(format!("cartwave-mt5-shots-{}-{}{scene}", std::process::id(), (scale * 100.0) as u32));
        let _ = std::fs::remove_dir_all(&dir);
        std::env::set_var("CARTWAVE_DATA_DIR", &dir);
        let cx = ui::headless::app();
        let s = cx.data::<AppState>().s;
        let mut cx = BackendContext::new(cx);
        cx.add_main_window(Entity::root(), &WindowDescription::new().with_inner_size(W as u32, H as u32), 1.0);
        cx.set_scale_factor(scale as f64);
        cx.set_window_size(Entity::root(), W * scale, H * scale);
        let mut ev = EventManager::new();
        let mut frame = |cx: &mut BackendContext| {
            for _ in 0..3 {
                ev.flush_events(cx.context(), |_| {});
                cx.process_style_updates();
                cx.process_visual_updates();
            }
        };
        cx.context().with_current(Entity::root(), |c| c.emit(AppEvent::Tick));
        frame(&mut cx);
        if !scene.is_empty() {
            s.arrangement.update(|a| a.meter.set_song(ui::state::Sig::new(99, 16).unwrap()));
            cx.context().with_current(Entity::root(), |c| c.emit(AppEvent::Commit));
            cx.context().with_current(Entity::root(), |c| c.emit(AppEvent::Tick));
            frame(&mut cx);
        }
        cx.needs_refresh(Entity::root());
        frame(&mut cx);
        let (pw, ph) = ((W * scale) as i32, (H * scale) as i32);
        let mut a = vg::surfaces::raster_n32_premul((pw, ph)).unwrap();
        let mut b = vg::surfaces::raster_n32_premul((pw, ph)).unwrap();
        cx.draw(Entity::root(), &mut a, &mut b);
        let img = a.image_snapshot_with_bounds(vg::IRect::from_wh(pw, (CROP_H * scale) as i32)).unwrap();
        let png = img.encode(None, vg::EncodedImageFormat::PNG, None).unwrap();
        let name = format!("top-bar-{tag}{scene}-{}.png", (scale * 100.0) as u32);
        std::fs::write(out.join(name), png.as_bytes()).unwrap();
    }
}
