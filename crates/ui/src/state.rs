//! The arrangement model: lanes, clips (with their notes), selection and view.
//! Notes and their editing operations live in `notes.rs`.

use crate::ids::{Chan, TrackIx};
use crate::instruments::{default_instruments, LaneInstrument};
use crate::notes::{self, Note};
use crate::theme::tokens::{self, Rgba};
use engine::ParamId;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// The meter map: the song's time signature and its changes (MT1, batch 5
/// spec §1). Declared here, not in `lib.rs`, so the map lives with the model
/// it counts.
#[path = "meter.rs"]
pub mod meter;
pub use meter::{MeterMap, Sig};

/// Ticks per quarter note. All timing and snapping is done in ticks.
pub const PPQ: u32 = 960;
/// 4/4 time: a bar of a song with no time signature changes (format 15 and
/// the meter map count every other song: [`meter`]).
pub const BEATS_PER_BAR: u32 = 4;
pub const TICKS_PER_BAR: u32 = PPQ * BEATS_PER_BAR;
/// The longest song: 9999 bars. Files and imports are checked against it, so
/// tick arithmetic (start + length, ids + 1) can never overflow.
pub const MAX_SONG_BARS: u32 = 9999;
pub const MAX_SONG_TICKS: u32 = MAX_SONG_BARS * TICKS_PER_BAR;
/// Largest clip / note id a file may use (leaves room to count up).
pub const MAX_ID: u32 = 1 << 30;
/// Minimum clip length when resizing.
pub const MIN_CLIP_TICKS: u32 = PPQ / 4;

/// A clip's revision stamp: a process-wide counter, set fresh every time the
/// clip is changed (`Arrangement::clip_mut`, `Clip::new`, splits). `(id, rev)`
/// identifies a clip's content without hashing its notes, and is never reused
/// (unlike an `Arc` address). Not part of the content: equal clips compare
/// equal whatever their stamps.
#[derive(Clone, Copy, Debug)]
pub struct Rev(pub u64);

impl Rev {
    pub fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Rev(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

impl Default for Rev {
    fn default() -> Self {
        Self::next()
    }
}

impl PartialEq for Rev {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub id: u32,
    pub lane: usize,
    pub start_ticks: u32,
    pub len_ticks: u32,
    pub name: String,
    /// Sorted by start, never overlapping (the monophonic rule, `notes.rs`).
    /// Times are relative to the clip start. Notes past the clip end are kept
    /// (a clip can be lengthened again) but not played or drawn.
    pub notes: Vec<Note>,
    /// Next note id in this clip (ids are per clip).
    pub next_note_id: u32,
    /// The clip's own instrument (an id in the project's table); `None`:
    /// its lane's default. Copies of a clip share it (by reference).
    pub instrument: Option<crate::instruments::InstId>,
    /// The clip's own colour (A18 Colour ▸); `None`: its track's.
    pub color: Option<Rgba>,
    /// The clip's own scale (batch 5 spec §3.1, format 15); `None`: it
    /// follows the song's ([`Arrangement::scale_of`]). Never changes a note.
    pub scale: Option<crate::scales::Key>,
    pub rev: Rev,
}

impl Clip {
    pub fn new(id: u32, lane: usize, start_ticks: u32, len_ticks: u32, name: String, notes: Vec<Note>) -> Self {
        let next_note_id = notes.iter().map(|n| n.id.saturating_add(1)).max().unwrap_or(1);
        Self { id, lane, start_ticks, len_ticks, name, notes, next_note_id, instrument: None, color: None, scale: None, rev: Rev::next() }
    }

    pub fn end_ticks(&self) -> u32 {
        self.start_ticks.saturating_add(self.len_ticks)
    }

    /// The notes that sound: those starting inside the clip (cut at its end
    /// by the snapshot builder).
    pub fn audible_notes(&self) -> impl Iterator<Item = &Note> {
        let len = self.len_ticks;
        self.notes.iter().filter(move |n| n.start < len)
    }
}

/// The channel controls a track keeps (the driver's lane row: Duty,
/// Volume, Envelope… whichever its voice type has).
pub type TrackParams = [i8; chip::driver::ParamId::ALL.len()];

/// A track (Batch 4a: **a track is an instrument** of one voice type). A
/// *studio* track (`channel: None`) plays through its own pool of voices; a
/// track on a channel of the project's hardware target plays through the
/// full chip emulator (`tracks.rs`). Until the checker UI (T45) the app still
/// calls a track on a channel *locked*.
#[derive(Clone, Debug, PartialEq)]
pub struct Lane {
    /// Stable id (never reused in a project): the engine's studio rack, the
    /// mute/solo sets and the file refer to it.
    pub id: u32,
    /// The voice type (Pulse, Triangle, Noise, DPCM, VRC6 Pulse, Saw).
    pub voice: chip::voice::VoiceKind,
    /// The console channel the track plays on (0..`target::CHANNELS`,
    /// `chip::driver::LANE_*`; format 12, the lock before); `None`: a studio
    /// track.
    pub channel: Option<usize>,
    /// The Voices setting: most voices at once (0 = unlimited; studio tracks).
    pub voices: u16,
    /// The channel controls (the inspector's dials).
    pub params: TrackParams,
    /// The track's name: the hardware channel's by default, renamable
    /// (Cmd+R, T2; saved from format v4).
    pub name: String,
    pub short: &'static str,
    /// The track's colour (T3 Colour ▸; saved from format v4).
    pub color: Rgba,
    /// The row's height in logical px without its 1 px hairline:
    /// `ROW_H_MIN`..=`ROW_H_MAX` in `ROW_H_STEP`s, `ROW_H_DEFAULT` when new
    /// (polish 2 §4; format v6).
    pub height: f32,
    /// The height the row had before a short window's fit shrank it to
    /// `height` (MS11, [`Arrangement::fit_short`]): view state, never saved
    /// (the file and the undo history keep this height). `None`: not fitted.
    pub fit_from: Option<f32>,
    /// Pan, −`PAN_MAX` (left) … 0 (centre) … +`PAN_MAX` (right). Saved and
    /// editable (format v6); heard on studio tracks (Batch 4b, the pan law).
    pub pan: i8,
    /// The track volume in dB, −inf … +`VOL_DB_MAX`: a gain after the chip
    /// (polish 2 §3; format v6). 0 dB = unity.
    pub vol_db: f32,
    /// Unison, Detune and Drift (Batch 4b §5; format v8): studio tracks only
    /// (a locked track ignores and hides them).
    pub unison: Unison,
    /// The part's role (Studio | NES spec §3; format 13); `None`: none was
    /// given (every track of an older file).
    pub role: Option<crate::parts::Role>,
    /// The part as it was written, kept by its first fix (spec §4; format
    /// 13): part of the document, so undo covers it.
    pub original: Option<crate::parts::Kept>,
    /// A part with no voice type (a "Just music" part; format 13, the owner
    /// d-2026-12-07c-12). `voice` is then only the sound it plays with in
    /// the editor; it is never on a channel (Studio only) and the checker
    /// never marks it.
    pub voiceless: bool,
    /// The track's devices around its instrument: MIDI effects before it,
    /// audio effects after it (DC1; format 14). Part of the document.
    pub devices: crate::devices::Chain,
}

/// A studio track's unison voices per note (1–4), their detune spread
/// (0–50 cents) and per-voice drift (0–10 cents). The default is one voice,
/// no detune, no drift: exactly the sound from before Batch 4b.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unison {
    pub voices: u8,
    pub detune: u8,
    pub drift: u8,
}

impl Default for Unison {
    fn default() -> Self {
        Self { voices: 1, detune: 0, drift: 0 }
    }
}

impl Unison {
    /// Clamped to the engine's ranges.
    pub fn clamped(self) -> Self {
        Self {
            voices: self.voices.clamp(1, engine::studio::UNISON_MAX),
            detune: self.detune.min(engine::studio::DETUNE_MAX),
            drift: self.drift.min(engine::studio::DRIFT_MAX),
        }
    }
}

impl Lane {
    /// A track locked to console channel `chan` (the legacy layout's lanes).
    pub fn new(name: &str, short: &'static str, color: Rgba) -> Self {
        let chan = CHANNEL_SHORT.iter().position(|s| *s == short).unwrap_or(0);
        Self {
            id: chan as u32 + 1,
            voice: chip::voice::VoiceKind::of_lane(chan),
            channel: Some(chan),
            voices: 0,
            params: engine::Params::default().values[chan],
            name: name.into(),
            short,
            color,
            height: ROW_H_DEFAULT,
            fit_from: None,
            pan: 0,
            vol_db: 0.0,
            unison: Unison::default(),
            role: None,
            original: None,
            voiceless: false,
            devices: crate::devices::Chain::default(),
        }
    }

    /// A new studio track of `voice` (Insert Track).
    pub fn studio(id: u32, voice: chip::voice::VoiceKind, name: String, color: Rgba) -> Self {
        Self {
            id,
            voice,
            channel: None,
            voices: 0,
            params: engine::Params::default().values[voice.lane()],
            name,
            short: crate::tracks::kind_short(voice),
            color,
            height: ROW_H_DEFAULT,
            fit_from: None,
            pan: 0,
            vol_db: 0.0,
            unison: Unison::default(),
            role: None,
            original: None,
            voiceless: false,
            devices: crate::devices::Chain::default(),
        }
    }

    /// The part's voice type; `None`: a part with none (Studio only).
    pub fn voice_type(&self) -> Option<chip::voice::VoiceKind> {
        (!self.voiceless).then_some(self.voice)
    }

    /// The console lane whose controls and register layout this track uses:
    /// its channel when locked, else its type's first channel. The dials,
    /// `ParamId::for_lane` and `range` take this.
    pub fn layout_chan(&self) -> Chan {
        Chan(self.channel.unwrap_or(self.voice.lane()))
    }

    /// `layout_chan()` as a plain number, for the boundary where the file and
    /// the chip crate take one.
    pub fn chan(&self) -> usize {
        self.layout_chan().0
    }

    pub fn locked(&self) -> bool {
        self.channel.is_some()
    }

    /// The studio feature the track has, if any (phase A spec §2, the rules
    /// marked S that the model holds): Unison above one voice or Drift
    /// (K-06; Drift only where the voice has it, `params::has_drift`), pan off
    /// centre (K-08). A track with a channel and a studio
    /// feature plays as a studio track until the feature is gone.
    ///
    /// Overlapping notes (N-01) are marked but don't move the track: a
    /// locked track always played them by the last-note rule, and moving
    /// it would change how old projects sound (spec §4; R6-DD).
    pub fn studio_feature(&self) -> Option<&'static str> {
        if self.unison.voices > 1 {
            Some("Unison")
        } else if self.unison.drift > 0 && crate::params::has_drift(self.voice) {
            Some("Drift")
        } else if self.pan != 0 {
            Some("pan off center")
        } else {
            None
        }
    }

    /// Where the track plays under target `t` (spec §2): the console channel
    /// it has, unless `t` lacks that channel (C-01) or the track has a studio
    /// feature; `None`: it plays as a studio track (its own voices, fader, pan
    /// and unison), exactly as the same track with no channel. It keeps its
    /// channel either way, and is never silenced or dimmed for it (the owner's
    /// decision of 2026-12-04; VISION.md: nothing is dimmed for being "not
    /// hardware"). By the track's own fields only: its automation can make it
    /// a studio track too, so where it plays is [`Arrangement::console`].
    pub fn console_by_fields(&self, t: Target) -> Option<usize> {
        self.channel.filter(|&c| t.has_channel(c) && self.studio_feature().is_none())
    }

    /// The row's pitch: its height plus the hairline under it.
    pub fn pitch(&self) -> f32 {
        self.height + ROW_HAIRLINE
    }

    /// The height the person gave the row (or the file had): the shown
    /// height unless a short window's fit shrank it (MS11).
    pub fn chosen_h(&self) -> f32 {
        self.fit_from.unwrap_or(self.height)
    }

    /// The shown height and `fit_from` a short window's `cap` gives this
    /// row (MS11, [`Arrangement::fit_short`]).
    fn short_fit(&self, cap: Option<f32>, kept: &[u32]) -> (f32, Option<f32>) {
        let chosen = self.chosen_h();
        match cap {
            Some(c) if chosen > c && !kept.contains(&self.id) => (c, Some(chosen)),
            _ => (chosen, None),
        }
    }

    /// `self` (a lane as saved, not fitted) is `l` at its chosen height
    /// (MS11): a short window's fit is no change to the document. A copy
    /// only for a fitted lane.
    pub fn same_chosen(&self, l: &Lane) -> bool {
        if l.fit_from.is_none() {
            self == l
        } else {
            *self == l.unfitted()
        }
    }

    /// This lane as saved and kept in the undo history: at its chosen height,
    /// not fitted (MS11).
    pub fn unfitted(&self) -> Lane {
        Lane { height: self.chosen_h(), fit_from: None, ..self.clone() }
    }
}

/// Row heights (logical px, without the hairline), in 4 px steps (polish 2
/// §4): 72 is a new track's height and the one a file leaves out; rows
/// shrink to 24, a name strip (BA16: H fits every track, as Live's Optimize
/// Arrangement Height does; the header hides what doesn't fit,
/// `header_layout::row::parts`), and grow to 300.
pub const ROW_H_DEFAULT: f32 = 72.0;
pub const ROW_H_MIN: f32 = 24.0;
pub const ROW_H_MAX: f32 = 300.0;
pub const ROW_H_STEP: f32 = 4.0;
/// The hairline under each row.
pub const ROW_HAIRLINE: f32 = 1.0;

/// A height clamped to the range, on its 4 px steps.
pub fn clamp_row_h(h: f32) -> f32 {
    ((h / ROW_H_STEP).round() * ROW_H_STEP).clamp(ROW_H_MIN, ROW_H_MAX)
}

/// The row height (a whole step) that lets `n` rows, each with its hairline,
/// fit `space` logical px; never under `ROW_H_MIN` nor over `ROW_H_MAX`.
pub fn fit_row_h(space: f32, n: usize) -> f32 {
    let h = space / n.max(1) as f32 - ROW_HAIRLINE;
    ((h / ROW_H_STEP).floor() * ROW_H_STEP).clamp(ROW_H_MIN, ROW_H_MAX)
}

/// The volume fader's scale (polish 2 §3): position `(dB + 48) / 54`,
/// −inf at the bottom, +6 dB of headroom at the top.
pub const VOL_DB_MAX: f32 = 6.0;
pub const VOL_DB_FLOOR: f32 = -48.0;
/// Typed values are clamped to this at the bottom (−inf is typed as "-inf").
pub const VOL_DB_MIN_TYPED: f32 = -70.0;
/// Pan range: 50L … C … 50R.
pub const PAN_MAX: i8 = 50;

/// A dB value's fader position 0..1.
pub fn db_to_pos(db: f32) -> f32 {
    if db == f32::NEG_INFINITY {
        return 0.0;
    }
    ((db - VOL_DB_FLOOR) / (VOL_DB_MAX - VOL_DB_FLOOR)).clamp(0.0, 1.0)
}

/// A fader position's dB value: the very bottom is −inf.
pub fn pos_to_db(pos: f32) -> f32 {
    if pos <= 0.0 {
        f32::NEG_INFINITY
    } else {
        (VOL_DB_FLOOR + pos.min(1.0) * (VOL_DB_MAX - VOL_DB_FLOOR)).min(VOL_DB_MAX)
    }
}

/// dB → linear gain (−inf → 0, 0 dB → exactly 1); at most ×2 (+6 dB).
pub fn db_to_gain(db: f32) -> f32 {
    if db == f32::NEG_INFINITY {
        0.0
    } else if db == 0.0 {
        1.0
    } else {
        10f32.powf(db.min(VOL_DB_MAX) / 20.0)
    }
}

/// A linear level → dB (0 → −inf).
pub fn gain_to_db(g: f32) -> f32 {
    if g <= 0.0 {
        f32::NEG_INFINITY
    } else {
        20.0 * g.log10()
    }
}

/// "−2.2 dB" (a real minus sign, one decimal), "0.0 dB", "+2.5 dB" (a
/// positive gain carries its sign, BA18), "−inf dB".
pub fn format_db(db: f32) -> String {
    if db == f32::NEG_INFINITY {
        return "\u{2212}inf dB".into();
    }
    let r = (db * 10.0).round() / 10.0;
    if r < 0.0 {
        format!("\u{2212}{:.1} dB", -r)
    } else if r > 0.0 {
        format!("+{r:.1} dB")
    } else {
        "0.0 dB".into()
    }
}

/// Typed dB: `-3`, `-3 dB`, `−3`, `+2.5`, `-inf`; clamped to −70 … +6.
pub fn parse_db(text: &str) -> Option<f32> {
    let t = text.trim().replace('\u{2212}', "-").to_ascii_lowercase();
    let t = t.strip_suffix("db").unwrap_or(&t).trim();
    if matches!(t, "-inf" | "-infinity" | "inf" | "-\u{221E}") {
        return Some(f32::NEG_INFINITY);
    }
    let v: f32 = t.parse().ok().filter(|v: &f32| v.is_finite())?;
    Some(v.clamp(VOL_DB_MIN_TYPED, VOL_DB_MAX))
}

/// "C", "25L", "30R".
pub fn format_pan(p: i8) -> String {
    match p {
        0 => "C".into(),
        p if p < 0 => format!("{}L", -(p as i32)),
        p => format!("{p}R"),
    }
}

/// Typed pan: `C`, `0`, `25L`, `30R`, `-25` (left), `+25` / `25` (right); clamped.
pub fn parse_pan(text: &str) -> Option<i8> {
    let t = text.trim().replace('\u{2212}', "-").to_ascii_uppercase();
    let t = t.trim();
    if t == "C" || t == "CENTER" || t == "CENTRE" {
        return Some(0);
    }
    let (num, sign) = if let Some(n) = t.strip_suffix('L') {
        (n.trim(), -1)
    } else if let Some(n) = t.strip_suffix('R') {
        (n.trim(), 1)
    } else {
        (t, 1)
    };
    if num.is_empty() {
        return None;
    }
    let v: i32 = num.parse().ok()?;
    Some((v * sign).clamp(-(PAN_MAX as i32), PAN_MAX as i32) as i8)
}

/// The palette offered by the Colour ▸ menus (clips and tracks): the lane
/// colours first, then extra hues of the same lightness.
pub const PALETTE: [(&str, u32); 12] = [
    ("Sage", 0xB4C08A),
    ("Periwinkle", 0x7F86E0),
    ("Sand", 0xB5AC98),
    ("Amber", 0xE39A42),
    ("Rose", 0xD9579A),
    ("Teal", 0x3CC4A6),
    ("Sky", 0x4FA8E0),
    ("Coral", 0xE0705A),
    ("Violet", 0xA77BE0),
    ("Mint", 0x7FD08A),
    ("Gold", 0xD8B83C),
    ("Slate", 0x8C98A8),
];

/// A colour as 0xRRGGBB (files; the palette's colours round-trip exactly).
pub fn rgb_hex(c: Rgba) -> u32 {
    let ch = |v: f32| ((v.clamp(0.0, 1.0) * 255.0).round() as u32) & 0xFF;
    (ch(c.r) << 16) | (ch(c.g) << 8) | ch(c.b)
}

/// The console channels' short names, in lane order.
pub const CHANNEL_SHORT: [&str; 8] = ["P1", "P2", "TRI", "NOI", "DMC", "V1", "V2", "SAW"];

/// The legacy layout: the eight console channels, each a track locked to its
/// channel (projects from before format 7 open this way). Each part is named
/// by its role (`voices::role_of_voice`), as a new project names them (the
/// owner, d-2026-12-09-3; they were the chips' channel names).
pub fn default_lanes() -> Vec<Lane> {
    vec![
        Lane::new("Melody", "P1", tokens::LANE_PULSE),
        Lane::new("Harmony", "P2", tokens::LANE_PULSE),
        Lane::new("Bass", "TRI", tokens::LANE_TRI),
        Lane::new("Drums", "NOI", tokens::LANE_NOISE),
        Lane::new("Samples", "DMC", tokens::LANE_DPCM),
        Lane::new("Lead 2", "V1", tokens::LANE_VRC6_PULSE),
        Lane::new("Pad", "V2", tokens::LANE_VRC6_PULSE),
        Lane::new("Brass", "SAW", tokens::LANE_VRC6_SAW),
    ]
}

/// The arrangement's fixed grid sizes, finest first (R56: Cmd+1 / Cmd+2
/// step through them).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Snap {
    ThirtySecond,
    Sixteenth,
    Eighth,
    Quarter,
    Half,
    Bar,
}

impl Snap {
    pub fn ticks(self) -> u32 {
        match self {
            Snap::ThirtySecond => PPQ / 8,
            Snap::Sixteenth => PPQ / 4,
            Snap::Eighth => PPQ / 2,
            Snap::Quarter => PPQ,
            Snap::Half => PPQ * 2,
            Snap::Bar => TICKS_PER_BAR,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Snap::ThirtySecond => "1/32",
            Snap::Sixteenth => "1/16",
            Snap::Eighth => "1/8",
            Snap::Quarter => "1/4",
            Snap::Half => "1/2",
            Snap::Bar => "Bar",
        }
    }

    pub const ALL: [Snap; 6] = [Snap::ThirtySecond, Snap::Sixteenth, Snap::Eighth, Snap::Quarter, Snap::Half, Snap::Bar];

    /// One step finer (`-1`) or coarser (`+1`), clamped.
    pub fn step(self, d: i32) -> Self {
        let i = Self::ALL.iter().position(|g| *g == self).unwrap_or(1) as i32;
        Self::ALL[(i + d).clamp(0, Self::ALL.len() as i32 - 1) as usize]
    }

    /// The grid a label names (settings.json); unknown labels give 1/16.
    pub fn from_label(s: &str) -> Self {
        Self::ALL.into_iter().find(|g| g.label() == s).unwrap_or(Snap::Sixteenth)
    }

    /// Snap a tick position to the nearest grid line.
    pub fn round(self, ticks: i64) -> i64 {
        let g = self.ticks() as i64;
        (ticks + g / 2).div_euclid(g) * g
    }

    /// Snap a tick position to the nearest grid line of a song counted by
    /// `meter`: [`Snap::Bar`] goes to the map's nearest bar line (batch 5
    /// spec §2.3); the note values are the same ticks in every meter. A 4/4
    /// map with no changes gives exactly [`Snap::round`].
    pub fn round_in(self, ticks: i64, meter: &MeterMap) -> i64 {
        match self {
            Snap::Bar => meter.round_to_bar(ticks),
            _ => self.round(ticks),
        }
    }
}

/// The arrangement grid's switches (R57–R59): triplet spacing, snapping on,
/// and a zoom-adaptive size (`density` is how Cmd+1 / Cmd+2 move it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GridOpts {
    pub triplet: bool,
    pub snap: bool,
    pub adaptive: bool,
    pub density: i8,
}

impl Default for GridOpts {
    fn default() -> Self {
        Self { triplet: false, snap: true, adaptive: false, density: 0 }
    }
}

/// An adaptive grid's lines are at least this far apart (logical px) at
/// density 0; each density step halves (finer) or doubles it.
pub const ADAPTIVE_MIN_PX: f64 = 16.0;

/// The grid in effect: its spacing and whether positions snap to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub ticks: u32,
    pub on: bool,
    /// The grid is whole bars (Snap to Bar, not triplet): its lines are the
    /// meter map's bar lines, so [`Step::round_in`] asks the map; `ticks` is
    /// the bar in force at the insert marker.
    pub bar: bool,
}

impl Step {
    /// Nearest grid line (or `t` unchanged when snapping is off).
    pub fn round(self, t: i64) -> i64 {
        if !self.on {
            return t;
        }
        let g = self.ticks.max(1) as i64;
        (t + g / 2).div_euclid(g) * g
    }

    /// Grid line at or before `t` (or `t` when snapping is off).
    pub fn floor(self, t: i64) -> i64 {
        if !self.on {
            return t;
        }
        let g = self.ticks.max(1) as i64;
        t.div_euclid(g) * g
    }

    /// [`Step::round`] in a song counted by `meter`: a bar grid rounds to the
    /// map's bar lines. The same as `round` for a 4/4 song with no changes.
    pub fn round_in(self, t: i64, meter: &MeterMap) -> i64 {
        match (self.on, self.bar) {
            (true, true) => meter.round_to_bar(t),
            _ => self.round(t),
        }
    }

    /// [`Step::floor`] in a song counted by `meter`.
    pub fn floor_in(self, t: i64, meter: &MeterMap) -> i64 {
        match (self.on, self.bar) {
            (true, true) => meter.floor_to_bar(t),
            _ => self.floor(t),
        }
    }
}

/// Horizontal view mapping. The ONLY place pixel <-> tick conversion happens.
/// Pixels here are logical (unscaled) and relative to the arrangement's left edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    /// Logical pixels per tick (zoom).
    pub px_per_tick: f64,
    /// Tick at the left edge of the arrangement.
    pub scroll_ticks: f64,
}

impl Default for Viewport {
    fn default() -> Self {
        // One bar = 92 logical px by default.
        Self {
            px_per_tick: 92.0 / TICKS_PER_BAR as f64,
            scroll_ticks: 0.0,
        }
    }
}

impl Viewport {
    /// Far enough out for a long song to fit a narrow window (AR-20, AR-23:
    /// 500 bars in 1000 px); the grid and the ruler thin their bars there.
    pub const MIN_PX_PER_BAR: f64 = 2.0;
    pub const MAX_PX_PER_BAR: f64 = 640.0;

    pub fn tick_to_x(&self, ticks: f64) -> f64 {
        (ticks - self.scroll_ticks) * self.px_per_tick
    }

    pub fn x_to_tick(&self, x: f64) -> f64 {
        x / self.px_per_tick + self.scroll_ticks
    }

    pub fn px_to_ticks(&self, dx: f64) -> f64 {
        dx / self.px_per_tick
    }

    pub fn px_per_bar(&self) -> f64 {
        self.px_per_tick * TICKS_PER_BAR as f64
    }

    /// Zoom around a logical x anchor so the tick under the cursor stays put.
    pub fn zoom_at(&mut self, anchor_x: f64, factor: f64) {
        let anchor_tick = self.x_to_tick(anchor_x);
        let ppb = (self.px_per_bar() * factor).clamp(Self::MIN_PX_PER_BAR, Self::MAX_PX_PER_BAR);
        self.px_per_tick = ppb / TICKS_PER_BAR as f64;
        self.scroll_ticks = (anchor_tick - anchor_x / self.px_per_tick).max(0.0);
    }
}

/// An arrangement time selection (drag across empty lane space):
/// a tick range over a run of lanes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeSel {
    pub start: u32,
    pub end: u32,
    pub lane0: usize,
    pub lane1: usize,
}

impl TimeSel {
    pub fn contains(&self, tick: f64, lane: usize) -> bool {
        tick >= self.start as f64 && tick < self.end as f64 && (self.lane0..=self.lane1).contains(&lane)
    }
}

/// Context-menu commands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MenuAction {
    /// A command from the shortcut table (its label and key come from there).
    Cmd(crate::shortcuts::Action),
    LoopClips,
    /// The clip gets its own copy of its instrument.
    MakeUnique,
    /// The clip goes back to its track's default instrument.
    LaneInstrument,
    /// Save the clip's instrument as a user preset.
    SavePreset,
    /// A fixed arrangement grid size.
    Grid(Snap),
    /// The selected clips' colour (`None`: the track's).
    ClipColor(Option<Rgba>),
    TrackColor(usize, Rgba),
    RenameTrack(usize),
    /// Insert Track ▸ a type: a new studio track below the selected one.
    InsertTrack(chip::voice::VoiceKind),
    DuplicateTrack(usize),
    DeleteTrack(usize),
    /// The part's kept original (Studio | NES spec §4, SN5): play it, put
    /// it back, or free it (track index).
    ListenOriginal(usize),
    GoBackOriginal(usize),
    ForgetOriginal(usize),
    /// The badge's lock menu: lock track to a channel, or `None`: studio.
    SetChannel(usize, Option<usize>),
    /// The MIDI import's voice table: row's choice (Studio | NES spec §3).
    VoiceChoice(usize, crate::voices::Choice),
    /// A studio track's Voices setting (0 = unlimited).
    SetVoices(usize, u16),
    /// A user preset in the browser (its browser index).
    PresetRename(usize),
    PresetDelete(usize),
    PresetReveal(usize),
    /// The Voice selector: a studio track's voice.
    SetVoice(usize, chip::voice::VoiceKind),
    /// Batch 5: an automation lane's chooser: track row (`usize::MAX`: Main,
    /// here and in the next three), lane, parameter (index in the registry).
    AutoParam(usize, usize, usize),
    /// Batch 5: the track shows only its automated parameters' lanes.
    AutoShowAutomated(usize),
    /// Batch 5: another lane (the next parameter), or this lane hidden.
    AutoLaneAdd(usize, usize, crate::lane_heads::Add),
    /// The last: every lane under it too (manual 26.5.2).
    AutoLaneRemove(usize, usize, bool),
    /// Re-Enable Automation for one parameter (manual 26.4, `reenable.rs`).
    ReEnableParam(crate::automation::AutoOwner, &'static str),
    /// A lane's time selection, its envelope simplified.
    SimplifyEnvelope(crate::simplify::LaneTime),
    /// An automation shape, inserted in a lane.
    InsertShape(crate::lane_shapes::ShapeAt, crate::lane_shapes::Shape),
    /// Add a browser item to collection n, or take it out.
    Collect(crate::bank::Item, u8),
    /// The spectrum's style.
    SpectrumStyle(crate::views::chrome::SpectrumStyle),
    /// Settings ▸ Editing: the default track colour (auto colours off).
    DefaultTrackColour(Rgba),
    /// Opens a submenu.
    Sub(SubMenu),
    Separator,
    /// A line of information (the status bar's problem details).
    Info,
    /// Opens the checker's report panel (T58).
    CheckerReport,
}

/// The submenus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubMenu {
    ClipColor,
    TrackColor(usize),
    Grid,
    /// Insert Track ▸ (the voice types).
    InsertTrack,
    /// Channel ▸ (the badge's menu) for a track.
    Channel(usize),
    /// Voices ▸ (a studio track's polyphony cap).
    Voices(usize),
    /// Insert Shape ▸ (an automation lane).
    Shapes(crate::lane_shapes::ShapeAt),
}

/// One row of a context menu.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuItem {
    pub action: MenuAction,
    pub label: String,
    /// The key, from the shortcut table ("" if none).
    pub shortcut: String,
    pub enabled: bool,
    /// Why it's disabled, shown on hover (F-24, principle 3).
    pub reason: String,
    pub checked: bool,
    /// A colour swatch (Colour ▸ items).
    pub swatch: Option<Rgba>,
    /// A cell of the colour grid (swatch only, laid out 14 to a row).
    pub grid: bool,
}

impl MenuItem {
    pub fn new(action: MenuAction, label: impl Into<String>) -> Self {
        Self { action, label: label.into(), shortcut: String::new(), enabled: true, reason: String::new(), checked: false, swatch: None, grid: false }
    }

    /// A shortcut-table command: its name and key.
    pub fn cmd(a: crate::shortcuts::Action) -> Self {
        let mut m = Self::new(MenuAction::Cmd(a), crate::shortcuts::get(a).name);
        m.shortcut = crate::shortcuts::label(a);
        m
    }

    pub fn sep() -> Self {
        Self::new(MenuAction::Separator, "")
    }

    /// Disabled, with the reason shown on hover.
    pub fn off_if(mut self, off: bool, reason: &str) -> Self {
        if off {
            self.enabled = false;
            self.reason = reason.into();
        }
        self
    }

    pub fn checked(mut self, on: bool) -> Self {
        self.checked = on;
        self
    }

    pub fn key(mut self, k: impl Into<String>) -> Self {
        self.shortcut = k.into();
        self
    }
}

/// An open context menu: where (window logical px), its rows, and an open
/// submenu.
#[derive(Clone, Debug, PartialEq)]
pub struct ContextMenuSpec {
    pub x: f32,
    pub y: f32,
    pub items: Vec<MenuItem>,
    pub sub: Option<Box<ContextMenuSpec>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Arrangement {
    pub lanes: Vec<Lane>,
    /// Shared so an undo snapshot costs one pointer per clip; changed only
    /// through `clip_mut` (copy on write + a fresh `Rev`).
    pub clips: Vec<Arc<Clip>>,
    /// Selected clip ids.
    pub selection: Vec<u32>,
    /// The fixed grid size and the grid switches.
    pub snap: Snap,
    pub grid_opts: GridOpts,
    pub view: Viewport,
    /// Selected tracks (T1; not part of the document).
    pub track_sel: Vec<usize>,
    /// The insert marker (A1): tick and track. Paste, Split and Insert
    /// Silence act here; while stopped the playhead sits on it.
    pub insert: (u32, usize),
    /// The arrangement view's width (logical px), written by the view
    /// (zoom to selection / fit need it).
    pub view_w: f32,
    pub next_id: u32,
    /// Clips being dragged/resized right now. They are the "newer" clips: the
    /// engine hears them trimming whatever they overlap (without changing the
    /// other clips until the drop), and on release the trim is applied.
    pub editing: Vec<u32>,
    /// Notes being dragged in the piano roll: (clip, note ids). Like
    /// `editing`, the engine hears them winning while the drag lasts.
    pub editing_notes: Option<(u32, Vec<u32>)>,
    /// The project's instruments: lane defaults and clip overrides (part of
    /// the document: undo, files).
    pub instruments: crate::instruments::InstrumentTable,
    /// A preset being auditioned from the browser (not part of the document).
    pub audition: Option<LaneInstrument>,
    /// Imported DPCM samples (user slots, played from DPCM rows 5..8).
    /// Index = user slot (DPCM row 5 + i); `None` = empty slot.
    pub samples: Vec<Option<crate::dpcm::UserSample>>,
    /// Batch 5: the song's automation (envelopes: document; shown lanes and
    /// overrides: not undoable).
    pub automation: crate::automation::Automation,
    /// Automation Mode (A): each track shows its lanes under it (view state).
    pub auto_mode: bool,
    /// Main's devices: audio effects after the chip mix (DC1; format 14).
    /// Part of the document.
    pub main_devices: crate::devices::Chain,
    /// The song's one tempo (BPM), mirrored here from the transport and the
    /// project so the MIDI chain can read it: a Chip Arp's steps are console
    /// frames, so where they land in ticks depends on the tempo (DC5). A
    /// runtime copy, never saved (the project file keeps its own `bpm`); set
    /// on load, on every tempo change and by [`Arrangement::at_bpm`].
    pub bpm: f32,
    /// The song's time signature and its changes (MT1; format 15 when not
    /// plain 4/4). Part of the document; never changes a tick.
    pub meter: MeterMap,
    /// The song's scale (MT1; format 15); `None`: no scale (the default). A
    /// clip may have its own ([`Clip::scale`]).
    pub scale: Option<crate::scales::Key>,
}

impl Arrangement {
    /// Where track `l` plays under target `t` (phase A spec §2): its
    /// console channel, unless its fields or its automation make it a studio
    /// track (`Automation::console`, K-08, K-06).
    pub fn console(&self, l: &Lane, t: Target) -> Option<usize> {
        self.automation.console(l, t)
    }

    /// An empty legacy project: the 8 lanes (each locked to its channel, on
    /// the default band's channel controls) and no clips.
    pub fn empty() -> Self {
        let mut lanes = default_lanes();
        let params = crate::instruments::default_params();
        for (i, l) in lanes.iter_mut().enumerate() {
            l.params = params.values[i];
        }
        Self {
            lanes,
            clips: Vec::new(),
            selection: Vec::new(),
            snap: Snap::Sixteenth,
            grid_opts: GridOpts::default(),
            view: Viewport::default(),
            track_sel: Vec::new(),
            insert: (0, 0),
            view_w: 1000.0,
            next_id: 1,
            editing: Vec::new(),
            editing_notes: None,
            instruments: default_instruments(),
            audition: None,
            samples: Vec::new(),
            automation: Default::default(),
            auto_mode: false,
            main_devices: crate::devices::Chain::default(),
            bpm: Transport::DEFAULT_BPM,
            meter: MeterMap::default(),
            scale: None,
        }
    }

    /// This arrangement with its tempo mirror at `bpm` (a copy only when it
    /// differs): for the readers that hold a project, whose `bpm` is the
    /// song's (exports, the checker's export song).
    pub fn at_bpm(&self, bpm: f32) -> std::borrow::Cow<'_, Arrangement> {
        if self.bpm == bpm {
            std::borrow::Cow::Borrowed(self)
        } else {
            std::borrow::Cow::Owned(Arrangement { bpm, ..self.clone() })
        }
    }

    /// Whether a track has a Chip Arp that is on (its notes then depend on
    /// the tempo).
    pub fn tempo_shapes_notes(&self) -> bool {
        use crate::devices::{Kind, MidiKind};
        self.lanes.iter().any(|l| l.devices.midi.iter().any(|d| d.on && d.kind == Kind::Midi(MidiKind::ChipArp)))
    }

    /// The channel of the track at row `t`; `None` past the last track.
    pub fn channel_of(&self, t: TrackIx) -> Option<Chan> {
        self.lanes.get(t.0).map(Lane::layout_chan)
    }

    /// The automation lanes shown under track `i` (`usize::MAX`: Main) now
    /// (Automation Mode on; only parameters the track has).
    pub fn auto_lanes(&self, i: usize) -> Vec<String> {
        if !self.auto_mode {
            return Vec::new();
        }
        if i == usize::MAX {
            return self.automation.main_lanes().cloned().collect();
        }
        let Some(l) = self.lanes.get(i) else { return Vec::new() };
        self.automation.lanes_of(l).cloned().collect()
    }

    /// How many automation lanes Main shows now (no allocation).
    pub fn main_lane_count(&self) -> usize {
        if self.auto_mode {
            self.automation.main_lanes().count()
        } else {
            0
        }
    }

    /// How many automation lanes row `i` shows (no allocation).
    fn auto_lane_count(&self, i: usize) -> usize {
        if !self.auto_mode {
            return 0;
        }
        let Some(l) = self.lanes.get(i) else { return 0 };
        self.automation.lanes_of(l).count()
    }

    /// Row `i`'s full pitch: the track's row plus its automation lanes (each
    /// as tall as the row: the headers' row heights, Batch 5).
    pub fn row_pitch(&self, i: usize) -> f32 {
        let Some(l) = self.lanes.get(i) else { return 0.0 };
        l.pitch() * (1 + self.auto_lane_count(i)) as f32
    }

    /// The top of row `i` in lane space (logical px from the first row's top);
    /// rows have their own heights (polish 2 §4). `i == lanes.len()` is the
    /// bottom of the last row.
    pub fn lane_top(&self, i: usize) -> f32 {
        if !self.auto_mode {
            return self.lanes.iter().take(i).map(Lane::pitch).sum();
        }
        (0..i.min(self.lanes.len())).map(|k| self.row_pitch(k)).sum()
    }

    /// Every row's pitch together.
    pub fn lanes_height(&self) -> f32 {
        self.lane_top(self.lanes.len())
    }

    /// A short window's fit (MS11): every row taller than `cap` shows at
    /// `cap`, and every fitted row goes back to its chosen height when the
    /// cap allows it (`None`: the window is tall enough). Rows in `kept`
    /// (resized by hand since the project opened) keep the height they were
    /// given. Changes only the shown heights: `Lane::fit_from` keeps each
    /// chosen one. Returns whether a row changed.
    pub fn fit_short(&mut self, cap: Option<f32>, kept: &[u32]) -> bool {
        let mut changed = false;
        for l in &mut self.lanes {
            let (to, from) = l.short_fit(cap, kept);
            if l.height != to || l.fit_from != from {
                l.height = to;
                l.fit_from = from;
                changed = true;
            }
        }
        changed
    }

    /// Whether [`Arrangement::fit_short`] would change a row.
    pub fn needs_fit_short(&self, cap: Option<f32>, kept: &[u32]) -> bool {
        self.lanes.iter().any(|l| (l.height, l.fit_from) != l.short_fit(cap, kept))
    }

    /// The row at lane-space `y`, if any (a row owns its hairline).
    pub fn lane_at(&self, y: f32) -> Option<usize> {
        if y < 0.0 {
            return None;
        }
        let mut top = 0.0;
        for i in 0..self.lanes.len() {
            top += if self.auto_mode { self.row_pitch(i) } else { self.lanes[i].pitch() };
            if y < top {
                return Some(i);
            }
        }
        None
    }

    /// The row at lane-space `y`, clamped to the first and last.
    pub fn lane_at_clamped(&self, y: f32) -> usize {
        if y < 0.0 {
            0
        } else {
            self.lane_at(y).unwrap_or(self.lanes.len().saturating_sub(1))
        }
    }

    pub fn is_selected(&self, id: u32) -> bool {
        self.selection.contains(&id)
    }

    pub fn clip(&self, id: u32) -> Option<&Clip> {
        self.clips.iter().find(|c| c.id == id).map(|c| &**c)
    }

    /// Mutable access for an edit: copies the clip if an undo snapshot (or
    /// anything else) shares it, and stamps a new revision.
    pub fn clip_mut(&mut self, id: u32) -> Option<&mut Clip> {
        let c = Arc::make_mut(self.clips.iter_mut().find(|c| c.id == id)?);
        c.rev = Rev::next();
        Some(c)
    }

    pub fn push_clip(&mut self, c: Clip) {
        self.clips.push(Arc::new(c));
    }

    pub fn delete_selected(&mut self) {
        let sel = std::mem::take(&mut self.selection);
        self.clips.retain(|c| !sel.contains(&c.id));
    }

    /// Tick span covered by the selected clips.
    pub fn selection_span(&self) -> Option<(u32, u32)> {
        self.selection
            .iter()
            .filter_map(|id| self.clip(*id))
            .map(|c| (c.start_ticks, c.end_ticks()))
            .reduce(|(a0, a1), (b0, b1)| (a0.min(b0), a1.max(b1)))
    }

    /// Duplicate (Ctrl+D): copies of the selected clips placed
    /// right after the selection's span; the copies become the selection.
    pub fn duplicate_selected(&mut self) {
        let Some((start, end)) = self.selection_span() else { return };
        let offset = end - start;
        let originals: Vec<Clip> = self
            .selection
            .iter()
            .filter_map(|id| self.clip(*id).cloned())
            .collect();
        let mut new_ids = Vec::new();
        for mut c in originals {
            c.id = self.next_id;
            self.next_id += 1;
            c.start_ticks += offset;
            c.rev = Rev::next();
            new_ids.push(c.id);
            self.push_clip(c);
        }
        self.resolve_overlaps(&new_ids);
        self.selection = new_ids;
    }

    /// Brings the given clip ids to the end of the list (drawn on top).
    pub fn raise(&mut self, ids: &[u32]) {
        let (mut top, rest): (Vec<_>, Vec<_>) =
            self.clips.drain(..).partition(|c| ids.contains(&c.id));
        self.clips = rest;
        self.clips.append(&mut top);
    }

    pub fn first_selected(&self) -> Option<&Clip> {
        self.selection.first().and_then(|id| self.clip(*id))
    }

    /// The instrument the inspector edits for `lane`: the selected clip's
    /// (its own or its lane's default), else the lane's default.
    pub fn current_instrument(&self, lane: usize) -> crate::instruments::InstId {
        match self.first_selected().filter(|c| c.lane == lane) {
            Some(c) => self.instruments.id_for(c),
            None => self.instruments.lane_id(lane),
        }
    }

    /// A new empty clip of `len` ticks on `lane` at `start` (the newest clip:
    /// it wins overlaps). Returns its id. It is named after its part
    /// ("Melody"), as Live shows a new clip by its track's name (MS6, F11).
    pub fn add_clip(&mut self, lane: usize, start: u32, len: u32) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        let name = self.new_clip_name(lane);
        self.push_clip(Clip::new(id, lane, start, len, name, Vec::new()));
        self.resolve_overlaps(&[id]);
        id
    }

    /// The name of a new clip on `lane`: its part's name, or the voice's
    /// short name for a part with no name.
    pub fn new_clip_name(&self, lane: usize) -> String {
        match self.lanes.get(lane) {
            Some(l) if !l.name.trim().is_empty() => l.name.trim().to_string(),
            Some(l) => l.short.to_string(),
            None => "Clip".to_string(),
        }
    }

    /// Monophonic overlap rule: each clip in `winners` trims, splits or
    /// removes every other clip it overlaps in its lane. Split-off right parts
    /// get new ids. Winners don't trim each other.
    pub fn resolve_overlaps(&mut self, winners: &[u32]) {
        for &w in winners {
            let Some(wc) = self.clip(w) else { continue };
            let (lane, ws, we) = (wc.lane, wc.start_ticks, wc.end_ticks());
            let mut out = Vec::with_capacity(self.clips.len() + 1);
            for c in std::mem::take(&mut self.clips) {
                if winners.contains(&c.id)
                    || c.lane != lane
                    || c.end_ticks() <= ws
                    || c.start_ticks >= we
                {
                    out.push(c);
                    continue;
                }
                let left = (c.start_ticks < ws).then(|| c.trimmed(c.start_ticks, ws));
                let right = (c.end_ticks() > we).then(|| c.trimmed(we, c.end_ticks()));
                match (left, right) {
                    (Some(l), Some(mut r)) => {
                        r.id = self.next_id;
                        self.next_id += 1;
                        out.push(Arc::new(l));
                        out.push(Arc::new(r));
                    }
                    (Some(l), None) => out.push(Arc::new(l)),
                    (None, Some(r)) => out.push(Arc::new(r)),
                    (None, None) => {}
                }
            }
            self.clips = out;
        }
        let ids: Vec<u32> = self.clips.iter().map(|c| c.id).collect();
        self.selection.retain(|id| ids.contains(id));
    }

    /// The clips as the engine should hear them right now (with `editing`
    /// clips and `editing_notes` winning over everything they overlap).
    pub fn resolved_clips(&self) -> std::borrow::Cow<'_, [Arc<Clip>]> {
        if self.editing.is_empty() && self.editing_notes.is_none() {
            return std::borrow::Cow::Borrowed(&self.clips);
        }
        let mut a = self.clone();
        let w = a.editing.clone();
        a.resolve_overlaps(&w);
        if let Some((cid, ids)) = a.editing_notes.clone() {
            if let Some(c) = a.clip_mut(cid) {
                let mut next = c.next_note_id;
                notes::resolve(true, &mut c.notes, &ids, &mut next);
            }
        }
        std::borrow::Cow::Owned(a.clips)
    }

    /// Changes whenever anything audible changes (not selection or view):
    /// every clip edit stamps a new `Rev`.
    pub fn content_key(&self, t: Target) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for c in &self.clips {
            (c.id, c.rev.0).hash(&mut h);
        }
        // The track layout decides where every clip plays (console channel or
        // studio voices).
        for l in &self.lanes {
            (l.id, l.channel, self.console(l, t), l.voice, l.voices, l.unison.voices, l.unison.drift, l.pan == 0).hash(&mut h);
        }
        self.editing.hash(&mut h);
        self.editing_notes.hash(&mut h);
        self.instruments.hash(&mut h);
        self.audition.hash(&mut h);
        self.samples.hash(&mut h);
        // Batch 5: what the automation plays.
        self.automation.content_hash().hash(&mut h);
        // DC1: the device chains (what they do is the engine's, DC2/DC3).
        for l in &self.lanes {
            l.devices.hash_into(&mut h);
        }
        self.main_devices.hash_into(&mut h);
        // DC5: a Chip Arp's notes follow the tempo; other songs keep their
        // keys.
        if self.tempo_shapes_notes() {
            self.bpm.to_bits().hash(&mut h);
        }
        h.finish()
    }

}

impl Clip {
    /// The part of this clip between absolute ticks `from..to`; notes keep
    /// their song positions (notes starting before `from` are dropped, notes
    /// crossing `to` are shortened).
    pub fn trimmed(&self, from: u32, to: u32) -> Clip {
        let shift = from - self.start_ticks;
        let len = to - from;
        let notes = self
            .notes
            .iter()
            .filter(|n| n.start >= shift && n.start < shift + len)
            .map(|n| Note {
                start: n.start - shift,
                len: n.len.min(shift + len - n.start),
                ..*n
            })
            .collect();
        // The parts keep the clip's own instrument, colour and scale (before Batch 3
        // an overlap split dropped the instrument override).
        Clip {
            next_note_id: self.next_note_id,
            instrument: self.instrument,
            color: self.color,
            scale: self.scale,
            ..Clip::new(self.id, self.lane, from, len, self.name.clone(), notes)
        }
    }
}

// ───────────────────────── Arrangement editing (Batch 3) ─────────────────────────

/// Copied clips (Cmd+C / Copy Time): each with its position relative to the
/// copy's start and its track relative to the copy's top track.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipCopy {
    pub lane_off: usize,
    pub start: u32,
    pub clip: Clip,
}

/// The arrangement clipboard. `len` is the copied time span (a time
/// selection's length, or the clips' span); `all_lanes` marks a Copy Time
/// (track offsets are absolute: it pastes from the first track).
#[derive(Clone, Debug, PartialEq)]
pub struct ClipBoard {
    pub clips: Vec<ClipCopy>,
    pub len: u32,
    pub all_lanes: bool,
    /// A Copy / Cut Time's automation: (track, `None` for Main; parameter;
    /// its stretch). Paste Time puts it back; a plain Paste doesn't.
    pub auto: Vec<(Option<usize>, String, crate::automation::Span)>,
}

/// Why a Consolidate left a track alone.
pub const CONSOLIDATE_MIXED: &str = "Consolidate needs the clips on a track to share one instrument: use Use Track Instrument or Make Instrument Unique first.";

impl Arrangement {
    /// The grid size in effect: the fixed one, or the zoom-adaptive pick.
    fn grid_size(&self) -> Snap {
        let o = self.grid_opts;
        if o.adaptive {
            // The finest fixed size whose lines are at least the adaptive
            // spacing apart at this zoom (a bar counted as 4/4 here: the
            // zoom is in time, spec §2.3).
            let min_px = ADAPTIVE_MIN_PX * 2f64.powi(o.density as i32);
            Snap::ALL.into_iter().find(|g| g.ticks() as f64 * self.view.px_per_tick >= min_px).unwrap_or(Snap::Bar)
        } else {
            self.snap
        }
    }

    /// The grid in effect (fixed or zoom-adaptive, straight or triplet). A
    /// bar is the meter map's bar in force at the insert marker (MT1; 3840
    /// ticks in 4/4); [`Step::round_in`] snaps to the map's bar lines.
    pub fn grid(&self) -> Step {
        let o = self.grid_opts;
        let size = self.grid_size();
        let base = match size {
            Snap::Bar => self.meter.sig_at(self.insert.0 as i64).bar_ticks(),
            s => s.ticks(),
        };
        let ticks = if o.triplet { base * 2 / 3 } else { base };
        Step { ticks: ticks.max(1), on: o.snap, bar: size == Snap::Bar && !o.triplet }
    }

    /// Whether the grid in effect is a bar, straight or triplet (MT2: a
    /// triplet bar is two thirds of each span's own bar).
    pub fn grid_is_bars(&self) -> bool {
        self.grid_size() == Snap::Bar
    }

    /// A tick snapped to `step` in this song's meter ([`Step::round_in`]).
    pub fn snap_round(&self, step: Step, t: i64) -> i64 {
        step.round_in(t, &self.meter)
    }

    /// The scale clip `c` is in: its own, else the song's (spec §3.1).
    pub fn scale_of(&self, c: &Clip) -> Option<crate::scales::Key> {
        c.scale.or(self.scale)
    }

    /// The grid as the context menu and the hint show it ("1/16", "1/8T",
    /// "Adaptive 1/8", "1/16 · snap off").
    pub fn grid_label(&self) -> String {
        let g = self.grid();
        let name = self.grid_size().label();
        let t = if self.grid_opts.triplet { "T" } else { "" };
        let a = if self.grid_opts.adaptive { "Adaptive " } else { "" };
        let off = if g.on { "" } else { " · snap off" };
        format!("{a}{name}{t}{off}")
    }

    fn take_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// Splits clip `id` at absolute `tick` (strictly inside it). The left
    /// part keeps the id; returns the right part's new id.
    pub fn split_clip(&mut self, id: u32, tick: u32) -> Option<u32> {
        let c = self.clip(id)?;
        if tick <= c.start_ticks || tick >= c.end_ticks() {
            return None;
        }
        let left = c.trimmed(c.start_ticks, tick);
        let mut right = c.trimmed(tick, c.end_ticks());
        right.id = self.take_id();
        let rid = right.id;
        let i = self.clips.iter().position(|c| c.id == id)?;
        self.clips[i] = Arc::new(left);
        self.clips.insert(i + 1, Arc::new(right));
        Some(rid)
    }

    /// Splits the clips on `lanes` at `start` and `end`, so that the range
    /// is made of whole clips; returns their ids.
    pub fn isolate(&mut self, start: u32, end: u32, lanes: std::ops::RangeInclusive<usize>) -> Vec<u32> {
        let on = |c: &Clip| lanes.contains(&c.lane) && c.start_ticks < end && c.end_ticks() > start;
        let ids: Vec<u32> = self.clips.iter().filter(|c| on(c)).map(|c| c.id).collect();
        for id in ids {
            let right = self.split_clip(id, start);
            self.split_clip(right.unwrap_or(id), end);
        }
        self.clips.iter().filter(|c| on(c) && c.start_ticks >= start && c.end_ticks() <= end).map(|c| c.id).collect()
    }

    /// Delete with a time selection (A11, F-22): the range's contents on
    /// `lanes` go; clips crossing its edges are split there. No gap closes.
    pub fn clear_range(&mut self, start: u32, end: u32, lanes: std::ops::RangeInclusive<usize>) -> bool {
        let ids = self.isolate(start, end, lanes);
        self.clips.retain(|c| !ids.contains(&c.id));
        self.selection.retain(|id| !ids.contains(id));
        !ids.is_empty()
    }

    /// The clips of `ids`, for the clipboard.
    pub fn copy_clips(&self, ids: &[u32]) -> Option<ClipBoard> {
        let sel: Vec<&Clip> = self.clips.iter().filter(|c| ids.contains(&c.id)).map(|c| &**c).collect();
        let start = sel.iter().map(|c| c.start_ticks).min()?;
        let end = sel.iter().map(|c| c.end_ticks()).max()?;
        let top = sel.iter().map(|c| c.lane).min()?;
        Some(ClipBoard {
            clips: sel.iter().map(|c| ClipCopy { lane_off: c.lane - top, start: c.start_ticks - start, clip: (*c).clone() }).collect(),
            len: end - start,
            all_lanes: false,
            auto: Vec::new(),
        })
    }

    /// The material of `start..end` on `lanes`, for the clipboard (clips cut
    /// at the edges; the arrangement is unchanged).
    pub fn copy_range(&self, start: u32, end: u32, lanes: std::ops::RangeInclusive<usize>, all_lanes: bool) -> ClipBoard {
        let top = if all_lanes { 0 } else { *lanes.start() };
        let clips = self
            .clips
            .iter()
            .filter(|c| lanes.contains(&c.lane) && c.start_ticks < end && c.end_ticks() > start)
            .map(|c| {
                let part = c.trimmed(c.start_ticks.max(start), c.end_ticks().min(end));
                ClipCopy { lane_off: c.lane - top, start: part.start_ticks - start, clip: part }
            })
            .collect();
        let auto = if all_lanes && start < end { self.copy_auto(start, end) } else { Vec::new() };
        ClipBoard { clips, len: end.saturating_sub(start), all_lanes, auto }
    }

    /// Every envelope's stretch `start..end`, by track index (a Copy Time).
    fn copy_auto(&self, start: u32, end: u32) -> Vec<(Option<usize>, String, crate::automation::Span)> {
        use crate::automation::AutoOwner;
        let lane_of = |o: &AutoOwner| match o {
            AutoOwner::Main => Some(None),
            AutoOwner::Track(id) => self.lanes.iter().position(|l| l.id == *id).map(Some),
        };
        self.automation.envs.iter().filter(|(_, e)| !e.is_empty()).filter_map(|((o, id), e)| Some((lane_of(o)?, id.clone(), e.span(start, end)))).collect()
    }

    /// Paste Time / Duplicate Time (R46): `cb`'s length of time inserted at
    /// `at` on every track, with its clips and automation in it.
    pub fn paste_time(&mut self, cb: &ClipBoard, at: u32, lane: usize) {
        use crate::automation::AutoOwner;
        self.insert_time(at, cb.len);
        self.paste(cb, at, lane);
        if at.saturating_add(cb.len) > MAX_SONG_TICKS {
            return;
        }
        for (l, id, span) in &cb.auto {
            let owner = match *l {
                None => AutoOwner::Main,
                Some(l) if l < self.lanes.len() => AutoOwner::Track(self.lanes[l].id),
                Some(_) => continue,
            };
            self.automation.put_span(&(owner, id.clone()), at, cb.len, span);
        }
    }

    /// Pastes `cb` at tick `at`, its top track on `lane` (a Copy Time pastes
    /// from the first track). The pasted clips are new clips that win
    /// overlaps; they become the selection. Tracks past the last are
    /// skipped.
    pub fn paste(&mut self, cb: &ClipBoard, at: u32, lane: usize) -> Vec<u32> {
        let top = if cb.all_lanes { 0 } else { lane };
        let mut ids = Vec::new();
        for cc in &cb.clips {
            let l = top + cc.lane_off;
            let start = at as u64 + cc.start as u64;
            if l >= self.lanes.len() || start + cc.clip.len_ticks as u64 > MAX_SONG_TICKS as u64 {
                continue;
            }
            let mut c = cc.clip.clone();
            c.id = self.take_id();
            c.lane = l;
            c.start_ticks = start as u32;
            c.rev = Rev::next();
            ids.push(c.id);
            self.push_clip(c);
        }
        self.resolve_overlaps(&ids);
        let alive: Vec<u32> = self.clips.iter().map(|c| c.id).collect();
        ids.retain(|id| alive.contains(id));
        self.selection = ids.clone();
        ids
    }

    /// Insert Silence / Paste Time (R46, R47): `len` empty ticks at `at` on
    /// every track; a clip crossing `at` is split there, later ones move, the
    /// automation (Main's too) with them.
    pub fn insert_time(&mut self, at: u32, len: u32) {
        if len == 0 {
            return;
        }
        self.automation.insert_time(at, len);
        let ids: Vec<u32> = self.clips.iter().filter(|c| c.start_ticks < at && c.end_ticks() > at).map(|c| c.id).collect();
        for id in ids {
            self.split_clip(id, at);
        }
        let later: Vec<u32> = self.clips.iter().filter(|c| c.start_ticks >= at).map(|c| c.id).collect();
        for id in later {
            if let Some(c) = self.clip_mut(id) {
                c.start_ticks = c.start_ticks.saturating_add(len).min(MAX_SONG_TICKS - c.len_ticks.min(MAX_SONG_TICKS));
            }
        }
    }

    /// Cut / Delete Time (R46): `start..end` goes on every track, automation
    /// and all, and the gap closes.
    pub fn delete_time(&mut self, start: u32, end: u32) {
        if end <= start {
            return;
        }
        self.automation.delete_time(start, end);
        let all = 0..=self.lanes.len().saturating_sub(1);
        self.clear_range(start, end, all);
        let later: Vec<u32> = self.clips.iter().filter(|c| c.start_ticks >= end).map(|c| c.id).collect();
        for id in later {
            if let Some(c) = self.clip_mut(id) {
                c.start_ticks -= end - start;
            }
        }
    }

    /// Consolidate (R39): each track's clips among `ids` become one clip
    /// from the first start to the last end (the gaps stay silent). With
    /// `range`, the clips are first cut to it and the new clip spans it
    /// exactly. Returns the new clips and the tracks left alone (their clips
    /// play different instruments).
    pub fn consolidate(&mut self, ids: &[u32], range: Option<(u32, u32)>) -> (Vec<u32>, Vec<usize>) {
        let mut lanes: Vec<usize> = self.clips.iter().filter(|c| ids.contains(&c.id)).map(|c| c.lane).collect();
        lanes.sort_unstable();
        lanes.dedup();
        let (mut made, mut mixed) = (Vec::new(), Vec::new());
        for lane in lanes {
            let mut group: Vec<Clip> = self.clips.iter().filter(|c| c.lane == lane && ids.contains(&c.id)).map(|c| (**c).clone()).collect();
            group.sort_by_key(|c| c.start_ticks);
            if group.windows(2).any(|w| w[0].instrument != w[1].instrument) {
                mixed.push(lane);
                continue;
            }
            let (start, end) = match range {
                Some(r) => r,
                None => (group[0].start_ticks, group.iter().map(|c| c.end_ticks()).max().unwrap_or(0)),
            };
            if group.len() < 2 && range.is_none_or(|r| (group[0].start_ticks, group[0].end_ticks()) == r) {
                continue;
            }
            let mut notes = Vec::new();
            let mut next = 1;
            for c in &group {
                let off = c.start_ticks - start;
                for n in c.audible_notes() {
                    notes.push(Note { id: next, start: n.start + off, len: n.len.min(c.len_ticks - n.start), ..*n });
                    next += 1;
                }
            }
            notes.sort_by_key(|n| n.start);
            notes::resolve(true, &mut notes, &[], &mut next);
            let first = &group[0];
            let mut c = Clip::new(first.id, lane, start, (end - start).max(1), first.name.clone(), notes);
            c.instrument = first.instrument;
            c.color = first.color;
            c.scale = first.scale;
            let gone: Vec<u32> = group.iter().map(|g| g.id).collect();
            let i = self.clips.iter().position(|x| x.id == first.id).unwrap_or(self.clips.len());
            self.clips.retain(|x| !gone.contains(&x.id));
            self.clips.insert(i.min(self.clips.len()), Arc::new(c));
            made.push(first.id);
        }
        if !made.is_empty() {
            self.selection = made.clone();
        }
        (made, mixed)
    }

    /// ← → with clips selected (R51): moves them by `dt` ticks (never
    /// before the song start); they win overlaps. Their automation goes with
    /// them, as when they are dragged (R112).
    pub fn nudge_selected(&mut self, dt: i64) -> bool {
        self.nudge(dt, true)
    }

    /// `nudge_selected` with Lock Envelopes on (R112): the automation stays
    /// at its song position.
    pub fn nudge_selected_locked(&mut self, dt: i64) -> bool {
        self.nudge(dt, false)
    }

    fn nudge(&mut self, dt: i64, carry: bool) -> bool {
        let sel = self.selection.clone();
        let Some(min) = sel.iter().filter_map(|id| self.clip(*id)).map(|c| c.start_ticks).min() else { return false };
        let dt = dt.max(-(min as i64));
        if dt == 0 {
            return false;
        }
        if carry {
            let mut lanes: Vec<usize> = sel.iter().filter_map(|id| self.clip(*id)).map(|c| c.lane).collect();
            lanes.sort_unstable();
            lanes.dedup();
            for lane in lanes {
                let spans = self.clips.iter().filter(|c| c.lane == lane && sel.contains(&c.id)).map(|c| (c.start_ticks, c.end_ticks())).collect();
                if let Some(id) = self.lanes.get(lane).map(|l| l.id) {
                    self.automation.move_spans(crate::automation::AutoOwner::Track(id), spans, dt);
                }
            }
        }
        for id in &sel {
            if let Some(c) = self.clip_mut(*id) {
                c.start_ticks = (c.start_ticks as i64 + dt) as u32;
            }
        }
        self.resolve_overlaps(&sel);
        true
    }

    /// The song's end: the last clip end (0 when there are none).
    pub fn song_end(&self) -> u32 {
        self.clips.iter().map(|c| c.end_ticks()).max().unwrap_or(0)
    }
}

/// Zoom that shows ticks `start..end` in `width` px with a margin, and the
/// scroll that puts `start` (minus the margin) at the left edge.
pub fn view_for(start: u32, end: u32, width: f32) -> Viewport {
    const MARGIN: f64 = 0.04;
    let span = (end.max(start + 1) - start) as f64;
    let ppt = width.max(1.0) as f64 / (span * (1.0 + 2.0 * MARGIN));
    let ppb = (ppt * TICKS_PER_BAR as f64).clamp(Viewport::MIN_PX_PER_BAR, Viewport::MAX_PX_PER_BAR);
    let px_per_tick = ppb / TICKS_PER_BAR as f64;
    let shown = width as f64 / px_per_tick;
    let scroll = (start as f64 + span * 0.5 - shown * 0.5).max(0.0);
    Viewport { px_per_tick, scroll_ticks: scroll }
}

#[cfg(test)]
mod edit_tests {
    use super::*;

    fn clip(id: u32, lane: usize, start: u32, len: u32) -> Clip {
        // One note per quarter.
        let notes = (0..len / PPQ).map(|q| Note::new(q + 1, q * PPQ, PPQ / 2, 60 + q as u8)).collect();
        Clip::new(id, lane, start, len, format!("c{id}"), notes)
    }

    fn arr(clips: Vec<Clip>) -> Arrangement {
        let next_id = clips.iter().map(|c| c.id).max().unwrap_or(0) + 1;
        Arrangement { clips: clips.into_iter().map(Arc::new).collect(), next_id, ..Arrangement::empty() }
    }

    fn spans(a: &Arrangement, lane: usize) -> Vec<(u32, u32)> {
        let mut v: Vec<_> = a.clips.iter().filter(|c| c.lane == lane).map(|c| (c.start_ticks, c.end_ticks())).collect();
        v.sort();
        v
    }

    fn song_notes(a: &Arrangement, lane: usize) -> Vec<(u32, u8)> {
        let mut v: Vec<_> = a
            .clips
            .iter()
            .filter(|c| c.lane == lane)
            .flat_map(|c| c.audible_notes().map(move |n| (c.start_ticks + n.start, n.pitch)))
            .collect();
        v.sort();
        v
    }

    const B: u32 = TICKS_PER_BAR;

    /// AT-11 [unit]: bars 1–4 split at bar 3, then consolidated again.
    #[test]
    fn split_then_consolidate_keeps_every_note() {
        let mut a = arr(vec![clip(1, 0, 0, 4 * B)]);
        let before = song_notes(&a, 0);
        let r = a.split_clip(1, 2 * B).unwrap();
        assert_eq!(spans(&a, 0), [(0, 2 * B), (2 * B, 4 * B)]);
        assert_eq!(song_notes(&a, 0), before);
        let (made, mixed) = a.consolidate(&[1, r], None);
        assert!(mixed.is_empty());
        assert_eq!(made, [1]);
        assert_eq!(spans(&a, 0), [(0, 4 * B)]);
        assert_eq!(song_notes(&a, 0), before);
        assert!(notes::is_mono(&a.clip(1).unwrap().notes));
    }

    #[test]
    fn split_keeps_the_instrument_and_colour() {
        let mut c = clip(1, 0, 0, 4 * B);
        c.instrument = Some(7);
        c.color = Some(Rgba::hex(0x4FA8E0));
        let mut a = arr(vec![c]);
        let r = a.split_clip(1, B).unwrap();
        assert_eq!(a.clip(r).unwrap().instrument, Some(7));
        assert_eq!(a.clip(r).unwrap().color, Some(Rgba::hex(0x4FA8E0)));
    }

    #[test]
    fn consolidate_refuses_mixed_instruments() {
        let mut b = clip(2, 0, 4 * B, B);
        b.instrument = Some(9);
        let mut a = arr(vec![clip(1, 0, 0, B), b]);
        let (made, mixed) = a.consolidate(&[1, 2], None);
        assert!(made.is_empty());
        assert_eq!(mixed, [0]);
        assert_eq!(a.clips.len(), 2);
    }

    /// AT-22 [unit]: Delete on a time selection across two tracks.
    #[test]
    fn clear_range_splits_at_the_edges() {
        let mut a = arr(vec![clip(1, 0, 0, 4 * B), clip(2, 1, 0, 4 * B), clip(3, 2, 0, 4 * B)]);
        assert!(a.clear_range(B, 3 * B, 0..=1));
        for lane in [0, 1] {
            assert_eq!(spans(&a, lane), [(0, B), (3 * B, 4 * B)]);
            assert!(song_notes(&a, lane).iter().all(|(t, _)| *t < B || *t >= 3 * B));
        }
        assert_eq!(spans(&a, 2), [(0, 4 * B)], "track 3 was outside the selection");
    }

    /// AT-07 [unit]: copy two clips, paste at bar 9.
    #[test]
    fn copy_paste_clips_at_the_insert_marker() {
        let mut a = arr(vec![clip(1, 0, 0, B), clip(2, 1, B, B)]);
        let cb = a.copy_clips(&[1, 2]).unwrap();
        let new = a.paste(&cb, 8 * B, 0);
        assert_eq!(new.len(), 2);
        assert_eq!(a.clips.len(), 4);
        let c1 = a.clip(new[0]).unwrap();
        assert_eq!((c1.lane, c1.start_ticks), (0, 8 * B));
        assert_eq!(c1.notes, a.clip(1).unwrap().notes);
        let c2 = a.clip(new[1]).unwrap();
        assert_eq!((c2.lane, c2.start_ticks), (1, 9 * B));
        assert_eq!(a.selection, new);
        // A track past the last is skipped.
        let last = a.lanes.len() - 1;
        let more = a.paste(&cb, 12 * B, last);
        assert_eq!(more.len(), 1);
    }

    #[test]
    fn time_commands_move_every_track() {
        let mut a = arr(vec![clip(1, 0, 0, 4 * B), clip(2, 3, 2 * B, B)]);
        a.insert_time(B, 2 * B);
        assert_eq!(spans(&a, 0), [(0, B), (3 * B, 6 * B)]);
        assert_eq!(spans(&a, 3), [(4 * B, 5 * B)]);
        a.delete_time(B, 3 * B);
        assert_eq!(spans(&a, 0), [(0, B), (B, 4 * B)]);
        assert_eq!(spans(&a, 3), [(2 * B, 3 * B)]);
        // Copy Time + Paste Time = Duplicate Time.
        let cb = a.copy_range(0, B, 0..=7, true);
        a.insert_time(B, cb.len);
        a.paste(&cb, B, 5);
        assert_eq!(spans(&a, 0), [(0, B), (B, 2 * B), (2 * B, 5 * B)]);
    }

    #[test]
    fn nudge_and_adaptive_grid() {
        let mut a = arr(vec![clip(1, 0, PPQ, B)]);
        a.selection = vec![1];
        assert!(a.nudge_selected(-(4 * PPQ as i64)));
        assert_eq!(a.clip(1).unwrap().start_ticks, 0, "clamped at the song start");
        assert_eq!(a.grid().ticks, PPQ / 4);
        a.grid_opts.triplet = true;
        assert_eq!(a.grid().ticks, PPQ / 6);
        a.grid_opts = GridOpts { adaptive: true, ..GridOpts::default() };
        // 92 px per bar: 1/16 = 5.75 px, 1/8 = 11.5, 1/4 = 23 ≥ 16.
        assert_eq!(a.grid().ticks, PPQ);
        a.grid_opts.snap = false;
        assert_eq!(a.grid().round(1234), 1234);
    }

    #[test]
    fn zoom_to_a_range() {
        let v = view_for(4 * B, 6 * B, 1000.0);
        assert!(v.tick_to_x(4.0 * B as f64) > 0.0 && v.tick_to_x(6.0 * B as f64) < 1000.0);
        assert!(v.tick_to_x(6.0 * B as f64) - v.tick_to_x(4.0 * B as f64) > 900.0);
    }
}

/// B4: what moves time, clips or tracks moves their automation too.
#[cfg(test)]
mod auto_move_tests {
    use super::*;
    use crate::automation::{AutoKey, AutoOwner, Envelope, Pt};

    const B: u32 = TICKS_PER_BAR;

    fn key(a: &Arrangement, lane: usize) -> AutoKey {
        (AutoOwner::Track(a.lanes[lane].id), "chip.volume".into())
    }

    fn main_key() -> AutoKey {
        (AutoOwner::Main, "main.gain".into())
    }

    fn set(a: &mut Arrangement, k: &AutoKey, pts: &[(u32, f32)]) {
        *a.automation.edit(k) = Envelope::new(pts.iter().map(|&(t, v)| Pt::new(t, v)).collect());
    }

    fn at(a: &Arrangement, k: &AutoKey, t: u32) -> f32 {
        a.automation.get(k).expect("the envelope").value_at(t as f64).unwrap()
    }

    /// Full volume, with a dip to 3 in the middle of the fifth bar.
    fn dip() -> Vec<(u32, f32)> {
        vec![(0, 15.0), (4 * B, 15.0), (4 * B + B / 2, 3.0), (5 * B, 15.0)]
    }

    /// Insert Silence: the automation after it moves with the clips, on
    /// every track and on Main; the inserted time holds the value there.
    #[test]
    fn b4_insert_time_moves_automation() {
        let mut a = Arrangement::empty();
        a.add_clip(0, 4 * B, B);
        let (k0, k1, m) = (key(&a, 0), key(&a, 1), main_key());
        for k in [&k0, &k1, &m] {
            set(&mut a, k, &dip());
        }
        a.insert_time(2 * B, 2 * B);
        assert_eq!(a.clips[0].start_ticks, 6 * B);
        for k in [&k0, &k1, &m] {
            assert_eq!(at(&a, k, 6 * B + B / 2), 3.0, "{k:?}: the dip moved with the time");
            assert_eq!(at(&a, k, 4 * B + B / 2), 15.0, "{k:?}: and left its old place");
        }
        // Inside a ramp: the inserted time holds the value, the ramp goes on after it.
        set(&mut a, &k0, &[(0, 0.0), (8 * B, 8.0)]);
        a.insert_time(4 * B, 2 * B);
        for (t, want) in [(2 * B, 2.0), (4 * B, 4.0), (5 * B, 4.0), (6 * B, 4.0), (8 * B, 6.0), (10 * B, 8.0)] {
            assert_eq!(at(&a, &k0, t), want, "after {} bars", t / B);
        }
    }

    /// Delete Time: the automation in it goes, the later automation closes
    /// the gap with the clips.
    #[test]
    fn b4_delete_time_moves_automation() {
        let mut a = Arrangement::empty();
        a.add_clip(0, 4 * B, B);
        let (k0, m) = (key(&a, 0), main_key());
        for k in [&k0, &m] {
            set(&mut a, k, &dip());
        }
        a.delete_time(B, 3 * B);
        assert_eq!(a.clips[0].start_ticks, 2 * B);
        for k in [&k0, &m] {
            assert_eq!(at(&a, k, 2 * B + B / 2), 3.0, "{k:?}: the dip moved with the time");
            assert_eq!(at(&a, k, 4 * B + B / 2), 15.0, "{k:?}: and left its old place");
        }
        // Inside a ramp: what was before stays, what was after follows it.
        set(&mut a, &k0, &[(0, 0.0), (8 * B, 8.0)]);
        a.delete_time(2 * B, 4 * B);
        for (t, want) in [(B, 1.0), (2 * B, 4.0), (4 * B, 6.0), (6 * B, 8.0)] {
            assert_eq!(at(&a, &k0, t), want, "after {} bars", t / B);
        }
        assert!(at(&a, &k0, 2 * B - 1) < 2.0, "up to the cut: unchanged");
    }

    /// ← → on a clip: its automation goes with it (as a drag's does), step
    /// after step, and nothing outside its path changes.
    #[test]
    fn b4_nudge_moves_automation() {
        for dir in [1i64, -1] {
            let mut a = Arrangement::empty();
            let id = a.add_clip(0, 4 * B, B);
            let k = key(&a, 0);
            set(&mut a, &k, &dip());
            a.selection = vec![id];
            for step in 1..=8 {
                assert!(a.nudge_selected(dir * PPQ as i64));
                let start = a.clip(id).unwrap().start_ticks;
                assert_eq!(start as i64, 4 * B as i64 + dir * step * PPQ as i64);
                assert_eq!(at(&a, &k, start + B / 2), 3.0, "step {step} of {dir}: the dip moved with the clip");
                assert_eq!(at(&a, &k, start), 15.0);
                assert_eq!(at(&a, &k, start + B), 15.0);
                for t in [0, B, 8 * B] {
                    assert_eq!(at(&a, &k, t), 15.0, "step {step} of {dir}: outside, after {} bars", t / B);
                }
            }
            assert_eq!(at(&a, &k, 4 * B + B / 2), 15.0, "the old place has the outside's value");
        }
    }

    /// Two clips side by side, each at its own level with jumps at their
    /// edges: nudged together, both keep theirs.
    #[test]
    fn b4_nudge_moves_jumps_and_neighbours() {
        for dir in [1i64, -1] {
            let mut a = Arrangement::empty();
            let ids = vec![a.add_clip(0, 4 * B, B), a.add_clip(0, 5 * B, B)];
            let k = key(&a, 0);
            set(&mut a, &k, &[(0, 15.0), (4 * B, 15.0), (4 * B, 5.0), (5 * B, 5.0), (5 * B, 9.0), (6 * B, 9.0), (6 * B, 15.0), (12 * B, 15.0)]);
            a.selection = ids.clone();
            for step in 1..=6 {
                assert!(a.nudge_selected(dir * PPQ as i64));
                let s = a.clip(ids[0]).unwrap().start_ticks;
                for (t, want) in [(0, 15.0), (s - 1, 15.0), (s, 5.0), (s + B - 1, 5.0), (s + B, 9.0), (s + 2 * B - 1, 9.0), (s + 2 * B, 15.0), (10 * B, 15.0)] {
                    assert_eq!(at(&a, &k, t), want, "{dir}, step {step}, tick {t} (clip at {s})");
                }
            }
        }
    }

    /// Duplicate Track: the copy has the original's automation (and shows
    /// the same lanes); the original and the other tracks keep theirs.
    #[test]
    fn b4_duplicate_track_copies_automation() {
        let mut a = Arrangement::empty();
        a.add_clip(0, 4 * B, B);
        let (k0, k1) = (key(&a, 0), key(&a, 1));
        set(&mut a, &k0, &dip());
        set(&mut a, &k1, &[(0, 7.0)]);
        a.automation.shown.insert(k0.0, vec!["chip.volume".into()]);
        let (e0, e1) = (a.automation.get(&k0).cloned(), a.automation.get(&k1).cloned());
        let i = a.duplicate_track(0).unwrap();
        let copy = key(&a, i);
        assert_eq!(a.automation.get(&copy).cloned(), e0, "the copy plays the original's envelope");
        assert_eq!(a.automation.shown.get(&copy.0), a.automation.shown.get(&k0.0));
        assert_eq!(a.automation.get(&k0).cloned(), e0);
        assert_eq!(a.automation.get(&k1).cloned(), e1);
        // Separate envelopes: an edit to the copy leaves the original alone.
        a.automation.edit(&copy).add(9 * B, 1.0);
        assert_eq!(a.automation.get(&k0).cloned(), e0);
    }

    /// Lock Envelopes: the nudged clip leaves its automation in place (R112).
    #[test]
    fn b4_nudge_with_lock_envelopes_leaves_automation() {
        let mut a = Arrangement::empty();
        let id = a.add_clip(0, 4 * B, B);
        let k = key(&a, 0);
        set(&mut a, &k, &dip());
        a.selection = vec![id];
        let before = a.automation.clone();
        assert!(a.nudge_selected_locked(PPQ as i64));
        assert_eq!(a.clip(id).unwrap().start_ticks, 4 * B + PPQ);
        assert_eq!(a.automation, before);
    }

    /// Cut Time then Paste Time puts the automation back; Duplicate Time
    /// repeats it. A plain Paste brings none.
    #[test]
    fn b4_cut_paste_and_duplicate_time_bring_automation() {
        let mut a = Arrangement::empty();
        a.add_clip(0, 4 * B, B);
        let (k0, m) = (key(&a, 0), main_key());
        for k in [&k0, &m] {
            set(&mut a, k, &dip());
        }
        let curve = |a: &Arrangement, k: &AutoKey| (0..8 * B).step_by(60).map(|t| at(a, k, t)).collect::<Vec<_>>();
        let (want0, want_m) = (curve(&a, &k0), curve(&a, &m));
        let cb = a.copy_range(3 * B, 6 * B, 0..=7, true);
        a.delete_time(3 * B, 6 * B);
        assert!(curve(&a, &k0).iter().all(|v| *v == 15.0), "cut");
        let mut plain = a.clone();
        plain.paste(&cb, 3 * B, 0);
        assert_eq!(plain.automation, a.automation, "a plain Paste brings no automation");
        a.paste_time(&cb, 3 * B, 0);
        assert_eq!((curve(&a, &k0), curve(&a, &m)), (want0, want_m), "pasted back");
        // Duplicate Time.
        let cb = a.copy_range(4 * B, 5 * B, 0..=7, true);
        a.paste_time(&cb, 5 * B, 0);
        for k in [&k0, &m] {
            assert_eq!((at(&a, k, 4 * B + B / 2), at(&a, k, 5 * B + B / 2)), (3.0, 3.0), "{k:?}: both dips");
        }
        assert_eq!(spans_of(&a), [(4 * B, 5 * B), (5 * B, 6 * B)]);
    }

    fn spans_of(a: &Arrangement) -> Vec<(u32, u32)> {
        let mut v: Vec<_> = a.clips.iter().map(|c| (c.start_ticks, c.end_ticks())).collect();
        v.sort();
        v
    }

    /// Against the definition, on random envelopes with curves and jumps:
    /// what plays after Insert Time, Delete Time and a move is the old value
    /// of the time that is now there, to within rounding.
    #[test]
    fn b4_moves_keep_what_plays() {
        let mut seed = 7u32;
        let mut rnd = |n: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) % n
        };
        for case in 0..500 {
            let n = 1 + rnd(8);
            let pts = (0..n).map(|_| Pt { t: rnd(40) * 100, v: rnd(16) as f32, c: rnd(19) as f32 / 10.0 - 0.9 }).collect();
            let old = Envelope::new(pts);
            let (t0, len) = (rnd(40) * 100 + 50 * rnd(2), 100 + rnd(12) * 100);
            let t1 = t0 + len;
            let v = |e: &Envelope, t: u32| e.value_at(t as f64).unwrap();
            let same = |what: &str, got: f32, want: f32, t: u32| assert!((got - want).abs() < 0.01, "case {case} {what}: tick {t}: {got}, not {want} ({old:?}, {t0}..{t1})");
            let mut a = Arrangement::empty();
            let k = key(&a, 0);
            *a.automation.edit(&k) = old.clone();
            let base = a.clone();
            a.insert_time(t0, len);
            let e = a.automation.get(&k).unwrap().clone();
            for t in (0..6000).step_by(10) {
                if t < t0 {
                    same("insert, before", v(&e, t), v(&old, t), t);
                } else if t >= t1 {
                    same("insert, after", v(&e, t), v(&old, t - len), t);
                }
            }
            let mut a = base.clone();
            a.delete_time(t0, t1);
            let e = a.automation.get(&k).unwrap().clone();
            for t in (0..6000).step_by(10) {
                let want = if t < t0 { v(&old, t) } else { v(&old, t + len) };
                same("delete", v(&e, t), want, t);
            }
            // A move: the stretch at its new place, the outside of both as it was.
            let mut a = base.clone();
            let d = (100 + rnd(20) * 50).min(t0.max(100)) as i64;
            let dt = if rnd(2) == 0 || t0 < 100 { d } else { -d };
            a.automation.move_spans(k.0, vec![(t0, t1)], dt);
            let e = a.automation.get(&k).unwrap().clone();
            let (n0, n1) = ((t0 as i64 + dt) as u32, (t1 as i64 + dt) as u32);
            for t in (0..8000).step_by(10) {
                if t >= n0 && t < n1 {
                    same("move, moved", v(&e, t), v(&old, (t as i64 - dt) as u32), t);
                } else if t < t0 || t >= t1 {
                    same("move, outside", v(&e, t), v(&old, t), t);
                }
            }
        }
    }

    /// A clip nudged many times leaves no trail of points behind it.
    #[test]
    fn b4_nudging_adds_no_trail_of_points() {
        for dir in [1i64, -1] {
            let mut a = Arrangement::empty();
            let id = a.add_clip(0, 40 * B, B);
            let (k, flat) = (key(&a, 0), (AutoOwner::Track(a.lanes[0].id), "chip.duty".to_string()));
            set(&mut a, &k, &[(0, 15.0), (40 * B, 15.0), (40 * B, 5.0), (41 * B, 5.0), (41 * B, 15.0), (90 * B, 15.0)]);
            set(&mut a, &flat, &[(0, 2.0)]);
            a.selection = vec![id];
            for _ in 0..100 {
                assert!(a.nudge_selected(dir * 240));
            }
            assert!(a.automation.get(&k).unwrap().len() <= 8, "{:?}", a.automation.get(&k));
            assert_eq!(a.automation.get(&flat).unwrap().len(), 1, "{:?}", a.automation.get(&flat));
        }
    }

    /// One undo step restores everything a time command moved.
    #[test]
    fn b4_undo_restores_the_automation() {
        use crate::history::{Doc, History};
        let mut a = Arrangement::empty();
        let id = a.add_clip(0, 4 * B, B);
        let k = key(&a, 0);
        set(&mut a, &k, &dip());
        let p = engine::Params::default();
        let want = a.automation.envs.clone();
        a.selection = vec![id];
        for edit in [|a: &mut Arrangement| a.insert_time(B, B), |a: &mut Arrangement| a.delete_time(B, 2 * B), |a: &mut Arrangement| assert!(a.nudge_selected(240)), |a: &mut Arrangement| assert!(a.duplicate_track(0).is_some())] {
            let mut b = a.clone();
            let mut h = History::new(Doc::of(&b, 150.0, p));
            edit(&mut b);
            assert_ne!(b.automation.envs, want);
            h.commit(Doc::of(&b, 150.0, p));
            h.undo(Doc::of(&b, 150.0, p)).unwrap().apply_to(&mut b);
            assert_eq!(b.automation.envs, want);
        }
    }
}


#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transport {
    pub playing: bool,
    pub record_armed: bool,
    pub bpm: f32,
    pub playhead_ticks: f64,
    /// Loop end in ticks; playhead wraps here.
    pub loop_end_ticks: f64,
    /// Loop start in ticks (0 unless "loop this clip" is on).
    pub loop_start_ticks: f64,
}

impl Transport {
    pub const DEFAULT_BPM: f32 = 150.0;
    pub const MIN_BPM: f32 = 40.0;
    pub const MAX_BPM: f32 = 300.0;

    /// Bars.Beats.Sixteenths, 1-based, like "001.1.1".
    pub fn position_string(ticks: f64) -> String {
        let t = ticks.max(0.0) as u32;
        let bar = t / TICKS_PER_BAR + 1;
        let beat = (t % TICKS_PER_BAR) / PPQ + 1;
        let six = (t % PPQ) / (PPQ / 4) + 1;
        format!("{bar:03}.{beat}.{six}")
    }
}

/// Per-channel mock meter levels, written by the 60fps tick.
#[derive(Debug, PartialEq, Default)]
pub struct Meters {
    /// Per track (by index), resized as tracks come and go (`fit`).
    pub level: Vec<f32>,
    pub peak: Vec<f32>,
    pub peak_hold: Vec<f32>,
    /// 0..1 brightness of the track's light (pulses on note-on).
    pub light: Vec<f32>,
    /// The Main track's meter: the output level before the master gain
    /// (the fader's meter applies the gain, like a track's), 0..1.
    pub main: f32,
    /// Each track's held output peak (track id, linear: 1.0 = 0 dBFS) since
    /// its last reset (Batch 4b G8): the clip mark lights above 1.0 and holds
    /// until clicked; the mixer's PEAK readout shows it. Keyed by id, so it
    /// follows a track that moves.
    pub held: Vec<(u32, f32)>,
    /// Main's stereo meter (Batch 4b §7): left and right before the master
    /// gain, 0..1, and their peak holds.
    pub main_lr: (f32, f32),
    pub main_peak_lr: (f32, f32),
    /// Voices sounding per studio track (id, count): the mixer's VOICES n.
    pub voices: Vec<(u32, u16)>,
    /// Per track (by index): its clip mark is lit (`clipped`), computed once
    /// per tick by `mark_clips` so the views don't search `held` per frame.
    pub clip: Vec<bool>,
}

/// `clone_from` reuses the vectors (the meter tick builds its next state in
/// a kept buffer every frame; the derived one would allocate them anew).
impl Clone for Meters {
    fn clone(&self) -> Self {
        let mut m = Self::default();
        m.clone_from(self);
        m
    }

    fn clone_from(&mut self, o: &Self) {
        self.level.clone_from(&o.level);
        self.peak.clone_from(&o.peak);
        self.peak_hold.clone_from(&o.peak_hold);
        self.light.clone_from(&o.light);
        self.main = o.main;
        self.held.clone_from(&o.held);
        self.main_lr = o.main_lr;
        self.main_peak_lr = o.main_peak_lr;
        self.voices.clone_from(&o.voices);
        self.clip.clone_from(&o.clip);
    }
}

impl Meters {
    /// One entry per track.
    pub fn fit(&mut self, n: usize) {
        for v in [&mut self.level, &mut self.peak, &mut self.peak_hold, &mut self.light] {
            v.resize(n, 0.0);
        }
    }

    pub fn level_of(&self, i: usize) -> f32 {
        self.level.get(i).copied().unwrap_or(0.0)
    }

    /// Voices sounding on track `id` now.
    pub fn voices_of(&self, id: u32) -> u16 {
        self.voices.iter().find(|v| v.0 == id).map_or(0, |v| v.1)
    }

    /// Track `id`'s held peak (1.0 = 0 dBFS; 0 when reset or silent).
    pub fn held_of(&self, id: u32) -> f32 {
        // `held` is kept sorted by id.
        self.held.binary_search_by_key(&id, |h| h.0).map_or(0.0, |i| self.held[i].1)
    }

    /// Track `i`'s clip mark (as of the last `mark_clips`).
    pub fn clip_at(&self, i: usize) -> bool {
        self.clip.get(i).copied().unwrap_or(false)
    }

    /// Recomputes every track's clip mark, tracks in order by id.
    pub fn mark_clips(&mut self, ids: impl Iterator<Item = u32>) {
        let mut n = 0;
        for id in ids {
            let lit = self.clipped(id);
            if n < self.clip.len() {
                self.clip[n] = lit;
            } else {
                self.clip.push(lit);
            }
            n += 1;
        }
        self.clip.truncate(n);
    }

    /// Track `i`'s clip mark off now (its held peak was just reset).
    pub fn unmark_clip(&mut self, i: usize) {
        if let Some(c) = self.clip.get_mut(i) {
            *c = false;
        }
    }

    /// Whether track `id`'s clip mark is lit: it went over 0 dBFS since its
    /// last reset.
    pub fn clipped(&self, id: u32) -> bool {
        self.held_of(id) > 1.0
    }

    /// Raises track `id`'s held peak to `v` (it only goes up until a reset).
    pub fn hold(&mut self, id: u32, v: f32) {
        debug_assert!(self.held.windows(2).all(|w| w[0].0 < w[1].0), "held stays sorted by id");
        match self.held.binary_search_by_key(&id, |h| h.0) {
            Ok(i) => self.held[i].1 = self.held[i].1.max(v),
            Err(i) if v > 0.0 => self.held.insert(i, (id, v)),
            Err(_) => {}
        }
    }

    /// Clears track `id`'s held peak (a click on its clip mark or PEAK).
    pub fn reset_held(&mut self, id: u32) {
        self.held.retain(|h| h.0 != id);
    }

    pub fn light_of(&self, i: usize) -> f32 {
        self.light.get(i).copied().unwrap_or(0.0)
    }
}

/// Most dials any channel shows (pulse: duty, volume, envelope, sweep, rate).
pub const MAX_DIALS: usize = 5;

/// What a dial can do right now. The rule: no control may look like it does
/// something when it doesn't (STABILIZE_PROMPT.md §A4.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DialState {
    /// A label that replaces the spec's (Volume reads "Decay" in the
    /// hardware decay modes, where V is the decay speed).
    pub label: Option<&'static str>,
    /// Inert, and why ("set by instrument"): the value is kept and saved, and
    /// applies again when the instrument stops overriding it.
    pub locked: Option<&'static str>,
}

/// The dial states for `lane`, given its controls and instrument.
pub fn dial_states(lane: usize, params: &engine::Params, inst: Option<&crate::instruments::LaneInstrument>) -> [DialState; MAX_DIALS] {
    use chip::instrument::{Instrument, Seq};
    // A macro overrides a control if the instrument has it; for a kit, only
    // if every drum has it (otherwise the control still shapes some drums).
    let overrides = |which: fn(&Instrument) -> &Seq| -> Option<&'static str> {
        let i = inst?;
        if i.is_kit() {
            (!i.kit.is_empty() && i.kit.iter().all(|k| !which(&k.inst).is_empty())).then_some("set by kit")
        } else {
            (!which(&i.inst).is_empty()).then_some("set by instrument")
        }
    };
    let vol_macro = overrides(|i| &i.volume);
    let duty_macro = overrides(|i| &i.duty);
    let mut out = [DialState::default(); MAX_DIALS];
    for (slot, (pid, _)) in lane_dials(lane).into_iter().enumerate() {
        out[slot] = match pid {
            ParamId::Duty | ParamId::NoiseMode => DialState { label: None, locked: duty_macro },
            ParamId::Envelope => DialState { label: None, locked: vol_macro },
            ParamId::Volume if vol_macro.is_none() && params.get(lane, ParamId::Envelope) != 0 => {
                DialState { label: Some("Decay"), locked: None }
            }
            _ => DialState::default(),
        };
    }
    out
}

/// How a dial shows its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fmt {
    Int,
    PulseDuty,
    Vrc6Duty,
    Envelope,
    Sweep,
    NoiseMode,
    NoisePeriod,
    Sample,
    OnOff,
    SawRate,
    /// Unison voices ("1 voice", "3 voices").
    Voices,
    /// Cents ("0 cents", "15 cents"; BA23: not "ct").
    Cents,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DialSpec {
    pub label: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    /// Discrete steps (0 = continuous).
    pub steps: u32,
    pub fmt: Fmt,
}

impl DialSpec {
    pub fn format(&self, v: f32) -> String {
        let i = v.round() as i32;
        match self.fmt {
            Fmt::Int => format!("{i}"),
            Fmt::Voices if i == 1 => "1 voice".into(),
            Fmt::Voices => format!("{i} voices"),
            Fmt::Cents => format!("{i} cents"),
            Fmt::PulseDuty => ["12.5%", "25%", "50%", "75%"][i.clamp(0, 3) as usize].into(),
            Fmt::Vrc6Duty if i >= 8 => "digi".into(),
            Fmt::Vrc6Duty => format!("{}/16", i + 1),
            Fmt::Envelope => ["const", "decay", "loop"][i.clamp(0, 2) as usize].into(),
            Fmt::Sweep if i == 0 => "off".into(),
            Fmt::Sweep if i < 0 => format!("up {}", -i),
            Fmt::Sweep => format!("down {i}"),
            Fmt::NoiseMode => ["long", "short"][i.clamp(0, 1) as usize].into(),
            Fmt::NoisePeriod if i < 0 => "note".into(),
            Fmt::NoisePeriod => format!("{i}"),
            Fmt::Sample if i < 0 => "note".into(),
            Fmt::Sample => sample_name(i as usize).into(),
            Fmt::OnOff => if i != 0 { "on" } else { "off" }.into(),
            Fmt::SawRate if i > 42 => format!("{i} wrap"),
            Fmt::SawRate => format!("{i}"),
        }
    }

    pub fn to_norm(&self, v: f32) -> f32 {
        ((v - self.min) / (self.max - self.min)).clamp(0.0, 1.0)
    }

    pub fn from_norm(&self, n: f32) -> f32 {
        let v = self.min + n.clamp(0.0, 1.0) * (self.max - self.min);
        if self.steps > 0 {
            let step = (self.max - self.min) / self.steps as f32;
            self.min + ((v - self.min) / step).round() * step
        } else {
            v
        }
    }
}

fn sample_name(i: usize) -> &'static str {
    ["Kick", "Snare", "Tom", "Crash"].get(i).copied().unwrap_or("?")
}

/// The dials a lane really has (hardware controls only), in display order.
pub fn lane_dials(lane: usize) -> Vec<(ParamId, DialSpec)> {
    ParamId::for_lane(lane)
        .iter()
        .map(|&p| {
            let (lo, hi, def) = p.range(lane);
            let (label, fmt) = match p {
                ParamId::Duty if lane >= 5 => ("Duty", Fmt::Vrc6Duty),
                ParamId::Duty => ("Duty", Fmt::PulseDuty),
                ParamId::Volume => ("Volume", Fmt::Int),
                ParamId::Envelope => ("Envelope", Fmt::Envelope),
                ParamId::Sweep => ("Sweep", Fmt::Sweep),
                ParamId::SweepRate => ("Sweep rate", Fmt::Int),
                ParamId::NoiseMode => ("Mode", Fmt::NoiseMode),
                ParamId::NoisePeriod => ("Period", Fmt::NoisePeriod),
                ParamId::Sample => ("Sample", Fmt::Sample),
                ParamId::Rate if lane == 7 => ("Rate", Fmt::SawRate),
                ParamId::Rate => ("Rate", Fmt::Int),
                ParamId::Loop => ("Loop", Fmt::OnOff),
            };
            (
                p,
                DialSpec {
                    label,
                    min: lo as f32,
                    max: hi as f32,
                    default: def as f32,
                    steps: (hi - lo) as u32,
                    fmt,
                },
            )
        })
        .collect()
}

/// Engine status for the F3 overlay and the error line.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct AudioStats {
    pub device: String,
    pub running: bool,
    pub filter: &'static str,
    /// The filter follows the chip (false once the user picks one with F7).
    pub filter_auto: bool,
    pub frames_per_cb: u32,
    pub latency_ms: f32,
    pub cb_mean: f32,
    pub cb_p99: f32,
    pub cb_max: f32,
    pub underruns: u64,
    pub overruns: u64,
    pub edits: u64,
    pub edit_tick_ms: f32,
}

/// The project's hardware target (format 12; the hardware profile before):
/// `crate::target`.
pub use crate::target::Target;

/// Debug overlay stats (F3).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct FrameStats {
    pub visible: bool,
    /// Active frame-rate cap and the display's refresh rate, for the header line.
    pub cap: FrameCap,
    pub display_hz: Option<f64>,
    /// Smoothed interval between presented frames, ms.
    pub frame_ms: f32,
    /// Worst presented-frame interval in the last second, ms.
    pub worst_ms: f32,
    /// Smoothed per-phase UI-thread time, ms, in `PHASE_NAMES` order.
    pub phases_ms: [f32; 7],
    /// Smoothed per-view custom draw time, ms, in `perf::SPANS` order.
    pub spans_ms: [f32; crate::perf::SPANS.len()],
    /// Process CPU, % of one core (all threads, incl. the GL driver's).
    pub cpu_percent: f32,
    pub clip_count: usize,
    pub frames: u64,
    /// Playing frames in the last second whose playhead came from the audio
    /// clock, and from the UI's own fallback clock (no stream, or a command
    /// in flight; ENGINE.md §5).
    pub clock_audio: u32,
    pub clock_local: u32,
}

pub const PHASE_NAMES: [&str; 7] = [
    "events",
    "style",
    "layout",
    "mk-current",
    "draw",
    "flush",
    "present",
];

/// Frame-rate cap (F6 cycles 60 → 120 → off; start value from
/// `CARTWAVE_FPS_CAP=60|120|off`).
///
/// The default is 60 fps (decided after PERF-macos.md §6): half the CPU and
/// energy of anything else on a 320 Hz display, with the most even cadence.
/// 120 is the opt-in "smooth motion" setting. `Off` presents as often as vsync
/// allows. The former "display rate" setting measured strictly worse than 120
/// and was removed; `display` is accepted as an alias for `off`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FrameCap {
    Off,
    #[default]
    Fps60,
    Fps120,
}

impl FrameCap {
    pub fn from_env() -> Self {
        Self::parse(crate::dev::var("CARTWAVE_FPS_CAP").as_deref())
    }

    /// From Settings > Display (60, 120; 0 = off, dev mode only). In dev
    /// mode `CARTWAVE_FPS_CAP` overrides it (the benchmarks set it).
    pub fn from_setting(fps: u32) -> Self {
        if crate::dev::var("CARTWAVE_FPS_CAP").is_some() {
            return Self::from_env();
        }
        match fps {
            120 => Self::Fps120,
            0 if crate::dev::enabled() => Self::Off,
            _ => Self::Fps60,
        }
    }

    fn parse(v: Option<&str>) -> Self {
        match v {
            Some("off" | "display") => Self::Off,
            Some("120") => Self::Fps120,
            _ => Self::Fps60,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Fps60 => Self::Fps120,
            Self::Fps120 => Self::Off,
            Self::Off => Self::Fps60,
        }
    }

    /// The frame-rate limit to request from the backend.
    pub fn max_fps(self) -> Option<f64> {
        match self {
            Self::Off => None,
            Self::Fps60 => Some(60.0),
            Self::Fps120 => Some(120.0),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Fps60 => "60",
            Self::Fps120 => "120",
        }
    }
}

#[cfg(test)]
mod meters_tests {
    use super::*;

    /// Batch 4c §2: held peaks stay keyed by id (in id order, for the binary
    /// search) whatever order tracks report in; the clip marks are per track
    /// index and a reset turns one off at once.
    #[test]
    fn held_peaks_and_clip_marks() {
        let mut m = Meters::default();
        for (id, v) in [(9, 0.5), (3, 1.2), (7, 0.0), (5, 0.9), (3, 0.4), (9, 1.5)] {
            m.hold(id, v);
        }
        assert_eq!(m.held, vec![(3, 1.2), (5, 0.9), (9, 1.5)], "sorted, maxima kept, silence not stored");
        m.mark_clips([5, 3, 9, 7].into_iter());
        assert_eq!(m.clip, vec![false, true, true, false]);
        assert_eq!((m.clip_at(1), m.clip_at(9)), (true, false));
        m.reset_held(3);
        m.unmark_clip(1);
        assert_eq!((m.held_of(3), m.clip_at(1)), (0.0, false));
        m.mark_clips([9].into_iter());
        assert_eq!(m.clip, vec![true], "fewer tracks: the marks follow");
        let mut c = Meters::default();
        c.clone_from(&m);
        assert_eq!(c, m);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dials_say_when_the_instrument_overrides_them() {
        use crate::instruments::LaneInstrument;
        let p = engine::Params::default();
        let slot = |lane: usize, id: ParamId| lane_dials(lane).iter().position(|d| d.0 == id).unwrap();
        // Raw channel: everything live; pulse Volume is a level (constant envelope).
        let raw = LaneInstrument::plain();
        let st = dial_states(0, &p, Some(&raw));
        assert!(st.iter().all(|d| d.locked.is_none()));
        assert_eq!(st[slot(0, ParamId::Volume)].label, None);
        // A preset with a duty macro and a volume macro locks Duty and Envelope.
        let cello = LaneInstrument::named("Cello");
        assert!(!cello.inst.duty.is_empty() && !cello.inst.volume.is_empty());
        let st = dial_states(5, &p, Some(&cello));
        assert_eq!(st[slot(5, ParamId::Duty)].locked, Some("set by instrument"));
        assert_eq!(st[slot(5, ParamId::Volume)].locked, None, "the channel volume always works");
        let st = dial_states(0, &p, Some(&cello));
        assert_eq!(st[slot(0, ParamId::Envelope)].locked, Some("set by instrument"));
        // Decay envelope without a volume macro: the Volume dial is the decay speed.
        let mut q = p;
        q.set(0, ParamId::Envelope, 1);
        assert_eq!(dial_states(0, &q, Some(&raw))[slot(0, ParamId::Volume)].label, Some("Decay"));
        // A kit locks only what every drum overrides.
        let kit = LaneInstrument::named("Standard Kit");
        assert!(kit.is_kit());
        let all_vol = kit.kit.iter().all(|k| !k.inst.volume.is_empty());
        assert_eq!(dial_states(3, &p, Some(&kit))[slot(3, ParamId::Envelope)].locked.is_some(), all_vol);
    }


    #[test]
    fn frame_cap_default_and_aliases() {
        assert_eq!(FrameCap::default(), FrameCap::Fps60);
        assert_eq!(FrameCap::parse(None), FrameCap::Fps60);
        assert_eq!(FrameCap::parse(Some("120")), FrameCap::Fps120);
        assert_eq!(FrameCap::parse(Some("off")), FrameCap::Off);
        assert_eq!(FrameCap::parse(Some("display")), FrameCap::Off);
        let mut c = FrameCap::default();
        let cycle: Vec<_> = (0..3).map(|_| { c = c.next(); c }).collect();
        assert_eq!(cycle, [FrameCap::Fps120, FrameCap::Off, FrameCap::Fps60]);
    }

    fn clip(id: u32, lane: usize, start: u32, len: u32) -> Clip {
        // One note per quarter, absolute pitch = 60 + quarter index.
        let notes = (0..len / PPQ)
            .map(|q| Note::new(q + 1, q * PPQ, PPQ / 2, 60 + q as u8))
            .collect();
        Clip::new(id, lane, start, len, format!("c{id}"), notes)
    }

    fn arr(clips: Vec<Clip>) -> Arrangement {
        let next_id = clips.iter().map(|c| c.id).max().unwrap_or(0) + 1;
        Arrangement {
            clips: clips.into_iter().map(Arc::new).collect(),
            next_id,
            ..Arrangement::empty()
        }
    }

    fn spans(a: &Arrangement, lane: usize) -> Vec<(u32, u32, u32)> {
        let mut v: Vec<_> = a
            .clips
            .iter()
            .filter(|c| c.lane == lane)
            .map(|c| (c.id, c.start_ticks, c.end_ticks()))
            .collect();
        v.sort_by_key(|x| x.1);
        v
    }

    #[test]
    fn newer_clip_trims_end_and_start() {
        let q = PPQ;
        let mut a = arr(vec![clip(1, 0, 0, 8 * q), clip(2, 0, 12 * q, 8 * q), clip(3, 0, 6 * q, 8 * q)]);
        a.resolve_overlaps(&[3]);
        assert_eq!(spans(&a, 0), [(1, 0, 6 * q), (3, 6 * q, 14 * q), (2, 14 * q, 20 * q)]);
        // Notes keep their song positions: clip 2 lost its first two quarters.
        let c2 = a.clip(2).unwrap();
        assert_eq!(c2.notes.first().map(|n| (n.start, n.pitch)), Some((0, 62)));
    }

    #[test]
    fn dropped_in_the_middle_splits() {
        let q = PPQ;
        let mut a = arr(vec![clip(1, 0, 0, 16 * q), clip(2, 0, 4 * q, 4 * q)]);
        a.resolve_overlaps(&[2]);
        let s = spans(&a, 0);
        assert_eq!(s.len(), 3);
        assert_eq!((s[0].1, s[0].2), (0, 4 * q));
        assert_eq!(s[1], (2, 4 * q, 8 * q));
        assert_eq!((s[2].1, s[2].2), (8 * q, 16 * q));
        assert!(s[2].0 > 2, "the right part is a new clip");
        let right = a.clip(s[2].0).unwrap();
        assert_eq!(right.notes.first().map(|n| (n.start, n.pitch)), Some((0, 68)));
    }

    #[test]
    fn covered_clip_is_removed_other_lanes_untouched() {
        let q = PPQ;
        let mut a = arr(vec![clip(1, 0, 2 * q, 2 * q), clip(2, 0, 0, 8 * q), clip(3, 1, 0, 8 * q)]);
        a.selection = vec![1];
        a.resolve_overlaps(&[2]);
        assert_eq!(spans(&a, 0), [(2, 0, 8 * q)]);
        assert_eq!(spans(&a, 1), [(3, 0, 8 * q)]);
        assert!(a.selection.is_empty(), "removed clips leave the selection");
    }

    #[test]
    fn snapshot_never_overlaps_while_dragging() {
        let q = PPQ;
        let mut a = arr(vec![clip(1, 0, 0, 8 * q), clip(2, 0, 4 * q, 8 * q)]);
        // Mid-drag: clip 2 overlaps clip 1, the model isn't trimmed yet...
        a.editing = vec![2];
        let snap = a.song_snapshot(crate::state::Target::FamicomVrc6, 1);
        assert_eq!(a.clips.len(), 2);
        assert_eq!(a.clip(1).unwrap().len_ticks, 8 * q);
        // ...but the engine hears clip 2 winning.
        for w in snap.lanes[0].windows(2) {
            assert!(w[0].end <= w[1].start, "{w:?}");
        }
        let last_of_1 = snap.lanes[0].iter().rfind(|n| n.start < 4 * q).unwrap();
        assert!(last_of_1.end <= 4 * q);
    }

    #[test]
    fn content_key_ignores_selection_and_view() {
        let mut a = arr(vec![clip(1, 0, 0, 8 * PPQ)]);
        let k = a.content_key(crate::state::Target::FamicomVrc6);
        a.selection = vec![1];
        a.view.scroll_ticks = 100.0;
        assert_eq!(a.content_key(crate::state::Target::FamicomVrc6), k);
        a.clip_mut(1).unwrap().start_ticks += 240;
        assert_ne!(a.content_key(crate::state::Target::FamicomVrc6), k);
    }
}

/// The piano roll's state: which clip is open, its view, and the note
/// selection. Not part of undo or the file.
#[derive(Clone, Debug, PartialEq)]
pub struct PianoState {
    /// The open clip (`None`: the device panel is shown).
    pub clip: Option<u32>,
    pub grid: crate::notes::Grid,
    /// Page the view along with the playhead while playing.
    pub follow: bool,
    /// Playback loops over the open clip.
    pub loop_clip: bool,
    /// Selected note ids (in the open clip).
    pub sel: Vec<u32>,
    /// Logical px per tick.
    pub px_per_tick: f64,
    /// Tick (relative to the clip start) at the grid's left edge.
    pub scroll_ticks: f64,
    /// Piano-row height, logical px: 8 … 32 in 4 px steps (Alt / Option +
    /// wheel; H fits). The view never draws rows shorter than what fills the
    /// grid (`piano_roll::Map`).
    pub row_h: f32,
    /// Rows scrolled down from the highest row shown (the channel's highest
    /// playable note, or a higher note of the clip).
    pub top: f32,
    /// Where a click in the piano roll's ruler put the insert point (tick
    /// in the clip): the next paste lands there (BA2, PR-47; Live pastes at
    /// the insert marker).
    pub paste_at: Option<u32>,
    /// The clip shown last (kept while the piano roll is closed): reopening
    /// it keeps its note selection (BA2, PR-60).
    pub last_clip: Option<u32>,
    /// Centre this row (0 = bottom) on the next draw, until the view is
    /// scrolled: opening a clip centres its notes (BA2, PR-17).
    pub centre_row: Option<u32>,
    /// Grid width in logical px (written by the view; used to follow).
    pub width_px: f32,
    /// Hover read-out: the row's note, period and tuning error.
    pub hover: String,
    /// The lane's Volume control, drawn for notes without their own volume.
    pub lane_volume: u8,
    /// Draw Mode (B, R5): a click draws a note; off, a click selects, a drag
    /// selects several and a double-click adds or deletes a note (P1–P4).
    pub draw: bool,
    /// Earlier zooms (Z / X in the piano roll): (px per tick, scroll).
    pub zoom_back: Vec<(f64, f64)>,
    /// Fit the view to the clip on the next draw, once the view has its
    /// size (MS3, F9: a clip opens fitted, as Live's).
    pub fit_pending: bool,
}

impl Default for PianoState {
    fn default() -> Self {
        Self {
            clip: None,
            grid: crate::notes::Grid::Sixteenth,
            follow: true,
            loop_clip: false,
            sel: Vec::new(),
            // One bar = 256 logical px.
            px_per_tick: Self::DEFAULT_PX_PER_BAR / TICKS_PER_BAR as f64,
            scroll_ticks: 0.0,
            row_h: 12.0,
            top: 0.0,
            centre_row: None,
            last_clip: None,
            paste_at: None,
            width_px: 800.0,
            hover: String::new(),
            lane_volume: 12,
            draw: false,
            zoom_back: Vec::new(),
            fit_pending: false,
        }
    }
}

impl PianoState {
    pub const MIN_PX_PER_BAR: f64 = 32.0;
    pub const MAX_PX_PER_BAR: f64 = 4096.0;
    /// The zoom a clip opens at (one bar = 256 logical px).
    pub const DEFAULT_PX_PER_BAR: f64 = 256.0;
    /// Piano-row heights (BA2): 8 … 32 logical px, in 4 px steps.
    pub const ROW_H_MIN: f32 = 8.0;
    pub const ROW_H_MAX: f32 = 32.0;
    pub const ROW_H_STEP: f32 = 4.0;
    /// How far past the clip's end the view may scroll: the end never moves
    /// left of three quarters of the width (BA2, PR-13).
    pub const END_ROOM: f64 = 0.25;

    /// Visible ticks across the grid.
    pub fn visible_ticks(&self) -> f64 {
        self.width_px.max(64.0) as f64 / self.px_per_tick
    }

    /// The time zoom's range, px per tick: out until the whole clip fits
    /// (with the zoom-to-fit margin; a short clip: to the zoom it opens at),
    /// in to `MAX_PX_PER_BAR`.
    pub fn ppt_range(&self, clip_len: u32) -> (f64, f64) {
        let tpb = TICKS_PER_BAR as f64;
        let hi = Self::MAX_PX_PER_BAR / tpb;
        let fit = self.width_px.max(64.0) as f64 / (clip_len.max(1) as f64 * 1.08);
        (fit.min(Self::DEFAULT_PX_PER_BAR / tpb).min(hi), hi)
    }

    /// The largest time scroll for a clip of `clip_len` ticks.
    pub fn max_scroll(&self, clip_len: u32) -> f64 {
        Self::max_scroll_for(clip_len, self.visible_ticks())
    }

    /// The largest time scroll for a clip of `clip_len` ticks in a view
    /// `vis` ticks wide: none while the whole clip fits (so no scroll bar,
    /// as the OS scroll bars do), else until the end reaches three quarters
    /// of the width (`END_ROOM`).
    pub fn max_scroll_for(clip_len: u32, vis: f64) -> f64 {
        let len = clip_len as f64;
        if len <= vis {
            return 0.0;
        }
        (len + vis * Self::END_ROOM - vis).max(0.0)
    }

    /// The margin a time fit leaves after the fitted span (W, Z, a
    /// double-click on the ruler, a clip opening).
    pub const FIT_MARGIN: f64 = 1.08;

    /// Fits time to the whole clip in a grid `grid_w` logical px wide, from
    /// its start (MS3, F9; Live opens a clip with its length in view): the
    /// zoom the ruler's double-click gives.
    pub fn fit_clip(&mut self, clip_len: u32, grid_w: f32) {
        self.width_px = grid_w;
        self.px_per_tick = grid_w.max(64.0) as f64 / (clip_len.max(1) as f64 * Self::FIT_MARGIN);
        self.scroll_ticks = 0.0;
        self.settle_time(clip_len);
    }

    /// Keeps the time zoom and scroll inside their limits (every user
    /// change goes through this, so the stored values never overshoot and
    /// the way back has no dead notches).
    pub fn settle_time(&mut self, clip_len: u32) {
        let (lo, hi) = self.ppt_range(clip_len);
        self.px_per_tick = self.px_per_tick.clamp(lo, hi);
        self.scroll_ticks = self.scroll_ticks.clamp(0.0, self.max_scroll(clip_len));
    }
}

/// Lane height in the arrangement: normal, and compact while the piano roll
/// is open (so the piano roll gets the room; PIANOROLL.md §2).
/// A track row's pitch: 72 px plus its 1 px hairline (Option D).
pub const LANE_H_NORMAL: f32 = 73.0;
/// Lane viewport height (below the ruler) while the piano roll is open: the
/// default (four lanes) and the smallest the split handle allows (one lane).
/// Lanes keep their full height and scroll vertically.
pub const PIANO_PANE_DEFAULT: f32 = 4.0 * LANE_H_NORMAL;
pub const PIANO_PANE_MIN: f32 = LANE_H_NORMAL;
/// The rows a short window keeps in view above the open bottom panel: the
/// piano roll split's default (MS11; Melody, Harmony, Bass and Drums).
pub const FIT_ROWS: usize = 4;

/// The tallest a row may show in a short window (MS11, the song's step 4.1 on
/// a laptop): with `lanes_h` the lanes' height above the open bottom panel,
/// `Some` height (a whole step, `fit_row_h`) that lets `FIT_ROWS` rows fit
/// it when rows of the default height don't; `None` when they do. It follows
/// the window only, never whether the panel is open, so a click that opens
/// the panel moves no row (a double-click's second click lands on the same
/// row). Live's Optimize Arrangement Height (H), done for the window.
pub fn short_window_cap(lanes_h: f32) -> Option<f32> {
    (lanes_h < FIT_ROWS as f32 * LANE_H_NORMAL).then(|| fit_row_h(lanes_h, FIT_ROWS))
}

/// Whether a short window's rows fit to the bottom panel open or closed
/// (MS13): to the panel as it is, but only once it has stayed so for the
/// platform's double-click interval with no mouse button held. A click that
/// opens or closes the panel moves no row before a double-click's second
/// click can land (MS9/F18); a moment later the rows fit above the open panel,
/// or get their own height back when it closes, as Live's Optimize Height
/// fits the tracks to the Arrangement's height (manual 6.1).
#[derive(Debug, Default, Clone, Copy)]
pub struct PanelFit {
    /// The panel as last seen (`None`: not yet).
    seen: Option<bool>,
    /// The panel the rows fit to now.
    fit: bool,
    /// While set, the rows keep fitting to `fit` until this moment.
    hold: Option<std::time::Instant>,
}

impl PanelFit {
    /// The panel the rows fit to at `now`, with the panel `open` now, a mouse
    /// button `held` or not, and `dbl` the double-click interval. The first
    /// call fits to the panel at once (a project opening, the first frame).
    pub fn step(&mut self, open: bool, held: bool, now: std::time::Instant, dbl: std::time::Duration) -> bool {
        match self.seen {
            None => self.fit = open,
            Some(was) if was != open => self.hold = Some(now + dbl),
            _ => {}
        }
        self.seen = Some(open);
        if let Some(t) = self.hold {
            if held {
                self.hold = Some(t.max(now + dbl));
            } else if now >= t {
                self.hold = None;
            }
        }
        if self.hold.is_none() {
            self.fit = open;
        }
        self.fit
    }

    /// A mouse press at `now`: while the rows wait, they wait a double-click
    /// interval from it (the press may start a double-click).
    pub fn press(&mut self, now: std::time::Instant, dbl: std::time::Duration) {
        if let Some(t) = self.hold {
            self.hold = Some(t.max(now + dbl));
        }
    }

    /// The panel the rows fit to now (the last `step`'s answer).
    pub fn fit(&self) -> bool {
        self.fit
    }

    /// Whether the rows are waiting for the panel to stay as it is.
    pub fn waiting(&self) -> bool {
        self.hold.is_some()
    }
}

impl Arrangement {
    /// New clips' colours (Settings ▸ Editing ▸ New clip colour): with
    /// `random`, each gets a palette colour distinct from the clips next to
    /// it on its track and from the track's colour; else the track's
    /// (no colour of its own).
    pub fn colour_new_clips(&mut self, ids: &[u32], random: bool) {
        if !random {
            return;
        }
        for id in ids {
            let Some((lane, start, end)) = self.clip(*id).map(|c| (c.lane, c.start_ticks, c.end_ticks())) else { continue };
            let track = self.lanes[lane].color;
            // The nearest clip before and after on the track.
            let mut before: Option<(u32, Rgba)> = None;
            let mut after: Option<(u32, Rgba)> = None;
            for c in self.clips.iter().filter(|c| c.lane == lane && c.id != *id) {
                let col = c.color.unwrap_or(track);
                if c.end_ticks() <= start && before.is_none_or(|(e, _)| c.end_ticks() > e) {
                    before = Some((c.end_ticks(), col));
                }
                if c.start_ticks >= end && after.is_none_or(|(s, _)| c.start_ticks < s) {
                    after = Some((c.start_ticks, col));
                }
            }
            let near: Vec<Rgba> = before.into_iter().chain(after).map(|(_, c)| c).collect();
            let pick = crate::theme::palette::next_clip_color(&near, track, false);
            if let Some(c) = self.clip_mut(*id) {
                c.color = Some(pick);
            }
        }
    }
}

/// The volume fader's thumb centre, px from the well's top, for `db` on a
/// well `len` px long (polish 2 §3/§4: `round((1 − pos) · len)`).
pub fn fader_y(db: f32, len: f32) -> f32 {
    ((1.0 - db_to_pos(db)) * len).round()
}

/// The post-fader meter's fill height (px from the well's bottom) for a
/// pre-fader `level` (0..1 of full scale) and the track's `db`, on the
/// fader's own dB scale, never past the thumb's centre.
pub fn meter_fill(level: f32, db: f32, len: f32) -> f32 {
    let post = gain_to_db(level.clamp(0.0, 1.0) * db_to_gain(db));
    let fill = (db_to_pos(post) * len).round();
    fill.min(len - fader_y(db, len)).max(0.0)
}

/// The dB scale marks beside a tall fader (polish 2 §4: rows ≥ 96 px):
/// 0, −6, −12 and −24 dB, as (tick y from the well's top, label, shown). A
/// label closer than 12 px to the last shown one is skipped; ticks stay.
pub const SCALE_MIN_ROW_H: f32 = 96.0;
pub const SCALE_MARKS: [f32; 4] = [0.0, -6.0, -12.0, -24.0];
pub fn scale_marks(len: f32) -> Vec<(f32, &'static str, bool)> {
    let mut out = Vec::new();
    let mut last: Option<f32> = None;
    for (db, label) in SCALE_MARKS.iter().zip(["0", "6", "12", "24"]) {
        let y = fader_y(*db, len);
        let show = last.is_none_or(|l| (y - l).abs() >= 12.0);
        if show {
            last = Some(y);
        }
        out.push((y, label, show));
    }
    out
}

#[cfg(test)]
mod fader_tests {
    use super::*;

    /// Polish 2 §3: the dB scale, its round trip and the meter rule.
    #[test]
    fn db_scale_round_trips() {
        assert_eq!(db_to_pos(f32::NEG_INFINITY), 0.0);
        assert_eq!(db_to_pos(-48.0), 0.0);
        assert!((db_to_pos(0.0) - 48.0 / 54.0).abs() < 1e-6);
        assert_eq!(db_to_pos(6.0), 1.0);
        assert_eq!(db_to_pos(12.0), 1.0, "clamped");
        assert_eq!(pos_to_db(0.0), f32::NEG_INFINITY);
        for db in [-47.5f32, -24.0, -6.0, -2.2, 0.0, 2.5, 6.0] {
            assert!((pos_to_db(db_to_pos(db)) - db).abs() < 1e-4, "{db}");
        }
        assert_eq!(db_to_gain(0.0), 1.0);
        assert_eq!(db_to_gain(f32::NEG_INFINITY), 0.0);
        assert!((db_to_gain(6.0) - 1.9953).abs() < 1e-3 && db_to_gain(9.0) <= 2.0);
        assert!((gain_to_db(db_to_gain(-3.0)) + 3.0).abs() < 1e-4);
        // The mockup's 144 / 240 px rows: −1.3 dB → thumb centre 15, −3.1 → 35.
        assert_eq!(fader_y(-1.3, 112.0), 15.0);
        assert_eq!(fader_y(-3.1, 208.0), 35.0);
        assert_eq!(fader_y(-2.2, 40.0), 6.0);
    }

    #[test]
    fn meter_never_passes_the_thumb() {
        for db in [f32::NEG_INFINITY, -30.0, -6.0, 0.0, 3.0, 6.0] {
            for level in [0.0, 0.2, 0.5, 0.9, 1.0, 1.5] {
                for len in [40.0, 64.0, 112.0, 268.0] {
                    let f = meter_fill(level, db, len);
                    assert!(f >= 0.0 && f <= len - fader_y(db, len), "{db} {level} {len}: {f}");
                }
            }
        }
        // Full level at 0 dB reaches the 0 dB mark, where the gradient turns hot.
        assert_eq!(meter_fill(1.0, 0.0, 54.0), 48.0);
    }

    #[test]
    fn value_parsing() {
        assert_eq!(parse_db("-3"), Some(-3.0));
        assert_eq!(parse_db("-3 dB"), Some(-3.0));
        assert_eq!(parse_db("\u{2212}3"), Some(-3.0));
        assert_eq!(parse_db("+2.5"), Some(2.5));
        assert_eq!(parse_db("-inf"), Some(f32::NEG_INFINITY));
        assert_eq!(parse_db("\u{2212}inf dB"), Some(f32::NEG_INFINITY));
        assert_eq!(parse_db("12"), Some(6.0), "clamped");
        assert_eq!(parse_db("-200"), Some(VOL_DB_MIN_TYPED));
        assert_eq!(parse_db("loud"), None);
        assert_eq!(parse_db(""), None);
        assert_eq!(format_db(-2.2), "\u{2212}2.2 dB");
        assert_eq!(format_db(-0.04), "0.0 dB");
        assert_eq!(format_db(f32::NEG_INFINITY), "\u{2212}inf dB");
        // A positive volume carries its "+" (BA18): "+2.0" next to "−6.0" and "0.0".
        assert_eq!(format_db(2.5), "+2.5 dB");
        assert_eq!(format_db(2.0), "+2.0 dB");
        assert_eq!(format_db(0.04), "0.0 dB");
        assert_eq!(format_db(0.0), "0.0 dB");
        assert_eq!(format_db(6.0), "+6.0 dB");
        assert_eq!(parse_db(&format_db(2.5)), Some(2.5), "the shown text types back");
        assert_eq!(parse_pan("C"), Some(0));
        assert_eq!(parse_pan("0"), Some(0));
        assert_eq!(parse_pan("25L"), Some(-25));
        assert_eq!(parse_pan("30r"), Some(30));
        assert_eq!(parse_pan("-25"), Some(-25));
        assert_eq!(parse_pan("+25"), Some(25));
        assert_eq!(parse_pan("80R"), Some(50), "clamped");
        assert_eq!(parse_pan("L"), None);
        assert_eq!(parse_pan("x"), None);
        for v in [-50i8, -13, 0, 15, 50] {
            assert_eq!(parse_pan(&format_pan(v)), Some(v));
        }
        assert_eq!(clamp_row_h(10.0), ROW_H_MIN);
        assert_eq!((ROW_H_MIN, ROW_H_DEFAULT), (24.0, 72.0), "BA16: a name strip; new tracks stay 72");
        assert_eq!(clamp_row_h(145.0), 144.0);
        assert_eq!(clamp_row_h(999.0), 300.0);
    }

    /// Polish 2 §4: marks at 0/6/12/24; a label under 12 px from the last
    /// shown one is skipped (the mockup's 144 and 240 px rows show all four).
    #[test]
    fn scale_marks_skip_crowded_labels() {
        let m = scale_marks(112.0);
        assert_eq!(m.iter().map(|m| m.0).collect::<Vec<_>>(), vec![12.0, 25.0, 37.0, 62.0]);
        assert!(m.iter().all(|m| m.2));
        let m = scale_marks(64.0); // a 96 px row
        assert_eq!(m.iter().map(|m| m.2).collect::<Vec<_>>(), vec![true, false, true, true]);
    }

    #[test]
    fn rows_have_their_own_heights() {
        let mut a = Arrangement::empty();
        a.lanes[1].height = 144.0;
        assert_eq!(a.lane_top(0), 0.0);
        assert_eq!(a.lane_top(1), 73.0);
        assert_eq!(a.lane_top(2), 73.0 + 145.0);
        assert_eq!(a.lane_at(72.9), Some(0));
        assert_eq!(a.lane_at(73.0), Some(1));
        assert_eq!(a.lane_at(217.9), Some(1));
        assert_eq!(a.lane_at(218.0), Some(2));
        assert_eq!(a.lane_at(-1.0), None);
        assert_eq!(a.lane_at(1.0e6), None);
        assert_eq!(a.lane_at_clamped(1.0e6), 7);
        assert_eq!(a.lanes_height(), 7.0 * 73.0 + 145.0);
    }
}

#[cfg(test)]
mod piano_time_tests {
    use super::PianoState;

    /// A clip that fits the view has nothing to scroll (no bar with a few px
    /// of travel); one tick wider and the end room applies.
    #[test]
    fn a_clip_that_fits_does_not_scroll() {
        let vis = 1000.0;
        assert_eq!(PianoState::max_scroll_for(0, vis), 0.0);
        assert_eq!(PianoState::max_scroll_for(810, vis), 0.0);
        assert_eq!(PianoState::max_scroll_for(1000, vis), 0.0);
        assert_eq!(PianoState::max_scroll_for(1001, vis), 251.0);
        assert_eq!(PianoState::max_scroll_for(4000, vis), 3250.0);
    }
}

#[cfg(test)]
mod fit_tests {
    use super::*;

    /// AR-20 / AR-23: a 32-bar song fits a 640 px view from its first bar
    /// (the old floor of 24 px a bar showed bars 3.7 .. 30.3).
    #[test]
    fn a_song_fits_a_narrow_view() {
        let end = 32 * TICKS_PER_BAR;
        let v = view_for(0, end, 640.0);
        assert_eq!(v.scroll_ticks, 0.0);
        assert!(v.x_to_tick(640.0) >= end as f64, "{}", v.x_to_tick(640.0) / TICKS_PER_BAR as f64);
        // 500 bars in 1000 px at the floor.
        let v = view_for(0, 480 * TICKS_PER_BAR, 1000.0);
        assert!(v.x_to_tick(1000.0) >= (480 * TICKS_PER_BAR) as f64);
    }

    /// AR-24: H's height lets the rows fit, in whole steps, inside the
    /// smallest and the tallest row.
    #[test]
    fn rows_fit_the_space() {
        let h = fit_row_h(700.0, 8);
        assert!(h % ROW_H_STEP == 0.0 && 8.0 * (h + ROW_HAIRLINE) <= 700.0 && 8.0 * (h + ROW_H_STEP + ROW_HAIRLINE) > 700.0, "{h}");
        assert_eq!(fit_row_h(300.0, 20), ROW_H_MIN, "never under the smallest row");
        assert_eq!(fit_row_h(5000.0, 2), ROW_H_MAX, "never over the tallest");
        assert_eq!(fit_row_h(700.0, 0), ROW_H_MAX, "no tracks: no division by zero");
    }
}
