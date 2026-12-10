//! macOS, unbundled: the app menu's bold title next to the Apple logo is the
//! process name, which for a plain binary is the file name, "cartwave" (the
//! gates and tests run the plain binary). Naming the process "Cartwave"
//! before the event loop makes the app (and its menu bar) gives the menu the
//! product's name. A bundled build is left alone: its Info.plist names it.
//! Through the Objective-C runtime (libobjc, part of the OS: no new crate),
//! as `no_window_tabbing` in `main.rs` does.

/// Whether the process needs renaming: only when unbundled (no bundle
/// identifier) and not already named as the product.
pub fn needs_name(bundle_id: Option<&str>, process_name: &str) -> bool {
    bundle_id.is_none() && process_name != ui::identity::APP_NAME
}

/// Names an unbundled process "Cartwave"; does nothing in a bundle. Call on
/// the main thread before the application object exists.
#[cfg(target_os = "macos")]
pub fn name_unbundled_app() {
    let current = objc::process_name().unwrap_or_default();
    if needs_name(objc::bundle_identifier().as_deref(), &current) {
        objc::set_process_name(ui::identity::APP_NAME);
    }
}

#[cfg(target_os = "macos")]
pub(crate) mod objc {
    use std::ffi::{c_char, c_void, CStr, CString};

    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
    }
    // NSProcessInfo, NSBundle and NSString live here (already linked by AppKit).
    #[link(name = "Foundation", kind = "framework")]
    unsafe extern "C" {}

    type Id = *mut c_void;

    /// `[class sel]` or `[obj sel]` returning an object (or a C string).
    unsafe fn send0(obj: Id, sel: &CStr) -> Id {
        // SAFETY (caller): `sel` takes no arguments and returns a pointer.
        let f: unsafe extern "C" fn(Id, Id) -> Id = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        f(obj, sel_registerName(sel.as_ptr()))
    }

    /// `[obj sel arg]` with one pointer argument, returning a pointer.
    unsafe fn send1(obj: Id, sel: &CStr, arg: *const c_void) -> Id {
        // SAFETY (caller): `sel` takes one pointer argument and returns a pointer or nothing.
        let f: unsafe extern "C" fn(Id, Id, *const c_void) -> Id = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        f(obj, sel_registerName(sel.as_ptr()), arg)
    }

    fn class(name: &CStr) -> Id {
        // SAFETY: a lookup by name; null when the class doesn't exist.
        unsafe { objc_getClass(name.as_ptr()) }
    }

    /// An NSString's text (None for nil).
    unsafe fn text(s: Id) -> Option<String> {
        if s.is_null() {
            return None;
        }
        let p = send0(s, c"UTF8String") as *const c_char;
        (!p.is_null()).then(|| CStr::from_ptr(p).to_string_lossy().into_owned())
    }

    /// `[[NSProcessInfo processInfo] processName]`.
    pub fn process_name() -> Option<String> {
        let c = class(c"NSProcessInfo");
        if c.is_null() {
            return None;
        }
        // SAFETY: documented class method and property, both returning objects.
        unsafe { text(send0(send0(c, c"processInfo"), c"processName")) }
    }

    /// `[[NSBundle mainBundle] bundleIdentifier]`: None when unbundled.
    pub fn bundle_identifier() -> Option<String> {
        let c = class(c"NSBundle");
        if c.is_null() {
            return None;
        }
        // SAFETY: documented class method and property, both returning objects (nil allowed).
        unsafe { text(send0(send0(c, c"mainBundle"), c"bundleIdentifier")) }
    }

    /// `[[NSProcessInfo processInfo] setProcessName:name]`.
    pub fn set_process_name(name: &str) {
        let (pi, ns) = (class(c"NSProcessInfo"), class(c"NSString"));
        let Ok(name) = CString::new(name) else { return };
        if pi.is_null() || ns.is_null() {
            return;
        }
        // SAFETY: alloc/initWithUTF8String: makes an owned NSString from a
        // NUL-terminated UTF-8 string; setProcessName: copies it (an NSString
        // property), so the owned one is released afterwards.
        unsafe {
            let s = send1(send0(ns, c"alloc"), c"initWithUTF8String:", name.as_ptr().cast());
            if s.is_null() {
                return;
            }
            send1(send0(pi, c"processInfo"), c"setProcessName:", s);
            send0(s, c"release");
        }
    }
}

#[cfg(test)]
#[path = "mac_name_tests.rs"]
mod tests;
