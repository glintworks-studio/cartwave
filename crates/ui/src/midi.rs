//! Standard MIDI File parsing (format 0 and 1), written from the SMF spec:
//! the file's parts (track, channel, notes at 960 PPQ), its first tempo, its
//! track names and programs. The import that makes tracks of them is
//! `midi_tracks` and `voices` (File ▸ New from MIDI File…, a drop, Import).
//! `drum_pitch` maps GM drum keys onto all 16 of the noise kit's rows.

use crate::state::PPQ;

/// A note in song ticks: (start, end, pitch, velocity).
pub type Span = (u32, u32, u8, u8);
/// (track index, MIDI channel, notes).
pub type Part = (usize, u8, Vec<Span>);

/// A note in file order (absolute ticks at the file's resolution).
#[derive(Clone, Copy, Debug)]
struct RawNote {
    start: u64,
    end: u64,
    pitch: u8,
    vel: u8,
}

#[derive(Debug, Default)]
pub struct MidiSong {
    pub bpm: Option<f32>,
    /// (track index, channel 0..16, notes in song ticks at 960 PPQ)
    parts: Vec<Part>,
    pub track_names: Vec<String>,
    /// Tempo events in the file. Only the first is used (one song tempo).
    pub tempo_events: usize,
    /// Each (track index, channel)'s first program change (0..128): the
    /// voice rule reads a percussion program as a drum part (`voices.rs`).
    pub programs: Vec<(usize, u8, u8)>,
}

impl MidiSong {
    /// The first program of track `t`'s channel `ch`, if the file sets one.
    pub fn program(&self, t: usize, ch: u8) -> Option<u8> {
        self.programs.iter().find(|p| p.0 == t && p.1 == ch).map(|p| p.2)
    }
}

impl MidiSong {
    /// The file's parts: (track index, MIDI channel, notes at 960 PPQ).
    pub fn parts(&self) -> &[Part] {
        &self.parts
    }
}

struct Reader<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Reader<'a> {
    fn u8(&mut self) -> Result<u8, String> {
        let v = *self.b.get(self.i).ok_or("The MIDI file ends early.")?;
        self.i += 1;
        Ok(v)
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let s = self.b.get(self.i..self.i + n).ok_or("The MIDI file ends early.")?;
        self.i += n;
        Ok(s)
    }
    fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_be_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn var(&mut self) -> Result<u32, String> {
        let mut v = 0u32;
        for _ in 0..4 {
            let b = self.u8()?;
            v = (v << 7) | (b & 0x7F) as u32;
            if b & 0x80 == 0 {
                return Ok(v);
            }
        }
        Err("Bad variable-length number in the MIDI file.".into())
    }
}

pub fn parse(bytes: &[u8]) -> Result<MidiSong, String> {
    let mut r = Reader { b: bytes, i: 0 };
    if r.take(4)? != b"MThd" {
        return Err("Not a MIDI file (no MThd header).".into());
    }
    let hlen = r.u32()? as usize;
    let format = r.u16()?;
    let ntracks = r.u16()?;
    let division = r.u16()?;
    r.take(hlen.saturating_sub(6))?;
    if format > 1 {
        return Err(format!("MIDI format {format} isn't supported (only 0 and 1)."));
    }
    if division & 0x8000 != 0 {
        return Err("SMPTE-timed MIDI files aren't supported.".into());
    }
    let ppq = division.max(1) as u64;
    let mut song = MidiSong::default();
    for t in 0..ntracks as usize {
        // Skip unknown chunks.
        let (id, len) = loop {
            let id = r.take(4)?;
            let len = r.u32()? as usize;
            if id == b"MTrk" {
                break (id, len);
            }
            r.take(len)?;
        };
        let _ = id;
        let end = r.i + len;
        let mut tick = 0u64;
        let mut status = 0u8;
        // Open notes per (channel, pitch): start, velocity.
        let mut open: std::collections::HashMap<(u8, u8), (u64, u8)> = Default::default();
        let mut by_ch: [Vec<RawNote>; 16] = Default::default();
        let mut name = String::new();
        while r.i < end {
            tick += r.var()? as u64;
            let mut b = r.u8()?;
            if b < 0x80 {
                // Running status.
                r.i -= 1;
                b = status;
            }
            match b {
                0xFF => {
                    let kind = r.u8()?;
                    let len = r.var()? as usize;
                    let data = r.take(len)?;
                    match kind {
                        0x51 if len == 3 => song.tempo_events += 1,
                        _ => {}
                    }
                    match kind {
                        0x51 if len == 3 && song.bpm.is_none() => {
                            let us = ((data[0] as u32) << 16) | ((data[1] as u32) << 8) | data[2] as u32;
                            if us > 0 {
                                song.bpm = Some(60_000_000.0 / us as f32);
                            }
                        }
                        0x03 if name.is_empty() => name = String::from_utf8_lossy(data).trim().to_string(),
                        _ => {}
                    }
                }
                0xF0 | 0xF7 => {
                    let len = r.var()? as usize;
                    r.take(len)?;
                }
                _ if b >= 0x80 => {
                    status = b;
                    let ch = b & 0x0F;
                    match b & 0xF0 {
                        0x80 | 0x90 => {
                            let pitch = r.u8()? & 0x7F;
                            let vel = r.u8()? & 0x7F;
                            if let Some((s, v)) = open.remove(&(ch, pitch)) {
                                // A zero-length note (on and off on one tick, as drum
                                // triggers often are) still plays: one tick, one frame.
                                by_ch[ch as usize].push(RawNote { start: s, end: tick.max(s + 1), pitch, vel: v });
                            }
                            if b & 0xF0 == 0x90 && vel > 0 {
                                open.insert((ch, pitch), (tick, vel));
                            }
                        }
                        0xA0 | 0xB0 | 0xE0 => {
                            r.take(2)?;
                        }
                        0xC0 => {
                            let prog = r.u8()? & 0x7F;
                            if song.program(t, ch).is_none() {
                                song.programs.push((t, ch, prog));
                            }
                        }
                        0xD0 => {
                            r.take(1)?;
                        }
                        _ => return Err("Unknown MIDI event.".into()),
                    }
                }
                _ => return Err("Unknown MIDI event.".into()),
            }
        }
        // Notes still held when the track ends stop there (a missing
        // note-off is a common export bug; dropping them would lose notes).
        for ((ch, pitch), (s, v)) in open.drain() {
            by_ch[ch as usize].push(RawNote { start: s, end: tick.max(s + 1), pitch, vel: v });
        }
        r.i = end;
        song.track_names.push(name);
        let scale = |t: u64| (t.saturating_mul(PPQ as u64) / ppq).min(u32::MAX as u64) as u32;
        for (ch, notes) in by_ch.into_iter().enumerate() {
            if !notes.is_empty() {
                let mut v: Vec<_> = notes.iter().map(|n| (scale(n.start), scale(n.end), n.pitch, n.vel)).collect();
                v.sort_by_key(|n| (n.0, std::cmp::Reverse(n.2)));
                song.parts.push((t, ch as u8, v));
            }
        }
    }
    Ok(song)
}

/// GM drum key -> noise kit row pitch. All 16 rows (row `r` is pitch
/// `36 + 4r`, `RowKind::Noise`) are used, low to high in the Standard Kit's
/// zones: kick (rows 0-2), snare and toms (3-7), hat (8-10), open hat
/// (11-12), crash (13-15) (IN1, d-2026-12-09b-6; it used 7 rows).
pub fn drum_pitch(key: u8) -> u8 {
    match key {
        35 => 36,                 // acoustic bass drum
        36 => 40,                 // bass drum
        41 | 43 => 44,            // floor toms
        45 | 47 => 48,            // low toms
        48 | 50 => 52,            // high toms
        38 | 40 => 56,            // snares
        37 | 39 => 60,            // side stick, clap
        60..=66 => 64,            // bongos, congas, timbales
        44 => 68,                 // pedal hat
        42 => 72,                 // closed hat
        54 | 69 | 70 => 76,       // tambourine, cabasa, maracas
        56 | 80 | 81 => 80,       // cowbell, triangles
        46 => 84,                 // open hat
        51 | 53 | 59 => 88,       // rides, ride bell
        49 | 55 | 57 => 92,       // crashes, splash
        52 => 96,                 // china
        _ => 76,
    }
}
