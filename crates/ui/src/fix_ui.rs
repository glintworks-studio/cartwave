//! The fix list's actions (Studio | NES spec §4, SN4): the rows and their
//! words come from `fixes`; this is what Listen, Apply and Apply all do in
//! the app.

use engine::Command;
use vizia::prelude::*;

use crate::fixes::{self, Choice, Key, Row};
use crate::AppState;

impl AppState {
    /// The list's rows for the song as it is now.
    pub(crate) fn fix_rows(&self) -> Vec<Row> {
        self.s.arrangement.with_untracked(|a| self.s.checked.with_untracked(|c| fixes::rows(a, c)))
    }

    /// The choice picked in the panel for row `k`, if any.
    fn fix_picked(&self, k: Key) -> Option<Choice> {
        self.s.fix_choices.with_untracked(|v| v.iter().find(|p| p.0 == k).map(|p| p.1))
    }

    /// Close and Esc: the list closes and Listen stops.
    pub(crate) fn close_fixes(&mut self) {
        if self.fix_listen.is_some() {
            self.stop_fix_listen();
        }
        self.s.fix_open.set(false);
    }

    /// A radio button: the row's choice. A row that is playing plays the new
    /// choice at once.
    pub(crate) fn fix_choose(&mut self, k: Key, c: Choice) {
        self.s.fix_choices.update(|v| {
            v.retain(|p| p.0 != k);
            v.push((k, c));
        });
        if self.fix_listen.as_ref().is_some_and(|f| f.0.key == k) {
            if let Some(f) = self.fix_listen.as_mut() {
                f.1 = c;
            }
            let r = self.fix_listen.as_ref().map(|f| f.0.clone());
            if let Some(r) = r {
                self.set_status(r.listening(c));
            }
        }
    }

    /// Listen: plays the row's fix from its place, looped over its bars, on
    /// the NES side, until Stop (the same button) or another Listen. Nothing
    /// is written to the song: the engine gets a copy with the fix (the tick
    /// hands it over as for any edit).
    pub(crate) fn fix_listen(&mut self, k: Key) {
        if self.fix_listen.as_ref().is_some_and(|f| f.0.key == k) {
            self.stop_fix_listen();
            return;
        }
        let Some(r) = self.fix_rows().into_iter().find(|r| r.key == k) else { return };
        let Some(c) = r.chosen(self.fix_picked(k)) else { return };
        self.listening = None;
        let (start, end) = (r.span.0 as f64, r.span.1 as f64);
        let status = r.listening(c);
        self.fix_listen = Some((r, c, None));
        self.s.fix_listening.set(Some(k));
        self.send(Command::Vrc6(self.heard_target().vrc6()));
        self.send(Command::LoopStart(start));
        self.send(Command::LoopEnd(end));
        self.send(Command::Seek(start));
        self.s.transport.update(|t| t.playhead_ticks = start);
        if !self.s.transport.with_untracked(|t| t.playing) {
            self.send(Command::Play);
            self.s.transport.update(|t| t.playing = true);
        }
        self.set_status(status);
    }

    /// Stop: playback stops and the song's own loop and side come back.
    pub(crate) fn stop_fix_listen(&mut self) {
        if self.s.transport.with_untracked(|t| t.playing) {
            self.send(Command::Stop);
            let at = self.s.arrangement.with_untracked(|a| a.insert.0) as f64;
            self.send(Command::Seek(at));
            self.s.transport.update(|t| {
                t.playing = false;
                t.playhead_ticks = at;
            });
        }
        self.end_fix_listen();
    }

    /// Listen ends (Stop, or the transport stopped): the engine gets the
    /// song's loop and side back; the next tick gives it the song itself.
    pub(crate) fn end_fix_listen(&mut self) {
        if self.fix_listen.take().is_none() {
            return;
        }
        self.s.fix_listening.set(None);
        let tr = self.s.transport.get_untracked();
        self.send(Command::LoopStart(tr.loop_start_ticks));
        self.send(Command::LoopEnd(self.engine_loop_end(tr.loop_end_ticks)));
        self.send(Command::Vrc6(self.heard_target().vrc6()));
    }

    /// Apply: the row's fix, keeping the part's original; one undo step. The
    /// row leaves the list (the checker no longer marks it).
    pub(crate) fn fix_apply(&mut self, k: Key) {
        let Some(r) = self.fix_rows().into_iter().find(|r| r.key == k) else { return };
        let Some(c) = r.chosen(self.fix_picked(k)) else { return };
        if self.fix_listen.is_some() {
            self.stop_fix_listen();
        }
        let bpm = self.s.transport.with_untracked(|t| t.bpm);
        let mut done = false;
        self.s.arrangement.update(|a| done = fixes::apply(a, &r, c, bpm));
        if done {
            self.commit();
            self.set_status(r.applied(c));
        }
    }

    /// Apply all: every row with its current choice; one undo step.
    pub(crate) fn fix_apply_all(&mut self) {
        let rows = self.fix_rows();
        if self.fix_listen.is_some() {
            self.stop_fix_listen();
        }
        let picked = self.s.fix_choices.get_untracked();
        let pick = |r: &Row| picked.iter().find(|p| p.0 == r.key).map(|p| p.1);
        let bpm = self.s.transport.with_untracked(|t| t.bpm);
        let mut n = 0;
        self.s.arrangement.update(|a| n = fixes::apply_all(a, &rows, &pick, bpm));
        if n > 0 {
            self.commit();
            let s = if n == 1 { "" } else { "s" };
            self.set_status(format!("Fixed {n} thing{s}. Your originals are kept (right-click a part)."));
        }
    }

    /// The open list's words and buttons, in reading order (the state file).
    pub(crate) fn fix_face(&self) -> (Vec<String>, Vec<String>) {
        fixes::face(&self.fix_rows(), self.s.fix_listening.get_untracked())
    }
}
