//! The export dialog's hardware targets (phase A spec §5; ticket T62): NSF,
//! NSFe and the NES ROM, next to WAV in one dialog.
//!
//! [`check`] runs the chosen target's export in memory against the
//! checker's view of the project (`checker::adapter`) and says, in words,
//! whether the project fits and what the checker found: the dialog shows
//! [`Check::lines`] and refuses a target the project doesn't fit with
//! [`Check::refused`]. [`export`] makes the file's bytes the same way. No
//! file is written here; the app saves the bytes where the user chose.

use crate::checker::{self, Rule, Severity};
use crate::file::Project;
use crate::nsf::{self, Format, Meta, Mode, Refused};

/// Where the export goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Target {
    #[default]
    Wav,
    Nsf,
    Nsfe,
    Rom,
}

impl Target {
    pub const ALL: [Target; 4] = [Target::Wav, Target::Nsf, Target::Nsfe, Target::Rom];

    pub fn label(self) -> &'static str {
        match self {
            Target::Wav => "WAV",
            Target::Nsf => "NSF",
            Target::Nsfe => "NSFe",
            Target::Rom => "NES ROM",
        }
    }

    /// The key settings.json keeps.
    pub fn key(self) -> &'static str {
        match self {
            Target::Wav => "wav",
            Target::Nsf => "nsf",
            Target::Nsfe => "nsfe",
            Target::Rom => "rom",
        }
    }

    pub fn of_key(k: &str) -> Option<Target> {
        Target::ALL.into_iter().find(|t| t.key() == k)
    }

    /// The file's extension and the save dialog's filter name.
    pub fn file(self) -> (&'static str, &'static str) {
        match self {
            Target::Wav => ("wav", "WAV audio"),
            Target::Nsf => ("nsf", "NSF music"),
            Target::Nsfe => ("nsfe", "NSFe music"),
            Target::Rom => ("nes", "NES ROM"),
        }
    }

    /// A hardware export (it plays the console tracks through our engine).
    pub fn hardware(self) -> bool {
        self != Target::Wav
    }
}

/// What the dialog shows for a hardware target.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Check {
    /// Why this target can't be exported now (`None`: Export is enabled).
    pub refused: Option<String>,
    /// The checker's result in words: fit, CPU, loop, then the marks.
    pub lines: Vec<String>,
    /// The marks (a Warn export plays the hardware's version of each).
    pub marks: usize,
    /// Bytes over the file's 32 KB (0: it fits): the export dialog's one
    /// number (Studio | NES spec §6.2).
    pub over: usize,
    /// The loop, in words, for More options ("" before the song is built).
    pub loop_line: String,
    /// A note for the cartridge (the extra sound chip needs a Famicom).
    pub note: Option<String>,
}

/// The most marks listed one by one (the rest are counted).
pub const MARKS_LISTED: usize = 4;

/// The details' line when nothing sounds different (Studio | NES spec §7.2).
pub const READY: &str = "\u{2713} Ready for the NES: everything plays exactly as you hear it on the NES side.";

fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The file's text fields from the project's name.
pub fn meta_for(name: &str) -> Meta {
    Meta { title: name.to_string(), artist: String::new(), copyright: String::new() }
}

/// Exports `p` to a hardware `target` in memory: the file's bytes, or why not.
pub fn export(p: &Project, target: Target, strict: bool, meta: &Meta) -> Result<nsf::Exported, String> {
    run(p, target, strict, meta).map_err(|(why, _)| why)
}

fn mode(strict: bool) -> Mode {
    if strict {
        Mode::Strict
    } else {
        Mode::Warn
    }
}

/// The export, or the words for its refusal (and the checker's report, when
/// there is one).
fn run(p: &Project, target: Target, strict: bool, meta: &Meta) -> Result<nsf::Exported, (String, Option<checker::Report>)> {
    run_over(p, target, strict, meta).map_err(|(why, rep, _)| (why, rep))
}

/// `run`, with the bytes over the file's size when that is the refusal.
fn run_over(p: &Project, target: Target, strict: bool, meta: &Meta) -> Result<nsf::Exported, (String, Option<checker::Report>, usize)> {
    if p.target == crate::target::Target::None {
        return Err(("A just-music project has no NES voices: start an NES project to export an NES file.".into(), None, 0));
    }
    if !p.arrangement.lanes.iter().any(|l| l.channel.is_some()) {
        return Err(("No part plays on an NES voice: the file would be silent.".into(), None, 0));
    }
    // The checker sees the project as it is (K-07 marks its audio effects);
    // the file is built without them (DC14).
    let song = checker::adapter::project_song(p);
    let hw = console_only(p);
    let r = match target {
        Target::Wav => return Err(("WAV is not an NES file.".into(), None, 0)),
        Target::Nsf => nsf::export(&hw, meta, Format::Nsf, mode(strict), song),
        Target::Nsfe => nsf::export(&hw, meta, Format::Nsfe, mode(strict), song),
        Target::Rom => crate::rom::export(&hw, mode(strict), song, meta),
    };
    r.map_err(|e| {
        let (report, over) = match &e {
            Refused::TooBig { report, over } => (Some(report.clone()), *over),
            _ => (None, 0),
        };
        (refusal(target, &e), report, over)
    })
}

/// Words for a refusal, per target.
/// `p` as the NES files play it (DC14; the batch plan: NSF and ROM bypass
/// Main and the audio effects): no audio effect on any part or on Main. The
/// chip has no audio path, so a part with an effect plays its NES version,
/// on its channel (K-07 says so); Main's devices and gain never reach a
/// file. With no audio effect this is `p` unchanged. MIDI effects stay: they
/// change the notes the NES plays.
pub fn console_only(p: &Project) -> std::borrow::Cow<'_, Project> {
    let a = &p.arrangement;
    if a.main_devices.audio.is_empty() && a.lanes.iter().all(|l| l.devices.audio.is_empty()) {
        return std::borrow::Cow::Borrowed(p);
    }
    let mut q = p.clone();
    q.arrangement.main_devices.audio.clear();
    for l in q.arrangement.lanes.iter_mut() {
        l.devices.audio.clear();
    }
    std::borrow::Cow::Owned(q)
}

pub fn refusal(target: Target, r: &Refused) -> String {
    let what = if target == Target::Rom { "The ROM" } else { "The NSF" };
    match r {
        Refused::TooBig { over, .. } => format!("Doesn't fit: {what} holds 32 KB; engine, song and samples are {} bytes over.", thousands(*over)),
        Refused::Unsupported(w) => format!("The console engine can't play this yet: {w}."),
        Refused::Marks(m) => format!("Not exported: {} {} different on the NES. Fix {} first, or choose Export the NES version in More options.", m.len(), if m.len() == 1 { "thing sounds" } else { "things sound" }, if m.len() == 1 { "it" } else { "them" }),
        Refused::Player(e) => format!("The exported file didn't play on our 6502 core ({e}): a bug, please report it."),
    }
}

/// The too-busy mark (RB1's measure, `checker::rom_over_budget`) from the
/// export's own cycles: the cartridge's on the ROM card, the file's own on
/// the NES music file card (NSF, NSFe: a file within its budget counts
/// nothing, even when the cartridge is over; EX3). `None` for audio.
/// `vrc6`: the song's image uses the VRC6 (its budget is the VRC6's).
fn too_busy(target: Target, x: &nsf::Exported, vrc6: bool) -> Option<checker::Finding> {
    too_busy_of(target, &x.cpu.cycles_per_frame, vrc6)
}

/// `too_busy` on a frame-by-frame cycle count.
fn too_busy_of(target: Target, cycles_per_frame: &[u32], vrc6: bool) -> Option<checker::Finding> {
    let f = checker::rom_over_budget(cycles_per_frame, vrc6)?;
    match target {
        Target::Rom => Some(f),
        Target::Nsf | Target::Nsfe => Some(checker::Finding { message: f.message.replacen("The cartridge's engine", "The file's engine", 1), ..f }),
        Target::Wav => None,
    }
}

/// The card's count and its lines (status, then each mark in Details) from
/// the export's report and the too-busy row. The cartridge's too-busy row
/// (RB1) is counted as the banner counts it; the export's own S-03 mark (a
/// frame over its 29,780 cycles) is counted like any mark. Both are listed in
/// the fix list's words, and neither stops an export (d-2026-12-10-8, EX4):
/// the row isn't in the export's report, and `Report::blocking` leaves S-03
/// out, so Don't export doesn't see them.
fn mark_lines(r: &checker::Report, busy: Option<checker::Finding>, lines: &mut Vec<String>) -> usize {
    let m: Vec<&checker::Finding> = r.marks().filter(|f| f.severity == Severity::Mark).collect();
    let busy = busy.filter(|_| !m.iter().any(|f| f.rule == Rule::S03));
    let marks = m.len() + busy.is_some() as usize;
    if marks == 0 {
        lines.push(READY.into());
        return 0;
    }
    lines.push(format!("{} {} different on the NES; the file plays the NES version of each.", marks, if marks == 1 { "thing sounds" } else { "things sound" }));
    let listed = |f: &checker::Finding| match f.rule {
        Rule::S03 => format!("{}: {} {}", f.rule.id(), crate::fixes::TOO_BUSY, f.message),
        _ => format!("{}: {}", f.rule.id(), f.message),
    };
    lines.extend(m.iter().take(MARKS_LISTED).map(|f| listed(f)));
    if let Some(f) = busy.as_ref().filter(|_| m.len() < MARKS_LISTED) {
        lines.push(listed(f));
    }
    if marks > MARKS_LISTED {
        lines.push(format!("… and {} more.", marks - MARKS_LISTED));
    }
    marks
}

/// The checker's result for `target`, in words, for the dialog.
pub fn check(p: &Project, target: Target, strict: bool) -> Check {
    if !target.hardware() {
        return Check::default();
    }
    let built = nsf::build(&console_only(p)).ok();
    let vrc6 = built.as_ref().is_some_and(|b| b.image.vrc6);
    let (refused, report, init, over, busy) = match run_over(p, target, strict, &meta_for("")) {
        Ok(x) => {
            let busy = too_busy(target, &x, vrc6);
            (None, Some(x.report), Some(x.init_cycles), 0, busy)
        }
        Err((why, rep, over)) => {
            // Strict's refusal: the report (and INIT) are the Warn export's.
            let warn = if strict { run(p, target, false, &meta_for("")).ok() } else { None };
            let init = warn.as_ref().map(|x| x.init_cycles);
            let busy = warn.as_ref().and_then(|x| too_busy(target, x, vrc6));
            (Some(why), rep.or_else(|| warn.map(|x| x.report)), init, over, busy)
        }
    };
    let mut loop_line = String::new();
    let mut lines = Vec::new();
    if let Some(b) = built.as_ref().filter(|b| b.over == 0) {
        let img = &b.image;
        lines.push(format!("Size: engine and song {} bytes, samples {} bytes, of 32,768.", thousands(img.code), thousands(img.sample_bytes())));
        loop_line = match (b.loop_from, b.loop_refused) {
            (Some(_), _) => "Plays the song, then the loop again and again.".to_string(),
            (None, Some(why)) => format!("Can't loop exactly ({why}); the file plays once and stops."),
            (None, None) => "Off: the file plays once and stops. Set a loop in the ruler to loop it.".to_string(),
        };
        lines.push(format!("Loop: {loop_line}"));
    }
    let mut marks = 0;
    if let Some(r) = &report {
        if let Some(f) = r.of(Rule::S03).next() {
            lines.push(format!("CPU: {}", f.message));
        }
        // INIT runs once, before the first frame: its own line, not in the per-frame peak (SN9).
        if let Some(init) = init {
            lines.push(format!("Start-up (INIT, once before the first frame): {init} cycles, not counted per frame."));
        }
        marks = mark_lines(r, busy, &mut lines);
    }
    let mut note = None;
    if target == Target::Rom && p.target == crate::target::Target::FamicomVrc6 {
        lines.push("The extra sound chip plays on a Japanese Famicom; an NES needs a modification for it.".into());
        note = Some("The extra sound chip plays on a Japanese Famicom; an NES needs a modification for it.".into());
    }
    Check { refused, lines, marks, over, loop_line, note }
}

#[cfg(test)]
#[path = "hw_export_ex4_tests.rs"]
mod ex4_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_music_file_counts_its_own_peak() {
        // EX3: over the 2A03's 3,000 on one frame: every NES card counts it,
        // in its own words; within it, none does.
        let over = [1_000, 3_124, 900];
        for t in [Target::Nsf, Target::Nsfe] {
            let f = too_busy_of(t, &over, false).expect("over budget");
            assert!(f.message.starts_with("The file's engine needs 3124 cycles"), "{t:?}: {}", f.message);
        }
        assert!(too_busy_of(Target::Rom, &over, false).unwrap().message.starts_with("The cartridge's engine"));
        assert!(too_busy_of(Target::Wav, &over, false).is_none());
        for t in Target::ALL {
            assert!(too_busy_of(t, &[1_000, 2_927, 900], false).is_none(), "{t:?}: 2,927 fits");
        }
    }

    fn load(rel: &str) -> Project {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        crate::file::load(&root.join(rel)).unwrap()
    }

    #[test]
    fn warn_exports_a_corpus_project_to_every_hardware_target() {
        // An NES project with three VRC6 tracks: C-01 marks them (they
        // aren't in the export); Warn exports, Strict refuses.
        let p = load("docs/songs/v6/layout_0.chipdaw");
        for t in [Target::Nsf, Target::Nsfe, Target::Rom] {
            let c = check(&p, t, false);
            assert_eq!(c.refused, None, "{t:?}: {:?}", c.lines);
            assert!(c.lines.iter().any(|l| l.starts_with("Size:")) && c.lines.iter().any(|l| l.starts_with("CPU:")), "{t:?}: {:?}", c.lines);
            assert!(c.marks > 0 && c.lines.iter().any(|l| l.starts_with("C-01")), "{t:?}: {:?}", c.lines);
            assert!(check(&p, t, true).refused.is_some(), "{t:?}: Strict refuses the marks");
            let x = export(&p, t, false, &meta_for("Song")).unwrap();
            let magic: &[u8] = match t {
                Target::Nsf => b"NESM\x1A",
                Target::Nsfe => b"NSFE",
                _ => b"NES\x1A",
            };
            assert_eq!(&x.bytes[..magic.len()], magic);
        }
        assert_eq!(check(&p, Target::Wav, false), Check::default());
    }

    #[test]
    fn no_target_is_refused_with_the_reason() {
        let mut p = load("docs/songs/v6/layout_0.chipdaw");
        p.target = crate::target::Target::None;
        let c = check(&p, Target::Nsf, false);
        assert!(c.refused.as_deref().is_some_and(|r| r.contains("no NES voices")), "{c:?}");
    }

    #[test]
    fn strict_refuses_a_mark_that_warn_lists() {
        let mut p = load("docs/songs/v6/layout_0.chipdaw");
        let i = p.arrangement.lanes.iter().position(|l| l.channel.is_some()).unwrap();
        p.arrangement.lanes[i].vol_db = -6.0; // K-08
        let warn = check(&p, Target::Nsf, false);
        assert_eq!(warn.refused, None);
        assert!(warn.marks >= 1 && warn.lines.iter().any(|l| l.starts_with("K-08")), "{warn:?}");
        let strict = check(&p, Target::Rom, true);
        assert!(strict.refused.as_deref().is_some_and(|r| r.starts_with("Not exported: ")), "{strict:?}");
        assert!(strict.lines.iter().any(|l| l.starts_with("K-08")), "Strict still lists the marks");
    }

    #[test]
    fn too_big_is_refused_with_the_bytes_over() {
        let mut p = load("docs/songs/v6/layout_0.chipdaw");
        let lane = p.arrangement.lanes.iter().position(|l| matches!(l.channel, Some(0..=2))).unwrap();
        let n: u32 = 3000;
        let len = crate::state::PPQ / 4;
        let start = p.loop_end_ticks;
        let notes = (0..n).map(|i| crate::notes::Note { id: i + 1, start: i * len, len: len / 2, pitch: 48 + (i * 7 % 36) as u8, volume: Some((i % 15 + 1) as u8), fx: Default::default() }).collect();
        let id = p.arrangement.clips.iter().map(|c| c.id).max().unwrap_or(0) + 1;
        p.arrangement.push_clip(crate::state::Clip::new(id, lane, start, n * len, "long".into(), notes));
        p.loop_end_ticks = start + n * len;
        for t in [Target::Nsf, Target::Rom] {
            let c = check(&p, t, false);
            assert!(c.refused.as_deref().is_some_and(|r| r.starts_with("Doesn't fit") && r.contains("bytes over")), "{t:?}: {c:?}");
        }
    }
}
