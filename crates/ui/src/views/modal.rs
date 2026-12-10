//! In-app modal panels (UX.md §2–3, FEASIBILITY.md §3): Settings, Project
//! Settings, About and the keyboard-shortcut sheet. One at a time, over a
//! backdrop that dims the window and takes every click; Esc or Close
//! dismisses it, and no other shortcut reaches the document while it is open
//! (`shortcuts::Ctx::Modal`). Panels rather than OS windows, so they work the
//! same in a plugin window.

use vizia::prelude::*;
use crate::HelpExt;

use super::dialog;

use crate::file::Settings;
use crate::notes::Grid;
use crate::state::Snap;
use crate::{AppEvent, Signals};
use engine::FilterMode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsTab {
    Audio,
    Display,
    LookAndFeel,
    Editing,
    Files,
    Warnings,
}

impl SettingsTab {
    pub const ALL: [SettingsTab; 6] = [Self::Audio, Self::Display, Self::LookAndFeel, Self::Editing, Self::Files, Self::Warnings];

    /// The next tab (or the previous), wrapping round (Ctrl+Tab, DG-11).
    pub fn step(self, forward: bool) -> SettingsTab {
        let n = Self::ALL.len();
        let i = Self::ALL.iter().position(|&t| t == self).unwrap_or(0);
        Self::ALL[if forward { (i + 1) % n } else { (i + n - 1) % n }]
    }

    fn label(self) -> &'static str {
        match self {
            Self::Audio => "Audio",
            Self::Display => "Display",
            Self::LookAndFeel => "Look & Feel",
            Self::Editing => "Editing",
            Self::Files => "Files",
            Self::Warnings => "Warnings",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modal {
    Settings(SettingsTab),
    ProjectSettings,
    About,
    Shortcuts,
    /// New project: what's it for? (Studio | NES spec §1, SN2), with the
    /// choice selected.
    NewProject(crate::new_project::Choice),
}

/// One change made in the Settings panel.
#[derive(Clone, Debug, PartialEq)]
pub enum Set {
    Device(Option<String>),
    Buffer(Option<u32>),
    Rate(u32),
    FrameCap(u32),
    UiScale(u32),
    ArrangementGrid(String),
    PianoGrid(String),
    Follow(bool),
    Autosave(u32),
    OfferRecovery(bool),
    OpenLast(bool),
    /// Settings ▸ Editing ▸ Track and Clip Colors.
    AutoTrackColours(bool),
    ReducedAutoColours(bool),
    NewClipColour(String),
    Unsilence(String),
    UnsilenceAll,
    /// Settings ▸ Look & Feel (polish 2 §5.2).
    HeadersRight(bool),
    StripByClips(bool),
    BrowserRight(bool),
    /// View ▸ Show Overview (polish 2 §7.3).
    ShowOverview(bool),
    /// Batch 5: Edit ▸ Lock Envelopes.
    LockEnvelopes(bool),
    /// The headers' width (the boundary drag; saved when the drag ends).
    HeaderWidth(f32),
    /// The browser's width (its edge drag; saved when the drag ends; BR-17).
    BrowserWidth(f32),
}

/// The output filter choice in Project Settings (`None`: follow the profile).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilterPick(pub Option<FilterMode>);

/// Buffer sizes offered (frames); `None` is the device's default.
pub const BUFFERS: [Option<u32>; 6] = [None, Some(128), Some(256), Some(512), Some(1024), Some(2048)];
pub const RATES: [u32; 3] = [44_100, 48_000, 96_000];
pub const AUTOSAVE: [(u32, &str); 5] = [(0, "Off"), (60, "1 min"), (120, "2 min"), (300, "5 min"), (600, "10 min")];

/// Panel width (logical px), on the 4 px grid.
const PANEL_W: f32 = 640.0;
/// The shortcut sheet's scrolling height.
const SHEET_H: f32 = 480.0;

/// Settings ▸ Editing ▸ Track and Clip Colors: the automatic colours' row
/// (the owner, d-2026-12-08-17: exactly these words).
pub const AUTO_COLOURS_LABEL: &str = "Automatic colors for tracks without a role. Parts with a role always use their role's color.";

fn row(cx: &mut Context, label: &str, content: impl FnOnce(&mut Context)) {
    HStack::new(cx, |cx| {
        Label::new(cx, label.to_string()).class("modal-label");
        HStack::new(cx, content).class("modal-choices");
    })
    .class("modal-row");
}

fn choice(cx: &mut Context, text: impl Into<String>, on: bool, enabled: bool, ev: impl Fn() -> AppEvent + Send + Sync + 'static) {
    let text = text.into();
    let b = Button::new(cx, move |cx| Label::new(cx, text.clone()))
        .class("btn")
        .toggle_class("checked", on)
        .disabled(!enabled)
        .on_press(move |cx| cx.emit(ev()));
    dialog::place(b);
}

/// A Settings tab's place in the panel (Close, the default, has its own).
pub fn tab_place(t: SettingsTab) -> u32 {
    SettingsTab::ALL.iter().position(|&x| x == t).unwrap_or(0) as u32
}

fn note(cx: &mut Context, text: impl Into<String>) {
    Label::new(cx, text.into()).class("modal-note");
}

fn set(v: Set) -> impl Fn() -> AppEvent + Send + Sync + 'static {
    move || AppEvent::SetSetting(v.clone())
}

pub fn build(cx: &mut Context, s: Signals) {
    let open = Memo::new(move |_| s.modal.get().is_some());
    Binding::new(cx, open, move |cx| {
        if !open.get() {
            dialog::closed();
            return;
        }
        // The new-project screen answers only its buttons and keys: a stray
        // click on the dimmed window is no Cancel (on first start it would
        // open a project nobody chose).
        let backdrop = match s.modal.get_untracked() {
            Some(Modal::NewProject(_)) => Backdrop::holding(cx),
            _ => Backdrop::new(cx, AppEvent::CloseModal),
        };
        backdrop.class("modal-backdrop").position_type(PositionType::Absolute).width(Stretch(1.0)).height(Stretch(1.0));
        Binding::new(cx, s.modal, move |cx| {
            let Some(m) = s.modal.get() else { return };
            dialog::begin();
            let panel = VStack::new(cx, |cx| {
                dialog::Keys.build(cx);
                if let Modal::NewProject(c) = m {
                    super::new_project::build(cx, c);
                    return;
                }
                let title = match m {
                    Modal::NewProject(_) => "",
                    Modal::Settings(_) => "SETTINGS",
                    Modal::ProjectSettings => "PROJECT SETTINGS",
                    Modal::About => "ABOUT CARTWAVE",
                    Modal::Shortcuts => "KEYBOARD SHORTCUTS",
                };
                HStack::new(cx, |cx| {
                    Label::new(cx, title).class("section-title");
                    Element::new(cx).width(Stretch(1.0)).height(Pixels(1.0));
                    // The panel's one white default button (DG-09): Enter presses it.
                    dialog::default_button(cx, "Close", Some(|cx| cx.emit(AppEvent::CloseModal))).help("Close (Esc or Enter).");
                })
                .class("modal-head");
                match m {
                    Modal::Settings(tab) => settings(cx, s, tab),
                    Modal::ProjectSettings => project_settings(cx, s),
                    Modal::About => about(cx),
                    Modal::Shortcuts => sheet(cx),
                    Modal::NewProject(_) => {}
                }
            })
            .class("modal")
            .width(Pixels(if matches!(m, Modal::NewProject(_)) { super::new_project::PANEL_W } else { PANEL_W }))
            .position_type(PositionType::Absolute)
            .left(Stretch(1.0))
            .right(Stretch(1.0))
            .top(Pixels(crate::menubar::height() + crate::theme::tokens::TOPBAR_HEIGHT + 24.0));
            dialog::frame(panel);
        });
    });
}

fn settings(cx: &mut Context, s: Signals, tab: SettingsTab) {
    HStack::new(cx, |cx| {
        for t in SettingsTab::ALL {
            choice(cx, t.label(), t == tab, true, move || AppEvent::OpenModal(Modal::Settings(t)));
        }
    })
    .class("modal-tabs");
    Element::new(cx).class("modal-rule");
    Binding::new(cx, s.settings, move |cx| {
        dialog::scope(dialog::ROWS);
        let st = s.settings.get();
        match tab {
            SettingsTab::Audio => audio(cx, s, &st),
            SettingsTab::Display => display(cx, &st),
            SettingsTab::LookAndFeel => look_and_feel(cx, &st),
            SettingsTab::Editing => editing(cx, &st),
            SettingsTab::Files => files(cx, &st),
            SettingsTab::Warnings => warnings(cx, &st),
        }
    });
}

/// The output devices shown before the list scrolls, and a row's pitch
/// (a 24 px button and the list's 4 px gap).
const DEVICE_ROWS: usize = 8;
const DEVICE_PITCH: f32 = 28.0;

fn audio(cx: &mut Context, s: Signals, st: &Settings) {
    let rate = st.sample_rate;
    Binding::new(cx, s.audio_devices, {
        let dev = st.audio_device.clone();
        move |cx| {
            dialog::scope(2 * dialog::ROWS);
            let devices = s.audio_devices.get();
            row(cx, "Output device", |cx| {
                // A long device list (Linux lists every ALSA plug-in) scrolls
                // in its own box, so the panel fits the window (BA21, PF-02).
                let n = devices.len() + 1;
                let dev = dev.clone();
                let list = move |cx: &mut Context| {
                    VStack::new(cx, |cx| {
                        choice(cx, "System default", dev.is_none(), true, set(Set::Device(None)));
                        for d in devices {
                            let on = dev.as_deref() == Some(d.as_str());
                            choice(cx, d.clone(), on, true, set(Set::Device(Some(d))));
                        }
                    })
                    .class("modal-list");
                };
                if n > DEVICE_ROWS {
                    ScrollView::new(cx, list).width(Stretch(1.0)).height(Pixels(DEVICE_ROWS as f32 * DEVICE_PITCH - 4.0));
                } else {
                    list(cx);
                }
            });
        }
    });
    row(cx, "Buffer size", |cx| {
        for b in BUFFERS {
            let text = match b {
                None => "Device default".to_string(),
                // Latency of one buffer at the chosen rate.
                Some(n) => format!("{n} · {:.1} ms", n as f32 * 1000.0 / rate as f32),
            };
            choice(cx, text, st.buffer_frames == b, true, set(Set::Buffer(b)));
        }
    });
    row(cx, "Sample rate", |cx| {
        for r in RATES {
            let text = if r % 1000 == 0 { format!("{} kHz", r / 1000) } else { format!("{:.1} kHz", r as f32 / 1000.0) };
            choice(cx, text, st.sample_rate == r, true, set(Set::Rate(r)));
        }
    });
    Label::new(cx, s.audio_info).class("modal-note");
}

fn display(cx: &mut Context, st: &Settings) {
    row(cx, "Frame-rate cap", |cx| {
        choice(cx, "60 fps", st.frame_cap == 60, true, set(Set::FrameCap(60)));
        choice(cx, "120 fps", st.frame_cap == 120, true, set(Set::FrameCap(120)));
        if crate::dev::enabled() {
            choice(cx, "Off (dev)", st.frame_cap == 0, true, set(Set::FrameCap(0)));
        }
    });
    note(cx, "60 fps uses about half the power of 120 with the most even motion; 120 is smoother on fast displays.");
    row(cx, "Interface scale", |cx| {
        for p in crate::file::UI_SCALES {
            choice(cx, format!("{p}%"), st.ui_scale == p, true, set(Set::UiScale(p)));
        }
    });
    note(cx, "On top of the system's display scaling. The window keeps its layout and grows or shrinks with it.");
    // macOS draws the menu bar itself, light or dark with the system's
    // appearance; the Windows-only Dark menus choice has no meaning there.
    if cfg!(target_os = "macos") {
        note(cx, "Menus follow the system's appearance (System Settings > Appearance).");
    }
}

/// Settings ▸ Look & Feel (polish 2 §5.2): three independent choices that
/// take effect at once and are saved per user.
fn look_and_feel(cx: &mut Context, st: &Settings) {
    row(cx, "Track headers", |cx| {
        choice(cx, "Left", !st.headers_right, true, set(Set::HeadersRight(false)));
        choice(cx, "Right", st.headers_right, true, set(Set::HeadersRight(true)));
    });
    row(cx, "Color strip", |cx| {
        choice(cx, "Outside", !st.strip_by_clips, true, set(Set::StripByClips(false)));
        choice(cx, "By the clips", st.strip_by_clips, true, set(Set::StripByClips(true)));
    });
    note(cx, "Outside puts each track's color strip at the window's edge; by the clips puts it next to the lanes.");
    row(cx, "Browser", |cx| {
        choice(cx, "Left", !st.browser_right, true, set(Set::BrowserRight(false)));
        choice(cx, "Right", st.browser_right, true, set(Set::BrowserRight(true)));
    });
    note(cx, "Drag the edge between the track headers and the lanes to make the headers wider (380 to 600 px).");
}

fn editing(cx: &mut Context, st: &Settings) {
    row(cx, "Arrangement grid", |cx| {
        let a = crate::snap::ADAPTIVE;
        choice(cx, a, st.arrangement_grid == a, true, set(Set::ArrangementGrid(a.into())));
        for g in [Snap::Sixteenth, Snap::Quarter, Snap::Bar] {
            choice(cx, g.label(), st.arrangement_grid == g.label(), true, set(Set::ArrangementGrid(g.label().into())));
        }
    });
    row(cx, "Piano-roll grid", |cx| {
        for g in Grid::ALL {
            choice(cx, g.label(), st.piano_grid == g.label(), true, set(Set::PianoGrid(g.label().into())));
        }
    });
    note(cx, "The grid new projects and newly opened clips start with.");
    row(cx, "Follow playhead", |cx| {
        choice(cx, "On", st.follow_playhead, true, set(Set::Follow(true)));
        choice(cx, "Off", !st.follow_playhead, true, set(Set::Follow(false)));
    });
    // Track and Clip Colors (polish §3.5; the reference's Theme & Colors,
    // Live 12 manual §2.3.2): the behaviour, with our own palette.
    Label::new(cx, "TRACK AND CLIP COLORS").class("section-title").class("modal-subhead");
    // The owner, d-2026-12-08-17: a role's colour always wins; the label
    // says so in full, wrapped over its lines (never shortened).
    HStack::new(cx, |cx| {
        Label::new(cx, AUTO_COLOURS_LABEL).class("modal-label").class("modal-label-wrap");
        HStack::new(cx, |cx| {
            choice(cx, "On", st.auto_track_colours, true, set(Set::AutoTrackColours(true)));
            choice(cx, "Off", !st.auto_track_colours, true, set(Set::AutoTrackColours(false)));
        })
        .class("modal-choices");
    })
    .class("modal-row");
    let auto = st.auto_track_colours;
    let def = crate::file::parse_hex(&st.default_track_colour).unwrap_or(crate::theme::tokens::LANE_TRI);
    row(cx, "Default track color", move |cx| {
        let why = if auto { "Used for tracks without a role when automatic colors are off." } else { "New tracks get this color. Click to choose another." };
        SwatchKey::new(cx, def, !auto).help(why);
    });
    row(cx, "Reduced automatic colors", |cx| {
        choice(cx, "On", st.reduced_auto_colours, true, set(Set::ReducedAutoColours(true)));
        choice(cx, "Off", !st.reduced_auto_colours, true, set(Set::ReducedAutoColours(false)));
    });
    row(cx, "New clip color", |cx| {
        choice(cx, "Track color", st.new_clip_colour != "random", true, set(Set::NewClipColour("track".into())));
        choice(cx, "Random", st.new_clip_colour == "random", true, set(Set::NewClipColour("random".into())));
    });
    note(cx, "Automatic colors come from the palette, each as far as possible from the tracks around it. Reduced uses its middle row only. Tracks can be added from Batch 4.");
}

/// The default track colour's key: a swatch in the plain hairline tier;
/// a click opens the colour grid (the context menu's).
pub struct SwatchKey {
    color: crate::theme::tokens::Rgba,
    enabled: bool,
}

impl SwatchKey {
    pub fn new(cx: &mut Context, color: crate::theme::tokens::Rgba, enabled: bool) -> Handle<'_, Self> {
        Self { color, enabled }
            .build(cx, |_| {})
            .class("swatch-key")
            .width(Pixels(48.0))
            .height(Pixels(24.0))
            .cursor(if enabled { CursorIcon::Hand } else { CursorIcon::Default })
    }
}

impl View for SwatchKey {
    fn element(&self) -> Option<&'static str> {
        Some("swatch-key")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|we, meta| {
            if let WindowEvent::MouseDown(MouseButton::Left) = we {
                if self.enabled {
                    let b = cx.bounds();
                    let s = cx.scale_factor();
                    cx.emit(AppEvent::ContextMenu(crate::edit::MenuSite::DefaultTrackColour, b.x / s, (b.y + b.h) / s + 4.0));
                }
                meta.consume();
            }
        });
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        use crate::theme::tokens::{Rgba, RADIUS_KEY, STROKE};
        use crate::views::gfx;
        let s = cx.scale_factor();
        let r = gfx::snap(cx.bounds().into());
        let rr = gfx::rrect(r, RADIUS_KEY * s);
        canvas.draw_rrect(rr, &gfx::fill(Rgba::hex(0x151515)));
        gfx::ring(canvas, &rr, gfx::hairline(s), &gfx::fill(STROKE));
        let sw = gfx::snap(r.with_inset((6.0 * s, 6.0 * s)));
        let (top, bottom) = crate::theme::palette::swatch(self.color);
        let srr = gfx::rrect(sw, 3.0 * s);
        canvas.draw_rrect(srr, &gfx::vgrad(sw, top, bottom));
        if !self.enabled {
            canvas.draw_rrect(rr, &gfx::fill(Rgba::black(0.55)));
        }
    }
}

fn files(cx: &mut Context, st: &Settings) {
    row(cx, "Autosave", |cx| {
        for (secs, text) in AUTOSAVE {
            choice(cx, text, st.autosave_secs == secs, true, set(Set::Autosave(secs)));
        }
    });
    note(cx, "Autosave writes a recovery copy, never over your project file.");
    row(cx, "Offer recovery after an unsaved quit", |cx| {
        choice(cx, "On", st.offer_recovery, true, set(Set::OfferRecovery(true)));
        choice(cx, "Off", !st.offer_recovery, true, set(Set::OfferRecovery(false)));
    });
    row(cx, "Open last project at start", |cx| {
        choice(cx, "On", st.open_last, true, set(Set::OpenLast(true)));
        choice(cx, "Off", !st.open_last, true, set(Set::OpenLast(false)));
    });
    note(cx, data_dir_note());
}

/// Settings ▸ Files' last line: where the app's data lives, the home
/// folder as `~` (PV1).
pub fn data_dir_note() -> String {
    let dir = crate::file::data_dir().map(|d| crate::shown::path(&d)).unwrap_or_else(|| "(none)".into());
    format!("Settings, recovery and presets live in {dir}")
}

fn warnings(cx: &mut Context, st: &Settings) {
    let any = crate::warn::rows(&st.silenced).next().is_some();
    if !any {
        note(cx, "Every warning is on: nothing was turned off with \"Don't ask again\".");
    }
    for id in crate::warn::rows(&st.silenced) {
        let id = id.clone();
        row(cx, &crate::warn::describe(&id), |cx| {
            choice(cx, "Reset", false, true, set(Set::Unsilence(id)));
        });
    }
    row(cx, "", |cx| {
        choice(cx, "Reset all warnings", false, any, set(Set::UnsilenceAll));
    });
}

fn project_settings(cx: &mut Context, s: Signals) {
    Binding::new(cx, s.target, move |cx| {
        dialog::scope(dialog::ROWS);
        // The console is chosen once, on the new-project screen, and only
        // shown here (Studio | NES spec §0.3, §1; SN2).
        let chip = s.target.get();
        row(cx, "Console", |cx| {
            Label::new(cx, crate::new_project::console_name(chip)).class("field-label").class("np-console").id("project-console").help(crate::new_project::MOVE_LINE);
        });
        note(cx, "Chosen when the project was created; it stays with the project. The parts on the console's voices are the budget below. Studio parts are never limited.");
    });
    // The channel budget (§5.4), VISION.md's form; a type over budget in red.
    let budget = Memo::new(move |_| {
        let chip = s.target.get();
        s.arrangement.with(|a| crate::tracks::budget(a, chip))
    });
    Binding::new(cx, budget, move |cx| {
        let b = budget.get();
        row(cx, "Voices", |cx| {
            if b.rows.is_empty() {
                Label::new(cx, "None: every part plays in Studio.").class("field-label");
            }
            for (t, over) in b.parts(false) {
                Label::new(cx, t).class("field-label").toggle_class("budget-over", over);
            }
        });
        if b.stray > 0 {
            note(cx, format!("{} part(s) on a voice this console doesn't have: silent on the NES, heard on the Studio side. Pick another voice or Studio only from their badges.", b.stray));
        } else if b.over() {
            note(cx, "More parts than voices of a kind.");
        } else if !b.rows.is_empty() {
            note(cx, "Every part on a voice and within the console's voices: the song plays on a real NES.");
        }
    });
    Binding::new(cx, s.filter_state, move |cx| {
        dialog::scope(2 * dialog::ROWS);
        let (mode, auto) = s.filter_state.get();
        row(cx, "Output filter", |cx| {
            let follows = format!("Follow the console ({})", filter_name(crate::tracks::default_filter(s.target.get_untracked())));
            choice(cx, follows, auto, true, || AppEvent::SetFilter(FilterPick(None)));
            for m in FilterMode::ALL {
                choice(cx, filter_name(m), !auto && m == mode, true, move || AppEvent::SetFilter(FilterPick(Some(m))));
            }
        });
    });
    Binding::new(cx, s.project_format, move |cx| {
        dialog::scope(3 * dialog::ROWS);
        let (rate, bits) = s.project_format.get();
        row(cx, "Sample rate", |cx| {
            for r in crate::file::PROJECT_RATES {
                choice(cx, format!("{:.1} kHz", r as f32 / 1000.0), rate == r, true, move || AppEvent::SetProjectRate(r));
            }
        });
        row(cx, "Bit depth", |cx| {
            for b in crate::file::BIT_DEPTHS {
                choice(cx, format!("{b}-bit"), bits == b, true, move || AppEvent::SetBitDepth(b));
            }
        });
        note(cx, "The project's format: the display shows it, and Export Audio starts from it. The output device's rate is in Settings > Audio.");
    });
    note(cx, "Saved in the project. Tempo lives in the top bar.");
}

/// The output filters as Project Settings names them.
fn filter_name(m: FilterMode) -> &'static str {
    match m {
        FilterMode::Off => "Off (raw)",
        FilterMode::Nes => "NES",
        FilterMode::NesWith440 => "NES + 440 Hz",
        FilterMode::Famicom => "Famicom",
    }
}

/// The licences and credits shown in About (from docs/ASSETS.md).
pub const CREDITS: &[&str] = &[
    "License: MIT OR Apache-2.0.",
    "Fonts: Inter 4.001, © 2016 The Inter Project Authors, and JetBrains Mono 2.304, © 2020 The JetBrains Mono Project Authors; both SIL Open Font License 1.1, embedded unmodified.",
    "Sounds, presets, the demo songs and the built-in drum samples are this project's own work, made by the code and scripts in the repository (docs/ASSETS.md). Nothing is taken from game ROMs.",
    "\"2A03\", \"VRC6\", \"NES\" and \"Famicom\" name the hardware this app emulates.",
];

/// The About panel's text, top to bottom: the title, the copyright line
/// (the author's name), then the credits.
pub fn about_lines() -> Vec<String> {
    use crate::identity::{APP_NAME, COPYRIGHT};
    let mut lines = vec![
        format!("{APP_NAME} {}  ·  build {}", env!("CARGO_PKG_VERSION"), env!("CARTWAVE_COMMIT")),
        COPYRIGHT.to_string(),
    ];
    lines.extend(CREDITS.iter().map(|l| l.to_string()));
    lines
}

fn about(cx: &mut Context) {
    let mut lines = about_lines().into_iter();
    if let Some(title) = lines.next() {
        Label::new(cx, title).class("modal-title");
    }
    for line in lines {
        note(cx, line);
    }
}

fn sheet(cx: &mut Context) {
    ScrollView::new(cx, |cx| {
        VStack::new(cx, |cx| {
            for (group, rows) in crate::shortcuts::sheet(crate::shortcuts::MACOS) {
                Label::new(cx, group.to_uppercase()).class("field-label").class("sheet-group");
                for (name, keys) in rows {
                    HStack::new(cx, |cx| {
                        Label::new(cx, name).class("sheet-name");
                        Label::new(cx, keys).class("sheet-keys");
                    })
                    .class("sheet-row");
                }
            }
        })
        .height(Auto)
        .class("sheet");
    })
    .height(Pixels(SHEET_H));
}

/// Dims the window and takes every click while a panel or dialog is open;
/// a click on it sends `close`.
pub struct Backdrop {
    /// `None`: a click answers nothing (the restore offer has no Cancel).
    close: Option<fn() -> AppEvent>,
}

impl Backdrop {
    pub fn new(cx: &mut Context, close: AppEvent) -> Handle<'_, Self> {
        let close: fn() -> AppEvent = match close {
            AppEvent::ExportClose => || AppEvent::ExportClose,
            AppEvent::ReportClose => || AppEvent::ReportClose,
            AppEvent::FixClose => || AppEvent::FixClose,
            _ => || AppEvent::CloseModal,
        };
        Self { close: Some(close) }.build(cx, |_| {})
    }

    /// Dims the window and takes every click, which closes nothing.
    pub fn holding(cx: &mut Context) -> Handle<'_, Self> {
        Self { close: None }.build(cx, |_| {})
    }
}

impl View for Backdrop {
    fn element(&self) -> Option<&'static str> {
        Some("modal-backdrop")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|we, meta| match we {
            WindowEvent::MouseDown(_) => {
                if let Some(close) = self.close {
                    cx.emit(close());
                }
                meta.consume();
            }
            WindowEvent::MouseScroll(..)
            | WindowEvent::MouseScrollPixels(..)
            | WindowEvent::MouseUp(_)
            | WindowEvent::MouseDoubleClick(_) => meta.consume(),
            _ => {}
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctrl_tab_walks_the_settings_tabs_round_and_lands_on_the_tab_button() {
        assert_eq!(SettingsTab::Audio.step(true), SettingsTab::Display);
        assert_eq!(SettingsTab::Warnings.step(true), SettingsTab::Audio);
        assert_eq!(SettingsTab::Audio.step(false), SettingsTab::Warnings);
        // The tabs are the panel's first places, in reading order.
        assert_eq!(tab_place(SettingsTab::Audio), 0);
        assert_eq!(tab_place(SettingsTab::Warnings), 5);
    }
}
