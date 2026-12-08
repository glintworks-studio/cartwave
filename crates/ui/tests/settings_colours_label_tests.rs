//! Settings ▸ Editing ▸ Track and Clip Colors (the owner, d-2026-12-08-17):
//! a role's colour always wins over the automatic colours, and the setting's
//! label says so, in exactly these words, wrapped over its lines rather than
//! shortened. The whole app runs without a window, as in
//! `new_project_colours.rs`.

use ui::views::modal::{Modal, SettingsTab, AUTO_COLOURS_LABEL};
use ui::AppEvent;
use vizia::backend::{BackendContext, WindowDescription};
use vizia::events::EventManager;
use vizia::prelude::*;

#[test]
fn the_automatic_colours_label_reads_exactly_the_owners_words() {
    assert_eq!(AUTO_COLOURS_LABEL, "Automatic colors for tracks without a role. Parts with a role always use their role's color.");
}

#[test]
fn the_label_is_in_the_editing_tab_and_wraps_over_its_lines() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("settings_colours_label");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("CARTWAVE_DATA_DIR", &dir);
    std::env::set_var("CARTWAVE_AUDIO", "0");
    let cx = ui::headless::app();
    let mut cx = BackendContext::new(cx);
    cx.add_main_window(Entity::root(), &WindowDescription::new().with_inner_size(1440, 900), 1.0);
    cx.set_window_size(Entity::root(), 1440.0, 900.0);
    let mut ev = EventManager::new();
    let mut send = |cx: &mut BackendContext, e: AppEvent| {
        cx.context().with_current(Entity::root(), |c| c.emit(e));
        for _ in 0..3 {
            ev.flush_events(cx.context(), |_| {});
            cx.process_style_updates();
            cx.process_visual_updates();
        }
    };
    send(&mut cx, AppEvent::Tick);
    send(&mut cx, AppEvent::OpenModal(Modal::Settings(SettingsTab::Editing)));
    let ids = EventContext::new(cx.context()).get_entities_by_class("modal-label-wrap");
    assert_eq!(ids.len(), 1, "one wrapped label: the automatic colours' row");
    let b = cx.cache().get_bounds(ids[0]);
    assert!(b.w <= 160.5, "the label keeps the labels' column ({} px wide)", b.w);
    assert!(b.h >= 2.0 * 13.0, "the words wrap over several lines, none cut ({} px tall)", b.h);
}
