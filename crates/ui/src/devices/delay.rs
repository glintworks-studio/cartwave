//! Delay (audio effect; DC1 stub: the parameter table only, the DSP is
//! DC12's).
//!
//! From Live's Delay (manual 29.11): Sync with the time in sixteenths (4 is
//! one beat) or Time in ms (1 ms to 5 s, as in Live), Feedback, the band-pass
//! Filter (on/off, frequency, width), Ping Pong and Dry/Wet. Stereo Link,
//! per-channel times and offsets, Freeze, the LFO and the time-change modes
//! are left out. Ranges and defaults the manual doesn't give are ours:
//! 4 sixteenths, 250 ms, feedback 0…95 % (50; never 100, so repeats always
//! die away), filter on at 1000 Hz (50…18 000 Hz), width 0.5…9 octaves (3),
//! ping pong off, dry/wet 50 %.

use super::{Param, Unit};

pub const PARAMS: &[Param] = &[
    Param::switch("sync", "Sync", true),
    Param::number("sixteenths", "Time", 1.0, 16.0, 4.0, 1.0, Unit::Sixteenths),
    Param::number("time", "Time", 1.0, 5000.0, 250.0, 0.0, Unit::Ms),
    Param::number("feedback", "Feedback", 0.0, 95.0, 50.0, 0.0, Unit::Percent),
    Param::switch("filter", "Filter", true),
    Param::number("filter_freq", "Frequency", 50.0, 18000.0, 1000.0, 0.0, Unit::Hz),
    Param::number("filter_width", "Width", 0.5, 9.0, 3.0, 0.0, Unit::Octaves),
    Param::switch("ping_pong", "Ping Pong", false),
    Param::number("dry_wet", "Dry/Wet", 0.0, 100.0, 50.0, 0.0, Unit::Percent),
];
