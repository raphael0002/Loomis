use std::collections::HashSet;

use super::*;

#[test]
fn the_groups_hold_each_emoji_once_and_no_picture_this_computer_lacks() {
    let all: Vec<Emoji> = groups().iter().flat_map(|g| g.emoji.clone()).collect();
    assert_eq!(groups().len(), KINDS.len());
    assert!(all.len() > 1_500, "{}", all.len());
    let glyphs: HashSet<&str> = all.iter().map(|e| e.glyph).collect();
    assert_eq!(glyphs.len(), all.len());
    for emoji in &all {
        assert_eq!(domain::message_emoji(emoji.glyph), Some(emoji.glyph));
        assert!(!emoji.name.is_empty() && !emoji.code.is_empty());
    }
    assert!(!glyphs.contains("👍🏽"), "tones are picked for all at once");
    assert!(glyphs.contains("🏁") && glyphs.contains("🏳️‍🌈"));
    for flag in ["🇳🇵", "🏴󠁧󠁢󠁥󠁮󠁧󠁿"] {
        assert_eq!(glyphs.contains(flag), !cfg!(windows), "{flag}");
        assert_eq!(search(flag, 5).is_empty(), cfg!(windows));
    }
    for glyph in MESSAGE_EMOJI {
        assert!(glyphs.contains(glyph), "{glyph}");
    }
}

#[test]
fn a_search_has_the_best_match_first() {
    let first = |query: &str| search(query, 5).first().map(|e| e.glyph);
    for (query, glyph) in [
        (":roc", "🚀"),
        ("rocket", "🚀"),
        ("ROCKET ", "🚀"),
        ("heart", "❤️"),
        ("+1", "👍"),
        ("thumbs up", "👍"),
        ("thumbs_up", "👍"),
        (":tada:", "🎉"),
        ("party", "🎉"),
        ("cat", "🐱"),
        ("🚀", "🚀"),
        ("👍🏿", "👍"),
        ("sunglasses", "😎"),
        ("face sun", "🌞"),
    ] {
        assert_eq!(first(query), Some(glyph), "{query}");
    }
    for nothing in ["", "  ", ":", "::", "zzqq", "hello there"] {
        assert_eq!(first(nothing), None, "{nothing}");
    }
    assert_eq!(search("face", 7).len(), 7);
    assert_eq!(search("face", 0).len(), 0);
}

#[test]
fn a_tone_goes_on_what_has_tones() {
    assert_eq!(toned("👍", Tone::Medium), "👍🏽");
    assert_eq!(toned("👍🏿", Tone::Light), "👍🏻");
    assert_eq!(toned("👍🏿", Tone::None), "👍");
    assert_eq!(toned("🚀", Tone::Dark), "🚀");
    assert_eq!(toned("no emoji", Tone::Dark), "no emoji");
    assert_eq!(untoned("👍🏿"), Some("👍"));
    assert_eq!(untoned("x"), None);
    for tone in Tone::ALL {
        assert_eq!(Tone::from_number(tone.number()), tone);
    }
    assert_eq!(Tone::from_number(200), Tone::None);
}

#[test]
fn new_emoji_are_known_as_such() {
    assert!(is_recent("🫠") && is_recent("🥲"));
    assert!(!is_recent("👍") && !is_recent("not one"));
}
