//! DC9: the registry's device parameters (device-chain spec §6).

use super::*;
use crate::devices::{AudioEffect, Device, Kind, MidiKind};

/// Every parameter of every kind has an id that reads back as itself, with
/// its device and its place in the kind's table; Device On is first.
#[test]
fn every_device_parameter_has_an_id_that_reads_back() {
    for kind in Kind::ALL {
        for id in [1, 7, 4096] {
            let d = Device::new(id, kind);
            let ps = device_params(&d);
            assert_eq!(ps.len(), kind.params().len() + 1, "{kind:?}");
            assert_eq!((ps[0].name, ps[0].unit, ps[0].min, ps[0].max, ps[0].default), ("Device On", "on/off", 0.0, 1.0, 1.0));
            for (k, p) in ps.iter().enumerate() {
                let got = DeviceParamId::parse(p.id).unwrap_or_else(|| panic!("{}", p.id));
                assert_eq!(got, DeviceParamId { kind, device: id, param: k.checked_sub(1) }, "{}", p.id);
                assert!(std::ptr::eq(got.id(), p.id), "{}: one id per parameter", p.id);
                assert!(p.min <= p.default && p.default <= p.max, "{}", p.id);
                let want = if kind.is_midi() { Rate::Note } else { Rate::Smooth };
                assert_eq!(p.rate, want, "{}", p.id);
                if let Some(t) = device_table_param(got) {
                    assert_eq!((p.name, p.min, p.max, p.default), (t.name, t.min, t.max, t.default), "{}", p.id);
                    assert_eq!(p.stepped, t.step >= 1.0, "{}", p.id);
                }
            }
        }
    }
}

/// The ids say which kind, which device and which parameter, in one
/// spelling: the spec's `fx.<device>.<param>` with the device's id.
#[test]
fn device_ids_are_spelled_one_way() {
    let delay = Kind::Audio(AudioEffect::Delay);
    let arp = Kind::Midi(MidiKind::ChipArp);
    assert_eq!(DeviceParamId { kind: delay, device: 2, param: delay.param_index("mix") }.id(), "fx.delay.2.mix");
    assert_eq!(DeviceParamId { kind: delay, device: 2, param: None }.id(), "fx.delay.2.on");
    assert_eq!(DeviceParamId { kind: arp, device: 1, param: arp.param_index("rate") }.id(), "midi.chip_arp.1.rate");
    for bad in [
        "fx.delay.0.mix",
        "fx.delay.02.mix",
        "fx.delay.+2.mix",
        "fx.delay..mix",
        "fx.delay.2.nope",
        "fx.delay.2",
        "fx.delay.2.mix.x",
        "midi.delay.2.mix",
        "fx.chip_arp.1.rate",
        "fx.echo.1.mix",
        "fx.delay.99999999999.mix",
        "track.gain",
        "chip.duty",
    ] {
        assert_eq!(DeviceParamId::parse(bad), None, "{bad}");
    }
}

/// A chain's parameters in signal order, and `device_param` finds only the
/// devices the chain has, of the kind the id names.
#[test]
fn a_chains_parameters_follow_its_signal_order() {
    let mut c = Chain::default();
    c.insert(Device::new(3, Kind::Audio(AudioEffect::Reverb)), None);
    c.insert(Device::new(1, Kind::Midi(MidiKind::Scale)), None);
    c.insert(Device::new(2, Kind::Audio(AudioEffect::Delay)), Some(0));
    let ids: Vec<&str> = chain_params(&c).iter().map(|p| p.id).collect();
    let first = |prefix: &str| ids.iter().position(|id| id.starts_with(prefix)).unwrap();
    assert!(first("midi.scale.1.") < first("fx.delay.2.") && first("fx.delay.2.") < first("fx.reverb.3."), "{ids:?}");
    assert!(device_param(&c, "fx.delay.2.mix").is_some());
    assert!(device_param(&c, "fx.reverb.2.mix").is_none(), "id 2 is a Delay");
    assert!(device_param(&c, "fx.delay.4.mix").is_none(), "no device 4");
    assert!(device_param(&c, "track.gain").is_none());
}

/// The registry's table in the docs has the devices.
#[test]
fn the_markdown_lists_every_device() {
    let md = markdown();
    for kind in Kind::ALL {
        assert!(md.contains(&format!("### {}", kind.name())), "{kind:?}");
    }
    assert!(md.contains("| `fx.delay.<id>.mix` | Mix | % |"), "{md}");
    assert!(md.contains("| `midi.chip_arp.<id>.on` | Device On | on/off |"));
}
