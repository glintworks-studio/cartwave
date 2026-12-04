//! The hardware target and its channels (phase A spec §2, format v12).
//!
//! A project has one **target**: the console its hardware export plays on
//! (`None`, NES (2A03), Famicom + VRC6). Each track may play on one of the
//! target's **channels** (`Lane::channel`, 0..`CHANNELS`); a track with no
//! channel is a **studio track**. Before format 12 these were the hardware
//! profile and the track's lock: the same values under new names, so every
//! old project opens and sounds exactly as before (spec §4).
//!
//! This module is the model's stable vocabulary for the checker (T44), the
//! engine and the exporters: the target, its channels and their file keys.

/// The console channels, in the driver's lane order: the 2A03's five, then
/// the VRC6's three (`chip::driver::LANE_*`).
pub const CHANNELS: usize = chip::driver::LANES;

/// Each channel's key in the project file (format 7 on; `channel` from
/// format 12, `lock` before).
pub const CHANNEL_KEYS: [&str; CHANNELS] = ["2a03_p1", "2a03_p2", "2a03_tri", "2a03_noise", "2a03_dpcm", "vrc6_p1", "vrc6_p2", "vrc6_saw"];

/// The channel with file key `key`.
pub fn channel_of_key(key: &str) -> Option<usize> {
    CHANNEL_KEYS.iter().position(|k| *k == key)
}

/// Channel `c`'s file key.
pub fn channel_key(c: usize) -> &'static str {
    CHANNEL_KEYS[c.min(CHANNELS - 1)]
}

/// The hardware target (format 12; the "hardware profile" before, with the
/// same three values and file keys).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    /// None (studio only): no console channels; every track is a studio track.
    None,
    /// NES (2A03): Pulse 1, Pulse 2, Triangle, Noise, DPCM.
    Nes2A03,
    /// Famicom + VRC6: the 2A03's five plus VRC6 Pulse 1, Pulse 2 and Saw.
    FamicomVrc6,
}

impl Target {
    pub const ALL: [Target; 3] = [Target::None, Target::Nes2A03, Target::FamicomVrc6];

    pub fn label(self) -> &'static str {
        match self {
            Target::None => "None (studio only)",
            Target::Nes2A03 => "NES (2A03)",
            Target::FamicomVrc6 => "Famicom + VRC6",
        }
    }

    /// Whether the target has console channel `c` (0..`CHANNELS`).
    pub fn has_channel(self, c: usize) -> bool {
        match self {
            Target::None => false,
            Target::Nes2A03 => c < chip::driver::LANE_V1,
            Target::FamicomVrc6 => c < CHANNELS,
        }
    }

    /// The target's channels of voice type `v`, in order (C-01).
    pub fn channels_of(self, v: chip::voice::VoiceKind) -> impl Iterator<Item = usize> {
        (0..CHANNELS).filter(move |&c| self.has_channel(c) && chip::voice::VoiceKind::of_lane(c) == v)
    }

    /// The console's VRC6 is plugged in.
    pub fn vrc6(self) -> bool {
        self == Target::FamicomVrc6
    }

    /// The file key (`target` from format 12, `profile` in 7–11).
    pub fn key(self) -> &'static str {
        match self {
            Target::None => "none",
            Target::Nes2A03 => "nes",
            Target::FamicomVrc6 => "famicom+vrc6",
        }
    }

    /// The target with file key `key`.
    pub fn of_key(key: &str) -> Option<Target> {
        Target::ALL.into_iter().find(|t| t.key() == key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip_and_channels_match_the_driver() {
        for t in Target::ALL {
            assert_eq!(Target::of_key(t.key()), Some(t));
        }
        assert_eq!(Target::of_key("vrc6"), None);
        for (c, k) in CHANNEL_KEYS.iter().enumerate() {
            assert_eq!((channel_of_key(k), channel_key(c)), (Some(c), *k));
        }
        assert_eq!((0..CHANNELS).filter(|&c| Target::Nes2A03.has_channel(c)).count(), 5);
        assert_eq!((0..CHANNELS).filter(|&c| Target::FamicomVrc6.has_channel(c)).count(), 8);
        assert!(!(0..CHANNELS).any(|c| Target::None.has_channel(c)));
    }
}
