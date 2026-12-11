//! XP1's listening pack: songs exported at Streaming (-14 LUFS, -1 dBTP).
//! For each `<song>:<side>`:
//!   `<name>_now.wav`      the export as it is now (song range, 16-bit, 48 kHz);
//!   `<name>_uncapped_matched.wav`  when the limiter acted: the same song
//!                         leveled with no cap on the limiter, turned down to
//!                         `_now`'s loudness, so the pair differs only by the
//!                         depth of limiting (listen for dulled attacks and
//!                         pumping on the drums and the triangle).
//!
//! usage: cargo run --release -p ui --example listening_xp1 -- <out dir> <song>:<nes|studio> ...
//! Writes the WAVs and `levels.md` (loudness, true peak, the export's line).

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

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (out, songs) = args.split_first().expect("usage: listening_xp1 <out dir> <song>:<nes|studio> ...");
    let out = PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    let tmp = std::env::temp_dir().join(format!("cartwave-xp1-pack-{}", std::process::id()));
    let mut rows = Vec::new();
    let row = |rows: &mut Vec<String>, name: &str, y: &[f32], ch: u16| {
        let (l, tp, pk) = gx::measure_played(y, 48_000, ch).unwrap();
        let own = loudness::true_peak_db(y, ch, None);
        rows.push(format!("| {name} | {} | {l:.2} | {tp:.2} | {own:.2} | {pk:.2} |", if ch == 1 { "mono" } else { "stereo" }));
        l
    };
    for arg in songs {
        let (path, sd) = arg.rsplit_once(':').expect("<song>:<side>");
        let p = file::load(Path::new(path)).unwrap();
        let q = side::project_on(&p, if sd == "nes" { Side::Nes } else { Side::Studio });
        let stem = Path::new(path).file_stem().unwrap().to_string_lossy().to_string();
        let name = format!("{stem}_{sd}");
        let o = Options { range: Range::Song, single: true, split: false, json: false, stems: Stems::None, loudness: Loudness::Lufs { lufs: LUFS, ceiling_dbtp: CEILING }, ..Options::default() };
        let r = gx::export(&q, &o, &tmp, "b", &Control::default()).unwrap();
        let (now, ch) = read(&tmp.join("b.wav"));
        std::fs::copy(tmp.join("b.wav"), out.join(format!("{name}_now.wav"))).unwrap();
        let ln = row(&mut rows, &format!("{name}_now.wav"), &now, ch);
        if r.level.is_some_and(|l| l.limited_db >= 0.05) {
            // The chip's own level (24-bit), leveled with no cap.
            gx::export(&q, &Options { bits: 24, loudness: Loudness::Authentic, ..o.clone() }, &tmp, "a", &Control::default()).unwrap();
            let (x, ch) = read(&tmp.join("a.wav"));
            let lv = loudness::level_capped(&x, 48_000, ch, None, LUFS, CEILING, f64::INFINITY).unwrap().unwrap();
            let k = 10f64.powf((ln - lv.outcome.lufs) / 20.0);
            let m: Vec<f32> = x.iter().enumerate().map(|(i, v)| v * lv.curve[i / ch as usize] * k as f32).collect();
            std::fs::write(out.join(format!("{name}_uncapped_matched.wav")), gx::wav_bytes_ch(&m, 48_000, 16, ch, None)).unwrap();
            row(&mut rows, &format!("{name}_uncapped_matched.wav (limited {:.2} dB, then turned down)", lv.outcome.limited_db), &m, ch);
        }
        let lv = r.level.map_or(String::new(), |l| format!(" (limited {:.2} dB{})", l.limited_db, if l.capped { ", capped" } else { "" }));
        rows.push(format!("| | export: {}{lv} | | | | |", r.notes.first().cloned().unwrap_or_default()));
    }
    let _ = std::fs::remove_dir_all(&tmp);
    let md = format!(
        "# XP1 listening pack: Streaming -14 LUFS / -1 dBTP\n\nLoudness: EBU R128 integrated, mono as dual mono (`measure_played`). True peak by ebur128 (4x) and by the limiter's own 4x detector.\n\n| File | Channels | LUFS | dBTP (ebur128) | dBTP (limiter's) | Sample peak dBFS |\n|---|---|---|---|---|---|\n{}\n",
        rows.join("\n")
    );
    std::fs::write(out.join("levels.md"), md).unwrap();
}
