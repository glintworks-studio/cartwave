//! A file as the status bar and the export result name it: its name only,
//! never the folders it is in (BA23, Run 15 §3.3). The full path stays in
//! the title's project path, Open Recent and the state file.

use std::path::Path;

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
