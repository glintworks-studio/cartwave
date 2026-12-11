//! The UI's Reverb table and the engine's are one table (DC13): same order,
//! names, ranges and defaults; every parameter ramps.

use super::*;

#[test]
fn the_engine_table_is_this_table() {
    let eng = engine::fx::reverb::PARAMS;
    assert_eq!(eng.len(), PARAMS.len());
    for (i, (u, e)) in PARAMS.iter().zip(eng).enumerate() {
        assert_eq!((u.min, u.max, u.default), (e.min, e.max, e.default), "{} (index {i})", u.key);
        assert_eq!(u.name, e.name, "index {i}");
        assert!(e.smooth, "{}: a number ramps", u.key);
    }
    use engine::fx::reverb as r;
    for (i, key) in [(r::SIZE, "size"), (r::DECAY, "decay"), (r::PREDELAY, "predelay"), (r::DAMPING, "damping"), (r::WIDTH, "width"), (r::MIX, "mix")] {
        assert_eq!(PARAMS[i].key, key);
    }
}
