//! The system's file chooser and its questions (rfd): every native dialog
//! the app opens from lib.rs, in one place (LX4).
//!
//! On Linux rfd asks the desktop portal for a file chooser
//! (`org.freedesktop.portal.FileChooser`, over the session bus) and, when
//! there is none, runs zenity; its questions always run zenity. When neither
//! can open, rfd returns nothing at once, the same as a Cancel. So after a
//! chooser returns nothing the app checks whether one could have opened, and
//! if none could it says so in plain words instead of doing nothing.
//!
//! The check runs only then (never before a chooser opens, so it costs
//! nothing when one works) and only on Linux (Windows and macOS always have
//! their own). It answers "none could open" only when it is sure: no session
//! bus, or a bus whose portal has no file chooser, and no zenity on the PATH.
//! When it can't tell (no tool to ask the bus with) the app stays quiet as
//! before, rather than say something wrong after a real Cancel.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use vizia::prelude::*;

use crate::{file, AppState};

/// What came back from a file chooser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Picked {
    /// The person chose this file.
    File(PathBuf),
    /// The person canceled (or closed the chooser).
    Canceled,
    /// No file chooser could open: the words to show.
    NoChooser(String),
}

/// Whether the session bus's desktop portal offers a file chooser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Portal {
    Yes,
    No,
    /// Couldn't be checked: no tool to ask the bus with, or no answer in time.
    Unknown,
}

/// What the check reads from the environment (the process's own, or a
/// test's).
#[derive(Clone, Debug)]
pub(crate) struct Env {
    /// `DBUS_SESSION_BUS_ADDRESS`.
    pub dbus: Option<OsString>,
    /// `XDG_RUNTIME_DIR` (the session bus's socket is `bus` in it when the
    /// address isn't set, as libdbus finds it).
    pub runtime: Option<OsString>,
    /// `PATH`.
    pub path: OsString,
}

impl Env {
    pub fn current() -> Env {
        Env {
            dbus: std::env::var_os("DBUS_SESSION_BUS_ADDRESS"),
            runtime: std::env::var_os("XDG_RUNTIME_DIR"),
            path: std::env::var_os("PATH").unwrap_or_default(),
        }
    }
}

/// How long the check waits for the bus's answer.
const PROBE_DEADLINE: Duration = Duration::from_secs(3);

/// The tools that can ask the session bus whether the portal has a file
/// chooser (its `version` property), in order: dbus-send (libdbus, the same
/// library rfd uses), then GLib's and systemd's. Each exits 0 when it has one.
pub(crate) const PROBES: &[(&str, &[&str])] = &[
    (
        "dbus-send",
        &[
            "--session",
            "--print-reply",
            "--reply-timeout=2000",
            "--dest=org.freedesktop.portal.Desktop",
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.DBus.Properties.Get",
            "string:org.freedesktop.portal.FileChooser",
            "string:version",
        ],
    ),
    (
        "gdbus",
        &[
            "call",
            "--session",
            "--timeout",
            "2",
            "--dest",
            "org.freedesktop.portal.Desktop",
            "--object-path",
            "/org/freedesktop/portal/desktop",
            "--method",
            "org.freedesktop.DBus.Properties.Get",
            "org.freedesktop.portal.FileChooser",
            "version",
        ],
    ),
    (
        "busctl",
        &["--user", "--timeout=2", "get-property", "org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop", "org.freedesktop.portal.FileChooser", "version"],
    ),
];

/// After a file chooser returned nothing: whether none could have opened
/// (`true`) or the person canceled (`false`). Only a sure answer counts.
pub(crate) fn none_could_open(portal: Portal, zenity: bool) -> bool {
    portal == Portal::No && !zenity
}

/// What the app says when no file chooser could open for `what` (Open,
/// Save, Import, Export). Short enough for the status bar's message slot
/// at 1440 px (FI-24's clip).
pub(crate) fn no_chooser_words(what: &str) -> String {
    format!("{what} needs your system's file chooser, and none is running: install xdg-desktop-portal-gtk or zenity.")
}

/// What the app says when it can't ask a question (Linux without zenity).
pub(crate) const NO_QUESTION: &str = "Cartwave couldn't ask: its questions need zenity, which isn't installed. Install zenity.";

/// Whether there is a session bus to ask: its address, or the runtime
/// folder's `bus` socket.
pub(crate) fn session_bus(env: &Env) -> bool {
    if env.dbus.as_ref().is_some_and(|a| !a.is_empty()) {
        return true;
    }
    env.runtime.as_ref().is_some_and(|r| Path::new(r).join("bus").exists())
}

/// Whether the desktop portal offers a file chooser: no session bus means
/// no portal (nothing is run); else the first of [`PROBES`] there asks.
pub(crate) fn portal(env: &Env, deadline: Duration) -> Portal {
    if !session_bus(env) {
        return Portal::No;
    }
    probe(PROBES, env, deadline)
}

/// Asks with the first of `tools` found on `env`'s PATH: its exit status is
/// the answer. None found, or no answer within `deadline`: not known.
pub(crate) fn probe(tools: &[(&str, &[&str])], env: &Env, deadline: Duration) -> Portal {
    for (name, args) in tools {
        let Some(exe) = on_path(name, &env.path) else { continue };
        let Ok(mut child) = Command::new(exe).args(*args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else {
            continue;
        };
        let t0 = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return if status.success() { Portal::Yes } else { Portal::No },
                Ok(None) if t0.elapsed() < deadline => std::thread::sleep(Duration::from_millis(10)),
                _ => {
                    // Our own child, past its deadline.
                    let _ = child.kill();
                    let _ = child.wait();
                    return Portal::Unknown;
                }
            }
        }
    }
    Portal::Unknown
}

/// Whether zenity (rfd's chooser without a portal, and its questions) is on
/// `env`'s PATH.
pub(crate) fn zenity(env: &Env) -> bool {
    on_path("zenity", &env.path).is_some()
}

/// The program `name` in a PATH-like list, as `Command` would find it.
fn on_path(name: &str, path: &OsStr) -> Option<PathBuf> {
    std::env::split_paths(path).filter(|d| !d.as_os_str().is_empty()).map(|d| d.join(name)).find(|p| runnable(p))
}

fn runnable(p: &Path) -> bool {
    let Ok(m) = std::fs::metadata(p) else { return false };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        m.is_file() && m.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        m.is_file()
    }
}

/// After a chooser returned nothing: a Cancel, or (Linux) the words when
/// none could open.
fn after_nothing(what: &str) -> Picked {
    if cfg!(target_os = "linux") {
        let env = Env::current();
        if none_could_open(portal(&env, PROBE_DEADLINE), zenity(&env)) {
            return Picked::NoChooser(no_chooser_words(what));
        }
    }
    Picked::Canceled
}

/// Whether native questions can be asked: Windows and macOS always have
/// their own; on Linux rfd asks with zenity only (never the portal).
pub(crate) fn native_questions(linux: bool, zenity: bool) -> bool {
    !linux || zenity
}

/// Whether the app can ask a native question here, now. When it can't,
/// the save question is Cartwave's own (`save_question.rs`, LX10).
pub(crate) fn can_ask() -> bool {
    native_questions(cfg!(target_os = "linux"), cfg!(target_os = "linux") && zenity(&Env::current()))
}

/// What Import MIDI File… and New from MIDI File… are called in the words
/// shown when no chooser can open.
pub(crate) const IMPORT_MIDI: &str = "Import";

/// A file chooser: its filters (name, extensions), the folder it starts in
/// and the file name it offers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Chooser {
    pub filters: Vec<(String, Vec<String>)>,
    pub folder: Option<PathBuf>,
    pub name: Option<String>,
}

impl Chooser {
    fn filter(mut self, name: &str, extensions: &[&str]) -> Chooser {
        self.filters.push((name.to_string(), extensions.iter().map(|e| e.to_string()).collect()));
        self
    }

    /// Starts in `cur`'s folder when it is one.
    fn in_folder_of(mut self, cur: &Path) -> Chooser {
        self.folder = cur.parent().filter(|d| d.is_dir()).map(Path::to_path_buf);
        self
    }

    /// The project's Open (`save` false) or Save / Save As chooser, in the
    /// current project's folder (`current`: its path, empty when untitled).
    /// Open lists both extensions; Save offers `.cartwave` (a `.chipdaw`
    /// project's name comes back as `.cartwave`) and still lists the old one.
    pub fn project(save: bool, current: &str) -> Chooser {
        let c = if save {
            Chooser::default().filter("Cartwave project", &[file::EXTENSION]).filter("Cartwave project, old extension", &[file::LEGACY_EXTENSION])
        } else {
            Chooser::default().filter("Cartwave project", &file::EXTENSIONS)
        };
        let mut cur = file::with_extension(current);
        if save {
            cur.set_extension(file::EXTENSION);
        }
        let mut c = c.in_folder_of(&cur);
        c.name = cur.file_name().and_then(|n| n.to_str()).filter(|n| !n.is_empty()).map(str::to_string);
        c
    }

    /// An export's save chooser: `stem.ext`, in the project's folder (`cur`).
    pub fn export(filter: &str, ext: &str, stem: &str, cur: &Path) -> Chooser {
        let mut c = Chooser::default().filter(filter, &[ext]).in_folder_of(cur);
        c.name = Some(format!("{stem}.{ext}"));
        c
    }

    /// File ▸ Import ▸ Audio as a Sample…: a WAV file.
    pub fn wav() -> Chooser {
        Chooser::default().filter("WAV audio", &["wav"])
    }

    /// File ▸ Import ▸ MIDI File… and File ▸ New from MIDI File…: a MIDI
    /// file (LX10; was `midi_drop::pick_midi`'s own dialog, unchanged).
    pub fn midi() -> Chooser {
        Chooser::default().filter("MIDI file", &["mid", "midi"])
    }

    fn rfd(&self) -> rfd::FileDialog {
        let mut d = rfd::FileDialog::new();
        for (name, exts) in &self.filters {
            d = d.add_filter(name, exts);
        }
        if let Some(dir) = &self.folder {
            d = d.set_directory(dir);
        }
        if let Some(name) = &self.name {
            d = d.set_file_name(name);
        }
        d
    }

    /// The native open chooser (modal: it blocks the UI thread while open;
    /// the audio thread keeps running). `what` names the action in the
    /// words shown when none can open.
    pub fn pick(&self, what: &str) -> Picked {
        match self.rfd().pick_file() {
            Some(p) => Picked::File(p),
            None => after_nothing(what),
        }
    }

    /// The native save chooser (modal, as [`Chooser::pick`]).
    pub fn save(&self, what: &str) -> Picked {
        match self.rfd().save_file() {
            Some(p) => Picked::File(p),
            None => after_nothing(what),
        }
    }
}

impl AppState {
    /// A chooser's answer as a path; when none could open, the status line
    /// says so.
    pub(crate) fn picked(&mut self, r: Picked) -> Option<PathBuf> {
        match r {
            Picked::File(p) => Some(p),
            Picked::Canceled => None,
            Picked::NoChooser(words) => {
                self.set_status(words);
                None
            }
        }
    }

    /// The project's native Open (`save` false) or Save / Save As chooser
    /// (the state file names it while it blocks).
    pub(crate) fn native_file(&mut self, save: bool) -> Option<PathBuf> {
        let c = Chooser::project(save, &self.s.file_path.get_untracked());
        self.state_blocking(if save { "save-file" } else { "open-file" }, &[if save { "Save" } else { "Open" }, "Cancel"], if save { "Save" } else { "Open" });
        let r = if save { c.save("Save") } else { c.pick("Open") };
        self.state_blocking("", &[], "");
        self.picked(r)
    }

    /// File ▸ Import ▸ Audio as a Sample…: the WAV file to convert.
    pub(crate) fn pick_wav(&mut self) -> Option<PathBuf> {
        let r = Chooser::wav().pick("Import");
        self.picked(r)
    }

    /// Where an export goes: `CARTWAVE_EXPORT_TO=path` (scripted UI tests:
    /// no native dialog), else the save chooser for `stem.ext` in the
    /// project's folder (`cur`). When none can open, the export dialog's
    /// result line says so.
    pub(crate) fn export_path(&mut self, filter: &str, ext: &str, stem: &str, cur: &Path) -> Option<PathBuf> {
        if let Some(p) = crate::dev::var_os("CARTWAVE_EXPORT_TO") {
            return Some(PathBuf::from(p));
        }
        match Chooser::export(filter, ext, stem, cur).save("Export") {
            Picked::File(p) => Some(p),
            Picked::Canceled => None,
            Picked::NoChooser(words) => {
                self.s.export_dlg.update(|d| {
                    if let Some(d) = d {
                        d.result = words.clone();
                    }
                });
                None
            }
        }
    }

    /// A native question with two or three buttons (rfd; Windows task
    /// dialog). `Some(true)`: the first button; `Some(false)`: the second
    /// (only when `second` is given); `None`: Cancel or closed, or (Linux
    /// without zenity) it couldn't be asked, which the status line says.
    pub(crate) fn ask(&mut self, cx: &mut EventContext, text: &str, first: &str, second: Option<&str>) -> Option<bool> {
        use rfd::{MessageButtons, MessageDialogResult as R};
        if !can_ask() {
            self.set_status(NO_QUESTION.to_string());
            return None;
        }
        let buttons = match second {
            Some(s) => MessageButtons::YesNoCancelCustom(first.into(), s.into(), "Cancel".into()),
            None => MessageButtons::OkCancelCustom(first.into(), "Cancel".into()),
        };
        let mut d = rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Warning)
            .set_title("Cartwave")
            .set_description(text)
            .set_buttons(buttons);
        if let Some(w) = cx.window() {
            d = d.set_parent(&*w);
        }
        // The dialog's own loop runs on this thread; the audio keeps going.
        let mut names = vec![first, "Cancel"];
        if let Some(sec) = second {
            names.insert(1, sec);
        }
        self.state_blocking("question", &names, first);
        let r = d.show();
        self.state_blocking("", &[], "");
        self.last_activity = Instant::now();
        match r {
            R::Yes | R::Ok => Some(true),
            R::No => second.map(|_| false),
            R::Custom(c) if c == first => Some(true),
            R::Custom(c) if second == Some(c.as_str()) => Some(false),
            _ => None,
        }
    }
}
