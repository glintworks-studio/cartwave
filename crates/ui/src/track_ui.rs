//! Track commands in the app (BATCH4A_PROMPT.md §4.3): Insert, Duplicate,
//! Delete, reorder and the channel menu (phase A spec §2). Each is one undo
//! step.

use chip::voice::VoiceKind;
use vizia::prelude::*;

use crate::ids::{Chan, TrackIx};
use crate::state::{MenuAction, MenuItem};
use crate::warn::{Choice, WarnKind};
use crate::{tracks, AppState};

impl AppState {
    /// The track index commands act on: the first selected track, else the
    /// selected clip's, else the insert marker's.
    pub(crate) fn current_track(&self) -> usize {
        self.s.arrangement.with_untracked(|a| {
            a.track_sel.first().copied().or_else(|| a.first_selected().map(|c| c.lane)).unwrap_or(a.insert.1).min(a.lanes.len().saturating_sub(1))
        })
    }

    /// Insert Track: a new track of `kind` (default: the current track's
    /// type) below the current track, on the first free channel of its type
    /// under the target (spec §2; none free: a studio track), coloured by the
    /// Track and Clip Colors settings; it becomes the selected track.
    pub(crate) fn insert_track(&mut self, kind: Option<VoiceKind>) {
        let cur = self.current_track();
        let kind = kind.unwrap_or_else(|| self.s.arrangement.with_untracked(|a| a.lanes.get(cur).map_or(VoiceKind::Pulse, |l| l.voice)));
        let empty = self.s.arrangement.with_untracked(|a| a.lanes.is_empty());
        let at = if empty { 0 } else { cur + 1 };
        let color = self.new_track_color_at(at);
        let mut i = 0;
        let target = self.s.target.get_untracked();
        self.s.arrangement.update(|a| {
            i = a.insert_track_on(target, at, kind, color);
            a.track_sel = vec![i];
            a.selection.clear();
            a.insert.1 = i;
        });
        self.s.lane_sel.set(i);
        self.s.dials.set(self.dial_values(TrackIx(i)));
        self.commit();
        let (name, chan) = self.s.arrangement.with_untracked(|a| (a.lanes[i].name.clone(), a.lanes[i].channel));
        match chan {
            Some(c) => self.set_status(format!("Inserted \"{name}\" on the {}.", tracks::channel_name(c))),
            None => self.set_status(format!("Inserted the studio track \"{name}\".")),
        }
        if crate::dev::enabled() {
            eprintln!("dev: insert track {i} {kind:?} {name}");
        }
    }

    /// The tracks Duplicate / Delete Track act on: the selected tracks, else
    /// the current one.
    fn target_tracks(&self) -> Vec<usize> {
        let mut v = self.s.arrangement.with_untracked(|a| a.track_sel.clone());
        if v.is_empty() {
            v.push(self.current_track());
        }
        v.sort_unstable();
        v.dedup();
        v
    }

    pub(crate) fn duplicate_tracks(&mut self, only: Option<usize>) {
        let targets = only.map_or_else(|| self.target_tracks(), |t| vec![t]);
        let mut new = Vec::new();
        self.s.arrangement.update(|a| {
            // From the bottom up, so the indices above stay valid.
            for &t in targets.iter().rev() {
                if let Some(i) = a.duplicate_track(t) {
                    new.push(i);
                }
            }
            // The copies, in their final positions.
            let n = new.len();
            a.track_sel = new.iter().enumerate().map(|(k, &i)| i + (n - 1 - k)).collect();
            a.selection.clear();
        });
        self.commit();
        self.set_status(format!("Duplicated {} track(s); a copy of a track on a channel is a studio track.", targets.len()));
    }

    pub(crate) fn delete_tracks(&mut self, only: Option<usize>) {
        let targets = only.map_or_else(|| self.target_tracks(), |t| vec![t]);
        let n = self.s.arrangement.with_untracked(|a| a.lanes.len());
        if targets.len() >= n {
            return self.set_status("A project keeps at least one track.".into());
        }
        let ids: Vec<u32> = self.s.arrangement.with_untracked(|a| targets.iter().filter_map(|&t| a.lanes.get(t).map(|l| l.id)).collect());
        self.s.arrangement.update(|a| {
            for &t in targets.iter().rev() {
                a.delete_track(t);
            }
            let clips = a.clips.clone();
            a.instruments.prune(&clips);
        });
        self.s.mute.update(|m| ids.iter().for_each(|id| m.set(*id, false)));
        self.s.solo.update(|m| ids.iter().for_each(|id| m.set(*id, false)));
        let lane = self.s.lane_sel.get_untracked().min(n - 1 - targets.len());
        self.s.lane_sel.set(lane);
        self.s.dials.set(self.dial_values(TrackIx(lane)));
        if self.s.piano.with_untracked(|p| p.clip).is_some_and(|c| self.s.arrangement.with_untracked(|a| a.clip(c).is_none())) {
            self.close_piano();
        }
        self.commit();
        self.set_status(format!("Deleted {} track(s).", targets.len()));
    }

    /// A header dragged from `from` to `to` (T4, R88).
    pub(crate) fn move_track(&mut self, from: usize, to: usize) {
        let mut moved = false;
        self.s.arrangement.update(|a| moved = a.move_track(from, to));
        if moved {
            self.s.lane_sel.set(to);
            self.s.dials.set(self.dial_values(TrackIx(to)));
            self.commit();
            if crate::dev::enabled() {
                eprintln!("dev: move track {from} -> {to}");
            }
        }
    }

    /// The track header's channel menu (phase A spec §2): the target's
    /// channels of the track's type (P1, P2, …), then *Studio*. A channel
    /// another track has is disabled and names it.
    pub(crate) fn channel_menu_items(&self, lane: usize) -> Vec<MenuItem> {
        let target = self.s.target.get_untracked();
        self.s.arrangement.with_untracked(|a| {
            let Some(t) = a.lanes.get(lane) else { return Vec::new() };
            let mut v = Vec::new();
            let chans: Vec<usize> = target.channels_of(t.voice).collect();
            if chans.is_empty() {
                let why = if target == crate::state::Target::None {
                    "The project has no hardware target: pick one in File > Project Settings… to put tracks on channels.".to_string()
                } else {
                    format!("{} has no {} channel.", target.label(), tracks::kind_name(t.voice))
                };
                v.push(MenuItem::new(MenuAction::Info, "No channel of this type").off_if(true, &why));
            }
            for c in chans {
                let owner = a.channel_owner(Chan(c)).filter(|&o| o != TrackIx(lane));
                let label = match owner {
                    Some(o) => format!("{}  ({})", tracks::channel_name(c), a.lanes[o.0].name),
                    None => tracks::channel_name(c).to_string(),
                };
                let mut it = MenuItem::new(MenuAction::SetChannel(lane, Some(c)), label).checked(t.channel == Some(c));
                if let Some(o) = owner {
                    it = it.off_if(true, &format!("\"{}\" plays on it: move that track to another channel first.", a.lanes[o.0].name));
                }
                v.push(it);
            }
            v.push(MenuItem::sep());
            v.push(MenuItem::new(MenuAction::SetChannel(lane, None), "Studio").checked(t.channel.is_none()));
            v
        })
    }

    /// Puts track `lane` on channel `chan` (`None`: *Studio*). No question
    /// first and nothing reset (spec §2): the fader, pan and notes stay, and
    /// the checker marks what the hardware won't play the same way.
    pub(crate) fn set_channel_cmd(&mut self, _cx: &mut EventContext, lane: usize, chan: Option<usize>) {
        let Some((name, now, voice)) = self.s.arrangement.with_untracked(|a| a.lanes.get(lane).map(|l| (l.name.clone(), l.channel, l.voice))) else { return };
        match chan {
            None => {
                if now.is_none() {
                    return;
                }
                self.s.arrangement.update(|a| a.make_studio(lane));
                self.commit();
                self.set_status(format!("\"{name}\" is a studio track now: heard in the editor, not in the hardware export."));
            }
            Some(c) => {
                if self.s.arrangement.with_untracked(|a| a.lanes.get(lane).is_some_and(|l| l.voiceless)) {
                    return self.set_status(format!("\"{name}\" has no voice type: it plays in Studio only."));
                }
                if now == Some(c) || VoiceKind::of_lane(c) != voice || !self.s.target.get_untracked().has_channel(c) {
                    return;
                }
                if self.s.arrangement.with_untracked(|a| a.channel_owner(Chan(c)).is_some_and(|o| o != TrackIx(lane))) {
                    return self.set_status(format!("{} is taken: move its track to another channel first.", tracks::channel_name(c)));
                }
                self.s.arrangement.update(|a| a.set_channel(lane, c));
                self.commit();
                self.set_status(format!("\"{name}\" plays on the {}.", tracks::channel_name(c)));
            }
        }
        if crate::dev::enabled() {
            let l = self.s.arrangement.with_untracked(|a| a.lanes.get(lane).map(|l| (l.channel, l.vol_db, l.pan)));
            eprintln!("dev: channel track {lane} -> {l:?}");
        }
    }
}

// ───────────────────────────── Profile conflicts ─────────────────────────────

/// One note that breaks a locked track's hardware rules: (track, clip, note).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Conflict {
    pub kind: u8,
    pub track: usize,
    pub clip: u32,
    pub note: u32,
}

pub(crate) fn kind_code(k: WarnKind) -> u8 {
    WarnKind::ALL.iter().position(|x| *x == k).unwrap_or(0) as u8
}

fn osc_of(chan: usize) -> Option<chip::pitch::Osc> {
    use chip::pitch::Osc;
    match chan {
        0 | 1 => Some(Osc::Pulse),
        2 => Some(Osc::Triangle),
        5 | 6 => Some(Osc::Vrc6Pulse),
        7 => Some(Osc::Saw),
        _ => None,
    }
}

/// Whether console channel `chan` can play `pitch` (melodic channels: a
/// period exists; noise and DPCM rows always map).
pub fn playable(chan: Chan, pitch: u8) -> bool {
    osc_of(chan.0).is_none_or(|o| chip::pitch::period_for(o, pitch).is_some())
}

/// The nearest playable pitch by whole octaves (the Fit for a range conflict).
pub fn fold_into_range(chan: Chan, pitch: u8) -> u8 {
    let mut p = pitch as i32;
    for _ in 0..12 {
        if playable(chan, p as u8) {
            break;
        }
        p += if p < 60 { 12 } else { -12 };
        p = p.clamp(0, 127);
    }
    p as u8
}

/// Every note on a locked track (in the profile) that the hardware can't
/// play as written: a chord or overlap (one note at a time), a pitch out of
/// the channel's range, a DPCM row with no sample.
pub fn conflicts(a: &crate::state::Arrangement, chip: crate::state::Target) -> Vec<Conflict> {
    let mut out = Vec::new();
    for c in &a.clips {
        let Some(t) = a.lanes.get(c.lane) else { continue };
        let Some(chan) = t.channel else { continue };
        if !chip.has_channel(chan) {
            continue;
        }
        let notes: Vec<&crate::notes::Note> = c.audible_notes().collect();
        for (i, n) in notes.iter().enumerate() {
            // A note that starts before the previous one ends, or at the same time.
            if i > 0 && notes[..i].iter().any(|m| m.end().min(c.len_ticks) > n.start) {
                out.push(Conflict { kind: kind_code(WarnKind::Chord), track: c.lane, clip: c.id, note: n.id });
            }
            if !playable(Chan(chan), n.pitch) {
                out.push(Conflict { kind: kind_code(WarnKind::Range), track: c.lane, clip: c.id, note: n.id });
            }
            if chan == chip::driver::LANE_DMC {
                let fixed = t.params[chip::driver::ParamId::Sample as usize];
                let slot = if fixed >= 0 { fixed as usize } else { chip::samples::sample_for_pitch(n.pitch) };
                let present = slot < chip::samples::BUILTIN_COUNT || a.samples.get(slot - chip::samples::BUILTIN_COUNT).is_some_and(|s| s.is_some());
                if !present {
                    out.push(Conflict { kind: kind_code(WarnKind::Dpcm), track: c.lane, clip: c.id, note: n.id });
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

impl AppState {
    /// The main window's handle (the warning dialog's parent).
    fn warn_parent(&self) -> Option<isize> {
        self.hwnd
    }

    /// Asks a profile warning, or gives the remembered answer; a ticked
    /// "Don't ask again" remembers this one.
    pub(crate) fn warn(&mut self, kind: WarnKind, q: &crate::warn::Ask) -> Choice {
        if let Some(c) = crate::warn::remembered(&self.settings.silenced, kind) {
            if (c == Choice::Studio && q.unlock.is_some()) || (c == Choice::Fit && q.fit.is_some()) || (c == Choice::FitArp && q.fit_arp.is_some()) {
                return c;
            }
        }
        let (c, dont) = crate::warn::show(q, self.warn_parent());
        self.last_activity = std::time::Instant::now();
        if dont {
            self.settings.silenced.retain(|s| !s.starts_with(&format!("{}=", kind.id())));
            self.settings.silenced.push(crate::warn::silenced_entry(kind, c));
            self.save_settings();
        }
        c
    }

    /// Before an edit is committed: new conflicts on locked tracks ask first
    /// (§5.5). Returns false if the edit was cancelled (the document went
    /// back to the last undo step). Conflicts that were already there (an old
    /// file) never ask: they show as a status-bar problem.
    pub(crate) fn resolve_conflicts(&mut self) -> bool {
        // Phase A spec §2: no ask-first dialog (UX.md M4, M7 are gone); the
        // checker marks the note and offers Fit to hardware from the mark.
        let chip = self.s.target.get_untracked();
        self.conflicts_seen = self.s.arrangement.with_untracked(|a| conflicts(a, chip));
        true
    }

    /// Fit to hardware for `these` (all of one kind).
    pub(crate) fn fit_conflicts(&mut self, kind: WarnKind, these: &[Conflict]) {
        let mut clips: Vec<u32> = these.iter().map(|c| c.clip).collect();
        clips.dedup();
        self.s.arrangement.update(|a| {
            for id in &clips {
                let chan = a.clip(*id).and_then(|c| a.channel_of(TrackIx(c.lane))).unwrap_or(Chan(0));
                let Some(c) = a.clip_mut(*id) else { continue };
                let mut next = c.next_note_id;
                match kind {
                    // The tracker rule: each note is cut at the next one's start.
                    WarnKind::Chord => crate::notes::resolve_mono(&mut c.notes, &[], &mut next),
                    WarnKind::Range => {
                        for n in c.notes.iter_mut() {
                            if these.iter().any(|x| x.clip == *id && x.note == n.id) {
                                n.pitch = fold_into_range(chan, n.pitch);
                            }
                        }
                        crate::notes::resolve_mono(&mut c.notes, &[], &mut next);
                    }
                    _ => c.notes.retain(|n| !these.iter().any(|x| x.clip == *id && x.note == n.id)),
                }
                c.next_note_id = next;
            }
        });
    }

    /// The report panel's Go to (T58): selects where finding `index` is. A
    /// note opens its clip in the piano roll with the note selected and in
    /// view; a device or studio control shows the track's device panel; a
    /// strip shows the mixer; a track just selects it.
    pub(crate) fn report_jump(&mut self, cx: &mut EventContext, index: usize) {
        let Some(j) = self.s.checked.with_untracked(|c| crate::checker::panel::jump_of(c, index)) else { return };
        self.s.report_open.set(false);
        if j.lane >= self.s.arrangement.with_untracked(|a| a.lanes.len()) {
            return;
        }
        self.select_track(j.lane, crate::edit::TrackPick::Only);
        if j.strip {
            cx.emit(crate::AppEvent::ShowMixer(true));
            return;
        }
        cx.emit(crate::AppEvent::ShowMixer(false));
        if let Some((clip, note)) = j.note {
            self.open_piano(clip);
            let start = self.s.arrangement.with_untracked(|a| a.clip(clip).and_then(|c| c.notes.iter().find(|n| n.id == note).map(|n| n.start))).unwrap_or(0);
            self.s.piano.update(|p| {
                p.sel = vec![note];
                p.scroll_ticks = (start as f64 - 120.0).max(0.0);
            });
        } else {
            // The device panel shows for a selected clip of the track.
            self.close_piano();
            let first = self.s.arrangement.with_untracked(|a| a.clips.iter().filter(|c| c.lane == j.lane).min_by_key(|c| (c.start_ticks, c.id)).map(|c| c.id));
            if let Some(id) = first {
                self.s.arrangement.update(|a| a.selection = vec![id]);
            }
        }
    }

    /// The report panel's Fit (T58): one finding's, or every finding's that
    /// has one (`None`), as one undo step.
    pub(crate) fn report_fit(&mut self, index: Option<usize>) {
        let plan = self.s.checked.with_untracked(|c| crate::checker::panel::fit_plan(c, index));
        if plan.is_empty() {
            return;
        }
        let mut done = 0;
        // Every fix keeps the part's original (Studio | NES spec §4, SN5).
        self.s.arrangement.update(|a| done = crate::parts::apply_fit_keeping(a, &plan));
        self.set_status(format!("Fitted {done} note(s) to the hardware. Your original is kept."));
    }

    fn track_name(&self, lane: usize) -> String {
        self.s.arrangement.with_untracked(|a| a.lanes.get(lane).map(|l| l.name.clone())).unwrap_or_default()
    }

    /// Go back to my original (SN5): one undo step; the marks come back.
    pub(crate) fn go_back_original(&mut self, lane: usize) {
        self.listening = None;
        let mut back = None;
        self.s.arrangement.update(|a| back = crate::parts::go_back(a, lane));
        if back.is_some() {
            self.commit();
            self.set_status(format!("{} is back as you wrote it.", self.track_name(lane)));
        }
    }

    /// Forget my original (SN5): frees it; one undo step.
    pub(crate) fn forget_original(&mut self, lane: usize) {
        self.listening = None;
        let mut gone = false;
        self.s.arrangement.update(|a| gone = crate::parts::forget(a, lane));
        if gone {
            self.commit();
            self.set_status(format!("Forgot the original of {}. The fixed part stays.", self.track_name(lane)));
        }
    }

    /// Listen to my original (SN5): plays the part as written from the
    /// playhead until stopped; nothing in the song changes.
    pub(crate) fn listen_original(&mut self, lane: usize) {
        let Some(id) = self.s.arrangement.with_untracked(|a| a.lanes.get(lane).filter(|l| l.original.is_some()).map(|l| l.id)) else { return };
        self.listening = Some(id);
        let t = self.s.transport.get_untracked();
        if !t.playing {
            self.send(engine::Command::Seek(t.playhead_ticks));
            self.send(engine::Command::Play);
            self.s.transport.update(|t| t.playing = true);
        }
        self.set_status(format!("Listening to your original of {}. Nothing has changed.", self.track_name(lane)));
    }
}
