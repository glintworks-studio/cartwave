//! The fix list (docs/specs/studio-nes.md §4, SN4): what the NES plays
//! differently, in plain words, **one row per kind of thing per part**, each
//! with its fix choices; **Listen** plays a fix without changing the song,
//! **Apply** changes it (one undo step) and keeps the part's original (SN5).
//!
//! The checker (`checker/`) stays the source: its marks are read, grouped
//! and said in words here; its rules are unchanged. Its IDs (N-01 …) never
//! show in the list.
//!
//! **Defaults by role** (the owner's): Melody and Lead 2 keep the top note,
//! Bass the bottom note; Harmony, Pad and a part named as chords play their
//! chords as fast arpeggios (one note per frame, `midi_tracks::arpeggiate`);
//! anything else keeps the top note. A row lists its choices default first.
//!
//! Everything here is a pure function of the song and runs on the UI
//! thread; the preview that Listen plays is a copy of the song with the fix
//! applied (`preview`), handed to the engine like any edit.

use std::sync::Arc;

use chip::pitch::Osc;
use chip::voice::VoiceKind;

use crate::checker::adapter::Checked;
use crate::checker::{self, Fit, Place, Rule, Severity};
use crate::ids::{Chan, TrackIx};
use crate::midi_tracks::{arpeggiate, reduce, ticks_per_frame, Span};
use crate::notes::Note;
use crate::parts::{Fixed, Kept, KeptClip, KeptSettings, Original, Role};
use crate::state::{Arrangement, Unison, TICKS_PER_BAR};

/// What kind of thing a row is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Notes that sound together on one voice (N-01).
    Chord,
    /// Drum hits that sound together on the noise voice (N-01 on a noise
    /// part): a beat, not chords (MS5).
    Hits,
    /// The Chord effect makes chords (N-01 on a device).
    ChordEffect,
    /// Notes below the voice's range (N-02, N-03, N-05).
    TooLow,
    /// Notes above the voice's range (N-02, N-03, N-05).
    TooHigh,
    /// Unison / Detune (K-06).
    Wide,
    /// Drift alone (K-06).
    Drift,
    /// The fader off 0 dB (K-08).
    Fader,
    /// The pan off the middle (K-08).
    Pan,
    /// No free voice (C-01, C-02).
    NoVoice,
    /// A part kept off the console (C-03).
    StudioOnly,
    /// A drum note with no sample (N-08).
    NoSample,
    /// Too big for the NES file (S-01, S-02).
    TooBig,
    /// A sample that doesn't fit (D-02, D-03).
    Sample,
    /// The cartridge's engine over its CPU budget on a frame (S-03; RB1).
    TooBusy,
    /// Anything else the checker marks, said in its own words.
    Other(Rule),
}

/// One fix choice.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Choice {
    KeepTop,
    KeepBottom,
    Arpeggio,
    UpOctave,
    DownOctave,
    LeaveOut,
    OneVoice,
    ExactPitch,
    ZeroDb,
    Middle,
}

/// A row's identity across checks: the part's id (`PROJECT` for the song)
/// and the kind.
pub type Key = (u32, Kind);

/// The part id of rows about the whole song.
pub const PROJECT: u32 = u32::MAX;

/// One row of the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub key: Key,
    /// The part's track (index), if the row is about one.
    pub lane: Option<usize>,
    /// The part's name (amber on screen).
    pub part: String,
    /// Where ("bar 3", "8 chords, bars 1 to 8", "the sound").
    pub place: String,
    /// What the NES does, in one sentence.
    pub says: String,
    /// The fix choices, the default first (empty: nothing to choose here).
    pub choices: Vec<Choice>,
    /// Why the default was chosen, in the role's words ("Bass: the lowest
    /// note keeps the line"; empty when there is nothing to choose).
    pub why: String,
    /// The marked notes: (clip id, note id).
    pub notes: Vec<(u32, u32)>,
    /// How many things the row counts (chords, notes).
    pub count: usize,
    /// Octaves a range fix moves by (1 or more).
    pub octaves: u8,
    /// The bars Listen loops over, in ticks: [start, end).
    pub span: (u32, u32),
}

// ───────────────────────────── The words (spec §4, §7) ─────────────────────────────

/// The row for a cartridge over its CPU budget (RB1; no cycle counts on
/// screen, d-2026-12-08-6: they are in the checker's details). The owner's
/// words (d-2026-12-10-8): counted, but it never stops an export.
pub const TOO_BUSY: &str = "Very busy at its busiest moment: it may slow down on a real NES.";

/// The panel's subtitle.
pub const SUBTITLE: &str = "Listen to a fix first. Nothing changes until you apply it.";
/// The line under the rows.
pub const KEPT_NOTE: &str = "Every fix keeps a copy of your original part. Go back to it anytime (right-click the part).";
pub const LISTEN: &str = "▶ Listen";
pub const STOP: &str = "■ Stop";
pub const APPLY: &str = "Apply";
pub const CLOSE: &str = "Close";
/// The status bar's problems menu item that opens the list.
pub const MENU: &str = "Show what sounds different on the NES…";
/// The button that opens the checker's report (its details: the rules' IDs
/// and the NES file's counts).
pub const DETAILS: &str = "Details…";

/// The panel's title: "3 things sound different on the NES".
pub fn title(rows: usize) -> String {
    match rows {
        0 => "Nothing sounds different on the NES".into(),
        1 => "1 thing sounds different on the NES".into(),
        n => format!("{n} things sound different on the NES"),
    }
}

/// "Apply all 3".
pub fn apply_all_label(n: usize) -> String {
    format!("Apply all {n}")
}

impl Row {
    /// A choice's words on its radio button.
    pub fn label(&self, c: Choice) -> String {
        if self.key.1 == Kind::Hits {
            match c {
                Choice::KeepBottom => return "Keep the lower drum (the kick and snare before the hat)".into(),
                Choice::KeepTop => return "Keep the higher drum (the hat)".into(),
                _ => {}
            }
        }
        let many = self.count > 1;
        let (it, them) = ("it", "them");
        let obj = if many { them } else { it };
        match c {
            Choice::KeepTop => "Keep the top note".into(),
            Choice::KeepBottom => "Keep the bottom note".into(),
            Choice::Arpeggio if many => "Play them as fast arpeggios (the notes take turns)".into(),
            Choice::Arpeggio => "Play it as a fast arpeggio (the notes take turns)".into(),
            Choice::UpOctave | Choice::DownOctave => {
                let dir = if c == Choice::UpOctave { "up" } else { "down" };
                match self.octaves {
                    0 | 1 => format!("Move {obj} {dir} an octave"),
                    k => format!("Move {obj} {dir} {k} octaves"),
                }
            }
            Choice::LeaveOut => format!("Leave {obj} out"),
            Choice::OneVoice => "Play one voice".into(),
            Choice::ExactPitch => "Play the exact pitch".into(),
            Choice::ZeroDb => "Set it to 0 dB".into(),
            Choice::Middle => "Set it to the middle".into(),
        }
    }

    /// The status bar while Listen plays: "Listening to the fix: Harmony as
    /// fast arpeggios. Nothing has changed yet."
    pub fn listening(&self, c: Choice) -> String {
        let how = match c {
            Choice::KeepTop if self.key.1 == Kind::Hits => "keeping the higher drum".to_string(),
            Choice::KeepBottom if self.key.1 == Kind::Hits => "keeping the lower drum".to_string(),
            Choice::KeepTop => "keeping the top note".to_string(),
            Choice::KeepBottom => "keeping the bottom note".into(),
            Choice::Arpeggio => "as fast arpeggios".into(),
            Choice::UpOctave => self.moved("up"),
            Choice::DownOctave => self.moved("down"),
            Choice::LeaveOut => "without those notes".into(),
            Choice::OneVoice => "with one voice".into(),
            Choice::ExactPitch => "at the exact pitch".into(),
            Choice::ZeroDb => "at 0 dB".into(),
            Choice::Middle => "in the middle".into(),
        };
        format!("Listening to the fix: {} {how}. Nothing has changed yet.", self.part)
    }

    fn moved(&self, dir: &str) -> String {
        match self.octaves {
            0 | 1 => format!("an octave {dir}"),
            k => format!("{k} octaves {dir}"),
        }
    }

    /// The status bar after Apply: "Fixed: Melody, bar 3: kept the top
    /// note. Your original is kept (right-click the part)."
    pub fn applied(&self, c: Choice) -> String {
        let what = match c {
            Choice::KeepTop if self.key.1 == Kind::Hits => "kept the higher drum".to_string(),
            Choice::KeepBottom if self.key.1 == Kind::Hits => "kept the lower drum".to_string(),
            Choice::KeepTop => "kept the top note".to_string(),
            Choice::KeepBottom => "kept the bottom note".into(),
            Choice::Arpeggio => "played as fast arpeggios".into(),
            Choice::UpOctave => format!("moved {}", self.moved("up")),
            Choice::DownOctave => format!("moved {}", self.moved("down")),
            Choice::LeaveOut => "left out".into(),
            Choice::OneVoice => "plays one voice".into(),
            Choice::ExactPitch => "plays the exact pitch".into(),
            Choice::ZeroDb => "set to 0 dB".into(),
            Choice::Middle => "set to the middle".into(),
        };
        format!("Fixed: {}, {}: {what}. Your original is kept (right-click the part).", self.part, self.place)
    }

    /// A row with a single fix says it as a sentence (no lone radio button;
    /// d-2026-12-08-20): "The fix: play one voice."
    pub fn sentence(&self, c: Choice) -> String {
        let l = self.label(c);
        let mut ch = l.chars();
        let low = ch.next().map_or(String::new(), |f| f.to_lowercase().collect::<String>() + ch.as_str());
        format!("The fix: {low}.")
    }

    /// The choice in effect: `picked` if it is one of the row's, else the default.
    pub fn chosen(&self, picked: Option<Choice>) -> Option<Choice> {
        picked.filter(|c| self.choices.contains(c)).or_else(|| self.choices.first().copied())
    }

    /// Every word the row shows, in reading order (the state file and tests).
    pub fn words(&self) -> Vec<String> {
        let mut v = vec![self.part.clone(), self.place.clone(), self.says.clone()];
        match self.choices.as_slice() {
            [one] => v.push(self.sentence(*one)),
            many => v.extend(many.iter().map(|c| self.label(*c))),
        }
        v.push(self.why.clone());
        v.retain(|s| !s.is_empty());
        v
    }
}

// ───────────────────────────── Defaults by role ─────────────────────────────

/// The grey line: "Bass: the lowest note keeps the line" with the part's
/// role ("Chords" for a part with no role named as chords); a part with no
/// role gets the reason alone, as a sentence ("The top note is the one
/// heard most").
fn in_role_words(role: Option<Role>, named_chords: bool, why: &str) -> String {
    match role {
        Some(r) => format!("{}: {why}", r.name()),
        None if named_chords => format!("Chords: {why}"),
        None => {
            let mut c = why.chars();
            c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
        }
    }
}

/// A chord row's default and why, in the role's words (the owner's
/// defaults; d-2026-12-08-20: "Bass: the lowest note keeps the line").
pub fn chord_default(role: Option<Role>, name: &str) -> (Choice, String) {
    let named_chords = name.to_lowercase().contains("chord");
    let (c, why) = match role {
        Some(Role::Melody | Role::Lead2) => (Choice::KeepTop, "the top note carries the tune"),
        Some(Role::Bass) => (Choice::KeepBottom, "the lowest note keeps the line"),
        Some(Role::Harmony | Role::Pad) => (Choice::Arpeggio, "an arpeggio keeps every note"),
        _ if named_chords => (Choice::Arpeggio, "an arpeggio keeps every note"),
        _ => (Choice::KeepTop, "the top note is the one heard most"),
    };
    (c, in_role_words(role, named_chords, why))
}

/// A range row's why: moving keeps every note (the default over leaving
/// them out), in the role's words.
fn range_why(role: Option<Role>, name: &str, up: bool) -> String {
    let why = if up { "an octave up keeps every note" } else { "an octave down keeps every note" };
    in_role_words(role, name.to_lowercase().contains("chord"), why)
}

/// A beat's choices and why: the noise voice plays one drum at a time, and
/// NES drum writing keeps the kick or snare over the hat on a shared step.
/// The kits' zones run kick, snare, hat, cymbal from the lowest row up, and
/// a lower noise row is a deeper sound, so the lower drum is kept.
fn hits_choices(role: Option<Role>, name: &str) -> (Vec<Choice>, String) {
    (vec![Choice::KeepBottom, Choice::KeepTop], in_role_words(role, name.to_lowercase().contains("chord"), "the kick and snare keep the beat"))
}

fn chord_choices(role: Option<Role>, name: &str) -> (Vec<Choice>, String) {
    let (d, why) = chord_default(role, name);
    let mut v = vec![d];
    v.extend([Choice::KeepTop, Choice::KeepBottom, Choice::Arpeggio].into_iter().filter(|c| *c != d));
    (v, why)
}

// ───────────────────────────── The rows ─────────────────────────────

fn osc_of(v: VoiceKind) -> Option<Osc> {
    match v {
        VoiceKind::Pulse => Some(Osc::Pulse),
        VoiceKind::Triangle => Some(Osc::Triangle),
        VoiceKind::Vrc6Pulse => Some(Osc::Vrc6Pulse),
        VoiceKind::Saw => Some(Osc::Saw),
        VoiceKind::Noise | VoiceKind::Dpcm => None,
    }
}

/// The voice's name in a sentence ("the triangle").
fn voice_word(v: VoiceKind) -> &'static str {
    match v {
        VoiceKind::Pulse => "pulse",
        VoiceKind::Triangle => "triangle",
        VoiceKind::Noise => "noise",
        VoiceKind::Dpcm => "samples",
        VoiceKind::Vrc6Pulse => "extra pulse",
        VoiceKind::Saw => "saw",
    }
}

/// "1,204".
fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// The number before " bytes over" in a checker message.
fn bytes_over(msg: &str) -> Option<u64> {
    let head = msg.strip_suffix(" bytes over.")?;
    head.rsplit(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

/// A checker message without its leading part name ("\"Bass\": …").
fn own_words(msg: &str) -> String {
    let s = match msg.strip_prefix('"').and_then(|r| r.split_once("\": ")) {
        Some((_, rest)) => rest,
        None => msg,
    };
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

fn bar_of(t: u32) -> u32 {
    t / TICKS_PER_BAR + 1
}

/// The fix list's rows, in the checker's order (by part, then kind).
pub fn rows(a: &Arrangement, c: &Checked) -> Vec<Row> {
    let mut out: Vec<Row> = Vec::new();
    for f in c.report.findings.iter().filter(|f| f.severity == Severity::Mark) {
        let lane = checker::adapter::track_of(f.place).filter(|&i| i < a.lanes.len());
        let note = match f.place {
            Place::Note { track, note } => c.notes.get(track).and_then(|v| v.get(note)).copied(),
            _ => None,
        };
        let pitch = note.and_then(|(clip, nid)| a.clip(clip).and_then(|cl| cl.notes.iter().find(|n| n.id == nid)).map(|n| n.pitch));
        let l = lane.map(|i| &a.lanes[i]);
        let kind = match (f.rule, f.place) {
            (Rule::N01, Place::Note { .. }) if l.is_some_and(|l| l.voice == VoiceKind::Noise) => Kind::Hits,
            (Rule::N01, Place::Note { .. }) => Kind::Chord,
            (Rule::N01, _) => Kind::ChordEffect,
            (Rule::N02 | Rule::N03 | Rule::N05, Place::Note { .. }) => {
                let lo = l.and_then(|l| osc_of(l.voice)).map_or(0, checker::lowest_note);
                if pitch.is_some_and(|p| p < lo) {
                    Kind::TooLow
                } else {
                    Kind::TooHigh
                }
            }
            (Rule::N08, Place::Note { .. }) => Kind::NoSample,
            (Rule::K06, _) => match l {
                Some(l) if l.unison.voices > 1 || l.unison.detune > 0 => Kind::Wide,
                Some(_) if !f.message.contains("Drift") => Kind::Wide,
                _ => Kind::Drift,
            },
            (Rule::K08, _) if f.message.contains("fader") => Kind::Fader,
            (Rule::K08, _) => Kind::Pan,
            (Rule::C01 | Rule::C02, _) => Kind::NoVoice,
            (Rule::C03, _) => Kind::StudioOnly,
            (Rule::S01 | Rule::S02, _) => Kind::TooBig,
            (Rule::S03, _) => Kind::TooBusy,
            (Rule::D02 | Rule::D03, _) => Kind::Sample,
            (r, _) => Kind::Other(r),
        };
        let key = (l.map_or(PROJECT, |l| l.id), kind);
        let at = match out.iter().position(|r| r.key == key) {
            Some(i) => i,
            None => {
                out.push(new_row(a, key, lane, f));
                out.len() - 1
            }
        };
        if let Some(n) = note {
            if !out[at].notes.contains(&n) {
                out[at].notes.push(n);
            }
        }
    }
    for r in &mut out {
        finish(a, r);
    }
    out
}

fn new_row(a: &Arrangement, key: Key, lane: Option<usize>, f: &checker::Finding) -> Row {
    let l = lane.map(|i| &a.lanes[i]);
    let part = match (l, key.1) {
        (Some(l), _) => l.name.clone(),
        (None, Kind::Sample) => "Samples".into(),
        (None, _) => "The song".into(),
    };
    let mut r = Row { key, lane, part, place: String::new(), says: String::new(), choices: Vec::new(), why: String::new(), notes: Vec::new(), count: 0, octaves: 1, span: (0, TICKS_PER_BAR) };
    // The words that don't depend on the notes.
    r.says = match key.1 {
        Kind::ChordEffect => "The Chord effect makes chords. The NES plays one note at a time on a part.".into(),
        Kind::Wide => {
            let n = l.map_or(2, |l| l.unison.voices.max(2));
            r.choices = vec![Choice::OneVoice];
            format!("A wide sound ({n} voices per note). The NES plays one voice.")
        }
        Kind::Drift => {
            r.choices = vec![Choice::ExactPitch];
            "A drifting pitch. The NES plays every note at its exact pitch.".into()
        }
        Kind::Fader => match l.map(|l| l.vol_db) {
            Some(db) if db != 0.0 => {
                r.choices = vec![Choice::ZeroDb];
                let how = if db < 0.0 { "down" } else { "up" };
                format!("Turned {how} to {}: the NES plays this voice at its own level.", db_text(db))
            }
            _ => "The level moves (automation): the NES plays this voice at its own level.".into(),
        },
        Kind::Pan => match l.map(|l| l.pan) {
            Some(p) if p != 0 => {
                r.choices = vec![Choice::Middle];
                format!("Panned {}: the NES plays in the middle.", if p < 0 { "left" } else { "right" })
            }
            _ => "The pan moves (automation): the NES plays in the middle.".into(),
        },
        Kind::NoVoice => "No free voice: the NES leaves this part out.".into(),
        Kind::StudioOnly => "Studio only: the NES leaves this part out.".into(),
        Kind::TooBig => match bytes_over(&f.message) {
            Some(n) => format!("Too big for an NES file: {} bytes over.", thousands(n)),
            None => "Too big for an NES file.".into(),
        },
        Kind::Sample if f.rule == Rule::D03 => match bytes_over(&f.message) {
            Some(n) => format!("The samples don't fit the NES's sample memory: {} bytes over.", thousands(n)),
            None => "The samples don't fit the NES's sample memory.".into(),
        },
        Kind::Sample => "This sample is too long for the NES's sample memory.".into(),
        Kind::TooBusy => TOO_BUSY.into(),
        Kind::Other(_) => own_words(&f.message),
        // Said once the notes are known.
        Kind::Chord | Kind::Hits | Kind::TooLow | Kind::TooHigh | Kind::NoSample => String::new(),
    };
    r.place = match key.1 {
        Kind::Wide | Kind::Drift => "the sound".into(),
        Kind::Fader => "the level".into(),
        Kind::Pan => "the pan".into(),
        Kind::ChordEffect => "the Chord effect".into(),
        _ if lane.is_some() => "the whole part".into(),
        _ => String::new(),
    };
    r
}

/// "−6 dB" (a true minus), "+3 dB".
fn db_text(db: f32) -> String {
    let v = (db * 10.0).round() / 10.0;
    let s = if v.fract() == 0.0 { format!("{}", v.abs() as i32) } else { format!("{:.1}", v.abs()) };
    if v < 0.0 {
        format!("\u{2212}{s} dB")
    } else {
        format!("+{s} dB")
    }
}

/// The notes of `clips` on the song's timeline: (abs start, abs end, pitch, clip, id).
fn abs_notes(a: &Arrangement, clips: &[u32]) -> Vec<(u32, u32, u8, u32, u32)> {
    let mut v = Vec::new();
    for &id in clips {
        if let Some(c) = a.clip(id) {
            for n in c.audible_notes() {
                let end = n.start + n.len.min(c.len_ticks - n.start);
                v.push((c.start_ticks + n.start, c.start_ticks + end, n.pitch, id, n.id));
            }
        }
    }
    v.sort_unstable();
    v
}

fn clips_of(notes: &[(u32, u32)]) -> Vec<u32> {
    let mut v: Vec<u32> = notes.iter().map(|n| n.0).collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// The chords of a chord row: each group of notes that overlap one another
/// (in one clip) with a marked note in it: (start, end, how many notes).
fn chords(a: &Arrangement, marked: &[(u32, u32)]) -> Vec<(u32, u32, usize)> {
    let mut out = Vec::new();
    for clip in clips_of(marked) {
        let ns = abs_notes(a, &[clip]);
        let mut i = 0;
        while i < ns.len() {
            let (start, mut end) = (ns[i].0, ns[i].1);
            let mut j = i + 1;
            let mut hit = marked.contains(&(ns[i].3, ns[i].4));
            while j < ns.len() && ns[j].0 < end {
                end = end.max(ns[j].1);
                hit |= marked.contains(&(ns[j].3, ns[j].4));
                j += 1;
            }
            if j - i > 1 && hit {
                out.push((start, end, j - i));
            }
            i = j;
        }
    }
    out.sort_unstable();
    out
}

fn bars_text(n: usize, many: &str, first: u32, last: u32) -> String {
    let (b0, b1) = (bar_of(first), bar_of(last));
    match (n, b0 == b1) {
        (0 | 1, _) => format!("bar {b0}"),
        (_, true) => format!("{n} {many}, bar {b0}"),
        (_, false) => format!("{n} {many}, bars {b0} to {b1}"),
    }
}

/// Whole bars around [start, end).
fn bars_span(start: u32, end: u32) -> (u32, u32) {
    let s = start / TICKS_PER_BAR * TICKS_PER_BAR;
    let e = end.max(start + 1).div_ceil(TICKS_PER_BAR) * TICKS_PER_BAR;
    (s, e)
}

fn finish(a: &Arrangement, r: &mut Row) {
    let l = r.lane.map(|i| &a.lanes[i]);
    match r.key.1 {
        Kind::Chord => {
            let ch = chords(a, &r.notes);
            r.count = ch.len().max(1);
            let biggest = ch.iter().map(|c| c.2).max().unwrap_or(2);
            r.says = if ch.len() <= 1 { format!("A chord of {biggest} notes. The NES plays one note at a time on a part.") } else { "Chords. The NES plays one note at a time on a part.".into() };
            let (first, last) = (ch.first().map_or(0, |c| c.0), ch.last().map_or(0, |c| c.0));
            r.place = bars_text(ch.len(), "chords", first, last);
            r.span = bars_span(first, ch.iter().map(|c| c.1).max().unwrap_or(first));
            let (choices, why) = chord_choices(l.and_then(|l| l.role), l.map_or("", |l| &l.name));
            r.choices = choices;
            r.why = why;
        }
        Kind::Hits => {
            // One thing for the part, however many steps have two hits.
            let ch = chords(a, &r.notes);
            r.count = 1;
            r.says = "Hits at the same time, like a kick and a hat: the NES plays one drum at a time.".into();
            let (first, last) = (ch.first().map_or(0, |c| c.0), ch.last().map_or(0, |c| c.0));
            let (b0, b1) = (bar_of(first), bar_of(last));
            r.place = if b0 == b1 { format!("the beat, bar {b0}") } else { format!("the beat, bars {b0} to {b1}") };
            r.span = bars_span(first, ch.iter().map(|c| c.1).max().unwrap_or(first));
            let (choices, why) = hits_choices(l.and_then(|l| l.role), l.map_or("", |l| &l.name));
            r.choices = choices;
            r.why = why;
        }
        Kind::TooLow | Kind::TooHigh | Kind::NoSample => {
            let ns: Vec<_> = abs_notes(a, &clips_of(&r.notes)).into_iter().filter(|n| r.notes.contains(&(n.3, n.4))).collect();
            r.count = ns.len().max(1);
            let (first, last) = (ns.first().map_or(0, |n| n.0), ns.last().map_or(0, |n| n.0));
            r.place = bars_text(ns.len(), "notes", first, last);
            r.span = bars_span(first, ns.iter().map(|n| n.1).max().unwrap_or(first));
            let voice = l.map_or(VoiceKind::Pulse, |l| l.voice);
            let osc = osc_of(voice);
            if r.key.1 == Kind::NoSample {
                r.says = "A drum note with no sample: the NES plays nothing for it.".into();
                r.choices = vec![Choice::LeaveOut];
            } else if r.key.1 == Kind::TooLow {
                let lo = osc.map_or(0, checker::lowest_note);
                r.says = format!("Too low for the {}: the NES can't play below {}.", voice_word(voice), crate::notes::note_name(lo));
                let worst = ns.iter().map(|n| n.2).min().unwrap_or(lo);
                r.octaves = (lo.saturating_sub(worst)).div_ceil(12).max(1);
                r.choices = vec![Choice::UpOctave, Choice::LeaveOut];
                r.why = range_why(l.and_then(|l| l.role), l.map_or("", |l| &l.name), true);
            } else {
                let hi = osc.map_or(127, checker::highest_note);
                r.says = format!("Too high for the {}: the NES can't play above {}.", voice_word(voice), crate::notes::note_name(hi));
                let worst = ns.iter().map(|n| n.2).max().unwrap_or(hi);
                r.octaves = (worst.saturating_sub(hi)).div_ceil(12).max(1);
                r.choices = vec![Choice::DownOctave, Choice::LeaveOut];
                r.why = range_why(l.and_then(|l| l.role), l.map_or("", |l| &l.name), false);
            }
        }
        _ => {
            r.count = 1;
            // The part's clips, in whole bars.
            if let Some(i) = r.lane {
                let mine = a.clips.iter().filter(|c| c.lane == i);
                let s = mine.clone().map(|c| c.start_ticks).min();
                let e = mine.map(|c| c.end_ticks()).max();
                if let (Some(s), Some(e)) = (s, e) {
                    r.span = bars_span(s, e);
                }
            }
        }
    }
}

// ───────────────────────────── Applying ─────────────────────────────

/// Spans of a clip's notes, sorted by start.
fn spans(notes: &[Note]) -> Vec<Span> {
    let mut v: Vec<Span> = notes.iter().map(|n| (n.start, n.start + n.len, n.pitch, 0)).collect();
    v.sort_by_key(|s| (s.0, s.2));
    v
}

/// Notes from spans, each taking what it can from the note it came from
/// (its volume and effects; its id for the first piece).
fn from_spans(old: &[Note], out: &[Span], next_id: &mut u32) -> Vec<Note> {
    let mut used: Vec<u32> = Vec::new();
    let mut v = Vec::with_capacity(out.len());
    for s in out {
        let src = old.iter().find(|n| n.pitch == s.2 && n.start <= s.0 && s.0 < n.start + n.len.max(1));
        let Some(src) = src else { continue };
        let id = if used.contains(&src.id) {
            let id = *next_id;
            *next_id += 1;
            id
        } else {
            used.push(src.id);
            src.id
        };
        v.push(Note { id, start: s.0, len: s.1 - s.0, pitch: s.2, volume: src.volume, fx: src.fx });
    }
    v.sort_by_key(|n| (n.start, n.pitch));
    v
}

/// What `apply` records for the part's grey line, where the file has words
/// for it (SN5's: "moved into range", "left out"); `None` otherwise.
fn fixed_of(c: Choice) -> Option<Fit> {
    match c {
        Choice::UpOctave | Choice::DownOctave => Some(Fit::FoldOctaves),
        Choice::LeaveOut => Some(Fit::RemoveNote),
        _ => None,
    }
}

/// Keeps track `lane`'s original before a fix (spec §4, SN5's rule): once
/// per part, each clip before its first fix, the settings at the first fix.
fn keep(a: &mut Arrangement, lane: usize, clips: &[u32], fixed: Option<Fixed>) {
    let kept: Vec<KeptClip> = clips.iter().filter_map(|&id| a.clip(id).filter(|c| c.lane == lane).map(|c| KeptClip { clip: id, notes: c.notes.clone() })).collect();
    let Some(l) = a.lanes.get_mut(lane) else { return };
    let mut o = match &l.original {
        Some(k) => (*k.0).clone(),
        None => Original { clips: Vec::new(), settings: KeptSettings::of(l), fixed: Vec::new() },
    };
    for k in kept {
        if let Err(at) = o.clips.binary_search_by_key(&k.clip, |c| c.clip) {
            o.clips.insert(at, k);
        }
    }
    if let Some(f) = fixed {
        match o.fixed.iter_mut().find(|g| g.fit == f.fit && g.bar == f.bar) {
            Some(g) => g.notes += f.notes,
            None => o.fixed.push(f),
        }
    }
    l.original = Some(Kept(Arc::new(o)));
}

/// The fix itself, without keeping the original (Listen plays this on a copy).
fn change(a: &mut Arrangement, r: &Row, c: Choice, bpm: f32) -> bool {
    let Some(lane) = r.lane else { return false };
    match c {
        Choice::KeepTop | Choice::KeepBottom | Choice::Arpeggio => {
            let step = ticks_per_frame(bpm);
            let mut done = false;
            for id in clips_of(&r.notes) {
                let Some(cl) = a.clip_mut(id) else { continue };
                let s = spans(&cl.notes);
                let out = match c {
                    Choice::Arpeggio => arpeggiate(&s, step),
                    _ => reduce(&s, c == Choice::KeepBottom),
                };
                let mut next = cl.next_note_id;
                cl.notes = from_spans(&cl.notes, &out, &mut next);
                cl.next_note_id = next;
                done = true;
            }
            done
        }
        Choice::UpOctave | Choice::DownOctave | Choice::LeaveOut => {
            let chan = a.channel_of(TrackIx(lane)).unwrap_or(Chan(0));
            let mut done = false;
            for id in clips_of(&r.notes) {
                let Some(cl) = a.clip_mut(id) else { continue };
                let mine = |n: &Note| r.notes.contains(&(id, n.id));
                if c == Choice::LeaveOut {
                    let before = cl.notes.len();
                    cl.notes.retain(|n| !mine(n));
                    done |= cl.notes.len() != before;
                } else {
                    for n in cl.notes.iter_mut().filter(|n| mine(n)) {
                        n.pitch = crate::track_ui::fold_into_range(chan, n.pitch);
                        done = true;
                    }
                }
            }
            done
        }
        Choice::OneVoice | Choice::ExactPitch => {
            let u = &mut a.lanes[lane].unison;
            let want = if c == Choice::OneVoice { Unison::default() } else { Unison { drift: 0, ..*u } };
            let done = *u != want;
            *u = want;
            done
        }
        Choice::ZeroDb => {
            let l = &mut a.lanes[lane];
            let done = l.vol_db != 0.0;
            l.vol_db = 0.0;
            done
        }
        Choice::Middle => {
            let l = &mut a.lanes[lane];
            let done = l.pan != 0;
            l.pan = 0;
            done
        }
    }
}

/// Applies row `r`'s fix `c` and keeps the part's original first. One call
/// is one undo step for the caller. Returns whether anything changed.
pub fn apply(a: &mut Arrangement, r: &Row, c: Choice, bpm: f32) -> bool {
    let Some(lane) = r.lane else { return false };
    if !r.choices.contains(&c) {
        return false;
    }
    let first_bar = bar_of(r.span.0);
    let fixed = fixed_of(c).map(|fit| Fixed { fit, notes: r.notes.len() as u32, bar: first_bar });
    // Keep a copy to check: a fix that changes nothing keeps nothing.
    let mut b = a.clone();
    if !change(&mut b, r, c, bpm) {
        return false;
    }
    keep(a, lane, &clips_of(&r.notes), fixed);
    change(a, r, c, bpm)
}

/// Applies every row that has a choice, each with `pick(row)` (its choice
/// in the panel, else the default). Notes are moved or left out before
/// chords are reduced, so each row still finds its notes. Returns how many
/// rows changed something. One call is one undo step for the caller.
pub fn apply_all(a: &mut Arrangement, rows: &[Row], pick: &dyn Fn(&Row) -> Option<Choice>, bpm: f32) -> usize {
    let order = |r: &Row| match r.key.1 {
        Kind::TooLow | Kind::TooHigh | Kind::NoSample => 0,
        Kind::Chord | Kind::Hits => 1,
        _ => 2,
    };
    let mut list: Vec<&Row> = rows.iter().filter(|r| !r.choices.is_empty()).collect();
    list.sort_by_key(|r| order(r));
    let mut n = 0;
    for r in list {
        if let Some(c) = r.chosen(pick(r)) {
            if apply(a, r, c, bpm) {
                n += 1;
            }
        }
    }
    n
}

/// The song as Listen plays it: a copy with row `r`'s fix `c` (the song
/// itself is never changed).
pub fn preview(a: &Arrangement, r: &Row, c: Choice, bpm: f32) -> Arrangement {
    let mut b = a.clone();
    change(&mut b, r, c, bpm);
    b
}

/// How many rows Apply all applies.
pub fn appliable(rows: &[Row]) -> usize {
    rows.iter().filter(|r| !r.choices.is_empty()).count()
}

/// Every word the open list shows and its buttons, in reading order: what
/// the panel draws (`views::fix_list`) and the state file lists. `playing`:
/// the row whose Listen reads Stop.
pub fn face(rows: &[Row], playing: Option<Key>) -> (Vec<String>, Vec<String>) {
    let mut lines = vec![title(rows.len()), SUBTITLE.to_string()];
    let mut buttons = Vec::new();
    for r in rows {
        lines.extend(r.words());
        if !r.choices.is_empty() {
            buttons.push(if playing == Some(r.key) { STOP } else { LISTEN }.to_string());
            buttons.push(APPLY.to_string());
        }
    }
    lines.push(KEPT_NOTE.to_string());
    let n = appliable(rows);
    if n > 0 {
        buttons.push(apply_all_label(n));
    }
    buttons.push(DETAILS.to_string());
    buttons.push(CLOSE.to_string());
    (lines, buttons)
}
