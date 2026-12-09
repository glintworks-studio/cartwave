//! MS4 (F6): the browser's search puts name matches first, and Down from
//! the search field lands on the first result (Live 4.2, Search Bar).

use super::*;

fn words(q: &str) -> Vec<String> {
    q.split_whitespace().map(|w| w.to_lowercase()).collect()
}

/// The preset names of a search's item rows, in order.
fn names(rows: &[Row]) -> Vec<String> {
    rows.iter().filter_map(|r| if let Row::Item { item: Item::Preset(i), .. } = r { Some(bank::get(*i).unwrap().name.clone()) } else { None }).collect()
}

/// A search over Sounds the way `refresh` runs it.
fn search_sounds(q: &str, ranked: bool) -> Vec<Row> {
    let w = words(q);
    let lib = bank::library();
    let mut rows = Vec::new();
    if ranked {
        let rank = |it: &Item| match it {
            Item::Preset(i) => bank::get(*i).filter(|p| p.matches(&w)).map(|p| name_rank(&p.name, &w)),
            _ => None,
        };
        push_ranked(&mut rows, &lib.sounds, &["Sounds".into()], 1, &rank);
    } else {
        let keep = |it: &Item| matches!(it, Item::Preset(i) if bank::get(*i).unwrap().matches(&w));
        push_folder(&mut rows, &lib.sounds, &["Sounds".into()], 1, &|_| true, Some(&keep));
    }
    rows
}

#[test]
fn a_name_that_starts_with_each_word_ranks_first() {
    assert_eq!(name_rank("Round Triangle Bass", &words("round tri")), 0);
    assert_eq!(name_rank("Round Triangle Bass", &words("Bass round")), 0, "any word order");
    assert_eq!(name_rank("Round Triangle Bass", &words("ound")), 1, "inside a word: in the name, not a prefix");
    assert_eq!(name_rank("Ocarina", &words("round tri")), 2, "the match is in its blurb, not its name");
    assert_eq!(name_rank("Echo Square", &words("echo")), 0);
}

/// F6: "round tri" listed Ocarina and drum hits before Round Triangle Bass.
#[test]
fn round_tri_puts_round_triangle_bass_first() {
    assert!(bank::find("Round Triangle Bass").is_some() && bank::find("Ocarina").is_some(), "setup: the presets the friction names");
    let ranked = names(&search_sounds("round tri", true));
    assert_eq!(ranked.first().map(String::as_str), Some("Round Triangle Bass"), "ranked: {ranked:?}");
    // Every result still matches all the words (Live 4.2), name or not.
    let w = words("round tri");
    assert!(ranked.iter().all(|n| bank::find(n).unwrap().matches(&w)));
    // The library's order (what the search showed before) has the same set.
    let mut plain = names(&search_sounds("round tri", false));
    let mut sorted = ranked.clone();
    plain.sort();
    sorted.sort();
    assert_eq!(plain, sorted, "ranking only reorders");
}

#[test]
fn ranked_results_keep_their_folders_open_and_above_them() {
    let rows = search_sounds("round tri", true);
    assert!(matches!(rows.first(), Some(Row::Folder { open: true, .. })), "a folder heads the results");
    assert!(rows.iter().all(|r| !matches!(r, Row::Folder { open: false, .. })));
    // Each item sits right under its folder chain: the row before it is its
    // folder or a sibling item at the same depth.
    for (k, r) in rows.iter().enumerate().skip(1) {
        if let Row::Item { depth, .. } = r {
            let prev = &rows[k - 1];
            assert!(matches!(prev, Row::Folder { depth: d, .. } if *d + 1 == *depth) || matches!(prev, Row::Item { depth: d, .. } if d == depth), "row {k} has no parent above it");
        }
    }
}

#[test]
fn ties_keep_the_library_order() {
    // "echo": every name match ranks 0, so the order is the library's.
    let w = words("echo");
    let ranked = names(&search_sounds("echo", true));
    let zeros: Vec<&String> = ranked.iter().filter(|n| name_rank(n, &w) == 0).collect();
    let plain = names(&search_sounds("echo", false));
    let plain_zeros: Vec<&String> = plain.iter().filter(|n| name_rank(n, &w) == 0).collect();
    assert_eq!(zeros, plain_zeros);
    assert_eq!(ranked.iter().position(|n| name_rank(n, &w) != 0).unwrap_or(ranked.len()), zeros.len(), "name matches first");
}

/// Down from the search field selects the first result, never a folder.
#[test]
fn the_first_result_is_the_first_item_row() {
    let rows = search_sounds("round tri", true);
    let i = first_item(&rows).expect("a result");
    assert!(matches!(rows[i], Row::Item { item: Item::Preset(p), .. } if bank::get(p).unwrap().name == "Round Triangle Bass"));
    assert_eq!(first_item(&[Row::Folder { path: vec!["Sounds".into()], depth: 0, open: true }]), None);
}
