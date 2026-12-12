//! The export dialog (Studio | NES spec §6.2, SN7; before it T62): five
//! choices as radio cards (the fifth, For a game, EE2: batch 6 spec §5.1), one status line in words, More options per
//! choice, Cancel and Export…. Its behaviour stays (UX.md §5.7 E1-E5): the
//! choices are remembered, Esc closes, Enter opens the save dialog, and a
//! refusal disables Export… and says why, first.
//!
//! The face never shows a count of CPU cycles or bytes; the only number is
//! "N bytes over" when the song is too big for an NES file. The details
//! (size, CPU per frame, start-up) are the checker's: the report panel shows
//! them (`File details…` in More options, or Show me).
//!
//! What the dialog says is built here as plain data (`cards`, `status`,
//! `more`, `face_text`), so the tests read exactly what the view draws.

use crate::HelpExt;
use vizia::prelude::*;

use crate::game_export::{Loudness, Range, Stems};
use crate::hw_export::{Check, Target};
use crate::parts::Side;
use crate::{AppEvent, Signals};

/// The five choices (spec §6.2; For a game, batch 6 spec §5.1), in the
/// dialog's order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Choice {
    #[default]
    Audio,
    NesMusic,
    Cartridge,
    /// The music and its player as source for a game (EE2).
    Game,
    Midi,
}

impl Choice {
    pub const ALL: [Choice; 5] = [Choice::Audio, Choice::NesMusic, Choice::Cartridge, Choice::Game, Choice::Midi];

    /// The name on its card (the format in brackets, after the plain name).
    pub fn name(self) -> &'static str {
        match self {
            Choice::Audio => "Audio file (WAV)",
            Choice::NesMusic => "NES music file (NSF)",
            Choice::Cartridge => "NES cartridge (ROM)",
            Choice::Game => "For a game (source code)",
            Choice::Midi => "MIDI file",
        }
    }

    /// The key settings.json keeps, and the card's id (`export-card-<key>`).
    pub fn key(self) -> &'static str {
        match self {
            Choice::Audio => "audio",
            Choice::NesMusic => "nsf",
            Choice::Cartridge => "rom",
            Choice::Game => "game",
            Choice::Midi => "midi",
        }
    }

    pub fn of_key(k: &str) -> Option<Choice> {
        Choice::ALL.into_iter().find(|c| c.key() == k)
    }

    /// Made from the NES side (hidden in a "Just music" project).
    pub fn nes(self) -> bool {
        matches!(self, Choice::NesMusic | Choice::Cartridge | Choice::Game)
    }

    pub fn card_id(self) -> &'static str {
        match self {
            Choice::Audio => "export-card-audio",
            Choice::NesMusic => "export-card-nsf",
            Choice::Cartridge => "export-card-rom",
            Choice::Game => "export-card-game",
            Choice::Midi => "export-card-midi",
        }
    }
}

/// The audio file's sound (More options): what you hear now, or a side.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sound {
    #[default]
    Now,
    Studio,
    Nes,
}

/// The MIDI file's notes (More options; spec §6.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MidiNotes {
    /// Every note as written (the owner's default).
    #[default]
    Written,
    /// The notes after the NES's changes, one at a time per part.
    NesPlays,
}

/// One choice in the dialog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    Choice(Choice),
    /// More options › / Fewer options ‹.
    More,
    /// NES music file: add song names and lengths (NSFe).
    Nsfe,
    /// NES music file or cartridge: "If something can't play on the NES":
    /// `false` exports the NES version (today's Warn), `true` doesn't export
    /// (today's Strict). Applies to the chosen card.
    DontExport(bool),
    Sound(Sound),
    Midi(MidiNotes),
    RangeSong,
    RangeLoop,
    RangeSelection,
    Rate(u32),
    Bits(u16),
    Single,
    Split,
    Json,
    StemsNone,
    StemsChannels,
    StemsGroups,
    LoudAuthentic,
    LoudPeak,
    /// The LUFS target, with the preset chosen last (Game at first).
    LoudLufs,
    /// A loudness preset (XP2): the LUFS target with its numbers.
    Loud(Preset),
    /// Custom's steps: one LU quieter or louder, the peak ceiling half a dB
    /// lower or higher.
    Custom(Step),
    /// For a game: add another project's song (the view opens the chooser).
    AddSong,
    /// For a game: back to this song alone.
    OnlyThisSong,
}

/// The loudness presets (XP2; VISION "Export": "Game: −16 LUFS / −1 dBTP").
/// Live's Export has none (its Normalize is a peak gain, Live 12 manual
/// 5.1.3.2): the targets are the deliveries' own numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Preset {
    #[default]
    Game,
    Streaming,
    Broadcast,
    Custom,
}

impl Preset {
    pub const ALL: [Preset; 4] = [Preset::Game, Preset::Streaming, Preset::Broadcast, Preset::Custom];

    /// Its button's words.
    pub fn name(self) -> &'static str {
        match self {
            Preset::Game => "Game",
            Preset::Streaming => "Streaming",
            Preset::Broadcast => "Broadcast",
            Preset::Custom => "Custom",
        }
    }

    /// The key settings.json keeps, and the button's id (`export-loud-<key>`).
    pub fn key(self) -> &'static str {
        match self {
            Preset::Game => "game",
            Preset::Streaming => "streaming",
            Preset::Broadcast => "broadcast",
            Preset::Custom => "custom",
        }
    }

    /// The fixed presets' target (LUFS) and true-peak ceiling (dBTP);
    /// `None` for Custom (the dialog keeps its own numbers).
    pub fn numbers(self) -> Option<(f64, f64)> {
        match self {
            Preset::Game => Some((-16.0, -1.0)),
            Preset::Streaming => Some((-14.0, -1.0)),
            Preset::Broadcast => Some((-23.0, -1.0)),
            Preset::Custom => None,
        }
    }
}

/// Custom's steps (one LU; half a dB for the ceiling).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Quieter,
    Louder,
    LowerPeak,
    HigherPeak,
}

/// Custom's target range, whole LUFS.
pub const CUSTOM_LUFS: std::ops::RangeInclusive<i32> = -30..=-9;
/// Custom's ceiling range, in half dB (−3.0 to −0.5 dBTP): never 0, so no
/// export reaches full scale (d-2026-12-10-29).
pub const CUSTOM_PEAK_HALF_DB: std::ops::RangeInclusive<i32> = -6..=-1;
/// Custom's numbers at first: −18 LUFS, −1.0 dBTP.
pub const CUSTOM_START: (i32, i32) = (-18, -2);

/// The dialog's state: what to export and how the job is going.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportDialog {
    pub opts: crate::game_export::Options,
    /// Each lane's group (0 melody, 1 bass, 2 drums, 3 none) for group stems.
    pub group_of: [u8; 8],
    /// A time selection exists (the Selection range is available).
    pub has_selection: bool,
    /// The job: progress in permille while running.
    pub running: Option<u32>,
    /// The last result (files written, or the error).
    pub result: String,
    /// The card chosen (an NES card in a "Just music" project reads as Audio).
    pub choice: Choice,
    /// More options is open.
    pub more: bool,
    /// The project has a console: the NES cards show.
    pub nes_project: bool,
    /// The side you hear now (the switch; Studio in a "Just music" project).
    pub now: Side,
    pub sound: Sound,
    pub midi: MidiNotes,
    /// NES music file: NSFe (song names and lengths).
    pub nsfe: bool,
    /// "Don't export" (today's Strict), for the NES music file and the cartridge.
    pub nsf_strict: bool,
    pub rom_strict: bool,
    /// The cartridge's title on screen (the song's name).
    pub title: String,
    /// The checker's result for the NES card (the app fills it).
    pub check: Option<Check>,
    /// The loudness preset (XP2), kept while another loudness is chosen.
    pub preset: Preset,
    /// Custom's target (whole LUFS) and ceiling (half dB).
    pub custom: (i32, i32),
    /// The last audio export stopped short of its target (the limiter's
    /// cap, d-2026-12-10-44): the target's name, and the result's words
    /// (owner, d-2026-12-10-46).
    pub held_back: Option<(String, String)>,
    /// For a game: the other projects' songs, after this one (not remembered:
    /// they belong to this export).
    pub game_songs: Vec<std::path::PathBuf>,
    /// For a game: "Don't export" when something sounds different.
    pub game_strict: bool,
}

pub const GROUP_NAMES: [&str; 4] = ["melody", "bass", "drums", "—"];
/// The voices' names for the group chips (spec §7.1's badges).
const SHORT_LANE: [&str; 8] = ["Pulse 1", "Pulse 2", "Triangle", "Noise", "Samples", "Extra pulse 1", "Extra pulse 2", "Saw"];

/// What the status line looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Ready (a ✓ leads the words).
    Ready,
    /// Things sound different on the NES (an amber mark): it still exports.
    Marks,
    /// Export… is disabled: the words say why.
    Refused,
    /// Working, or the last result.
    Plain,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub tone: Tone,
    /// The first words, bright ("3 things sound different on the NES.").
    pub head: String,
    /// The rest, quieter ("" when none).
    pub rest: String,
    /// Show me (the fix list) follows the words.
    pub show_me: bool,
}

/// One card: its choice, name, line, and whether it is chosen.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub choice: Choice,
    pub name: &'static str,
    pub line: String,
    pub on: bool,
}

/// A row of More options: a label, then its toggles (text, pick, enabled,
/// why when disabled), then a line of words under it.
#[derive(Clone, Debug, PartialEq)]
pub struct MoreRow {
    pub label: &'static str,
    pub items: Vec<(String, Pick, bool, Option<&'static str>)>,
    pub line: String,
}

/// A whole number in words ("three"), as the status line says counts.
pub fn words(n: usize) -> String {
    const ONES: [&str; 20] = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen",
    ];
    const TENS: [&str; 10] = ["", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
    match n {
        0..=19 => ONES[n].to_string(),
        20..=99 => match n % 10 {
            0 => TENS[n / 10].to_string(),
            r => format!("{}-{}", TENS[n / 10], ONES[r]),
        },
        100..=999 => match n % 100 {
            0 => format!("{} hundred", ONES[n / 100]),
            r => format!("{} hundred and {}", ONES[n / 100], words(r)),
        },
        _ => "over a thousand".to_string(),
    }
}

fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// A count of things, in words, capitalised: "One thing", "Three things".
fn things(n: usize) -> String {
    capitalised(&format!("{} thing{}", words(n), if n == 1 { "" } else { "s" }))
}

fn side_name(s: Side) -> &'static str {
    match s {
        Side::Studio => "Studio",
        Side::Nes => "NES",
    }
}

/// Thousands with commas ("1,204").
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

pub const TITLE: &str = "Export";
pub const MORE: &str = "More options ›";
pub const FEWER: &str = "Fewer options ‹";
pub const CANCEL: &str = "Cancel";
pub const GO: &str = "Export…";
pub const SHOW_ME: &str = "Show me";
pub const DETAILS: &str = "File details…";
/// For a game: back to this song alone.
pub const ONLY_THIS: &str = "Only this song";
/// The key's hover help (spec §6.1).
pub const KEY_HELP: &str = "Export: save your song as audio, an NES file or MIDI.";

impl ExportDialog {
    pub fn new(has_selection: bool) -> Self {
        let mut group_of = [3u8; 8];
        for (gi, g) in crate::game_export::default_groups().iter().enumerate() {
            for (lane, slot) in group_of.iter_mut().enumerate() {
                if g.lanes & (1 << lane) != 0 {
                    *slot = gi as u8;
                }
            }
        }
        Self {
            // MS1: the whole song, one WAV; the loop range and its intro,
            // loop and JSON files only when asked for in More options.
            opts: crate::game_export::Options { range: crate::game_export::Range::Song, split: false, json: false, ..Default::default() },
            group_of,
            has_selection,
            running: None,
            result: String::new(),
            choice: Choice::Audio,
            more: false,
            nes_project: true,
            now: Side::Nes,
            sound: Sound::Now,
            midi: MidiNotes::Written,
            nsfe: false,
            nsf_strict: false,
            rom_strict: false,
            title: String::new(),
            check: None,
            preset: Preset::Game,
            custom: CUSTOM_START,
            held_back: None,
            game_songs: Vec::new(),
            game_strict: false,
        }
    }

    /// The LUFS target the preset stands for.
    pub fn preset_loudness(&self) -> Loudness {
        let (lufs, ceiling_dbtp) = self.preset.numbers().unwrap_or((self.custom.0 as f64, self.custom.1 as f64 / 2.0));
        Loudness::Lufs { lufs, ceiling_dbtp }
    }

    /// The preset's numbers in words: "−16 LUFS, true peak −1 dBTP or under".
    pub fn preset_numbers(&self) -> String {
        let Loudness::Lufs { lufs, ceiling_dbtp } = self.preset_loudness() else { unreachable!() };
        // Settings without decimals (owner, d-2026-12-10-46): −1, −1.5.
        format!("{} LUFS, true peak {} dBTP or under", minus(lufs), minus(ceiling_dbtp))
    }

    /// The line under the presets while a LUFS target is chosen.
    pub fn preset_line(&self) -> String {
        let what = match self.preset {
            Preset::Game => "for games",
            Preset::Streaming => "for music streaming sites",
            Preset::Broadcast => "for TV and radio (EBU R128)",
            Preset::Custom => "your own target",
        };
        format!("{}: {}, {what}.", self.preset.name(), self.preset_numbers())
    }

    /// A Custom step is possible (not at the end of its range).
    fn can_step(&self, s: Step) -> bool {
        let (l, p) = self.custom;
        match s {
            Step::Quieter => l > *CUSTOM_LUFS.start(),
            Step::Louder => l < *CUSTOM_LUFS.end(),
            Step::LowerPeak => p > *CUSTOM_PEAK_HALF_DB.start(),
            Step::HigherPeak => p < *CUSTOM_PEAK_HALF_DB.end(),
        }
    }

    /// The app calls this when an audio export ends: `level` is its loudness
    /// stage's outcome (XP1). A target the limiter's cap held back is said
    /// in the result, in plain words.
    /// `files`: the file written ("song.wav", or "… and one more file");
    /// `notes`: the export's other notes (not its loudness sentence), kept
    /// after the words.
    pub fn finished(&mut self, level: Option<crate::loudness::Outcome>, files: &str, notes: &[String]) {
        let target = match self.opts.loudness {
            Loudness::Lufs { lufs, .. } => lufs,
            _ => f64::NAN,
        };
        self.held_back = level.filter(|o| o.capped && target.is_finite()).map(|o| {
            let name = match self.preset {
                Preset::Custom => "your Custom target".to_string(),
                p => format!("the {} target", p.name()),
            };
            // Owner, d-2026-12-10-46: exactly these words; a measured value
            // with one decimal, the target and the cap without.
            let mut body = format!(
                "Exported {files} at {} LUFS (target {}). The peak limiter is already taking off its most, {} dB.",
                measured(o.lufs),
                minus(target),
                minus(crate::loudness::MAX_LIMIT_DB)
            );
            for n in notes {
                body.push(' ');
                body.push_str(n);
            }
            (name, body)
        });
    }

    /// The card in effect: an NES card in a "Just music" project is Audio.
    pub fn chosen(&self) -> Choice {
        if self.choice.nes() && !self.nes_project {
            Choice::Audio
        } else {
            self.choice
        }
    }

    /// The cards shown, in order (the NES ones only with a console).
    pub fn shown(&self) -> Vec<Choice> {
        Choice::ALL.into_iter().filter(|c| self.nes_project || !c.nes()).collect()
    }

    /// The hardware file the chosen card makes (`None`: audio or MIDI).
    pub fn target(&self) -> Option<Target> {
        match self.chosen() {
            Choice::NesMusic if self.nsfe => Some(Target::Nsfe),
            Choice::NesMusic => Some(Target::Nsf),
            Choice::Cartridge => Some(Target::Rom),
            // Checked as an NSF: the same player and data (EE2).
            Choice::Game => Some(Target::Nsf),
            Choice::Audio | Choice::Midi => None,
        }
    }

    /// "Don't export" for the chosen card.
    pub fn strict(&self) -> bool {
        match self.chosen() {
            Choice::NesMusic => self.nsf_strict,
            Choice::Cartridge => self.rom_strict,
            Choice::Game => self.game_strict,
            _ => false,
        }
    }

    /// The side the audio file sounds like (a "Just music" project has only Studio).
    pub fn sound_side(&self) -> Side {
        if !self.nes_project {
            return Side::Studio;
        }
        match self.sound {
            Sound::Now => self.now,
            Sound::Studio => Side::Studio,
            Sound::Nes => Side::Nes,
        }
    }

    /// The MIDI notes in effect (a "Just music" project has no NES version).
    pub fn midi_notes(&self) -> MidiNotes {
        if self.nes_project {
            self.midi
        } else {
            MidiNotes::Written
        }
    }

    /// The group stems the lane assignment describes.
    pub fn groups(&self) -> Vec<crate::game_export::Group> {
        (0..3)
            .map(|g| crate::game_export::Group {
                name: GROUP_NAMES[g].into(),
                lanes: (0..8).filter(|&l| self.group_of[l] == g as u8).fold(0u8, |m, l| m | 1 << l),
            })
            .filter(|g| g.lanes != 0)
            .collect()
    }

    pub fn picked(&self, p: Pick) -> bool {
        let o = &self.opts;
        match p {
            Pick::Choice(c) => self.chosen() == c,
            Pick::More => self.more,
            Pick::Nsfe => self.nsfe,
            Pick::DontExport(on) => self.strict() == on,
            Pick::Sound(s) => self.sound == s,
            Pick::Midi(m) => self.midi_notes() == m,
            Pick::RangeSong => o.range == Range::Song,
            Pick::RangeLoop => o.range == Range::Loop,
            Pick::RangeSelection => matches!(o.range, Range::Selection { .. }),
            Pick::Rate(r) => o.rate == r,
            Pick::Bits(b) => o.bits == b,
            Pick::Single => o.single,
            Pick::Split => o.split,
            Pick::Json => o.json,
            Pick::StemsNone => o.stems == Stems::None,
            Pick::StemsChannels => o.stems == Stems::Channels,
            Pick::StemsGroups => matches!(o.stems, Stems::Groups(_)),
            Pick::LoudAuthentic => o.loudness == Loudness::Authentic,
            Pick::LoudPeak => matches!(o.loudness, Loudness::Peak { .. }),
            Pick::LoudLufs => matches!(o.loudness, Loudness::Lufs { .. }),
            Pick::Loud(p) => matches!(o.loudness, Loudness::Lufs { .. }) && self.preset == p,
            Pick::Custom(_) | Pick::AddSong | Pick::OnlyThisSong => false,
        }
    }

    /// Applies a click. `sel` is the current time selection (ticks). True
    /// when the checker's result has to be redone (another file or mode).
    pub fn pick(&mut self, p: Pick, sel: Option<(u32, u32)>) -> bool {
        let before = (self.target(), self.strict());
        let o = &mut self.opts;
        match p {
            Pick::Choice(c) => self.choice = c,
            Pick::More => self.more = !self.more,
            Pick::Nsfe => self.nsfe = !self.nsfe,
            Pick::DontExport(on) => match self.chosen() {
                Choice::NesMusic => self.nsf_strict = on,
                Choice::Cartridge => self.rom_strict = on,
                Choice::Game => self.game_strict = on,
                _ => {}
            },
            Pick::Sound(s) => self.sound = s,
            Pick::Midi(m) => self.midi = m,
            Pick::RangeSong => o.range = Range::Song,
            Pick::RangeLoop => o.range = Range::Loop,
            Pick::RangeSelection => {
                if let Some((start, end)) = sel {
                    o.range = Range::Selection { start, end };
                }
            }
            Pick::Rate(r) => o.rate = r,
            Pick::Bits(b) => o.bits = b,
            // At least one loop file kind stays on.
            Pick::Single => o.single = !o.single || !o.split,
            Pick::Split => o.split = !o.split || !o.single,
            Pick::Json => o.json = !o.json,
            Pick::StemsNone => o.stems = Stems::None,
            Pick::StemsChannels => o.stems = Stems::Channels,
            Pick::StemsGroups => o.stems = Stems::Groups(Vec::new()),
            Pick::LoudAuthentic => o.loudness = Loudness::Authentic,
            Pick::LoudPeak => o.loudness = Loudness::Peak { dbfs: -1.0 },
            Pick::LoudLufs => self.opts.loudness = self.preset_loudness(),
            Pick::Loud(p) => {
                self.preset = p;
                self.opts.loudness = self.preset_loudness();
            }
            Pick::Custom(s) => {
                if self.can_step(s) {
                    let (l, p) = &mut self.custom;
                    match s {
                        Step::Quieter => *l -= 1,
                        Step::Louder => *l += 1,
                        Step::LowerPeak => *p -= 1,
                        Step::HigherPeak => *p += 1,
                    }
                    if self.preset == Preset::Custom && matches!(self.opts.loudness, Loudness::Lufs { .. }) {
                        self.opts.loudness = self.preset_loudness();
                    }
                }
            }
            // The chooser is the view's (`add_song`); it calls `add_song` here.
            Pick::AddSong => {}
            Pick::OnlyThisSong => self.game_songs.clear(),
        }
        let redo = before != (self.target(), self.strict());
        if redo || matches!(p, Pick::Choice(_)) {
            // Another file: the last result was about the old one.
            self.result.clear();
            self.held_back = None;
        }
        if redo {
            self.check = None;
        }
        redo
    }

    /// The choices as settings.json keeps them (E4).
    pub fn remembered(&self) -> Vec<String> {
        let o = &self.opts;
        let range = match o.range {
            Range::Song => "song",
            Range::Loop => "loop",
            Range::Selection { .. } => "selection",
        };
        let stems = match o.stems {
            Stems::None => "none",
            Stems::Channels => "channels",
            Stems::Groups(_) => "groups",
        };
        let loud = match o.loudness {
            Loudness::Authentic => "authentic",
            Loudness::Peak { .. } => "peak",
            Loudness::Lufs { .. } => "lufs",
        };
        let mode = |strict: bool| if strict { "strict" } else { "warn" };
        vec![
            format!("range:{range}"),
            format!("rate:{}", o.rate),
            format!("bits:{}", o.bits),
            format!("single:{}", o.single as u8),
            format!("split:{}", o.split as u8),
            format!("json:{}", o.json as u8),
            format!("stems:{stems}"),
            format!("loud:{loud}"),
            format!("loud-preset:{}", self.preset.key()),
            format!("loud-custom:{}/{}", self.custom.0, self.custom.1),
            format!("groups:{}", self.group_of.iter().map(|g| char::from(b'0' + g.min(&3))).collect::<String>()),
            format!("choice:{}", self.choice.key()),
            format!("more:{}", self.more as u8),
            format!("nsfe:{}", self.nsfe as u8),
            format!("nsf-mode:{}", mode(self.nsf_strict)),
            format!("rom-mode:{}", mode(self.rom_strict)),
            format!("game-mode:{}", mode(self.game_strict)),
            format!(
                "sound:{}",
                match self.sound {
                    Sound::Now => "now",
                    Sound::Studio => "studio",
                    Sound::Nes => "nes",
                }
            ),
            format!(
                "midi:{}",
                match self.midi {
                    MidiNotes::Written => "written",
                    MidiNotes::NesPlays => "nes",
                }
            ),
        ]
    }

    /// Applies remembered choices; unknown or unavailable ones are skipped
    /// (a Selection range needs a selection now). The keys before SN7
    /// (`target:`, `mode:`) still open on the same file.
    pub fn restore(&mut self, keys: &[String], sel: Option<(u32, u32)>) {
        for k in keys {
            let Some((key, v)) = k.split_once(':') else {
                continue;
            };
            let pick = match (key, v) {
                ("range", "song") => Some(Pick::RangeSong),
                ("range", "loop") => Some(Pick::RangeLoop),
                ("range", "selection") if sel.is_some() => Some(Pick::RangeSelection),
                ("rate", r) => r.parse().ok().filter(|r| [44_100, 48_000].contains(r)).map(Pick::Rate),
                ("bits", b) => b.parse().ok().filter(|b| [16, 24].contains(b)).map(Pick::Bits),
                ("stems", "none") => Some(Pick::StemsNone),
                ("stems", "channels") => Some(Pick::StemsChannels),
                ("stems", "groups") => Some(Pick::StemsGroups),
                ("loud", "authentic") => Some(Pick::LoudAuthentic),
                ("loud", "peak") => Some(Pick::LoudPeak),
                ("loud", "lufs") => Some(Pick::LoudLufs),
                _ => None,
            };
            if let Some(p) = pick {
                self.pick(p, sel);
            }
            match (key, v) {
                ("single", b) => self.opts.single = b == "1",
                ("split", b) => self.opts.split = b == "1",
                ("json", b) => self.opts.json = b == "1",
                ("groups", g) if g.len() == 8 => {
                    for (lane, c) in g.bytes().enumerate() {
                        self.group_of[lane] = c.saturating_sub(b'0').min(3);
                    }
                }
                ("choice", c) => {
                    if let Some(c) = Choice::of_key(c) {
                        self.choice = c;
                    }
                }
                ("more", b) => self.more = b == "1",
                ("nsfe", b) => self.nsfe = b == "1",
                ("nsf-mode", m) => self.nsf_strict = m == "strict",
                ("rom-mode", m) => self.rom_strict = m == "strict",
                ("game-mode", m) => self.game_strict = m == "strict",
                ("sound", "now") => self.sound = Sound::Now,
                ("sound", "studio") => self.sound = Sound::Studio,
                ("sound", "nes") => self.sound = Sound::Nes,
                ("midi", "written") => self.midi = MidiNotes::Written,
                ("midi", "nes") => self.midi = MidiNotes::NesPlays,
                ("loud-preset", p) => {
                    if let Some(p) = Preset::ALL.into_iter().find(|x| x.key() == p) {
                        self.preset = p;
                    }
                }
                ("loud-custom", c) => {
                    if let Some((l, p)) = c.split_once('/').and_then(|(l, p)| Some((l.parse::<i32>().ok()?, p.parse::<i32>().ok()?))) {
                        self.custom = (l.clamp(*CUSTOM_LUFS.start(), *CUSTOM_LUFS.end()), p.clamp(*CUSTOM_PEAK_HALF_DB.start(), *CUSTOM_PEAK_HALF_DB.end()));
                    }
                }
                // Before SN7: one target and one mode.
                ("target", "wav") => self.choice = Choice::Audio,
                ("target", "nsf") => (self.choice, self.nsfe) = (Choice::NesMusic, false),
                ("target", "nsfe") => (self.choice, self.nsfe) = (Choice::NesMusic, true),
                ("target", "rom") => self.choice = Choice::Cartridge,
                ("mode", m) => (self.nsf_strict, self.rom_strict) = (m == "strict", m == "strict"),
                _ => {}
            }
        }
        // At least one loop file kind stays on.
        if !self.opts.single && !self.opts.split {
            self.opts.single = true;
        }
        // The LUFS target takes the remembered preset's numbers (settings
        // from before XP2 say only `loud:lufs`: Game, today's −16 / −1).
        if matches!(self.opts.loudness, Loudness::Lufs { .. }) {
            self.opts.loudness = self.preset_loudness();
        }
    }

    /// Why Export… can't run now (`None`: it can): the status line's words.
    pub fn blocked(&self) -> Option<String> {
        self.target()?;
        if self.check.is_none() {
            return Some("Checking your song…".into());
        }
        let s = self.status_now();
        (s.tone == Tone::Refused).then(|| if s.rest.is_empty() { s.head } else { format!("{} {}", s.head, s.rest) })
    }

    /// The options to run, with the group stems filled in.
    pub fn options(&self) -> crate::game_export::Options {
        let mut o = self.opts.clone();
        if let Stems::Groups(_) = o.stems {
            o.stems = Stems::Groups(self.groups());
        }
        o
    }

    /// The cards, in order, with their lines (spec §6.2).
    pub fn cards(&self) -> Vec<Card> {
        let chosen = self.chosen();
        self.shown()
            .into_iter()
            .map(|c| Card { choice: c, name: c.name(), line: self.line(c), on: c == chosen })
            .collect()
    }

    /// A card's line.
    pub fn line(&self, c: Choice) -> String {
        match c {
            Choice::Audio => {
                let side = side_name(self.sound_side());
                if self.sound == Sound::Now || !self.nes_project {
                    format!("For videos, games and sharing. Sounds the way you hear it now: {side}.")
                } else {
                    format!("For videos, games and sharing. Sounds like the {side} side.")
                }
            }
            Choice::NesMusic => "Plays in NES music players, exactly like the NES side.".into(),
            Choice::Cartridge => "Plays in NES emulators and on a flash cartridge, exactly like the NES side.".into(),
            Choice::Game => "The music and its player, as code for your own NES game.".into(),
            Choice::Midi => match self.midi_notes() {
                MidiNotes::Written => "Saves your notes as you wrote them. Sounds aren't included.".into(),
                MidiNotes::NesPlays => "Saves the notes the NES plays. Sounds aren't included.".into(),
            },
        }
    }

    /// The status line: the job or its result while there is one, else the
    /// chosen card's state.
    pub fn status(&self) -> Status {
        let plain = |t: String| Status { tone: Tone::Plain, head: t, rest: String::new(), show_me: false };
        match self.running {
            Some(pm) => plain(format!("Exporting… {}%", pm / 10)),
            // The limiter's cap held the song back (XP1, d-2026-12-10-44):
            // said first, in plain words, the export's own numbers after it.
            None if !self.result.is_empty() && self.held_back.is_some() && self.chosen() == Choice::Audio => Status {
                tone: Tone::Marks,
                head: format!("Not as loud as {}: any louder would flatten the drums and other sharp sounds.", self.held_back.as_ref().map(|h| h.0.as_str()).unwrap_or_default()),
                rest: self.held_back.as_ref().map(|h| h.1.clone()).unwrap_or_default(),
                show_me: false,
            },
            None if !self.result.is_empty() => plain(self.result.clone()),
            None => self.status_now(),
        }
    }

    /// The chosen card's state, in words; never a count of cycles or bytes,
    /// except the bytes over when the song is too big (spec §6.2).
    fn status_now(&self) -> Status {
        let st = |tone, head: &str, rest: &str, show_me| Status { tone, head: head.into(), rest: rest.into(), show_me };
        match self.chosen() {
            Choice::Midi => match self.midi_notes() {
                MidiNotes::Written => st(Tone::Ready, "Every part is included, one MIDI track per part, with its name.", "", false),
                MidiNotes::NesPlays => st(Tone::Ready, "Every part the NES plays is included, one MIDI track per part, with its name.", "", false),
            },
            Choice::Audio => {
                let side = side_name(self.sound_side());
                st(Tone::Ready, &format!("Ready: the file sounds the way the {side} side plays your song."), "", false)
            }
            c @ (Choice::NesMusic | Choice::Cartridge | Choice::Game) => {
                let what = match c {
                    Choice::Cartridge => "The cartridge",
                    Choice::Game => "The code",
                    _ => "The file",
                };
                let Some(check) = &self.check else {
                    return st(Tone::Plain, "Checking your song…", "", false);
                };
                if check.over > 0 {
                    return st(Tone::Refused, &format!("Too big for an NES file: {} bytes over.", thousands(check.over)), "", true);
                }
                if check.refused.is_some() && self.strict() && check.marks > 0 {
                    let n = things(check.marks);
                    let verb = if check.marks == 1 { "sounds" } else { "sound" };
                    return st(
                        Tone::Refused,
                        &format!("{n} {verb} different on the NES, and More options says Don't export."),
                        "Fix them first, or choose Export the NES version.",
                        true,
                    );
                }
                if let Some(why) = &check.refused {
                    return st(Tone::Refused, why, "", false);
                }
                if check.marks > 0 {
                    let n = things(check.marks);
                    let verb = if check.marks == 1 { "sounds" } else { "sound" };
                    return st(Tone::Marks, &format!("{n} {verb} different on the NES."), &format!("{what} plays the NES version, the one you hear on the NES side."), true);
                }
                if c == Choice::Game {
                    // The other cards' style, the owner's words (d-2026-12-10-57).
                    return st(Tone::Ready, "Ready: the code plays your song the way the NES side does.", "", false);
                }
                st(Tone::Ready, "Ready for the NES: everything plays exactly as you hear it on the NES side.", "", false)
            }
        }
    }

    /// More options for the chosen card (spec §6.2).
    pub fn more(&self) -> Vec<MoreRow> {
        let busy = self.running.is_some();
        let on = |t: &str, p: Pick| (t.to_string(), p, !busy, None);
        let row = |label, items, line: &str| MoreRow { label, items, line: line.to_string() };
        match self.chosen() {
            Choice::Midi => {
                // The mockup (studio-nes/9): the two choices, the second's line under it.
                let mut items = vec![on("The notes you wrote", Pick::Midi(MidiNotes::Written))];
                let mut line = "";
                if self.nes_project {
                    items.push(on("The notes the NES plays", Pick::Midi(MidiNotes::NesPlays)));
                    line = "One note at a time per part, the NES version of every chord; parts with no voice left out.";
                }
                vec![row("", items, line)]
            }
            Choice::Game => {
                // Only this song: once a song is added (the owner, d-2026-12-10-57).
                let mut songs = vec![on("Add a song…", Pick::AddSong)];
                if !self.game_songs.is_empty() {
                    songs.push(on(ONLY_THIS, Pick::OnlyThisSong));
                }
                vec![
                    row("Songs", songs, &self.songs_line()),
                    // Short, so the label and its buttons share a row (d-57).
                    row(
                        "Studio only",
                        vec![on("Export the NES version", Pick::DontExport(false)), on("Don't export", Pick::DontExport(true))],
                        "",
                    ),
                    row("Files", Vec::new(), "A folder: the player, the songs and their samples as source for your game's assembler, and a README on how to call them."),
                ]
            }
            c @ (Choice::NesMusic | Choice::Cartridge) => {
                let mut v = Vec::new();
                if c == Choice::NesMusic {
                    v.push(row("Song info", vec![on("Add song names and lengths (NSFe)", Pick::Nsfe)], ""));
                }
                v.push(row(
                    "If something can't play on the NES",
                    vec![on("Export the NES version", Pick::DontExport(false)), on("Don't export", Pick::DontExport(true))],
                    "",
                ));
                let loop_line = self.check.as_ref().map(|c| c.loop_line.clone()).unwrap_or_default();
                if c == Choice::NesMusic {
                    v.push(row("Loop", Vec::new(), &loop_line));
                } else {
                    let title = if self.title.is_empty() { "your song's name" } else { self.title.as_str() };
                    v.push(row("Title", Vec::new(), &format!("Shown on screen: {title} (the name you save it under).")));
                    v.push(row("Loop", Vec::new(), &loop_line));
                    if let Some(n) = self.check.as_ref().and_then(|c| c.note.clone()) {
                        v.push(row("", Vec::new(), &n));
                    }
                }
                v
            }
            Choice::Audio => {
                let looping = self.opts.range == Range::Loop;
                let mut v = Vec::new();
                if self.nes_project {
                    v.push(row("Sound", vec![on("As you hear it now", Pick::Sound(Sound::Now)), on("Studio", Pick::Sound(Sound::Studio)), on("NES", Pick::Sound(Sound::Nes))], ""));
                }
                let sel_why = "Make a time selection first: drag across empty lane space in the arrangement.";
                v.push(row(
                    "Range",
                    vec![on("Whole song", Pick::RangeSong), on("Loop", Pick::RangeLoop), ("Selection".into(), Pick::RangeSelection, !busy && self.has_selection, (!self.has_selection).then_some(sel_why))],
                    "",
                ));
                v.push(row("Format", vec![on("44.1 kHz", Pick::Rate(44_100)), on("48 kHz", Pick::Rate(48_000)), on("16-bit", Pick::Bits(16)), on("24-bit", Pick::Bits(24))], ""));
                let loop_why = (!looping).then_some("Loop files are made only for the Loop range.");
                let lf = |t: &str, p| (t.to_string(), p, !busy && looping, loop_why);
                v.push(row("Loop files", vec![lf("One WAV + loop points", Pick::Single), lf("Intro + loop", Pick::Split), lf("JSON", Pick::Json)], ""));
                v.push(row("Stems", vec![on("Mix only", Pick::StemsNone), on("One file per part (stems)", Pick::StemsChannels), on("Groups", Pick::StemsGroups)], ""));
                // XP2: the LUFS target is one of four presets, on a row of their own.
                v.push(row("Loudness", vec![on("As it plays", Pick::LoudAuthentic), on("Peak −1 dBFS", Pick::LoudPeak)], ""));
                let lufs = matches!(self.opts.loudness, Loudness::Lufs { .. });
                let custom = lufs && self.preset == Preset::Custom;
                let line = if lufs && !custom { self.preset_line() } else { String::new() };
                v.push(row("", Preset::ALL.into_iter().map(|p| on(p.name(), Pick::Loud(p))).collect(), &line));
                if custom {
                    let step = |t: &str, s: Step, why: &'static str| {
                        let ok = self.can_step(s);
                        (t.to_string(), Pick::Custom(s), !busy && ok, (!ok).then_some(why))
                    };
                    v.push(row(
                        "",
                        vec![
                            step("Quieter", Step::Quieter, "Quieter goes down 1 LU per click; this is the quietest target here."),
                            step("Louder", Step::Louder, "Louder goes up 1 LU per click; this is the loudest target here."),
                            step("Lower peak", Step::LowerPeak, "Lower peak goes down 0.5 dB per click; this is the lowest ceiling here."),
                            step("Higher peak", Step::HigherPeak, "Higher peak goes up 0.5 dB per click; this is the highest ceiling here: the export always stays under full scale."),
                        ],
                        &self.preset_line(),
                    ));
                }
                v
            }
        }
    }

    /// For a game: the songs in order, in words.
    pub fn songs_line(&self) -> String {
        let this = if self.title.is_empty() { "this song".to_string() } else { self.title.clone() };
        if self.game_songs.is_empty() {
            let _ = this;
            return "Exports this song. Songs you add share the same player, and each gets its own number.".to_string();
        }
        let names: Vec<String> = self.game_songs.iter().map(|p| p.file_stem().and_then(|n| n.to_str()).unwrap_or("song").to_string()).collect();
        format!("{} songs, in this order: {this}, {}.", capitalised(&words(names.len() + 1)), names.join(", "))
    }

    /// For a game: adds a song from another project (`path`, `project`).
    /// Refused, with the words why, when it is this song, already added,
    /// or for another console (`this`: this project's).
    pub fn add_song(&mut self, path: std::path::PathBuf, project: &crate::file::Project, this: crate::target::Target, this_path: &str) -> Result<(), String> {
        use crate::target::Target as T;
        let name = path.file_stem().and_then(|n| n.to_str()).unwrap_or("That project").to_string();
        if !this_path.is_empty() && std::path::Path::new(this_path) == path.as_path() {
            return Err(format!("{name} is this song: it is in the export already."));
        }
        if self.game_songs.contains(&path) {
            return Err(format!("{name} is in the list already."));
        }
        match (project.target, this) {
            (T::None, _) => return Err(format!("{name} is a just-music project: it has no NES voices.")),
            (a, b) if a != b => return Err(format!("{name} is for another console: songs in one export share the player, so they need the same console.")),
            _ => {}
        }
        self.game_songs.push(path);
        self.result.clear();
        Ok(())
    }

    /// The group chips' words (Audio, Groups stems), in order.
    pub fn group_chips(&self) -> Vec<String> {
        (0..8).map(|l| format!("{} · {}", SHORT_LANE[l], GROUP_NAMES[self.group_of[l] as usize])).collect()
    }

    /// Every word the dialog shows, in reading order: the title, the cards,
    /// the status line, More options (when open), the buttons.
    pub fn face_text(&self) -> Vec<String> {
        let mut v = vec![TITLE.to_string()];
        for c in self.cards() {
            v.push(c.name.to_string());
            v.push(c.line);
        }
        let s = self.status();
        v.push(s.head);
        if !s.rest.is_empty() {
            v.push(s.rest);
        }
        if s.show_me && self.running.is_none() {
            v.push(SHOW_ME.into());
        }
        if self.more {
            v.push("MORE OPTIONS".into());
            for r in self.more() {
                if !r.label.is_empty() {
                    v.push(r.label.into());
                }
                v.extend(r.items.into_iter().map(|i| i.0));
                if !r.line.is_empty() {
                    v.push(r.line);
                }
            }
            if self.chosen() == Choice::Audio && matches!(self.opts.stems, Stems::Groups(_)) {
                v.extend(self.group_chips());
            }
            if self.target().is_some() {
                v.push(DETAILS.into());
            }
        }
        v.extend(self.buttons().into_iter().map(String::from));
        v
    }

    /// The buttons, in order.
    pub fn buttons(&self) -> Vec<&'static str> {
        if self.running.is_some() {
            vec![CANCEL]
        } else {
            vec![if self.more { FEWER } else { MORE }, CANCEL, GO]
        }
    }
}

/// The dialog's width (spec §6.1).
pub const WIDTH: f32 = 560.0;

/// The loudness toggles' ids (XP2), and the scrolling part's and its
/// content's (d-2026-12-10-46), so the state file lists where they are.
pub const LOUD_REGIONS: [&str; 12] = [
    SCROLL,
    "export-body",
    "export-loud-authentic",
    "export-loud-peak",
    "export-loud-game",
    "export-loud-streaming",
    "export-loud-broadcast",
    "export-loud-custom",
    "export-loud-quieter",
    "export-loud-louder",
    "export-loud-lower-peak",
    "export-loud-higher-peak",
];

/// A More options toggle's id, for the loudness ones.
fn pick_id(p: Pick) -> Option<&'static str> {
    let i = match p {
        Pick::LoudAuthentic => 2,
        Pick::LoudPeak => 3,
        Pick::Loud(pr) => 4 + Preset::ALL.iter().position(|x| *x == pr)?,
        Pick::Custom(Step::Quieter) => 8,
        Pick::Custom(Step::Louder) => 9,
        Pick::Custom(Step::LowerPeak) => 10,
        Pick::Custom(Step::HigherPeak) => 11,
        _ => return None,
    };
    Some(LOUD_REGIONS[i])
}

/// A loudness row (and For a game's Songs row, EE2) with a caption under
/// its buttons: 8 px between them.
pub fn caption_gap(r: &MoreRow) -> bool {
    !r.line.is_empty() && r.items.first().is_some_and(|i| matches!(i.1, Pick::Loud(_) | Pick::Custom(_) | Pick::AddSong))
}

/// What a Custom step does, on hover.
pub fn step_help(p: Pick) -> Option<&'static str> {
    match p {
        Pick::Custom(Step::Quieter) => Some("Quieter: the target goes down 1 LU per click."),
        Pick::Custom(Step::Louder) => Some("Louder: the target goes up 1 LU per click."),
        Pick::Custom(Step::LowerPeak) => Some("Lower peak: the true-peak ceiling goes down 0.5 dB per click."),
        Pick::Custom(Step::HigherPeak) => Some("Higher peak: the true-peak ceiling goes up 0.5 dB per click."),
        _ => None,
    }
}

/// A measured level, one decimal, true minus sign: −17.9.
fn measured(v: f64) -> String {
    let t = format!("{:.1}", v.abs());
    if v < 0.0 && t != "0.0" { format!("\u{2212}{t}") } else { t }
}

/// A level in words with a true minus sign: −16, −14.5.
fn minus(v: f64) -> String {
    let t = if v.fract() == 0.0 { format!("{}", v.abs()) } else { format!("{:.1}", v.abs()) };
    if v < 0.0 { format!("\u{2212}{t}") } else { t }
}

/// A More options toggle; a disabled one says why on hover (E3).
fn toggle(cx: &mut Context, s: Signals, d: &ExportDialog, text: String, p: Pick, enabled: bool, why: Option<&'static str>) {
    let on = d.picked(p);
    let why = if d.running.is_some() { Some("Wait for the export to finish (or cancel it).") } else { why };
    let button = move |cx: &mut Context| {
        let b = Button::new(cx, move |cx| Label::new(cx, text.clone()))
            .class("btn")
            .toggle_class("checked", on)
            .disabled(!enabled)
            .on_press(move |cx| {
                if p == Pick::AddSong {
                    add_song(s);
                } else {
                    cx.emit(AppEvent::ExportPick(p));
                }
            });
        let b = match pick_id(p) {
            Some(id) => b.id(id),
            None => b,
        };
        // Custom's steps say their size (owner, d-2026-12-10-46).
        let b = match step_help(p).filter(|_| enabled) {
            Some(h) => b.help(h),
            None => b,
        };
        super::dialog::place(b);
    };
    match why.filter(|_| !enabled) {
        // On a wrapper: a disabled button is never hovered.
        Some(why) => {
            crate::tip_wrap(cx, button).help(why);
        }
        None => button(cx),
    }
}

/// For a game's Add a song…: the project chooser (`CARTWAVE_ADD_SONG`
/// instead, for scripted tests), then the song is added to the list, or the
/// status line says why not.
fn add_song(s: Signals) {
    let cur = s.file_path.get_untracked();
    let path = match crate::dev::var_os("CARTWAVE_ADD_SONG") {
        Some(p) => std::path::PathBuf::from(p),
        None => match crate::dialogs::Chooser::project(false, &cur).pick("Add") {
            crate::dialogs::Picked::File(p) => p,
            crate::dialogs::Picked::Canceled => return,
            crate::dialogs::Picked::NoChooser(words) => {
                s.export_dlg.update(|d| {
                    if let Some(d) = d {
                        d.result = words.clone();
                    }
                });
                return;
            }
        },
    };
    let this = s.target.get_untracked();
    let r = crate::file::load(&path).map_err(|e| format!("Couldn't open {}: {e}", crate::shown::file_name(&path)));
    s.export_dlg.update(|d| {
        if let Some(d) = d {
            if let Err(why) = r.and_then(|p| d.add_song(path.clone(), &p, this, &cur)) {
                d.result = crate::shown::without_home(&why);
            }
        }
    });
}

/// A radio card: the ring and dot, the name, its line. A click (or Space
/// on it, from the keyboard) chooses it.
fn card(cx: &mut Context, c: Card, busy: bool) {
    let choice = c.choice;
    let h = HStack::new(cx, move |cx| {
        // The ring, and the dot in it when chosen (the mockup's .radio).
        HStack::new(cx, |cx| {
            Element::new(cx).class("export-dot").toggle_class("on", c.on).hoverable(false);
        })
        .class("export-radio")
        .toggle_class("on", c.on)
        .hoverable(false);
        VStack::new(cx, |cx| {
            Label::new(cx, c.name).class("export-card-name").height(Auto).hoverable(false);
            Label::new(cx, c.line.clone()).class("export-card-line").height(Auto).hoverable(false);
        })
        .class("export-card-text")
        .height(Auto)
        .hoverable(false);
    })
    .class("export-card")
    .id(choice.card_id())
    .toggle_class("checked", c.on)
    .height(Auto)
    .navigable(true)
    .disabled(busy)
    .on_press(move |cx| cx.emit(AppEvent::ExportPick(Pick::Choice(choice))));
    super::dialog::place(h);
}

fn status_line(cx: &mut Context, s: Status) {
    HStack::new(cx, |cx| {
        let mark = match s.tone {
            Tone::Ready => Some(("✓", "export-ok")),
            Tone::Marks => Some(("▲", "export-amber")),
            Tone::Refused => Some(("✕", "export-refused")),
            Tone::Plain => None,
        };
        if let Some((m, class)) = mark {
            Label::new(cx, m).class("export-mark").class(class);
        }
        VStack::new(cx, |cx| {
            Label::new(cx, s.head.clone()).class("export-status").toggle_class("export-head", s.tone != Tone::Ready && s.tone != Tone::Plain);
            if !s.rest.is_empty() {
                Label::new(cx, s.rest.clone()).class("export-status");
            }
        })
        .class("export-status-text");
        if s.show_me {
            let b = Button::new(cx, |cx| Label::new(cx, SHOW_ME))
                .class("btn")
                .id("export-show-me")
                .on_press(|cx| cx.emit(AppEvent::ExportShowFixes))
                .help("Open the list of what sounds different, with a fix for each.");
            super::dialog::place(b);
        }
    })
    .class("export-status-row");
}

pub fn build(cx: &mut Context, s: Signals) {
    let open = Memo::new(move |_| s.export_dlg.get().is_some());
    Binding::new(cx, open, move |cx| {
        if !open.get() {
            super::dialog::closed();
            return;
        }
        super::modal::Backdrop::new(cx, AppEvent::ExportClose)
            .class("modal-backdrop")
            .position_type(PositionType::Absolute)
            .width(Stretch(1.0))
            .height(Stretch(1.0));
        Binding::new(cx, s.export_dlg, move |cx| {
            let Some(d) = s.export_dlg.get() else { return };
            let busy = d.running.is_some();
            super::dialog::begin();
            let panel = VStack::new(cx, |cx| {
                super::dialog::Keys.build(cx);
                Label::new(cx, TITLE).class("export-title");
                Element::new(cx).class("export-rule");
                // The cards, the status line and More options scroll when the
                // window is too short; the title and the buttons never do.
                let body = d.clone();
                ScrollView::new(cx, move |cx| {
                    let d = &body;
                    VStack::new(cx, |cx| {
                        VStack::new(cx, |cx| {
                            for c in d.cards() {
                                card(cx, c, busy);
                            }
                        })
                        .class("export-cards");
                        status_line(cx, d.status());
                        if d.more {
                            more(cx, s, d);
                        }
                    })
                    .id("export-body")
                    .width(Pixels(WIDTH - 32.0))
                    .height(Auto)
                    .gap(Pixels(GAP));
                })
                .id(SCROLL)
                .class("export-scroll")
                .show_vertical_scrollbar(true)
                .width(Stretch(1.0))
                .height(Auto)
                .show_horizontal_scrollbar(false);
                Element::new(cx).class("export-rule");
                HStack::new(cx, |cx| {
                    if busy {
                        Element::new(cx).width(Stretch(1.0)).height(Pixels(1.0));
                        let b = Button::new(cx, |cx| Label::new(cx, CANCEL)).class("btn").id("export-cancel").on_press(|cx| cx.emit(AppEvent::ExportCancel));
                        super::dialog::place(b);
                        return;
                    }
                    let b = Button::new(cx, |cx| Label::new(cx, if d.more { FEWER } else { MORE }))
                        .class("btn")
                        .id("export-more")
                        .on_press(|cx| cx.emit(AppEvent::ExportPick(Pick::More)))
                        .help("More choices for this kind of file. Remembered for next time.");
                    super::dialog::place(b);
                    Element::new(cx).width(Stretch(1.0)).height(Pixels(1.0));
                    let b = Button::new(cx, |cx| Label::new(cx, CANCEL))
                        .class("btn")
                        .id("export-cancel")
                        .on_press(|cx| cx.emit(AppEvent::ExportClose))
                        .help("Close (Esc). Your choices are kept for next time.");
                    super::dialog::place(b);
                    // Export… is the dialog's one white default button (DG-01): Enter presses it.
                    match d.blocked() {
                        // On a wrapper: a disabled button is never hovered (E3).
                        Some(why) => {
                            crate::tip_wrap(cx, |cx| {
                                super::dialog::default_button(cx, GO, None).id("export-go");
                            })
                            .help(why);
                        }
                        None => {
                            super::dialog::default_button(cx, GO, Some(|cx| cx.emit(AppEvent::ExportGo))).id("export-go").help("Choose where to save, then export (Enter).");
                        }
                    }
                })
                .class("export-buttons");
            })
            .class("export-dialog")
            .id("export-dialog")
            .position_type(PositionType::Absolute)
            // Under the export key, right-aligned with it (spec §6.1).
            .left(Stretch(1.0))
            .right(Pixels(super::barfit::PAD))
            .width(Pixels(WIDTH))
            .top(Pixels(crate::menubar::height() + crate::theme::tokens::TOPBAR_HEIGHT - 8.0));
            super::dialog::frame(panel);
            // Fits the dialog in the window (owner, d-2026-12-10-46). After
            // the dialog, so its bounds are known when this one's arrive;
            // never hovered, draws nothing.
            Fit.build(cx, |_| {}).position_type(PositionType::Absolute).width(Stretch(1.0)).height(Stretch(1.0)).hoverable(false);
        });
    });
}

/// The scrolling part's id.
pub const SCROLL: &str = "export-scroll";
/// The space under the dialog, to the window's bottom edge (px).
pub const BOTTOM_MARGIN: f32 = 8.0;
/// The dialog's gap between its parts (`.export-dialog`'s CSS gap), kept
/// inside the scrolling part.
const GAP: f32 = 8.0;

/// Covers the window, under the dialog: when it is laid out (the dialog
/// opens or changes) or the window is resized, the scrolling part gets at
/// most the height that keeps the dialog's bottom 8 px above the window's.
struct Fit;

impl View for Fit {
    fn element(&self) -> Option<&'static str> {
        Some("export-fit")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|we, _| {
            if let WindowEvent::GeometryChanged(_) = we {
                let (Some(sv), Some(panel)) = (cx.resolve_entity_identifier(SCROLL), cx.resolve_entity_identifier("export-dialog")) else { return };
                let (win, sb, pb, k) = (cx.bounds(), cx.cache.get_bounds(sv), cx.cache.get_bounds(panel), cx.scale_factor());
                let max = fit_height(win.y + win.h, sb.y, pb.y + pb.h - (sb.y + sb.h), BOTTOM_MARGIN * k) / k;
                cx.with_current(sv, |cx| cx.set_max_height(Units::Pixels(max)));
            }
        });
    }
}

/// The scrolling part's most height (physical px): from its top to the
/// window's bottom less the margin and what sits under it in the dialog.
pub fn fit_height(window_bottom: f32, scroll_top: f32, under_scroll: f32, margin: f32) -> f32 {
    (window_bottom - margin - under_scroll - scroll_top).max(40.0)
}

/// More options: the chosen card's rows.
fn more(cx: &mut Context, s: Signals, d: &ExportDialog) {
    let busy = d.running.is_some();
    VStack::new(cx, |cx| {
        Label::new(cx, "MORE OPTIONS").class("section-title");
        for r in d.more() {
            VStack::new(cx, |cx| {
                // A long label (the NES cards' question) sits on its own line.
                let long = r.label.chars().count() > 16;
                if long {
                    Label::new(cx, r.label).class("export-label").class("export-label-long");
                }
                HStack::new(cx, |cx| {
                    Label::new(cx, if long { "" } else { r.label }).class("export-label");
                    HStack::new(cx, |cx| {
                        for (text, p, enabled, why) in r.items.clone() {
                            toggle(cx, s, d, text, p, enabled, why);
                        }
                        if !r.line.is_empty() && r.items.is_empty() {
                            Label::new(cx, r.line.clone()).class("export-status");
                        }
                    })
                    .class("export-items");
                })
                .class("export-row")
                // A label beside lines of words sits level with the first (d-57).
                .alignment(if r.items.is_empty() && !r.line.is_empty() { Alignment::TopLeft } else { Alignment::Left });
                if !r.line.is_empty() && !r.items.is_empty() {
                    Label::new(cx, r.line.clone()).class("export-status").class("export-note");
                }
            })
            .height(Auto)
            // The same 8 px under a label on its own line as under MORE OPTIONS
            // (the export-more gap; the owner, d-2026-12-08-15: the choices sat on the words).
            // XP2 (owner, d-2026-12-10-46): 8 px between the loudness buttons and their caption.
            .gap(Pixels(if r.label.chars().count() > 16 || caption_gap(&r) { 8.0 } else { 0.0 }));
        }
        if d.chosen() == Choice::Audio && matches!(d.opts.stems, Stems::Groups(_)) {
            let chips = d.group_chips();
            for (label, lanes) in [("Groups", 0..4), ("", 4..8)] {
                HStack::new(cx, |cx| {
                    Label::new(cx, label).class("export-label");
                    HStack::new(cx, |cx| {
                        for lane in lanes {
                            let t = chips[lane].clone();
                            let b = Button::new(cx, move |cx| Label::new(cx, t.clone()))
                                .class("btn")
                                .disabled(busy)
                                .on_press(move |cx| cx.emit(AppEvent::ExportGroup(lane)));
                            super::dialog::place(b);
                        }
                    })
                    .class("export-items");
                })
                .class("export-row");
            }
        }
        if d.target().is_some() {
            HStack::new(cx, |cx| {
                Label::new(cx, "").class("export-label");
                let b = Button::new(cx, |cx| Label::new(cx, DETAILS))
                    .class("btn")
                    .id("export-details")
                    .on_press(|cx| cx.emit(AppEvent::ExportShowMe))
                    .help("Details: what sounds different on the NES, and the file's size and the console's work per frame.");
                super::dialog::place(b);
            })
            .class("export-row");
        }
    })
    .class("export-more");
}

#[cfg(test)]
#[path = "export_dialog_loudness_tests.rs"]
mod loudness_tests;

#[cfg(test)]
#[path = "export_dialog_game_tests.rs"]
mod game_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_and_mode_are_picked_remembered_and_restored() {
        let mut d = ExportDialog::new(false);
        assert_eq!((d.chosen(), d.target(), d.strict()), (Choice::Audio, None, false));
        assert_eq!(d.blocked(), None, "WAV exports as before");
        d.pick(Pick::Choice(Choice::Cartridge), None);
        d.pick(Pick::DontExport(true), None);
        assert!(d.picked(Pick::Choice(Choice::Cartridge)) && d.picked(Pick::DontExport(true)) && !d.picked(Pick::DontExport(false)));
        let mut e = ExportDialog::new(false);
        e.restore(&d.remembered(), None);
        assert_eq!((e.target(), e.strict()), (Some(Target::Rom), true));
        // Old settings (no target, no mode) open on WAV, Warn.
        let mut f = ExportDialog::new(false);
        f.restore(&["range:song".to_string(), "target:mp3".to_string()], None);
        assert_eq!((f.target(), f.strict()), (None, false));
        // Settings from before SN7 open on the same file and mode.
        let mut g = ExportDialog::new(false);
        g.restore(&["target:rom".to_string(), "mode:strict".to_string()], None);
        assert_eq!((g.target(), g.strict()), (Some(Target::Rom), true));
    }

    #[test]
    fn a_hardware_target_waits_for_the_checker_and_says_why_it_refuses() {
        let mut d = ExportDialog::new(false);
        d.pick(Pick::Choice(Choice::NesMusic), None);
        assert_eq!(d.blocked().as_deref(), Some("Checking your song…"));
        d.check = Some(Check { refused: Some("Doesn't fit: 12 bytes over.".into()), over: 12, ..Check::default() });
        assert_eq!(d.blocked().as_deref(), Some("Too big for an NES file: 12 bytes over."));
        d.check = Some(Check::default());
        assert_eq!(d.blocked(), None);
        // A new mode asks the checker again.
        assert!(d.pick(Pick::DontExport(true), None));
        assert_eq!(d.check, None);
    }
}
