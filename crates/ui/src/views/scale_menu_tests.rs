//! MT9 (batch 5 spec §3.1, §3.6; mockup 5): the SCALE chooser. The model
//! (what the field reads, what a pick does, the off row of review M4, drum
//! parts), the chooser's layout, and the app: a real pointer opens the
//! field, picks a root and a scale for the song and for one clip, each pick
//! one undo step; a drum part's field doesn't open.

use super::*;
use crate::state::{Arrangement, TICKS_PER_BAR};

fn song() -> (Arrangement, u32, u32, u32) {
    let mut a = Arrangement::empty();
    let lead = a.add_clip(0, 0, TICKS_PER_BAR);
    let bass = a.add_clip(1, 0, TICKS_PER_BAR);
    let drums = a.add_clip(3, 0, TICKS_PER_BAR);
    (a, lead, bass, drums)
}

fn key(root: u8, scale: usize) -> Key {
    Key::new(root, &ALL[scale])
}

const A: u8 = 9;
const E: u8 = 4;
/// Dorian, third in the list.
const DORIAN: usize = 2;

#[test]
fn the_field_reads_no_scale_the_songs_or_the_clips_own() {
    let (mut a, lead, bass, _) = song();
    assert_eq!(label(&a, lead), "No scale");
    a.scale = Some(key(A, scales::MINOR));
    assert_eq!(label(&a, lead), "A Minor (song)");
    a.clip_mut(bass).unwrap().scale = Some(key(E, scales::MINOR));
    assert_eq!(label(&a, bass), "E Minor (clip)");
    assert_eq!(label(&a, lead), "A Minor (song)", "the other clip still follows the song");
    assert_eq!(shown_key(&a, bass), Some(key(E, scales::MINOR)));
    assert_eq!(shown_key(&a, lead), Some(key(A, scales::MINOR)));
}

#[test]
fn several_selected_clips_that_differ_read_mixed() {
    let (mut a, lead, bass, drums) = song();
    a.scale = Some(key(A, scales::MINOR));
    a.selection = vec![lead, bass, drums];
    assert_eq!(clip_targets(&a, lead), vec![lead, bass], "drum parts are left out");
    assert_eq!(label(&a, lead), "A Minor (song)", "both follow the song");
    a.clip_mut(bass).unwrap().scale = Some(key(E, scales::MINOR));
    assert_eq!(label(&a, lead), "Mixed");
    // A pick for "This clip only" sets all of them (Live 10.8).
    assert!(apply(&mut a, lead, Target::Clip, Item::Root(E)));
    assert_eq!(a.clip(lead).unwrap().scale, Some(key(E, scales::MINOR)));
    assert_eq!(a.clip(bass).unwrap().scale, Some(key(E, scales::MINOR)));
    assert_eq!(a.clip(drums).unwrap().scale, None);
    assert_eq!(label(&a, lead), "E Minor (clip)");
    // The open clip outside the selection: only it.
    a.selection = vec![bass, drums];
    assert_eq!(clip_targets(&a, lead), vec![lead]);
}

#[test]
fn a_root_or_scale_pick_sets_whom_for_says_and_keeps_the_other_half() {
    let (mut a, lead, bass, _) = song();
    // No scale yet: a root starts at Major, a scale at C.
    assert!(apply(&mut a, lead, Target::Song, Item::Root(A)));
    assert_eq!(a.scale, Some(key(A, scales::MAJOR)));
    assert!(apply(&mut a, lead, Target::Song, Item::Scale(scales::MINOR)));
    assert_eq!(a.scale, Some(key(A, scales::MINOR)));
    assert!(!apply(&mut a, lead, Target::Song, Item::Scale(scales::MINOR)), "the same pick changes nothing (no undo step)");
    // This clip only, from the song's: the root changes, the scale stays.
    assert!(apply(&mut a, bass, Target::Clip, Item::Root(E)));
    assert_eq!(a.clip(bass).unwrap().scale, Some(key(E, scales::MINOR)));
    assert_eq!(a.scale, Some(key(A, scales::MINOR)), "the song's stays");
    // The whole song again: the song changes, the clip keeps its own.
    assert!(apply(&mut a, lead, Target::Song, Item::Scale(DORIAN)));
    assert_eq!(a.scale, Some(key(A, DORIAN)));
    assert_eq!(a.clip(bass).unwrap().scale, Some(key(E, scales::MINOR)));
    // FOR alone changes nothing.
    let before = a.clone();
    assert!(!apply(&mut a, lead, Target::Clip, Item::For(Target::Song)));
    assert_eq!(a, before);
}

#[test]
fn the_off_row_says_what_the_model_does_review_m4() {
    let (mut a, lead, bass, _) = song();
    assert_eq!(off_row(&a, lead, Target::Song), ("No scale".into(), false), "nothing to turn off");
    a.scale = Some(key(A, scales::MINOR));
    assert_eq!(off_row(&a, lead, Target::Song), ("No scale".into(), true));
    // A clip that follows the song has nothing of its own to turn off.
    assert_eq!(off_row(&a, lead, Target::Clip), ("Follow the song's scale (A Minor)".into(), false));
    assert!(item_help(&a, lead, Target::Clip, Item::Off).contains("pick The whole song, then No scale"));
    a.clip_mut(bass).unwrap().scale = Some(key(E, scales::MINOR));
    assert_eq!(off_row(&a, bass, Target::Clip), ("Follow the song's scale (A Minor)".into(), true));
    assert!(apply(&mut a, bass, Target::Clip, Item::Off));
    assert_eq!(a.clip(bass).unwrap().scale, None);
    assert_eq!(label(&a, bass), "A Minor (song)", "it follows the song again");
    // No song scale: a clip's own turns off to no scale.
    a.scale = None;
    a.clip_mut(bass).unwrap().scale = Some(key(E, scales::MINOR));
    assert_eq!(off_row(&a, bass, Target::Clip), ("No scale".into(), true));
    assert!(apply(&mut a, bass, Target::Clip, Item::Off));
    assert_eq!(label(&a, bass), "No scale");
    // The song's No scale leaves clips with their own as they are.
    a.scale = Some(key(A, scales::MINOR));
    a.clip_mut(bass).unwrap().scale = Some(key(E, scales::MINOR));
    assert!(apply(&mut a, lead, Target::Song, Item::Off));
    assert_eq!((a.scale, a.clip(bass).unwrap().scale), (None, Some(key(E, scales::MINOR))));
}

#[test]
fn a_drum_part_has_no_scale_and_a_pick_never_reaches_it() {
    let (mut a, _, _, drums) = song();
    a.scale = Some(key(A, scales::MINOR));
    assert!(is_drum(&a, drums));
    assert_eq!(label(&a, drums), "No scale", "the song's scale isn't shown on drums");
    assert_eq!(shown_key(&a, drums), None);
    assert!(clip_targets(&a, drums).is_empty());
    assert!(!apply(&mut a, drums, Target::Clip, Item::Root(E)));
    assert_eq!(a.clip(drums).unwrap().scale, None);
    let dpcm = a.add_clip(4, 0, TICKS_PER_BAR);
    assert!(is_drum(&a, dpcm), "sample rows too");
}

#[test]
fn picks_never_move_or_delete_a_note() {
    let (mut a, lead, _, _) = song();
    let c = a.clip_mut(lead).unwrap();
    c.notes = (0..12u8).map(|i| crate::notes::Note { id: i as u32 + 1, start: i as u32 * 240, len: 240, pitch: 60 + i, volume: None, fx: Default::default() }).collect();
    let notes = a.clip(lead).unwrap().notes.clone();
    for item in [Item::Root(A), Item::Scale(scales::MINOR), Item::Scale(scales::COUNT - 3), Item::Off] {
        for t in [Target::Song, Target::Clip] {
            apply(&mut a, lead, t, item);
            assert_eq!(a.clip(lead).unwrap().notes, notes, "{item:?} for {t:?}");
        }
    }
}

#[test]
fn the_chooser_is_on_the_4_px_grid_inside_its_box_and_nothing_overlaps() {
    let items = layout();
    assert_eq!(items.len(), 12 + scales::COUNT + 3);
    for (i, (it, (x, y, w, h))) in items.iter().enumerate() {
        for v in [x, y, w, h] {
            assert_eq!(v % 4.0, 0.0, "{it:?}: {v} on the 4 px grid");
        }
        assert!(*x >= PAD && x + w <= W - PAD && *y >= PAD && y + h <= H - PAD, "{it:?} inside");
        for (jt, (x2, y2, w2, h2)) in &items[i + 1..] {
            let apart = x + w <= *x2 || x2 + w2 <= *x || y + h <= *y2 || y2 + h2 <= *y;
            assert!(apart, "{it:?} and {jt:?} overlap");
        }
        // Each box answers its own item.
        assert_eq!(hit(x + w * 0.5, y + h * 0.5), Some(*it));
    }
    assert_eq!(W % 4.0, 0.0);
    assert_eq!(H % 4.0, 0.0);
    assert_eq!(hit(1.0, 1.0), None, "the padding is no item");
}

#[test]
fn the_chooser_opens_below_the_field_or_above_it_inside_the_window() {
    // Room below: under the field, 4 px down.
    assert_eq!(place((100.0, 100.0, 180.0, 24.0), (1440.0, 920.0)), (0.0, 28.0));
    // The piano roll at the bottom of the window: above the field.
    assert_eq!(place((100.0, 600.0, 180.0, 24.0), (1440.0, 920.0)), (0.0, -(H + 4.0)));
    // Too near the right edge: moved left to stay 8 px inside.
    let (dx, _) = place((1300.0, 100.0, 180.0, 24.0), (1440.0, 920.0));
    assert_eq!(1300.0 + dx + W, 1440.0 - 8.0);
    // A window too short either way: never above its top.
    let (_, dy) = place((100.0, 200.0, 180.0, 24.0), (1440.0, 400.0));
    assert_eq!(200.0 + dy, 8.0);
}

/// d-2026-12-10-58 (4): the greyed drum field's hover, word for word.
#[test]
fn the_drum_fields_hover_says_drums_dont_use_a_scale() {
    assert_eq!(DRUM_HELP, "Drums don't use a scale.");
}

/// d-2026-12-10-58 (review M4): MT1's model stays; a clip set to Chromatic
/// for this clip only is how it turns the song's scale off, and it reads
/// "No scale (clip)". It draws as no scale.
#[test]
fn a_chromatic_clip_reads_no_scale_this_clip() {
    let (mut a, lead, _, _) = song();
    a.scale = Some(key(A, scales::MINOR));
    assert!(apply(&mut a, lead, Target::Clip, Item::Scale(scales::CHROMATIC)));
    assert_eq!(label(&a, lead), "No scale (clip)");
    assert_eq!(shown_key(&a, lead), None, "drawn as no scale");
    assert_eq!(a.scale, Some(key(A, scales::MINOR)), "the song keeps its scale");
}

// ───────────────────────────── The app ─────────────────────────────

mod app {
    use vizia::backend::BackendContext;
    use vizia::events::EventManager;
    use vizia::prelude::*;

    use crate::scales::{self, Key, ALL};
    use crate::shortcuts::Action;
    use crate::{AppEvent, AppState};

    const CHILD: &str = "CARTWAVE_TEST_SCALE_MENU_CHILD";

    fn in_child(test: &str) {
        let dir = std::env::temp_dir().join(format!("cartwave-{}-{}", test.replace("::", "-"), std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", test, "--nocapture"])
            .env("CARTWAVE_DATA_DIR", &dir)
            .env(CHILD, "1")
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success() && text.contains("1 passed"), "{text}");
    }

    struct App {
        cx: BackendContext,
        ev: EventManager,
        scale: f32,
    }

    impl App {
        fn new(w: f32, h: f32, scale: f32) -> App {
            let mut app = App { cx: BackendContext::new(crate::headless::app()), ev: EventManager::new(), scale };
            app.cx.set_scale_factor(scale as f64);
            app.cx.set_window_size(Entity::root(), w * scale, h * scale);
            app.lay_out();
            app.send(AppEvent::Tick);
            app.lay_out();
            app
        }

        fn lay_out(&mut self) {
            for _ in 0..3 {
                self.cx.process_style_updates();
                self.cx.process_visual_updates();
                self.ev.flush_events(self.cx.context(), |_| {});
            }
        }

        fn send(&mut self, e: AppEvent) {
            self.cx.with_current(Entity::root(), |cx| cx.emit(e));
            self.ev.flush_events(self.cx.context(), |_| {});
        }

        fn window(&mut self, we: WindowEvent) {
            self.cx.emit_window_event(Entity::root(), we);
            self.ev.flush_events(self.cx.context(), |_| {});
        }

        /// A left click at (x, y), logical px: move, press, release.
        fn click(&mut self, (x, y): (f32, f32)) {
            let s = self.scale;
            self.window(WindowEvent::MouseMove(x * s, y * s));
            self.window(WindowEvent::MouseDown(MouseButton::Left));
            self.window(WindowEvent::MouseUp(MouseButton::Left));
            self.lay_out();
        }

        fn bounds(&mut self, id: &str) -> Option<(f32, f32, f32, f32)> {
            let s = self.scale;
            let cx = EventContext::new(self.cx.context());
            let e = cx.resolve_entity_identifier(id)?;
            let b = cx.cache.get_bounds(e);
            Some((b.x / s, b.y / s, b.w / s, b.h / s))
        }

        fn centre(&mut self, id: &str) -> (f32, f32) {
            let (x, y, w, h) = self.bounds(id).unwrap_or_else(|| panic!("{id} is shown"));
            (x + w * 0.5, y + h * 0.5)
        }

        /// The centre of a chooser item, from the open chooser's place.
        fn item(&mut self, it: super::Item) -> (f32, f32) {
            let (mx, my, _, _) = self.bounds("piano-scale-menu").expect("the chooser is open");
            let (_, (x, y, w, h)) = super::layout().into_iter().find(|(i, _)| *i == it).unwrap();
            (mx + x + w * 0.5, my + y + h * 0.5)
        }

        fn menu_open(&mut self) -> bool {
            self.bounds("piano-scale-menu").is_some_and(|b| b.2 > 0.0)
        }

        fn arr<R>(&mut self, f: impl FnOnce(&crate::state::Arrangement) -> R) -> R {
            self.cx.context().data::<AppState>().s.arrangement.with_untracked(f)
        }

        fn undo(&mut self) {
            self.send(AppEvent::Run(Action::Undo));
            self.lay_out();
        }

        fn clip_on(&mut self, chan: usize) -> u32 {
            self.arr(|a| a.clips.iter().filter(|c| a.lanes.get(c.lane).is_some_and(|l| l.layout_chan().0 == chan)).map(|c| c.id).min())
                .unwrap_or_else(|| panic!("a clip on channel {chan}"))
        }
    }

    #[test]
    fn no_scale_label_is_ever_cut_and_the_hint_gives_way() {
        in_child("views::scale_menu::tests::app::labels_in_its_own_process");
    }

    /// d-2026-12-10-59: every label the field can show fits the box whole,
    /// the box keeps its width (`FIELD_W`) for all of them, and at the
    /// narrowest windows (1208 px, and the app's own minimum) with the
    /// longest row read-out, the key hint gives way: the box and Close stay
    /// whole.
    #[test]
    fn labels_in_its_own_process() {
        if std::env::var_os(CHILD).is_none() {
            return;
        }
        let long_readout = "noise period index 15   (the Period control overrides the row)".to_string();
        for scale in [1.0f32, 1.5] {
            for w in [1208.0f32, crate::MIN_WINDOW_SIZE.0 as f32, 1440.0] {
                let mut app = App::new(w, 920.0, scale);
                let lead = app.clip_on(0);
                app.send(AppEvent::OpenPiano(lead));
                app.cx.context().data::<AppState>().s.piano.update(|p| p.hover = long_readout.clone());
                app.lay_out();
                let mut keys: Vec<Option<Key>> = vec![None];
                for r in 0..12u8 {
                    for sc in &ALL {
                        keys.push(Some(Key::new(r, sc)));
                    }
                }
                let mut widest = (0.0f32, String::new());
                for k in keys {
                    app.cx.context().data::<AppState>().s.arrangement.update(|a| a.clip_mut(lead).unwrap().scale = k);
                    app.lay_out();
                    let words = app.arr(|a| super::label(a, lead));
                    let field = app.bounds("piano-scale").unwrap();
                    let content = app.bounds("piano-scale-content").unwrap();
                    let value = app.bounds("piano-scale-value").unwrap();
                    let at = format!("{w} px at {scale}, {words:?}");
                    assert!((field.2 - super::FIELD_W).abs() < 0.01, "{at}: the box keeps its width: {field:?}");
                    assert!(content.0 >= field.0 && content.0 + content.2 <= field.0 + field.2 + 0.01, "{at}: the label is inside the box: {content:?} in {field:?}");
                    assert!(value.0 + value.2 <= field.0 + field.2 - 8.0 + 0.01, "{at}: room to spare at the right: {value:?} in {field:?}");
                    if content.2 > widest.0 {
                        widest = (content.2, words.clone());
                    }
                    let close = app.bounds("piano-close").unwrap();
                    let hint = app.bounds("piano-hint").unwrap();
                    let roll = app.bounds("piano-roll").unwrap();
                    assert!(field.0 + field.2 <= hint.0 + 0.01 + 1.0 / scale, "{at}: the hint gives way, never the box: {hint:?}");
                    assert!(close.2 >= 40.0 && close.0 + close.2 <= roll.0 + roll.2 + 1.0 / scale + 0.01, "{at}: Close is whole: {close:?}");
                }
                println!("{w} px at {scale}: widest label {:?} {:.1} px of content in a {} px box", widest.1, widest.0, super::FIELD_W);
                // A normal window: a piano row's read-out is whole (the slot
                // follows its text; the gate's piano_roll scene shows one).
                if w >= 1440.0 {
                    for text in ["A2   period 1016   -0.1 cents", "C#3   period 1234   +12.3 cents"] {
                        app.cx.context().data::<AppState>().s.piano.update(|p| p.hover = text.into());
                        app.lay_out();
                        let r = app.bounds("piano-readout").unwrap();
                        assert!(r.2 + 0.01 >= super::readout_w(text), "{w} px at {scale}: the read-out {text:?} is whole: {r:?}");
                    }
                }
                assert!(widest.1.ends_with("(clip)"), "the widest is a clip label: {widest:?}");
            }
        }
    }

    #[test]
    fn a_pointer_sets_the_song_and_a_clip_scale_one_undo_step_each() {
        in_child("views::scale_menu::tests::app::pointer_in_its_own_process");
    }

    #[test]
    fn pointer_in_its_own_process() {
        if std::env::var_os(CHILD).is_none() {
            return;
        }
        use super::{Item, Target};
        for scale in [1.0f32, 1.5] {
            let mut app = App::new(1440.0, 920.0, scale);
            let lead = app.clip_on(0);
            app.send(AppEvent::OpenPiano(lead));
            app.lay_out();
            assert!(app.bounds("piano-scale").is_some(), "the SCALE field is in the piano roll's header");
            assert_eq!(app.arr(|a| (a.scale, a.clip(lead).unwrap().scale)), (None, None));

            // Open, pick A, then Minor: two picks, two undo steps.
            let field = app.centre("piano-scale");
            app.click(field);
            assert!(app.menu_open(), "a click opens the chooser at {scale}");
            let a = app.item(Item::Root(9));
            app.click(a);
            let minor = app.item(Item::Scale(scales::MINOR));
            app.click(minor);
            assert!(app.menu_open(), "it stays open for the next pick");
            assert_eq!(app.arr(|a| a.scale), Some(Key::new(9, &ALL[scales::MINOR])));
            assert_eq!(app.arr(|a| super::label(a, lead)), "A Minor (song)");

            // This clip only, then E: the clip has its own, the song keeps A Minor.
            let for_clip = app.item(Item::For(Target::Clip));
            app.click(for_clip);
            let e = app.item(Item::Root(4));
            app.click(e);
            assert_eq!(app.arr(|a| (a.scale, a.clip(lead).unwrap().scale)), (Some(Key::new(9, &ALL[scales::MINOR])), Some(Key::new(4, &ALL[scales::MINOR]))));
            assert_eq!(app.arr(|a| super::label(a, lead)), "E Minor (clip)");

            // A click on the field again closes it, and one outside does too;
            // neither changes anything.
            app.click(field);
            assert!(!app.menu_open(), "a second click on the field closes the chooser");
            app.click(field);
            assert!(app.menu_open(), "and a third opens it again");
            app.window(WindowEvent::KeyDown(Code::Escape, None));
            app.lay_out();
            assert!(!app.menu_open(), "Esc closes it");
            app.click(field);
            assert!(app.menu_open());
            app.click((8.0, 8.0));
            assert!(!app.menu_open(), "a click outside closes the chooser");

            // Undo walks back one pick at a time.
            app.undo();
            assert_eq!(app.arr(|a| (a.scale, a.clip(lead).unwrap().scale)), (Some(Key::new(9, &ALL[scales::MINOR])), None));
            app.undo();
            assert_eq!(app.arr(|a| a.scale), Some(Key::new(9, &ALL[scales::MAJOR])));
            app.undo();
            assert_eq!(app.arr(|a| a.scale), None);

            // A drum part: the field doesn't open.
            let drums = app.clip_on(3);
            app.send(AppEvent::OpenPiano(drums));
            app.lay_out();
            let field = app.centre("piano-scale");
            app.click(field);
            assert!(!app.menu_open(), "a drum part's field doesn't open");
            assert_eq!(app.arr(|a| super::label(a, drums)), "No scale");
        }
    }
}
