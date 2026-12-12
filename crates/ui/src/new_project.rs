//! New project: "What's it for?" (Studio | NES spec §1, SN2; closes T86).
//!
//! The console is chosen once, here, and stays with the project (spec §0.3,
//! VISION principle 4): Project Settings only shows it. Each choice starts
//! with one part per voice, named by its role (spec §1's table); "Just music"
//! starts the same five parts with no voices (format 13's voiceless parts,
//! Studio only, never on a channel).
//!
//! Live starts a new Set from its default template (Live 12 manual, 5.4.5
//! Template Sets); Cartwave asks what the project is for instead, because the
//! console decides which voices the parts play on and is never changed later.

use chip::voice::VoiceKind;

/// The five styles a project can start with (batch 8, NP2). Declared here,
/// not in `lib.rs`: a style is a new project's music.
#[path = "templates.rs"]
pub mod templates;
pub use templates::Style;

use crate::file::Project;
use crate::instruments::LaneInstrument;
use crate::parts::Role;
use crate::state::{Arrangement, Target};
use crate::theme::tokens::{self, Rgba};

/// What a new project is for (spec §1). Genesis, Game Boy and SNES are not
/// listed until they exist (VISION principle 3; owner d-2026-12-06-2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Choice {
    /// Any sound, no console: no switch, no voices.
    JustMusic,
    /// The NES (2A03).
    #[default]
    Nes,
    /// The NES with the extra sound chip (Famicom + VRC6).
    NesExtra,
}

impl Choice {
    /// In the order the screen lists them.
    pub const ALL: [Choice; 3] = [Choice::JustMusic, Choice::Nes, Choice::NesExtra];

    /// The settings key (the last choice is remembered).
    pub fn key(self) -> &'static str {
        match self {
            Choice::JustMusic => "just_music",
            Choice::Nes => "nes",
            Choice::NesExtra => "nes_extra",
        }
    }

    /// The choice saved as `key`; NES for anything else (an empty or newer
    /// settings file).
    pub fn of_key(key: &str) -> Choice {
        Choice::ALL.into_iter().find(|c| c.key() == key).unwrap_or_default()
    }

    /// The project's console.
    pub fn target(self) -> Target {
        match self {
            Choice::JustMusic => Target::None,
            Choice::Nes => Target::Nes2A03,
            Choice::NesExtra => Target::FamicomVrc6,
        }
    }

    /// The choice's title on screen 1 (spec §7.1).
    pub fn title(self) -> &'static str {
        match self {
            Choice::JustMusic => "Just music",
            Choice::Nes => "NES",
            Choice::NesExtra => "NES with an extra sound chip",
        }
    }

    /// The line under the title (spec §7.1).
    pub fn says(self) -> &'static str {
        match self {
            Choice::JustMusic => "Any sound, as big as you like. No console.",
            Choice::Nes => "The classic 8-bit sound. Five voices: two pulse voices (square waves), a triangle, noise for drums, and short samples.",
            Choice::NesExtra => "Three more voices (two extra pulses and a saw), as some Japanese cartridges had. They play on the Japanese NES, the Famicom.",
        }
    }

    /// The line under the parts. The NES's is the spec's (§7.1); the other
    /// two follow it.
    pub fn parts_line(self) -> &'static str {
        match self {
            Choice::JustMusic => "Five parts to start with, each plays any sound. Add more parts anytime.",
            Choice::Nes => "One part for each of the NES's five voices. Add more parts anytime: a part with no free voice plays in Studio only.",
            Choice::NesExtra => "One part for each of the eight voices. Add more parts anytime: a part with no free voice plays in Studio only.",
        }
    }
}

/// The console's name in Project Settings ("Console: NES"), read-only.
pub fn console_name(t: Target) -> &'static str {
    match t {
        Target::None => "None (just music)",
        Target::Nes2A03 => Choice::Nes.title(),
        Target::FamicomVrc6 => Choice::NesExtra.title(),
    }
}

/// The screen's words (spec §7.1).
pub const TITLE: &str = "New project: what's it for?";
pub const SUBTITLE: &str = "Choose where your song will play. You choose this once: it stays with the project.";
pub const PARTS_HEAD: &str = "IT STARTS WITH THESE PARTS";
/// The footer line; also the console's hover help in Project Settings.
pub const MOVE_LINE: &str = "To move a song to another console later: export it as MIDI, start a new project, and start from that MIDI file.";
pub const FROM_MIDI: &str = "Start from a MIDI file…";
pub const EXAMPLE: &str = "Open an example song";
pub const CANCEL: &str = "Cancel";
pub const CREATE: &str = "Create";

/// One starting part (spec §1's table).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PartSpec {
    pub role: Role,
    /// The sound's voice type (for "Just music", only the sound it starts
    /// with: the part has no voice).
    pub kind: VoiceKind,
    /// The console channel (`chip::driver::LANE_*`); `None`: no voice.
    pub channel: Option<usize>,
    /// The starting sound, a preset of the bank (Mika's pick later; spec §1).
    pub sound: &'static str,
}

impl PartSpec {
    /// Its colour in the list, on its track and on its clips: its role's
    /// (`Role::colour`, one set).
    pub fn colour(&self) -> Rgba {
        self.role.colour().unwrap_or(tokens::NEW_PULSE)
    }
}

/// The starting parts in order: the five on the NES's voices, then the
/// extra chip's three.
const ALL_PARTS: [PartSpec; 8] = [
    PartSpec { role: Role::Melody, kind: VoiceKind::Pulse, channel: Some(chip::driver::LANE_P1), sound: "Square Lead" },
    PartSpec { role: Role::Harmony, kind: VoiceKind::Pulse, channel: Some(chip::driver::LANE_P2), sound: "Clarinet" },
    PartSpec { role: Role::Bass, kind: VoiceKind::Triangle, channel: Some(chip::driver::LANE_TRI), sound: "Triangle Bass" },
    PartSpec { role: Role::Drums, kind: VoiceKind::Noise, channel: Some(chip::driver::LANE_NOISE), sound: "Standard Kit" },
    PartSpec { role: Role::Samples, kind: VoiceKind::Dpcm, channel: Some(chip::driver::LANE_DMC), sound: "Sample Kit" },
    PartSpec { role: Role::Lead2, kind: VoiceKind::Vrc6Pulse, channel: Some(chip::driver::LANE_V1), sound: "Bright Lead" },
    PartSpec { role: Role::Pad, kind: VoiceKind::Vrc6Pulse, channel: Some(chip::driver::LANE_V2), sound: "String Pad" },
    PartSpec { role: Role::Brass, kind: VoiceKind::Saw, channel: Some(chip::driver::LANE_SAW), sound: "Brass" },
];

/// The parts a choice starts with ("It starts with these parts").
pub fn parts(c: Choice) -> Vec<PartSpec> {
    match c {
        Choice::JustMusic => ALL_PARTS[..5].iter().map(|p| PartSpec { channel: None, ..*p }).collect(),
        Choice::Nes => ALL_PARTS[..5].to_vec(),
        Choice::NesExtra => ALL_PARTS.to_vec(),
    }
}

/// A voice's name on screen (spec §7.1's badges): "Pulse 1" … "Saw".
pub fn voice_name(channel: usize) -> &'static str {
    ["Pulse 1", "Pulse 2", "Triangle", "Noise", "Samples", "Extra pulse 1", "Extra pulse 2", "Saw"][channel.min(7)]
}

/// The new project's song: the choice's parts, named by role, each on its
/// voice with its starting sound; no clips.
pub fn arrangement(c: Choice) -> Arrangement {
    arrangement_in(c, Style::Empty)
}

/// The song for a choice started with style `s`: the choice's parts, each
/// with the style's sound for its role (else its own), and the style's
/// music (`templates::write`).
pub fn arrangement_in(c: Choice, s: Style) -> Arrangement {
    let mut a = Arrangement::empty();
    a.lanes.clear();
    a.instruments.lanes.clear();
    for (i, p) in parts(c).into_iter().enumerate() {
        let p = PartSpec { sound: s.sound(p.role).unwrap_or(p.sound), ..p };
        let at = a.insert_track(i, p.kind, p.colour());
        let inst = LaneInstrument::named(p.sound);
        let l = &mut a.lanes[at];
        l.name = p.role.name().to_string();
        l.role = Some(p.role);
        l.params = engine::Params::default().values[p.kind.lane()];
        if let Some(pr) = chip::presets::find(p.sound) {
            for &(pid, v) in pr.params {
                let (lo, hi, _) = pid.range(p.kind.lane());
                l.params[pid as usize] = (v as i32).clamp(lo, hi) as i8;
            }
        }
        a.instruments.set_lane(at, inst);
        match p.channel {
            Some(ch) => a.set_channel(at, ch),
            // "Just music": a part with no voice type (SN5), Studio only.
            None => a.lanes[at].voiceless = true,
        }
    }
    let clips = a.clips.clone();
    a.instruments.prune(&clips);
    templates::write(&mut a, s);
    a
}

/// The new project for a choice: its parts, its console (and the console's
/// output filter), the defaults of every new project.
pub fn project(c: Choice) -> Project {
    project_in(c, Style::Empty)
}

/// The new project for a choice started with style `s` (batch 8 spec §1):
/// [`project`]'s, with the style's song, tempo and loop (bars 1-8, on).
/// Empty is exactly [`project`].
pub fn project_in(c: Choice, s: Style) -> Project {
    let target = c.target();
    // A new project opens on the Studio side (spec §2, SN1).
    let mut p = Project { arrangement: arrangement_in(c, s), target, filter: crate::tracks::default_filter(target), filter_auto: true, side: crate::parts::Side::Studio, ..Project::new_empty() };
    if s != Style::Empty {
        p.bpm = s.bpm();
        p.arrangement.bpm = p.bpm;
        p.loop_start_ticks = 0;
        p.loop_end_ticks = templates::BARS * crate::state::TICKS_PER_BAR;
        p.loop_on = true;
    }
    p
}

/// The example song: the demo song the app starts with, on its console.
pub fn example() -> Project {
    Project { arrangement: crate::mock::demo_arrangement(), ..Project::new_legacy() }
}
