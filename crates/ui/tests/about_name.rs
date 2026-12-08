//! The name on Cartwave: the About panel, the author and the packaging
//! metadata say Jeffrey Scott Frederick, and nothing a user sees and no
//! identifier says Glintworks, except the repository's URL (the owner's
//! decisions, 2026-12-07).

const NAME: &str = "Jeffrey Scott Frederick";

/// The manifests whose `authors`, `description` and bundle metadata a
/// package or installer shows.
const MANIFESTS: &[(&str, &str)] = &[
    ("app", include_str!("../../app/Cargo.toml")),
    ("ui", include_str!("../Cargo.toml")),
    ("engine", include_str!("../../engine/Cargo.toml")),
    ("chip", include_str!("../../chip/Cargo.toml")),
];

/// The one place "glintworks" may stay: the repository's URL (the GitHub
/// organisation's name is the owner's to change).
const REPO_URL: &str = "https://github.com/glintworks-studio/cartwave";

/// True when `text` says Glintworks anywhere outside the repository's URL:
/// a name, an identifier or a domain.
fn names_glintworks(text: &str) -> bool {
    text.replace(REPO_URL, "").to_lowercase().contains("glintworks")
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
        let field = |k: &str| toml.lines().find(|l| l.starts_with(k)).unwrap_or_else(|| panic!("{krate}: no {k}"));
        assert_eq!(field("authors"), format!("authors = [\"{NAME}\"]"), "{krate}");
        assert_eq!(field("homepage"), format!("homepage = \"{REPO_URL}\""), "{krate}");
        for line in toml.lines() {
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
fn no_identifier_says_glintworks() {
    assert_eq!(ui::identity::APP_ID, "com.jeffreyscottfrederick.cartwave");
    let app = MANIFESTS[0].1;
    let bundle = app.split("[package.metadata.bundle]").nth(1).expect("app has bundle metadata");
    assert!(bundle.lines().any(|l| l == format!("identifier = \"{}\"", ui::identity::APP_ID)), "{bundle}");
}

#[test]
fn the_name_check_allows_only_the_repo_url() {
    assert!(names_glintworks("Made by Glintworks"));
    assert!(names_glintworks("Glintworks Studio"));
    assert!(names_glintworks("studio.glintworks.cartwave"));
    assert!(names_glintworks("https://glintworks.studio"));
    assert!(!names_glintworks("homepage = \"https://github.com/glintworks-studio/cartwave\""));
}
