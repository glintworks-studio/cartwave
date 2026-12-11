//! The Limiter's table is the engine's, index for index (DC3 sends
//! parameter `i` of the UI's device to parameter `i` of the engine's).

use super::PARAMS;
use engine::fx::limiter as fx;

#[test]
fn the_table_is_the_engines() {
    assert_eq!(PARAMS.len(), fx::PARAMS.len());
    for (u, e) in PARAMS.iter().zip(fx::PARAMS) {
        assert_eq!(u.name, e.name);
        assert_eq!((u.min, u.max, u.default), (e.min, e.max, e.default), "{}", u.name);
    }
    assert_eq!(PARAMS[fx::CEILING].key, "ceiling");
    assert_eq!(PARAMS[fx::GAIN].key, "gain");
    assert_eq!(PARAMS[fx::RELEASE].key, "release");
}
