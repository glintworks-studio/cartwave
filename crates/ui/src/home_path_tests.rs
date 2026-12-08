//! PV1: a path the app shows names the home folder `~`, never the user's
//! folder in full (Settings ▸ Files, Open Recent, messages, stderr).

use crate::shown::{path, recent_row, swap_dir, without_home};

#[test]
fn a_path_under_home_starts_with_a_tilde() {
    assert_eq!(swap_dir("/home/<me>/Music/song.cartwave", "/home/<me>", "~"), "~/Music/song.cartwave");
    assert_eq!(swap_dir("/Users/<me>/Library/Application Support/Cartwave", "/Users/<me>/", "~"), "~/Library/Application Support/Cartwave");
    assert_eq!(swap_dir("/home/<me>", "/home/<me>", "~"), "~");
}

#[test]
fn windows_keeps_its_backslash_and_ignores_case() {
    let home = r"C:\Users\<Me>";
    assert_eq!(swap_dir(r"C:\Users\<Me>\Documents\song.cartwave", home, "~"), r"~\Documents\song.cartwave");
    assert_eq!(swap_dir(r"c:\users\<me>\AppData\Roaming\Cartwave", home, "~"), r"~\AppData\Roaming\Cartwave");
    assert_eq!(swap_dir("C:/Users/<Me>/Music", home, "~"), "~/Music");
}

#[test]
fn only_the_home_folder_itself_is_cut() {
    // Another user whose name starts the same, a path elsewhere, the same
    // folder inside another path: all left as they are.
    assert_eq!(swap_dir("/home/<me>uel/song.cartwave", "/home/<me>", "~"), "/home/<me>uel/song.cartwave");
    assert_eq!(swap_dir("/srv/music/song.cartwave", "/home/<me>", "~"), "/srv/music/song.cartwave");
    assert_eq!(swap_dir("/mnt/home/<me>/x", "/home/<me>", "~"), "/mnt/home/<me>/x");
    assert_eq!(swap_dir("anything", "", "~"), "anything");
}

#[test]
fn every_path_in_a_message_is_cut_and_file_names_stay() {
    let msg = "Can't move /home/<me>/.local/share/chipdaw to /home/<me>/.local/share/cartwave: denied";
    assert_eq!(swap_dir(msg, "/home/<me>", "~"), "Can't move ~/.local/share/chipdaw to ~/.local/share/cartwave: denied");
    assert_eq!(swap_dir("Saved my song.cartwave", "/home/<me>", "~"), "Saved my song.cartwave");
}

#[test]
fn a_repo_folder_becomes_its_label() {
    assert_eq!(swap_dir(r"D:\src\cartwave\docs\songs\v10\a.cartwave", r"D:\src\cartwave", "<repo>"), r"<repo>\docs\songs\v10\a.cartwave");
}

/// Open Recent's folder column: the name stays, the folder gets the `~`.
#[test]
fn open_recent_rows_show_the_folder_under_home_as_a_tilde() {
    let Some(h) = crate::shown::home() else { return };
    let song = h.join("Music").join("song.cartwave");
    let sep = std::path::MAIN_SEPARATOR;
    assert_eq!(recent_row(&song.display().to_string(), false), format!("song.cartwave\t~{sep}Music"));
    assert_eq!(recent_row(&song.display().to_string(), true), format!("song.cartwave — ~{sep}Music"));
    assert_eq!(path(&song), format!("~{sep}Music{sep}song.cartwave"));
    let shown = without_home(&format!("Settings, recovery and presets live in {}", h.join("data").display()));
    assert_eq!(shown, format!("Settings, recovery and presets live in ~{sep}data"));
}
