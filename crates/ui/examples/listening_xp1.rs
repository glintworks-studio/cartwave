//! XP1's listening pack: songs exported at Streaming (-14 LUFS, -1 dBTP).
//! For each `<song>:<side>[:<earlier wav>]`:
//!   `<name>_now.wav`      the export as it is now (song range, 16-bit, 48 kHz);
//!   `<name>_earlier_matched.wav`  with an earlier WAV given (e.g. the export
//!                         before the limiter's cap): that WAV turned down to
//!                         `_now`'s loudness, so the pair differs only by the
//!                         limiting (listen for dulled attacks and pumping on
//!                         the drums and the triangle).
//!
//! usage: cargo run --release -p ui --example listening_xp1 -- <out dir> <song>:<nes|studio>[:<earlier wav>] ...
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
    let (out, songs) = args.split_first().expect("usage: listening_xp1 <out dir> <song>:<nes|studio>[:<earlier wav>] ...");
    let out = PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    let tmp = std::env::temp_dir().join(format!("cartwave-xp1-pack-{}", std::process::id()));
    let mut rows = Vec::new();
    let row = |rows: &mut Vec<String>, name: &str, y: &[f32], ch: u16| {
        let (l, tp, pk) = gx::measure_ch(y, 48_000, ch).unwrap();
        let own = loudness::true_peak_db(y, ch, None);
        rows.push(format!("| {name} | {} | {l:.2} | {tp:.2} | {own:.2} | {pk:.2} |", if ch == 1 { "mono" } else { "stereo" }));
        l
    };
    for arg in songs {
        let mut parts = arg.splitn(3, ':');
        let (path, sd, earlier) = (parts.next().unwrap(), parts.next().expect("<song>:<side>"), parts.next());
        let p = file::load(Path::new(path)).unwrap();
        let q = side::project_on(&p, if sd == "nes" { Side::Nes } else { Side::Studio });
        let stem = Path::new(path).file_stem().unwrap().to_string_lossy().to_string();
        let name = format!("{stem}_{sd}");
        let o = Options { range: Range::Song, single: true, split: false, json: false, stems: Stems::None, loudness: Loudness::Lufs { lufs: LUFS, ceiling_dbtp: CEILING }, ..Options::default() };
        let r = gx::export(&q, &o, &tmp, "b", &Control::default()).unwrap();
        let (now, ch) = read(&tmp.join("b.wav"));
        std::fs::copy(tmp.join("b.wav"), out.join(format!("{name}_now.wav"))).unwrap();
        let ln = row(&mut rows, &format!("{name}_now.wav"), &now, ch);
        if let Some(e) = earlier {
            let (x, ch) = read(Path::new(e));
            let le = gx::measure_ch(&x, 48_000, ch).unwrap().0;
            let k = 10f64.powf((ln - le) / 20.0) as f32;
            let m: Vec<f32> = x.iter().map(|v| v * k).collect();
            std::fs::write(out.join(format!("{name}_earlier_matched.wav")), gx::wav_bytes_ch(&m, 48_000, 16, ch, None)).unwrap();
            row(&mut rows, &format!("{name}_earlier_matched.wav"), &m, ch);
        }
        let lv = r.level.map_or(String::new(), |l| format!(" (limited {:.2} dB{})", l.limited_db, if l.capped { ", capped" } else { "" }));
        rows.push(format!("| | export: {}{lv} | | | | |", r.notes.first().cloned().unwrap_or_default()));
    }
    let _ = std::fs::remove_dir_all(&tmp);
    let md = format!(
        "# XP1 listening pack: Streaming -14 LUFS / -1 dBTP\n\nLoudness: EBU R128 integrated, mono as dual mono (`measure_ch`). True peak by ebur128 (4x) and by the limiter's own 4x detector.\n\n| File | Channels | LUFS | dBTP (ebur128) | dBTP (limiter's) | Sample peak dBFS |\n|---|---|---|---|---|---|\n{}\n",
        rows.join("\n")
    );
    std::fs::write(out.join("levels.md"), md).unwrap();
}
