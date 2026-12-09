//! Renders presets from a preset bank file holding one note and playing a
//! short phrase, and measures the held note's pitch over time (PB1: does a
//! held note keep its pitch?).
//!
//! usage: cargo run --release -p ui --example preset_hold -- <bank.json> <out dir> "Name A,Name B"
//!
//! For each preset (found by name or old name in `<bank.json>`, which may be
//! an older copy of `presets/bank.json`, so one build renders before and
//! after), it writes `<out>/<slug>-held.wav` (the phrase's first note held
//! 2 s at 120 BPM, then its release), `<out>/<slug>-phrase.wav` (one bar of
//! the preset's phrase at 150 BPM) and `<out>/<slug>-pitch.tsv`: the held
//! note's pitch every 10 ms in cents from the written note (12-TET, A4 =
//! 440 Hz), from a YIN estimate on a window of at least 40 ms and 4 periods.
//! It prints one summary line per preset: the mean pitch over 0.3–1.9 s and
//! the drift over that span (a least-squares slope, cents per second).
//! An authentic preset plays on a track locked to its voice's first channel
//! under its profile, as in the listening pack.

use std::path::Path;
use std::sync::Arc;

use ui::bank::{self, Preset};
use ui::file::Project;
use ui::state::{Clip, TICKS_PER_BAR};
use ui::theme::tokens::Rgba;

const SR: f64 = 48_000.0;

fn slug(s: &str) -> String {
    s.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

fn project(p: &Preset, notes: Vec<ui::notes::Note>, len: u32, bpm: f32) -> Project {
    let mut pr = Project::new_empty();
    pr.bpm = bpm;
    pr.arrangement.lanes.clear();
    pr.arrangement.instruments.lanes.clear();
    let lane = pr.arrangement.insert_track(0, p.voice, Rgba::hex(0x4FA8E0));
    if let Some(prof) = p.profile {
        pr.target = prof;
        pr.filter = ui::tracks::default_filter(prof);
        pr.arrangement.set_channel(lane, ui::tracks::channels_of(p.voice)[0]);
    }
    bank::apply(&mut pr.arrangement, lane, p);
    pr.arrangement.clips.push(Arc::new(Clip::new(1, lane, 0, len, "PB1".into(), notes)));
    pr.loop_end_ticks = len;
    pr
}

fn mono(x: &[f32], ch: u16) -> Vec<f32> {
    x.chunks(ch as usize).map(|c| c.iter().sum::<f32>() / c.len() as f32).collect()
}

/// YIN: the period (in samples, interpolated) in `w`, searched in `lo..hi`.
fn yin(w: &[f32], lo: usize, hi: usize) -> Option<f64> {
    let n = w.len() - hi - 2;
    let mut d = vec![0f64; hi + 2];
    for (tau, dv) in d.iter_mut().enumerate().take(hi + 2).skip(1) {
        let mut s = 0f64;
        for i in 0..n {
            let e = (w[i] - w[i + tau]) as f64;
            s += e * e;
        }
        *dv = s;
    }
    // Cumulative mean normalised difference.
    let mut cm = vec![1f64; hi + 2];
    let mut run = 0f64;
    for tau in 1..hi + 2 {
        run += d[tau];
        cm[tau] = if run > 0.0 { d[tau] * tau as f64 / run } else { 1.0 };
    }
    let mut best = None;
    for tau in lo.max(2)..=hi {
        if cm[tau] < 0.15 {
            let mut t = tau;
            while t < hi && cm[t + 1] < cm[t] {
                t += 1;
            }
            best = Some(t);
            break;
        }
    }
    let t = best.unwrap_or_else(|| (lo.max(2)..=hi).min_by(|&a, &b| cm[a].total_cmp(&cm[b])).unwrap());
    if cm[t] > 0.4 {
        return None;
    }
    let (a, b, c) = (cm[t - 1], cm[t], cm[t + 1]);
    let den = a - 2.0 * b + c;
    let off = if den.abs() > 1e-12 { 0.5 * (a - c) / den } else { 0.0 };
    Some(t as f64 + off.clamp(-1.0, 1.0))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [bank_path, out, names] = &args[..] else {
        eprintln!("usage: preset_hold <bank.json> <out dir> \"Name A,Name B\"");
        std::process::exit(2);
    };
    let text = std::fs::read_to_string(bank_path).expect("bank file");
    let all = bank::parse(&text).expect("bank parses");
    let out = Path::new(out);
    std::fs::create_dir_all(out).unwrap();
    for name in names.split(',').map(str::trim) {
        let p = all.iter().find(|p| p.answers_to(name)).unwrap_or_else(|| panic!("no preset {name}"));
        let ph = bank::phrase_for(&p.phrase);
        let pn = bank::phrase_notes(ph, p.octave);
        let note = pn[0].pitch;
        let s = slug(name);
        // Held: 2 s at 120 BPM (one bar), then a half-bar tail for the release.
        let held = ui::notes::Note { id: 1, start: 0, len: TICKS_PER_BAR, pitch: note, volume: None, fx: Default::default() };
        let (x, ch) = ui::export::render_channels(&project(p, vec![held], TICKS_PER_BAR * 3 / 2, 120.0));
        ui::export::write_wav_ch(&x, ch, &out.join(format!("{s}-held.wav"))).unwrap();
        let phrase: Vec<_> = pn.into_iter().filter(|n| n.start < TICKS_PER_BAR).collect();
        let (y, ych) = ui::export::render_channels(&project(p, phrase, TICKS_PER_BAR, 150.0));
        ui::export::write_wav_ch(&y, ych, &out.join(format!("{s}-phrase.wav"))).unwrap();

        let m = mono(&x, ch);
        let f0 = 440.0 * 2f64.powf((note as f64 - 69.0) / 12.0);
        // Search from a fifth below an octave down to two octaves up.
        let lo = (SR / (f0 * 4.0)).floor() as usize;
        let hi = (SR / (f0 / 2.0)).ceil() as usize;
        let win = ((0.04 * SR) as usize).max((4.0 * SR / f0) as usize);
        let hop = (0.01 * SR) as usize;
        let mut tsv = String::from("time_s\tcents\n");
        let mut fit = Vec::new();
        let mut t0 = 0;
        while t0 + win + hi + 2 < m.len() && (t0 as f64) / SR < 2.0 {
            let w = &m[t0..t0 + win + hi + 2];
            let rms = (w.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / w.len() as f64).sqrt();
            let t = t0 as f64 / SR;
            if rms > 1e-3 {
                if let Some(per) = yin(w, lo, hi) {
                    let c = 1200.0 * (SR / per / f0).log2();
                    tsv.push_str(&format!("{t:.3}\t{c:.1}\n"));
                    if (0.3..=1.9).contains(&t) {
                        fit.push((t, c));
                    }
                }
            } else {
                tsv.push_str(&format!("{t:.3}\t\n"));
            }
            t0 += hop;
        }
        std::fs::write(out.join(format!("{s}-pitch.tsv")), tsv).unwrap();
        let n = fit.len() as f64;
        let (mt, mc) = (fit.iter().map(|f| f.0).sum::<f64>() / n, fit.iter().map(|f| f.1).sum::<f64>() / n);
        let slope = fit.iter().map(|f| (f.0 - mt) * (f.1 - mc)).sum::<f64>() / fit.iter().map(|f| (f.0 - mt).powi(2)).sum::<f64>();
        let early = fit.iter().filter(|f| f.0 < 0.5).map(|f| f.1).sum::<f64>() / fit.iter().filter(|f| f.0 < 0.5).count().max(1) as f64;
        let late = fit.iter().filter(|f| f.0 > 1.7).map(|f| f.1).sum::<f64>() / fit.iter().filter(|f| f.0 > 1.7).count().max(1) as f64;
        println!("{}\tnote {note}\tframes {}\tmean {mc:.1}\tdrift {slope:.1} c/s\t0.3-0.5 s {early:.1}\t1.7-1.9 s {late:.1}", p.name, fit.len());
    }
}
