//! MS10 (the owner's eye, d-2026-12-10-12): both rulers' scrub area (PH1)
//! is 12 px tall, and the pointer over it is its own cursor, not the arrow
//! every other place shows (Live shows its scrub cursor there).

use vizia::prelude::CursorIcon;

use crate::theme::tokens::{RULER_HEIGHT, RULER_SCRUB_H};
use crate::views::piano_roll::RULER_H;
use crate::views::ruler::{in_scrub_band, SCRUB_CURSOR};

#[test]
fn the_band_is_twelve_px_on_both_rulers() {
    assert_eq!(RULER_SCRUB_H, 12.0);
    for h in [RULER_HEIGHT, RULER_H] {
        assert!(in_scrub_band(h - 0.5, h), "ruler {h}: its last px");
        assert!(in_scrub_band(h - 11.5, h), "ruler {h}: 11.5 px up is still the band");
        assert!(!in_scrub_band(h - 12.5, h), "ruler {h}: above the band the ruler navigates");
        assert!(!in_scrub_band(h, h), "ruler {h}: below the ruler is not the band");
    }
    assert_eq!(RULER_H - RULER_SCRUB_H, 8.0, "the piano roll's ruler keeps 8 px to drag-zoom");
}

#[test]
fn the_band_has_its_own_cursor() {
    assert_eq!(SCRUB_CURSOR, CursorIcon::Hand);
    assert_ne!(SCRUB_CURSOR, CursorIcon::Default, "not the arrow of every other place");
    assert_ne!(SCRUB_CURSOR, CursorIcon::ZoomIn, "not the ruler's zoom cursor above it");
}
