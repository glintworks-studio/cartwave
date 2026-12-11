//! LX4: the system's file chooser and questions (`dialogs.rs`). On Linux a
//! file chooser that can't open (no desktop portal with a file chooser, no
//! zenity) used to come back as nothing, like a Cancel, and the app said
//! nothing. These tests pin down when the app says so, the words it uses,
//! and the choosers' filters, folder and name (moved from lib.rs unchanged).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::dialogs::{self, Env, Portal};
use crate::file;

/// A folder of its own under the system's temp folder, removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let p = std::env::temp_dir().join(format!("cartwave-lx4-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Scratch(p)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn env(dbus: Option<&str>, runtime: Option<&Path>, path: &Path) -> Env {
    Env { dbus: dbus.map(OsString::from), runtime: runtime.map(|r| r.as_os_str().to_owned()), path: path.as_os_str().to_owned() }
}

#[test]
fn says_so_only_when_no_chooser_could_open() {
    // A portal with no file chooser and no zenity: nothing could open.
    assert!(dialogs::none_could_open(Portal::No, false));
    // zenity is rfd's fallback: it opened, so nothing back is a Cancel.
    assert!(!dialogs::none_could_open(Portal::No, true));
    // The portal's chooser opened: a Cancel.
    assert!(!dialogs::none_could_open(Portal::Yes, false));
    assert!(!dialogs::none_could_open(Portal::Yes, true));
    // Not known (no tool to ask the session bus with): it may have opened,
    // so the app stays quiet as before rather than say something wrong.
    assert!(!dialogs::none_could_open(Portal::Unknown, false));
}

#[test]
fn the_words_say_what_failed_and_what_to_install() {
    let w = dialogs::no_chooser_words("Open");
    assert!(w.starts_with("Open needs your system's file chooser"), "{w}");
    assert!(w.contains("none is running"), "{w}");
    assert!(w.contains("xdg-desktop-portal-gtk") && w.contains("zenity"), "{w}");
    assert!(w.ends_with("zenity."), "{w}");
    // It fits the status bar's message slot (about 110 characters at 1440 px).
    assert!(w.chars().count() <= 105, "{} characters: {w}", w.chars().count());
    for what in ["Save", "Import", "Export"] {
        assert!(dialogs::no_chooser_words(what).starts_with(&format!("{what} needs ")));
    }
    let q = dialogs::NO_QUESTION;
    assert!(q.contains("zenity") && q.contains("isn't installed"), "{q}");
    assert!(q.chars().count() <= 105, "{} characters: {q}", q.chars().count());
    // No key names in words (the shortcut table names keys: CLAUDE.md §3).
    for w in [w.as_str(), q] {
        assert!(!w.contains("Ctrl") && !w.contains("Cmd"), "{w}");
    }
}

#[test]
fn a_session_bus_is_its_address_or_the_runtime_folders_socket() {
    let s = Scratch::new("bus");
    let empty = s.0.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    assert!(dialogs::session_bus(&env(Some("unix:path=/run/user/1/bus"), None, &s.0)));
    // An empty address counts as none (libdbus reads it the same way).
    assert!(!dialogs::session_bus(&env(Some(""), Some(&empty), &s.0)));
    assert!(!dialogs::session_bus(&env(None, None, &s.0)));
    assert!(!dialogs::session_bus(&env(None, Some(&empty), &s.0)));
    std::fs::write(empty.join("bus"), b"").unwrap();
    assert!(dialogs::session_bus(&env(None, Some(&empty), &s.0)));
}

#[test]
fn with_no_session_bus_there_is_no_portal_and_nothing_is_run() {
    let s = Scratch::new("nobus");
    let t0 = Instant::now();
    assert_eq!(dialogs::portal(&env(None, Some(&s.0), &s.0), Duration::from_secs(5)), Portal::No);
    assert!(t0.elapsed() < Duration::from_secs(1));
}

#[cfg(unix)]
mod on_unix {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    /// A system program to stand in for a tool (no new executable is
    /// written: a freshly written one can be "busy" while another test
    /// thread forks).
    fn system(name: &str) -> Option<PathBuf> {
        ["/usr/bin", "/bin"].iter().map(|d| Path::new(d).join(name)).find(|p| p.exists())
    }

    #[test]
    fn zenity_is_found_on_the_path_only_as_a_program() {
        let s = Scratch::new("path");
        let (a, b) = (s.0.join("a"), s.0.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(b.join("zenity")).unwrap(); // a folder, not a program
        let path = std::env::join_paths([&a, &b]).unwrap();
        let e = Env { dbus: None, runtime: None, path: path.clone() };
        assert!(!dialogs::zenity(&e));
        std::fs::write(a.join("zenity"), b"").unwrap(); // not executable
        assert!(!dialogs::zenity(&e));
        std::fs::set_permissions(a.join("zenity"), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(dialogs::zenity(&e));
        assert!(!dialogs::zenity(&Env { path: OsString::new(), ..e }));
    }

    #[test]
    fn the_portal_is_asked_with_the_first_tool_there_is() {
        let (Some(yes), Some(no), Some(sleep)) = (system("true"), system("false"), system("sleep")) else {
            eprintln!("skip: no true, false or sleep in /usr/bin or /bin");
            return;
        };
        let s = Scratch::new("probe");
        symlink(&yes, s.0.join("answers-yes")).unwrap();
        symlink(&no, s.0.join("answers-no")).unwrap();
        symlink(&sleep, s.0.join("hangs")).unwrap();
        let e = env(Some("unix:path=/nowhere"), None, &s.0);
        let d = Duration::from_secs(5);
        // The first tool missing, the next one answers.
        assert_eq!(dialogs::probe(&[("missing", &[]), ("answers-yes", &[])], &e, d), Portal::Yes);
        assert_eq!(dialogs::probe(&[("missing", &[]), ("answers-no", &[])], &e, d), Portal::No);
        // The first tool there decides; the rest aren't asked.
        assert_eq!(dialogs::probe(&[("answers-no", &[]), ("answers-yes", &[])], &e, d), Portal::No);
        // No tool at all: not known.
        assert_eq!(dialogs::probe(&[("missing", &[])], &e, d), Portal::Unknown);
        // A tool that doesn't answer in time: not known, and the app waits
        // no longer than the deadline.
        let t0 = Instant::now();
        assert_eq!(dialogs::probe(&[("hangs", &["5"])], &e, Duration::from_millis(300)), Portal::Unknown);
        assert!(t0.elapsed() < Duration::from_secs(3), "{:?}", t0.elapsed());
    }
}

#[test]
fn the_project_choosers_filters_folder_and_name() {
    let s = Scratch::new("project");
    let song = s.0.join("song.chipdaw");
    let cur = song.to_string_lossy().to_string();
    // Save offers .cartwave first (a .chipdaw project's name comes back as
    // .cartwave) and still lists the old extension.
    let save = dialogs::Chooser::project(true, &cur);
    assert_eq!(
        save.filters,
        vec![("Cartwave project".to_string(), vec![file::EXTENSION.to_string()]), ("Cartwave project, old extension".to_string(), vec![file::LEGACY_EXTENSION.to_string()])]
    );
    assert_eq!(save.folder.as_deref(), Some(s.0.as_path()));
    assert_eq!(save.name.as_deref(), Some(format!("song.{}", file::EXTENSION).as_str()));
    // Open lists both extensions in one filter.
    let open = dialogs::Chooser::project(false, &cur);
    assert_eq!(open.filters, vec![("Cartwave project".to_string(), file::EXTENSIONS.iter().map(|e| e.to_string()).collect::<Vec<_>>())]);
    assert_eq!(open.folder.as_deref(), Some(s.0.as_path()));
    // An untitled song: no folder, no name.
    let new = dialogs::Chooser::project(true, "");
    assert_eq!((new.folder, new.name), (None, None));
    // A folder that's gone isn't offered.
    let gone = s.0.join("gone").join("song.cartwave").to_string_lossy().to_string();
    assert_eq!(dialogs::Chooser::project(false, &gone).folder, None);
}

#[test]
fn the_export_and_import_choosers() {
    let s = Scratch::new("export");
    let cur = s.0.join("tune.cartwave");
    let e = dialogs::Chooser::export("MIDI file", "mid", "tune", &cur);
    assert_eq!(e.filters, vec![("MIDI file".to_string(), vec!["mid".to_string()])]);
    assert_eq!(e.name.as_deref(), Some("tune.mid"));
    assert_eq!(e.folder.as_deref(), Some(s.0.as_path()));
    assert_eq!(dialogs::Chooser::export("WAV audio", "wav", "song", Path::new("song.cartwave")).folder, None);
    let w = dialogs::Chooser::wav();
    assert_eq!((w.filters, w.folder, w.name), (vec![("WAV audio".to_string(), vec!["wav".to_string()])], None, None));
}
