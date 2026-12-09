//! The hover help for labels and abbreviations a newcomer may not know
//! (Run 13, owner 2026-12-06: BPM, M/S and dB stay, and hovering explains
//! each). Each line says what the thing is in plain words, then how to
//! change it. It shows in the status bar (VISION.md principle 3: no
//! tooltips), so it is one line that fits the narrowest window
//! (`views::statusbar::help_room`; tested below).

use chip::voice::VoiceKind;

use crate::shortcuts::{self, Action};
use crate::tracks;

// The display (top bar), one line per cell.
pub const DISPLAY_LIGHTS: &str = "Lights: playing and looping · below them, the sound output's quality (samples per second, bits per sample)";
pub const DISPLAY_TIME: &str = "TIME: where the playhead is, in minutes and seconds";
pub const DISPLAY_POSITION: &str = "POSITION: where the playhead is, as bar . beat . sixteenth note (1.1.1 is the start)";
pub const DISPLAY_START: &str = "START: where the selection begins (bar . beat . sixteenth) · \u{2013} means nothing is selected";
pub const DISPLAY_LENGTH: &str = "LENGTH: how long the selection is (bars . beats . sixteenths)";
pub const BPM: &str = "Tempo in BPM (beats per minute): the song's speed · drag up or down, or scroll (Shift: finer) · click to type a number";

/// TAP (its key from the shortcut table).
pub fn tap() -> String {
    format!("TAP: sets the tempo (BPM) from your taps · click or press {} in time with the beat; a 2 s pause starts over", shortcuts::label(Action::Tap))
}

pub const RECORD: &str = "Record: not available yet (it arrives with MIDI keyboard input)";
pub const SPECTRUM: &str = "Spectrum: how loud the mix is from low pitches (left) to high (right) · right-click for its styles";
pub const CPU_MEM: &str = "CPU: how busy the sound engine is (\u{2013}: no sound output is running) · MEMORY: how much of the computer's memory Cartwave uses";

// A track's controls (the header row and the mixer strip).
pub const MUTE: &str = "M (mute): silences this track · click again to hear it";

pub fn solo() -> &'static str {
    if shortcuts::MACOS {
        "S (solo): plays only this track · Cmd-click to solo several · click again to hear every track"
    } else {
        "S (solo): plays only this track · Ctrl-click to solo several · click again to hear every track"
    }
}

/// The key that puts a pressed value back to its default (BA18; Live's
/// "Return to Default", manual 42.6), from the shortcut table.
fn reset_key() -> String {
    shortcuts::label(Action::Delete)
}

pub fn volume() -> String {
    format!("Volume in dB (decibels): 0 dB plays the track as it is, lower is quieter \u{B7} drag or scroll \u{B7} double-click the number to type \u{B7} {}: 0 dB", reset_key())
}

pub fn pan() -> String {
    format!("Pan: where the track sits between the left and right speakers (C is the center; 25L, 30R) \u{B7} drag or scroll \u{B7} double-click the number to type \u{B7} {}: C", reset_key())
}

/// The compact row's value boxes (BA17): the same controls, dragged along
/// their own axis.
pub fn volume_box() -> String {
    format!("Volume in dB (decibels): 0 dB plays the track as it is, lower is quieter \u{B7} drag up or down, or scroll \u{B7} double-click to type a value \u{B7} {}: 0 dB", reset_key())
}

pub fn pan_box() -> String {
    format!("Pan: where the track sits between the left and right speakers (C is the center; 25L, 30R) \u{B7} drag left or right, or scroll \u{B7} double-click to type a value \u{B7} {}: C", reset_key())
}

pub const CLIP_MARK: &str = "Too-loud light: turns white when this track goes over 0 dB, the most a sound file can hold, and stays lit · click to reset";
pub const PEAK: &str = "PEAK: the loudest this track has been since the last reset, in dB (over 0 dB is too loud) · click to reset";

/// What the status bar says after the wheel or a drag changes a track's
/// volume (AR-05): the track and the new value, as the row shows it.
pub fn volume_now(track: &str, db: f32) -> String {
    format!("{track} volume: {}", crate::state::format_db(db))
}

/// The same for the pan, with where that is in plain words.
pub fn pan_now(track: &str, pan: i8) -> String {
    let v = crate::state::format_pan(pan);
    match pan {
        0 => format!("{track} pan: {v}, the center"),
        p if p < 0 => format!("{track} pan: {v}, towards the left speaker"),
        _ => format!("{track} pan: {v}, towards the right speaker"),
    }
}

/// A part on a voice: its fader works while you edit; the NES plays the
/// voice at its own level (phase A spec §2, §9 answer 2; K-08), and the NES
/// side says so (Studio | NES spec §7.1).
pub fn channel_volume(c: usize) -> String {
    format!("Volume in dB (decibels), lower is quieter \u{B7} drag, scroll or double-click to type \u{B7} the NES plays {} at its own level (0 dB)", tracks::channel_name(c))
}

// The piano roll's header (PR-65).
pub const PIANO_GRID: &str = "Grid: the step notes snap to, and the length a new note gets (1/16 is a sixteenth note) \u{B7} click for the next size";
pub const PIANO_LOOP: &str = "Loop clip: playback repeats this clip while it's open, so you hear each edit \u{B7} click to turn it on or off";

pub fn piano_follow() -> String {
    format!("Follow: while playing, the view moves along with the playhead \u{B7} click or press {} to turn it on or off", shortcuts::label(Action::Follow))
}

pub fn piano_close() -> String {
    format!("Close: hides the piano roll and shows the whole song again \u{B7} or press {}", shortcuts::label(Action::Escape))
}

// The Main track.
pub const MAIN: &str = "Main: the whole mix, everything you hear · its fader sets the overall volume · the output device is in Settings > Audio";
pub fn main_volume() -> String {
    format!("Main volume in dB (decibels), for the whole mix: 0 dB leaves it as it is, up to +6 dB \u{B7} drag or scroll \u{B7} {}: 0 dB", reset_key())
}
/// The mixer's Main strip, whose dB number types a value (BA21, MX-09).
pub fn main_volume_typed() -> String {
    format!("Main volume in dB (decibels), for the whole mix: 0 dB leaves it as it is, up to +6 dB \u{B7} drag or scroll \u{B7} double-click the number to type \u{B7} {}: 0 dB", reset_key())
}
pub const MAIN_CLIP_MARK: &str = "Too-loud light: turns white when the whole mix goes over 0 dB, the most a sound file can hold · click to reset (PEAK too)";
pub const MAIN_PEAK: &str = "PEAK: the loudest the whole mix has been since the last reset, in dB (over 0 dB is too loud) · click to reset";
/// The compact row's level meter (BA20, AR-95).
pub const COMPACT_METER: &str = "Level: how loud this track plays now, after its volume (the box beside it); the full-height row adds the too-loud light";

/// The warning mark on a part (after its name, and the badge's line, AR-90;
/// the NES side only): what sounds different, in words, and where the rest is.
pub fn track_warning(messages: &[String]) -> String {
    let more = messages.len().saturating_sub(1);
    let first = messages.first().map_or("this part sounds different on the NES.", |m| m.as_str());
    let rest = if more > 0 { format!(" (+{more})") } else { String::new() };
    format!("\u{26A0} {first}{rest} \u{B7} the status bar's \u{26A0} lists all")
}

/// What a voice sounds like, in plain words.
fn voice_words(k: VoiceKind) -> &'static str {
    match k {
        VoiceKind::Pulse => "a buzzy square wave",
        VoiceKind::Triangle => "a soft, round tone, often the bass",
        VoiceKind::Noise => "hiss, for drums and effects",
        VoiceKind::Dpcm => "short recorded samples, often drums",
        VoiceKind::Vrc6Pulse => "a square wave from the extra sound chip",
        VoiceKind::Saw => "a bright, brassy wave",
    }
}

/// Where a voice comes from, in plain words.
fn chip_words(c: usize) -> &'static str {
    if c < 5 {
        "one of the NES's own voices"
    } else {
        "a voice of the extra sound chip"
    }
}

/// The part's badge: "Pulse 1" (on a voice) or "Studio only" (Studio | NES
/// spec §7.1, SN10).
pub fn badge(channel: Option<usize>, voice: VoiceKind) -> String {
    match channel {
        Some(c) => format!("{}: the voice this part plays on, {} · click to pick another voice, or Studio only", tracks::channel_badge(c), chip_words(c)),
        None => format!("{}: a {} part ({}) with no NES voice: you hear it on the Studio side · click to give it a voice", tracks::STUDIO_ONLY_BADGE, tracks::kind_name(voice), voice_words(voice)),
    }
}

/// The PARTS cell (BA20, SN10): `text` says how many of each kind of voice
/// the parts use ("Pulse: 2 of 2 used (8 more parts in Studio only) · …").
pub fn part_budget(chip: &str, text: &str, over: bool) -> String {
    format!("Parts \u{B7} the {chip}'s voices: {text}{}", if over { " \u{B7} more parts than voices" } else { "" })
}

/// A clip under the pointer in the arrangement (FX1, CL-07): its whole name
/// (the clip truncates it with "…"), then what the part under the pointer
/// does: the title strip moves (A5, F3) and opens (A7), an edge resizes (A5).
pub fn clip(name: &str, edge: bool) -> String {
    if edge {
        format!("Clip \u{201C}{name}\u{201D} \u{B7} drag this edge to make it longer or shorter")
    } else {
        format!("Clip \u{201C}{name}\u{201D} \u{B7} drag to move \u{B7} double-click to edit its notes")
    }
}

/// A clip's body under the pointer (F3): a drag there selects time, as in
/// Live; the title strip above it moves the clip.
pub fn clip_body(name: &str) -> String {
    format!("Clip \u{201C}{name}\u{201D} \u{B7} drag to select time \u{B7} drag its name strip to move")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::chrome::{PanSlider, VolumeFader};

    /// Every fixed line and the longest generated ones.
    fn all() -> Vec<String> {
        let mut v: Vec<String> = [
            DISPLAY_LIGHTS, DISPLAY_TIME, DISPLAY_POSITION, DISPLAY_START, DISPLAY_LENGTH, BPM, RECORD, SPECTRUM, CPU_MEM, MUTE, CLIP_MARK, PEAK, MAIN,
            MAIN_CLIP_MARK, MAIN_PEAK, COMPACT_METER,
        ]
        .map(String::from)
        .to_vec();
        v.push(tap());
        v.extend([volume(), pan(), volume_box(), pan_box(), main_volume()]);
        v.push(solo().into());
        v.extend([PIANO_GRID.into(), PIANO_LOOP.into(), piano_follow(), piano_close()]);
        v.extend((0..8).map(channel_volume));
        v.extend((0..8).map(|c| badge(Some(c), VoiceKind::Pulse)));
        v.extend(VoiceKind::ALL.iter().map(|&k| badge(None, k)));
        // A clip's longest name (a name keeps MAX_NAME characters), wide letters.
        let name = "W".repeat(crate::user_presets::MAX_NAME);
        v.extend([clip(&name, false), clip(&name, true)]);
        v.push(track_warning(&["\"Pulse 16\" has no channel: 16 Pulse tracks for the Famicom + VRC6's 2 Pulse channels. It isn't in the hardware export.".into(), "x".into()]));
        v.push(part_budget("Famicom + VRC6", "Pulse 10/2 (8 studio) · Triangle 1/1 · Noise 1/1 · DPCM 1/1 · VRC6 Pulse 2/2 · Saw 1/1", true));
        v
    }

    #[test]
    fn the_fader_says_what_db_means_and_that_the_wheel_works() {
        let h = VolumeFader::help();
        assert!(h.contains("decibels") && h.contains("0 dB") && h.contains("scroll"), "{h}");
        assert!(VolumeFader::main_help().contains("decibels") && VolumeFader::main_help().contains("scroll"));
        // AR-64: a console track's fader too.
        let c = channel_volume(0);
        assert!(c.contains("decibels") && c.contains("quieter") && c.contains("scroll") && c.contains("0 dB"), "{c}");
    }

    /// PR-65: every piano-roll header control says what it is and how to use it.
    #[test]
    fn the_piano_header_explains_each_control() {
        assert!(PIANO_GRID.starts_with("Grid:") && PIANO_GRID.contains("click"));
        assert!(PIANO_LOOP.starts_with("Loop clip:") && PIANO_LOOP.contains("click"));
        let f = piano_follow();
        assert!(f.starts_with("Follow:") && f.contains("playhead") && f.contains(&shortcuts::label(Action::Follow)), "{f}");
        let c = piano_close();
        assert!(c.starts_with("Close:") && c.contains("Esc"), "{c}");
    }

    /// AR-05: a wheel or drag says the track and its new value.
    #[test]
    fn a_changed_value_names_the_track_and_the_value() {
        assert_eq!(volume_now("Lead", -1.0), "Lead volume: \u{2212}1.0 dB");
        assert_eq!(volume_now("Main", 0.0), "Main volume: 0.0 dB");
        assert_eq!(pan_now("Bass", 0), "Bass pan: C, the center");
        assert!(pan_now("Bass", -5).contains("5L") && pan_now("Bass", -5).contains("left"));
        assert!(pan_now("Bass", 12).contains("12R") && pan_now("Bass", 12).contains("right"));
    }

    #[test]
    fn pan_says_left_and_right() {
        let h = PanSlider::help();
        assert!(h.contains("left") && h.contains("right") && h.contains("scroll"), "{h}");
    }

    /// CB-06: the BPM says what BPM is and how to change it.
    #[test]
    fn bpm_says_beats_per_minute_and_how_to_change_it() {
        assert!(BPM.contains("beats per minute") && BPM.contains("drag") && BPM.contains("type"));
        assert!(tap().contains("BPM"));
    }

    /// AR-64 / MX-11: M and S name their letters; PEAK and the clip mark say what over 0 dB means.
    #[test]
    fn the_letters_are_spelled_out() {
        assert!(MUTE.starts_with("M (mute)") && solo().starts_with("S (solo)"));
        assert!(PEAK.contains("loudest") && CLIP_MARK.contains("0 dB") && !CLIP_MARK.contains("dBFS"));
        assert!(channel_volume(0).contains("decibels") && !channel_volume(0).contains("K-08"));
    }

    /// The display explains the cell under the pointer: the BPM over the BPM.
    #[test]
    fn the_display_explains_the_cell_under_the_pointer() {
        use crate::views::topbar::{DisplayWell, CELL_W};
        let lefts = DisplayWell::cell_lefts();
        let mid = |i: usize| lefts[i] + CELL_W[i] * 0.5;
        assert_eq!(DisplayWell::help_at(mid(5)), BPM);
        assert_eq!(DisplayWell::help_at(mid(2)), DISPLAY_POSITION);
        assert_eq!(DisplayWell::help_at(mid(0)), DISPLAY_LIGHTS);
        assert_eq!(DisplayWell::help_at(0.0), DISPLAY_LIGHTS);
    }

    /// FX1 (CL-07): a clip's line names it whole, as typed.
    #[test]
    fn a_clips_line_names_it_whole() {
        let name = "A very long clip name that goes on and on past s";
        assert!(clip(name, false).contains(name) && clip(name, false).contains("drag to move"));
        assert!(clip(name, true).contains(name) && clip(name, true).contains("edge"));
    }

    #[test]
    fn the_badge_names_the_chip_and_the_channel() {
        // SN10: the voice in plain words, and where it comes from.
        let b = badge(Some(0), VoiceKind::Pulse);
        assert!(b.starts_with("Pulse 1:") && b.contains("the NES's own voices"), "{b}");
        let b = badge(Some(7), VoiceKind::Saw);
        assert!(b.starts_with("Saw:") && b.contains("the extra sound chip"), "{b}");
        let b = badge(None, VoiceKind::Noise);
        assert!(b.starts_with("Studio only: a Noise part (hiss"), "{b}");
    }

    /// One line that fits the status bar of the narrowest window, beside
    /// the message's room (WN-10, CB-16: nothing else moves, nothing is cut).
    #[test]
    fn every_line_fits_the_narrowest_status_bar() {
        use crate::views::gfx::{self, Face};
        let room = crate::views::statusbar::help_room(crate::MIN_WINDOW_SIZE.0 as f32);
        let f = gfx::font(Face::Medium, crate::views::statusbar::TEXT_PX);
        for h in all() {
            assert!(!h.contains('\n'));
            let w = gfx::text_width(&f, &h);
            assert!(w <= room, "{w:.0} > {room:.0}: {h}");
        }
    }
}
