//! XP1's listening pack: songs exported at Streaming (-14 LUFS, -1 dBTP),
//! before and after the true-peak limiter. For each song and side:
//!   `_before.wav`  the loudness stage as it was: one gain, cut short where
//!                  the -1 dBTP ceiling binds (so it misses -14);
//!   `_after.wav`   XP1: the gain to -14 LUFS, then the 4x oversampled
//!                  lookahead true-peak limiter;
//!   `_matched.wav` `_after` turned down to `_before`'s loudness, so the
//!                  pair differs only by the limiting (listen for dulled
//!                  attacks and pumping on the drums and the triangle).
//!
//! usage: cargo run --release -p ui --example listening_xp1 -- <out dir> <song>:<nes|studio> ...
//! Writes the WAVs (16-bit, 48 kHz, the song range) and `levels.md`.

use std::path::{Path, PathBuf};

use ui::game_export::{self as gx, Control, Loudness, Options, Range, Stems};
use ui::parts::Side;
use ui::{file, loudness, side};

const LUFS: f64 = -14.0;
const CEILING: f64 = -1.0;

fn read(path: &Path) -> (Vec<f32>, u16) {
    let b = std::fs::read(path).unwrap();
    let ch = u16::from_le_bytes([b[22], b[23]]);
    let (x, _, bits, _) = gx::read_wav(&b).unwrap();
    let scale = 1.0 / ((1u32 << (bits - 1)) - 1) as f32;
    (x.into_iter().map(|v| v as f32 * scale).collect(), ch)
}

/// The old loudness stage (main before XP1): one gain to the target, cut
/// short by the ceiling; mono measured as one channel, as it was.
fn old_gain(x: &[f32], ch: u16) -> f64 {
    use ebur128::{EbuR128, Mode};
    let mut m = EbuR128::new(ch as u32, 48_000, Mode::I | Mode::TRUE_PEAK).unwrap();
    m.add_frames_f32(x).unwrap();
    let l0 = m.loudness_global().unwrap();
    let tp0 = (0..ch as u32).map(|c| m.true_peak(c).unwrap()).fold(0f64, f64::max);
    (LUFS - l0).min(CEILING - 20.0 * tp0.log10())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (out, songs) = args.split_first().expect("usage: listening_xp1 <out dir> <song>:<nes|studio> ...");
    let out = PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    let tmp = std::env::temp_dir().join(format!("cartwave-xp1-pack-{}", std::process::id()));
    let mut rows = Vec::new();
    for arg in songs {
        let (path, sd) = arg.rsplit_once(':').expect("<song>:<side>");
        let p = file::load(Path::new(path)).unwrap();
        let q = side::project_on(&p, if sd == "nes" { Side::Nes } else { Side::Studio });
        let stem = Path::new(path).file_stem().unwrap().to_string_lossy().to_string();
        let name = format!("{stem}_{sd}");
        let o = Options { range: Range::Song, single: true, split: false, json: false, stems: Stems::None, ..Options::default() };
        // Before: the chip's own level (24-bit), then the old one gain.
        gx::export(&q, &Options { bits: 24, ..o.clone() }, &tmp, "a", &Control::default()).unwrap();
        let (x, ch) = read(&tmp.join("a.wav"));
        let g = 10f64.powf(old_gain(&x, ch) / 20.0) as f32;
        let before: Vec<f32> = x.iter().map(|v| v * g).collect();
        std::fs::write(out.join(format!("{name}_before.wav")), gx::wav_bytes_ch(&before, 48_000, 16, ch, None)).unwrap();
        // After: XP1's export.
        let r = gx::export(&q, &Options { loudness: Loudness::Lufs { lufs: LUFS, ceiling_dbtp: CEILING }, ..o.clone() }, &tmp, "b", &Control::default()).unwrap();
        let (after, _) = read(&tmp.join("b.wav"));
        std::fs::copy(tmp.join("b.wav"), out.join(format!("{name}_after.wav"))).unwrap();
        // Matched: after at before's loudness.
        let lb = gx::measure_ch(&before, 48_000, ch).unwrap().0;
        let la = gx::measure_ch(&after, 48_000, ch).unwrap().0;
        let k = 10f64.powf((lb - la) / 20.0) as f32;
        let matched: Vec<f32> = after.iter().map(|v| v * k).collect();
        std::fs::write(out.join(format!("{name}_matched.wav")), gx::wav_bytes_ch(&matched, 48_000, 16, ch, None)).unwrap();
        for (what, y) in [("before", &before), ("after", &after), ("matched", &matched)] {
            let (l, tp, pk) = gx::measure_ch(y, 48_000, ch).unwrap();
            let own = loudness::true_peak_db(y, ch, None);
            rows.push(format!("| {name}_{what}.wav | {} | {l:.2} | {tp:.2} | {own:.2} | {pk:.2} |", if ch == 1 { "mono" } else { "stereo" }));
        }
        rows.push(format!("| | note: {} | | | | |", r.notes.first().cloned().unwrap_or_default()));
    }
    let _ = std::fs::remove_dir_all(&tmp);
    let md = format!(
        "# XP1 listening pack: Streaming -14 LUFS / -1 dBTP, before and after the limiter\n\nLoudness: EBU R128 integrated, mono as dual mono (`measure_ch`). True peak by ebur128 (4x) and by the limiter's own 4x detector.\n\n| File | Channels | LUFS | dBTP (ebur128) | dBTP (limiter's) | Sample peak dBFS |\n|---|---|---|---|---|---|\n{}\n",
        rows.join("\n")
    );
    std::fs::write(out.join("levels.md"), md).unwrap();
}
