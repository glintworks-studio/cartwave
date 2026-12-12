//! MIDI export (Studio | NES spec §6.4, SN8): the file's format, the two
//! choices of notes, the round trip through Start from a MIDI file, and an
//! external check: every exported file is read by a second, stricter MIDI
//! reader written here from the SMF 1.0 spec, independent of `ui::midi`.

use std::sync::Arc;

use ui::automation::{AutoOwner, Envelope, Pt};
use ui::file::Project;
use ui::midi;
use ui::midi_export::{self, Notes};
use ui::midi_tracks::{self, PlannedPart};
use ui::notes::{Note, NoteFx};
use ui::parts::Role;
use ui::state::{Clip, Target, PPQ, TICKS_PER_BAR};
use ui::theme::tokens::Rgba;
use ui::voices::{self, Assignment};

// ───────────────────────── Making a song from a MIDI file ─────────────────────────

/// One track of a test file: name, MIDI channel (0-based), notes (start,
/// length, pitch) at 96 PPQ.
struct Tr {
    name: &'static str,
    ch: u8,
    notes: Vec<(u32, u32, u8)>,
}

fn var(mut v: u32) -> Vec<u8> {
    let mut out = vec![(v & 0x7F) as u8];
    v >>= 7;
    while v > 0 {
        out.insert(0, (v & 0x7F) as u8 | 0x80);
        v >>= 7;
    }
    out
}

/// A Type 1 file at 96 PPQ with a 132 BPM tempo in its first track.
fn smf(tracks: &[Tr]) -> Vec<u8> {
    let mut f = b"MThd".to_vec();
    f.extend(6u32.to_be_bytes());
    f.extend(1u16.to_be_bytes());
    f.extend((tracks.len() as u16).to_be_bytes());
    f.extend(96u16.to_be_bytes());
    for (k, t) in tracks.iter().enumerate() {
        let mut ev = vec![0x00, 0xFF, 0x03, t.name.len() as u8];
        ev.extend(t.name.as_bytes());
        if k == 0 {
            let us = (60_000_000.0f64 / 132.0).round() as u32;
            ev.extend([0x00, 0xFF, 0x51, 0x03]);
            ev.extend(&us.to_be_bytes()[1..]);
        }
        let mut evs: Vec<(u32, bool, u8, u8)> = Vec::new();
        for (i, &(s, l, p)) in t.notes.iter().enumerate() {
            let vel = [100, 64, 127, 30][i % 4];
            evs.push((s, true, p, vel));
            evs.push((s + l, false, p, 0));
        }
        evs.sort_by_key(|e| (e.0, e.1));
        let mut now = 0;
        for (tick, on, p, v) in evs {
            ev.extend(var(tick - now));
            now = tick;
            ev.extend([if on { 0x90 } else { 0x80 } | t.ch, p, v]);
        }
        ev.extend([0x00, 0xFF, 0x2F, 0x00]);
        f.extend(b"MTrk");
        f.extend((ev.len() as u32).to_be_bytes());
        f.extend(ev);
    }
    f
}

fn line(n: u32, pitches: &[u8]) -> Vec<(u32, u32, u8)> {
    (0..n).map(|i| (i * 96, 96, pitches[i as usize % pitches.len()])).collect()
}

fn chords(n: u32, pitches: &[u8]) -> Vec<(u32, u32, u8)> {
    (0..n).flat_map(|i| pitches.iter().map(move |&p| (i * 96, 96, p))).collect()
}

fn tr(name: &'static str, ch: u8, notes: Vec<(u32, u32, u8)>) -> Tr {
    Tr { name, ch, notes }
}

/// Screen 6's file (SN3's test): 7 parts, two with chords, two drum parts.
fn seven() -> Vec<Tr> {
    vec![
        tr("Lead", 0, line(40, &[76, 79, 81, 84])),
        tr("Counter melody", 1, line(30, &[67, 69, 72, 64])),
        tr("Bass", 2, line(24, &[36, 43, 38, 41])),
        tr("Piano chords", 3, chords(12, &[60, 64, 67])),
        tr("Strings", 4, chords(6, &[55, 59, 62, 65])),
        tr("Drum kit", 9, line(64, &[36, 38, 42, 42, 46, 49, 45, 76])),
        tr("Kick and snare", 9, line(16, &[36, 38])),
    ]
}

/// Start from a MIDI file, as the app does it (`AppState::new_from_midi`
/// without the table): the plan in the file's meter map, the voice rule,
/// the new song in that map (MT6).
fn start_from(bytes: &[u8], console: Target) -> Project {
    let song = midi::parse(bytes).expect("the file parses");
    let meter = song.meter();
    let parts: Vec<PlannedPart> = midi_tracks::plan_in(&song, &meter);
    let assign = Assignment::new(&parts, console, &[]);
    let mut col = |_| Rgba::hex(0x4FA8E0);
    voices::new_project_in(&parts, &assign, song.bpm, meter, &mut col).0
}

fn song() -> Project {
    start_from(&smf(&seven()), Target::Nes2A03)
}

/// A part as the round trip compares it: name, role, voice type, channel,
/// and its clips (start, length, notes: start, length, pitch, volume).
type Seen = (String, Option<Role>, chip::voice::VoiceKind, Option<usize>, Vec<(u32, u32, Vec<(u32, u32, u8, Option<u8>)>)>);

fn parts_of(p: &Project) -> Vec<Seen> {
    let a = &p.arrangement;
    a.lanes
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let clips = a.clips.iter().filter(|c| c.lane == i).map(|c| (c.start_ticks, c.len_ticks, c.notes.iter().map(|n| (n.start, n.len, n.pitch, n.volume)).collect())).collect();
            (l.name.clone(), l.role, l.voice, l.channel, clips)
        })
        .collect()
}

// ───────────────────────── The second reader ─────────────────────────

/// What the second reader saw in a file.
#[derive(Debug, Default)]
struct Smf {
    format: u16,
    division: u16,
    tracks: Vec<Track>,
}

#[derive(Debug, Default)]
struct Track {
    name: Option<String>,
    /// (tick, microseconds per quarter note)
    tempos: Vec<(u64, u32)>,
    /// (numerator, denominator power, clocks per click, 32nds per quarter)
    meters: Vec<(u8, u8, u8, u8)>,
    /// (channel, program)
    programs: Vec<(u8, u8)>,
    /// (start, end, channel, pitch, velocity), in note-on order
    notes: Vec<(u64, u64, u8, u8, u8)>,
}

impl Track {
    fn channels(&self) -> Vec<u8> {
        let mut c: Vec<u8> = self.notes.iter().map(|n| n.2).collect();
        c.sort();
        c.dedup();
        c
    }

    /// The most notes sounding at once.
    fn poly(&self) -> usize {
        let mut most = 0;
        for n in &self.notes {
            most = most.max(self.notes.iter().filter(|m| m.0 <= n.0 && m.1 > n.0).count());
        }
        most
    }
}

/// A strict reader: every chunk length must match, every track must end with
/// End of Track exactly at its chunk's end, no running status is assumed
/// unless the data says so, every note-on must be closed by a note-off.
fn read(b: &[u8]) -> Result<Smf, String> {
    let mut i = 0usize;
    let take = |n: usize, i: &mut usize| -> Result<Vec<u8>, String> {
        let s = b.get(*i..*i + n).ok_or(format!("short at {i}"))?.to_vec();
        *i += n;
        Ok(s)
    };
    let be = |s: &[u8]| s.iter().fold(0u64, |a, &x| a << 8 | x as u64);
    if take(4, &mut i)? != b"MThd" {
        return Err("no MThd".into());
    }
    if be(&take(4, &mut i)?) != 6 {
        return Err("header length is not 6".into());
    }
    let format = be(&take(2, &mut i)?) as u16;
    let ntrk = be(&take(2, &mut i)?) as usize;
    let division = be(&take(2, &mut i)?) as u16;
    let mut out = Smf { format, division, tracks: Vec::new() };
    for _ in 0..ntrk {
        if take(4, &mut i)? != b"MTrk" {
            return Err(format!("track {} has no MTrk", out.tracks.len()));
        }
        let len = be(&take(4, &mut i)?) as usize;
        let body = take(len, &mut i)?;
        out.tracks.push(read_track(&body)?);
    }
    if i != b.len() {
        return Err(format!("{} bytes after the last track", b.len() - i));
    }
    Ok(out)
}

fn read_track(b: &[u8]) -> Result<Track, String> {
    let mut t = Track::default();
    let mut i = 0usize;
    let mut tick = 0u64;
    let mut running: Option<u8> = None;
    let mut open: Vec<(u8, u8, u64, u8, usize)> = Vec::new();
    let byte = |i: &mut usize| -> Result<u8, String> {
        let v = *b.get(*i).ok_or("track ends inside an event")?;
        *i += 1;
        Ok(v)
    };
    let vlq = |i: &mut usize| -> Result<u64, String> {
        let mut v = 0u64;
        for _ in 0..4 {
            let x = byte(i)?;
            v = v << 7 | (x & 0x7F) as u64;
            if x & 0x80 == 0 {
                return Ok(v);
            }
        }
        Err("a variable-length number longer than 4 bytes".into())
    };
    loop {
        tick += vlq(&mut i)?;
        let first = byte(&mut i)?;
        let status = if first & 0x80 != 0 {
            first
        } else {
            i -= 1;
            running.ok_or("running status with no status before")?
        };
        match status {
            0xFF => {
                let kind = byte(&mut i)?;
                let len = vlq(&mut i)? as usize;
                let d = b.get(i..i + len).ok_or("meta past the track end")?.to_vec();
                i += len;
                match kind {
                    0x2F => {
                        if i != b.len() {
                            return Err("End of Track before the chunk's end".into());
                        }
                        if !open.is_empty() {
                            return Err(format!("{} notes never end", open.len()));
                        }
                        return Ok(t);
                    }
                    0x03 => t.name = Some(String::from_utf8(d).map_err(|_| "a name that isn't UTF-8")?),
                    0x51 if len == 3 => t.tempos.push((tick, (d[0] as u32) << 16 | (d[1] as u32) << 8 | d[2] as u32)),
                    0x58 if len == 4 => t.meters.push((d[0], d[1], d[2], d[3])),
                    0x51 | 0x58 => return Err("a tempo or meter of the wrong length".into()),
                    _ => {}
                }
                running = None;
            }
            0xF0 | 0xF7 => {
                let len = vlq(&mut i)? as usize;
                i += len;
                running = None;
            }
            s if (0x80..0xF0).contains(&s) => {
                running = Some(s);
                let ch = s & 0x0F;
                let d1 = byte(&mut i)?;
                if d1 & 0x80 != 0 {
                    return Err("a data byte with its top bit set".into());
                }
                match s & 0xF0 {
                    0xC0 => t.programs.push((ch, d1)),
                    0xD0 => {}
                    kind => {
                        let d2 = byte(&mut i)?;
                        if d2 & 0x80 != 0 {
                            return Err("a data byte with its top bit set".into());
                        }
                        let off = kind == 0x80 || (kind == 0x90 && d2 == 0);
                        if off {
                            let k = open.iter().position(|o| o.0 == ch && o.1 == d1).ok_or(format!("a note-off with no note at {tick}"))?;
                            let o = open.remove(k);
                            if tick <= o.2 {
                                return Err(format!("a note of no length at {tick}"));
                            }
                            t.notes[o.4].1 = tick;
                        } else if kind == 0x90 {
                            if open.iter().any(|o| o.0 == ch && o.1 == d1) {
                                return Err(format!("pitch {d1} starts again while it sounds, at {tick}"));
                            }
                            open.push((ch, d1, tick, d2, t.notes.len()));
                            t.notes.push((tick, 0, ch, d1, d2));
                        }
                    }
                }
            }
            _ => return Err(format!("status {status:#x}")),
        }
        if i >= b.len() {
            return Err("no End of Track".into());
        }
    }
}

fn names(f: &Smf) -> Vec<String> {
    f.tracks.iter().skip(1).map(|t| t.name.clone().unwrap_or_default()).collect()
}

// ───────────────────────── The tests ─────────────────────────

#[test]
fn the_file_is_type_1_at_960_ppq_with_tempo_meter_and_one_named_track_per_part() {
    let p = song();
    let bytes = midi_export::write(&p, Notes::Written);
    let f = read(&bytes).expect("the second reader reads it");
    assert_eq!((f.format, f.division), (1, 960));
    assert_eq!(f.tracks.len(), 1 + p.arrangement.lanes.len());
    // Track 0: the tempo and 4/4, no notes.
    let t0 = &f.tracks[0];
    assert!(t0.notes.is_empty());
    assert_eq!(t0.meters, [(4, 2, 24, 8)]);
    assert_eq!(t0.tempos.len(), 1);
    let bpm = 60e6 / t0.tempos[0].1 as f64;
    assert!((bpm - p.bpm as f64).abs() < 0.01, "{bpm} {}", p.bpm);
    // One track per part, in order, named as the part.
    let lanes: Vec<String> = p.arrangement.lanes.iter().map(|l| l.name.clone()).collect();
    assert_eq!(names(&f), lanes);
    assert_eq!(names(&f), ["Lead", "Counter melody", "Bass", "Piano chords", "Strings", "Drum kit", "Kick and snare"]);
    // Each part on its own channel; the Drums on channel 10, nobody else.
    let chans: Vec<Vec<u8>> = f.tracks.iter().skip(1).map(Track::channels).collect();
    assert!(chans.iter().all(|c| c.len() == 1), "{chans:?}");
    let chans: Vec<u8> = chans.iter().map(|c| c[0]).collect();
    assert_eq!(chans, [0, 1, 2, 3, 4, 9, 5]);
    assert_eq!(p.arrangement.lanes[5].role, Some(Role::Drums));
    // The Samples part says it is percussion (the import reads it back as a drum part).
    assert_eq!(p.arrangement.lanes[6].role, Some(Role::Samples));
    assert_eq!(f.tracks[7].programs, [(5, midi_export::SAMPLES_PROGRAM)]);
    assert!(voices::is_percussion_program(midi_export::SAMPLES_PROGRAM));
    // Drums are written as General MIDI keys.
    let keys: std::collections::BTreeSet<u8> = f.tracks[6].notes.iter().map(|n| n.3).collect();
    assert_eq!(keys.into_iter().collect::<Vec<_>>(), [36, 38, 42, 45, 46, 49, 76]);
}

#[test]
fn channels_skip_10_and_go_round_after_16() {
    let mut p = Project::new_empty();
    let a = &mut p.arrangement;
    a.lanes.clear();
    for _ in 0..20 {
        let n = a.lanes.len();
        let i = a.insert_track(n, chip::voice::VoiceKind::Pulse, Rgba::hex(0x4FA8E0));
        a.lanes[i].role = Some(Role::Melody);
    }
    a.lanes[3].role = Some(Role::Drums);
    let c = midi_export::channels(a);
    assert_eq!(c[..12], [0, 1, 2, 9, 3, 4, 5, 6, 7, 8, 10, 11]);
    assert_eq!(c[16..], [0, 1, 2, 3]);
    assert!(c.iter().enumerate().all(|(i, &ch)| (ch == 9) == (i == 3)));
}

#[test]
fn the_tempo_map_is_written() {
    let mut p = song();
    let key = (AutoOwner::Main, "song.tempo".to_string());
    // 90 BPM, a jump to 140 at bar 3, then a ramp down to 70 at bar 5.
    let bar = TICKS_PER_BAR;
    *p.arrangement.automation.edit(&key) = Envelope::new(vec![Pt::new(0, 90.0), Pt::new(2 * bar, 90.0), Pt::new(2 * bar, 140.0), Pt::new(3 * bar, 140.0), Pt::new(5 * bar, 70.0)]);
    let f = read(&midi_export::write(&p, Notes::Written)).unwrap();
    let t = &f.tracks[0].tempos;
    let bpm = |us: u32| 60e6 / us as f64;
    assert_eq!(t[0].0, 0);
    assert!((bpm(t[0].1) - 90.0).abs() < 0.01, "{t:?}");
    let jump = t.iter().find(|e| e.0 == 2 * bar as u64).expect("a tempo at the jump");
    assert!((bpm(jump.1) - 140.0).abs() < 0.01);
    // The ramp: steps going down, ticks rising, ending near 70.
    let ramp: Vec<&(u64, u32)> = t.iter().filter(|e| e.0 >= 3 * bar as u64).collect();
    assert!(ramp.len() > 4, "{ramp:?}");
    assert!(ramp.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 < w[1].1), "{ramp:?}");
    assert!((bpm(ramp.last().unwrap().1) - 70.0).abs() < 0.5, "{ramp:?}");
    assert!(t.windows(2).all(|w| w[0].0 < w[1].0));
}

#[test]
fn the_notes_you_wrote_keep_chords_overlaps_and_velocities() {
    let p = song();
    let f = read(&midi_export::write(&p, Notes::Written)).unwrap();
    // Piano chords (Studio only under the NES) and Strings: every chord note.
    assert_eq!(f.tracks[4].notes.len(), 36);
    assert_eq!(f.tracks[4].poly(), 3);
    assert_eq!(f.tracks[5].poly(), 4);
    // Every note of the song is in the file.
    let written: usize = p.arrangement.clips.iter().map(|c| c.notes.len()).sum();
    assert_eq!(f.tracks.iter().map(|t| t.notes.len()).sum::<usize>(), written);
    // Velocities: the note's volume read back (the import's map backwards).
    let lead = &p.arrangement.clips.iter().find(|c| c.lane == 0).unwrap().notes;
    let vels: Vec<u8> = f.tracks[1].notes.iter().map(|n| n.4).collect();
    assert_eq!(vels, lead.iter().map(|n| midi_export::velocity(n.volume)).collect::<Vec<_>>());
    assert!(vels.iter().collect::<std::collections::BTreeSet<_>>().len() >= 3, "{vels:?}");
    for v in 0..=15u8 {
        let back = ((midi_export::velocity(Some(v)) as u32 * 15 + 63) / 127).clamp(1, 15) as u8;
        assert_eq!(back, v.max(1), "volume {v}");
    }
    assert_eq!(midi_export::velocity(None), 100);
}

#[test]
fn a_kept_original_is_not_exported_the_part_as_it_is_now_is() {
    let mut p = song();
    // Keep Lead's notes as its original, then change the part.
    let lead = p.arrangement.clips.iter().position(|c| c.lane == 0).unwrap();
    let before = p.arrangement.clips[lead].notes.len();
    let kept = ui::parts::KeptClip { clip: p.arrangement.clips[lead].id, notes: p.arrangement.clips[lead].notes.clone() };
    let settings = ui::parts::KeptSettings::of(&p.arrangement.lanes[0]);
    p.arrangement.lanes[0].original = Some(ui::parts::Kept(Arc::new(ui::parts::Original { clips: vec![kept], settings, fixed: Vec::new() })));
    let c = Arc::make_mut(&mut p.arrangement.clips[lead]);
    c.notes.truncate(3);
    let f = read(&midi_export::write(&p, Notes::Written)).unwrap();
    assert_eq!(f.tracks.len(), 8, "no track for a kept original");
    assert_eq!(f.tracks[1].notes.len(), 3, "the part as it is now, not its {before} original notes");
}

/// A song where the NES has to change things: a chord on the Melody (on
/// Pulse 1), overlapping notes on the Bass (Triangle), two parts with no voice.
fn crowded_song() -> Project {
    let mut lead = line(16, &[72, 74, 76, 77]);
    lead.extend([(96, 192, 79), (480, 96, 84), (480, 96, 88)]);
    let mut bass = line(8, &[36, 38]);
    bass.extend([(48, 96, 31)]);
    let file = vec![
        tr("Lead", 0, lead),
        tr("Harm", 1, line(16, &[67, 69])),
        tr("Bass", 2, bass),
        tr("Third", 3, line(12, &[64, 65])),
        tr("Fourth", 4, chords(6, &[55, 59])),
        tr("Drum kit", 9, line(32, &[36, 38, 42])),
    ];
    start_from(&smf(&file), Target::Nes2A03)
}

#[test]
fn the_notes_the_nes_plays_are_one_at_a_time_and_leave_out_parts_with_no_voice() {
    let p = crowded_song();
    let a = &p.arrangement;
    let voiced: Vec<String> = a.lanes.iter().filter(|l| a.console(l, p.target).is_some()).map(|l| l.name.clone()).collect();
    let studio_only: Vec<String> = a.lanes.iter().filter(|l| a.console(l, p.target).is_none()).map(|l| l.name.clone()).collect();
    assert_eq!(studio_only.len(), 2, "two parts have no voice: {studio_only:?}");
    let written = read(&midi_export::write(&p, Notes::Written)).unwrap();
    assert!(written.tracks[1].poly() > 1, "the Melody has a chord as written");
    let f = read(&midi_export::write(&p, Notes::NesPlays)).unwrap();
    assert_eq!(names(&f), voiced, "only the parts with a voice, in order");
    for t in f.tracks.iter().skip(1) {
        assert_eq!(t.poly(), 1, "{:?}: one note at a time", t.name);
    }
    // Exactly what the console plays (the engine's own lanes), the last note
    // winning: the chord's last-sorted note and the cut notes.
    let snap = a.song_snapshot(p.target, 0);
    for (k, l) in a.lanes.iter().filter(|l| a.console(l, p.target).is_some()).enumerate() {
        let c = a.console(l, p.target).unwrap();
        let drums = midi_export::is_drums(l);
        let want: Vec<(u64, u64, u8)> = snap.lanes[c].iter().map(|n| (n.start as u64, n.end as u64, if drums { midi_export::drum_key(n.pitch) } else { n.pitch })).collect();
        let got: Vec<(u64, u64, u8)> = f.tracks[k + 1].notes.iter().map(|n| (n.0, n.1, n.3)).collect();
        assert_eq!(got, want, "{}", l.name);
    }
    // The same part keeps its channel in both files.
    let ch = |f: &Smf, name: &str| f.tracks.iter().find(|t| t.name.as_deref() == Some(name)).unwrap().channels();
    for n in &voiced {
        assert_eq!(ch(&f, n), ch(&written, n), "{n}");
    }
    assert_eq!(ch(&f, "Drum kit"), [9]);
}

#[test]
fn a_song_with_no_console_has_no_notes_the_nes_plays() {
    let p = start_from(&smf(&seven()), Target::None);
    let f = read(&midi_export::write(&p, Notes::NesPlays)).unwrap();
    assert_eq!(f.tracks.len(), 1, "the tempo track alone");
}

#[test]
fn round_trip_start_from_the_exported_file_gives_the_same_parts_names_roles_and_notes() {
    for (file, console) in [(seven(), Target::Nes2A03), (seven(), Target::FamicomVrc6), (seven(), Target::None)] {
        let p = start_from(&smf(&file), console);
        let bytes = midi_export::write(&p, Notes::Written);
        read(&bytes).expect("the second reader reads it");
        let q = start_from(&bytes, console);
        assert_eq!(parts_of(&q), parts_of(&p), "{console:?}");
        assert!((q.bpm - p.bpm).abs() < 0.01, "{} {}", q.bpm, p.bpm);
        assert_eq!(q.loop_end_ticks, p.loop_end_ticks);
        assert_eq!(q.arrangement.meter, p.arrangement.meter);
    }
    // The crowded song too (chords on a voiced part, overlaps, Studio only parts).
    let p = crowded_song();
    let q = start_from(&midi_export::write(&p, Notes::Written), Target::Nes2A03);
    assert_eq!(parts_of(&q), parts_of(&p));
}

#[test]
fn a_hand_written_song_round_trips_its_notes() {
    // Notes written in the app (no velocities set, notes past a clip's end,
    // two clips on one track).
    let mut p = Project::new_empty();
    p.bpm = 117.0;
    let a = &mut p.arrangement;
    a.lanes.clear();
    let i = a.insert_track(0, chip::voice::VoiceKind::Pulse, Rgba::hex(0x4FA8E0));
    a.lanes[i].name = "Tune".into();
    let n = |id, start, len, pitch, volume| Note { id, start, len, pitch, volume, fx: NoteFx::default() };
    a.clips.push(Arc::new(Clip::new(1, i, 0, TICKS_PER_BAR, "a".into(), vec![n(1, 0, PPQ, 60, None), n(2, PPQ, 4 * PPQ, 62, Some(9)), n(3, 5 * PPQ, PPQ, 64, None)])));
    a.clips.push(Arc::new(Clip::new(2, i, 2 * TICKS_PER_BAR, TICKS_PER_BAR, "b".into(), vec![n(1, 0, PPQ / 2, 67, Some(15))])));
    a.next_id = 3;
    let f = read(&midi_export::write(&p, Notes::Written)).unwrap();
    // The note past the clip's end isn't heard, so isn't written; the long one is cut at the clip's end.
    let got: Vec<(u64, u64, u8, u8)> = f.tracks[1].notes.iter().map(|n| (n.0, n.1, n.3, n.4)).collect();
    let (b, q) = (TICKS_PER_BAR as u64, PPQ as u64);
    assert_eq!(got, [(0, q, 60, 100), (q, b, 62, 76), (2 * b, 2 * b + q / 2, 67, 127)]);
    assert_eq!(names(&f), ["Tune"]);
}
