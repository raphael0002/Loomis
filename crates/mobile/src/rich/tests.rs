use uuid::Uuid;

use super::*;

const TASK: Uuid = Uuid::from_u128(7);

fn read(raw: &str, shout: bool) -> Vec<Block> {
    let known = Known {
        person: |handle: &str| match handle {
            "ravi" => Some(("Ravi".to_owned(), false)),
            "ada.s" => Some(("Ada".to_owned(), true)),
            _ => None,
        },
        task: |key: &str| (key == "WEB-12").then(|| IssueId::from_uuid(TASK)),
        shout,
    };
    known.read(raw)
}

fn spans(raw: &str) -> Vec<Span> {
    match read(raw, true).remove(0) {
        Block::Text { spans } => spans,
        other => panic!("{other:?}"),
    }
}

fn plain(text: &str) -> Span {
    Span {
        text: text.into(),
        ..Span::default()
    }
}

#[test]
fn people_tasks_and_addresses_stand_out() {
    let person = |text: &str, me| Span {
        person: true,
        me,
        ..plain(text)
    };
    assert_eq!(
        spans("Hi @ravi, @ada.s. see WEB-12: https://a.io/b?c=1."),
        [
            plain("Hi "),
            person("@Ravi", false),
            plain(", "),
            person("@Ada", true),
            plain(". see "),
            Span {
                task: Some(IssueId::from_uuid(TASK)),
                ..plain("WEB-12")
            },
            plain(": "),
            Span {
                link: Some("https://a.io/b?c=1".into()),
                ..plain("https://a.io/b?c=1")
            },
            plain("."),
        ]
    );
}

#[test]
fn what_only_looks_like_one_stays_plain() {
    for text in [
        "me@ravi.com",
        "@nobody",
        "WEB-0",
        "WEB-12a",
        "XWEB-12",
        "https:// x",
        "javascript:alert(1)",
        "loomis://message/nothing",
    ] {
        assert_eq!(spans(text), [plain(text)], "{text}");
    }
}

#[test]
fn everyone_stands_out_only_when_told() {
    let told = spans("@everyone and @here.");
    assert_eq!(told[0].text, "@everyone");
    assert!(told[0].person && told[0].me);
    assert_eq!(told[2].text, "@here");
    let Block::Text { spans } = read("@everyone", false).remove(0) else {
        panic!("not text");
    };
    assert_eq!(spans, [plain("@everyone")]);
}

#[test]
fn a_look_holds_around_what_stands_out() {
    let all = spans("**ask @ravi** `@ravi`");
    assert!(
        all.iter()
            .any(|one| one.person && one.bold && one.text == "@Ravi")
    );
    assert!(
        all.iter()
            .any(|one| one.code && !one.person && one.text == "@ravi")
    );
}

#[test]
fn a_link_to_a_message_opens_it() {
    let id: MessageId = "01a2b44d-7e18-7220-892f-26b89d968d1a".parse().unwrap();
    let all = spans(&format!("See loomis://message/{id}."));
    assert_eq!(
        (all[1].message, all[1].text.as_str()),
        (Some(id), "a message")
    );
}

#[test]
fn long_and_odd_texts_lose_nothing() {
    let long = "नमस्ते שלום 👩🏽‍💻 ".repeat(400);
    let read: String = spans(&long).iter().map(|one| one.text.as_str()).collect();
    assert_eq!(read.trim(), long.trim());
}

#[test]
fn a_text_is_read_again_only_when_a_name_in_it_changes() {
    let raw = "@ravi: **see** WEB-12, not ||this||";
    let ravi = UserId::from_uuid(Uuid::from_u128(1));
    let me = UserId::from_uuid(Uuid::from_u128(2));
    let read = |texts: &Texts, name: &str, task: Option<u128>, shout: bool| {
        texts.read(
            raw,
            shout,
            me,
            |handle| (handle == "ravi").then(|| (ravi, name.to_owned())),
            |key| {
                task.filter(|_| key == "WEB-12")
                    .map(|id| IssueId::from_uuid(Uuid::from_u128(id)))
            },
        )
    };
    let mut texts = Texts::default();
    let first = read(&texts, "Ravi", Some(7), false);
    assert_eq!(first.line, "@Ravi: see WEB-12, not Hidden text");
    assert!(Arc::ptr_eq(&first, &read(&texts, "Ravi", Some(7), false)));
    texts = texts.next();
    assert!(Arc::ptr_eq(&first, &read(&texts, "Ravi", Some(7), false)));

    let renamed = read(&texts, "Rav", Some(7), false);
    assert_eq!(renamed.line, "@Rav: see WEB-12, not Hidden text");
    assert_ne!(renamed.blocks, first.blocks);
    // The task is not there any more, and then it is another one.
    let gone = read(&texts, "Rav", None, false);
    assert_ne!(gone.blocks, renamed.blocks);
    assert_ne!(read(&texts, "Rav", Some(8), false).blocks, gone.blocks);
    assert!(!Arc::ptr_eq(&first, &read(&texts, "Ravi", Some(7), true)));

    // What was not drawn in the last round is let go.
    texts = texts.next().next();
    assert!(!Arc::ptr_eq(&first, &read(&texts, "Ravi", Some(7), false)));
}
