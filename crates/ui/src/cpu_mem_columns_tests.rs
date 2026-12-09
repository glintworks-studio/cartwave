//! CPU / MEMORY on the display's lines (AL1, d-2026-12-09-1): two columns,
//! each value over its caption; the widest value and caption fit their
//! column at 100 % and 150 %, and the columns fill the 112 px read-out.

use crate::views::gfx::{self, Face};
use crate::views::topbar::{CpuMem, CPU_MEM_W, LABELS, NONE, STAT_VALUE_PX};

#[test]
fn the_columns_fill_the_read_out() {
    let [(l0, w0), (l1, w1)] = CpuMem::columns();
    assert_eq!(l0, 0.0);
    assert_eq!(l1 + w1, CPU_MEM_W);
    assert!(l1 - (l0 + w0) >= 8.0, "8 px at least between the columns");
    for v in [l1, w0, w1] {
        assert_eq!(v % 4.0, 0.0, "{v}: on the 4 px grid");
    }
}

#[test]
fn the_widest_value_and_caption_fit_their_column() {
    let cols = CpuMem::columns();
    for scale in [1.0f32, 1.5] {
        let vf = gfx::font(Face::SemiBold, STAT_VALUE_PX * scale);
        let lf = gfx::font(Face::SemiBold, 10.0 * scale);
        let vw = |t: &str| gfx::text_width(&vf, t) / scale;
        let lw = |t: &str| gfx::tracked_width(t, &lf, 0.1 * 10.0 * scale) / scale;
        for (k, values) in [["100%", NONE], ["9999 MB", NONE]].iter().enumerate() {
            let widest = values.iter().map(|v| vw(v)).fold(lw(LABELS[k]), f32::max);
            println!("{scale}: {} column {:.1} px wide, widest text {widest:.1} px", LABELS[k], cols[k].1);
            assert!(widest <= cols[k].1, "at {scale}: {} needs {widest:.1} px in a {} px column", LABELS[k], cols[k].1);
        }
    }
}
