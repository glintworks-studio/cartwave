//! Presets in the app (PRESETS_PROMPT.md §4–§6; VISION.md "Instruments",
//! "Presets and the browser", "Hardware targets and channels"):
//! loading a preset onto a track (a preset remembers its voice), the channel
//! rules (a studio-only preset on a track on a channel asks Make studio ·
//! Cancel; an authentic preset puts the track on its channel and sets the
//! target, asking first where it would break the budget), ◀ ▶ stepping through a folder (one
//! coalesced undo step), the Voice selector, and creating a track from a
//! drop on empty space. Each command is one undo step.

use chip::voice::VoiceKind;
use vizia::prelude::*;

use crate::ids::{Chan, TrackIx};
use crate::state::Target;
use crate::user_presets::PresetView;
use crate::warn::{Choice, WarnKind};
use crate::{bank, tracks, AppState};

/// The questions' button that takes a part off its voice (SN10: plain words).
pub const MAKE_STUDIO_ONLY: &str = "Make it Studio only";
/// The questions' button that loads a sound on a part with no voice.
pub const LOAD_STUDIO_ONLY: &str = "Load as Studio only";

/// Puts a preset (factory or user) on track `lane`: its instrument and
/// channel controls; on a studio track its voice (when it doesn't suit the
/// track's) and its Unison / Detune / Drift.
pub fn apply_view(a: &mut crate::state::Arrangement, lane: usize, p: &PresetView) {
    let Some(t) = a.lanes.get(lane) else { return };
    let studio = t.channel.is_none();
    if studio && !p.fits(t.voice.lane()) {
        a.set_voice(lane, p.voice);
    }
    a.instruments.set_lane(lane, p.inst.clone());
    let clips = a.clips.clone();
    a.instruments.prune(&clips);
    if let Some(l) = a.lanes.get_mut(lane) {
        let Chan(chan) = l.layout_chan();
        let mut row = engine::Params::default();
        row.values[chan] = l.params;
        for &(id, v) in &p.params {
            if chip::driver::ParamId::for_lane(chan).contains(&id) {
                row.set(chan, id, v as i32);
            }
        }
        l.params = row.values[chan];
        if studio && !p.user {
            l.unison = p.unison;
        }
    }
}

/// How a load commits.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Load {
    /// Its own undo step.
    Commit,
    /// The caller commits (◀ ▶ coalesce, a new track and its preset).
    Deferred,
}

impl AppState {
    /// The preset (factory or user index) a track's instrument came from.
    pub(crate) fn current_preset(&self, lane: usize) -> Option<usize> {
        let name = self.s.arrangement.with_untracked(|a| a.instruments.lane(lane).map(|i| i.name.clone()))?;
        if let Some(i) = bank::index_of(&name) {
            return Some(i);
        }
        self.s.user_presets.with_untracked(|u| u.iter().position(|p| p.name.eq_ignore_ascii_case(name.trim_end_matches('*')))).map(|i| bank::len() + i)
    }

    /// Whether a preset loads on track `lane` as it is: a studio track takes
    /// anything (it switches voice); a track on a channel takes a preset of its
    /// channel's type with no studio-only control.
    pub(crate) fn preset_fits(&self, p: &PresetView, lane: usize) -> bool {
        self.s.arrangement.with_untracked(|a| {
            a.lanes.get(lane).is_some_and(|l| match l.channel {
                None => true,
                Some(c) => p.fits(c) && !p.studio_only(),
            })
        })
    }

    /// The track a preset goes to: `want`, else the selected track, else
    /// the first one (a studio track takes any preset).
    pub(crate) fn preset_target(&self, want: Option<usize>) -> Option<usize> {
        let n = self.s.arrangement.with_untracked(|a| a.lanes.len());
        let sel = self.s.lane_sel.get_untracked();
        want.filter(|l| *l < n).or((sel < n).then_some(sel)).or((n > 0).then_some(0))
    }

    /// AssignPreset: loads preset `p` on a track (`None`: the selected one).
    pub(crate) fn assign_preset(&mut self, cx: &mut EventContext, lane: Option<usize>, p: usize) {
        let Some(lane) = self.preset_target(lane) else { return };
        self.preset_step = None;
        self.load_preset(cx, lane, p, Load::Commit);
    }

    /// Loads preset `p` on track `lane`, asking first where it matters.
    /// Returns whether it loaded.
    pub(crate) fn load_preset(&mut self, cx: &mut EventContext, lane: usize, p: usize, how: Load) -> bool {
        let Some(pr) = self.preset(p) else { return false };
        let loaded = if pr.profile.is_some() { self.load_authentic(cx, lane, &pr) } else { self.load_studio(lane, &pr) };
        if !loaded {
            return false;
        }
        self.sync_tracks();
        if lane == self.s.lane_sel.get_untracked() {
            self.s.dials.set(self.dial_values(TrackIx(lane)));
        }
        if how == Load::Commit {
            self.commit();
        }
        let (name, lock) = self.s.arrangement.with_untracked(|a| a.lanes.get(lane).map(|l| (l.name.clone(), l.channel)).unwrap_or_default());
        self.set_status(match lock {
            Some(c) if pr.profile.is_some() => format!("{} loaded on \"{name}\", on {}", pr.name, tracks::channel_name(c)),
            _ => format!("{} loaded on \"{name}\"", pr.name),
        });
        if crate::dev::enabled() {
            let (voice, lock, inst) = self.s.arrangement.with_untracked(|a| (a.lanes[lane].voice, a.lanes[lane].channel, a.instruments.lane(lane).map(|i| i.name.clone())));
            eprintln!("dev: preset {p} \"{}\" on track {lane}: voice {voice:?} channel {lock:?} instrument {inst:?} profile {:?}", pr.name, self.s.target.get_untracked());
        }
        true
    }

    /// A studio (non-authentic) preset. On a track on a channel that can't
    /// play it (another voice, or Unison / Detune / Drift) it asks: Make it a
    /// studio track · Cancel (VISION.md principle 5).
    fn load_studio(&mut self, lane: usize, pr: &PresetView) -> bool {
        let lock = self.s.arrangement.with_untracked(|a| a.lanes.get(lane).and_then(|l| l.channel));
        if let Some(c) = lock {
            if !pr.fits(c) || pr.studio_only() {
                let name = self.s.arrangement.with_untracked(|a| a.lanes[lane].name.clone());
                let why = if !pr.fits(c) {
                    format!("plays on the {} voice", bank::voice_name(pr.voice))
                } else {
                    "uses Unison, Detune or Drift, controls for Studio only".to_string()
                };
                let text = format!(
                    "\"{}\" {why}: {} can't play it as it is.\n\nMake \"{name}\" Studio only to load it (chords and every control; the NES leaves the part out). Or cancel and choose a sound from NES sounds for this voice.",
                    pr.name,
                    tracks::channel_name(c)
                );
                let q = crate::warn::Ask { title: "A Studio sound on a part with a voice", text: &text, unlock: Some(MAKE_STUDIO_ONLY), fit: None, default: None };
                match self.warn(WarnKind::StudioPreset, &q) {
                    Choice::Studio => self.s.arrangement.update(|a| a.make_studio(lane)),
                    _ => return false,
                }
            }
        }
        self.s.arrangement.update(|a| apply_view(a, lane, pr));
        true
    }

    /// An authentic preset (Hardware): the project goes under its profile
    /// and the track is put on a free channel of its type (VISION.md).
    /// Asks first if that would change the hardware (another expansion
    /// chip), if no channel of the type is free, or (4a's rules) if the
    /// track's fader or pan isn't neutral or it has chords.
    fn load_authentic(&mut self, _cx: &mut EventContext, lane: usize, pr: &PresetView) -> bool {
        let want = pr.profile.unwrap_or(Target::Nes2A03);
        let chans = tracks::channels_of(pr.voice);
        let cur = self.s.target.get_untracked();
        let (lock, voice, tname) = self.s.arrangement.with_untracked(|a| a.lanes.get(lane).map(|l| (l.channel, l.voice, l.name.clone()))).unwrap_or((None, pr.voice, String::new()));
        // A track on another type of channel can't take it.
        if let Some(c) = lock {
            if !chans.contains(&c) {
                self.set_status(format!("{} is for a {} voice; \"{tname}\" plays on {}. Drop it on empty space for a new part, or on a {} part.", pr.name, bank::voice_name(pr.voice), tracks::channel_name(c), bank::voice_name(pr.voice)));
                return false;
            }
        }
        let _ = voice;
        // The profile.
        if !chans.iter().any(|&c| cur.has_channel(c)) {
            if cur != Target::None {
                // Another chip setup (§5.5): switch, load as a studio track, or cancel.
                let text = format!(
                    "\"{}\" is made for the {}. This project's console is the {}.\n\nSwitch the console to the {} and put the part on its voice, or load the sound on the part as Studio only.",
                    pr.name,
                    want.label(),
                    cur.label(),
                    want.label()
                );
                let fit = format!("Switch to {}", want.label());
                let q = crate::warn::Ask { title: "A sound for another console", text: &text, unlock: Some(LOAD_STUDIO_ONLY), fit: Some(&fit), default: None };
                match self.warn(WarnKind::Expansion, &q) {
                    Choice::Fit => {}
                    Choice::Studio => return self.load_unlocked(lane, pr),
                    Choice::Cancel => return false,
                }
            }
            // None (studio only) has nothing to break: the project simply
            // goes under the preset's profile (VISION.md "Hardware profiles").
            self.set_target(want);
        }
        let chip = self.s.target.get_untracked();
        // The channel: the track's own if it's already on one of the type,
        // else a free one.
        let chan = match lock {
            Some(c) => c,
            None => {
                let free = self.s.arrangement.with_untracked(|a| chans.iter().copied().find(|&c| chip.has_channel(c) && a.channel_owner(Chan(c)).is_none()));
                match free {
                    Some(c) => c,
                    None => {
                        let owners: Vec<String> = self.s.arrangement.with_untracked(|a| chans.iter().filter_map(|&c| a.channel_owner(Chan(c)).map(|o| format!("\"{}\" ({})", a.lanes[o.0].name, tracks::channel_name(c)))).collect());
                        let text = format!(
                            "\"{}\" puts its part on a {} voice, and every one the console has is taken:\n\n{}\n\nLoad it on \"{tname}\" as Studio only, or cancel and make one of those parts Studio only first.",
                            pr.name,
                            bank::voice_name(pr.voice),
                            owners.join("\n")
                        );
                        let q = crate::warn::Ask { title: "No free voice", text: &text, unlock: Some(LOAD_STUDIO_ONLY), fit: None, default: None };
                        return match self.warn(WarnKind::Budget, &q) {
                            Choice::Studio => self.load_unlocked(lane, pr),
                            _ => false,
                        };
                    }
                }
            }
        };
        if lock.is_none() {
            // Nothing reset, nothing asked (spec §2): the checker marks a
            // fader, pan or chord the hardware won't play the same way.
            self.s.arrangement.update(|a| {
                a.set_voice(lane, VoiceKind::of_lane(chan));
                a.set_channel(lane, chan);
            });
        }
        self.s.arrangement.update(|a| apply_view(a, lane, pr));
        true
    }

    /// An authentic preset loaded as a studio preset (no channel): on a track
    /// on another channel the track becomes a studio track first.
    fn load_unlocked(&mut self, lane: usize, pr: &PresetView) -> bool {
        self.s.arrangement.update(|a| {
            if a.lanes.get(lane).and_then(|l| l.channel).is_some_and(|c| !pr.fits(c)) {
                a.make_studio(lane);
            }
            apply_view(a, lane, pr);
        });
        true
    }

    /// ◀ ▶ (§6.2): the previous / next preset in the current one's folder,
    /// loaded at once, even while playing. A run of steps is one undo step.
    /// On a track on a channel, presets it can't play as they are are skipped.
    pub(crate) fn step_preset(&mut self, cx: &mut EventContext, dir: i32) {
        let lane = self.s.lane_sel.get_untracked();
        let Some(cur) = self.current_preset(lane) else {
            return self.set_status("This instrument isn't from a preset folder: choose one from the preset field.".into());
        };
        let list: Vec<usize> = if cur >= bank::len() {
            (0..self.s.user_presets.with_untracked(|u| u.len())).map(|i| bank::len() + i).collect()
        } else {
            bank::siblings(cur)
        };
        let n = list.len() as i32;
        let Some(pos) = list.iter().position(|&p| p == cur) else { return };
        let on_channel = self.s.arrangement.with_untracked(|a| a.lanes.get(lane).is_some_and(|l| l.channel.is_some()));
        let next = (1..n).map(|k| list[((pos as i32 + dir * k).rem_euclid(n)) as usize]).find(|&p| {
            !on_channel || self.preset(p).is_some_and(|v| self.preset_fits(&v, lane))
        });
        let Some(next) = next else {
            return self.set_status("No other sound in this folder plays on this part's voice.".into());
        };
        // One undo step for a run of steps on the same track: the first
        // commits, the others fold into it while nothing else was committed.
        let run = self.preset_step.filter(|(l, steps)| *l == lane && *steps == self.history.steps()).is_some();
        if !run {
            // Anything pending is its own step first.
            self.commit();
        }
        if !self.load_preset(cx, lane, next, Load::Deferred) {
            return;
        }
        let d = self.doc();
        if run {
            self.history.amend(d);
        } else {
            self.history.commit(d);
        }
        self.preset_step = Some((lane, self.history.steps()));
        self.update_dirty();
        // Stopped: a short preview, as selecting in the browser does.
        if !self.s.transport.with_untracked(|t| t.playing) {
            self.audition(Some(next));
            self.audition_until = self.audition_lane.map(|_| std::time::Instant::now() + crate::AUDITION_BRIEF);
        }
        if crate::dev::enabled() {
            eprintln!("dev: step preset {dir:+} -> {next} undo steps {:?}", self.history.steps());
        }
    }

    /// The Voice selector (§4.2): a studio track plays another voice; one
    /// undo step. A track on a channel has its channel's voice.
    pub(crate) fn set_voice_cmd(&mut self, lane: usize, k: VoiceKind) {
        let mut changed = false;
        self.s.arrangement.update(|a| changed = a.set_voice(lane, k));
        if !changed {
            return;
        }
        self.preset_step = None;
        self.sync_tracks();
        if lane == self.s.lane_sel.get_untracked() {
            self.s.dials.set(self.dial_values(TrackIx(lane)));
        }
        self.commit();
        self.set_status(format!("The track plays the {} voice now.", bank::voice_name(k)));
        if crate::dev::enabled() {
            eprintln!("dev: voice track {lane} -> {k:?} undo steps {:?}", self.history.steps());
        }
    }

    /// A preset dropped on empty space (§5.3): a new track of its voice at
    /// the end with the preset on it (an authentic one locks it); one undo
    /// step. Cancelling a question leaves no track behind.
    pub(crate) fn preset_new_track(&mut self, cx: &mut EventContext, p: usize) {
        let Some(pr) = self.preset(p) else { return };
        self.commit();
        let color = self.next_track_color();
        let mut at = 0;
        self.s.arrangement.update(|a| {
            at = a.insert_track(a.lanes.len(), pr.voice, color);
            a.track_sel = vec![at];
            a.selection.clear();
        });
        self.s.lane_sel.set(at);
        self.preset_step = None;
        if !self.load_preset(cx, at, p, Load::Deferred) {
            self.s.arrangement.update(|a| {
                a.delete_track(at);
                a.track_sel.clear();
            });
            self.s.lane_sel.set(self.s.arrangement.with_untracked(|a| a.lanes.len().saturating_sub(1)));
            self.sync_tracks();
            return;
        }
        self.commit();
        let name = self.s.arrangement.with_untracked(|a| a.lanes[at].name.clone());
        self.set_status(format!("New track \"{name}\" with {}", pr.name));
        if crate::dev::enabled() {
            eprintln!("dev: new track {at} from preset {p} undo steps {:?}", self.history.steps());
        }
    }

    /// A clip from the Clips folder: on track `lane` at `tick` (the insert
    /// marker if `None`), or (no track) on a new track of its role's voice.
    pub(crate) fn insert_phrase(&mut self, phrase: usize, lane: Option<usize>, tick: Option<u32>) {
        let Some(ph) = bank::PHRASES.get(phrase) else { return };
        self.commit();
        let voice = match ph.role {
            "bass" => VoiceKind::Triangle,
            "kit" | "hit" => VoiceKind::Noise,
            "dpcm_map" => VoiceKind::Dpcm,
            _ => VoiceKind::Pulse,
        };
        let lane = match lane {
            Some(l) => l,
            None => {
                let color = self.next_track_color();
                let mut at = 0;
                self.s.arrangement.update(|a| at = a.insert_track(a.lanes.len(), voice, color));
                at
            }
        };
        let tick = tick.unwrap_or_else(|| self.s.arrangement.with_untracked(|a| a.insert.0));
        let len = ph.bars * crate::state::TICKS_PER_BAR;
        let notes = bank::phrase_notes(ph, 0);
        let mut id = 0;
        let random = self.settings.new_clip_colour == "random";
        self.s.arrangement.update(|a| {
            id = a.add_clip(lane, tick, len);
            if let Some(c) = a.clip_mut(id) {
                c.name = ph.name.to_string();
                c.notes = notes;
                c.next_note_id = c.notes.len() as u32 + 1;
            }
            a.resolve_overlaps(&[id]);
            a.colour_new_clips(&[id], random);
            a.selection = vec![id];
        });
        self.commit();
        self.set_status(format!("Added the clip \"{}\"", ph.name));
    }

    /// A DPCM sample from the Samples folder onto a DPCM Sampler track
    /// (`None`: a new one, as a drop on empty space): every note plays it.
    pub(crate) fn assign_sample(&mut self, slot: usize, lane: Option<usize>) {
        self.commit();
        let lane = match lane {
            Some(l) => l,
            None => {
                let color = self.next_track_color();
                let mut at = 0;
                self.s.arrangement.update(|a| at = a.insert_track(a.lanes.len(), VoiceKind::Dpcm, color));
                at
            }
        };
        let ok = self.s.arrangement.with_untracked(|a| a.lanes.get(lane).is_some_and(|l| l.voice == VoiceKind::Dpcm));
        if !ok {
            return self.set_status("Samples play on a Samples part: drop it on one, or on empty space for a new one.".into());
        }
        self.s.arrangement.update(|a| {
            if let Some(l) = a.lanes.get_mut(lane) {
                l.params[chip::driver::ParamId::Sample as usize] = slot as i8;
            }
        });
        self.sync_tracks();
        self.commit();
        let name = chip::samples::NAMES.get(slot).copied().unwrap_or("the sample");
        self.set_status(format!("{name} on the Sampler"));
    }
}

