//! `CARTWAVE_QUIT_AFTER` ends a run whether or not there is an audio engine
//! (AR39): with `CARTWAVE_AUDIO=0` the app has no engine, and the app called
//! the once-a-second hook (which holds the time check) only with one, so it
//! never quit.

use crate::testing::Tests;

#[test]
fn the_time_is_up_without_an_engine() {
    let mut t = Tests::quitting_after(0.0);
    assert!(t.periodic(None), "QUIT_AFTER=0 with no engine: the app should quit");
}

#[test]
fn not_before_the_time() {
    let mut t = Tests::quitting_after(3600.0);
    assert!(!t.periodic(None), "QUIT_AFTER=3600 quit at once");
}
