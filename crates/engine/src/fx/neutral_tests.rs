//! The test-only neutral settings the engine's plumbing tests build every
//! effect with (`FxKind::neutral_params`).

use super::*;

/// A kind that has parameters names each neutral one, so an effect ticket that
/// renames one (or fills in a stub) finds out here, not as a failing null test.
#[test]
fn every_neutral_setting_names_a_parameter() {
    for kind in FxKind::ALL {
        let params = kind.params();
        if params.is_empty() {
            continue; // a pass-through stub: its defaults change nothing
        }
        for &(name, value) in kind.neutral_settings() {
            let p = params.iter().find(|p| p.name == name);
            let p = p.unwrap_or_else(|| panic!("{kind:?} has no parameter {name:?} for its neutral setting"));
            assert_eq!(p.clamp(value), value, "{kind:?} {name} {value} is outside its range");
        }
    }
}

/// Neutral changes only the named parameters; every other one is its default.
#[test]
fn neutral_is_the_defaults_but_the_named_ones() {
    for kind in FxKind::ALL {
        let (d, n) = (kind.defaults(), kind.neutral_params());
        for (i, p) in kind.params().iter().enumerate() {
            let named = kind.neutral_settings().iter().any(|&(name, _)| name == p.name);
            if !named {
                assert_eq!(d[i].to_bits(), n[i].to_bits(), "{kind:?} {}", p.name);
            }
        }
        assert!(n[kind.params().len()..].iter().all(|&v| v == 0.0));
    }
}
