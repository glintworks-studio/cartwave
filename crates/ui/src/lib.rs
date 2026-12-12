//! Cartwave's user interface. A library crate so the same UI can later be hosted
//! inside a plugin window (baseview) as well as the standalone app.

mod audio_text;
pub mod align;
pub mod automation;
mod autosave;
pub mod bank;
pub mod checker;
pub mod collections;
pub mod dev;
pub mod devices;
pub mod headless;
pub mod hover;
pub mod preset_ui;
pub mod draw_hold;
pub mod edit;
pub mod file;
pub mod dpcm;
pub mod export;
pub mod game_export;
pub mod loudness;
pub mod hw_export;
pub mod history;
pub mod identity;
pub mod ids;
pub mod menubar;
pub mod menus;
pub mod midi;
pub mod midi_tracks;
pub mod midi_drop;
pub mod midi_export;
pub mod voices;
pub mod instruments;
pub mod user_presets;
pub mod input;
pub mod lane_heads;
pub mod lane_shapes;
pub mod mock;
pub mod new_project;
pub mod notes;
pub mod nsf;
pub mod rom;
pub mod rom_cpu;
pub mod offline;
pub mod params;
pub mod parts;
pub mod fixes;
pub mod nes_marks;
pub mod perf;
pub mod reenable;
pub mod reopen;
pub mod render;
mod saved;
pub mod scales;
pub mod scrub_cursor;
pub mod snap;
pub mod shortcuts;
pub mod side;
pub mod shown;
pub mod simplify;
pub mod songs;
pub mod state;
pub mod state_out;
pub mod tracks;
pub mod track_ui;
mod fix_ui;
mod dialogs;
#[cfg(test)]
mod dialogs_tests;
mod save_question;
#[cfg(test)]
mod save_question_tests;
pub mod warn;
pub mod tap;
pub mod help_words;
pub mod target;
pub mod tempo;
pub mod help_line;
pub mod testing;
#[cfg(test)]
mod quit_after_tests;
#[cfg(test)]
mod arr_view_tests;
#[cfg(test)]
mod swipe_tests;
#[cfg(test)]
mod song_grid_tests;
#[cfg(test)]
mod row_edge_tests;
#[cfg(test)]
mod row_edge_rs2_tests;
#[cfg(test)]
mod audition_tests;
#[cfg(test)]
mod barfit_tests;
#[cfg(test)]
mod export_face_tests;
#[cfg(test)]
mod cpu_mem_tests;
#[cfg(test)]
mod cpu_mem_columns_tests;
#[cfg(test)]
mod piano_scroll_tests;
#[cfg(test)]
mod ruler_scrub_tests;
#[cfg(test)]
mod scrub_cursor_tests;
#[cfg(test)]
mod piano_fit_tests;
#[cfg(test)]
mod home_path_tests;
#[cfg(test)]
mod reopen_tests;
#[cfg(test)]
mod session_tests;
#[cfg(test)]
mod keys_tests;
#[cfg(test)]
mod plain_words_tests;
#[cfg(test)]
mod song_frictions_tests;
#[cfg(test)]
mod headless_engine_tests;
#[cfg(test)]
mod engine_guard_tests;
#[cfg(test)]
mod clip_title_tests;
#[cfg(test)]
mod lane_click_detail_tests;
#[cfg(test)]
mod inspector_fit_tests;
#[cfg(test)]
mod scrub_band_tests;
#[cfg(test)]
mod ms10_app_tests;
#[cfg(test)]
mod ms11_app_tests;
#[cfg(test)]
mod short_fit_tests;
#[cfg(test)]
mod ms13_app_tests;
#[cfg(test)]
mod xp3_app_tests;
#[cfg(test)]
mod save_upgrade_tests;
#[cfg(test)]
mod panel_fit_tests;
#[cfg(test)]
mod lane_lit_tests;
#[cfg(test)]
mod clip_edge_snap_tests;
#[cfg(test)]
mod late_move_tests;
#[cfg(test)]
mod state_regions_tests;
#[cfg(test)]
mod search_words_tests;
#[cfg(test)]
mod search_keys_tests;
#[cfg(test)]
mod search_old_names_tests;
#[cfg(test)]
mod search_whole_word_tests;
pub mod theme;
pub mod views;

use vizia::prelude::*;

use engine::{Command, Engine, EngineConfig, FilterMode, ParamId};

use crate::file::{Project, Recovery};
use crate::shortcuts::{Action, Ctx};
use crate::views::modal::{FilterPick, Modal, Set, SettingsTab};
use crate::history::{Doc, History};
use crate::mock::Rng;
use crate::notes::{Note, RowKind};
use crate::ids::{Chan, TrackIx};
use crate::state::*;
use crate::views::{
    arrangement::{track_headers, Arrangement as ArrangementView},
    browser::{browser, DragGhost, PresetDrag},
    chrome::{ContextMenu, MenuBackdrop, SpectrumBox, SplitHandle},
    topbar::{CpuMem, DisplayWell, TopKey, TopKeyView},

    piano_roll::PianoRoll,
    overlay::StatsOverlay,
    ruler::Ruler,
};

/// A running export: its progress / cancel flags and its worker thread.
type ExportJob = (std::sync::Arc<game_export::Control>, std::thread::JoinHandle<Result<game_export::Report, String>>);

/// All reactive application state. Signals are cheap `Copy` handles.
#[derive(Clone, Copy)]
pub struct Signals {
    pub arrangement: Signal<state::Arrangement>,
    pub transport: Signal<Transport>,
    pub meters: Signal<Meters>,
    /// Values of the dial slots shown for `lane_sel`.
    pub dials: Signal<[f32; MAX_DIALS]>,
    /// Whether each dial slot is live, and its label (see `state::dial_states`).
    pub dial_state: Signal<[state::DialState; MAX_DIALS]>,
    /// Lane whose hardware controls the device panel shows.
    pub lane_sel: Signal<usize>,
    /// The selected automation lane headers (`lane_heads.rs`).
    pub lane_heads: Signal<lane_heads::Heads>,
    /// Muted and soloed tracks (by track id: they follow a track that moves).
    pub mute: Signal<tracks::TrackSet>,
    pub solo: Signal<tracks::TrackSet>,
    /// The Main track's gain in dB (−inf … +6; saved in the project).
    pub master_db: Signal<f32>,
    /// The Main track's sample peak since the last reset (linear, held).
    pub master_peak: Signal<f32>,
    /// A `.mid` dragged over the window: the ghost preview (Batch 4b §6).
    pub midi_drag: Signal<Option<midi_drop::DragView>>,
    /// The mixer view is shown instead of the arrangement (Tab, the view
    /// keys; Batch 4b §7), and how far its strips are scrolled (logical px).
    pub view_mixer: Signal<bool>,
    pub mixer_scroll: Signal<f32>,
    /// How far the mixer is scrolled up when its pane is shorter than the
    /// strips (logical px; MX-14).
    pub mixer_vscroll: Signal<f32>,
    /// The mixer view's Detail View (Batch 5 A1): hidden by default so the
    /// strips' PEAK / VOICES row shows; Shift+Tab shows or hides it there.
    /// Remembered for the session; the arrangement's pane is unaffected.
    pub mixer_detail: Signal<bool>,
    /// Batch 5: the transport's Automation Arm (touch recording while the
    /// song plays). Not saved, as in the reference.
    pub auto_arm: Signal<bool>,
    /// The read-outs the top bar has room for (`views::barfit`).
    pub bar_fit: Signal<views::barfit::BarFit>,
    /// The export key has room in the top bar (SN7; `barfit::export_key`).
    pub export_key: Signal<bool>,
    /// The output device's name ("No output" without one): the Main track's
    /// OUT badge.
    pub out_device: Signal<String>,
    /// A track header being dragged (T4): (from, to) indices.
    pub track_drag: Signal<Option<(usize, usize)>>,
    /// The track whose height's grab edge is hovered or dragged (RS1, RS2):
    /// its row draws the line under it (`views::row_edge`).
    pub row_edge: Signal<Option<usize>>,
    pub audio: Signal<AudioStats>,
    /// Shown in the transport bar when the audio device has a problem.
    pub audio_msg: Signal<String>,
    pub target: Signal<Target>,
    /// The Studio | NES switch's side (spec §2, SN1): what the editor plays.
    pub side: Signal<parts::Side>,
    /// The checker's report on the project (phase A spec §3; T45): the
    /// marks on the track headers and the report panel. Recomputed when
    /// what it reads changes (`sync_checker`).
    pub checked: Signal<std::sync::Arc<checker::adapter::Checked>>,
    pub stats: Signal<FrameStats>,
    /// Incremented once per animation tick; views that animate bind to it.
    pub frame: Signal<u64>,
    pub stress: Signal<bool>,
    /// The piano roll: open clip, view and note selection.
    pub piano: Signal<PianoState>,
    /// The bottom panel shows the piano roll (else the device panel).
    pub piano_open: Signal<bool>,
    /// Arrangement lane height.
    /// Lane viewport height while the piano roll is open (split handle).
    pub piano_pane_h: Signal<f32>,
    /// MS10: the track whose header a click in its lane lit (`lit_track`).
    pub lit_track: Signal<Option<usize>>,
    /// The bottom panel's height while it shows the device (`inspector_h`).
    pub inspector_h: Signal<f32>,
    /// Vertical lane scroll (logical px) and its current maximum (0 when all
    /// lanes fit).
    pub lane_scroll: Signal<f32>,
    pub lane_scroll_max: Signal<f32>,
    /// A hand scroll of the arrangement paused Follow (AR-65): the view
    /// stays where it was put until playback starts or stops, or Follow is
    /// switched (as Live does).
    pub follow_paused: Signal<bool>,
    /// What paused Follow (BA19): the status line names it.
    pub follow_why: Signal<FollowWhy>,
    /// Arrangement time selection (drag across empty lane space).
    pub time_sel: Signal<Option<TimeSel>>,
    /// The open context menu, if any.
    pub menu: Signal<Option<ContextMenuSpec>>,
    /// The in-window menu bar (Linux, `menubar`): where it is, and what its
    /// items show (the native bars' `MenuState`).
    pub menubar: Signal<menubar::Nav>,
    pub menubar_state: Signal<menus::MenuState>,
    /// The project file path field.
    pub file_path: Signal<String>,
    /// Short status line (saved, errors); clears itself.
    pub status: Signal<String>,
    /// The last session crashed and left a recovery file.
    pub recovery_offer: Signal<bool>,
    /// Cartwave's own save question, while it shows: its text (LX10).
    pub save_question: Signal<Option<String>>,
    /// The MIDI import's voice table (Studio | NES spec §3, screen 6): open
    /// while a part of the file has no voice.
    pub voice_table: Signal<Option<views::voice_table::VoiceTable>>,
    /// (audio callback load %, output sample rate Hz) for the CPU / kHz pills.
    /// Refreshed at most once a second so an idle app stays idle.
    pub audio_load: Signal<(u32, u32)>,
    /// The output filter's name, for the FILTER pill.
    pub filter_label: Signal<&'static str>,
    /// The song loops at its loop end (the capsule's loop light).
    pub loop_on: Signal<bool>,
    /// The bottom inspector (device panel) is open: a clip is selected.
    pub inspector: Signal<bool>,
    /// The browser sidebar is shown (Ctrl+Alt+B).
    pub browser_open: Signal<bool>,
    pub browser_query: Signal<String>,
    /// The preset highlighted in the browser.
    pub browser_sel: Signal<Option<usize>>,
    /// A preset being dragged out of the browser.
    pub drag_preset: Signal<Option<PresetDrag>>,
    /// The export dialog, while it is open.
    pub export_dlg: Signal<Option<views::export_dialog::ExportDialog>>,
    /// The checker's report panel is open (T58).
    pub report_open: Signal<bool>,
    /// The fix list is open (Studio | NES spec §4, SN4).
    pub fix_open: Signal<bool>,
    /// The fix list's picked choices, by row (a row not listed has its default).
    pub fix_choices: Signal<Vec<(fixes::Key, fixes::Choice)>>,
    /// The fix list's row whose fix Listen plays.
    pub fix_listening: Signal<Option<fixes::Key>>,
    /// The fix list's scroll position (0..1): kept while the panel is
    /// rebuilt (a choice picked), set when it opens at a row (SN4 job 2).
    pub fix_scroll: Signal<f32>,
    /// The row the list opens scrolled to (a click on a tag or a badge),
    /// until the panel has scrolled there.
    pub fix_goto: Signal<Option<fixes::Key>>,
    /// What the lanes show on the NES side (spec §2, SN4 job 2): the
    /// banner's count, the faint notes, the tags and the parts with a fix. Empty
    /// on the Studio side. Worked out once per check (`sync_nes_marks`).
    pub nes: Signal<std::sync::Arc<nes_marks::NesMarks>>,
    /// The NES file's details (size, CPU per frame, start-up, loop) from the
    /// export dialog's last check: the report panel shows them (SN7: the
    /// counts moved off the export dialog's face).
    pub export_details: Signal<Vec<String>>,
    /// The user's saved presets (browser indices after the factory presets).
    pub user_presets: Signal<Vec<user_presets::UserPreset>>,
    /// The device's preset picker, open under its field (window logical x, y, width).
    pub picker: Signal<Option<(f32, f32, f32)>>,
    /// Show in Browser: the browser opens the folder holding this preset.
    pub browser_reveal: Signal<Option<usize>>,
    /// Bumped when the collections change (the browser re-reads them).
    pub collections_rev: Signal<u32>,
    /// Unsaved changes since the last New, Open or Save (F-01).
    pub dirty: Signal<bool>,
    /// The open modal panel: Settings, Project Settings, About, shortcuts.
    pub modal: Signal<Option<Modal>>,
    /// App settings (settings.json) as the Settings panel shows them.
    pub settings: Signal<file::Settings>,
    /// Output device names, listed when Settings > Audio opens.
    pub audio_devices: Signal<Vec<String>>,
    /// The running device and the last switch's gap (Settings > Audio).
    pub audio_info: Signal<String>,
    /// The output filter and whether it follows the profile (Project Settings).
    pub filter_state: Signal<(FilterMode, bool)>,
    /// Why recovery is offered (crash, or an unsaved quit).
    pub recovery_msg: Signal<&'static str>,
    /// The in-place rename field, while open (A13, T2, B5).
    pub rename: Signal<Option<edit::RenameSpec>>,
    /// The getting-started guide shown on demand (Help ▸ Getting Started)
    /// even when the project has clips (A22, F-14).
    pub guide: Signal<bool>,
    /// The track headers' width, side and strip position (Settings ▸ Look
    /// & Feel; the width also follows the boundary drag).
    pub header: Signal<views::header_layout::HeaderLayout>,
    /// The status bar's hover help: one line for the control under the mouse.
    pub hover_help: Signal<String>,
    /// Persistent problems (no audio device, dropouts): the status bar's
    /// warning icon stays while this isn't empty (polish 2 §6.4).
    pub problems: Signal<Vec<String>>,
    /// The project's format: (sample rate Hz, bit depth). The display's
    /// indicators show it; it's the export's default (Project Settings).
    pub project_format: Signal<(u32, u16)>,
    /// The process's private memory in MB (refreshed with the CPU read-out).
    pub mem_mb: Signal<Option<u32>>,
}

impl Signals {
    /// A dialog is open (a modal panel or the Export dialog): the root's
    /// `Ctx::Modal` rule. The editors' own key handlers return early, so no
    /// key (Return, Backspace, Delete…) reaches the song behind a dialog
    /// (MAC-CATCHUP.md §8, MC-D9).
    /// A context menu is open: it takes ↑/↓ and Enter (MN-09), so the
    /// editors leave those keys to the app.
    pub fn menu_open(&self) -> bool {
        self.menu.with_untracked(|m| m.is_some())
    }

    pub fn dialog_open(&self) -> bool {
        self.modal.with_untracked(|m| m.is_some()) || self.export_dlg.with_untracked(|d| d.is_some()) || self.report_open.get_untracked() || self.fix_open.get_untracked() || self.recovery_offer.get_untracked() || self.voice_table.with_untracked(|v| v.is_some()) || self.save_question.with_untracked(|q| q.is_some())
    }
}

/// Project fields outside undo that a save writes (F-01: changing them
/// leaves unsaved changes too).
#[derive(Clone, Debug, PartialEq)]
struct Extras {
    target: Target,
    filter: FilterMode,
    filter_auto: bool,
    loop_start: u32,
    loop_end: u32,
    loop_on: bool,
    mute: tracks::TrackSet,
    solo: tracks::TrackSet,
    master_db: f32,
    /// The project's format (sample rate, bit depth).
    format: (u32, u16),
}

/// What the user chose in a "Save changes?" prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Proceed {
    /// Nothing unsaved, or saved: go ahead.
    Clean,
    /// Don't Save: go ahead and drop the changes.
    Discard,
    /// Cancel (or the save failed / its dialog was cancelled): stop.
    Stop,
}

/// Loop end sent to the engine while looping is off: far past any song.
pub const NO_LOOP_TICKS: f64 = 1.0e12;

pub struct AppState {
    pub s: Signals,
    rng: Rng,
    /// When the model was last advanced.
    last_tick: Option<Instant>,
    /// Ctrl+Alt+E / Cmd+Option+E (BA2): the arrangement's height before the
    /// Clip view went full size, to go back to.
    pane_before_full: Option<f32>,
    /// `frame_count` of the presented frame the model was last advanced after.
    last_frame_advanced: u64,
    /// Whether the transport was playing at the last frame (AR-65).
    was_playing: bool,
    /// The status line said Follow is paused (BA16): once per pause.
    follow_pause_told: bool,
    /// The animation pump and whether it currently runs at the fast rate.
    pump: Timer,
    pump_fast: bool,
    /// Last user input or presented frame; keeps the pump fast for a moment.
    last_activity: Instant,
    /// Recent presented-frame intervals (ms) for the overlay's worst-case figure.
    recent: std::collections::VecDeque<(Instant, f32)>,
    last_frame_seen: u64,
    cpu: perf::CpuMeter,
    frame_log: perf::FrameLog,
    cap: FrameCap,
    /// The (cap, display rate) last applied to the backend and the pump.
    applied: Option<(FrameCap, Option<f64>)>,
    /// The real-time audio engine (`None` if `CARTWAVE_AUDIO=0`).
    engine: Option<Engine>,
    /// UI copy of every lane's hardware parameters.
    /// What the engine last got: the console's channel controls and mute
    /// mask (`None`: send everything), the studio rack's shape and its live
    /// controls, the Main gain.
    sent_params: Option<engine::Params>,
    sent_mute: Option<u8>,
    rack_shape: Vec<tracks::RackSlot>,
    rack_ctls: Vec<(u32, std::sync::Arc<engine::TrackCtl>)>,
    /// The audio-effect chains the engine has (DC3): sent after the rack.
    fx_sync: devices::engine_map::FxSync,
    /// The parsed parts of the `.mid` being dragged or imported, and the
    /// song's meter map they were planned in (MT6: a changed map plans again).
    midi_plan: Option<midi_drop::CachedPlan>,
    /// The last drop target logged (dev).
    last_drag_log: Option<(midi_tracks::Target, u32)>,
    /// A MIDI import waiting on the voice table (screen 6).
    midi_pending: Option<midi_drop::Pending>,
    rack_key: u64,
    /// The content key computed once for this pump tick (hashing the clips,
    /// the instruments and the samples isn't free): `sync_tracks` and the
    /// song snapshot share it. `None` outside a pump tick.
    pump_key: Option<u64>,
    sent_master: Option<f32>,
    /// XP3: whether the engine has Main bypassed (the NES side).
    sent_main_bypass: Option<bool>,
    /// The main window's handle (Windows): the warning dialog's parent.
    hwnd: Option<isize>,
    /// Profile conflicts already in the document (they don't ask again).
    conflicts_seen: Vec<track_ui::Conflict>,
    song_key: u64,
    song_version: u64,
    /// T49b, live playback through our 6502 engine: what the engine's player
    /// was last sent (the console must be built for exactly that), the
    /// console built for it last, and the worker building one.
    live_sent: LiveInputs,
    live_built: Option<LiveInputs>,
    live_job: Option<(LiveInputs, LiveJob)>,
    filter: FilterMode,
    /// The user picked the filter (F7 or `CARTWAVE_FILTER`); it no longer
    /// follows the chip.
    filter_manual: bool,
    /// The Studio | NES side the project was saved on (format 13). Kept
    /// across Open and Save; SN1's switch plays it (until then the editor
    /// plays the NES side, as before).
    side: parts::Side,
    /// What `Signals::nes` was worked out from: the check, the side and the
    /// target (SN4 job 2).
    nes_key: Option<(usize, parts::Side, Target)>,
    /// Listen to my original (SN5): the track (by id) whose kept original
    /// plays instead of its fixed notes, until the transport stops.
    listening: Option<u32>,
    /// Listen in the fix list (SN4): the row and the choice whose fix plays
    /// on the NES side, looped over the row's bars, until Stop; the song
    /// itself never changes. With the copy of the song it plays.
    fix_listen: Option<(fixes::Row, fixes::Choice, Option<std::sync::Arc<state::Arrangement>>)>,
    /// The open file was saved by an older format (d-2026-12-07c-13): its
    /// next Save asks for Save As first, so the original stays openable in
    /// the older Cartwave. Cleared by a save.
    older_format: bool,
    /// The format version of the file at `file_path` (`None`: no file yet):
    /// a Save that would raise it (a device added to a format 13 song) asks
    /// the same question (`file::save_upgrades`, d-2026-12-07c-13).
    file_version: Option<u32>,
    /// The new-project screen is open on the app's first start: Cancel then
    /// opens an empty NES project (spec §1).
    first_start: bool,
    /// The last note-on counts seen: per console channel, and per studio
    /// track id.
    note_ons: [u32; 8],
    studio_note_ons: Vec<(u32, u32)>,
    /// Buffers the meter tick reuses (Batch 4c §2: no allocation per frame).
    meters_next: state::Meters,
    tick_levels: Vec<f32>,
    tick_fire: Vec<bool>,
    /// What `tracks::sync_ctls` last sent, per rack control.
    ctls_sent: Vec<Option<tracks::CtlSent>>,
    /// When each lane's last note-on becomes audible (lights wait for it).
    light_due: [Option<Instant>; 8],
    last_audio_stats: Option<Instant>,
    /// Stream generation last seen, and a temporary "now playing on" notice.
    audio_generation: u32,
    device_notice: Option<(Instant, String)>,
    tests: testing::Tests,
    /// Playhead clock source counts for the F3 overlay: (audio, local) frames
    /// in the current second, and when that second started.
    clock_counts: (u32, u32, Instant),
    /// Global undo (arrangement + piano roll + tempo + lane parameters).
    history: History,
    /// Mouse gestures in progress (a drag is one undo step).
    gesture_depth: u32,
    /// Notes copied in the piano roll (starts relative to the first note).
    clipboard: Vec<Note>,
    recovery: Option<Recovery>,
    /// This session's hold on the data folder's recovery (FX5): while it is
    /// held, another Cartwave started on the same folder knows this one is
    /// running, not crashed.
    session_lock: Option<file::SessionLock>,
    last_autosave: Instant,
    /// The song's structure at the last tick ([`structure_key`]): a change
    /// autosaves at once (BA22).
    structure: u64,
    /// What the recovery note last said: `Some(true)` unsaved work.
    noted_unsaved: Option<bool>,
    /// Why the restore offer shown at launch was made (kept if the app
    /// closes before it is answered).
    recovery_why: Option<file::LastSession>,
    /// Compares the extras and the shown lanes, as `saved` does (the lanes
    /// are in the file, outside undo and the extras).
    autosave: autosave::Autosave<(Extras, std::collections::BTreeMap<automation::AutoOwner, Vec<String>>)>,
    status_until: Option<Instant>,
    /// Loop end to restore when "loop this clip" is switched off.
    loop_end_saved: f64,
    /// Song loop start to restore when "loop this clip" is switched off.
    loop_start_saved: f64,
    /// The engine is looping over the open clip.
    clip_looping: bool,
    /// When the CPU / kHz pills were last refreshed.
    last_load: Option<Instant>,
    /// A browser audition note to send once the song carrying the audition
    /// instrument is on its way: (lane, pitch).
    pending_audition: Option<(usize, u8)>,
    /// The lane the current audition plays on.
    audition_lane: Option<usize>,
    /// A running export: its progress / cancel flags and worker thread.
    export_job: Option<ExportJob>,
    /// The text field being edited (F-03: shortcuts don't fire while typing).
    text_edit: Option<Entity>,
    /// The Draw Mode key while it is held.
    draw_hold: draw_hold::DrawHold,
    /// The editor that last had the mouse: Edit-menu commands act on it.
    editor: Ctx,
    /// F18 (MS9): the last click in a lane came while the Detail View was
    /// open, so it stays open on the insert marker's track (Esc or a new
    /// project closes it).
    detail_on_insert: bool,
    /// MS10: the last click in a lane lights the insert marker's track's
    /// header (`lit_track`; Esc or a new project puts it out).
    lane_clicked: bool,
    /// The document and extras as last saved / opened / created (F-01).
    saved: saved::Saved,
    /// The window is closing (the user already answered the save prompt).
    quitting: bool,
    /// Cartwave's own save question, while it waits (LX10).
    save_q: save_question::Pending<save_question::Again>,
    /// The window title last set.
    title: String,
    /// settings.json (the `settings` signal mirrors it).
    settings: file::Settings,
    #[cfg(feature = "menus")]
    menus: Option<menus::NativeMenus>,
    menus_tried: bool,
    /// WN-07 (FX5): the window's last place as the system reported it, the
    /// moment its size or place first differed from the settings' (saved
    /// once it has held still), and whether the first window was checked.
    window_place_seen: Option<file::WindowPlace>,
    window_geometry_since: Option<Instant>,
    window_checked: bool,
    /// When the audio settings last changed (its gap is read a moment later).
    audio_switch: Option<Instant>,
    /// Clips copied in the arrangement (A9; notes have `clipboard`).
    clip_board: Option<state::ClipBoard>,
    /// Earlier arrangement zooms, for X (R31).
    zoom_back: Vec<Viewport>,
    /// H (AR-24): the row heights it set, and those before, for H again.
    rows_back: Option<(Vec<f32>, Vec<f32>)>,
    /// The tracks (ids) resized by hand since the project opened: a short
    /// window's fit leaves them at the height they were given (MS11).
    rows_kept: Vec<u32>,
    /// MS13: whether a short window's rows fit to the panel open or closed;
    /// a change waits a double-click's time (`state::PanelFit`).
    panel_fit: state::PanelFit,
    /// MS13: the pointer is where the bottom panel comes when it opens.
    pointer_under_panel: bool,
    /// Where playback last stopped (Shift+Space continues there, R137).
    stop_point: f64,
    /// The rename field's text as typed.
    rename_text: String,
    /// Where a preset's context menu opened (its rename field goes there).
    preset_rename_at: (f32, f32),
    /// The window's scale factor and logical size, as of the last tick.
    scale: f32,
    window_logical: (f32, f32),
    /// The colours a colour-grid hover preview replaced.
    /// The Colour grid's hover preview (nothing commits while it shows).
    colour_preview: edit::ColourPreview,
    /// A brief audition (arrow keys in the browser) ends then.
    audition_until: Option<Instant>,
    /// When MEM was last read.
    last_mem: Option<Instant>,
    /// TAP tempo: the current tap sequence, and the undo step count right
    /// after its first commit (later taps amend that step).
    tap: tap::TapTempo,
    tap_step: Option<(usize, usize)>,
    /// ◀ ▶ (§6.2): the track and the undo position of the last step, so a run
    /// of steps folds into one undo step.
    preset_step: Option<(usize, (usize, usize))>,
    /// Shift+Tab back to the Clip view: the clip the Device view replaced.
    detail_clip: Option<u32>,
    /// The `CARTWAVE_AUTO_STEP` hook: when it started, steps made.
    auto_steps: Option<(Instant, u32)>,
    /// The `CARTWAVE_AUTO_OVERRIDE` hook (Batch 5's audio gate): when it
    /// started, toggles made.
    auto_over: Option<(Instant, u32)>,
    /// Where the BPM or METER field opens (window logical x, y, width).
    bpm_rename_at: (f32, f32, f32),
    /// The track gains the engine has (it starts at unity).
    sent_gains: [f32; 8],
    /// The checker, frame by frame (`sync_checker`).
    checker: checker::adapter::Live,
    /// The ROM's CPU measure on a worker (RB1): its over-budget mark joins
    /// the live check, so the fix list and the banner count it.
    rom_cpu: rom_cpu::Watch,
    /// Buffer underruns seen so far and when the count last rose (the
    /// status bar's dropout problem).
    underruns_seen: (u64, Option<Instant>),
    /// Batch 5: touch recordings in progress (per envelope: the last tick
    /// written this gesture).
    auto_rec: std::collections::HashMap<automation::AutoKey, u32>,
    /// `CARTWAVE_STATE_OUT`: the snapshot file for tests (`state_out`).
    state_out: Option<state_out::Writer>,
}

/// A dropout problem clears after this long without another underrun.
const DROPOUT_HOLD: Duration = Duration::from_secs(10);

pub enum AppEvent {
    /// Animation pump timer.
    Tick,
    TogglePlay,
    Stop,
    ToggleRecord,
    SetBpm(f32),
    SetPlayhead(f64),
    SetDial(usize, f32),
    /// A studio voice control of the selected track (Batch 4b §5).
    SetUnison(views::dial::UniField, u8),
    /// TAP tempo (the TAP key, or its shortcut).
    Tap,
    /// A TAP at a given time, as the tap's clock reads it (tests feed exact
    /// taps; `Tap` is this at the time it arrives).
    TapAt(Instant),
    /// Double-click on the display's BPM: type a tempo in a field at
    /// (x, y, width), window logical px.
    EditBpm(f32, f32, f32),
    /// A click on the display's METER: type a time signature (MT5).
    EditMeter(f32, f32, f32),
    /// A track's volume fader: lane, 0..1 of the fader's travel.
    SetLaneVolume(usize, f32),
    /// A track's pan, −50 … 50 (polish 2 §3: saved; heard on studio tracks from Batch 4b).
    SetLanePan(usize, i8),
    /// An edit of a track's or Main's device chain (DC1): one undo step.
    Device(devices::events::DeviceEvent),
    /// The status bar's hover-help line (empty: none).
    HoverHelp(String),
    /// A view the pointer left clears its own help line, unless the next
    /// view has put up its own already (vizia sends the new view's move
    /// before the old view's leave).
    HoverHelpEnd(String),
    /// The Studio | NES switch (spec §2, SN1): play this side.
    SetSide(parts::Side),
    /// The status bar's warning icon was clicked (window logical x, y).
    ShowProblems(f32, f32),
    /// The status bar's message was clicked: the whole text.
    ShowMessage(f32, f32),
    /// A track's row height, logical px (polish 2 §4); clamped to its steps.
    SetLaneHeight(usize, f32),
    /// The spectrum's style (its right-click menu; remembered in settings.json).
    SetSpectrumStyle(views::chrome::SpectrumStyle),
    /// The browser's Preview key: audition presets on select (remembered).
    TogglePreviewOnSelect,
    /// Audition a preset for a moment (selected with the arrow keys).
    AuditionBrief(usize),
    /// Hovering a colour grid cell previews it (`None`: put the colours back).
    ColourPreview(Option<MenuAction>),
    /// Project Settings: the project's bit depth (16 / 24).
    SetBitDepth(u16),
    /// Project Settings: the project's sample rate (44 100 / 48 000).
    SetProjectRate(u32),
    /// The capsule's loop light: loop the song at its loop end, or play on.
    ToggleLoop,
    /// The split handle above the piano roll: lane viewport height.
    SetPianoPaneHeight(f32),
    /// Scroll the lanes vertically by this many logical px.
    ScrollLanes(f32),
    /// The song loop (ticks). The ruler's loop brace sends this while dragged.
    SetLoop(f64, f64),
    /// Open / close a context menu, or run one of its commands (also bound
    /// to the usual DAW shortcuts).
    CloseMenu,
    Menu(MenuAction),
    ToggleStats,
    ToggleStress,
    CycleFrameCap,
    RenameSelected(String),
    ToggleMute(usize),
    ToggleSolo(usize),
    CycleFilter,
    /// Open a clip in the piano roll / close it.
    OpenPiano(u32),
    ClosePiano,
    CyclePianoGrid,
    TogglePianoFollow,
    ToggleLoopClip,
    /// Audition while stopped (`None` releases).
    Preview { lane: usize, note: Option<(u8, Option<u8>)> },
    /// A mouse gesture started / ended (one undo step per gesture).
    GestureBegin,
    GestureEnd,
    /// A discrete edit finished: record an undo step.
    Commit,
    Undo,
    Redo,
    /// A new project of the new-project screen's last choice, at once (asks
    /// to save first).
    NewProject,
    /// File ▸ New (Studio | NES spec §1, SN2): asks to save, then opens the
    /// new-project screen ("What's it for?") on the last choice.
    NewProjectScreen,
    /// The new-project screen's buttons: Create (Enter), Cancel (Esc),
    /// Start from a MIDI file…, Open an example song.
    NewProjectCreate,
    NewProjectCancel,
    NewProjectMidi,
    NewProjectExample,
    /// Start from a MIDI file, once the file is picked (`NewProjectMidi`'s
    /// file dialog sends it; tests send it with a file of their own).
    NewProjectFromMidi(std::path::PathBuf),
    /// The app's first start (no settings file yet): the new-project screen
    /// opens, unless a project was opened at start (`app` sends it).
    FirstStart,
    /// Save to the current path (Ctrl+S); asks for one if there is none.
    SaveProject,
    /// Save under a new name: native save dialog (Ctrl+Shift+S).
    SaveProjectAs,
    /// Native open dialog (Ctrl+O).
    OpenProject,
    SetFilePath(String),
    CopyNotes { cut: bool },
    PasteNotes,
    RecoverAccept,
    RecoverDiscard,
    /// An answer to Cartwave's own save question (LX10).
    SaveQuestion(save_question::Answer),
    /// The voice table (screen 6): a Studio only row's menu, at its button
    /// (row, window logical px), Import, and Cancel.
    VoiceMenu(usize, f32, f32),
    VoiceImport,
    VoiceCancel,
    /// Draw on an instrument macro: lane, macro (0 volume, 1 arpeggio,
    /// 2 pitch, 3 duty), step, value. Undo groups a whole drag.
    EditMacro { inst: instruments::InstId, which: usize, step: usize, value: i8 },
    /// Set the lane instrument's vibrato: 0 depth (cents), 1 period
    /// (frames), 2 delay (frames). Undo groups a whole drag.
    EditVibrato { inst: instruments::InstId, which: usize, value: u8 },
    /// Move (or remove: `None`) a macro's loop point (`release: false`) or
    /// release point (`true`). Undo groups a whole drag.
    EditMacroPoint { inst: instruments::InstId, which: usize, release: bool, at: Option<u8> },
    /// File > New from MIDI File…: a .mid file becomes a new song (`voices`).
    NewFromMidi,
    /// Render the song to a WAV file (Ctrl+Shift+R).
    ExportWav,
    /// Export dialog: a choice, a lane's stem group, start, cancel, close.
    ExportPick(views::export_dialog::Pick),
    ExportGroup(usize),
    ExportGo,
    ExportCancel,
    ExportClose,
    /// Show me / File details…: the export dialog closes (its choices kept)
    /// and the checker's report opens.
    ExportShowMe,
    /// The status line's Show me (SN4): the export dialog closes (its
    /// choices kept) and the fix list opens.
    ExportShowFixes,
    /// The checker's report panel (T58): open, close, go to a finding's place. `ReportFit`
    /// has no button any more (Fit is retired, d-2026-12-08-20); tests still use it as
    /// the checker's own fix.
    ReportOpen,
    ReportClose,
    ReportJump(usize),
    ReportFit(Option<usize>),
    /// The fix list (Studio | NES spec §4, SN4): open, close, pick a row's
    /// choice, Listen (again: Stop), Apply a row, Apply all.
    FixOpen,
    /// The list, scrolled to this row (a click on an amber tag or a ringed
    /// badge on the NES side; SN4 job 2).
    FixOpenAt(fixes::Key),
    FixClose,
    FixChoose(fixes::Key, fixes::Choice),
    FixListen(fixes::Key),
    FixApply(fixes::Key),
    FixApplyAll,
    /// Native open dialog for a WAV file, converted into a DPCM sample.
    /// Arrangement (false) or Mixer (true), in place (Batch 4b §7).
    ShowMixer(bool),
    /// File ▸ Import ▸ MIDI File…: the parts as new tracks (Batch 4b §6).
    ImportMidiTracks,
    /// What File ▸ Import ▸ MIDI File… does once a file is picked: its parts
    /// as new tracks after the last one, at the insert marker's bar (no
    /// chooser: tests call this with a path).
    ImportMidiFile(std::path::PathBuf),
    ImportAudio,
    RemoveSample(usize),
    /// Hear a user DPCM sample (`None` releases it).
    PreviewSample(Option<usize>),
    /// Show / hide the browser sidebar.
    ToggleBrowser,
    /// Highlight a preset in the browser.
    BrowserSelect(Option<usize>),
    /// Hear a preset (`None` releases it).
    Audition(Option<usize>),
    /// Load a preset onto a lane (`None`: the selected lane, or the first that fits).
    AssignPreset { lane: Option<usize>, preset: usize },
    /// A preset dropped on empty space: a new track with it (§5.3).
    PresetNewTrack(usize),
    /// A clip from the browser's Clips folder: onto a track at a tick (the
    /// insert marker if `None`), or (no track) a new track.
    InsertPhrase { phrase: usize, lane: Option<usize>, tick: Option<u32> },
    /// A DPCM sample from the browser onto a DPCM Sampler track (`None`: a new one).
    AssignSample { slot: usize, lane: Option<usize> },
    /// A click on a track header (§3.1): its Device view (as clicking a
    /// track's title bar in the reference); Shift+Tab goes back to the clip.
    ShowDevice,
    /// The browser's sidebar entry (remembered in settings.json).
    BrowserSection(String),
    /// The device's ◀ ▶: the previous / next preset in the current one's folder.
    StepPreset(i32),
    /// The device's preset field: open the picker under it (window logical x, y, width).
    OpenPicker(f32, f32, f32),
    ClosePicker,
    /// The picker's Show in Browser: open the browser at this preset.
    ShowInBrowser(Option<usize>),
    /// The picker's Save Preset As…: the instrument as a user preset.
    SavePresetAs,
    /// Set an instrument's arpeggio speed (frames per step). Undo groups a drag.
    EditArpSpeed { inst: instruments::InstId, value: u8 },
    /// A preset dropped on a clip: it becomes the clip's own instrument.
    AssignPresetToClip { clip: u32, preset: usize },
    /// The selected clips get their own copy of the instrument they play.
    MakeInstrumentUnique,
    /// The selected clips go back to their lane's default instrument.
    UseLaneInstrument,
    /// Save the instrument the inspector shows as a user preset.
    SaveUserPreset,
    /// Load a whole channel layout (chip + every lane's instrument).
    ApplyLayout(usize),
    /// A native menu item.
    MenuCmd(menus::Cmd),
    /// Input on the in-window menu bar (Linux).
    MenuBar(views::menubar::Input),
    /// A keyboard action (keys and menu items run the same code).
    Run(Action),
    /// A key pressed in a dialog (views::dialog::Keys): its action in the dialog context.
    DialogAction(Action),
    OpenModal(Modal),
    CloseModal,
    SetSetting(Set),
    /// Project Settings: the hardware target (no question first: spec §2).
    SetProfile(Target),
    SetFilter(FilterPick),
    /// An editor got the mouse (Edit-menu commands act on it).
    EditorFocus(Ctx),
    /// Clear Open Recent / open entry n.
    OpenRecent(usize),
    /// A right-click (Batch 3): where, at (x, y) window logical px.
    ContextMenu(edit::MenuSite, f32, f32),
    /// Open a context submenu next to its row.
    OpenSub(SubMenu, f32, f32),
    /// The rename field: typed text, Enter / Tab (true: next track), Esc.
    RenameText(String),
    RenameCommit(bool),
    RenameSubmit(edit::RenameTarget, String),
    RenameCancel,
    OpenRename(edit::RenameTarget),
    /// A track header was clicked (T1): Shift ranges, Ctrl / Cmd adds.
    SelectTrack(usize, edit::TrackPick),
    /// A header dragged to another place (T4): from, to.
    MoveTrack(usize, usize),
    /// The Main track's fader (dB).
    SetMasterDb(f32),
    /// A click on PEAK: reset it.
    ResetPeak,
    /// A track's held peak and clip mark (a click on either; Batch 4b G8).
    ResetTrackPeak(usize),
    /// The insert marker (A1): tick, track.
    SetInsert(u32, usize),
    CloseGuide,
    /// A short message in the notice capsule.
    Status(String),
    /// Say a track's volume (`false`) or pan (`true`) on the status bar,
    /// after the wheel or a drag changed it (AR-05). Sent after the set
    /// event, so it says the value as applied (clamped). The lane
    /// `views::chrome::MAIN` is the Main track.
    SayValue(usize, bool),
    /// The keyboard goes to the window (PR-61). An event, not a direct
    /// call: the toolkit has already queued the focused button's own
    /// key-press handling, which takes the focus back; this runs after it.
    FocusWindow,
}

/// An edit command for the piano roll view, broadcast from the root (the
/// Edit menu while the piano roll is the active editor).
pub struct PianoCmd(pub Action);

impl Model for AppState {
    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|e, _| match e {
            AppEvent::Tick => self.tick(cx),
            AppEvent::TogglePlay => {
                let t = self.s.transport.get_untracked();
                if t.playing {
                    // Stop: remember the stop point (Shift+Space continues
                    // there, R137); the playhead goes back to the insert
                    // marker, where Space starts next time.
                    self.send(Command::Stop);
                    self.stop_point = t.playhead_ticks;
                    let at = self.s.arrangement.with_untracked(|a| a.insert.0) as f64;
                    self.send(Command::Seek(at));
                    self.s.transport.update(|t| {
                        t.playing = false;
                        t.playhead_ticks = at;
                    });
                } else {
                    // Start from the insert marker (where the playhead sits
                    // while stopped).
                    self.send(Command::Seek(t.playhead_ticks));
                    self.send(Command::Play);
                    self.s.transport.update(|t| t.playing = true);
                }
            }
            AppEvent::Stop => {
                let was_playing = self.s.transport.with_untracked(|t| t.playing);
                if was_playing {
                    self.stop_point = self.s.transport.with_untracked(|t| t.playhead_ticks);
                } else {
                    self.s.arrangement.update(|a| a.insert.0 = 0);
                }
                self.send(Command::Stop);
                if !was_playing {
                    self.send(Command::Seek(0.0));
                }
                self.s.transport.update(|t| {
                    if !t.playing {
                        t.playhead_ticks = 0.0;
                    }
                    t.playing = false;
                });
            }
            AppEvent::ToggleRecord => self
                .s
                .transport
                .update(|t| t.record_armed = !t.record_armed),
            AppEvent::SetBpm(b) => {
                let b = b.clamp(Transport::MIN_BPM, Transport::MAX_BPM);
                self.send(Command::Bpm(b as f64));
                self.s.transport.update(|t| t.bpm = b);
                self.auto_touch(automation::AutoOwner::Main, tempo::ID, b);
            }
            AppEvent::SetPlayhead(p) => {
                let p = p.max(0.0);
                self.send(Command::Seek(p));
                // While stopped the playhead is the insert marker.
                if !self.s.transport.with_untracked(|t| t.playing) {
                    self.s.arrangement.update(|a| a.insert.0 = p as u32);
                }
                self.s.transport.update(|t| t.playhead_ticks = p);
            }
            AppEvent::Tap => self.tap_at(Instant::now()),
            AppEvent::TapAt(now) => self.tap_at(*now),
            AppEvent::EditBpm(x, y, w) => {
                self.bpm_rename_at = (*x, *y, *w);
                self.open_rename(edit::RenameTarget::Bpm);
            }
            AppEvent::EditMeter(x, y, w) => {
                self.bpm_rename_at = (*x, *y, *w);
                self.open_rename(edit::RenameTarget::Meter);
            }
            AppEvent::SetLaneVolume(lane, db) => {
                // Polish 2 §3: the track volume in dB (a post-chip gain; the
                // engine hears it from `sync_gains`). Undo groups a drag.
                let db = if *db == f32::NEG_INFINITY { *db } else { db.clamp(state::VOL_DB_MIN_TYPED, state::VOL_DB_MAX) };
                // Every track's fader works (spec §2; on a console track the
                // checker marks it, K-08, and the export plays at 0 dB).
                if self.s.arrangement.with_untracked(|a| a.lanes.get(*lane).is_some_and(|l| l.vol_db != db)) {
                    self.s.arrangement.update(|a| a.lanes[*lane].vol_db = db);
                    self.sync_gains();
                    self.auto_touch_track(TrackIx(*lane), "track.gain", if db.is_finite() { db } else { automation::DB_FLOOR });
                }
            }
            AppEvent::SetLanePan(lane, pan) => {
                let pan = (*pan).clamp(-state::PAN_MAX, state::PAN_MAX);
                // Pan works on every track: off centre is a studio feature
                // (K-08), so a track with a channel plays as a studio track.
                if self.s.arrangement.with_untracked(|a| a.lanes.get(*lane).is_some_and(|l| l.pan != pan)) {
                    self.s.arrangement.update(|a| a.lanes[*lane].pan = pan);
                    self.auto_touch_track(TrackIx(*lane), "track.pan", pan as f32);
                }
            }
            AppEvent::Device(e) => {
                let mut changed = false;
                self.s.arrangement.update(|a| changed = devices::events::apply(a, e));
                if changed {
                    self.commit();
                }
            }
            AppEvent::ShowProblems(x, y) => self.open_context_menu(edit::MenuSite::Problems, *x, *y),
            AppEvent::ShowMessage(x, y) => {
                // Keep the message up while it's being read.
                self.status_until = Some(Instant::now() + Duration::from_secs(REPORT_SECS));
                self.open_context_menu(edit::MenuSite::Message, *x, *y)
            }
            AppEvent::SetSide(side) => self.set_side(*side),
            AppEvent::HoverHelpEnd(t) => {
                if self.s.hover_help.with_untracked(|h| h == t) {
                    if dev::enabled() {
                        eprintln!("dev: hover-help cleared");
                    }
                    self.s.hover_help.set(String::new());
                }
            }
            AppEvent::HoverHelp(t) => {
                if self.s.hover_help.with_untracked(|h| h != t) {
                    if dev::enabled() {
                        // Not "dev: help …": the scenario tools read those lines as shown help.
                        if t.is_empty() {
                            eprintln!("dev: hover-help cleared");
                        } else {
                            eprintln!("dev: help {t}");
                        }
                    }
                    self.s.hover_help.set(t.clone());
                }
            }
            AppEvent::SetLaneHeight(lane, h) => {
                let h = state::clamp_row_h(*h);
                if let Some(id) = self.s.arrangement.with_untracked(|a| a.lanes.get(*lane).filter(|l| l.height != h || l.fit_from.is_some()).map(|l| l.id)) {
                    // Resized by hand: a short window's fit leaves it (MS11).
                    if !self.rows_kept.contains(&id) {
                        self.rows_kept.push(id);
                    }
                    self.s.arrangement.update(|a| {
                        a.lanes[*lane].height = h;
                        a.lanes[*lane].fit_from = None;
                    });
                    if dev::enabled() {
                        eprintln!("dev: row height {lane} {h}");
                    }
                }
            }
            AppEvent::SetSpectrumStyle(st) => {
                self.settings.spectrum_style = st.key().into();
                self.save_settings();
                if dev::enabled() {
                    eprintln!("dev: spectrum style {}", st.key());
                }
            }
            AppEvent::TogglePreviewOnSelect => {
                let on = !self.settings.preview_on_select;
                self.settings.preview_on_select = on;
                self.save_settings();
            }
            AppEvent::SetBitDepth(b) => {
                self.s.project_format.update(|f| f.1 = *b);
                self.update_dirty();
                self.log_format();
            }
            AppEvent::SetProjectRate(r) => {
                self.s.project_format.update(|f| f.0 = *r);
                self.update_dirty();
                self.log_format();
            }
            AppEvent::SetUnison(f, v) => {
                let lane = self.s.lane_sel.get_untracked();
                // Any track (spec §2): on a track with a channel, Unison or
                // Drift is a studio feature: it plays as a studio track (K-06).
                self.s.arrangement.update(|a| {
                    if let Some(l) = a.lanes.get_mut(lane) {
                        let mut u = l.unison;
                        match f {
                            views::dial::UniField::Voices => u.voices = *v,
                            views::dial::UniField::Detune => u.detune = *v,
                            views::dial::UniField::Drift => u.drift = *v,
                        }
                        l.unison = u.clamped();
                    }
                });
                let id = match f {
                    views::dial::UniField::Voices => "voice.unison",
                    views::dial::UniField::Detune => "voice.detune",
                    views::dial::UniField::Drift => "voice.drift",
                };
                self.auto_touch_track(TrackIx(lane), id, *v as f32);
                if self.gesture_depth == 0 {
                    self.commit();
                }
            }
            AppEvent::SetDial(i, v) => {
                let lane = self.s.lane_sel.get_untracked();
                // A locked dial is inert (the view ignores input too).
                if self.s.dial_state.with_untracked(|d| d.get(*i).is_some_and(|d| d.locked.is_none())) {
                    self.set_param(TrackIx(lane), *i, *v);
                }
            }
            AppEvent::EditMacro { inst, which, step, value } => {
                let mut changed = false;
                self.s.arrangement.update(|a| {
                    if let Some(i) = a.instruments.get_mut(*inst) {
                        let q = match which {
                            0 => &mut i.inst.volume,
                            1 => &mut i.inst.arp,
                            2 => &mut i.inst.pitch,
                            _ => &mut i.inst.duty,
                        };
                        // Drawing on an unused macro starts one: 16 neutral steps.
                        if q.len == 0 {
                            let neutral = views::device::NEUTRAL[*which.min(&3)];
                            *q = chip::instrument::Seq::new(&[neutral; views::device::NEW_SEQ_LEN], chip::instrument::NONE, chip::instrument::NONE);
                            i.edited = true;
                            changed = true;
                        }
                        if *step < q.len as usize && q.data[*step] != *value {
                            q.data[*step] = *value;
                            i.edited = true;
                            changed = true;
                        }
                    }
                });
                if changed {
                    self.auto_touch_macro(*inst, *which);
                }
            }
            AppEvent::EditMacroPoint { inst, which, release, at } => {
                let mut changed = false;
                self.s.arrangement.update(|a| {
                    if let Some(i) = a.instruments.get_mut(*inst) {
                        let q = match which {
                            0 => &mut i.inst.volume,
                            1 => &mut i.inst.arp,
                            2 => &mut i.inst.pitch,
                            _ => &mut i.inst.duty,
                        };
                        let v = at.filter(|s| *s < q.len).unwrap_or(chip::instrument::NONE);
                        let slot = if *release { &mut q.release_at } else { &mut q.loop_at };
                        if *slot != v {
                            *slot = v;
                            i.edited = true;
                            changed = true;
                        }
                    }
                });
                if changed {
                    self.auto_touch_macro(*inst, *which);
                }
            }
            AppEvent::EditVibrato { inst, which, value } => {
                let mut changed = false;
                self.s.arrangement.update(|a| {
                    if let Some(i) = a.instruments.get_mut(*inst) {
                        let v = &mut i.inst.vibrato;
                        let f = match which {
                            0 => &mut v.depth,
                            1 => &mut v.period,
                            _ => &mut v.delay,
                        };
                        if *f != *value {
                            *f = *value;
                            i.edited = true;
                            changed = true;
                        }
                    }
                });
                // The envelope drives the depth (cents, as the knob); the
                // rate and the delay are heard whether it plays or not.
                if changed && *which == 0 {
                    if let Some(lane) = self.device_lane(*inst) {
                        // A drag is one touch; a double-click's reset is
                        // outside any gesture, a touch of its own.
                        if self.gesture_depth > 0 {
                            self.auto_touch_track(lane, "macro.vibrato", *value as f32);
                        } else {
                            self.auto_touch_typed(lane, "macro.vibrato", *value as f32);
                        }
                    }
                }
            }
            AppEvent::ToggleBrowser => {
                self.s.browser_open.update(|o| *o = !*o);
                self.settings.browser_open = self.s.browser_open.get_untracked();
                self.save_settings();
            }
            AppEvent::BrowserSelect(p) => self.s.browser_sel.set(*p),
            AppEvent::Audition(p) => self.audition(*p),
            AppEvent::AuditionBrief(p) => {
                self.audition(Some(*p));
                self.audition_until = self.audition_lane.map(|_| Instant::now() + AUDITION_BRIEF);
            }
            AppEvent::AssignPreset { lane, preset } => self.assign_preset(cx, *lane, *preset),
            AppEvent::PresetNewTrack(p) => self.preset_new_track(cx, *p),
            AppEvent::InsertPhrase { phrase, lane, tick } => self.insert_phrase(*phrase, *lane, *tick),
            AppEvent::AssignSample { slot, lane } => self.assign_sample(*slot, *lane),
            AppEvent::StepPreset(d) => self.step_preset(cx, *d),
            AppEvent::ShowDevice => {
                if self.s.piano_open.get_untracked() {
                    self.detail_clip = self.s.piano.with_untracked(|p| p.clip);
                    self.close_piano();
                }
            }
            AppEvent::BrowserSection(k) => {
                if self.settings.browser_section != *k {
                    self.settings.browser_section = k.clone();
                    self.save_settings();
                }
            }
            AppEvent::OpenPicker(x, y, w) => {
                // Under the field, or above it when the window has no room below.
                let h = views::picker::HEIGHT;
                let win = self.window_logical;
                let top = if *y + h > win.1 - 8.0 { (*y - 30.0 - h).max(8.0) } else { *y };
                let left = x.min(win.0 - views::picker::WIDTH - 8.0).max(8.0);
                self.s.picker.set(Some((left, top, *w)));
            }
            AppEvent::ClosePicker => self.s.picker.set(None),
            AppEvent::ShowInBrowser(p) => {
                self.s.picker.set(None);
                if !self.s.browser_open.get_untracked() {
                    self.s.browser_open.set(true);
                    self.settings.browser_open = true;
                    self.save_settings();
                }
                self.s.browser_sel.set(*p);
                self.s.browser_reveal.set(*p);
                if dev::enabled() {
                    eprintln!("dev: show in browser {p:?}");
                }
            }
            AppEvent::SavePresetAs => {
                self.s.picker.set(None);
                self.save_user_preset();
            }
            AppEvent::EditArpSpeed { inst, value } => {
                self.s.arrangement.update(|a| {
                    if let Some(i) = a.instruments.get_mut(*inst) {
                        let v = (*value).clamp(1, chip::instrument::ARP_SPEED_MAX);
                        if i.inst.arp_speed.max(1) != v {
                            i.inst.arp_speed = v;
                            i.edited = true;
                        }
                    }
                });
            }
            AppEvent::AssignPresetToClip { clip, preset } => self.assign_preset_to_clip(*clip, *preset),
            AppEvent::MakeInstrumentUnique => self.make_instrument_unique(),
            AppEvent::UseLaneInstrument => self.use_lane_instrument(),
            AppEvent::SaveUserPreset => self.save_user_preset(),
            AppEvent::ApplyLayout(i) => self.apply_layout(cx, *i),
            AppEvent::MenuCmd(c) => self.run_menu_cmd(cx, *c),
            AppEvent::MenuBar(i) => self.menubar_input(cx, *i),
            AppEvent::Run(a) => {
                self.run_action(cx, *a, true);
            }
            // A key in a dialog (views::dialog::Keys), as the key handler below would run it.
            AppEvent::DialogAction(a) => {
                self.run_action(cx, *a, false);
            }
            AppEvent::OpenModal(m) => self.open_modal(*m),
            AppEvent::CloseModal => {
                if self.new_project_choice().is_some() {
                    self.close_new_project(false);
                } else {
                    self.s.modal.set(None);
                }
            }
            AppEvent::SetSetting(v) => self.set_setting(cx, v.clone()),
            AppEvent::SetProfile(chip) => self.set_profile(cx, *chip),
            AppEvent::SetFilter(p) => self.set_filter(p.0),
            AppEvent::EditorFocus(c) => self.editor = *c,
            AppEvent::OpenRecent(i) => self.open_recent(cx, *i),
            AppEvent::ToggleMute(i) => {
                if let Some(id) = self.s.arrangement.with_untracked(|a| a.lanes.get(*i).map(|l| l.id)) {
                    self.s.mute.update(|m| m.toggle(id));
                    self.sync_tracks();
                }
            }
            AppEvent::ToggleSolo(i) => {
                // Exclusive solo; Ctrl / Cmd-click adds or removes (R143, T5).
                let add = crate::input::command(cx.modifiers());
                if let Some(id) = self.s.arrangement.with_untracked(|a| a.lanes.get(*i).map(|l| l.id)) {
                    self.s.solo.update(|m| {
                        if add || m.contains(id) {
                            m.toggle(id);
                        } else {
                            *m = tracks::TrackSet(vec![id]);
                        }
                    });
                    self.sync_tracks();
                }
            }
            AppEvent::CycleFilter => {
                let all = FilterMode::ALL;
                let i = all.iter().position(|m| *m == self.filter).unwrap_or(0);
                self.set_filter(Some(all[(i + 1) % all.len()]));
            }
            AppEvent::SetPianoPaneHeight(h) => {
                self.s.piano_pane_h.set_if_changed(*h);
                self.clamp_lane_scroll();
            }
            AppEvent::SetLoop(start, end) => self.set_song_loop(*start, *end, false),
            AppEvent::CloseMenu => {
                self.restore_colours();
                self.s.menu.set(None);
            }
            AppEvent::ColourPreview(a) => self.preview_colour(*a),
            AppEvent::Menu(action) => {
                if !matches!(action, MenuAction::ClipColor(_) | MenuAction::TrackColor(..)) {
                    self.restore_colours();
                }
                if !matches!(action, MenuAction::Sub(_) | MenuAction::Separator) {
                    self.s.menu.set(None);
                    self.run_menu_action(cx, *action);
                }
            }
            AppEvent::ContextMenu(site, x, y) => self.open_context_menu(*site, *x, *y),
            AppEvent::OpenSub(sub, x, y) => self.open_sub(*sub, *x, *y),
            AppEvent::RenameText(t) => self.rename_text = t.clone(),
            AppEvent::RenameCommit(next) => self.rename_commit(*next),
            AppEvent::RenameSubmit(target, text) => {
                if self.s.rename.with_untracked(|r| r.as_ref().is_some_and(|r| r.target == *target)) {
                    self.rename_text = text.clone();
                    self.rename_commit(false);
                }
            }
            AppEvent::RenameCancel => self.s.rename.set(None),
            AppEvent::OpenRename(t) => self.open_rename(*t),
            AppEvent::SelectTrack(l, pick) => self.select_track(*l, *pick),
            AppEvent::MoveTrack(from, to) => self.move_track(*from, *to),
            AppEvent::SetMasterDb(db) => self.set_master_db(*db),
            AppEvent::ResetPeak => self.s.master_peak.set(0.0),
            AppEvent::ResetTrackPeak(lane) => {
                if let Some(id) = self.s.arrangement.with_untracked(|a| a.lanes.get(*lane).map(|l| l.id)) {
                    self.s.meters.update(|m| {
                        m.reset_held(id);
                        m.unmark_clip(*lane);
                    });
                }
            }
            AppEvent::SetInsert(t, l) => {
                if dev::enabled() {
                    eprintln!("dev: insert marker {t} track {l}");
                }
                // F18 (MS9): a click in a lane keeps the Detail View as it
                // was, now on the clicked track (Live 3.12, 6.9), so nothing
                // moves under the pointer before a double-click's second click.
                let shown = self.s.inspector.get_untracked() || self.s.arrangement.with_untracked(|a| !a.selection.is_empty() || !a.track_sel.is_empty());
                self.detail_on_insert = shown;
                self.lane_clicked = true;
                self.set_insert(*t, *l);
                self.s.arrangement.update(|a| a.track_sel.clear());
            }
            AppEvent::CloseGuide => self.s.guide.set(false),
            AppEvent::Status(m) => self.set_status(m.clone()),
            AppEvent::FocusWindow => cx.focus_with_visibility(false),
            AppEvent::SayValue(lane, pan) => {
                let said = if *lane == views::chrome::MAIN {
                    Some(help_words::volume_now("Main", self.s.master_db.get_untracked()))
                } else {
                    self.s.arrangement.with_untracked(|a| {
                        a.lanes.get(*lane).map(|l| if *pan { help_words::pan_now(&l.name, l.pan) } else { help_words::volume_now(&l.name, l.vol_db) })
                    })
                };
                if let Some(m) = said {
                    self.set_status(m);
                }
            }
            AppEvent::ScrollLanes(dy) => {
                let v = self.s.lane_scroll.get_untracked() + dy;
                self.s.lane_scroll.set_if_changed(v);
                self.clamp_lane_scroll();
                if dev::enabled() {
                    eprintln!("dev: lane scroll {:.0} max {:.0}", self.s.lane_scroll.get_untracked(), self.s.lane_scroll_max.get_untracked());
                }
            }
            AppEvent::ToggleLoop => {
                self.s.loop_on.update(|l| *l = !*l);
                let end = self.s.transport.with_untracked(|t| t.loop_end_ticks);
                self.send(Command::LoopEnd(self.engine_loop_end(end)));
                self.commit();
            }
            AppEvent::ToggleStats => {
                self.s.stats.update(|s| s.visible = !s.visible);
                eprintln!("dev: F3 overlay {}", if self.s.stats.with_untracked(|s| s.visible) { "on" } else { "off" });
            }
            AppEvent::CycleFrameCap => {
                self.cap = self.cap.next();
                self.apply_frame_cap(cx);
            }
            AppEvent::ToggleStress => {
                let on = !self.s.stress.get();
                self.s.stress.set(on);
                eprintln!("dev: F4 stress set {}", if on { "on (200 clips)" } else { "off (demo song)" });
                self.s.arrangement.set(if on {
                    mock::stress_arrangement()
                } else {
                    mock::demo_arrangement()
                });
                // The stress set starts playing, in the engine too: setting
                // only the UI transport showed "playing" while the engine
                // stayed stopped (silent, meters idle, playhead on the local
                // clock; ENGINE-macos.md, bug 3).
                if on && !self.s.transport.with_untracked(|t| t.playing) {
                    let at = self.s.transport.with_untracked(|t| t.playhead_ticks);
                    self.send(Command::Seek(at));
                    self.send(Command::Play);
                    self.s.transport.update(|t| t.playing = true);
                }
            }
            AppEvent::RenameSelected(name) => {
                self.s.arrangement.update(|a| {
                    if let Some(id) = a.selection.first().copied() {
                        if let Some(c) = a.clip_mut(id) {
                            c.name = name.clone();
                        }
                    }
                });
                self.commit();
            }
            AppEvent::OpenPiano(id) => self.open_piano(*id),
            AppEvent::ClosePiano => self.close_piano(),
            AppEvent::CyclePianoGrid => self.s.piano.update(|p| p.grid = p.grid.next()),
            AppEvent::TogglePianoFollow => {
                // Paused by a hand scroll, the switch takes Follow back up
                // (BA16, as Live's greyed Follow switch does); else it flips.
                let paused = self.s.follow_paused.get_untracked() && self.s.piano.with_untracked(|p| p.follow);
                if !paused {
                    self.s.piano.update(|p| p.follow = !p.follow);
                }
                self.s.follow_paused.set_if_changed(false);
            }
            AppEvent::ToggleLoopClip => {
                self.s.piano.update(|p| p.loop_clip = !p.loop_clip);
                self.sync_loop();
            }
            AppEvent::Preview { lane, note } => {
                // No audition during playback (the engine ignores it too).
                let playing = self.s.transport.with_untracked(|t| t.playing);
                if !playing || note.is_none() {
                    // Past the last track the row's number stands for a
                    // channel (as before T14).
                    let Chan(chan) = self.s.arrangement.with_untracked(|a| a.channel_of(TrackIx(*lane))).unwrap_or(Chan(*lane));
                    self.send(Command::Preview { lane: chan as u8, note: *note });
                }
            }
            AppEvent::GestureBegin => {
                self.gesture_depth += 1;
                self.draw_hold.gesture();
            }
            AppEvent::GestureEnd => {
                self.gesture_depth = self.gesture_depth.saturating_sub(1);
                if self.gesture_depth == 0 {
                    // A touch recording ends with its gesture (one undo step).
                    if !self.auto_rec.is_empty() && dev::enabled() {
                        eprintln!("dev: automation recorded {:?}", self.auto_rec.keys().map(|k| &k.1).collect::<Vec<_>>());
                    }
                    self.auto_rec.clear();
                }
                self.commit();
            }
            AppEvent::Commit => self.commit(),
            AppEvent::Undo => self.undo(false),
            AppEvent::Redo => self.undo(true),
            AppEvent::NewProject => {
                if self.ask_save(cx, "starting a new project", save_question::again(AppEvent::NewProject)) == Proceed::Stop {
                    return;
                }
                self.start_new_project(new_project::Choice::of_key(&self.settings.new_project));
            }
            AppEvent::NewProjectScreen => {
                if self.ask_save(cx, "starting a new project", save_question::again(AppEvent::NewProjectScreen)) == Proceed::Stop {
                    return;
                }
                self.open_modal(Modal::NewProject(new_project::Choice::of_key(&self.settings.new_project)));
            }
            AppEvent::NewProjectCreate => {
                if let Some(c) = self.new_project_choice() {
                    self.close_new_project(true);
                    self.start_new_project(c);
                }
            }
            AppEvent::NewProjectCancel => self.close_new_project(false),
            AppEvent::NewProjectMidi => {
                if self.new_project_choice().is_some() {
                    if let Some(path) = self.pick_midi() {
                        cx.emit(AppEvent::NewProjectFromMidi(path));
                    }
                }
            }
            AppEvent::NewProjectFromMidi(path) => {
                if let Some(c) = self.new_project_choice() {
                    self.close_new_project(true);
                    // The chosen console, then the file's parts by the import's
                    // rule (SN3: `new_from_midi`; the save question came first).
                    self.start_new_project(c);
                    self.new_from_midi(path);
                }
            }
            AppEvent::NewProjectExample => {
                if self.new_project_choice().is_some() {
                    self.first_start = false;
                    self.s.modal.set(None);
                    self.load_project(new_project::example());
                    self.s.file_path.set(String::new());
                    self.mark_saved();
                    self.set_status("Opened the example song".into());
                }
            }
            AppEvent::FirstStart => {
                // Not over a file opened at start (a project, MIDI or WAV on the
                // command line, `CARTWAVE_PROJECT`), the restore offer or a dialog.
                let args = std::env::args_os().skip(1).any(|a| std::path::Path::new(&a).is_file());
                let opened = args
                    || crate::dev::var("CARTWAVE_PROJECT").is_some()
                    || !self.s.file_path.get_untracked().is_empty()
                    || self.s.recovery_offer.get_untracked()
                    || self.s.modal.with_untracked(|m| m.is_some());
                if !opened {
                    self.first_start = true;
                    self.open_modal(Modal::NewProject(new_project::Choice::of_key(&self.settings.new_project)));
                }
            }
            AppEvent::SaveProject => {
                self.save_cmd(cx);
            }
            // File > New from MIDI File: a new song of the file's parts
            // (`voices`, SN3), so it asks to save first.
            AppEvent::NewFromMidi => {
                if self.ask_save(cx, "replacing the song with a MIDI file", save_question::again(AppEvent::NewFromMidi)) == Proceed::Stop {
                    return;
                }
                if let Some(path) = self.pick_midi() {
                    self.new_from_midi(&path);
                }
            }
            AppEvent::ImportMidiTracks => self.import_midi_menu(),
            AppEvent::ImportMidiFile(path) => self.import_midi_file(path),
            AppEvent::ShowMixer(on) => {
                if self.s.view_mixer.get_untracked() != *on {
                    // A text field over the old view goes away with it.
                    self.s.rename.set(None);
                    self.s.view_mixer.set(*on);
                    // The keyboard goes to the window, not to whatever widget vizia's Tab
                    // navigation reached before the shortcut ran (a focused button would take
                    // the next Space: B4B-D28).
                    cx.focus_with_visibility(false);
                    if crate::dev::enabled() {
                        eprintln!("dev: view {}", if *on { "mixer" } else { "arrangement" });
                    }
                }
            }
            AppEvent::ImportAudio => {
                if let Some(path) = self.pick_wav() {
                    self.import_sample(&path);
                }
            }
            AppEvent::RemoveSample(i) => {
                let name = self.s.arrangement.with_untracked(|a| a.samples.get(*i).cloned().flatten().map(|s| s.name));
                self.s.arrangement.update(|a| {
                    if let Some(slot) = a.samples.get_mut(*i) {
                        *slot = None;
                    }
                });
                self.commit();
                if let Some(n) = name {
                    self.set_status(format!("Removed sample {n}"));
                }
            }
            AppEvent::PreviewSample(slot) => {
                let lane = chip::driver::LANE_DMC as u8;
                let note = slot.map(|i| ((36 + chip::samples::BUILTIN_COUNT + i) as u8, None));
                if !self.s.transport.with_untracked(|t| t.playing) || note.is_none() {
                    self.send(Command::Preview { lane, note });
                }
            }
            AppEvent::ExportWav => {
                if self.s.export_dlg.with_untracked(|d| d.is_none()) {
                    let ts = self.s.time_sel.get_untracked().map(|t| (t.start, t.end));
                    let mut d = views::export_dialog::ExportDialog::new(ts.is_some());
                    self.export_context(&mut d);
                    // E4: the last choices.
                    d.restore(&self.settings.export, ts);
                    // The project's format is the export default (design pass §3.2).
                    let (rate, bits) = self.s.project_format.get_untracked();
                    d.opts.rate = rate;
                    d.opts.bits = bits;
                    self.s.export_dlg.set(Some(d));
                    self.export_check();
                }
            }
            AppEvent::ExportPick(p) => {
                let sel = self.s.time_sel.get_untracked().map(|t| (t.start, t.end));
                let mut redo = false;
                self.s.export_dlg.update(|d| {
                    if let Some(d) = d {
                        redo = d.pick(*p, sel);
                    }
                });
                if redo {
                    self.export_check();
                }
            }
            AppEvent::ExportGroup(lane) => self.s.export_dlg.update(|d| {
                if let Some(d) = d {
                    d.group_of[*lane] = (d.group_of[*lane] + 1) % 4;
                }
            }),
            AppEvent::ExportGo => self.export_go(),
            AppEvent::ExportCancel => {
                if let Some((c, _)) = &self.export_job {
                    c.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            }
            AppEvent::ExportShowMe => {
                if self.export_job.is_none() {
                    if let Some(d) = self.s.export_dlg.get_untracked() {
                        self.settings.export = d.remembered();
                        self.save_settings();
                    }
                    self.s.export_dlg.set(None);
                    self.s.report_open.set(true);
                }
            }
            AppEvent::ExportShowFixes => {
                if self.export_job.is_none() {
                    if let Some(d) = self.s.export_dlg.get_untracked() {
                        self.settings.export = d.remembered();
                        self.save_settings();
                    }
                    self.s.export_dlg.set(None);
                    self.s.fix_open.set(true);
                }
            }
            AppEvent::ExportClose => {
                if self.export_job.is_none() {
                    if let Some(d) = self.s.export_dlg.get_untracked() {
                        self.settings.export = d.remembered();
                        self.save_settings();
                    }
                    self.s.export_dlg.set(None);
                }
            }
            AppEvent::ReportOpen => {
                // The fix list's Details…: the report takes its place.
                self.close_fixes();
                self.s.report_open.set(true);
            }
            AppEvent::ReportClose => self.s.report_open.set(false),
            AppEvent::ReportJump(i) => self.report_jump(cx, *i),
            AppEvent::ReportFit(i) => self.report_fit(*i),
            AppEvent::FixOpen => {
                self.s.report_open.set(false);
                self.s.fix_open.set(true);
            }
            AppEvent::FixOpenAt(k) => {
                self.s.report_open.set(false);
                self.s.fix_goto.set(Some(*k));
                self.s.fix_open.set(true);
            }
            AppEvent::FixClose => self.close_fixes(),
            AppEvent::FixChoose(k, c) => self.fix_choose(*k, *c),
            AppEvent::FixListen(k) => self.fix_listen(*k),
            AppEvent::FixApply(k) => self.fix_apply(*k),
            AppEvent::FixApplyAll => self.fix_apply_all(),
            AppEvent::SaveProjectAs => {
                self.save_project_as();
            }
            AppEvent::OpenProject => {
                if self.ask_save(cx, "opening another project", save_question::again(AppEvent::OpenProject)) == Proceed::Stop {
                    return;
                }
                let Some(path) = self.native_file(false) else { return };
                self.open_project_file(&path);
            }
            // Only on a real change: the field is bound to this signal, and setting
            // it unchanged re-fires the field's edit event (an endless loop).
            AppEvent::SetFilePath(p) => self.s.file_path.set_if_changed(p.clone()),
            AppEvent::CopyNotes { cut } => self.copy_notes(*cut),
            AppEvent::PasteNotes => self.paste_notes(),
            AppEvent::VoiceMenu(row, x, y) => self.open_context_menu(crate::edit::MenuSite::VoiceRow(*row), *x, *y),
            AppEvent::VoiceImport => self.voice_table_import(),
            AppEvent::VoiceCancel => self.voice_table_cancel(),
            AppEvent::RecoverAccept => {
                self.s.recovery_offer.set(false);
                if let Some((path, origin)) = self.recovery.as_ref().map(|r| (r.file(), r.origin())) {
                    match file::load(&path) {
                        Ok(p) => {
                            self.load_project(p);
                            // The song keeps its own file (Save writes there);
                            // a song never saved stays untitled.
                            self.s.file_path.set(origin.as_ref().map(|o| o.display().to_string()).unwrap_or_default());
                            // Its own file may be from an older format.
                            self.file_version = origin.and_then(|o| std::fs::read_to_string(o).ok()).and_then(|t| file::version_of(&t));
                            self.older_format = self.file_version.is_some_and(file::asks_save_as);
                            // Recovered work isn't saved anywhere yet.
                            self.mark_unsaved();
                            self.set_status("Restored the song you were working on. It isn't saved yet: use Save".into());
                        }
                        Err(e) => self.set_status(e),
                    }
                }
            }
            AppEvent::SaveQuestion(a) => self.save_question_answer(cx, *a),
            AppEvent::RecoverDiscard => {
                self.s.recovery_offer.set(false);
                if let Some(r) = self.recovery.as_ref() {
                    r.decline();
                    self.set_status("Not restored. The work is kept aside as recovery-declined.cartwave (File > Open)".into());
                }
            }
        });

        event.map(|we, meta| {
            if matches!(
                we,
                WindowEvent::MouseMove(..)
                    | WindowEvent::MouseDown(_)
                    | WindowEvent::MouseScroll(..)
                    | WindowEvent::MouseScrollPixels(..)
                    | WindowEvent::KeyDown(..)
            ) {
                self.last_activity = Instant::now();
                self.set_pump(cx, true);
            }
            // MS13: a press while the rows wait for the panel may start a
            // double-click: they wait a double-click's time from it.
            if let WindowEvent::MouseDown(_) = we {
                self.panel_fit.press(Instant::now(), cx.environment().double_click_interval);
            }
            // MIDI import as tracks (Batch 4b §6): the preview while a .mid is
            // dragged over the window, tracks added on the drop.
            if let WindowEvent::FileHover(path) = we {
                let path = path.clone();
                self.midi_hover(&path);
                self.set_pump(cx, true);
            }
            if let WindowEvent::FileHoverCancelled = we {
                self.midi_hover_end();
            }
            // Wayland: the pointer's place during the drag (LX5).
            if let WindowEvent::MouseMove(x, y) = we {
                self.midi_drag_moved(*x, *y);
            }
            if let WindowEvent::Drop(DropData::File(path)) = we {
                if midi_drop::is_midi(path) {
                    let path = path.clone();
                    self.midi_drop(&path);
                    return;
                }
            }
            if let WindowEvent::Drop(DropData::File(path)) = we {
                let path = path.clone();
                // A project or MIDI file replaces the song: ask first.
                let replaces = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(file::is_project_extension);
                if replaces && self.ask_save(cx, "opening the dropped file", save_question::again(WindowEvent::Drop(DropData::File(path.clone())))) == Proceed::Stop {
                    return;
                }
                self.open_dropped(&path);
            }
            if let WindowEvent::WindowMoved(p) = we {
                // Minimized on Windows: parked far off every screen; not a place.
                if p.x > -16_000 && p.y > -16_000 {
                    let scale = cx.scale_factor() as f64 / self.settings.ui_scale_factor();
                    self.window_place_seen = Some(file::WindowPlace { x: p.x, y: p.y, scale });
                }
            }
            if let WindowEvent::WindowClose = we {
                if !self.quitting {
                    self.keep_window_geometry(true);
                    let choice = self.ask_save(cx, "closing", save_question::again_close());
                    if choice == Proceed::Stop {
                        // Cancel: the window stays (models see the event
                        // before the window view that would close it).
                        meta.consume();
                        return;
                    }
                    self.quitting = true;
                    self.end_session(choice == Proceed::Discard);
                }
            }
            if let WindowEvent::KeyDown(code, key) = we {
                let mods = *cx.modifiers();
                if menubar::SHOWN && self.menubar_key(code, key.as_ref(), &mods, cx) {
                    meta.consume();
                    return;
                }
                // An open context menu takes the keys (MN-09): ↑/↓ (Tab and
                // Shift+Tab too: `chrome::menu_tab`) move the highlight,
                // Enter runs it, → opens a submenu; ← and Esc close the
                // submenu, Esc the menu (Action::Escape).
                if self.s.menu_open() && !crate::input::command(&mods) && !mods.alt() {
                    use views::chrome::MenuNav;
                    let sub = self.s.menu.with_untracked(|m| m.as_ref().is_some_and(|m| m.sub.is_some()));
                    let nav = match code {
                        Code::ArrowUp => Some(MenuNav::Up),
                        Code::ArrowDown => Some(MenuNav::Down),
                        Code::Enter | Code::NumpadEnter => Some(MenuNav::Run),
                        Code::ArrowRight if !sub => Some(MenuNav::Open),
                        _ => None,
                    };
                    if let Some(nav) = nav {
                        cx.emit_custom(Event::new(views::chrome::MenuKey { nav, sub }).target(Entity::root()).propagate(Propagation::Subtree));
                        meta.consume();
                        return;
                    }
                    if sub && matches!(code, Code::ArrowLeft | Code::Escape) {
                        self.close_sub();
                        meta.consume();
                        return;
                    }
                    // ← / → with nothing to open or close stay in the menu (they
                    // don't move the marker behind it).
                    if matches!(code, Code::ArrowLeft | Code::ArrowRight) {
                        meta.consume();
                        return;
                    }
                }
                // The logical key too, as the editors do: the physical code can be
                // unidentified or the numpad's (remote desktop, injected input).
                let code = &if matches!(key, Some(vizia::prelude::Key::Delete | vizia::prelude::Key::Backspace)) && !crate::input::command(&mods) { Code::Delete } else { *code };
                // F-03 / dialogs: while a dialog is open, or a text field is
                // being edited, no shortcut reaches the document.
                let ctx = if self.s.dialog_open() {
                    Ctx::Modal
                } else if self.text_edit.is_some_and(|e| e == cx.focused()) {
                    Ctx::Text
                } else if self.piano_active() {
                    Ctx::PianoRoll
                } else {
                    Ctx::Arrangement
                };
                // PR-61: Space plays and stops, as in Live, and never presses
                // the button a click left focused (the toolkit presses the
                // focused button on Space's key-up): the keyboard goes back
                // to the window. Enter still presses it (keyboard use).
                if *code == Code::Space && matches!(ctx, Ctx::Arrangement | Ctx::PianoRoll) && cx.get_entities_by_class("btn").contains(&cx.focused()) {
                    cx.emit(AppEvent::FocusWindow);
                }
                if self.draw_key(we, ctx, &mods) {
                    meta.consume();
                } else if let Some(a) = shortcuts::lookup(*code, &mods, ctx) {
                    if self.run_action(cx, a, false) {
                        meta.consume();
                    }
                }
                if ctx == Ctx::Modal {
                    // Tab moved the focus inside the dialog: from now on it shows its ring (DG-04).
                    if *code == Code::Tab {
                        views::dialog::ring(true);
                    }
                    meta.consume();
                }
            } else {
                if let WindowEvent::MouseDown(_) = we {
                    views::dialog::ring(false);
                }
                self.draw_key(we, Ctx::Arrangement, cx.modifiers());
            }
        });

        // F-03: which text field is being edited (vizia's Textbox announces
        // it; the events bubble up to here).
        event.map(|te: &TextEvent, meta| match te {
            TextEvent::StartEdit => self.text_edit = Some(meta.origin),
            TextEvent::EndEdit if self.text_edit == Some(meta.origin) => self.text_edit = None,
            _ => {}
        });
    }
}

impl AppState {
    /// Advances the model at most once per presented frame.
    ///
    /// The pump timer fires faster than the display refreshes; with vsync the
    /// swap blocks until vblank, so presented frames arrive at the display
    /// rate. Stepping once per presented frame, with dt taken from the
    /// vsync-spaced present interval, gives evenly spaced motion without the
    /// drift (and periodic dropped/doubled frame) of a free-running clock.
    fn tick(&mut self, cx: &mut EventContext) {
        self.scale = cx.scale_factor();
        let win = cx.cache.get_bounds(Entity::root());
        self.window_logical = (win.w / self.scale, win.h / self.scale);
        self.s.bar_fit.set_if_changed(views::barfit::fit(self.window_logical.0, views::barfit::auto_keys()));
        self.s.export_key.set_if_changed(views::barfit::export_key(self.window_logical.0, views::barfit::auto_keys()));
        // The lane viewport follows the window and the inspector.
        let room = self.window_logical.1 - theme::tokens::TOPBAR_HEIGHT - theme::tokens::RULER_HEIGHT - chrome_bands(&self.s) - self.s.arrangement.with_untracked(views::main_track::total_h);
        self.s.inspector_h.set_if_changed(inspector_h(room));
        self.fit_rows(cx, room);
        self.clamp_lane_scroll();
        self.write_state(cx);
        self.tests.maybe_stall();
        if let Some(us) = self.tests.maybe_inject() {
            self.send(Command::TestStall(us));
        }
        self.idle_housekeeping();
        self.install_menus(cx);
        self.bring_window_on_screen(cx);
        self.keep_window_geometry(false);
        self.sync_shell(cx);
        self.sync_header_layout();
        self.midi_drag_tick();
        self.auto_step(cx);
        self.auto_override();
        // Re-applies the cap if the window moved to a display with another rate.
        self.apply_frame_cap(cx);
        self.sync_engine();
        // Not in `sync_engine`: it returns early without an engine, and
        // `CARTWAVE_QUIT_AFTER` must end a `CARTWAVE_AUDIO=0` run too (AR39).
        if self.tests.periodic(self.engine.as_ref()) {
            std::process::exit(0);
        }
        let ft = cx.frame_timings();
        self.adapt_pump(cx, &ft);
        // Without presents for this long (idle, minimized), fall back to wall time.
        const IDLE: Duration = Duration::from_millis(50);

        let now = Instant::now();
        let wall_dt = self.last_tick.map(|t| now - t);
        let new_frame = ft.frame_count != self.last_frame_advanced;
        let idle = wall_dt.is_none_or(|d| d > IDLE);
        if !new_frame && !idle {
            self.record_frame_stats(&ft, self.s.transport.with_untracked(|t| t.playhead_ticks));
            return;
        }
        let dt = match (new_frame && !idle, ft.interval) {
            // A present interval spanning an idle period is not a frame interval.
            (true, Some(interval)) if interval <= IDLE => interval,
            _ => wall_dt.unwrap_or(Duration::from_secs_f32(1.0 / 60.0)),
        };
        self.advance(dt, &ft);
    }

    /// Steps the model by `dt` and requests the frame that shows it.
    fn advance(&mut self, dt: Duration, ft: &FrameTimings) {
        // Clamp dt so a stall (window drag, breakpoint) doesn't teleport things.
        const MAX_DT: f32 = 0.1;
        let dt = dt.as_secs_f32().min(MAX_DT);
        self.last_tick = Some(Instant::now());
        self.last_frame_advanced = ft.frame_count;

        let mut tr = self.s.transport.get_untracked();
        // Playback starting or stopping ends a Follow paused by hand (AR-65).
        if tr.playing != self.was_playing {
            self.was_playing = tr.playing;
            self.s.follow_paused.set_if_changed(false);
        }
        // A hand scroll paused Follow (AR-65): say so once, in plain words
        // (BA16; the Follow switch greys too, where it shows).
        let paused = self.s.follow_paused.get_untracked() && self.s.piano.with_untracked(|p| p.follow);
        if paused != self.follow_pause_told {
            self.follow_pause_told = paused;
            if paused {
                self.set_status(follow_paused_words(self.s.follow_why.get_untracked()));
            }
        }
        if tr.playing {
            // The audio clock is the master: show what will be heard when this
            // frame reaches the screen (the next vblank after the last
            // present), not what is heard while it is being prepared.
            let now = Instant::now();
            let show_at = match (ft.presented_at, ft.interval) {
                (Some(p), Some(i)) if i > Duration::ZERO && i <= Duration::from_millis(50) => {
                    let mut t = p + i;
                    while t < now {
                        t += i;
                    }
                    t
                }
                _ => now,
            };
            let heard = self
                .engine
                .as_ref()
                .filter(|e| e.shared().stream_running.load(std::sync::atomic::Ordering::Relaxed))
                .and_then(|e| e.audible_position_at(show_at));
            match heard {
                Some((t, true)) => {
                    self.clock_counts.0 += 1;
                    tr.playhead_ticks = t;
                }
                _ => {
                    self.clock_counts.1 += 1;
                    self.tests.playhead_local_frames += 1;
                    // No audio (or a command in flight): integrate locally.
                    let ticks_per_sec = tr.bpm as f64 / 60.0 * PPQ as f64;
                    tr.playhead_ticks = match self.s.arrangement.with_untracked(tempo::map) {
                        Some(m) => m.tick_after(tr.playhead_ticks, dt as f64),
                        None => tr.playhead_ticks + ticks_per_sec * dt as f64,
                    };
                    tr.playhead_ticks = engine::chip::player::wrap_loop(
                        tr.playhead_ticks,
                        tr.loop_start_ticks,
                        self.engine_loop_end(tr.loop_end_ticks),
                    );
                }
            }
            // `CARTWAVE_PLAYHEAD=<ticks>` (dev): the playhead stays put while
            // playing (the polish pass's regression screenshots).
            if let Some(p) = dev::fixed_playhead() {
                tr.playhead_ticks = p;
            }
            self.s.transport.set(tr);
            self.follow_playhead(tr.playhead_ticks);
        }
        self.tests
            .av_frame(ft.frame_count, ft.presented_at, tr.playhead_ticks);
        self.tests.ui_frames = ft.frame_count;

        let meters = self.s.meters;
        // The next meter state is built in a buffer kept between ticks
        // (`clone_from` reuses its vectors): no allocation per frame.
        let mut m = std::mem::take(&mut self.meters_next);
        meters.with_untracked(|cur| m.clone_from(cur));
        if let Some(e) = self.engine.as_ref() {
            let sh = e.shared();
            let chan_levels = sh.take_levels();
            let now = Instant::now();
            let latency = Duration::from_nanos(
                sh.position().map_or(0, |p| p.latency_ns),
            );
            let mut fire_chan = [false; 8];
            for lane in 0..8 {
                let n = sh.note_ons[lane].load(std::sync::atomic::Ordering::Relaxed);
                if n != self.note_ons[lane] {
                    self.note_ons[lane] = n;
                    self.light_due[lane] = Some(now + latency);
                }
                if self.light_due[lane].is_some_and(|d| now >= d) {
                    self.light_due[lane] = None;
                    fire_chan[lane] = true;
                }
            }
            // Per track: a locked track reads its channel, a studio track its
            // rack controls (the light fires at once: no latency queue yet).
            // Each track's output peak (1.0 = 0 dBFS) for the clip mark and
            // PEAK: a locked track's channel at its DAC peak through its own
            // curve (the console's level), a studio track's peak bound.
            // One pass over the tracks (Batch 4c §2: this was two passes, each
            // searching the rack per track, plus a search per held peak).
            // The rack's controls are in track order, so a cursor finds each
            // studio track's in step; the search is only the fallback.
            // `studio_note_ons` is indexed like `rack_ctls`.
            let target = self.heard_target();
            let (levels, fire) = (&mut self.tick_levels, &mut self.tick_fire);
            levels.clear();
            fire.clear();
            let (ctls, seen_ons) = (&self.rack_ctls, &self.studio_note_ons);
            self.s.arrangement.with_untracked(|a| {
                let mut cursor = 0;
                for l in &a.lanes {
                    match a.console(l, target) {
                        Some(c) => {
                            let kind = chip::voice::VoiceKind::of_lane(c);
                            let dac = (chan_levels[c].clamp(0.0, 1.0) * kind.full_scale() as f32).round() as u8;
                            m.hold(l.id, chip::voice::level_of(kind, dac).abs() as f32);
                            levels.push(chan_levels[c]);
                            fire.push(fire_chan[c]);
                        }
                        None => {
                            let k = if ctls.get(cursor).is_some_and(|(id, _)| *id == l.id) {
                                Some(cursor)
                            } else {
                                ctls.iter().position(|(id, _)| *id == l.id)
                            };
                            match k {
                                Some(k) => {
                                    cursor = k + 1;
                                    let c = &ctls[k].1;
                                    m.hold(l.id, c.take_out_peak());
                                    let n = c.note_ons.load(std::sync::atomic::Ordering::Relaxed);
                                    let seen = seen_ons.get(k).filter(|x| x.0 == l.id).map(|x| x.1);
                                    levels.push(c.take_level());
                                    fire.push(seen.is_some_and(|s| s != n));
                                }
                                None => {
                                    levels.push(0.0);
                                    fire.push(false);
                                }
                            }
                        }
                    }
                }
            });
            self.studio_note_ons.clear();
            self.studio_note_ons
                .extend(self.rack_ctls.iter().map(|(id, c)| (*id, c.note_ons.load(std::sync::atomic::Ordering::Relaxed))));
            mock::step_meters_engine(&mut m, &self.tick_levels, &self.tick_fire, dt);
            // The Main track (§7): PEAK holds the sample peak since the last
            // reset; the meter shows the level before the master gain.
            let peak = sh.take_out_peak();
            // Main's stereo meter (the mixer): each channel before the gain,
            // decaying as a track's meter does; the peak holds fall slowly.
            {
                let (pl, pr) = sh.take_out_peaks();
                let g = state::db_to_gain(self.s.master_db.get_untracked());
                let pre = |p: f32| if g > 0.0 { (p / g).min(2.0) } else { 0.0 };
                let step = |cur: f32, v: f32| if v > cur { v } else { (cur - 1.8 * dt * cur.max(0.2)).max(v) };
                m.main_lr = (step(m.main_lr.0, pre(pl)), step(m.main_lr.1, pre(pr)));
                let hold = |cur: f32, v: f32| if v > cur { v } else { (cur - 0.5 * dt).max(v) };
                m.main_peak_lr = (hold(m.main_peak_lr.0, m.main_lr.0), hold(m.main_peak_lr.1, m.main_lr.1));
            }
            m.voices.clear();
            m.voices
                .extend(self.rack_ctls.iter().map(|(id, c)| (*id, c.sounding.load(std::sync::atomic::Ordering::Relaxed))));
            if peak > self.s.master_peak.get_untracked() {
                self.s.master_peak.set(peak);
            }
            let g = state::db_to_gain(self.s.master_db.get_untracked());
            let pre = if g > 0.0 { (peak / g).min(1.0) } else { 0.0 };
            m.main = if pre > m.main { pre } else { (m.main - 1.8 * dt * m.main.max(0.2)).max(pre) };
        } else {
            let rng = &mut self.rng;
            self.s.arrangement.with_untracked(|a| {
                mock::step_meters(&mut m, a, tr.playhead_ticks, tr.playing, dt, rng);
            });
        }
        // Each track's clip mark, once per tick (the bindings read it by index).
        self.s.arrangement.with_untracked(|a| m.mark_clips(a.lanes.iter().map(|l| l.id)));
        // Only notify (and so redraw) when something actually moved.
        // `CARTWAVE_FROZEN_METERS=1` (dev): levels, lights and the spectrum stay
        // at rest (regression screenshots, performance attribution).
        if !dev::frozen_meters() && meters.with_untracked(|cur| *cur != m) {
            // The old state comes back as next tick's buffer.
            meters.update(|cur| std::mem::swap(cur, &mut m));
        }
        self.meters_next = m;

        self.record_frame_stats(ft, tr.playhead_ticks);

        self.s.frame.update(|f| *f += 1);
    }
}

impl AppState {
    /// The lane a preset goes to: `want` if given (and it fits), else the
    /// selected lane if it fits, else the first lane that fits (VRC6 lanes
    /// only with the VRC6 on).
    /// A factory or user preset by browser index.
    fn preset(&self, p: usize) -> Option<user_presets::PresetView> {
        self.s.user_presets.with_untracked(|u| user_presets::view(p, u))
    }

    fn audition(&mut self, preset: Option<usize>) {
        self.audition_until = None;
        // A note the tick hasn't sent yet would start after its release.
        self.pending_audition = None;
        if let Some(lane) = self.audition_lane.take() {
            self.send(Command::Preview { lane: lane as u8, note: None });
        }
        let Some(p) = preset else { return };
        // The browser's Preview key (on by default).
        if !self.settings.preview_on_select {
            if dev::enabled() {
                eprintln!("dev: audition preset {p} off (Preview key)");
            }
            return;
        }
        if self.s.transport.with_untracked(|t| t.playing) {
            // B2: no preview voice yet; say why nothing plays.
            return self.set_status("Presets play on click while the song is stopped: the voices are busy playing it. Stop (Space) to hear this one.".into());
        }
        let Some(pr) = self.preset(p) else { return };
        // Auditions play on the console channel of the selected track when
        // the preset suits it, else on its own voice's.
        let lane = match self.preset_target(None) {
            Some(t) => self.s.arrangement.with_untracked(|a| a.lanes[t].layout_chan().0),
            None => pr.voice.lane(),
        };
        let lane = if pr.fits(lane) { lane } else { pr.voice.lane() };
        self.s.arrangement.update(|a| a.audition = Some(pr.inst));
        let pitch = match lane {
            chip::driver::LANE_TRI => 48,
            chip::driver::LANE_NOISE => 56,
            _ => 60,
        };
        self.pending_audition = Some((lane, pitch));
        self.audition_lane = Some(lane);
        if dev::enabled() {
            eprintln!("dev: audition preset {p} lane {lane}");
        }
    }

    /// A preset dropped on a clip becomes that clip's own instrument (a new
    /// table entry). The lane's channel controls stay as they are: they
    /// belong to the lane, not the clip. One undo step.
    fn assign_preset_to_clip(&mut self, clip: u32, p: usize) {
        let Some(pr) = self.preset(p) else { return };
        let Some(lane) = self.s.arrangement.with_untracked(|a| a.clip(clip).map(|c| c.lane)) else { return };
        // A clip's instrument plays on its track's voice (it can't switch it).
        if !self.s.arrangement.with_untracked(|a| a.channel_of(TrackIx(lane)).is_some_and(|c| pr.fits(c.0))) {
            self.set_status(format!("{} plays on the {} voice: drop it on the track header to switch the track's voice.", pr.name, bank::voice_name(pr.voice)));
            return;
        }
        let mut ok = false;
        self.s.arrangement.update(|a| {
            if let Some(id) = a.instruments.add(pr.inst.clone()) {
                if let Some(c) = a.clip_mut(clip) {
                    c.instrument = Some(id);
                }
                let clips = a.clips.clone();
                a.instruments.prune(&clips);
                ok = true;
            }
        });
        if !ok {
            return self.set_status(format!("The project has {} instruments, the most it can hold.", instruments::MAX_INSTRUMENTS));
        }
        self.commit();
        let name = self.s.arrangement.with_untracked(|a| a.clip(clip).map(|c| c.name.clone())).unwrap_or_default();
        self.set_status(format!("{} is now the instrument of clip \"{name}\"", pr.name));
    }

    /// "Make unique": the selected clips get one new copy of the instrument
    /// each plays, so editing it no longer changes the others.
    fn make_instrument_unique(&mut self) {
        let mut made = 0;
        let mut full = false;
        self.s.arrangement.update(|a| {
            let ids: Vec<u32> = a.selection.clone();
            let mut copies: Vec<(instruments::InstId, instruments::InstId)> = Vec::new();
            for id in ids {
                let Some(c) = a.clip(id) else { continue };
                let from = a.instruments.id_for(c);
                let to = match copies.iter().find(|x| x.0 == from) {
                    Some(x) => x.1,
                    None => {
                        let Some(mut inst) = a.instruments.get(from).cloned() else { continue };
                        inst.name = format!("{} copy", inst.name.trim_end_matches('*'));
                        let Some(new) = a.instruments.add(inst) else {
                            full = true;
                            break;
                        };
                        copies.push((from, new));
                        made += 1;
                        new
                    }
                };
                if let Some(c) = a.clip_mut(id) {
                    c.instrument = Some(to);
                }
            }
            let clips = a.clips.clone();
            a.instruments.prune(&clips);
        });
        if made > 0 {
            self.commit();
            self.set_status("The selected clips have their own instrument now.".into());
        } else if full {
            self.set_status(format!("The project has {} instruments, the most it can hold.", instruments::MAX_INSTRUMENTS));
        }
    }

    /// The selected clips go back to their lane's default instrument.
    fn use_lane_instrument(&mut self) {
        let mut changed = false;
        self.s.arrangement.update(|a| {
            for id in a.selection.clone() {
                if a.clip(id).is_some_and(|c| c.instrument.is_some()) {
                    if let Some(c) = a.clip_mut(id) {
                        c.instrument = None;
                        changed = true;
                    }
                }
            }
            let clips = a.clips.clone();
            a.instruments.prune(&clips);
        });
        if changed {
            self.commit();
        }
    }

    /// Saves the inspector's instrument as a user preset (app-data folder).
    fn save_user_preset(&mut self) {
        let lane = self.s.lane_sel.get_untracked();
        let Some(saved) = self.s.arrangement.with_untracked(|a| crate::user_presets::save_track(a, lane)) else {
            return;
        };
        let msg = match saved {
            Ok(name) => {
                self.s.user_presets.set(crate::user_presets::load());
                format!("Saved \"{name}\" to your presets.")
            }
            Err(e) => e,
        };
        self.set_status(msg);
    }

    fn load_preset_on(&mut self, track: TrackIx, inst: instruments::LaneInstrument, params: &[(ParamId, i8)]) {
        self.s.arrangement.update(|a| {
            a.instruments.set_lane(track.0, inst);
            let clips = a.clips.clone();
            a.instruments.prune(&clips);
        });
        self.s.arrangement.update(|a| {
            if let Some(l) = a.lanes.get_mut(track.0) {
                let Chan(chan) = l.layout_chan();
                let mut row = engine::Params::default();
                row.values[chan] = l.params;
                for &(id, v) in params {
                    row.set(chan, id, v as i32);
                }
                l.params = row.values[chan];
            }
        });
        self.sync_tracks();
        if track.0 == self.s.lane_sel.get_untracked() {
            self.s.dials.set(self.dial_values(track));
        }
    }

    /// A new track's colour (Settings > Editing > Track and Clip Colors):
    /// automatic (`next_track_color`, distinct from the tracks around index
    /// `at` and the latest picks), or the default track colour when that's off.
    fn new_track_color_at(&self, at: usize) -> crate::theme::tokens::Rgba {
        if !self.settings.auto_track_colours {
            return file::parse_hex(&self.settings.default_track_colour).unwrap_or(crate::theme::tokens::Rgba::hex(0x7F86E0));
        }
        self.s.arrangement.with_untracked(|a| {
            let all: Vec<crate::theme::tokens::Rgba> = a.lanes.iter().map(|l| l.color).collect();
            let hi = (at + 1).min(all.len());
            let lo = at.saturating_sub(1).min(hi);
            crate::theme::palette::next_track_color(&all, &all[lo..hi], self.settings.reduced_auto_colours)
        })
    }

    fn next_track_color(&self) -> crate::theme::tokens::Rgba {
        let n = self.s.arrangement.with_untracked(|a| a.lanes.len());
        self.new_track_color_at(n)
    }

    /// A channel layout is a template (UX.md decision 5): it loads the
    /// lanes' instruments. The project's console never changes (the owner,
    /// d-2026-12-09-3): a band made for another console loads on the parts
    /// as Studio only, with no question.
    fn apply_layout(&mut self, cx: &mut EventContext, i: usize) {
        let Some(l) = chip::presets::LAYOUTS.get(i) else { return };
        let want = if l.vrc6 { Target::FamicomVrc6 } else { Target::Nes2A03 };
        let _ = cx;
        let studio = self.s.target.get_untracked() != want;
        if studio {
            // The presets on the tracks of each type, in order, without locks.
            for (chan, name) in l.lanes.iter().enumerate() {
                let Some(pr) = chip::presets::find(name) else { continue };
                let kind = chip::voice::VoiceKind::of_lane(chan);
                let nth = chip::driver::LANES.min(chan) - tracks::channels_of(kind)[0];
                let lane = self.s.arrangement.with_untracked(|a| a.lanes.iter().enumerate().filter(|(_, t)| t.voice == kind).map(|(i, _)| i).nth(nth));
                if let Some(lane) = lane {
                    self.load_preset_on(TrackIx(lane), instruments::LaneInstrument::from_preset(pr), pr.params);
                }
            }
            self.commit();
            self.set_status(format!("Band: {} (Studio only parts)", l.name));
            return;
        }
        // A layout is an authentic band (Batch 4a §5.4, VISION.md): each of the
        // profile's channels gets its preset on the track locked to it; a
        // channel without one gets a new track, locked to it. Tracks that
        // locked here go to 0 dB and centre (remembered for unlocking).
        let chip_now = self.s.target.get_untracked();
        for (chan, name) in l.lanes.iter().enumerate() {
            if !chip_now.has_channel(chan) {
                continue;
            }
            let Some(pr) = chip::presets::find(name) else { continue };
            let lane = self.s.arrangement.with_untracked(|a| a.channel_owner(Chan(chan)));
            let lane = match lane {
                Some(t) => t,
                None => {
                    let color = self.next_track_color();
                    let mut at = 0;
                    self.s.arrangement.update(|a| {
                        at = a.insert_track(a.lanes.len(), chip::voice::VoiceKind::of_lane(chan), color);
                        a.set_channel(at, chan);
                    });
                    TrackIx(at)
                }
            };
            self.load_preset_on(lane, instruments::LaneInstrument::from_preset(pr), pr.params);
        }
        self.commit();
        self.set_status(format!("Layout: {}", l.name));
    }

    /// What the engine plays: the project's console on the NES side, none
    /// on the Studio side (`side::heard`). The checker, the save and the
    /// exports keep the project's target.
    fn heard_target(&self) -> Target {
        // Listen in the fix list plays on the NES side (SN4), whichever is lit.
        if self.fix_listen.is_some() {
            return self.s.target.get_untracked();
        }
        side::heard(self.s.target.get_untracked(), self.side)
    }

    /// The Studio | NES switch (spec §2, SN1): one click flips what is
    /// heard. Not an edit (no undo step, nothing unsaved): the side is saved
    /// with the project's next save, like the view. The engine follows on the
    /// next tick: the heard target is in the content key, so the song and the
    /// rack are rebuilt on the UI thread and handed over as for any edit (the
    /// audio thread swaps them without allocating).
    fn set_side(&mut self, to: parts::Side) {
        if to == self.side || !side::shown(self.s.target.get_untracked()) {
            return;
        }
        self.side = to;
        self.s.side.set(to);
        self.send(Command::Vrc6(self.heard_target().vrc6()));
        if dev::enabled() {
            eprintln!("dev: side {}", to.key());
        }
    }

    fn set_target(&mut self, chip: Target) {
        // Tracks on channels the new target lacks play as studio tracks
        // (C-01): the engine follows on the next tick (the content key).
        self.s.target.set(chip);
        let on = self.heard_target().vrc6();
        self.send(Command::Vrc6(on));
        if !self.filter_manual {
            self.filter = tracks::default_filter(chip);
            self.send(Command::Filter(self.filter));
            self.s.filter_label.set(self.filter.label());
            self.s.filter_state.set((self.filter, true));
            self.last_audio_stats = None;
        }
    }

    /// The loop end the engine should use: the song's, or none while the
    /// loop light is off (a clip loop in the piano roll always loops).
    fn engine_loop_end(&self, end: f64) -> f64 {
        if self.s.loop_on.get_untracked() || self.clip_looping {
            end
        } else {
            NO_LOOP_TICKS
        }
    }

    fn send(&mut self, c: Command) {
        match &c {
            Command::Bpm(b) => self.live_sent.bpm = *b,
            Command::LoopStart(t) => self.live_sent.loop_start = *t,
            Command::LoopEnd(t) => self.live_sent.loop_end = *t,
            _ => {}
        }
        if let Some(e) = self.engine.as_mut() {
            e.send(c);
        }
    }

    /// T49b: keeps the engine's console (live playback through our 6502
    /// engine) built for what it plays: when the song, the tempo, the loop,
    /// the target or a channel control changed, a worker compiles a new one
    /// from the project (`offline::live_console`); a result still current
    /// goes to the audio thread (`Command::Console`). One worker at a time;
    /// the newest inputs win. Pump tick.
    fn sync_live_console(&mut self) {
        let Some(rate) = self.engine.as_ref().map(|e| e.sample_rate()) else { return };
        let chip = self.heard_target();
        let (heard, mute, params) = self.s.arrangement.with_untracked(|a| {
            let heard = self.s.mute.with_untracked(|m| self.s.solo.with_untracked(|so| tracks::audible(a, m, so)));
            (heard.clone(), tracks::console_mute(a, chip, &heard), a.console_params(chip))
        });
        let want = LiveInputs { version: self.song_version, chip: Some(chip), mute, params: Some(params), ..self.live_sent };
        if let Some((inp, h)) = self.live_job.take() {
            if !h.is_finished() {
                self.live_job = Some((inp, h));
                return;
            }
            if let Ok(Some(Ok(live))) = h.join() {
                if inp == want {
                    self.send(Command::Console(live));
                }
            }
            self.live_built = Some(inp);
        }
        if self.live_built == Some(want) || self.song_version == 0 {
            return;
        }
        // The Studio side has no console (`side::heard`): no live console.
        let mut project = Project { target: chip, ..self.project() };
        // Listen in the fix list (SN4): the console plays the copy with the fix.
        if let Some(b) = self.fix_listen.as_ref().and_then(|f| f.2.clone()) {
            project.arrangement = (*b).clone();
        }
        let v = self.song_version;
        let job = std::thread::Builder::new().name("live-console".into()).spawn(move || {
            let snap = project.arrangement.song_snapshot(project.target, v);
            offline::live_console(&project, &snap, rate, &heard, want.bpm, want.loop_start, want.loop_end)
        });
        match job {
            Ok(h) => self.live_job = Some((want, h)),
            Err(_) => self.live_built = Some(want),
        }
    }

    /// Dial slot `slot` of `track` changed: store, show, send to the engine.
    fn set_param(&mut self, track: TrackIx, slot: usize, v: f32) {
        let Some(Chan(chan)) = self.s.arrangement.with_untracked(|a| a.channel_of(track)) else { return };
        let dials = lane_dials(chan);
        let Some(&(pid, _)) = dials.get(slot) else { return };
        self.s.arrangement.update(|a| {
            let l = &mut a.lanes[track.0];
            let mut row = engine::Params::default();
            row.values[chan] = l.params;
            row.set(chan, pid, v.round() as i32);
            l.params = row.values[chan];
        });
        self.sync_tracks();
        if track.0 == self.s.lane_sel.get_untracked() {
            self.s.dials.update(|d| d[slot] = v);
        }
        self.sync_piano_lane_volume();
        let id = crate::params::registry(crate::params::Owner::Track { kind: chip::voice::VoiceKind::of_lane(chan), channel: true })
            .into_iter()
            .find(|p| crate::automation::target_of(p.id, chip::voice::VoiceKind::of_lane(chan)) == Some(chip::auto::AutoTarget::Chip(pid)))
            .map(|p| p.id);
        if let Some(id) = id {
            self.auto_touch_track(track, id, v.round());
        }
    }

    /// Batch 5: a track's control was moved by hand (`auto_touch`).
    fn auto_touch_track(&mut self, track: TrackIx, id: &str, v: f32) {
        if let Some(tid) = self.s.arrangement.with_untracked(|a| a.lanes.get(track.0).map(|l| l.id)) {
            self.auto_touch(automation::AutoOwner::Track(tid), id, v);
        }
    }

    /// A typed or reset value: a touch of its own, outside any gesture.
    /// Nothing of an earlier touch carries into it, or from it into the next
    /// one (a recording replaces what was there since its touch's last point).
    fn auto_touch_typed(&mut self, track: TrackIx, id: &str, v: f32) {
        self.auto_rec.clear();
        self.auto_touch_track(track, id, v);
        self.auto_rec.clear();
    }

    /// The track whose device shows instrument `inst`: the selected one.
    fn device_lane(&self, inst: instruments::InstId) -> Option<TrackIx> {
        let lane = self.s.lane_sel.get_untracked();
        self.s.arrangement.with_untracked(|a| lane < a.lanes.len() && a.current_instrument(lane) == inst).then_some(TrackIx(lane))
    }

    /// Macro `which` of the device's instrument was edited by hand: it
    /// overrides its automation, armed or not. An envelope replaces the whole
    /// macro with one held value, so a step drawn in it is no value to record.
    fn auto_touch_macro(&mut self, inst: instruments::InstId, which: usize) {
        let Some(track) = self.device_lane(inst) else { return };
        let Some((tid, kind)) = self.s.arrangement.with_untracked(|a| a.lanes.get(track.0).map(|l| (l.id, l.voice))) else { return };
        let id = match which {
            // The triangle's volume macro is its gate.
            0 if kind == chip::voice::VoiceKind::Triangle => "macro.gate",
            0 => "macro.volume",
            1 => "macro.arpeggio",
            2 => "macro.pitch",
            _ => "macro.duty",
        };
        self.override_by_hand(automation::AutoOwner::Track(tid), id);
    }

    /// Batch 5: a control moved by hand. **Armed** and playing: its
    /// automation is recorded while it's held (the reference's touch
    /// behaviour: from the gesture's start to now the envelope is replaced).
    /// **Not armed**, on an automated control: it overrides its automation
    /// (the lane turns grey, Re-Enable Automation lights) until re-enabled.
    fn auto_touch(&mut self, owner: automation::AutoOwner, id: &str, v: f32) {
        let key: automation::AutoKey = (owner, id.to_string());
        if self.s.arrangement.with_untracked(|a| automation::Automation::param_of(&a.lanes, owner, id).is_none()) {
            return;
        }
        let (playing, t) = self.s.transport.with_untracked(|tr| (tr.playing, tr.playhead_ticks.max(0.0) as u32));
        if self.s.auto_arm.get_untracked() && playing {
            let from = self.auto_rec.get(&key).copied();
            self.s.arrangement.update(|a| {
                let e = a.automation.edit(&key);
                // Touch: replace what was there since the last value of this
                // gesture (a loop wrap starts a new stretch).
                if let Some(f) = from.filter(|f| *f <= t) {
                    e.points.retain(|p| !(p.t > f && p.t <= t));
                }
                e.add(t, v);
                a.automation.overridden.remove(&key);
            });
            // Only a gesture's touch stays open (its end closes it): a reset,
            // a wheel notch or a click is a touch of its own.
            if self.gesture_depth > 0 {
                self.auto_rec.insert(key, t);
            }
            return;
        }
        self.override_by_hand(owner, id);
    }

    /// Overrides the automation of `owner`'s parameter `id`, if it has some
    /// (and has the parameter now), and says so.
    fn override_by_hand(&mut self, owner: automation::AutoOwner, id: &str) {
        let key: automation::AutoKey = (owner, id.to_string());
        let (known, has, overridden) = self.s.arrangement.with_untracked(|a| (automation::Automation::param_of(&a.lanes, owner, id).is_some(), a.automation.has(owner, id), a.automation.overridden.contains(&key)));
        if known && has && !overridden {
            self.s.arrangement.update(|a| {
                a.automation.override_key(&key);
            });
            if dev::enabled() {
                eprintln!("dev: automation overridden {id}");
            }
            let what = self.s.arrangement.with_untracked(|a| {
                let name = automation::Automation::param_of(&a.lanes, owner, id).map_or(id.to_string(), |p| p.name.to_string());
                match owner {
                    automation::AutoOwner::Track(t) => a.lanes.iter().find(|l| l.id == t).map_or(name.clone(), |l| format!("{}'s {name}", l.name)),
                    automation::AutoOwner::Main => format!("Main's {name}"),
                }
            });
            self.set_status(format!("{what} overrides its automation (moved by hand): Re-Enable Automation, in the transport, puts it back."));
        }
    }

    fn log_format(&self) {
        if dev::enabled() {
            let (r, b) = self.s.project_format.get_untracked();
            eprintln!("dev: project format {r} {b}");
        }
    }

    /// Runs the checker when what it reads changed (the notes, the tracks'
    /// channels, faders, pans and unison, automation, samples, the target,
    /// Main): the marks and the report follow every edit.
    ///
    /// Not while an edit is in progress (a drag, a gesture: T67): the marks
    /// stay as they were until it ends, then the result is checked once. The
    /// signal is set (and the marks redrawn) only when the result changed.
    fn sync_checker(&mut self) {
        let target = self.s.target.get_untracked();
        let (main_db, filter) = (self.s.master_db.get_untracked(), self.filter != FilterMode::Off);
        let busy = self.edit_in_progress();
        let before = self.checker.checks();
        let fresh = self.s.arrangement.with_untracked(|a| self.checker.sync(a, target, main_db, filter, busy)).is_some();
        // The ROM's CPU measure (RB1): when the song changed (the checker's
        // inputs, the tempo, the loop, mute and solo), on a worker.
        let key = {
            use std::hash::{Hash, Hasher};
            let tr = self.s.transport.get_untracked();
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (self.checker.checks(), tr.bpm.to_bits(), tr.loop_start_ticks.to_bits(), tr.loop_end_ticks.to_bits(), self.s.loop_on.get_untracked()).hash(&mut h);
            (self.clip_looping, self.loop_start_saved.to_bits(), self.loop_end_saved.to_bits()).hash(&mut h);
            self.s.mute.with_untracked(|m| m.hash(&mut h));
            self.s.solo.with_untracked(|m| m.hash(&mut h));
            h.finish()
        };
        let mut rom = self.rom_cpu.poll().is_some();
        if self.rom_cpu.needs(key, busy) {
            let p = (target != Target::None).then(|| self.project());
            rom |= self.rom_cpu.start(key, p).is_some();
        }
        if fresh || rom {
            self.s.checked.set(std::sync::Arc::new(rom_cpu::with(self.checker.checked(), self.rom_cpu.result())));
        }
        if dev::enabled() && self.checker.checks() != before {
            eprintln!("dev: checker checked ({} so far)", self.checker.checks());
        }
    }

    /// The NES side's marks (SN4 job 2), worked out again when the check,
    /// the side or the target changed (never per frame).
    fn sync_nes_marks(&mut self) {
        let checked = self.s.checked.get_untracked();
        let target = self.s.target.get_untracked();
        let key = (std::sync::Arc::as_ptr(&checked) as usize, self.side, target);
        if self.nes_key == Some(key) {
            return;
        }
        self.nes_key = Some(key);
        let m = self.s.arrangement.with_untracked(|a| nes_marks::of(a, &checked, target, self.side));
        if self.s.nes.with_untracked(|n| **n != m) {
            self.s.nes.set(std::sync::Arc::new(m));
        }
    }

    /// An edit is in progress: a gesture (a drag), or clips or notes being
    /// dragged (their overlaps resolve when it ends).
    fn edit_in_progress(&self) -> bool {
        self.gesture_depth > 0 || self.s.arrangement.with_untracked(|a| !a.editing.is_empty() || a.editing_notes.is_some())
    }

    /// Sends the track volumes to the engine when they changed (a fader
    /// drag, a typed value, undo, a project load).
    fn sync_gains(&mut self) {
        let g = self.s.arrangement.with_untracked(|a| a.gains(self.heard_target()));
        if g != self.sent_gains {
            self.sent_gains = g;
            self.send(Command::LaneGains(g));
        }
    }

    /// One TAP: the tempo from the last four intervals; a sequence is one
    /// undo step (the first change commits, later ones amend it).
    fn tap_at(&mut self, now: Instant) {
        let t = self.tap.tap(now);
        if t.restarted {
            self.tap_step = None;
        }
        let Some(bpm) = t.bpm else { return };
        let bpm = (bpm * 100.0).round() / 100.0;
        let bpm = bpm.clamp(Transport::MIN_BPM, Transport::MAX_BPM);
        self.send(Command::Bpm(bpm as f64));
        self.s.transport.update(|t| t.bpm = bpm);
        self.auto_touch(automation::AutoOwner::Main, tempo::ID, bpm);
        let d = self.doc();
        match self.tap_step {
            // Nothing else was committed since this sequence's step.
            Some(steps) if self.history.steps() == steps => {
                self.history.amend(d);
            }
            _ => {
                self.history.commit(d);
                self.tap_step = Some(self.history.steps());
            }
        }
        self.update_dirty();
        if dev::enabled() {
            eprintln!("dev: tap bpm {bpm:.2} undo steps {:?}", self.history.steps());
        }
    }

    fn dial_values(&self, track: TrackIx) -> [f32; MAX_DIALS] {
        let mut d = [0f32; MAX_DIALS];
        let Some((Chan(chan), p)) = self.track_params(track) else { return d };
        for (slot, (pid, _)) in lane_dials(chan).into_iter().enumerate() {
            d[slot] = p.get(chan, pid) as f32;
        }
        d
    }

    /// The channel of `track` (its controls' layout) and its controls in
    /// that channel's row.
    fn track_params(&self, track: TrackIx) -> Option<(Chan, engine::Params)> {
        self.s.arrangement.with_untracked(|a| {
            let l = a.lanes.get(track.0)?;
            let mut p = engine::Params::default();
            p.values[l.layout_chan().0] = l.params;
            Some((l.layout_chan(), p))
        })
    }

    /// Brings the engine in line with the tracks (once per pump tick, and
    /// right after a mute, solo or control change): the console's mute mask
    /// and channel controls (locked tracks), each studio track's live
    /// controls, a new rack when a studio track was added, removed, reordered
    /// or needs a bigger pool, the Main gain. Sends only what changed.
    /// Main's volume (dragged, reset or typed): clamped like a track's,
    /// -inf kept; an automation touch while recording.
    pub(crate) fn set_master_db(&mut self, db: f32) {
        let db = if db == f32::NEG_INFINITY { db } else { db.clamp(state::VOL_DB_MIN_TYPED, state::VOL_DB_MAX) };
        if self.s.master_db.get_untracked() != db {
            self.s.master_db.set(db);
            self.sync_tracks();
            self.update_dirty();
            self.auto_touch(automation::AutoOwner::Main, "main.gain", if db.is_finite() { db } else { automation::DB_FLOOR });
        }
    }

    fn sync_tracks(&mut self) {
        let (heard, mute, params) = self.s.arrangement.with_untracked(|a| {
            let heard = self.s.mute.with_untracked(|m| self.s.solo.with_untracked(|so| tracks::audible(a, m, so)));
            let t = self.heard_target();
            let mute = tracks::console_mute(a, t, &heard);
            // On the NES side a part with no voice is silent (d-2026-12-08-21).
            let heard = side::voiced(a, t, &heard);
            (heard, mute, a.console_params(t))
        });
        if self.sent_mute != Some(mute) {
            self.sent_mute = Some(mute);
            self.send(Command::Mute(mute));
            self.send(Command::Solo(0));
        }
        if self.sent_params != Some(params) {
            for lane in 0..engine::LANES {
                for &id in ParamId::for_lane(lane) {
                    let v = params.get(lane, id);
                    if self.sent_params.is_none_or(|old| old.get(lane, id) != v) {
                        self.send(Command::Param { lane: lane as u8, id, value: v as i8 });
                    }
                }
            }
            self.sent_params = Some(params);
        }
        // The rack: rebuilt only when the clips or the tracks changed (the
        // content key) and the shape then differs.
        let key = match self.pump_key {
            Some(k) => k,
            None => self.s.arrangement.with_untracked(|a| a.content_key(self.heard_target())),
        };
        // While an edit is in progress (a note or clip drag changes the key
        // every frame) the pools wait for the result: the commit changes the
        // key again (B4A-D26).
        let editing = self.s.arrangement.with_untracked(|a| !a.editing.is_empty() || a.editing_notes.is_some());
        if key != self.rack_key && !editing {
            self.rack_key = key;
            let shape = self.s.arrangement.with_untracked(|a| a.rack_shape(self.heard_target()));
            if shape != self.rack_shape {
                let rack = self.s.arrangement.with_untracked(|a| tracks::build_rack(&shape, &mut self.rack_ctls, a, &heard));
                self.rack_shape = shape;
                self.send(Command::Rack(rack));
            }
        }
        self.s.arrangement.with_untracked(|a| tracks::sync_ctls(&self.rack_ctls, a, &heard, &mut self.ctls_sent));
        // The tracks' and Main's audio effects, after the rack (DC3).
        let rate = self.engine.as_ref().map_or(render::SAMPLE_RATE, |e| e.sample_rate()) as f64;
        let t = self.heard_target();
        for c in self.s.arrangement.with_untracked(|a| self.fx_sync.sync(a, t, rate)) {
            self.send(c);
        }
        // XP3 (d-2026-12-10-39 4): the NES side (a console heard) bypasses
        // the whole of Main, as its export does (`offline::mixdown_fx`): the
        // editor plays the console mix there; the Studio side keeps Main.
        let bypass = t != Target::None;
        if self.sent_main_bypass != Some(bypass) {
            self.sent_main_bypass = Some(bypass);
            self.send(Command::MainBypass(bypass));
        }
        let g = state::db_to_gain(self.s.master_db.get_untracked());
        if self.sent_master != Some(g) {
            self.sent_master = Some(g);
            self.send(Command::MasterGain(g));
        }
    }

    /// Once per pump tick: keep the engine's song in step with the
    /// arrangement, free old snapshots, follow the selected lane, update the
    /// audio stats, and run the test hooks.
    fn sync_engine(&mut self) {
        self.poll_export();
        if self.audition_until.is_some_and(|t| Instant::now() >= t) {
            self.audition(None);
        }
        // MEM: the process's private memory, once a second (idle stays idle).
        if self.last_mem.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
            self.last_mem = Some(Instant::now());
            let frozen = dev::frozen_meters();
            self.s.mem_mb.set_if_changed(if frozen { Some(100) } else { perf::process_memory().map(|b| (b / (1024 * 1024)) as u32) });
        }
        // Selected lane follows the first selected clip.
        if let Some(l) = self
            .s
            .arrangement
            .with_untracked(|a| a.first_selected().map(|c| c.lane))
        {
            if l != self.s.lane_sel.get_untracked() {
                self.s.dials.set(self.dial_values(TrackIx(l)));
                self.s.lane_sel.set(l);
            }
        }
        let kept = self.detail_on_insert;
        if let Some(l) = self.s.arrangement.with_untracked(|a| if a.selection.is_empty() { detail_track(a, kept) } else { None }) {
            if l != self.s.lane_sel.get_untracked() {
                self.s.dials.set(self.dial_values(TrackIx(l)));
                self.s.lane_sel.set(l);
            }
        }
        let any = self.detail_wanted();
        // MS13: a panel that would open under the pointer waits until a
        // double-click can no longer land (`fit_rows`), so a double-click's
        // second click lands where the first did, not on the panel.
        let up = any && (self.s.inspector.get_untracked() || self.panel_fit.fit() || !self.pointer_under_panel);
        self.s.inspector.set_if_changed(up);
        let lit = self.s.arrangement.with_untracked(|a| lit_track(a, self.lane_clicked));
        self.s.lit_track.set_if_changed(lit);
        // Which dials an instrument overrides (cheap; set only on change).
        let lane = self.s.lane_sel.get_untracked();
        let st = match self.track_params(TrackIx(lane)) {
            Some((Chan(chan), p)) => self.s.arrangement.with_untracked(|a| state::dial_states(chan, &p, a.instruments.get(a.current_instrument(lane)))),
            None => Default::default(),
        };
        self.s.dial_state.set_if_changed(st);
        // DC5: the arrangement's tempo copy follows the transport (a tempo
        // change, undo, a song opened), before the checker and the key read it.
        let bpm = self.s.transport.with_untracked(|t| t.bpm);
        if self.s.arrangement.with_untracked(|a| a.bpm != bpm) {
            self.s.arrangement.update(|a| a.bpm = bpm);
        }
        self.sync_gains();
        self.sync_checker();
        self.sync_nes_marks();
        self.pump_key = Some(self.s.arrangement.with_untracked(|a| a.content_key(self.heard_target())));
        self.sync_tracks();
        let mut key = self.pump_key.take().unwrap_or_default();
        // Test B: scripted edits through the same model operations.
        if self.tests.auto_edit {
            let mut dial = None;
            self.s
                .arrangement
                .update(|a| dial = self.tests.auto_edit(a));
            if let Some((lane, pid, v)) = dial {
                let track = TrackIx(lane);
                // Past the last track the row's number stands for a channel
                // (as before T14; `set_param` then does nothing).
                let Chan(chan) = self.s.arrangement.with_untracked(|a| a.channel_of(track)).unwrap_or(Chan(lane));
                if let Some(slot) = lane_dials(chan).iter().position(|(p, _)| *p == pid) {
                    self.set_param(track, slot, v as f32);
                }
            }
            if let Some((mute, lane)) = self.tests.auto_mute() {
                if let Some(id) = self.s.arrangement.with_untracked(|a| a.lanes.get(lane).map(|l| l.id)) {
                    let sig = if mute { self.s.mute } else { self.s.solo };
                    sig.update(|m| m.toggle(id));
                    // Never leave a solo on for long: it would silence the test.
                    if !mute && self.s.solo.with_untracked(|so| so.0.len() > 1) {
                        self.s.solo.set(tracks::TrackSet::default());
                    }
                    self.sync_tracks();
                }
            }
        }
        if self.tests.auto_edit {
            // The scripted edit may have changed the song since the key.
            key = self.s.arrangement.with_untracked(|a| a.content_key(self.heard_target()));
        }
        // Listen to my original (SN5): plays the part as written until the
        // transport stops; the song itself never changes.
        if self.listening.is_some() && !self.s.transport.with_untracked(|t| t.playing) {
            self.listening = None;
        }
        let listen_lane = self.listening.and_then(|id| self.s.arrangement.with_untracked(|a| a.lanes.iter().position(|l| l.id == id)));
        if let Some(l) = listen_lane {
            key = key.rotate_left(17) ^ (0x9e37_79b9_7f4a_7c15 ^ l as u64);
        }
        // Listen in the fix list (SN4): the same, until the transport stops.
        if self.fix_listen.is_some() && !self.s.transport.with_untracked(|t| t.playing) {
            self.end_fix_listen();
        }
        if let Some((r, c, _)) = &self.fix_listen {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (r.key, *c).hash(&mut h);
            key = key.rotate_left(23) ^ h.finish();
        }
        let heard = self.heard_target();
        let Some(e) = self.engine.as_mut() else { return };
        e.collect_garbage();
        if key != self.song_key {
            self.song_key = key;
            self.song_version += 1;
            let v = self.song_version;
            let t = heard;
            let bpm = self.s.transport.with_untracked(|t| t.bpm);
            let fix = self.fix_listen.as_ref().map(|f| (f.0.clone(), f.1));
            let preview = fix.map(|(r, c)| std::sync::Arc::new(self.s.arrangement.with_untracked(|a| fixes::preview(a, &r, c, bpm))));
            if let Some(f) = self.fix_listen.as_mut() {
                f.2 = preview.clone();
            }
            let snap = match preview {
                Some(b) => b.song_snapshot(t, v),
                None => self.s.arrangement.with_untracked(|a| match listen_lane.and_then(|l| parts::with_original(a, l)) {
                    Some(b) => b.song_snapshot(t, v),
                    None => a.song_snapshot(t, v),
                }),
            };
            e.send_song(snap);
        }
        self.sync_live_console();
        let Some(e) = self.engine.as_mut() else { return };
        // After the song that carries the audition instrument.
        if let Some((lane, pitch)) = self.pending_audition.take() {
            e.send(Command::Audition { lane: lane as u8, pitch });
        }
        // Status: a few times a second is plenty.
        let now = Instant::now();
        if self
            .last_audio_stats
            .is_none_or(|t| now - t > Duration::from_millis(250))
        {
            self.last_audio_stats = Some(now);
            use std::sync::atomic::Ordering::Relaxed;
            let sh = e.shared();
            let (_, mean, p99, max) = sh.callback_cost();
            // CPU pill: mean callback time, % of the buffer period.
            if self
                .last_load
                .is_none_or(|t| now - t >= Duration::from_secs(1))
            {
                self.last_load = Some(now);
                // At least 1% once audio runs, so the pill never reads "0%".
                let pct = (mean.round() as u32).clamp(1, 999);
                self.s.audio_load.set_if_changed((pct, e.sample_rate()));
            }
            let running = sh.stream_running.load(Relaxed);
            let stats = AudioStats {
                device: e.device_info(),
                running,
                filter: self.filter.label(),
                filter_auto: !self.filter_manual,
                frames_per_cb: sh.cb_frames_last.load(Relaxed),
                latency_ms: sh.position().map_or(0.0, |p| p.latency_ns as f32 / 1e6),
                cb_mean: mean as f32,
                cb_p99: p99 as f32,
                cb_max: max as f32,
                underruns: sh.underruns(),
                overruns: sh.xrun_overrun.load(Relaxed),
                edits: sh.edits_applied.load(Relaxed),
                edit_tick_ms: sh.edit_to_tick_max_ns.load(Relaxed) as f32 / 1e6,
            };
            // After a device change, say where the sound went, for a few
            // seconds (ENGINE-macos.md, test H).
            let generation = sh.generation.load(Relaxed);
            let mut moved_to = None;
            if running && generation > self.audio_generation {
                moved_to = audio_text::moved(e, self.audio_generation == 0);
                self.audio_generation = generation;
            }
            let out = if running { e.device_info().split(" · ").next().unwrap_or("?").to_string() } else { "No output".to_string() };
            self.s.out_device.set_if_changed(out);
            // Persistent problems stay on the status bar until resolved
            // (polish 2 §6.4): no device, a device that won't open, and
            // dropouts (until 10 s pass without one).
            let msg: String = match sh.device_error.load(Relaxed) {
                _ if running => String::new(),
                code => audio_text::problem(code, &e.device_info()),
            };
            if stats.underruns > self.underruns_seen.0 {
                self.underruns_seen = (stats.underruns, Some(now));
            }
            let dropouts = self.underruns_seen.1.is_some_and(|t| now.duration_since(t) < DROPOUT_HOLD);
            let mut problems = Vec::new();
            // Dev hook: `CARTWAVE_FAKE_PROBLEM=text` shows a persistent problem
            // (the status bar's screenshots and tests).
            if let Some(t) = dev::var("CARTWAVE_FAKE_PROBLEM") {
                problems.push(t);
            }
            if !msg.is_empty() {
                problems.push(msg.clone());
            }
            if dropouts && running {
                problems.push(format!("Audio dropouts: {} buffer underruns so far. A larger buffer (Settings > Audio) helps.", self.underruns_seen.0));
            }
            // What sounds different on the NES is a warning on the NES side
            // only: the Studio side plays everything and warns of nothing
            // (Studio | NES spec §2; SN10).
            if self.s.side.get_untracked() != crate::parts::Side::Studio {
                // Batch 4a §5.5: a project over its console's voices (an old
                // file can arrive that way) is a persistent problem. A part on
                // a voice the console lacks is silent on the NES side since
                // SN4 job 3 (NW2).
                let chip = self.s.target.get_untracked();
                let b = self.s.arrangement.with_untracked(|a| tracks::budget(a, chip));
                if b.over() {
                    problems.push(budget_line(chip, &b));
                }
                // T45: the checker's marks (phase A spec §3), in words, no
                // rule IDs (those are in the report's Details…).
                problems.extend(checker_lines(&self.s.checked.get_untracked().report));
            }
            self.s.problems.set_if_changed(problems);
            let _ = &self.device_notice;
            // The stats change on every refresh and only the F3 overlay shows
            // them: publishing them while it is hidden would draw a frame every
            // 250 ms and keep the pump fast, so the app would never go idle.
            if self.s.stats.with_untracked(|s| s.visible) {
                self.s.audio.set_if_changed(stats);
            }
            self.s.audio_msg.set_if_changed(msg);
            // A non-urgent message: where the sound went after a device change.
            if let Some(text) = moved_to {
                self.set_status(text);
            }
        }
    }

    /// Passes the frame-rate cap to the backend. The pump stays at 4 ms for
    /// every cap: neither a shorter pump at 320 Hz nor a half-frame pump at
    /// 60 fps lowered CPU (PERF-macos.md §7).
    fn apply_frame_cap(&mut self, cx: &mut EventContext) {
        let display_hz = cx.display_refresh_rate();
        if self.applied == Some((self.cap, display_hz)) {
            return;
        }
        self.applied = Some((self.cap, display_hz));
        self.tests.display_hz = display_hz;
        cx.set_max_frame_rate(self.cap.max_fps());
        let cap = self.cap;
        self.s.stats.update(|s| {
            s.cap = cap;
            s.display_hz = display_hz;
        });
    }

    /// Runs the pump fast only while something animates; idle wakes it rarely.
    fn adapt_pump(&mut self, cx: &mut EventContext, ft: &FrameTimings) {
        const STAY_FAST: Duration = Duration::from_millis(250);
        let now = Instant::now();
        if ft.presented_at.is_some_and(|t| now - t < STAY_FAST) {
            self.last_activity = self.last_activity.max(ft.presented_at.unwrap_or(now));
        }
        let playing = self.s.transport.with_untracked(|t| t.playing);
        let fast = playing || self.tests.auto_edit || now - self.last_activity < STAY_FAST;
        self.set_pump(cx, fast);
    }

    fn set_pump(&mut self, cx: &mut EventContext, fast: bool) {
        if fast != self.pump_fast {
            self.pump_fast = fast;
            let interval = if fast { ANIMATION_PUMP } else { IDLE_PUMP };
            cx.modify_timer(self.pump, |t| {
                t.set_interval(interval);
            });
        }
    }

    /// Folds the backend's timings for newly presented frames into the F3
    /// stats and the optional frame log.
    fn record_frame_stats(&mut self, ft: &FrameTimings, playhead: f64) {
        self.cpu.update();
        if ft.frame_count == self.last_frame_seen {
            return;
        }
        self.last_frame_seen = ft.frame_count;
        let spans = perf::take_spans();
        let custom: Duration = spans.iter().sum();
        let _ = custom;
        self.frame_log.log(ft, &spans, playhead);

        let now = Instant::now();
        let interval_ms = ft.interval.map(|d| d.as_secs_f32() * 1000.0).unwrap_or(0.0);
        self.recent.push_back((now, interval_ms));
        while self
            .recent
            .front()
            .is_some_and(|(t, _)| now - *t > Duration::from_secs(1))
        {
            self.recent.pop_front();
        }
        let clock = if now - self.clock_counts.2 >= Duration::from_secs(1) {
            let c = (self.clock_counts.0, self.clock_counts.1);
            self.clock_counts = (0, 0, now);
            Some(c)
        } else {
            None
        };
        if !self.s.stats.with_untracked(|s| s.visible) {
            return;
        }
        let worst = self.recent.iter().map(|r| r.1).fold(0.0, f32::max);
        let phases = [
            ft.events,
            ft.style,
            ft.layout,
            ft.make_current,
            ft.draw,
            ft.flush,
            ft.present,
        ];
        let count = self.s.arrangement.with_untracked(|a| a.clips.len());
        let cpu = self.cpu.percent;
        let smooth = |old: f32, new: f32| {
            if old == 0.0 {
                new
            } else {
                old * 0.92 + new * 0.08
            }
        };
        self.s.stats.update(|s| {
            s.frame_ms = smooth(s.frame_ms, interval_ms);
            s.worst_ms = worst;
            for (o, d) in s.phases_ms.iter_mut().zip(phases) {
                *o = smooth(*o, d.as_secs_f32() * 1000.0);
            }
            for (o, d) in s.spans_ms.iter_mut().zip(spans) {
                *o = smooth(*o, d.as_secs_f32() * 1000.0);
            }
            s.cpu_percent = cpu;
            s.clip_count = count;
            s.frames = ft.frame_count;
            if let Some((audio, local)) = clock {
                s.clock_audio = audio;
                s.clock_local = local;
            }
        });
    }
}

/// Animation pump interval. Must be shorter than a frame; the model still
/// advances only once per presented frame (see `AppState::tick`).
const ANIMATION_PUMP: Duration = Duration::from_millis(4);
/// How long an arrow-key audition in the browser sounds.
pub(crate) const AUDITION_BRIEF: Duration = Duration::from_millis(600);
/// Pump interval while nothing animates (meter decay etc. still settles).
const IDLE_PUMP: Duration = Duration::from_millis(50);
/// How long the window's size and place hold still before they are saved
/// (WN-07): a drag saves a few times a second at most, and a kill soon
/// after a resize still finds the new size.
const WINDOW_SETTLE: Duration = Duration::from_millis(250);

/// A wrapper that carries a control's tooltip: vizia never hovers a
/// disabled view, so a disabled button's "why" goes on this instead (I4).
/// The status bar's hover help for a view (polish 2 §6.5): one line while
/// the mouse is over it.
///
/// Every control says what it does on hover, and a disabled one says why
/// (I4, F-34), here: there are no tooltips (VISION.md principle 3, Batch 4b
/// G9). `help_fn` computes the line when the mouse arrives (it may depend on
/// the state).
pub trait HelpExt {
    fn help(self, text: impl Into<String>) -> Self;
    fn help_fn(self, text: impl Fn() -> String + Send + Sync + 'static) -> Self;
}

impl<V: View> HelpExt for Handle<'_, V> {
    fn help(self, text: impl Into<String>) -> Self {
        let t: String = text.into();
        let end = t.clone();
        self.on_hover(move |cx| cx.emit(AppEvent::HoverHelp(t.clone()))).on_hover_out(move |cx| cx.emit(AppEvent::HoverHelpEnd(end.clone())))
    }

    fn help_fn(self, text: impl Fn() -> String + Send + Sync + 'static) -> Self {
        let text = std::sync::Arc::new(text);
        let end = text.clone();
        self.on_hover(move |cx| cx.emit(AppEvent::HoverHelp(text()))).on_hover_out(move |cx| cx.emit(AppEvent::HoverHelpEnd(end())))
    }
}

/// What File > Save asks before it saves over the open file
/// (d-2026-12-07c-13), if anything: the question (its first button is
/// [`file::SAVE_AS_BUTTON`]) and the status when nothing was saved. A file
/// from an older format asks with its own words; saving `p` over a file
/// whose format it would raise (`file_version`: the file's; a device added
/// to a format 13 song makes it format 14, which a build that reads format
/// 13 refuses) says that reason: the song isn't old, its device chain is new.
fn save_question(older_format: bool, file_version: Option<u32>, p: &file::Project, name: &str) -> Option<(String, String)> {
    if older_format {
        return Some((file::older_format_question(name), format!("Not saved: \"{name}\" is from an older Cartwave. Use Save As to keep the original.")));
    }
    file_version.filter(|&v| file::save_upgrades(v, p)).map(|_| {
        (
            format!(
                "Saving \"{name}\" adds its device chain, which older versions of Cartwave can't open.\n\nSave a copy with Save \
                 As to keep this file as it is, so it still opens in older versions."
            ),
            format!("Not saved: saving \"{name}\" would add its device chain, which older versions of Cartwave can't open. Use Save As to keep this file as it is."),
        )
    })
}

pub fn tip_wrap<'a>(cx: &'a mut Context, content: impl FnOnce(&mut Context)) -> Handle<'a, HStack> {
    HStack::new(cx, content).width(Auto).height(Auto).class("tip-wrap")
}


/// How long the pointer rests before a tooltip shows.
pub const TOOLTIP_DELAY: Duration = Duration::from_millis(500);

/// Registers the bundled fonts with vizia's text system (for stylesheet text).
pub fn register_fonts(cx: &mut Context) {
    use views::gfx::*;
    for f in [
        INTER_REGULAR,
        INTER_MEDIUM,
        INTER_SEMIBOLD,
        INTER_BOLD,
        MONO_REGULAR,
        MONO_MEDIUM,
    ] {
        cx.add_font_mem(f);
    }
}

/// Adds the main stylesheet. Debug builds read it from disk so F5 hot-reloads it.
pub fn add_styles(cx: &mut Context) {
    #[cfg(debug_assertions)]
    {
        let path =
            std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/src/theme/style.css"));
        cx.add_stylesheet(path).expect("stylesheet");
    }
    #[cfg(not(debug_assertions))]
    cx.add_stylesheet(include_style!("src/theme/style.css"))
        .expect("stylesheet");
}

/// Builds the whole UI into the current context. Works for any window host.
pub fn build_ui(cx: &mut Context) {
    build_ui_with(cx, true);
}

/// [`build_ui`], with or without the audio engine. The headless UI tests
/// build the app without it (`headless::app`, EN2): no test opens the
/// machine's audio output, whatever the environment says.
pub(crate) fn build_ui_with(cx: &mut Context, with_engine: bool) {
    register_fonts(cx);
    add_styles(cx);
    cx.emit(EnvironmentEvent::SetTooltipDelay(TOOLTIP_DELAY));
    dev::log_mouse(cx);
    state_out::track_cursor(cx);
    hover::find_view_on_return(cx);
    help_line::install(cx);

    // The default chip; the default output filter follows it.
    let chip = Target::FamicomVrc6;
    let mut settings = file::load_settings();
    // Dev hook: `CARTWAVE_OVERVIEW=0` starts with the Overview hidden (the
    // earlier scenario suites' coordinates; not saved unless changed).
    if dev::var("CARTWAVE_OVERVIEW").is_some_and(|v| v == "0") {
        settings.show_overview = false;
    }
    let s = Signals {
        // Opens with nothing selected: the full-height arrangement of the prototype.
        arrangement: Signal::new({
            let mut a = state::Arrangement { selection: Vec::new(), ..mock::demo_arrangement() };
            a.use_default_grid(&settings.arrangement_grid);
            a
        }),
        transport: Signal::new(Transport {
            playing: false,
            record_armed: false,
            bpm: Transport::DEFAULT_BPM,
            playhead_ticks: 0.0,
            loop_end_ticks: (32 * TICKS_PER_BAR) as f64,
            loop_start_ticks: 0.0,
        }),
        meters: Signal::new(Meters::default()),
        dials: Signal::new([0.0; MAX_DIALS]),
        dial_state: Signal::new([state::DialState::default(); MAX_DIALS]),
        lane_sel: Signal::new(usize::MAX),
        lane_heads: Signal::new(Default::default()),
        mute: Signal::new(tracks::TrackSet::default()),
        solo: Signal::new(tracks::TrackSet::default()),
        master_db: Signal::new(0.0),
        master_peak: Signal::new(0.0),
        midi_drag: Signal::new(None),
        view_mixer: Signal::new(false),
        mixer_scroll: Signal::new(0.0),
        mixer_vscroll: Signal::new(0.0),
        mixer_detail: Signal::new(false),
        auto_arm: Signal::new(false),
        // Until the first tick reads the window's width, what any window fits.
        bar_fit: Signal::new(views::barfit::fit(TOPBAR_MIN_W as f32, views::barfit::auto_keys())),
        export_key: Signal::new(views::barfit::export_key(TOPBAR_MIN_W as f32, views::barfit::auto_keys())),
        track_drag: Signal::new(None),
        row_edge: Signal::new(None),
        out_device: Signal::new("No output".into()),
        audio: Signal::new(AudioStats::default()),
        audio_msg: Signal::new(String::new()),
        target: Signal::new(chip),
        side: Signal::new(parts::Side::default()),
        checked: Signal::new(std::sync::Arc::new(checker::adapter::Checked::default())),
        stats: Signal::new(FrameStats::default()),
        frame: Signal::new(0),
        stress: Signal::new(false),
        piano: Signal::new(PianoState {
            grid: notes::Grid::from_label(&settings.piano_grid),
            follow: settings.follow_playhead,
            ..PianoState::default()
        }),
        piano_open: Signal::new(false),
        piano_pane_h: Signal::new(PIANO_PANE_DEFAULT),
        inspector_h: Signal::new(theme::tokens::DEVICE_PANE_H),
        lit_track: Signal::new(None),
        lane_scroll: Signal::new(0.0),
        lane_scroll_max: Signal::new(0.0),
        follow_paused: Signal::new(false),
        follow_why: Signal::new(FollowWhy::Scroll),
        time_sel: Signal::new(None),
        menu: Signal::new(None),
        menubar: Signal::new(menubar::Nav::default()),
        menubar_state: Signal::new(menus::MenuState::default()),
        file_path: Signal::new(String::new()),
        status: Signal::new(String::new()),
        recovery_offer: Signal::new(false),
        save_question: Signal::new(None),
        voice_table: Signal::new(None),
        audio_load: Signal::new((0, 0)),
        filter_label: Signal::new(""),
        loop_on: Signal::new(true),
        inspector: Signal::new(false),
        browser_open: Signal::new(settings.browser_open),
        browser_query: Signal::new(String::new()),
        browser_sel: Signal::new(None),
        drag_preset: Signal::new(None),
        user_presets: Signal::new(user_presets::load()),
        picker: Signal::new(None),
        browser_reveal: Signal::new(None),
        collections_rev: Signal::new(0),
        export_dlg: Signal::new(None),
        report_open: Signal::new(false),
        fix_open: Signal::new(false),
        fix_choices: Signal::new(Vec::new()),
        fix_listening: Signal::new(None),
        fix_scroll: Signal::new(0.0),
        fix_goto: Signal::new(None),
        nes: Signal::new(Default::default()),
        export_details: Signal::new(Vec::new()),
        dirty: Signal::new(false),
        modal: Signal::new(None),
        settings: Signal::new(settings.clone()),
        audio_devices: Signal::new(Vec::new()),
        audio_info: Signal::new(String::new()),
        filter_state: Signal::new((FilterMode::default_for(chip == Target::FamicomVrc6), true)),
        recovery_msg: Signal::new(""),
        rename: Signal::new(None),
        guide: Signal::new(false),
        header: Signal::new(views::header_layout::HeaderLayout::of(&settings)),
        hover_help: Signal::new(String::new()),
        problems: Signal::new(Vec::new()),
        project_format: Signal::new((file::DEFAULT_PROJECT_RATE, file::DEFAULT_BIT_DEPTH)),
        mem_mb: Signal::new(if dev::frozen_meters() { Some(100) } else { perf::process_memory().map(|b| (b / (1024 * 1024)) as u32) }),
    };
    views::chrome::menu_tab(cx, s.menu);

    // Dev hook: a persistent problem shown from the start (also kept while
    // the engine reports its own; see `sync_engine`).
    if let Some(t) = dev::var("CARTWAVE_FAKE_PROBLEM") {
        s.problems.set(vec![t]);
    }

    // Animation pump; frames themselves are paced by vsync (see PERF.md).
    let timer = cx.add_timer(ANIMATION_PUMP, None, |cx, action| {
        if let TimerAction::Tick(_) = action {
            cx.emit(AppEvent::Tick);
        }
    });
    cx.start_timer(timer);

    let tests = testing::Tests::from_env();
    let mut state = AppState {
        s,
        rng: Rng::new(7),
        last_tick: None,
        pane_before_full: None,
        last_frame_advanced: 0,
        was_playing: false,
        follow_pause_told: false,
        pump: timer,
        pump_fast: true,
        last_activity: Instant::now(),
        recent: std::collections::VecDeque::with_capacity(128),
        last_frame_seen: 0,
        cpu: perf::CpuMeter::default(),
        frame_log: perf::FrameLog::from_env(),
        cap: FrameCap::from_setting(settings.frame_cap),
        applied: None,
        engine: None,
        sent_params: None,
        sent_mute: None,
        rack_shape: Vec::new(),
        fx_sync: devices::engine_map::FxSync::new(),
        rack_ctls: Vec::new(),
        midi_plan: None,
        last_drag_log: None,
        midi_pending: None,
        rack_key: 0,
        pump_key: None,
        sent_master: None,
        sent_main_bypass: None,
        hwnd: None,
        conflicts_seen: Vec::new(),
        song_key: 0,
        song_version: 0,
        live_sent: LiveInputs::default(),
        live_built: None,
        live_job: None,
        filter: tests
            .filter
            .unwrap_or(FilterMode::default_for(chip == Target::FamicomVrc6)),
        filter_manual: tests.filter.is_some(),
        side: parts::Side::default(),
        nes_key: None,
        listening: None,
        fix_listen: None,
        older_format: false,
        file_version: None,
        first_start: false,
        note_ons: [0; 8],
        studio_note_ons: Vec::new(),
        meters_next: state::Meters::default(),
        tick_levels: Vec::new(),
        tick_fire: Vec::new(),
        ctls_sent: Vec::new(),
        light_due: [None; 8],
        last_audio_stats: None,
        audio_generation: 0,
        device_notice: None,
        tests,
        clock_counts: (0, 0, Instant::now()),
        history: History::new(Doc::of(&s.arrangement.get_untracked(), 150.0, instruments::default_params())),
        gesture_depth: 0,
        clipboard: Vec::new(),
        recovery: Recovery::new(),
        session_lock: None,
        last_autosave: Instant::now(),
        structure: 0,
        noted_unsaved: None,
        recovery_why: None,
        autosave: Default::default(),
        status_until: None,
        loop_end_saved: (32 * TICKS_PER_BAR) as f64,
        loop_start_saved: 0.0,
        clip_looping: false,
        last_load: None,
        pending_audition: None,
        export_job: None,
        audition_lane: None,
        text_edit: None,
        draw_hold: draw_hold::DrawHold::default(),
        editor: Ctx::Arrangement,
        detail_on_insert: false,
        lane_clicked: false,
        saved: s.arrangement.with_untracked(|a| saved::Saved::of(a, Doc::of(a, 150.0, instruments::default_params()), Extras {
            target: chip,
            filter: FilterMode::default_for(true),
            filter_auto: true,
            loop_start: 0,
            loop_end: 0,
            loop_on: true,
            mute: tracks::TrackSet::default(),
            solo: tracks::TrackSet::default(),
            master_db: 0.0,
            format: (file::DEFAULT_PROJECT_RATE, file::DEFAULT_BIT_DEPTH),
        })),
        quitting: false,
        save_q: Default::default(),
        title: String::new(),
        settings,
        #[cfg(feature = "menus")]
        menus: None,
        menus_tried: false,
        window_place_seen: None,
        window_geometry_since: None,
        window_checked: false,
        audio_switch: None,
        clip_board: None,
        zoom_back: Vec::new(),
        rows_back: None,
        rows_kept: Vec::new(),
        panel_fit: state::PanelFit::default(),
        pointer_under_panel: false,
        stop_point: 0.0,
        rename_text: String::new(),
        preset_rename_at: (0.0, 0.0),
        scale: 1.0,
        window_logical: (MIN_WINDOW_SIZE.0 as f32, MIN_WINDOW_SIZE.1 as f32),
        audition_until: None,
        colour_preview: edit::ColourPreview::default(),
        last_mem: None,
        tap: tap::TapTempo::default(),
        tap_step: None,
        preset_step: None,
        detail_clip: None,
        auto_steps: None,
        auto_over: None,
        bpm_rename_at: (0.0, 0.0, 0.0),
        sent_gains: [1.0; 8],
        checker: Default::default(),
        rom_cpu: Default::default(),
        underruns_seen: (0, None),
        auto_rec: Default::default(),
        state_out: state_out::Writer::from_env(),
    };
    // Another Cartwave running on this data folder (FX5): its marker is a
    // live session, not a crash, and its copy is not this one's to offer,
    // replace or remove. This one then runs without crash recovery.
    match state.recovery.as_ref().map(|r| r.claim()) {
        Some(file::Claim::Ours(lock)) => state.session_lock = lock,
        Some(file::Claim::InUse) => state.recovery = None,
        None => {}
    }
    state.recovery_why = state.recovery.as_ref().and_then(|r| r.start_session());
    match state.recovery_why {
        Some(file::LastSession::Crashed) => {
            state.s.recovery_msg.set(RESTORE_AFTER_CRASH);
            state.s.recovery_offer.set(true);
        }
        Some(file::LastSession::UnsavedQuit) => {
            state.s.recovery_msg.set(RESTORE_AFTER_UNSAVED_QUIT);
            state.s.recovery_offer.set(true);
        }
        None => {}
    }
    state.s.filter_label.set(state.filter.label());
    state.s.filter_state.set((state.filter, !state.filter_manual));
    if with_engine {
        state.start_engine();
    }
    state.apply_test_project();
    state.mark_saved();
    // The start state is the first undo state (nothing to undo yet).
    let d = state.doc();
    state.history.reset(d);
    state.build(cx);

    VStack::new(cx, |cx| {
        // Linux: the in-window menu bar above the control bar.
        views::menubar::strip(cx, s);
        top_bar(cx, s);
        // The main area (polish 2 §5): browser, track headers and lanes in
        // the order Settings ▸ Look & Feel picks; rebuilt when it changes.
        // The mixer view replaces the headers and lanes in place (Batch 4b §7).
        let order = Memo::new(move |_| (s.settings.with(|st| (st.headers_right, st.browser_right, st.show_overview)), s.view_mixer.get()));
        Binding::new(cx, order, move |cx| {
            let ((headers_right, browser_right, overview), mixer) = order.get();
            HStack::new(cx, |cx| {
                let browser_side = |cx: &mut Context| {
                    Element::new(cx)
                        .class("col-divider")
                        .display(s.browser_open.map(|o| if *o { Display::Flex } else { Display::None }));
                };
                if !browser_right {
                    browser(cx, s);
                    browser_side(cx);
                }
                if mixer {
                    views::mixer::build(cx, s);
                }
                if !mixer {
                // The NES banner is in row 2 (MS12), not here: the lanes
                // never move when it comes and goes.
                VStack::new(cx, |cx| {
                    HStack::new(cx, |cx| {
                        if !headers_right {
                            track_headers(cx, s, overview);
                        }
                        VStack::new(cx, |cx| {
                            if overview {
                                views::overview::Overview::new(cx, s);
                            }
                            Ruler::new(cx, s).height(Pixels(theme::tokens::RULER_HEIGHT));
                            ArrangementView::new(cx, s).id("arrangement");
                            // The Main track's lane, pinned under the lanes (§7).
                            views::main_track::MainLane::new(cx, s);
                            views::main_track::MainShadow::pinned(cx, s);
                        })
                        .width(Stretch(1.0))
                        .overflow(Overflow::Hidden);
                        if headers_right {
                            track_headers(cx, s, overview);
                        }
                    })
                    .height(Stretch(1.0));
                })
                // Not clipped: a clip here put the 64 headers of the stress
                // song inside a clip layer, +650 k instructions a frame.
                .width(Stretch(1.0));
                }
                if browser_right {
                    browser_side(cx);
                    browser(cx, s);
                }
            })
            .class("main")
            .height(Memo::new(move |_| {
                if s.piano_open.get() && !(s.view_mixer.get() && !s.mixer_detail.get()) {
                    // Piano roll open: the arrangement gets the height the split
                    // handle sets (its lanes scroll) and the piano roll the rest.
                    let ov = if s.settings.with(|st| st.show_overview) { theme::tokens::OVERVIEW_HEIGHT } else { 0.0 };
                    Pixels(theme::tokens::RULER_HEIGHT + ov + s.piano_pane_h.get())
                } else {
                    Stretch(1.0)
                }
            }))
            .overflow(Overflow::Hidden);
        });
        // Bottom panel: the piano roll while a clip is open, else the device
        // inspector while a clip is selected, else nothing (the prototype's
        // full-height arrangement).
        // In the mixer view the pane shows only while its Detail View is on
        // (Batch 5 A1).
        let pane = Memo::new(move |_| (s.piano_open.get(), s.view_mixer.get() && !s.mixer_detail.get()));
        Binding::new(cx, pane, move |cx| {
            let (piano, hidden) = pane.get();
            if hidden {
                return;
            }
            if piano {
                SplitHandle::new(cx, s);
                piano_panel(cx, s);
            } else {
                Binding::new(cx, s.inspector, move |cx| {
                    if s.inspector.get() {
                        device_panel(cx, s);
                    }
                });
            }
        });
        // The status bar along the window's bottom (polish 2 §6).
        if status_bar_shown() {
            views::statusbar::StatusBar::new(cx, s);
        }
        notice(cx, s);
        views::rename::build(cx, s);
        views::export_dialog::build(cx, s);
        views::report::build(cx, s);
        views::fix_list::build(cx, s);
        views::restore::build(cx, s);
        views::voice_table::build(cx, s);
        views::modal::build(cx, s);
        // The device's preset picker (§6).
        views::picker::build(cx, s);
        // Cartwave's own save question (LX10), above every dialog.
        save_question::build(cx, s);
        // Menus open above the modal panels too (Settings' colour grid).
        context_menu(cx, s);
        // The menu bar's open menu, above everything.
        views::menubar::layer(cx, s);
    })
    .class("shell");

    StatsOverlay::new(cx, s);
    DragGhost::new(cx, s);

    // The app is up: the pre-rename app-data folder kept as a backup goes
    // after the launch following its move (RENAME.md, `file::migrate_data_dir`).
    if let Some(old) = file::confirm_data_migration() {
        eprintln!("Removed the old app-data folder {} (moved to {})", shown::path(&old), file::data_dir().map(|d| shown::path(&d)).unwrap_or_default());
    }
}

impl AppState {
    /// Starts the audio engine and sends it the initial state.
    fn start_engine(&mut self) {
        if engine::env::var("CARTWAVE_AUDIO").is_some_and(|v| v == "0") {
            return;
        }
        let e = Engine::start(self.engine_config());
        self.engine = Some(e);
        if self.tests.stress {
            self.s.arrangement.set(mock::stress_arrangement());
            self.s.stress.set(true);
        } else if self.tests.heavy {
            self.s.arrangement.set(mock::heavy_arrangement());
        }
        let tr = self.s.transport.get_untracked();
        self.send(Command::Bpm(tr.bpm as f64));
        self.send(Command::LoopEnd(self.engine_loop_end(tr.loop_end_ticks)));
        self.send(Command::Filter(self.filter));
        if let Some(g) = self.tests.gain {
            self.send(Command::Gain(g));
        }
        let vrc6 = self.heard_target() == Target::FamicomVrc6;
        self.send(Command::Vrc6(vrc6));
        self.send_all_params();
        if self.tests.pilot || self.tests.avsync || self.tests.matching {
            // Batch 4c's audio gate: the engine's copy of its output, for the
            // reference match (ENGINE.md §7a).
            let tap = self.tests.matching.then_some(self.engine.as_ref()).flatten().map(|e| {
                let tap = std::sync::Arc::new(engine::testkit::OutputTap::new(1 << 20));
                let _ = e.shared().tap.set(tap.clone());
                (tap, e.sample_rate())
            });
            match engine::testkit::Loopback::start_with(
                self.tests.pilot.then_some(engine::testkit::pilot_hz()),
                tap,
            ) {
                Ok(lb) => {
                    self.tests.loopback = Some(lb);
                    self.tests.match_t0 = self.tests.elapsed();
                }
                Err(err) => eprintln!("loopback: {err}"),
            }
            if self.tests.pilot {
                self.send(Command::TestPilot(engine::testkit::pilot_hz()));
            }
            if self.tests.matching {
                self.send(Command::TestMarker(true));
            }
        }
        if self.tests.avsync {
            // One-bar loop, music muted, a click at mid-bar.
            self.s
                .transport
                .update(|t| t.loop_end_ticks = testing::AV_LOOP_TICKS);
            self.send(Command::LoopEnd(testing::AV_LOOP_TICKS));
            let all = self.s.arrangement.with_untracked(|a| tracks::TrackSet(a.lanes.iter().map(|l| l.id).collect()));
            self.s.mute.set(all);
            self.sync_tracks();
            self.send(Command::TestClickAt(testing::AV_MARKER_TICKS));
        }
        if self.tests.autoplay || self.tests.avsync || self.tests.stress {
            self.send(Command::Play);
            self.s.transport.update(|t| t.playing = true);
        }
    }
}

/// Smallest window (logical px):
/// - width: the inspector's fixed sections (dials, channels) plus the
///   smallest CLIP section and the panel's padding and gaps, or the top
///   bar's fixed controls if wider (1208: the top bar never clips or touches);
/// - height: 720 (polish pass): the lanes scroll, so a 1080p laptop at 125%
///   (1536×816 logical without the taskbar) fits; five lanes still show
///   above the inspector.
pub const MIN_WINDOW_SIZE: (u32, u32) = (
    // The inspector (two paddings and two gaps), but never narrower than
    // the top bar's fixed controls need.
    max_u32(
        // The Device view: 12 px around and between, the CLIP section, the device.
        3 * 12 + theme::tokens::CLIP_SECTION_W as u32 + theme::tokens::DEVICE_W as u32,
        TOPBAR_MIN_W,
    ),
    MIN_WINDOW_H,
);
/// The height the Overview and the status bar take from the lanes (polish
/// 2 §6, §7), as shown now, and the in-window menu bar (Linux).
pub fn chrome_bands(s: &Signals) -> f32 {
    let st = s.settings.with_untracked(|st| st.show_overview);
    menubar::height() + theme::tokens::TOPBAR_ROW2_H + (if st { theme::tokens::OVERVIEW_HEIGHT } else { 0.0 }) + if status_bar_shown() { theme::tokens::STATUS_BAR_HEIGHT } else { 0.0 }
}

/// The status bar is shown unless the dev hook `CARTWAVE_HIDE_STATUS=1`
/// hides it (the regression gate's screenshots only).
pub fn status_bar_shown() -> bool {
    !dev::var("CARTWAVE_HIDE_STATUS").is_some_and(|v| v == "1")
}

/// The minimum window height (logical px, on the 4 px grid).
const MIN_WINDOW_H: u32 = 720;
/// The bottom panel's height while it shows the device: `DEVICE_PANE_H`
/// (`.device` in style.css), less up to `DEVICE_PANE_GIVE` of its bottom
/// padding when the window is short, so four track rows (the piano roll
/// split's default, `PIANO_PANE_DEFAULT`) stay in view above it: Melody, Bass
/// and Drums together at the default window (MS10, the song's step 4.1; Live,
/// Clip View: the Detail View's height is the layout's, not the device's).
/// The device box itself never shrinks. `room` is what the lanes and the
/// panel share, logical px.
///
/// MS13: in the shortest windows (under about 753 px tall; the smallest is 720
/// below the menu bar) four rows of the smallest height (`ROW_H_MIN`, a short
/// window's fit) need 100 px; when giving up to `DEVICE_PANE_GIVE_TOP` of the
/// top padding as well gets them that, the panel gives exactly what they lack.
/// Live: the Detail View's height is the layout's (Clip View, its first
/// section: resized by its top border).
pub(crate) fn inspector_h(room: f32) -> f32 {
    let want = theme::tokens::DEVICE_PANE_H;
    let short = (PIANO_PANE_DEFAULT - (room - want)).ceil();
    let h = want - short.clamp(0.0, theme::tokens::DEVICE_PANE_GIVE);
    let least = FIT_ROWS as f32 * (ROW_H_MIN + ROW_HAIRLINE);
    let more = (least - (room - h)).ceil();
    if more > 0.0 && more <= theme::tokens::DEVICE_PANE_GIVE_TOP {
        h - more
    } else {
        h
    }
}
/// The narrowest window the top bar fits: keys 458, display and TAP 692
/// (the display grew 64 px for its METER cell, MT5), 12 px on each side of
/// them and 2 × 16 padding, every right-hand utility collapsed
/// (`views::barfit::fixed_w`: 1206), on the 4 px grid. The
/// inspector needs less (1116). `barfit_tests` lays the real bar out at this
/// width and fails if the two disagree.
const TOPBAR_MIN_W: u32 = 1208;

const fn max_u32(a: u32, b: u32) -> u32 {
    if a > b {
        a
    } else {
        b
    }
}

/// The open context menu (and its open submenu) over a full-window
/// backdrop that closes it.
fn context_menu(cx: &mut Context, s: Signals) {
    let open = Memo::new(move |_| s.menu.get().is_some());
    Binding::new(cx, open, move |cx| {
        if !open.get() {
            return;
        }
        MenuBackdrop::new(cx)
            .position_type(PositionType::Absolute)
            .width(Stretch(1.0))
            .height(Stretch(1.0));
        // The menu and its submenu are built apart: opening or closing the
        // submenu keeps the menu (and its lit row, FX3).
        let top = Memo::new(move |_| s.menu.get().map(|m| ContextMenuSpec { sub: None, ..m }));
        let sub = Memo::new(move |_| s.menu.get().and_then(|m| m.sub.map(|b| *b)));
        Binding::new(cx, top, move |cx| {
            if let Some(m) = top.get() {
                ContextMenu::new(cx, m, false);
            }
        });
        Binding::new(cx, sub, move |cx| {
            if let Some(m) = sub.get() {
                ContextMenu::new(cx, m, true);
            }
        });
    });
}

/// A notice longer than this (characters) wraps in a fixed-width capsule.
const NOTICE_LONG: usize = 96;
/// The notice's distance from the window's bottom-right corner (logical px).
const NOTICE_MARGIN: f32 = 16.0;
/// How long a notice stays, and an import report (F-37: long enough to read).
/// A status-bar message stays this long (polish 2 §6.2), then the idle text.
const STATUS_SECS: u64 = 8;
const REPORT_SECS: u64 = 30;

/// The restore offer after a crash or a kill (BA22), and after a quit with
/// Don't Save while "Offer recovery after an unsaved quit" is on.
pub const RESTORE_AFTER_CRASH: &str = "Cartwave closed unexpectedly. Restore the song you were working on?";
pub const RESTORE_AFTER_UNSAVED_QUIT: &str = "You quit without saving. Restore the song you were working on?";

/// Messages of varying length (save status, audio device problems) float in
/// a capsule under the transport instead of living in the top bar, where they
/// would push the fixed-size controls around. The restore offer is a dialog
/// at launch (`views::restore`).
fn notice(cx: &mut Context, s: Signals) {
    // Polish 2 §6: messages and problems live on the status bar; the capsule
    // is left to the recovery offer, a decision. With the status bar hidden
    // (the regression gate's dev hook) messages still show here.
    let bar = status_bar_shown();
    let visible = Memo::new(move |_| !bar && (!s.status.get().is_empty() || !s.audio_msg.get().is_empty()));
    Binding::new(cx, visible, move |cx| {
        if !visible.get() {
            return;
        }
        HStack::new(cx, |cx| {
            if !bar {
                Label::new(cx, s.audio_msg)
                    .class("notice-text")
                    .toggle_class("hidden", s.audio_msg.map(|m| m.is_empty()));
                Label::new(cx, s.status)
                    .class("notice-text")
                    .toggle_class("long", s.status.map(|m| m.chars().count() > NOTICE_LONG))
                    .toggle_class("hidden", s.status.map(|m| m.is_empty()));
            }
        })
        .class("notice")
        // F-37: docked bottom-right, clear of the ruler and the first bars;
        // a click dismisses it.
        .on_press(|cx| cx.emit(AppEvent::Status(String::new())))
        .position_type(PositionType::Absolute)
        .left(Stretch(1.0))
        .right(Pixels(NOTICE_MARGIN))
        .top(Stretch(1.0))
        .bottom(Pixels(NOTICE_MARGIN + if bar { theme::tokens::STATUS_BAR_HEIGHT } else { 0.0 }));
    });
}

/// The top bar (VISUAL-SPEC.md §2.2): view and transport keys on the left,
/// the display and TAP in the middle, the spectrum and CPU / MEM on the
/// right, the three groups spaced between.
fn top_bar(cx: &mut Context, s: Signals) {
    HStack::new(cx, |cx| {
        HStack::new(cx, |cx| {
            HStack::new(cx, |cx| {
                TopKeyView::new(cx, s, TopKey::Arrangement).help(format!("Arrangement view ({} switches views)", shortcuts::label(Action::ToggleMixer)));
                TopKeyView::new(cx, s, TopKey::Mixer).help(format!("Mixer view: every track's strip, Main at the right ({} switches views)", shortcuts::label(Action::ToggleMixer)));
            })
            .class("key-group");
            Element::new(cx).class("bar-divider");
            HStack::new(cx, |cx| {
                TopKeyView::new(cx, s, TopKey::Play).help(format!("Play ({}) · the display shows what's playing", shortcuts::label(Action::PlayStop)));
                TopKeyView::new(cx, s, TopKey::Stop).help(format!("Stop ({}) · press again to go back to the start ({})", shortcuts::label(Action::PlayStop), shortcuts::label(Action::Rewind)));
                TopKeyView::new(cx, s, TopKey::Record).help(help_words::RECORD);
                TopKeyView::new(cx, s, TopKey::Loop).help("Loop: plays the song between the loop brace's ends (the ruler)");
            })
            .class("key-group");
            // Batch 5: automation (R111; manual 26.3–26.4). The dev hook
            // CARTWAVE_NO_AUTO_KEYS leaves them out so the earlier scenario
            // suites' top-bar coordinates hold (RUNLOG B5-D12).
            if views::barfit::auto_keys() {
                Element::new(cx).class("bar-divider");
                HStack::new(cx, |cx| {
                    TopKeyView::new(cx, s, TopKey::AutoArm).help("Automation Arm: while it's on and the song plays, moving a control records its automation (while you hold it)");
                    TopKeyView::new(cx, s, TopKey::ReEnable).help("Re-Enable Automation: lit (orange) when you moved an automated control by hand; a click puts every overridden control back under its automation");
                    TopKeyView::new(cx, s, TopKey::LockEnvelopes)
                        .help("Lock Envelopes: while it's on, automation stays at its song position when clips move (also in the Edit menu)");
                })
                .class("key-group");
            }
        })
        .class("bar-group");
        Element::new(cx).class("bar-spacer");
        HStack::new(cx, |cx| {
            // Each cell explains itself (CB-06): `DisplayWell::help_at`.
            DisplayWell::new(cx, s).on_hover_out(|cx| cx.emit(AppEvent::HoverHelp(String::new())));
            TopKeyView::new(cx, s, TopKey::Tap).help(help_words::tap());
        })
        .class("bar-group");
        Element::new(cx).class("bar-spacer");
        HStack::new(cx, |cx| {
            CpuMem::new(cx, s)
                .display(s.bar_fit.map(|f| if f.cpu_mem { Display::Flex } else { Display::None }))
                .help(help_words::CPU_MEM);
            // SN7: the export key, the last thing in the bar (spec §6.1).
            TopKeyView::new(cx, s, TopKey::Export)
                .display(s.export_key.map(|on| if *on { Display::Flex } else { Display::None }))
                .help(views::export_dialog::KEY_HELP);
        })
        .class("bar-group");
    })
    .class("topbar")
    // AL1: the padding above, then the gap to row 2 (tokens).
    .height(Pixels(theme::tokens::TOPBAR_HEIGHT))
    .padding_top(Pixels(theme::tokens::TOPBAR_PAD))
    .padding_bottom(Pixels(theme::tokens::TOPBAR_ROW_GAP));
    top_bar_row2(cx, s);
}

/// The top bar's second row (Studio | NES spec §2, SN1), 48 px under the
/// first: the spectrum across the row (16 px sides), then 12 px, then the
/// Studio | NES switch at the right end. A "Just music" project has no
/// switch: the spectrum takes the whole row. On the NES side, while
/// something differs, the NES banner takes the spectrum's box (MS12).
fn top_bar_row2(cx: &mut Context, s: Signals) {
    use theme::tokens::SWITCH_H;
    let shown = Memo::new(move |_| side::shown(s.target.get()));
    HStack::new(cx, |cx| {
        views::banner::build_box(cx, s, move |cx| {
            SpectrumBox::new(cx, s).width(Stretch(1.0)).height(Pixels(SWITCH_H)).help(help_words::SPECTRUM);
        });
        views::side_switch::SideSwitch::new(cx, s)
            .display(shown.map(|on| if *on { Display::Flex } else { Display::None }))
            .help(side::HELP);
    })
    .class("topbar-row2")
    // AL1: the top bar's padding under its last row (tokens).
    .height(Pixels(theme::tokens::TOPBAR_ROW2_H))
    .padding_bottom(Pixels(theme::tokens::TOPBAR_PAD));
}


/// The song's structure: its tracks (in order) and each clip's track, start
/// and length. A change to it (a track or clip added, deleted or moved;
/// a clip resized) is a structural change, autosaved at once (BA22); notes
/// and settings inside a clip or track are not.
fn structure_key(d: &Doc, tracks: usize) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    tracks.hash(&mut h);
    for l in &d.lanes {
        l.id.hash(&mut h);
    }
    d.clips.len().hash(&mut h);
    for c in &d.clips {
        (c.id, c.lane, c.start_ticks, c.len_ticks).hash(&mut h);
    }
    h.finish()
}

/// The Clip section's line under its name: how to rename the clip, or with
/// no clip selected only how to select one (BA19).
pub fn clip_hint(any: bool) -> String {
    if any {
        format!("Rename it in place: {} or right-click > Rename.", shortcuts::label(Action::Rename))
    } else {
        "No clip selected: click a clip in the arrangement to select it.".into()
    }
}

/// The bottom pane's Device view (PRESETS_PROMPT.md §3; Live's Detail
/// View, Live 12 manual §42.1, R78): the inspector's CLIP section (what
/// isn't the instrument) in the board's first 200 px, then the selected
/// track's instrument, its one home (`views::device`). No device-chain
/// slots until the device-chain batch: nothing pretends.
fn device_panel(cx: &mut Context, s: Signals) {
    HStack::new(cx, |cx| {
        // The clip: its name (renamed in place, UX.md §4) and the clip's
        // instrument commands as visible buttons (I3; disabled ones say why).
        VStack::new(cx, |cx| {
            Label::new(cx, "CLIP").class("section-title");
            // With no clip, the section says how to select one and nothing
            // else: no rename line, no greyed buttons (BA19).
            let shown = |on: bool| if on { Display::Flex } else { Display::None };
            let any = Memo::new(move |_| s.arrangement.with(|a| a.first_selected().is_some()));
            let name = s.arrangement.map(|a| a.first_selected().map(|c| c.name.clone()).unwrap_or_default());
            Label::new(cx, name).class("clip-name").id("clip-name").display(any.map(move |a| shown(*a)));
            Label::new(cx, any.map(|a| clip_hint(*a))).class("field-label").class("clip-hint").id("clip-hint");
            let st = Memo::new(move |_| {
                s.arrangement.with(|a| {
                    let clips: Vec<&state::Clip> = a.selection.iter().filter_map(|id| a.clip(*id)).collect();
                    let none = clips.is_empty();
                    let unique = !none && clips.iter().all(|c| c.instrument.is_some_and(|i| a.instruments.users(i, &a.clips) == 1));
                    let track = !none && clips.iter().all(|c| c.instrument.is_none());
                    (none, unique, track)
                })
            });
            // Each button's line is on the button (hovered while it's
            // enabled) and on its wrapper (hovered while it's disabled: the
            // toolkit never hovers a disabled view). FX1, CL-03: on the
            // wrapper only, an enabled button said nothing.
            let unique_help = move || -> String {
                let (none, unique, _) = st.get_untracked();
                if none { "Select a clip: Make Unique gives it its own copy of the instrument." } else if unique { edit::WHY_NOT_UNIQUE } else { "Give the selected clip(s) their own copy of this instrument, so editing it changes only them." }.into()
            };
            let track_help = move || -> String {
                let (none, _, track) = st.get_untracked();
                if none { "Select a clip that has its own instrument." } else if track { edit::WHY_TRACK_INST } else { "The selected clip(s) go back to the track's instrument." }.into()
            };
            VStack::new(cx, |cx| {
                tip_wrap(cx, |cx| {
                    Button::new(cx, |cx| Label::new(cx, "Make Unique"))
                        .class("btn")
                        .id("make-unique")
                        .disabled(st.map(|(none, unique, _)| *none || *unique))
                        .on_press(|cx| cx.emit(AppEvent::MakeInstrumentUnique))
                        .help_fn(unique_help);
                })
                .help_fn(unique_help);
                tip_wrap(cx, |cx| {
                    Button::new(cx, |cx| Label::new(cx, "Use Track Instrument"))
                        .class("btn")
                        .id("use-track-instrument")
                        .disabled(st.map(|(none, _, track)| *none || *track))
                        .on_press(|cx| cx.emit(AppEvent::UseLaneInstrument))
                        .help_fn(track_help);
                })
                .help_fn(track_help);
            })
            .class("clip-actions")
            .id("clip-actions")
            .display(any.map(move |a| shown(*a)));
        })
        .class("device-section")
        .width(Pixels(theme::tokens::CLIP_SECTION_W))
        .height(Pixels(theme::tokens::DEVICE_H));
        views::device::DeviceView::new(cx, s);
    })
    .class("panel")
    .class("device")
    .height(s.inspector_h.map(|h| Pixels(*h)))
    // MS13: the top padding gives what the shortest windows take of it
    // (`inspector_h`); 12 px otherwise, as `.device` in style.css.
    .padding_top(s.inspector_h.map(|h| Pixels((h - theme::tokens::DEVICE_H).clamp(0.0, 12.0))));
}

/// The piano roll's key hint, from the shortcut table and the platform's
/// drag modifiers (F-25: never hard-coded key names).
fn piano_hint() -> String {
    let (copy, no_snap) = if shortcuts::MACOS { ("Option", "Cmd") } else { ("Ctrl", "Alt") };
    format!(
        "Double-click add / delete · {} draw · {copy}-drag copy · {no_snap} no snap · Esc close",
        shortcuts::label(Action::DrawMode)
    )
}

/// What the person did that paused Follow (BA19): a hand scroll, or a hand
/// zoom (Ctrl+wheel, the ruler or the Overview dragged up or down).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FollowWhy {
    #[default]
    Scroll,
    Zoom,
}

/// A hand scroll or zoom of the arrangement pauses Follow (AR-65); the
/// first one names the pause (`follow_paused_words`).
pub fn pause_follow(s: &Signals, why: FollowWhy) {
    if !s.follow_paused.get_untracked() {
        s.follow_why.set_if_changed(why);
    }
    s.follow_paused.set_if_changed(true);
}

/// A view change by hand from `before` to `after`: a zoom when the scale
/// changed, else a scroll.
pub fn follow_why_of(before: &state::Viewport, after: &state::Viewport) -> FollowWhy {
    if (before.px_per_tick - after.px_per_tick).abs() > 1e-12 {
        FollowWhy::Zoom
    } else {
        FollowWhy::Scroll
    }
}

/// What paused Follow, in the status bar (BA16; BA19: named).
fn follow_paused_words(why: FollowWhy) -> String {
    let did = match why {
        FollowWhy::Scroll => "you scrolled",
        FollowWhy::Zoom => "you zoomed",
    };
    format!("Follow paused: {did}, so the view stays where you put it. It follows the playhead again when playback stops or starts, or press {}.", shortcuts::label(Action::Follow))
}

/// The Follow switch's hover line: on, off, or paused by a hand scroll (BA16).
fn follow_help(on: bool, paused: bool) -> String {
    let key = shortcuts::label(Action::Follow);
    if on && paused {
        format!("Follow is paused: you scrolled by hand. Click (or {key}) to follow the playhead again; it also comes back when playback stops or starts.")
    } else if on {
        format!("Follow ({key}): the view pages along with the playhead while playing. Click to stop following.")
    } else {
        format!("Follow ({key}): off, the view stays put while playing. Click to page along with the playhead.")
    }
}

/// The bottom panel while a clip is open: a header row and the piano roll.
fn piano_panel(cx: &mut Context, s: Signals) {
    VStack::new(cx, |cx| {
        HStack::new(cx, |cx| {
            let title = s.piano.map(move |p| {
                let Some(id) = p.clip else { return String::new() };
                s.arrangement.with_untracked(|a| {
                    a.clip(id)
                        .map(|c| format!("PIANO ROLL  ·  {}  ·  {}", c.name, a.lanes[c.lane].name.to_uppercase()))
                        .unwrap_or_default()
                })
            });
            Label::new(cx, title).class("section-title");
            // F-39: room between the title and the controls.
            Element::new(cx).width(Pixels(16.0)).height(Pixels(1.0));
            let draw = s.piano.map(|p| p.draw);
            Button::new(cx, |cx| Label::new(cx, "Draw"))
                .id("piano-draw")
                .class("btn")
                .toggle_class("checked", draw)
                .on_press(|cx| cx.emit(AppEvent::Run(Action::DrawMode)))
                .help(format!("Draw Mode ({}): a click draws a note, a click on a note erases it. Off: a click selects, a drag selects several, a double-click adds or deletes a note.", shortcuts::label(Action::DrawMode)));
            Label::new(cx, "GRID").class("field-label");
            let grid = s.piano.map(|p| p.grid.label());
            Button::new(cx, |cx| Label::new(cx, grid))
                .id("piano-grid")
                .class("btn")
                .width(Pixels(60.0))
                .on_press(|cx| cx.emit(AppEvent::CyclePianoGrid))
                .help(help_words::PIANO_GRID);
            let follow = s.piano.map(|p| p.follow);
            // Paused by a hand scroll: greyed, as Live greys its switch (BA16).
            let paused = Memo::new(move |_| s.follow_paused.get() && s.piano.with(|p| p.follow));
            Button::new(cx, |cx| Label::new(cx, "Follow"))
                .id("piano-follow")
                .class("btn")
                .toggle_class("checked", follow)
                .toggle_class("paused", paused)
                .on_press(|cx| cx.emit(AppEvent::TogglePianoFollow))
                .help_fn(move || follow_help(s.piano.with_untracked(|p| p.follow), s.follow_paused.get_untracked()));
            let looping = s.piano.map(|p| p.loop_clip);
            Button::new(cx, |cx| Label::new(cx, "Loop clip"))
                .id("piano-loop")
                .class("btn")
                .toggle_class("checked", looping)
                .on_press(|cx| cx.emit(AppEvent::ToggleLoopClip))
                .help(help_words::PIANO_LOOP);
            views::scale_menu::header(cx, s);
            // The row read-out and the key hint share what the buttons leave
            // and give way, never the buttons (R13) or the SCALE box
            // (d-2026-12-10-59): the read-out shows up to 280 px of its text,
            // and the hint takes the rest, truncated with "…" (its full text
            // in the status bar on hover); when room runs out the hint goes
            // first, then the read-out.
            let hover = s.piano.map(|p| p.hover.clone());
            let readout_w = s.piano.map(|p| Pixels(views::scale_menu::readout_w(&p.hover)));
            Label::new(cx, hover).class("field-label").class("mono-info").class("piano-readout").id("piano-readout").max_width(readout_w);
            let hint = piano_hint();
            Label::new(cx, hint.clone()).class("field-label").class("piano-hint").id("piano-hint").help(hint);
            Button::new(cx, |cx| Label::new(cx, "Close"))
                .id("piano-close")
                .class("btn")
                .on_press(|cx| cx.emit(AppEvent::ClosePiano))
                .help(help_words::piano_close());
        })
        .class("piano-header");
        PianoRoll::new(cx, s).id("piano-roll");
    })
    .class("panel")
    .class("piano-panel");
}

impl AppState {
    /// The undoable document as it is now.
    /// The header layout: the settings plus the number column, which follows
    /// the project's largest track number (K3 / G10).
    fn sync_header_layout(&mut self) {
        let n = self.s.arrangement.with_untracked(|a| a.lanes.len());
        let num = views::header_layout::number_w_for(n);
        // Only the number column: a header-width drag previews its width in
        // the signal before Settings has it (it must not be reset here).
        if self.s.header.with_untracked(|l| l.num_w) != num {
            self.s.header.update(|l| l.num_w = num);
        }
    }

    /// The header layout from Settings (a look change), with the number
    /// column.
    fn header_from_settings(&mut self) {
        let n = self.s.arrangement.with_untracked(|a| a.lanes.len());
        self.s.header.set_if_changed(views::header_layout::HeaderLayout::of(&self.settings).with_tracks(n));
    }

    fn doc(&self) -> Doc {
        let bpm = self.s.transport.with_untracked(|t| t.bpm);
        self.s.arrangement.with_untracked(|a| Doc::of(a, bpm, a.console_params(self.s.target.get_untracked()))).with_song(self.song_state())
    }

    /// The undoable song settings (F-33).
    fn song_state(&self) -> history::SongState {
        let x = self.extras();
        history::SongState { target: x.target, loop_start: x.loop_start, loop_end: x.loop_end, loop_on: x.loop_on }
    }

    /// Records an undo step if the document changed (dropped while a gesture
    /// is still in progress).
    fn commit(&mut self) {
        self.prune_heads();
        // A colour preview isn't an edit: the per-tick commit must not record
        // it (MC-D15).
        let busy = self.gesture_depth > 0
            || self.colour_preview.active()
            || self.s.arrangement.with_untracked(|a| !a.editing.is_empty() || a.editing_notes.is_some());
        if !busy {
            // Instruments only deleted clips used are dropped with the step.
            if self.s.arrangement.with_untracked(|a| a.instruments.unused(&a.clips)) {
                self.s.arrangement.update(|a| {
                    let clips = a.clips.clone();
                    a.instruments.prune(&clips);
                });
            }
            // §5.5: a new conflict on a locked track asks first (Cancel
            // puts the last undo step back).
            // One document per tick (this runs every frame): a second one
            // only after an edit, whose conflict answer (Fit) may change it.
            // Nothing changed since the last step (the usual case: this runs
            // every tick): compared in place, without copying the document
            // (Batch 4c §2: the copy was the tick's largest cost).
            let (bpm, song) = (self.s.transport.with_untracked(|t| t.bpm), self.song_state());
            if self.s.arrangement.with_untracked(|a| self.history.current().matches(a, bpm, a.console_params(self.s.target.get_untracked()), song)) {
                self.update_dirty();
                return;
            }
            let mut d = self.doc();
            if !d.same_as(self.history.current()) {
                if !self.resolve_conflicts() {
                    self.update_dirty();
                    return;
                }
                d = self.doc();
            }
            self.history.commit(d);
            self.update_dirty();
        }
    }

    fn undo(&mut self, redo: bool) {
        if self.gesture_depth > 0 {
            return;
        }
        let now = self.doc();
        let d = if redo { self.history.redo(now) } else { self.history.undo(now) };
        match d {
            Some(d) => self.apply_doc(&d),
            None => self.set_status(if redo { "Nothing to redo" } else { "Nothing to undo" }.into()),
        }
        self.update_dirty();
    }

    /// Puts a document into the model and the engine (through the usual
    /// snapshot path: the content key changes, `sync_engine` sends it).
    fn apply_doc(&mut self, d: &Doc) {
        self.s.arrangement.update(|a| d.apply_to(a));
        self.prune_heads();
        let now = self.song_state();
        if now.target != d.song.target {
            self.set_target(d.song.target);
        }
        if (now.loop_start, now.loop_end) != (d.song.loop_start, d.song.loop_end) {
            self.set_song_loop(d.song.loop_start as f64, d.song.loop_end as f64, false);
        }
        if now.loop_on != d.song.loop_on {
            self.s.loop_on.set(d.song.loop_on);
            let end = self.s.transport.with_untracked(|t| t.loop_end_ticks);
            self.send(Command::LoopEnd(self.engine_loop_end(end)));
        }
        if self.s.transport.with_untracked(|t| t.bpm) != d.bpm {
            self.send(Command::Bpm(d.bpm as f64));
            self.s.transport.update(|t| t.bpm = d.bpm);
        }
        // Conflicts that came back with an undo don't ask again.
        let chip = self.s.target.get_untracked();
        self.conflicts_seen = self.s.arrangement.with_untracked(|a| track_ui::conflicts(a, chip));
        // Track controls came back with the tracks: show and send them.
        let lane = self.s.lane_sel.get_untracked();
        self.s.dials.set(self.dial_values(TrackIx(lane)));
        self.sync_piano_lane_volume();
        self.sync_tracks();
        // The open clip may be gone; notes that no longer exist leave the selection.
        let alive = self.s.piano.with_untracked(|p| p.clip).and_then(|id| {
            self.s.arrangement.with_untracked(|a| a.clip(id).map(|c| c.notes.iter().map(|n| n.id).collect::<Vec<_>>()))
        });
        match alive {
            Some(ids) => self.s.piano.update(|p| p.sel.retain(|id| ids.contains(id))),
            None if self.s.piano_open.get_untracked() => self.close_piano(),
            None => {}
        }
    }

    /// The engine forgets what it was sent (a new engine, a new project):
    /// the next `sync_tracks` sends everything.
    fn send_all_params(&mut self) {
        self.sent_params = None;
        self.sent_mute = None;
        self.sent_master = None;
        self.sent_main_bypass = None;
        self.rack_key = 0;
        self.rack_shape.clear();
        self.fx_sync.forget();
        self.sync_tracks();
    }

    fn project(&self) -> Project {
        let tr = self.s.transport.get_untracked();
        Project {
            arrangement: state::Arrangement { bpm: tr.bpm, ..self.s.arrangement.get_untracked() },
            bpm: tr.bpm,
            target: self.s.target.get_untracked(),
            filter: self.filter,
            filter_auto: !self.filter_manual,
            loop_end_ticks: if self.clip_looping {
                self.loop_end_saved
            } else {
                tr.loop_end_ticks
            } as u32,
            loop_start_ticks: if self.clip_looping {
                self.loop_start_saved
            } else {
                tr.loop_start_ticks
            } as u32,
            loop_on: self.s.loop_on.get_untracked(),
            mute: self.s.mute.get_untracked(),
            solo: self.s.solo.get_untracked(),
            master_db: self.s.master_db.get_untracked(),
            rate: self.s.project_format.get_untracked().0,
            bits: self.s.project_format.get_untracked().1,
            side: self.side,
            load_report: Vec::new(),
        }
    }

    /// Replaces the whole project (New, Open, Recover): stops playback,
    /// closes the piano roll and clears the undo history.
    fn load_project(&mut self, p: Project) {
        self.close_piano();
        self.send(Command::Stop);
        self.send(Command::Seek(0.0));
        let mut a = p.arrangement;
        self.s.arrangement.with_untracked(|cur| a.keep_view(cur));
        self.s.arrangement.set(a);
        self.detail_on_insert = false;
        self.lane_clicked = false;
        self.rows_kept.clear();
        // Its first track at the top (FI-09).
        self.s.lane_scroll.set(0.0);
        self.s.lane_heads.set(Default::default());
        self.s.stress.set(false);
        self.s.transport.update(|t| {
            t.playing = false;
            t.playhead_ticks = 0.0;
            t.bpm = p.bpm;
            t.loop_end_ticks = p.loop_end_ticks as f64;
            t.loop_start_ticks = p.loop_start_ticks as f64;
        });
        self.loop_end_saved = p.loop_end_ticks as f64;
        self.loop_start_saved = p.loop_start_ticks as f64;
        self.clip_looping = false;
        self.s.loop_on.set(p.loop_on);
        self.s.project_format.set((p.rate, p.bits));
        self.log_format();
        if !p.load_report.is_empty() {
            self.set_status(p.load_report.join(" "));
        }
        self.send(Command::Bpm(p.bpm as f64));
        self.send(Command::LoopStart(p.loop_start_ticks as f64));
        self.send(Command::LoopEnd(self.engine_loop_end(p.loop_end_ticks as f64)));
        self.s.target.set(p.target);
        self.side = p.side;
        self.s.side.set(p.side);
        self.send(Command::Vrc6(side::heard(p.target, p.side).vrc6()));
        self.filter = p.filter;
        self.filter_manual = !p.filter_auto;
        // New and Open set it again; a new project is current.
        self.older_format = false;
        self.file_version = None;
        self.send(Command::Filter(self.filter));
        self.s.filter_label.set(self.filter.label());
        self.s.filter_state.set((self.filter, p.filter_auto));
        self.s.mute.set(p.mute);
        self.s.solo.set(p.solo);
        self.s.master_db.set(p.master_db);
        self.s.master_peak.set(0.0);
        self.rack_ctls.clear();
        self.conflicts_seen = self.s.arrangement.with_untracked(|a| track_ui::conflicts(a, p.target));
        self.send_all_params();
        let lane = self.s.lane_sel.get_untracked().min(self.s.arrangement.with_untracked(|a| a.lanes.len().saturating_sub(1)));
        self.s.lane_sel.set(lane);
        self.s.dials.set(self.dial_values(TrackIx(lane)));
        let d = self.doc();
        self.history.reset(d);
        self.last_audio_stats = None;
    }

    /// Converts a WAV file into a DPCM sample in the first free user slot.
    fn import_sample(&mut self, path: &std::path::Path) {
        let (slot, free) = self.s.arrangement.with_untracked(|a| (dpcm::free_slot(&a.samples), dpcm::free_bytes(&a.samples)));
        let Some(slot) = slot else {
            return self.set_status("All four sample slots are used: remove one first.".into());
        };
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => return self.set_status(format!("Can't open {}: {e}", shown::file_name(path))),
        };
        let name = path.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Sample".into());
        let result = dpcm::read_wav(&bytes).and_then(|(pcm, sr)| dpcm::convert(&name, &pcm, sr, free));
        match result {
            Ok((sample, truncated)) => {
                let msg = format!(
                    "{name} → sample slot {}: {:.2} s at {:.1} kHz{}. Play it on the Samples row \"{name}\".",
                    slot + 1,
                    sample.seconds(),
                    sample.hz() / 1000.0,
                    if truncated { " (cut to fit the chip's memory)" } else { "" },
                );
                self.s.arrangement.update(|a| {
                    a.samples.resize(chip::samples::USER_SLOTS, None);
                    a.samples[slot] = Some(sample);
                });
                self.commit();
                self.set_status(msg);
            }
            Err(e) => self.set_status(e),
        }
    }

    /// A file dropped on the window: MIDI, audio or a project.
    fn open_dropped(&mut self, path: &std::path::Path) {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        match ext.as_str() {
            "mid" | "midi" => self.new_from_midi(path),
            "wav" => self.import_sample(path),
            e if file::is_project_extension(e) => self.open_project_file(path),
            _ => self.set_status(format!("Drop a .mid, .wav or .{} file.", file::EXTENSION)),
        }
    }

    /// Asks where to save (the base name of every file), then renders on a
    /// worker thread: never on the UI thread, never on the audio thread.
    /// The export dialog's hardware target: the checker's result for it
    /// (T62; on the UI thread: the export runs in memory, well under a
    /// second for a corpus song in a release build).
    fn export_check(&mut self) {
        let Some((Some(target), strict)) = self.s.export_dlg.with_untracked(|d| d.as_ref().map(|d| (d.target(), d.strict()))) else { return };
        let c = hw_export::check(&self.project(), target, strict);
        self.s.export_details.set(c.lines.clone());
        self.s.export_dlg.update(|d| {
            if let Some(d) = d.as_mut().filter(|d| d.target() == Some(target) && d.strict() == strict) {
                d.check = Some(c);
            }
        });
    }

    /// What the export dialog needs from the project: whether it has a
    /// console (the NES cards show), the side you hear now, the song's name.
    fn export_context(&self, d: &mut views::export_dialog::ExportDialog) {
        d.nes_project = self.s.target.get_untracked() != Target::None;
        d.now = if d.nes_project { self.side } else { parts::Side::Studio };
        let cur = file::with_extension(&self.s.file_path.get_untracked());
        d.title = cur.file_stem().and_then(|n| n.to_str()).unwrap_or("").to_string();
    }

    /// The MIDI card's Export…: the one place MIDI export is called (SN7):
    /// SN8's writer, with the dialog's notes (spec §6.4).
    fn midi_bytes(p: &Project, notes: views::export_dialog::MidiNotes) -> Result<Vec<u8>, String> {
        let which = match notes {
            views::export_dialog::MidiNotes::Written => midi_export::Notes::Written,
            views::export_dialog::MidiNotes::NesPlays => midi_export::Notes::NesPlays,
        };
        Ok(midi_export::write(p, which))
    }

    /// Export… for the MIDI card: the file's bytes, then the save dialog.
    fn export_midi(&mut self, dlg: &views::export_dialog::ExportDialog, cur: &std::path::Path, stem: &str) {
        let msg = match Self::midi_bytes(&self.project(), dlg.midi_notes()) {
            Err(why) => why,
            Ok(bytes) => {
                let Some(path) = self.export_path("MIDI file", "mid", stem, cur) else { return };
                match std::fs::write(&path, &bytes) {
                    Ok(()) => format!("Exported {}.", shown::file_name(&path)),
                    Err(e) => format!("Couldn't write {}: {e}", shown::file_name(&path)),
                }
            }
        };
        self.s.export_dlg.update(|d| {
            if let Some(d) = d {
                d.result = shown::without_home(&msg); // PV1: never the home folder in full
            }
        });
    }

    /// Export… for NSF, NSFe and the ROM: the save dialog, then the file
    /// made in memory and written (Warn lists the marks in the result).
    fn export_hardware(&mut self, dlg: &views::export_dialog::ExportDialog, cur: &std::path::Path, stem: &str) {
        if let Some(why) = dlg.blocked() {
            self.s.export_dlg.update(|d| {
                if let Some(d) = d {
                    d.result = why.clone();
                }
            });
            return;
        }
        let Some(target) = dlg.target() else { return };
        let (ext, filter) = target.file();
        let Some(path) = self.export_path(filter, ext, stem, cur) else { return };
        let title = path.file_stem().and_then(|n| n.to_str()).unwrap_or(stem).to_string();
        let msg = match hw_export::export(&self.project(), target, dlg.strict(), &hw_export::meta_for(&title)) {
            Ok(x) => match std::fs::write(&path, &x.bytes) {
                Ok(()) => {
                    let marks = if x.marks.is_empty() { String::new() } else { " It plays the NES version of what sounds different.".to_string() };
                    format!("Exported {}.{marks}", shown::file_name(&path))
                }
                Err(e) => format!("Couldn't write {}: {e}", shown::file_name(&path)),
            },
            Err(why) => why,
        };
        self.s.export_dlg.update(|d| {
            if let Some(d) = d {
                d.result = shown::without_home(&msg); // PV1: never the home folder in full
            }
        });
    }

    fn export_go(&mut self) {
        let Some(dlg) = self.s.export_dlg.get_untracked() else { return };
        if self.export_job.is_some() {
            return;
        }
        self.settings.export = dlg.remembered();
        self.save_settings();
        let cur = file::with_extension(&self.s.file_path.get_untracked());
        let stem = cur.file_stem().and_then(|n| n.to_str()).filter(|n| !n.is_empty()).unwrap_or("song");
        if dlg.chosen() == views::export_dialog::Choice::Midi {
            let stem = stem.to_string();
            self.export_midi(&dlg, &cur, &stem);
            return;
        }
        if dlg.chosen() == views::export_dialog::Choice::Game {
            return export::game_go(self, &dlg, &cur, stem);
        }
        if dlg.target().is_some() {
            let stem = stem.to_string();
            self.export_hardware(&dlg, &cur, &stem);
            return;
        }
        let Some(path) = self.export_path("WAV audio", "wav", stem, &cur) else { return };
        let dir = path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
        let base = path.file_stem().and_then(|n| n.to_str()).unwrap_or("song").to_string();
        // The audio file sounds like the side the dialog says (SN1, spec Q7:
        // "as you hear it now", or Studio / NES from More options).
        let project = side::audio_export(&self.project(), &dlg);
        let opts = dlg.options();
        let ctl = std::sync::Arc::new(game_export::Control::default());
        let c2 = ctl.clone();
        let t0 = Instant::now();
        let handle = std::thread::Builder::new()
            .name("export".into())
            .spawn(move || {
                game_export::export(&project, &opts, &dir, &base, &c2)
                    .map(|mut r| {
                        r.notes.push(format!("{} file(s) in {:.1} s", r.files.len(), t0.elapsed().as_secs_f32()));
                        r
                    })
                    // The file names, not the folders (BA23).
                    .map_err(|e| shown::without_folders(&e, &dir))
            })
            .expect("export thread");
        self.export_job = Some((ctl, handle));
        self.s.export_dlg.update(|d| {
            if let Some(d) = d {
                d.running = Some(0);
                d.result.clear();
            }
        });
    }

    /// Pump tick: export progress, and the result when the worker is done.
    fn poll_export(&mut self) {
        let Some((ctl, h)) = &self.export_job else { return };
        let pm = ctl.permille.load(std::sync::atomic::Ordering::Relaxed);
        if !h.is_finished() {
            // Redraw on whole-percent changes only.
            if self.s.export_dlg.with_untracked(|d| d.as_ref().and_then(|d| d.running)).map(|p| p / 10) != Some(pm / 10) {
                self.s.export_dlg.update(|d| {
                    if let Some(d) = d {
                        d.running = Some(pm);
                    }
                });
            }
            return;
        }
        let Some((_, h)) = self.export_job.take() else { return };
        let (mut level, mut files, mut others) = (None, String::new(), Vec::new());
        let msg = match h.join() {
            Ok(Ok(r)) => {
                level = r.level;
                // Words, no counts (SN7): the first file, how many more, and
                // the notes that matter (the time it took is left out).
                let first = r.files.first().map(|f| shown::file_name(f)).unwrap_or_default();
                let more = match r.files.len() {
                    0 | 1 => String::new(),
                    2 => " and one more file".to_string(),
                    n => format!(" and {} more files", views::export_dialog::words(n - 1)),
                };
                let notes: Vec<&String> = r.notes.iter().filter(|n| !n.contains(" file(s) in ")).collect();
                // XP2: the dialog words a held-back loudness itself; the rest follow it.
                files = format!("{first}{more}");
                others = notes.iter().filter(|n| !n.starts_with("Loudness of ")).map(|n| shown::without_home(n)).collect();
                let notes = notes.iter().map(|n| n.as_str()).collect::<Vec<_>>().join(" ");
                format!("Exported {first}{more}. {notes}").trim_end().to_string()
            }
            Ok(Err(e)) => e,
            Err(_) => "The export failed.".into(),
        };
        self.s.export_dlg.update(|d| {
            if let Some(d) = d {
                d.running = None;
                d.result = shown::without_home(&msg); // PV1: never the home folder in full
                d.finished(level, &files, &others);
            }
        });
    }

    /// Saves to the current path (asks for one if there is none). Returns
    /// whether the project was saved.
    fn save_project(&mut self) -> bool {
        if self.s.file_path.get_untracked().trim().is_empty() {
            match self.native_file(true) {
                Some(path) => self.s.file_path.set(path.display().to_string()),
                None => return false,
            }
        }
        let text = self.s.file_path.get_untracked();
        let path = file::with_extension(&text);
        self.commit();
        match file::save(&self.project(), &path) {
            Ok(()) => {
                self.older_format = false;
                self.file_version = Some(file::version_for(&self.project()));
                let full = path.display().to_string();
                self.s.file_path.set(full.clone());
                self.mark_saved();
                self.add_recent(&full);
                self.set_status(format!("Saved {}", shown::file_name(&path)));
                true
            }
            Err(e) => {
                self.set_status(shown::about(&e, &path));
                false
            }
        }
    }

    /// File > Save (and Save in "Save changes?"): a file from an older
    /// format, or one the save would raise to a newer format, asks for Save
    /// As first (d-2026-12-07c-13, like Live's manual 5.5.1), so the original
    /// stays openable in the older Cartwave (`save_question`). Cancel
    /// saves nothing (the next Save asks again).
    fn save_cmd(&mut self, cx: &mut EventContext) -> bool {
        let name = self.project_name();
        let question = save_question(self.older_format, self.file_version, &self.project(), &name);
        if let Some((question, not_saved)) = question.filter(|_| !self.s.file_path.get_untracked().trim().is_empty()) {
            return match self.ask(cx, &question, file::SAVE_AS_BUTTON, None) {
                Some(true) => self.save_project_as(),
                _ => {
                    self.set_status(not_saved);
                    false
                }
            };
        }
        self.save_project()
    }

    /// Save As: a native save dialog, then save there.
    fn save_project_as(&mut self) -> bool {
        match self.native_file(true) {
            Some(path) => {
                self.s.file_path.set(path.display().to_string());
                self.save_project()
            }
            None => false,
        }
    }

    /// Opens a project file (the caller already asked to save).
    fn open_project_file(&mut self, path: &std::path::Path) {
        match file::load_with_version(path) {
            Ok((p, version)) => {
                // What the NES plays differently is kept and marked (SN6).
                let opened = reopen::opened(&shown::file_name(path), &p);
                self.load_project(p);
                self.older_format = file::asks_save_as(version);
                self.file_version = Some(version);
                let full = path.display().to_string();
                self.s.file_path.set(full.clone());
                self.mark_saved();
                self.add_recent(&full);
                self.set_status(opened);
            }
            Err(e) => self.set_status(shown::about(&e, path)),
        }
    }

    fn set_status(&mut self, msg: String) {
        self.set_status_for(msg, STATUS_SECS);
    }

    fn set_status_for(&mut self, msg: String, secs: u64) {
        // The home folder never shows in full (PV1).
        self.s.status.set(shown::without_home(&msg));
        self.status_until = Some(Instant::now() + Duration::from_secs(secs));
    }

    fn open_piano(&mut self, id: u32) {
        if dev::enabled() {
            eprintln!("dev: open piano roll {id}");
        }
        let Some((lane, notes_mid)) = self.s.arrangement.with_untracked(|a| {
            a.clip(id).map(|c| {
                let kind = RowKind::for_lane(a.lanes[c.lane].layout_chan().0);
                let rows: Vec<u32> = c.audible_notes().map(|n| kind.row_of(n.pitch)).collect();
                let mid = if rows.is_empty() {
                    match kind {
                        RowKind::Piano { .. } => kind.row_of(60),
                        // An empty drum clip shows its lowest rows, the kick
                        // first (MS3, F4; as a drum rack's lowest pads).
                        RowKind::Noise => 0,
                        RowKind::Dpcm => kind.rows() / 2,
                    }
                } else {
                    (rows.iter().min().unwrap() + rows.iter().max().unwrap()) / 2
                };
                (c.lane, (kind, mid))
            })
        }) else {
            return;
        };
        let (_, mid) = notes_mid;
        let clip_len = self.s.arrangement.with_untracked(|a| a.clip(id).map(|c| c.len_ticks));
        self.s.arrangement.update(|a| a.selection = vec![id]);
        let lane_volume = self.track_params(TrackIx(lane)).map_or(15, |(Chan(chan), p)| p.get(chan, ParamId::Volume) as u8);
        let alive: Vec<u32> = self.s.arrangement.with_untracked(|a| a.clip(id).map(|c| c.notes.iter().map(|n| n.id).collect())).unwrap_or_default();
        self.s.piano.update(|p| {
            // Reopening the clip last shown keeps its selection and view
            // (BA2, PR-60); another clip starts fresh.
            if p.clip != Some(id) && p.last_clip != Some(id) {
                p.sel.clear();
                p.scroll_ticks = 0.0;
                p.paste_at = None;
                // Opens fitted to the clip (F9): at the last known width
                // now, exactly once the view has its size.
                if let Some(len) = clip_len {
                    let w = p.width_px;
                    p.fit_clip(len, w);
                    p.fit_pending = true;
                }
            }
            p.sel.retain(|n| alive.contains(n));
            p.last_clip = Some(id);
            p.clip = Some(id);
            p.lane_volume = lane_volume;
            // Centre the notes (or middle C) vertically, exactly, on the
            // next draw (BA2, PR-17); the view clamps.
            p.top = 0.0;
            p.centre_row = Some(mid);
            if let Some(len) = clip_len {
                p.settle_time(len);
            }
        });
        self.s.piano_open.set(true);
        self.editor = Ctx::PianoRoll;
        // Bring the clip's lane into view if it's scrolled out.
        if let Some(lane) = self.s.arrangement.with_untracked(|a| a.clip(id).map(|c| c.lane)) {
            let (top, bottom) = self.s.arrangement.with_untracked(|a| (a.lane_top(lane), a.lane_top(lane + 1)));
            let pane = self.s.piano_pane_h.get_untracked();
            let v = self.s.lane_scroll.get_untracked();
            if top < v {
                self.s.lane_scroll.set(top);
            } else if bottom > v + pane {
                self.s.lane_scroll.set(bottom - pane);
            }
        }
        self.clamp_lane_scroll();
        self.sync_loop();
    }

    /// Dev hook `CARTWAVE_AUTO_OVERRIDE=<s>` (Batch 5's audio gate,
    /// BATCH5_PROMPT.md §8.4): every that many seconds, alternately a hand
    /// on the first automated studio fader (its value now: the automation is
    /// overridden) and Re-Enable Automation.
    fn auto_override(&mut self) {
        let Some(every) = dev::var("CARTWAVE_AUTO_OVERRIDE").and_then(|v| v.parse::<f64>().ok()) else { return };
        let now = Instant::now();
        let (start, done) = *self.auto_over.get_or_insert((now, 0));
        if now.duration_since(start).as_secs_f64() < every * (done + 1) as f64 {
            return;
        }
        self.auto_over = Some((start, done + 1));
        if done % 2 == 0 {
            let chip = self.s.target.get_untracked();
            let target = self.s.arrangement.with_untracked(|a| {
                a.lanes.iter().enumerate().find(|(_, l)| a.console(l, chip).is_none() && a.automation.has(automation::AutoOwner::Track(l.id), "track.gain")).map(|(i, l)| (i, l.vol_db))
            });
            if let Some((lane, db)) = target {
                // A hand on the fader: a tiny move, as SetLaneVolume does.
                let db = if db.is_finite() { (db - 0.5).max(state::VOL_DB_MIN_TYPED) } else { -12.0 };
                self.s.arrangement.update(|a| a.lanes[lane].vol_db = db);
                self.sync_gains();
                self.auto_touch_track(TrackIx(lane), "track.gain", db);
            }
            eprintln!("dev: auto override {} (override)", done + 1);
        } else {
            self.s.arrangement.update(|a| {
                a.automation.re_enable();
            });
            eprintln!("dev: auto override {} (re-enable)", done + 1);
        }
    }

    /// Dev hook `CARTWAVE_AUTO_STEP=<s>` (the audio gate, PRESETS_PROMPT.md
    /// §8.5): every that many seconds, ▶ on the first track (selected for
    /// it), as a user stepping through its folder while the song plays;
    /// `CARTWAVE_AUTO_STEP_MAX` stops after that many steps (default 30).
    fn auto_step(&mut self, cx: &mut EventContext) {
        let Some(every) = dev::var("CARTWAVE_AUTO_STEP").and_then(|v| v.parse::<f64>().ok()) else { return };
        let max = dev::var("CARTWAVE_AUTO_STEP_MAX").and_then(|v| v.parse::<u32>().ok()).unwrap_or(30);
        let now = Instant::now();
        let (start, done) = *self.auto_steps.get_or_insert((now, 0));
        if done >= max || now.duration_since(start).as_secs_f64() < every * (done + 1) as f64 {
            return;
        }
        self.auto_steps = Some((start, done + 1));
        if self.s.lane_sel.get_untracked() != 0 {
            self.s.lane_sel.set(0);
            self.s.dials.set(self.dial_values(TrackIx(0)));
        }
        self.step_preset(cx, 1);
        eprintln!("dev: auto step {} of {max}", done + 1);
    }

    /// Automation Mode (A): every track shows its automation lanes under it
    /// (Batch 5, R104). A track showing none gets its first one.
    fn toggle_automation_mode(&mut self) {
        let on = !self.s.arrangement.with_untracked(|a| a.auto_mode);
        self.s.arrangement.update(|a| a.set_auto_mode(on));
        self.clamp_lane_scroll();
        if crate::dev::enabled() {
            let n = self.s.arrangement.with_untracked(|a| (0..a.lanes.len()).map(|i| a.auto_lanes(i).len()).sum::<usize>());
            eprintln!("dev: automation mode {on} lanes {n}");
        }
        self.set_status(
            if on {
                "Automation Mode: each track's lanes are under it. Click a line to add a breakpoint, click a breakpoint to delete it; A hides them."
            } else {
                "Automation Mode off."
            }
            .into(),
        );
    }

    /// Shift+Tab (§3.1): the Clip view (the open clip's piano roll) ⇄ the
    /// Device view (the selected track's instrument). Back to the Clip view
    /// it reopens the clip the Device view replaced, else the selected clip.
    fn toggle_detail(&mut self) {
        // The mixer view: Shift+Tab shows or hides its Detail View (A1).
        if self.s.view_mixer.get_untracked() {
            let on = !self.s.mixer_detail.get_untracked();
            self.s.mixer_detail.set(on);
            if crate::dev::enabled() {
                eprintln!("dev: mixer detail {}", if on { "shown" } else { "hidden" });
            }
            if on && !self.s.piano_open.get_untracked() && !self.s.inspector.get_untracked() {
                self.set_status("Detail View shown: select a track's strip to see its device.".into());
            }
            return;
        }
        if self.s.piano_open.get_untracked() {
            self.detail_clip = self.s.piano.with_untracked(|p| p.clip);
            self.close_piano();
            if crate::dev::enabled() {
                eprintln!("dev: detail device (clip {:?})", self.detail_clip);
            }
            return;
        }
        let clip = self
            .s
            .arrangement
            .with_untracked(|a| a.first_selected().map(|c| c.id).or(self.detail_clip.filter(|id| a.clip(*id).is_some())));
        match clip {
            Some(id) => {
                self.open_piano(id);
                if crate::dev::enabled() {
                    eprintln!("dev: detail clip {id}");
                }
            }
            None => self.set_status("No clip to show: select a clip, or double-click one to open it in the Clip view.".into()),
        }
    }

    fn close_piano(&mut self) {
        if !self.s.piano_open.get_untracked() {
            return;
        }
        self.s.piano.update(|p| {
            p.clip = None;
            p.loop_clip = false;
            p.hover.clear();
        });
        self.sync_loop();
        self.s.piano_open.set(false);
        self.editor = Ctx::Arrangement;
        self.clamp_lane_scroll();
    }

    /// Whether the bottom panel has something to show: a selected clip, or a
    /// track (MS9/F18, `detail_track`).
    fn detail_wanted(&self) -> bool {
        let kept = self.detail_on_insert;
        self.s.arrangement.with_untracked(|a| !a.selection.is_empty() || detail_track(a, kept).is_some())
    }

    /// MS11, MS13: in a short window the rows shrink so four fit above the
    /// open bottom panel (Melody, Harmony, Bass and Drums, the song's step
    /// 4.1), and get their own height back when it closes, as Live's Optimize
    /// Height fits the tracks to the Arrangement's height (manual 6.1). A
    /// change follows the panel only once it has stayed open or closed for a
    /// double-click's time with no button held (`state::PanelFit`), so a click
    /// that opens or closes it moves no row under the pointer before the
    /// second click of a double-click (MS9/F18); a panel that would open
    /// under the pointer opens with them, not before (`sync_engine`; in Live a
    /// single click doesn't open the Detail View). Rows never go under
    /// `ROW_H_MIN`; in the shortest windows the panel gives what four such
    /// rows lack (`inspector_h`). When a row fit changes, the row at the top
    /// stays there and the panel's track is scrolled into view above it.
    /// `room` is what the lanes and the panel share.
    fn fit_rows(&mut self, cx: &EventContext, room: f32) {
        let piano = self.s.piano_open.get_untracked();
        let open = self.detail_wanted() || piano;
        let m = cx.mouse();
        let held = [m.left.state, m.right.state, m.middle.state].contains(&MouseButtonState::Pressed);
        let fit_open = self.panel_fit.step(open, held, Instant::now(), cx.environment().double_click_interval);
        // Where the panel's top (with the Main row above it) comes when it
        // opens: a pointer below it would have the panel open under it.
        let status = if status_bar_shown() { theme::tokens::STATUS_BAR_HEIGHT } else { 0.0 };
        let main_h = self.s.arrangement.with_untracked(views::main_track::total_h);
        let panel_top = self.window_logical.1 - status - inspector_h(room) - main_h;
        let (py, wh) = (m.cursor_y / self.scale, self.window_logical.1);
        self.pointer_under_panel = py >= panel_top && py < wh;
        if self.window_logical.1 <= 0.0 {
            return;
        }
        let lanes_h = if fit_open { room - inspector_h(room) } else { room };
        // A panel that waited (under the pointer) opens now, with the rows,
        // before the lane scroll is clamped (`sync_engine` agrees: `fit`).
        if fit_open && self.detail_wanted() {
            self.s.inspector.set_if_changed(true);
        }
        let cap = state::short_window_cap(lanes_h);
        if !self.s.arrangement.with_untracked(|a| a.needs_fit_short(cap, &self.rows_kept)) {
            return;
        }
        // The row at the top of the view stays there, at the same share of
        // its height.
        let scroll = self.s.lane_scroll.get_untracked();
        let anchor = self.s.arrangement.with_untracked(|a| a.lane_at(scroll).map(|i| (i, (scroll - a.lane_top(i)) / a.lanes[i].pitch())));
        self.s.arrangement.update(|a| {
            a.fit_short(cap, &self.rows_kept);
        });
        // The lanes' height as the panel will be this frame (it may open
        // with the rows, `sync_engine`).
        let view = if piano { self.lane_viewport_h() } else { lanes_h };
        let lane = self.s.lane_sel.get_untracked();
        let v = self.s.arrangement.with_untracked(|a| {
            let mut v = anchor.map_or(scroll, |(i, f)| a.lane_top(i) + f * a.lanes[i].pitch());
            // The panel's track in view (all of it, or its top if taller).
            if fit_open && lane < a.lanes.len() {
                let (top, bottom) = (a.lane_top(lane), a.lane_top(lane + 1));
                if top < v || bottom - top > view {
                    v = top;
                } else if bottom > v + view {
                    v = bottom - view;
                }
            }
            v.max(0.0)
        });
        self.s.lane_scroll.set_if_changed(v);
    }

    /// Keeps the lane scroll inside what the lane viewport allows. The lanes
    /// always scroll when they don't fit (polish pass): under the piano
    /// roll's split, or in a short window (above the inspector, if open).
    fn clamp_lane_scroll(&mut self) {
        let content = self.s.arrangement.with_untracked(|a| a.lanes_height());
        let viewport = self.lane_viewport_h();
        let max = (content - viewport).max(0.0);
        self.s.lane_scroll_max.set_if_changed(max);
        let v = self.s.lane_scroll.get_untracked().clamp(0.0, max);
        self.s.lane_scroll.set_if_changed(v);
    }

    /// The lane viewport's height, logical px: what the track rows have to
    /// show in.
    fn lane_viewport_h(&self) -> f32 {
        let main_h = self.s.arrangement.with_untracked(views::main_track::total_h);
        if self.s.piano_open.get_untracked() {
            // The split's pane holds the lanes and the Main row (§7: the lanes
            // give up its height; the piano roll keeps its own).
            self.s.piano_pane_h.get_untracked() - main_h
        } else {
            let inspector = if self.s.inspector.get_untracked() { self.s.inspector_h.get_untracked() } else { 0.0 };
            self.window_logical.1 - theme::tokens::TOPBAR_HEIGHT - theme::tokens::RULER_HEIGHT - inspector - chrome_bands(&self.s) - main_h
        }
    }

    /// Sets the song loop (the ruler's loop brace). `enable` also turns the
    /// loop light on (as a DAW's Loop Selection does). A piano-roll clip loop
    /// gives way to it.
    fn set_song_loop(&mut self, start: f64, end: f64, enable: bool) {
        let start = start.max(0.0);
        let end = end.max(start + PPQ as f64);
        self.loop_start_saved = start;
        self.loop_end_saved = end;
        if self.clip_looping {
            self.s.piano.update(|p| p.loop_clip = false);
            self.sync_loop();
        } else {
            self.s.transport.update(|t| {
                t.loop_start_ticks = start;
                t.loop_end_ticks = end;
            });
            self.send(Command::LoopStart(start));
            self.send(Command::LoopEnd(self.engine_loop_end(end)));
        }
        if enable && !self.s.loop_on.get_untracked() {
            self.s.loop_on.set(true);
            self.send(Command::LoopEnd(self.engine_loop_end(end)));
        }
    }

    fn sync_piano_lane_volume(&mut self) {
        let Some(id) = self.s.piano.with_untracked(|p| p.clip) else { return };
        let Some(lane) = self.s.arrangement.with_untracked(|a| a.clip(id).map(|c| c.lane)) else { return };
        // A note without a volume plays at full (15), scaled by the channel
        // volume; in the hardware decay modes the control is its decay speed.
        let Some((Chan(chan), params)) = self.track_params(TrackIx(lane)) else { return };
        let decay = ParamId::for_lane(chan).contains(&ParamId::Envelope) && params.get(chan, ParamId::Envelope) != 0;
        let v = if decay { params.get(chan, ParamId::Volume) as u8 } else { notes::MAX_VOLUME };
        if self.s.piano.with_untracked(|p| p.lane_volume) != v {
            self.s.piano.update(|p| p.lane_volume = v);
        }
    }

    /// "Loop clip": playback loops over the open clip (follows its edits);
    /// off restores the song loop.
    fn sync_loop(&mut self) {
        let p = self.s.piano.get_untracked();
        let want = if p.loop_clip {
            p.clip.and_then(|id| {
                self.s.arrangement.with_untracked(|a| a.clip(id).map(|c| (c.start_ticks as f64, c.end_ticks() as f64)))
            })
        } else {
            None
        };
        if want.is_none() && !self.clip_looping {
            return;
        }
        let tr = self.s.transport.get_untracked();
        let entering = want.is_some() && !self.clip_looping;
        if entering {
            // Remember the song loop to restore it afterwards.
            self.loop_end_saved = tr.loop_end_ticks;
            self.loop_start_saved = tr.loop_start_ticks;
        }
        self.clip_looping = want.is_some();
        let (start, end) = want.unwrap_or((self.loop_start_saved, self.loop_end_saved));
        if (tr.loop_start_ticks, tr.loop_end_ticks) != (start, end) {
            self.send(Command::LoopStart(start));
            self.send(Command::LoopEnd(self.engine_loop_end(end)));
            let outside = tr.playhead_ticks < start || tr.playhead_ticks >= end;
            self.s.transport.update(|t| {
                t.loop_start_ticks = start;
                t.loop_end_ticks = end;
            });
            if want.is_some() && outside {
                self.s.transport.update(|t| t.playhead_ticks = start);
                self.send(Command::Seek(start));
            }
        }
    }

    /// Pages the piano roll along with the playhead while playing.
    fn follow_playhead(&mut self, playhead: f64) {
        let p = self.s.piano.get_untracked();
        // The arrangement pages along too (F-32: one Follow for both editors),
        // unless a hand scroll paused it (AR-65).
        if p.follow && !self.s.follow_paused.get_untracked() {
            let (v, w) = self.s.arrangement.with_untracked(|a| (a.view, a.view_w as f64));
            let x = v.tick_to_x(playhead);
            if x < 0.0 || x > w * 0.95 {
                let to = (playhead - v.px_to_ticks(w * 0.05)).max(0.0);
                self.s.arrangement.update(|a| a.view.scroll_ticks = to);
            }
        }
        let (true, Some(id)) = (p.follow, p.clip) else { return };
        let Some((start, len)) = self.s.arrangement.with_untracked(|a| a.clip(id).map(|c| (c.start_ticks, c.len_ticks))) else {
            return;
        };
        let rel = playhead - start as f64;
        if rel < 0.0 || rel > len as f64 {
            return;
        }
        let visible = p.width_px as f64 / p.px_per_tick;
        if rel < p.scroll_ticks || rel > p.scroll_ticks + visible * 0.95 {
            let to = (rel - visible * 0.05).max(0.0);
            self.s.piano.update(|p| {
                p.scroll_ticks = to;
                // Never past the clip's end room (BA2, PR-13).
                p.scroll_ticks = p.scroll_ticks.min(p.max_scroll(len));
            });
        }
    }

    fn copy_notes(&mut self, cut: bool) {
        let p = self.s.piano.get_untracked();
        let Some(id) = p.clip else { return };
        let Some(clip) = self.s.arrangement.with_untracked(|a| a.clip(id).map(|c| notes::copy(&c.notes, &p.sel))) else {
            return;
        };
        if clip.is_empty() {
            return;
        }
        self.clipboard = clip;
        if cut {
            self.s.arrangement.update(|a| {
                if let Some(c) = a.clip_mut(id) {
                    notes::delete(&mut c.notes, &p.sel);
                }
            });
            self.s.piano.update(|p| p.sel.clear());
            self.commit();
        }
    }

    /// Ctrl+V: after the selection when there is one (repeated pastes chain),
    /// else at the playhead if it is inside the clip, else at the clip start.
    fn paste_notes(&mut self) {
        if self.clipboard.is_empty() {
            return;
        }
        let p = self.s.piano.get_untracked();
        let Some(id) = p.clip else { return };
        let playhead = self.s.transport.with_untracked(|t| t.playhead_ticks);
        let clipboard = self.clipboard.clone();
        let mut new = Vec::new();
        self.s.arrangement.update(|a| {
            let chan = a.clip(id).map_or(Chan(0), |c| a.lanes[c.lane].layout_chan());
            let _rule = notes::rule_scope(true);
            let Some(c) = a.clip_mut(id) else { return };
            let kind = RowKind::for_lane(chan.0);
            let rel = playhead - c.start_ticks as f64;
            let at = if let Some(at) = p.paste_at {
                at
            } else if let Some((_, end)) = notes::span(&c.notes, &p.sel) {
                end
            } else if rel >= 0.0 && rel < c.len_ticks as f64 {
                rel as u32
            } else {
                0
            };
            if at >= c.len_ticks {
                return;
            }
            let mut next = c.next_note_id;
            new = notes::paste(&mut c.notes, &mut next, &clipboard, at, kind);
            c.next_note_id = next;
        });
        if !new.is_empty() {
            // Used once: the next paste follows the pasted notes.
            self.s.piano.update(|p| {
                p.sel = new;
                p.paste_at = None;
            });
            self.commit();
        }
    }

    /// Once per pump tick: commit finished edits, keep the clip loop in step,
    /// autosave, expire the status line.
    fn idle_housekeeping(&mut self) {
        self.commit();
        if self.s.piano.with_untracked(|p| p.loop_clip) {
            self.sync_loop();
        }
        let now = Instant::now();
        if self.status_until.is_some_and(|t| now >= t) {
            self.status_until = None;
            self.s.status.set(String::new());
        }
        let every = match self.tests.autosave_ms {
            Some(ms) => Duration::from_millis(ms),
            None => Duration::from_secs(self.settings.autosave_secs as u64),
        };
        // While a restore is on offer the recovery file and its note are
        // the last session's: left alone until answered.
        if self.settings.autosave_secs == 0 || self.s.recovery_offer.get_untracked() {
            return;
        }
        let dirty = self.s.dirty.get_untracked();
        if !dirty && self.noted_unsaved != Some(false) {
            // Saved (or undone back to the saved song): nothing to restore.
            if let Some(r) = self.recovery.as_ref() {
                r.note(false, "");
            }
            self.noted_unsaved = Some(false);
        }
        let structure = self.s.arrangement.with_untracked(|a| structure_key(self.history.current(), a.lanes.len()));
        let structural = structure != self.structure;
        // A structural change (a track or clip added, deleted or moved), and
        // the first unsaved change, are written at once; the rest at the
        // interval.
        let now_due = structural || (dirty && self.noted_unsaved != Some(true));
        if now_due || now - self.last_autosave >= every {
            self.last_autosave = now;
            // The same parts `update_dirty` compares (B6), but `hides`:
            // not in the file, so the recovery file can't differ by it.
            let shown = self.s.arrangement.with_untracked(saved::shown_in_file);
            let (d, x, path) = (self.doc(), (self.extras(), shown), self.recovery.as_ref().map(|r| r.file()));
            let mut autosave = std::mem::take(&mut self.autosave);
            let done = autosave.due(d, x, path, || self.project());
            self.autosave = autosave;
            if done != autosave::Due::Busy {
                // Retried next tick while a write is still in progress.
                self.structure = structure;
            }
            if dirty && done != autosave::Due::Busy {
                if let Some(r) = self.recovery.as_ref() {
                    r.note(true, &self.s.file_path.get_untracked());
                }
                self.noted_unsaved = Some(true);
            }
        }
    }

    /// `CARTWAVE_PROJECT=path` opens a project at start (tests, benchmarks);
    /// `CARTWAVE_OPEN_CLIP=id` then opens that clip in the piano roll.
    fn apply_test_project(&mut self) {
        // Files on the command line (Open With, or a double-clicked file):
        // projects, MIDI and WAV files, in order.
        for arg in std::env::args_os().skip(1) {
            let path = std::path::PathBuf::from(arg);
            if path.is_file() {
                self.open_dropped(&path);
            }
        }
        let opened_arg = std::env::args_os().skip(1).any(|a| std::path::Path::new(&a).is_file());
        if self.settings.open_last && !opened_arg && crate::dev::var("CARTWAVE_PROJECT").is_none() {
            if let Some(last) = self.settings.recent.first().cloned().filter(|p| std::path::Path::new(p).is_file()) {
                self.open_project_file(std::path::Path::new(&last));
            }
        }
        if let Some(path) = crate::dev::var("CARTWAVE_PROJECT") {
            match file::load_with_version(std::path::Path::new(&path)) {
                Ok((p, version)) => {
                    let n = p.arrangement.clips.len();
                    self.load_project(p);
                    self.older_format = file::asks_save_as(version);
                self.file_version = Some(version);
                    eprintln!("dev: CARTWAVE_PROJECT {} ({n} clips)", shown::without_home(&path));
                    self.s.file_path.set(path);
                    self.mark_saved();
                    // Loading stops the transport: the test hooks that play start
                    // it again (they used to play only the demo song; B4A-D19).
                    if self.tests.autoplay || self.tests.stress {
                        self.send(Command::Play);
                        self.s.transport.update(|t| t.playing = true);
                    }
                }
                Err(e) => eprintln!("CARTWAVE_PROJECT: {}", shown::without_home(&e)),
            }
        }
        // `CARTWAVE_OPEN_EXPORT=wav|nsf|nsfe|rom` opens the export dialog on
        // that target (screenshots of the dialog without sending keys).
        // `CARTWAVE_OPEN_EXPORT=audio|wav|nsf|nsfe|rom|midi` opens the export
        // dialog on that card (screenshots of the dialog without sending
        // keys); `CARTWAVE_EXPORT_MORE=1` with More options open.
        if let Some(v) = crate::dev::var("CARTWAVE_OPEN_EXPORT") {
            use views::export_dialog::{Choice, ExportDialog, Pick};
            let choice = match v.as_str() {
                "wav" => Some(Choice::Audio),
                "nsfe" => Some(Choice::NesMusic),
                k => Choice::of_key(k),
            };
            if let Some(c) = choice {
                self.s.export_dlg.set(None);
                let mut d = ExportDialog::new(false);
                self.export_context(&mut d);
                d.choice = c;
                d.nsfe = v == "nsfe";
                d.pick(Pick::DontExport(crate::dev::var("CARTWAVE_EXPORT_STRICT").is_some_and(|v| v == "1")), None);
                d.more = crate::dev::var("CARTWAVE_EXPORT_MORE").is_some_and(|v| v == "1");
                self.s.export_dlg.set(Some(d));
                self.export_check();
                eprintln!("dev: CARTWAVE_OPEN_EXPORT {}", c.key());
            }
        }
        if let Some(id) = crate::dev::var("CARTWAVE_OPEN_CLIP").and_then(|v| v.parse().ok()) {
            self.open_piano(id);
            eprintln!("dev: CARTWAVE_OPEN_CLIP {id} (piano roll open: {})", self.s.piano_open.get_untracked());
        }
        // `CARTWAVE_SHOW=report|mixer|device`: starts with the checker's report
        // panel open, on the mixer, or with the first clip selected (the screenshots of T58).
        match crate::dev::var("CARTWAVE_SHOW").as_deref() {
            Some("report") => self.s.report_open.set(true),
            Some("fixes") => self.s.fix_open.set(true),
            Some("mixer") => self.s.view_mixer.set(true),
            // The first clip selected: the device panel (inspector) shows.
            Some("device") => self.s.arrangement.update(|a| a.selection = a.clips.first().map(|c| vec![c.id]).unwrap_or_default()),
            _ => {}
        }
        // `CARTWAVE_PIANO_ZOOM=px per bar` (the piano-roll benchmark shows
        // all 2,000 notes at 32).
        if let Some(ppb) = crate::dev::var("CARTWAVE_PIANO_ZOOM").and_then(|v| v.parse::<f64>().ok()) {
            let ppb = ppb.clamp(PianoState::MIN_PX_PER_BAR, PianoState::MAX_PX_PER_BAR);
            self.s.piano.update(|p| p.px_per_tick = ppb / TICKS_PER_BAR as f64);
        }
        // `CARTWAVE_PX_PER_BAR=100`: the arrangement's zoom (the design pass's
        // pixel comparison uses the mockup's 100 px per bar).
        if dev::enabled() {
            eprintln!("dev: spectrum style {} (settings)", views::chrome::SpectrumStyle::from_key(&self.settings.spectrum_style).key());
        }
        if let Some(ppb) = crate::dev::var("CARTWAVE_PX_PER_BAR").and_then(|v| v.parse::<f64>().ok()) {
            self.s.arrangement.update(|a| {
                a.view.px_per_tick = ppb / TICKS_PER_BAR as f64;
                a.view.scroll_ticks = 0.0;
            });
            eprintln!("dev: CARTWAVE_PX_PER_BAR {ppb}");
        }
    }
}

// ───────────────────────────── App shell (Batches 1 and 2) ─────────────────────────────

impl AppState {
    /// The audio configuration from Settings (a dev-mode `CARTWAVE_BUFFER`
    /// overrides the buffer for the benchmarks).
    fn engine_config(&self) -> EngineConfig {
        EngineConfig {
            sample_rate: self.settings.sample_rate,
            buffer_frames: self.tests.buffer.or(self.settings.buffer_frames),
            device_name: self.settings.audio_device.clone(),
        }
    }

    fn extras(&self) -> Extras {
        let tr = self.s.transport.get_untracked();
        let (loop_start, loop_end) = if self.clip_looping {
            (self.loop_start_saved, self.loop_end_saved)
        } else {
            (tr.loop_start_ticks, tr.loop_end_ticks)
        };
        Extras {
            target: self.s.target.get_untracked(),
            filter: self.filter,
            filter_auto: !self.filter_manual,
            loop_start: loop_start as u32,
            loop_end: loop_end as u32,
            loop_on: self.s.loop_on.get_untracked(),
            mute: self.s.mute.get_untracked(),
            solo: self.s.solo.get_untracked(),
            master_db: self.s.master_db.get_untracked(),
            format: self.s.project_format.get_untracked(),
        }
    }

    /// The document as it is now is the saved one (New, Open, Save).
    fn mark_saved(&mut self) {
        let d = self.doc();
        self.history.commit(d.clone());
        let extras = self.extras();
        self.saved = self.s.arrangement.with_untracked(|a| saved::Saved::of(a, d, extras));
        self.update_dirty();
    }

    /// Nothing on disk matches the document (a recovered session, a song
    /// made from a MIDI file).
    fn mark_unsaved(&mut self) {
        // No real document has a negative tempo.
        self.saved.doc = Doc::of(&state::Arrangement::empty(), -1.0, instruments::default_params());
        self.update_dirty();
    }

    /// F-01: dirty when the last committed document or the saved extras
    /// differ from the saved ones. Undoing back to the saved state is clean
    /// again (snapshots compare by content).
    fn update_dirty(&mut self) {
        let extras = self.extras();
        let dirty = !self.s.arrangement.with_untracked(|a| self.saved.matches(a, self.history.current(), &extras));
        self.s.dirty.set_if_changed(dirty);
    }

    /// The project's name for the title bar and prompts.
    fn project_name(&self) -> String {
        let p = self.s.file_path.get_untracked();
        std::path::Path::new(p.trim())
            .file_stem()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty())
            .unwrap_or("Untitled")
            .to_string()
    }

    /// F-01: before something replaces or closes the document, ask "Save /
    /// Don't Save / Cancel" if it has unsaved changes. No prompt when clean.
    /// `again`: the action, run again once Cartwave's own question (LX10)
    /// is answered.
    fn ask_save(&mut self, cx: &mut EventContext, doing: &str, again: save_question::Again) -> Proceed {
        // An edit still in flight counts.
        self.commit();
        self.update_dirty();
        if !self.s.dirty.get_untracked() {
            return Proceed::Clean;
        }
        let name = self.project_name();
        let text = format!("Do you want to save the changes to \"{name}\" before {doing}?\n\nIf you don't save, your changes will be lost.");
        match self.save_question(cx, &text, again) {
            Some(true) => {
                if self.save_cmd(cx) {
                    Proceed::Clean
                } else {
                    Proceed::Stop
                }
            }
            Some(false) => Proceed::Discard,
            None => Proceed::Stop,
        }
    }

    /// WN-07 (FX5): the window's size and place go to the settings once they
    /// have held still for [`WINDOW_SETTLE`] (`now`: at once, as the window
    /// closes), so the next start opens there, after a crash or a kill too.
    /// A size under the minimum (a minimized window) is never kept.
    fn keep_window_geometry(&mut self, now: bool) {
        let (w, h) = (self.window_logical.0.round() as u32, self.window_logical.1.round() as u32);
        let size = (w >= MIN_WINDOW_SIZE.0 && h >= MIN_WINDOW_SIZE.1).then_some([w, h]).or(self.settings.window_size);
        let place = self.window_place_seen.or(self.settings.window_place);
        if (size, place) == (self.settings.window_size, self.settings.window_place) {
            self.window_geometry_since = None;
            return;
        }
        let t = Instant::now();
        let since = *self.window_geometry_since.get_or_insert(t);
        if now || t - since >= WINDOW_SETTLE {
            self.settings.window_size = size;
            self.settings.window_place = place;
            // Not through `save_settings`: nothing on screen shows these, so
            // the settings signal (and what binds to it) is left alone.
            file::save_settings(&self.settings);
            self.window_geometry_since = None;
        }
    }

    /// Once, on the first tick with a window: a place restored on a screen
    /// that has gone since (a monitor unplugged) moves to the main screen's
    /// top-left corner, so the window is never out of reach (FX5).
    fn bring_window_on_screen(&mut self, cx: &mut EventContext) {
        if self.window_checked {
            return;
        }
        let Some(win) = cx.window() else { return };
        self.window_checked = true;
        if self.settings.window_place.is_none() {
            return;
        }
        let Ok(mut at) = win.outer_position() else { return };
        let size = win.outer_size();
        let rect = |x: i32, y: i32, w: u32, h: u32| [x, y, w as i32, h as i32];
        let screens: Vec<[i32; 4]> = win.available_monitors().map(|m| rect(m.position().x, m.position().y, m.size().width, m.size().height)).collect();
        if screens.is_empty() || file::reachable(rect(at.x, at.y, size.width, size.height), &screens) {
            return;
        }
        if let Some(m) = win.primary_monitor().or_else(|| win.available_monitors().next()) {
            let k = m.scale_factor();
            at.x = m.position().x + (48.0 * k) as i32;
            at.y = m.position().y + (48.0 * k) as i32;
            win.set_outer_position(at);
        }
    }

    /// The window is closing: autosave once more and end the session. After
    /// Don't Save with "Offer recovery after an unsaved quit" on, the
    /// recovery file stays and is offered at the next start.
    fn end_session(&mut self, discarded: bool) {
        let Some(r) = self.recovery.as_ref() else { return };
        // A restore still on offer (never answered) is kept, and offered
        // again next time for the same reason (BA22, Run 16).
        let pending = if self.s.recovery_offer.get_untracked() { self.recovery_why } else { None };
        match file::on_close(pending, discarded, self.settings.offer_recovery) {
            file::OnClose::KeepOffer(why) => r.keep_offer(why),
            file::OnClose::KeepUnsaved => r.end_session_unsaved(&self.project(), &self.s.file_path.get_untracked()),
            file::OnClose::Clean => r.end_session(),
        }
        if let Some(lock) = self.session_lock.take() {
            r.release(lock);
        }
    }


    /// Project Settings: the hardware target. Tracks on channels the new
    /// target lacks play as studio tracks, marked (C-01); nothing asks first.
    fn set_profile(&mut self, cx: &mut EventContext, chip: Target) {
        if chip == self.s.target.get_untracked() {
            return;
        }
        // No question first (spec §2): tracks on channels the new target
        // lacks keep them, and the checker marks them (C-01).
        let _ = cx;
        self.set_target(chip);
        self.commit();
    }

    /// Project Settings: the output filter (`None`: follow the profile).
    fn set_filter(&mut self, m: Option<FilterMode>) {
        match m {
            None => {
                self.filter_manual = false;
                self.filter = tracks::default_filter(self.s.target.get_untracked());
            }
            Some(m) => {
                self.filter_manual = true;
                self.filter = m;
            }
        }
        self.send(Command::Filter(self.filter));
        self.s.filter_label.set(self.filter.label());
        self.s.filter_state.set((self.filter, !self.filter_manual));
        self.last_audio_stats = None;
        self.update_dirty();
    }

    /// The new-project screen's choice while it is open.
    fn new_project_choice(&self) -> Option<new_project::Choice> {
        match self.s.modal.get_untracked() {
            Some(Modal::NewProject(c)) => Some(c),
            _ => None,
        }
    }

    /// Closes the new-project screen; `chosen`: a project is about to start
    /// from it (its choice is remembered). Cancel on the first start opens an
    /// empty NES project (spec §1); otherwise it keeps the song.
    fn close_new_project(&mut self, chosen: bool) {
        let Some(c) = self.new_project_choice() else { return };
        self.s.modal.set(None);
        if chosen {
            self.settings.new_project = c.key().to_string();
        }
        let first = std::mem::take(&mut self.first_start);
        if chosen || first {
            // Also marks the first start done: the settings file exists from now on.
            self.save_settings();
        }
        if first && !chosen {
            self.start_new_project(new_project::Choice::Nes);
        }
    }

    /// A new, untitled project for `c` (its parts on its voices).
    fn start_new_project(&mut self, c: new_project::Choice) {
        self.load_project(new_project::project(c));
        self.s.file_path.set(String::new());
        self.mark_saved();
        self.set_status("New project".into());
        if dev::enabled() {
            // The parts as made, for the checklist (`factory basics`): name=voice.
            let parts = self.s.arrangement.with_untracked(|a| {
                a.lanes.iter().map(|l| format!("{}={}", l.name, l.channel.map_or("none", new_project::voice_name))).collect::<Vec<_>>().join(", ")
            });
            eprintln!("dev: new project {} ({}): {parts}", c.key(), self.s.target.get_untracked().key());
        }
    }

    fn save_settings(&mut self) {
        file::save_settings(&self.settings);
        self.s.settings.set(self.settings.clone());
    }

    fn add_recent(&mut self, path: &str) {
        self.settings.add_recent(path);
        self.save_settings();
    }

    /// File > Open Recent > n. A file that has gone is removed, with a notice.
    fn open_recent(&mut self, cx: &mut EventContext, i: usize) {
        let Some(path) = self.settings.recent.get(i).cloned() else { return };
        if !std::path::Path::new(&path).is_file() {
            self.settings.recent.remove(i);
            self.save_settings();
            self.set_status(format!("{} was moved or deleted, so it was removed from Open Recent.", shown::file_name(std::path::Path::new(&path))));
            return;
        }
        if self.ask_save(cx, "opening another project", save_question::again(AppEvent::OpenRecent(i))) == Proceed::Stop {
            return;
        }
        self.open_project_file(std::path::Path::new(&path));
    }

    fn open_modal(&mut self, m: Modal) {
        self.s.menu.set(None);
        if m == Modal::Settings(SettingsTab::Audio) {
            self.s.audio_devices.set(Engine::output_devices());
            self.refresh_audio_info(None);
        }
        self.s.modal.set(Some(m));
    }

    fn refresh_audio_info(&mut self, gap_ms: Option<f64>) {
        let info = match self.engine.as_ref() {
            Some(e) => format!("Now playing on {}", e.device_info()),
            None => "Audio is off in this session.".to_string(),
        };
        let info = match gap_ms {
            Some(g) => format!("{info}  ·  last change: {g:.0} ms between callbacks"),
            None => info,
        };
        self.s.audio_info.set(info);
    }

    /// One change from the Settings panel: applied at once and saved.
    fn set_setting(&mut self, cx: &mut EventContext, v: Set) {
        let st = &mut self.settings;
        let mut audio = false;
        match v {
            Set::Device(d) => {
                st.audio_device = d;
                audio = true;
            }
            Set::Buffer(b) => {
                st.buffer_frames = b;
                audio = true;
            }
            Set::Rate(r) => {
                st.sample_rate = r;
                audio = true;
            }
            Set::FrameCap(c) => {
                st.frame_cap = c;
                self.cap = FrameCap::from_setting(c);
                self.apply_frame_cap(cx);
            }
            Set::UiScale(p) => {
                st.ui_scale = p;
                let f = st.ui_scale_factor();
                cx.emit(WindowEvent::SetUserScaleFactor(f));
            }
            Set::ArrangementGrid(g) => {
                self.s.arrangement.update(|a| a.use_default_grid(&g));
                st.arrangement_grid = g;
            }
            Set::PianoGrid(g) => {
                let grid = notes::Grid::from_label(&g);
                st.piano_grid = g;
                self.s.piano.update(|p| p.grid = grid);
            }
            Set::Follow(f) => {
                st.follow_playhead = f;
                self.s.piano.update(|p| p.follow = f);
                self.s.follow_paused.set_if_changed(false);
            }
            Set::AutoTrackColours(b) => st.auto_track_colours = b,
            Set::ReducedAutoColours(b) => st.reduced_auto_colours = b,
            Set::NewClipColour(v) => st.new_clip_colour = v,
            Set::Autosave(secs) => st.autosave_secs = secs,
            Set::OfferRecovery(b) => st.offer_recovery = b,
            Set::OpenLast(b) => st.open_last = b,
            Set::Unsilence(id) => st.silenced.retain(|x| *x != id),
            Set::UnsilenceAll => st.silenced.clear(),
            Set::HeadersRight(b) => st.headers_right = b,
            Set::StripByClips(b) => st.strip_by_clips = b,
            Set::BrowserRight(b) => st.browser_right = b,
            Set::ShowOverview(b) => st.show_overview = b,
            Set::LockEnvelopes(b) => st.lock_envelopes = b,
            Set::HeaderWidth(w) => st.header_width = views::header_layout::clamp_width(w),
            Set::BrowserWidth(w) => st.browser_width = views::browser::clamp_width(w),
        }
        self.header_from_settings();
        if dev::enabled() {
            let st = &self.settings;
            eprintln!("dev: look headers_right={} strip_by_clips={} browser_right={} overview={} width={}", st.headers_right, st.strip_by_clips, st.browser_right, st.show_overview, st.header_width);
        }
        self.save_settings();
        if audio {
            self.apply_audio();
        }
    }

    /// Settings > Audio changed: switch the running engine through its
    /// rebuild path, and measure the gap a moment later.
    fn apply_audio(&mut self) {
        let cfg = self.engine_config();
        let Some(e) = self.engine.as_mut() else { return };
        e.shared().max_gap_ns.store(0, std::sync::atomic::Ordering::Relaxed);
        if e.reconfigure(cfg) {
            self.audio_switch = Some(Instant::now());
            self.s.audio_load.set((0, 0));
            self.last_load = None;
        }
    }

    /// Runs an action from the keyboard (`menu: false`) or a menu (`true`).
    /// Returns whether it was handled (the key is then consumed).
    fn run_action(&mut self, cx: &mut EventContext, a: Action, menu: bool) -> bool {
        let piano = self.piano_active();
        if let Some(handled) = self.run_b3(cx, a) {
            return handled;
        }
        match a {
            Action::New => cx.emit(AppEvent::NewProjectScreen),
            Action::Open => cx.emit(AppEvent::OpenProject),
            Action::Save => {
                self.save_cmd(cx);
            }
            Action::SaveAs => {
                self.save_project_as();
            }
            Action::ExportAudio => cx.emit(AppEvent::ExportWav),
            Action::Quit => cx.emit(WindowEvent::WindowClose),
            Action::Undo => self.undo(false),
            Action::Redo => self.undo(true),
            // BA2: the piano roll's view keys work as soon as it is the
            // active editor (a clip just opened by a double-click in the
            // arrangement leaves the focus there), not only once clicked.
            Action::FitWidth
            | Action::FitHeight
            | Action::PageOctaveUp
            | Action::PageOctaveDown
            | Action::PageRowUp
            | Action::PageRowDown
            | Action::PageTimeLeft
            | Action::PageTimeRight => {
                if !piano {
                    return false;
                }
                cx.emit_custom(Event::new(PianoCmd(a)).target(Entity::root()).propagate(Propagation::Subtree));
            }
            // The Edit menu while the piano roll is the active editor: the
            // piano roll does it (its keys reach it directly when focused).
            Action::Cut | Action::Copy | Action::Paste | Action::Duplicate | Action::Delete | Action::SelectAll | Action::Quantize
                if menu && piano =>
            {
                cx.emit_custom(Event::new(PianoCmd(a)).target(Entity::root()).propagate(Propagation::Subtree));
            }
            // R86 / R87: with a track selected (no clip, no time selection),
            // Delete and Duplicate act on the track wherever the focus is (a
            // header click doesn't focus the arrangement).
            Action::Delete | Action::Duplicate
                if !piano && self.s.time_sel.with_untracked(|t| t.is_none()) && self.s.arrangement.with_untracked(|a| a.selection.is_empty() && !a.track_sel.is_empty()) =>
            {
                if a == Action::Delete {
                    self.delete_tracks(None);
                } else {
                    self.duplicate_tracks(None);
                }
            }
            Action::Cut | Action::Copy | Action::Paste | Action::Duplicate | Action::Delete | Action::Quantize => return false,
            // Keys: the focused editor handles these itself.
            Action::SelectAll | Action::OpenClip if !menu => return false,
            Action::SelectAll => {
                self.s.arrangement.update(|a| a.selection = a.clips.iter().map(|c| c.id).collect());
            }
            Action::OpenClip => return false,
            Action::Settings => self.open_modal(Modal::Settings(SettingsTab::Audio)),
            Action::InsertClip => self.insert_clips(),
            Action::InsertTrack => self.insert_track(None),
            Action::DuplicateTrack => self.duplicate_tracks(None),
            Action::DeleteTrack => self.delete_tracks(None),
            Action::LoopSelection => self.run_menu_action(cx, MenuAction::Cmd(Action::LoopSelection)),
            Action::PlayStop => cx.emit(AppEvent::TogglePlay),
            Action::Tap => cx.emit(AppEvent::Tap),
            Action::Rewind => {
                let lane = self.s.arrangement.with_untracked(|a| a.insert.1);
                self.set_insert(0, lane);
                if self.s.transport.with_untracked(|t| t.playing) {
                    cx.emit(AppEvent::SetPlayhead(0.0));
                }
            }
            Action::ToggleBrowser => cx.emit(AppEvent::ToggleBrowser),
            Action::ContextMenu => self.keyboard_menu(cx, if piano { Ctx::PianoRoll } else { Ctx::Arrangement }),
            Action::FindInBrowser => {
                if self.s.browser_open.get_untracked() {
                    views::browser::find(cx);
                } else {
                    // The field is built with the browser: it starts editing then.
                    views::browser::find_on_build();
                    cx.emit(AppEvent::ToggleBrowser);
                }
            }
            Action::ToggleMixer => cx.emit(AppEvent::ShowMixer(!self.s.view_mixer.get_untracked())),
            Action::ToggleDetail => self.toggle_detail(),
            Action::ShowOverview => {
                let on = !self.settings.show_overview;
                self.set_setting(cx, Set::ShowOverview(on));
                self.clamp_lane_scroll();
            }
            Action::Follow => cx.emit(AppEvent::TogglePianoFollow),
            // BA2, PR-69 (Live's Toggle Full-Size Clip View): the piano roll
            // takes all the height but one track; again, back.
            Action::FullClipView => {
                if !self.s.piano_open.get_untracked() {
                    self.set_status("Open a clip first: the full-size view is for the piano roll.".into());
                } else {
                    let h = self.s.piano_pane_h.get_untracked();
                    let to = match self.pane_before_full.take() {
                        Some(before) if h <= PIANO_PANE_MIN => before,
                        _ if h > PIANO_PANE_MIN => {
                            self.pane_before_full = Some(h);
                            PIANO_PANE_MIN
                        }
                        _ => PIANO_PANE_DEFAULT,
                    };
                    cx.emit(AppEvent::SetPianoPaneHeight(to));
                }
            }
            Action::Escape => {
                if self.s.menu.with_untracked(|m| m.is_some()) {
                    // As closing the menu any other way: a previewed colour goes back (MC-D15).
                    self.restore_colours();
                    self.s.menu.set(None);
                } else if self.s.guide.get_untracked() {
                    self.s.guide.set(false);
                } else if self.s.piano_open.get_untracked() {
                    self.close_piano();
                } else {
                    self.s.arrangement.update(|a| {
                        a.selection.clear();
                        a.track_sel.clear();
                    });
                    self.detail_on_insert = false;
                    self.lane_clicked = false;
                    self.s.time_sel.set(None);
                }
            }
            // Enter presses the open dialog's one white default button (E2,
            // BASICS DG-02/DG-10): Export… in Export, Close in the panels and the
            // checker's report. When that button has the focus the toolkit presses
            // it on key-up; otherwise the focus moves to it first, so the focused
            // button isn't pressed as well.
            Action::ConfirmDialog => {
                if !self.s.dialog_open() || views::dialog::enter(cx) {
                    return true;
                }
                if self.save_question_open() {
                    cx.emit(AppEvent::SaveQuestion(save_question::Answer::Save));
                } else if self.s.recovery_offer.get_untracked() {
                    cx.emit(AppEvent::RecoverAccept);
                } else if self.s.voice_table.with_untracked(|v| v.is_some()) {
                    cx.emit(AppEvent::VoiceImport);
                } else if self.new_project_choice().is_some() {
                    cx.emit(AppEvent::NewProjectCreate);
                } else if self.s.modal.with_untracked(|m| m.is_some()) {
                    self.s.modal.set(None);
                } else if self.s.fix_open.get_untracked() {
                    self.close_fixes();
                } else if self.s.report_open.get_untracked() {
                    self.s.report_open.set(false);
                } else if self.s.export_dlg.with_untracked(|d| d.as_ref().is_some_and(|d| d.blocked().is_none())) {
                    self.export_go();
                }
            }
            // Settings: Ctrl+Tab / Ctrl+Shift+Tab (Option on macOS) change tabs (DG-11).
            Action::NextDialogTab | Action::PrevDialogTab => {
                if let Some(Modal::Settings(tab)) = self.s.modal.get_untracked() {
                    let t = tab.step(a == Action::NextDialogTab);
                    self.open_modal(Modal::Settings(t));
                    views::dialog::want(views::modal::tab_place(t));
                }
            }
            Action::Shorten | Action::Lengthen | Action::PrevNote | Action::NextNote => return false,
            // D (⌘⌫ on macOS) in Cartwave's own save question (LX10).
            Action::DontSave => {
                if self.save_question_open() {
                    cx.emit(AppEvent::SaveQuestion(save_question::Answer::DontSave));
                }
            }
            Action::CloseDialog => {
                // Esc in the restore offer is Don't Restore (the owner, Run 17):
                // the copy is kept aside as recovery-declined.cartwave, so no
                // work is lost to the key.
                if self.save_question_open() {
                    cx.emit(AppEvent::SaveQuestion(save_question::Answer::Cancel));
                } else if self.s.recovery_offer.get_untracked() {
                    cx.emit(AppEvent::RecoverDiscard);
                } else if self.s.voice_table.with_untracked(|v| v.is_some()) {
                    cx.emit(AppEvent::VoiceCancel);
                } else if self.new_project_choice().is_some() {
                    self.close_new_project(false);
                } else if self.s.modal.with_untracked(|m| m.is_some()) {
                    self.s.modal.set(None);
                } else if self.s.fix_open.get_untracked() {
                    self.close_fixes();
                } else if self.s.report_open.get_untracked() {
                    self.s.report_open.set(false);
                } else if self.export_job.is_none() {
                    cx.emit(AppEvent::ExportClose);
                }
            }
            Action::TransposeUp
            | Action::TransposeDown
            | Action::OctaveUp
            | Action::OctaveDown
            | Action::NudgeLeft
            | Action::NudgeRight
            | Action::CutTime
            | Action::CopyTime
            | Action::PasteTime
            | Action::DuplicateTime
            | Action::DeleteTime
            | Action::InsertSilence
            | Action::Split
            | Action::Consolidate
            | Action::Rename
            | Action::Continue
            | Action::ZoomIn
            | Action::ZoomOut
            | Action::ZoomToSelection
            | Action::ZoomBack
            | Action::ZoomToFit
            | Action::FitSong
            | Action::FitTracks
            | Action::DrawMode
            | Action::GridNarrow
            | Action::GridWiden
            | Action::GridTriplet
            | Action::GridSnap
            | Action::GridAdaptive
            | Action::MarkerLeft
            | Action::MarkerRight
            | Action::TrackUp
            | Action::TrackDown
            | Action::GettingStarted
            | Action::TextConfirm
            | Action::TextCancel
            | Action::TextNext
            | Action::TextSelectAll
            | Action::TextCopy
            | Action::TextCut
            | Action::TextPaste => return false,
            Action::AutomationMode => self.toggle_automation_mode(),
            Action::LockEnvelopes => {
                let on = !self.settings.lock_envelopes;
                self.set_setting(cx, Set::LockEnvelopes(on));
                self.set_status(if on { "Lock Envelopes on: automation stays at its song position when clips move." } else { "Lock Envelopes off: clips take their automation with them when they move." }.into());
            }
            Action::AutomationArm => {
                let on = !self.s.auto_arm.get_untracked();
                self.s.auto_arm.set(on);
                if dev::enabled() {
                    eprintln!("dev: automation arm {on}");
                }
                self.set_status(if on { "Automation Arm on: moving a control while the song plays records its automation." } else { "Automation Arm off." }.into());
            }
            Action::ReEnableAutomation => {
                let any = self.s.arrangement.with_untracked(|a| !a.automation.overridden.is_empty());
                self.s.arrangement.update(|a| {
                    a.automation.re_enable();
                });
                if dev::enabled() {
                    eprintln!("dev: re-enable automation ({any})");
                }
                self.set_status(if any { "Automation re-enabled: every overridden control follows its envelope again." } else { "Nothing to re-enable: no control is overridden." }.into());
            }
            Action::DeleteAutomation => return self.delete_automation(),
            Action::DevStats => cx.emit(AppEvent::ToggleStats),
            Action::DevStress => cx.emit(AppEvent::ToggleStress),
            Action::DevReloadStyles => cx.emit(WindowEvent::ReloadStyles),
            Action::DevFrameCap => cx.emit(AppEvent::CycleFrameCap),
            Action::DevFilter => cx.emit(AppEvent::CycleFilter),
        }
        true
    }

    /// Input from the in-window menu bar's views (Linux, `views::menubar`).
    fn menubar_input(&mut self, cx: &mut EventContext, i: views::menubar::Input) {
        use views::menubar::Input;
        let m = menubar::build(&self.menu_state());
        let mut nav = self.s.menubar.get_untracked();
        let was_open = nav.is_open();
        let cmd = match i {
            Input::ClickTitle(t) => {
                nav.click_title(&m, t);
                None
            }
            Input::HoverTitle(t) => {
                nav.hover_title(&m, t);
                None
            }
            Input::HoverRow(r) => {
                nav.hover_row(&m, r);
                None
            }
            Input::HoverSub(r) => {
                nav.hover_sub_row(r);
                None
            }
            Input::ReleaseRow(r) => {
                nav.hover_row(&m, Some(r));
                nav.activate(&m)
            }
            Input::ReleaseSub(r) => {
                nav.hover_sub_row(Some(r));
                nav.activate(&m)
            }
            Input::Close => {
                nav.close();
                None
            }
        };
        if dev::enabled() {
            eprintln!("dev: menubar {i:?} -> menu {:?} row {:?} cmd {cmd:?}", nav.menu, nav.row);
        }
        self.set_menubar(nav, was_open);
        if let Some(c) = cmd {
            self.run_menu_cmd(cx, c);
        }
    }

    /// A key for the in-window menu bar: while a menu is open every key is
    /// its own (arrows, Enter, Escape, letters); while closed, F10 and
    /// Alt+the underlined letter open it (not while a dialog is open).
    /// Returns whether the bar took the key.
    fn menubar_key(&mut self, code: &Code, key: Option<&vizia::prelude::Key>, mods: &Modifiers, cx: &mut EventContext) -> bool {
        use menubar::Key as K;
        let mut nav = self.s.menubar.get_untracked();
        let letter = || {
            let name = format!("{code:?}");
            name.strip_prefix("Key").and_then(|l| l.chars().next()).filter(|_| name.len() == 4)
        };
        if !nav.is_open() {
            if self.s.dialog_open() || crate::input::command(mods) {
                return false;
            }
            let m = menubar::build(&self.menu_state());
            let open = match code {
                Code::F10 if !mods.alt() && !mods.shift() => Some(0),
                _ if mods.alt() && !mods.shift() => letter().and_then(|c| menubar::menu_for_letter(&m, c)),
                _ => None,
            };
            let Some(i) = open else { return false };
            nav.open(&m, i, true);
            if dev::enabled() {
                eprintln!("dev: menubar opens {i} from {code:?}");
            }
            self.set_menubar(nav, false);
            return true;
        }
        let k = match code {
            Code::ArrowLeft => Some(K::Left),
            Code::ArrowRight => Some(K::Right),
            Code::ArrowUp => Some(K::Up),
            Code::ArrowDown => Some(K::Down),
            Code::Home => Some(K::Home),
            Code::End => Some(K::End),
            Code::Enter | Code::NumpadEnter | Code::Space => Some(K::Enter),
            Code::Escape => Some(K::Escape),
            // Left Alt only: the toolkit gives right Alt no physical code (KB1).
            Code::F10 | Code::AltLeft => Some(K::Toggle),
            _ if !crate::input::command(mods) => {
                // Alt+another letter: that menu; a plain letter: a row.
                if mods.alt() {
                    let m = menubar::build(&self.menu_state());
                    if let Some(i) = letter().and_then(|c| menubar::menu_for_letter(&m, c)) {
                        nav.open(&m, i, true);
                        self.set_menubar(nav, true);
                    }
                    return true;
                }
                letter().map(K::Char).or_else(|| match key {
                    Some(vizia::prelude::Key::Character(c)) => c.chars().next().map(K::Char),
                    _ => None,
                })
            }
            _ => None,
        };
        let Some(k) = k else { return true };
        let m = menubar::build(&self.menu_state());
        let cmd = nav.key(&m, k);
        if dev::enabled() {
            eprintln!("dev: menubar key {k:?} -> menu {:?} row {:?} sub {:?} cmd {cmd:?}", nav.menu, nav.row, nav.sub_open.then_some(nav.sub_row));
        }
        self.set_menubar(nav, true);
        if let Some(c) = cmd {
            self.run_menu_cmd(cx, c);
        }
        true
    }

    /// Stores the bar's state; opening it closes a context menu.
    fn set_menubar(&mut self, nav: menubar::Nav, was_open: bool) {
        if nav.is_open() && !was_open && self.s.menu.with_untracked(|m| m.is_some()) {
            self.restore_colours();
            self.s.menu.set(None);
        }
        self.s.menubar.set_if_changed(nav);
        self.s.menubar_state.set_if_changed(self.menu_state());
    }

    fn run_menu_cmd(&mut self, cx: &mut EventContext, c: menus::Cmd) {
        use menus::Cmd;
        #[cfg(target_os = "macos")]
        if !self.mac_menu_gate(cx, c) {
            return;
        }
        match c {
            Cmd::Action(a) => {
                self.run_action(cx, a, true);
            }
            Cmd::NewFromMidi => cx.emit(AppEvent::NewFromMidi),
            Cmd::ImportAudio => cx.emit(AppEvent::ImportAudio),
            Cmd::ImportMidi => cx.emit(AppEvent::ImportMidiTracks),
            Cmd::ProjectSettings => self.open_modal(Modal::ProjectSettings),
            Cmd::InsertTrackKind(k) => self.insert_track(chip::voice::VoiceKind::ALL.get(k as usize).copied()),
            Cmd::OpenRecent(i) => self.open_recent(cx, i),
            Cmd::ClearRecent => {
                self.settings.recent.clear();
                self.save_settings();
            }
            Cmd::About => self.open_modal(Modal::About),
            Cmd::ShortcutSheet => self.open_modal(Modal::Shortcuts),
        }
    }

    /// macOS: a menu key equivalent (⌘Z, ⌘A, ⌘C, …) is taken by the menu bar
    /// before the window sees the key, so the key path's context rules (F-03:
    /// typing never reaches the document; dialogs: only their own keys) are
    /// applied here as well (MAC-CATCHUP.md, MC-D3). While a text field is
    /// being edited, Cut / Copy / Paste / Select All go to the field, as Edit
    /// menus do on macOS; while a field is edited or a dialog is open, the
    /// editor commands (Undo, Duplicate, Delete, zoom, …) do nothing. File,
    /// app and Help commands still work. Returns whether `c` should run.
    #[cfg(target_os = "macos")]
    fn mac_menu_gate(&mut self, cx: &mut EventContext, c: menus::Cmd) -> bool {
        use menus::Cmd;
        let text = self.text_edit.filter(|e| *e == cx.focused());
        let modal = self.s.modal.with_untracked(|m| m.is_some()) || self.s.export_dlg.with_untracked(|d| d.is_some());
        if text.is_none() && !modal {
            return true;
        }
        if let (Some(field), Cmd::Action(a)) = (text, c) {
            let to_field = match a {
                Action::Cut => Some(TextEvent::Cut),
                Action::Copy => Some(TextEvent::Copy),
                Action::Paste => Some(TextEvent::Paste),
                Action::SelectAll => Some(TextEvent::SelectAll),
                _ => None,
            };
            if let Some(e) = to_field {
                cx.emit_to(field, e);
                return false;
            }
        }
        // App-level commands: they don't act on the editor behind the field
        // or the dialog.
        matches!(
            c,
            Cmd::Action(Action::New | Action::Open | Action::Save | Action::SaveAs | Action::ExportAudio | Action::Quit | Action::Settings)
                | Cmd::NewFromMidi
                | Cmd::ImportMidi
                | Cmd::ImportAudio
                | Cmd::ProjectSettings
                | Cmd::OpenRecent(_)
                | Cmd::ClearRecent
                | Cmd::About
                | Cmd::ShortcutSheet
        )
    }

    /// What the menu bar shows (enabled items, check marks, Open Recent).
    fn menu_state(&self) -> menus::MenuState {
        let (can_undo, can_redo) = (self.history.can_undo(), self.history.can_redo());
        let piano = self.s.piano_open.get_untracked() && self.editor == Ctx::PianoRoll;
        let notes_selected = self.s.piano.with_untracked(|p| !p.sel.is_empty());
        let clips = self.s.arrangement.with_untracked(|a| !a.selection.is_empty());
        menus::MenuState {
            can_undo,
            can_redo,
            piano,
            notes_selected,
            can_paste: if piano { !self.clipboard.is_empty() } else { self.clip_board.is_some() },
            selection: if piano { notes_selected } else { clips },
            time_selection: self.s.time_sel.with_untracked(|t| t.is_some()),
            browser: self.s.browser_open.get_untracked(),
            follow: self.s.piano.with_untracked(|p| p.follow),
            can_paste_time: self.clip_board.is_some(),
            range: self.time_range().is_some(),
            can_rename: self.s.arrangement.with_untracked(|a| a.selection.len() == 1 || (a.selection.is_empty() && a.track_sel.len() == 1)),
            can_split: if piano { notes_selected } else { self.time_range().is_some() || self.s.arrangement.with_untracked(|a| a.clips.iter().any(|c| c.lane == a.insert.1 && c.start_ticks < a.insert.0 && c.end_ticks() > a.insert.0)) },
            can_consolidate: if piano { notes_selected } else { self.s.time_sel.with_untracked(|t| t.is_some()) || self.s.arrangement.with_untracked(|a| a.selection.len() > 1) },
            can_zoom_back: if piano { true } else { !self.zoom_back.is_empty() },
            draw: self.s.piano.with_untracked(|p| p.draw),
            overview: self.settings.show_overview,
            mixer: self.s.view_mixer.get_untracked(),
            track_selected: self.s.arrangement.with_untracked(|a| !a.track_sel.is_empty()),
            tracks: self.s.arrangement.with_untracked(|a| a.lanes.len()),
            automation: self.s.arrangement.with_untracked(|a| a.auto_mode),
            lock_envelopes: self.settings.lock_envelopes,
            recent: self
                .settings
                .recent
                .iter()
                .map(|p| shown::recent_row(p, shortcuts::MACOS))
                .collect(),
        }
    }

    /// Once, on the first tick with a window: the native menu bar.
    #[cfg(feature = "menus")]
    fn install_menus(&mut self, cx: &mut EventContext) {
        if self.menus_tried {
            return;
        }
        let Some(win) = cx.window() else { return };
        self.menus_tried = true;
        // Missing files leave Open Recent, with a notice.
        let gone = self.settings.prune_recent();
        if !gone.is_empty() {
            self.save_settings();
            self.set_status(format!("Removed {} missing project(s) from Open Recent.", gone.len()));
        }
        let m = menus::NativeMenus::build(&self.menu_state());
        // Menu commands arrive on the UI thread (muda's window subclass) and
        // go through the usual event path.
        let proxy = std::sync::Mutex::new(cx.get_proxy());
        muda::MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: muda::MenuEvent| {
            if let Some(c) = menus::Cmd::from_id(&e.id.0) {
                if let Ok(mut p) = proxy.lock() {
                    let _ = p.emit(AppEvent::MenuCmd(c));
                }
            }
        })));
        #[cfg(target_os = "windows")]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            let hwnd = win.window_handle().ok().and_then(|h| match h.as_raw() {
                RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
                _ => None,
            });
            self.hwnd = hwnd;
            if let Some(hwnd) = hwnd {
                // The bar takes its height from the client area: grow the
                // window by it so the content keeps its size.
                let before = win.inner_size();
                match m.attach_hwnd(hwnd) {
                    Ok(()) => {
                        let _ = win.request_inner_size(before);
                    }
                    Err(e) => eprintln!("menu bar: {e}"),
                }
            }
        }
        #[cfg(target_os = "macos")]
        {
            let _ = &win;
            m.attach_nsapp();
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        let _ = &win;
        self.menus = Some(m);
    }

    #[cfg(not(feature = "menus"))]
    fn install_menus(&mut self, _cx: &mut EventContext) {}

    /// `CARTWAVE_STATE_OUT`: at most every `state_out::MIN_GAP`, the
    /// snapshot of what a person sees, written when it changed.
    fn write_state(&mut self, cx: &mut EventContext) {
        let now = Instant::now();
        if !self.state_out.as_ref().is_some_and(|w| w.due(now)) {
            return;
        }
        let snap = self.state_snapshot(cx);
        if let Some(w) = self.state_out.as_mut() {
            w.offer(snap, now);
        }
    }

    /// A native dialog is about to block the UI thread (or, `None`, it closed):
    /// the state file says so at once.
    fn state_blocking(&mut self, name: &str, buttons: &[&str], default: &str) {
        if let Some(w) = self.state_out.as_mut() {
            w.blocking((!name.is_empty()).then(|| state_out::Dialog {
                name: name.into(),
                native: true,
                buttons: buttons.iter().map(|b| b.to_string()).collect(),
                default: default.into(),
                ..Default::default()
            }));
        }
    }

    /// A listed view that the signal hiding it (`Display::None`) has hidden.
    /// A hidden view keeps the bounds of its last layout in the cache (only
    /// what shows is laid out), so the snapshot leaves it out by that signal,
    /// as a person doesn't see it: in the narrowest window the export key and
    /// CPU / MEMORY were listed where they last were, past the window's right
    /// edge (LX8, the basics line WN-01).
    fn hidden_region(&self, name: &str) -> bool {
        match name {
            state_out::EXPORT_KEY => !self.s.export_key.get_untracked(),
            "cpu-mem" => !self.s.bar_fit.get_untracked().cpu_mem,
            "side-switch" => !side::shown(self.s.target.get_untracked()),
            _ => false,
        }
    }

    fn state_snapshot(&self, cx: &mut EventContext) -> state_out::Snapshot {
        use state_out as so;
        let scale = cx.scale_factor();
        let win = cx.cache.get_bounds(Entity::root());
        // The named views' rectangles (physical px).
        let mut rects: Vec<(&'static str, [i32; 4], Entity)> = Vec::new();
        for name in so::REGIONS {
            if self.hidden_region(name) {
                continue;
            }
            if let Some(e) = cx.with_current(Entity::root(), |cx| cx.get_entity_by_element_id(name)) {
                let b = cx.cache.get_bounds(e);
                if b.w > 0.0 && b.h > 0.0 {
                    rects.push((name, [b.x.round() as i32, b.y.round() as i32, b.w.round() as i32, b.h.round() as i32], e));
                }
            }
        }
        // Controls found by their id (a lookup, not a walk); the piano
        // roll's header only while it shows, the restore keys only while
        // the offer does.
        let mut ids: Vec<&'static str> = Vec::new();
        if self.s.piano_open.get_untracked() {
            ids.extend(so::ID_REGIONS);
        }
        if self.s.recovery_offer.get_untracked() {
            ids.extend(so::RESTORE_REGIONS);
        }
        if self.save_question_open() {
            ids.extend(save_question::REGIONS);
        }
        if self.s.voice_table.with_untracked(|v| v.is_some()) {
            ids.extend(so::VOICE_REGIONS);
        }
        if self.s.fix_open.get_untracked() {
            ids.extend(so::FIX_REGIONS);
        }
        match self.s.modal.get_untracked() {
            Some(Modal::NewProject(_)) => ids.extend(so::NEW_PROJECT_REGIONS),
            Some(Modal::ProjectSettings) => ids.extend(so::PROJECT_SETTINGS_REGIONS),
            _ => {}
        }
        ids.extend(so::BANNER_REGIONS);
        ids.push(so::EXPORT_KEY);
        ids.push(so::BROWSER_SEARCH);
        if self.s.export_dlg.with_untracked(|d| d.is_some()) {
            ids.extend(so::EXPORT_REGIONS);
            ids.extend(views::export_dialog::LOUD_REGIONS);
        }
        {
            for name in ids.into_iter().filter(|n| !self.hidden_region(n)) {
                if let Some(e) = cx.resolve_entity_identifier(name) {
                    let b = cx.cache.get_bounds(e);
                    if b.w > 0.0 && b.h > 0.0 {
                        rects.push((name, [b.x.round() as i32, b.y.round() as i32, b.w.round() as i32, b.h.round() as i32], e));
                    }
                }
            }
        }
        // The NES side's marks as drawn (SN4 job 2).
        let nes_state = {
            let m = self.s.nes.get_untracked();
            let px = |x: f32, y: f32, w: f32, h: f32| [(x).round() as i32, (y).round() as i32, (w).round() as i32, (h).round() as i32];
            let arr = cx.resolve_entity_identifier("arrangement").map(|e| cx.cache.get_bounds(e));
            let lane_scroll = self.s.lane_scroll.get_untracked();
            self.s.arrangement.with_untracked(|a| so::Nes {
                banner: if views::banner::shown(&m) { vec![nes_marks::BANNER.to_string(), nes_marks::banner_count(m.rows)] } else { Vec::new() },
                faint: a.clips.iter().map(|c| c.notes.iter().filter(|n| m.faint(c.id).has(n.id)).count()).sum(),
                tags: m
                    .tags
                    .iter()
                    .map(|t| so::Tag {
                        text: t.text.clone(),
                        rect: match (arr, views::arrangement::tag_rect(a, t)) {
                            (Some(b), Some(r)) => px(b.x + r.0 * scale, b.y + (r.1 - lane_scroll) * scale, r.2 * scale, r.3 * scale),
                            _ => [0; 4],
                        },
                    })
                    .collect(),
                warns: m
                    .lanes
                    .iter()
                    .map(|&(lane, _)| {
                        let row = cx.resolve_entity_identifier(&format!("track-row-{lane}")).map(|e| cx.cache.get_bounds(e)).filter(|b| b.w > 0.0 && b.h > 0.0);
                        let r = match (row, views::chrome::warn_box(&self.s, lane)) {
                            (Some(b), Some(k)) => px(b.x + k.0 * scale, b.y + k.1 * scale, k.2 * scale, k.3 * scale),
                            _ => [0; 4],
                        };
                        let badge = row.map_or([0; 4], |b| {
                            let k = views::chrome::badge_box(&self.s, lane);
                            px(b.x + k.0 * scale, b.y + k.1 * scale, k.2 * scale, k.3 * scale)
                        });
                        (lane, r, badge)
                    })
                    .collect(),
            })
        };
        let (mx, my) = (cx.mouse().cursor_x, cx.mouse().cursor_y);
        let plain: Vec<(&str, [i32; 4])> = rects.iter().map(|(n, r, _)| (*n, *r)).collect();
        let focused = cx.focused();
        // A field that closed without its end-of-edit event is no longer focused.
        let focus = if self.text_edit.is_some_and(|e| e == focused) {
            "text".to_string()
        } else if focused == Entity::root() {
            "window".to_string()
        } else {
            rects.iter().find(|(_, _, e)| *e == focused).map_or_else(|| "other".to_string(), |(n, _, _)| n.to_string())
        };
        let item = |m: &MenuItem| so::MenuItem { label: m.label.clone(), shortcut: m.shortcut.clone(), enabled: m.enabled, checked: m.checked };
        let menu = self.s.menu.with_untracked(|m| {
            m.as_ref().map(|m| so::Menu {
                x: (m.x * scale).round() as i32,
                y: (m.y * scale).round() as i32,
                items: m.items.iter().map(item).collect(),
                sub: m.sub.as_ref().map(|s| s.items.iter().map(item).collect()),
            })
        });
        let dialog = if let Some(text) = self.s.save_question.get_untracked() {
            let buttons = save_question::BUTTONS.map(String::from).to_vec();
            Some(so::Dialog { name: "save-question".into(), buttons, default: save_question::SAVE.into(), lines: save_question::lines(&text), ..Default::default() })
        } else if let Some(m) = self.s.modal.get_untracked() {
            let (name, tab) = match m {
                Modal::Settings(t) => ("settings", format!("{t:?}")),
                Modal::ProjectSettings => ("project-settings", String::new()),
                Modal::About => ("about", String::new()),
                Modal::Shortcuts => ("shortcuts", String::new()),
                Modal::NewProject(c) => ("new-project", c.key().to_string()),
            };
            if let Modal::NewProject(c) = m {
                let lines = new_project::parts(c).iter().map(|p| format!("{} {}", p.role.name(), p.channel.map_or("", new_project::voice_name)).trim_end().to_string()).collect();
                let buttons = [new_project::FROM_MIDI, new_project::EXAMPLE, new_project::CANCEL, new_project::CREATE].map(String::from).to_vec();
                Some(so::Dialog { name: name.into(), tab, buttons, default: new_project::CREATE.into(), lines, ..Default::default() })
            } else {
                // Settings ▸ Editing: the automatic colours' label, as shown (d-2026-12-08-17).
                // Settings ▸ Files: its line about the data folder, as shown (PV1).
                let lines = match m {
                    Modal::Settings(views::modal::SettingsTab::Editing) => vec![views::modal::AUTO_COLOURS_LABEL.to_string()],
                    Modal::Settings(views::modal::SettingsTab::Files) => vec![views::modal::data_dir_note()],
                    _ => Vec::new(),
                };
                Some(so::Dialog { name: name.into(), tab, buttons: vec!["Close".into()], lines, ..Default::default() })
            }
        } else if let Some(d) = self.s.export_dlg.get_untracked() {
            let busy = d.running.is_some();
            let buttons = d.buttons().into_iter().map(String::from).collect();
            let default = if !busy && d.blocked().is_none() { views::export_dialog::GO.into() } else { String::new() };
            Some(so::Dialog { name: "export".into(), buttons, default, lines: d.face_text(), choice: d.chosen().key().into(), ..Default::default() })
        } else if self.s.fix_open.get_untracked() {
            let (lines, buttons) = self.fix_face();
            Some(so::Dialog { name: "fixes".into(), buttons, default: fixes::CLOSE.into(), lines, ..Default::default() })
        } else if self.s.report_open.get_untracked() {
            Some(so::Dialog { name: "report".into(), buttons: vec!["Close".into()], lines: self.s.export_details.get_untracked(), ..Default::default() })
        } else if let Some(v) = self.s.voice_table.get_untracked() {
            Some(so::Dialog {
                name: "voices".into(),
                buttons: vec![views::voice_table::CANCEL.into(), views::voice_table::IMPORT.into()],
                default: views::voice_table::IMPORT.into(),
                lines: v.lines(),
                ..Default::default()
            })
        } else if self.s.recovery_offer.get_untracked() {
            Some(so::Dialog { name: "restore".into(), buttons: vec![views::restore::RESTORE.into(), views::restore::DONT_RESTORE.into()], default: views::restore::RESTORE.into(), ..Default::default() })
        } else {
            None
        };
        let piano = self.s.piano.get_untracked();
        let piano_open = self.s.piano_open.get_untracked() && piano.clip.is_some();
        let (undo, redo) = self.history.steps();
        let tr = self.s.transport.get_untracked();
        let lane_scroll = self.s.lane_scroll.get_untracked();
        let lane_view = self.lane_viewport_h();
        let piano_rect = rects.iter().find(|(n, _, _)| *n == "pianoroll").map(|(_, r, _)| *r);
        let probe = so::browser_probe();
        self.s.arrangement.with_untracked(|a| {
            let clip = piano.clip.and_then(|id| a.clip(id));
            let (top_pitch, bottom_pitch) = match (clip, piano_rect) {
                (Some(c), Some(r)) => {
                    let chan = a.channel_of(crate::ids::TrackIx(c.lane)).unwrap_or(crate::ids::Chan(c.lane));
                    views::piano_roll::visible_pitches(&piano, r[2] as f32 / scale, r[3] as f32 / scale, chan, Some(c))
                }
                _ => (0, 0),
            };
            let bar = TICKS_PER_BAR as f64;
            let arr_w = a.view_w as f64;
            let last_track = a.lane_at(lane_scroll + lane_view - 1.0).unwrap_or(a.lanes.len().saturating_sub(1));
            so::Snapshot {
                v: so::VERSION,
                window: so::Window {
                    w: win.w.round() as i32,
                    h: win.h.round() as i32,
                    scale,
                    ui_scale: self.settings.ui_scale,
                    title: self.title.clone(),
                },
                focus,
                hover: so::Hover {
                    x: mx.round() as i32,
                    y: my.round() as i32,
                    element: so::innermost(&plain, mx.round() as i32, my.round() as i32).unwrap_or("").to_string(),
                    help: self.s.hover_help.get_untracked(),
                },
                cursor: so::cursor(),
                menu,
                dialog,
                project: so::Project {
                    path: self.s.file_path.get_untracked(),
                    dirty: self.s.dirty.get_untracked(),
                    tracks: a.lanes.len(),
                    clips: a.clips.len(),
                    undo,
                    redo,
                    song: format!("{:016x}", a.content_key(self.s.target.get_untracked())),
                },
                arrangement: so::ArrangementView {
                    shown: !self.s.view_mixer.get_untracked(),
                    scroll_ticks: a.view.scroll_ticks,
                    scroll_y: lane_scroll,
                    scroll_y_max: self.s.lane_scroll_max.get_untracked(),
                    px_per_bar: a.view.px_per_bar(),
                    first_bar: so::one_based(a.view.scroll_ticks, bar),
                    last_bar: so::one_based(a.view.x_to_tick(arr_w), bar),
                    first_track: a.lane_at(lane_scroll).unwrap_or(0),
                    last_track,
                    selected_clips: a.selection.clone(),
                    selected_tracks: a.track_sel.clone(),
                    time_sel: self.s.time_sel.get_untracked().map(|t| [t.start, t.end, t.lane0 as u32, t.lane1 as u32]),
                    track_tops: (0..=a.lanes.len()).map(|i| a.lane_top(i)).collect(),
                    track_values: a.lanes.iter().map(|l| [state::format_db(l.vol_db), state::format_pan(l.pan)]).collect(),
                    clips: a.clips.iter().take(so::MAX_LISTED).map(|c| [c.id, c.lane as u32, c.start_ticks, c.len_ticks]).collect(),
                    ticks_per_bar: TICKS_PER_BAR,
                    insert: [a.insert.0, a.insert.1 as u32],
                    automation: a.auto_mode,
                    snap: a.grid_label(),
                },
                piano: so::Piano {
                    open: piano_open,
                    clip: piano.clip,
                    track: clip.map(|c| c.lane),
                    top_pitch,
                    bottom_pitch,
                    top_rows: piano.top,
                    row_h: piano.row_h,
                    first_beat: so::one_based(piano.scroll_ticks, PPQ as f64),
                    last_beat: so::one_based(piano.scroll_ticks + piano.width_px as f64 / piano.px_per_tick, PPQ as f64),
                    px_per_beat: piano.px_per_tick * PPQ as f64,
                    notes: clip.map_or(0, |c| c.notes.len()),
                    note_list: clip.map_or_else(Vec::new, |c| c.notes.iter().take(so::MAX_LISTED).map(|n| [n.id, n.start, n.len, n.pitch as u32, n.volume.map_or(255, u32::from)]).collect()),
                    clip_len: clip.map_or(0, |c| c.len_ticks),
                    grid: piano.grid.label().into(),
                    follow: piano.follow,
                    loop_clip: piano.loop_clip,
                    ticks_per_beat: PPQ,
                    selected: piano.sel.clone(),
                    tool: if piano.draw { "draw" } else { "pointer" }.into(),
                    hover: piano.hover.clone(),
                },
                mixer: so::Mixer {
                    open: self.s.view_mixer.get_untracked(),
                    scroll: self.s.mixer_scroll.get_untracked(),
                    selected: Some(self.s.lane_sel.get_untracked()).filter(|l| *l < a.lanes.len()),
                    status: {
                        let t = self.s.target.get_untracked();
                        views::mixer::bar_status(t, tracks::budget(a, t).over(), views::mixer::studio_parts(a, t))
                    },
                    lines: a.lanes.iter().map(|l| views::mixer::strip_line(a.console(l, self.s.target.get_untracked()))).collect(),
                },
                browser: so::Browser {
                    open: self.s.browser_open.get_untracked(),
                    section: probe.section,
                    scroll: probe.scroll,
                    rows: probe.rows,
                    selected_row: probe.selected_row,
                    query: self.s.browser_query.get_untracked(),
                },
                transport: so::Transport {
                    playing: tr.playing,
                    position_ticks: tr.playhead_ticks,
                    position_bar: so::one_based(tr.playhead_ticks, bar),
                    bpm: tr.bpm,
                    loop_on: self.s.loop_on.get_untracked(),
                    loop_start: tr.loop_start_ticks,
                    loop_end: tr.loop_end_ticks,
                },
                status: self.s.status.get_untracked(),
                status_line: {
                    let m = self.s.status.get_untracked();
                    if m.is_empty() { views::statusbar::StatusBar::idle_text(&self.s) } else { m.lines().next().unwrap_or_default().to_string() }
                },
                guide: self.s.guide.get_untracked(),
                recovery: if self.s.recovery_offer.get_untracked() { self.s.recovery_msg.get_untracked().to_string() } else { String::new() },
                clip_panel: (!self.s.piano_open.get_untracked() && !(self.s.view_mixer.get_untracked() && !self.s.mixer_detail.get_untracked()) && self.s.inspector.get_untracked()).then(|| {
                    let name = a.first_selected().map(|c| c.name.clone()).unwrap_or_default();
                    so::ClipPanel { hint: clip_hint(a.first_selected().is_some()), buttons: a.first_selected().is_some(), name }
                }),
                cpu_mem: views::topbar::CpuMem::rows(&self.s).into_iter().map(|(l, v)| [l.to_string(), v]).collect(),
                side: self.side.key().into(),
                side_word: side::console_word(self.s.target.get_untracked()).into(),
                piano_pane_h: self.s.piano_pane_h.get_untracked(),
                nes: nes_state,
                regions: rects.iter().map(|(n, r, _)| (*n, *r)).collect(),
            }
        })
    }

    /// Per tick: the window title (name, unsaved mark), the menu bar's
    /// state, and the audio switch measurement.
    fn sync_shell(&mut self, cx: &mut EventContext) {
        let mark = if self.s.dirty.get_untracked() { "*" } else { "" };
        let title = format!("{mark}{} — Cartwave", self.project_name());
        if title != self.title {
            self.title = title.clone();
            cx.emit(WindowEvent::SetTitle(title));
        }
        if menubar::SHOWN {
            let st = self.menu_state();
            self.s.menubar_state.set_if_changed(st);
        }
        #[cfg(feature = "menus")]
        if self.menus.is_some() {
            let st = self.menu_state();
            if let Some(m) = self.menus.as_mut() {
                m.update(&st);
            }
        }
        // The gap a switch caused: the largest interval between callbacks
        // since the switch (it includes the silence while rebuilding).
        if let Some(t) = self.audio_switch {
            let running = self.engine.as_ref().is_some_and(|e| e.shared().stream_running.load(std::sync::atomic::Ordering::Relaxed));
            if running && t.elapsed() > Duration::from_millis(1500) {
                self.audio_switch = None;
                let gap = self.engine.as_ref().map_or(0, |e| e.shared().max_gap_ns.load(std::sync::atomic::Ordering::Relaxed));
                let ms = gap as f64 / 1e6;
                eprintln!("audio-switch: gap_ms={ms:.1} config={:?}", self.engine.as_ref().map(|e| e.config().clone()));
                self.refresh_audio_info(Some(ms));
                let dev = self.engine.as_ref().map(|e| e.device_info()).unwrap_or_default();
                self.set_status(format!("Audio: {dev} · switched with a {ms:.0} ms gap"));
            } else if t.elapsed() > Duration::from_secs(10) {
                self.audio_switch = None;
                self.refresh_audio_info(None);
            }
        }
    }
}

/// The checker's report as status-bar problem lines (T45): nothing while it
/// has no mark; else a summary, each mark with its rule ("K-08 · …"), then
/// the Info lines the report states once.
pub fn checker_lines(r: &checker::Report) -> Vec<String> {
    let marks: Vec<&checker::Finding> = r.marks().collect();
    if marks.is_empty() {
        return Vec::new();
    }
    let n = marks.len();
    let mut out = vec![format!("{n} {} different on the NES: the fix list shows {} and offers fixes.", if n == 1 { "thing sounds" } else { "things sound" }, if n == 1 { "it" } else { "them" })];
    out.extend(marks.iter().map(|f| f.message.clone()));
    out
}

/// The status bar's line for a project over its console's voices (the NES
/// side only): which kinds are over, and the parts on a voice the console
/// lacks, silent on the NES and heard on the Studio side (NW2).
pub fn budget_line(chip: crate::state::Target, b: &tracks::Budget) -> String {
    let mut m = format!("More parts than the {}'s voices: {}.", chip.label(), b.text(false));
    if b.stray > 0 {
        m += &format!(" {} part(s) on a voice the {} doesn't have: silent on the NES, heard on the Studio side.", b.stray, chip.label());
    }
    m
}

/// The worker building a live console (`offline::live_console`'s result).
type LiveJob = std::thread::JoinHandle<Option<Result<Box<engine::console::Live>, String>>>;

/// What a live console is built for (T49b): the song version and the
/// player's tempo, loop, target and channel controls as last sent.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct LiveInputs {
    version: u64,
    bpm: f64,
    loop_start: f64,
    loop_end: f64,
    chip: Option<crate::target::Target>,
    mute: u8,
    params: Option<engine::Params>,
}

/// MS10 (the owner's eye, d-2026-12-10-12): after a click in a lane (`clicked`)
/// with no clip and no track selected, the insert marker's track's header is
/// lit, as Live's selected track is (manual 6.9: the click sets the insert
/// marker on that track). Only lit: the header selection (`track_sel`) stays
/// empty, so Delete, Ctrl+D and the track commands don't take the whole track
/// (MS9, R86/R87). `None`: no header lit this way.
pub(crate) fn lit_track(a: &state::Arrangement, clicked: bool) -> Option<usize> {
    (clicked && a.selection.is_empty() && a.track_sel.is_empty() && !a.lanes.is_empty()).then(|| a.insert.1.min(a.lanes.len() - 1))
}

/// The track the Detail View shows: the first selected clip's, else the first
/// selected track, else (after a lane click with the Detail View open, F18)
/// the insert marker's, as Live's Device View shows the selected track
/// (manual 3.12) and the insert marker sits on a track (6.9). `None`: closed.
pub(crate) fn detail_track(a: &state::Arrangement, kept: bool) -> Option<usize> {
    if let Some(c) = a.first_selected() {
        return Some(c.lane);
    }
    if let Some(&l) = a.track_sel.first() {
        return Some(l);
    }
    (kept && !a.lanes.is_empty()).then(|| a.insert.1.min(a.lanes.len() - 1))
}
