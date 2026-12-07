//! The autosave's write: off the UI thread, and which document the recovery
//! file holds. When to autosave (the interval, the recovery offer) is the
//! caller's.

use std::path::PathBuf;
use std::thread::JoinHandle;

use crate::file::{self, Project};
use crate::history::Doc;

type Writing = JoinHandle<Result<(), String>>;

/// What [`Autosave::due`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Due {
    /// A write of the given document began.
    Began,
    /// The recovery file has that document already.
    Current,
    /// Nothing: a write is still in progress (or there is no file to write).
    Busy,
}

/// `X`: the project's fields outside undo (mute, solo, Main gain, filter,
/// format …, the lanes each track shows), compared with the document (B6).
pub(crate) struct Autosave<X> {
    /// The document and extras last written to the recovery file.
    written: Option<(Doc, X)>,
    /// The write in progress, or ended since the last interval, with its
    /// document and extras: written only once the write has succeeded.
    writing: Option<((Doc, X), Writing)>,
}

impl<X> Default for Autosave<X> {
    fn default() -> Self {
        Self { written: None, writing: None }
    }
}

impl<X: PartialEq> Autosave<X> {
    /// An autosave is due: write `project` (whose document and extras are `d`, `x`) to `path`
    /// on a thread, unless the recovery file has them already. A write that
    /// failed left the file as it was, so they are tried again here. A write
    /// still in progress is left to end (two would share the temporary file).
    pub(crate) fn due(&mut self, d: Doc, x: X, path: Option<PathBuf>, project: impl FnOnce() -> Project) -> Due {
        if self.writing.as_ref().is_some_and(|(_, w)| !w.is_finished()) {
            return Due::Busy;
        }
        if let Some((doc, w)) = self.writing.take() {
            // A write that panicked failed too.
            if matches!(w.join(), Ok(Ok(()))) {
                self.written = Some(doc);
            }
        }
        if self.written.as_ref().is_some_and(|(w, wx)| w.same_as(&d) && *wx == x) {
            return Due::Current;
        }
        let Some(path) = path else { return Due::Busy };
        // Serialising a big song takes milliseconds: off the UI thread.
        let p = project();
        self.begin((d, x), move || file::save(&p, &path));
        Due::Began
    }

    /// Starts the write of `d`.
    fn begin(&mut self, d: (Doc, X), write: impl FnOnce() -> Result<(), String> + Send + 'static) {
        self.writing = Some((d, std::thread::spawn(write)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rig {
        a: Autosave<()>,
        p: Project,
        dir: PathBuf,
        /// Writes started.
        tries: u32,
    }

    impl Rig {
        /// The folder doesn't exist yet, so a write to it fails.
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("cartwave-autosave-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let mut p = Project::new_empty();
            p.arrangement = crate::mock::demo_arrangement();
            Self { a: Autosave::default(), p, dir, tries: 0 }
        }

        fn path(&self) -> PathBuf {
            self.dir.join("recovery.cartwave")
        }

        fn writable(&self) {
            std::fs::create_dir_all(&self.dir).unwrap();
        }

        fn unwritable(&self) {
            std::fs::create_dir_all(self.path().with_extension("cartwave.tmp")).unwrap();
        }

        fn writable_again(&self) {
            std::fs::remove_dir(self.path().with_extension("cartwave.tmp")).unwrap();
        }

        /// One autosave interval goes by: the write it starts has ended.
        fn interval(&mut self) {
            let d = Doc::of(&self.p.arrangement, self.p.bpm, self.p.arrangement.console_params(self.p.target));
            let (p, path, tries) = (self.p.clone(), self.path(), &mut self.tries);
            self.a.due(d, (), Some(path), || {
                *tries += 1;
                p
            });
            if let Some((_, w)) = &self.a.writing {
                while !w.is_finished() {
                    std::thread::yield_now();
                }
            }
        }

        fn on_disk(&self) -> bool {
            std::fs::read_to_string(self.path()).is_ok_and(|t| t == file::to_string(&self.p))
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn a_failed_autosave_is_tried_again_without_an_edit() {
        let mut r = Rig::new("retry");
        r.interval();
        assert!(!r.path().exists(), "the first write failed");
        r.interval();
        r.writable();
        r.interval();
        assert!(r.on_disk(), "nothing changed since the failed write, and it was not tried again ({} tries)", r.tries);
        assert_eq!(r.tries, 3);
    }

    #[test]
    fn a_written_document_is_not_written_again() {
        let mut r = Rig::new("once");
        r.writable();
        for _ in 0..3 {
            r.interval();
        }
        assert!(r.on_disk());
        assert_eq!(r.tries, 1);
    }

    /// The failed write leaves the earlier recovery file whole, so undoing
    /// back to what it holds needs no write, and redoing needs one.
    #[test]
    fn a_failed_autosave_keeps_the_earlier_file_and_what_it_holds() {
        let mut r = Rig::new("keeps");
        r.writable();
        r.interval();
        let before = std::fs::read(r.path()).unwrap();
        r.unwritable();
        r.p.bpm += 1.0;
        r.interval();
        assert_eq!(std::fs::read(r.path()).unwrap(), before);
        r.p.bpm -= 1.0;
        r.interval();
        assert_eq!(r.tries, 2, "the file holds this document already");
        r.p.bpm += 1.0;
        r.writable_again();
        r.interval();
        assert!(r.on_disk(), "redone, but not written");
    }

    /// Two writes would share one temporary file.
    #[test]
    fn a_write_in_progress_is_not_joined_by_a_second() {
        let mut r = Rig::new("single");
        r.writable();
        let (go, wait) = std::sync::mpsc::channel::<()>();
        let d = Doc::of(&r.p.arrangement, r.p.bpm, r.p.arrangement.console_params(r.p.target));
        r.a.begin((d, ()), move || {
            let _ = wait.recv();
            Ok(())
        });
        r.p.bpm += 1.0;
        let d = Doc::of(&r.p.arrangement, r.p.bpm, r.p.arrangement.console_params(r.p.target));
        let (p, path) = (r.p.clone(), r.path());
        let mut second = false;
        r.a.due(d, (), Some(path), || {
            second = true;
            p
        });
        go.send(()).unwrap();
        assert!(!second, "a second write started during the first");
        while r.a.writing.as_ref().is_some_and(|(_, w)| !w.is_finished()) {
            std::thread::yield_now();
        }
        r.interval();
        assert!(r.on_disk(), "the skipped change is written at the next interval");
    }
}
