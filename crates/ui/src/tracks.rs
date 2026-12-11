//! Tracks as instruments, hardware profiles and locks (BATCH4A_PROMPT.md §4,
//! §5; VISION.md "The core model").
//!
//! A track is an instrument of one **voice type**. A **studio** track plays
//! through its own pool of voices (any number of tracks, unlimited polyphony,
//! fader and pan work). A **locked** track is bound to one real channel of
//! the project's hardware profile and plays through the full chip emulator
//! (its non-linear mixer, filters, frame-tick driver): one note at a time,
//! fader pinned at 0 dB and pan at centre.
//!
//! This module has the model's rules (names, budget, insert / delete /
//! duplicate / reorder, lock / unlock) and how tracks map onto the engine
//! (the console's eight lanes, the studio rack).

use crate::checker::adapter::{MidiChain, MIDI_CHAIN};
use crate::state::{db_to_gain, Arrangement, Clip, Lane, Target};
use chip::voice::VoiceKind;
use engine::{ClipInput, SongSnapshot, StudioLane};
use std::sync::Arc;

/// The type's name ("Pulse", "Extra pulse"…): new parts are named after it.
pub fn kind_name(k: VoiceKind) -> &'static str {
    match k {
        VoiceKind::Pulse => "Pulse",
        VoiceKind::Triangle => "Triangle",
        VoiceKind::Noise => "Noise",
        VoiceKind::Dpcm => "Samples",
        VoiceKind::Vrc6Pulse => "Extra pulse",
        VoiceKind::Saw => "Saw",
    }
}

/// The badge of a part with no voice (Studio | NES spec §7.1, SN10): it
/// plays in Studio only, whatever its type.
pub const STUDIO_ONLY_BADGE: &str = "Studio only";

/// A voice type's short name ("PUL"): a new clip's name on a part with no
/// name.
pub fn kind_short(k: VoiceKind) -> &'static str {
    match k {
        VoiceKind::Pulse => "PUL",
        VoiceKind::Triangle => "TRI",
        VoiceKind::Noise => "NOI",
        VoiceKind::Dpcm => "DMC",
        VoiceKind::Vrc6Pulse => "VP",
        VoiceKind::Saw => "SAW",
    }
}

/// A track's short name (a new clip's name when the part has none): its channel's when locked ("P1"),
/// its type's when not ("PUL").
pub fn short_for(l: &Lane) -> &'static str {
    match l.channel {
        Some(c) => crate::state::CHANNEL_SHORT[c.min(7)],
        None => kind_short(l.voice),
    }
}

/// The badge of a part on a voice: the voice's name ("Pulse 1", "Saw"), no
/// lock and no chip code (Studio | NES spec §7.2, SN10).
pub fn channel_badge(c: usize) -> &'static str {
    crate::voices::voice_name(c)
}

/// A voice's name ("Pulse 1", "Extra pulse 1"): the Plays on menu and hover
/// help (spec §7.2).
pub fn channel_name(c: usize) -> &'static str {
    crate::voices::voice_name(c)
}

/// The console channels of type `k`.
pub fn channels_of(k: VoiceKind) -> &'static [usize] {
    match k {
        VoiceKind::Pulse => &[0, 1],
        VoiceKind::Triangle => &[2],
        VoiceKind::Noise => &[3],
        VoiceKind::Dpcm => &[4],
        VoiceKind::Vrc6Pulse => &[5, 6],
        VoiceKind::Saw => &[7],
    }
}

/// Hover help on a console track's fader (phase A spec §2, §9 answer 2):
/// it works and is heard in the editor; the export plays at 0 dB.
pub fn channel_help(c: usize) -> String {
    crate::help_words::channel_volume(c)
}

/// The output filter a profile starts with (UX.md §3): the console's own
/// stage, or none for a studio-only project.
pub fn default_filter(p: Target) -> engine::FilterMode {
    match p {
        Target::None => engine::FilterMode::Off,
        p => engine::FilterMode::default_for(p.vrc6()),
    }
}

/// One row of the channel budget: how many locked tracks of a type, of how
/// many real channels the profile has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BudgetRow {
    pub kind: VoiceKind,
    pub used: usize,
    pub avail: usize,
    /// Every track of the type, on a channel or not (BA20: the TRACKS
    /// cell counts the parts, so ten pulse parts read "P 10/2").
    pub parts: usize,
}

impl BudgetRow {
    pub fn over(&self) -> bool {
        self.used > self.avail
    }
}

/// The channel budget in VISION.md's form, one row per type (§5.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Budget {
    pub rows: Vec<BudgetRow>,
    /// Tracks on a channel the target lacks (C-01: they play as studio
    /// tracks; each counts as over).
    pub stray: usize,
}

impl Budget {
    pub fn over(&self) -> bool {
        self.stray > 0 || self.rows.iter().any(|r| r.over())
    }

    fn label(k: VoiceKind, compact: bool) -> &'static str {
        match (k, compact) {
            (VoiceKind::Pulse, false) => "Pulse",
            (VoiceKind::Triangle, false) => "Triangle",
            (VoiceKind::Noise, false) => "Noise",
            (VoiceKind::Dpcm, false) => "Samples",
            (VoiceKind::Vrc6Pulse, false) => "Extra pulse",
            (VoiceKind::Saw, false) => "Saw",
            (VoiceKind::Pulse, true) => "P",
            (VoiceKind::Triangle, true) => "T",
            (VoiceKind::Noise, true) => "N",
            (VoiceKind::Dpcm, true) => "D",
            (VoiceKind::Vrc6Pulse, true) => "V",
            (VoiceKind::Saw, true) => "S",
        }
    }

    /// Each row as (text, over): "Pulse 2/2" (or "P 2/2" compact).
    pub fn parts(&self, compact: bool) -> Vec<(String, bool)> {
        self.rows.iter().map(|r| (format!("{} {}/{}", Self::label(r.kind, compact), r.used, r.avail), r.over())).collect()
    }

    /// The PARTS cell's hover line in words (Studio | NES spec §7.2):
    /// "Pulse: 2 of 2 used (8 more parts in Studio only) · …".
    pub fn part_text(&self) -> String {
        let row = |r: &BudgetRow| {
            let studio = r.parts.saturating_sub(r.used);
            let extra = match studio {
                0 => String::new(),
                1 => " (1 more part in Studio only)".to_string(),
                n => format!(" ({n} more parts in Studio only)"),
            };
            format!("{}: {} of {} used{extra}", Self::label(r.kind, false), r.used.min(r.avail), r.avail)
        };
        self.rows.iter().map(row).collect::<Vec<_>>().join(" · ")
    }

    /// `Pulse 2/2 · Triangle 1/1 · …` (`P 2/2 · T 1/1 · …` compact).
    pub fn text(&self, compact: bool) -> String {
        self.parts(compact).into_iter().map(|p| p.0).collect::<Vec<_>>().join(" · ")
    }
}

/// The project's channel budget under `p` (no rows for None: studio only).
pub fn budget(a: &Arrangement, p: Target) -> Budget {
    let kinds: &[VoiceKind] = match p {
        Target::None => &[],
        Target::Nes2A03 => &VoiceKind::ALL[..4],
        Target::FamicomVrc6 => &VoiceKind::ALL,
    };
    let rows = kinds
        .iter()
        .map(|&kind| BudgetRow {
            kind,
            used: a.lanes.iter().filter(|l| l.channel.is_some() && l.voice == kind).count(),
            avail: channels_of(kind).iter().filter(|&&c| p.has_channel(c)).count(),
            parts: a.lanes.iter().filter(|l| l.voice == kind).count(),
        })
        .collect();
    let stray = a.lanes.iter().filter(|l| l.channel.is_some_and(|c| !p.has_channel(c))).count();
    Budget { rows, stray }
}

/// Track ids kept outside the document (mute, solo): sorted, unique.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct TrackSet(pub Vec<u32>);

impl TrackSet {
    pub fn contains(&self, id: u32) -> bool {
        self.0.binary_search(&id).is_ok()
    }
    pub fn set(&mut self, id: u32, on: bool) {
        match (self.0.binary_search(&id), on) {
            (Err(i), true) => self.0.insert(i, id),
            (Ok(i), false) => {
                self.0.remove(i);
            }
            _ => {}
        }
    }
    pub fn toggle(&mut self, id: u32) {
        let on = !self.contains(id);
        self.set(id, on);
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Whether each track is heard: any solo wins, else not muted.
pub fn audible(a: &Arrangement, mute: &TrackSet, solo: &TrackSet) -> Vec<bool> {
    let any_solo = a.lanes.iter().any(|l| solo.contains(l.id));
    a.lanes.iter().map(|l| if any_solo { solo.contains(l.id) } else { !mute.contains(l.id) }).collect()
}

/// The console's mute mask (bit per channel) for the locked tracks heard;
/// the console's own solo mask stays 0 (`audible` already applied it).
pub fn console_mute(a: &Arrangement, t: Target, heard: &[bool]) -> u8 {
    let mut m = 0u8;
    for (l, &h) in a.lanes.iter().zip(heard) {
        if let (Some(c), false) = (a.console(l, t), h) {
            m |= 1 << c;
        }
    }
    m
}

/// One studio track as the engine's rack needs it: id, type, pool size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RackSlot {
    pub id: u32,
    pub kind: VoiceKind,
    pub pool: usize,
}

impl Arrangement {
    /// File > New (Batch 4a): four studio tracks (Pulse 1, Pulse 2,
    /// Triangle, Noise) on the default band's presets and colours; no
    /// hardware profile. The legacy eight locked lanes are `empty()`.
    pub fn new_project() -> Self {
        let mut a = Arrangement::empty();
        let legacy = a.lanes.clone();
        a.lanes.clear();
        a.instruments.lanes.clear();
        for (n, &chan) in [0usize, 1, 2, 3].iter().enumerate() {
            let k = VoiceKind::of_lane(chan);
            // G15: a new project's Pulse tracks never get the legacy lime.
            let colour = if k == VoiceKind::Pulse { crate::theme::tokens::NEW_PULSE } else { legacy[chan].color };
            let at = a.insert_track(n, k, colour);
            a.lanes[at].params = crate::instruments::default_params().values[chan];
        }
        let clips = a.clips.clone();
        a.instruments.prune(&clips);
        a
    }

    /// The index of the track with `id`.
    pub fn track_index(&self, id: u32) -> Option<usize> {
        self.lanes.iter().position(|l| l.id == id)
    }

    /// The track locked to console channel `c`.
    pub fn channel_owner(&self, c: crate::ids::Chan) -> Option<crate::ids::TrackIx> {
        self.lanes.iter().position(|l| l.channel == Some(c.0)).map(crate::ids::TrackIx)
    }

    /// The next free track id.
    pub fn new_track_id(&self) -> u32 {
        self.lanes.iter().map(|l| l.id).max().unwrap_or(0) + 1
    }

    /// "Pulse 2" for the second Pulse track: the type's name and the lowest
    /// number no track of the project uses.
    pub fn next_track_name(&self, k: VoiceKind) -> String {
        let base = kind_name(k);
        (1..)
            .map(|n| format!("{base} {n}"))
            .find(|n| !self.lanes.iter().any(|l| &l.name == n))
            .unwrap_or_else(|| base.to_string())
    }

    /// A new part's name by its role (IN1): the role's word ("Melody"), or
    /// with the lowest number from 2 no other track has ("Melody 2").
    /// `but`: the track being named (its own name doesn't count).
    pub fn role_name(&self, role: crate::parts::Role, but: usize) -> String {
        let base = role.name();
        let taken = |n: &str| self.lanes.iter().enumerate().any(|(i, l)| i != but && l.name == n);
        if !taken(base) {
            return base.to_string();
        }
        (2..).map(|n| format!("{base} {n}")).find(|n| !taken(n)).unwrap_or_else(|| base.to_string())
    }

    /// Insert Track: a new studio track of `k` at index `at` (below the
    /// selected track), with `color`. Clips below move down. Returns its index.
    pub fn insert_track(&mut self, at: usize, k: VoiceKind, color: crate::theme::tokens::Rgba) -> usize {
        let at = at.min(self.lanes.len());
        let id = self.new_track_id();
        let name = self.next_track_name(k);
        let mut t = Lane::studio(id, k, name, color);
        // The type's default preset, as the browser's first one for it.
        let inst = crate::instruments::LaneInstrument::named(crate::instruments::default_preset_for(k));
        if let Some(pr) = chip::presets::find(&inst.name) {
            for &(pid, v) in pr.params {
                let (lo, hi, _) = pid.range(k.lane());
                t.params[pid as usize] = (v as i32).clamp(lo, hi) as i8;
            }
        }
        self.shift_lanes(at, 1);
        self.lanes.insert(at, t);
        self.instruments.insert_lane(at, inst);
        at
    }

    /// Clips on tracks at or after `from` move by `d` tracks (+1: a track was
    /// inserted at `from`; -1: the track at `from - 1`… callers remove first).
    fn shift_lanes(&mut self, from: usize, d: isize) {
        for c in self.clips.iter_mut() {
            if c.lane >= from {
                let c = Arc::make_mut(c);
                c.lane = (c.lane as isize + d).max(0) as usize;
                c.rev = crate::state::Rev::next();
            }
        }
        self.insert.1 = if self.insert.1 >= from { (self.insert.1 as isize + d).max(0) as usize } else { self.insert.1 };
    }

    /// Delete Track: the track and its clips. The last track can't go.
    pub fn delete_track(&mut self, i: usize) -> bool {
        if i >= self.lanes.len() || self.lanes.len() <= 1 {
            return false;
        }
        self.clips.retain(|c| c.lane != i);
        let gone = self.lanes.remove(i);
        self.automation.remove_owner(crate::automation::AutoOwner::Track(gone.id));
        self.instruments.remove_lane(i);
        self.shift_lanes(i + 1, -1);
        let ids: Vec<u32> = self.clips.iter().map(|c| c.id).collect();
        self.selection.retain(|id| ids.contains(id));
        self.track_sel.retain(|&t| t != i);
        for t in self.track_sel.iter_mut() {
            if *t > i {
                *t -= 1;
            }
        }
        self.insert.1 = self.insert.1.min(self.lanes.len() - 1);
        true
    }

    /// Duplicate Track: a copy below, with copies of its clips and automation; a copy of a
    /// locked track is a studio track (its channel is taken), sounding the
    /// same as an unlocked copy would. Returns the new index.
    pub fn duplicate_track(&mut self, i: usize) -> Option<usize> {
        let src = self.lanes.get(i)?.clone();
        let at = i + 1;
        let mut t = src.clone();
        t.id = self.new_track_id();
        t.name = self.copy_name(&src.name);
        t.channel = None;
        t.short = short_for(&t);
        let inst = self.instruments.lane(i).cloned().unwrap_or_else(crate::instruments::LaneInstrument::plain);
        self.shift_lanes(at, 1);
        self.lanes.insert(at, t);
        self.instruments.insert_lane(at, inst);
        let originals: Vec<Clip> = self.clips.iter().filter(|c| c.lane == i).map(|c| (**c).clone()).collect();
        let mut ids = Vec::with_capacity(originals.len());
        for mut c in originals {
            ids.push((c.id, self.next_id));
            c.id = self.next_id;
            self.next_id += 1;
            c.lane = at;
            c.rev = crate::state::Rev::next();
            self.push_clip(c);
        }
        // The copy keeps its own kept original (SN5), on its own clips.
        let kept = self.lanes[at].original.take();
        self.lanes[at].original = kept.and_then(|k| crate::parts::remapped(&k.0, &ids)).map(|o| crate::parts::Kept(std::sync::Arc::new(o)));
        use crate::automation::AutoOwner::Track;
        self.automation.copy_owner(Track(src.id), Track(self.lanes[at].id));
        Some(at)
    }

    fn copy_name(&self, name: &str) -> String {
        (2..)
            .map(|n| format!("{name} {n}"))
            .find(|n| !self.lanes.iter().any(|l| &l.name == n))
            .unwrap_or_else(|| name.to_string())
    }

    /// Moves the track at `from` to index `to` (a header drag), its clips with
    /// it. Returns whether anything moved.
    pub fn move_track(&mut self, from: usize, to: usize) -> bool {
        let n = self.lanes.len();
        if from >= n || to >= n || from == to {
            return false;
        }
        // The old index of whatever ends up at each new index.
        let mut order: Vec<usize> = (0..n).collect();
        let x = order.remove(from);
        order.insert(to, x);
        let mut new_of = vec![0; n];
        for (new, &old) in order.iter().enumerate() {
            new_of[old] = new;
        }
        let lanes = std::mem::take(&mut self.lanes);
        let mut slots: Vec<Option<Lane>> = lanes.into_iter().map(Some).collect();
        self.lanes = order.iter().map(|&o| slots[o].take().expect("each once")).collect();
        self.instruments.reorder(&order);
        for c in self.clips.iter_mut() {
            let nl = new_of[c.lane.min(n - 1)];
            if nl != c.lane {
                let c = Arc::make_mut(c);
                c.lane = nl;
                c.rev = crate::state::Rev::next();
            }
        }
        self.track_sel = self.track_sel.iter().map(|&t| new_of[t.min(n - 1)]).collect();
        self.insert.1 = new_of[self.insert.1.min(n - 1)];
        true
    }

    /// Puts track `i` on console channel `c` (phase A spec §2). Nothing is
    /// reset: the fader, pan, unison and notes stay, and the checker marks
    /// what the hardware won't play the same way (K-06, K-08, N-01). The
    /// caller has checked the channel is free and of the track's type.
    pub fn set_channel(&mut self, i: usize, c: usize) {
        let Some(t) = self.lanes.get_mut(i) else { return };
        // A part with no voice type is Studio only (SN5, d-2026-12-07c-12).
        if t.voiceless {
            return;
        }
        t.channel = Some(c);
        t.short = short_for(t);
    }

    /// The first free channel of `k` under `target` (spec §2: a new track
    /// takes it), or `None` when every one is taken (a studio track).
    pub fn first_free_channel(&self, target: Target, k: VoiceKind) -> Option<usize> {
        target.channels_of(k).find(|&c| self.channel_owner(crate::ids::Chan(c)).is_none())
    }

    /// Insert Track under `target` (spec §2): a new track of `k` at `at`,
    /// on the first free channel of its type (none free: a studio track).
    /// It is named by role (IN1, d-2026-12-09b-6): its voice's role, or with
    /// no voice the role its type suggests (`voices::role_of_kind`), never
    /// the voice's name ("Pulse 1" beside a Melody on Pulse 1).
    pub fn insert_track_on(&mut self, target: Target, at: usize, k: VoiceKind, color: crate::theme::tokens::Rgba) -> usize {
        let free = self.first_free_channel(target, k);
        let i = self.insert_track(at, k, color);
        if let Some(c) = free {
            self.set_channel(i, c);
        }
        let role = crate::voices::role_of_part(self.lanes[i].channel, k);
        self.lanes[i].name = self.role_name(role, i);
        i
    }

    /// The Voice selector (PRESETS_PROMPT.md §4.2): studio track `i` plays
    /// voice `k` from now on. Its channel controls start at `k`'s defaults
    /// (the old ones mean other registers); its name, colour, clips, fader,
    /// pan, Voices and unison stay. The rack (its voice pool) is rebuilt by
    /// the UI thread when the shape changes. A locked track's voice is its
    /// channel's: `false`, nothing changes.
    pub fn set_voice(&mut self, i: usize, k: VoiceKind) -> bool {
        let Some(t) = self.lanes.get_mut(i) else { return false };
        if t.channel.is_some() || (t.voice == k && !t.voiceless) {
            return false;
        }
        // A part with no voice type gets one.
        t.voiceless = false;
        t.voice = k;
        t.params = engine::Params::default().values[k.lane()];
        t.short = short_for(t);
        true
    }

    /// Unlocks track `i`: a studio track that sounds the same; its fader
    /// and pan stay where they are (format 12 keeps no "before lock" values).
    pub fn make_studio(&mut self, i: usize) {
        let Some(t) = self.lanes.get_mut(i) else { return };
        if t.channel.take().is_some() {
            t.short = short_for(t);
        }
    }

    /// The console's channel controls (each locked track's into its channel).
    pub fn console_params(&self, t: Target) -> engine::Params {
        let mut p = engine::Params::default();
        for l in &self.lanes {
            if let Some(c) = self.console(l, t) {
                p.values[c] = l.params;
            }
        }
        p
    }

    /// Each console channel's gain (its locked track's fader; pinned at 0 dB,
    /// so 1.0 unless a file says otherwise).
    pub fn gains(&self, t: Target) -> [f32; 8] {
        let mut g = [1.0; 8];
        for l in &self.lanes {
            if let Some(c) = self.console(l, t) {
                g[c] = db_to_gain(l.vol_db);
            }
        }
        g
    }

    /// The studio rack's shape: each studio track's id, type and pool size
    /// (the most notes its clips sound at once plus headroom, within its
    /// Voices setting).
    pub fn rack_shape(&self, t: Target) -> Vec<RackSlot> {
        // Runs on every content change (each frame of a note drag): nothing
        // to resolve or build without studio tracks (B4A-D26).
        if self.lanes.iter().all(|l| self.console(l, t).is_some()) {
            return Vec::new();
        }
        let clips = self.resolved_clips();
        // Only the studio tracks' clips: this runs on every content change.
        let notes = self.clip_notes(&clips, MIDI_CHAIN, |l| self.console(l, t).is_none());
        let snap = self.studio_lanes(t, &clips, &notes, &crate::instruments::bank(&self.instruments, None));
        self.lanes
            .iter()
            .filter(|l| self.console(l, t).is_none())
            .map(|l| {
                // Unison voices come from the track's pool (and count against
                // its Voices cap): each note needs `unison` of them.
                let need = snap.iter().find(|s| s.id == l.id).map_or(0, |s| engine::studio::max_polyphony(&s.notes)) * l.unison.voices.max(1) as usize;
                RackSlot { id: l.id, kind: l.voice, pool: engine::studio::pool_size(need, l.voices) }
            })
            .collect()
    }

    /// What the engine plays of each resolved clip (indexed like `clips`):
    /// its notes, and whether they are in arrangement ticks. A clip on a
    /// track with a MIDI effect on holds the chain's output for that clip, in
    /// arrangement ticks (`devices::midi::played`: the notes the checker
    /// and the exporters read too); every other clip its audible notes, from
    /// its start, as before. Only the tracks `want` picks (the others' clips
    /// stay empty).
    fn clip_notes(&self, clips: &[Arc<Clip>], chain: MidiChain, want: impl Fn(&Lane) -> bool) -> Vec<ClipNotes> {
        let mut out: Vec<ClipNotes> = vec![(Vec::new(), false); clips.len()];
        let wanted: Vec<bool> = self.lanes.iter().map(want).collect();
        let mut chained = vec![false; self.lanes.len()];
        for (ix, done) in chained.iter_mut().enumerate().filter(|(ix, _)| wanted[*ix]) {
            if let Some(groups) = crate::devices::midi::played(self, clips, ix, chain) {
                for (k, n) in groups {
                    out[k] = (n, true);
                }
                *done = true;
            }
        }
        for (c, o) in clips.iter().zip(out.iter_mut()) {
            if wanted.get(c.lane).copied().unwrap_or(true) && !chained.get(c.lane).copied().unwrap_or(false) {
                o.0 = c.audible_notes().map(|n| (n.start, n.len, n.pitch, n.volume)).collect();
            }
        }
        out
    }

    /// Clip `c`'s input to the engine on `lane` with its `notes`
    /// ([`Self::clip_notes`]). Notes in arrangement ticks start the input at
    /// tick 0 with no end of its own: the chain already cut them where they
    /// end.
    fn clip_input<'a>(&self, c: &Clip, lane: usize, notes: &'a ClipNotes, b: &crate::instruments::Bank) -> ClipInput<'a> {
        let (start, len) = if notes.1 { (0, u32::MAX) } else { (c.start_ticks, c.len_ticks) };
        ClipInput {
            lane,
            start,
            len,
            // Only a real override: lane-default clips follow the lane.
            inst: c.instrument.filter(|id| self.instruments.contains(*id)).map_or(chip::instrument::NONE, |id| b.of(id)),
            notes: &notes.0,
        }
    }

    /// Studio tracks' notes for the engine, in track order.
    /// `clips`: the resolved clips (the caller has them already: resolving
    /// clones the arrangement while an edit is in progress); `notes`: what
    /// each plays ([`Self::clip_notes`]).
    fn studio_lanes(&self, t: Target, clips: &[Arc<Clip>], notes: &[ClipNotes], b: &crate::instruments::Bank) -> Vec<StudioLane> {
        self.lanes
            .iter()
            .enumerate()
            .filter(|(_, l)| self.console(l, t).is_none())
            .map(|(i, l)| {
                let inputs = clips.iter().zip(notes).filter(|(c, _)| c.lane == i).map(|(c, n)| self.clip_input(c, i, n, b));
                StudioLane::build(l.id, b.of(self.instruments.lane_id(i)), inputs)
            })
            .collect()
    }

    /// Builds the engine's immutable snapshot (UI thread): locked tracks'
    /// clips on their channels, studio tracks' notes by id; each track's
    /// notes after its MIDI effects ([`Self::clip_notes`]), the note list
    /// the checker and the NSF, NSFe and ROM exports read.
    pub fn song_snapshot(&self, t: Target, version: u64) -> SongSnapshot {
        self.song_snapshot_with(t, version, MIDI_CHAIN)
    }

    /// [`Self::song_snapshot`] with any MIDI `chain` (tests: a chain that
    /// moves and makes notes, before the devices that do exist).
    pub fn song_snapshot_with(&self, t: Target, version: u64, chain: MidiChain) -> SongSnapshot {
        let clips = self.resolved_clips();
        let b = crate::instruments::bank(&self.instruments, self.audition.as_ref());
        let notes = self.clip_notes(&clips, chain, |_| true);
        let console = clips.iter().zip(&notes).filter_map(|(c, n)| {
            let chan = self.lanes.get(c.lane).and_then(|l| self.console(l, t))?;
            Some(self.clip_input(c, chan, n, &b))
        });
        let mut lane_inst = [chip::instrument::NONE; engine::LANES];
        for (i, l) in self.lanes.iter().enumerate() {
            if let Some(c) = self.console(l, t) {
                lane_inst[c] = b.of(self.instruments.lane_id(i));
            }
        }
        let mut studio = self.studio_lanes(t, &clips, &notes, &b);
        // Batch 5: automation. Locked tracks on their channels, studio tracks
        // by id, the Main gain.
        let mut auto: [Vec<chip::auto::AutoEnv>; engine::LANES] = Default::default();
        let mut auto_points = Vec::new();
        for l in &self.lanes {
            let (envs, pts) = self.automation.engine_track(l, t);
            if envs.is_empty() {
                continue;
            }
            match self.console(l, t) {
                Some(c) => {
                    let base = auto_points.len() as u32;
                    auto[c] = envs.into_iter().map(|e| chip::auto::AutoEnv { start: e.start + base, ..e }).collect();
                    auto_points.extend(pts);
                }
                None => {
                    if let Some(s) = studio.iter_mut().find(|s| s.id == l.id) {
                        s.auto = envs;
                        s.auto_points = pts;
                    }
                }
            }
        }
        let main_fx = self.automation.engine_main_fx(&self.main_devices);
        SongSnapshot::build(console, version)
            .with_instruments(b.bank, lane_inst, b.preview)
            .with_dpcm(crate::dpcm::bank(&self.samples))
            .with_studio(studio)
            .with_auto(auto, auto_points, self.automation.engine_main())
            .with_main_fx_auto(main_fx.0, main_fx.1)
            .with_tempo(crate::tempo::map(self))
    }
}

/// What the engine plays of one clip: its notes, and whether they are in
/// arrangement ticks (after its track's MIDI effects) or from the clip's
/// start (as written).
type ClipNotes = (Vec<engine::NoteInput>, bool);

/// How many channels the project's audio has (Batch 4b §4, RUNLOG B4B-D*):
/// 2 once a studio track is panned off centre, by its pan knob or by a pan
/// envelope the engine plays, else 1. Locked tracks and the console are
/// always centred (the hardware is mono), so a project of locked tracks only
/// is mono. Exports follow it: a mono WAV (byte-identical to before) or a
/// stereo one, the mix and every stem alike.
pub fn channels(a: &Arrangement, t: Target) -> u16 {
    if a.lanes.iter().any(|l| a.console(l, t).is_none() && l.pan != 0) || crate::export::pan_automated(a, t) {
        2
    } else {
        1
    }
}

/// The engine's rack for `shape` (UI thread): one `TrackCtl` per track,
/// reused from `ctls` when the track already has one.
pub fn build_rack(shape: &[RackSlot], ctls: &mut Vec<(u32, Arc<engine::TrackCtl>)>, a: &Arrangement, heard: &[bool]) -> Box<engine::Rack> {
    let samples = chip::samples::build(&mut [0u8; chip::dmc::ROM_SIZE]);
    ctls.retain(|(id, _)| shape.iter().any(|s| s.id == *id));
    let tracks = shape
        .iter()
        .map(|s| {
            let i = a.track_index(s.id).unwrap_or(0);
            let l = &a.lanes[i];
            let ctl = match ctls.iter().find(|(id, _)| *id == s.id) {
                Some((_, c)) => c.clone(),
                None => {
                    let c = Arc::new(engine::TrackCtl::new(db_to_gain(l.vol_db), heard.get(i).copied().unwrap_or(true), l.voices, l.params));
                    c.set_pan(l.pan);
                    c.set_unison(l.unison.voices, l.unison.detune, l.unison.drift);
                    ctls.push((s.id, c.clone()));
                    c
                }
            };
            engine::StudioTrack::new(s.id, s.kind, ctl, s.pool, samples)
        })
        .collect();
    Box::new(engine::Rack::new(tracks))
}

/// Writes the live controls (gain, heard, Voices, channel controls) of every
/// studio track into its `TrackCtl`.
pub fn sync_ctls(ctls: &[(u32, Arc<engine::TrackCtl>)], a: &Arrangement, heard: &[bool], sent: &mut Vec<Option<CtlSent>>) {
    sent.resize(ctls.len(), None);
    for (k, (id, c)) in ctls.iter().enumerate() {
        let Some(i) = a.track_index(*id) else { continue };
        let l = &a.lanes[i];
        // This runs every tick: a control whose inputs haven't changed since
        // it was last sent is skipped (Batch 4c §2). A new rack's controls
        // are new `Arc`s, so they are always sent.
        let now = CtlSent {
            ctl: Arc::as_ptr(c) as usize,
            vol_db: l.vol_db,
            pan: l.pan,
            unison: (l.unison.voices, l.unison.detune, l.unison.drift),
            audible: heard.get(i).copied().unwrap_or(true),
            voices: l.voices,
            params: l.params,
        };
        if sent[k].as_ref() == Some(&now) {
            continue;
        }
        c.set_gain(db_to_gain(l.vol_db));
        c.set_pan(l.pan);
        c.set_unison(l.unison.voices, l.unison.detune, l.unison.drift);
        c.set_audible(now.audible);
        c.set_cap(l.voices);
        for (k, &v) in l.params.iter().enumerate() {
            c.set_param(chip::driver::ParamId::ALL[k], v);
        }
        sent[k] = Some(now);
    }
}

/// What [`sync_ctls`] last sent to one studio track's controls.
#[derive(Clone, Debug, PartialEq)]
pub struct CtlSent {
    ctl: usize,
    vol_db: f32,
    pan: i8,
    unison: (u8, u8, u8),
    audible: bool,
    voices: u16,
    params: crate::state::TrackParams,
}

/// The offline mixdown of a project: `offline::mixdown`.
pub use crate::offline::mixdown as offline_mixdown;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::tokens::Rgba;

    /// T68 (Run 10 §0.7): the badge names the voice in plain words (Studio |
    /// NES spec §7.2, SN10), a part with no voice says "Studio only"; no
    /// badge says "LOCKED" or has a lock.
    #[test]
    fn the_badge_names_the_channel_never_a_lock() {
        let chans: Vec<&str> = (0..8).map(channel_badge).collect();
        assert_eq!(chans, ["Pulse 1", "Pulse 2", "Triangle", "Noise", "Samples", "Extra pulse 1", "Extra pulse 2", "Saw"]);
        let kinds: Vec<&str> = vec![STUDIO_ONLY_BADGE];
        for t in chans.iter().chain(&kinds) {
            assert!(!t.to_uppercase().contains("LOCK") && !t.contains('\u{1F512}'), "{t}");
        }
    }

    fn studio_project() -> Arrangement {
        let mut a = Arrangement::empty();
        let c = Rgba::hex(0x7F86E0);
        a.insert_track(8, VoiceKind::Pulse, c);
        a
    }

    /// Batch 4c §2: `sync_ctls` runs every tick and sends a control only
    /// when its track's inputs changed (or the control is new).
    #[test]
    fn sync_ctls_sends_only_changes() {
        let mut a = studio_project();
        let id = a.lanes[8].id;
        let shape = a.rack_shape(Target::FamicomVrc6);
        let heard = vec![true; a.lanes.len()];
        let mut ctls = Vec::new();
        let _rack = build_rack(&shape, &mut ctls, &a, &heard);
        let c = ctls.iter().find(|(i, _)| *i == id).unwrap().1.clone();
        let mut sent = Vec::new();
        sync_ctls(&ctls, &a, &heard, &mut sent);
        assert!(sent.iter().all(|s| s.is_some()), "everything is sent once");
        let before = sent.clone();
        sync_ctls(&ctls, &a, &heard, &mut sent);
        assert_eq!(sent, before, "nothing changed: nothing sent");
        a.lanes[8].pan = -30;
        sync_ctls(&ctls, &a, &heard, &mut sent);
        assert_ne!(sent, before, "a pan change is sent");
        assert_eq!(c.pan(), -30);
        // A new control for the same track (a rebuilt rack) is always sent.
        let mut fresh = vec![(id, Arc::new(engine::TrackCtl::new(1.0, true, 0, a.lanes[8].params)))];
        std::mem::swap(&mut ctls, &mut fresh);
        sync_ctls(&ctls, &a, &heard, &mut sent);
        assert_eq!(ctls[0].1.pan(), -30);
    }

    #[test]
    fn names_number_by_type() {
        let mut a = Arrangement::empty();
        // The legacy layout names its parts by role (PO1, d-2026-12-09-3:
        // Melody, Harmony; it had "Pulse 1" and "Pulse 2"): the next is 1.
        assert_eq!(a.next_track_name(VoiceKind::Pulse), "Pulse 1");
        assert_eq!(a.next_track_name(VoiceKind::Saw), "Saw 1");
        let i = a.insert_track(1, VoiceKind::Pulse, Rgba::hex(0x123456));
        assert_eq!((i, a.lanes[1].name.as_str(), a.lanes[1].channel), (1, "Pulse 1", None));
        assert_eq!(a.lanes.len(), 9);
        assert_eq!(a.instruments.lanes.len(), 9);
    }

    #[test]
    fn insert_delete_move_keep_clips_on_their_tracks() {
        let mut a = Arrangement::empty();
        let c0 = a.add_clip(0, 0, 960);
        let c2 = a.add_clip(2, 0, 960);
        a.insert_track(1, VoiceKind::Noise, Rgba::hex(0x123456));
        assert_eq!(a.clip(c0).unwrap().lane, 0);
        assert_eq!(a.clip(c2).unwrap().lane, 3, "the triangle moved down one");
        let tri = a.lanes[3].id;
        assert!(a.move_track(3, 0));
        assert_eq!(a.lanes[0].id, tri);
        assert_eq!(a.clip(c2).unwrap().lane, 0, "its clip moved with it");
        assert_eq!(a.clip(c0).unwrap().lane, 1);
        assert!(a.delete_track(0));
        assert!(a.clip(c2).is_none(), "deleting a track deletes its clips");
        assert_eq!(a.clip(c0).unwrap().lane, 0);
        assert_eq!(a.instruments.lanes.len(), a.lanes.len());
    }

    #[test]
    fn duplicate_copies_clips_and_unlocks() {
        let mut a = Arrangement::empty();
        a.add_clip(0, 0, 960);
        let i = a.duplicate_track(0).unwrap();
        assert_eq!(i, 1);
        assert_eq!(a.lanes[1].name, "Melody 2", "the legacy layout's Melody (PO1)");
        assert_eq!(a.lanes[1].channel, None, "a copy of a locked track is a studio track");
        assert_eq!(a.clips.iter().filter(|c| c.lane == 1).count(), 1);
        assert_eq!(a.clips.iter().filter(|c| c.lane == 2).count(), 0, "Pulse 2's clips stayed");
    }

    /// Replaces B4A's "lock resets the mix" (phase A spec §2): putting a
    /// track on a channel resets nothing; the checker marks the fader (K-08).
    #[test]
    fn a_channel_resets_nothing_and_studio_keeps_the_mix() {
        let mut a = studio_project();
        let i = 8;
        a.lanes[i].vol_db = -6.0;
        a.make_studio(0);
        a.set_channel(i, 0);
        assert_eq!((a.lanes[i].vol_db, a.lanes[i].pan, a.lanes[i].channel), (-6.0, 0, Some(0)));
        assert_eq!(a.gains(Target::FamicomVrc6)[0], db_to_gain(-6.0), "the fader is heard in the editor (§9 answer 2)");
        let c = crate::checker::adapter::check_project(&a, Target::FamicomVrc6, 0.0, false);
        assert!(c.track_marks(i).any(|f| f.rule == crate::checker::Rule::K08), "the checker marks it");
        a.make_studio(i);
        assert_eq!((a.lanes[i].vol_db, a.lanes[i].channel), (-6.0, None));
    }

    /// Spec §2 "Where a track plays": a channel and no studio feature plays
    /// on the console; Unison, Drift or pan off centre play it as a studio
    /// track (its own voices), and taking the feature away puts it back.
    #[test]
    fn a_studio_feature_plays_a_channel_track_as_a_studio_track() {
        let mut a = Arrangement::empty();
        a.add_clip(0, 0, 960);
        assert_eq!(a.console(&a.lanes[0], Target::FamicomVrc6), Some(0));
        assert!(a.rack_shape(Target::FamicomVrc6).is_empty(), "every track on the console");
        for f in [|l: &mut Lane| l.unison.voices = 2, |l: &mut Lane| l.unison.drift = 3, |l: &mut Lane| l.pan = 10] {
            let mut b = a.clone();
            f(&mut b.lanes[0]);
            assert_eq!(b.lanes[0].channel, Some(0), "it keeps its channel");
            assert_eq!(b.console(&b.lanes[0], Target::FamicomVrc6), None);
            assert!(b.lanes[0].studio_feature().is_some());
            assert_eq!(b.rack_shape(Target::FamicomVrc6).iter().map(|r| r.id).collect::<Vec<_>>(), vec![b.lanes[0].id], "a studio track");
            assert_eq!(b.console_params(Target::FamicomVrc6).values[0], engine::Params::default().values[0], "not on the console");
            let snap = b.song_snapshot(Target::FamicomVrc6, 1);
            assert_eq!(snap.studio.len(), 1);
        }
        // Detune alone (one voice) is never heard: not a studio feature.
        let mut b = a.clone();
        b.lanes[0].unison.detune = 20;
        assert_eq!(b.console(&b.lanes[0], Target::FamicomVrc6), Some(0));
        // A muted studio-routed channel track isn't in the console mute mask.
        b.lanes[0].pan = -5;
        let heard: Vec<bool> = (0..b.lanes.len()).map(|i| i != 0).collect();
        assert_eq!(console_mute(&b, Target::FamicomVrc6, &heard) & 1, 0);
        assert_eq!(channels(&b, Target::FamicomVrc6), 2, "panned: the project is stereo");
    }

    /// Spec §2 "Channel assignment": a new track takes the first free
    /// channel of its type; none free (or no target): a studio track.
    #[test]
    fn a_new_track_takes_the_first_free_channel_of_its_type() {
        let mut a = Arrangement::new_project();
        let c = Rgba::hex(0x123456);
        // A new project's four tracks are studio tracks; under NES the first
        // Pulse takes P1, the next P2, the third none.
        let i = a.insert_track_on(Target::Nes2A03, 0, VoiceKind::Pulse, c);
        assert_eq!(a.lanes[i].channel, Some(0));
        let j = a.insert_track_on(Target::Nes2A03, 0, VoiceKind::Pulse, c);
        assert_eq!(a.lanes[j].channel, Some(1));
        let k = a.insert_track_on(Target::Nes2A03, 0, VoiceKind::Pulse, c);
        assert_eq!(a.lanes[k].channel, None, "both pulses taken");
        let s = a.insert_track_on(Target::Nes2A03, 0, VoiceKind::Saw, c);
        assert_eq!(a.lanes[s].channel, None, "NES has no saw");
        let v = a.insert_track_on(Target::FamicomVrc6, 0, VoiceKind::Saw, c);
        assert_eq!(a.lanes[v].channel, Some(chip::driver::LANE_SAW));
        let n = a.insert_track_on(Target::None, 0, VoiceKind::Noise, c);
        assert_eq!(a.lanes[n].channel, None, "no target: studio");
        // Two tracks never share a channel.
        let mut taken: Vec<usize> = a.lanes.iter().filter_map(|l| l.channel).collect();
        taken.sort();
        let len = taken.len();
        taken.dedup();
        assert_eq!(taken.len(), len);
    }

    #[test]
    fn the_budget_counts_locked_tracks_per_type() {
        let mut a = Arrangement::empty();
        let b = budget(&a, Target::FamicomVrc6);
        assert_eq!(b.text(false), "Pulse 2/2 · Triangle 1/1 · Noise 1/1 · Samples 1/1 · Extra pulse 2/2 · Saw 1/1");
        assert_eq!(b.text(true), "P 2/2 · T 1/1 · N 1/1 · D 1/1 · V 2/2 · S 1/1");
        assert!(!b.over());
        // NES: the VRC6 tracks are strays (over).
        let n = budget(&a, Target::Nes2A03);
        assert_eq!(n.rows.len(), 4);
        assert_eq!(n.stray, 3);
        assert!(n.over());
        // A third pulse track locked onto... nothing free: studio tracks don't count.
        a.insert_track(0, VoiceKind::Pulse, Rgba::hex(0x123456));
        assert_eq!(budget(&a, Target::FamicomVrc6).rows[0].used, 2);
        assert!(budget(&a, Target::None).rows.is_empty());
    }

    /// BA20 (the owner, 2026-12-06c-2): the PARTS cell counts every part,
    /// Studio only parts included: ten pulse parts over two pulse voices
    /// say 8 more parts in Studio only, never "2 of 2" alone; the budget
    /// itself is unchanged. Since SN10 the counts are its hover line, in words.
    #[test]
    fn the_tracks_cell_counts_every_part() {
        let mut a = Arrangement::empty();
        assert_eq!(budget(&a, Target::Nes2A03).part_text(), "Pulse: 2 of 2 used · Triangle: 1 of 1 used · Noise: 1 of 1 used · Samples: 1 of 1 used");
        for _ in 0..8 {
            a.insert_track(0, VoiceKind::Pulse, Rgba::hex(0x123456));
        }
        let pulses = a.lanes.iter().filter(|l| l.voice == VoiceKind::Pulse).count();
        assert_eq!(pulses, 10);
        let b = budget(&a, Target::Nes2A03);
        assert!(b.part_text().starts_with("Pulse: 2 of 2 used (8 more parts in Studio only) · Triangle: 1 of 1 used · "), "{}", b.part_text());
        assert!(!b.rows[0].over(), "every part; not over: Studio only parts are never limited");
        assert_eq!(b.rows[0].used, 2, "the channel budget still counts the channels");
        assert_eq!(b.text(true).split(" · ").next(), Some("P 2/2"));
        let v = budget(&a, Target::FamicomVrc6);
        assert_eq!(v.part_text(), "Pulse: 2 of 2 used (8 more parts in Studio only) · Triangle: 1 of 1 used · Noise: 1 of 1 used · Samples: 1 of 1 used · Extra pulse: 2 of 2 used · Saw: 1 of 1 used");
        assert!(budget(&a, Target::None).part_text().is_empty(), "no target: says nothing");
    }

    #[test]
    fn mute_and_solo_follow_track_ids() {
        let a = Arrangement::empty();
        let mut mute = TrackSet::default();
        let mut solo = TrackSet::default();
        mute.set(a.lanes[1].id, true);
        let h = audible(&a, &mute, &solo);
        assert_eq!(h.iter().filter(|x| !**x).count(), 1);
        assert_eq!(console_mute(&a, Target::FamicomVrc6, &h), 0b10);
        solo.set(a.lanes[3].id, true);
        let h = audible(&a, &mute, &solo);
        assert_eq!(h, (0..8).map(|i| i == 3).collect::<Vec<_>>());
        assert_eq!(console_mute(&a, Target::FamicomVrc6, &h), !0b1000u8);
    }
}
