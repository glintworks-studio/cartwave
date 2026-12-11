//! Profile warnings (BATCH4A_PROMPT.md §5.5; VISION.md principles 5 and 6,
//! "Warn, don't surprise" and "Ask only when it matters"): a question with up
//! to two answers (Make it Studio only · Cancel) and a "Don't ask again"
//! box. No answer changes the project's console (the owner, d-2026-12-09-3:
//! the "Switch the console" answer is gone).
//!
//! The dialog style is the app's existing conflict dialog: the native message
//! box (`AppState::ask`). On Windows it is a task dialog, whose verification
//! box is the "Don't ask again" check (the binaries carry the common-controls
//! v6 manifest it needs, `crates/app/build.rs`). Elsewhere (macOS: not tested
//! in this batch) it falls back to the three-button message box without the
//! box.

/// What a warning offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// The track becomes (or loads as) a studio track; its stored key stays "unlock".
    Studio,
    Cancel,
}

impl Choice {
    pub fn key(self) -> &'static str {
        match self {
            Choice::Studio => "unlock",
            Choice::Cancel => "cancel",
        }
    }
}

/// The kinds of warning, each with its own "Don't ask again" (Settings >
/// Warnings lists and resets them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WarnKind {
    /// A chord or overlapping notes on a channel track.
    Chord,
    /// A note outside the channel's real range.
    Range,
    /// DPCM notes on rows with no sample (the hardware plays nothing).
    Dpcm,
    /// A studio preset (another voice, or Unison / Detune / Drift) chosen
    /// for a track on a channel (Presets + Browser §6.3: Make studio track · Cancel).
    StudioPreset,
    /// An authentic preset with no free channel of its type in the profile.
    Budget,
}

impl WarnKind {
    pub fn id(self) -> &'static str {
        match self {
            WarnKind::Chord => "locked-chord",
            WarnKind::Range => "locked-range",
            WarnKind::Dpcm => "dpcm-sample",
            WarnKind::StudioPreset => "studio-preset",
            WarnKind::Budget => "no-free-channel",
        }
    }

    /// The Settings > Warnings row.
    pub fn label(self) -> &'static str {
        match self {
            WarnKind::Chord => "A chord or overlapping notes on a part with a voice",
            WarnKind::Range => "A note outside a voice's range",
            WarnKind::Dpcm => "Sample notes with no sample on a part with a voice",
            WarnKind::StudioPreset => "A Studio sound chosen for a part with a voice",
            WarnKind::Budget => "A sound from NES sounds with no free voice",
        }
    }

    /// Whether this warning still asks. Phase A (T45) retired the questions
    /// about a chord, a range and a DPCM row on a channel track: the checker
    /// marks them instead (UX.md M7). Their stored answers stay in the
    /// settings file, unused.
    pub fn asks(self) -> bool {
        !matches!(self, WarnKind::Chord | WarnKind::Range | WarnKind::Dpcm)
    }

    /// SN3 retired the MIDI import's question ("midi-import"; its answers
    /// "unlock", "fit", "fitarp"), and PO1 the question about a sound or
    /// band for another console ("expansion-chip"): an old settings file
    /// keeps the entry, unused and unlisted, like any unknown id.
    pub const ALL: [WarnKind; 5] = [WarnKind::Chord, WarnKind::Range, WarnKind::Dpcm, WarnKind::StudioPreset, WarnKind::Budget];
}

/// A silenced warning's stored form: `"{id}={choice}"` (the answer to give
/// without asking).
pub fn silenced_entry(kind: WarnKind, c: Choice) -> String {
    format!("{}={}", kind.id(), c.key())
}

/// The remembered answer for `kind`, if the user ticked "Don't ask again".
pub fn remembered(silenced: &[String], kind: WarnKind) -> Option<Choice> {
    let want = format!("{}=", kind.id());
    silenced.iter().find_map(|s| match s.strip_prefix(&want)? {
        "unlock" => Some(Choice::Studio),
        // "fit" (Switch the console, gone with PO1) and anything else: ask.
        _ => None,
    })
}

/// Settings > Warnings: the stored entries that still mean something, a row
/// each (T58b: an answer to a question that no longer asks, or to an unknown
/// one, has nothing to reset; it stays in the file).
pub fn rows(silenced: &[String]) -> impl Iterator<Item = &String> {
    silenced.iter().filter(|e| {
        let id = e.split_once('=').map_or(e.as_str(), |(id, _)| id);
        WarnKind::ALL.iter().any(|k| k.id() == id && k.asks())
    })
}

/// Settings > Warnings: a stored entry as text ("…: always Load as Studio only").
pub fn describe(entry: &str) -> String {
    let (id, c) = entry.split_once('=').unwrap_or((entry, ""));
    let label = WarnKind::ALL.iter().find(|k| k.id() == id).map_or(id, |k| k.label());
    match c {
        "unlock" if id == WarnKind::Budget.id() => format!("{label}: always {}", crate::preset_ui::LOAD_STUDIO_ONLY),
        "unlock" => format!("{label}: always {}", crate::preset_ui::MAKE_STUDIO_ONLY),
        _ => label.to_string(),
    }
}

/// One question.
pub struct Ask<'a> {
    pub title: &'a str,
    pub text: &'a str,
    /// The Unlock answer's label (None: not offered, it wouldn't help).
    pub unlock: Option<&'a str>,
    /// The answer Enter gives (the recommended one); None: Cancel (never the
    /// answer that changes a track's kind).
    pub default: Option<Choice>,
}

/// Shows the question; returns the answer and whether "Don't ask again" was
/// ticked. `hwnd`: the main window (Windows), for a modal dialog. `None`:
/// it couldn't be asked (Linux without zenity: rfd asks only through it,
/// LX10), which the caller says; nothing changes, as with Cancel.
pub fn show(q: &Ask, hwnd: Option<isize>) -> Option<(Choice, bool)> {
    if crate::dev::enabled() {
        eprintln!("dev: warning {} | {}", q.title, q.text.replace('\n', " / "));
    }
    // Scripted UI tests: `CARTWAVE_WARN_ANSWER=unlock|cancel[,dont]` answers
    // without a dialog (the harness still sees the dev line above).
    if let Some(a) = crate::dev::var("CARTWAVE_WARN_ANSWER") {
        let c = match a.split(',').next().unwrap_or("") {
            "unlock" if q.unlock.is_some() => Choice::Studio,
            _ => Choice::Cancel,
        };
        return Some((c, a.contains("dont")));
    }
    if !crate::dialogs::can_ask() {
        return None;
    }
    Some(platform::show(q, hwnd))
}

#[cfg(all(windows, feature = "menus"))]
mod platform {
    use super::{Ask, Choice};
    use windows_sys::Win32::UI::Controls::{TaskDialogIndirect, TASKDIALOGCONFIG, TASKDIALOG_BUTTON, TDF_ALLOW_DIALOG_CANCELLATION, TDF_POSITION_RELATIVE_TO_WINDOW, TD_WARNING_ICON};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    const ID_UNLOCK: i32 = 101;
    const ID_CANCEL: i32 = 2; // IDCANCEL: Esc and the close box answer Cancel.

    pub fn show(q: &Ask, hwnd: Option<isize>) -> (Choice, bool) {
        let title = wide("Cartwave");
        let main = wide(q.title);
        let content = wide(q.text);
        let verify = wide("Don't ask again");
        let labels: Vec<(i32, Vec<u16>)> = [q.unlock.map(|l| (ID_UNLOCK, wide(l))), Some((ID_CANCEL, wide("Cancel")))].into_iter().flatten().collect();
        let buttons: Vec<TASKDIALOG_BUTTON> = labels.iter().map(|(id, t)| TASKDIALOG_BUTTON { nButtonID: *id, pszButtonText: t.as_ptr() }).collect();
        let mut cfg = TASKDIALOGCONFIG { cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32, ..Default::default() };
        cfg.hwndParent = hwnd.map_or(std::ptr::null_mut(), |h| h as _);
        cfg.dwFlags = TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW;
        cfg.pszWindowTitle = title.as_ptr();
        cfg.Anonymous1.pszMainIcon = TD_WARNING_ICON;
        cfg.pszMainInstruction = main.as_ptr();
        cfg.pszContent = content.as_ptr();
        cfg.cButtons = buttons.len() as u32;
        cfg.pButtons = buttons.as_ptr();
        // The default (Enter) is Cancel unless the question says otherwise:
        // never the answer that changes the track's kind.
        cfg.nDefaultButton = match q.default {
            Some(Choice::Studio) => ID_UNLOCK,
            Some(Choice::Cancel) | None => ID_CANCEL,
        };
        cfg.pszVerificationText = verify.as_ptr();
        let (mut button, mut checked) = (0i32, 0);
        // SAFETY: every pointer in `cfg` points into the locals above, which
        // outlive the (modal, synchronous) call.
        let hr = unsafe { TaskDialogIndirect(&cfg, &mut button, std::ptr::null_mut(), &mut checked) };
        if hr < 0 {
            return (Choice::Cancel, false);
        }
        let c = match button {
            ID_UNLOCK => Choice::Studio,
            _ => Choice::Cancel,
        };
        // "Don't ask again" with Cancel remembers nothing.
        (c, checked != 0 && c != Choice::Cancel)
    }
}

#[cfg(not(all(windows, feature = "menus")))]
mod platform {
    use super::{Ask, Choice};

    pub fn show(q: &Ask, _hwnd: Option<isize>) -> (Choice, bool) {
        use rfd::{MessageButtons, MessageDialogResult as R};
        let text = format!("{}\n\n{}", q.title, q.text);
        let buttons = match q.unlock {
            Some(x) => MessageButtons::OkCancelCustom(x.into(), "Cancel".into()),
            None => MessageButtons::Ok,
        };
        let r = rfd::MessageDialog::new().set_level(rfd::MessageLevel::Warning).set_title("Cartwave").set_description(text).set_buttons(buttons).show();
        let c = match r {
            R::Custom(c) if Some(c.as_str()) == q.unlock => Choice::Studio,
            _ => Choice::Cancel,
        };
        (c, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembered_answers_round_trip_and_describe() {
        let s = vec![silenced_entry(WarnKind::Budget, Choice::Studio), "old-id".to_string()];
        assert_eq!(remembered(&s, WarnKind::Budget), Some(Choice::Studio));
        assert_eq!(remembered(&s, WarnKind::Range), None);
        assert!(describe(&s[0]).contains("always Load as Studio only"));
        assert_eq!(describe("old-id"), "old-id");
        // PO1: a stored "Switch the console" answer is never given again.
        let old = vec!["no-free-channel=fit".to_string(), "expansion-chip=fit".to_string()];
        assert_eq!(remembered(&old, WarnKind::Budget), None);
        assert!(old.iter().all(|e| !describe(e).contains("Switch")));
    }

    /// T58b: Settings > Warnings lists only questions that still ask; the
    /// retired ones (checker marks since T45) and unknown ids have no row.
    #[test]
    fn settings_rows_are_questions_that_still_ask() {
        let s = vec![
            silenced_entry(WarnKind::Chord, Choice::Studio),
            silenced_entry(WarnKind::Range, Choice::Studio),
            silenced_entry(WarnKind::Dpcm, Choice::Studio),
            silenced_entry(WarnKind::StudioPreset, Choice::Studio),
            silenced_entry(WarnKind::Budget, Choice::Studio),
            "old-id".to_string(),
        ];
        let rows: Vec<String> = rows(&s).map(|e| describe(e)).collect();
        assert_eq!(rows, vec!["A Studio sound chosen for a part with a voice: always Make it Studio only", "A sound from NES sounds with no free voice: always Load as Studio only"]);
        assert!(s[3].ends_with("=unlock"), "the stored key stays \"unlock\" (settings files)");
        for k in WarnKind::ALL {
            assert!(!k.label().to_lowercase().contains("lock"), "{k:?}");
        }
    }
}
