//! A track's index and a console channel as two types (T14).
//!
//! Both were a plain `usize` called `lane`: a track's row in
//! `Arrangement::lanes` (top = 0), and the console channel (0..8,
//! `chip::driver::LANE_*`) whose controls and registers it uses. They agree
//! only for the legacy layout (every track locked to its own channel, in
//! order); a studio track, or any track after an insert, a move or a delete,
//! has an index that says nothing about its channel. The types keep the two
//! apart where functions take or return one of them.
//!
//! The stored fields stay plain (`Clip::lane`, `Lane::lock`) and so does
//! everything the project file and the chip crate see: the types are made at
//! that boundary and taken apart with `.0` there.

/// A track's row in `Arrangement::lanes` (top = 0).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TrackIx(pub usize);

/// A console channel: the driver's lane row (0..8, `chip::driver::LANE_*`),
/// which picks a track's controls, their ranges and its register layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Chan(pub usize);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Arrangement;
    use chip::driver::{LANE_P1, LANE_SAW, LANE_TRI};
    use chip::voice::VoiceKind;

    /// A studio track's channel is its type's first channel, whatever its
    /// row; a locked track's is the one it is locked to.
    #[test]
    fn a_tracks_channel_is_not_its_index() {
        let mut a = Arrangement::empty();
        let n = a.lanes.len();
        let id = a.lanes.iter().map(|l| l.id).max().unwrap_or(0) + 1;
        a.lanes.push(crate::state::Lane::studio(id, VoiceKind::Pulse, "Lead".into(), a.lanes[0].color));
        assert_eq!(a.lanes[n].layout_chan(), Chan(LANE_P1));
        assert_eq!(a.channel_of(TrackIx(n)), Some(Chan(LANE_P1)));
        assert_eq!(a.channel_of(TrackIx(LANE_TRI)), Some(Chan(LANE_TRI)));
        assert_eq!(a.channel_of(TrackIx(n + 1)), None);
        // The plain number stays for the file's boundary, and agrees.
        assert_eq!(a.lanes[LANE_SAW].chan(), a.lanes[LANE_SAW].layout_chan().0);
    }
}
