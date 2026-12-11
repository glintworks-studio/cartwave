//! Standalone host for Cartwave.
//!
//! Optional: `--size WxH` sets the initial logical window size (useful for
//! capturing at 150%/200% display scaling on a 1440p screen).
//!
//! `--render-demo DIR [SECONDS]` renders the demo arrangement offline through
//! the chip engine (no audio device, no window) into `DIR/demo_excerpt_*.wav`
//! (NES filter, Famicom filter and raw), for the listening pack.
//!
//! `--help`, `--version` and any unknown flag print text and exit before
//! anything else happens (`cli.rs`).

mod cli;
mod dev_bundle;
#[cfg(test)]
mod dev_bundle_tests;
#[cfg(test)]
mod dev_bundle_icon_tests;
#[cfg(test)]
mod app_name_tests;
#[cfg(test)]
mod wayland_tests;

use vizia::prelude::*;

/// Every allocation is checked against the audio thread's no-allocation
/// guard: debug builds abort on a violation, release builds count it (shown in
/// the stress-test logs).
#[global_allocator]
static ALLOC: engine::alloc_check::CheckingAllocator = engine::alloc_check::CheckingAllocator;

/// The window's first starting size (logical px); later starts use the last
/// size (WN-07). 920 tall: what the design pass's minimum made it; the polish
/// pass lowered the minimum (lanes scroll) but keeps the start size.
const DEFAULT_SIZE: (u32, u32) = (1440, 920);

fn write_wav(path: &std::path::Path, x: &[f32], sr: u32) -> std::io::Result<()> {
    use std::io::Write;
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    let data_len = (x.len() * 2) as u32;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + data_len).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?;
    f.write_all(&sr.to_le_bytes())?;
    f.write_all(&(sr * 2).to_le_bytes())?;
    f.write_all(&2u16.to_le_bytes())?;
    f.write_all(&16u16.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&data_len.to_le_bytes())?;
    for &v in x {
        f.write_all(&((v.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes())?;
    }
    Ok(())
}

/// Offline render of the demo set through the same Player the engine uses.
fn render_demo(dir: &str, secs: f64) {
    use engine::chip::player::Player;
    use ui::offline::{self, Console, Span, Start, Stop};
    let song = ui::mock::demo_arrangement().song_snapshot(ui::state::Target::FamicomVrc6, 1);
    let dir = std::path::Path::new(dir);
    std::fs::create_dir_all(dir).expect("output dir");
    for (suffix, mode) in [
        ("nes", engine::FilterMode::Nes),
        ("famicom", engine::FilterMode::Famicom),
        ("raw", engine::FilterMode::Off),
    ] {
        let mut p = Box::new(Player::new(48_000.0));
        p.set_bpm(150.0);
        p.synth.set_filter(mode);
        Start::default().play(&mut p);
        let frames = (secs * 48_000.0) as usize;
        let out = offline::render(&mut Console(&mut p, &song), Span { frames, block: 512, channels: 1, stop: Stop::Never });
        let peak = out.iter().fold(0f32, |m, v| m.max(v.abs()));
        let path = dir.join(format!("demo_excerpt_{suffix}.wav"));
        write_wav(&path, &out, 48_000).expect("write wav");
        println!(
            "{} ({secs} s, peak {peak:.3}, note-ons {:?})",
            ui::shown::path(&path),
            p.driver.note_ons
        );
    }
}

/// Whether the window will open on Wayland, by winit's own rule: a non-empty
/// `WAYLAND_DISPLAY` or `WAYLAND_SOCKET` wins over X11's `DISPLAY` (winit
/// 0.30, `platform_impl/linux`). `var` reads the environment. Always `false`
/// on Windows and macOS.
fn wayland_session(var: impl Fn(&str) -> Option<std::ffi::OsString>) -> bool {
    cfg!(all(unix, not(target_os = "macos")))
        && ["WAYLAND_DISPLAY", "WAYLAND_SOCKET"].into_iter().any(|k| var(k).is_some_and(|v| !v.is_empty()))
}

/// Where the window opens: the last place (WN-07, FX5), except on Wayland,
/// where an app can neither choose nor learn its window's place (the
/// compositor places every window; winit reports no position and no moves),
/// so a place saved under X11, Windows or macOS means nothing there and is
/// not sent. Nothing new is saved on Wayland either: with no moves reported,
/// the settings keep the place they had.
fn start_place(place: Option<(i32, i32)>, wayland: bool) -> Option<(i32, i32)> {
    place.filter(|_| !wayland)
}

/// macOS: one window, no tabs. AppKit otherwise adds View ▸ Show Tab Bar and
/// Show All Tabs to the menus, and the tab bar it shows pushes the whole UI
/// down 36 pt for nothing (MAC-CATCHUP.md, MC-D11). `NSWindow.
/// allowsAutomaticWindowTabbing = NO`, set before the window exists, through
/// the Objective-C runtime (libobjc, part of the OS: no new crate).
#[cfg(target_os = "macos")]
fn no_window_tabbing() {
    use std::ffi::{c_char, c_void};
    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
    }
    // SAFETY: NSWindow is a class and `setAllowsAutomaticWindowTabbing:` a
    // class method taking a BOOL (`bool` on arm64 and x86-64); objc_msgSend is
    // called through a pointer cast to exactly that signature, on the main
    // thread before AppKit makes the window.
    unsafe {
        let class = objc_getClass(c"NSWindow".as_ptr());
        let sel = sel_registerName(c"setAllowsAutomaticWindowTabbing:".as_ptr());
        if !class.is_null() {
            let send: unsafe extern "C" fn(*mut c_void, *mut c_void, bool) = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
            send(class, sel, false);
        }
    }
}

fn main() -> Result<(), ApplicationError> {
    // Arguments that aren't Unicode can only be files (opened by the app).
    let args: Vec<String> = std::env::args_os().skip(1).filter_map(|a| a.into_string().ok()).collect();
    let size = match cli::parse(&args) {
        cli::Cli::Help => {
            print!("{}", cli::usage());
            return Ok(());
        }
        cli::Cli::Version => {
            print!("{}", cli::version());
            return Ok(());
        }
        cli::Cli::Error(m) => {
            eprint!("cartwave: {m}\n\n{}", cli::usage());
            std::process::exit(cli::USAGE_ERROR);
        }
        cli::Cli::RenderDemo { dir, secs } => {
            render_demo(&dir, secs);
            return Ok(());
        }
        cli::Cli::Run { size } => size,
    };
    // macOS, unbundled: run again from a minimal Cartwave.app, so the Dock
    // and Cmd-Tab name the app (MC2). Returns when there's nothing to do.
    dev_bundle::rerun_in_wrapper(ui::identity::APP_NAME);
    // The pre-rename app-data folder moves over before anything reads it.
    if let ui::file::DataMove::Failed(e) = ui::file::migrate_data_dir() {
        eprintln!("{}", ui::shown::without_home(&e));
    }
    ui::identity::set_app_id();
    // No settings file yet: the first start opens the new-project screen (SN2).
    let first = ui::file::first_start();
    let settings = ui::file::load_settings();
    // Settings > Display > Interface scale, on top of the OS scale.
    let scale = settings.ui_scale_factor();
    // Linux: the in-window menu bar adds its height, so the content keeps its size.
    let bar = ui::menubar::height() as u32;
    // The last size and place (WN-07), unless `--size` says otherwise; winit
    // only applies the minimum to user resizes, so the start size is clamped too.
    let (size, place) = settings.start_window(size, DEFAULT_SIZE, ui::MIN_WINDOW_SIZE, bar);
    let place = start_place(place, wayland_session(|k| std::env::var_os(k)));
    #[cfg(target_os = "macos")]
    no_window_tabbing();
    let app = Application::new(move |cx| {
        ui::build_ui(cx);
        if first {
            cx.emit(ui::AppEvent::FirstStart);
        }
    })
    .user_scale_factor(scale)
    // Linux: the Wayland app_id and X11 WM_CLASS, by which the desktop finds
    // the app's .desktop file (taskbar icon, grouping, window rules).
    .app_id(ui::identity::APP_ID)
    .title(ui::identity::APP_NAME)
    .inner_size(size)
    // Below this the top bar's sides and the lanes would be cut off.
    .min_inner_size(Some((ui::MIN_WINDOW_SIZE.0, ui::MIN_WINDOW_SIZE.1 + bar)))
    // Present on vblank; the UI advances its model once per presented frame.
    // `CARTWAVE_VSYNC=0` turns it off (an experiment knob for PERF measurements).
    .vsync(engine::env::var("CARTWAVE_VSYNC").is_none_or(|v| v != "0"));
    // A place on a screen that has gone is moved back on the first tick (`ui`).
    match place {
        Some(p) => app.position(p).run(),
        None => app.run(),
    }
}
