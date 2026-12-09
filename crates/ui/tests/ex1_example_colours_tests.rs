//! The example song's parts take their role's colour (the owner,
//! d-2026-12-09b-7): the colour a role has in "What's it for?" is its
//! track's and its clips' (`Role::colour`, the one set of d-2026-12-08-2).
//! The example song (New project ▸ Open an example song) is the demo song the
//! app starts with (`mock::demo_arrangement`); its parts are named by role
//! (PO1), part `i` by the role of voice `i` (`voices::role_of_voice`).
//!
//! Only the colours change: with the old colours put back, the saved song is
//! byte for byte what it was before (its notes, sounds, names and mix).

use ui::file::{self, Project};
use ui::mock;
use ui::new_project;
use ui::state::{default_lanes, rgb_hex, Arrangement};
use ui::voices::role_of_voice;

/// Each part: its name, its colour and its clips' colours, against its role.
fn check(what: &str, a: &Arrangement) {
    assert_eq!(a.lanes.len(), 8, "{what}: eight parts");
    for (i, l) in a.lanes.iter().enumerate() {
        let role = role_of_voice(i);
        let want = role.colour().expect("a starting role has a colour");
        assert_eq!(l.name, role.name(), "{what}: part {i} is named by its role");
        assert_eq!(rgb_hex(l.color), rgb_hex(want), "{what}: {} takes its role's colour", l.name);
        for c in a.clips.iter().filter(|c| c.lane == i) {
            let shown = c.color.unwrap_or(l.color);
            assert_eq!(rgb_hex(shown), rgb_hex(want), "{what}: clip {:?} on {} shows its role's colour", c.name, l.name);
        }
    }
    assert!(a.clips.iter().any(|c| c.lane == 0), "{what}: the song has clips");
}

#[test]
fn every_example_song_part_takes_its_roles_colour() {
    check("the example song", &new_project::example().arrangement);
    check("the demo arrangement", &mock::demo_arrangement());
}

/// FNV-1a (64-bit), as the corpus tools hash a file.
fn fnv(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &x| (h ^ x as u64).wrapping_mul(0x0100_0000_01b3))
}

/// What saving the example song wrote before EX1 (Cartwave main 6b1dd8eb).
const BEFORE: u64 = 6_343_836_157_381_661_118;

#[test]
fn only_the_colours_changed() {
    let mut p: Project = new_project::example();
    for (l, old) in p.arrangement.lanes.iter_mut().zip(default_lanes()) {
        l.color = old.color;
    }
    let text = file::to_string(&p);
    assert_eq!(fnv(text.as_bytes()), BEFORE, "with the old colours, the example song saves as before");
}
