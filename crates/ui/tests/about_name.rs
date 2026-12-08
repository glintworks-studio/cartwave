//! The name on Cartwave: the About panel, the author and the packaging
//! metadata say Jeffrey Scott Frederick, and nothing a user sees says
//! Glintworks Studio (the owner's decision, 2026-12-07).

const NAME: &str = "Jeffrey Scott Frederick";

/// The manifests whose `authors`, `description` and bundle metadata a
/// package or installer shows.
const MANIFESTS: &[(&str, &str)] = &[
    ("app", include_str!("../../app/Cargo.toml")),
    ("ui", include_str!("../Cargo.toml")),
    ("engine", include_str!("../../engine/Cargo.toml")),
    ("chip", include_str!("../../chip/Cargo.toml")),
];

/// True when `text` names the old publisher ("Glintworks" as a word, with or
/// without "Studio"); identifiers such as `studio.glintworks.cartwave` and
/// the website's domain are not names and are left alone.
fn names_glintworks(text: &str) -> bool {
    let lower = text.to_lowercase();
    lower.match_indices("glintworks").any(|(i, m)| {
        let before = lower[..i].chars().next_back();
        let after = lower[i + m.len()..].chars().next();
        before != Some('.') && after != Some('.') && after != Some('-') && after != Some('_')
    })
}

#[test]
fn the_author_is_jeffrey_scott_frederick() {
    assert_eq!(ui::identity::AUTHOR, NAME);
}

#[test]
fn about_says_made_by_the_author_with_a_copyright_line() {
    let lines = ui::views::modal::about_lines();
    assert!(lines.iter().any(|l| l.contains(&format!("© 2026 {NAME}"))), "{lines:#?}");
    for l in &lines {
        assert!(!names_glintworks(l), "About still names Glintworks: {l}");
        assert!(!l.to_lowercase().contains("glintworks"), "About still shows glintworks: {l}");
    }
}

#[test]
fn the_licence_line_stays() {
    let lines = ui::views::modal::about_lines();
    assert!(lines.iter().any(|l| l == "License: MIT OR Apache-2.0."), "{lines:#?}");
}

#[test]
fn every_manifest_names_the_author() {
    for (krate, toml) in MANIFESTS {
        let authors = toml.lines().find(|l| l.starts_with("authors")).unwrap_or_else(|| panic!("{krate}: no authors"));
        assert_eq!(authors, format!("authors = [\"{NAME}\"]"), "{krate}");
        for line in toml.lines().filter(|l| !l.trim_start().starts_with('#')) {
            assert!(!names_glintworks(line), "{krate}/Cargo.toml still names Glintworks: {line}");
        }
    }
}

#[test]
fn the_bundle_carries_the_copyright_line() {
    let app = MANIFESTS[0].1;
    let bundle = app.split("[package.metadata.bundle]").nth(1).expect("app has bundle metadata");
    assert!(bundle.lines().any(|l| l == format!("copyright = \"© 2026 {NAME}\"")), "{bundle}");
}

#[test]
fn the_name_check_tells_names_from_identifiers() {
    assert!(names_glintworks("Made by Glintworks"));
    assert!(names_glintworks("Glintworks Studio"));
    assert!(!names_glintworks("studio.glintworks.cartwave"));
    assert!(!names_glintworks("https://glintworks.studio"));
}
