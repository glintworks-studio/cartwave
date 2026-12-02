//! Exact pixel comparison of window captures (T34; internal tool).
//!
//!   cargo run --release -p ui --example px_diff -- <a.png> <b.png> [more pairs...]
//!   cargo run --release -p ui --example px_diff -- --probe <a.png> <x> <y> [radius]
//!
//! For each pair: the size, the number of pixels whose channels differ at all
//! (threshold 0) and by more than 2 levels (the visual gate's rule), the
//! largest channel difference, and the first differing pixels with both
//! values. `--probe` prints the RGB values around one pixel. PNGs are decoded
//! by Skia (no new crate).

use vizia::vg;

struct Img {
    w: i32,
    h: i32,
    px: Vec<u8>,
}

fn load(p: &str) -> Img {
    let mut f = std::fs::File::open(p).unwrap_or_else(|e| panic!("{p}: {e}"));
    let mut codec = vg::codec::png_decoder::decode_stream(&mut f).unwrap_or_else(|e| panic!("{p}: {e:?}"));
    let d = codec.dimensions();
    let info = vg::ImageInfo::new(d, vg::ColorType::RGBA8888, vg::AlphaType::Unpremul, None);
    let image = codec.get_image(info.clone(), None).unwrap_or_else(|e| panic!("{p}: {e:?}"));
    let mut px = vec![0u8; (d.width * d.height * 4) as usize];
    assert!(image.read_pixels(&info, &mut px, (d.width * 4) as usize, (0, 0), vg::image::CachingHint::Allow), "{p}: read");
    Img { w: d.width, h: d.height, px }
}

fn rgb(i: &Img, x: i32, y: i32) -> [u8; 3] {
    let k = ((y * i.w + x) * 4) as usize;
    [i.px[k], i.px[k + 1], i.px[k + 2]]
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--probe") {
        let i = load(&args[1]);
        let (x, y): (i32, i32) = (args[2].parse().unwrap(), args[3].parse().unwrap());
        let r: i32 = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(2);
        println!("{} {}x{} around ({x},{y}), rows y, columns x (red channel; * = not grey)", args[1], i.w, i.h);
        print!("      ");
        for xx in x - r..=x + r {
            print!("{xx:>5}");
        }
        println!();
        for yy in y - r..=y + r {
            print!("{yy:>5} ");
            for xx in x - r..=x + r {
                if xx < 0 || yy < 0 || xx >= i.w || yy >= i.h {
                    print!("    -");
                    continue;
                }
                let c = rgb(&i, xx, yy);
                let grey = c[0] == c[1] && c[1] == c[2];
                print!("{:>4}{}", c[0], if grey { ' ' } else { '*' });
            }
            println!();
        }
        return;
    }
    assert!(!args.is_empty() && args.len().is_multiple_of(2), "pairs of PNGs");
    let mut total_exact = 0usize;
    for pair in args.chunks(2) {
        let (a, b) = (load(&pair[0]), load(&pair[1]));
        if (a.w, a.h) != (b.w, b.h) {
            println!("SIZE {}x{} vs {}x{}\t{}\t{}", a.w, a.h, b.w, b.h, pair[0], pair[1]);
            total_exact += 1;
            continue;
        }
        let (mut exact, mut over2, mut max) = (0usize, 0usize, 0u8);
        let mut first = Vec::new();
        for y in 0..a.h {
            for x in 0..a.w {
                let (p, q) = (rgb(&a, x, y), rgb(&b, x, y));
                let d = (0..3).map(|c| p[c].abs_diff(q[c])).max().unwrap();
                if d > 0 {
                    exact += 1;
                    if d > 2 {
                        over2 += 1;
                    }
                    max = max.max(d);
                    if first.len() < 12 {
                        first.push(format!("({x},{y}) {:?}->{:?}", p, q));
                    }
                }
            }
        }
        total_exact += exact;
        println!("{}x{}\tdiffer {exact}\tover2 {over2}\tmax {max}\t{}\t{}\t{}", a.w, a.h, pair[0], pair[1], first.join(" "));
    }
    println!("TOTAL differing pixels (threshold 0): {total_exact}");
}
