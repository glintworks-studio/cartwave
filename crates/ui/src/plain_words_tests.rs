//! SN10 (Studio | NES spec §7.2, rule #1): the app's visible words are plain.
//! The test lists the strings the app can show (every string literal in the
//! crate's own code, tests and log lines left out, plus the names the views
//! build at run time) and fails on the words the batch removed: chip code
//! names (2A03, VRC6, DPCM as a label), the export's modes (Warn, Strict),
//! Target, Fit, checker, studio track, Normal, Listen as, Arps, User Library,
//! Current Project and Hardware as a folder. Rule IDs, cycles and bytes stay
//! behind Details… in the report; the few strings that are data keys or
//! notes nobody sees are listed below, each with its reason.

use std::path::Path;

/// Words that may not appear anywhere in a visible string.
const PHRASES: &[&str] = &["2A03", "VRC6", "DPCM", "checker", "Checker", "studio track", "Studio track", "Listen as", "User Library", "Current Project", "Fit to hardware", "Fit all", "Fit, chords"];
/// Words that may not appear as whole words.
const WORDS: &[&str] = &["Warn", "Strict", "Target", "Normal", "Arps", "Hardware"];
/// Strings that may not be a whole label.
const LABELS: &[&str] = &["Fit"];

/// Strings that keep an old word, by file and the literal's start, and why.
const ALLOWED: &[(&str, &str, &str)] = &[
    ("bank.rs", "2A03", "the preset bank's profile key (presets/bank.json), parsed, never shown"),
    ("bank.rs", "VRC6", "the preset bank's keys, mapped to plain folder names by folder_name"),
    ("bank.rs", "Hardware", "the preset bank's folder key, shown as NES sounds"),
    ("bank.rs", "Arps", "the preset bank's folder key, shown as Arpeggios"),
    ("bank.rs", "NES (2A03)", "the preset bank's folder key, shown as NES"),
    ("bank.rs", "Famicom + VRC6", "the preset bank's folder key, shown as NES with an extra sound chip"),
    ("bank.rs", "DPCM", "the preset bank's folder key, shown as Samples"),
    ("file.rs", "2A03", "the project file's old chip keys (format 6 and older)"),
    ("rom.rs", "VRC6", "the ROM's assembler symbols and notes, inside the file only"),
    ("rom.rs", "mapper 24, VRC6", "the ROM's assembler source header, inside the file only"),
    ("songs.rs", "DPCM", "the checked-in test song's clip names (docs/songs), a file's own data"),
    ("state.rs", "DPCM", "the track names old projects (before format 7) open with: a migration's output"),
    ("state.rs", "VRC6", "the track names old projects (before format 7) open with: a migration's output"),
    ("views/browser.rs", "Hardware", "the sidebar's saved key in settings files, shown as NES sounds"),
    ("views/browser.rs", "User Library", "the sidebar's saved key in settings files, shown as My sounds"),
    ("views/browser.rs", "Current Project", "the sidebar's saved key in settings files, shown as This project"),
    ("views/modal.rs", "\\\"2A03\\\", \\\"VRC6\\\"", "About: the hardware names' notice (CLAUDE.md §2.5)"),
    ("checker/mod.rs", "https://www.nesdev.org/wiki/VRC6", "a rule's reference link, in Details… only"),
    ("checker/mod.rs", "Duty: the 2A03", "an Info line, in Details… only"),
    ("checker/mod.rs", "DPCM: ", "an Info line, in Details… only"),
];

/// Lines whose strings never reach the screen.
const NOT_SHOWN: &[&str] = &["eprintln!", "println!", "panic!", "assert", "expect(", "unreachable!", "debug_assert", "dev:"];

fn has_word(s: &str, w: &str) -> bool {
    s.match_indices(w).any(|(i, _)| {
        let before = s[..i].chars().next_back();
        let after = s[i + w.len()..].chars().next();
        !before.is_some_and(|c| c.is_alphanumeric()) && !after.is_some_and(|c| c.is_alphanumeric())
    })
}

/// The removed word `s` holds, if any.
fn removed_word(s: &str) -> Option<&'static str> {
    PHRASES.iter().find(|p| s.contains(*p)).or_else(|| WORDS.iter().find(|w| has_word(s, w))).or_else(|| LABELS.iter().find(|l| s.trim() == **l)).copied()
}

/// The string literals of `src` outside its tests, with their line numbers.
fn literals(src: &str) -> Vec<(usize, String)> {
    let lines: Vec<&str> = src.lines().collect();
    // The code ends where its tests start (`#[cfg(test)] mod tests {`); a
    // one-line `#[cfg(test)] mod x;` only points at another file.
    let mut end = lines.len();
    for (i, l) in lines.iter().enumerate() {
        if l.trim().starts_with("#[cfg(test)]") {
            let next = lines.get(i + 1).map_or("", |n| n.trim());
            if !(next.starts_with("mod ") && next.ends_with(';')) {
                end = i;
                break;
            }
        }
    }
    let code: Vec<char> = lines[..end].join("\n").chars().collect();
    let mut out = Vec::new();
    let (mut i, mut line) = (0, 1);
    while i < code.len() {
        match code[i] {
            '\n' => line += 1,
            '/' if code.get(i + 1) == Some(&'/') => {
                while i < code.len() && code[i] != '\n' {
                    i += 1;
                }
                continue;
            }
            // A char literal ('"', '\'', 'x'); a lifetime has no closing quote.
            '\'' if code.get(i + 1) == Some(&'\\') => {
                i += 2;
                while i < code.len() && code[i] != '\'' {
                    i += 1;
                }
            }
            '\'' if code.get(i + 2) == Some(&'\'') => i += 2,
            '"' => {
                let start = line;
                let mut s = String::new();
                i += 1;
                while i < code.len() && code[i] != '"' {
                    if code[i] == '\\' {
                        s.push(code[i]);
                        i += 1;
                    }
                    if code[i] == '\n' {
                        line += 1;
                    }
                    s.push(code[i]);
                    i += 1;
                }
                let shown = !NOT_SHOWN.iter().any(|n| lines[start - 1].contains(n));
                if shown {
                    out.push((start, s));
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

fn rust_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// Every string the crate's code can show, with its file and line.
fn visible_strings() -> Vec<(String, usize, String)> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    let mut out = Vec::new();
    for f in files {
        let rel = f.strip_prefix(&src).unwrap().components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/");
        if rel.ends_with("_tests.rs") || rel.ends_with("/tests.rs") || rel == "testing.rs" {
            continue;
        }
        let text = std::fs::read_to_string(&f).unwrap();
        out.extend(literals(&text).into_iter().map(|(n, s)| (rel.clone(), n, s)));
    }
    out
}

/// The crate's strings say none of the removed words (bar the listed data
/// keys and Details…-only lines).
#[test]
fn no_visible_string_says_a_removed_word() {
    let all = visible_strings();
    assert!(all.len() > 1000, "the scan finds the crate's strings ({})", all.len());
    let bad: Vec<String> = all
        .iter()
        .filter_map(|(f, n, s)| {
            let w = removed_word(s)?;
            let allowed = ALLOWED.iter().any(|(af, start, _)| f == af && s.starts_with(start));
            (!allowed).then(|| format!("{f}:{n}: \"{s}\" says {w}"))
        })
        .collect();
    assert!(bad.is_empty(), "{} string(s) say a removed word:\n{}", bad.len(), bad.join("\n"));
}

/// The scan itself: it finds a removed word in a string and leaves comments,
/// log lines and identifiers alone.
#[test]
fn the_scan_finds_a_removed_word() {
    let src = "// the 2A03 checker\nfn f<'a>() { let a = \"Plays on the 2A03\";\neprintln!(\"VRC6\");\nlet c = '\"'; let b = \"Fit\"; }\n#[cfg(test)]\nmod x;\nconst M: &str = \"Two\nlines\";\n#[cfg(test)]\nmod tests { const X: &str = \"Strict\"; }";
    let l = literals(src);
    assert_eq!(l, vec![(2, "Plays on the 2A03".to_string()), (4, "Fit".to_string()), (7, "Two\nlines".to_string())]);
    assert_eq!(removed_word("Plays on the 2A03"), Some("2A03"));
    assert_eq!(removed_word("Fit"), Some("Fit"));
    assert_eq!(removed_word("Zoom to Fit"), None, "the view's Fit commands are a DAW's words");
    assert_eq!(removed_word("Warnings"), None);
    assert_eq!(removed_word("Export with Warn"), Some("Warn"));
}

/// The names the views build at run time: voices, badges, the console,
/// the budget's words and every browser folder.
#[test]
fn the_built_names_are_plain() {
    use crate::state::Target;
    use chip::voice::VoiceKind;
    let mut names: Vec<String> = Vec::new();
    for c in 0..crate::target::CHANNELS {
        names.extend([crate::tracks::channel_badge(c), crate::tracks::channel_name(c), crate::voices::voice_name(c)].map(String::from));
        names.push(crate::views::mixer::strip_line(Some(c), 1, 0u32));
        names.push(crate::help_words::badge(Some(c), VoiceKind::of_lane(c)));
        names.push(crate::help_words::channel_volume(c));
    }
    for k in VoiceKind::ALL {
        names.extend([crate::tracks::kind_name(k), crate::bank::voice_name(k)].map(String::from));
        names.push(crate::help_words::badge(None, k));
    }
    names.push(crate::tracks::STUDIO_ONLY_BADGE.into());
    for t in Target::ALL {
        names.push(t.label().into());
        for over in [false, true] {
            names.push(crate::views::mixer::budget_status(t, over).into());
            names.push(crate::views::mixer::budget_status_short(t, over).into());
        }
        let b = crate::tracks::budget(&crate::state::Arrangement::empty(), t);
        names.push(b.part_text());
        names.push(crate::budget_line(t, &b));
    }
    fn folders(f: &crate::bank::Folder, out: &mut Vec<String>) {
        out.push(f.name.clone());
        for g in &f.folders {
            folders(g, out);
        }
    }
    let lib = crate::bank::library();
    for f in [&lib.sounds, &lib.drums, &lib.instruments, &lib.hardware, &lib.clips] {
        folders(f, &mut names);
    }
    let bad: Vec<String> = names.iter().filter_map(|n| removed_word(n).map(|w| format!("\"{n}\" says {w}"))).collect();
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    // The words that replace them (spec §7.1, §7.2).
    assert_eq!(crate::tracks::channel_badge(4), "Samples");
    assert_eq!(crate::tracks::channel_badge(5), "Extra pulse 1");
    assert_eq!(lib.hardware.name, "NES sounds");
    assert!(lib.sounds.folders.iter().any(|f| f.name == "Arpeggios"), "Arps becomes Arpeggios");
}
