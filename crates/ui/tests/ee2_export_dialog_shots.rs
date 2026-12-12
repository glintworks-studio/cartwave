//! EE2: stills of the export dialog with its fifth card, For a game, drawn by
//! the app without a window (the same way as MT5's top-bar stills): an NES
//! project with every card showing, at 100 % and 150 %; For a game chosen
//! with More options open, at 100 % and 150 %; and both in a window 720 px
//! tall at 150 % (XP2's d-46: the dialog scrolls there), and there with a
//! song added (d-2026-12-10-57). Written only when
//! `EE2_SHOTS` names a folder (`EE2_TAG`: a word in the file names, as
//! "before" or "after").

use ui::views::export_dialog::{Choice, Pick};
use ui::{AppEvent, AppState};
use vizia::backend::{BackendContext, WindowDescription};
use vizia::events::EventManager;
use vizia::prelude::*;
use vizia::vg;

const W: f32 = 1440.0;

#[test]
fn export_dialog_stills() {
    let Some(out) = std::env::var_os("EE2_SHOTS") else { return };
    let out = std::path::PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    let tag = std::env::var("EE2_TAG").unwrap_or_else(|_| "shot".into());
    for (scene, h, scale) in [("nes-cards", 920.0f32, 1.0f32), ("nes-cards", 920.0, 1.5), ("nes-cards-720", 720.0, 1.5), ("game-more", 920.0, 1.0), ("game-more", 920.0, 1.5), ("game-more-720", 720.0, 1.5), ("game-song-added-720", 720.0, 1.5)] {
        let dir = std::env::temp_dir().join(format!("cartwave-ee2-shots-{}-{scene}-{}", std::process::id(), (scale * 100.0) as u32));
        let _ = std::fs::remove_dir_all(&dir);
        std::env::set_var("CARTWAVE_DATA_DIR", &dir);
        let cx = ui::headless::app();
        let sig = cx.data::<AppState>().s;
        let mut cx = BackendContext::new(cx);
        cx.add_main_window(Entity::root(), &WindowDescription::new().with_inner_size(W as u32, h as u32), 1.0);
        cx.set_scale_factor(scale as f64);
        cx.set_window_size(Entity::root(), W * scale, h * scale);
        let mut ev = EventManager::new();
        let mut frame = |cx: &mut BackendContext| {
            for _ in 0..3 {
                ev.flush_events(cx.context(), |_| {});
                cx.process_style_updates();
                cx.process_visual_updates();
            }
        };
        let emit = |cx: &mut BackendContext, e: AppEvent| cx.context().with_current(Entity::root(), |c| c.emit(e));
        emit(&mut cx, AppEvent::Tick);
        frame(&mut cx);
        emit(&mut cx, AppEvent::ExportWav);
        frame(&mut cx);
        if scene.starts_with("game-") {
            emit(&mut cx, AppEvent::ExportPick(Pick::Choice(Choice::Game)));
            frame(&mut cx);
            emit(&mut cx, AppEvent::ExportPick(Pick::More));
            frame(&mut cx);
        }
        if scene == "game-song-added-720" {
            // A song added (as Add a song… does, without its chooser).
            sig.export_dlg.update(|d| {
                if let Some(d) = d {
                    d.game_songs.push(std::path::PathBuf::from("Boss theme.cartwave"));
                }
            });
            frame(&mut cx);
        }
        let open = sig.export_dlg.get_untracked().map(|d| (d.chosen(), d.more, d.shown().len()));
        assert!(open.is_some(), "{scene}: the dialog is open");
        cx.needs_refresh(Entity::root());
        frame(&mut cx);
        frame(&mut cx);
        let (pw, ph) = ((W * scale) as i32, (h * scale) as i32);
        let mut a = vg::surfaces::raster_n32_premul((pw, ph)).unwrap();
        let mut b = vg::surfaces::raster_n32_premul((pw, ph)).unwrap();
        cx.draw(Entity::root(), &mut a, &mut b);
        let img = a.image_snapshot();
        let png = img.encode(None, vg::EncodedImageFormat::PNG, None).unwrap();
        let name = format!("export-{scene}-{tag}-{}.png", (scale * 100.0) as u32);
        std::fs::write(out.join(&name), png.as_bytes()).unwrap();
        println!("{name}: {open:?}");
    }
}
