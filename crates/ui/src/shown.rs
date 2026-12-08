//! A file as the status bar and the export result name it: its name only,
//! never the folders it is in (BA23, Run 15 §3.3). The full path stays in
//! the title's project path, Open Recent and the state file.
//!
//! A folder the app does show (Settings ▸ Files, Open Recent's folder
//! column, its messages and stderr) names the user's home folder `~`
//! (`~/Music`, `~\Music` on Windows), so a screenshot or a log never
//! carries the user's name (PV1). Stored paths (settings, state) stay full.

use std::path::{Path, PathBuf};

/// The user's home folder (`USERPROFILE` on Windows, `HOME` elsewhere).
pub fn home() -> Option<PathBuf> {
    let var = if cfg!(target_os = "windows") { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var).filter(|h| !h.is_empty()).map(PathBuf::from)
}

/// `text` with the user's home folder named `~` in every path in it.
pub fn without_home(text: &str) -> String {
    match home() {
        Some(h) => swap_dir(text, &h.display().to_string(), "~"),
        None => text.to_string(),
    }
}

/// A folder or file as the app shows it: `~/Music/song.cartwave`.
pub fn path(p: &Path) -> String {
    without_home(&p.display().to_string())
}

/// What a dev tool (`examples/`) prints or writes in a report: the
/// repository (the nearest folder up from the working one with a
/// `Cargo.lock`) as `<repo>`, the home folder as `~`.
pub fn for_report(text: &str) -> String {
    let repo = std::env::current_dir().ok().and_then(|d| d.ancestors().find(|a| a.join("Cargo.lock").is_file()).map(Path::to_path_buf));
    let text = repo.map_or_else(|| text.to_string(), |r| swap_dir(text, &r.display().to_string(), "<repo>"));
    without_home(&text)
}

/// `text` with `dir` replaced by `label` wherever it starts a path: `dir`
/// itself or `dir` and a separator (`/home/<me>/x` → `~/x`, but not
/// `/home/<me>l`). `/` and `\` match each other; a Windows folder (one with
/// a drive or a `\`) matches without regard to case.
pub fn swap_dir(text: &str, dir: &str, label: &str) -> String {
    let dir = dir.trim_end_matches(['/', '\\']);
    if dir.is_empty() {
        return text.to_string();
    }
    let windows = dir.contains('\\') || dir.as_bytes().get(1) == Some(&b':');
    let same = |a: char, b: char| {
        let sep = |c| c == '/' || c == '\\';
        (sep(a) && sep(b)) || a == b || (windows && a.eq_ignore_ascii_case(&b))
    };
    let d: Vec<char> = dir.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < t.len() {
        let hit = i + d.len() <= t.len()
            && t[i..i + d.len()].iter().zip(&d).all(|(&a, &b)| same(a, b))
            && t.get(i + d.len()).is_none_or(|&c| !(c.is_alphanumeric() || matches!(c, '.' | '_' | '-')))
            // Not the tail of a longer path (`/x/home/<me>`).
            && (i == 0 || !(t[i - 1].is_alphanumeric() || matches!(t[i - 1], '/' | '\\' | '.' | '_' | '-')));
        if hit {
            out.push_str(label);
            i += d.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

/// An Open Recent row: "name\tfolder" (macOS: "name — folder"), the
/// folder with the home folder named `~`.
pub fn recent_row(p: &str, macos: bool) -> String {
    let path = Path::new(p);
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or(p);
    let dir = path.parent().map(self::path).unwrap_or_default();
    if macos {
        format!("{name} — {dir}")
    } else {
        format!("{name}\t{dir}")
    }
}

/// `song.cartwave` for `/any/folder/song.cartwave`.
pub fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// `msg` with `dir`'s folders taken out of every path in it under `dir`
/// (the file layer's messages name the full path: "Can't save
/// /a/b/song.cartwave: …" becomes "Can't save song.cartwave: …").
pub fn without_folders(msg: &str, dir: &Path) -> String {
    let d = dir.display().to_string();
    if d.is_empty() {
        return msg.to_string();
    }
    let mut out = msg.to_string();
    for sep in ['/', '\\'] {
        out = out.replace(&format!("{d}{sep}"), "");
    }
    out
}

/// [`without_folders`] for a message about `path`.
pub fn about(msg: &str, path: &Path) -> String {
    path.parent().map_or_else(|| msg.to_string(), |d| without_folders(msg, d))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn deep() -> PathBuf {
        std::env::temp_dir().join("Music").join("Songs").join("song.cartwave")
    }

    #[test]
    fn a_file_is_named_without_its_folders() {
        assert_eq!(file_name(&deep()), "song.cartwave");
        assert_eq!(file_name(Path::new("song.cartwave")), "song.cartwave");
    }

    /// The file layer's errors (and its temporary file) lose the folders.
    #[test]
    fn an_error_about_a_file_names_only_the_file() {
        let p = deep();
        let tmp = p.with_extension("cartwave.tmp");
        let e = format!("Can't write {}: denied", tmp.display());
        assert_eq!(about(&e, &p), "Can't write song.cartwave.tmp: denied");
        let e = format!("Can't save {}: denied", p.display());
        assert_eq!(about(&e, &p), "Can't save song.cartwave: denied");
        assert_eq!(about("Not a Cartwave project", &p), "Not a Cartwave project");
    }
}
