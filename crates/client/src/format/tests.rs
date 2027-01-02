use std::time::{Duration, Instant};

use proptest::prelude::*;

use super::*;

/// Spans as one line: `text{bi}`, with a letter for each look.
fn show(spans: &[Span]) -> String {
    let one = |span: &Span| {
        let looks = [
            (span.bold, "b"),
            (span.italic, "i"),
            (span.struck, "s"),
            (span.code, "c"),
            (span.hidden, "h"),
        ];
        let mut looks: String = looks
            .iter()
            .filter(|(on, _)| *on)
            .map(|(_, l)| *l)
            .collect();
        if let Some(link) = &span.link {
            looks.push('>');
            looks.push_str(link);
        }
        if looks.is_empty() {
            span.text.clone()
        } else {
            format!("[{}|{looks}]", span.text)
        }
    };
    spans.iter().map(one).collect()
}

fn text(raw: &str) -> String {
    match &read(raw)[..] {
        [Block::Text(spans)] => show(spans),
        other => panic!("{raw}: {other:?}"),
    }
}

#[test]
fn marks_in_pairs_change_how_text_looks() {
    for (raw, shown) in [
        ("**bold** and *italic*", "[bold|b] and [italic|i]"),
        ("_italic_ ~~gone~~", "[italic|i] [gone|s]"),
        ("say `a * b` ||secret||", "say [a * b|c] [secret|h]"),
        ("***both***", "[both|bi]"),
        ("***a* b**", "[a|bi][ b|b]"),
        ("***a** b*", "[a|bi][ b|i]"),
        ("**a *b***", "[a |b][b|bi]"),
        ("*a **b***", "[a |i][b|bi]"),
        ("**~~_||x||_~~**", "[x|bish]"),
        ("**one\ntwo**", "[one\ntwo|b]"),
        ("(*so*), **that**!", "([so|i]), [that|b]!"),
        ("**`a`**", "[a|bc]"),
        ("`` a`b ``", "[a`b|c]"),
        ("**שלום** _مرحبا_", "[שלום|b] [مرحبا|i]"),
        ("这是**粗体**文字", "这是[粗体|b]文字"),
        ("_b_c_ d", "[b_c|i] d"),
    ] {
        assert_eq!(text(raw), shown, "{raw}");
    }
}

#[test]
fn marks_without_a_pair_or_inside_words_stay_as_they_are() {
    for raw in [
        "snake_case_name",
        "_private and __init__",
        "2*3*4",
        "2 * 3 * 4",
        "2**3**4",
        "a||b||c || d",
        "**never closed",
        "never opened**",
        "*.rs and *.toml",
        "`never closed",
        "```never closed",
        "``````",
        "****",
        "~one~",
        "¯\\_(ツ)_/¯",
        "\\*not this\\*",
        "https://a.example/_one_/**two**/x_y_z",
        "see https://a.example/a_b_ and _",
        "@someone LOO-12",
        "> ",
        ">quote",
        "-5 degrees",
        "1.5 hours",
        "007. Bond",
        "-",
        "# no heading",
    ] {
        assert_eq!(text(raw), raw);
    }
    assert_eq!(text("*a **b* c"), "[a **b|i] c");
    assert_eq!(text("**a *b** c*"), "[a *b|b] c*");
    assert_eq!(text("***a** b"), "*[a|b] b");
}

#[test]
fn code_wins_over_everything() {
    assert_eq!(text("**a `b** c`"), "**a [b** c|c]");
    assert_eq!(
        text("`[a](https://b.example)`"),
        "[[a](https://b.example)|c]"
    );
    assert_eq!(
        text("[a `](https://b.example)`"),
        "[a [](https://b.example)|c]"
    );
    assert_eq!(
        read("**a\n```rust\nlet x = \"**\";\n```\nb**"),
        [
            Block::Text(vec![plain_span("**a")]),
            Block::Code {
                language: "rust".into(),
                text: "let x = \"**\";".into()
            },
            Block::Text(vec![plain_span("b**")]),
        ]
    );
}

fn plain_span(text: &str) -> Span {
    Span {
        text: text.into(),
        ..Span::default()
    }
}

#[test]
fn blocks_of_code_keep_every_letter() {
    for (raw, language, text) in [
        ("```one line```", "", "one line"),
        ("```\n  indented\n\nlast\n```", "", "  indented\n\nlast"),
        ("```c++\r\nx;\r\n```", "c++", "x;"),
        ("```rust```", "", "rust"),
        ("```rust\n```", "", "rust"),
        ("```two words\nmore```", "", "two words\nmore"),
    ] {
        let (language, text) = (language.to_owned(), text.to_owned());
        assert_eq!(read(raw), [Block::Code { language, text }], "{raw}");
    }
}

#[test]
fn quotes_and_lists_are_blocks() {
    let spans = |raw| vec![plain_span(raw)];
    assert_eq!(
        read("before\n> one\n>\n> two\nafter"),
        [
            Block::Text(spans("before")),
            Block::Quote(spans("one\n\ntwo")),
            Block::Text(spans("after")),
        ]
    );
    assert_eq!(
        read("- a\n- b\n\n3. c\n4. d\n4. e"),
        [
            Block::List {
                from: None,
                items: vec![spans("a"), spans("b")]
            },
            Block::List {
                from: Some(3),
                items: vec![spans("c"), spans("d")]
            },
            Block::List {
                from: Some(4),
                items: vec![spans("e")]
            },
        ]
    );
    // A mark does not reach from one item to the next.
    let [Block::List { items, .. }] = &read("- **a\n- b** *c*")[..] else {
        panic!("one list");
    };
    assert_eq!(
        (show(&items[0]), show(&items[1])),
        ("**a".into(), "b** [c|i]".into())
    );
    let [Block::Quote(quote)] = &read("> ```code``` *x*")[..] else {
        panic!("one quote");
    };
    assert_eq!(show(quote), "[code|c] [x|i]");
    assert_eq!(read(""), []);
    assert_eq!(read(" \n "), []);
}

#[test]
fn only_web_and_mail_addresses_are_links() {
    for (raw, shown) in [
        ("[docs](https://a.example/x)", "[docs|>https://a.example/x]"),
        ("**[docs](HTTP://a.example)**", "[docs|b>HTTP://a.example]"),
        ("[me](mailto:a@b.example)", "[me|>mailto:a@b.example]"),
        (
            "[w](https://a.example/Foo_(bar)) x",
            "[w|>https://a.example/Foo_(bar)] x",
        ),
        (
            "[2*3 a_b_](https://a.example)",
            "[2*3 a_b_|>https://a.example]",
        ),
        ("[[a](https://a.example)]", "[[a|>https://a.example]]"),
    ] {
        assert_eq!(text(raw), shown, "{raw}");
    }
    for raw in [
        "[x](javascript:alert(1))",
        "[x](file:///c:/windows)",
        "[x](loomis://open)",
        "[x](https:a.example)",
        "[x](https://)",
        "[x](mailto:)",
        "[x](a.example)",
        "[](https://a.example)",
        "[ ](https://a.example)",
        "[x] (https://a.example)",
        "[x](https://a.example",
        "[x](https://a. example)",
        "[x",
    ] {
        assert_eq!(text(raw), raw);
    }
    // Letters that only look like Latin ones are shown for what they are.
    let shown = text("[bank](https://аррӏе.example)");
    assert!(shown.contains("https://xn--"), "{shown}");
}

#[test]
fn one_line_without_marks() {
    for (raw, line) in [
        ("**a** _b_\n\n`c`", "a b c"),
        ("> one\n> two\n- three\n- four", "one two three four"),
        ("2. two\n3. three", "2. two 3. three"),
        ("```rust\nlet x;\n```", "let x;"),
        ("it is ||the **red** one||!", "it is Hidden text!"),
        ("[docs](https://a.example)", "docs"),
        ("2*3*4", "2*3*4"),
        ("", ""),
    ] {
        assert_eq!(plain(raw), line, "{raw}");
    }
}

#[test]
fn a_few_emoji_alone() {
    for raw in [
        "🚀",
        " 👍🏽 ❤️ ",
        "👩🏿‍❤️‍💋‍👨🏼",
        "🇳🇵🏳️‍🌈",
        "1️⃣",
        "\u{2764}",
        &"🎉".repeat(10),
    ] {
        assert!(only_emoji(raw), "{raw}");
    }
    for raw in [
        "",
        " ",
        "🚀!",
        "ok 👍",
        "1",
        "12",
        "*",
        &"🎉".repeat(11),
        &"a".repeat(10_000),
    ] {
        assert!(!only_emoji(raw), "{raw}");
    }
}

/// Everything somebody would read, with addresses and numbers.
fn all_text(raw: &str) -> String {
    let spans = |all: &mut String, spans: &[Span]| {
        for span in spans {
            all.push_str(&span.text);
            all.push_str(span.link.as_deref().unwrap_or_default());
        }
    };
    let mut all = String::new();
    for block in read(raw) {
        match block {
            Block::Text(s) | Block::Quote(s) => spans(&mut all, &s),
            Block::List { from, items } => {
                for (item, n) in items.iter().zip(0..) {
                    all.extend(from.map(|from| (from + n).to_string()));
                    spans(&mut all, item);
                }
            }
            Block::Code { language, text } => {
                all.push_str(&language);
                all.push_str(&text);
            }
        }
    }
    all
}

fn letters(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).collect()
}

#[test]
fn hostile_text_takes_no_longer_than_any_other() {
    let long = 200_000;
    for part in [
        "*",
        "**a ",
        "*a ",
        "_a",
        "||a ",
        "~~",
        "`",
        "`a",
        "``a`",
        "```",
        "``` ",
        "> ```a\n",
        "> ``` ",
        "[",
        "[a](",
        "[a](https://x",
        "[a](https://x(",
        "(",
        "- ",
        "> ",
        ">\n",
        "1. a\n",
        "\n",
        "*a **b ",
        "***a ",
        "**a *b** ",
        "a*** ",
        "https://",
        "https://*",
        "h",
        "\u{202E}*א* ",
        "\u{200D}",
        "🏴",
        " ",
        "*_~~||",
        "||`[*",
    ] {
        let raw = part.repeat(long / part.len());
        let start = Instant::now();
        assert_eq!(letters(&all_text(&raw)), letters(&raw), "{part}");
        assert!(plain(&raw).len() <= raw.len() + 2 * long);
        let took = start.elapsed();
        assert!(took < Duration::from_secs(8), "{part:?} took {took:?}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2_000))]

    #[test]
    fn nothing_written_is_lost(raw in r"([*_~|`>\[\]()\\.\- \n\r]|[a-z0-9]|https://a\.example/|mailto:a@b|1\. |```|\*\*|\|\||é|ש|中|👍🏽){0,60}") {
        prop_assert_eq!(letters(&all_text(&raw)), letters(&raw));
    }

    #[test]
    fn any_text_at_all_is_read(raw in any::<String>()) {
        prop_assert_eq!(letters(&all_text(&raw)), letters(&raw));
        let _ = plain(&raw);
        let _ = only_emoji(&raw);
    }

    #[test]
    fn text_without_marks_is_itself(raw in "[a-zA-Z0-9 ,.!?é中]{1,80}") {
        prop_assume!(!raw.trim().is_empty() && !raw.trim_start().starts_with(|c: char| c.is_ascii_digit()));
        prop_assert_eq!(read(&raw), vec![Block::Text(vec![plain_span(&raw)])]);
    }
}
