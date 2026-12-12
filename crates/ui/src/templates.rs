//! The five styles a new project can start with: "Start with a style"
//! (batch 8 spec §1, signed d-2026-12-10-24; NP2). Declared in
//! `new_project.rs`, which builds the parts; this file writes the music.
//!
//! Live opens a new Set from a template Set the user saved (Live 12 manual,
//! 5.4.5 Template Sets) and ships no templates per style. Cartwave's styles
//! are built in code instead, so no song file and no file format is
//! involved: a song started from a style is an ordinary project.
//!
//! **What a style is** (spec §1): 8 bars of 4/4 at its tempo, the loop on
//! bars 1-8, and the song's root and scale (MT1), so the piano roll can dim
//! the rows that don't fit. Harmony, Bass and Drums each get one written
//! clip; Melody gets one empty clip, "Your melody", for the newcomer to
//! write; Samples stays empty. Harmony is an arpeggio, one note at a time,
//! and no part ever plays two notes at once, so the NES side has nothing to
//! mark when the style opens. A style also picks the sounds its parts start
//! with (classic presets that every voice of the part can play).
//!
//! The music (Mika Torres, Sound Design) is written as small tables: per
//! style the chord of each bar, one bar of arpeggio, bass and drums, and the
//! bars that change (a fill, a walk into the loop, a crash). Steps are
//! sixteenth notes.

use crate::notes::Note;
use crate::parts::Role;
use crate::scales::{self, Key};
use crate::state::{Arrangement, Clip, PPQ, TICKS_PER_BAR};

/// The styles, in the order the screen lists them (spec §1: Empty first).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Style {
    /// The parts with no clips (SN2's new project, unchanged).
    #[default]
    Empty,
    Adventure,
    Battle,
    Town,
    Spooky,
    Dance,
}

/// A style's bars.
pub const BARS: u32 = 8;
/// The Melody part's empty clip (spec §1).
pub const YOUR_MELODY: &str = "Your melody";

impl Style {
    pub const ALL: [Style; 6] = [Style::Empty, Style::Adventure, Style::Battle, Style::Town, Style::Spooky, Style::Dance];
    /// The five that write music.
    pub const WRITTEN: [Style; 5] = [Style::Adventure, Style::Battle, Style::Town, Style::Spooky, Style::Dance];

    /// The settings key (NP1 remembers the last choice).
    pub fn key(self) -> &'static str {
        match self {
            Style::Empty => "empty",
            Style::Adventure => "adventure",
            Style::Battle => "battle",
            Style::Town => "town",
            Style::Spooky => "spooky",
            Style::Dance => "dance",
        }
    }

    /// The style saved as `key`; Empty for anything else (spec Q3: no
    /// choice saved means Empty).
    pub fn of_key(key: &str) -> Style {
        Style::ALL.into_iter().find(|s| s.key() == key).unwrap_or_default()
    }

    /// Its name on the card.
    pub fn title(self) -> &'static str {
        match self {
            Style::Empty => "Empty",
            Style::Adventure => "Adventure",
            Style::Battle => "Battle",
            Style::Town => "Town",
            Style::Spooky => "Spooky",
            Style::Dance => "Dance",
        }
    }

    /// Its mood on the card (spec Q1), shown with its tempo.
    pub fn mood(self) -> &'static str {
        match self {
            Style::Empty => "nothing written",
            Style::Adventure => "bright",
            Style::Battle => "fast",
            Style::Town => "calm",
            Style::Spooky => "dark",
            Style::Dance => "steady",
        }
    }

    /// Its tempo in BPM (spec Q1); Empty keeps a new project's.
    pub fn bpm(self) -> f32 {
        match self {
            Style::Empty => crate::state::Transport::DEFAULT_BPM,
            Style::Adventure => 150.0,
            Style::Battle => 170.0,
            Style::Town => 100.0,
            Style::Spooky => 90.0,
            Style::Dance => 128.0,
        }
    }

    /// The song's root and scale (MT1); Empty has none.
    pub fn scale(self) -> Option<Key> {
        let s = |key| scales::by_key(key).expect("a scale of the table");
        Some(match self {
            Style::Empty => return None,
            Style::Adventure => Key::new(0, s("major")),
            Style::Battle => Key::new(9, s("minor")),
            Style::Town => Key::new(5, s("major")),
            Style::Spooky => Key::new(2, s("harmonic_minor")),
            Style::Dance => Key::new(2, s("dorian")),
        })
    }

    /// The sound `role` starts with in this style, when it isn't the
    /// part's own (`new_project`'s table). Classic presets only, each one
    /// that every voice the part can be on plays (pulse, triangle, noise).
    pub fn sound(self, role: Role) -> Option<&'static str> {
        match (self, role) {
            (Style::Adventure, Role::Melody) => Some("Hero Lead"),
            (Style::Battle, Role::Melody) => Some("Bright Lead"),
            (Style::Battle, Role::Harmony) => Some("Harpsichord"),
            (Style::Town, Role::Melody) => Some("Flute"),
            (Style::Town, Role::Harmony) => Some("Marimba"),
            (Style::Spooky, Role::Melody) => Some("Violin"),
            (Style::Spooky, Role::Harmony) => Some("Bell"),
            (Style::Dance, Role::Harmony) => Some("Pluck"),
            (Style::Dance, Role::Bass) => Some("Punch Bass"),
            _ => None,
        }
    }
}

// ───────────────────────────── The music ─────────────────────────────

/// The Standard Kit's rows (`chip::presets`: kick up to 47, snare to 64,
/// closed hat to 79, open hat to 87, crash above).
const K: u8 = 36;
const S: u8 = 60;
const H: u8 = 72;
const O: u8 = 84;
const CR: u8 = 100;

/// One sixteenth note in ticks.
const STEP: u32 = PPQ / 4;

/// An arpeggio step: (step, length in steps, which tone of the bar's chord).
type Arp = (u8, u8, u8);
/// A bass step: (step, length in steps, semitones above the bar's root).
type Bass = (u8, u8, i8);
/// A drum hit: (step, length in steps, row, volume; 0: the part's own).
type Hit = (u8, u8, u8, u8);

/// One style's music.
struct Written {
    /// Each bar's chord, four tones rising (MIDI pitches).
    chords: [[u8; 4]; BARS as usize],
    /// One bar of arpeggio, read against each bar's chord.
    arp: &'static [Arp],
    /// The arpeggio's volume (0-15), under the melody to come.
    arp_volume: u8,
    /// Each bar's bass root (MIDI pitch).
    roots: [u8; BARS as usize],
    bass: &'static [Bass],
    /// Bar 8's bass, which walks back into the loop.
    bass_last: &'static [Bass],
    drums: &'static [Hit],
    /// The fill, on `fill_bars` (1-based).
    fill: &'static [Hit],
    fill_bars: &'static [u32],
    /// Bars (1-based) whose first hit is a crash.
    crash_bars: &'static [u32],
}

/// Eighth notes, `idx` the chord tone of each.
const fn eighths(idx: [u8; 8]) -> [Arp; 8] {
    let mut out = [(0, 0, 0); 8];
    let mut i = 0;
    while i < 8 {
        out[i] = (i as u8 * 2, 2, idx[i]);
        i += 1;
    }
    out
}

/// Sixteenth notes, `idx` the chord tone of each.
const fn sixteenths(idx: [u8; 16]) -> [Arp; 16] {
    let mut out = [(0, 0, 0); 16];
    let mut i = 0;
    while i < 16 {
        out[i] = (i as u8, 1, idx[i]);
        i += 1;
    }
    out
}

// Adventure: C major, 150 BPM. C | Am | F | G | C | Em | F | G. A rising
// eighth-note arpeggio, a bouncing triangle with octave kicks, a straight
// rock beat; a snare roll into the loop.
const ADVENTURE_ARP: [Arp; 8] = eighths([0, 1, 2, 1, 3, 2, 1, 2]);
const ADVENTURE: Written = Written {
    chords: [[60, 64, 67, 72], [57, 60, 64, 69], [57, 60, 65, 69], [59, 62, 67, 71], [60, 64, 67, 72], [59, 64, 67, 71], [57, 60, 65, 69], [59, 62, 67, 74]],
    arp: &ADVENTURE_ARP,
    arp_volume: 9,
    roots: [36, 33, 41, 43, 36, 40, 41, 43],
    bass: &[(0, 2, 0), (2, 2, 0), (4, 2, 12), (6, 2, 0), (8, 2, 0), (10, 2, 0), (12, 2, 12), (14, 2, 7)],
    bass_last: &[(0, 2, 0), (2, 2, 0), (4, 2, 12), (6, 2, 0), (8, 2, 0), (10, 2, 2), (12, 2, 4), (14, 2, 5)],
    drums: &[(0, 2, K, 0), (2, 1, H, 9), (4, 2, S, 0), (6, 1, H, 9), (8, 2, K, 0), (10, 1, K, 0), (11, 1, H, 7), (12, 2, S, 0), (14, 1, H, 9), (15, 1, H, 6)],
    fill: &[(0, 2, K, 0), (2, 1, H, 9), (4, 2, S, 0), (6, 1, H, 9), (8, 2, K, 0), (10, 1, S, 10), (11, 1, S, 11), (12, 1, S, 12), (13, 1, S, 13), (14, 1, S, 14), (15, 1, S, 15)],
    fill_bars: &[8],
    crash_bars: &[1, 5],
};

// Battle: A minor, 170 BPM. Am | Am | F | G | Am | Am | F | G. Sixteenth
// arpeggios (the second bar an octave up), a galloping bass, a busy beat;
// a snare roll every fourth bar.
const BATTLE_ARP: [Arp; 16] = sixteenths([0, 1, 2, 1, 0, 1, 2, 1, 0, 1, 2, 1, 3, 2, 1, 2]);
const BATTLE: Written = Written {
    chords: [[57, 60, 64, 69], [64, 69, 72, 76], [57, 60, 65, 69], [59, 62, 67, 71], [57, 60, 64, 69], [64, 69, 72, 76], [57, 60, 65, 69], [59, 62, 67, 71]],
    arp: &BATTLE_ARP,
    arp_volume: 8,
    roots: [45, 45, 41, 43, 45, 45, 41, 43],
    bass: &[(0, 2, 0), (2, 1, 0), (3, 1, 12), (4, 2, 0), (6, 1, 0), (7, 1, 12), (8, 2, 0), (10, 1, 0), (11, 1, 12), (12, 2, 0), (14, 1, 0), (15, 1, 12)],
    bass_last: &[(0, 2, 0), (2, 1, 0), (3, 1, 12), (4, 2, 0), (6, 1, 0), (7, 1, 12), (8, 2, 0), (10, 2, 0), (12, 1, 0), (13, 1, 0), (14, 1, 0), (15, 1, 0)],
    drums: &[(0, 2, K, 0), (2, 1, H, 9), (3, 1, K, 0), (4, 2, S, 0), (6, 1, H, 9), (7, 1, H, 7), (8, 2, K, 0), (10, 1, K, 0), (11, 1, H, 8), (12, 2, S, 0), (14, 1, H, 9), (15, 1, S, 8)],
    fill: &[(0, 2, K, 0), (2, 1, H, 9), (4, 2, S, 0), (6, 1, H, 9), (8, 1, S, 9), (9, 1, S, 10), (10, 1, S, 11), (11, 1, S, 12), (12, 1, S, 13), (13, 1, S, 14), (14, 1, S, 15), (15, 1, S, 15)],
    fill_bars: &[4, 8],
    crash_bars: &[1, 5],
};

// Town: F major, 100 BPM. F | Dm | Bb | C | F | Am | Bb | C. A broken-chord
// (Alberti) pattern on a marimba, a two-feel bass that walks up into the
// loop, a light beat with soft hats.
const TOWN_ARP: [Arp; 8] = eighths([0, 2, 1, 2, 3, 2, 1, 2]);
const TOWN: Written = Written {
    chords: [[57, 60, 65, 69], [57, 62, 65, 69], [58, 62, 65, 70], [60, 64, 67, 72], [57, 60, 65, 69], [57, 60, 64, 69], [58, 62, 65, 70], [55, 60, 64, 67]],
    arp: &TOWN_ARP,
    arp_volume: 12,
    roots: [41, 38, 34, 36, 41, 33, 34, 36],
    bass: &[(0, 6, 0), (8, 6, 7), (14, 2, 12)],
    bass_last: &[(0, 8, 0), (8, 2, 0), (10, 2, 2), (12, 4, 4)],
    drums: &[(0, 2, K, 0), (4, 1, H, 8), (6, 1, H, 5), (8, 2, K, 10), (12, 2, S, 9), (14, 1, H, 6)],
    fill: &[(0, 2, K, 0), (4, 1, H, 8), (8, 2, K, 10), (10, 1, S, 7), (12, 1, S, 9), (13, 1, S, 10), (14, 1, S, 11), (15, 1, S, 12)],
    fill_bars: &[8],
    crash_bars: &[],
};

// Spooky: D harmonic minor, 90 BPM. Dm | Dm(maj7) | Bb | A | Dm | Gm | Bb |
// A7. A falling music-box arpeggio on a bell, a heartbeat bass and kick,
// a soft snare.
const SPOOKY_ARP: [Arp; 8] = eighths([3, 1, 2, 0, 3, 1, 2, 0]);
const SPOOKY: Written = Written {
    chords: [[62, 65, 69, 74], [62, 65, 69, 73], [58, 62, 65, 70], [57, 61, 64, 69], [62, 65, 69, 74], [62, 67, 70, 74], [58, 62, 65, 70], [57, 61, 64, 67]],
    arp: &SPOOKY_ARP,
    arp_volume: 13,
    roots: [38, 38, 34, 33, 38, 31, 34, 33],
    bass: &[(0, 2, 0), (3, 2, 0), (8, 2, 0), (11, 2, 0)],
    bass_last: &[(0, 2, 0), (3, 2, 0), (8, 4, 0), (12, 4, 4)],
    drums: &[(0, 2, K, 0), (3, 2, K, 12), (12, 2, S, 10), (14, 1, H, 6)],
    fill: &[(0, 2, K, 0), (3, 2, K, 12), (8, 1, S, 8), (10, 1, S, 10), (12, 1, S, 12), (14, 1, S, 14)],
    fill_bars: &[8],
    crash_bars: &[],
};

// Dance: D dorian, 128 BPM. Dm7 | G | Dm7 | G | Fmaj7 | G | Am7 | C. A
// plucked sixteenth arpeggio in threes against the four beats, a disco
// octave bass, four on the floor with open hats on the off-beats.
const DANCE_ARP: [Arp; 16] = sixteenths([0, 1, 2, 0, 1, 2, 0, 1, 2, 0, 1, 2, 0, 1, 3, 2]);
const DANCE: Written = Written {
    chords: [[62, 65, 69, 72], [59, 62, 67, 71], [62, 65, 69, 72], [59, 62, 67, 71], [57, 60, 64, 65], [59, 62, 67, 71], [57, 60, 64, 67], [60, 64, 67, 72]],
    arp: &DANCE_ARP,
    arp_volume: 9,
    roots: [38, 43, 38, 43, 41, 43, 45, 36],
    bass: &[(0, 2, 0), (2, 2, 12), (4, 2, 0), (6, 2, 12), (8, 2, 0), (10, 2, 12), (12, 2, 0), (14, 2, 12)],
    bass_last: &[(0, 2, 0), (2, 2, 12), (4, 2, 0), (6, 2, 12), (8, 2, 0), (10, 2, 12), (12, 2, 0), (14, 2, 12)],
    drums: &[(0, 2, K, 0), (2, 2, O, 8), (4, 2, K, 0), (6, 2, O, 8), (8, 2, K, 0), (10, 2, O, 8), (12, 2, K, 0), (14, 2, O, 8)],
    fill: &[(0, 2, K, 0), (2, 2, O, 8), (4, 2, K, 0), (6, 2, O, 8), (8, 2, K, 0), (10, 2, O, 8), (12, 1, S, 10), (13, 1, S, 12), (14, 1, S, 14), (15, 1, S, 15)],
    fill_bars: &[4, 8],
    crash_bars: &[1, 5],
};

fn written(s: Style) -> Option<&'static Written> {
    match s {
        Style::Empty => None,
        Style::Adventure => Some(&ADVENTURE),
        Style::Battle => Some(&BATTLE),
        Style::Town => Some(&TOWN),
        Style::Spooky => Some(&SPOOKY),
        Style::Dance => Some(&DANCE),
    }
}

/// The ticks a note of `steps` sounds: a little short of the next step,
/// so repeated notes are heard as two (`gap` ticks of air).
fn len_of(steps: u8, gap: u32) -> u32 {
    (steps as u32 * STEP).saturating_sub(gap).max(1)
}

fn note(id: u32, bar: u32, step: u8, len: u32, pitch: u8, volume: u8) -> Note {
    Note { id, start: bar * TICKS_PER_BAR + step as u32 * STEP, len, pitch, volume: (volume > 0).then_some(volume.min(15)), fx: Default::default() }
}

fn harmony(w: &Written) -> Vec<Note> {
    let mut v = Vec::new();
    for bar in 0..BARS {
        for &(step, len, idx) in w.arp {
            let pitch = w.chords[bar as usize][idx as usize % 4];
            v.push(note(v.len() as u32 + 1, bar, step, len_of(len, STEP / 8), pitch, w.arp_volume));
        }
    }
    v
}

fn bass(w: &Written) -> Vec<Note> {
    let mut v = Vec::new();
    for bar in 0..BARS {
        let steps = if bar + 1 == BARS { w.bass_last } else { w.bass };
        for &(step, len, up) in steps {
            let pitch = (w.roots[bar as usize] as i16 + up as i16).clamp(0, 127) as u8;
            // The triangle has no volume and no decay: a clear gap between
            // notes is what makes it a bass line and not one long tone.
            v.push(note(v.len() as u32 + 1, bar, step, len_of(len, STEP / 3), pitch, 0));
        }
    }
    v
}

fn drums(w: &Written) -> Vec<Note> {
    let mut v = Vec::new();
    for bar in 0..BARS {
        let hits = if w.fill_bars.contains(&(bar + 1)) { w.fill } else { w.drums };
        for (i, &(step, len, row, vol)) in hits.iter().enumerate() {
            let (row, vol) = if i == 0 && w.crash_bars.contains(&(bar + 1)) { (CR, 0) } else { (row, vol) };
            v.push(note(v.len() as u32 + 1, bar, step, len_of(len, STEP / 8), row, vol));
        }
    }
    v
}

/// Writes style `s` into `a`, a new project's song (its parts named by
/// role, no clips): the song's scale, Melody's empty clip, the Harmony,
/// Bass and Drums clips, 8 bars from bar 1. A part the song doesn't have
/// gets nothing; Empty writes nothing.
pub fn write(a: &mut Arrangement, s: Style) {
    let Some(w) = written(s) else { return };
    a.scale = s.scale();
    let len = BARS * TICKS_PER_BAR;
    let parts: [(Role, Vec<Note>); 4] = [(Role::Melody, Vec::new()), (Role::Harmony, harmony(w)), (Role::Bass, bass(w)), (Role::Drums, drums(w))];
    for (role, notes) in parts {
        let Some(lane) = a.lanes.iter().position(|l| l.role == Some(role)) else { continue };
        let id = a.add_clip(lane, 0, len);
        let c: &mut Clip = a.clip_mut(id).expect("the clip just added");
        if role == Role::Melody {
            c.name = YOUR_MELODY.to_string();
        }
        c.next_note_id = notes.len() as u32 + 1;
        c.notes = notes;
    }
}
