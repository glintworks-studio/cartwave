//! The UI's Compressor table and the engine's are one table (DC10): same
//! order, ranges and defaults; switches and choices step, numbers ramp.

use super::*;
use crate::devices::Unit;

#[test]
fn the_engine_table_is_this_table() {
    let eng = engine::fx::compressor::PARAMS;
    assert_eq!(eng.len(), PARAMS.len());
    for (i, (u, e)) in PARAMS.iter().zip(eng).enumerate() {
        assert_eq!((u.min, u.max, u.default), (e.min, e.max, e.default), "{} (index {i})", u.key);
        assert_eq!(u.name, e.name, "index {i}");
        let stepped = matches!(u.unit, Unit::Switch | Unit::Choice(_));
        assert_eq!(e.smooth, !stepped, "{}: a switch or a choice steps, a number ramps", u.key);
    }
    // The engine's named indices point at the UI's keys.
    use engine::fx::compressor as c;
    for (i, key) in [
        (c::THRESHOLD, "threshold"),
        (c::RATIO, "ratio"),
        (c::INFINITE, "ratio_infinite"),
        (c::ATTACK, "attack"),
        (c::RELEASE, "release"),
        (c::KNEE, "knee"),
        (c::MAKEUP, "makeup"),
        (c::AUTO, "makeup_auto"),
        (c::MIX, "mix"),
        (c::DETECTION, "detection"),
    ] {
        assert_eq!(PARAMS[i].key, key);
    }
    assert_eq!(DETECTION[1].key, "rms", "choice 1 is RMS in the engine");
}
