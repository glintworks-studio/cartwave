//! EX4 (EX2's gap; the owner's d-2026-12-10-8: the too-busy row never blocks
//! an export). A song too busy to finish a frame at all (S-03's mark: its
//! busiest frame needs more than 29,780 cycles) is counted and listed like
//! every mark, but Don't export (Strict) never refuses because of it. Strict
//! still refuses on any other mark, and then names only those.
//!
//! No song in the corpus comes near a whole frame (the engine's budget is
//! 3,000), so the cycle counts here are made up, as EX3's were.

use chip::driver::LANE_P1;
use chip::voice::VoiceKind;
use ui::checker::{self, CpuProfile, Rule, Severity, Song, Target, FRAME_CYCLES};

fn with_cycles(target: Target, cycles: Vec<u32>) -> Song {
    let mut s = Song::new(target);
    s.tracks.push(checker::Track::new("Lead", VoiceKind::Pulse, Some(LANE_P1)));
    s.cpu = Some(CpuProfile { cycles_per_frame: cycles });
    s
}

#[test]
fn a_song_over_a_whole_frame_is_counted_but_never_refused() {
    for target in [Target::Nes2A03, Target::FamicomVrc6] {
        let r = checker::check(&with_cycles(target, vec![900, FRAME_CYCLES + 1_220, 1_100]));
        let marks: Vec<_> = r.marks().collect();
        assert_eq!(marks.len(), 1, "{target:?}: {marks:#?}");
        assert_eq!(marks[0].rule, Rule::S03);
        assert!(marks[0].message.contains("31000 cycles"), "{}", marks[0].message);
        assert!(!r.is_clear(), "{target:?}: the mark is still there to show");
        assert!(!r.strict_refuses(), "{target:?}: too busy never stops Don't export");
        assert_eq!(r.blocking().count(), 0);
    }
}

#[test]
fn strict_still_refuses_another_mark_and_names_only_it() {
    let mut s = with_cycles(Target::Nes2A03, vec![FRAME_CYCLES + 1]);
    // A studio track (no channel) is C-03: a mark that does block.
    s.tracks.push(checker::Track::new("Pad", VoiceKind::Pulse, None));
    let r = checker::check(&s);
    assert!(r.of(Rule::S03).any(|f| f.severity == Severity::Mark));
    assert!(r.strict_refuses());
    let blocking: Vec<Rule> = r.blocking().map(|f| f.rule).collect();
    assert!(blocking.contains(&Rule::C03) && !blocking.contains(&Rule::S03), "{blocking:?}");
    assert_eq!(r.marks().count(), blocking.len() + 1, "the too-busy mark is still counted");
}

#[test]
fn a_frame_within_the_limit_has_no_mark() {
    let r = checker::check(&with_cycles(Target::Nes2A03, vec![FRAME_CYCLES]));
    assert_eq!(r.marks().count(), 0);
    assert!(r.is_clear() && !r.strict_refuses());
}
