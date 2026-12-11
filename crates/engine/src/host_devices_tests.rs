//! LX2: the ALSA output list in Settings > Audio. A Linux desktop with
//! PipeWire lists about fifty PCMs (what `aplay -L` prints, plus the `hw:` and
//! `plughw:` entries cpal adds for each card); the list keeps the ones a
//! person would send music to, each once.

use super::alsa_outputs;

/// The PCMs cpal lists on a desktop with two HDMI-only graphics cards, one
/// analog codec and PipeWire (a real desktop's set, monitor names made generic), in
/// cpal's order: the hints, then `hw:`/`plughw:` per physical device.
const DESKTOP: &[(&str, &str)] = &[
    ("null", "Discard all samples (playback) or generate zero samples (capture)"),
    ("lavrate", "Rate Converter Plugin Using Libav/FFmpeg Library"),
    ("samplerate", "Rate Converter Plugin Using Samplerate Library"),
    ("speexrate", "Rate Converter Plugin Using Speex Resampler"),
    ("jack", "JACK Audio Connection Kit"),
    ("oss", "Open Sound System"),
    ("pipewire", "PipeWire Sound Server"),
    ("pulse", "PulseAudio Sound Server"),
    ("speex", "Plugin using Speex DSP (resample, agc, denoise, echo, dereverb)"),
    ("upmix", "Plugin for channel upmix (4,6,8)"),
    ("vdownmix", "Plugin for channel downmix (stereo) with a simple spacialization"),
    ("default", "Default ALSA Output (currently PipeWire Media Server)"),
    ("hdmi:CARD=NVidia,DEV=0", "HDA NVidia, Monitor A"),
    ("hdmi:CARD=NVidia,DEV=1", "HDA NVidia, Monitor B"),
    ("hdmi:CARD=NVidia,DEV=2", "HDA NVidia, HDMI 2"),
    ("hdmi:CARD=NVidia,DEV=3", "HDA NVidia, HDMI 3"),
    ("usbstream:CARD=NVidia", "HDA NVidia"),
    ("hdmi:CARD=Generic,DEV=0", "HD-Audio Generic, HDMI 0"),
    ("hdmi:CARD=Generic,DEV=1", "HD-Audio Generic, HDMI 1"),
    ("hdmi:CARD=Generic,DEV=2", "HD-Audio Generic, HDMI 2"),
    ("hdmi:CARD=Generic,DEV=3", "HD-Audio Generic, HDMI 3"),
    ("usbstream:CARD=Generic", "HD-Audio Generic"),
    ("sysdefault:CARD=Generic_1", "HD-Audio Generic, ALC897 Analog"),
    ("front:CARD=Generic_1,DEV=0", "HD-Audio Generic, ALC897 Analog"),
    ("surround21:CARD=Generic_1,DEV=0", "HD-Audio Generic, ALC897 Analog"),
    ("surround40:CARD=Generic_1,DEV=0", "HD-Audio Generic, ALC897 Analog"),
    ("surround41:CARD=Generic_1,DEV=0", "HD-Audio Generic, ALC897 Analog"),
    ("surround50:CARD=Generic_1,DEV=0", "HD-Audio Generic, ALC897 Analog"),
    ("surround51:CARD=Generic_1,DEV=0", "HD-Audio Generic, ALC897 Analog"),
    ("surround71:CARD=Generic_1,DEV=0", "HD-Audio Generic, ALC897 Analog"),
    ("usbstream:CARD=Generic_1", "HD-Audio Generic"),
    ("hw:CARD=0,DEV=3", "HDA NVidia, HDMI 0"),
    ("plughw:CARD=0,DEV=3", "HDA NVidia, HDMI 0"),
    ("hw:CARD=2,DEV=0", "HD-Audio Generic, ALC897 Analog"),
    ("plughw:CARD=2,DEV=0", "HD-Audio Generic, ALC897 Analog"),
];

fn shown(pcms: &[(&str, &str)]) -> Vec<(String, String)> {
    alsa_outputs(pcms).into_iter().map(|(i, name)| (pcms[i].0.to_string(), name)).collect()
}

fn names(pcms: &[(&str, &str)]) -> Vec<String> {
    alsa_outputs(pcms).into_iter().map(|(_, n)| n).collect()
}

#[test]
fn a_pipewire_desktop_lists_its_outputs_once_each() {
    let got = shown(DESKTOP);
    let want = [
        ("pipewire", "PipeWire Sound Server"),
        ("sysdefault:CARD=Generic_1", "HD-Audio Generic, ALC897 Analog"),
        ("hdmi:CARD=NVidia,DEV=0", "HDA NVidia, Monitor A"),
        ("hdmi:CARD=NVidia,DEV=1", "HDA NVidia, Monitor B"),
        ("hdmi:CARD=NVidia,DEV=2", "HDA NVidia, HDMI 2"),
        ("hdmi:CARD=NVidia,DEV=3", "HDA NVidia, HDMI 3"),
        ("hdmi:CARD=Generic,DEV=0", "HD-Audio Generic, HDMI 0"),
        ("hdmi:CARD=Generic,DEV=1", "HD-Audio Generic, HDMI 1"),
        ("hdmi:CARD=Generic,DEV=2", "HD-Audio Generic, HDMI 2"),
        ("hdmi:CARD=Generic,DEV=3", "HD-Audio Generic, HDMI 3"),
    ];
    let want: Vec<(String, String)> = want.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    assert_eq!(got, want);
    println!("{} PCMs listed, {} shown", DESKTOP.len(), got.len());
}

/// Every name is shown once, so a saved name finds one device.
#[test]
fn no_name_twice() {
    let n = names(DESKTOP);
    for (i, a) in n.iter().enumerate() {
        assert!(!n[i + 1..].contains(a), "{a} twice");
    }
}

/// The analog jack by its card's own output, not the raw hw: device (which
/// bypasses the sound server, and failed or took the card from it).
#[test]
fn a_card_is_its_sysdefault_not_hw() {
    let got = shown(DESKTOP);
    assert!(got.iter().all(|(id, _)| !id.starts_with("hw:") && !id.starts_with("plughw:") && !id.starts_with("surround")));
    // front: when the card has no sysdefault:, and sysdefault: wherever it comes.
    let front_only = [("front:CARD=USB,DEV=0", "USB Audio, USB Audio")];
    assert_eq!(shown(&front_only), [("front:CARD=USB,DEV=0".to_string(), "USB Audio, USB Audio".to_string())]);
    let front_first = [("front:CARD=USB,DEV=0", "USB Audio, USB Audio"), ("sysdefault:CARD=USB", "USB Audio, USB Audio")];
    assert_eq!(shown(&front_first), [("sysdefault:CARD=USB".to_string(), "USB Audio, USB Audio".to_string())]);
}

#[test]
fn pulseaudio_only_without_pipewire() {
    let pulse = [("pulse", "PulseAudio Sound Server"), ("default", "Default ALSA Output"), ("sysdefault:CARD=PCH", "HDA Intel PCH, ALC1220 Analog")];
    assert_eq!(names(&pulse), ["PulseAudio Sound Server", "HDA Intel PCH, ALC1220 Analog"]);
    let both = [("pipewire", "PipeWire Sound Server"), ("pulse", "PulseAudio Sound Server")];
    assert_eq!(names(&both), ["PipeWire Sound Server"]);
}

/// Plain ALSA with no card configuration: the plughw: entries are all there is.
#[test]
fn plughw_when_the_cards_have_no_entries() {
    let bare = [("null", "Discard all samples"), ("hw:CARD=0,DEV=0", "Card, Analog"), ("plughw:CARD=0,DEV=0", "Card, Analog")];
    assert_eq!(shown(&bare), [("plughw:CARD=0,DEV=0".to_string(), "Card, Analog".to_string())]);
}

/// Two identical USB interfaces: both shown, told apart by card id.
#[test]
fn twin_cards_get_their_ids() {
    let twins = [("sysdefault:CARD=Device", "USB Audio Device, USB Audio"), ("sysdefault:CARD=Device_1", "USB Audio Device, USB Audio")];
    assert_eq!(names(&twins), ["USB Audio Device, USB Audio", "USB Audio Device, USB Audio (Device_1)"]);
}

/// A PCM set up by the person (in their ALSA config) stays, after the rest.
#[test]
fn a_users_own_pcm_stays() {
    let own = [("studio", "My interface"), ("pipewire", "PipeWire Sound Server"), ("dmix:CARD=PCH,DEV=0", "Direct sample mixing")];
    assert_eq!(names(&own), ["PipeWire Sound Server", "My interface"]);
    assert_eq!(names(&[]), Vec::<String>::new());
}
