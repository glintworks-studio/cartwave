//! LX1: the window on Wayland. The compositor places windows there, so the
//! last place is not sent (winit can neither set nor read a Wayland window's
//! place); X11, Windows and macOS keep it.

use crate::{start_place, wayland_session};
use std::ffi::OsString;

/// An environment with just these variables.
fn env<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
    move |k| vars.iter().find(|(name, _)| *name == k).map(|(_, v)| OsString::from(v))
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn wayland_is_chosen_as_winit_chooses_it() {
    assert!(wayland_session(env(&[("WAYLAND_DISPLAY", "wayland-1")])));
    assert!(wayland_session(env(&[("WAYLAND_DISPLAY", "wayland-1"), ("DISPLAY", ":0")])), "Wayland wins over XWayland's DISPLAY");
    assert!(wayland_session(env(&[("WAYLAND_SOCKET", "5")])), "a socket handed over counts too");
    assert!(!wayland_session(env(&[("DISPLAY", ":0")])), "X11 only");
    assert!(!wayland_session(env(&[("WAYLAND_DISPLAY", ""), ("DISPLAY", ":99")])), "an empty variable is no Wayland (the X11 test display)");
    assert!(!wayland_session(env(&[])));
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn there_is_no_wayland_on_windows_or_macos() {
    assert!(!wayland_session(env(&[("WAYLAND_DISPLAY", "wayland-1")])));
}

#[test]
fn the_last_place_is_kept_except_on_wayland() {
    assert_eq!(start_place(Some((200, 100)), false), Some((200, 100)));
    assert_eq!(start_place(Some((200, 100)), true), None, "the compositor places the window");
    assert_eq!(start_place(None, false), None);
    assert_eq!(start_place(None, true), None);
}
