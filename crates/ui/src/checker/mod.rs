//! The checker (phase A spec §3, ticket T44): a pure function from a
//! description of the song to one report of findings.
//!
//! [`check`] takes a [`Song`] (the target, the tracks with their channels,
//! notes, controls and devices, the DPCM samples, Main, and, once the
//! exporter and the 6502 engine exist, the export's size and CPU numbers) and
//! returns a [`Report`]: every [`Finding`] with its [`Rule`] (`K-08`…), its
//! [`Severity`], the [`Place`] it applies to, a plain-language message and the
//! Fit to hardware where the spec gives one.
//!
//! **Severity** (spec §3): a **Mark** is something the editor plays that the
//! hardware export won't play the same way: warned, and a strict export
//! refuses while one remains. A Mark may be a *studio feature* ("Mark (S)"):
//! the track plays as a studio track in the editor while it has one (§2).
//! **Info** is something the hardware really does: shown in the report, never
//! a warning, never a refusal. A rule the hardware doesn't have is a bug.
//!
//! The input types are the checker's own, so it doesn't depend on how the
//! project model stores them: an adapter (T45) builds a [`Song`] from the
//! project. [`Target`] is the model's (T43, `target.rs`); channels are the
//! driver's lanes (`chip::driver::LANE_*`).
//!
//! The app and the export build their [`Song`] in `checker::adapter` (one path since T67). No allocation concerns: this runs on the UI
//! thread, never the audio thread.

use chip::driver::{LANES, LANE_DMC, LANE_NOISE, LANE_P1, LANE_P2, LANE_SAW, LANE_TRI, LANE_V1, LANE_V2};
use chip::pitch::{self, Osc};
use chip::voice::VoiceKind;

pub mod adapter;
pub mod panel;
#[cfg(test)]
mod tests;

// ----------------------------------------------------------------------------
// Hardware numbers (each cited where it is used)
// ----------------------------------------------------------------------------

/// The DMC sample window's start (D-02: $C000 + A × 64).
pub const DPCM_BASE: u32 = 0xC000;
/// DMC sample addresses step by 64 bytes (D-02).
pub const DPCM_ALIGN: u32 = 64;
/// The last DMC start address, $C000 + 255 × 64 (D-02).
pub const DPCM_LAST_START: u32 = 0xFFC0;
/// The longest DMC sample, 255 × 16 + 1 bytes (D-02; `chip::samples::MAX_SAMPLE_BYTES`).
pub const DPCM_MAX_BYTES: u32 = 4081;
/// The 6502's address space ends at $FFFF; a DMC read past it wraps to $8000 (D-04).
pub const ADDRESS_END: u32 = 0x1_0000;
/// The NSF's load window, $8000–$FFFF, unbankswitched (S-01).
pub const NSF_CAPACITY: u32 = 0x8000;
/// The sample window, $C000–$FFFF (D-02, D-03).
pub const SAMPLE_WINDOW: u32 = ADDRESS_END - DPCM_BASE;
/// A ROM's vectors (NMI, reset, IRQ) at $FFFA–$FFFF (D-03, S-02).
pub const VECTOR_BYTES: u32 = 6;
/// CPU cycles in one NTSC frame, rounded down from 29,780.5: the engine's
/// frame must end before the next (S-03; NESdev "Cycle reference chart").
pub const FRAME_CYCLES: u32 = 29_780;
/// The saw's accumulator rate above which it wraps and distorts (K-05).
pub const SAW_RATE_CLEAN_MAX: u8 = 42;

// ----------------------------------------------------------------------------
// The input: a description of the song
// ----------------------------------------------------------------------------

/// The hardware target: the model's own (T43, `crate::target`).
pub use crate::target::Target;

/// An expansion chip (C-04). Phase A has one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expansion {
    Vrc6,
}

/// The expansion chip a voice type belongs to; `None` for the 2A03's own.
pub fn expansion_of(v: VoiceKind) -> Option<Expansion> {
    match v {
        VoiceKind::Vrc6Pulse | VoiceKind::Saw => Some(Expansion::Vrc6),
        _ => None,
    }
}

/// One note, in the arrangement's ticks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    pub start: u64,
    pub len: u64,
    /// MIDI pitch, A4 = 69 = 440 Hz.
    pub pitch: u8,
    /// A per-note volume, when the note sets one (K-02).
    pub volume: Option<u8>,
    /// DPCM: the sample this note plays, `None` when none is assigned (N-08).
    pub sample: Option<usize>,
}

impl Note {
    pub fn new(start: u64, len: u64, pitch: u8) -> Self {
        Self { start, len, pitch, volume: None, sample: None }
    }

    fn end(&self) -> u64 {
        self.start.saturating_add(self.len)
    }
}

/// A MIDI effect, in chain order before the instrument (N-01).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MidiEffect {
    /// Chip Arp: chords into frame-locked arpeggios (one note at a time).
    ChipArp,
    /// Chord: adds `extra` notes to every note.
    Chord { extra: u8 },
    /// Scale: moves each note into a scale, one note for one note.
    Scale,
}

/// An audio effect on a track (K-07).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioEffect {
    Compressor,
    Limiter,
    Delay,
    Reverb,
}

impl AudioEffect {
    fn name(self) -> &'static str {
        match self {
            AudioEffect::Compressor => "Compressor",
            AudioEffect::Limiter => "Limiter",
            AudioEffect::Delay => "Delay",
            AudioEffect::Reverb => "Reverb",
        }
    }
}

/// What a track's automation moves (K-08, K-09).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Automated {
    /// The fader (K-08: the export plays the channel at full level).
    Fader,
    /// Pan (K-08: the console is mono).
    Pan,
    /// A channel control (volume, duty, …): quantised, on the frame tick (K-09).
    Control,
}

/// One track, as the checker sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub name: String,
    pub voice: VoiceKind,
    /// The console channel (0..8, `chip::driver::LANE_*`); `None`: a studio track.
    pub channel: Option<usize>,
    pub notes: Vec<Note>,
    /// Fader in dB; 0 dB = unity.
    pub fader_db: f32,
    /// Pan, 0 = centre.
    pub pan: i8,
    /// Unison voices per note (1 = off).
    pub unison: u8,
    /// Unison detune spread in cents (heard only with unison above 1).
    pub detune: u8,
    /// Per-voice drift in cents (0 = off).
    pub drift: u8,
    pub midi_effects: Vec<MidiEffect>,
    pub audio_effects: Vec<AudioEffect>,
    pub automation: Vec<Automated>,
    /// The hardware envelope / length counter is in use (K-03).
    pub hw_envelope: bool,
    /// Pulse: the sweep is in use (K-04).
    pub sweep: bool,
    /// Saw: the accumulator rate, 0–63 (K-05).
    pub saw_rate: u8,
    /// The highest pitch offset (semitones) the instrument's arpeggio and
    /// pitch macros reach above a note: 0 without macros (N-04).
    pub macro_up: u8,
}

impl Track {
    /// A plain track of `voice` on `channel`: fader 0 dB, centred, no studio
    /// controls, no devices, no notes.
    pub fn new(name: &str, voice: VoiceKind, channel: Option<usize>) -> Self {
        Self {
            name: name.into(),
            voice,
            channel,
            notes: Vec::new(),
            fader_db: 0.0,
            pan: 0,
            unison: 1,
            detune: 0,
            drift: 0,
            midi_effects: Vec::new(),
            audio_effects: Vec::new(),
            automation: Vec::new(),
            hw_envelope: false,
            sweep: false,
            saw_rate: 0,
            macro_up: 0,
        }
    }
}

/// A DPCM sample as laid out in the sample ROM (D-02, D-04).
#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    pub name: String,
    /// The CPU address it starts at.
    pub address: u32,
    /// Its length in bytes.
    pub length: u32,
}

/// Main and the output filter (K-10): after the chip mix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Main {
    pub gain_db: f32,
    pub devices: usize,
    pub output_filter: bool,
}

impl Default for Main {
    fn default() -> Self {
        Self { gain_db: 0.0, devices: 0, output_filter: false }
    }
}

/// Which hardware export the size numbers are for (S-01, S-02).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportKind {
    /// NSF / NSFe, not bankswitched (S-01).
    Nsf,
    /// NES ROM: NROM-256 for the 2A03, mapper 24 with one fixed set of banks
    /// for the VRC6 (S-02, §5.3): 32 KB of PRG either way in phase A.
    Rom,
}

/// The exporter's size numbers (S-01, S-02, D-03). Stubbed until the
/// exporter exists: [`Song::export`] is `None` and these rules stay silent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportSize {
    pub kind: ExportKind,
    /// Engine code + song data (+ a ROM's player shell) in bytes.
    pub code: u32,
    /// The samples' span from $C000 with their 64-byte alignment.
    pub samples: u32,
}

/// The engine's measured CPU cycles per frame (S-03), with DMC stalls:
/// PLAY on every frame (the ROM adds its NMI); INIT, which runs once before
/// the first frame, isn't in it (SN9).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CpuProfile {
    pub cycles_per_frame: Vec<u32>,
}

/// The whole song, as the checker sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct Song {
    pub target: Target,
    pub tracks: Vec<Track>,
    pub samples: Vec<Sample>,
    pub main: Main,
    pub export: Option<ExportSize>,
    pub cpu: Option<CpuProfile>,
}

impl Song {
    pub fn new(target: Target) -> Self {
        Self { target, tracks: Vec::new(), samples: Vec::new(), main: Main::default(), export: None, cpu: None }
    }
}

// ----------------------------------------------------------------------------
// The output: one report
// ----------------------------------------------------------------------------

/// The spec's rules (§3), by ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Rule {
    C01,
    C02,
    C03,
    C04,
    N01,
    N02,
    N03,
    N04,
    N05,
    N06,
    N07,
    N08,
    K01,
    K02,
    K03,
    K04,
    K05,
    K06,
    K07,
    K08,
    K09,
    K10,
    D01,
    D02,
    D03,
    D04,
    D05,
    D06,
    S01,
    S02,
    S03,
    T01,
    T02,
    T03,
}

const APU: &str = "https://www.nesdev.org/wiki/APU";
const APU_PULSE: &str = "https://www.nesdev.org/wiki/APU_Pulse";
const APU_SWEEP: &str = "https://www.nesdev.org/wiki/APU_Sweep";
const APU_TRIANGLE: &str = "https://www.nesdev.org/wiki/APU_Triangle";
const APU_NOISE: &str = "https://www.nesdev.org/wiki/APU_Noise";
const APU_DMC: &str = "https://www.nesdev.org/wiki/APU_DMC";
const APU_ENVELOPE: &str = "https://www.nesdev.org/wiki/APU_Envelope";
const APU_MIXER: &str = "https://www.nesdev.org/wiki/APU_Mixer";
const VRC6_AUDIO: &str = "https://www.nesdev.org/wiki/VRC6_audio";
const VRC6: &str = "https://www.nesdev.org/wiki/VRC6";
const CPU_MAP: &str = "https://www.nesdev.org/wiki/CPU_memory_map";
const DMA: &str = "https://www.nesdev.org/wiki/DMA";
const NSF: &str = "https://www.nesdev.org/wiki/NSF";
const NROM: &str = "https://www.nesdev.org/wiki/NROM";
const CYCLES: &str = "https://www.nesdev.org/wiki/Cycle_reference_chart";

impl Rule {
    pub const ALL: [Rule; 34] = [
        Rule::C01, Rule::C02, Rule::C03, Rule::C04,
        Rule::N01, Rule::N02, Rule::N03, Rule::N04, Rule::N05, Rule::N06, Rule::N07, Rule::N08,
        Rule::K01, Rule::K02, Rule::K03, Rule::K04, Rule::K05, Rule::K06, Rule::K07, Rule::K08, Rule::K09, Rule::K10,
        Rule::D01, Rule::D02, Rule::D03, Rule::D04, Rule::D05, Rule::D06,
        Rule::S01, Rule::S02, Rule::S03,
        Rule::T01, Rule::T02, Rule::T03,
    ];

    /// The spec's ID, e.g. "K-08".
    pub fn id(self) -> &'static str {
        match self {
            Rule::C01 => "C-01",
            Rule::C02 => "C-02",
            Rule::C03 => "C-03",
            Rule::C04 => "C-04",
            Rule::N01 => "N-01",
            Rule::N02 => "N-02",
            Rule::N03 => "N-03",
            Rule::N04 => "N-04",
            Rule::N05 => "N-05",
            Rule::N06 => "N-06",
            Rule::N07 => "N-07",
            Rule::N08 => "N-08",
            Rule::K01 => "K-01",
            Rule::K02 => "K-02",
            Rule::K03 => "K-03",
            Rule::K04 => "K-04",
            Rule::K05 => "K-05",
            Rule::K06 => "K-06",
            Rule::K07 => "K-07",
            Rule::K08 => "K-08",
            Rule::K09 => "K-09",
            Rule::K10 => "K-10",
            Rule::D01 => "D-01",
            Rule::D02 => "D-02",
            Rule::D03 => "D-03",
            Rule::D04 => "D-04",
            Rule::D05 => "D-05",
            Rule::D06 => "D-06",
            Rule::S01 => "S-01",
            Rule::S02 => "S-02",
            Rule::S03 => "S-03",
            Rule::T01 => "T-01",
            Rule::T02 => "T-02",
            Rule::T03 => "T-03",
        }
    }

    /// The hardware documentation the spec cites for the rule (empty where
    /// the rule is Cartwave's own: C-03, N-06, N-08, K-06, K-07, K-09, K-10,
    /// T-02, T-03).
    pub fn sources(self) -> &'static [&'static str] {
        match self {
            Rule::C01 | Rule::C02 => &[APU, VRC6_AUDIO],
            Rule::C04 => &[VRC6],
            Rule::N01 => &[APU],
            Rule::N02 => &[APU_PULSE, APU_SWEEP],
            Rule::N03 | Rule::N04 => &[APU_TRIANGLE],
            Rule::N05 | Rule::K05 => &[VRC6_AUDIO],
            Rule::N07 => &[APU_NOISE],
            Rule::K01 => &[APU_PULSE, VRC6_AUDIO],
            Rule::K02 => &[APU_TRIANGLE, APU_DMC],
            Rule::K03 => &[APU_ENVELOPE],
            Rule::K04 => &[APU_SWEEP],
            Rule::K08 => &[APU_MIXER],
            Rule::D01 | Rule::D02 | Rule::D04 | Rule::D06 => &[APU_DMC],
            Rule::D03 => &[APU_DMC, CPU_MAP],
            Rule::D05 => &[APU_DMC, DMA],
            Rule::S01 => &[NSF],
            Rule::S02 => &[NROM, VRC6],
            Rule::S03 => &[CYCLES],
            Rule::T01 => &[CYCLES, NSF],
            Rule::C03 | Rule::N06 | Rule::N08 | Rule::K06 | Rule::K07 | Rule::K09 | Rule::K10 | Rule::T02 | Rule::T03 => &[],
        }
    }
}

/// Mark (warned; a strict export refuses) or Info (never either).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Mark,
    Info,
}

/// Where a finding applies: what the UI puts the mark on (T45).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The project as a whole (the report only).
    Project,
    /// A track header (index into [`Song::tracks`]).
    Track(usize),
    /// One note of a track (indices into [`Song::tracks`] and [`Track::notes`]).
    Note { track: usize, note: usize },
    /// A device on a track: its MIDI effect or audio effect (index in its list).
    Device { track: usize, device: usize },
    /// A track's mixer strip (fader, pan).
    Strip(usize),
    /// A DPCM sample (index into [`Song::samples`]).
    Sample(usize),
    /// The Main track.
    Main,
}

/// Fit to hardware, where the spec gives one (applied by T45).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// N-01: the last note wins.
    LastNoteWins,
    /// N-02: move the note by octaves into the channel's range.
    FoldOctaves,
    /// N-08: remove the note.
    RemoveNote,
}

/// One finding.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub rule: Rule,
    pub severity: Severity,
    /// A studio feature ("Mark (S)"): the track plays as a studio track in
    /// the editor while it has one (spec §2).
    pub studio: bool,
    pub place: Place,
    pub message: String,
    pub fit: Option<Fit>,
}

impl Finding {
    fn mark(rule: Rule, place: Place, message: String) -> Self {
        Self { rule, severity: Severity::Mark, studio: false, place, message, fit: None }
    }

    fn studio(rule: Rule, place: Place, message: String) -> Self {
        Self { studio: true, ..Self::mark(rule, place, message) }
    }

    fn info(rule: Rule, place: Place, message: String) -> Self {
        Self { rule, severity: Severity::Info, studio: false, place, message, fit: None }
    }

    fn with_fit(self, fit: Fit) -> Self {
        Self { fit: Some(fit), ..self }
    }
}

/// The checker's one report.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub findings: Vec<Finding>,
}

impl Report {
    /// The marks (warnings): what the export won't play the same way.
    pub fn marks(&self) -> impl Iterator<Item = &Finding> {
        self.findings.iter().filter(|f| f.severity == Severity::Mark)
    }

    /// The info lines: never a warning, never a refusal.
    pub fn infos(&self) -> impl Iterator<Item = &Finding> {
        self.findings.iter().filter(|f| f.severity == Severity::Info)
    }

    /// The marks that make a strict export refuse: every mark but S-03's.
    /// Too busy (a frame over its cycles) is counted and listed like any
    /// mark, but never stops an export (the owner, d-2026-12-10-8; EX4).
    pub fn blocking(&self) -> impl Iterator<Item = &Finding> {
        self.marks().filter(|f| f.rule != Rule::S03)
    }

    /// A strict export refuses while any blocking mark remains (spec §5;
    /// Info and too busy never count).
    pub fn strict_refuses(&self) -> bool {
        self.blocking().next().is_some()
    }

    /// Clear: no mark at all, so what you hear is the export.
    pub fn is_clear(&self) -> bool {
        self.marks().next().is_none()
    }

    /// The findings of `rule`.
    pub fn of(&self, rule: Rule) -> impl Iterator<Item = &Finding> {
        self.findings.iter().filter(move |f| f.rule == rule)
    }
}

// ----------------------------------------------------------------------------
// The checker
// ----------------------------------------------------------------------------

/// Checks `song` against its target: one report, findings in a stable order
/// (channels, then each track in order, then samples, Main, size, CPU, timing).
pub fn check(song: &Song) -> Report {
    let mut out = Vec::new();
    if song.target == Target::None {
        // A studio project: there is no hardware export to differ from.
        return Report { findings: out };
    }
    let console = channels(song, &mut out);
    for (i, t) in song.tracks.iter().enumerate() {
        if console[i] {
            console_track(i, t, &mut out);
        }
    }
    project_infos(song, &console, &mut out);
    samples(song, &mut out);
    main(song, &mut out);
    size(song, &mut out);
    cpu(song, &mut out);
    Report { findings: out }
}

/// C-01..C-04. Returns, per track, whether it plays on a console channel.
fn channels(song: &Song, out: &mut Vec<Finding>) -> Vec<bool> {
    let target = song.target;
    let mut taken = [false; LANES];
    let mut console = vec![false; song.tracks.len()];
    for (i, t) in song.tracks.iter().enumerate() {
        let available = target.channels_of(t.voice).count();
        match t.channel {
            Some(c) if c < LANES && target.has_channel(c) && VoiceKind::of_lane(c) == t.voice && !taken[c] => {
                taken[c] = true;
                console[i] = true;
            }
            Some(c) if c < LANES && target.has_channel(c) && VoiceKind::of_lane(c) == t.voice => {
                // C-02 (spec §2): two tracks never share a channel; the second gets none.
                out.push(Finding::mark(
                    Rule::C02,
                    Place::Track(i),
                    format!("\"{}\" has no voice: {} is already taken by another part, so the NES leaves it out.", t.name, channel_name(c)),
                ));
            }
            _ if available == 0 => {
                out.push(Finding::mark(
                    Rule::C01,
                    Place::Track(i),
                    format!("\"{}\" is a {} part, and the {} has no {} voice: the NES leaves it out.", t.name, voice_name(t.voice), target_name(target), voice_name(t.voice)),
                ));
            }
            Some(c) => {
                // A channel the target lacks or of another voice type (only an
                // old or hand-edited file can say this): no channel.
                out.push(Finding::mark(
                    Rule::C01,
                    Place::Track(i),
                    format!("\"{}\" ({}) can't play on voice {}: the {} plays a {} part on {}.", t.name, voice_name(t.voice), c, target_name(target), voice_name(t.voice), channel_list(target, t.voice)),
                ));
            }
            None => {}
        }
    }
    // Studio tracks: over budget (C-02) when every channel of the type is
    // taken, else a deliberate studio track (C-03).
    for (i, t) in song.tracks.iter().enumerate() {
        if t.channel.is_some() || target.channels_of(t.voice).count() == 0 {
            continue;
        }
        let used = target.channels_of(t.voice).filter(|&c| taken[c]).count();
        let have = target.channels_of(t.voice).count();
        if used == have {
            let wanted = song.tracks.iter().filter(|u| u.voice == t.voice).count();
            out.push(Finding::mark(
                Rule::C02,
                Place::Track(i),
                format!("\"{}\" has no voice: {} {} parts for the {}'s {} {} voice{}. The NES leaves it out.", t.name, wanted, voice_name(t.voice), target_name(target), have, voice_name(t.voice), if have == 1 { "" } else { "s" }),
            ));
        } else {
            out.push(Finding::mark(
                Rule::C03,
                Place::Track(i),
                format!("\"{}\" plays in Studio only: you hear it on the Studio side; the NES leaves it out.", t.name),
            ));
        }
    }
    // C-04: one expansion chip per project (a cartridge carries one mapper).
    let mut chips: Vec<Expansion> = Vec::new();
    for (i, t) in song.tracks.iter().enumerate() {
        if let (true, Some(x)) = (console[i], expansion_of(t.voice)) {
            if !chips.contains(&x) {
                chips.push(x);
            }
        }
    }
    if chips.len() > 1 {
        out.push(Finding::mark(Rule::C04, Place::Project, "The project uses more than one expansion chip; a cartridge carries one.".into()));
    }
    console
}

/// The rules for one track on a console channel.
fn console_track(i: usize, t: &Track, out: &mut Vec<Finding>) {
    one_note_at_a_time(i, t, out);
    ranges(i, t, out);
    dpcm_notes(i, t, out);
    controls(i, t, out);
}

/// N-01: one note at a time per channel, after the MIDI effects.
fn one_note_at_a_time(i: usize, t: &Track, out: &mut Vec<Finding>) {
    // Overlapping notes as written. Ties at a boundary (one ends as the next
    // starts) are one note at a time.
    let mut order: Vec<usize> = (0..t.notes.len()).collect();
    order.sort_by_key(|&n| (t.notes[n].start, n));
    let mut held_until = 0u64;
    let mut overlapping = Vec::new();
    for (k, &n) in order.iter().enumerate() {
        let note = &t.notes[n];
        if k > 0 && note.start < held_until {
            overlapping.push(n);
        }
        held_until = held_until.max(note.end());
    }
    // The MIDI effects, in chain order: a Chord makes every note a chord,
    // Chip Arp makes whatever comes in one note at a time, Scale keeps the count.
    let mut poly = !overlapping.is_empty();
    let mut chord_at = None;
    for (d, fx) in t.midi_effects.iter().enumerate() {
        match *fx {
            MidiEffect::Chord { extra } if extra > 0 && !t.notes.is_empty() => {
                poly = true;
                chord_at = Some(d);
            }
            MidiEffect::ChipArp => {
                poly = false;
                chord_at = None;
            }
            _ => {}
        }
    }
    if !poly {
        return;
    }
    if let Some(d) = chord_at {
        out.push(
            Finding::studio(Rule::N01, Place::Device { track: i, device: d }, format!("\"{}\": the Chord makes chords, and the NES plays one note at a time on a part.", t.name))
                .with_fit(Fit::LastNoteWins),
        );
    }
    for n in overlapping {
        out.push(
            Finding::studio(Rule::N01, Place::Note { track: i, note: n }, format!("\"{}\": this note overlaps another, and the NES plays one note at a time on a part.", t.name))
                .with_fit(Fit::LastNoteWins),
        );
    }
}

fn osc_of(v: VoiceKind) -> Option<Osc> {
    match v {
        VoiceKind::Pulse => Some(Osc::Pulse),
        VoiceKind::Triangle => Some(Osc::Triangle),
        VoiceKind::Vrc6Pulse => Some(Osc::Vrc6Pulse),
        VoiceKind::Saw => Some(Osc::Saw),
        VoiceKind::Noise | VoiceKind::Dpcm => None,
    }
}

/// N-02, N-03, N-05 (a note outside the channel's period range), N-04
/// (triangle periods 0 and 1) and N-06 (the tuning error, info).
fn ranges(i: usize, t: &Track, out: &mut Vec<Finding>) {
    let Some(osc) = osc_of(t.voice) else { return };
    let (rule, fit) = match t.voice {
        VoiceKind::Pulse => (Rule::N02, Some(Fit::FoldOctaves)),
        VoiceKind::Triangle => (Rule::N03, None),
        _ => (Rule::N05, None),
    };
    let mut worst: Option<(f64, u8)> = None;
    let mut ultrasonic = false;
    for (n, note) in t.notes.iter().enumerate() {
        match pitch::period_for(osc, note.pitch) {
            None => {
                let f = Finding::mark(
                    rule,
                    Place::Note { track: i, note: n },
                    format!("\"{}\": {} is outside the {} voice's range ({} to {}).", t.name, note_name(note.pitch), voice_name(t.voice), note_name(lowest_note(osc)), note_name(highest_note(osc))),
                );
                out.push(match fit {
                    Some(fit) => f.with_fit(fit),
                    None => f,
                });
            }
            Some(p) => {
                let e = pitch::cents_error(osc, note.pitch, p);
                if worst.is_none_or(|(w, _)| e.abs() > w.abs()) {
                    worst = Some((e, note.pitch));
                }
            }
        }
        if osc == Osc::Triangle {
            // The highest pitch the instrument's macros reach on this note
            // (`period_for_f` clamps above the range to period 0).
            let top = note.pitch as f64 + t.macro_up as f64;
            if matches!(pitch::period_for_f(osc, top), Some(p) if p <= 1) {
                ultrasonic = true;
            }
        }
    }
    if ultrasonic {
        out.push(Finding::info(
            Rule::N04,
            Place::Track(i),
            format!("\"{}\": the triangle reaches period 0 or 1 (55.9 or 28 kHz, ultrasonic): the hardware outputs a constant level near half, with a pop at the change.", t.name),
        ));
    }
    if let Some((e, p)) = worst {
        out.push(Finding::info(
            Rule::N06,
            Place::Track(i),
            format!("\"{}\": pitch is the period table's; the largest tuning error is {:+.1} cents ({}).", t.name, e, note_name(p)),
        ));
    }
}

/// N-07 (noise, info) and N-08 (a DPCM note with no sample).
fn dpcm_notes(i: usize, t: &Track, out: &mut Vec<Finding>) {
    if t.voice != VoiceKind::Dpcm {
        return;
    }
    for (n, note) in t.notes.iter().enumerate() {
        if note.sample.is_none() {
            out.push(
                Finding::mark(Rule::N08, Place::Note { track: i, note: n }, format!("\"{}\": {} has no sample assigned.", t.name, note_name(note.pitch)))
                    .with_fit(Fit::RemoveNote),
            );
        }
    }
}

/// K-02..K-09 for one console track.
fn controls(i: usize, t: &Track, out: &mut Vec<Finding>) {
    // K-02: the triangle has no volume; a per-note volume isn't heard in the editor either.
    if t.voice == VoiceKind::Triangle && t.notes.iter().any(|n| n.volume.is_some()) {
        out.push(Finding::info(Rule::K02, Place::Track(i), format!("\"{}\": the triangle has no volume control (only on or off), so per-note volume does nothing.", t.name)));
    }
    // K-03: the hardware envelope and length counter.
    if t.hw_envelope && matches!(t.voice, VoiceKind::Pulse | VoiceKind::Noise) {
        out.push(Finding::info(Rule::K03, Place::Track(i), format!("\"{}\": the hardware envelope and length counter are the console's own.", t.name)));
    }
    // K-04: the sweep, and its negate rule.
    if t.sweep && t.voice == VoiceKind::Pulse {
        out.push(Finding::info(
            Rule::K04,
            Place::Track(i),
            format!("\"{}\": a sweep target above $7FF silences the pulse even with the sweep off; Pulse 1 negates by ones' complement, Pulse 2 by two's complement. The console does the same.", t.name),
        ));
    }
    // K-05: saw rate above 42 wraps (the hardware's sound, never an error).
    if t.voice == VoiceKind::Saw && t.saw_rate > SAW_RATE_CLEAN_MAX {
        out.push(Finding::info(Rule::K05, Place::Track(i), format!("\"{}\": a saw rate of {} (above 42) wraps the accumulator and distorts: that is the chip's own sound.", t.name, t.saw_rate)));
    }
    // K-06: studio-only controls (each one heard).
    if t.unison > 1 {
        out.push(Finding::studio(Rule::K06, Place::Track(i), format!("\"{}\": Unison ({} voices) is for Studio only; the NES plays one voice.", t.name, t.unison)));
    }
    if t.unison > 1 && t.detune > 0 {
        out.push(Finding::studio(Rule::K06, Place::Track(i), format!("\"{}\": Detune ({} cents) is for Studio only; the NES plays the note's own pitch.", t.name, t.detune)));
    }
    if t.drift > 0 {
        out.push(Finding::studio(Rule::K06, Place::Track(i), format!("\"{}\": Drift ({} cents) is for Studio only; the NES plays the note's own pitch.", t.name, t.drift)));
    }
    // K-07: audio effects (the real chip has none).
    for (d, fx) in t.audio_effects.iter().enumerate() {
        out.push(Finding::studio(Rule::K07, Place::Device { track: i, device: d }, format!("\"{}\": {} is an audio effect; the NES has none.", t.name, fx.name())));
    }
    // K-08: fader not at 0 dB (Mark), pan not centred (Mark (S)), or automated.
    let fader_moves = t.automation.contains(&Automated::Fader);
    if t.fader_db != 0.0 || fader_moves {
        let what = if fader_moves { "is automated".to_string() } else { format!("is at {:+.1} dB", t.fader_db) };
        out.push(Finding::mark(Rule::K08, Place::Strip(i), format!("\"{}\": the fader {what}; the NES plays the voice at its own level (0 dB).", t.name)));
    }
    if t.pan != 0 || t.automation.contains(&Automated::Pan) {
        out.push(Finding::studio(Rule::K08, Place::Strip(i), format!("\"{}\": pan isn't centered; the NES plays in the middle.", t.name)));
    }
    // K-09: control automation is quantised and lands on the frame tick.
    if t.automation.contains(&Automated::Control) {
        out.push(Finding::info(Rule::K09, Place::Track(i), format!("\"{}\": automation is quantized to the register's steps and applied on the frame tick.", t.name)));
    }
}

/// The project-wide facts the report states once, when they apply:
/// K-01 (duty), N-07 (noise), D-01/D-05/D-06 (DPCM), T-01/T-02 (timing).
fn project_infos(song: &Song, console: &[bool], out: &mut Vec<Finding>) {
    let plays = |v: VoiceKind| song.tracks.iter().zip(console).any(|(t, &c)| c && t.voice == v);
    if plays(VoiceKind::Pulse) || plays(VoiceKind::Vrc6Pulse) {
        out.push(Finding::info(Rule::K01, Place::Project, "Duty: the 2A03 pulses have 4 (12.5, 25, 50, 75 %); the VRC6 pulses have 8 (1/16 to 8/16) plus a constant-output mode.".into()));
    }
    if plays(VoiceKind::Noise) {
        out.push(Finding::info(Rule::N07, Place::Project, "Noise: 16 periods and two modes; notes map to the 16 periods.".into()));
    }
    if plays(VoiceKind::Dpcm) {
        out.push(Finding::info(Rule::D01, Place::Project, "DPCM: 16 rates, from 428 down to 54 CPU cycles per bit (NTSC).".into()));
        out.push(Finding::info(Rule::D05, Place::Project, "DPCM: each sample byte the DMC fetches halts the CPU for 1 to 4 cycles; counted in the engine's CPU time.".into()));
        out.push(Finding::info(Rule::D06, Place::Project, "DPCM: the output level is 7-bit (0 to 127) and moves in steps of 2; playback starts at 64.".into()));
    }
    out.push(Finding::info(Rule::T01, Place::Project, "Timing: NTSC, CPU 1.789773 MHz, a frame every 29,780.5 cycles (60.0988 Hz).".into()));
    if console.iter().any(|&c| c) {
        out.push(Finding::info(Rule::T02, Place::Project, "Notes and control changes on parts with a voice land on frame ticks.".into()));
    }
}

/// D-02 (address and length) and D-04 (a sample across $FFFF).
fn samples(song: &Song, out: &mut Vec<Finding>) {
    for (s, smp) in song.samples.iter().enumerate() {
        let a = smp.address;
        if !(DPCM_BASE..=DPCM_LAST_START).contains(&a) || !(a - DPCM_BASE).is_multiple_of(DPCM_ALIGN) {
            out.push(Finding::mark(Rule::D02, Place::Sample(s), format!("Sample \"{}\" starts at ${a:04X}; the DMC starts samples on a 64-byte boundary from $C000 to $FFC0.", smp.name)));
        }
        if smp.length == 0 || smp.length > DPCM_MAX_BYTES || !(smp.length - 1).is_multiple_of(16) {
            out.push(Finding::mark(Rule::D02, Place::Sample(s), format!("Sample \"{}\" is {} bytes; the DMC plays 16 × L + 1 bytes, at most 4,081.", smp.name, smp.length)));
        }
        if a >= DPCM_BASE && a + smp.length > ADDRESS_END {
            out.push(Finding::info(Rule::D04, Place::Sample(s), format!("Sample \"{}\" runs past $FFFF, where the DMC wraps to $8000; the exporter never places a sample there.", smp.name)));
        }
    }
}

/// K-10: Main and the output filter come after the chip mix.
fn main(song: &Song, out: &mut Vec<Finding>) {
    let m = &song.main;
    if m.gain_db != 0.0 || m.devices > 0 || m.output_filter {
        out.push(Finding::info(Rule::K10, Place::Main, "Main (its gain and devices) and the output filter come after the chip mix; the NES file leaves them out.".into()));
    }
}

/// D-03, S-01, S-02: does it fit the export? (Stubbed until the exporter.)
fn size(song: &Song, out: &mut Vec<Finding>) {
    let Some(x) = song.export else { return };
    let vectors = if x.kind == ExportKind::Rom { VECTOR_BYTES } else { 0 };
    let window = SAMPLE_WINDOW - vectors;
    if x.samples > window {
        out.push(Finding::mark(Rule::D03, Place::Project, format!("The samples need {} bytes from $C000; {} bytes over.", x.samples, x.samples - window)));
    }
    let capacity = NSF_CAPACITY - vectors;
    let total = x.code + x.samples;
    if total > capacity {
        let (rule, what) = match x.kind {
            ExportKind::Nsf => (Rule::S01, "the NSF"),
            ExportKind::Rom => (Rule::S02, "the ROM"),
        };
        out.push(Finding::mark(rule, Place::Project, format!("Engine, song and samples take {total} bytes; {what} holds {capacity}: {} bytes over.", total - capacity)));
    }
}

/// The engine's CPU budget per frame, (average, peak), in cycles: phase A
/// spec §6.3's, 2A03 1,500 / 3,000, with the VRC6 3,000 / 6,000.
pub fn cpu_budget(vrc6: bool) -> (u32, u32) {
    if vrc6 {
        (3000, 6000)
    } else {
        (1500, 3000)
    }
}

/// The ROM's busiest frame over the engine's peak budget (RB1, the owner's
/// d-2026-12-09b-4): a mark under S-03 that the app's live check adds from
/// the ROM's measure (`rom_cpu`), so the fix list counts it as something that
/// sounds different on the NES. The export's own S-03 is unchanged (the
/// budget is Info there; the mark is the frame's limit). `None`: within budget.
pub fn rom_over_budget(cycles_per_frame: &[u32], vrc6: bool) -> Option<Finding> {
    let (_, budget) = cpu_budget(vrc6);
    let (frame, &peak) = cycles_per_frame.iter().enumerate().max_by_key(|&(i, c)| (*c, std::cmp::Reverse(i)))?;
    (peak > budget).then(|| Finding::mark(Rule::S03, Place::Project, format!("The cartridge's engine needs {peak} cycles on its busiest frame (frame {frame}); its budget is {budget}.")))
}

/// S-03: the engine's CPU per frame. The budget is phase A spec §6.3's
/// (2A03 1,500 / 3,000, VRC6 3,000 / 6,000); the mark is the frame's limit.
fn cpu(song: &Song, out: &mut Vec<Finding>) {
    let Some(p) = &song.cpu else { return };
    if p.cycles_per_frame.is_empty() {
        return;
    }
    let peak = *p.cycles_per_frame.iter().max().unwrap_or(&0);
    let avg = p.cycles_per_frame.iter().map(|&c| c as u64).sum::<u64>() / p.cycles_per_frame.len() as u64;
    let (b_avg, b_peak) = cpu_budget(song.target == Target::FamicomVrc6);
    out.push(Finding::info(Rule::S03, Place::Project, format!("Engine CPU per frame: average {avg}, peak {peak} cycles (budget {b_avg} / {b_peak}).")));
    if peak > FRAME_CYCLES {
        out.push(Finding::mark(Rule::S03, Place::Project, format!("The engine needs {peak} cycles on its busiest frame; a frame has {FRAME_CYCLES}.")));
    }
}

// ----------------------------------------------------------------------------
// Names for messages
// ----------------------------------------------------------------------------

fn voice_name(v: VoiceKind) -> &'static str {
    match v {
        VoiceKind::Pulse => "Pulse",
        VoiceKind::Triangle => "Triangle",
        VoiceKind::Noise => "Noise",
        VoiceKind::Dpcm => "Samples",
        VoiceKind::Vrc6Pulse => "Extra pulse",
        VoiceKind::Saw => "Saw",
    }
}

fn target_name(t: Target) -> &'static str {
    match t {
        Target::None => "just-music project",
        Target::Nes2A03 => "NES",
        Target::FamicomVrc6 => "NES with an extra sound chip",
    }
}

fn channel_name(c: usize) -> &'static str {
    match c {
        LANE_P1 => "Pulse 1",
        LANE_P2 => "Pulse 2",
        LANE_TRI => "Triangle",
        LANE_NOISE => "Noise",
        LANE_DMC => "Samples",
        LANE_V1 => "Extra pulse 1",
        LANE_V2 => "Extra pulse 2",
        LANE_SAW => "Saw",
        _ => "an unknown voice",
    }
}

fn channel_list(t: Target, v: VoiceKind) -> String {
    t.channels_of(v).map(channel_name).collect::<Vec<_>>().join(" or ")
}

fn note_name(p: u8) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    format!("{}{}", NAMES[p as usize % 12], p as i32 / 12 - 1)
}

/// The lowest MIDI note with a period on `osc` (N-02, N-03, N-05).
pub fn lowest_note(osc: Osc) -> u8 {
    (0..=127).find(|&n| pitch::period_for(osc, n).is_some()).unwrap_or(127)
}

/// The highest MIDI note with a period on `osc`.
pub fn highest_note(osc: Osc) -> u8 {
    (0..=127).rev().find(|&n| pitch::period_for(osc, n).is_some()).unwrap_or(0)
}
