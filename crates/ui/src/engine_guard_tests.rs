//! FX2: no test builds the app with the audio engine. EN2 made
//! `headless::app()` build the app without the engine; a test that calls the
//! app builder itself, or the inner builder with the engine on, would bring
//! the engine (and the machine's audio output) back into headless tests. This
//! test reads the crate's test code (`src/**/*_tests.rs`, `src/**/tests.rs`,
//! `tests/**/*.rs`, and `src/headless.rs`, which builds their app) and fails on
//! either call. Comments are skipped, so docs may still name the builder.
//!
//! A test that really needs the live engine would be listed in `ALLOWED`, with
//! the reason in a comment there (none does today).

use std::path::{Path, PathBuf};

/// Files allowed to start the engine (path relative to the crate).
const ALLOWED: &[&str] = &[];

/// This file names the calls in its own checks.
const SELF: &str = "src/engine_guard_tests.rs";

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// The crate's test code: what the guard reads.
fn test_files(root: &Path) -> Vec<(String, PathBuf)> {
    let mut all = Vec::new();
    rust_files(&root.join("src"), &mut all);
    rust_files(&root.join("tests"), &mut all);
    let mut out: Vec<(String, PathBuf)> = all
        .into_iter()
        .filter_map(|p| {
            let rel = p.strip_prefix(root).ok()?.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/");
            let is_test = rel.starts_with("tests/") || rel.ends_with("_tests.rs") || rel.ends_with("/tests.rs") || rel == "src/headless.rs";
            (is_test && rel != SELF).then_some((rel, p))
        })
        .collect();
    out.sort();
    out
}

/// The code without `//` comments (line and doc comments), lines kept.
fn without_comments(text: &str) -> String {
    text.lines().map(|l| l.find("//").map_or(l, |i| &l[..i])).collect::<Vec<_>>().join("\n")
}

/// Every call in `code` that builds the app with the engine, as
/// (line, what was found): the whole-app builder, or the inner builder whose
/// last argument isn't the literal `false`.
fn engine_calls(code: &str) -> Vec<(usize, String)> {
    let code = without_comments(code);
    let line_of = |at: usize| code[..at].matches('\n').count() + 1;
    let mut out = Vec::new();
    let whole = concat!("build_ui", "(");
    let inner = concat!("build_ui_with", "(");
    for (at, _) in code.match_indices(whole) {
        // `build_ui(` but not the tail of a longer name (`rebuild_ui(`).
        let before = code[..at].chars().next_back();
        if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
            continue;
        }
        out.push((line_of(at), whole.to_string()));
    }
    for (at, _) in code.match_indices(inner) {
        let args_start = at + inner.len();
        let mut depth = 1;
        let mut end = None;
        for (i, c) in code[args_start..].char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(args_start + i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let args = end.map_or("", |e| &code[args_start..e]);
        let last = args.rsplit(',').next().unwrap_or("").trim();
        if last != "false" {
            let call: String = format!("{inner}{})", args.split_whitespace().collect::<Vec<_>>().join(" "));
            out.push((line_of(at), call));
        }
    }
    out.sort();
    out
}

#[test]
fn the_guard_finds_both_ways_of_starting_the_engine() {
    let whole = concat!("build_ui", "(");
    let inner = concat!("build_ui_with", "(");
    let code = format!(
        "// {whole}cx) in a comment is fine\n\
         let cx = headless::app(); // not {inner}cx, true)\n\
         crate::{inner}&mut cx, false);\n\
         ui::{whole}&mut cx);\n\
         crate::{inner}\n    &mut cx,\n    true,\n);\n\
         rebuild_ui(cx);\n\
         {inner}cx, on);\n"
    );
    let found = engine_calls(&code);
    let lines: Vec<usize> = found.iter().map(|(l, _)| *l).collect();
    assert_eq!(lines, vec![4, 5, 10], "{found:?}");
}

#[test]
fn no_test_builds_the_app_with_the_audio_engine() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let files = test_files(root);
    assert!(files.len() > 50, "the guard found only {} test files under {}", files.len(), root.display());
    let mut bad = Vec::new();
    for (rel, path) in &files {
        if ALLOWED.contains(&rel.as_str()) {
            continue;
        }
        let text = std::fs::read_to_string(path).unwrap();
        for (line, call) in engine_calls(&text) {
            bad.push(format!("{rel}:{line}: {call}"));
        }
    }
    assert!(
        bad.is_empty(),
        "test code builds the app with the audio engine; use `headless::app()` (no engine) instead:\n{}",
        bad.join("\n")
    );
}
