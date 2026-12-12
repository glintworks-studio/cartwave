//! Voices are assigned automatically; more parts than voices (Studio | NES
//! spec §3, SN3). Plain data in, plain data out: the parts of a MIDI file
//! (`midi_tracks::PlannedPart`), the project's console and the voices its
//! tracks already play on; out come each part's **role** and **voice** (a
//! console channel, or none: *Studio only*). The import (`midi_drop.rs`), the
//! table on screen 6 (`views/voice_table.rs`) and the new-project screen use
//! this one rule.
//!
//! **The rule, in order** (spec §3):
//! 1. A role for each part. A drum part (MIDI channel 10, or a percussion
//!    program) is Drums; a second drum part, or one named "kick" or "snare",
//!    is Samples, and so is any part named "sample(s)" or "DPCM". Of the
//!    melodic parts (two or more), the lowest on average is Bass; then, by
//!    the most notes in the top half of the file's melodic pitch range,
//!    Melody, then Harmony; with the extra chip, then Lead 2, then the one
//!    with the most chords is Pad, then Brass. A single melodic part is the
//!    Melody. A part is never given the role Part (the owner,
//!    d-2026-12-08-3): a melodic part left over (on the NES, any after
//!    Harmony) is Pad when it plays chords, else Harmony; with no free voice
//!    it is Studio only.
//! 2. Each role's voice: Melody → Pulse 1, Harmony → Pulse 2, Bass →
//!    Triangle, Drums → Noise, Samples → Samples, Lead 2 → Extra pulse 1,
//!    Pad → Extra pulse 2, Brass → Saw. A role whose
//!    voice is taken takes a free voice of the same kind (a pulse for a
//!    pulse), else none.
//! 3. More parts than voices: the roles choose in the order above (Melody
//!    first), and among parts of one role a voice goes to the part with the
//!    most notes; the others are **Studio only**.
//! 4. Every note comes in as written (`import` never reduces, folds or
//!    arpeggiates): a chord on a part with a voice is kept and marked.
//!
//! File ▸ New from MIDI File… makes a song of the file's parts alone by the
//! same rule ([`new_project`]); the old fixed-channel import is gone.
//!
//! The table (screen 6) is asked only when a part gets no voice under a
//! console ([`Assignment::asks`]); its menu offers **Studio only** and **Take
//! <voice> from <part>** (the owner, d-2026-12-06-2: no Share).

use chip::voice::VoiceKind;

use crate::midi_tracks::{PlannedPart, Target as Where};
use crate::parts::Role;
use crate::state::{Arrangement, Target as Console};

/// The voices (console channels, `target::CHANNELS` order) by their names
/// on screen (spec §7).
pub const VOICE_NAMES: [&str; 8] = ["Pulse 1", "Pulse 2", "Triangle", "Noise", "Samples", "Extra pulse 1", "Extra pulse 2", "Saw"];

/// The pulse voices, in the order a part takes a free one.
const PULSES: [usize; 4] = [0, 1, 5, 6];

/// Voice `c`'s name ("Pulse 2", "Extra pulse 1").
pub fn voice_name(c: usize) -> &'static str {
    VOICE_NAMES[c.min(VOICE_NAMES.len() - 1)]
}

/// The menu's first item and its line (spec §3, §7).
pub const STUDIO_ONLY: &str = "Studio only: no free voice";
pub const STUDIO_ONLY_LINE: &str = "You hear it in Studio; the NES leaves it out.";
/// The line under the table (spec §3).
pub const UNDER_TABLE: &str = "Every note comes in as written. Chords on one voice are kept and marked, and the fix list offers a fix. You can change any part's voice later in its header.";

/// General MIDI's unpitched percussion programs (0-based): Agogo, Woodblock,
/// Taiko Drum, Melodic Tom, Synth Drum, Reverse Cymbal. Tinkle Bell (112)
/// and Steel Drums (114) are tuned, so they stay melodic.
pub fn is_percussion_program(p: u8) -> bool {
    matches!(p, 113 | 115..=119)
}

/// The role's own voice, and the voices of its kind it may take when that
/// one is taken (in order).
fn wants(role: Role) -> (Option<usize>, &'static [usize]) {
    match role {
        Role::Melody => (Some(0), &PULSES),
        Role::Harmony => (Some(1), &PULSES),
        Role::Lead2 => (Some(5), &PULSES),
        Role::Pad => (Some(6), &PULSES),
        // Never given by `roles` (d-2026-12-08-3); a file's old track may have it.
        Role::Part => (None, &PULSES),
        Role::Bass => (Some(2), &[2]),
        Role::Drums => (Some(3), &[3]),
        Role::Samples => (Some(4), &[4]),
        Role::Brass => (Some(7), &[7]),
    }
}

/// The role whose own voice is console channel `c` (rule 2 backwards):
/// a track made on that voice by Insert Track has it (d-2026-12-08-14).
pub fn role_of_voice(c: usize) -> Role {
    match c {
        0 => Role::Melody,
        1 => Role::Harmony,
        2 => Role::Bass,
        3 => Role::Drums,
        4 => Role::Samples,
        5 => Role::Lead2,
        6 => Role::Pad,
        _ => Role::Brass,
    }
}

/// The role a new part of type `k` with no free voice is named by (Insert
/// Track, IN1): the role whose voice is of that type (rule 2 backwards; a
/// pulse is a Melody, the extra chip's pulse a Lead 2).
pub fn role_of_kind(k: VoiceKind) -> Role {
    match k {
        VoiceKind::Pulse => Role::Melody,
        VoiceKind::Triangle => Role::Bass,
        VoiceKind::Noise => Role::Drums,
        VoiceKind::Dpcm => Role::Samples,
        VoiceKind::Vrc6Pulse => Role::Lead2,
        VoiceKind::Saw => Role::Brass,
    }
}

/// The role a track on channel `chan` (`None`: a Studio only part) of type `k`
/// is named and coloured by when inserted: its voice's, else the one its type
/// suggests (IN1; MS10 colours it so).
pub fn role_of_part(chan: Option<usize>, k: VoiceKind) -> Role {
    chan.map_or_else(|| role_of_kind(k), role_of_voice)
}

/// The voice type a part's track is made with when it has no voice (a
/// Studio only part keeps the sound its role suggests).
pub fn studio_kind(role: Role) -> VoiceKind {
    match role {
        Role::Bass => VoiceKind::Triangle,
        Role::Drums => VoiceKind::Noise,
        Role::Samples => VoiceKind::Dpcm,
        _ => VoiceKind::Pulse,
    }
}

fn named(p: &PlannedPart, words: &[&str]) -> bool {
    let n = p.name.to_lowercase();
    words.iter().any(|w| n.contains(w))
}

/// How many notes start while another note of the part sounds (its chords).
fn chord_notes(p: &PlannedPart) -> usize {
    let mut ends: Vec<u32> = Vec::new();
    let mut n = 0;
    for s in &p.notes {
        ends.retain(|&e| e > s.0);
        n += usize::from(!ends.is_empty());
        ends.push(s.1.max(s.0 + 1));
    }
    n
}

fn average_pitch(p: &PlannedPart) -> f32 {
    p.notes.iter().map(|n| n.2 as f32).sum::<f32>() / p.notes.len().max(1) as f32
}

/// Rule 1: each part's role. `extra`: the console has the extra chip.
pub fn roles(parts: &[PlannedPart], extra: bool) -> Vec<Role> {
    // Every part gets a real role below (never Part: d-2026-12-08-3).
    let mut out = vec![Role::Harmony; parts.len()];
    let mut melodic: Vec<usize> = Vec::new();
    let mut has_drums = false;
    for (i, p) in parts.iter().enumerate() {
        if p.drum {
            // The first drum part not named for samples is Drums; the others are Samples.
            let drums = !has_drums && !named(p, &["kick", "snare", "sample", "dpcm"]);
            has_drums |= drums;
            out[i] = if drums { Role::Drums } else { Role::Samples };
        } else if named(p, &["sample", "dpcm"]) {
            out[i] = Role::Samples;
        } else {
            melodic.push(i);
        }
    }
    if melodic.is_empty() {
        return out;
    }
    if melodic.len() >= 2 {
        let low = *melodic.iter().min_by(|a, b| average_pitch(&parts[**a]).total_cmp(&average_pitch(&parts[**b]))).unwrap();
        out[low] = Role::Bass;
        melodic.retain(|&i| i != low);
    }
    // The file's melodic pitch range; its top half (the middle counts as top).
    let pitches = || melodic.iter().flat_map(|&i| parts[i].notes.iter().map(|n| n.2 as u32));
    let (lo, hi) = (pitches().min().unwrap_or(0), pitches().max().unwrap_or(0));
    let top = |i: usize| parts[i].notes.iter().filter(|n| 2 * n.2 as u32 >= lo + hi).count();
    // Most notes in the top half first; ties keep file order.
    let mut rank = melodic.clone();
    rank.sort_by_key(|&i| std::cmp::Reverse(top(i)));
    let mut rank = rank.into_iter();
    for role in [Role::Melody, Role::Harmony] {
        if let Some(i) = rank.next() {
            out[i] = role;
        }
    }
    let mut rest: Vec<usize> = if extra {
        if let Some(i) = rank.next() {
            out[i] = Role::Lead2;
        }
        let mut rest: Vec<usize> = rank.collect();
        // The most chords is the Pad (ties: file order), the next by rank Brass.
        let pad = rest.iter().copied().fold(None, |best: Option<usize>, i| match best {
            Some(b) if chord_notes(&parts[b]) >= chord_notes(&parts[i]) => Some(b),
            _ => Some(i),
        });
        if let Some(p) = pad {
            out[p] = Role::Pad;
        }
        if let Some(&b) = rest.iter().find(|&&i| Some(i) != pad) {
            out[b] = Role::Brass;
        }
        rest.retain(|&i| !matches!(out[i], Role::Pad | Role::Brass));
        rest
    } else {
        rank.collect()
    };
    // The parts left over: Pad when they play chords, else Harmony.
    for i in rest.drain(..) {
        out[i] = if chord_notes(&parts[i]) > 0 { Role::Pad } else { Role::Harmony };
    }
    out
}

/// One part in the table: what screen 6 shows in a row.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// IN THE FILE: the file's part name.
    pub name: String,
    /// NOTES.
    pub notes: usize,
    /// BECOMES.
    pub role: Role,
    /// PLAYS ON THE NES: a console channel; `None`: Studio only.
    pub voice: Option<usize>,
}

/// A choice in a Studio only row's menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    StudioOnly,
    /// Take voice `voice` from row `from` (which becomes Studio only).
    Take { voice: usize, from: usize },
}

/// Every part's role and voice for one console.
#[derive(Clone, Debug, PartialEq)]
pub struct Assignment {
    pub console: Console,
    pub rows: Vec<Row>,
}

impl Assignment {
    /// Rules 1–3 for `parts` under `console`, with the voices in `taken`
    /// already played by the song's tracks.
    pub fn new(parts: &[PlannedPart], console: Console, taken: &[usize]) -> Self {
        let roles = roles(parts, console.vrc6());
        let mut rows: Vec<Row> = parts.iter().zip(&roles).map(|(p, r)| Row { name: p.name.clone(), notes: p.count(), role: *r, voice: None }).collect();
        let free = |c: usize, rows: &[Row]| console.has_channel(c) && !taken.contains(&c) && !rows.iter().any(|r| r.voice == Some(c));
        // The roles in order (Melody first: it keeps a voice before Harmony
        // does); within a role, most notes first (rule 3; ties: file order).
        let rank = |r: Role| Role::ALL.iter().position(|x| *x == r).unwrap_or(usize::MAX);
        let mut order: Vec<usize> = (0..rows.len()).collect();
        order.sort_by_key(|&i| (rank(rows[i].role), std::cmp::Reverse(rows[i].notes)));
        // Its own voice, else a free one of the same kind, else none.
        for i in order {
            let (own, kind) = wants(rows[i].role);
            rows[i].voice = own.filter(|&c| free(c, &rows)).or_else(|| kind.iter().copied().find(|&c| free(c, &rows)));
        }
        Self { console, rows }
    }

    /// The parts of `path`'s plan with `a`'s voices taken: the import's
    /// assignment.
    pub fn for_song(parts: &[PlannedPart], console: Console, a: &Arrangement) -> Self {
        let taken: Vec<usize> = a.lanes.iter().filter_map(|l| l.channel).collect();
        Self::new(parts, console, &taken)
    }

    /// The table is asked only when a part gets no voice under a console
    /// (spec §3: more parts than voices, or a part with no free voice).
    pub fn asks(&self) -> bool {
        self.console != Console::None && self.rows.iter().any(|r| r.voice.is_none())
    }

    /// The console's voice count.
    pub fn voice_count(&self) -> usize {
        (0..crate::target::CHANNELS).filter(|&c| self.console.has_channel(c)).count()
    }

    /// What row `i` is called in another row's menu: its role, or its name
    /// when another row has the same role.
    pub fn called(&self, i: usize) -> String {
        let r = &self.rows[i];
        if r.role == Role::Part || self.rows.iter().filter(|o| o.role == r.role).count() > 1 {
            r.name.clone()
        } else {
            r.role.name().to_string()
        }
    }

    /// Row `i`'s menu: Studio only, then Take <voice> from <part> for each
    /// voice of the kind its role wants that another part of the file has.
    pub fn choices(&self, i: usize) -> Vec<Choice> {
        let mut v = vec![Choice::StudioOnly];
        let Some(row) = self.rows.get(i) else { return v };
        for &c in wants(row.role).1 {
            if let Some(from) = self.rows.iter().position(|r| r.voice == Some(c)).filter(|&j| j != i) {
                v.push(Choice::Take { voice: c, from });
            }
        }
        v
    }

    /// A choice's words and its grey line (spec §3, §7).
    pub fn words(&self, ch: Choice) -> (String, String) {
        match ch {
            Choice::StudioOnly => (STUDIO_ONLY.into(), STUDIO_ONLY_LINE.into()),
            Choice::Take { voice, from } => {
                let who = self.called(from);
                (format!("Take {} from {who}", voice_name(voice)), format!("{who} becomes Studio only."))
            }
        }
    }

    /// Applies a menu choice to row `i`.
    pub fn choose(&mut self, i: usize, ch: Choice) {
        if i >= self.rows.len() {
            return;
        }
        match ch {
            Choice::StudioOnly => self.rows[i].voice = None,
            Choice::Take { voice, from } => {
                if from < self.rows.len() && self.rows[from].voice == Some(voice) {
                    self.rows[from].voice = None;
                    self.rows[i].voice = Some(voice);
                }
            }
        }
    }

    /// The line under the title (screen 6): "This file has 7 parts; the NES
    /// has 5 voices. Each part gets the voice that suits it best."
    pub fn summary(&self) -> String {
        let n = self.rows.len();
        let console = if self.console.vrc6() { "the NES with the extra chip" } else { "the NES" };
        format!("This file has {n} part{}; {console} has {} voices. Each part gets the voice that suits it best.", if n == 1 { "" } else { "s" }, self.voice_count())
    }

    /// Row `i`'s PLAYS ON THE NES cell.
    pub fn voice_text(&self, i: usize) -> &'static str {
        match self.rows.get(i).and_then(|r| r.voice) {
            Some(c) => voice_name(c),
            None => STUDIO_ONLY,
        }
    }
}

/// Adds `parts` to `a` as `assign` says (rule 4: every note as written),
/// at tick `at` and `place`; each new track gets its role, and its voice
/// when it has one, and its role's colour. Dropped onto a track, the first
/// part goes there and that track keeps its own voice, role and colour. Returns the status line's report and
/// the tracks that got clips; one undo step for the caller to commit.
pub fn import(a: &mut Arrangement, parts: &[PlannedPart], assign: &Assignment, at: u32, place: Where, pick_colour: &mut dyn FnMut(VoiceKind) -> crate::theme::tokens::Rgba) -> (String, Vec<usize>) {
    let mut typed: Vec<PlannedPart> = parts.to_vec();
    for (p, r) in typed.iter_mut().zip(&assign.rows) {
        p.kind = r.voice.map_or_else(|| studio_kind(r.role), VoiceKind::of_lane);
    }
    // As written: the studio import adds the tracks and clips and changes no note.
    let (_, lanes) = crate::midi_tracks::import(a, &typed, at, place, crate::midi_tracks::Mode::Studio, Console::None, 120.0, pick_colour);
    let mut report = Vec::new();
    for (k, (&lane, row)) in lanes.iter().zip(&assign.rows).enumerate() {
        let onto = matches!(place, Where::Onto(_)) && k == 0;
        let mut on = None;
        if !onto {
            // A new track: its role, and its role's colour (one colour set;
            // the owner, d-2026-12-08-14: Settings' automatic colours are for
            // tracks with no role). A track that was there (`onto`) keeps
            // its role and its colour, picked by hand or not.
            a.lanes[lane].role = Some(row.role);
            if let Some(c) = row.role.colour() {
                a.lanes[lane].color = c;
            }
            if let Some(c) = row.voice.filter(|&c| a.channel_owner(crate::ids::Chan(c)).is_none() && a.lanes[lane].voice == VoiceKind::of_lane(c)) {
                a.set_channel(lane, c);
                on = Some(c);
            }
        }
        report.push(match on {
            Some(c) => format!("{} ({} notes) on {}", row.name, row.notes, voice_name(c)),
            None if assign.console != Console::None && !onto => format!("{} ({} notes), Studio only", row.name, row.notes),
            None => format!("{} ({} notes)", row.name, row.notes),
        });
    }
    (report.join("; "), lanes)
}

/// File ▸ New from MIDI File… (and the new-project screen's "Start from a
/// MIDI file"): a new song that holds the file's parts alone, each on its
/// own track with its role and voice as `assign` says (every note as
/// written) and its role's colour, under `assign`'s console, at the file's
/// tempo (`bpm`), its loop the whole song. `assign` is made for an empty song:
/// `Assignment::new(parts, console, &[])`. Returns the project and the
/// status line's report. The song is 4/4 ([`new_project_in`] takes the
/// file's meter).
pub fn new_project(parts: &[PlannedPart], assign: &Assignment, bpm: Option<f32>, pick_colour: &mut dyn FnMut(VoiceKind) -> crate::theme::tokens::Rgba) -> (crate::file::Project, String) {
    new_project_in(parts, assign, bpm, crate::state::MeterMap::default(), pick_colour)
}

/// [`new_project`] counted by `meter`, the file's meter map (batch 5 spec
/// §2.6): the song takes it, and its loop ends on the map's bar line at or
/// after the last clip's end (at least one bar). `parts` are planned in the
/// same map (`midi_tracks::plan_in`).
pub fn new_project_in(parts: &[PlannedPart], assign: &Assignment, bpm: Option<f32>, meter: crate::state::MeterMap, pick_colour: &mut dyn FnMut(VoiceKind) -> crate::theme::tokens::Rgba) -> (crate::file::Project, String) {
    use crate::state::Transport;
    let mut p = crate::file::Project::new_empty();
    p.target = assign.console;
    p.filter = crate::tracks::default_filter(assign.console);
    // A new project opens on the Studio side (spec §2, SN1).
    p.side = crate::parts::Side::Studio;
    // No tracks but the file's.
    p.arrangement.lanes.clear();
    p.arrangement.instruments.lanes.clear();
    let clips = p.arrangement.clips.clone();
    p.arrangement.instruments.prune(&clips);
    // Each track takes its role's colour (`import`); its clips show it.
    let (report, _) = import(&mut p.arrangement, parts, assign, 0, Where::End, pick_colour);
    if let Some(b) = bpm {
        p.bpm = b.clamp(Transport::MIN_BPM, Transport::MAX_BPM);
    }
    let end = p.arrangement.clips.iter().map(|c| c.start_ticks + c.len_ticks).max().unwrap_or(0) as i64;
    // The bar line at or after the end (4/4: `end.div_ceil(3840) * 3840`).
    let bar = meter.bar_at(end);
    let line = if bar.start == end { end } else { bar.end() };
    p.loop_end_ticks = line.max(meter.bar(1).end()) as u32;
    p.arrangement.meter = meter;
    (p, report)
}

/// File ▸ New from MIDI File… without the app (the tests and the
/// command-line examples): `song` as a new song under `console`, each part
/// with the voice the rule gives it (a part with no voice stays Studio only,
/// as the voice table's Enter leaves it) and the automatic track colours.
/// Returns the project and the status line's report, with what the import
/// left out (`midi_tracks::left_out`); `None` for a file with no notes (the
/// app says so and makes no song).
pub fn project_from_midi(song: &crate::midi::MidiSong, console: Console) -> Option<(crate::file::Project, String)> {
    let meter = song.meter();
    let parts = crate::midi_tracks::plan_in(song, &meter);
    if parts.is_empty() {
        return None;
    }
    let assign = Assignment::new(&parts, console, &[]);
    let mut all = Vec::new();
    let mut pick = move |_| {
        let lo = all.len().saturating_sub(2);
        let c = crate::theme::palette::next_track_color(&all, &all[lo..], false);
        all.push(c);
        c
    };
    let (p, report) = new_project_in(&parts, &assign, song.bpm, meter, &mut pick);
    Some((p, crate::midi_tracks::with_left_out(report, &crate::midi_tracks::left_out_in(song, None))))
}
