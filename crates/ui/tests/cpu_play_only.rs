//! SN9 (T95; Studio | NES spec §6.3): the export's CPU profile counts PLAY
//! on every frame (the ROM adds its NMI), never INIT, which runs once before
//! the first frame and is reported on its own; the VRC6 budget is the
//! spec's 3,000 / 6,000.
//!
//! The song is the end-to-end test's NES song (`end_to_end.rs`, steps 1-3),
//! made the same way through the app's events: File > New, NES, a track on
//! every channel, a two-bar loop, a phrase per channel, Fit until the
//! checker is clear, File > Save. Its export's profile is then PLAY alone,
//! INIT apart, set against the corpus test's measure (`engine6502.rs`).

#[allow(dead_code)]
mod engine6502 {
    pub mod check;
}

use std::path::PathBuf;

use chip::voice::VoiceKind;
use engine6502::check;
use ui::checker::panel::rows;
use ui::checker::{self, CpuProfile, Rule};
use ui::file::{self, Project};
use ui::hw_export;
use ui::menus::Cmd;
use ui::notes::{self, RowKind};
use ui::nsf::{self, Format, Mode};
use ui::shortcuts::Action;
use ui::state::{MenuAction, Target, TimeSel, PPQ, TICKS_PER_BAR};
use ui::{rom, AppEvent, AppState, Signals};
use vizia::events::EventManager;
use vizia::prelude::*;

const LOOP_END: u32 = 2 * TICKS_PER_BAR;
const STEP: u32 = PPQ / 2;

struct App {
    cx: Context,
    ev: EventManager,
    s: Signals,
    dir: PathBuf,
}

impl App {
    fn new(name: &str) -> App {
        let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("cpu_play_only")
            .join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("CARTWAVE_DATA_DIR", dir.join("data"));
        std::env::set_var("CARTWAVE_AUDIO", "0");
        let cx = ui::headless::app();
        let s = cx.data::<AppState>().s;
        App {
            cx,
            ev: EventManager::new(),
            s,
            dir,
        }
    }

    fn send(&mut self, e: AppEvent) {
        self.cx.with_current(Entity::root(), |cx| cx.emit(e));
        self.ev.flush_events(&mut self.cx, |_| {});
    }

    fn lanes(&self) -> Vec<(VoiceKind, Option<usize>)> {
        self.s
            .arrangement
            .with_untracked(|a| a.lanes.iter().map(|l| (l.voice, l.channel)).collect())
    }

    /// A phrase in clip `id` on console channel `chan`, as the piano roll's Draw-mode press adds it.
    fn write(&mut self, id: u32, chan: usize, steps: &[(u32, u32, u32)]) {
        self.send(AppEvent::OpenPiano(id));
        let kind = RowKind::for_lane(chan);
        self.s.arrangement.update(|a| {
            let _rule = notes::rule_scope(true);
            let c = a.clip_mut(id).unwrap();
            let mut next = c.next_note_id;
            for &(start, len, v) in steps {
                let pitch = match kind {
                    RowKind::Piano { play_lo, .. } => play_lo + v as u8,
                    _ => kind.pitch_of(v),
                };
                notes::add(&mut c.notes, &mut next, start, len, pitch);
            }
            c.next_note_id = next;
        });
        self.send(AppEvent::Commit);
        self.send(AppEvent::ClosePiano);
    }
}

/// The end-to-end test's NES song, fitted and saved; loaded back from its file.
fn e2e_nes_song() -> Project {
    let mut app = App::new("e2e_nes");
    app.send(AppEvent::Tick);
    app.send(AppEvent::Run(Action::New));
    app.send(AppEvent::SetProfile(Target::Nes2A03));
    for (lane, chan) in [0, 1, 2, 3].into_iter().enumerate() {
        app.send(AppEvent::Menu(MenuAction::SetChannel(lane, Some(chan))));
    }
    let last = app.lanes().len() - 1;
    app.send(AppEvent::SelectTrack(last, ui::edit::TrackPick::Only));
    let ki = VoiceKind::ALL
        .iter()
        .position(|x| *x == VoiceKind::Dpcm)
        .unwrap() as u8;
    app.send(AppEvent::MenuCmd(Cmd::InsertTrackKind(ki)));
    let channels: Vec<usize> = (0..5).collect();
    assert_eq!(
        app.lanes().iter().map(|l| l.1).collect::<Vec<_>>(),
        channels.iter().map(|c| Some(*c)).collect::<Vec<_>>()
    );
    app.send(AppEvent::SetLoop(0.0, LOOP_END as f64));
    app.s.time_sel.set(Some(TimeSel {
        start: 0,
        end: LOOP_END,
        lane0: 0,
        lane1: channels.len() - 1,
    }));
    app.send(AppEvent::Run(Action::InsertClip));
    let mut clips: Vec<(u32, usize)> = app
        .s
        .arrangement
        .with_untracked(|a| a.clips.iter().map(|c| (c.id, c.lane)).collect());
    clips.sort_by_key(|c| c.1);
    let q = |i: u32| i * STEP;
    for &(id, lane) in &clips {
        // The end-to-end test's phrases (its lanes 0-4).
        let steps: Vec<(u32, u32, u32)> = match lane {
            0 => (0..8)
                .map(|i| (q(i), STEP, 27 + [0, 4, 7, 12][i as usize % 4]))
                .chain([(0, STEP, 34)])
                .collect(),
            1 => (0..4)
                .map(|i| (q(2 * i), 2 * STEP, 24 + [0, 3, 5, 7][i as usize]))
                .collect(),
            2 => (0..4)
                .map(|i| (q(2 * i), STEP + STEP / 2, 12 + [0, 0, 5, 7][i as usize]))
                .collect(),
            3 => (0..8)
                .map(|i| (q(i), STEP / 2, if i % 2 == 0 { 12 } else { 4 }))
                .collect(),
            4 => (0..4).map(|i| (q(2 * i), STEP, i % 2)).collect(),
            _ => unreachable!(),
        };
        app.write(id, channels[lane], &steps);
    }
    // Fit on every mark (the report panel's button), until the checker is clear.
    let mut fits = 0;
    loop {
        app.send(AppEvent::Tick);
        let s = app.s;
        let list = s
            .arrangement
            .with_untracked(|a| s.checked.with_untracked(|c| rows(a, c)));
        let Some(r) = list.iter().find(|r| r.mark) else {
            break;
        };
        app.send(AppEvent::ReportOpen);
        app.send(AppEvent::ReportFit(Some(r.index)));
        app.send(AppEvent::ReportClose);
        fits += 1;
        assert!(fits <= 8, "Fit doesn't clear the marks");
    }
    assert_eq!(fits, 1, "one Fit, for the chord (N-01)");
    let saved = app.dir.join("e2e_nes.cartwave");
    app.send(AppEvent::SetFilePath(saved.display().to_string()));
    app.send(AppEvent::Run(Action::Save));
    file::load(&saved).expect("the saved project loads")
}

fn peak(p: &CpuProfile) -> u32 {
    *p.cycles_per_frame.iter().max().unwrap()
}

#[test]
fn the_e2e_nes_songs_export_counts_play_per_frame_and_init_apart() {
    let p = e2e_nes_song();
    // The corpus test's measure: PLAY's peak, INIT apart.
    let r =
        check::check(&p, check::frames_of(&p, usize::MAX)).expect("the engine compiles the song");
    assert!(
        r.first_bad.is_none() && r.matched == r.frames,
        "the engine plays the song as the driver"
    );
    println!(
        "corpus measure: PLAY avg {} peak {}; INIT {}",
        r.average(),
        r.peak,
        r.init
    );

    let nsf = nsf::export(
        &p,
        &hw_export::meta_for("e2e"),
        Format::Nsf,
        Mode::Warn,
        checker::adapter::project_song(&p),
    )
    .expect("the NSF exports");
    let rom = rom::export(
        &p,
        Mode::Warn,
        checker::adapter::project_song(&p),
        &hw_export::meta_for("e2e"),
    )
    .expect("the ROM exports");
    println!(
        "export: NSF peak {} over {} frames, INIT {}; ROM peak {}",
        peak(&nsf.cpu),
        nsf.cpu.cycles_per_frame.len(),
        nsf.init_cycles,
        peak(&rom.cpu)
    );

    // The per-frame profile is PLAY alone: frame 0 is the first PLAY, without INIT (T95's 7,712 was both).
    let v = &nsf.cpu.cycles_per_frame;
    assert!(
        nsf.init_cycles > 1000 && v[0] < nsf.init_cycles,
        "frame 0 {} holds INIT {}",
        v[0],
        nsf.init_cycles
    );
    assert!(
        peak(&nsf.cpu) < r.init + r.peak,
        "the peak {} still counts INIT",
        peak(&nsf.cpu)
    );
    // The ROM's: the same PLAY plus the shell's NMI, on every frame (frame 0 too), and the same INIT.
    assert_eq!(
        rom.cpu.cycles_per_frame,
        v.iter().map(|c| c + rom::NMI_OVERHEAD).collect::<Vec<_>>()
    );
    assert_eq!(rom.init_cycles, nsf.init_cycles);
    // Measured, not asserted (SN9's report): the NSF's peak is not the corpus
    // measure's. The NSF plays the song's loop, and its loop-wrap frames do
    // work the corpus measure (a linear frame stream, no loop jump) never
    // runs; the rest differ by a few cycles of layout and DMC stalls.
    let mut top: Vec<(u32, usize)> = v.iter().enumerate().map(|(i, &c)| (c, i)).collect();
    top.sort_unstable_by(|a, b| b.cmp(a));
    println!(
        "corpus measure {} frames, peak {}; NSF {} frames, busiest (cycles, frame) {:?}",
        r.frames,
        r.peak,
        v.len(),
        &top[..4]
    );
    assert!(peak(&nsf.cpu) <= checker::FRAME_CYCLES);

    // The report's details: the CPU line (PLAY's peak, the budget), INIT on its own line.
    for t in [hw_export::Target::Nsf, hw_export::Target::Rom] {
        let c = hw_export::check(&p, t, false);
        let cpu = c
            .lines
            .iter()
            .find(|l| l.starts_with("CPU:"))
            .unwrap_or_else(|| panic!("{t:?}: no CPU line: {:?}", c.lines));
        let want = if t == hw_export::Target::Rom {
            peak(&rom.cpu)
        } else {
            peak(&nsf.cpu)
        };
        assert!(
            cpu.contains(&format!("peak {want} cycles"))
                && cpu.contains("1500 / 3000")
                && !cpu.contains("INIT"),
            "{t:?}: {cpu}"
        );
        let init: Vec<&String> = c.lines.iter().filter(|l| l.contains("INIT")).collect();
        assert_eq!(
            init.len(),
            1,
            "{t:?}: INIT on one line of its own: {:?}",
            c.lines
        );
        assert!(
            init[0].contains(&format!(" {} cycles", nsf.init_cycles)),
            "{t:?}: {}",
            init[0]
        );
    }
}

#[test]
fn the_vrc6_budget_reads_the_specs_3000_of_6000() {
    let mut s = checker::Song::new(checker::Target::FamicomVrc6);
    s.cpu = Some(CpuProfile {
        cycles_per_frame: vec![2500, 5000],
    });
    let r = checker::check(&s);
    let i: Vec<&checker::Finding> = r.of(Rule::S03).collect();
    assert_eq!(i.len(), 1, "within the frame: Info only");
    assert!(
        i[0].message
            .contains("average 3750, peak 5000 cycles (budget 3000 / 6000)"),
        "{}",
        i[0].message
    );
    let mut s = checker::Song::new(checker::Target::Nes2A03);
    s.cpu = Some(CpuProfile {
        cycles_per_frame: vec![1000],
    });
    assert!(checker::check(&s)
        .of(Rule::S03)
        .next()
        .unwrap()
        .message
        .contains("(budget 1500 / 3000)"));
}
