//! The ROM title screen's art and layout (T51b; phase A spec §5.3): our own
//! font, frame and icons, drawn here for Cartwave (no third-party asset;
//! `docs/ASSETS.md`), the background palette chosen from VISUAL-SPEC's
//! colours, and the nametable as a few records the shell copies to the PPU.
//!
//! **CHR** (pattern table 0, background): tile 0 blank; 1-6 the frame (a
//! double line with rounded corners); 7 the divider (one period of a square
//! wave); 8 the play icon; 9 the stop icon; $20-$5F the font, at their ASCII
//! codes. The font is 5 × 7, squared (curves become right angles), with a
//! one-pixel drop shadow down and right in colour 2.
//!
//! **Palette.** VISUAL-SPEC's window is near black, text hi `#E6E6E6`, mid
//! `#9A9A9A` / lo `#808080`, inactive indicators `#4A4A4A`, and lime
//! `#C7D74E` only for on-states (the display's Play indicator: here the play
//! icon while playing). Each is the nearest NES colour under our own NTSC
//! model ([`nes_rgb`], a test keeps the choice nearest).

/// Frame tiles, the divider and the icons.
pub const T_H: u8 = 1;
pub const T_V: u8 = 2;
pub const T_TL: u8 = 3;
pub const T_TR: u8 = 4;
pub const T_BL: u8 = 5;
pub const T_BR: u8 = 6;
pub const T_WAVE: u8 = 7;
pub const T_PLAY: u8 = 8;
pub const T_STOP: u8 = 9;

/// The font: 5 × 7, rows top to bottom, bit 4 the leftmost pixel; $20-$5F.
const FONT: [[u8; 7]; 64] = [
    [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00], // ' '
    [0x04, 0x04, 0x04, 0x04, 0x04, 0x00, 0x04], // !
    [0x0A, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x00], // "
    [0x0A, 0x1F, 0x0A, 0x0A, 0x1F, 0x0A, 0x00], // #
    [0x04, 0x1F, 0x14, 0x1F, 0x05, 0x1F, 0x04], // $
    [0x19, 0x19, 0x02, 0x04, 0x08, 0x13, 0x13], // %
    [0x1C, 0x14, 0x1C, 0x08, 0x15, 0x12, 0x1D], // &
    [0x04, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00], // '
    [0x06, 0x04, 0x08, 0x08, 0x08, 0x04, 0x06], // (
    [0x0C, 0x04, 0x02, 0x02, 0x02, 0x04, 0x0C], // )
    [0x00, 0x15, 0x0E, 0x1F, 0x0E, 0x15, 0x00], // *
    [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00], // +
    [0x00, 0x00, 0x00, 0x00, 0x0C, 0x04, 0x08], // ,
    [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00], // -
    [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C], // .
    [0x01, 0x01, 0x02, 0x04, 0x08, 0x10, 0x10], // /
    [0x1F, 0x11, 0x13, 0x15, 0x19, 0x11, 0x1F], // 0
    [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E], // 1
    [0x1F, 0x01, 0x01, 0x1F, 0x10, 0x10, 0x1F], // 2
    [0x1F, 0x01, 0x01, 0x0F, 0x01, 0x01, 0x1F], // 3
    [0x11, 0x11, 0x11, 0x1F, 0x01, 0x01, 0x01], // 4
    [0x1F, 0x10, 0x10, 0x1E, 0x01, 0x01, 0x1E], // 5
    [0x1F, 0x10, 0x10, 0x1F, 0x11, 0x11, 0x1F], // 6
    [0x1F, 0x01, 0x01, 0x02, 0x04, 0x04, 0x04], // 7
    [0x1F, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x1F], // 8
    [0x1F, 0x11, 0x11, 0x1F, 0x01, 0x01, 0x1F], // 9
    [0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x0C, 0x00], // :
    [0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x04, 0x08], // ;
    [0x02, 0x04, 0x08, 0x10, 0x08, 0x04, 0x02], // <
    [0x00, 0x00, 0x1F, 0x00, 0x1F, 0x00, 0x00], // =
    [0x08, 0x04, 0x02, 0x01, 0x02, 0x04, 0x08], // >
    [0x1F, 0x01, 0x01, 0x07, 0x04, 0x00, 0x04], // ?
    [0x1F, 0x11, 0x17, 0x15, 0x17, 0x10, 0x1F], // @
    [0x1F, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11], // A
    [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E], // B
    [0x1F, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F], // C
    [0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E], // D
    [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F], // E
    [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10], // F
    [0x1F, 0x10, 0x10, 0x17, 0x11, 0x11, 0x1F], // G
    [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11], // H
    [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E], // I
    [0x01, 0x01, 0x01, 0x01, 0x11, 0x11, 0x1F], // J
    [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11], // K
    [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F], // L
    [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11], // M
    [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11], // N
    [0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F], // O
    [0x1F, 0x11, 0x11, 0x1F, 0x10, 0x10, 0x10], // P
    [0x1F, 0x11, 0x11, 0x11, 0x15, 0x13, 0x1F], // Q
    [0x1F, 0x11, 0x11, 0x1F, 0x14, 0x12, 0x11], // R
    [0x1F, 0x10, 0x10, 0x1F, 0x01, 0x01, 0x1F], // S
    [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04], // T
    [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F], // U
    [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04], // V
    [0x11, 0x11, 0x11, 0x15, 0x15, 0x15, 0x0A], // W
    [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11], // X
    [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04], // Y
    [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F], // Z
    [0x0E, 0x08, 0x08, 0x08, 0x08, 0x08, 0x0E], // [
    [0x10, 0x10, 0x08, 0x04, 0x02, 0x01, 0x01], // \
    [0x0E, 0x02, 0x02, 0x02, 0x02, 0x02, 0x0E], // ]
    [0x04, 0x0A, 0x11, 0x00, 0x00, 0x00, 0x00], // ^
    [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1F], // _
];

/// A tile as 8 rows of colour indices ('.' 0, '1'-'3').
type Pix = [[u8; 8]; 8];

fn parse(rows: [&str; 8]) -> Pix {
    let mut p = [[0u8; 8]; 8];
    for (y, r) in rows.iter().enumerate() {
        for (x, c) in r.bytes().enumerate() {
            p[y][x] = if c == b'.' { 0 } else { c - b'0' };
        }
    }
    p
}

fn mirror_x(p: Pix) -> Pix {
    let mut o = p;
    for (y, row) in p.iter().enumerate() {
        for x in 0..8 {
            o[y][7 - x] = row[x];
        }
    }
    o
}

fn mirror_y(p: Pix) -> Pix {
    let mut o = p;
    for y in 0..8 {
        o[7 - y] = p[y];
    }
    o
}

/// A font glyph in its cell: columns 1-5, rows 0-6, its shadow (colour 2)
/// one pixel down and right wherever the glyph itself isn't.
fn glyph(g: &[u8; 7]) -> Pix {
    let mut p = [[0u8; 8]; 8];
    for (y, bits) in g.iter().enumerate() {
        for x in 0..5 {
            if bits & (0x10 >> x) != 0 {
                p[y][x + 1] = 1;
            }
        }
    }
    for y in (0..7).rev() {
        for x in (1..6).rev() {
            if p[y][x] == 1 && p[y + 1][x + 1] == 0 {
                p[y + 1][x + 1] = 2;
            }
        }
    }
    p
}

/// Every tile the CHR holds, by index.
pub fn tiles() -> Vec<(u8, Pix)> {
    let h = parse(["........", "........", "22222222", "........", "........", "22222222", "........", "........"]);
    let v = parse(["..2..2..", "..2..2..", "..2..2..", "..2..2..", "..2..2..", "..2..2..", "..2..2..", "..2..2.."]);
    let tl = parse(["........", "........", "....2222", "...2....", "..2.....", "..2..222", "..2..2..", "..2..2.."]);
    let wave = parse(["........", "........", "2222...2", "...2...2", "...2...2", "...22222", "........", "........"]);
    let play = parse([".3......", ".33.....", ".333....", ".3333...", ".333....", ".33.....", ".3......", "........"]);
    let stop = parse(["........", ".22222..", ".22222..", ".22222..", ".22222..", ".22222..", "........", "........"]);
    let mut t = vec![(T_H, h), (T_V, v), (T_TL, tl), (T_TR, mirror_x(tl)), (T_BL, mirror_y(tl)), (T_BR, mirror_x(mirror_y(tl))), (T_WAVE, wave), (T_PLAY, play), (T_STOP, stop)];
    for (i, g) in FONT.iter().enumerate() {
        t.push((0x20 + i as u8, glyph(g)));
    }
    t
}

/// The 8 KB CHR ROM: the tiles in pattern table 0 (two bit planes per tile).
pub fn chr() -> Vec<u8> {
    let mut c = vec![0u8; super::CHR];
    for (i, p) in tiles() {
        let at = i as usize * 16;
        for (y, row) in p.iter().enumerate() {
            for (x, &v) in row.iter().enumerate() {
                c[at + y] |= (v & 1) << (7 - x);
                c[at + 8 + y] |= (v >> 1 & 1) << (7 - x);
            }
        }
    }
    c
}

// ----------------------------------------------------------------------------
// Colours
// ----------------------------------------------------------------------------

/// The NES's RGB for colour `c` ($00-$3F), from our own model of the PPU's
/// NTSC signal (NESdev "NTSC video": twelve phases per colour cycle; a
/// colour is the high level for six of them and the low level for the
/// other six, $x0 high only, $xD low only, $xE/$xF black; decoded as YIQ).
/// An estimate: real sets and emulators differ in hue and gamma. The decoder's
/// phase (`HUE`) puts $x6 at red, $x8 at yellow, $xA at green and $x1/$x2 at
/// blue, as the palette is commonly described (unverified beyond that).
pub fn nes_rgb(c: u8) -> [u8; 3] {
    const HUE: f64 = 4.0;
    const LO: [f64; 4] = [0.350, 0.518, 0.962, 1.550];
    const HI: [f64; 4] = [1.094, 1.506, 1.962, 1.962];
    const BLACK: f64 = 0.518;
    const WHITE: f64 = 1.962;
    let (hue, lum) = ((c & 0x0F) as i32, (c >> 4 & 3) as usize);
    let (lo, hi) = match hue {
        0 => (HI[lum], HI[lum]),
        0x0D => (LO[lum], LO[lum]),
        0x0E | 0x0F => (BLACK, BLACK),
        _ => (LO[lum], HI[lum]),
    };
    let (mut y, mut i, mut q) = (0.0, 0.0, 0.0);
    for p in 0..12 {
        let on = (hue + p) % 12 < 6;
        let v = ((if on { hi } else { lo }) - BLACK) / (WHITE - BLACK);
        let a = std::f64::consts::PI * (p as f64 + HUE) / 6.0;
        y += v / 12.0;
        i += v * a.cos() / 12.0;
        q += v * a.sin() / 12.0;
    }
    let to = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    [to(y + 0.956 * i + 0.621 * q), to(y - 0.272 * i - 0.647 * q), to(y - 1.106 * i + 1.703 * q)]
}

/// The NES colours a palette may use: not $xE/$xF (black, except $0F),
/// not $0D (below black, upsets some sets).
pub fn usable(c: u8) -> bool {
    c < 0x40 && c != 0x0D && (c & 0x0F < 0x0E || c == 0x0F)
}

/// A grey: the $x0 and $xD columns and black.
pub fn neutral(c: u8) -> bool {
    matches!(c & 0x0F, 0x00 | 0x0D) || c == 0x0F
}

/// The nearest usable NES colour to `rgb` (squared distance); a grey stays
/// a grey (the model's tinted colours can sit nearer a grey than the
/// greys do, and would read as a tint on a set).
pub fn nearest(rgb: [u8; 3]) -> u8 {
    let grey = rgb[0] == rgb[1] && rgb[1] == rgb[2];
    let d = |c: u8| {
        let n = nes_rgb(c);
        (0..3).map(|k| (n[k] as i32 - rgb[k] as i32).pow(2)).sum::<i32>()
    };
    (0..0x40).filter(|&c| usable(c) && (!grey || neutral(c))).min_by_key(|&c| d(c)).unwrap()
}

/// VISUAL-SPEC's colours the screen uses: (what, sRGB).
pub const SPEC: [(&str, [u8; 3]); 5] = [
    ("window", [0x0A, 0x0A, 0x0A]),
    ("text hi", [0xE6, 0xE6, 0xE6]),
    ("text mid", [0x9A, 0x9A, 0x9A]),
    ("indicator off", [0x4A, 0x4A, 0x4A]),
    ("lime", [0xC7, 0xD7, 0x4E]),
];

/// The background palettes ($3F00-$3F0F). 0: title and status (text hi,
/// shadow and frame, lime); 1: author and hint (text mid). The others
/// repeat 0.
pub fn palette() -> [u8; 16] {
    let [win, hi, mid, off, lime] = SPEC.map(|s| nearest(s.1));
    let p0 = [win, hi, off, lime];
    let p1 = [win, mid, off, lime];
    let mut p = [0u8; 16];
    for (k, v) in [p0, p1, p0, p0].iter().flatten().enumerate() {
        p[k] = *v;
    }
    p
}

// ----------------------------------------------------------------------------
// The screen
// ----------------------------------------------------------------------------

/// Text slots: the inside of the frame, 26 tiles.
pub const WIDTH: usize = 26;
const LEFT: usize = 3;
pub const ROW_TITLE: usize = 6;
pub const ROW_WAVE: usize = 11;
pub const ROW_AUTHOR: usize = 14;
pub const ROW_STATUS: usize = 19;
pub const ROW_HINT: usize = 23;
pub const STATUS_COL: usize = 11;
pub const STATUS_LEN: usize = 9;
/// The words under the title.
pub const HINT: &str = "A OR START: PLAY / STOP";

/// The nametable address of tile (`col`, `row`).
pub fn nt(col: usize, row: usize) -> u16 {
    0x2000 + (row * 32 + col) as u16
}

/// A character as a tile: upper case; anything the font lacks is '?'.
pub fn tile_of(c: char) -> u8 {
    let c = c.to_ascii_uppercase();
    if (' '..='_').contains(&c) {
        c as u8
    } else {
        b'?'
    }
}

/// `s` centred in a slot of `WIDTH` tiles (cut at the slot's end).
pub fn centred(s: &str) -> [u8; WIDTH] {
    let t: Vec<u8> = s.trim().chars().map(tile_of).take(WIDTH).collect();
    let mut o = [b' '; WIDTH];
    let at = (WIDTH - t.len()) / 2;
    o[at..at + t.len()].copy_from_slice(&t);
    o
}

/// The title on up to two lines of `WIDTH`: broken at the last space that
/// fits (or cut), the second line cut with "..." when it runs over.
pub fn title_lines(title: &str) -> [String; 2] {
    let t: String = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let n = t.chars().count();
    if n <= WIDTH {
        return [t, String::new()];
    }
    let chars: Vec<char> = t.chars().collect();
    let cut = chars[..=WIDTH].iter().rposition(|&c| c == ' ').filter(|&i| i > 0).unwrap_or(WIDTH);
    let first: String = chars[..cut].iter().collect();
    let rest: String = chars[cut..].iter().collect::<String>().trim().to_string();
    let second = if rest.chars().count() > WIDTH { format!("{}...", rest.chars().take(WIDTH - 3).collect::<String>()) } else { rest };
    [first, second]
}

/// The status line: icon, space, word; while playing, then while stopped.
pub fn status() -> [[u8; STATUS_LEN]; 2] {
    let line = |icon: u8, w: &str| {
        let mut o = [b' '; STATUS_LEN];
        o[0] = icon;
        for (k, c) in w.chars().enumerate() {
            o[2 + k] = tile_of(c);
        }
        o
    };
    [line(T_PLAY, "PLAYING"), line(T_STOP, "STOPPED")]
}

/// One PPU write run: from `addr`, `bytes` (or `bytes[0]` `len` times),
/// across (+1) or down (+32).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub addr: u16,
    pub down: bool,
    pub repeat: Option<u8>,
    pub bytes: Vec<u8>,
    pub len: usize,
}

impl Run {
    fn copy(addr: u16, b: &[u8]) -> Self {
        Self { addr, down: false, repeat: None, bytes: b.to_vec(), len: b.len() }
    }
    fn fill(addr: u16, down: bool, v: u8, len: usize) -> Self {
        Self { addr, down, repeat: Some(v), bytes: vec![v], len }
    }
    /// As the shell reads it: address (high, low), then bit 7 repeat, bit 6
    /// down, bits 0-5 the length (1-63), then the bytes (one if repeated).
    pub fn encode(&self, out: &mut Vec<u8>) {
        assert!((1..64).contains(&self.len));
        out.extend_from_slice(&self.addr.to_be_bytes());
        out.push((self.repeat.is_some() as u8) << 7 | (self.down as u8) << 6 | self.len as u8);
        out.extend_from_slice(&self.bytes);
    }
}

/// The screen as runs over a cleared nametable (tile 0, attributes 0):
/// the palette, the frame, the title, the divider, the author, the hint,
/// and the attributes that give the author and the hint palette 1. The
/// status line is the NMI's.
pub fn screen(title: &str, author: &str) -> Vec<Run> {
    let (l, r, top, bottom) = (LEFT - 1, LEFT + WIDTH, 3, 26);
    let mut v = vec![Run::copy(0x3F00, &palette())];
    for (row, a, b) in [(top, T_TL, T_TR), (bottom, T_BL, T_BR)] {
        v.push(Run::copy(nt(l, row), &[a]));
        v.push(Run::fill(nt(LEFT, row), false, T_H, WIDTH));
        v.push(Run::copy(nt(r, row), &[b]));
    }
    for col in [l, r] {
        v.push(Run::fill(nt(col, top + 1), true, T_V, bottom - top - 1));
    }
    let [t1, t2] = title_lines(title);
    v.push(Run::copy(nt(LEFT, ROW_TITLE), &centred(&t1)));
    v.push(Run::copy(nt(LEFT, ROW_TITLE + 2), &centred(&t2)));
    v.push(Run::fill(nt(8, ROW_WAVE), false, T_WAVE, 16));
    v.push(Run::copy(nt(LEFT, ROW_AUTHOR), &centred(author)));
    v.push(Run::copy(nt(LEFT, ROW_HINT), &centred(HINT)));
    // Palette 1 for the bottom halves of attribute rows 3 (tile rows 14-15) and 5 (22-23).
    for row in [ROW_AUTHOR, ROW_HINT] {
        assert!(row % 4 >= 2, "a bottom half");
        v.push(Run::fill(0x23C0 + (row / 4 * 8) as u16, false, 0x50, 8));
    }
    v
}

/// The runs as the shell's data, ending in $FF.
pub fn encode(runs: &[Run]) -> Vec<u8> {
    let mut o = Vec::new();
    for r in runs {
        r.encode(&mut o);
    }
    o.push(0xFF);
    o
}
