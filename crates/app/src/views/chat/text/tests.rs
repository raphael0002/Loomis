use super::*;
use uuid::Uuid;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(0x0190_f000_0000_7000_8000_0000_0000_0000 + n)
}

fn issue() -> IssueId {
    IssueId::from_uuid(id(402))
}

fn read_it(raw: &str) -> (String, Vec<(String, Mark)>) {
    let person = |handle: &str| match handle {
        "asha" => Some(("Asha".to_owned(), true)),
        "rohan.s" => Some(("Rohan".to_owned(), false)),
        _ => None,
    };
    let said = read(raw, person, |key| (key == "WEB-102").then(issue), |_| None);
    let marks = said.riches().flat_map(|rich| {
        let marks = rich.marks.iter();
        marks.map(|(at, mark)| (rich.text[at.clone()].replace(PAD, ""), mark.clone()))
    });
    (said.plain(|_| true), marks.collect())
}

/// The one line `raw` is.
fn one(raw: &str) -> Rich {
    let said = read(raw, |_| None, |_| None, |_| None);
    match said.parts.as_slice() {
        [Part::Text(rich)] => rich.clone(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn people_and_tasks_become_chips() {
    let (text, marks) = read_it("@Asha can you review WEB-102 with @rohan.s?");
    assert_eq!(text, "@Asha can you review WEB-102 with @Rohan?");
    assert_eq!(
        marks,
        [
            ("@Asha".to_owned(), Mark::Person { me: true }),
            ("WEB-102".to_owned(), Mark::Task(issue())),
            ("@Rohan".to_owned(), Mark::Person { me: false }),
        ]
    );
}

#[test]
fn what_only_looks_like_one_stays_text() {
    for raw in [
        "me@asha.com",
        "@nobody",
        "WEB-1024",
        "WEB-102b",
        "xWEB-102",
        "WEB-",
        "API-9",
        "``",
        "a ` b",
        "http://plain.example",
        "https://evil@example.com",
        "loomis://message/nope",
    ] {
        assert_eq!(read_it(raw), (raw.to_owned(), Vec::new()), "{raw}");
    }
}

#[test]
fn links_leave_the_sentence_its_full_stop() {
    let (text, marks) = read_it("See https://example.com/a?b=1.");
    assert_eq!(text, "See https://example.com/a?b=1.");
    let url = "https://example.com/a?b=1".to_owned();
    assert_eq!(marks, [(url.clone(), Mark::Link(url))]);
}

#[test]
fn a_link_to_a_message_opens_it() {
    let to = MessageId::from_uuid(id(7));
    let (text, marks) = read_it(&format!("As in {MESSAGE_LINK}{to}, yes"));
    assert_eq!(text, "As in a message, yes");
    assert_eq!(marks, [("a message".to_owned(), Mark::Message(to))]);
}

#[test]
fn code_keeps_what_is_in_it() {
    let (text, marks) = read_it("Run `cargo test @asha` नमस्ते 🎉");
    assert_eq!(text, "Run cargo test @asha नमस्ते 🎉");
    assert_eq!(marks, [("cargo test @asha".to_owned(), Mark::Code)]);
}

#[test]
fn a_very_long_span_gets_no_fill_and_the_rest_keep_theirs() {
    let long = format!("`{}` then `short` https://loomis.app", "x".repeat(9_000));
    let rich = one(&long);
    let shown: Vec<&str> = filled(&rich.marks)
        .map(|(range, _)| &rich.text[range.clone()])
        .collect();
    assert_eq!(shown, ["\u{202f}short\u{202f}"]);
    let many = one(&"`ab` ".repeat(2_000));
    let total: usize = filled(&many.marks).map(|(range, _)| range.len()).sum();
    assert!(total <= FILLED, "{total}");
}

#[test]
fn bold_round_a_person_and_a_task_keeps_both() {
    let (text, marks) = read_it("**@asha please** do *WEB-102* ~~now~~");
    assert_eq!(text, "@Asha please do WEB-102 now");
    assert_eq!(marks.len(), 2, "{marks:?}");
    let rich = one("**bold** and *thin* and ~~gone~~");
    let looks = rich.looks.iter().map(|(at, _)| &rich.text[at.clone()]);
    assert_eq!(looks.collect::<Vec<_>>(), ["bold", "thin", "gone"]);
}

#[test]
fn hidden_text_stays_out_of_every_line_until_it_is_opened() {
    let said = read(
        "It is ||**Mara** herself||, or ||Ravi||",
        |_| None,
        |_| None,
        |_| None,
    );
    assert_eq!(said.hidden(), 2);
    assert_eq!(said.plain(|_| false), "It is Hidden text, or Hidden text");
    assert_eq!(
        said.plain(|at| at == 0),
        "It is Mara herself, or Hidden text"
    );
    assert_eq!(said.plain(|_| true), "It is Mara herself, or Ravi");
}

#[test]
fn words_that_lead_elsewhere_keep_their_address() {
    let (text, marks) = read_it("Read [the plan](https://example.com/a) first");
    assert_eq!(text, "Read the plan first");
    let to = Mark::Words("https://example.com/a".to_owned());
    assert_eq!(marks, [("the plan".to_owned(), to)]);
}

#[test]
fn a_quote_a_list_and_code_are_parts_of_their_own() {
    let raw = "See:\n> as he said\n3. one\n4. two\n```rust\nlet a = 1;\n\nb();\n```";
    let said = read(raw, |_| None, |_| None, |_| None);
    let shape: Vec<_> = (said.parts.iter())
        .map(|part| match part {
            Part::Text(_) => "text",
            Part::Quote(_) => "quote",
            Part::List(_) => "list",
            Part::Code { .. } => "code",
        })
        .collect();
    assert_eq!(shape, ["text", "quote", "list", "code"]);
    let plain = said.plain(|_| true);
    assert_eq!(
        plain,
        "See:\nas he said\n3. one\n4. two\nlet a = 1;\n\nb();"
    );
}

#[test]
fn only_a_few_emoji_alone_are_large() {
    let large = |raw: &str| read(raw, |_| None, |_| None, |_| None).large;
    assert!(large("🎉🎉"));
    assert!(!large("🎉 done"));
    assert!(!large(&"🎉".repeat(11)));
}

#[test]
fn ten_thousand_letters_and_broken_marks_are_read_at_once() {
    let raw = "**a *b ||c `d [e](https:// ~~سلام~~ ".repeat(300);
    let started = std::time::Instant::now();
    let said = read(&raw, |_| None, |_| None, |_| None);
    assert!(said.plain(|_| true).contains("سلام"));
    assert!(started.elapsed().as_millis() < 400);
}

/// Where the kit puts the start of byte `at` of a text that wraps before each of `wraps`, every
/// letter ten wide: the first letter of a line counts as the end of the line before.
fn wrapped(at: usize, wraps: &[usize]) -> gpui_kit::Point<gpui_kit::Pixels> {
    let line = wraps.iter().filter(|wrap| **wrap < at).count();
    let start = line.checked_sub(1).map_or(0, |before| wraps[before]);
    let far = |n: usize| f32::from(u16::try_from(n).unwrap());
    point(px(far(at - start) * 10.), px(far(line) * 20.))
}

/// Left, right and top of each box behind `part`, which stands after `before` letters.
fn behind(part: &str, before: usize, wraps: &[usize]) -> Vec<(f32, f32, f32)> {
    let places = |at: usize| Some(wrapped(before + at, wraps));
    laid(part, px(0.), px(20.), places)
        .iter()
        .map(|b| (b.left() / px(1.), b.right() / px(1.), b.top() / px(1.)))
        .collect()
}

#[test]
fn a_box_covers_every_letter_on_each_line_it_wraps_to() {
    assert_eq!(behind("abcd", 2, &[]), [(20., 60., 0.)]);
    // "ab" ends the first line; the next begins with "h", at its very start.
    assert_eq!(
        behind("ab himal", 2, &[5]),
        [(20., 50., 0.), (0., 50., 20.)]
    );
    // Over three lines.
    assert_eq!(
        behind("abcdefgh", 0, &[3, 6]),
        [(0., 30., 0.), (0., 30., 20.), (0., 20., 40.)]
    );
}

#[test]
fn no_box_holds_only_the_room_round_the_code() {
    let wide = PAD.len_utf8();
    let part = format!("{PAD}ab{PAD}");
    // The room in front stays behind on the line before: no empty box there.
    assert_eq!(behind(&part, 1, &[1 + wide]).len(), 1);
    assert_eq!(behind(&part, 1, &[1 + wide])[0].2, 20.);
    // The room at the end goes to the next line alone.
    let boxes = behind(&part, 1, &[1 + wide + 2]);
    assert_eq!(boxes.len(), 1);
    assert_eq!(boxes[0].2, 0.);
}

#[test]
fn an_address_that_cannot_be_opened_is_written_out() {
    let raw = "Ask [the desk](mailto:desk@example.com) today";
    let (text, marks) = read_it(raw);
    assert_eq!(text, "Ask the desk (mailto:desk@example.com) today");
    assert!(marks.is_empty(), "{marks:?}");
}

#[test]
fn the_whole_text_keeps_the_address_behind_words() {
    let raw =
        "- [plan](https://a.example/p) and ||[more](https://b.example)||\n- https://c.example";
    let said = read(raw, |_| None, |_| None, |_| None);
    assert_eq!(
        said.whole(),
        "• plan (https://a.example/p) and more (https://b.example)\n• https://c.example"
    );
}

#[test]
fn a_link_inside_closed_hidden_text_is_not_offered() {
    let raw = "||see [this](https://a.example)|| or https://b.example";
    let said = read(raw, |_| None, |_| None, |_| None);
    let link = |open: bool| said.first_link(|_| open).cloned();
    assert_eq!(
        link(false),
        Some(Mark::Link("https://b.example".to_owned()))
    );
    assert_eq!(
        link(true),
        Some(Mark::Words("https://a.example".to_owned()))
    );
}

#[test]
fn the_workspace_s_own_emoji_are_read_by_name() {
    let picture = PictureId::from_uuid(uuid::Uuid::nil());
    let own = |name: &str| (name == "party_cat").then_some(picture);
    let read = |raw: &str| read(raw, |_| None, |_| None, own);
    let said = read("Done :party_cat:, not :nobody: at 10:30:00");
    let marks: Vec<_> = said.marks().collect();
    let name = "party_cat".to_owned();
    assert_eq!(marks, [&Mark::Emoji { name, picture }]);
    let written = "Done :party_cat:, not :nobody: at 10:30:00";
    assert_eq!(said.plain(|_| true), written);
    assert_eq!(said.whole(), written);
    assert_eq!(read("||a :party_cat:||").plain(|_| false), HIDDEN);
    assert!(read(":party_cat: :party_cat:").large);
    assert!(read(":party_cat:🎉").large);
    assert!(!read(":party_cat: yes").large);
    assert!(!read(":nobody:").large);
}

/// How long reading `raw` took.
fn time_of(raw: &str) -> std::time::Duration {
    let started = std::time::Instant::now();
    one(raw);
    started.elapsed()
}

#[test]
fn a_text_that_looks_like_many_links_is_read_as_fast_as_any() {
    for piece in [
        "h.",
        "l.",
        "http.",
        "https://@",
        "loomis://message/.",
        "https://a@",
        "@a.",
        ":a",
        "A-",
    ] {
        let raw: String = piece.chars().cycle().take(100_000).collect();
        let took = time_of(&raw);
        assert!(
            took < std::time::Duration::from_secs(5),
            "{piece}: {took:?}"
        );
    }
}

#[test]
fn a_text_full_of_emoji_pictures_shows_the_rest_by_name() {
    let picture = PictureId::from_uuid(id(7));
    let raw = ":party: ".repeat(1_200);
    let said = read(&raw, |_| None, |_| None, |_| Some(picture));
    let [Part::Text(rich)] = said.parts.as_slice() else {
        panic!("{:?}", said.parts);
    };
    let drawn = rich.marks.iter();
    let drawn = drawn.filter(|(_, mark)| matches!(mark, Mark::Emoji { .. }));
    assert_eq!(drawn.count(), 100);
    assert!(rich.text.ends_with(":party: ") || rich.text.ends_with(":party:"));
}

/// An address too long to be one is no link, wherever its cut falls in a character.
#[test]
fn an_endless_address_is_no_link() {
    let short = format!("https://loomis.example/{}", "a".repeat(100));
    assert_eq!(read_it(&short).1.len(), 1);
    for before in 2_020..2_030 {
        let long = format!(
            "https://loomis.example/{}{}",
            "a".repeat(before),
            "\u{1F600}".repeat(9)
        );
        assert_eq!(read_it(&long).1, [], "{before}");
    }
}
