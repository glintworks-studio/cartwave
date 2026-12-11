//! The project file, `.cartwave` (`.chipdaw` before the rename, which opens
//! forever: RENAME.md) (spec: PIANOROLL.md §5, version 3 changes in
//! STABILIZE.md §B), plus the autosave / recovery files.
//!
//! Versions: 1 (piano roll), 2 (instruments, DPCM samples), 3 (the lane
//! Volume control is a channel volume that scales note volumes; loop start
//! and loop on/off are saved), 4 (track names and colours, clip colours:
//! Batch 3. A version 1–3 lane `name` was informational and is not read, so
//! those files open with the default names, exactly as before), 5 (the
//! project's format, sample rate and bit depth: the design pass. Older files
//! open as 48 kHz / 16-bit, the export default they had), 6 (each track's row
//! height, pan and volume in dB: polish 2. Older files open at 72 px, centre
//! and 0 dB, which renders exactly as before), 7 (Batch 4a: **tracks are
//! instruments**. A list of tracks, each with an id, a voice type, an optional
//! lock to a console channel, a Voices setting, its channel controls and
//! instrument; the hardware profile; the Main track's gain. Older files open
//! with every track locked to its channel (`legacy_tracks`)). Older files are
//! migrated on load so they sound exactly as before (`migrate_v2`). 8
//! (Batch 4b: unison, detune, drift), 9 (the Presets batch: the arpeggio
//! speed), 10 (Batch 5: **automation**: envelopes per track parameter and
//! the Main gain, and the lanes each track shows; a version 9 file has none
//! and sounds exactly as before), 11 (tempo automation: an envelope of the
//! Main parameter `song.tempo`, docs/tempo/SPEC.md; only a project that had
//! one was written as version 11, every other as version 10), 12 (phase A
//! spec §2, §4: **the hardware target and channels**. `profile` is now
//! `target` and a track's `lock` its `channel`, with the same values;
//! `before_lock` is gone: it was never heard, so a file that has it opens
//! without it and the load report lists it; older files open and sound
//! exactly as before), 13 (Studio | NES, SN5: **every fix keeps the
//! original**. A track may have a `role` and an `original` (the kept notes
//! of each fixed clip, its settings at the first fix, and what was fixed);
//! the project may have `side: "studio"` (missing: the NES side); a part
//! may have no `voice` (a "Just music" part: Studio only). The
//! channel assignment is read as saved, never worked out again. A version
//! 12 file is a version 13 file with none of these, so it opens unchanged
//! and saves as version 13 with only its version number changed. Every
//! project saves as version 13), 14 (DC1, VISION.md "The device chain", the
//! device-chain spec §9: **devices**. A track may have `devices`, in signal
//! order (its MIDI effects, which play before its instrument, then its audio
//! effects), the project `main_devices` (Main's audio effects); each device
//! has an id, its kind, its own version, `"on": false` when switched off,
//! and every parameter by name. Only a project with at least one device
//! is written as version 14; every other is still written as version 13,
//! byte for byte as before, so it opens in a build that reads format 13. A
//! version 13 file is a version 14 file with no devices), 15 (MT1, the batch 5
//! spec §1, §3.1: **time signatures and scales**. The project may have
//! `time_signature` (the song's, "3/4"; missing: 4/4), `meter_changes` (each
//! a `tick` after 0 and its `sig`, in time order) and `scale` (the song's: a
//! `root` and a `scale` by their keys in `scales.rs`); a clip may have its
//! own `scale`. Only a project that uses one of these is written as version
//! 15; every other is written as version 14 or 13, byte for byte as before. A
//! version 13 or 14 file is a version 15 file in 4/4 with no scale).
//!
//! JSON via serde: human-readable, diffable, and easy to migrate. The
//! in-memory model is converted to and from the file structs below, so the
//! format doesn't change by accident when the model does.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use engine::{FilterMode, ParamId, Params, LANES};
use chip::voice::VoiceKind;
use crate::tracks::TrackSet;
use serde::{Deserialize, Serialize};

use crate::instruments::{KitPiece, LaneInstrument};
use crate::notes::{self, Note};
use chip::instrument::{Instrument, Seq, Vibrato, KIT_ZONES, NONE, SEQ_LEN};
use crate::state::{default_lanes, Arrangement, Clip, Target};

/// The `format` field of every project file. It keeps the working title: it
/// identifies the format, not the app, and every file ever saved has it
/// (RENAME.md, RN-D).
pub const FORMAT: &str = "chipdaw";
/// The format version this build writes for a project without devices
/// (every project, from format 12, until format 14); one with devices is
/// [`VERSION_DEVICES`] ([`version_for`]).
pub const VERSION: u32 = VERSION_ORIGINALS;
/// Version 11: version 10 plus a tempo envelope (written only for a project
/// that had one).
pub const VERSION_TEMPO: u32 = 11;
/// Version 12: the hardware target and channels (`target`, `channel`).
pub const VERSION_TARGET: u32 = 12;
/// Version 13: roles, the side and the kept originals (Studio | NES, SN5).
pub const VERSION_ORIGINALS: u32 = 13;
/// Version 14: the device chains (DC1), written only for a project that has
/// a device.
pub const VERSION_DEVICES: u32 = 14;
/// Version 15: time signatures and scales (MT1), written only for a project
/// that has a time signature other than plain 4/4 or a scale.
pub const VERSION_METER: u32 = 15;
/// The newest format version this build reads.
pub const NEWEST: u32 = VERSION_METER;
/// A new project's format (the display's indicators, the export default).
pub const DEFAULT_PROJECT_RATE: u32 = 48_000;
pub const DEFAULT_BIT_DEPTH: u16 = 24;
/// The format version 1–4 files open with (the export default they had).
pub const OLD_BIT_DEPTH: u16 = 16;
/// The rates and depths a project can have (as the export offers).
pub const PROJECT_RATES: [u32; 2] = [44_100, 48_000];
pub const BIT_DEPTHS: [u16; 2] = [16, 24];
/// New projects save as `.cartwave`.
pub const EXTENSION: &str = "cartwave";
/// The extension before the rename: such files open forever, and Save keeps
/// it (Save As offers `.cartwave`).
pub const LEGACY_EXTENSION: &str = "chipdaw";
/// Every extension a project file can have, the current one first.
pub const EXTENSIONS: [&str; 2] = [EXTENSION, LEGACY_EXTENSION];

/// Whether `ext` (any case, no dot) is a project file's extension.
pub fn is_project_extension(ext: &str) -> bool {
    EXTENSIONS.iter().any(|e| e.eq_ignore_ascii_case(ext))
}

/// Everything a project file stores.
#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    pub arrangement: Arrangement,
    pub bpm: f32,
    pub target: Target,
    pub filter: FilterMode,
    /// The filter follows the chip (the user hasn't picked one).
    pub filter_auto: bool,
    pub loop_end_ticks: u32,
    /// Loop start (version 3; older files: 0).
    pub loop_start_ticks: u32,
    /// The song loop is switched on (version 3; older files: on, the app's default).
    pub loop_on: bool,
    /// Muted and soloed tracks (by id).
    pub mute: TrackSet,
    pub solo: TrackSet,
    /// The Main track's gain in dB (version 7; older files: 0 dB).
    pub master_db: f32,
    /// The project's format (version 5): sample rate and bit depth.
    pub rate: u32,
    pub bits: u16,
    /// The side of the Studio | NES switch it was saved on (version 13;
    /// older files: the NES side).
    pub side: crate::parts::Side,
    /// What loading changed (migration notes); empty for a current file.
    pub load_report: Vec<String>,
}

/// d-2026-12-07c-13, like Live (manual 5.5.1): saving over a file from an
/// older format would make it open only in this version, so its first save
/// asks for Save As instead.
pub fn asks_save_as(format_version: u32) -> bool {
    format_version < VERSION
}

/// The format version `p` saves as: [`VERSION_METER`] when the song has a
/// time signature other than plain 4/4 or a scale (its own or a clip's),
/// else [`VERSION_DEVICES`] when a track or Main has a device, else
/// [`VERSION`]: each file still opens in the oldest build that reads all it
/// uses.
pub fn version_for(p: &Project) -> u32 {
    if uses_meter_or_scale(&p.arrangement) {
        VERSION_METER
    } else if p.arrangement.has_devices() {
        VERSION_DEVICES
    } else {
        VERSION
    }
}

/// Whether `a` needs format 15: a time signature other than plain 4/4, a
/// song scale, or a clip with its own scale.
fn uses_meter_or_scale(a: &Arrangement) -> bool {
    !a.meter.is_four_four() || a.scale.is_some() || a.clips.iter().any(|c| c.scale.is_some())
}

/// Whether saving `p` over a file of format `loaded` would make that file
/// open only in this version (a device added to a format 13 song): the case
/// [`asks_save_as`] covers for older formats, judged by what `p` saves as.
pub fn save_upgrades(loaded: u32, p: &Project) -> bool {
    loaded < version_for(p)
}

/// The question before saving over a file from an older format (`name`: the
/// project's name).
pub fn older_format_question(name: &str) -> String {
    format!(
        "\"{name}\" was made by an older version of Cartwave. If you save over it, it will open only in this \
         version.\n\nSave a copy with Save As, and the original still opens in the older version."
    )
}

/// The first button of that question.
pub const SAVE_AS_BUTTON: &str = "Save As…";

impl Project {
    /// The project File > New made before the model change: the legacy eight
    /// locked lanes on the default band, 2A03 + VRC6, the Famicom filter.
    /// Tests, demo songs and tools that build a song lane by lane start here.
    pub fn new_legacy() -> Self {
        Self { arrangement: Arrangement::empty(), target: Target::FamicomVrc6, filter: FilterMode::default_for(true), ..Self::new_empty() }
    }

    /// File > New (Batch 4a): studio tracks, no hardware profile (VISION.md
    /// principle 4: authenticity is opt-in), no clips, default settings.
    pub fn new_empty() -> Self {
        Self {
            arrangement: Arrangement::new_project(),
            bpm: 150.0,
            target: Target::None,
            filter: crate::tracks::default_filter(Target::None),
            filter_auto: true,
            loop_end_ticks: 32 * crate::state::TICKS_PER_BAR,
            loop_start_ticks: 0,
            loop_on: true,
            mute: TrackSet::default(),
            solo: TrackSet::default(),
            master_db: 0.0,
            rate: DEFAULT_PROJECT_RATE,
            bits: DEFAULT_BIT_DEPTH,
            side: crate::parts::Side::default(),
            load_report: Vec::new(),
        }
    }
}

// ───────────────────────────── File structs ─────────────────────────────

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileV1 {
    format: String,
    version: u32,
    bpm: f32,
    /// "2A03" or "2A03+VRC6".
    chip: String,
    /// "auto" (follows the chip), or "nes", "nes+440", "famicom", "off".
    filter: String,
    loop_end: u32,
    /// Version 3: the instrument table (each entry has an `id`); lanes and
    /// clips refer to it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    instruments: Vec<InstV2>,
    /// Version 3: loop start (ticks) and whether the loop is on.
    #[serde(default)]
    loop_start: u32,
    #[serde(default = "yes", rename = "loop")]
    loop_on: bool,
    lanes: Vec<LaneV1>,
    clips: Vec<ClipV1>,
    /// Version 2: imported DPCM samples (hex-encoded delta bytes).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    samples: Vec<SampleV2>,
    /// Version 5: the project's sample rate (Hz) and bit depth.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rate: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bits: Option<u16>,
}

/// Version 7: the project file.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileV7 {
    format: String,
    version: u32,
    bpm: f32,
    /// Versions 7–11: the hardware profile, "none", "nes" or "famicom+vrc6".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    profile: Option<String>,
    /// Version 12: the hardware target (the profile's keys).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    target: Option<String>,
    /// "auto" (follows the profile), or "nes", "nes+440", "famicom", "off".
    filter: String,
    loop_end: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    instruments: Vec<InstV2>,
    #[serde(default)]
    loop_start: u32,
    #[serde(default = "yes", rename = "loop")]
    loop_on: bool,
    /// The Main track's gain in dB (a number, or "-inf"), when not 0 dB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    master_db: Option<DbValue>,
    tracks: Vec<TrackV7>,
    /// Each clip's `lane` is its track's index in `tracks`.
    clips: Vec<ClipV1>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    samples: Vec<SampleV2>,
    rate: u32,
    bits: u16,
    /// Version 10: automation envelopes, and the lanes shown per track.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    automation: Vec<AutoV10>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    auto_lanes: Vec<AutoLanesV10>,
    /// Version 13: the Studio | NES side, "studio" (missing: the NES side).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    side: Option<String>,
    /// Version 14: Main's devices (audio effects), in signal order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    main_devices: Vec<DeviceV14>,
    /// Version 15: the song's time signature, "3/4" (missing: 4/4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    time_signature: Option<String>,
    /// Version 15: the time signature changes, in time order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    meter_changes: Vec<MeterChangeV15>,
    /// Version 15: the song's scale (missing: none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scale: Option<ScaleV15>,
}

/// Version 15: a time signature change.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MeterChangeV15 {
    /// Where it starts (after tick 0; the song's own is `time_signature`).
    tick: u32,
    /// "7/8".
    sig: String,
}

/// Version 15: a scale, the song's or a clip's.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScaleV15 {
    /// The root's key (`scales::ROOTS`: "c", "c#" … "b").
    root: String,
    /// The scale's key (`scales::ALL`: "major", "minor" …).
    scale: String,
}

fn scale_to_file(k: crate::scales::Key) -> ScaleV15 {
    ScaleV15 { root: crate::scales::ROOTS[k.root as usize].key.into(), scale: k.scale.key.into() }
}

fn scale_from_file(f: &ScaleV15, place: &str) -> Result<crate::scales::Key, String> {
    let root = crate::scales::ROOTS.iter().position(|r| r.key == f.root).ok_or_else(|| format!("{place} has an unknown root \"{}\".", f.root))?;
    let scale = crate::scales::by_key(&f.scale).ok_or_else(|| format!("{place} has an unknown scale \"{}\".", f.scale))?;
    Ok(crate::scales::Key::new(root as u8, scale))
}

fn sig_from_file(text: &str, place: &str) -> Result<crate::state::Sig, String> {
    crate::state::Sig::parse(text)
        .filter(|s| s.text() == text)
        .ok_or_else(|| format!("{place} has the time signature \"{text}\": Cartwave reads 1-99 over 1, 2, 4, 8 or 16, written like \"3/4\"."))
}

/// The meter map a version 15 file saves (`time_signature`, `meter_changes`).
fn meter_from_file(f: &FileV7) -> Result<crate::state::MeterMap, String> {
    use crate::state::meter::Change;
    let song = match &f.time_signature {
        Some(t) => sig_from_file(t, "The song")?,
        None => crate::state::Sig::FOUR_FOUR,
    };
    let mut changes = Vec::with_capacity(f.meter_changes.len());
    let mut last = 0u32;
    for c in &f.meter_changes {
        let place = format!("The time signature change at tick {}", c.tick);
        if c.tick <= last || c.tick > crate::state::MAX_SONG_TICKS {
            return Err(format!(
                "The project file is damaged: {place} is out of order or out of the song (changes come after tick 0, in time order, one per tick)."
            ));
        }
        last = c.tick;
        changes.push(Change { tick: c.tick, sig: sig_from_file(&c.sig, &place)? });
    }
    Ok(crate::state::MeterMap::new(song, changes))
}

/// Version 14: one device of a chain.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeviceV14 {
    /// Unique within its chain.
    id: u32,
    /// The kind's key (`devices::Kind::key`).
    device: String,
    /// The device's own version (`devices::DEVICE_VERSION`).
    version: u32,
    /// Written only when off.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    on: bool,
    /// Every parameter by its key; one a file leaves out is its default.
    #[serde(default)]
    params: BTreeMap<String, ParamV14>,
}

/// A device parameter's value: a switch as true/false, a choice by its
/// option's key, any other as a number in its units.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum ParamV14 {
    Switch(bool),
    Number(f32),
    Choice(String),
}

/// Version 13: a part's kept original (`parts::Original`).
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OriginalV13 {
    /// Each fixed clip's notes before its first fix, by clip id.
    clips: Vec<KeptClipV13>,
    /// The track's settings at the first fix (missing: the defaults).
    settings: SettingsV13,
    /// What was fixed, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    fixed: Vec<FixedV13>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct KeptClipV13 {
    clip: u32,
    notes: Vec<Note>,
}

/// Version 13: a track's settings, as a track writes them.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SettingsV13 {
    #[serde(default)]
    params: BTreeMap<String, i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    volume_db: Option<DbValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pan: Option<i8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    voices: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unison: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    detune: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    drift: Option<u8>,
}

/// Version 13: one fix ("last_note_wins", "fold_octaves", "remove_note").
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FixedV13 {
    fit: String,
    notes: u32,
    bar: u32,
}

const FIT_KEYS: [(crate::checker::Fit, &str); 3] = [
    (crate::checker::Fit::LastNoteWins, "last_note_wins"),
    (crate::checker::Fit::FoldOctaves, "fold_octaves"),
    (crate::checker::Fit::RemoveNote, "remove_note"),
];

/// Version 10: one envelope. `track`: the track's id (missing: Main).
/// Points are `[tick, value, curve]` (the value in the parameter's units;
/// the fader's −inf as −70).
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AutoV10 {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    track: Option<u32>,
    param: String,
    points: Vec<(u32, f32, f32)>,
}

/// Version 10: the automation lanes a track (or Main) shows.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AutoLanesV10 {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    track: Option<u32>,
    params: Vec<String>,
}

fn owner_of(track: Option<u32>) -> crate::automation::AutoOwner {
    track.map_or(crate::automation::AutoOwner::Main, crate::automation::AutoOwner::Track)
}

fn track_of(o: crate::automation::AutoOwner) -> Option<u32> {
    match o {
        crate::automation::AutoOwner::Track(id) => Some(id),
        crate::automation::AutoOwner::Main => None,
    }
}

/// Version 7: one track.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TrackV7 {
    id: u32,
    name: String,
    /// "pulse", "triangle", "noise", "dpcm", "vrc6_pulse" or "saw".
    /// Version 13: missing for a part with no voice type (Studio only;
    /// d-2026-12-07c-12). Every older file has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    voice: Option<String>,
    /// Versions 7–11: a locked track's channel: "2a03_p1", "2a03_p2",
    /// "2a03_tri", "2a03_noise", "2a03_dpcm", "vrc6_p1", "vrc6_p2",
    /// "vrc6_saw" (`target::CHANNEL_KEYS`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lock: Option<String>,
    /// Version 12: the channel the track plays on (the same keys); none: a
    /// studio track.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    channel: Option<String>,
    /// The Voices setting (most voices at once), when set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    voices: Option<u16>,
    /// Versions 7–11: the fader (dB) and pan a locked track had before
    /// locking. Read only to list it in the load report (never written).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    before_lock: Option<(DbValue, i8)>,
    color: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    mute: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    solo: bool,
    /// Only the controls the voice type has; missing ones are the defaults.
    #[serde(default)]
    params: BTreeMap<String, i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    height: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pan: Option<i8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    volume_db: Option<DbValue>,
    /// The track's instrument (an id in `instruments`).
    inst: u32,
    /// Version 8 (Batch 4b §5): unison voices per note, detune and drift
    /// (cents), when not the defaults (1, 0, 0). A version 7 file has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unison: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    detune: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    drift: Option<u8>,
    /// Version 13: the part's role (`parts::Role` keys), when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    role: Option<String>,
    /// Version 13: the part's kept original, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    original: Option<OriginalV13>,
    /// Version 14: the devices in signal order: the MIDI effects (before the
    /// instrument), then the audio effects (after it).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    devices: Vec<DeviceV14>,
}

const VOICE_KEYS: [(VoiceKind, &str); 6] = [
    (VoiceKind::Pulse, "pulse"),
    (VoiceKind::Triangle, "triangle"),
    (VoiceKind::Noise, "noise"),
    (VoiceKind::Dpcm, "dpcm"),
    (VoiceKind::Vrc6Pulse, "vrc6_pulse"),
    (VoiceKind::Saw, "saw"),
];

fn voice_key(k: VoiceKind) -> &'static str {
    VOICE_KEYS.iter().find(|v| v.0 == k).map_or("pulse", |v| v.1)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SampleV2 {
    /// User slot 0..4 (DPCM row 5 + slot).
    slot: u8,
    name: String,
    /// DMC rate index 0..=15.
    rate: u8,
    data: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LaneV1 {
    /// The track's name (version 4; before, informational and ignored).
    /// Lanes are identified by their position (0..8).
    name: String,
    /// Version 4: the track's colour, "#RRGGBB", when not the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    color: Option<String>,
    #[serde(default)]
    mute: bool,
    #[serde(default)]
    solo: bool,
    /// Only the controls this lane's hardware has; missing ones are the defaults.
    #[serde(default)]
    params: BTreeMap<String, i32>,
    /// Version 6: the row height (logical px), when not 72.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    height: Option<f32>,
    /// Version 6: pan −50 (left) … 50 (right), when not centred.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pan: Option<i8>,
    /// Version 6: the track volume in dB (a number, or "-inf"), when not 0 dB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    volume_db: Option<DbValue>,
    /// Version 2: the lane's instrument, inline. Missing: the raw channel (v1 sound).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    instrument: Option<InstV2>,
    /// Version 3: the lane's default instrument (an id in `instruments`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    inst: Option<u32>,
}

/// A track volume in the file: dB as a number, or "-inf" for silence (JSON
/// has no infinity).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(untagged)]
enum DbValue {
    Db(f32),
    Text(String),
}

impl DbValue {
    fn of(db: f32) -> Option<Self> {
        if db == f32::NEG_INFINITY {
            Some(DbValue::Text("-inf".into()))
        } else if db == 0.0 {
            None
        } else {
            Some(DbValue::Db(db))
        }
    }

    fn db(&self) -> Result<f32, String> {
        match self {
            DbValue::Db(v) if v.is_finite() => Ok(v.clamp(crate::state::VOL_DB_MIN_TYPED, crate::state::VOL_DB_MAX)),
            DbValue::Text(t) if t == "-inf" => Ok(f32::NEG_INFINITY),
            other => Err(format!("Bad track volume {other:?} (use dB or \"-inf\").")),
        }
    }
}

/// An instrument. Sequences are text in tracker style: values separated by
/// spaces, `|` before the loop point and `/` before the release point, e.g.
/// `"4 8 | 12 11 / 6 3 0"`.
#[derive(Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct InstV2 {
    /// Version 3: the id lanes and clips refer to (table entries only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<u32>,
    name: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    edited: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    volume: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    arpeggio: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pitch: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    duty: String,
    /// [depth cents, period frames, delay frames]
    #[serde(default, skip_serializing_if = "is_zero3")]
    vibrato: [u8; 3],
    /// Version 9: frames per arpeggio step (missing: 1, every frame).
    #[serde(default = "one", skip_serializing_if = "is_one")]
    arp_speed: u8,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    kit: Vec<KitV2>,
}

fn one() -> u8 {
    1
}

fn is_one(v: &u8) -> bool {
    *v == 1
}

fn is_yes(v: &bool) -> bool {
    *v
}

fn yes() -> bool {
    true
}

fn is_zero3(v: &[u8; 3]) -> bool {
    *v == [0; 3]
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct KitV2 {
    /// Highest pitch of the zone.
    top: u8,
    /// Fixed pitch, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pitch: Option<u8>,
    inst: InstV2,
}

fn seq_text(q: &Seq) -> String {
    let mut out = String::new();
    for (i, v) in q.values().iter().enumerate() {
        if i as u8 == q.loop_at {
            out.push_str("| ");
        }
        out.push_str(&v.to_string());
        out.push(' ');
        if i as u8 == q.release_at {
            out.push_str("/ ");
        }
    }
    out.trim_end().to_string()
}

fn seq_parse(t: &str) -> Result<Seq, String> {
    let (mut vals, mut lp, mut rel) = (Vec::new(), NONE, NONE);
    for tok in t.split_whitespace() {
        match tok {
            "|" => lp = vals.len().min(254) as u8,
            "/" => rel = vals.len().saturating_sub(1).min(254) as u8,
            n => vals.push(n.parse::<i8>().map_err(|_| format!("Bad sequence value \"{n}\" in \"{t}\"."))?),
        }
    }
    if vals.len() > SEQ_LEN {
        return Err(format!("A sequence has {} steps; the most is {SEQ_LEN}.", vals.len()));
    }
    Ok(Seq::new(&vals, lp, rel))
}

fn inst_to_file(name: &str, edited: bool, i: &Instrument) -> InstV2 {
    InstV2 {
        id: None,
        name: name.into(),
        edited,
        volume: seq_text(&i.volume),
        arpeggio: seq_text(&i.arp),
        pitch: seq_text(&i.pitch),
        duty: seq_text(&i.duty),
        vibrato: [i.vibrato.depth, i.vibrato.period, i.vibrato.delay],
        arp_speed: i.arp_speed.max(1),
        kit: Vec::new(),
    }
}

fn inst_from_file(f: &InstV2) -> Result<Instrument, String> {
    Ok(Instrument {
        volume: seq_parse(&f.volume)?,
        arp: seq_parse(&f.arpeggio)?,
        pitch: seq_parse(&f.pitch)?,
        duty: seq_parse(&f.duty)?,
        vibrato: Vibrato { depth: f.vibrato[0], period: f.vibrato[1], delay: f.vibrato[2] },
        arp_speed: f.arp_speed.clamp(1, chip::instrument::ARP_SPEED_MAX),
        ..Instrument::PLAIN
    })
}

fn lane_inst_to_file(l: &LaneInstrument) -> InstV2 {
    let mut f = inst_to_file(&l.name, l.edited, &l.inst);
    f.kit = l
        .kit
        .iter()
        .map(|k| KitV2 { top: k.top, pitch: (k.pitch != NONE).then_some(k.pitch), inst: inst_to_file(&k.name, false, &k.inst) })
        .collect();
    f
}

/// An instrument as JSON, in the project file's format (user presets).
pub fn instrument_json(l: &LaneInstrument) -> serde_json::Value {
    serde_json::to_value(lane_inst_to_file(l)).unwrap_or_default()
}

/// The inverse of `instrument_json`; errors are user-facing.
pub fn instrument_from_json(v: serde_json::Value) -> Result<LaneInstrument, String> {
    let f: InstV2 = serde_json::from_value(v).map_err(|e| format!("A damaged instrument: {e}"))?;
    lane_inst_from_file(&f)
}

fn lane_inst_from_file(f: &InstV2) -> Result<LaneInstrument, String> {
    let kit = f
        .kit
        .iter()
        .take(KIT_ZONES)
        .map(|k| {
            Ok(KitPiece { top: k.top, name: k.inst.name.clone(), inst: inst_from_file(&k.inst)?, pitch: k.pitch.unwrap_or(NONE) })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(LaneInstrument { name: f.name.clone(), inst: inst_from_file(f)?, kit, edited: f.edited })
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ClipV1 {
    id: u32,
    lane: usize,
    start: u32,
    len: u32,
    name: String,
    /// Version 3: the clip's own instrument (an id); missing: the lane's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    instrument: Option<u32>,
    /// Version 4: the clip's own colour, "#RRGGBB"; missing: the track's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    color: Option<String>,
    /// Version 15: the clip's own scale; missing: the song's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scale: Option<ScaleV15>,
    notes: Vec<Note>,
}

/// Just the header, read first so a newer file fails with a clear message
/// rather than a field error.
#[derive(Deserialize)]
struct Header {
    format: Option<String>,
    version: Option<u32>,
}

fn param_key(p: ParamId) -> &'static str {
    match p {
        ParamId::Duty => "duty",
        ParamId::Volume => "volume",
        ParamId::Envelope => "envelope",
        ParamId::Sweep => "sweep",
        ParamId::SweepRate => "sweep_rate",
        ParamId::NoiseMode => "noise_mode",
        ParamId::NoisePeriod => "noise_period",
        ParamId::Sample => "sample",
        ParamId::Rate => "rate",
        ParamId::Loop => "loop",
    }
}

fn filter_key(f: FilterMode) -> &'static str {
    match f {
        FilterMode::Off => "off",
        FilterMode::Nes => "nes",
        FilterMode::NesWith440 => "nes+440",
        FilterMode::Famicom => "famicom",
    }
}

/// A colour as file text: "#RRGGBB".
fn hex_text(c: u32) -> String {
    format!("#{c:06X}")
}

/// "#RRGGBB" → a colour; errors are user-facing.
pub fn parse_hex(t: &str) -> Result<crate::theme::tokens::Rgba, String> {
    let h = t.strip_prefix('#').filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit())).ok_or_else(|| format!("Bad color \"{t}\" (use #RRGGBB)."))?;
    Ok(crate::theme::tokens::Rgba::hex(u32::from_str_radix(h, 16).map_err(|_| format!("Bad color \"{t}\"."))?))
}

// ───────────────────────────── Save / load ─────────────────────────────

/// The project as file text (pretty-printed JSON, one note per line).
pub fn to_string(p: &Project) -> String {
    let a = &p.arrangement;
    let tracks = a
        .lanes
        .iter()
        .enumerate()
        .map(|(i, l)| TrackV7 {
            id: l.id,
            name: l.name.clone(),
            voice: l.voice_type().map(|v| voice_key(v).into()),
            lock: None,
            channel: l.channel.map(|c| crate::target::channel_key(c).into()),
            voices: (l.voices > 0).then_some(l.voices),
            before_lock: None,
            color: hex_text(crate::state::rgb_hex(l.color)),
            mute: p.mute.contains(l.id),
            solo: p.solo.contains(l.id),
            params: ParamId::for_lane(l.chan()).iter().map(|&id| (param_key(id).to_string(), l.params[id as usize] as i32)).collect(),
            height: Some(l.chosen_h()).filter(|h| *h != crate::state::ROW_H_DEFAULT),
            pan: Some(l.pan).filter(|v| *v != 0),
            volume_db: DbValue::of(l.vol_db),
            inst: a.instruments.lane_id(i),
            unison: Some(l.unison.voices).filter(|v| *v != 1),
            detune: Some(l.unison.detune).filter(|v| *v != 0),
            drift: Some(l.unison.drift).filter(|v| *v != 0),
            role: l.role.map(|r| r.key().into()),
            original: l.original.as_ref().map(|k| original_to_file(&k.0, l.chan())),
            devices: l.devices.iter().map(device_to_file).collect(),
        })
        .collect();
    let clips = a
        .clips
        .iter()
        .map(|c| ClipV1 {
            id: c.id,
            lane: c.lane,
            start: c.start_ticks,
            len: c.len_ticks,
            name: c.name.clone(),
            instrument: c.instrument,
            color: c.color.map(|c| hex_text(crate::state::rgb_hex(c))),
            scale: c.scale.map(scale_to_file),
            notes: c.notes.clone(),
        })
        .collect();
    let instruments = a.instruments.entries.iter().map(|e| InstV2 { id: Some(e.id), ..lane_inst_to_file(&e.inst) }).collect();
    let f = FileV7 {
        format: FORMAT.into(),
        version: version_for(p),
        bpm: p.bpm,
        profile: None,
        target: Some(p.target.key().into()),
        filter: if p.filter_auto { "auto".into() } else { filter_key(p.filter).into() },
        loop_end: p.loop_end_ticks,
        instruments,
        loop_start: p.loop_start_ticks,
        loop_on: p.loop_on,
        master_db: DbValue::of(p.master_db),
        tracks,
        clips,
        samples: a
            .samples
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.as_ref().map(|s| (i, s)))
            .map(|(i, s)| SampleV2 { slot: i as u8, name: s.name.clone(), rate: s.rate, data: crate::dpcm::to_hex(&s.bytes) })
            .collect(),
        rate: p.rate,
        bits: p.bits,
        automation: a
            .automation
            .envs
            .iter()
            .filter(|(_, e)| !e.is_empty())
            .map(|((o, id), e)| AutoV10 { track: track_of(*o), param: id.clone(), points: e.points.iter().map(|p| (p.t, p.v, p.c)).collect() })
            .collect(),
        auto_lanes: a.automation.shown.iter().filter(|(_, v)| !v.is_empty()).map(|(o, v)| AutoLanesV10 { track: track_of(*o), params: v.clone() }).collect(),
        side: (p.side != crate::parts::Side::default()).then(|| p.side.key().into()),
        main_devices: a.main_devices.audio.iter().map(device_to_file).collect(),
        time_signature: (a.meter.song() != crate::state::Sig::FOUR_FOUR).then(|| a.meter.song().text()),
        meter_changes: a.meter.changes().iter().map(|c| MeterChangeV15 { tick: c.tick, sig: c.sig.text() }).collect(),
        scale: a.scale.map(scale_to_file),
    };
    compact_notes(&serde_json::to_string_pretty(&f).expect("project serialises"))
}

/// without one line per field (a 50k-note song is ~50k lines, not ~300k).
fn compact_notes(pretty: &str) -> String {
    let mut out = String::with_capacity(pretty.len());
    let mut lines = pretty.lines().peekable();
    let mut in_notes = false;
    while let Some(line) = lines.next() {
        let t = line.trim_start();
        if t.starts_with("\"notes\": [") && !t.ends_with("[]") && !t.ends_with("],") {
            in_notes = true;
            out.push_str(line);
            out.push('\n');
            continue;
        }
        if in_notes {
            if t == "{" {
                let indent = &line[..line.len() - t.len()];
                let mut obj = String::from("{");
                // Depth of objects nested inside the note (future effects).
                let mut depth = 0i32;
                for inner in lines.by_ref() {
                    let it = inner.trim();
                    if depth == 0 && (it == "}" || it == "},") {
                        obj.push_str(" }");
                        if it.ends_with(',') {
                            obj.push(',');
                        }
                        break;
                    }
                    depth += it.matches('{').count() as i32 - it.matches('}').count() as i32;
                    obj.push(' ');
                    obj.push_str(it);
                }
                out.push_str(indent);
                out.push_str(&obj);
                out.push('\n');
                continue;
            }
            if t.starts_with(']') {
                in_notes = false;
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Parses project text. Errors are user-facing messages.
pub fn from_str(text: &str) -> Result<Project, String> {
    let h: Header = serde_json::from_str(text).map_err(|e| format!("Not a Cartwave project: {e}"))?;
    if h.format.as_deref() != Some(FORMAT) {
        return Err("Not a Cartwave project (its format field is missing or names another format).".into());
    }
    match h.version {
        Some(1..=NEWEST) => {}
        Some(v) if v > NEWEST => {
            return Err(format!(
                "This project was saved by a newer Cartwave (file format version {v}). \
                 This version reads format {NEWEST}. Update Cartwave to open it."
            ))
        }
        Some(v) => return Err(format!("Unsupported file format version {v}.")),
        None => return Err("The project file has no format version.".into()),
    }
    // Version 8 is version 7 plus optional unison fields, version 9 plus the
    // instruments' optional arpeggio speed, 10 plus the automation, 11 plus
    // the tempo's envelope (same reader).
    if matches!(h.version, Some(7..=NEWEST)) {
        return from_v7(text);
    }
    let f: FileV1 = serde_json::from_str(text).map_err(|e| format!("The project file is damaged: {e}"))?;

    let chip = match f.chip.as_str() {
        "2A03" => Target::Nes2A03,
        "2A03+VRC6" => Target::FamicomVrc6,
        other => return Err(format!("Unknown chip \"{other}\".")),
    };
    let (filter, filter_auto) = match f.filter.as_str() {
        "auto" => (FilterMode::default_for(chip == Target::FamicomVrc6), true),
        key => (
            FilterMode::ALL
                .into_iter()
                .find(|m| filter_key(*m) == key)
                .ok_or_else(|| format!("Unknown filter \"{key}\"."))?,
            false,
        ),
    };
    if f.lanes.len() != LANES {
        return Err(format!("Expected {LANES} lanes, found {}.", f.lanes.len()));
    }
    let mut params = Params::default();
    let (mut mute, mut solo) = (0u8, 0u8);
    for (lane, l) in f.lanes.iter().enumerate() {
        mute |= (l.mute as u8) << lane;
        solo |= (l.solo as u8) << lane;
        for (k, v) in &l.params {
            let id = ParamId::for_lane(lane)
                .iter()
                .copied()
                .find(|p| param_key(*p) == k)
                .ok_or_else(|| format!("Lane {} has no control \"{k}\".", lane + 1))?;
            params.set(lane, id, *v);
        }
    }
    let mut arrangement = Arrangement::empty();
    arrangement.instruments = instrument_table(&f)?;
    // Version 4: track names and colours (older files keep the defaults).
    if h.version.unwrap_or(VERSION) >= 4 {
        for (lane, l) in f.lanes.iter().enumerate() {
            let name: String = l.name.trim().chars().filter(|c| !c.is_control()).take(crate::user_presets::MAX_NAME).collect();
            if !name.is_empty() {
                arrangement.lanes[lane].name = name;
            }
            if let Some(c) = &l.color {
                arrangement.lanes[lane].color = parse_hex(c)?;
            }
        }
    }
    // Version 6: row heights, pan and volume (older files: 72 px, C, 0 dB).
    if h.version.unwrap_or(VERSION) >= 6 {
        for (lane, l) in f.lanes.iter().enumerate() {
            let t = &mut arrangement.lanes[lane];
            if let Some(hgt) = l.height {
                if !hgt.is_finite() {
                    return Err(format!("Lane {} has a bad height.", lane + 1));
                }
                t.height = crate::state::clamp_row_h(hgt);
            }
            if let Some(v) = l.pan {
                t.pan = v.clamp(-crate::state::PAN_MAX, crate::state::PAN_MAX);
            }
            if let Some(v) = &l.volume_db {
                t.vol_db = v.db()?;
            }
        }
    }
    let clips = load_clips(f.clips, &arrangement, h.version.unwrap_or(VERSION))?;
    arrangement.clips = clips;
    arrangement.next_id = arrangement.clips.iter().map(|c| c.id + 1).max().unwrap_or(1);
    arrangement.samples = load_samples(&f.samples)?;
    let loop_end_ticks = f.loop_end.clamp(crate::state::PPQ, crate::state::MAX_SONG_TICKS);
    let mut p = Project {
        arrangement,
        bpm: f.bpm.clamp(crate::state::Transport::MIN_BPM, crate::state::Transport::MAX_BPM),
        target: chip,
        filter,
        filter_auto,
        loop_end_ticks,
        loop_start_ticks: f.loop_start.min(loop_end_ticks.saturating_sub(crate::state::PPQ)),
        loop_on: f.loop_on,
        mute: TrackSet::default(),
        solo: TrackSet::default(),
        master_db: 0.0,
        // Version 5: the project's format; older files had 48 kHz / 16-bit
        // as their export default.
        rate: match f.rate {
            Some(r) if PROJECT_RATES.contains(&r) => r,
            Some(r) => return Err(format!("Unsupported project sample rate {r} Hz.")),
            None => DEFAULT_PROJECT_RATE,
        },
        bits: match f.bits {
            Some(b) if BIT_DEPTHS.contains(&b) => b,
            Some(b) => return Err(format!("Unsupported project bit depth {b}.")),
            None => OLD_BIT_DEPTH,
        },
        side: crate::parts::Side::default(),
        load_report: Vec::new(),
    };
    // DC5: the arrangement's runtime copy of the tempo (never saved).
    p.arrangement.bpm = p.bpm;
    if h.version.unwrap_or(VERSION) < 3 {
        migrate_v2(&mut p.arrangement, &mut params, &mut p.load_report);
    }
    legacy_tracks(&mut p, &params, mute, solo);
    mute_silenced(&mut p);
    Ok(p)
}

/// Format 11 and older → 12: a track on a channel the profile lacked (a
/// VRC6 track under the 2A03 alone, F-04) was silent. Format 12 plays such a
/// track as a studio track (C-01; the owner's decision of 2026-12-04), so it
/// opens **muted** and the song sounds exactly as before; the load report
/// says so, and unmuting it is all it takes to hear it. Only tracks with
/// clips (an empty one sounds the same either way). Its solo is dropped too,
/// since a solo outranks a mute; that is exact unless every soloed track was
/// such a track (then the old song was silent throughout).
fn mute_silenced(p: &mut Project) {
    for (i, l) in p.arrangement.lanes.iter().enumerate() {
        let Some(c) = l.channel else { continue };
        if p.target.has_channel(c) || !p.arrangement.clips.iter().any(|x| x.lane == i) {
            continue;
        }
        if !p.mute.contains(l.id) {
            p.mute.set(l.id, true);
            p.load_report.push(format!(
                "{}: on {}, a voice the {} doesn't have, so it was silent. It is still silent on the NES and plays on the Studio side, so it opens muted and the song sounds the same (unmute it to hear it on the Studio side).",
                l.name,
                crate::tracks::channel_name(c),
                p.target.label(),
            ));
        }
        p.solo.set(l.id, false);
    }
}

/// Format 6 and older → 7 (Batch 4a §4.2): the eight lanes become eight
/// tracks, **each locked to its channel**, so the song plays exactly as
/// before. The profile: the old chip setting, except that a 2A03 + VRC6
/// project whose VRC6 lanes have no clips becomes NES (2A03). Its "auto"
/// filter followed the old chip (the Famicom stage), so it is kept as an
/// explicit choice: the render stays bit-identical. Empty VRC6 lanes under
/// the NES profile become studio tracks (a lock onto a channel the profile
/// lacks would show as a problem in every such project). A lane whose fader
/// or pan wasn't at 0 dB / centre (format 6) is put on its channel at 0 dB /
/// centre like any locked track; the report lists a dropped fader (a pan
/// wasn't heard yet), and format 12 keeps no "before lock" values (spec §4).
fn legacy_tracks(p: &mut Project, params: &Params, mute: u8, solo: u8) {
    let a = &mut p.arrangement;
    let vrc6_clips = a.clips.iter().any(|c| c.lane >= chip::driver::LANE_V1);
    if p.target == Target::FamicomVrc6 && !vrc6_clips {
        p.target = Target::Nes2A03;
        if p.filter_auto {
            p.filter_auto = false;
            p.filter = FilterMode::default_for(true);
        }
    }
    for (i, l) in a.lanes.iter_mut().enumerate() {
        l.params = params.values[i];
        if mute & (1 << i) != 0 {
            p.mute.set(l.id, true);
        }
        if solo & (1 << i) != 0 {
            p.solo.set(l.id, true);
        }
        let in_profile = p.target.has_channel(i);
        let empty = !a.clips.iter().any(|c| c.lane == i);
        if !in_profile && empty {
            l.channel = None;
            l.short = crate::tracks::short_for(l);
        } else if l.vol_db != 0.0 || l.pan != 0 {
            // Pan isn't heard yet (Batch 4b): only a fader changes the sound.
            if l.vol_db != 0.0 {
                p.load_report.push(format!(
                    "{}: on its voice, so it plays at the chip's level now (its fader was at {}, not kept: format 12).",
                    l.name,
                    crate::state::format_db(l.vol_db)
                ));
            }
            l.vol_db = 0.0;
            l.pan = 0;
        }
    }
}

/// The load report's line for a dropped "before lock" fader and pan.
fn before_lock_dropped(name: &str, db: f32, pan: i8) -> String {
    let pan = match pan {
        0 => "C".to_string(),
        p if p < 0 => format!("{}L", -(p as i32)),
        p => format!("{p}R"),
    };
    format!("{name}: the fader and pan saved from before it was put on its voice ({}, {pan}) were never heard and aren't kept (format 12).", crate::state::format_db(db))
}

/// Reads and checks the clips (any version) against the tracks.
fn load_clips(clips: Vec<ClipV1>, arrangement: &Arrangement, version: u32) -> Result<Vec<Arc<Clip>>, String> {
    let tracks = arrangement.lanes.len();
    let mut out = Vec::with_capacity(clips.len());
    let mut seen = std::collections::HashSet::new();
    for c in clips {
        if c.lane >= tracks {
            return Err(format!("Clip {} is on track {}; there are {tracks}.", c.id, c.lane.saturating_add(1)));
        }
        if !seen.insert(c.id) {
            return Err(format!("Two clips have the id {}.", c.id));
        }
        if c.id >= crate::state::MAX_ID {
            return Err(format!("Clip id {} is out of range.", c.id));
        }
        let too_late = |end: u64| end > crate::state::MAX_SONG_TICKS as u64;
        if too_late(c.start as u64 + c.len as u64) {
            return Err(format!("Clip {} ends after bar {}, the end of a song.", c.id, crate::state::MAX_SONG_BARS));
        }
        if c.notes.iter().any(|n| too_late(c.start as u64 + n.start as u64 + n.len as u64)) {
            return Err(format!("A note in clip {} ends after bar {}, the end of a song.", c.id, crate::state::MAX_SONG_BARS));
        }
        if let Some(i) = c.instrument.filter(|i| !arrangement.instruments.contains(*i)) {
            return Err(format!("Clip {} uses instrument {i}, which isn't in the file.", c.id));
        }
        let color = match &c.color {
            Some(t) if version >= 4 => Some(parse_hex(t)?),
            _ => None,
        };
        let scale = match &c.scale {
            Some(_) if version < VERSION_METER => {
                return Err(format!("The project file is damaged: clip {} has a version 15 field (`scale`) in an older file.", c.id))
            }
            Some(k) => Some(scale_from_file(k, &format!("Clip {}", c.id))?),
            None => None,
        };
        let mut clip = Clip::new(c.id, c.lane, c.start, c.len.max(1), c.name, c.notes);
        clip.instrument = c.instrument;
        clip.color = color;
        clip.scale = scale;
        clip.next_note_id = clean_notes(&mut clip.notes);
        out.push(Arc::new(clip));
    }
    Ok(out)
}

/// A clip's notes as read from a file (a clip's, or a kept original's):
/// hand-edited files get the invariants back instead of failing. Returns the
/// clip's next note id.
fn clean_notes(notes: &mut Vec<Note>) -> u32 {
    notes.retain(|n| n.len > 0);
    for n in notes.iter_mut() {
        n.volume = n.volume.map(|v| v.min(notes::MAX_VOLUME));
    }
    let mut ids = std::collections::HashSet::new();
    // Ids at or past MAX_ID are renumbered after the largest valid one.
    let mut next = notes.iter().map(|n| n.id).filter(|&i| i < crate::state::MAX_ID).max().map_or(1, |m| m + 1);
    for n in notes.iter_mut() {
        if n.id >= crate::state::MAX_ID || !ids.insert(n.id) {
            n.id = next;
            next += 1;
        }
    }
    // Every track keeps its chords (T88, the owner 2026-12-05: Cartwave
    // never drops notes on reopen); on a channel track the checker marks
    // them (N-01) and its Fit offers the last-note-wins cut, as for a
    // chord drawn in the editor. One pitch never overlaps itself.
    notes::sort_poly(notes);
    next
}

/// Version 13: a kept original as the file writes it (`chan`: the track's
/// layout channel, whose controls it has).
fn original_to_file(o: &crate::parts::Original, chan: usize) -> OriginalV13 {
    let st = &o.settings;
    OriginalV13 {
        clips: o.clips.iter().map(|c| KeptClipV13 { clip: c.clip, notes: c.notes.clone() }).collect(),
        settings: SettingsV13 {
            params: ParamId::for_lane(chan).iter().map(|&id| (param_key(id).to_string(), st.params[id as usize] as i32)).collect(),
            volume_db: DbValue::of(st.vol_db),
            pan: Some(st.pan).filter(|v| *v != 0),
            voices: (st.voices > 0).then_some(st.voices),
            unison: Some(st.unison.voices).filter(|v| *v != 1),
            detune: Some(st.unison.detune).filter(|v| *v != 0),
            drift: Some(st.unison.drift).filter(|v| *v != 0),
        },
        fixed: o
            .fixed
            .iter()
            .map(|f| FixedV13 { fit: FIT_KEYS.iter().find(|k| k.0 == f.fit).map_or("last_note_wins", |k| k.1).into(), notes: f.notes, bar: f.bar })
            .collect(),
    }
}

/// Version 13: reads a kept original of track `n` (from 0), whose layout
/// channel is `chan`.
fn original_from_file(f: &OriginalV13, n: usize, chan: usize) -> Result<crate::parts::Original, String> {
    use crate::parts::{Fixed, KeptClip, KeptSettings, Original};
    let mut clips: Vec<KeptClip> = Vec::with_capacity(f.clips.len());
    for c in &f.clips {
        if c.clip >= crate::state::MAX_ID {
            return Err(format!("Track {}'s original refers to clip {}, out of range.", n + 1, c.clip));
        }
        let mut notes = c.notes.clone();
        clean_notes(&mut notes);
        clips.push(KeptClip { clip: c.clip, notes });
    }
    clips.sort_by_key(|c| c.clip);
    if clips.windows(2).any(|w| w[0].clip == w[1].clip) {
        return Err(format!("Track {}'s original keeps one clip twice.", n + 1));
    }
    let s = &f.settings;
    let mut row = Params::default();
    for (k, v) in &s.params {
        let id = ParamId::for_lane(chan).iter().copied().find(|p| param_key(*p) == k).ok_or_else(|| format!("Track {}'s original has no control \"{k}\".", n + 1))?;
        row.set(chan, id, *v);
    }
    let d = crate::state::Unison::default();
    let settings = KeptSettings {
        params: row.values[chan],
        vol_db: match &s.volume_db {
            Some(v) => v.db()?,
            None => 0.0,
        },
        pan: s.pan.unwrap_or(0).clamp(-crate::state::PAN_MAX, crate::state::PAN_MAX),
        voices: s.voices.unwrap_or(0),
        unison: crate::state::Unison { voices: s.unison.unwrap_or(d.voices), detune: s.detune.unwrap_or(d.detune), drift: s.drift.unwrap_or(d.drift) }.clamped(),
    };
    let mut fixed = Vec::with_capacity(f.fixed.len());
    for x in &f.fixed {
        let fit = FIT_KEYS.iter().find(|k| k.1 == x.fit).map(|k| k.0).ok_or_else(|| format!("Track {}'s original names an unknown fix \"{}\".", n + 1, x.fit))?;
        fixed.push(Fixed { fit, notes: x.notes, bar: x.bar.max(1) });
    }
    Ok(Original { clips, settings, fixed })
}

/// Reads the imported DPCM samples.
fn load_samples(samples: &[SampleV2]) -> Result<Vec<Option<crate::dpcm::UserSample>>, String> {
    let mut out: Vec<Option<crate::dpcm::UserSample>> = vec![None; chip::samples::USER_SLOTS];
    for s in samples {
        let slot = out.get_mut(s.slot as usize).ok_or_else(|| format!("Sample slot {} doesn't exist.", s.slot))?;
        *slot = Some(crate::dpcm::UserSample {
            name: s.name.clone(),
            rate: s.rate.min(15),
            bytes: crate::dpcm::from_hex(&s.data)?.into_iter().take(chip::samples::MAX_SAMPLE_BYTES).collect(),
        });
    }
    if crate::dpcm::used_bytes(&out) > chip::samples::USER_ROM {
        return Err("The project's samples don't fit in the NES's sample memory.".into());
    }
    if out.iter().all(|s| s.is_none()) {
        out.clear();
    }
    Ok(out)
}

/// A version 7 file.
/// A device as file text (format 14): every parameter, by its key.
fn device_to_file(d: &crate::devices::Device) -> DeviceV14 {
    use crate::devices::Unit;
    let params = d
        .kind
        .params()
        .iter()
        .zip(d.values)
        .map(|(p, v)| {
            let value = match p.unit {
                Unit::Switch => ParamV14::Switch(v != 0.0),
                Unit::Choice(o) => ParamV14::Choice(o[v as usize].key.into()),
                _ => ParamV14::Number(v),
            };
            (p.key.to_string(), value)
        })
        .collect();
    DeviceV14 { id: d.id, device: d.kind.key().into(), version: crate::devices::DEVICE_VERSION, on: d.on, params }
}

/// A chain from the file: the devices of `place` ("Track 2", "Main"), in
/// signal order; `main`: Main's, which takes audio effects only. Errors are
/// user-facing.
fn chain_from_file(list: &[DeviceV14], main: bool, place: &str) -> Result<crate::devices::Chain, String> {
    use crate::devices::{Chain, Device, Kind, Unit, DEVICE_VERSION};
    let mut out = Chain::default();
    for f in list {
        let kind = Kind::of_key(&f.device).ok_or_else(|| format!("{place} has an unknown device \"{}\".", f.device))?;
        if kind.is_midi() && main {
            return Err(format!("Main has a {}, a MIDI effect; Main takes audio effects only.", kind.name()));
        }
        if let (true, Some(a)) = (kind.is_midi(), out.audio.first()) {
            return Err(format!("{place} lists the {} after the {}: MIDI effects come before the instrument.", kind.name(), a.kind.name()));
        }
        if f.id == 0 || f.id >= crate::state::MAX_ID || out.get(f.id).is_some() {
            return Err(format!("{place} has a device with a bad or repeated id {}.", f.id));
        }
        if f.version == 0 || f.version > DEVICE_VERSION {
            return Err(format!(
                "{place}'s {} is version {} of the device; this Cartwave has version {DEVICE_VERSION}. Update Cartwave to open it.",
                kind.name(),
                f.version
            ));
        }
        let mut d = Device::new(f.id, kind);
        d.on = f.on;
        for (key, value) in &f.params {
            let i = kind.param_index(key).ok_or_else(|| format!("{place}'s {} has no parameter \"{key}\".", kind.name()))?;
            let p = &kind.params()[i];
            let bad = || format!("{place}'s {} has a bad value for \"{key}\".", kind.name());
            d.values[i] = match (p.unit, value) {
                (Unit::Switch, ParamV14::Switch(on)) => *on as u8 as f32,
                (Unit::Choice(o), ParamV14::Choice(k)) => o.iter().position(|c| c.key == k).ok_or_else(bad)? as f32,
                (Unit::Switch | Unit::Choice(_), _) | (_, ParamV14::Switch(_) | ParamV14::Choice(_)) => return Err(bad()),
                (_, ParamV14::Number(v)) if v.is_finite() => p.clamp(*v),
                (_, ParamV14::Number(_)) => return Err(bad()),
            };
        }
        out.insert(d, None);
    }
    Ok(out)
}

fn from_v7(text: &str) -> Result<Project, String> {
    use crate::instruments::{Entry, InstrumentTable, MAX_INSTRUMENTS};
    let f: FileV7 = serde_json::from_str(text).map_err(|e| format!("The project file is damaged: {e}"))?;
    // Version 12 names the profile `target` and a track's lock its
    // `channel`; each version has only its own names.
    let v12 = f.version >= VERSION_TARGET;
    // Version 13 adds roles, kept originals and the side; older files have none.
    let v13 = f.version >= VERSION_ORIGINALS;
    // Version 14 adds the device chains.
    let v14 = f.version >= VERSION_DEVICES;
    let damaged = |what: &str| format!("The project file is damaged: {what}");
    let side = match (&f.side, v13) {
        (None, _) => crate::parts::Side::default(),
        (Some(k), true) => crate::parts::Side::of_key(k).ok_or_else(|| format!("Unknown side \"{k}\"."))?,
        (Some(_), false) => return Err(damaged("`side` is a version 13 field.")),
    };
    let chip = match (v12, &f.profile, &f.target) {
        (false, Some(k), None) => Target::of_key(k).ok_or_else(|| format!("Unknown console \"{k}\"."))?,
        (true, None, Some(k)) => Target::of_key(k).ok_or_else(|| format!("Unknown console \"{k}\"."))?,
        (false, _, _) => return Err(damaged("a version 7–11 file has one `profile` and no `target`.")),
        (true, _, _) => return Err(damaged("a version 12 file has one `target` and no `profile`.")),
    };
    let mut load_report = Vec::new();
    let (filter, filter_auto) = match f.filter.as_str() {
        "auto" => (crate::tracks::default_filter(chip), true),
        key => (FilterMode::ALL.into_iter().find(|m| filter_key(*m) == key).ok_or_else(|| format!("Unknown filter \"{key}\"."))?, false),
    };
    if f.tracks.is_empty() {
        return Err("The project has no tracks.".into());
    }
    if f.instruments.len() > MAX_INSTRUMENTS {
        return Err(format!("The file has {} instruments; the most is {MAX_INSTRUMENTS}.", f.instruments.len()));
    }
    let mut entries: Vec<Entry> = Vec::with_capacity(f.instruments.len());
    for i in &f.instruments {
        let id = i.id.ok_or("An instrument in the table has no id.")?;
        if id == 0 || id >= crate::state::MAX_ID || entries.iter().any(|e| e.id == id) {
            return Err(format!("Instrument id {id} is out of range or used twice."));
        }
        entries.push(Entry { id, inst: lane_inst_from_file(i)? });
    }
    let mut arrangement = Arrangement::empty();
    arrangement.lanes.clear();
    let (mut mute, mut solo) = (TrackSet::default(), TrackSet::default());
    let mut lanes_inst = Vec::with_capacity(f.tracks.len());
    let mut taken = [false; LANES];
    for (n, t) in f.tracks.iter().enumerate() {
        // Version 13: a part may have no voice type; it is never on a
        // channel. Its controls are those of the sound it plays with in the
        // editor (a "Just music" Drums part: the noise's), so that sound is
        // the type whose controls they are (JM1).
        let voiceless = t.voice.is_none();
        if voiceless && !v13 {
            return Err(damaged(&format!("track {} has no voice type (only version 13 parts may have none).", n + 1)));
        }
        if voiceless && (t.channel.is_some() || t.lock.is_some()) {
            return Err(format!("Track {} has no voice type, so it can't be on a channel.", n + 1));
        }
        let voice = match &t.voice {
            None => sound_of_controls(&t.params),
            Some(k) => VOICE_KEYS.iter().find(|v| v.1 == k).map(|v| v.0).ok_or_else(|| format!("Track {} has an unknown voice type \"{k}\".", n + 1))?,
        };
        if t.id == 0 || t.id >= crate::state::MAX_ID || arrangement.lanes.iter().any(|l| l.id == t.id) {
            return Err(format!("Track {} has a bad or repeated id {}.", n + 1, t.id));
        }
        if v12 && (t.lock.is_some() || t.before_lock.is_some()) || !v12 && t.channel.is_some() {
            return Err(damaged(&format!("track {} mixes version 12 and older fields (`channel`, `lock`, `before_lock`).", n + 1)));
        }
        let lock = match t.channel.as_ref().or(t.lock.as_ref()) {
            None => None,
            Some(k) => {
                let c = crate::target::channel_of_key(k).ok_or_else(|| format!("Track {} is on an unknown channel \"{k}\".", n + 1))?;
                if chip::voice::VoiceKind::of_lane(c) != voice {
                    return Err(format!("Track {} is a {} track on a {} channel.", n + 1, crate::tracks::kind_name(voice), crate::tracks::kind_name(VoiceKind::of_lane(c))));
                }
                if std::mem::replace(&mut taken[c], true) {
                    return Err(format!("Two tracks are on {}.", crate::tracks::channel_name(c)));
                }
                Some(c)
            }
        };
        let name: String = t.name.trim().chars().filter(|c| !c.is_control()).take(crate::user_presets::MAX_NAME).collect();
        // An empty name: the legacy layout's name for a locked track's channel
        // (its role, "Melody", since PO1), else the type's.
        let fallback = match lock {
            Some(c) => default_lanes()[c].name.clone(),
            None if voiceless => crate::parts::Role::Part.name().into(),
            None => crate::tracks::kind_name(voice).into(),
        };
        let mut l = crate::state::Lane::studio(t.id, voice, if name.is_empty() { fallback } else { name }, parse_hex(&t.color)?);
        l.voiceless = voiceless;
        l.channel = lock;
        l.short = crate::tracks::short_for(&l);
        l.voices = t.voices.unwrap_or(0);
        // Format 12 drops the fader and pan saved at lock time: never heard
        // while locked, so restoring them would change the sound (spec §4).
        if let Some((db, pan)) = &t.before_lock {
            load_report.push(before_lock_dropped(&l.name, db.db()?, *pan));
        }
        let chan = l.chan();
        let mut row = Params::default();
        for (k, v) in &t.params {
            let id = ParamId::for_lane(chan).iter().copied().find(|p| param_key(*p) == k).ok_or_else(|| format!("Track {} has no control \"{k}\".", n + 1))?;
            row.set(chan, id, *v);
        }
        l.params = row.values[chan];
        if let Some(hgt) = t.height {
            if !hgt.is_finite() {
                return Err(format!("Track {} has a bad height.", n + 1));
            }
            l.height = crate::state::clamp_row_h(hgt);
        }
        l.pan = t.pan.unwrap_or(0).clamp(-crate::state::PAN_MAX, crate::state::PAN_MAX);
        let d = crate::state::Unison::default();
        l.unison = crate::state::Unison { voices: t.unison.unwrap_or(d.voices), detune: t.detune.unwrap_or(d.detune), drift: t.drift.unwrap_or(d.drift) }.clamped();
        if let Some(v) = &t.volume_db {
            l.vol_db = v.db()?;
        }
        if !entries.iter().any(|e| e.id == t.inst) {
            return Err(format!("Track {} uses instrument {}, which isn't in the file.", n + 1, t.inst));
        }
        if !v13 && (t.role.is_some() || t.original.is_some()) {
            return Err(damaged(&format!("track {} has version 13 fields (`role`, `original`) in an older file.", n + 1)));
        }
        if let Some(k) = &t.role {
            l.role = Some(crate::parts::Role::of_key(k).ok_or_else(|| format!("Track {} has an unknown role \"{k}\".", n + 1))?);
        }
        if let Some(o) = &t.original {
            l.original = Some(crate::parts::Kept(Arc::new(original_from_file(o, n, chan)?)));
        }
        if !v14 && !t.devices.is_empty() {
            return Err(damaged(&format!("track {} has a version 14 field (`devices`) in an older file.", n + 1)));
        }
        l.devices = chain_from_file(&t.devices, false, &format!("Track {}", n + 1))?;
        lanes_inst.push(t.inst);
        mute.set(t.id, t.mute);
        solo.set(t.id, t.solo);
        arrangement.lanes.push(l);
    }
    let next_id = entries.iter().map(|e| e.id).max().unwrap_or(0) + 1;
    arrangement.instruments = InstrumentTable { entries, lanes: lanes_inst, next_id };
    // Version 15: time signatures and the song's scale.
    if f.version < VERSION_METER && (f.time_signature.is_some() || !f.meter_changes.is_empty() || f.scale.is_some()) {
        return Err(damaged("`time_signature`, `meter_changes` and `scale` are version 15 fields."));
    }
    arrangement.meter = meter_from_file(&f)?;
    arrangement.scale = f.scale.as_ref().map(|k| scale_from_file(k, "The song")).transpose()?;
    // The clips' version 15 field is checked by the file's own version (every
    // version 7+ field before it is read the same in each).
    arrangement.clips = load_clips(f.clips, &arrangement, f.version)?;
    arrangement.next_id = arrangement.clips.iter().map(|c| c.id + 1).max().unwrap_or(1);
    arrangement.samples = load_samples(&f.samples)?;
    arrangement.insert = (0, 0);
    // Version 10: automation (an envelope of a track that isn't there, or of
    // a parameter the registry doesn't know, is a damaged file).
    for a in &f.automation {
        let owner = owner_of(a.track);
        if let Some(id) = a.track {
            if !arrangement.lanes.iter().any(|l| l.id == id) {
                return Err(format!("Automation refers to track {id}, which the file doesn't have."));
            }
        }
        if crate::automation::target_of(&a.param, chip::voice::VoiceKind::Pulse).is_none() && !a.param.starts_with("chip.") {
            return Err(format!("Unknown automation parameter \"{}\".", a.param));
        }
        let pts: Vec<crate::automation::Pt> = a.points.iter().map(|&(t, v, c)| crate::automation::Pt { t: t.min(crate::state::MAX_SONG_TICKS), v: if v.is_finite() { v } else { crate::automation::DB_FLOOR }, c: c.clamp(-0.95, 0.95) }).collect();
        if !pts.is_empty() {
            *arrangement.automation.edit(&(owner, a.param.clone())) = crate::automation::Envelope::new(pts);
        }
    }
    for l in &f.auto_lanes {
        arrangement.automation.shown.insert(owner_of(l.track), l.params.clone());
    }
    if !v14 && !f.main_devices.is_empty() {
        return Err(damaged("`main_devices` is a version 14 field."));
    }
    arrangement.main_devices = chain_from_file(&f.main_devices, true, "Main")?;
    let loop_end_ticks = f.loop_end.clamp(crate::state::PPQ, crate::state::MAX_SONG_TICKS);
    let mut p = Project {
        arrangement,
        bpm: f.bpm.clamp(crate::state::Transport::MIN_BPM, crate::state::Transport::MAX_BPM),
        target: chip,
        filter,
        filter_auto,
        loop_end_ticks,
        loop_start_ticks: f.loop_start.min(loop_end_ticks.saturating_sub(crate::state::PPQ)),
        loop_on: f.loop_on,
        mute,
        solo,
        master_db: match &f.master_db {
            Some(v) => v.db()?,
            None => 0.0,
        },
        rate: if PROJECT_RATES.contains(&f.rate) { f.rate } else { return Err(format!("Unsupported project sample rate {} Hz.", f.rate)) },
        bits: if BIT_DEPTHS.contains(&f.bits) { f.bits } else { return Err(format!("Unsupported project bit depth {}.", f.bits)) },
        side,
        load_report,
    };
    // DC5: the arrangement's runtime copy of the tempo (never saved).
    p.arrangement.bpm = p.bpm;
    if !v12 {
        mute_silenced(&mut p);
    }
    Ok(p)
}

/// The instrument table: version 3's `instruments` (lanes refer to ids), or
/// version 2's inline lane instruments, or raw channels (version 1).
fn instrument_table(f: &FileV1) -> Result<crate::instruments::InstrumentTable, String> {
    use crate::instruments::{Entry, InstrumentTable, MAX_INSTRUMENTS};
    if f.instruments.is_empty() {
        if let Some(l) = f.lanes.iter().position(|l| l.inst.is_some()) {
            return Err(format!("Lane {} refers to an instrument, but the file has none.", l + 1));
        }
        return Ok(InstrumentTable::from_lanes(
            f.lanes.iter().map(|l| l.instrument.as_ref().map_or(Ok(LaneInstrument::plain()), lane_inst_from_file)).collect::<Result<_, _>>()?,
        ));
    }
    if f.instruments.len() > MAX_INSTRUMENTS {
        return Err(format!("The file has {} instruments; the most is {MAX_INSTRUMENTS}.", f.instruments.len()));
    }
    let mut entries: Vec<Entry> = Vec::with_capacity(f.instruments.len());
    for i in &f.instruments {
        let id = i.id.ok_or("An instrument in the table has no id.")?;
        if id == 0 || id >= crate::state::MAX_ID || entries.iter().any(|e| e.id == id) {
            return Err(format!("Instrument id {id} is out of range or used twice."));
        }
        entries.push(Entry { id, inst: lane_inst_from_file(i)? });
    }
    let mut lanes = vec![0; LANES];
    for (lane, l) in f.lanes.iter().enumerate() {
        if l.instrument.is_some() {
            return Err(format!("Lane {} has an inline instrument next to an instrument table.", lane + 1));
        }
        let id = l.inst.ok_or_else(|| format!("Lane {} has no instrument.", lane + 1))?;
        if !entries.iter().any(|e| e.id == id) {
            return Err(format!("Lane {} uses instrument {id}, which isn't in the file.", lane + 1));
        }
        lanes[lane] = id;
    }
    let next_id = entries.iter().map(|e| e.id).max().unwrap_or(0) + 1;
    Ok(InstrumentTable { entries, lanes, next_id })
}

/// Version 1/2 → 3. Before version 3 a note's own volume *replaced* the
/// lane's Volume control (V); now the control is a channel volume that
/// scales it (out = note × macro × channel). For a lane that mixes notes with
/// and without their own volume under V < 15, the old sound is kept exactly:
/// notes without a volume get V as their own, and the control goes to 15
/// (which scales by exactly 1). The saw does the same with its Rate control
/// (42 = scale 1); a rate no note volume can express is approximated and
/// reported.
/// The sound a part with no voice type plays with in the editor: the type
/// whose controls the file gives it, exactly (each type's set is its own;
/// the triangle has none). A set that is none of them: the first type that
/// has every one of its controls, else the pulse (the loader then names the
/// control it doesn't know).
fn sound_of_controls(params: &BTreeMap<String, i32>) -> VoiceKind {
    let keys = |k: VoiceKind| ParamId::for_lane(k.lane()).iter().map(|p| param_key(*p)).collect::<Vec<_>>();
    let exact = VoiceKind::ALL.into_iter().find(|&k| {
        let ks = keys(k);
        ks.len() == params.len() && params.keys().all(|p| ks.contains(&p.as_str()))
    });
    exact.or_else(|| VoiceKind::ALL.into_iter().find(|&k| params.keys().all(|p| keys(k).contains(&p.as_str())))).unwrap_or(VoiceKind::Pulse)
}

pub fn migrate_v2(a: &mut Arrangement, params: &mut Params, report: &mut Vec<String>) {
    use chip::driver::saw_rate_for_volume;
    const VOLUME_LANES: [usize; 5] = [0, 1, 3, 5, 6];
    const SAW: usize = 7;
    let has: [bool; LANES] =
        std::array::from_fn(|lane| a.clips.iter().any(|c| c.lane == lane && c.notes.iter().any(|n| n.volume.is_some())));
    let has_volumes = |lane: usize| has[lane];
    let mut fill: Vec<(usize, u8)> = Vec::new();
    for lane in VOLUME_LANES {
        let v = params.get(lane, ParamId::Volume) as u8;
        if v != 15 && has_volumes(lane) {
            fill.push((lane, v));
            params.set(lane, ParamId::Volume, 15);
        }
    }
    let r = params.get(SAW, ParamId::Rate) as u8;
    if r != 42 && has_volumes(SAW) {
        let exact = (0..=15u8).find(|&v| saw_rate_for_volume(v) == r);
        let v = exact.unwrap_or_else(|| (0..=15u8).min_by_key(|&v| (saw_rate_for_volume(v) as i32 - r as i32).abs()).unwrap_or(15));
        if exact.is_none() {
            report.push(format!(
                "Saw: the Rate control ({r}) can't be kept exactly next to per-note volumes; notes without a volume now play at rate {}.",
                saw_rate_for_volume(v)
            ));
        }
        fill.push((SAW, v));
        params.set(SAW, ParamId::Rate, 42);
    }
    if fill.is_empty() {
        return;
    }
    let ids: Vec<u32> = a.clips.iter().filter(|c| fill.iter().any(|f| f.0 == c.lane)).map(|c| c.id).collect();
    for id in ids {
        let Some(c) = a.clip_mut(id) else { continue };
        let v = fill.iter().find(|f| f.0 == c.lane).map_or(15, |f| f.1);
        for n in &mut c.notes {
            n.volume.get_or_insert(v);
        }
    }
    report.push(format!(
        "Upgraded from an older version: {} lane(s) moved their volume into the notes, so the song sounds the same.",
        fill.len()
    ));
}

/// Writes atomically: a temporary file next to the target, then a rename,
/// so a crash mid-save never leaves a half-written project.
pub fn save(p: &Project, path: &Path) -> Result<(), String> {
    let text = to_string(p);
    // `song.cartwave.tmp` (or `song.chipdaw.tmp`): next to the target.
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or(EXTENSION);
    let tmp = path.with_extension(format!("{ext}.tmp"));
    std::fs::write(&tmp, text).map_err(|e| format!("Can't write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("Can't save {}: {e}", path.display()))
}

pub fn load(path: &Path) -> Result<Project, String> {
    load_with_version(path).map(|(p, _)| p)
}

/// `load`, and the format version the file was saved in (`asks_save_as`).
pub fn load_with_version(path: &Path) -> Result<(Project, u32), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("Can't open {}: {e}", path.display()))?;
    let p = from_str(&text)?;
    Ok((p, version_of(&text).unwrap_or(VERSION)))
}

/// The format version of project text (`None`: not a project).
pub fn version_of(text: &str) -> Option<u32> {
    serde_json::from_str::<Header>(text).ok()?.version
}

/// Adds `.cartwave` when the path has no extension.
pub fn with_extension(path: &str) -> PathBuf {
    let p = PathBuf::from(path.trim().trim_matches('"'));
    if p.extension().is_none() {
        p.with_extension(EXTENSION)
    } else {
        p
    }
}

// ───────────────────────────── Settings ─────────────────────────────

/// App preferences (not part of a project), in `settings.json` next to the
/// recovery file (UX.md §2). Unknown or missing fields fall back to defaults,
/// so an older or newer build never fails on it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Retired in the design pass (the display shows time and position at
    /// once); kept so older settings files read the same.
    pub clock_bars: bool,
    // ── Audio ──
    /// Output device name (`None`: follow the system default).
    pub audio_device: Option<String>,
    /// Requested buffer size in frames (`None`: the device's default).
    pub buffer_frames: Option<u32>,
    /// Output sample rate, Hz (44 100, 48 000 or 96 000).
    pub sample_rate: u32,
    // ── Display ──
    /// Frame-rate cap: 60 or 120 (0 = off, dev mode only).
    pub frame_cap: u32,
    // ── Editing ──
    /// Default arrangement grid: "Adaptive" (follows the zoom, F2), or a
    /// fixed "1/16", "1/4" or "Bar".
    pub arrangement_grid: String,
    /// The one-time move of an older file's "1/16" (the old default) to
    /// "Adaptive" is done (MS2, R20-D9). False in a file written before it
    /// (and in `default()`, so an old file reads as the defaults); set when
    /// a file is read or a first start begins, so a 1/16 picked after the
    /// move stays.
    pub grid_moved: bool,
    /// Default piano-roll grid: "1/4", "1/8", "1/16", "1/32" (or a triplet).
    pub piano_grid: String,
    /// The piano roll follows the playhead.
    pub follow_playhead: bool,
    // ── Files ──
    /// Autosave to the recovery file every this many seconds (0 = off).
    pub autosave_secs: u32,
    /// Keep the recovery file when the user quits with Don't Save.
    pub offer_recovery: bool,
    /// Open the most recent project at start.
    pub open_last: bool,
    // ── Warnings ──
    /// Ids of the warnings the user turned off with "Don't ask again".
    pub silenced: Vec<String>,
    // ── Not shown ──
    /// Open Recent, newest first (at most `MAX_RECENT`).
    pub recent: Vec<String>,
    pub browser_open: bool,
    /// The export dialog's last choices (E4), as `key:value` strings.
    pub export: Vec<String>,
    /// Interface scale in percent (Settings > Display; 100 = the OS scale).
    pub ui_scale: u32,
    /// The spectrum's style (its right-click menu): "bars", "leds", "line"
    /// or "dots".
    pub spectrum_style: String,
    /// The browser auditions a preset when it is selected (its Preview key).
    pub preview_on_select: bool,
    /// Settings ▸ Editing ▸ Track and Clip Colors (polish pass; the
    /// reference's Theme & Colors, Live 12 manual §2.3.2): new tracks get
    /// an automatic colour, or `default_track_colour` (#RRGGBB) when off.
    pub auto_track_colours: bool,
    pub default_track_colour: String,
    /// Automatic picks use fewer colours (the palette's middle row).
    pub reduced_auto_colours: bool,
    /// New clips: "track" (the track's colour) or "random".
    pub new_clip_colour: String,
    // ── Look & Feel (polish 2 §5) ──
    /// The track headers' width, logical px (380 … 600; dragging the boundary).
    pub header_width: f32,
    /// The browser's width, logical px (240 … 800; dragging its outer edge).
    pub browser_width: f32,
    /// Track headers on the right of the lanes (default: left).
    pub headers_right: bool,
    /// The colour strip by the clips (default: at the window's edge).
    pub strip_by_clips: bool,
    /// The browser on the right (default: left).
    pub browser_right: bool,
    /// View ▸ Show Overview (polish 2 §7; on by default).
    pub show_overview: bool,
    // ── The browser (Presets + Browser batch) ──
    /// The browser's collections: per collection (`collections::COLLECTIONS`),
    /// its items' keys ("preset:Bright Square Lead"…).
    pub collections: Vec<Vec<String>>,
    /// The sidebar entry shown ("Sounds", "Hardware", "Collection 0"…).
    pub browser_section: String,
    /// Batch 5: Lock Envelopes (the reference's Options menu; here in Edit):
    /// automation stays at its song position when clips move. Off by default
    /// (manual 26.9.2).
    pub lock_envelopes: bool,
    // ── The window (FX5, BASICS WN-07) ──
    /// The window's last size, logical px, the in-window menu bar included
    /// (`None`: the default size).
    pub window_size: Option<[u32; 2]>,
    /// The window's last place (`None`: where the system puts it).
    pub window_place: Option<WindowPlace>,
    /// The new-project screen's last choice (SN2, spec §1: remembered),
    /// `new_project::Choice`'s key; NES when empty or unknown.
    pub new_project: String,
}

/// Where the window was: its outer top-left corner in the system's own
/// (physical) px, and the system's display scale there, to turn it back into
/// the logical place a new window is given (FX5).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowPlace {
    pub x: i32,
    pub y: i32,
    pub scale: f64,
}

impl WindowPlace {
    /// The place in logical px (the system's scale only: the interface
    /// scale doesn't move windows).
    pub fn logical(&self) -> (i32, i32) {
        let k = if self.scale.is_finite() && self.scale > 0.0 { self.scale } else { 1.0 };
        ((self.x as f64 / k).round() as i32, (self.y as f64 / k).round() as i32)
    }
}

/// Whether a window at `window` (x, y, w, h; physical px) can be reached on
/// one of `screens` (the same): its title strip (the top 32 px) shows at
/// least 64 px wide on a screen, enough to grab and move it. A place saved
/// on a screen that is gone fails (FX5).
pub fn reachable(window: [i32; 4], screens: &[[i32; 4]]) -> bool {
    let [x, y, w, _] = window;
    screens.iter().any(|&[sx, sy, sw, sh]| {
        let across = (x + w).min(sx + sw) - x.max(sx);
        let down = (y + 32).min(sy + sh) - y.max(sy);
        across >= 64 && down > 0
    })
}

/// Open Recent keeps this many projects.
pub const MAX_RECENT: usize = 10;

impl Default for Settings {
    fn default() -> Self {
        Self {
            clock_bars: false,
            audio_device: None,
            buffer_frames: None,
            sample_rate: 48_000,
            frame_cap: 60,
            arrangement_grid: crate::snap::ADAPTIVE.into(),
            grid_moved: false,
            piano_grid: "1/16".into(),
            follow_playhead: true,
            autosave_secs: AUTOSAVE_INTERVAL.as_secs() as u32,
            offer_recovery: true,
            open_last: false,
            silenced: Vec::new(),
            recent: Vec::new(),
            browser_open: true,
            export: Vec::new(),
            ui_scale: 100,
            spectrum_style: "bars".into(),
            preview_on_select: true,
            auto_track_colours: true,
            default_track_colour: "#7F86E0".into(),
            reduced_auto_colours: false,
            new_clip_colour: "track".into(),
            header_width: HEADER_W_MIN,
            browser_width: crate::views::browser::BROWSER_W,
            headers_right: false,
            strip_by_clips: false,
            browser_right: false,
            show_overview: true,
            collections: Vec::new(),
            browser_section: "Sounds".into(),
            lock_envelopes: false,
            window_size: None,
            window_place: None,
            new_project: String::new(),
        }
    }
}

/// The track headers' width range (logical px, polish 2 §5).
pub const HEADER_W_MIN: f32 = 380.0;
pub const HEADER_W_MAX: f32 = 600.0;

/// The interface scales offered (percent).
pub const UI_SCALES: [u32; 6] = [75, 100, 125, 150, 175, 200];

impl Settings {
    /// The interface scale as a factor (an unknown value gives 1.0).
    pub fn ui_scale_factor(&self) -> f64 {
        if UI_SCALES.contains(&self.ui_scale) {
            self.ui_scale as f64 / 100.0
        } else {
            1.0
        }
    }

    /// The window's start size (logical px, the in-window menu bar
    /// included) and place (logical px), as `main` opens it (FX5, WN-07).
    /// `--size` (`cli`, the content's size; the bar is added) wins over the
    /// last size; then the last size; then `default` (plus the bar). Never
    /// under the minimum (`min`, plus the bar). The place is the last one.
    pub fn start_window(&self, cli: Option<(u32, u32)>, default: (u32, u32), min: (u32, u32), bar: u32) -> ((u32, u32), Option<(i32, i32)>) {
        let (w, h) = match (cli, self.window_size) {
            (Some((w, h)), _) => (w, h + bar),
            (None, Some([w, h])) => (w, h),
            (None, None) => (default.0, default.1 + bar),
        };
        ((w.max(min.0), h.max(min.1 + bar)), self.window_place.map(|p| p.logical()))
    }

    /// Puts `path` first in Open Recent (no duplicates, at most `MAX_RECENT`).
    pub fn add_recent(&mut self, path: &str) {
        self.recent.retain(|p| !same_path(p, path));
        self.recent.insert(0, path.to_string());
        self.recent.truncate(MAX_RECENT);
    }

    /// Drops entries whose file no longer exists; returns them.
    pub fn prune_recent(&mut self) -> Vec<String> {
        let (keep, gone): (Vec<String>, Vec<String>) = self.recent.drain(..).partition(|p| Path::new(p).is_file());
        self.recent = keep;
        gone
    }
}

/// Paths compare case-insensitively on Windows and macOS (their usual file
/// systems), exactly elsewhere.
fn same_path(a: &str, b: &str) -> bool {
    if cfg!(any(target_os = "windows", target_os = "macos")) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

/// Whether this is the app's first start: no settings file yet in the data
/// folder (SN2: the new-project screen opens). Read before anything writes it.
pub fn first_start() -> bool {
    data_dir().is_some_and(|d| !d.join("settings.json").exists())
}

pub fn load_settings() -> Settings {
    data_dir()
        .and_then(|d| std::fs::read_to_string(d.join("settings.json")).ok())
        .and_then(|t| settings_from_str(&t))
        .unwrap_or_else(|| Settings { grid_moved: true, ..Settings::default() })
}

/// A settings file's text, read: a file written before the arrangement grid
/// could follow the zoom that holds "1/16" (the old default, nobody's
/// choice there) gets "Adaptive", once (MS2, R20-D9).
pub fn settings_from_str(text: &str) -> Option<Settings> {
    let mut s: Settings = serde_json::from_str(text).ok()?;
    if !s.grid_moved {
        if s.arrangement_grid == "1/16" {
            s.arrangement_grid = crate::snap::ADAPTIVE.into();
        }
        s.grid_moved = true;
    }
    Some(s)
}

pub fn save_settings(s: &Settings) {
    if let Some(d) = data_dir() {
        let _ = std::fs::create_dir_all(&d);
        if let Ok(t) = serde_json::to_string_pretty(s) {
            let tmp = d.join("settings.json.tmp");
            if std::fs::write(&tmp, t).is_ok() {
                let _ = std::fs::rename(&tmp, d.join("settings.json"));
            }
        }
    }
}

// ───────────────────────────── Recovery ─────────────────────────────

/// Where settings, presets, the recovery file and the session marker live:
/// `CARTWAVE_DATA_DIR`, else `%APPDATA%\Cartwave` (Windows),
/// `~/Library/Application Support/Cartwave` (macOS), `$XDG_DATA_HOME/cartwave`
/// or `~/.local/share/cartwave`.
pub fn data_dir() -> Option<PathBuf> {
    if let Some(d) = engine::env::var_os("CARTWAVE_DATA_DIR") {
        return Some(PathBuf::from(d));
    }
    platform_data_dir("Cartwave", "cartwave")
}

/// The app-data folder before the rename (`%APPDATA%\ChipDAW`, ...).
pub fn legacy_data_dir() -> Option<PathBuf> {
    platform_data_dir("ChipDAW", "chipdaw")
}

fn platform_data_dir(name: &str, unix_name: &str) -> Option<PathBuf> {
    let env = |k| std::env::var_os(k).map(PathBuf::from);
    if cfg!(target_os = "windows") {
        env("APPDATA").map(|d| d.join(name))
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|d| d.join("Library/Application Support").join(name))
    } else {
        env("XDG_DATA_HOME")
            .map(|d| d.join(unix_name))
            .or_else(|| env("HOME").map(|d| d.join(".local/share").join(unix_name)))
    }
}

// ───────────────────────── The app-data move ─────────────────────────
//
// RENAME.md: on the first launch after the rename, the old app-data folder is
// copied to the new one (only if the new one doesn't exist yet). The old
// folder stays as a backup until a later launch has succeeded: the launch
// that moved it marks the move "launched" once it is up, and the next launch
// to come up removes the old folder.

/// The marker in the new folder while the old one is kept as a backup. Its
/// first line is the old folder; the second the state (`pending`, `launched`).
pub const MIGRATION_MARKER: &str = "migrated-from-chipdaw.txt";

/// What [`migrate_data_dir`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DataMove {
    /// Nothing to move (no old folder, the new one exists, or an explicit
    /// `CARTWAVE_DATA_DIR`).
    Nothing,
    /// The old folder was copied to the new one; the old one is kept.
    Moved,
    /// The copy failed: the new folder was not created, the old one is
    /// untouched. The message is for the log.
    Failed(String),
}

/// Call once at start, before anything reads the data folder.
pub fn migrate_data_dir() -> DataMove {
    if engine::env::var_os("CARTWAVE_DATA_DIR").is_some() {
        return DataMove::Nothing;
    }
    match (legacy_data_dir(), data_dir()) {
        (Some(old), Some(new)) => migrate_dir(&old, &new),
        _ => DataMove::Nothing,
    }
}

/// Copies `old` to `new` when `new` doesn't exist and `old` does (through a
/// staging folder, so a half-finished copy never looks like a real folder),
/// renames a `recovery.chipdaw` to the new recovery name, and leaves the
/// marker.
pub fn migrate_dir(old: &Path, new: &Path) -> DataMove {
    if new.exists() || !old.is_dir() {
        return DataMove::Nothing;
    }
    let staging = new.with_file_name(format!(
        "{}.moving",
        new.file_name().and_then(|n| n.to_str()).unwrap_or("data")
    ));
    let _ = std::fs::remove_dir_all(&staging);
    let result = copy_dir(old, &staging)
        .and_then(|()| {
            let rec_old = staging.join(format!("recovery.{LEGACY_EXTENSION}"));
            let rec_new = staging.join(format!("recovery.{EXTENSION}"));
            if rec_old.exists() && !rec_new.exists() {
                std::fs::rename(&rec_old, &rec_new)?;
            }
            std::fs::write(staging.join(MIGRATION_MARKER), format!("{}\npending\n", old.display()))
        })
        .and_then(|()| std::fs::rename(&staging, new));
    match result {
        Ok(()) => DataMove::Moved,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&staging);
            DataMove::Failed(format!("Can't move {} to {}: {e}", old.display(), new.display()))
        }
    }
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

/// Call once the app is up (settings read, the window built). The launch
/// that moved the folder marks the move "launched"; the next launch to come
/// up removes the old folder and the marker. Returns the removed folder.
pub fn confirm_data_migration() -> Option<PathBuf> {
    confirm_dir(&data_dir()?)
}

/// [`confirm_data_migration`] for a given new folder.
pub fn confirm_dir(new: &Path) -> Option<PathBuf> {
    let marker = new.join(MIGRATION_MARKER);
    let text = std::fs::read_to_string(&marker).ok()?;
    let mut lines = text.lines();
    let old = PathBuf::from(lines.next()?.trim());
    match lines.next().map(str::trim) {
        Some("pending") => {
            let _ = std::fs::write(&marker, format!("{}\nlaunched\n", old.display()));
            None
        }
        Some("launched") => {
            // Never remove the folder in use (a marker copied by hand).
            if old.as_os_str().is_empty() || old == new {
                let _ = std::fs::remove_file(&marker);
                return None;
            }
            let _ = std::fs::remove_dir_all(&old);
            let _ = std::fs::remove_file(&marker);
            Some(old)
        }
        _ => None,
    }
}

/// Crash recovery (BA22). While there is unsaved work, the app autosaves it to
/// `recovery.cartwave` in the data folder (never beside the user's file), at
/// the autosave interval and at once after a structural change. A small note
/// beside it, `recovery.txt`, says whether that work was still unsaved and
/// which file it came from: the project file itself is written by the usual
/// save code and its format doesn't change. A session marker (`session.lock`)
/// exists while the app runs and is removed on a clean quit, with the
/// recovery file; finding the marker at start means the last session didn't
/// close cleanly.
pub struct Recovery {
    dir: PathBuf,
}

pub const AUTOSAVE_INTERVAL: std::time::Duration = std::time::Duration::from_secs(120);

/// The session marker's content after an unsaved quit (else the process id).
const UNSAVED_QUIT: &str = "unsaved-quit";

/// The note's first line while the recovery file holds unsaved work.
const NOTE_UNSAVED: &str = "unsaved";
/// The note's first line once the work was saved (nothing to offer).
const NOTE_SAVED: &str = "saved";

/// What the app does with the recovery file as its window closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnClose {
    /// The restore offer is still open: keep the copy and offer it again
    /// next time, for the same reason ([`Recovery::keep_offer`]).
    KeepOffer(LastSession),
    /// Don't Save with "Offer recovery after an unsaved quit" on: keep the
    /// unsaved work to offer ([`Recovery::end_session_unsaved`]).
    KeepUnsaved,
    /// A clean quit: the copy, its note and the marker go.
    Clean,
}

/// The keep-until-chosen rule (BA22, Run 16): an offer nobody answered is
/// never removed by a quit; only Restore (then a save), Don't Restore or a
/// later save end it.
pub fn on_close(pending: Option<LastSession>, discarded: bool, offer_recovery: bool) -> OnClose {
    match pending {
        Some(why) => OnClose::KeepOffer(why),
        None if discarded && offer_recovery => OnClose::KeepUnsaved,
        None => OnClose::Clean,
    }
}

/// Whose the data folder's recovery is ([`Recovery::claim`]).
#[derive(Debug)]
pub enum Claim {
    /// This session's: no other Cartwave runs on this folder. The lock
    /// (`None` where the file system has none) is held until it drops.
    Ours(Option<SessionLock>),
    /// Another Cartwave is running on this folder: its marker is a live
    /// session, not a crash.
    InUse,
}

/// The OS lock a running session holds ([`Recovery::claim`]); released when
/// dropped or when the process ends, however it ends.
#[derive(Debug)]
pub struct SessionLock {
    _file: std::fs::File,
}

/// Why the recovery file is offered at start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LastSession {
    Crashed,
    UnsavedQuit,
}

impl Recovery {
    pub fn new() -> Option<Self> {
        let dir = data_dir()?;
        Self::in_dir(dir)
    }

    /// The recovery in a given folder (created if needed).
    pub fn in_dir(dir: PathBuf) -> Option<Self> {
        std::fs::create_dir_all(&dir).ok()?;
        let r = Self { dir };
        r.adopt_legacy_file();
        Some(r)
    }

    pub fn file(&self) -> PathBuf {
        self.dir.join(format!("recovery.{EXTENSION}"))
    }

    /// The note beside the recovery file: `unsaved` or `saved`, then the
    /// project's own file (empty for a song never saved).
    pub fn note_file(&self) -> PathBuf {
        self.dir.join("recovery.txt")
    }

    /// Where a declined recovery is kept (the last one only), so the work
    /// isn't lost to a wrong click: it opens like any project.
    pub fn declined_file(&self) -> PathBuf {
        self.dir.join(format!("recovery-declined.{EXTENSION}"))
    }

    /// A recovery file a pre-rename build left in this folder (an explicit
    /// `CARTWAVE_DATA_DIR` that build used too) takes the new name.
    fn adopt_legacy_file(&self) {
        let old = self.dir.join(format!("recovery.{LEGACY_EXTENSION}"));
        if old.exists() && !self.file().exists() {
            let _ = std::fs::rename(old, self.file());
        }
    }

    fn marker(&self) -> PathBuf {
        self.dir.join("session.lock")
    }

    /// The file a running Cartwave holds an OS lock on for its whole life
    /// (FX5). The lock goes with the process however it ends, a crash
    /// included, so a held lock means a live Cartwave and a free one a marker
    /// left by a session that has ended.
    fn running_file(&self) -> PathBuf {
        self.dir.join("session.running")
    }

    /// Call at start, before [`Self::start_session`]: whether this folder's
    /// recovery is this session's, or another Cartwave's that is still
    /// running (its marker is then not a crash, and its copy not ours to
    /// offer, replace or remove). Keep the returned lock for the session.
    pub fn claim(&self) -> Claim {
        let Ok(f) = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(self.running_file()) else {
            // No lock to be had (a read-only folder): as before the lock existed.
            return Claim::Ours(None);
        };
        match f.try_lock() {
            Ok(()) => Claim::Ours(Some(SessionLock { _file: f })),
            Err(std::fs::TryLockError::WouldBlock) => Claim::InUse,
            Err(std::fs::TryLockError::Error(_)) => Claim::Ours(None),
        }
    }

    /// Whether the note says the recovery file's work was saved since (no
    /// note: a file from before the note existed, offered as it was).
    fn noted_saved(&self) -> bool {
        std::fs::read_to_string(self.note_file()).is_ok_and(|t| t.lines().next().map(str::trim) == Some(NOTE_SAVED))
    }

    /// Call at start: whether the previous session left unsaved work to
    /// offer (it crashed, or quit with Don't Save while "Offer recovery after
    /// an unsaved quit" was on), then marks this session as running.
    pub fn start_session(&self) -> Option<LastSession> {
        let marker = std::fs::read_to_string(self.marker()).ok();
        let offer = match marker {
            Some(m) if self.file().exists() && !self.noted_saved() => Some(if m.trim() == UNSAVED_QUIT { LastSession::UnsavedQuit } else { LastSession::Crashed }),
            _ => None,
        };
        let _ = std::fs::write(self.marker(), std::process::id().to_string());
        offer
    }

    /// The project's own file the recovered work came from (`None`: a song
    /// never saved, or no note).
    pub fn origin(&self) -> Option<PathBuf> {
        let t = std::fs::read_to_string(self.note_file()).ok()?;
        let path = t.lines().nth(1)?.trim_end_matches(['\r', '\n']);
        (!path.is_empty()).then(|| PathBuf::from(path))
    }

    /// Writes the note: whether the recovery file's work is unsaved, and the
    /// project's own file ("" for none).
    pub fn note(&self, unsaved: bool, origin: &str) {
        let state = if unsaved { NOTE_UNSAVED } else { NOTE_SAVED };
        let _ = std::fs::write(self.note_file(), format!("{state}\n{origin}\n"));
    }

    /// Quit with Don't Save, recovery offered: save the unsaved work to the
    /// recovery file and leave a marker that says so.
    pub fn end_session_unsaved(&self, p: &Project, origin: &str) {
        if self.autosave(p).is_ok() {
            self.note(true, origin);
            let _ = std::fs::write(self.marker(), UNSAVED_QUIT);
        } else {
            let _ = std::fs::remove_file(self.marker());
        }
    }

    pub fn autosave(&self, p: &Project) -> Result<(), String> {
        save(p, &self.file())
    }

    /// The person said Don't Restore: the work moves aside to
    /// [`Self::declined_file`] (replacing an older one), and nothing is
    /// offered again.
    pub fn decline(&self) {
        if self.file().exists() {
            let _ = std::fs::remove_file(self.declined_file());
            let _ = std::fs::rename(self.file(), self.declined_file());
        }
        let _ = std::fs::remove_file(self.note_file());
    }

    /// The app closes while the restore offer is still open, unanswered
    /// (BA22, Run 16): the recovery file and its note stay as they are, and
    /// the marker says why it was offered, so the next start offers the same
    /// work again for the same reason. The copy is kept until the person
    /// chooses: Restore, Don't Restore, or a later save.
    pub fn keep_offer(&self, why: LastSession) {
        let mark = match why {
            LastSession::UnsavedQuit => UNSAVED_QUIT.to_string(),
            LastSession::Crashed => std::process::id().to_string(),
        };
        let _ = std::fs::write(self.marker(), mark);
    }

    /// The session is over (the window closes, after [`Self::end_session`]
    /// or the like): the running file goes, then the lock. Removed while
    /// still locked, so a Cartwave starting meanwhile never takes a lock on
    /// a file that is about to go.
    pub fn release(&self, lock: SessionLock) {
        let _ = std::fs::remove_file(self.running_file());
        drop(lock);
    }

    /// Clean quit: the recovery file, its note and the marker go.
    pub fn end_session(&self) {
        let _ = std::fs::remove_file(self.file());
        let _ = std::fs::remove_file(self.note_file());
        let _ = std::fs::remove_file(self.marker());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock;

    fn sample_project() -> Project {
        let mut a = mock::demo_arrangement();
        // Some per-note volumes, a muted and a soloed lane, odd parameters.
        let id = a.clips[0].id;
        let c = a.clip_mut(id).unwrap();
        c.notes[0].volume = Some(7);
        c.notes[1].volume = Some(0);
        let mut params = Params::default();
        params.set(0, ParamId::Duty, 1);
        params.set(3, ParamId::NoisePeriod, 5);
        params.set(7, ParamId::Rate, 50);
        for (i, l) in a.lanes.iter_mut().enumerate() {
            l.params = params.values[i];
        }
        let (mut mute, mut solo) = (TrackSet::default(), TrackSet::default());
        mute.set(a.lanes[2].id, true);
        solo.set(a.lanes[7].id, true);
        Project {
            arrangement: a,
            bpm: 133.5,
            target: Target::Nes2A03,
            filter: FilterMode::NesWith440,
            filter_auto: false,
            loop_end_ticks: 16 * crate::state::TICKS_PER_BAR,
            loop_start_ticks: 4 * crate::state::TICKS_PER_BAR,
            loop_on: true,
            mute,
            solo,
            master_db: -2.5,
            rate: 44_100,
            bits: 16,
            side: crate::parts::Side::default(),
            load_report: Vec::new(),
        }
    }

    /// The parts of a project that are saved (view, selection: not).
    type SavedParts = (Vec<Arc<Clip>>, u32, f32, Target, FilterMode, bool, (u32, u32, bool), TrackSet, TrackSet, Vec<crate::state::Lane>, f32, (u32, u16));

    fn saved_parts(p: &Project) -> SavedParts {
        (
            p.arrangement.clips.clone(),
            p.arrangement.next_id,
            p.bpm,
            p.target,
            p.filter,
            p.filter_auto,
            (p.loop_end_ticks, p.loop_start_ticks, p.loop_on),
            p.mute.clone(),
            p.solo.clone(),
            p.arrangement.lanes.clone(),
            p.master_db,
            (p.rate, p.bits),
        )
    }

    #[test]
    fn save_load_round_trip() {
        let p = sample_project();
        let text = to_string(&p);
        let q = from_str(&text).expect("loads");
        assert_eq!(saved_parts(&p), saved_parts(&q));
        // And through the file system (atomic save).
        // Both extensions: `.cartwave` (new) and `.chipdaw` (opens forever,
        // Save keeps it), byte for byte the same text.
        let dir = std::env::temp_dir().join(format!("cartwave-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for ext in EXTENSIONS {
            let path = dir.join(format!("round.{ext}"));
            save(&p, &path).unwrap();
            assert_eq!(saved_parts(&load(&path).unwrap()), saved_parts(&p), ".{ext}");
            assert!(!path.with_extension(format!("{ext}.tmp")).exists());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), to_string(&p));
        }
        let _ = std::fs::remove_dir_all(dir);
        // Empty project too.
        let e = Project::new_empty();
        assert_eq!(saved_parts(&from_str(&to_string(&e)).unwrap()), saved_parts(&e));
    }

    #[test]
    fn the_file_is_readable_json_with_one_note_per_line() {
        let text = to_string(&sample_project());
        assert!(text.starts_with(&format!("{{\n  \"format\": \"chipdaw\",\n  \"version\": {VERSION},")));
        assert!(text.contains("{ \"id\": 1, \"start\": 0,"), "{}", &text[..2000]);
        assert!(text.contains("\"volume\": 7 }"));
        assert!(!text.contains("\"fx\""), "empty effects are not written");
        let v: serde_json::Value = serde_json::from_str(&text).expect("still valid JSON");
        assert_eq!(v["tracks"][2]["params"], serde_json::json!({}), "triangle has no controls");
        assert_eq!(v["tracks"][0]["channel"], "2a03_p1");
        assert_eq!(v["target"], "nes");
        assert!(v.get("profile").is_none() && v["tracks"][0].get("lock").is_none(), "format 12 has only its own names");
    }

    #[test]
    fn newer_version_fails_with_a_clear_message() {
        let text = to_string(&sample_project()).replacen(&format!("\"version\": {VERSION},"), &format!("\"version\": {},", NEWEST + 1), 1);
        let err = from_str(&text).unwrap_err();
        assert!(err.contains("newer Cartwave") && err.contains(&format!("version {}", NEWEST + 1)), "{err}");
        // A future file with effects on a note is refused by version first;
        // and even with version 1, unknown note fields are rejected.
        let fx = to_string(&sample_project()).replacen("\"volume\": 7 }", "\"volume\": 7, \"fx\": { \"arp\": [0, 4, 7] } }", 1);
        let err = from_str(&fx).unwrap_err();
        assert!(err.contains("damaged") && err.contains("arp"), "{err}");
        assert!(from_str("{\"hello\": 1}").unwrap_err().contains("Not a Cartwave project"));
        assert!(from_str("not json").unwrap_err().contains("Not a Cartwave project"));
    }

    #[test]
    fn instruments_round_trip_and_v1_files_load_raw() {
        let mut p = sample_project();
        let mut cello = LaneInstrument::named("Cello");
        cello.inst.vibrato.depth = 33;
        cello.edited = true;
        p.arrangement.instruments.set_lane(0, cello);
        p.arrangement.instruments.set_lane(3, LaneInstrument::named("Tight Kit"));
        // A clip with its own instrument, shared by two clips.
        let flute = p.arrangement.instruments.add(LaneInstrument::named("Flute")).unwrap();
        let ids: Vec<u32> = p.arrangement.clips.iter().take(2).map(|c| c.id).collect();
        for id in ids {
            p.arrangement.clip_mut(id).unwrap().instrument = Some(flute);
        }
        let clips = p.arrangement.clips.clone();
        p.arrangement.instruments.prune(&clips);
        let text = to_string(&p);
        assert!(text.contains("\"volume\": \"4 6 8 9 10 11 12 12 / 11 9 7 5 3 2 1 0\""), "{text}");
        assert!(text.contains(&format!("\"instrument\": {flute},")), "clip refs are written");
        let back = from_str(&text).unwrap();
        assert_eq!(back.arrangement.instruments, p.arrangement.instruments);
        assert_eq!(back.arrangement.clips.iter().filter(|c| c.instrument == Some(flute)).count(), 2);
        // Broken references are clear errors.
        let bad = text.replacen(&format!("\"instrument\": {flute},"), "\"instrument\": 777,", 1);
        assert!(from_str(&bad).unwrap_err().contains("instrument 777"));
        // A version 1 file (no instruments) plays the raw channels, as it did.
        let v1 = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs/scale_test.chipdaw")).unwrap();
        assert!(v1.contains("\"version\": 1"));
        let old = from_str(&v1).unwrap();
        assert!(old.arrangement.instruments.lane_instruments().iter().all(|i| *i == LaneInstrument::plain()));
    }

    #[test]
    fn hand_edited_overlaps_are_kept_and_marked_on_load() {
        // A channel track (the legacy layout's Pulse 1): overlapping notes
        // are kept whole and the checker marks them (T88, the owner
        // 2026-12-05: Cartwave never drops notes on reopen). The other
        // repairs stay: duplicate ids, volumes past the maximum.
        let mut legacy = Project::new_empty();
        legacy.arrangement = Arrangement::empty();
        legacy.target = Target::FamicomVrc6;
        let mut text = to_string(&legacy);
        text = text.replacen(
            "\"clips\": []",
            "\"clips\": [ { \"id\": 4, \"lane\": 0, \"start\": 0, \"len\": 3840, \"name\": \"x\", \"notes\": [\
             { \"id\": 1, \"start\": 0, \"len\": 960, \"pitch\": 60 }, { \"id\": 1, \"start\": 480, \"len\": 960, \"pitch\": 62, \"volume\": 40 } ] } ]",
            1,
        );
        let p = from_str(&text).expect("loads");
        let c = &p.arrangement.clips[0];
        assert!(p.arrangement.lanes[0].locked(), "a channel track");
        let kept: Vec<_> = c.notes.iter().map(|n| (n.start, n.len, n.pitch)).collect();
        assert_eq!(kept, vec![(0, 960, 60), (480, 960, 62)], "both notes, whole");
        let k = crate::checker::adapter::check_project(&p.arrangement, p.target, p.master_db, false);
        let n01: Vec<_> = k.report.marks().filter(|f| f.rule == crate::checker::Rule::N01).collect();
        assert!(!n01.is_empty(), "the overlap is marked: {:?}", k.report.findings);
        assert_ne!(c.notes[0].id, c.notes[1].id, "duplicate ids renumbered");
        assert_eq!(c.notes[1].volume, Some(15));
        assert_eq!(p.arrangement.next_id, 5);
        // A studio track keeps a chord; one pitch never overlaps itself.
        let mut text = to_string(&Project::new_empty());
        text = text.replacen(
            "\"clips\": []",
            "\"clips\": [ { \"id\": 4, \"lane\": 0, \"start\": 0, \"len\": 3840, \"name\": \"x\", \"notes\": [\
             { \"id\": 1, \"start\": 0, \"len\": 960, \"pitch\": 60 }, { \"id\": 2, \"start\": 0, \"len\": 960, \"pitch\": 64 },\
             { \"id\": 3, \"start\": 480, \"len\": 960, \"pitch\": 60 } ] } ]",
            1,
        );
        let p = from_str(&text).expect("loads");
        let n = &p.arrangement.clips[0].notes;
        assert_eq!(n.len(), 3);
        assert!(n.iter().any(|x| x.pitch == 64 && x.start == 0 && x.len == 960), "the chord's other note stays: {n:?}");
        let c60: Vec<_> = n.iter().filter(|x| x.pitch == 60).map(|x| (x.start, x.len)).collect();
        assert_eq!(c60, vec![(0, 480), (480, 960)], "the same pitch is cut where it restarts");
    }

    /// T88: a chord written on a channel track (as the piano roll writes
    /// it), saved and reopened, keeps every note; the checker marks it as
    /// before, and its Fit (the last note wins) clears the mark. NES Pulse 1
    /// and the VRC6 saw.
    #[test]
    fn a_chord_on_a_channel_track_is_kept_on_reopen_and_marked() {
        use crate::checker::adapter::check_project;
        use crate::checker::panel::{apply_fit, fit_plan};
        use crate::checker::Rule;
        for (target, lane) in [(Target::Nes2A03, 0), (Target::FamicomVrc6, 7)] {
            let mut p = Project::new_empty();
            p.arrangement = Arrangement::empty();
            p.target = target;
            assert!(p.arrangement.lanes[lane].locked(), "{target:?}: track {lane} is a channel track");
            let id = p.arrangement.add_clip(lane, 0, 1920);
            {
                let _rule = notes::rule_scope(true);
                let c = p.arrangement.clip_mut(id).unwrap();
                let mut next = c.next_note_id;
                notes::add(&mut c.notes, &mut next, 0, 480, 48);
                notes::add(&mut c.notes, &mut next, 0, 480, 55);
                notes::add(&mut c.notes, &mut next, 480, 480, 52);
                c.next_note_id = next;
            }
            let n01 = |a: &Arrangement| check_project(a, target, 0.0, false).report.marks().filter(|f| f.rule == Rule::N01).count();
            let before = n01(&p.arrangement);
            assert!(before > 0, "{target:?}: the chord is marked before saving");
            let written = p.arrangement.clip(id).unwrap().notes.clone();
            let mut q = from_str(&to_string(&p)).expect("reopens");
            let c = q.arrangement.clip(id).unwrap();
            assert_eq!(c.notes, written, "{target:?}: every note is there after reopening");
            assert_eq!(n01(&q.arrangement), before, "{target:?}: marked as before");
            let k = check_project(&q.arrangement, target, 0.0, false);
            let plan = fit_plan(&k, None);
            assert!(apply_fit(&mut q.arrangement, &plan) > 0, "{target:?}: the Fit applies");
            assert_eq!(n01(&q.arrangement), 0, "{target:?}: the Fit clears the mark");
        }
    }

    #[test]
    fn extensions() {
        assert_eq!(with_extension("C:/songs/a"), PathBuf::from("C:/songs/a.cartwave"));
        assert_eq!(with_extension("C:/songs/a.chipdaw"), PathBuf::from("C:/songs/a.chipdaw"));
        assert!(is_project_extension("cartwave") && is_project_extension("CHIPDAW"));
        assert!(!is_project_extension("mid"));
    }

    /// RENAME.md: the old app-data folder moves to the new one on the first
    /// launch, and stays as a backup until the next launch has come up.
    #[test]
    fn app_data_folder_moves_and_old_one_is_kept_until_next_launch() {
        let root = std::env::temp_dir().join(format!("cartwave-move-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (old, new) = (root.join("ChipDAW"), root.join("Cartwave"));
        // No old folder: nothing happens.
        assert_eq!(migrate_dir(&old, &new), DataMove::Nothing);
        assert!(!new.exists());
        // An old folder with settings, presets, a recovery file and a subfolder.
        std::fs::create_dir_all(old.join("sub")).unwrap();
        let mut st = Settings::default();
        st.add_recent("C:/songs/old.chipdaw");
        std::fs::write(old.join("settings.json"), serde_json::to_string_pretty(&st).unwrap()).unwrap();
        std::fs::write(old.join("user_presets.json"), "[]").unwrap();
        std::fs::write(old.join("recovery.chipdaw"), to_string(&sample_project())).unwrap();
        std::fs::write(old.join("session.lock"), "1234").unwrap();
        std::fs::write(old.join("sub").join("x.bin"), [1u8, 2, 3]).unwrap();
        // Launch 1: copied, old kept.
        assert_eq!(migrate_dir(&old, &new), DataMove::Moved);
        assert!(old.join("settings.json").exists(), "the old folder is the backup");
        assert!(!root.join("Cartwave.moving").exists(), "no staging folder left");
        let read: Settings = serde_json::from_str(&std::fs::read_to_string(new.join("settings.json")).unwrap()).unwrap();
        assert_eq!(read.recent, vec!["C:/songs/old.chipdaw".to_string()]);
        assert_eq!(std::fs::read(new.join("sub").join("x.bin")).unwrap(), vec![1u8, 2, 3]);
        assert_eq!(std::fs::read_to_string(new.join("user_presets.json")).unwrap(), "[]");
        // The recovery file takes the new name and still offers itself.
        assert!(!new.join("recovery.chipdaw").exists());
        let rec = Recovery { dir: new.clone() };
        assert_eq!(rec.file(), new.join("recovery.cartwave"));
        assert_eq!(saved_parts(&load(&rec.file()).unwrap()), saved_parts(&sample_project()));
        assert_eq!(rec.start_session(), Some(LastSession::Crashed), "the old session's marker came along");
        // A second start before launch 1 came up moves nothing again.
        assert_eq!(migrate_dir(&old, &new), DataMove::Nothing);
        // Launch 1 comes up: the old folder stays.
        assert_eq!(confirm_dir(&new), None);
        assert!(old.exists());
        // Launch 2 comes up: the backup goes, and so does the marker.
        assert_eq!(confirm_dir(&new), Some(old.clone()));
        assert!(!old.exists() && !new.join(MIGRATION_MARKER).exists());
        assert!(new.join("settings.json").exists());
        // Later launches: nothing to do.
        assert_eq!(confirm_dir(&new), None);
        assert_eq!(migrate_dir(&old, &new), DataMove::Nothing);
        // The new folder exists already: an old folder found later is left alone.
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("settings.json"), "{}").unwrap();
        assert_eq!(migrate_dir(&old, &new), DataMove::Nothing);
        assert!(old.join("settings.json").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn recovery_takes_a_legacy_file_in_its_folder() {
        let dir = std::env::temp_dir().join(format!("cartwave-legacy-rec-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("recovery.chipdaw"), to_string(&sample_project())).unwrap();
        let r = Recovery { dir: dir.clone() };
        r.adopt_legacy_file();
        assert!(r.file().exists() && !dir.join("recovery.chipdaw").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn recovery_marks_unclean_sessions() {
        let dir = std::env::temp_dir().join(format!("cartwave-rec-{}", std::process::id()));
        let r = Recovery { dir: dir.clone() };
        std::fs::create_dir_all(&dir).unwrap();
        assert!(r.start_session().is_none(), "first run");
        r.autosave(&Project::new_empty()).unwrap();
        // Simulated crash: the marker is still there.
        assert_eq!(r.start_session(), Some(LastSession::Crashed));
        r.end_session();
        assert!(r.start_session().is_none(), "clean quit");
        // Quit with Don't Save, recovery offered: offered next time, as such.
        r.end_session_unsaved(&Project::new_empty(), "");
        assert_eq!(r.start_session(), Some(LastSession::UnsavedQuit));
        r.end_session();
        assert!(r.start_session().is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_clean_quit_removes_the_recovery_file_and_its_note() {
        let dir = std::env::temp_dir().join(format!("cartwave-rec-clean-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let r = Recovery::in_dir(dir.clone()).unwrap();
        assert!(r.start_session().is_none());
        r.autosave(&sample_project()).unwrap();
        r.note(true, "");
        r.end_session();
        assert!(!r.file().exists() && !r.note_file().exists(), "nothing left in the data folder");
        assert!(r.start_session().is_none(), "nothing offered after a clean quit");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn work_saved_since_the_autosave_is_not_offered() {
        let dir = std::env::temp_dir().join(format!("cartwave-rec-saved-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let r = Recovery::in_dir(dir.clone()).unwrap();
        r.start_session();
        r.autosave(&sample_project()).unwrap();
        r.note(true, "");
        // Saved, then a crash: the recovery file only repeats the saved file.
        r.note(false, "");
        assert!(r.start_session().is_none(), "saved work: no offer");
        // Unsaved again, then a crash: offered.
        r.note(true, "");
        assert_eq!(r.start_session(), Some(LastSession::Crashed));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_note_keeps_the_project_file_the_work_came_from() {
        let dir = std::env::temp_dir().join(format!("cartwave-rec-origin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let r = Recovery::in_dir(dir.clone()).unwrap();
        assert_eq!(r.origin(), None, "no note");
        let song = dir.join("My Song (2).cartwave");
        r.note(true, &song.to_string_lossy());
        assert_eq!(r.origin(), Some(song));
        r.note(true, "");
        assert_eq!(r.origin(), None, "a song never saved has no file");
        // The project file itself is the usual save: it loads as any project.
        r.autosave(&sample_project()).unwrap();
        assert_eq!(to_string(&load(&r.file()).unwrap()), to_string(&sample_project()));
        let _ = std::fs::remove_dir_all(dir);
    }

    fn bytes(p: &Path) -> Vec<u8> {
        std::fs::read(p).unwrap()
    }

    #[test]
    fn a_crash_while_the_offer_is_open_offers_the_same_copy_again() {
        let dir = std::env::temp_dir().join(format!("cartwave-rec-open-crash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let r = Recovery::in_dir(dir.clone()).unwrap();
        r.start_session();
        r.autosave(&sample_project()).unwrap();
        r.note(true, "song.cartwave");
        let (copy, note) = (bytes(&r.file()), bytes(&r.note_file()));
        assert_eq!(r.start_session(), Some(LastSession::Crashed));
        // The offer is open and this session is killed: nothing touched the copy.
        assert_eq!(r.start_session(), Some(LastSession::Crashed), "offered again");
        assert_eq!(r.start_session(), Some(LastSession::Crashed), "and again");
        assert_eq!((bytes(&r.file()), bytes(&r.note_file())), (copy, note), "the same copy, the same note");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_quit_while_the_offer_is_open_keeps_it_for_the_same_reason() {
        let dir = std::env::temp_dir().join(format!("cartwave-rec-open-quit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let r = Recovery::in_dir(dir.clone()).unwrap();
        r.start_session();
        r.end_session_unsaved(&sample_project(), "");
        let copy = bytes(&r.file());
        for why in [LastSession::UnsavedQuit, LastSession::Crashed, LastSession::UnsavedQuit] {
            let offered = r.start_session().expect("offered");
            // The window closes with the offer unanswered, however it was asked
            // (Don't Save or not, recovery after an unsaved quit on or off).
            for (discarded, offer_recovery) in [(false, false), (true, true), (true, false)] {
                assert_eq!(on_close(Some(offered), discarded, offer_recovery), OnClose::KeepOffer(offered));
            }
            r.keep_offer(why);
            assert_eq!(r.start_session(), Some(why), "offered again, for the same reason");
            r.keep_offer(why);
            assert_eq!(bytes(&r.file()), copy, "the copy is untouched");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn with_no_offer_open_a_quit_ends_as_before() {
        assert_eq!(on_close(None, false, true), OnClose::Clean);
        assert_eq!(on_close(None, true, false), OnClose::Clean);
        assert_eq!(on_close(None, true, true), OnClose::KeepUnsaved);
    }

    #[test]
    fn after_restore_the_copy_stays_until_a_save() {
        let dir = std::env::temp_dir().join(format!("cartwave-rec-restored-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let r = Recovery::in_dir(dir.clone()).unwrap();
        r.start_session();
        r.autosave(&sample_project()).unwrap();
        r.note(true, "");
        assert_eq!(r.start_session(), Some(LastSession::Crashed));
        // Restore: the song opens unsaved; the copy isn't removed. A crash before
        // any save offers it again.
        assert!(r.file().exists());
        assert_eq!(r.start_session(), Some(LastSession::Crashed));
        // The restored song is saved: nothing left to offer.
        r.note(false, "");
        assert!(r.start_session().is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn declining_moves_the_work_aside_and_offers_nothing() {
        let dir = std::env::temp_dir().join(format!("cartwave-rec-decline-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let r = Recovery::in_dir(dir.clone()).unwrap();
        r.start_session();
        r.autosave(&sample_project()).unwrap();
        r.note(true, "");
        assert_eq!(r.start_session(), Some(LastSession::Crashed));
        r.decline();
        assert!(!r.file().exists() && !r.note_file().exists());
        assert_eq!(to_string(&load(&r.declined_file()).unwrap()), to_string(&sample_project()), "the declined work is kept aside");
        // This session then crashes without new work: nothing to offer.
        assert!(r.start_session().is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// BR-17 (FX2): the browser's width is kept in the settings file; an
    /// older file without it opens at the default 420 px.
    #[test]
    fn the_browser_width_is_kept_in_the_settings() {
        let old: Settings = serde_json::from_str(r#"{"sample_rate":44100}"#).unwrap();
        assert_eq!(old.browser_width, 420.0);
        let st = Settings { browser_width: 500.0, ..Default::default() };
        let back: Settings = serde_json::from_str(&serde_json::to_string(&st).unwrap()).unwrap();
        assert_eq!(back.browser_width, 500.0);
    }

    #[test]
    fn settings_defaults_and_tolerant_reading() {
        let d = Settings::default();
        assert_eq!((d.frame_cap, d.sample_rate, d.autosave_secs), (60, 48_000, 120));
        assert!(d.offer_recovery && d.follow_playhead && !d.open_last);
        // An old file (only the clock) keeps every other default.
        let old: Settings = serde_json::from_str(r#"{"clock_bars": true}"#).unwrap();
        assert_eq!(old, Settings { clock_bars: true, ..Settings::default() });
        // Unknown fields from a newer build are ignored.
        let newer: Settings = serde_json::from_str(r#"{"frame_cap": 120, "future": [1, 2]}"#).unwrap();
        assert_eq!(newer.frame_cap, 120);
    }

    /// Dark menus were removed (d-2026-12-06-17): a settings file that still
    /// has the old `dark_menus` key opens, keeps its other settings and
    /// doesn't write the key back.
    #[test]
    fn an_old_dark_menus_setting_still_opens() {
        let old: Settings = serde_json::from_str(r#"{"ui_scale": 125, "dark_menus": false}"#).unwrap();
        assert_eq!(old.ui_scale, 125);
        let text = serde_json::to_string_pretty(&old).unwrap();
        assert!(!text.contains("dark_menus"));
    }

    #[test]
    fn open_recent_keeps_ten_newest_first() {
        let mut s = Settings::default();
        for i in 0..12 {
            s.add_recent(&format!("C:/songs/{i}.chipdaw"));
        }
        s.add_recent("C:/songs/5.chipdaw");
        assert_eq!(s.recent.len(), MAX_RECENT);
        assert_eq!(s.recent[0], "C:/songs/5.chipdaw");
        assert_eq!(s.recent[1], "C:/songs/11.chipdaw");
        assert_eq!(s.recent.iter().filter(|p| p.ends_with("/5.chipdaw")).count(), 1);
        // None of these exist: all pruned.
        assert_eq!(s.prune_recent().len(), MAX_RECENT);
        assert!(s.recent.is_empty());
    }
}
