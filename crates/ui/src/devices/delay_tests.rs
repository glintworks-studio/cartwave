//! The UI's Delay table and the engine's are one table (DC12): same order,
//! ranges and defaults; switches and choices step, numbers ramp.

use super::*;
use crate::devices::Unit;

#[test]
fn the_engine_table_is_this_table() {
    let eng = engine::fx::delay::PARAMS;
    assert_eq!(eng.len(), PARAMS.len());
    for (i, (u, e)) in PARAMS.iter().zip(eng).enumerate() {
        assert_eq!((u.min, u.max, u.default), (e.min, e.max, e.default), "{} (index {i})", u.key);
        assert_eq!(u.name, e.name, "index {i}");
        let stepped = matches!(u.unit, Unit::Switch | Unit::Choice(_));
        assert_eq!(e.smooth, !stepped, "{}: a switch or a choice steps, a number ramps", u.key);
    }
    // The engine's named indices point at the UI's keys.
    use engine::fx::delay as d;
    for (i, key) in [
        (d::SYNC, "sync"),
        (d::BEATS, "beats"),
        (d::FEEL, "feel"),
        (d::TIME, "time"),
        (d::FEEDBACK, "feedback"),
        (d::PING_PONG, "ping_pong"),
        (d::LOW_CUT, "low_cut"),
        (d::HIGH_CUT, "high_cut"),
        (d::MIX, "mix"),
    ] {
        assert_eq!(PARAMS[i].key, key);
    }
    // Feel's choices in the engine's order: straight, dotted (1.5), triplet (2/3).
    assert_eq!(FEELS.iter().map(|c| c.key).collect::<Vec<_>>(), ["straight", "dotted", "triplet"]);
    assert_eq!(d::FEELS, [1.0, 1.5, 2.0 / 3.0]);
}
