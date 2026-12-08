//! ARP SPEED (AS1): the stored value is frames per arpeggio step, where
//! more is slower, so the knob runs reversed: turning it up speeds the
//! arpeggio up, and the default (1 frame, the fastest) sits at its top.

use super::*;

fn dev(arp_speed: u8) -> Dev {
    let voice = VoiceKind::Pulse;
    let mut inst = LaneInstrument::plain();
    inst.inst.arp_speed = arp_speed;
    Dev {
        lane: 0,
        voice,
        channel: None,
        color: Rgba::hex(0x4FB8C9),
        chan: voice.lane(),
        params: engine::Params::default().values[voice.lane()],
        unison: Unison::default(),
        inst_id: 1,
        inst,
        states: Default::default(),
        marks: Vec::new(),
        marked: false,
    }
}

fn arp_knob(d: &Dev) -> Knob {
    knobs(d).into_iter().find(|k| k.ctl == Ctl::ArpSpeed).expect("ARP SPEED")
}

/// Frames per step, as the readout says it.
fn frames(d: &Dev, v: i32) -> u32 {
    let t = value_text(d, Ctl::ArpSpeed, v);
    if t == "every frame" {
        return 1;
    }
    t.trim_end_matches(" frames").parse().unwrap_or_else(|_| panic!("readout {t:?}"))
}

#[test]
fn turning_arp_speed_up_makes_the_arpeggio_faster() {
    let d = dev(1);
    let k = arp_knob(&d);
    for v in k.min..k.max {
        assert!(frames(&d, v + 1) < frames(&d, v), "{v} -> {}: {} -> {} frames", v + 1, frames(&d, v), frames(&d, v + 1));
    }
    assert_eq!(frames(&d, k.max), 1, "the knob's top is every frame");
    assert_eq!(frames(&d, k.min) as u8, chip::instrument::ARP_SPEED_MAX, "the knob's bottom is the slowest");
}

#[test]
fn arp_speed_default_is_every_frame_at_the_knobs_top() {
    let d = dev(1);
    let k = arp_knob(&d);
    assert_eq!(k.def, k.max, "the default (1 frame) is drawn at the top");
    assert_eq!(value_text(&d, k.ctl, k.def), "every frame");
    assert_eq!(k.value, k.def, "a stored 1 shows at the default");
}

#[test]
fn the_knob_shows_the_stored_arp_speed() {
    for s in 1..=chip::instrument::ARP_SPEED_MAX {
        let d = dev(s);
        let k = arp_knob(&d);
        assert!((k.min..=k.max).contains(&k.value));
        assert_eq!(frames(&d, k.value), s as u32, "stored {s}");
    }
}
