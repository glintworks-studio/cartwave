//! Studio | NES part data that the project file keeps from format 13
//! (docs/specs/studio-nes.md §0.5, §3, §4; SN5): each part's role, the side
//! the project was last heard on (SN1's switch), and **the kept original**:
//! every fix keeps the part as it was written.
//!
//! The kept original lives on the track ([`Lane::original`]), so undo covers
//! it with the rest of the track (Apply, Go back and Forget are each one undo
//! step) and a deleted or moved track takes it along.
//!
//! What is kept, once per part: each fixed clip's notes as they were before
//! that clip's first fix (a second fix keeps the first original, the one you
//! wrote), and the track's settings (channel controls, fader, pan, Voices,
//! unison) as they were at the part's first fix. Going back puts those clips'
//! notes and the settings back and frees the original; the checker's marks
//! come back with the notes.

use std::sync::Arc;

use crate::checker::Fit;
use crate::notes::Note;
use crate::state::{Arrangement, Lane, TrackParams, Unison, TICKS_PER_BAR};

/// A part's role (spec §3): what it is in the song, independent of the voice
/// it plays on. `Part` is a part that fits no role.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Melody,
    Harmony,
    Bass,
    Drums,
    Samples,
    Lead2,
    Pad,
    Brass,
    Part,
}

impl Role {
    pub const ALL: [Role; 9] = [Role::Melody, Role::Harmony, Role::Bass, Role::Drums, Role::Samples, Role::Lead2, Role::Pad, Role::Brass, Role::Part];

    /// The file's key.
    pub fn key(self) -> &'static str {
        match self {
            Role::Melody => "melody",
            Role::Harmony => "harmony",
            Role::Bass => "bass",
            Role::Drums => "drums",
            Role::Samples => "samples",
            Role::Lead2 => "lead_2",
            Role::Pad => "pad",
            Role::Brass => "brass",
            Role::Part => "part",
        }
    }

    pub fn of_key(k: &str) -> Option<Role> {
        Role::ALL.into_iter().find(|r| r.key() == k)
    }

    /// The word on screen (spec §7).
    pub fn name(self) -> &'static str {
        match self {
            Role::Melody => "Melody",
            Role::Harmony => "Harmony",
            Role::Bass => "Bass",
            Role::Drums => "Drums",
            Role::Samples => "Samples",
            Role::Lead2 => "Lead 2",
            Role::Pad => "Pad",
            Role::Brass => "Brass",
            Role::Part => "Part",
        }
    }

    /// The role's colour: the one set used everywhere (the owner,
    /// d-2026-12-08-2). The new-project screen's list shows it, and the
    /// part's track and its clips get it in the song. Spec §1's table:
    /// Melody Sky, Bass, Drums, Samples, Lead 2 and Brass their voices'
    /// lane colours. The spec leaves Harmony ("a teal") and Pad ("a palette
    /// pink") open; the palette's Teal is Brass's and its one pink (Rose)
    /// Lead 2's, so they get the palette's Mint and Violet: no two starting
    /// parts share a colour. `Part` fits no role: no colour of its own (the
    /// automatic track colours).
    pub fn colour(self) -> Option<crate::theme::tokens::Rgba> {
        use crate::theme::tokens;
        Some(match self {
            Role::Melody => tokens::NEW_PULSE,
            Role::Harmony => tokens::PART_HARMONY,
            Role::Bass => tokens::LANE_TRI,
            Role::Drums => tokens::LANE_NOISE,
            Role::Samples => tokens::LANE_DPCM,
            Role::Lead2 => tokens::LANE_VRC6_PULSE,
            Role::Pad => tokens::PART_PAD,
            Role::Brass => tokens::LANE_VRC6_SAW,
            Role::Part => return None,
        })
    }
}

/// The side of the Studio | NES switch (spec §2). A project opens on the
/// side it was saved on; every file before format 13 opens on the NES side,
/// which plays exactly what the editor played before the switch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Side {
    Studio,
    #[default]
    Nes,
}

impl Side {
    pub fn key(self) -> &'static str {
        match self {
            Side::Studio => "studio",
            Side::Nes => "nes",
        }
    }

    pub fn of_key(k: &str) -> Option<Side> {
        [Side::Studio, Side::Nes].into_iter().find(|s| s.key() == k)
    }
}

/// One clip's notes as they were before its first fix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptClip {
    /// The clip's id (a clip deleted since is skipped when going back).
    pub clip: u32,
    pub notes: Vec<Note>,
}

/// A track's settings as they were at the part's first fix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeptSettings {
    pub params: TrackParams,
    pub vol_db: f32,
    pub pan: i8,
    pub voices: u16,
    pub unison: Unison,
}

impl KeptSettings {
    pub fn of(l: &Lane) -> Self {
        Self { params: l.params, vol_db: l.vol_db, pan: l.pan, voices: l.voices, unison: l.unison }
    }

    fn put(&self, l: &mut Lane) {
        l.params = self.params;
        l.vol_db = self.vol_db;
        l.pan = self.pan;
        l.voices = self.voices;
        l.unison = self.unison;
    }
}

/// What a fix did, for the part's grey line ("Fixed: 2 chords, last note
/// kept (bar 3)").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fixed {
    pub fit: Fit,
    /// How many notes the fix was applied to.
    pub notes: u32,
    /// The bar (from 1) of the first of them.
    pub bar: u32,
}

/// A part's kept original.
#[derive(Clone, Debug, PartialEq)]
pub struct Original {
    /// By clip id, ascending; each clip once.
    pub clips: Vec<KeptClip>,
    pub settings: KeptSettings,
    /// Every fix applied since, oldest first.
    pub fixed: Vec<Fixed>,
}

/// The kept original on a track: shared, so an undo snapshot costs a
/// pointer, and compared by pointer first (the undo commit compares the
/// tracks every frame).
#[derive(Clone, Debug)]
pub struct Kept(pub Arc<Original>);

impl PartialEq for Kept {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

impl Original {
    pub fn has_clip(&self, clip: u32) -> bool {
        self.clips.binary_search_by_key(&clip, |c| c.clip).is_ok()
    }

    /// The grey line under the part's menu items (spec §4).
    pub fn fixed_line(&self) -> String {
        let parts: Vec<String> = self
            .fixed
            .iter()
            .map(|f| {
                let n = f.notes;
                let s = if n == 1 { "" } else { "s" };
                let what = match f.fit {
                    Fit::LastNoteWins => format!("{n} chord{s}, last note kept"),
                    Fit::FoldOctaves => format!("{n} note{s} moved into range"),
                    Fit::RemoveNote => format!("{n} note{s} left out"),
                };
                format!("{what} (bar {})", f.bar)
            })
            .collect();
        if parts.is_empty() {
            "Original kept".into()
        } else {
            format!("Fixed: {}", parts.join("; "))
        }
    }
}

/// Whether clip `id` carries the "Fixed · original kept" tag: its track
/// keeps its original.
pub fn is_fixed_clip(a: &Arrangement, id: u32) -> bool {
    a.clip(id).is_some_and(|c| a.lanes.get(c.lane).and_then(|l| l.original.as_ref()).is_some_and(|k| k.0.has_clip(id)))
}

/// A fix's plan: (fit, clip id, note id), as `checker::panel::fit_plan`.
pub type Plan = [(Fit, u32, u32)];

/// Applies a fix plan and keeps each touched part's original first (once per
/// part; each clip once, before its first fix). Returns how many notes the
/// fix was applied to. One call is one undo step for the caller.
pub fn apply_fit_keeping(a: &mut Arrangement, plan: &Plan) -> usize {
    keep_before(a, plan);
    crate::checker::panel::apply_fit(a, plan)
}

/// Keeps the originals a plan is about to change (see [`apply_fit_keeping`]).
pub fn keep_before(a: &mut Arrangement, plan: &Plan) {
    let mut clips: Vec<u32> = plan.iter().map(|p| p.1).collect();
    clips.sort_unstable();
    clips.dedup();
    for id in clips {
        let Some(c) = a.clip(id) else { continue };
        let (lane, kept) = (c.lane, KeptClip { clip: id, notes: c.notes.clone() });
        // The first fixed note of each kind, and how many.
        let mut fixed: Vec<Fixed> = Vec::new();
        for (fit, _, nid) in plan.iter().filter(|p| p.1 == id) {
            let at = c.notes.iter().find(|n| n.id == *nid).map_or(c.start_ticks, |n| c.start_ticks + n.start);
            let bar = at / TICKS_PER_BAR + 1;
            match fixed.iter_mut().find(|f| f.fit == *fit) {
                Some(f) => {
                    f.notes += 1;
                    f.bar = f.bar.min(bar);
                }
                None => fixed.push(Fixed { fit: *fit, notes: 1, bar }),
            }
        }
        let Some(l) = a.lanes.get_mut(lane) else { continue };
        let mut o = match &l.original {
            Some(k) => (*k.0).clone(),
            None => Original { clips: Vec::new(), settings: KeptSettings::of(l), fixed: Vec::new() },
        };
        if let Err(at) = o.clips.binary_search_by_key(&id, |c| c.clip) {
            o.clips.insert(at, kept);
        }
        for f in fixed {
            match o.fixed.iter_mut().find(|g| g.fit == f.fit && g.bar == f.bar) {
                Some(g) => g.notes += f.notes,
                None => o.fixed.push(f),
            }
        }
        l.original = Some(Kept(Arc::new(o)));
    }
}

/// Go back to my original (spec §4): the kept clips' notes and the settings
/// come back, and the original is freed. Returns how many clips came back
/// (a kept clip that was deleted or moved to another track since is
/// skipped), or `None` when the track keeps no original.
pub fn go_back(a: &mut Arrangement, lane: usize) -> Option<usize> {
    let o = a.lanes.get_mut(lane)?.original.take()?;
    o.0.settings.put(&mut a.lanes[lane]);
    let mut n = 0;
    for k in &o.0.clips {
        if a.clip(k.clip).is_none_or(|c| c.lane != lane) {
            continue;
        }
        let Some(c) = a.clip_mut(k.clip) else { continue };
        c.notes = k.notes.clone();
        // Note ids are never reused in a clip.
        c.next_note_id = c.next_note_id.max(k.notes.iter().map(|n| n.id.saturating_add(1)).max().unwrap_or(1));
        n += 1;
    }
    Some(n)
}

/// Forget my original (spec §4): frees it; the part stays as fixed. Returns
/// whether there was one.
pub fn forget(a: &mut Arrangement, lane: usize) -> bool {
    a.lanes.get_mut(lane).and_then(|l| l.original.take()).is_some()
}

/// The arrangement with track `lane` as it was written (Listen to my
/// original plays this; the song itself doesn't change).
pub fn with_original(a: &Arrangement, lane: usize) -> Option<Arrangement> {
    let mut b = a.clone();
    go_back(&mut b, lane)?;
    Some(b)
}

/// The part menu's rows for a track that keeps its original (spec §4): the
/// three commands, then a grey line saying what was fixed.
pub fn menu_items(lane: usize, fixed_line: &str) -> Vec<crate::state::MenuItem> {
    use crate::state::{MenuAction, MenuItem};
    vec![
        MenuItem::sep(),
        MenuItem::new(MenuAction::ListenOriginal(lane), LISTEN),
        MenuItem::new(MenuAction::GoBackOriginal(lane), GO_BACK),
        MenuItem::new(MenuAction::ForgetOriginal(lane), FORGET),
        MenuItem::new(MenuAction::Info, fixed_line),
    ]
}

/// The menu's words (spec §4, §7).
pub const LISTEN: &str = "Listen to my original";
pub const GO_BACK: &str = "Go back to my original";
pub const FORGET: &str = "Forget my original";
/// The neutral tag on a fixed clip (spec §4: not amber, nothing is wrong).
pub const TAG: &str = "Fixed · original kept";

/// A kept original moved onto copied clips (Duplicate Track): `ids` maps
/// each old clip id to its copy's. Kept clips with no copy are left out;
/// `None` when none is left.
pub fn remapped(o: &Original, ids: &[(u32, u32)]) -> Option<Original> {
    let mut clips: Vec<KeptClip> = o.clips.iter().filter_map(|k| ids.iter().find(|m| m.0 == k.clip).map(|m| KeptClip { clip: m.1, notes: k.notes.clone() })).collect();
    if clips.is_empty() {
        return None;
    }
    clips.sort_by_key(|c| c.clip);
    Some(Original { clips, ..o.clone() })
}
