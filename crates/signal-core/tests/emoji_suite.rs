use signal_core::emoji::{EmojiCatalog, EmojiCategory, SkinTone};
use std::collections::HashSet;

#[test]
fn catalog_contains_complete_emoji_set() {
    let catalog = EmojiCatalog::new();
    assert!(
        catalog.all().len() > 1_500,
        "expected > 1500 emojis, found {}",
        catalog.all().len()
    );
    assert_eq!(EmojiCategory::ALL.len(), 9);
}

#[test]
fn all_nine_categories_are_non_empty() {
    let catalog = EmojiCatalog::new();
    for category in EmojiCategory::ALL {
        let entries = catalog.by_category(*category);
        assert!(
            !entries.is_empty(),
            "category {category:?} should not be empty"
        );
        assert!(!category.label().is_empty());
        assert!(!category.icon().is_empty());
    }
}

#[test]
fn shortcode_lookup_finds_expected_glyphs() {
    let catalog = EmojiCatalog::new();
    let cases = [
        (":lock:", "🔒"),
        (":blue_heart:", "💙"),
        (":thumbsup:", "👍"),
        (":rocket:", "🚀"),
        (":crab:", "🦀"),
        ("lock", "🔒"),
        ("blue_heart", "💙"),
        ("thumbsup", "👍"),
        ("rocket", "🚀"),
        ("crab", "🦀"),
    ];
    for (shortcode, glyph) in cases {
        let entry = catalog
            .find_by_shortcode(shortcode)
            .unwrap_or_else(|| panic!("missing shortcode {shortcode}"));
        assert_eq!(entry.glyph, glyph, "shortcode {shortcode}");
    }

    // Signal-specific alias remains supported.
    assert_eq!(
        catalog.find_by_shortcode(":encrypted:").unwrap().glyph,
        "🔒"
    );
}

#[test]
fn keyword_search_finds_expected_emojis() {
    let catalog = EmojiCatalog::new();
    let cases = [
        ("fire", "🔥"),
        ("cat", "🐈"),
        ("flag", "🏳️"),
        ("pizza", "🍕"),
    ];
    for (query, expected_prefix) in cases {
        let hits = catalog.search(query);
        assert!(
            !hits.is_empty(),
            "search for {query:?} should return results"
        );
        assert!(
            hits.iter().any(|e| e.glyph.starts_with(expected_prefix)),
            "search for {query:?} should include {expected_prefix}, got {:?}",
            hits.iter().map(|e| e.glyph).collect::<Vec<_>>()
        );
    }

    // Alias-based searches still resolve.
    assert!(catalog.search("rust").iter().any(|e| e.glyph == "🦀"));
    assert!(
        catalog
            .search(":blue_heart:")
            .iter()
            .any(|e| e.glyph == "💙")
    );
}

#[test]
fn skin_tone_application_works() {
    let catalog = EmojiCatalog::new();
    let mut seen = HashSet::new();
    for tone in SkinTone::ALL {
        assert!(!tone.label().is_empty());
        assert!(!tone.swatch().is_empty());
        let glyph = catalog.apply_skin_tone("👍", *tone);
        assert!(
            seen.insert(glyph.clone()),
            "tone {tone:?} produced duplicate glyph {glyph}"
        );
        assert_eq!(catalog.apply_skin_tone("🔒", *tone), "🔒");
    }
    assert_eq!(catalog.apply_skin_tone("👍", SkinTone::Default), "👍");
    assert_eq!(catalog.apply_skin_tone("👍", SkinTone::Dark), "👍🏿");
}

#[test]
fn recent_emojis_deduplicate_and_keep_most_recent_first() {
    let mut catalog = EmojiCatalog::new();
    for glyph in ["😀", "🔥", "👍", "🔥"] {
        catalog.record_recent(glyph);
    }
    assert_eq!(catalog.recent(), &["🔥", "👍", "😀"]);

    for i in 0..30 {
        catalog.record_recent(&format!("😀{i}"));
    }
    assert_eq!(catalog.recent().len(), 24);
    assert_eq!(catalog.recent()[0], "😀29");
}
