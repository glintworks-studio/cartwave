//! What the status bar says about the audio output.

use engine::{device_error, khz, Engine};
use std::sync::atomic::Ordering;

/// The persistent problem while no stream runs. `info` is the engine's
/// `device_info` (its last error, after "no output: ").
pub fn problem(code: u32, info: &str) -> String {
    match code {
        device_error::NO_DEVICE => "Audio: no output device. Connect one or pick another in Settings > Audio.".into(),
        device_error::REBUILDING => "Audio: the device changed; reconnecting.".into(),
        device_error::BUILD_FAILED => match info.strip_prefix("no output: ") {
            Some(why) => format!("Audio: can't open the output device: {}. Pick another in Settings > Audio.", why.trim_end_matches('.')),
            None => "Audio: can't open the output device. Pick another in Settings > Audio.".into(),
        },
        _ => "Audio: starting.".into(),
    }
}

/// The message of a new stream: where the sound went (not at the first
/// start), and the rate if the output doesn't have the one in Settings.
pub fn moved(e: &Engine, first: bool) -> Option<String> {
    // `None` with no stream, or one that ended since: its rate isn't known.
    e.shared().stream_running.load(Ordering::Relaxed).then(|| text(&e.device_info(), e.config().sample_rate, e.sample_rate(), first)).flatten()
}

fn text(info: &str, wanted: u32, rate: u32, first: bool) -> Option<String> {
    let name = info.split(" · ").next().unwrap_or("?");
    if rate != wanted {
        return Some(format!("Audio: playing on {name} at {}: it doesn't run at {}", khz(rate), khz(wanted)));
    }
    (!first).then(|| format!("Audio: now playing on {name}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_status_bar_says_the_real_reason() {
        let p = |why: &str| problem(device_error::BUILD_FAILED, why);
        assert_eq!(
            p("no output: it doesn't run at 48 kHz, and opening it at 44.1 kHz failed (busy)"),
            "Audio: can't open the output device: it doesn't run at 48 kHz, and opening it at 44.1 kHz failed (busy). Pick another in Settings > Audio."
        );
        assert_eq!(p("starting"), "Audio: can't open the output device. Pick another in Settings > Audio.");
        // Unchanged, whatever the last error was.
        assert_eq!(problem(device_error::NO_DEVICE, "no output: x"), "Audio: no output device. Connect one or pick another in Settings > Audio.");
        assert_eq!(problem(device_error::REBUILDING, "no output: x"), "Audio: the device changed; reconnecting.");
        assert_eq!(problem(device_error::NONE, "starting"), "Audio: starting.");
    }

    #[test]
    fn a_rate_the_output_lacks_is_said_once_it_plays() {
        let info = "Speaker · 44100 Hz · 2 ch · requested default";
        for first in [true, false] {
            assert_eq!(text(info, 48_000, 44_100, first).as_deref(), Some("Audio: playing on Speaker at 44.1 kHz: it doesn't run at 48 kHz"));
        }
        // With the rate: as before (nothing at the first start).
        assert_eq!(text(info, 44_100, 44_100, true), None);
        assert_eq!(text(info, 44_100, 44_100, false).as_deref(), Some("Audio: now playing on Speaker"));
    }
}
