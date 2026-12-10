//! MS10 (the owner's eye, d-2026-12-10-12): the arrangement ruler's scrub
//! area is 12 px tall, and the pointer over a scrub area is its own cursor,
//! not the arrow every other place shows (Live shows its scrub cursor there).
//! The piano roll's 20 px ruler keeps 8 px, so its zoom drag keeps 12.

use vizia::prelude::CursorIcon;

use crate::theme::tokens::{PIANO_RULER_SCRUB_H, RULER_HEIGHT, RULER_SCRUB_H};
use crate::views::piano_roll::RULER_H;
use crate::views::ruler::{in_scrub_band, scrub_h, SCRUB_CURSOR};

#[test]
fn the_arrangement_band_is_twelve_px() {
    let h = RULER_HEIGHT;
    assert_eq!(scrub_h(h), 12.0);
    assert_eq!(RULER_SCRUB_H, 12.0);
    assert!(in_scrub_band(h - 0.5, h), "its last px");
    assert!(in_scrub_band(h - 11.5, h), "11.5 px up is still the band");
    assert!(!in_scrub_band(h - 12.5, h), "above the band the ruler navigates");
    assert!(!in_scrub_band(h, h), "below the ruler is not the band");
}

#[test]
fn the_piano_roll_band_leaves_its_ruler_room_to_navigate() {
    assert_eq!(scrub_h(RULER_H), PIANO_RULER_SCRUB_H);
    assert!(!in_scrub_band(RULER_H * 0.5, RULER_H), "the ruler's middle zooms and scrolls (BA2)");
    assert!(in_scrub_band(RULER_H - 0.5, RULER_H));
}

#[test]
fn the_band_has_its_own_cursor() {
    assert_eq!(SCRUB_CURSOR, CursorIcon::Hand);
    assert_ne!(SCRUB_CURSOR, CursorIcon::Default, "not the arrow of every other place");
    assert_ne!(SCRUB_CURSOR, CursorIcon::ZoomIn, "not the ruler's zoom cursor above it");
}
