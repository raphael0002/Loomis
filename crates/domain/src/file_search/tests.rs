use super::*;

fn read(typed: &str) -> Option<(String, Option<String>)> {
    file_words(typed).map(|words| (words.whole, words.last))
}

#[test]
fn the_last_word_may_be_unfinished() {
    let some = |whole: &str, last: Option<&str>| Some((whole.into(), last.map(Into::into)));
    assert_eq!(read("pay"), some("", Some("pay")));
    assert_eq!(read(" payment ter"), some("payment", Some("ter")));
    assert_eq!(read("payment terms "), some("payment terms", None));
    assert_eq!(read("\"payment ter"), some("\"payment ter", None));
    assert_eq!(read("\"payment terms\""), some("\"payment terms\"", None));
    assert_eq!(read("payment -late"), some("payment -late", None));
    assert_eq!(read("größe"), some("", Some("größe")));
}

#[test]
fn too_little_finds_nothing() {
    for typed in ["", "  ", "a", "-", "-late", "\"\"", "...", "-late -early"] {
        assert_eq!(read(typed), None, "{typed:?}");
    }
    assert!(read(&"word ".repeat(100)).unwrap().0.len() <= 200);
}

#[test]
fn a_long_question_is_cut_to_ten_words() {
    let words = |n: usize| {
        (1..=n)
            .map(|n| format!("w{n}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let (whole, last) = read(&words(40)).unwrap();
    assert_eq!(
        (whole.as_str(), last.as_deref()),
        (words(9).as_str(), Some("w10"))
    );
    assert_eq!(
        read(&words(10)).unwrap(),
        (words(9), Some("w10".to_owned()))
    );
    assert_eq!(read(&format!("{} ", words(10))).unwrap(), (words(10), None));
}
