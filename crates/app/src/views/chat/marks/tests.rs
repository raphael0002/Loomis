use super::{Change, Format, change};

/// `text` with the chosen part between `[` and `]`, after `format`, written the same way.
fn after(text: &str, format: Format) -> String {
    let start = text.find('‹').unwrap();
    let end = text.find('›').unwrap() - '‹'.len_utf8();
    let bare = text.replace(['‹', '›'], "");
    let Change {
        range,
        text,
        selected,
    } = change(&bare, start..end, format);
    let mut made = bare;
    made.replace_range(range, &text);
    made.insert(selected.end, '›');
    made.insert(selected.start, '‹');
    made
}

#[test]
fn marks_go_on_and_come_off_again() {
    for (format, on) in [
        (Format::Bold, "a **‹word›** b"),
        (Format::Italic, "a *‹word›* b"),
        (Format::Struck, "a ~~‹word›~~ b"),
        (Format::Code, "a `‹word›` b"),
        (Format::Hidden, "a ||‹word›|| b"),
    ] {
        assert_eq!(after("a ‹word› b", format), on);
        assert_eq!(after(on, format), "a ‹word› b");
    }
    // The marks may be part of what is selected.
    assert_eq!(after("a ‹**word**› b", Format::Bold), "a ‹word› b");
}

#[test]
fn bold_and_italic_live_side_by_side() {
    assert_eq!(after("**‹word›**", Format::Italic), "***‹word›***");
    assert_eq!(after("***‹word›***", Format::Bold), "*‹word›*");
    assert_eq!(after("***‹word›***", Format::Italic), "**‹word›**");
}

#[test]
fn spaces_stay_outside_and_nothing_selected_waits_between_the_marks() {
    assert_eq!(after("a‹ word ›b", Format::Bold), "a **‹word›** b");
    assert_eq!(after("a ‹›b", Format::Bold), "a **‹›**b");
    assert_eq!(after("‹नमस्ते 👋🏽›", Format::Bold), "**‹नमस्ते 👋🏽›**");
}

#[test]
fn code_of_several_lines_is_a_block_and_a_link_waits_for_its_other_half() {
    assert_eq!(after("‹a\nb›", Format::Code), "```\n‹a\nb›\n```");
    assert_eq!(after("see ‹this›", Format::Link), "see [this](‹https://›)");
    assert_eq!(
        after("see ‹https://a.example›", Format::Link),
        "see [‹words›](https://a.example)"
    );
}

#[test]
fn a_block_of_code_comes_off_again() {
    let block = "say\n```\n‹a\nb›\n```\nend";
    assert_eq!(after(block, Format::Code), "say\n‹a\nb›\nend");
    // The marks may be part of what is selected, with the name of the language.
    let whole = "‹```\na\nb\n```›";
    assert_eq!(after(whole, Format::Code), "‹a\nb›");
    let named = "‹```rust\na\nb\n```›";
    assert_eq!(after(named, Format::Code), "‹a\nb›");
    // What stands between two blocks is in neither.
    let between = "```\na\n```\n‹b\nc›\n```\nd\n```";
    let made = after(between, Format::Code);
    assert!(made.contains("```\n```\n‹b\nc›\n```\n```"), "{made}");
}
