//! The ROM's CPU cost per frame, for the fix list (RB1, the owner's
//! d-2026-12-09b-4): a song whose cartridge goes over the engine's peak
//! budget on a frame (2A03 3,000 cycles, VRC6 6,000) is something that
//! sounds different on the NES. The fix list says it in words, with no
//! cycle counts (d-2026-12-08-6); the count stays in the checker's details.
//!
//! The measure is the export's own (`rom::build`, then `rom::cpu_profile`:
//! PLAY per frame in our 6502 core plus the shell's NMI). It plays every
//! frame of the song, so it never runs on the UI or the audio thread:
//! [`Watch`] runs it on a worker thread when the song changed (one at a time;
//! a newer song waits for the running one), never per frame, and not while an
//! edit is in progress (a drag), like the checker.

use std::sync::mpsc::{self, Receiver, TryRecvError};

use crate::checker::adapter::Checked;
use crate::checker::{self, Finding};
use crate::file::Project;
use crate::rom;

/// The ROM's busiest frame over budget, as a checker mark (S-03), or `None`:
/// within budget, or no ROM to measure (no NES voices, too big, or the
/// engine can't play it: the export says why).
pub fn measure(p: &Project) -> Option<Finding> {
    if p.target == crate::target::Target::None || !p.arrangement.lanes.iter().any(|l| l.channel.is_some()) {
        return None;
    }
    let built = rom::build(p).ok()?;
    if built.over > 0 || rom::place(&built.image).is_err() {
        return None;
    }
    let (cycles, _init) = rom::cpu_profile(&built).ok()?;
    checker::rom_over_budget(&cycles, built.image.vrc6)
}

/// `checked` with the ROM's mark added (the fix list's row and the banner's
/// count read the marks); `checked` itself when there is none.
pub fn with(checked: &Checked, mark: Option<&Finding>) -> Checked {
    match mark {
        None => checked.clone(),
        Some(f) => {
            let mut report = checked.report.clone();
            report.findings.push(f.clone());
            Checked::new(report, checked.notes.clone())
        }
    }
}

/// The app's ROM measure, frame by frame: one worker at a time.
#[derive(Debug, Default)]
pub struct Watch {
    /// The song's key as last seen.
    want: Option<u64>,
    /// The key the result is for.
    done: Option<u64>,
    /// The running measure: its key and its answer.
    job: Option<(u64, Receiver<Option<Finding>>)>,
    result: Option<Finding>,
    runs: u64,
}

impl Watch {
    /// One frame. `key` changes whenever what the ROM is built from changes;
    /// `busy`: an edit is in progress (wait for its end); `project` makes the
    /// song to measure, `None` for a song with no ROM (it is called only
    /// when a measure starts). `Some`: the result changed.
    pub fn sync(&mut self, key: u64, busy: bool, project: impl FnOnce() -> Option<Project>) -> Option<Option<Finding>> {
        let changed = self.poll();
        let started = if self.needs(key, busy) { self.start(key, project()) } else { None };
        started.or(changed)
    }

    /// Takes the running measure's answer, if it came. `Some`: the result changed.
    pub fn poll(&mut self) -> Option<Option<Finding>> {
        let (k, rx) = self.job.as_ref()?;
        let r = match rx.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return None,
            // The worker died (a bug in the build): no mark.
            Err(TryRecvError::Disconnected) => None,
        };
        self.done = Some(*k);
        self.job = None;
        self.set(r)
    }

    /// A measure should start now for `key`: none is running, no edit is in
    /// progress, and the last result isn't for `key`.
    pub fn needs(&mut self, key: u64, busy: bool) -> bool {
        self.want = Some(key);
        !busy && self.job.is_none() && self.done != Some(key)
    }

    /// Starts measuring `p` for `key` (`None`: no ROM, so no mark).
    /// `Some`: the result changed.
    pub fn start(&mut self, key: u64, p: Option<Project>) -> Option<Option<Finding>> {
        let Some(p) = p else {
            self.done = Some(key);
            return self.set(None);
        };
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new().name("rom-cpu".into()).spawn(move || {
            let _ = tx.send(measure(&p));
        });
        // No thread: tried again next frame.
        if spawned.is_ok() {
            self.runs += 1;
            self.job = Some((key, rx));
        }
        None
    }

    fn set(&mut self, r: Option<Finding>) -> Option<Option<Finding>> {
        if r == self.result {
            return None;
        }
        self.result = r.clone();
        Some(r)
    }

    /// The last result.
    pub fn result(&self) -> Option<&Finding> {
        self.result.as_ref()
    }

    /// A measure is running, or the song changed since the last one.
    pub fn pending(&self) -> bool {
        self.job.is_some() || self.want != self.done
    }

    /// How many measures started (for tests).
    pub fn runs(&self) -> u64 {
        self.runs
    }
}
