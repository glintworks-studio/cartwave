//! The words the player's ca65 source carries (EE1): the registers' equate
//! names, the song header's names, and the comment on each zero-page byte,
//! RAM byte, lane field and routine. They describe [`engine`](super::engine)
//! and live next to it; `ui::game_code` prints them into the exported
//! `.s` file, which only a game's assembler reads.
//!
//! Static text only: no allocation.

use super::engine::Header;

/// The 6502's registers the player writes by address, with their names in
/// the source (NESdev's [APU registers](https://www.nesdev.org/wiki/APU_registers)
/// and [VRC6 audio](https://www.nesdev.org/wiki/VRC6_audio)).
pub const REGISTERS: [(u16, &str, &str); 13] = [
    (0x4000, "PULSE1_CTRL", "pulse 1 duty and volume; + 4 x channel: that channel's first register"),
    (0x4001, "PULSE1_SWEEP", "pulse 1 sweep"),
    (0x4002, "PULSE1_LO", "pulse 1 period, low byte"),
    (0x4003, "PULSE1_HI", "pulse 1 period, high bits and length"),
    (0x4005, "PULSE2_SWEEP", "pulse 2 sweep"),
    (0x4008, "TRI_LINEAR", "triangle linear counter"),
    (0x4010, "DMC_FREQ", "DMC rate and loop flag"),
    (0x4011, "DMC_RAW", "DMC output level"),
    (0x4012, "DMC_START", "DMC sample address / 64"),
    (0x4013, "DMC_LEN", "DMC sample length / 16"),
    (0x4015, "APU_STATUS", "channel enables"),
    (0x4017, "APU_FRAME", "frame counter mode"),
    (0x9003, "VRC6_FREQ_CTRL", "VRC6 frequency control"),
];

/// The build's name in the source's first line, and what its lanes are.
pub fn build_line(vrc6: bool) -> (&'static str, &'static str) {
    if vrc6 {
        ("VRC6", "eight lanes: the 2A03's five, then the VRC6's pulse 1, pulse 2 and saw")
    } else {
        ("2A03", "five lanes: pulse 1, pulse 2, triangle, noise, DMC")
    }
}

/// The song header's fields for this build, in offset order:
/// (offset, equate name, comment).
pub fn header_fields(vrc6: bool) -> impl Iterator<Item = (u16, &'static str, &'static str)> {
    let h = Header::new(vrc6);
    // (offset, name, comment, VRC6 build only)
    let all = [
        (h.spl, "H_STREAM_LO", "per lane: the event stream's address, low bytes (INIT)", false),
        (h.sph, "H_STREAM_HI", "per lane: high bytes, 0: the lane is silent (INIT)", false),
        (h.pt_pulse, "H_PULSE_PERIODS", "the pulse period table: its low and high bytes' addresses (INIT)", false),
        (h.pt_tri, "H_TRIANGLE_PERIODS", "the triangle period table, the same way (INIT)", false),
        (h.level, "H_LEVEL", "per lane: the channel volume (from here on, read every frame at cw_hdr)", false),
        (h.mode, "H_MODE", "per lane: the envelope mode bits", false),
        (h.duty, "H_DUTY", "per lane: the duty bits (noise: the mode bit; DMC: loop)", false),
        (h.sweep, "H_SWEEP", "per lane: the sweep byte", false),
        (h.pt_pulse_first, "H_PULSE_FIRST", "the pulse period table's first note", false),
        (h.pt_tri_first, "H_TRIANGLE_FIRST", "the triangle period table's first note", false),
        (h.pt_v6, "H_VRC6_PERIODS", "the VRC6 pulse period table: addresses, first note", true),
        (h.pt_saw, "H_SAW_PERIODS", "the saw period table, the same way", true),
        (h.sawt, "H_SAW_RATES", "the saw's rate rows", true),
        (h.samp, "H_SAMPLES", "per DPCM sample: rate, address, length (read at a DMC note-on)", false),
    ];
    all.into_iter().filter(move |f| vrc6 || !f.3).map(|(at, name, what, _)| (at, name, what))
}

/// A zero-page name's comment in the source (`ZP_NAMES`).
pub fn zp_word(name: &str) -> &'static str {
    match name {
        "ptr" => "the event stream being read",
        "ip" => "the lane's instrument",
        "ppl" => "the pulse period table: its low bytes' address",
        "pph" => "... its high bytes' address",
        "ptl" => "the triangle period table: its low bytes' address",
        "pth" => "... its high bytes' address",
        "t0" | "t1" => "scratch",
        "t2" => "scratch; a note-on was read this frame",
        "dirty" => "what moved this frame: 1 control byte, 2 period, $80 period as written",
        _ => "",
    }
}

/// A RAM global's comment in the source (`GLOBAL_NAMES`).
pub fn ram_word(name: &str) -> &'static str {
    match name {
        "fvol" => "this frame's volume macro value",
        "farp" => "this frame's arpeggio offset",
        "fduty" => "this frame's duty value",
        "nlo" => "the period being worked out: low byte",
        "nhi" => "... high byte",
        _ => "",
    }
}

/// A lane field's comment in the source (`FIELD_NAMES`).
pub fn field_word(name: &str) -> &'static str {
    match name {
        "spl" => "the event stream's position, low byte",
        "sph" => "... high byte",
        "wait" => "frames left to wait",
        "on" => "a note is sounding (or its release tail)",
        "want" => "the note is held (0: released)",
        "rel" => "0 held, 2 released (picks the sequence's stop and jump)",
        "pitch" => "the note (DMC: the sample)",
        "vol" => "the note's volume (VRC6 saw: its rate row)",
        "ipl" => "the instrument's address, low byte",
        "iph" => "... high byte",
        "pv" => "volume sequence position",
        "pa" => "arpeggio sequence position",
        "pd" => "duty sequence position",
        "hold" => "arpeggio speed counter",
        "ctl" => "the control byte, as last worked out",
        "unused" => "not used (kept so the fields stay in place)",
        "plo" => "the period, as last worked out: low byte",
        "phi" => "... high byte ($FF: none)",
        "valid" => "which shadows hold what was written; the marks for the next flush",
        "pp" => "pitch macro position",
        "acl" => "the pitch macro's sum (1/16 semitones), or the envelope's address: low",
        "ach" => "... high",
        "pb" => "vibrato phase",
        "frz" => "sequences that cannot move until a release or note-on",
        _ => "",
    }
}

/// The comment above a routine, in our words.
pub fn routine_comment(name: &str, vrc6: bool) -> Option<&'static str> {
    Some(match name {
        "cw_init" => "INIT: the power-up writes (all channels on, the frame counter in 4-step\nmode with its IRQ off, the sweeps off, the triangle silent), every lane's\nstate cleared, each lane's event stream and the period tables' addresses\ncopied from the song's header. Then it works out frame 0, which the first\ncw_play writes.",
        "cw_play" => {
            if vrc6 {
                "PLAY, once per frame. First the flush: every register the last frame\nmarked, in one burst, lane by lane (per lane its control byte, sweep,\nperiod low, period high), each value from the lane's shadows. The 2A03's\nchannels are written at $4000 + 4 x channel, the VRC6's through a pointer\nto $9000, $A000 or $B000. Nothing marked: straight to the next frame."
            } else {
                "PLAY, once per frame. First the flush: every register the last frame\nmarked, in one burst, lane by lane (per lane its control byte, sweep,\nperiod low, period high), each value from the lane's shadows, at\n$4000 + 4 x channel; the DMC's note-on is its six writes. Nothing marked:\nstraight to the next frame."
            }
        }
        "play_compute" => "The next frame, every lane in order (X = the lane). Nothing is written\nhere: the lanes update their shadows and marks for the next flush.",
        "lane" => "One lane (X). A lane with no events does nothing. While it waits, only\nits macros move; else it reads its events.",
        "lane_read" => "The lane's events, up to a wait, a note or the end.",
        "read_event" => "One event byte: a note (below $80), release, instrument, volume, wait,\nhold, loop, or the end (which is read again every frame).",
        "ev_save" => "The stream moves on by Y; then the frame goes on without a note-on.",
        "update" => "No note-on this frame: the macros step on while the note is held; once\nreleased, the release tail plays out, then the note-off.",
        "note_on" => "A note-on: the macros start again from their first step, the shadows\nare forgotten, and the lane's registers are worked out in full.",
        "advance" => "Every macro one frame on (volume, arpeggio and its speed, duty, vibrato,\npitch, or the note's envelope). DIRTY says which outputs may change.",
        "release" => "The note is released: each sequence jumps to its release point.",
        "relpos" => "One sequence's release point, if it has one.",
        "tail_done" => "Is the release tail over (the volume sequence has finished)? Carry set: yes.",
        "apply" => "This frame's registers for the lane, by its channel: each new value goes\nto the lane's shadow and is marked for the flush only when it changed.",
        "apply_vrc6" => "The VRC6's pulses and saw: like the 2A03's pulse without a sweep; the\nperiod's high byte carries the enable bit.",
        "frame_volume" => "The volume macro's value for this frame, to fvol (15 without one).",
        "volbits" => "The control byte's envelope bits and volume for pulse and noise: the\nnote's volume times the macro's, scaled by the channel volume.",
        "vperiod" => "The period under vibrato, from the instrument's table: one row per\nvibrato phase, one entry per note. Carry set: none.",
        "pperiod" => "The period under the pitch macro, from the instrument's table at\n32 x (note + arpeggio - first) + 2 x sum. Carry set: none.",
        "speriod" => "The period from the instrument's own table (A = its flags). Carry set: none.",
        "eperiod" => "The period from the note's envelope, one entry per frame since the\nnote-on; an entry may send the pointer back (a loop). Carry set: none.",
        "wperiod" => "The period to the lane's shadows (Y = 4 x channel): the low byte when it\nchanged, the high byte only when its bits changed (rewriting it clicks).",
        "note_off" => "Note-off: the channel goes silent (a looping DMC sample is stopped),\nthe lane's macro state and shadows are forgotten.",
        "wmark" => "Marks a register to write (A = its bit) for the next flush.",
        "scale_table" => "The volume table: entry a x 16 + b is volume a scaled by volume b, as\nthe editor's mixer rounds it.",
        "flush_dmc_note_on" => "The DMC's note-on: rate, start level, address, length, then a restart.",
        "flush_vrc6" => "The VRC6's lanes (X = 5-7), through a pointer in t1/t2 to $9000, $A000\nor $B000.",
        "times4" => "Each 2A03 channel's first register, less $4000.",
        "vrc6_page" => "The VRC6 channels' register pages ($90, $A0, $B0).",
        _ => return None,
    })
}
